//! Official LLVM IR Backend for VELO (VELO-ADR-002, M5).
//!
//! Translates verified VELO IR into opaque-pointer LLVM IR (`.ll`) linking against
//! the versioned `VELO_ABI_V0_1` native runtime (`libvelo_rt_ffi.a`, backed directly
//! by `#![no_std]` `velo-rt-decimal`). All `Decimal` values live on the native stack
//! via `alloca %VeloDec` with zero heap allocation.

use crate::llvm_region::NativeRegions;
use crate::{CodegenBackend, Target};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use velo_diagnostics::Diagnostic;
use velo_ir::{
    CmpOp, FuncId, InstKind, Instruction, IrFunction, IrModule, IrType, SysOp, Terminator, ValueId,
};
use velo_rt_abi::AbiStatus;

/// Official LLVM IR backend producing native target executables via `clang`/LLVM.
#[derive(Debug, Default, Clone, Copy)]
pub struct LlvmIrBackend;

impl CodegenBackend for LlvmIrBackend {
    fn target(&self) -> Target {
        Target::LlvmNative
    }

    fn compile(&self, module: &IrModule) -> Result<Vec<u8>, Diagnostic> {
        let ir_text = emit_llvm_ir(module);
        Ok(ir_text.into_bytes())
    }
}

/// Inline `Decimal` fast paths (VELO-SPEC-039). Operands whose magnitudes fit in 64 bits and
/// whose scales differ by at most 18 are computed exactly in `i128` registers, producing the
/// same `(magnitude, scale, sign)` as the runtime engine; every other case falls back to the
/// runtime call, so results stay bit-identical.
const VEC_INLINE_LL: &str = r#"
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
; VELO-SPEC-039 §2.6: inline vector/slice element access (same semantics and trap status 9 as the
; runtime `velo_abi_v0_2_vec_elem_ptr` / `velo_abi_v0_3_slice_elem_ptr`, without a call per element).
; The element size is always a constant here, equal to the one in the header.
define internal ptr @velo_vec_elem_ptr_inl(ptr %v, i64 %idx, i64 %esz) alwaysinline {
  %lp = getelementptr inbounds i8, ptr %v, i64 8
  %len = load i64, ptr %lp
  %ok = icmp ult i64 %idx, %len
  br i1 %ok, label %in, label %oob
oob:
  call void @velo_abi_v0_1_trap(i32 9)
  unreachable
in:
  %data = load ptr, ptr %v
  %off = mul i64 %idx, %esz
  %r = getelementptr inbounds i8, ptr %data, i64 %off
  ret ptr %r
}
define internal i64 @velo_vec_len_inl(ptr %v) alwaysinline {
  %lp = getelementptr inbounds i8, ptr %v, i64 8
  %len = load i64, ptr %lp
  ret i64 %len
}
define internal ptr @velo_slice_elem_ptr_inl(ptr %data, i64 %len, i64 %esz, i64 %idx) alwaysinline {
  %ok = icmp ult i64 %idx, %len
  br i1 %ok, label %in, label %oob
oob:
  call void @velo_abi_v0_1_trap(i32 9)
  unreachable
in:
  %off = mul i64 %idx, %esz
  %r = getelementptr inbounds i8, ptr %data, i64 %off
  ret ptr %r
}
define internal void @velo_vec_push_inl(ptr %v, ptr %elem, i64 %esz) alwaysinline {
  %lp = getelementptr inbounds i8, ptr %v, i64 8
  %len = load i64, ptr %lp
  %cp = getelementptr inbounds i8, ptr %v, i64 16
  %cap = load i64, ptr %cp
  %room = icmp slt i64 %len, %cap
  br i1 %room, label %fast, label %slow, !prof !{!"branch_weights", i32 1000, i32 1}
fast:
  %data = load ptr, ptr %v
  %off = mul i64 %len, %esz
  %dst = getelementptr inbounds i8, ptr %data, i64 %off
  call void @llvm.memcpy.p0.p0.i64(ptr %dst, ptr %elem, i64 %esz, i1 false)
  %nl = add i64 %len, 1
  store i64 %nl, ptr %lp
  ret void
slow:
  call void @velo_abi_v0_2_vec_push(ptr %v, ptr %elem)
  ret void
}
"#;

const DEC_FAST_PATHS_LL: &str = r#"@velo_pow10_i64 = internal constant [19 x i64] [i64 1, i64 10, i64 100, i64 1000, i64 10000, i64 100000, i64 1000000, i64 10000000, i64 100000000, i64 1000000000, i64 10000000000, i64 100000000000, i64 1000000000000, i64 10000000000000, i64 100000000000000, i64 1000000000000000, i64 10000000000000000, i64 100000000000000000, i64 1000000000000000000]
define internal %VeloDec @velo_dec_add_slow(%VeloDec %va, %VeloDec %vb) noinline cold {
entry:
  %ta = alloca %VeloDec, align 16
  %tb = alloca %VeloDec, align 16
  %to = alloca %VeloDec, align 16
  store %VeloDec %va, ptr %ta
  store %VeloDec %vb, ptr %tb
  call void @velo_abi_v0_1_dec_add(ptr %ta, ptr %tb, ptr %to)
  %vo = load %VeloDec, ptr %to
  ret %VeloDec %vo
}
define internal %VeloDec @velo_dec_sub_slow(%VeloDec %va, %VeloDec %vb) noinline cold {
entry:
  %ta = alloca %VeloDec, align 16
  %tb = alloca %VeloDec, align 16
  %to = alloca %VeloDec, align 16
  store %VeloDec %va, ptr %ta
  store %VeloDec %vb, ptr %tb
  call void @velo_abi_v0_1_dec_sub(ptr %ta, ptr %tb, ptr %to)
  %vo = load %VeloDec, ptr %to
  ret %VeloDec %vo
}
define internal %VeloDec @velo_dec_mul_slow(%VeloDec %va, %VeloDec %vb) noinline cold {
entry:
  %ta = alloca %VeloDec, align 16
  %tb = alloca %VeloDec, align 16
  %to = alloca %VeloDec, align 16
  store %VeloDec %va, ptr %ta
  store %VeloDec %vb, ptr %tb
  call void @velo_abi_v0_1_dec_mul(ptr %ta, ptr %tb, ptr %to)
  %vo = load %VeloDec, ptr %to
  ret %VeloDec %vo
}
define internal i32 @velo_dec_cmp_slow(%VeloDec %va, %VeloDec %vb) noinline cold {
entry:
  %ta = alloca %VeloDec, align 16
  %tb = alloca %VeloDec, align 16
  store %VeloDec %va, ptr %ta
  store %VeloDec %vb, ptr %tb
  %rs = call i32 @velo_abi_v0_1_dec_cmp(ptr %ta, ptr %tb)
  ret i32 %rs
}
define internal void @velo_dec_add_fast(ptr %a, ptr %b, ptr %o) alwaysinline {
entry:
  %alo = load i64, ptr %a
  %ahip = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 1
  %ahi = load i64, ptr %ahip
  %ascp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 2
  %asc = load i32, ptr %ascp
  %angp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 3
  %ang0 = load i32, ptr %angp
  %ang = icmp ne i32 %ang0, 0
  %blo = load i64, ptr %b
  %bhip = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 1
  %bhi = load i64, ptr %bhip
  %bscp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 2
  %bsc = load i32, ptr %bscp
  %bngp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 3
  %bng0 = load i32, ptr %bngp
  %bng = icmp ne i32 %bng0, 0
  %hor = or i64 %ahi, %bhi
  %hz = icmp eq i64 %hor, 0
  %alt = icmp ult i32 %asc, %bsc
  %smax = select i1 %alt, i32 %bsc, i32 %asc
  %smin = select i1 %alt, i32 %asc, i32 %bsc
  %d = sub i32 %smax, %smin
  %sok = icmp ule i32 %smax, 38
  %dok = icmp ule i32 %d, 18
  %c0 = and i1 %hz, %sok
  %c = and i1 %c0, %dok
  br i1 %c, label %fast, label %slow
fast:
  %dz = zext i32 %d to i64
  %pp = getelementptr inbounds [19 x i64], ptr @velo_pow10_i64, i64 0, i64 %dz
  %pw = load i64, ptr %pp
  %bgt = icmp ult i32 %bsc, %asc
  %af = select i1 %alt, i64 %pw, i64 1
  %bf = select i1 %bgt, i64 %pw, i64 1
  %am0 = zext i64 %alo to i128
  %bm0 = zext i64 %blo to i128
  %af1 = zext i64 %af to i128
  %bf1 = zext i64 %bf to i128
  %am = mul nuw i128 %am0, %af1
  %bm = mul nuw i128 %bm0, %bf1
  %anyneg = or i1 %ang, %bng
  br i1 %anyneg, label %signed, label %pos
pos:
  %psum = add nuw i128 %am, %bm
  %plo = trunc i128 %psum to i64
  %psh = lshr i128 %psum, 64
  %phi_ = trunc i128 %psh to i64
  store i64 %plo, ptr %o
  %pohip = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 1
  store i64 %phi_, ptr %pohip
  %poscp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 2
  store i32 %smax, ptr %poscp
  %pongp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 3
  store i32 0, ptr %pongp
  ret void
signed:
  %an = sub i128 0, %am
  %bn = sub i128 0, %bm
  %as2 = select i1 %ang, i128 %an, i128 %am
  %bs2 = select i1 %bng, i128 %bn, i128 %bm
  %sum = add i128 %as2, %bs2
  %neg = icmp slt i128 %sum, 0
  %nsum = sub i128 0, %sum
  %mag = select i1 %neg, i128 %nsum, i128 %sum
  %rlo = trunc i128 %mag to i64
  %rsh = lshr i128 %mag, 64
  %rhi = trunc i128 %rsh to i64
  %rng = zext i1 %neg to i32
  store i64 %rlo, ptr %o
  %ohip = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 1
  store i64 %rhi, ptr %ohip
  %oscp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 2
  store i32 %smax, ptr %oscp
  %ongp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 3
  store i32 %rng, ptr %ongp
  ret void
slow:
  %va = load %VeloDec, ptr %a
  %vb = load %VeloDec, ptr %b
  %vo = call %VeloDec @velo_dec_add_slow(%VeloDec %va, %VeloDec %vb)
  store %VeloDec %vo, ptr %o
  ret void
}
define internal void @velo_dec_sub_fast(ptr %a, ptr %b, ptr %o) alwaysinline {
entry:
  %alo = load i64, ptr %a
  %ahip = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 1
  %ahi = load i64, ptr %ahip
  %ascp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 2
  %asc = load i32, ptr %ascp
  %angp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 3
  %ang0 = load i32, ptr %angp
  %ang = icmp ne i32 %ang0, 0
  %blo = load i64, ptr %b
  %bhip = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 1
  %bhi = load i64, ptr %bhip
  %bscp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 2
  %bsc = load i32, ptr %bscp
  %bngp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 3
  %bng0 = load i32, ptr %bngp
  %bngn = icmp ne i32 %bng0, 0
  %bng = xor i1 %bngn, true
  %hor = or i64 %ahi, %bhi
  %hz = icmp eq i64 %hor, 0
  %alt = icmp ult i32 %asc, %bsc
  %smax = select i1 %alt, i32 %bsc, i32 %asc
  %smin = select i1 %alt, i32 %asc, i32 %bsc
  %d = sub i32 %smax, %smin
  %sok = icmp ule i32 %smax, 38
  %dok = icmp ule i32 %d, 18
  %c0 = and i1 %hz, %sok
  %c = and i1 %c0, %dok
  br i1 %c, label %fast, label %slow
fast:
  %dz = zext i32 %d to i64
  %pp = getelementptr inbounds [19 x i64], ptr @velo_pow10_i64, i64 0, i64 %dz
  %pw = load i64, ptr %pp
  %bgt = icmp ult i32 %bsc, %asc
  %af = select i1 %alt, i64 %pw, i64 1
  %bf = select i1 %bgt, i64 %pw, i64 1
  %am0 = zext i64 %alo to i128
  %bm0 = zext i64 %blo to i128
  %af1 = zext i64 %af to i128
  %bf1 = zext i64 %bf to i128
  %am = mul nuw i128 %am0, %af1
  %bm = mul nuw i128 %bm0, %bf1
  %an = sub i128 0, %am
  %bn = sub i128 0, %bm
  %as2 = select i1 %ang, i128 %an, i128 %am
  %bs2 = select i1 %bng, i128 %bn, i128 %bm
  %sum = add i128 %as2, %bs2
  %neg = icmp slt i128 %sum, 0
  %nsum = sub i128 0, %sum
  %mag = select i1 %neg, i128 %nsum, i128 %sum
  %rlo = trunc i128 %mag to i64
  %rsh = lshr i128 %mag, 64
  %rhi = trunc i128 %rsh to i64
  %rng = zext i1 %neg to i32
  store i64 %rlo, ptr %o
  %ohip = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 1
  store i64 %rhi, ptr %ohip
  %oscp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 2
  store i32 %smax, ptr %oscp
  %ongp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 3
  store i32 %rng, ptr %ongp
  ret void
slow:
  %va = load %VeloDec, ptr %a
  %vb = load %VeloDec, ptr %b
  %vo = call %VeloDec @velo_dec_sub_slow(%VeloDec %va, %VeloDec %vb)
  store %VeloDec %vo, ptr %o
  ret void
}
define internal void @velo_dec_mul_fast(ptr %a, ptr %b, ptr %o) alwaysinline {
entry:
  %alo = load i64, ptr %a
  %ahip = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 1
  %ahi = load i64, ptr %ahip
  %ascp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 2
  %asc = load i32, ptr %ascp
  %angp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 3
  %ang = load i32, ptr %angp
  %blo = load i64, ptr %b
  %bhip = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 1
  %bhi = load i64, ptr %bhip
  %bscp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 2
  %bsc = load i32, ptr %bscp
  %bngp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 3
  %bng = load i32, ptr %bngp
  %hor = or i64 %ahi, %bhi
  %lor = or i64 %alo, %blo
  %hz = icmp eq i64 %hor, 0
  %lok = icmp sge i64 %lor, 0
  %ssum = add i32 %asc, %bsc
  %sok = icmp ule i32 %ssum, 38
  %c0 = and i1 %hz, %lok
  %c = and i1 %c0, %sok
  br i1 %c, label %fast, label %slow
fast:
  %am = zext i64 %alo to i128
  %bm = zext i64 %blo to i128
  %prod = mul nuw i128 %am, %bm
  %nz = icmp ne i128 %prod, 0
  %sx = xor i32 %ang, %bng
  %sxn = icmp ne i32 %sx, 0
  %neg = and i1 %sxn, %nz
  %rlo = trunc i128 %prod to i64
  %rsh = lshr i128 %prod, 64
  %rhi = trunc i128 %rsh to i64
  %rng = zext i1 %neg to i32
  store i64 %rlo, ptr %o
  %ohip = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 1
  store i64 %rhi, ptr %ohip
  %oscp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 2
  store i32 %ssum, ptr %oscp
  %ongp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 3
  store i32 %rng, ptr %ongp
  ret void
slow:
  %va = load %VeloDec, ptr %a
  %vb = load %VeloDec, ptr %b
  %vo = call %VeloDec @velo_dec_mul_slow(%VeloDec %va, %VeloDec %vb)
  store %VeloDec %vo, ptr %o
  ret void
}
define internal i32 @velo_dec_cmp_fast(ptr %a, ptr %b) alwaysinline {
entry:
  %alo = load i64, ptr %a
  %ahip = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 1
  %ahi = load i64, ptr %ahip
  %ascp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 2
  %asc = load i32, ptr %ascp
  %angp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 3
  %ang0 = load i32, ptr %angp
  %ang = icmp ne i32 %ang0, 0
  %blo = load i64, ptr %b
  %bhip = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 1
  %bhi = load i64, ptr %bhip
  %bscp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 2
  %bsc = load i32, ptr %bscp
  %bngp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 3
  %bng0 = load i32, ptr %bngp
  %bng = icmp ne i32 %bng0, 0
  %hor = or i64 %ahi, %bhi
  %hz = icmp eq i64 %hor, 0
  %alt = icmp ult i32 %asc, %bsc
  %smax = select i1 %alt, i32 %bsc, i32 %asc
  %smin = select i1 %alt, i32 %asc, i32 %bsc
  %d = sub i32 %smax, %smin
  %sok = icmp ule i32 %smax, 38
  %dok = icmp ule i32 %d, 18
  %c0 = and i1 %hz, %sok
  %c = and i1 %c0, %dok
  br i1 %c, label %fast, label %slow
fast:
  %dz = zext i32 %d to i64
  %pp = getelementptr inbounds [19 x i64], ptr @velo_pow10_i64, i64 0, i64 %dz
  %pw = load i64, ptr %pp
  %bgt = icmp ult i32 %bsc, %asc
  %af = select i1 %alt, i64 %pw, i64 1
  %bf = select i1 %bgt, i64 %pw, i64 1
  %am0 = zext i64 %alo to i128
  %bm0 = zext i64 %blo to i128
  %af1 = zext i64 %af to i128
  %bf1 = zext i64 %bf to i128
  %am = mul nuw i128 %am0, %af1
  %bm = mul nuw i128 %bm0, %bf1
  %an = sub i128 0, %am
  %bn = sub i128 0, %bm
  %as2 = select i1 %ang, i128 %an, i128 %am
  %bs2 = select i1 %bng, i128 %bn, i128 %bm
  %lt = icmp slt i128 %as2, %bs2
  %gt = icmp sgt i128 %as2, %bs2
  %gz = zext i1 %gt to i32
  %r = select i1 %lt, i32 -1, i32 %gz
  ret i32 %r
slow:
  %va = load %VeloDec, ptr %a
  %vb = load %VeloDec, ptr %b
  %rs = call i32 @velo_dec_cmp_slow(%VeloDec %va, %VeloDec %vb)
  ret i32 %rs
}
define internal %VeloDecRes @velo_dec_div_round_slow(%VeloDec %va, %VeloDec %vb, i32 %ts, i32 %mode) noinline cold {
entry:
  %ta = alloca %VeloDec, align 16
  %tb = alloca %VeloDec, align 16
  %to = alloca %VeloDecRes, align 16
  store %VeloDec %va, ptr %ta
  store %VeloDec %vb, ptr %tb
  call void @velo_abi_v0_1_dec_div_round(ptr %ta, ptr %tb, i32 %ts, i32 %mode, ptr %to)
  %vo = load %VeloDecRes, ptr %to
  ret %VeloDecRes %vo
}
define internal void @velo_dec_div_round_fast(ptr %a, ptr %b, i32 %ts, i32 %mode, ptr %o) alwaysinline {
entry:
  %alo = load i64, ptr %a
  %ahip = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 1
  %ahi = load i64, ptr %ahip
  %ascp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 2
  %asc = load i32, ptr %ascp
  %angp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 3
  %ang = load i32, ptr %angp
  %blo = load i64, ptr %b
  %bhip = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 1
  %bhi = load i64, ptr %bhip
  %bscp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 2
  %bsc = load i32, ptr %bscp
  %bngp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 3
  %bng = load i32, ptr %bngp
  %hor = or i64 %ahi, %bhi
  %hz = icmp eq i64 %hor, 0
  %bnz = icmp ne i64 %blo, 0
  %tsok = icmp ule i32 %ts, 38
  %s1 = add i32 %ts, %bsc
  %shift = sub i32 %s1, %asc
  %sh18 = add i32 %shift, 18
  %shok = icmp ule i32 %sh18, 36
  %c0 = and i1 %hz, %bnz
  %c1 = and i1 %c0, %tsok
  %c = and i1 %c1, %shok
  br i1 %c, label %fast, label %slow
fast:
  %negsh = icmp slt i32 %shift, 0
  %nshift = sub i32 0, %shift
  %absh = select i1 %negsh, i32 %nshift, i32 %shift
  %shz = zext i32 %absh to i64
  %pp = getelementptr inbounds [19 x i64], ptr @velo_pow10_i64, i64 0, i64 %shz
  %pw = load i64, ptr %pp
  %na = select i1 %negsh, i64 1, i64 %pw
  %nb = select i1 %negsh, i64 %pw, i64 1
  %a128 = zext i64 %alo to i128
  %b128 = zext i64 %blo to i128
  %na128 = zext i64 %na to i128
  %nb128 = zext i64 %nb to i128
  %num = mul nuw i128 %a128, %na128
  %den = mul nuw i128 %b128, %nb128
  %nden = or i128 %num, %den
  %nhi = lshr i128 %nden, 64
  %small = icmp eq i128 %nhi, 0
  br i1 %small, label %d64, label %d128
d64:
  %num64 = trunc i128 %num to i64
  %den64 = trunc i128 %den to i64
  %q64 = udiv i64 %num64, %den64
  %r64 = urem i64 %num64, %den64
  %q64w = zext i64 %q64 to i128
  %r64w = zext i64 %r64 to i128
  br label %round
d128:
  %q128 = udiv i128 %num, %den
  %r128 = urem i128 %num, %den
  br label %round
round:
  %q = phi i128 [ %q64w, %d64 ], [ %q128, %d128 ]
  %rem = phi i128 [ %r64w, %d64 ], [ %r128, %d128 ]
  %sx = xor i32 %ang, %bng
  %neg = icmp ne i32 %sx, 0
  %rem2 = shl nuw i128 %rem, 1
  %gt = icmp ugt i128 %rem2, %den
  %eq = icmp eq i128 %rem2, %den
  %ge = or i1 %gt, %eq
  %qlo = trunc i128 %q to i1
  %eqodd = and i1 %eq, %qlo
  %he = or i1 %gt, %eqodd
  %notneg = xor i1 %neg, true
  %m0 = icmp eq i32 %mode, 0
  %m2 = icmp eq i32 %mode, 2
  %m3 = icmp eq i32 %mode, 3
  %m4 = icmp eq i32 %mode, 4
  %m5 = icmp eq i32 %mode, 5
  %u5 = select i1 %m5, i1 %notneg, i1 %he
  %u4 = select i1 %m4, i1 %neg, i1 %u5
  %u3 = select i1 %m3, i1 true, i1 %u4
  %u2 = select i1 %m2, i1 false, i1 %u3
  %u0 = select i1 %m0, i1 %ge, i1 %u2
  %rnz = icmp ne i128 %rem, 0
  %up = and i1 %rnz, %u0
  %inc = zext i1 %up to i128
  %qr = add nuw i128 %q, %inc
  %qnz = icmp ne i128 %qr, 0
  %rneg = and i1 %neg, %qnz
  %rlo = trunc i128 %qr to i64
  %rsh = lshr i128 %qr, 64
  %rhi = trunc i128 %rsh to i64
  %rng = zext i1 %rneg to i32
  store i32 0, ptr %o
  %stp = getelementptr inbounds %VeloDecRes, ptr %o, i32 0, i32 1
  store i32 0, ptr %stp
  %vlo = getelementptr inbounds %VeloDecRes, ptr %o, i32 0, i32 2, i32 0
  store i64 %rlo, ptr %vlo
  %vhi = getelementptr inbounds %VeloDecRes, ptr %o, i32 0, i32 2, i32 1
  store i64 %rhi, ptr %vhi
  %vsc = getelementptr inbounds %VeloDecRes, ptr %o, i32 0, i32 2, i32 2
  store i32 %ts, ptr %vsc
  %vng = getelementptr inbounds %VeloDecRes, ptr %o, i32 0, i32 2, i32 3
  store i32 %rng, ptr %vng
  ret void
slow:
  %va = load %VeloDec, ptr %a
  %vb = load %VeloDec, ptr %b
  %vo = call %VeloDecRes @velo_dec_div_round_slow(%VeloDec %va, %VeloDec %vb, i32 %ts, i32 %mode)
  store %VeloDecRes %vo, ptr %o
  ret void
}
"#;

/// Emits complete, self-contained LLVM IR text (`.ll`) for a verified [`IrModule`].
pub fn emit_llvm_ir(module: &IrModule) -> String {
    let mut out = String::with_capacity(4096);
    writeln!(
        out,
        "; VELO LLVM IR Backend (VELO IR v{}.{}.{} -> VELO_ABI_V0_3)",
        module.ir_version.0, module.ir_version.1, module.ir_version.2
    )
    .unwrap();
    writeln!(out, "%VeloDec = type {{ i64, i64, i32, i32 }}").unwrap();
    writeln!(out, "%VeloStr = type {{ ptr, i64 }}").unwrap();
    writeln!(out, "%VeloSlice = type {{ ptr, i64 }}").unwrap();
    writeln!(out, "%VeloFn = type {{ ptr, ptr }}").unwrap();
    writeln!(out, "%VeloDynMoney = type {{ %VeloStr, %VeloDec }}").unwrap();
    writeln!(out, "%VeloDecRes = type {{ i32, i32, %VeloDec }}").unwrap();
    for s in &module.structs {
        if s.fields.is_empty() {
            writeln!(out, "%VeloStruct_{} = type {{ i8 }}", s.id.0).unwrap();
        } else {
            let ftys: Vec<String> = s.fields.iter().map(|(_, t)| llvm_type(t)).collect();
            writeln!(
                out,
                "%VeloStruct_{} = type {{ {} }}",
                s.id.0,
                ftys.join(", ")
            )
            .unwrap();
        }
    }
    for e in &module.enums {
        let words = llvm_enum_payload_words(module, e.id);
        if words == 0 {
            writeln!(out, "%VeloEnum_{} = type {{ i32 }}", e.id.0).unwrap();
        } else {
            writeln!(
                out,
                "%VeloEnum_{} = type {{ i32, i32, [{words} x i64] }}",
                e.id.0
            )
            .unwrap();
        }
        for (v_idx, v) in e.variants.iter().enumerate() {
            if !v.fields.is_empty() {
                let ftys: Vec<String> = v.fields.iter().map(llvm_type).collect();
                writeln!(
                    out,
                    "%VeloEnum_{}_v{v_idx} = type {{ i32, i32, {} }}",
                    e.id.0,
                    ftys.join(", ")
                )
                .unwrap();
            }
        }
    }
    writeln!(out).unwrap();

    // External VELO_ABI_V0_1 + VELO_ABI_V0_2 runtime declarations (linked from libvelo_rt_ffi.a)
    writeln!(out, "declare void @velo_abi_v0_1_trap(i32) noreturn").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_print_str(ptr, i64)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_print_i64(i64)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_print_bool(i32)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_print_dec(ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_assert_fail(ptr, i64) noreturn").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_from_i64(i64, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_neg(ptr, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_add(ptr, ptr, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_sub(ptr, ptr, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_mul(ptr, ptr, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_1_dec_cmp(ptr, ptr)").unwrap();
    out.push_str(DEC_FAST_PATHS_LL);
    out.push_str(VEC_INLINE_LL);
    writeln!(out, "declare void @velo_abi_v0_1_dec_div_exact(ptr, ptr, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_div_round(ptr, ptr, i32, i32, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_round(ptr, i32, i32, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_2_str_eq(ptr, i64, ptr, i64)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_2_str_concat(ptr, i64, ptr, i64, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_2_str_contains(ptr, i64, ptr, i64)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_2_vec_new(i64, i64)").unwrap();
    writeln!(out, "declare i64 @velo_abi_v0_2_vec_len(ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_2_vec_push(ptr, ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_2_vec_elem_ptr(ptr, i64)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_2_vec_pop_ptr(ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_alloc(i64, i64)").unwrap();
    out.push_str(crate::llvm_region::DECLARATIONS);
    out.push_str(crate::llvm_region::BATCH_DECLARATIONS);
    out.push_str(
        "declare i32 @velo_abi_v0_10_str_adopt(ptr, ptr)
declare i32 @velo_abi_v0_10_bytes_append(ptr, ptr, i64)
declare ptr @velo_abi_v0_10_bytes_zero(i64)
declare i32 @velo_abi_v0_10_bytes_clear(ptr)
declare i64 @velo_abi_v0_10_bytes_find(ptr, i64, i8 zeroext, i64)
declare i32 @velo_abi_v0_10_fs_open_read(ptr, i64, ptr)
declare i32 @velo_abi_v0_10_fs_open_write(ptr, i64, i32, ptr)
declare i32 @velo_abi_v0_10_fs_read(i64, ptr, i64, ptr)
declare i32 @velo_abi_v0_10_fs_write(i64, ptr, i64)
declare i32 @velo_abi_v0_10_fs_close(i64)
declare i32 @velo_abi_v0_10_io_write(ptr, i64)
",
    );
    writeln!(out, "declare ptr @velo_abi_v0_3_vec_data_ptr(ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_3_slice_check_bounds(i64, i64, i64)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_slice_elem_ptr(ptr, i64, i64, i64)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_3_str_trim(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_3_str_starts_with(ptr, i64, ptr, i64)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_3_str_ends_with(ptr, i64, ptr, i64)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_3_str_to_upper(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_3_str_to_lower(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_str_split(ptr, i64, ptr, i64)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_3_dec_parse(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_3_i64_parse(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_map_new(i32, i64, i64)").unwrap();
    writeln!(out, "declare i64 @velo_abi_v0_3_map_len(ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_3_map_insert(ptr, ptr, ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_map_get_ptr(ptr, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_3_map_contains(ptr, ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_map_remove_ptr(ptr, ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_map_keys(ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_3_map_values(ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_4_print_u64(i64)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_9_i64_to_str(i64, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_9_u64_to_str(i64, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_9_dec_to_str(ptr, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_9_bool_to_str(i32, ptr)").unwrap();
    writeln!(out, "declare ptr @velo_abi_v0_4_str_as_bytes(ptr, i64)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_str_from_utf8(ptr, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_str_byte_at(ptr, i64, i64, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_fs_read_bytes(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_fs_write_bytes(ptr, i64, ptr, i64)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_fs_exists(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_4_io_eprint_str(ptr, i64)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_io_read_line_bytes(ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_env_args(ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_env_var(ptr, i64, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_4_process_exit(i32)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_crypto_random_bytes(i64, ptr)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_9_clock_now_ms(ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_4_crypto_zeroize(ptr, i64)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_crypto_ct_eq(ptr, i64, ptr, i64)").unwrap();
    writeln!(out, "declare i64 @velo_abi_v0_4_crypto_ct_select_u64(i32, i64, i64)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_arena_new(i64, ptr)").unwrap();
    writeln!(out, "declare i64 @velo_abi_v0_4_arena_cap(ptr)").unwrap();
    writeln!(out, "declare i64 @velo_abi_v0_4_arena_used(ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_4_arena_reset(ptr, i32)").unwrap();
    writeln!(out, "declare i32 @velo_abi_v0_4_arena_alloc(ptr, i64, i64, ptr)").unwrap();
    for w in ["i8", "i16", "i32", "i64"] {
        for op in ["sadd", "ssub", "smul", "uadd", "usub", "umul"] {
            writeln!(
                out,
                "declare {{ {w}, i1 }} @llvm.{op}.with.overflow.{w}({w}, {w})"
            )
            .unwrap();
        }
    }
    for ext in &module.extern_functions {
        let indirect_ret = is_c_abi_indirect(&ext.return_type);
        let ret_ty = if ext.return_type == IrType::Unit || indirect_ret {
            "void".to_string()
        } else {
            llvm_type(&ext.return_type)
        };
        let mut params: Vec<String> = ext
            .params
            .iter()
            .map(|(_, t)| {
                if is_c_abi_indirect(t) {
                    "ptr".to_string()
                } else {
                    llvm_type(t)
                }
            })
            .collect();
        if indirect_ret {
            params.push("ptr".to_string());
        }
        writeln!(
            out,
            "declare {ret_ty} @{}({})",
            ext.link_name,
            params.join(", ")
        )
        .unwrap();
    }
    writeln!(out).unwrap();

    // Emit global string literals
    for (idx, s) in module.strings.iter().enumerate() {
        let bytes = s.as_bytes();
        let escaped = escape_llvm_bytes(bytes);
        writeln!(
            out,
            "@.vstr.{idx} = private unnamed_addr constant [{} x i8] c\"{escaped}\"",
            bytes.len()
        )
        .unwrap();
    }
    if !module.strings.is_empty() {
        writeln!(out).unwrap();
    }

    // Emit all user functions (`extern "C" fn` uses unmangled C symbol; internal VELO uses `@velo_fn_*`)
    let fn_names: HashMap<FuncId, String> = module
        .functions
        .iter()
        .map(|f| {
            let sym = if f.extern_abi.is_some() {
                format!("@{}", f.export_name())
            } else {
                format!("@velo_fn_{}", f.name.replace("::", "__"))
            };
            (f.id, sym)
        })
        .collect();

    // The region has no locks: a host thread could call an exported function (VELO-SPEC-048).
    let uses_region = module.entry.is_some()
        && module.functions.iter().all(|f| f.extern_abi.is_none());
    let mut regions = NativeRegions::new(module, uses_region);
    let mut dec_specs: BTreeSet<(u8, u8, u8, u8)> = BTreeSet::new();
    for func in &module.functions {
        emit_function(module, func, &fn_names, &mut regions, &mut dec_specs, &mut out);
        writeln!(out).unwrap();
    }
    regions.emit_batches(&fn_names, &mut out);
    regions.emit_helpers(&mut out);
    emit_dec_specializations(&dec_specs, &mut out);

    // Emit native C `main() -> i32` wrapper ONLY when the VELO module defines `fn main()`
    // (pure library modules exporting `pub extern "C" fn` link directly into external C/Rust hosts!)
    if let Some(entry_id) = module.entry {
        writeln!(out, "define i32 @main() {{").unwrap();
        writeln!(out, "entry:").unwrap();
        let entry_fn = &module.functions[entry_id.0 as usize];
        let ret_ty = llvm_type(&entry_fn.return_type);
        let sym = &fn_names[&entry_id];
        if uses_region {
            writeln!(out, "  call void @velo_abi_v0_10_region_init()").unwrap();
        }
        match &entry_fn.return_type {
            IrType::Result(_, _) => {
                writeln!(out, "  %res = call {ret_ty} {sym}()").unwrap();
                writeln!(out, "  %tag = extractvalue {ret_ty} %res, 0").unwrap();
                writeln!(out, "  %is_err = icmp ne i32 %tag, 0").unwrap();
                writeln!(out, "  br i1 %is_err, label %fail, label %ok").unwrap();
                writeln!(out, "fail:").unwrap();
                writeln!(out, "  %status = extractvalue {ret_ty} %res, 1").unwrap();
                writeln!(out, "  call void @velo_abi_v0_1_trap(i32 %status)").unwrap();
                writeln!(out, "  unreachable").unwrap();
                writeln!(out, "ok:").unwrap();
                writeln!(out, "  ret i32 0").unwrap();
            }
            IrType::Unit if entry_fn.extern_abi.is_some() => {
                writeln!(out, "  call void {sym}()").unwrap();
                writeln!(out, "  ret i32 0").unwrap();
            }
            _ => {
                writeln!(out, "  %_ignored = call {ret_ty} {sym}()").unwrap();
                writeln!(out, "  ret i32 0").unwrap();
            }
        }
        writeln!(out, "}}").unwrap();
    }

    out
}

/// Returns `true` when an `extern "C"` parameter or return passes via portable pointer (`const T*` / `T* out`)
/// to guarantee identical C99 ABI across `arm64`, `x86_64`, and Windows without struct-register divergence (`VELO-SPEC-019`).
/// Static `Decimal` scale hints per SSA value (VELO-SPEC-039). A hint is speculative: every
/// specialized operation re-checks the runtime scales and falls back to the generic path, so a
/// wrong hint only costs speed, never exactness.
pub(crate) fn dec_scale_hints(func: &IrFunction) -> HashMap<u32, u8> {
    #[derive(Clone, Copy, PartialEq)]
    enum L {
        Known(u8),
        Varies,
    }
    let mut vals: HashMap<u32, u8> = HashMap::new();
    let mut locals: HashMap<u32, L> = HashMap::new();
    let mut borrowed: HashSet<u32> = HashSet::new();
    for bb in &func.blocks {
        for inst in &bb.instructions {
            match &inst.kind {
                InstKind::Borrow { local, .. } | InstKind::BorrowField { local, .. } => {
                    borrowed.insert(local.0);
                }
                _ => {}
            }
        }
    }
    let ints = const_ints(func);
    for _ in 0..16 {
        let mut changed = false;
        for bb in &func.blocks {
            for inst in &bb.instructions {
                let dst = inst.result.0;
                let h = match &inst.kind {
                    InstKind::ConstDecimal(d) => Some(d.into_sign_magnitude().2),
                    // `div_round` / `round` to a constant target scale yield that scale (`Ok`
                    // payload); `unwrap` forwards it. Like every hint, it is re-checked at run time.
                    InstKind::DecDivRound { scale, .. } | InstKind::DecRound { scale, .. } => {
                        match ints.get(&scale.0) {
                            Some(&ts) if (0..=38).contains(&ts) => Some(ts as u8),
                            _ => None,
                        }
                    }
                    InstKind::ResultUnwrap(v) => vals.get(&v.0).copied(),
                    InstKind::DecAdd(l, r) | InstKind::DecSub(l, r) => {
                        match (vals.get(&l.0), vals.get(&r.0)) {
                            (Some(a), Some(b)) if a.abs_diff(*b) <= 18 => Some(*a.max(b)),
                            _ => None,
                        }
                    }
                    InstKind::DecMul(l, r) => match (vals.get(&l.0), vals.get(&r.0)) {
                        (Some(a), Some(b)) if (*a as u16 + *b as u16) <= 38 => Some(a + b),
                        _ => None,
                    },
                    InstKind::DecNeg(v) => vals.get(&v.0).copied(),
                    InstKind::LocalGet(lid) if !borrowed.contains(&lid.0) => match locals.get(&lid.0) {
                        Some(L::Known(s)) => Some(*s),
                        _ => None,
                    },
                    InstKind::LocalSet(lid, v) => {
                        let incoming = match vals.get(&v.0) {
                            Some(s) => L::Known(*s),
                            None => L::Varies,
                        };
                        let next = match locals.get(&lid.0) {
                            None => incoming,
                            Some(L::Known(s)) if incoming == L::Known(*s) => L::Known(*s),
                            _ => L::Varies,
                        };
                        if locals.get(&lid.0) != Some(&next) {
                            locals.insert(lid.0, next);
                            changed = true;
                        }
                        None
                    }
                    _ => None,
                };
                match h {
                    Some(s) => {
                        if vals.get(&dst) != Some(&s) {
                            vals.insert(dst, s);
                            changed = true;
                        }
                    }
                    None => {
                        if vals.remove(&dst).is_some() {
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            return vals;
        }
    }
    // No fixpoint within the budget: give up on hints for this function (always sound).
    HashMap::new()
}

/// `ConstInt` values of a function (target scales and rounding modes of `div_round`).
pub(crate) fn const_ints(func: &IrFunction) -> HashMap<u32, i64> {
    let mut ints = HashMap::new();
    for bb in &func.blocks {
        for inst in &bb.instructions {
            if let InstKind::ConstInt(v) = inst.kind {
                ints.insert(inst.result.0, v);
            }
        }
    }
    ints
}

/// Spec-set tag for `div_round` specializations (`(tag, scale_a, scale_b, target_scale)`).
const DEC_SPEC_DIV_ROUND: u8 = 3;

/// Picks `@velo_dec_div_round_k{SA}_{SB}_{TS}` when both operand scales are hinted, the target
/// scale is a constant and the scale shift is at most 18 digits (constant factors).
fn dec_div_round_spec_callee(
    l: u32,
    r: u32,
    ts: Option<i64>,
    hints: &HashMap<u32, u8>,
    specs: &mut BTreeSet<(u8, u8, u8, u8)>,
) -> Option<String> {
    let (sa, sb) = (*hints.get(&l)?, *hints.get(&r)?);
    let ts = ts.filter(|t| (0..=38).contains(t))? as u8;
    let shift = ts as i32 + sb as i32 - sa as i32;
    if shift.abs() > 18 {
        return None;
    }
    specs.insert((DEC_SPEC_DIV_ROUND, sa, sb, ts));
    Some(format!("velo_dec_div_round_k{sa}_{sb}_{ts}"))
}

/// `div_round` with constant scale factors: guards on `hi == 0`, a non-zero divisor and the
/// exact runtime scales, then shares the rounding tail of `@velo_dec_div_round_fast` (a constant
/// divisor lets LLVM replace the division with multiplications). Other inputs take the general
/// path, so results are unchanged.
fn emit_div_round_specialization(sa: u8, sb: u8, ts: u8, out: &mut String) {
    let shift = ts as i32 + sb as i32 - sa as i32;
    let (na, nb) = if shift >= 0 {
        (10u64.pow(shift as u32), 1u64)
    } else {
        (1u64, 10u64.pow((-shift) as u32))
    };
    let start = DEC_FAST_PATHS_LL
        .find("  %nden = or i128 %num, %den
")
        .expect("div_round fast-path tail");
    let end = DEC_FAST_PATHS_LL[start..]
        .find("slow:
")
        .map(|e| start + e)
        .expect("div_round slow label");
    let tail = &DEC_FAST_PATHS_LL[start..end];
    writeln!(out, "define internal void @velo_dec_div_round_k{sa}_{sb}_{ts}(ptr %a, ptr %b, i32 %mode, ptr %o) alwaysinline {{").unwrap();
    out.push_str("entry:
");
    out.push_str("  %alo = load i64, ptr %a
  %ahip = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 1
  %ahi = load i64, ptr %ahip
");
    out.push_str("  %ascp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 2
  %asc = load i32, ptr %ascp
");
    out.push_str("  %angp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 3
  %ang = load i32, ptr %angp
");
    out.push_str("  %blo = load i64, ptr %b
  %bhip = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 1
  %bhi = load i64, ptr %bhip
");
    out.push_str("  %bscp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 2
  %bsc = load i32, ptr %bscp
");
    out.push_str("  %bngp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 3
  %bng = load i32, ptr %bngp
");
    out.push_str("  %hor = or i64 %ahi, %bhi
  %hz = icmp eq i64 %hor, 0
  %bnz = icmp ne i64 %blo, 0
");
    writeln!(out, "  %sae = icmp eq i32 %asc, {sa}
  %sbe = icmp eq i32 %bsc, {sb}").unwrap();
    out.push_str("  %c0 = and i1 %hz, %bnz
  %c1 = and i1 %c0, %sae
  %c = and i1 %c1, %sbe
");
    out.push_str("  br i1 %c, label %fast, label %gen
gen:
");
    writeln!(out, "  call void @velo_dec_div_round_fast(ptr %a, ptr %b, i32 {ts}, i32 %mode, ptr %o)
  ret void").unwrap();
    out.push_str("fast:
");
    writeln!(out, "  %ts = add i32 0, {ts}").unwrap();
    out.push_str("  %a128 = zext i64 %alo to i128
  %b128 = zext i64 %blo to i128
");
    writeln!(out, "  %num = mul nuw i128 %a128, {na}
  %den = mul nuw i128 %b128, {nb}").unwrap();
    out.push_str(tail);
    out.push_str("}
");
}

/// Picks the scale-specialized helper for a `Decimal` binary op (0 add, 1 sub, 2 mul).
fn dec_spec_callee(
    op: u8,
    l: u32,
    r: u32,
    hints: &HashMap<u32, u8>,
    specs: &mut BTreeSet<(u8, u8, u8, u8)>,
) -> Option<String> {
    let (sa, sb) = (*hints.get(&l)?, *hints.get(&r)?);
    // Same limits as the generic fast path: beyond them the scale factor overflows `u64`, or the
    // product needs the engine to normalize its scale.
    let fits = if op == 2 { sa as u16 + sb as u16 <= 38 } else { sa.abs_diff(sb) <= 18 };
    if !fits {
        return None;
    }
    specs.insert((op, sa, sb, 0));
    let name = ["add", "sub", "mul"][op as usize];
    Some(format!("velo_dec_{name}_k{sa}_{sb}"))
}

/// Emits the scale-specialized helpers requested by [`dec_spec_callee`]. Each guards on
/// `hi == 0`, non-negative operands and the exact runtime scales, computing with constant
/// scale factors; any other input goes to the generic (still exact) path.
fn emit_dec_specializations(specs: &BTreeSet<(u8, u8, u8, u8)>, out: &mut String) {
    let mut generic_needed = [false; 3];
    for &(op, sa, sb, ts) in specs {
        if op == DEC_SPEC_DIV_ROUND {
            emit_div_round_specialization(sa, sb, ts, out);
            continue;
        }
        generic_needed[op as usize] = true;
        let name = ["add", "sub", "mul"][op as usize];
        let rs: u32 = if op == 2 { sa as u32 + sb as u32 } else { sa.max(sb) as u32 };
        let (fa, fb): (u64, u64) = if op == 2 {
            (1, 1)
        } else {
            (10u64.pow(rs - sa as u32), 10u64.pow(rs - sb as u32))
        };
        writeln!(out, "define internal void @velo_dec_{name}_k{sa}_{sb}(ptr %a, ptr %b, ptr %o) alwaysinline {{").unwrap();
        out.push_str("entry:\n");
        out.push_str("  %alo = load i64, ptr %a\n  %ahip = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 1\n  %ahi = load i64, ptr %ahip\n");
        out.push_str("  %ascp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 2\n  %asc = load i32, ptr %ascp\n");
        out.push_str("  %angp = getelementptr inbounds %VeloDec, ptr %a, i32 0, i32 3\n  %ang = load i32, ptr %angp\n");
        out.push_str("  %blo = load i64, ptr %b\n  %bhip = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 1\n  %bhi = load i64, ptr %bhip\n");
        out.push_str("  %bscp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 2\n  %bsc = load i32, ptr %bscp\n");
        out.push_str("  %bngp = getelementptr inbounds %VeloDec, ptr %b, i32 0, i32 3\n  %bng = load i32, ptr %bngp\n");
        out.push_str("  %hor = or i64 %ahi, %bhi\n  %hz = icmp eq i64 %hor, 0\n");
        writeln!(out, "  %sae = icmp eq i32 %asc, {sa}\n  %sbe = icmp eq i32 %bsc, {sb}").unwrap();
        out.push_str("  %ngo = or i32 %ang, %bng\n  %pz = icmp eq i32 %ngo, 0\n");
        out.push_str("  %c0 = and i1 %hz, %sae\n  %c1 = and i1 %c0, %sbe\n  %c2 = and i1 %c1, %pz\n");
        if op == 2 {
            out.push_str("  %lor = or i64 %alo, %blo\n  %lok = icmp sge i64 %lor, 0\n  %c = and i1 %c2, %lok\n");
        } else {
            out.push_str("  %c = and i1 %c2, true\n");
        }
        out.push_str("  br i1 %c, label %fast, label %gen\nfast:\n");
        out.push_str("  %am0 = zext i64 %alo to i128\n  %bm0 = zext i64 %blo to i128\n");
        writeln!(out, "  %am = mul nuw i128 %am0, {fa}\n  %bm = mul nuw i128 %bm0, {fb}").unwrap();
        match op {
            0 => out.push_str("  %res = add nuw i128 %am, %bm\n  br label %done\n"),
            1 => out.push_str("  %ge = icmp uge i128 %am, %bm\n  %res = sub nuw i128 %am, %bm\n  br i1 %ge, label %done, label %gen\n"),
            _ => out.push_str("  %res = mul nuw i128 %am, %bm\n  br label %done\n"),
        }
        out.push_str("done:\n  %rlo = trunc i128 %res to i64\n  %rsh = lshr i128 %res, 64\n  %rhi = trunc i128 %rsh to i64\n");
        out.push_str("  store i64 %rlo, ptr %o\n  %ohip = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 1\n  store i64 %rhi, ptr %ohip\n");
        writeln!(out, "  %oscp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 2\n  store i32 {rs}, ptr %oscp").unwrap();
        out.push_str("  %ongp = getelementptr inbounds %VeloDec, ptr %o, i32 0, i32 3\n  store i32 0, ptr %ongp\n  ret void\n");
        out.push_str("gen:\n  %va = load %VeloDec, ptr %a\n  %vb = load %VeloDec, ptr %b\n");
        writeln!(out, "  %vo = call %VeloDec @velo_dec_{name}_val(%VeloDec %va, %VeloDec %vb)\n  store %VeloDec %vo, ptr %o\n  ret void\n}}").unwrap();
    }
    for (op, needed) in generic_needed.iter().enumerate() {
        if !needed {
            continue;
        }
        let name = ["add", "sub", "mul"][op];
        writeln!(
            out,
            "define internal %VeloDec @velo_dec_{name}_val(%VeloDec %va, %VeloDec %vb) noinline {{\nentry:\n  %ta = alloca %VeloDec, align 16\n  %tb = alloca %VeloDec, align 16\n  %to = alloca %VeloDec, align 16\n  store %VeloDec %va, ptr %ta\n  store %VeloDec %vb, ptr %tb\n  call void @velo_dec_{name}_fast(ptr %ta, ptr %tb, ptr %to)\n  %vo = load %VeloDec, ptr %to\n  ret %VeloDec %vo\n}}"
        )
        .unwrap();
    }
}

fn is_c_abi_indirect(ty: &IrType) -> bool {
    matches!(ty, IrType::Decimal | IrType::Struct(_))
}

fn is_dec_like_type(ty: &IrType) -> bool {
    match ty {
        IrType::Decimal | IrType::DecimalFixed { .. } | IrType::Money(_) | IrType::Rate { .. } => {
            true
        }
        IrType::Ref { inner, .. } => is_dec_like_type(inner),
        _ => false,
    }
}

pub(crate) fn llvm_type(ty: &IrType) -> String {
    match ty {
        IrType::Unit
        | IrType::Bool
        | IrType::RoundingMode
        | IrType::DecimalError
        | IrType::Error => "i32".to_string(),
        IrType::I8 | IrType::U8 => "i8".to_string(),
        IrType::I16 | IrType::U16 => "i16".to_string(),
        IrType::I32 | IrType::U32 => "i32".to_string(),
        IrType::I64 | IrType::U64 => "i64".to_string(),
        IrType::F64 => "double".to_string(),
        IrType::String => "%VeloStr".to_string(),
        IrType::Slice(_) | IrType::MutSlice(_) => "%VeloSlice".to_string(),
        IrType::Fn { .. } => "%VeloFn".to_string(),
        IrType::DynamicMoney => "%VeloDynMoney".to_string(),
        IrType::Vec(_)
        | IrType::Box(_)
        | IrType::RawPtr { .. }
        | IrType::Arena
        | IrType::HashMap(_, _)
        | IrType::CancelToken
        | IrType::OpaquePtr => "ptr".to_string(),
        IrType::Decimal | IrType::DecimalFixed { .. } | IrType::Money(_) | IrType::Rate { .. } => {
            "%VeloDec".to_string()
        }
        IrType::Struct(sid) => format!("%VeloStruct_{}", sid.0),
        IrType::Enum(eid) => format!("%VeloEnum_{}", eid.0),
        IrType::Option(inner) => format!("{{ i32, {} }}", llvm_type(inner)),
        IrType::Tuple(elems) => {
            if elems.is_empty() {
                "i32".to_string()
            } else {
                let inner: Vec<String> = elems.iter().map(llvm_type).collect();
                format!("{{ {} }}", inner.join(", "))
            }
        }
        IrType::Result(ok, _) => {
            if is_dec_like_type(ok) {
                "%VeloDecRes".to_string()
            } else {
                format!("{{ i32, i32, {} }}", llvm_type(ok))
            }
        }
        IrType::Ref { inner, .. } => {
            if inner.is_aggregate() {
                "ptr".to_string()
            } else {
                llvm_type(inner)
            }
        }
    }
}

fn llvm_align_up(off: usize, align: usize) -> usize {
    if align <= 1 {
        off
    } else {
        (off + align - 1) & !(align - 1)
    }
}

/// Conservative exact 64-bit ABI `(size, align)` of an LLVM IR type for enum payload sizing.
pub(crate) fn llvm_type_size_align(module: &IrModule, ty: &IrType) -> (usize, usize) {
    match ty {
        IrType::I8 | IrType::U8 => (1, 1),
        IrType::I16 | IrType::U16 => (2, 2),
        IrType::I32
        | IrType::U32
        | IrType::Unit
        | IrType::Bool
        | IrType::RoundingMode
        | IrType::DecimalError
        | IrType::Error => (4, 4),
        IrType::I64
        | IrType::U64
        | IrType::F64
        | IrType::Vec(_)
        | IrType::Box(_)
        | IrType::RawPtr { .. }
        | IrType::Arena
        | IrType::HashMap(_, _)
        | IrType::CancelToken
        | IrType::OpaquePtr => (8, 8),
        IrType::String | IrType::Slice(_) | IrType::MutSlice(_) | IrType::Fn { .. } => (16, 8),
        IrType::DynamicMoney => (40, 8),
        IrType::Decimal | IrType::DecimalFixed { .. } | IrType::Money(_) | IrType::Rate { .. } => {
            (24, 8)
        }
        IrType::Ref { inner, .. } => {
            if inner.is_aggregate() {
                (8, 8)
            } else {
                llvm_type_size_align(module, inner)
            }
        }
        IrType::Option(inner) => {
            let (isz, ial) = llvm_type_size_align(module, inner);
            let max_al = ial.max(4);
            let off = llvm_align_up(4, ial) + isz;
            (llvm_align_up(off, max_al), max_al)
        }
        IrType::Result(ok, _) => {
            let (osz, oal) = llvm_type_size_align(module, ok);
            let max_al = oal.max(4);
            let off = llvm_align_up(8, oal) + osz;
            (llvm_align_up(off, max_al), max_al)
        }
        IrType::Struct(sid) => {
            let Some(def) = module.structs.get(sid.0 as usize) else {
                return (1, 1);
            };
            if def.fields.is_empty() {
                return (1, 1);
            }
            let mut off = 0usize;
            let mut max_al = 1usize;
            for (_, fty) in &def.fields {
                let (sz, al) = llvm_type_size_align(module, fty);
                off = llvm_align_up(off, al) + sz;
                max_al = max_al.max(al);
            }
            (llvm_align_up(off, max_al), max_al)
        }
        IrType::Tuple(elems) => {
            if elems.is_empty() {
                return (4, 4);
            }
            let mut off = 0usize;
            let mut max_al = 1usize;
            for fty in elems {
                let (sz, al) = llvm_type_size_align(module, fty);
                off = llvm_align_up(off, al) + sz;
                max_al = max_al.max(al);
            }
            (llvm_align_up(off, max_al), max_al)
        }
        IrType::Enum(eid) => {
            let words = llvm_enum_payload_words(module, *eid);
            if words == 0 {
                (4, 4)
            } else {
                (8 + words * 8, 8)
            }
        }
    }
}

fn llvm_enum_payload_words(module: &IrModule, eid: velo_ir::EnumId) -> usize {
    let Some(def) = module.enums.get(eid.0 as usize) else {
        return 0;
    };
    let mut max_payload_bytes = 0usize;
    for v in &def.variants {
        if v.fields.is_empty() {
            continue;
        }
        let mut off = 8usize; // payload always starts at byte 8 (`{ i32, i32, ... }`)
        let mut max_al = 8usize;
        for fty in &v.fields {
            let (sz, al) = llvm_type_size_align(module, fty);
            off = llvm_align_up(off, al) + sz;
            max_al = max_al.max(al);
        }
        let total = llvm_align_up(off, max_al);
        max_payload_bytes = max_payload_bytes.max(total - 8);
    }
    max_payload_bytes.div_ceil(8)
}

/// Moves the stack slots of temporaries to the start of the function. In a loop, each iteration
/// would take more stack.
fn hoist_allocas(out: &mut String, entry_end: usize) {
    let is_slot = |l: &&str| l.starts_with("  %t") && l.contains(" = alloca ");
    if !out[entry_end..].lines().any(|l| is_slot(&l)) {
        return;
    }
    let body = out.split_off(entry_end);
    for keep in [true, false] {
        for l in body.lines().filter(|l| is_slot(l) == keep) {
            out.push_str(l);
            out.push('\n');
        }
    }
}

/// Calls the runtime function of `op`: each argument as in C, then where to leave the result. It
/// returns the status.
fn emit_sys(
    op: SysOp,
    args: &[ValueId],
    ty: &IrType,
    dst: u32,
    val_types: &HashMap<ValueId, IrType>,
    out: &mut String,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let dst_ty = llvm_type(ty);
    let name = match op {
        // Both are a pointer and a length.
        SysOp::StrBytes => {
            let t = next_tmp();
            writeln!(out, "  %t{t} = load {dst_ty}, ptr %val_{}", args[0].0).unwrap();
            writeln!(out, "  store {dst_ty} %t{t}, ptr %val_{dst}").unwrap();
            return;
        }
        SysOp::StrAdopt => "str_adopt",
        SysOp::BytesAppend => "bytes_append",
        SysOp::BytesZero => "bytes_zero",
        SysOp::BytesClear => "bytes_clear",
        SysOp::BytesFind => "bytes_find",
        SysOp::FsOpenRead => "fs_open_read",
        SysOp::FsOpenWrite => "fs_open_write",
        SysOp::FsRead => "fs_read",
        SysOp::FsWrite => "fs_write",
        SysOp::FsClose => "fs_close",
        SysOp::IoWrite => "io_write",
    };
    let mut passed = vec![];
    for a in args {
        let (v, t) = (next_tmp(), llvm_type(&val_types[a]));
        writeln!(out, "  %t{v} = load {t}, ptr %val_{}", a.0).unwrap();
        if matches!(val_types[a], IrType::String | IrType::Slice(_) | IrType::MutSlice(_)) {
            let [p, n] = [(); 2].map(|()| next_tmp());
            writeln!(out, "  %t{p} = extractvalue {t} %t{v}, 0").unwrap();
            writeln!(out, "  %t{n} = extractvalue {t} %t{v}, 1").unwrap();
            passed.push(format!("ptr %t{p}, i64 %t{n}"));
        } else {
            let ext = if val_types[a] == IrType::U8 { " zeroext" } else { "" };
            passed.push(format!("{t}{ext} %t{v}"));
        }
    }
    let payload = match ty {
        IrType::Result(ok, _) if **ok != IrType::Unit => Some((next_tmp(), llvm_type(ok))),
        _ => None,
    };
    if let Some((slot, t)) = &payload {
        writeln!(out, "  %t{slot} = alloca {t}\n  store {t} zeroinitializer, ptr %t{slot}").unwrap();
        passed.push(format!("ptr %t{slot}"));
    }
    let st = next_tmp();
    let passed = passed.join(", ");
    if !matches!(ty, IrType::Result(..) | IrType::Unit) {
        writeln!(out, "  %t{st} = call {dst_ty} @velo_abi_v0_10_{name}({passed})").unwrap();
        writeln!(out, "  store {dst_ty} %t{st}, ptr %val_{dst}").unwrap();
        return;
    }
    writeln!(out, "  %t{st} = call i32 @velo_abi_v0_10_{name}({passed})").unwrap();
    if *ty == IrType::Unit {
        writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
        return;
    }
    let [failed, tag, r1, mut r] = [(); 4].map(|()| next_tmp());
    writeln!(
        out,
        "  %t{failed} = icmp ne i32 %t{st}, 0
  %t{tag} = zext i1 %t{failed} to i32
  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0
  %t{r} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1"
    )
    .unwrap();
    if let Some((slot, t)) = payload {
        let [v, full] = [(); 2].map(|()| next_tmp());
        writeln!(out, "  %t{v} = load {t}, ptr %t{slot}").unwrap();
        writeln!(out, "  %t{full} = insertvalue {dst_ty} %t{r}, {t} %t{v}, 2").unwrap();
        r = full;
    }
    writeln!(out, "  store {dst_ty} %t{r}, ptr %val_{dst}").unwrap();
}

/// Size of the elements of a `Vec`, given by value or by reference.
fn vec_elem_size(module: &IrModule, ty: &IrType) -> usize {
    match ty {
        IrType::Ref { inner, .. } => vec_elem_size(module, inner),
        IrType::Vec(elem) => llvm_type_size_align(module, elem).0,
        other => unreachable!("not a Vec: {other:?}"),
    }
}

/// Stores a reference to the element at `%t{ep}`: aggregates are referenced by address, any other
/// value (a `Vec` is a handle) by itself.
fn store_element_ref(
    out: &mut String,
    ref_ty: &IrType,
    dst: u32,
    ep: u32,
    next_tmp: &mut impl FnMut() -> u32,
    dst_ty: &str,
) {
    if matches!(ref_ty, IrType::Ref { inner, .. } if inner.is_aggregate()) {
        writeln!(out, "  store ptr %t{ep}, ptr %val_{dst}").unwrap();
    } else {
        let v = next_tmp();
        writeln!(out, "  %t{v} = load {dst_ty}, ptr %t{ep}").unwrap();
        writeln!(out, "  store {dst_ty} %t{v}, ptr %val_{dst}").unwrap();
    }
}

fn emit_function(
    module: &IrModule,
    func: &IrFunction,
    fn_names: &HashMap<FuncId, String>,
    regions: &mut NativeRegions<'_>,
    dec_specs: &mut BTreeSet<(u8, u8, u8, u8)>,
    out: &mut String,
) {
    let scale_hints = dec_scale_hints(func);
    let div_ints = const_ints(func);
    let is_extern = func.extern_abi.is_some();
    let plan = if is_extern { None } else { unbox_plan(func, &scale_hints) };
    let is_indirect_extern_ret = is_extern && is_c_abi_indirect(&func.return_type);
    let is_void_extern = is_extern && (func.return_type == IrType::Unit || is_indirect_extern_ret);
    let val_ret_ty = llvm_type(&func.return_type);
    let sig_ret_ty = if is_void_extern {
        "void".to_string()
    } else {
        val_ret_ty.clone()
    };
    write!(out, "define {sig_ret_ty} {}(", fn_names[&func.id]).unwrap();
    for (i, (_, ty)) in func.params.iter().enumerate() {
        if i > 0 {
            write!(out, ", ").unwrap();
        }
        if is_extern && is_c_abi_indirect(ty) {
            write!(out, "ptr %arg_{i}").unwrap();
        } else {
            write!(out, "{} %arg_{i}", llvm_type(ty)).unwrap();
        }
    }
    if is_indirect_extern_ret {
        if !func.params.is_empty() {
            write!(out, ", ").unwrap();
        }
        write!(out, "ptr %out_ret").unwrap();
    }
    writeln!(out, ") {{").unwrap();
    writeln!(out, "entry:").unwrap();

    // Stack-allocate all IR locals and SSA ValueId slots (promoted to registers by LLVM mem2reg!)
    for loc in &func.locals {
        writeln!(out, "  %loc_{} = alloca {}", loc.id.0, llvm_type(&loc.ty)).unwrap();
    }

    let mut val_types: HashMap<ValueId, IrType> = HashMap::new();
    let mut nonzero_ints: HashSet<ValueId> = HashSet::new();
    for bb in &func.blocks {
        for inst in &bb.instructions {
            writeln!(out, "  %val_{} = alloca {}", inst.result.0, llvm_type(&inst.ty)).unwrap();
            val_types.insert(inst.result, inst.ty.clone());
            if let InstKind::ConstInt(v) = inst.kind
                && v != 0
            {
                nonzero_ints.insert(inst.result);
            }
        }
    }

    if let Some(pl) = &plan {
        // In order, so that the same program always compiles to the same code.
        for v in pl.vals.iter().collect::<BTreeSet<_>>() {
            writeln!(out, "  %uv_{} = alloca i128", v).unwrap();
        }
        for l in pl.locals.keys().collect::<BTreeSet<_>>() {
            writeln!(out, "  %ul_{} = alloca i128", l).unwrap();
        }
        writeln!(out, "  %deopt_at = alloca i32").unwrap();
    }

    let entry_end = out.len();
    regions.emit_slots(func, out);
    writeln!(out, "  br label %bb0").unwrap();

    let mut tmp_counter: u32 = 0;
    let mut next_tmp = || {
        let id = tmp_counter;
        tmp_counter += 1;
        id
    };

    // With an unboxing plan the body is emitted twice: the specialized copy (`bb*`, entered
    // first) keeps hinted `Decimal` values as scaled `i128`, and the generic copy (`gbb*`) is
    // the usual code, entered only through `deopt` (VELO-SPEC-039 §2.5).
    let passes: &[bool] = if plan.is_some() { &[true, false] } else { &[false] };
    for &spec in passes {
    let pfx = if plan.is_some() && !spec { "gbb" } else { "bb" };
    for bb in &func.blocks {
        let mut next_call = None;
        writeln!(out, "{pfx}{}:", bb.id.0).unwrap();
        for inst in &bb.instructions {
            let dst = inst.result.0;
            let dst_ty = llvm_type(&inst.ty);
            if let Some(pl) = &plan {
                if spec {
                    if emit_unboxed_inst(pl, &scale_hints, inst, out, &mut next_tmp) {
                        continue;
                    }
                } else if pl.sites.contains(&dst) {
                    writeln!(out, "  br label %g_r{dst}\ng_r{dst}:").unwrap();
                }
            }
            let inst_start = out.len();
            match &inst.kind {
                InstKind::ConstUnit => {
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::ConstBool(v) => {
                    writeln!(
                        out,
                        "  store i32 {}, ptr %val_{dst}",
                        if *v { 1 } else { 0 }
                    )
                    .unwrap();
                }
                InstKind::ConstInt(v) => {
                    let val_str = match inst.ty {
                        IrType::I8 => format!("{}", *v as i8),
                        IrType::I16 => format!("{}", *v as i16),
                        IrType::I32 => format!("{}", *v as i32),
                        IrType::I64 => format!("{v}"),
                        IrType::U8 => format!("{}", *v as u8),
                        IrType::U16 => format!("{}", *v as u16),
                        IrType::U32 => format!("{}", *v as u32),
                        IrType::U64 => format!("{}", *v as u64),
                        _ => format!("{v}"),
                    };
                    writeln!(out, "  store {dst_ty} {val_str}, ptr %val_{dst}").unwrap();
                }
                InstKind::ConstFloat64(bits) => {
                    let f = f64::from_bits(*bits);
                    writeln!(out, "  store double 0x{:016X}, ptr %val_{dst}", f.to_bits()).unwrap();
                }
                InstKind::ConstDecimal(d) => {
                    let (neg, mag, scale) = d.into_sign_magnitude();
                    let lo = mag as u64 as i64;
                    let hi = (mag >> 64) as u64 as i64;
                    let neg_i = if neg { 1 } else { 0 };
                    writeln!(
                        out,
                        "  store %VeloDec {{ i64 {lo}, i64 {hi}, i32 {scale}, i32 {neg_i} }}, ptr %val_{dst}"
                    )
                    .unwrap();
                }
                InstKind::ConstString(sid) => {
                    let len = module.strings[sid.0 as usize].len();
                    let t = next_tmp();
                    writeln!(
                        out,
                        "  %t{t} = insertvalue %VeloStr {{ ptr @.vstr.{}, i64 0 }}, i64 {len}, 1",
                        sid.0
                    )
                    .unwrap();
                    writeln!(out, "  store %VeloStr %t{t}, ptr %val_{dst}").unwrap();
                }
                InstKind::ConstRoundingMode(m) => {
                    writeln!(out, "  store i32 {}, ptr %val_{dst}", *m as i32).unwrap();
                }
                InstKind::ConstError(code) => {
                    writeln!(out, "  store i32 {code}, ptr %val_{dst}").unwrap();
                }
                InstKind::ParamGet(idx) => {
                    if is_extern && is_c_abi_indirect(&inst.ty) {
                        let t = next_tmp();
                        writeln!(out, "  %t{t} = load {dst_ty}, ptr %arg_{idx}").unwrap();
                        writeln!(out, "  store {dst_ty} %t{t}, ptr %val_{dst}").unwrap();
                    } else {
                        writeln!(out, "  store {dst_ty} %arg_{idx}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::LocalGet(lid) => {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load {dst_ty}, ptr %loc_{}", lid.0).unwrap();
                    writeln!(out, "  store {dst_ty} %t{t}, ptr %val_{dst}").unwrap();
                }
                InstKind::Deref(v) => {
                    if inst.ty.is_aggregate() {
                        let tp = next_tmp();
                        let tv = next_tmp();
                        writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", v.0).unwrap();
                        writeln!(out, "  %t{tv} = load {dst_ty}, ptr %t{tp}").unwrap();
                        writeln!(out, "  store {dst_ty} %t{tv}, ptr %val_{dst}").unwrap();
                    } else {
                        let tv = next_tmp();
                        writeln!(out, "  %t{tv} = load {dst_ty}, ptr %val_{}", v.0).unwrap();
                        writeln!(out, "  store {dst_ty} %t{tv}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::Borrow { local: lid, .. } => {
                    let is_agg_ref = matches!(&inst.ty, IrType::Ref { inner, .. } if inner.is_aggregate());
                    if is_agg_ref {
                        if matches!(func.locals[lid.0 as usize].ty, IrType::Ref { .. }) {
                            let t = next_tmp();
                            writeln!(out, "  %t{t} = load ptr, ptr %loc_{}", lid.0).unwrap();
                            writeln!(out, "  store ptr %t{t}, ptr %val_{dst}").unwrap();
                        } else {
                            writeln!(out, "  store ptr %loc_{}, ptr %val_{dst}", lid.0).unwrap();
                        }
                    } else {
                        let t = next_tmp();
                        writeln!(out, "  %t{t} = load {dst_ty}, ptr %loc_{}", lid.0).unwrap();
                        writeln!(out, "  store {dst_ty} %t{t}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::BorrowField { local: lid, path, .. } => {
                    let loc_ty = &func.locals[lid.0 as usize].ty;
                    let (base_ptr, root_agg_ty) = match loc_ty {
                        IrType::Ref { inner, .. } => {
                            let tp = next_tmp();
                            writeln!(out, "  %t{tp} = load ptr, ptr %loc_{}", lid.0).unwrap();
                            (format!("%t{tp}"), llvm_type(inner))
                        }
                        other => (format!("%loc_{}", lid.0), llvm_type(other)),
                    };
                    let fp = next_tmp();
                    write!(out, "  %t{fp} = getelementptr {root_agg_ty}, ptr {base_ptr}, i32 0").unwrap();
                    for idx in path {
                        write!(out, ", i32 {idx}").unwrap();
                    }
                    writeln!(out).unwrap();
                    let is_agg_ref = matches!(&inst.ty, IrType::Ref { inner, .. } if inner.is_aggregate());
                    if is_agg_ref {
                        writeln!(out, "  store ptr %t{fp}, ptr %val_{dst}").unwrap();
                    } else {
                        let fv = next_tmp();
                        writeln!(out, "  %t{fv} = load {dst_ty}, ptr %t{fp}").unwrap();
                        writeln!(out, "  store {dst_ty} %t{fv}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::StructNew { fields, .. } | InstKind::TupleNew(fields) => {
                    if fields.is_empty() {
                        writeln!(out, "  store {dst_ty} zeroinitializer, ptr %val_{dst}").unwrap();
                    } else {
                        let mut cur_val = "zeroinitializer".to_string();
                        for (i, fv) in fields.iter().enumerate() {
                            let fty = llvm_type(&val_types[fv]);
                            let tl = next_tmp();
                            let ti = next_tmp();
                            writeln!(out, "  %t{tl} = load {fty}, ptr %val_{}", fv.0).unwrap();
                            writeln!(
                                out,
                                "  %t{ti} = insertvalue {dst_ty} {cur_val}, {fty} %t{tl}, {i}"
                            )
                            .unwrap();
                            cur_val = format!("%t{ti}");
                        }
                        writeln!(out, "  store {dst_ty} {cur_val}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::FieldGet { base, field_index } => {
                    let bty = &val_types[base];
                    let (base_ptr, agg_ty) = match bty {
                        IrType::Ref { inner, .. } if inner.is_aggregate() => {
                            let tp = next_tmp();
                            writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", base.0).unwrap();
                            (format!("%t{tp}"), llvm_type(inner))
                        }
                        other => (format!("%val_{}", base.0), llvm_type(other)),
                    };
                    let fp = next_tmp();
                    let fv = next_tmp();
                    writeln!(
                        out,
                        "  %t{fp} = getelementptr {agg_ty}, ptr {base_ptr}, i32 0, i32 {field_index}"
                    )
                    .unwrap();
                    writeln!(out, "  %t{fv} = load {dst_ty}, ptr %t{fp}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{fv}, ptr %val_{dst}").unwrap();
                }
                InstKind::FieldSet { local: lid, path, value } => {
                    let loc_ty = &func.locals[lid.0 as usize].ty;
                    let (base_ptr, root_agg_ty) = match loc_ty {
                        IrType::Ref { inner, .. } => {
                            let tp = next_tmp();
                            writeln!(out, "  %t{tp} = load ptr, ptr %loc_{}", lid.0).unwrap();
                            (format!("%t{tp}"), llvm_type(inner))
                        }
                        other => (format!("%loc_{}", lid.0), llvm_type(other)),
                    };
                    let fp = next_tmp();
                    write!(out, "  %t{fp} = getelementptr {root_agg_ty}, ptr {base_ptr}, i32 0").unwrap();
                    for idx in path {
                        write!(out, ", i32 {idx}").unwrap();
                    }
                    writeln!(out).unwrap();
                    let vty = llvm_type(&val_types[value]);
                    let tv = next_tmp();
                    writeln!(out, "  %t{tv} = load {vty}, ptr %val_{}", value.0).unwrap();
                    writeln!(out, "  store {vty} %t{tv}, ptr %t{fp}").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::LocalSet(lid, val) => {
                    let vty = llvm_type(&val_types[val]);
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load {vty}, ptr %val_{}", val.0).unwrap();
                    writeln!(out, "  store {vty} %t{t}, ptr %loc_{}", lid.0).unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }

                // Fixed-width integer arithmetic (checked overflow, bitwise, wrapping, rotates, casts)
                InstKind::IntAdd(l, r) => emit_checked_int_bin(
                    out,
                    &inst.ty,
                    "add",
                    l.0,
                    r.0,
                    dst,
                    &mut next_tmp,
                ),
                InstKind::IntSub(l, r) => emit_checked_int_bin(
                    out,
                    &inst.ty,
                    "sub",
                    l.0,
                    r.0,
                    dst,
                    &mut next_tmp,
                ),
                InstKind::IntMul(l, r) => emit_checked_int_bin(
                    out,
                    &inst.ty,
                    "mul",
                    l.0,
                    r.0,
                    dst,
                    &mut next_tmp,
                ),
                InstKind::IntDiv(l, r) => {
                    emit_checked_div_rem(
                        out,
                        &inst.ty,
                        false,
                        l.0,
                        r.0,
                        dst,
                        nonzero_ints.contains(r),
                        &mut next_tmp,
                    );
                }
                InstKind::IntRem(l, r) => {
                    emit_checked_div_rem(
                        out,
                        &inst.ty,
                        true,
                        l.0,
                        r.0,
                        dst,
                        nonzero_ints.contains(r),
                        &mut next_tmp,
                    );
                }
                InstKind::IntNeg(v) => {
                    let ity = llvm_type(&inst.ty);
                    let tv = next_tmp();
                    let pair = next_tmp();
                    let res = next_tmp();
                    let ovf = next_tmp();
                    let lbl = next_tmp();
                    writeln!(out, "  %t{tv} = load {ity}, ptr %val_{}", v.0).unwrap();
                    writeln!(
                        out,
                        "  %t{pair} = call {{ {ity}, i1 }} @llvm.ssub.with.overflow.{ity}({ity} 0, {ity} %t{tv})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{res} = extractvalue {{ {ity}, i1 }} %t{pair}, 0").unwrap();
                    writeln!(out, "  %t{ovf} = extractvalue {{ {ity}, i1 }} %t{pair}, 1").unwrap();
                    writeln!(
                        out,
                        "  br i1 %t{ovf}, label %ovf_trap_{lbl}, label %ovf_ok_{lbl}"
                    )
                    .unwrap();
                    writeln!(out, "ovf_trap_{lbl}:").unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_trap(i32 {})",
                        AbiStatus::Overflow as i32
                    )
                    .unwrap();
                    writeln!(out, "  unreachable").unwrap();
                    writeln!(out, "ovf_ok_{lbl}:").unwrap();
                    writeln!(out, "  store {ity} %t{res}, ptr %val_{dst}").unwrap();
                }
                InstKind::IntCmp(op, l, r) => {
                    let op_ty = &val_types[l];
                    let ity = llvm_type(op_ty);
                    let signed = op_ty.is_signed_int();
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    let t4 = next_tmp();
                    writeln!(out, "  %t{t1} = load {ity}, ptr %val_{}", l.0).unwrap();
                    writeln!(out, "  %t{t2} = load {ity}, ptr %val_{}", r.0).unwrap();
                    writeln!(
                        out,
                        "  %t{t3} = icmp {} {ity} %t{t1}, %t{t2}",
                        llvm_icmp_signed(*op, signed)
                    )
                    .unwrap();
                    writeln!(out, "  %t{t4} = zext i1 %t{t3} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t4}, ptr %val_{dst}").unwrap();
                }
                InstKind::IntBitAnd(l, r) => {
                    emit_bin_int(out, &inst.ty, "and", l.0, r.0, dst, &mut next_tmp)
                }
                InstKind::IntBitOr(l, r) => {
                    emit_bin_int(out, &inst.ty, "or", l.0, r.0, dst, &mut next_tmp)
                }
                InstKind::IntBitXor(l, r) => {
                    emit_bin_int(out, &inst.ty, "xor", l.0, r.0, dst, &mut next_tmp)
                }
                InstKind::IntBitNot(v) => {
                    let ity = llvm_type(&inst.ty);
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{t1} = load {ity}, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{t2} = xor {ity} %t{t1}, -1").unwrap();
                    writeln!(out, "  store {ity} %t{t2}, ptr %val_{dst}").unwrap();
                }
                InstKind::IntShl(l, r) | InstKind::IntShr(l, r) => {
                    let is_shl = matches!(inst.kind, InstKind::IntShl(_, _));
                    let bits = inst.ty.int_bits().unwrap_or(64);
                    let ity = llvm_type(&inst.ty);
                    let tl = next_tmp();
                    let tr = next_tmp();
                    let tbad = next_tmp();
                    let lbl = next_tmp();
                    writeln!(out, "  %t{tl} = load {ity}, ptr %val_{}", l.0).unwrap();
                    writeln!(out, "  %t{tr} = load i32, ptr %val_{}", r.0).unwrap();
                    writeln!(out, "  %t{tbad} = icmp uge i32 %t{tr}, {bits}").unwrap();
                    writeln!(
                        out,
                        "  br i1 %t{tbad}, label %sh_trap_{lbl}, label %sh_ok_{lbl}"
                    )
                    .unwrap();
                    writeln!(out, "sh_trap_{lbl}:").unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_trap(i32 {})",
                        AbiStatus::Overflow as i32
                    )
                    .unwrap();
                    writeln!(out, "  unreachable").unwrap();
                    writeln!(out, "sh_ok_{lbl}:").unwrap();
                    let shift_val = emit_u32_to_int_width(out, tr, bits, &mut next_tmp);
                    let op_name = if is_shl {
                        "shl"
                    } else if inst.ty.is_signed_int() {
                        "ashr"
                    } else {
                        "lshr"
                    };
                    let tres = next_tmp();
                    writeln!(
                        out,
                        "  %t{tres} = {op_name} {ity} %t{tl}, %t{shift_val}"
                    )
                    .unwrap();
                    writeln!(out, "  store {ity} %t{tres}, ptr %val_{dst}").unwrap();
                }
                InstKind::IntWrapAdd(l, r) => {
                    emit_bin_int(out, &inst.ty, "add", l.0, r.0, dst, &mut next_tmp)
                }
                InstKind::IntWrapSub(l, r) => {
                    emit_bin_int(out, &inst.ty, "sub", l.0, r.0, dst, &mut next_tmp)
                }
                InstKind::IntWrapMul(l, r) => {
                    emit_bin_int(out, &inst.ty, "mul", l.0, r.0, dst, &mut next_tmp)
                }
                InstKind::IntRotL(v, n) | InstKind::IntRotR(v, n) => {
                    let is_left = matches!(inst.kind, InstKind::IntRotL(_, _));
                    let bits = inst.ty.int_bits().unwrap_or(64);
                    let mask = bits - 1;
                    let ity = llvm_type(&inst.ty);
                    let tv = next_tmp();
                    let tn = next_tmp();
                    let tk = next_tmp();
                    let tdiff = next_tmp();
                    let tk2 = next_tmp();
                    writeln!(out, "  %t{tv} = load {ity}, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{tn} = load i32, ptr %val_{}", n.0).unwrap();
                    writeln!(out, "  %t{tk} = and i32 %t{tn}, {mask}").unwrap();
                    writeln!(out, "  %t{tdiff} = sub i32 {bits}, %t{tk}").unwrap();
                    writeln!(out, "  %t{tk2} = and i32 %t{tdiff}, {mask}").unwrap();
                    let k_w = emit_u32_to_int_width(out, tk, bits, &mut next_tmp);
                    let k2_w = emit_u32_to_int_width(out, tk2, bits, &mut next_tmp);
                    let p1 = next_tmp();
                    let p2 = next_tmp();
                    let res = next_tmp();
                    if is_left {
                        writeln!(out, "  %t{p1} = shl {ity} %t{tv}, %t{k_w}").unwrap();
                        writeln!(out, "  %t{p2} = lshr {ity} %t{tv}, %t{k2_w}").unwrap();
                    } else {
                        writeln!(out, "  %t{p1} = lshr {ity} %t{tv}, %t{k_w}").unwrap();
                        writeln!(out, "  %t{p2} = shl {ity} %t{tv}, %t{k2_w}").unwrap();
                    }
                    writeln!(out, "  %t{res} = or {ity} %t{p1}, %t{p2}").unwrap();
                    writeln!(out, "  store {ity} %t{res}, ptr %val_{dst}").unwrap();
                }
                InstKind::IntCast {
                    src,
                    src_ty,
                    dst_ty: target_ty,
                } => {
                    let s_lty = llvm_type(src_ty);
                    let d_lty = llvm_type(target_ty);
                    let t_src = next_tmp();
                    writeln!(out, "  %t{t_src} = load {s_lty}, ptr %val_{}", src.0).unwrap();
                    let t_cast =
                        emit_llvm_int_cast(out, t_src, src_ty, target_ty, &mut next_tmp);
                    writeln!(out, "  store {d_lty} %t{t_cast}, ptr %val_{dst}").unwrap();
                }
                InstKind::IntTryCast {
                    src,
                    src_ty,
                    dst_ty: target_ty,
                } => {
                    let src_it = src_ty.int_type().unwrap();
                    let dst_it = target_ty.int_type().unwrap();
                    let s_lty = llvm_type(src_ty);
                    let d_lty = llvm_type(target_ty);
                    let t_src = next_tmp();
                    writeln!(out, "  %t{t_src} = load {s_lty}, ptr %val_{}", src.0).unwrap();
                    if dst_it.can_widen_losslessly_from(src_it) {
                        let t_cast =
                            emit_llvm_int_cast(out, t_src, src_ty, target_ty, &mut next_tmp);
                        let t_res = next_tmp();
                        writeln!(
                            out,
                            "  %t{t_res} = insertvalue {dst_ty} {{ i32 0, i32 0, {d_lty} 0 }}, {d_lty} %t{t_cast}, 2"
                        )
                        .unwrap();
                        writeln!(out, "  store {dst_ty} %t{t_res}, ptr %val_{dst}").unwrap();
                    } else {
                        let ok_cond = if !src_it.is_signed() {
                            let c = next_tmp();
                            writeln!(
                                out,
                                "  %t{c} = icmp ule {s_lty} %t{t_src}, {}",
                                dst_it.max_i128() as u64
                            )
                            .unwrap();
                            c
                        } else if !dst_it.is_signed() {
                            let c_lo = next_tmp();
                            writeln!(out, "  %t{c_lo} = icmp sge {s_lty} %t{t_src}, 0").unwrap();
                            if dst_it.max_i128() < src_it.max_i128() {
                                let c_hi = next_tmp();
                                let c_both = next_tmp();
                                writeln!(
                                    out,
                                    "  %t{c_hi} = icmp sle {s_lty} %t{t_src}, {}",
                                    dst_it.max_i128()
                                )
                                .unwrap();
                                writeln!(out, "  %t{c_both} = and i1 %t{c_lo}, %t{c_hi}").unwrap();
                                c_both
                            } else {
                                c_lo
                            }
                        } else {
                            let c_lo = next_tmp();
                            let c_hi = next_tmp();
                            let c_both = next_tmp();
                            writeln!(
                                out,
                                "  %t{c_lo} = icmp sge {s_lty} %t{t_src}, {}",
                                dst_it.min_i128()
                            )
                            .unwrap();
                            writeln!(
                                out,
                                "  %t{c_hi} = icmp sle {s_lty} %t{t_src}, {}",
                                dst_it.max_i128()
                            )
                            .unwrap();
                            writeln!(out, "  %t{c_both} = and i1 %t{c_lo}, %t{c_hi}").unwrap();
                            c_both
                        };
                        let lbl = next_tmp();
                        writeln!(
                            out,
                            "  br i1 %t{ok_cond}, label %tcast_ok_{lbl}, label %tcast_err_{lbl}"
                        )
                        .unwrap();
                        writeln!(out, "tcast_ok_{lbl}:").unwrap();
                        let t_cast =
                            emit_llvm_int_cast(out, t_src, src_ty, target_ty, &mut next_tmp);
                        let t_res = next_tmp();
                        writeln!(
                            out,
                            "  %t{t_res} = insertvalue {dst_ty} {{ i32 0, i32 0, {d_lty} 0 }}, {d_lty} %t{t_cast}, 2"
                        )
                        .unwrap();
                        writeln!(out, "  store {dst_ty} %t{t_res}, ptr %val_{dst}").unwrap();
                        writeln!(out, "  br label %tcast_join_{lbl}").unwrap();
                        writeln!(out, "tcast_err_{lbl}:").unwrap();
                        writeln!(
                            out,
                            "  store {dst_ty} {{ i32 1, i32 {}, {d_lty} 0 }}, ptr %val_{dst}",
                            AbiStatus::Overflow as i32
                        )
                        .unwrap();
                        writeln!(out, "  br label %tcast_join_{lbl}").unwrap();
                        writeln!(out, "tcast_join_{lbl}:").unwrap();
                    }
                }

                // Native Financial Decimal Engine calls (zero heap allocation, stack %VeloDec ptrs!)
                InstKind::DecFromI64(v) => {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load i64, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  call void @velo_abi_v0_1_dec_from_i64(i64 %t{t}, ptr %val_{dst})").unwrap();
                }
                InstKind::DecNeg(v) => {
                    writeln!(out, "  call void @velo_abi_v0_1_dec_neg(ptr %val_{}, ptr %val_{dst})", v.0).unwrap();
                }
                InstKind::DecAdd(l, r) => {
                    let callee = dec_spec_callee(0, l.0, r.0, &scale_hints, dec_specs).unwrap_or_else(|| "velo_dec_add_fast".to_string());
                    writeln!(out, "  call void @{callee}(ptr %val_{}, ptr %val_{}, ptr %val_{dst})", l.0, r.0).unwrap();
                }
                InstKind::DecSub(l, r) => {
                    let callee = dec_spec_callee(1, l.0, r.0, &scale_hints, dec_specs).unwrap_or_else(|| "velo_dec_sub_fast".to_string());
                    writeln!(out, "  call void @{callee}(ptr %val_{}, ptr %val_{}, ptr %val_{dst})", l.0, r.0).unwrap();
                }
                InstKind::DecMul(l, r) => {
                    let callee = dec_spec_callee(2, l.0, r.0, &scale_hints, dec_specs).unwrap_or_else(|| "velo_dec_mul_fast".to_string());
                    writeln!(out, "  call void @{callee}(ptr %val_{}, ptr %val_{}, ptr %val_{dst})", l.0, r.0).unwrap();
                }
                InstKind::DecCmp(op, l, r) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    writeln!(out, "  %t{t1} = call i32 @velo_dec_cmp_fast(ptr %val_{}, ptr %val_{})", l.0, r.0).unwrap();
                    writeln!(out, "  %t{t2} = icmp {} i32 %t{t1}, 0", llvm_icmp(*op)).unwrap();
                    writeln!(out, "  %t{t3} = zext i1 %t{t2} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t3}, ptr %val_{dst}").unwrap();
                }
                InstKind::DecDivExact(l, r) => {
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_dec_div_exact(ptr %val_{}, ptr %val_{}, ptr %val_{dst})",
                        l.0, r.0
                    )
                    .unwrap();
                }
                InstKind::DecDivRound { lhs, rhs, scale, mode } => {
                    let ts = next_tmp();
                    let ts32 = next_tmp();
                    let tm = next_tmp();
                    writeln!(out, "  %t{ts} = load i64, ptr %val_{}", scale.0).unwrap();
                    writeln!(out, "  %t{ts32} = trunc i64 %t{ts} to i32").unwrap();
                    writeln!(out, "  %t{tm} = load i32, ptr %val_{}", mode.0).unwrap();
                    if let Some(callee) = dec_div_round_spec_callee(
                        lhs.0,
                        rhs.0,
                        div_ints.get(&scale.0).copied(),
                        &scale_hints,
                        dec_specs,
                    ) {
                        writeln!(
                            out,
                            "  call void @{callee}(ptr %val_{}, ptr %val_{}, i32 %t{tm}, ptr %val_{dst})",
                            lhs.0, rhs.0
                        )
                        .unwrap();
                    } else {
                        writeln!(
                            out,
                            "  call void @velo_dec_div_round_fast(ptr %val_{}, ptr %val_{}, i32 %t{ts32}, i32 %t{tm}, ptr %val_{dst})",
                            lhs.0, rhs.0
                        )
                        .unwrap();
                    }
                }
                InstKind::DecRound { val, scale, mode } => {
                    let ts = next_tmp();
                    let ts32 = next_tmp();
                    let tm = next_tmp();
                    writeln!(out, "  %t{ts} = load i64, ptr %val_{}", scale.0).unwrap();
                    writeln!(out, "  %t{ts32} = trunc i64 %t{ts} to i32").unwrap();
                    writeln!(out, "  %t{tm} = load i32, ptr %val_{}", mode.0).unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_dec_round(ptr %val_{}, i32 %t{ts32}, i32 %t{tm}, ptr %val_{dst})",
                        val.0
                    )
                    .unwrap();
                }

                // Explicit Float64 arithmetic
                InstKind::FloatAdd(l, r) => emit_bin_f64(out, "fadd", l.0, r.0, dst, &mut next_tmp),
                InstKind::FloatSub(l, r) => emit_bin_f64(out, "fsub", l.0, r.0, dst, &mut next_tmp),
                InstKind::FloatMul(l, r) => emit_bin_f64(out, "fmul", l.0, r.0, dst, &mut next_tmp),
                InstKind::FloatDiv(l, r) => emit_bin_f64(out, "fdiv", l.0, r.0, dst, &mut next_tmp),
                InstKind::FloatNeg(v) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{t1} = load double, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{t2} = fneg double %t{t1}").unwrap();
                    writeln!(out, "  store double %t{t2}, ptr %val_{dst}").unwrap();
                }
                InstKind::FloatCmp(op, l, r) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    let t4 = next_tmp();
                    writeln!(out, "  %t{t1} = load double, ptr %val_{}", l.0).unwrap();
                    writeln!(out, "  %t{t2} = load double, ptr %val_{}", r.0).unwrap();
                    writeln!(out, "  %t{t3} = fcmp {} double %t{t1}, %t{t2}", llvm_fcmp(*op)).unwrap();
                    writeln!(out, "  %t{t4} = zext i1 %t{t3} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t4}, ptr %val_{dst}").unwrap();
                }

                // Booleans
                InstKind::BoolNot(v) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    writeln!(out, "  %t{t1} = load i32, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{t2} = icmp eq i32 %t{t1}, 0").unwrap();
                    writeln!(out, "  %t{t3} = zext i1 %t{t2} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t3}, ptr %val_{dst}").unwrap();
                }
                InstKind::BoolEq(l, r) | InstKind::BoolNe(l, r) => {
                    let pred = if matches!(inst.kind, InstKind::BoolEq(_, _)) {
                        "eq"
                    } else {
                        "ne"
                    };
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    let t4 = next_tmp();
                    writeln!(out, "  %t{t1} = load i32, ptr %val_{}", l.0).unwrap();
                    writeln!(out, "  %t{t2} = load i32, ptr %val_{}", r.0).unwrap();
                    writeln!(out, "  %t{t3} = icmp {pred} i32 %t{t1}, %t{t2}").unwrap();
                    writeln!(out, "  %t{t4} = zext i1 %t{t3} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t4}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrEq(l, r) => {
                    let s1 = next_tmp();
                    let p1 = next_tmp();
                    let l1 = next_tmp();
                    let s2 = next_tmp();
                    let p2 = next_tmp();
                    let l2 = next_tmp();
                    let eq = next_tmp();
                    writeln!(out, "  %t{s1} = load %VeloStr, ptr %val_{}", l.0).unwrap();
                    writeln!(out, "  %t{p1} = extractvalue %VeloStr %t{s1}, 0").unwrap();
                    writeln!(out, "  %t{l1} = extractvalue %VeloStr %t{s1}, 1").unwrap();
                    writeln!(out, "  %t{s2} = load %VeloStr, ptr %val_{}", r.0).unwrap();
                    writeln!(out, "  %t{p2} = extractvalue %VeloStr %t{s2}, 0").unwrap();
                    writeln!(out, "  %t{l2} = extractvalue %VeloStr %t{s2}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{eq} = call i32 @velo_abi_v0_2_str_eq(ptr %t{p1}, i64 %t{l1}, ptr %t{p2}, i64 %t{l2})"
                    )
                    .unwrap();
                    writeln!(out, "  store i32 %t{eq}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrConcat(l, r) => {
                    let s1 = next_tmp();
                    let p1 = next_tmp();
                    let l1 = next_tmp();
                    let s2 = next_tmp();
                    let p2 = next_tmp();
                    let l2 = next_tmp();
                    writeln!(out, "  %t{s1} = load %VeloStr, ptr %val_{}", l.0).unwrap();
                    writeln!(out, "  %t{p1} = extractvalue %VeloStr %t{s1}, 0").unwrap();
                    writeln!(out, "  %t{l1} = extractvalue %VeloStr %t{s1}, 1").unwrap();
                    writeln!(out, "  %t{s2} = load %VeloStr, ptr %val_{}", r.0).unwrap();
                    writeln!(out, "  %t{p2} = extractvalue %VeloStr %t{s2}, 0").unwrap();
                    writeln!(out, "  %t{l2} = extractvalue %VeloStr %t{s2}, 1").unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_2_str_concat(ptr %t{p1}, i64 %t{l1}, ptr %t{p2}, i64 %t{l2}, ptr %val_{dst})"
                    )
                    .unwrap();
                }
                InstKind::StrLen(s) => {
                    let sv = next_tmp();
                    let lv = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloStr, ptr %val_{}", s.0).unwrap();
                    writeln!(out, "  %t{lv} = extractvalue %VeloStr %t{sv}, 1").unwrap();
                    writeln!(out, "  store i64 %t{lv}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrContains(h, n) => {
                    let s1 = next_tmp();
                    let p1 = next_tmp();
                    let l1 = next_tmp();
                    let s2 = next_tmp();
                    let p2 = next_tmp();
                    let l2 = next_tmp();
                    let found = next_tmp();
                    writeln!(out, "  %t{s1} = load %VeloStr, ptr %val_{}", h.0).unwrap();
                    writeln!(out, "  %t{p1} = extractvalue %VeloStr %t{s1}, 0").unwrap();
                    writeln!(out, "  %t{l1} = extractvalue %VeloStr %t{s1}, 1").unwrap();
                    writeln!(out, "  %t{s2} = load %VeloStr, ptr %val_{}", n.0).unwrap();
                    writeln!(out, "  %t{p2} = extractvalue %VeloStr %t{s2}, 0").unwrap();
                    writeln!(out, "  %t{l2} = extractvalue %VeloStr %t{s2}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{found} = call i32 @velo_abi_v0_2_str_contains(ptr %t{p1}, i64 %t{l1}, ptr %t{p2}, i64 %t{l2})"
                    )
                    .unwrap();
                    writeln!(out, "  store i32 %t{found}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrTrim(s) | InstKind::StrToUpper(s) | InstKind::StrToLower(s) => {
                    let callee = match inst.kind {
                        InstKind::StrTrim(_) => "@velo_abi_v0_3_str_trim",
                        InstKind::StrToUpper(_) => "@velo_abi_v0_3_str_to_upper",
                        _ => "@velo_abi_v0_3_str_to_lower",
                    };
                    let sv = next_tmp();
                    let sp = next_tmp();
                    let sl = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloStr, ptr %val_{}", s.0).unwrap();
                    writeln!(out, "  %t{sp} = extractvalue %VeloStr %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{sl} = extractvalue %VeloStr %t{sv}, 1").unwrap();
                    writeln!(
                        out,
                        "  call void {callee}(ptr %t{sp}, i64 %t{sl}, ptr %val_{dst})"
                    )
                    .unwrap();
                }
                InstKind::StrStartsWith(h, sub) | InstKind::StrEndsWith(h, sub) => {
                    let callee = if matches!(inst.kind, InstKind::StrStartsWith(_, _)) {
                        "@velo_abi_v0_3_str_starts_with"
                    } else {
                        "@velo_abi_v0_3_str_ends_with"
                    };
                    let s1 = next_tmp();
                    let p1 = next_tmp();
                    let l1 = next_tmp();
                    let s2 = next_tmp();
                    let p2 = next_tmp();
                    let l2 = next_tmp();
                    let res = next_tmp();
                    writeln!(out, "  %t{s1} = load %VeloStr, ptr %val_{}", h.0).unwrap();
                    writeln!(out, "  %t{p1} = extractvalue %VeloStr %t{s1}, 0").unwrap();
                    writeln!(out, "  %t{l1} = extractvalue %VeloStr %t{s1}, 1").unwrap();
                    writeln!(out, "  %t{s2} = load %VeloStr, ptr %val_{}", sub.0).unwrap();
                    writeln!(out, "  %t{p2} = extractvalue %VeloStr %t{s2}, 0").unwrap();
                    writeln!(out, "  %t{l2} = extractvalue %VeloStr %t{s2}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{res} = call i32 {callee}(ptr %t{p1}, i64 %t{l1}, ptr %t{p2}, i64 %t{l2})"
                    )
                    .unwrap();
                    writeln!(out, "  store i32 %t{res}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrSplit { str_val, sep } => {
                    let s1 = next_tmp();
                    let p1 = next_tmp();
                    let l1 = next_tmp();
                    let s2 = next_tmp();
                    let p2 = next_tmp();
                    let l2 = next_tmp();
                    let vp = next_tmp();
                    writeln!(out, "  %t{s1} = load %VeloStr, ptr %val_{}", str_val.0).unwrap();
                    writeln!(out, "  %t{p1} = extractvalue %VeloStr %t{s1}, 0").unwrap();
                    writeln!(out, "  %t{l1} = extractvalue %VeloStr %t{s1}, 1").unwrap();
                    writeln!(out, "  %t{s2} = load %VeloStr, ptr %val_{}", sep.0).unwrap();
                    writeln!(out, "  %t{p2} = extractvalue %VeloStr %t{s2}, 0").unwrap();
                    writeln!(out, "  %t{l2} = extractvalue %VeloStr %t{s2}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{vp} = call ptr @velo_abi_v0_3_str_split(ptr %t{p1}, i64 %t{l1}, ptr %t{p2}, i64 %t{l2})"
                    )
                    .unwrap();
                    writeln!(out, "  store ptr %t{vp}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrAsBytes(s) => {
                    let sv = next_tmp();
                    let sp = next_tmp();
                    let sl = next_tmp();
                    let vp = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloStr, ptr %val_{}", s.0).unwrap();
                    writeln!(out, "  %t{sp} = extractvalue %VeloStr %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{sl} = extractvalue %VeloStr %t{sv}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{vp} = call ptr @velo_abi_v0_4_str_as_bytes(ptr %t{sp}, i64 %t{sl})"
                    )
                    .unwrap();
                    writeln!(out, "  store ptr %t{vp}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrFromUtf8(bytes_v) => {
                    let vp = next_tmp();
                    let out_s = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let s_loaded = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", bytes_v.0).unwrap();
                    writeln!(out, "  %t{out_s} = alloca %VeloStr").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_str_from_utf8(ptr %t{vp}, ptr %t{out_s})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{s_loaded} = load %VeloStr, ptr %t{out_s}").unwrap();
                    writeln!(
                        out,
                        "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0"
                    )
                    .unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{r3} = insertvalue {dst_ty} %t{r2}, %VeloStr %t{s_loaded}, 2"
                    )
                    .unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::StrByteAt { str_val, index } => {
                    let sv = next_tmp();
                    let sp = next_tmp();
                    let sl = next_tmp();
                    let idx_v = next_tmp();
                    let out_b = next_tmp();
                    let tag = next_tmp();
                    let b_val = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloStr, ptr %val_{}", str_val.0).unwrap();
                    writeln!(out, "  %t{sp} = extractvalue %VeloStr %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{sl} = extractvalue %VeloStr %t{sv}, 1").unwrap();
                    writeln!(out, "  %t{idx_v} = load i64, ptr %val_{}", index.0).unwrap();
                    writeln!(out, "  %t{out_b} = alloca i8").unwrap();
                    writeln!(out, "  store i8 0, ptr %t{out_b}").unwrap();
                    writeln!(
                        out,
                        "  %t{tag} = call i32 @velo_abi_v0_4_str_byte_at(ptr %t{sp}, i64 %t{sl}, i64 %t{idx_v}, ptr %t{out_b})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{b_val} = load i8, ptr %t{out_b}").unwrap();
                    writeln!(
                        out,
                        "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0"
                    )
                    .unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i8 %t{b_val}, 1")
                        .unwrap();
                    writeln!(out, "  store {dst_ty} %t{r2}, ptr %val_{dst}").unwrap();
                }
                InstKind::DecParse(s) | InstKind::Int64Parse(s) => {
                    let callee = if matches!(inst.kind, InstKind::DecParse(_)) {
                        "@velo_abi_v0_3_dec_parse"
                    } else {
                        "@velo_abi_v0_3_i64_parse"
                    };
                    let sv = next_tmp();
                    let sp = next_tmp();
                    let sl = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloStr, ptr %val_{}", s.0).unwrap();
                    writeln!(out, "  %t{sp} = extractvalue %VeloStr %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{sl} = extractvalue %VeloStr %t{sv}, 1").unwrap();
                    writeln!(
                        out,
                        "  call void {callee}(ptr %t{sp}, i64 %t{sl}, ptr %val_{dst})"
                    )
                    .unwrap();
                }

                // Deterministic HashMap<K, V> via VELO_ABI_V0_3 runtime bridge
                InstKind::MapNew => {
                    let (k_kind, k_sz, v_sz) = match &inst.ty {
                        IrType::HashMap(k, v) => (
                            k.hash_key_kind().unwrap_or(0),
                            llvm_type_size_align(module, k).0,
                            llvm_type_size_align(module, v).0,
                        ),
                        _ => (0, 8, 8),
                    };
                    let mp = next_tmp();
                    writeln!(
                        out,
                        "  %t{mp} = call ptr @velo_abi_v0_3_map_new(i32 {k_kind}, i64 {k_sz}, i64 {v_sz})"
                    )
                    .unwrap();
                    writeln!(out, "  store ptr %t{mp}, ptr %val_{dst}").unwrap();
                }
                InstKind::MapLen(m) => {
                    let mp = next_tmp();
                    let lv = next_tmp();
                    writeln!(out, "  %t{mp} = load ptr, ptr %val_{}", m.0).unwrap();
                    writeln!(out, "  %t{lv} = call i64 @velo_abi_v0_3_map_len(ptr %t{mp})").unwrap();
                    writeln!(out, "  store i64 %t{lv}, ptr %val_{dst}").unwrap();
                }
                InstKind::MapInsert { map, key, value } => {
                    let mp = next_tmp();
                    writeln!(out, "  %t{mp} = load ptr, ptr %val_{}", map.0).unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_3_map_insert(ptr %t{mp}, ptr %val_{}, ptr %val_{})",
                        key.0, value.0
                    )
                    .unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::MapContainsKey { map, key } => {
                    let mp = next_tmp();
                    let res = next_tmp();
                    writeln!(out, "  %t{mp} = load ptr, ptr %val_{}", map.0).unwrap();
                    writeln!(
                        out,
                        "  %t{res} = call i32 @velo_abi_v0_3_map_contains(ptr %t{mp}, ptr %val_{})",
                        key.0
                    )
                    .unwrap();
                    writeln!(out, "  store i32 %t{res}, ptr %val_{dst}").unwrap();
                }
                InstKind::MapGet { map, key } | InstKind::MapRemove { map, key } => {
                    let callee = if matches!(inst.kind, InstKind::MapGet { .. }) {
                        "@velo_abi_v0_3_map_get_ptr"
                    } else {
                        "@velo_abi_v0_3_map_remove_ptr"
                    };
                    let elem_ty = match &inst.ty {
                        IrType::Option(v) => llvm_type(v),
                        _ => "i32".to_string(),
                    };
                    let mp = next_tmp();
                    let ep = next_tmp();
                    let is_null = next_tmp();
                    let lbl = next_tmp();
                    writeln!(out, "  %t{mp} = load ptr, ptr %val_{}", map.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr {callee}(ptr %t{mp}, ptr %val_{})",
                        key.0
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_null} = icmp eq ptr %t{ep}, null").unwrap();
                    writeln!(
                        out,
                        "  br i1 %t{is_null}, label %map_none_{lbl}, label %map_some_{lbl}"
                    )
                    .unwrap();
                    writeln!(out, "map_none_{lbl}:").unwrap();
                    writeln!(out, "  store {dst_ty} zeroinitializer, ptr %val_{dst}").unwrap();
                    writeln!(out, "  br label %map_done_{lbl}").unwrap();
                    writeln!(out, "map_some_{lbl}:").unwrap();
                    let ev = next_tmp();
                    let o1 = next_tmp();
                    let o2 = next_tmp();
                    writeln!(out, "  %t{ev} = load {elem_ty}, ptr %t{ep}").unwrap();
                    writeln!(out, "  %t{o1} = insertvalue {dst_ty} zeroinitializer, i32 1, 0").unwrap();
                    writeln!(
                        out,
                        "  %t{o2} = insertvalue {dst_ty} %t{o1}, {elem_ty} %t{ev}, 1"
                    )
                    .unwrap();
                    writeln!(out, "  store {dst_ty} %t{o2}, ptr %val_{dst}").unwrap();
                    writeln!(out, "  br label %map_done_{lbl}").unwrap();
                    writeln!(out, "map_done_{lbl}:").unwrap();
                }
                InstKind::MapKeys(m) => {
                    let mp = next_tmp();
                    let vp = next_tmp();
                    writeln!(out, "  %t{mp} = load ptr, ptr %val_{}", m.0).unwrap();
                    writeln!(out, "  %t{vp} = call ptr @velo_abi_v0_3_map_keys(ptr %t{mp})").unwrap();
                    writeln!(out, "  store ptr %t{vp}, ptr %val_{dst}").unwrap();
                }
                InstKind::MapValues(m) => {
                    let mp = next_tmp();
                    let vp = next_tmp();
                    writeln!(out, "  %t{mp} = load ptr, ptr %val_{}", m.0).unwrap();
                    writeln!(out, "  %t{vp} = call ptr @velo_abi_v0_3_map_values(ptr %t{mp})").unwrap();
                    writeln!(out, "  store ptr %t{vp}, ptr %val_{dst}").unwrap();
                }

                // Structured Concurrency (`VELO-SPEC-018`) & Error codes
                InstKind::CancelTokenNew => {
                    let tp = next_tmp();
                    writeln!(
                        out,
                        "  %t{tp} = call ptr @velo_abi_v0_3_alloc(i64 4, i64 4)"
                    )
                    .unwrap();
                    writeln!(out, "  store ptr %t{tp}, ptr %val_{dst}").unwrap();
                }
                InstKind::CancelTokenCancel(tok) => {
                    let tp = next_tmp();
                    writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", tok.0).unwrap();
                    writeln!(out, "  store atomic i32 1, ptr %t{tp} monotonic, align 4").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::CancelTokenIsCancelled(tok) => {
                    let tp = next_tmp();
                    let tv = next_tmp();
                    let tc = next_tmp();
                    let tz = next_tmp();
                    writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", tok.0).unwrap();
                    writeln!(out, "  %t{tv} = load atomic i32, ptr %t{tp} monotonic, align 4").unwrap();
                    writeln!(out, "  %t{tc} = icmp ne i32 %t{tv}, 0").unwrap();
                    writeln!(out, "  %t{tz} = zext i1 %t{tc} to i32").unwrap();
                    writeln!(out, "  store i32 %t{tz}, ptr %val_{dst}").unwrap();
                }
                InstKind::TaskEffectBarrier => {
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::ErrorFromCode(v) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{t1} = load i64, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{t2} = trunc i64 %t{t1} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t2}, ptr %val_{dst}").unwrap();
                }
                InstKind::ErrorCode(v) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{t1} = load i32, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{t2} = sext i32 %t{t1} to i64").unwrap();
                    writeln!(out, "  store i64 %t{t2}, ptr %val_{dst}").unwrap();
                }

                // Owned-Heap Vec<T> via VELO_ABI_V0_2 runtime bridge
                InstKind::VecNew(elems) => {
                    let elem_ty = match &inst.ty {
                        IrType::Vec(e) => e.as_ref().clone(),
                        _ => IrType::Unit,
                    };
                    let (esz, _) = llvm_type_size_align(module, &elem_ty);
                    let init_cap = elems.len().max(4);
                    let vp = next_tmp();
                    writeln!(
                        out,
                        "  %t{vp} = call ptr @velo_abi_v0_2_vec_new(i64 {esz}, i64 {init_cap})"
                    )
                    .unwrap();
                    for ev in elems {
                        writeln!(
                            out,
                            "  call void @velo_vec_push_inl(ptr %t{vp}, ptr %val_{}, i64 {esz})",
                            ev.0
                        )
                        .unwrap();
                    }
                    writeln!(out, "  store ptr %t{vp}, ptr %val_{dst}").unwrap();
                }
                InstKind::VecLen(v) => {
                    let vp = next_tmp();
                    let lv = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{lv} = call i64 @velo_vec_len_inl(ptr %t{vp})").unwrap();
                    writeln!(out, "  store i64 %t{lv}, ptr %val_{dst}").unwrap();
                }
                InstKind::VecPush { vec, value } => {
                    let esz = vec_elem_size(module, &val_types[vec]);
                    let vp = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", vec.0).unwrap();
                    writeln!(
                        out,
                        "  call void @velo_vec_push_inl(ptr %t{vp}, ptr %val_{}, i64 {esz})",
                        value.0
                    )
                    .unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::VecGet { vec, index } => {
                    let esz = vec_elem_size(module, &val_types[vec]);
                    let vp = next_tmp();
                    let iv = next_tmp();
                    let ep = next_tmp();
                    let ev = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", vec.0).unwrap();
                    writeln!(out, "  %t{iv} = load i64, ptr %val_{}", index.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_vec_elem_ptr_inl(ptr %t{vp}, i64 %t{iv}, i64 {esz})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{ev} = load {dst_ty}, ptr %t{ep}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{ev}, ptr %val_{dst}").unwrap();
                }
                InstKind::VecElemRef { vec, index } => {
                    let esz = vec_elem_size(module, &val_types[vec]);
                    let (vp, iv, ep) = (next_tmp(), next_tmp(), next_tmp());
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", vec.0).unwrap();
                    writeln!(out, "  %t{iv} = load i64, ptr %val_{}", index.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_vec_elem_ptr_inl(ptr %t{vp}, i64 %t{iv}, i64 {esz})"
                    )
                    .unwrap();
                    store_element_ref(&mut *out, &inst.ty, dst, ep, &mut next_tmp, &dst_ty);
                }
                InstKind::SliceElemRef { slice, index } => {
                    let IrType::Ref { inner, .. } = &inst.ty else {
                        unreachable!("checked by the verifier")
                    };
                    let (esz, _) = llvm_type_size_align(module, inner);
                    let (sv, sdata, slen) = (next_tmp(), next_tmp(), next_tmp());
                    let (iv, ep) = (next_tmp(), next_tmp());
                    writeln!(out, "  %t{sv} = load %VeloSlice, ptr %val_{}", slice.0).unwrap();
                    writeln!(out, "  %t{sdata} = extractvalue %VeloSlice %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{slen} = extractvalue %VeloSlice %t{sv}, 1").unwrap();
                    writeln!(out, "  %t{iv} = load i64, ptr %val_{}", index.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_slice_elem_ptr_inl(ptr %t{sdata}, i64 %t{slen}, i64 {esz}, i64 %t{iv})"
                    )
                    .unwrap();
                    store_element_ref(&mut *out, &inst.ty, dst, ep, &mut next_tmp, &dst_ty);
                }
                InstKind::VecCopy(src) => {
                    let IrType::Vec(elem) = &inst.ty else { unreachable!("checked by the verifier") };
                    let (esz, _) = llvm_type_size_align(module, elem);
                    let (sp, len, vp) = (next_tmp(), next_tmp(), next_tmp());
                    let (from, to, bytes, lp) = (next_tmp(), next_tmp(), next_tmp(), next_tmp());
                    writeln!(out, "  %t{sp} = load ptr, ptr %val_{}", src.0).unwrap();
                    writeln!(out, "  %t{len} = call i64 @velo_vec_len_inl(ptr %t{sp})").unwrap();
                    writeln!(
                        out,
                        "  %t{vp} = call ptr @velo_abi_v0_2_vec_new(i64 {esz}, i64 %t{len})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{from} = load ptr, ptr %t{sp}").unwrap();
                    writeln!(out, "  %t{to} = load ptr, ptr %t{vp}").unwrap();
                    writeln!(out, "  %t{bytes} = mul i64 %t{len}, {esz}").unwrap();
                    writeln!(
                        out,
                        "  call void @llvm.memcpy.p0.p0.i64(ptr %t{to}, ptr %t{from}, i64 %t{bytes}, i1 false)"
                    )
                    .unwrap();
                    writeln!(out, "  %t{lp} = getelementptr inbounds i8, ptr %t{vp}, i64 8").unwrap();
                    writeln!(out, "  store i64 %t{len}, ptr %t{lp}").unwrap();
                    writeln!(out, "  store ptr %t{vp}, ptr %val_{dst}").unwrap();
                }
                InstKind::VecSet { vec, index, value } => {
                    let esz = vec_elem_size(module, &val_types[vec]);
                    let vty = llvm_type(&val_types[value]);
                    let vp = next_tmp();
                    let iv = next_tmp();
                    let ep = next_tmp();
                    let ev = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", vec.0).unwrap();
                    writeln!(out, "  %t{iv} = load i64, ptr %val_{}", index.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_vec_elem_ptr_inl(ptr %t{vp}, i64 %t{iv}, i64 {esz})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{ev} = load {vty}, ptr %val_{}", value.0).unwrap();
                    writeln!(out, "  store {vty} %t{ev}, ptr %t{ep}").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::VecPop(vec) => {
                    let elem_ty = match &inst.ty {
                        IrType::Option(e) => llvm_type(e),
                        _ => "i32".to_string(),
                    };
                    let vp = next_tmp();
                    let ep = next_tmp();
                    let is_null = next_tmp();
                    let lbl = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", vec.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_abi_v0_2_vec_pop_ptr(ptr %t{vp})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_null} = icmp eq ptr %t{ep}, null").unwrap();
                    writeln!(
                        out,
                        "  br i1 %t{is_null}, label %vpop_none_{lbl}, label %vpop_some_{lbl}"
                    )
                    .unwrap();
                    writeln!(out, "vpop_none_{lbl}:").unwrap();
                    writeln!(out, "  store {dst_ty} zeroinitializer, ptr %val_{dst}").unwrap();
                    writeln!(out, "  br label %vpop_done_{lbl}").unwrap();
                    writeln!(out, "vpop_some_{lbl}:").unwrap();
                    let ev = next_tmp();
                    let o1 = next_tmp();
                    let o2 = next_tmp();
                    writeln!(out, "  %t{ev} = load {elem_ty}, ptr %t{ep}").unwrap();
                    writeln!(out, "  %t{o1} = insertvalue {dst_ty} zeroinitializer, i32 1, 0").unwrap();
                    writeln!(
                        out,
                        "  %t{o2} = insertvalue {dst_ty} %t{o1}, {elem_ty} %t{ev}, 1"
                    )
                    .unwrap();
                    writeln!(out, "  store {dst_ty} %t{o2}, ptr %val_{dst}").unwrap();
                    writeln!(out, "  br label %vpop_done_{lbl}").unwrap();
                    writeln!(out, "vpop_done_{lbl}:").unwrap();
                }

                // Owned-Heap `Box<T>` (VELO-SPEC-021)
                InstKind::BoxNew(val) => {
                    let inner_ty = match &inst.ty {
                        IrType::Box(t) => t.as_ref().clone(),
                        _ => IrType::Unit,
                    };
                    let inner_lty = llvm_type(&inner_ty);
                    let (sz, align) = llvm_type_size_align(module, &inner_ty);
                    let p = next_tmp();
                    let v = next_tmp();
                    writeln!(
                        out,
                        "  %t{p} = call ptr @velo_abi_v0_3_alloc(i64 {sz}, i64 {align})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{v} = load {inner_lty}, ptr %val_{}", val.0).unwrap();
                    writeln!(out, "  store {inner_lty} %t{v}, ptr %t{p}").unwrap();
                    writeln!(out, "  store ptr %t{p}, ptr %val_{dst}").unwrap();
                }
                InstKind::BoxGet(boxed) => {
                    let p = next_tmp();
                    let v = next_tmp();
                    writeln!(out, "  %t{p} = load ptr, ptr %val_{}", boxed.0).unwrap();
                    writeln!(out, "  %t{v} = load {dst_ty}, ptr %t{p}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{v}, ptr %val_{dst}").unwrap();
                }
                InstKind::BoxAsRef(boxed) => {
                    let inner_ty = match &inst.ty {
                        IrType::Ref { inner, .. } => inner.as_ref().clone(),
                        other => other.clone(),
                    };
                    let p = next_tmp();
                    writeln!(out, "  %t{p} = load ptr, ptr %val_{}", boxed.0).unwrap();
                    if inner_ty.is_aggregate() {
                        writeln!(out, "  store ptr %t{p}, ptr %val_{dst}").unwrap();
                    } else {
                        let inner_lty = llvm_type(&inner_ty);
                        let v = next_tmp();
                        writeln!(out, "  %t{v} = load {inner_lty}, ptr %t{p}").unwrap();
                        writeln!(out, "  store {inner_lty} %t{v}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::BoxSet { boxed, value } => {
                    let vty = llvm_type(&val_types[value]);
                    let p = next_tmp();
                    let v = next_tmp();
                    writeln!(out, "  %t{p} = load ptr, ptr %val_{}", boxed.0).unwrap();
                    writeln!(out, "  %t{v} = load {vty}, ptr %val_{}", value.0).unwrap();
                    writeln!(out, "  store {vty} %t{v}, ptr %t{p}").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::VecSwap { vec, i, j } => {
                    let esz = vec_elem_size(module, &val_types[vec]);
                    let elem_ty = match &val_types[vec] {
                        IrType::Vec(e) => e.as_ref().clone(),
                        IrType::Ref { inner, .. } => match inner.as_ref() {
                            IrType::Vec(e) => e.as_ref().clone(),
                            _ => IrType::Unit,
                        },
                        _ => IrType::Unit,
                    };
                    let elty = llvm_type(&elem_ty);
                    let vp = next_tmp();
                    let ti = next_tmp();
                    let tj = next_tmp();
                    let pi = next_tmp();
                    let pj = next_tmp();
                    let vi = next_tmp();
                    let vj = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", vec.0).unwrap();
                    writeln!(out, "  %t{ti} = load i64, ptr %val_{}", i.0).unwrap();
                    writeln!(out, "  %t{tj} = load i64, ptr %val_{}", j.0).unwrap();
                    writeln!(
                        out,
                        "  %t{pi} = call ptr @velo_vec_elem_ptr_inl(ptr %t{vp}, i64 %t{ti}, i64 {esz})"
                    )
                    .unwrap();
                    writeln!(
                        out,
                        "  %t{pj} = call ptr @velo_vec_elem_ptr_inl(ptr %t{vp}, i64 %t{tj}, i64 {esz})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{vi} = load {elty}, ptr %t{pi}").unwrap();
                    writeln!(out, "  %t{vj} = load {elty}, ptr %t{pj}").unwrap();
                    writeln!(out, "  store {elty} %t{vj}, ptr %t{pi}").unwrap();
                    writeln!(out, "  store {elty} %t{vi}, ptr %t{pj}").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }

                // Safe immutable & mutable slices (`&[T]` / `&mut [T]`, `%VeloSlice = type { ptr, i64 }`)
                InstKind::SliceFromVec { vec, start, end } => {
                    let elem_ty = match &inst.ty {
                        IrType::Slice(e) | IrType::MutSlice(e) => e.as_ref().clone(),
                        _ => IrType::Unit,
                    };
                    let (esz, _) = llvm_type_size_align(module, &elem_ty);
                    let vp = next_tmp();
                    let vs = next_tmp();
                    let ve = next_tmp();
                    let vlen = next_tmp();
                    let vdata = next_tmp();
                    let boff = next_tmp();
                    let sptr = next_tmp();
                    let slen = next_tmp();
                    let s1 = next_tmp();
                    let s2 = next_tmp();
                    writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", vec.0).unwrap();
                    writeln!(out, "  %t{vs} = load i64, ptr %val_{}", start.0).unwrap();
                    writeln!(out, "  %t{ve} = load i64, ptr %val_{}", end.0).unwrap();
                    writeln!(out, "  %t{vlen} = call i64 @velo_vec_len_inl(ptr %t{vp})").unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_3_slice_check_bounds(i64 %t{vlen}, i64 %t{vs}, i64 %t{ve})"
                    )
                    .unwrap();
                    writeln!(
                        out,
                        "  %t{vdata} = call ptr @velo_abi_v0_3_vec_data_ptr(ptr %t{vp})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{boff} = mul i64 %t{vs}, {esz}").unwrap();
                    writeln!(
                        out,
                        "  %t{sptr} = getelementptr i8, ptr %t{vdata}, i64 %t{boff}"
                    )
                    .unwrap();
                    writeln!(out, "  %t{slen} = sub i64 %t{ve}, %t{vs}").unwrap();
                    writeln!(
                        out,
                        "  %t{s1} = insertvalue %VeloSlice zeroinitializer, ptr %t{sptr}, 0"
                    )
                    .unwrap();
                    writeln!(
                        out,
                        "  %t{s2} = insertvalue %VeloSlice %t{s1}, i64 %t{slen}, 1"
                    )
                    .unwrap();
                    writeln!(out, "  store %VeloSlice %t{s2}, ptr %val_{dst}").unwrap();
                }
                InstKind::SliceSub { slice, start, end } => {
                    let elem_ty = match &inst.ty {
                        IrType::Slice(e) | IrType::MutSlice(e) => e.as_ref().clone(),
                        _ => IrType::Unit,
                    };
                    let (esz, _) = llvm_type_size_align(module, &elem_ty);
                    let sv = next_tmp();
                    let sdata = next_tmp();
                    let cur_len = next_tmp();
                    let vs = next_tmp();
                    let ve = next_tmp();
                    let boff = next_tmp();
                    let nptr = next_tmp();
                    let nlen = next_tmp();
                    let s1 = next_tmp();
                    let s2 = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloSlice, ptr %val_{}", slice.0).unwrap();
                    writeln!(out, "  %t{sdata} = extractvalue %VeloSlice %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{cur_len} = extractvalue %VeloSlice %t{sv}, 1").unwrap();
                    writeln!(out, "  %t{vs} = load i64, ptr %val_{}", start.0).unwrap();
                    writeln!(out, "  %t{ve} = load i64, ptr %val_{}", end.0).unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_3_slice_check_bounds(i64 %t{cur_len}, i64 %t{vs}, i64 %t{ve})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{boff} = mul i64 %t{vs}, {esz}").unwrap();
                    writeln!(
                        out,
                        "  %t{nptr} = getelementptr i8, ptr %t{sdata}, i64 %t{boff}"
                    )
                    .unwrap();
                    writeln!(out, "  %t{nlen} = sub i64 %t{ve}, %t{vs}").unwrap();
                    writeln!(
                        out,
                        "  %t{s1} = insertvalue %VeloSlice zeroinitializer, ptr %t{nptr}, 0"
                    )
                    .unwrap();
                    writeln!(
                        out,
                        "  %t{s2} = insertvalue %VeloSlice %t{s1}, i64 %t{nlen}, 1"
                    )
                    .unwrap();
                    writeln!(out, "  store %VeloSlice %t{s2}, ptr %val_{dst}").unwrap();
                }
                InstKind::SliceLen(slice) => {
                    let sv = next_tmp();
                    let lv = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloSlice, ptr %val_{}", slice.0).unwrap();
                    writeln!(out, "  %t{lv} = extractvalue %VeloSlice %t{sv}, 1").unwrap();
                    writeln!(out, "  store i64 %t{lv}, ptr %val_{dst}").unwrap();
                }
                InstKind::SliceGet { slice, index } => {
                    let (esz, _) = llvm_type_size_align(module, &inst.ty);
                    let sv = next_tmp();
                    let sdata = next_tmp();
                    let slen = next_tmp();
                    let iv = next_tmp();
                    let ep = next_tmp();
                    let ev = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloSlice, ptr %val_{}", slice.0).unwrap();
                    writeln!(out, "  %t{sdata} = extractvalue %VeloSlice %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{slen} = extractvalue %VeloSlice %t{sv}, 1").unwrap();
                    writeln!(out, "  %t{iv} = load i64, ptr %val_{}", index.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_slice_elem_ptr_inl(ptr %t{sdata}, i64 %t{slen}, i64 {esz}, i64 %t{iv})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{ev} = load {dst_ty}, ptr %t{ep}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{ev}, ptr %val_{dst}").unwrap();
                }
                InstKind::SliceSet {
                    slice,
                    index,
                    value,
                } => {
                    let elem_ty = &val_types[value];
                    let (esz, _) = llvm_type_size_align(module, elem_ty);
                    let vty = llvm_type(elem_ty);
                    let sv = next_tmp();
                    let sdata = next_tmp();
                    let slen = next_tmp();
                    let iv = next_tmp();
                    let ep = next_tmp();
                    let ev = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloSlice, ptr %val_{}", slice.0).unwrap();
                    writeln!(out, "  %t{sdata} = extractvalue %VeloSlice %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{slen} = extractvalue %VeloSlice %t{sv}, 1").unwrap();
                    writeln!(out, "  %t{iv} = load i64, ptr %val_{}", index.0).unwrap();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_slice_elem_ptr_inl(ptr %t{sdata}, i64 %t{slen}, i64 {esz}, i64 %t{iv})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{ev} = load {vty}, ptr %val_{}", value.0).unwrap();
                    writeln!(out, "  store {vty} %t{ev}, ptr %t{ep}").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::SliceSwap { slice, i, j } => {
                    let elem_ty = match &val_types[slice] {
                        IrType::MutSlice(e) | IrType::Slice(e) => e.as_ref().clone(),
                        IrType::Ref { inner, .. } => match inner.as_ref() {
                            IrType::MutSlice(e) | IrType::Slice(e) => e.as_ref().clone(),
                            _ => IrType::Unit,
                        },
                        _ => IrType::Unit,
                    };
                    let (esz, _) = llvm_type_size_align(module, &elem_ty);
                    let elty = llvm_type(&elem_ty);
                    let sv = next_tmp();
                    let sdata = next_tmp();
                    let slen = next_tmp();
                    let ti = next_tmp();
                    let tj = next_tmp();
                    let pi = next_tmp();
                    let pj = next_tmp();
                    let vi = next_tmp();
                    let vj = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloSlice, ptr %val_{}", slice.0).unwrap();
                    writeln!(out, "  %t{sdata} = extractvalue %VeloSlice %t{sv}, 0").unwrap();
                    writeln!(out, "  %t{slen} = extractvalue %VeloSlice %t{sv}, 1").unwrap();
                    writeln!(out, "  %t{ti} = load i64, ptr %val_{}", i.0).unwrap();
                    writeln!(out, "  %t{tj} = load i64, ptr %val_{}", j.0).unwrap();
                    writeln!(
                        out,
                        "  %t{pi} = call ptr @velo_slice_elem_ptr_inl(ptr %t{sdata}, i64 %t{slen}, i64 {esz}, i64 %t{ti})"
                    )
                    .unwrap();
                    writeln!(
                        out,
                        "  %t{pj} = call ptr @velo_slice_elem_ptr_inl(ptr %t{sdata}, i64 %t{slen}, i64 {esz}, i64 %t{tj})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{vi} = load {elty}, ptr %t{pi}").unwrap();
                    writeln!(out, "  %t{vj} = load {elty}, ptr %t{pj}").unwrap();
                    writeln!(out, "  store {elty} %t{vj}, ptr %t{pi}").unwrap();
                    writeln!(out, "  store {elty} %t{vi}, ptr %t{pj}").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::SliceAsImmut(s) => {
                    let sv = next_tmp();
                    writeln!(out, "  %t{sv} = load %VeloSlice, ptr %val_{}", s.0).unwrap();
                    writeln!(out, "  store %VeloSlice %t{sv}, ptr %val_{dst}").unwrap();
                }

                // First-class functions & closures (`%VeloFn = type { ptr, ptr }`)
                InstKind::ClosureEnvNew { struct_id, fields } => {
                    let (sz, align) = llvm_type_size_align(module, &IrType::Struct(*struct_id));
                    let ep = next_tmp();
                    writeln!(
                        out,
                        "  %t{ep} = call ptr @velo_abi_v0_3_alloc(i64 {sz}, i64 {align})"
                    )
                    .unwrap();
                    for (i, fv) in fields.iter().enumerate() {
                        let fty = llvm_type(&val_types[fv]);
                        let fp = next_tmp();
                        let tl = next_tmp();
                        writeln!(
                            out,
                            "  %t{fp} = getelementptr %VeloStruct_{}, ptr %t{ep}, i32 0, i32 {i}",
                            struct_id.0
                        )
                        .unwrap();
                        writeln!(out, "  %t{tl} = load {fty}, ptr %val_{}", fv.0).unwrap();
                        writeln!(out, "  store {fty} %t{tl}, ptr %t{fp}").unwrap();
                    }
                    writeln!(out, "  store ptr %t{ep}, ptr %val_{dst}").unwrap();
                }
                InstKind::ClosureEnvGet {
                    env,
                    struct_id,
                    field_index,
                } => {
                    let ep = next_tmp();
                    let fp = next_tmp();
                    let fv = next_tmp();
                    writeln!(out, "  %t{ep} = load ptr, ptr %val_{}", env.0).unwrap();
                    writeln!(
                        out,
                        "  %t{fp} = getelementptr %VeloStruct_{}, ptr %t{ep}, i32 0, i32 {field_index}",
                        struct_id.0
                    )
                    .unwrap();
                    writeln!(out, "  %t{fv} = load {dst_ty}, ptr %t{fp}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{fv}, ptr %val_{dst}").unwrap();
                }
                InstKind::MakeClosure { func, env } => {
                    let sym = &fn_names[func];
                    let t1 = next_tmp();
                    writeln!(
                        out,
                        "  %t{t1} = insertvalue %VeloFn zeroinitializer, ptr {sym}, 0"
                    )
                    .unwrap();
                    if let Some(ev) = env {
                        let tep = next_tmp();
                        let t2 = next_tmp();
                        writeln!(out, "  %t{tep} = load ptr, ptr %val_{}", ev.0).unwrap();
                        writeln!(
                            out,
                            "  %t{t2} = insertvalue %VeloFn %t{t1}, ptr %t{tep}, 1"
                        )
                        .unwrap();
                        writeln!(out, "  store %VeloFn %t{t2}, ptr %val_{dst}").unwrap();
                    } else {
                        writeln!(out, "  store %VeloFn %t{t1}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::BatchStart { calls, arg, len } => {
                    regions.emit_batch_start(dst, *calls, *arg, *len, out, &mut next_tmp);
                }
                InstKind::BatchNext { batch, index } => {
                    next_call = regions.has_batch(*batch).then_some((*batch, *index));
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::BatchEnd(batch) => {
                    regions.emit_batch_end(*batch, out, &mut next_tmp);
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::CallIndirect { callee, args } => {
                    let batched = next_call.take().map(|(batch, index)| {
                        regions.emit_batch_call(batch, index, &inst.ty, dst, out, &mut next_tmp)
                    });
                    let cfn = next_tmp();
                    let fnp = next_tmp();
                    let envp = next_tmp();
                    writeln!(out, "  %t{cfn} = load %VeloFn, ptr %val_{}", callee.0).unwrap();
                    writeln!(out, "  %t{fnp} = extractvalue %VeloFn %t{cfn}, 0").unwrap();
                    writeln!(out, "  %t{envp} = extractvalue %VeloFn %t{cfn}, 1").unwrap();
                    let mut loaded = Vec::with_capacity(args.len());
                    for a in args {
                        let aty = llvm_type(&val_types[a]);
                        let ta = next_tmp();
                        writeln!(out, "  %t{ta} = load {aty}, ptr %val_{}", a.0).unwrap();
                        loaded.push((aty, ta));
                    }
                    let tr = next_tmp();
                    write!(out, "  %t{tr} = call {dst_ty} %t{fnp}(ptr %t{envp}").unwrap();
                    for (aty, ta) in &loaded {
                        write!(out, ", {aty} %t{ta}").unwrap();
                    }
                    writeln!(out, ")").unwrap();
                    writeln!(out, "  store {dst_ty} %t{tr}, ptr %val_{dst}").unwrap();
                    if let Some(done) = batched {
                        writeln!(out, "  br label %{done}\n{done}:").unwrap();
                    }
                }

                // DynamicMoney (`%VeloDynMoney = type { %VeloStr, %VeloDec }`)
                InstKind::MakeDynamicMoney { currency, amount } => {
                    let cs = next_tmp();
                    let da = next_tmp();
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{cs} = load %VeloStr, ptr %val_{}", currency.0).unwrap();
                    writeln!(out, "  %t{da} = load %VeloDec, ptr %val_{}", amount.0).unwrap();
                    writeln!(
                        out,
                        "  %t{t1} = insertvalue %VeloDynMoney zeroinitializer, %VeloStr %t{cs}, 0"
                    )
                    .unwrap();
                    writeln!(
                        out,
                        "  %t{t2} = insertvalue %VeloDynMoney %t{t1}, %VeloDec %t{da}, 1"
                    )
                    .unwrap();
                    writeln!(out, "  store %VeloDynMoney %t{t2}, ptr %val_{dst}").unwrap();
                }
                InstKind::DynamicMoneyCurrency(v) => {
                    let base_ptr = if matches!(val_types[v], IrType::Ref { .. }) {
                        let tp = next_tmp();
                        writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", v.0).unwrap();
                        format!("%t{tp}")
                    } else {
                        format!("%val_{}", v.0)
                    };
                    let fp = next_tmp();
                    let fv = next_tmp();
                    writeln!(
                        out,
                        "  %t{fp} = getelementptr %VeloDynMoney, ptr {base_ptr}, i32 0, i32 0"
                    )
                    .unwrap();
                    writeln!(out, "  %t{fv} = load %VeloStr, ptr %t{fp}").unwrap();
                    writeln!(out, "  store %VeloStr %t{fv}, ptr %val_{dst}").unwrap();
                }
                InstKind::DynamicMoneyAmount(v) => {
                    let base_ptr = if matches!(val_types[v], IrType::Ref { .. }) {
                        let tp = next_tmp();
                        writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", v.0).unwrap();
                        format!("%t{tp}")
                    } else {
                        format!("%val_{}", v.0)
                    };
                    let fp = next_tmp();
                    let fv = next_tmp();
                    writeln!(
                        out,
                        "  %t{fp} = getelementptr %VeloDynMoney, ptr {base_ptr}, i32 0, i32 1"
                    )
                    .unwrap();
                    writeln!(out, "  %t{fv} = load %VeloDec, ptr %t{fp}").unwrap();
                    writeln!(out, "  store %VeloDec %t{fv}, ptr %val_{dst}").unwrap();
                }

                // First-class Option<T> (`{ i32, T }` where 0 = None, 1 = Some)
                InstKind::MakeNone => {
                    writeln!(out, "  store {dst_ty} zeroinitializer, ptr %val_{dst}").unwrap();
                }
                InstKind::MakeSome(val) => {
                    let vty = llvm_type(&val_types[val]);
                    let tv = next_tmp();
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{tv} = load {vty}, ptr %val_{}", val.0).unwrap();
                    writeln!(out, "  %t{t1} = insertvalue {dst_ty} zeroinitializer, i32 1, 0").unwrap();
                    writeln!(out, "  %t{t2} = insertvalue {dst_ty} %t{t1}, {vty} %t{tv}, 1").unwrap();
                    writeln!(out, "  store {dst_ty} %t{t2}, ptr %val_{dst}").unwrap();
                }
                InstKind::OptionIsSome(opt) => {
                    let oty = &val_types[opt];
                    let base_ptr = if matches!(oty, IrType::Ref { .. }) {
                        let tp = next_tmp();
                        writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", opt.0).unwrap();
                        format!("%t{tp}")
                    } else {
                        format!("%val_{}", opt.0)
                    };
                    let ttag = next_tmp();
                    let tcmp = next_tmp();
                    let tres = next_tmp();
                    writeln!(out, "  %t{ttag} = load i32, ptr {base_ptr}").unwrap();
                    writeln!(out, "  %t{tcmp} = icmp ne i32 %t{ttag}, 0").unwrap();
                    writeln!(out, "  %t{tres} = zext i1 %t{tcmp} to i32").unwrap();
                    writeln!(out, "  store i32 %t{tres}, ptr %val_{dst}").unwrap();
                }
                InstKind::OptionUnwrap(opt) => {
                    let oty = &val_types[opt];
                    let (base_ptr, opt_agg_ty) = match oty {
                        IrType::Ref { inner, .. } => {
                            let tp = next_tmp();
                            writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", opt.0).unwrap();
                            (format!("%t{tp}"), llvm_type(inner))
                        }
                        other => (format!("%val_{}", opt.0), llvm_type(other)),
                    };
                    let ttag = next_tmp();
                    let tis_none = next_tmp();
                    let lbl = next_tmp();
                    writeln!(out, "  %t{ttag} = load i32, ptr {base_ptr}").unwrap();
                    writeln!(out, "  %t{tis_none} = icmp eq i32 %t{ttag}, 0").unwrap();
                    writeln!(
                        out,
                        "  br i1 %t{tis_none}, label %opt_fail_{lbl}, label %opt_ok_{lbl}"
                    )
                    .unwrap();
                    writeln!(out, "opt_fail_{lbl}:").unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_trap(i32 {})",
                        AbiStatus::UnwrapNone as i32
                    )
                    .unwrap();
                    writeln!(out, "  unreachable").unwrap();
                    writeln!(out, "opt_ok_{lbl}:").unwrap();
                    let fp = next_tmp();
                    let fv = next_tmp();
                    writeln!(
                        out,
                        "  %t{fp} = getelementptr {opt_agg_ty}, ptr {base_ptr}, i32 0, i32 1"
                    )
                    .unwrap();
                    writeln!(out, "  %t{fv} = load {dst_ty}, ptr %t{fp}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{fv}, ptr %val_{dst}").unwrap();
                }

                // Algebraic Enums (ADT tagged union: tag:i32 @ 0 + payload @ byte 8)
                InstKind::EnumNew {
                    enum_id,
                    variant,
                    fields,
                } => {
                    writeln!(out, "  store {dst_ty} zeroinitializer, ptr %val_{dst}").unwrap();
                    writeln!(out, "  store i32 {variant}, ptr %val_{dst}").unwrap();
                    for (i, fv) in fields.iter().enumerate() {
                        let fty = llvm_type(&val_types[fv]);
                        let fp = next_tmp();
                        let tl = next_tmp();
                        writeln!(
                            out,
                            "  %t{fp} = getelementptr %VeloEnum_{}_v{variant}, ptr %val_{dst}, i32 0, i32 {}",
                            enum_id.0,
                            2 + i
                        )
                        .unwrap();
                        writeln!(out, "  %t{tl} = load {fty}, ptr %val_{}", fv.0).unwrap();
                        writeln!(out, "  store {fty} %t{tl}, ptr %t{fp}").unwrap();
                    }
                }
                InstKind::EnumTag(v) => {
                    let base_ptr = if matches!(val_types[v], IrType::Ref { .. }) {
                        let tp = next_tmp();
                        writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", v.0).unwrap();
                        format!("%t{tp}")
                    } else {
                        format!("%val_{}", v.0)
                    };
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{t1} = load i32, ptr {base_ptr}").unwrap();
                    writeln!(out, "  %t{t2} = zext i32 %t{t1} to i64").unwrap();
                    writeln!(out, "  store i64 %t{t2}, ptr %val_{dst}").unwrap();
                }
                InstKind::EnumField {
                    base,
                    variant,
                    field_index,
                } => {
                    let bty = &val_types[base];
                    let (base_ptr, eid) = match bty {
                        IrType::Ref { inner, .. } => {
                            let tp = next_tmp();
                            writeln!(out, "  %t{tp} = load ptr, ptr %val_{}", base.0).unwrap();
                            let IrType::Enum(eid) = inner.as_ref() else {
                                unreachable!("verified enum_field target");
                            };
                            (format!("%t{tp}"), *eid)
                        }
                        IrType::Enum(eid) => (format!("%val_{}", base.0), *eid),
                        _ => unreachable!("verified enum_field target"),
                    };
                    let fp = next_tmp();
                    let fv = next_tmp();
                    writeln!(
                        out,
                        "  %t{fp} = getelementptr %VeloEnum_{}_v{variant}, ptr {base_ptr}, i32 0, i32 {}",
                        eid.0,
                        2 + field_index
                    )
                    .unwrap();
                    writeln!(out, "  %t{fv} = load {dst_ty}, ptr %t{fp}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{fv}, ptr %val_{dst}").unwrap();
                }

                // Result<T, E> — unified generic `{ i32, i32, T }` (and `%VeloDecRes` for decimals)
                InstKind::MakeOk(val) => {
                    let vty = llvm_type(&val_types[val]);
                    let tv = next_tmp();
                    let tr = next_tmp();
                    writeln!(out, "  %t{tv} = load {vty}, ptr %val_{}", val.0).unwrap();
                    writeln!(
                        out,
                        "  %t{tr} = insertvalue {dst_ty} zeroinitializer, {vty} %t{tv}, 2"
                    )
                    .unwrap();
                    writeln!(out, "  store {dst_ty} %t{tr}, ptr %val_{dst}").unwrap();
                }
                InstKind::MakeErr(val) => {
                    let te = next_tmp();
                    let t1 = next_tmp();
                    let tr = next_tmp();
                    writeln!(out, "  %t{te} = load i32, ptr %val_{}", val.0).unwrap();
                    writeln!(out, "  %t{t1} = insertvalue {dst_ty} zeroinitializer, i32 1, 0").unwrap();
                    writeln!(out, "  %t{tr} = insertvalue {dst_ty} %t{t1}, i32 %t{te}, 1").unwrap();
                    writeln!(out, "  store {dst_ty} %t{tr}, ptr %val_{dst}").unwrap();
                }
                InstKind::ResultIsOk(res) | InstKind::ResultIsErr(res) => {
                    let rty = llvm_type(&val_types[res]);
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    let t4 = next_tmp();
                    let pred = if matches!(inst.kind, InstKind::ResultIsOk(_)) {
                        "eq"
                    } else {
                        "ne"
                    };
                    writeln!(out, "  %t{t1} = load {rty}, ptr %val_{}", res.0).unwrap();
                    writeln!(out, "  %t{t2} = extractvalue {rty} %t{t1}, 0").unwrap();
                    writeln!(out, "  %t{t3} = icmp {pred} i32 %t{t2}, 0").unwrap();
                    writeln!(out, "  %t{t4} = zext i1 %t{t3} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t4}, ptr %val_{dst}").unwrap();
                }
                InstKind::ResultUnwrap(res) => {
                    let rty = llvm_type(&val_types[res]);
                    let t1 = next_tmp();
                    let ttag = next_tmp();
                    let terr = next_tmp();
                    let lbl = next_tmp();
                    writeln!(out, "  %t{t1} = load {rty}, ptr %val_{}", res.0).unwrap();
                    writeln!(out, "  %t{ttag} = extractvalue {rty} %t{t1}, 0").unwrap();
                    writeln!(out, "  %t{terr} = icmp ne i32 %t{ttag}, 0").unwrap();
                    writeln!(out, "  br i1 %t{terr}, label %unwrap_fail_{lbl}, label %unwrap_ok_{lbl}").unwrap();
                    writeln!(out, "unwrap_fail_{lbl}:").unwrap();
                    let tst = next_tmp();
                    writeln!(out, "  %t{tst} = extractvalue {rty} %t{t1}, 1").unwrap();
                    writeln!(out, "  call void @velo_abi_v0_1_trap(i32 %t{tst})").unwrap();
                    writeln!(out, "  unreachable").unwrap();
                    writeln!(out, "unwrap_ok_{lbl}:").unwrap();
                    let tpay = next_tmp();
                    writeln!(out, "  %t{tpay} = extractvalue {rty} %t{t1}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{tpay}, ptr %val_{dst}").unwrap();
                }
                InstKind::ResultUnwrapErr(res) => {
                    let rty = llvm_type(&val_types[res]);
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{t1} = load {rty}, ptr %val_{}", res.0).unwrap();
                    writeln!(out, "  %t{t2} = extractvalue {rty} %t{t1}, 1").unwrap();
                    writeln!(out, "  store i32 %t{t2}, ptr %val_{dst}").unwrap();
                }

                // Financial Money<C> & Rate<From, To> (zero-overhead wrapper over %VeloDec)
                InstKind::MakeMoney { amount, .. }
                | InstKind::MoneyAmount(amount)
                | InstKind::MakeRate { factor: amount, .. } => {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load %VeloDec, ptr %val_{}", amount.0).unwrap();
                    writeln!(out, "  store %VeloDec %t{t}, ptr %val_{dst}").unwrap();
                }
                InstKind::MoneyConvert { money, rate, scale, mode } => {
                    let prod = next_tmp();
                    let ts = next_tmp();
                    let ts32 = next_tmp();
                    let tm = next_tmp();
                    writeln!(out, "  %t{prod} = alloca %VeloDec").unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_dec_mul(ptr %val_{}, ptr %val_{}, ptr %t{prod})",
                        money.0, rate.0
                    )
                    .unwrap();
                    writeln!(out, "  %t{ts} = load i64, ptr %val_{}", scale.0).unwrap();
                    writeln!(out, "  %t{ts32} = trunc i64 %t{ts} to i32").unwrap();
                    writeln!(out, "  %t{tm} = load i32, ptr %val_{}", mode.0).unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_dec_round(ptr %t{prod}, i32 %t{ts32}, i32 %t{tm}, ptr %val_{dst})"
                    )
                    .unwrap();
                }

                // Calls & I/O
                InstKind::Call { callee, args } => {
                    let callee_fn = &module.functions[callee.0 as usize];
                    let callee_extern = callee_fn.extern_abi.is_some();
                    let callee_indirect_ret =
                        callee_extern && is_c_abi_indirect(&callee_fn.return_type);
                    let mut call_args = Vec::with_capacity(args.len() + 1);
                    for a in args {
                        let ir_a = &val_types[a];
                        if callee_extern && is_c_abi_indirect(ir_a) {
                            call_args.push(format!("ptr %val_{}", a.0));
                        } else {
                            let aty = llvm_type(ir_a);
                            let ta = next_tmp();
                            writeln!(out, "  %t{ta} = load {aty}, ptr %val_{}", a.0).unwrap();
                            call_args.push(format!("{aty} %t{ta}"));
                        }
                    }
                    if callee_indirect_ret {
                        call_args.push(format!("ptr %val_{dst}"));
                        writeln!(
                            out,
                            "  call void {}({})",
                            fn_names[callee],
                            call_args.join(", ")
                        )
                        .unwrap();
                    } else if callee_extern && callee_fn.return_type == IrType::Unit {
                        writeln!(
                            out,
                            "  call void {}({})",
                            fn_names[callee],
                            call_args.join(", ")
                        )
                        .unwrap();
                        writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                    } else {
                        let tr = next_tmp();
                        let mark = regions.emit_call_start(*callee, out, &mut next_tmp);
                        writeln!(
                            out,
                            "  %t{tr} = call {dst_ty} {}({})",
                            fn_names[callee],
                            call_args.join(", ")
                        )
                        .unwrap();
                        writeln!(out, "  store {dst_ty} %t{tr}, ptr %val_{dst}").unwrap();
                        if let Some(mark) = mark {
                            regions.emit_call_end(&inst.ty, mark, dst, out, &mut next_tmp);
                        }
                    }
                }
                InstKind::ExternCall { callee, args } => {
                    let ext_fn = &module.extern_functions[callee.0 as usize];
                    let ext_indirect_ret = is_c_abi_indirect(&ext_fn.return_type);
                    let mut call_args = Vec::with_capacity(args.len() + 1);
                    for a in args {
                        let ir_a = &val_types[a];
                        if is_c_abi_indirect(ir_a) {
                            call_args.push(format!("ptr %val_{}", a.0));
                        } else {
                            let aty = llvm_type(ir_a);
                            let ta = next_tmp();
                            writeln!(out, "  %t{ta} = load {aty}, ptr %val_{}", a.0).unwrap();
                            call_args.push(format!("{aty} %t{ta}"));
                        }
                    }
                    if ext_indirect_ret {
                        call_args.push(format!("ptr %val_{dst}"));
                        writeln!(
                            out,
                            "  call void @{}({})",
                            ext_fn.link_name,
                            call_args.join(", ")
                        )
                        .unwrap();
                    } else if ext_fn.return_type == IrType::Unit {
                        writeln!(
                            out,
                            "  call void @{}({})",
                            ext_fn.link_name,
                            call_args.join(", ")
                        )
                        .unwrap();
                        writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                    } else {
                        let tr = next_tmp();
                        writeln!(
                            out,
                            "  %t{tr} = call {dst_ty} @{}({})",
                            ext_fn.link_name,
                            call_args.join(", ")
                        )
                        .unwrap();
                        writeln!(out, "  store {dst_ty} %t{tr}, ptr %val_{dst}").unwrap();
                    }
                }
                InstKind::PrintStr(v) => {
                    let ts = next_tmp();
                    let tp = next_tmp();
                    let tl = next_tmp();
                    writeln!(out, "  %t{ts} = load %VeloStr, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{tp} = extractvalue %VeloStr %t{ts}, 0").unwrap();
                    writeln!(out, "  %t{tl} = extractvalue %VeloStr %t{ts}, 1").unwrap();
                    writeln!(out, "  call void @velo_abi_v0_1_print_str(ptr %t{tp}, i64 %t{tl})").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::IoEprintStr(v) => {
                    let ts = next_tmp();
                    let tp = next_tmp();
                    let tl = next_tmp();
                    writeln!(out, "  %t{ts} = load %VeloStr, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{tp} = extractvalue %VeloStr %t{ts}, 0").unwrap();
                    writeln!(out, "  %t{tl} = extractvalue %VeloStr %t{ts}, 1").unwrap();
                    writeln!(out, "  call void @velo_abi_v0_4_io_eprint_str(ptr %t{tp}, i64 %t{tl})").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::Sys { op, args } => {
                    emit_sys(*op, args, &inst.ty, dst, &val_types, out, &mut next_tmp);
                }
                InstKind::FsReadBytes(path) => {
                    let ps = next_tmp();
                    let pp = next_tmp();
                    let pl = next_tmp();
                    let out_v = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let vp = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{ps} = load %VeloStr, ptr %val_{}", path.0).unwrap();
                    writeln!(out, "  %t{pp} = extractvalue %VeloStr %t{ps}, 0").unwrap();
                    writeln!(out, "  %t{pl} = extractvalue %VeloStr %t{ps}, 1").unwrap();
                    writeln!(out, "  %t{out_v} = alloca ptr").unwrap();
                    writeln!(out, "  store ptr null, ptr %t{out_v}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_fs_read_bytes(ptr %t{pp}, i64 %t{pl}, ptr %t{out_v})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{vp} = load ptr, ptr %t{out_v}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, ptr %t{vp}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::FsWriteBytes { path, data } => {
                    let ps = next_tmp();
                    let pp = next_tmp();
                    let pl = next_tmp();
                    let sl = next_tmp();
                    let dp = next_tmp();
                    let dl = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    writeln!(out, "  %t{ps} = load %VeloStr, ptr %val_{}", path.0).unwrap();
                    writeln!(out, "  %t{pp} = extractvalue %VeloStr %t{ps}, 0").unwrap();
                    writeln!(out, "  %t{pl} = extractvalue %VeloStr %t{ps}, 1").unwrap();
                    writeln!(out, "  %t{sl} = load %VeloSlice, ptr %val_{}", data.0).unwrap();
                    writeln!(out, "  %t{dp} = extractvalue %VeloSlice %t{sl}, 0").unwrap();
                    writeln!(out, "  %t{dl} = extractvalue %VeloSlice %t{sl}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_fs_write_bytes(ptr %t{pp}, i64 %t{pl}, ptr %t{dp}, i64 %t{dl})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r2}, ptr %val_{dst}").unwrap();
                }
                InstKind::FsExists(path) => {
                    let ps = next_tmp();
                    let pp = next_tmp();
                    let pl = next_tmp();
                    let out_b = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let bv = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{ps} = load %VeloStr, ptr %val_{}", path.0).unwrap();
                    writeln!(out, "  %t{pp} = extractvalue %VeloStr %t{ps}, 0").unwrap();
                    writeln!(out, "  %t{pl} = extractvalue %VeloStr %t{ps}, 1").unwrap();
                    writeln!(out, "  %t{out_b} = alloca i32").unwrap();
                    writeln!(out, "  store i32 0, ptr %t{out_b}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_fs_exists(ptr %t{pp}, i64 %t{pl}, ptr %t{out_b})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{bv} = load i32, ptr %t{out_b}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, i32 %t{bv}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::IoReadLineBytes => {
                    let out_v = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let vp = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{out_v} = alloca ptr").unwrap();
                    writeln!(out, "  store ptr null, ptr %t{out_v}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_io_read_line_bytes(ptr %t{out_v})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{vp} = load ptr, ptr %t{out_v}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, ptr %t{vp}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::EnvArgs => {
                    let out_v = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let vp = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{out_v} = alloca ptr").unwrap();
                    writeln!(out, "  store ptr null, ptr %t{out_v}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_env_args(ptr %t{out_v})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{vp} = load ptr, ptr %t{out_v}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, ptr %t{vp}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::EnvVar(name) => {
                    let ns = next_tmp();
                    let np = next_tmp();
                    let nl = next_tmp();
                    let out_s = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let sload = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{ns} = load %VeloStr, ptr %val_{}", name.0).unwrap();
                    writeln!(out, "  %t{np} = extractvalue %VeloStr %t{ns}, 0").unwrap();
                    writeln!(out, "  %t{nl} = extractvalue %VeloStr %t{ns}, 1").unwrap();
                    writeln!(out, "  %t{out_s} = alloca %VeloStr").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_env_var(ptr %t{np}, i64 %t{nl}, ptr %t{out_s})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{sload} = load %VeloStr, ptr %t{out_s}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, %VeloStr %t{sload}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::ProcessExit(code) => {
                    let c = next_tmp();
                    writeln!(out, "  %t{c} = load i32, ptr %val_{}", code.0).unwrap();
                    writeln!(out, "  call void @velo_abi_v0_4_process_exit(i32 %t{c})").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::ClockNowMs => {
                    let [out_v, st, is_err, tag, ms, r1, r2, r3] = std::array::from_fn(|_| next_tmp());
                    writeln!(out, "  %t{out_v} = alloca i64").unwrap();
                    writeln!(out, "  store i64 0, ptr %t{out_v}").unwrap();
                    writeln!(out, "  %t{st} = call i32 @velo_abi_v0_9_clock_now_ms(ptr %t{out_v})").unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{ms} = load i64, ptr %t{out_v}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, i64 %t{ms}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::CryptoRandomBytes(len) => {
                    let lv = next_tmp();
                    let out_v = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let vp = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{lv} = load i64, ptr %val_{}", len.0).unwrap();
                    writeln!(out, "  %t{out_v} = alloca ptr").unwrap();
                    writeln!(out, "  store ptr null, ptr %t{out_v}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_crypto_random_bytes(i64 %t{lv}, ptr %t{out_v})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{vp} = load ptr, ptr %t{out_v}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, ptr %t{vp}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::UnsafeEffectBarrier => {
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::PtrNull => {
                    writeln!(out, "  store ptr null, ptr %val_{dst}").unwrap();
                }
                InstKind::PtrOf(src) => {
                    let deref = match &val_types[src] {
                        IrType::Ref { inner, .. } => inner.as_ref(),
                        other => other,
                    };
                    match deref {
                        IrType::Vec(_) => {
                            let vp = next_tmp();
                            let dp = next_tmp();
                            writeln!(out, "  %t{vp} = load ptr, ptr %val_{}", src.0).unwrap();
                            writeln!(
                                out,
                                "  %t{dp} = call ptr @velo_abi_v0_3_vec_data_ptr(ptr %t{vp})"
                            )
                            .unwrap();
                            writeln!(out, "  store ptr %t{dp}, ptr %val_{dst}").unwrap();
                        }
                        IrType::Slice(_) | IrType::MutSlice(_) => {
                            let sl = next_tmp();
                            let dp = next_tmp();
                            writeln!(out, "  %t{sl} = load %VeloSlice, ptr %val_{}", src.0)
                                .unwrap();
                            writeln!(out, "  %t{dp} = extractvalue %VeloSlice %t{sl}, 0").unwrap();
                            writeln!(out, "  store ptr %t{dp}, ptr %val_{dst}").unwrap();
                        }
                        _ => {
                            let bp = next_tmp();
                            writeln!(out, "  %t{bp} = load ptr, ptr %val_{}", src.0).unwrap();
                            writeln!(out, "  store ptr %t{bp}, ptr %val_{dst}").unwrap();
                        }
                    }
                }
                InstKind::PtrIsNull(p) => {
                    let pv = next_tmp();
                    let eq = next_tmp();
                    let b32 = next_tmp();
                    writeln!(out, "  %t{pv} = load ptr, ptr %val_{}", p.0).unwrap();
                    writeln!(out, "  %t{eq} = icmp eq ptr %t{pv}, null").unwrap();
                    writeln!(out, "  %t{b32} = zext i1 %t{eq} to i32").unwrap();
                    writeln!(out, "  store i32 %t{b32}, ptr %val_{dst}").unwrap();
                }
                InstKind::PtrCastConst(p) => {
                    let pv = next_tmp();
                    writeln!(out, "  %t{pv} = load ptr, ptr %val_{}", p.0).unwrap();
                    writeln!(out, "  store ptr %t{pv}, ptr %val_{dst}").unwrap();
                }
                InstKind::PtrOffset { ptr, delta } => {
                    let elem_ty = match &inst.ty {
                        IrType::RawPtr { inner, .. } => llvm_type(inner),
                        other => llvm_type(other),
                    };
                    let pv = next_tmp();
                    let dv = next_tmp();
                    let np = next_tmp();
                    writeln!(out, "  %t{pv} = load ptr, ptr %val_{}", ptr.0).unwrap();
                    writeln!(out, "  %t{dv} = load i64, ptr %val_{}", delta.0).unwrap();
                    writeln!(
                        out,
                        "  %t{np} = getelementptr {elem_ty}, ptr %t{pv}, i64 %t{dv}"
                    )
                    .unwrap();
                    writeln!(out, "  store ptr %t{np}, ptr %val_{dst}").unwrap();
                }
                // The pointer may be a device: every access happens, and in order (VELO-SPEC-050).
                InstKind::PtrRead(ptr) => {
                    let pv = next_tmp();
                    let v = next_tmp();
                    writeln!(out, "  %t{pv} = load ptr, ptr %val_{}", ptr.0).unwrap();
                    writeln!(out, "  %t{v} = load volatile {dst_ty}, ptr %t{pv}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{v}, ptr %val_{dst}").unwrap();
                }
                InstKind::PtrWrite { ptr, value } => {
                    let vty = llvm_type(&val_types[value]);
                    let pv = next_tmp();
                    let v = next_tmp();
                    writeln!(out, "  %t{pv} = load ptr, ptr %val_{}", ptr.0).unwrap();
                    writeln!(out, "  %t{v} = load {vty}, ptr %val_{}", value.0).unwrap();
                    writeln!(out, "  store volatile {vty} %t{v}, ptr %t{pv}").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::ArenaNew(cap) => {
                    let cv = next_tmp();
                    let out_a = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let ap = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{cv} = load i64, ptr %val_{}", cap.0).unwrap();
                    writeln!(out, "  %t{out_a} = alloca ptr").unwrap();
                    writeln!(out, "  store ptr null, ptr %t{out_a}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_arena_new(i64 %t{cv}, ptr %t{out_a})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{ap} = load ptr, ptr %t{out_a}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, ptr %t{ap}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::ArenaCap(a) => {
                    let ap = next_tmp();
                    let r = next_tmp();
                    writeln!(out, "  %t{ap} = load ptr, ptr %val_{}", a.0).unwrap();
                    writeln!(out, "  %t{r} = call i64 @velo_abi_v0_4_arena_cap(ptr %t{ap})").unwrap();
                    writeln!(out, "  store i64 %t{r}, ptr %val_{dst}").unwrap();
                }
                InstKind::ArenaUsed(a) => {
                    let ap = next_tmp();
                    let r = next_tmp();
                    writeln!(out, "  %t{ap} = load ptr, ptr %val_{}", a.0).unwrap();
                    writeln!(out, "  %t{r} = call i64 @velo_abi_v0_4_arena_used(ptr %t{ap})").unwrap();
                    writeln!(out, "  store i64 %t{r}, ptr %val_{dst}").unwrap();
                }
                InstKind::ArenaReset { arena, zeroize } => {
                    let ap = next_tmp();
                    let z = if *zeroize { 1 } else { 0 };
                    writeln!(out, "  %t{ap} = load ptr, ptr %val_{}", arena.0).unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_4_arena_reset(ptr %t{ap}, i32 {z})"
                    )
                    .unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::ArenaAllocBytes { arena, size, align } => {
                    let ap = next_tmp();
                    let sv = next_tmp();
                    let av = next_tmp();
                    let out_p = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let dp = next_tmp();
                    let sl1 = next_tmp();
                    let sl2 = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{ap} = load ptr, ptr %val_{}", arena.0).unwrap();
                    writeln!(out, "  %t{sv} = load i64, ptr %val_{}", size.0).unwrap();
                    writeln!(out, "  %t{av} = load i64, ptr %val_{}", align.0).unwrap();
                    writeln!(out, "  %t{out_p} = alloca ptr").unwrap();
                    writeln!(out, "  store ptr null, ptr %t{out_p}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_arena_alloc(ptr %t{ap}, i64 %t{sv}, i64 %t{av}, ptr %t{out_p})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{dp} = load ptr, ptr %t{out_p}").unwrap();
                    writeln!(out, "  %t{sl1} = insertvalue %VeloSlice zeroinitializer, ptr %t{dp}, 0").unwrap();
                    writeln!(out, "  %t{sl2} = insertvalue %VeloSlice %t{sl1}, i64 %t{sv}, 1").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, %VeloSlice %t{sl2}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::ArenaAllocRaw { arena, size, align } => {
                    let ap = next_tmp();
                    let sv = next_tmp();
                    let av = next_tmp();
                    let out_p = next_tmp();
                    let st = next_tmp();
                    let is_err = next_tmp();
                    let tag = next_tmp();
                    let dp = next_tmp();
                    let r1 = next_tmp();
                    let r2 = next_tmp();
                    let r3 = next_tmp();
                    writeln!(out, "  %t{ap} = load ptr, ptr %val_{}", arena.0).unwrap();
                    writeln!(out, "  %t{sv} = load i64, ptr %val_{}", size.0).unwrap();
                    writeln!(out, "  %t{av} = load i64, ptr %val_{}", align.0).unwrap();
                    writeln!(out, "  %t{out_p} = alloca ptr").unwrap();
                    writeln!(out, "  store ptr null, ptr %t{out_p}").unwrap();
                    writeln!(
                        out,
                        "  %t{st} = call i32 @velo_abi_v0_4_arena_alloc(ptr %t{ap}, i64 %t{sv}, i64 %t{av}, ptr %t{out_p})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{is_err} = icmp ne i32 %t{st}, 0").unwrap();
                    writeln!(out, "  %t{tag} = zext i1 %t{is_err} to i32").unwrap();
                    writeln!(out, "  %t{dp} = load ptr, ptr %t{out_p}").unwrap();
                    writeln!(out, "  %t{r1} = insertvalue {dst_ty} zeroinitializer, i32 %t{tag}, 0").unwrap();
                    writeln!(out, "  %t{r2} = insertvalue {dst_ty} %t{r1}, i32 %t{st}, 1").unwrap();
                    writeln!(out, "  %t{r3} = insertvalue {dst_ty} %t{r2}, ptr %t{dp}, 2").unwrap();
                    writeln!(out, "  store {dst_ty} %t{r3}, ptr %val_{dst}").unwrap();
                }
                InstKind::CryptoZeroize(buf) => {
                    let sl = next_tmp();
                    let dp = next_tmp();
                    let dl = next_tmp();
                    writeln!(out, "  %t{sl} = load %VeloSlice, ptr %val_{}", buf.0).unwrap();
                    writeln!(out, "  %t{dp} = extractvalue %VeloSlice %t{sl}, 0").unwrap();
                    writeln!(out, "  %t{dl} = extractvalue %VeloSlice %t{sl}, 1").unwrap();
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_4_crypto_zeroize(ptr %t{dp}, i64 %t{dl})"
                    )
                    .unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::CryptoCtEq { a, b } => {
                    let sa = next_tmp();
                    let ap = next_tmp();
                    let al = next_tmp();
                    let sb = next_tmp();
                    let bp = next_tmp();
                    let bl = next_tmp();
                    let eq = next_tmp();
                    writeln!(out, "  %t{sa} = load %VeloSlice, ptr %val_{}", a.0).unwrap();
                    writeln!(out, "  %t{ap} = extractvalue %VeloSlice %t{sa}, 0").unwrap();
                    writeln!(out, "  %t{al} = extractvalue %VeloSlice %t{sa}, 1").unwrap();
                    writeln!(out, "  %t{sb} = load %VeloSlice, ptr %val_{}", b.0).unwrap();
                    writeln!(out, "  %t{bp} = extractvalue %VeloSlice %t{sb}, 0").unwrap();
                    writeln!(out, "  %t{bl} = extractvalue %VeloSlice %t{sb}, 1").unwrap();
                    writeln!(
                        out,
                        "  %t{eq} = call i32 @velo_abi_v0_4_crypto_ct_eq(ptr %t{ap}, i64 %t{al}, ptr %t{bp}, i64 %t{bl})"
                    )
                    .unwrap();
                    writeln!(out, "  store i32 %t{eq}, ptr %val_{dst}").unwrap();
                }
                InstKind::CryptoCtSelect { choice, a, b } => {
                    let ch = next_tmp();
                    let av = next_tmp();
                    let bv = next_tmp();
                    let a64 = next_tmp();
                    let b64 = next_tmp();
                    let sel = next_tmp();
                    let trunc = next_tmp();
                    writeln!(out, "  %t{ch} = load i32, ptr %val_{}", choice.0).unwrap();
                    writeln!(out, "  %t{av} = load {dst_ty}, ptr %val_{}", a.0).unwrap();
                    writeln!(out, "  %t{bv} = load {dst_ty}, ptr %val_{}", b.0).unwrap();
                    writeln!(out, "  %t{a64} = zext {dst_ty} %t{av} to i64").unwrap();
                    writeln!(out, "  %t{b64} = zext {dst_ty} %t{bv} to i64").unwrap();
                    writeln!(
                        out,
                        "  %t{sel} = call i64 @velo_abi_v0_4_crypto_ct_select_u64(i32 %t{ch}, i64 %t{a64}, i64 %t{b64})"
                    )
                    .unwrap();
                    writeln!(out, "  %t{trunc} = trunc i64 %t{sel} to {dst_ty}").unwrap();
                    writeln!(out, "  store {dst_ty} %t{trunc}, ptr %val_{dst}").unwrap();
                }
                InstKind::ToStr(v) if val_types[v] == IrType::Decimal => {
                    writeln!(out, "  call void @velo_abi_v0_9_dec_to_str(ptr %val_{}, ptr %val_{dst})", v.0).unwrap();
                }
                InstKind::ToStr(v) => {
                    let vty = &val_types[v];
                    let ity = llvm_type(vty);
                    let mut t = next_tmp();
                    writeln!(out, "  %t{t} = load {ity}, ptr %val_{}", v.0).unwrap();
                    let (callee, aty) = if *vty == IrType::Bool {
                        ("bool", "i32")
                    } else {
                        let (callee, ext) = if vty.is_signed_int() { ("i64", "sext") } else { ("u64", "zext") };
                        if vty.int_bits().unwrap_or(64) < 64 {
                            let wide = next_tmp();
                            writeln!(out, "  %t{wide} = {ext} {ity} %t{t} to i64").unwrap();
                            t = wide;
                        }
                        (callee, "i64")
                    };
                    writeln!(out, "  call void @velo_abi_v0_9_{callee}_to_str({aty} %t{t}, ptr %val_{dst})").unwrap();
                }
                InstKind::PrintInt(v) => {
                    let vty = &val_types[v];
                    let ity = llvm_type(vty);
                    let bits = vty.int_bits().unwrap_or(64);
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load {ity}, ptr %val_{}", v.0).unwrap();
                    if vty.is_signed_int() {
                        let t64 = if bits < 64 {
                            let ext = next_tmp();
                            writeln!(out, "  %t{ext} = sext {ity} %t{t} to i64").unwrap();
                            ext
                        } else {
                            t
                        };
                        writeln!(out, "  call void @velo_abi_v0_1_print_i64(i64 %t{t64})").unwrap();
                    } else {
                        let t64 = if bits < 64 {
                            let ext = next_tmp();
                            writeln!(out, "  %t{ext} = zext {ity} %t{t} to i64").unwrap();
                            ext
                        } else {
                            t
                        };
                        writeln!(out, "  call void @velo_abi_v0_4_print_u64(i64 %t{t64})").unwrap();
                    }
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::PrintBool(v) => {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load i32, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  call void @velo_abi_v0_1_print_bool(i32 %t{t})").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::PrintDec(v) => {
                    writeln!(out, "  call void @velo_abi_v0_1_print_dec(ptr %val_{})", v.0).unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
                InstKind::Assert { cond, msg } => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let lbl = next_tmp();
                    writeln!(out, "  %t{t1} = load i32, ptr %val_{}", cond.0).unwrap();
                    writeln!(out, "  %t{t2} = icmp eq i32 %t{t1}, 0").unwrap();
                    writeln!(out, "  br i1 %t{t2}, label %assert_fail_{lbl}, label %assert_ok_{lbl}").unwrap();
                    writeln!(out, "assert_fail_{lbl}:").unwrap();
                    if let Some(sid) = msg {
                        let len = module.strings[sid.0 as usize].len();
                        writeln!(
                            out,
                            "  call void @velo_abi_v0_1_assert_fail(ptr @.vstr.{}, i64 {len})",
                            sid.0
                        )
                        .unwrap();
                    } else {
                        writeln!(out, "  call void @velo_abi_v0_1_assert_fail(ptr null, i64 0)").unwrap();
                    }
                    writeln!(out, "  unreachable").unwrap();
                    writeln!(out, "assert_ok_{lbl}:").unwrap();
                    writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
                }
            }
            if spec && let Some(pl) = &plan {
                let text = out.split_off(inst_start);
                emit_box_refs(pl, &scale_hints, &text, out, &mut next_tmp);
                out.push_str(&text);
            }
        }

        if let (Some(pl), true, Some(Terminator::Return(v))) = (&plan, spec, &bb.terminator)
            && pl.vals.contains(&v.0)
        {
            emit_box(pl, &scale_hints, true, v.0, out, &mut next_tmp);
        }
        match &bb.terminator {
            Some(Terminator::Return(v)) => {
                if is_indirect_extern_ret {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load {val_ret_ty}, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  store {val_ret_ty} %t{t}, ptr %out_ret").unwrap();
                    writeln!(out, "  ret void").unwrap();
                } else if is_void_extern {
                    writeln!(out, "  ret void").unwrap();
                } else {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load {val_ret_ty}, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  ret {val_ret_ty} %t{t}").unwrap();
                }
            }
            Some(Terminator::Jump(target)) => {
                regions.emit_edge(func, bb.id.0, target.0, out, &mut next_tmp);
                writeln!(out, "  br label %{pfx}{}", target.0).unwrap();
            }
            Some(Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            }) => {
                let t1 = next_tmp();
                let t2 = next_tmp();
                writeln!(out, "  %t{t1} = load i32, ptr %val_{}", cond.0).unwrap();
                writeln!(out, "  %t{t2} = icmp ne i32 %t{t1}, 0").unwrap();
                writeln!(out, "  br i1 %t{t2}, label %{pfx}{}, label %{pfx}{}", then_bb.0, else_bb.0).unwrap();
            }
            Some(Terminator::Trap(status)) => {
                writeln!(out, "  call void @velo_abi_v0_1_trap(i32 {})", *status as i32).unwrap();
                writeln!(out, "  unreachable").unwrap();
            }
            None => {
                writeln!(out, "  unreachable").unwrap();
            }
        }
    }
    if spec && let Some(pl) = &plan {
        emit_deopt_block(pl, &scale_hints, out, &mut next_tmp);
    }
    }

    writeln!(out, "}}").unwrap();
    hoist_allocas(out, entry_end);
}

/// Largest `Decimal` mantissa magnitude (`10^38 - 1`).
const DEC_MAX_MANTISSA: u128 = 99_999_999_999_999_999_999_999_999_999_999_999_999;

/// Unboxing plan of one function (VELO-SPEC-039 §2.5): hinted `Decimal` values and locals that
/// the specialized copy keeps as signed `i128` mantissas at their static scale.
struct UnboxPlan {
    /// Unboxed SSA values (`%uv_N`).
    vals: HashSet<u32>,
    /// Unboxed locals (`%ul_N`) and their static scale.
    locals: HashMap<u32, u8>,
    /// `+` / `-` / `*` results whose range check may deoptimize (resume points `g_rN`).
    sites: BTreeSet<u32>,
}

/// Decides which `Decimal` values stay unboxed: constants, `+`, `-`, `*`, negation and reads of
/// unboxed locals, all with a static scale hint; a local qualifies when it is never borrowed or
/// field-assigned and every assignment stores an unboxed value. Requires at least one
/// arithmetic site (otherwise the generic code is already optimal).
fn unbox_plan(func: &IrFunction, hints: &HashMap<u32, u8>) -> Option<UnboxPlan> {
    let mut vals: HashSet<u32> = HashSet::new();
    let mut local_ok: HashMap<u32, bool> = HashMap::new();
    for loc in &func.locals {
        if loc.ty == IrType::Decimal {
            local_ok.insert(loc.id.0, true);
        }
    }
    let mut n_insts = 0usize;
    for bb in &func.blocks {
        for inst in &bb.instructions {
            n_insts += 1;
            match &inst.kind {
                InstKind::Borrow { local, .. }
                | InstKind::BorrowField { local, .. }
                | InstKind::FieldSet { local, .. } => {
                    local_ok.insert(local.0, false);
                }
                _ => {}
            }
            if inst.ty == IrType::Decimal
                && hints.contains_key(&inst.result.0)
                && matches!(
                    inst.kind,
                    InstKind::ConstDecimal(_)
                        | InstKind::DecAdd(..)
                        | InstKind::DecSub(..)
                        | InstKind::DecMul(..)
                        | InstKind::DecNeg(_)
                        | InstKind::LocalGet(_)
                )
            {
                vals.insert(inst.result.0);
            }
        }
    }
    if n_insts > 4000 {
        return None;
    }
    // A local keeps one static scale: every assignment must store a hinted value of that scale.
    let mut local_scale: HashMap<u32, u8> = HashMap::new();
    for bb in &func.blocks {
        for inst in &bb.instructions {
            if let InstKind::LocalSet(l, v) = &inst.kind
                && local_ok.get(&l.0) == Some(&true)
            {
                match (hints.get(&v.0), local_scale.get(&l.0)) {
                    (Some(&sc), None) => {
                        local_scale.insert(l.0, sc);
                    }
                    (Some(&sc), Some(&prev)) if sc == prev => {}
                    _ => {
                        local_ok.insert(l.0, false);
                    }
                }
            }
        }
    }
    loop {
        let mut changed = false;
        for bb in &func.blocks {
            for inst in &bb.instructions {
                let d = inst.result.0;
                let keep = match &inst.kind {
                    InstKind::DecAdd(l, r) | InstKind::DecSub(l, r) | InstKind::DecMul(l, r) => {
                        vals.contains(&l.0) && vals.contains(&r.0)
                    }
                    InstKind::DecNeg(v) => vals.contains(&v.0),
                    InstKind::LocalGet(l) => local_ok.get(&l.0) == Some(&true),
                    InstKind::LocalSet(l, v) => {
                        if local_ok.get(&l.0) == Some(&true) && !vals.contains(&v.0) {
                            local_ok.insert(l.0, false);
                            changed = true;
                        }
                        true
                    }
                    _ => true,
                };
                if !keep && vals.remove(&d) {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut locals: HashMap<u32, u8> = HashMap::new();
    let mut sites: BTreeSet<u32> = BTreeSet::new();
    for bb in &func.blocks {
        for inst in &bb.instructions {
            match &inst.kind {
                InstKind::LocalSet(l, _) if local_ok.get(&l.0) == Some(&true) => {
                    if let Some(&sc) = local_scale.get(&l.0) {
                        locals.insert(l.0, sc);
                    }
                }
                InstKind::DecAdd(..) | InstKind::DecSub(..) | InstKind::DecMul(..)
                    if vals.contains(&inst.result.0) =>
                {
                    sites.insert(inst.result.0);
                }
                _ => {}
            }
        }
    }
    // A read of a local that is never assigned (or assigned only outside the plan) stays boxed.
    for bb in &func.blocks {
        for inst in &bb.instructions {
            if let InstKind::LocalGet(l) = &inst.kind
                && !locals.contains_key(&l.0)
            {
                vals.remove(&inst.result.0);
            }
        }
    }
    if sites.is_empty() {
        return None;
    }
    Some(UnboxPlan { vals, locals, sites })
}

/// `|x| <= m` for a signed `i128` as one unsigned comparison.
fn emit_abs_le(x: &str, m: u128, out: &mut String, next_tmp: &mut impl FnMut() -> u32) -> String {
    let t1 = next_tmp();
    let t2 = next_tmp();
    writeln!(out, "  %t{t1} = add i128 {x}, {m}").unwrap();
    writeln!(out, "  %t{t2} = icmp ule i128 %t{t1}, {}", 2 * m).unwrap();
    format!("%t{t2}")
}

/// Specialized-copy code for an unboxed instruction; `false` when the generic code applies.
fn emit_unboxed_inst(
    pl: &UnboxPlan,
    hints: &HashMap<u32, u8>,
    inst: &Instruction,
    out: &mut String,
    next_tmp: &mut impl FnMut() -> u32,
) -> bool {
    let dst = inst.result.0;
    match &inst.kind {
        InstKind::LocalSet(l, v) if pl.locals.contains_key(&l.0) => {
            let t = next_tmp();
            writeln!(out, "  %t{t} = load i128, ptr %uv_{}", v.0).unwrap();
            writeln!(out, "  store i128 %t{t}, ptr %ul_{}", l.0).unwrap();
            writeln!(out, "  store i32 0, ptr %val_{dst}").unwrap();
            return true;
        }
        _ => {}
    }
    if !pl.vals.contains(&dst) {
        return false;
    }
    match &inst.kind {
        InstKind::ConstDecimal(d) => {
            let (neg, mag, _) = d.into_sign_magnitude();
            let m = if neg { -(mag as i128) } else { mag as i128 };
            writeln!(out, "  store i128 {m}, ptr %uv_{dst}").unwrap();
        }
        InstKind::LocalGet(l) => {
            let t = next_tmp();
            writeln!(out, "  %t{t} = load i128, ptr %ul_{}", l.0).unwrap();
            writeln!(out, "  store i128 %t{t}, ptr %uv_{dst}").unwrap();
        }
        InstKind::DecNeg(v) => {
            let t = next_tmp();
            let r = next_tmp();
            writeln!(out, "  %t{t} = load i128, ptr %uv_{}", v.0).unwrap();
            writeln!(out, "  %t{r} = sub nsw i128 0, %t{t}").unwrap();
            writeln!(out, "  store i128 %t{r}, ptr %uv_{dst}").unwrap();
        }
        InstKind::DecAdd(l, r) | InstKind::DecSub(l, r) | InstKind::DecMul(l, r) => {
            let (sa, sb) = (hints[&l.0], hints[&r.0]);
            let ta = next_tmp();
            let tb = next_tmp();
            writeln!(out, "  %t{ta} = load i128, ptr %uv_{}", l.0).unwrap();
            writeln!(out, "  %t{tb} = load i128, ptr %uv_{}", r.0).unwrap();
            let mut conds: Vec<String> = Vec::new();
            let res = next_tmp();
            if let InstKind::DecMul(..) = inst.kind {
                // Exact in `i128` when both magnitudes are below `2^63`; larger ones deoptimize.
                for t in [ta, tb] {
                    let a = next_tmp();
                    let c = next_tmp();
                    writeln!(out, "  %t{a} = add i128 %t{t}, 9223372036854775808").unwrap();
                    writeln!(out, "  %t{c} = icmp ult i128 %t{a}, 18446744073709551616").unwrap();
                    conds.push(format!("%t{c}"));
                }
                writeln!(out, "  %t{res} = mul i128 %t{ta}, %t{tb}").unwrap();
            } else {
                // Align to the larger scale like the engine: an aligned operand above the
                // maximum mantissa would make the engine normalize, so it deoptimizes.
                let rs = sa.max(sb);
                let mut ops = Vec::new();
                for (t, sc) in [(ta, sa), (tb, sb)] {
                    let d = (rs - sc) as u32;
                    if d == 0 {
                        ops.push(format!("%t{t}"));
                    } else {
                        let f = 10u128.pow(d);
                        conds.push(emit_abs_le(&format!("%t{t}"), DEC_MAX_MANTISSA / f, out, next_tmp));
                        let m = next_tmp();
                        writeln!(out, "  %t{m} = mul nsw i128 %t{t}, {f}").unwrap();
                        ops.push(format!("%t{m}"));
                    }
                }
                let op = if let InstKind::DecAdd(..) = inst.kind { "add" } else { "sub" };
                writeln!(out, "  %t{res} = {op} nsw i128 {}, {}", ops[0], ops[1]).unwrap();
            }
            conds.push(emit_abs_le(&format!("%t{res}"), DEC_MAX_MANTISSA, out, next_tmp));
            let mut acc = conds[0].clone();
            for c in &conds[1..] {
                let t = next_tmp();
                writeln!(out, "  %t{t} = and i1 {acc}, {c}").unwrap();
                acc = format!("%t{t}");
            }
            writeln!(out, "  br i1 {acc}, label %u_ok{dst}, label %u_dx{dst}").unwrap();
            writeln!(out, "u_dx{dst}:\n  store i32 {dst}, ptr %deopt_at\n  br label %deopt").unwrap();
            writeln!(out, "u_ok{dst}:").unwrap();
            writeln!(out, "  store i128 %t{res}, ptr %uv_{dst}").unwrap();
        }
        _ => return false,
    }
    true
}

/// Writes the boxed `%VeloDec` of an unboxed value (`is_val`) or local into its usual slot.
fn emit_box(
    pl: &UnboxPlan,
    hints: &HashMap<u32, u8>,
    is_val: bool,
    id: u32,
    out: &mut String,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let (src, dstp, scale) = if is_val {
        (format!("%uv_{id}"), format!("%val_{id}"), hints[&id])
    } else {
        (format!("%ul_{id}"), format!("%loc_{id}"), pl.locals[&id])
    };
    let x = next_tmp();
    let ng = next_tmp();
    let nx = next_tmp();
    let ax = next_tmp();
    let lo = next_tmp();
    let sh = next_tmp();
    let hi = next_tmp();
    let n32 = next_tmp();
    let v0 = next_tmp();
    let v1 = next_tmp();
    let v2 = next_tmp();
    let v3 = next_tmp();
    writeln!(out, "  %t{x} = load i128, ptr {src}").unwrap();
    writeln!(out, "  %t{ng} = icmp slt i128 %t{x}, 0").unwrap();
    writeln!(out, "  %t{nx} = sub i128 0, %t{x}").unwrap();
    writeln!(out, "  %t{ax} = select i1 %t{ng}, i128 %t{nx}, i128 %t{x}").unwrap();
    writeln!(out, "  %t{lo} = trunc i128 %t{ax} to i64").unwrap();
    writeln!(out, "  %t{sh} = lshr i128 %t{ax}, 64").unwrap();
    writeln!(out, "  %t{hi} = trunc i128 %t{sh} to i64").unwrap();
    writeln!(out, "  %t{n32} = zext i1 %t{ng} to i32").unwrap();
    writeln!(out, "  %t{v0} = insertvalue %VeloDec undef, i64 %t{lo}, 0").unwrap();
    writeln!(out, "  %t{v1} = insertvalue %VeloDec %t{v0}, i64 %t{hi}, 1").unwrap();
    writeln!(out, "  %t{v2} = insertvalue %VeloDec %t{v1}, i32 {scale}, 2").unwrap();
    writeln!(out, "  %t{v3} = insertvalue %VeloDec %t{v2}, i32 %t{n32}, 3").unwrap();
    writeln!(out, "  store %VeloDec %t{v3}, ptr {dstp}").unwrap();
}

/// Boxes every unboxed value / local the generic instruction text mentions.
fn emit_box_refs(
    pl: &UnboxPlan,
    hints: &HashMap<u32, u8>,
    text: &str,
    out: &mut String,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let mut seen: BTreeSet<(bool, u32)> = BTreeSet::new();
    for (pat, is_val) in [("%val_", true), ("%loc_", false)] {
        let mut rest = text;
        while let Some(i) = rest.find(pat) {
            let tail = &rest[i + pat.len()..];
            let n: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            rest = &tail[n.len()..];
            if let Ok(id) = n.parse::<u32>() {
                let hit = if is_val { pl.vals.contains(&id) } else { pl.locals.contains_key(&id) };
                if hit {
                    seen.insert((is_val, id));
                }
            }
        }
    }
    for (is_val, id) in seen {
        emit_box(pl, hints, is_val, id, out, next_tmp);
    }
}

/// Shared deoptimization block: boxes every unboxed value and local into its usual slot and
/// resumes the generic copy at the failing instruction, which then re-executes exactly.
fn emit_deopt_block(
    pl: &UnboxPlan,
    hints: &HashMap<u32, u8>,
    out: &mut String,
    next_tmp: &mut impl FnMut() -> u32,
) {
    out.push_str("deopt:\n");
    let vals: BTreeSet<u32> = pl.vals.iter().copied().collect();
    for v in vals {
        emit_box(pl, hints, true, v, out, next_tmp);
    }
    let locals: BTreeSet<u32> = pl.locals.keys().copied().collect();
    for l in locals {
        emit_box(pl, hints, false, l, out, next_tmp);
    }
    let t = next_tmp();
    writeln!(out, "  %t{t} = load i32, ptr %deopt_at").unwrap();
    write!(out, "  switch i32 %t{t}, label %deopt_bad [").unwrap();
    for site in &pl.sites {
        write!(out, " i32 {site}, label %g_r{site}").unwrap();
    }
    out.push_str(" ]\ndeopt_bad:\n  unreachable\n");
}

fn emit_bin_int(
    out: &mut String,
    ty: &IrType,
    op: &str,
    l: u32,
    r: u32,
    dst: u32,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let ity = llvm_type(ty);
    let t1 = next_tmp();
    let t2 = next_tmp();
    let t3 = next_tmp();
    writeln!(out, "  %t{t1} = load {ity}, ptr %val_{l}").unwrap();
    writeln!(out, "  %t{t2} = load {ity}, ptr %val_{r}").unwrap();
    writeln!(out, "  %t{t3} = {op} {ity} %t{t1}, %t{t2}").unwrap();
    writeln!(out, "  store {ity} %t{t3}, ptr %val_{dst}").unwrap();
}

fn emit_checked_int_bin(
    out: &mut String,
    ty: &IrType,
    base_op: &str, // "add" | "sub" | "mul"
    l: u32,
    r: u32,
    dst: u32,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let ity = llvm_type(ty);
    let prefix = if ty.is_signed_int() { "s" } else { "u" };
    let t1 = next_tmp();
    let t2 = next_tmp();
    let pair = next_tmp();
    let res = next_tmp();
    let ovf = next_tmp();
    let lbl = next_tmp();
    writeln!(out, "  %t{t1} = load {ity}, ptr %val_{l}").unwrap();
    writeln!(out, "  %t{t2} = load {ity}, ptr %val_{r}").unwrap();
    writeln!(
        out,
        "  %t{pair} = call {{ {ity}, i1 }} @llvm.{prefix}{base_op}.with.overflow.{ity}({ity} %t{t1}, {ity} %t{t2})"
    )
    .unwrap();
    writeln!(out, "  %t{res} = extractvalue {{ {ity}, i1 }} %t{pair}, 0").unwrap();
    writeln!(out, "  %t{ovf} = extractvalue {{ {ity}, i1 }} %t{pair}, 1").unwrap();
    writeln!(
        out,
        "  br i1 %t{ovf}, label %ovf_trap_{lbl}, label %ovf_ok_{lbl}"
    )
    .unwrap();
    writeln!(out, "ovf_trap_{lbl}:").unwrap();
    writeln!(
        out,
        "  call void @velo_abi_v0_1_trap(i32 {})",
        AbiStatus::Overflow as i32
    )
    .unwrap();
    writeln!(out, "  unreachable").unwrap();
    writeln!(out, "ovf_ok_{lbl}:").unwrap();
    writeln!(out, "  store {ity} %t{res}, ptr %val_{dst}").unwrap();
}

fn emit_u32_to_int_width(
    out: &mut String,
    u32_tmp: u32,
    bits: u32,
    next_tmp: &mut impl FnMut() -> u32,
) -> u32 {
    match bits {
        8 => {
            let t = next_tmp();
            writeln!(out, "  %t{t} = trunc i32 %t{u32_tmp} to i8").unwrap();
            t
        }
        16 => {
            let t = next_tmp();
            writeln!(out, "  %t{t} = trunc i32 %t{u32_tmp} to i16").unwrap();
            t
        }
        32 => u32_tmp,
        _ => {
            let t = next_tmp();
            writeln!(out, "  %t{t} = zext i32 %t{u32_tmp} to i64").unwrap();
            t
        }
    }
}

fn emit_llvm_int_cast(
    out: &mut String,
    src_tmp: u32,
    src_ty: &IrType,
    dst_ty: &IrType,
    next_tmp: &mut impl FnMut() -> u32,
) -> u32 {
    let sb = src_ty.int_bits().unwrap_or(64);
    let db = dst_ty.int_bits().unwrap_or(64);
    if sb == db {
        return src_tmp;
    }
    let s_lty = llvm_type(src_ty);
    let d_lty = llvm_type(dst_ty);
    let t = next_tmp();
    if sb < db {
        let op = if src_ty.is_signed_int() { "sext" } else { "zext" };
        writeln!(out, "  %t{t} = {op} {s_lty} %t{src_tmp} to {d_lty}").unwrap();
    } else {
        writeln!(out, "  %t{t} = trunc {s_lty} %t{src_tmp} to {d_lty}").unwrap();
    }
    t
}

#[allow(clippy::too_many_arguments)]
fn emit_checked_div_rem(
    out: &mut String,
    ty: &IrType,
    is_rem: bool,
    l: u32,
    r: u32,
    dst: u32,
    proven_nonzero: bool,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let ity = llvm_type(ty);
    let signed = ty.is_signed_int();
    let op = match (is_rem, signed) {
        (false, true) => "sdiv",
        (false, false) => "udiv",
        (true, true) => "srem",
        (true, false) => "urem",
    };
    let t1 = next_tmp();
    let t2 = next_tmp();
    writeln!(out, "  %t{t1} = load {ity}, ptr %val_{l}").unwrap();
    writeln!(out, "  %t{t2} = load {ity}, ptr %val_{r}").unwrap();
    if !proven_nonzero {
        let tz = next_tmp();
        let lbl = next_tmp();
        writeln!(out, "  %t{tz} = icmp eq {ity} %t{t2}, 0").unwrap();
        writeln!(out, "  br i1 %t{tz}, label %divz_{lbl}, label %divok_{lbl}").unwrap();
        writeln!(out, "divz_{lbl}:").unwrap();
        writeln!(
            out,
            "  call void @velo_abi_v0_1_trap(i32 {})",
            AbiStatus::DivisionByZero as i32
        )
        .unwrap();
        writeln!(out, "  unreachable").unwrap();
        writeln!(out, "divok_{lbl}:").unwrap();
    }
    if signed {
        let min_v = ty.int_type().unwrap().min_i128();
        let c1 = next_tmp();
        let c2 = next_tmp();
        let cb = next_tmp();
        let lbl = next_tmp();
        writeln!(out, "  %t{c1} = icmp eq {ity} %t{t1}, {min_v}").unwrap();
        writeln!(out, "  %t{c2} = icmp eq {ity} %t{t2}, -1").unwrap();
        writeln!(out, "  %t{cb} = and i1 %t{c1}, %t{c2}").unwrap();
        writeln!(
            out,
            "  br i1 %t{cb}, label %divovf_{lbl}, label %divok2_{lbl}"
        )
        .unwrap();
        writeln!(out, "divovf_{lbl}:").unwrap();
        writeln!(
            out,
            "  call void @velo_abi_v0_1_trap(i32 {})",
            AbiStatus::Overflow as i32
        )
        .unwrap();
        writeln!(out, "  unreachable").unwrap();
        writeln!(out, "divok2_{lbl}:").unwrap();
    }
    let t3 = next_tmp();
    writeln!(out, "  %t{t3} = {op} {ity} %t{t1}, %t{t2}").unwrap();
    writeln!(out, "  store {ity} %t{t3}, ptr %val_{dst}").unwrap();
}

fn emit_bin_f64(
    out: &mut String,
    op: &str,
    l: u32,
    r: u32,
    dst: u32,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let t1 = next_tmp();
    let t2 = next_tmp();
    let t3 = next_tmp();
    writeln!(out, "  %t{t1} = load double, ptr %val_{l}").unwrap();
    writeln!(out, "  %t{t2} = load double, ptr %val_{r}").unwrap();
    writeln!(out, "  %t{t3} = {op} double %t{t1}, %t{t2}").unwrap();
    writeln!(out, "  store double %t{t3}, ptr %val_{dst}").unwrap();
}

fn llvm_icmp(op: CmpOp) -> &'static str {
    llvm_icmp_signed(op, true)
}

fn llvm_icmp_signed(op: CmpOp, signed: bool) -> &'static str {
    match (op, signed) {
        (CmpOp::Eq, _) => "eq",
        (CmpOp::Ne, _) => "ne",
        (CmpOp::Lt, true) => "slt",
        (CmpOp::Lt, false) => "ult",
        (CmpOp::Le, true) => "sle",
        (CmpOp::Le, false) => "ule",
        (CmpOp::Gt, true) => "sgt",
        (CmpOp::Gt, false) => "ugt",
        (CmpOp::Ge, true) => "sge",
        (CmpOp::Ge, false) => "uge",
    }
}

fn llvm_fcmp(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "oeq",
        CmpOp::Ne => "one",
        CmpOp::Lt => "olt",
        CmpOp::Le => "ole",
        CmpOp::Gt => "ogt",
        CmpOp::Ge => "oge",
    }
}

fn escape_llvm_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) && b != b'"' && b != b'\\' {
            out.push(b as char);
        } else {
            let _ = write!(out, "\\{b:02X}");
        }
    }
    out
}

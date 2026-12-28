//! Official LLVM IR Backend for VELO (VELO-ADR-002, M5).
//!
//! Translates verified VELO IR into opaque-pointer LLVM IR (`.ll`) linking against
//! the versioned `VELO_ABI_V0_1` native runtime (`libvelo_rt_ffi.a`, backed directly
//! by `#![no_std]` `velo-rt-decimal`). All `Decimal` values live on the native stack
//! via `alloca %VeloDec` with zero heap allocation.

use crate::{CodegenBackend, Target};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use velo_diagnostics::Diagnostic;
use velo_ir::{CmpOp, FuncId, InstKind, IrFunction, IrModule, IrType, Terminator, ValueId};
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

/// Emits complete, self-contained LLVM IR text (`.ll`) for a verified [`IrModule`].
pub fn emit_llvm_ir(module: &IrModule) -> String {
    let mut out = String::with_capacity(4096);
    writeln!(
        out,
        "; VELO LLVM IR Backend (VELO IR v{}.{}.{} -> VELO_ABI_V0_2)",
        module.ir_version.0, module.ir_version.1, module.ir_version.2
    )
    .unwrap();
    writeln!(out, "%VeloDec = type {{ i64, i64, i32, i32 }}").unwrap();
    writeln!(out, "%VeloStr = type {{ ptr, i64 }}").unwrap();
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
    writeln!(out).unwrap();

    // External VELO_ABI_V0_1 runtime declarations (linked from libvelo_rt_ffi.a)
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
    writeln!(out, "declare void @velo_abi_v0_1_dec_div_exact(ptr, ptr, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_div_round(ptr, ptr, i32, i32, ptr)").unwrap();
    writeln!(out, "declare void @velo_abi_v0_1_dec_round(ptr, i32, i32, ptr)").unwrap();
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

    // Emit all user functions (including `impl` methods sanitized `Type::m` -> `Type__m`)
    let fn_names: HashMap<FuncId, String> = module
        .functions
        .iter()
        .map(|f| (f.id, format!("@velo_fn_{}", f.name.replace("::", "__"))))
        .collect();

    for func in &module.functions {
        emit_function(module, func, &fn_names, &mut out);
        writeln!(out).unwrap();
    }

    // Emit native C `main() -> i32` wrapper invoking `@velo_fn_main`
    writeln!(out, "define i32 @main() {{").unwrap();
    writeln!(out, "entry:").unwrap();
    if let Some(entry_id) = module.entry {
        let entry_fn = &module.functions[entry_id.0 as usize];
        let ret_ty = llvm_type(&entry_fn.return_type);
        let sym = &fn_names[&entry_id];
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
            _ => {
                writeln!(out, "  %_ignored = call {ret_ty} {sym}()").unwrap();
                writeln!(out, "  ret i32 0").unwrap();
            }
        }
    } else {
        writeln!(out, "  ret i32 0").unwrap();
    }
    writeln!(out, "}}").unwrap();

    out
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

fn llvm_type(ty: &IrType) -> String {
    match ty {
        IrType::Unit
        | IrType::Bool
        | IrType::RoundingMode
        | IrType::DecimalError
        | IrType::Error => "i32".to_string(),
        IrType::I64 => "i64".to_string(),
        IrType::F64 => "double".to_string(),
        IrType::String => "%VeloStr".to_string(),
        IrType::Decimal | IrType::DecimalFixed { .. } | IrType::Money(_) | IrType::Rate { .. } => {
            "%VeloDec".to_string()
        }
        IrType::Struct(sid) => format!("%VeloStruct_{}", sid.0),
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

fn emit_function(
    module: &IrModule,
    func: &IrFunction,
    fn_names: &HashMap<FuncId, String>,
    out: &mut String,
) {
    let ret_ty = llvm_type(&func.return_type);
    write!(out, "define {ret_ty} {}(", fn_names[&func.id]).unwrap();
    for (i, (_, ty)) in func.params.iter().enumerate() {
        if i > 0 {
            write!(out, ", ").unwrap();
        }
        write!(out, "{} %arg_{i}", llvm_type(ty)).unwrap();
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

    writeln!(out, "  br label %bb0").unwrap();

    let mut tmp_counter: u32 = 0;
    let mut next_tmp = || {
        let id = tmp_counter;
        tmp_counter += 1;
        id
    };

    for bb in &func.blocks {
        writeln!(out, "bb{}:", bb.id.0).unwrap();
        for inst in &bb.instructions {
            let dst = inst.result.0;
            let dst_ty = llvm_type(&inst.ty);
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
                    writeln!(out, "  store i64 {v}, ptr %val_{dst}").unwrap();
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
                    writeln!(out, "  store {dst_ty} %arg_{idx}, ptr %val_{dst}").unwrap();
                }
                InstKind::LocalGet(lid) => {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load {dst_ty}, ptr %loc_{}", lid.0).unwrap();
                    writeln!(out, "  store {dst_ty} %t{t}, ptr %val_{dst}").unwrap();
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

                // Integer arithmetic
                InstKind::IntAdd(l, r) => emit_bin_i64(out, "add", l.0, r.0, dst, &mut next_tmp),
                InstKind::IntSub(l, r) => emit_bin_i64(out, "sub", l.0, r.0, dst, &mut next_tmp),
                InstKind::IntMul(l, r) => emit_bin_i64(out, "mul", l.0, r.0, dst, &mut next_tmp),
                InstKind::IntDiv(l, r) => {
                    emit_checked_div_rem(out, "sdiv", l.0, r.0, dst, nonzero_ints.contains(r), &mut next_tmp);
                }
                InstKind::IntRem(l, r) => {
                    emit_checked_div_rem(out, "srem", l.0, r.0, dst, nonzero_ints.contains(r), &mut next_tmp);
                }
                InstKind::IntNeg(v) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    writeln!(out, "  %t{t1} = load i64, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  %t{t2} = sub i64 0, %t{t1}").unwrap();
                    writeln!(out, "  store i64 %t{t2}, ptr %val_{dst}").unwrap();
                }
                InstKind::IntCmp(op, l, r) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    let t4 = next_tmp();
                    writeln!(out, "  %t{t1} = load i64, ptr %val_{}", l.0).unwrap();
                    writeln!(out, "  %t{t2} = load i64, ptr %val_{}", r.0).unwrap();
                    writeln!(out, "  %t{t3} = icmp {} i64 %t{t1}, %t{t2}", llvm_icmp(*op)).unwrap();
                    writeln!(out, "  %t{t4} = zext i1 %t{t3} to i32").unwrap();
                    writeln!(out, "  store i32 %t{t4}, ptr %val_{dst}").unwrap();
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
                    writeln!(out, "  call void @velo_abi_v0_1_dec_add(ptr %val_{}, ptr %val_{}, ptr %val_{dst})", l.0, r.0).unwrap();
                }
                InstKind::DecSub(l, r) => {
                    writeln!(out, "  call void @velo_abi_v0_1_dec_sub(ptr %val_{}, ptr %val_{}, ptr %val_{dst})", l.0, r.0).unwrap();
                }
                InstKind::DecMul(l, r) => {
                    writeln!(out, "  call void @velo_abi_v0_1_dec_mul(ptr %val_{}, ptr %val_{}, ptr %val_{dst})", l.0, r.0).unwrap();
                }
                InstKind::DecCmp(op, l, r) => {
                    let t1 = next_tmp();
                    let t2 = next_tmp();
                    let t3 = next_tmp();
                    writeln!(out, "  %t{t1} = call i32 @velo_abi_v0_1_dec_cmp(ptr %val_{}, ptr %val_{})", l.0, r.0).unwrap();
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
                    writeln!(
                        out,
                        "  call void @velo_abi_v0_1_dec_div_round(ptr %val_{}, ptr %val_{}, i32 %t{ts32}, i32 %t{tm}, ptr %val_{dst})",
                        lhs.0, rhs.0
                    )
                    .unwrap();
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
                    let mut loaded = Vec::with_capacity(args.len());
                    for a in args {
                        let aty = llvm_type(&val_types[a]);
                        let ta = next_tmp();
                        writeln!(out, "  %t{ta} = load {aty}, ptr %val_{}", a.0).unwrap();
                        loaded.push((aty, ta));
                    }
                    let tr = next_tmp();
                    write!(out, "  %t{tr} = call {dst_ty} {}(", fn_names[callee]).unwrap();
                    for (i, (aty, ta)) in loaded.iter().enumerate() {
                        if i > 0 {
                            write!(out, ", ").unwrap();
                        }
                        write!(out, "{aty} %t{ta}").unwrap();
                    }
                    writeln!(out, ")").unwrap();
                    writeln!(out, "  store {dst_ty} %t{tr}, ptr %val_{dst}").unwrap();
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
                InstKind::PrintInt(v) => {
                    let t = next_tmp();
                    writeln!(out, "  %t{t} = load i64, ptr %val_{}", v.0).unwrap();
                    writeln!(out, "  call void @velo_abi_v0_1_print_i64(i64 %t{t})").unwrap();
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
        }

        match &bb.terminator {
            Some(Terminator::Return(v)) => {
                let t = next_tmp();
                writeln!(out, "  %t{t} = load {ret_ty}, ptr %val_{}", v.0).unwrap();
                writeln!(out, "  ret {ret_ty} %t{t}").unwrap();
            }
            Some(Terminator::Jump(target)) => {
                writeln!(out, "  br label %bb{}", target.0).unwrap();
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
                writeln!(out, "  br i1 %t{t2}, label %bb{}, label %bb{}", then_bb.0, else_bb.0).unwrap();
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

    writeln!(out, "}}").unwrap();
}

fn emit_bin_i64(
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
    writeln!(out, "  %t{t1} = load i64, ptr %val_{l}").unwrap();
    writeln!(out, "  %t{t2} = load i64, ptr %val_{r}").unwrap();
    writeln!(out, "  %t{t3} = {op} i64 %t{t1}, %t{t2}").unwrap();
    writeln!(out, "  store i64 %t{t3}, ptr %val_{dst}").unwrap();
}

fn emit_checked_div_rem(
    out: &mut String,
    op: &str,
    l: u32,
    r: u32,
    dst: u32,
    proven_nonzero: bool,
    next_tmp: &mut impl FnMut() -> u32,
) {
    let t1 = next_tmp();
    let t2 = next_tmp();
    writeln!(out, "  %t{t1} = load i64, ptr %val_{l}").unwrap();
    writeln!(out, "  %t{t2} = load i64, ptr %val_{r}").unwrap();
    if !proven_nonzero {
        let tz = next_tmp();
        let lbl = next_tmp();
        writeln!(out, "  %t{tz} = icmp eq i64 %t{t2}, 0").unwrap();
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
    let t3 = next_tmp();
    writeln!(out, "  %t{t3} = {op} i64 %t{t1}, %t{t2}").unwrap();
    writeln!(out, "  store i64 %t{t3}, ptr %val_{dst}").unwrap();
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
    match op {
        CmpOp::Eq => "eq",
        CmpOp::Ne => "ne",
        CmpOp::Lt => "slt",
        CmpOp::Le => "sle",
        CmpOp::Gt => "sgt",
        CmpOp::Ge => "sge",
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

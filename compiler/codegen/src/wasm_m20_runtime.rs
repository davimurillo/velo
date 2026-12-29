//! WebAssembly runtime primitives for M20 (`VELO-SPEC-023`):
//! - Deterministic `Arena` bump allocator (`arena_new`, `arena_reset`, `arena_alloc_raw`, `arena_alloc_bytes`)
//! - Volatile-style memory wipe (`crypto_zeroize`)
//! - Branchless constant-time equality (`crypto_ct_eq`) and selection (`crypto_ct_select`)
//!
//! Zero extra WASI imports required.

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use crate::wasm_runtime::RuntimeFuncs;
use velo_rt_abi::AbiStatus;

/// M20 runtime function indices embedded in WASM modules.
#[derive(Debug, Clone, Copy, Default)]
pub struct M20RuntimeFuncs {
    pub arena_new: u32,
    pub arena_reset: u32,
    pub arena_alloc_raw: u32,
    pub arena_alloc_bytes: u32,
    pub crypto_zeroize: u32,
    pub crypto_ct_eq: u32,
    pub crypto_ct_select: u32,
}

pub(crate) fn reserve_m20_funcs(m: &mut WasmModule) -> M20RuntimeFuncs {
    M20RuntimeFuncs {
        arena_new: m.reserve_func(vec![ValType::I64], vec![ValType::I32]),
        arena_reset: m.reserve_func(vec![ValType::I32, ValType::I32], vec![]),
        arena_alloc_raw: m.reserve_func(
            vec![ValType::I32, ValType::I64, ValType::I64],
            vec![ValType::I32],
        ),
        arena_alloc_bytes: m.reserve_func(
            vec![ValType::I32, ValType::I64, ValType::I64],
            vec![ValType::I32],
        ),
        crypto_zeroize: m.reserve_func(vec![ValType::I32, ValType::I32], vec![]),
        crypto_ct_eq: m.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]),
        crypto_ct_select: m.reserve_func(
            vec![ValType::I32, ValType::I64, ValType::I64],
            vec![ValType::I64],
        ),
    }
}

pub(crate) fn emit_m20_runtime(m: &mut WasmModule, rt: &RuntimeFuncs) {
    build_crypto_zeroize(m, rt);
    build_crypto_ct_eq(m, rt);
    build_crypto_ct_select(m, rt);
    build_arena_new(m, rt);
    build_arena_reset(m, rt);
    build_arena_alloc(m, rt, false);
    build_arena_alloc(m, rt, true);
}

fn build_crypto_zeroize(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=ptr(i32), 1=len(i32) -> wipes [ptr..ptr+len] to 0x00
    let mut b = FuncBody::new();
    let i = 2 + b.add_local(ValType::I32);
    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(1);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(0);
    b.local_get(i);
    b.i32_add();
    b.i32_const(0);
    b.i32_store8(0, 0);
    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();
    m.set_func_body(rt.m20.crypto_zeroize, b);
}

fn build_crypto_ct_eq(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a (packed slice i64), 1=b (packed slice i64) -> i32 (1=equal, 0=not equal)
    let mut b = FuncBody::new();
    let ap = 2 + b.add_local(ValType::I32);
    let al = 2 + b.add_local(ValType::I32);
    let bp = 2 + b.add_local(ValType::I32);
    let bl = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);
    let diff = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(ap);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(al);

    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(bp);
    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(bl);

    b.local_get(al);
    b.local_get(bl);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.i32_const(0);
    b.local_set(diff);
    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(al);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(diff);
    b.local_get(ap);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_get(bp);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_xor();
    b.i32_or();
    b.local_set(diff);

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    // Branchless `diff == 0`: (((diff | (0 - diff)) >> 31) ^ 1)
    b.local_get(diff);
    b.i32_const(0);
    b.local_get(diff);
    b.i32_sub();
    b.i32_or();
    b.i32_const(31);
    b.i32_shr_u();
    b.i32_const(1);
    b.i32_xor();
    m.set_func_body(rt.m20.crypto_ct_eq, b);
}

fn build_crypto_ct_select(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=choice(i32), 1=a(i64), 2=b(i64) -> i64
    // mask = 0i64 - ((choice != 0) as i64); returns (a & mask) | (b & (mask ^ -1))
    let mut b = FuncBody::new();
    let mask = 3 + b.add_local(ValType::I64);
    b.i64_const(0);
    b.local_get(0);
    b.i32_const(0);
    b.i32_ne();
    b.i64_extend_i32_u();
    b.i64_sub();
    b.local_set(mask);

    b.local_get(1);
    b.local_get(mask);
    b.i64_and();
    b.local_get(2);
    b.local_get(mask);
    b.i64_const(-1);
    b.i64_xor();
    b.i64_and();
    b.i64_or();
    m.set_func_body(rt.m20.crypto_ct_select, b);
}

fn build_arena_new(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: cap(i64) -> Result<Arena, Error> (i32)
    // Arena header (12 bytes): [0: data_ptr(i32), 4: cap(i32), 8: used(i32)]
    let mut b = FuncBody::new();
    let cap32 = 1 + b.add_local(ValType::I32);
    let hdr = 1 + b.add_local(ValType::I32);
    let raw = 1 + b.add_local(ValType::I32);
    let aligned_data = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i64_const(0);
    b.i64_lt_s();
    b.local_get(0);
    b.i64_const(64 * 1024 * 1024);
    b.i64_gt_s();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(cap32);

    b.i32_const(16);
    b.call(rt.alloc);
    b.local_set(hdr);

    // Allocate cap + 16 so base `data` is 16-byte aligned
    b.local_get(cap32);
    b.i32_const(16);
    b.i32_add();
    b.call(rt.alloc);
    b.local_set(raw);

    b.local_get(raw);
    b.i32_const(15);
    b.i32_add();
    b.i32_const(!15);
    b.i32_and();
    b.local_set(aligned_data);

    b.local_get(hdr);
    b.local_get(aligned_data);
    b.i32_store(2, 0);
    b.local_get(hdr);
    b.local_get(cap32);
    b.i32_store(2, 4);
    b.local_get(hdr);
    b.i32_const(0);
    b.i32_store(2, 8);

    b.local_get(hdr);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.m20.arena_new, b);
}

fn build_arena_reset(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hdr(i32), 1=zeroize(i32)
    let mut b = FuncBody::new();
    b.local_get(1);
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.i32_load(2, 0); // data
    b.local_get(0);
    b.i32_load(2, 8); // used
    b.call(rt.m20.crypto_zeroize);
    b.end();

    b.local_get(0);
    b.i32_const(0);
    b.i32_store(2, 8);
    m.set_func_body(rt.m20.arena_reset, b);
}

fn build_arena_alloc(m: &mut WasmModule, rt: &RuntimeFuncs, as_slice: bool) {
    // params: 0=hdr(i32), 1=size(i64), 2=align(i64) -> Result<&mut [UInt8] | *mut UInt8, Error>
    let mut b = FuncBody::new();
    let used = 3 + b.add_local(ValType::I64);
    let cap = 3 + b.add_local(ValType::I64);
    let mask = 3 + b.add_local(ValType::I64);
    let aligned = 3 + b.add_local(ValType::I64);
    let end = 3 + b.add_local(ValType::I64);
    let ptr = 3 + b.add_local(ValType::I32);

    // Validate size >= 0, align > 0, and align is power of two: (align & (align - 1)) == 0
    b.local_get(1);
    b.i64_const(0);
    b.i64_lt_s();
    b.local_get(2);
    b.i64_const(0);
    b.i64_le_s();
    b.i32_or();
    b.local_get(2);
    b.local_get(2);
    b.i64_const(1);
    b.i64_sub();
    b.i64_and();
    b.i64_const(0);
    b.i64_ne();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_load(2, 8);
    b.i64_extend_i32_u();
    b.local_set(used);
    b.local_get(0);
    b.i32_load(2, 4);
    b.i64_extend_i32_u();
    b.local_set(cap);

    // mask = align - 1; aligned = (used + mask) & !mask
    b.local_get(2);
    b.i64_const(1);
    b.i64_sub();
    b.local_set(mask);

    b.local_get(used);
    b.local_get(mask);
    b.i64_add();
    b.local_get(mask);
    b.i64_const(-1);
    b.i64_xor();
    b.i64_and();
    b.local_set(aligned);

    // Check overflow or end > cap -> OutOfMemory (15)
    b.local_get(aligned);
    b.local_get(used);
    b.i64_lt_u();
    b.local_get(aligned);
    b.local_get(cap);
    b.i64_gt_u();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::OutOfMemory as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(cap);
    b.local_get(aligned);
    b.i64_sub();
    b.local_get(1);
    b.i64_lt_u();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::OutOfMemory as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(aligned);
    b.local_get(1);
    b.i64_add();
    b.local_set(end);

    // Commit cursor and zero-initialize allocated bytes
    b.local_get(0);
    b.local_get(end);
    b.i32_wrap_i64();
    b.i32_store(2, 8);

    b.local_get(0);
    b.i32_load(2, 0);
    b.local_get(aligned);
    b.i32_wrap_i64();
    b.i32_add();
    b.local_set(ptr);

    b.local_get(ptr);
    b.local_get(1);
    b.i32_wrap_i64();
    b.call(rt.m20.crypto_zeroize);

    if as_slice {
        // Pack mutable slice (ptr | (size << 32))
        b.local_get(ptr);
        b.i64_extend_i32_u();
        b.local_get(1);
        b.i64_const(32);
        b.i64_shl();
        b.i64_or();
        b.call(rt.res_ok);
        m.set_func_body(rt.m20.arena_alloc_bytes, b);
    } else {
        b.local_get(ptr);
        b.i64_extend_i32_u();
        b.call(rt.res_ok);
        m.set_func_body(rt.m20.arena_alloc_raw, b);
    }
}

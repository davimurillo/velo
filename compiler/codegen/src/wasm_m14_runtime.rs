//! WebAssembly runtime primitives for M14 (`VELO-SPEC-017`):
//! - Deterministic `String` ops (`trim`, `starts_with`, `ends_with`, `to_upper`, `to_lower`, `split`)
//! - Strict explicit parsing (`Decimal::parse`, `Int64::parse` returning `Result<T, Error>`)
//! - Deterministic insertion-ordered open-addressing `HashMap<K, V>` (FNV-1a 64-bit)

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use crate::wasm_runtime::{RuntimeFuncs, S0, S1};
use velo_rt_abi::AbiStatus;

const FNV_OFFSET_I64: i64 = 0xcbf2_9ce4_8422_2325_u64 as i64;
const FNV_PRIME_I64: i64 = 0x0100_0000_01b3_u64 as i64;

pub(crate) fn emit_m14_runtime(m: &mut WasmModule, rt: &RuntimeFuncs) {
    build_str_trim(m, rt);
    build_str_starts_with(m, rt);
    build_str_ends_with(m, rt);
    build_str_case(m, rt, rt.str_to_upper, b'a' as i32, b'z' as i32, -32);
    build_str_case(m, rt, rt.str_to_lower, b'A' as i32, b'Z' as i32, 32);
    build_str_split(m, rt);

    build_dec_parse(m, rt);
    build_i64_parse(m, rt);

    build_map_hash_key(m, rt);
    build_map_eq_key(m, rt);
    build_map_new(m, rt);
    build_map_rehash(m, rt);
    build_map_find_entry(m, rt);
    build_map_insert_slot(m, rt);
    build_map_get_val_ptr(m, rt);
    build_map_remove_val_ptr(m, rt);
    build_map_keys(m, rt);
    build_map_values(m, rt);
}

// ============================================================================
// String Primitives (`VELO-SPEC-017`)
// ============================================================================

fn emit_is_ascii_ws(b: &mut FuncBody, ch_local: u32) {
    b.local_get(ch_local);
    b.i32_const(b' ' as i32);
    b.i32_eq();
    b.local_get(ch_local);
    b.i32_const(b'\t' as i32);
    b.i32_eq();
    b.i32_or();
    b.local_get(ch_local);
    b.i32_const(b'\r' as i32);
    b.i32_eq();
    b.i32_or();
    b.local_get(ch_local);
    b.i32_const(b'\n' as i32);
    b.i32_eq();
    b.i32_or();
}

fn build_str_trim(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: s (packed ptr | len<<32) -> packed trimmed string
    let mut b = FuncBody::new();
    let ptr = 1 + b.add_local(ValType::I32);
    let len = 1 + b.add_local(ValType::I32);
    let start = 1 + b.add_local(ValType::I32);
    let end = 1 + b.add_local(ValType::I32);
    let ch = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(ptr);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_tee(len);
    b.local_set(end);
    b.i32_const(0);
    b.local_set(start);

    // Advance start over ASCII whitespace
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(start);
    b.local_get(end);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(ptr);
    b.local_get(start);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(ch);
    emit_is_ascii_ws(&mut b, ch);
    b.i32_eqz();
    b.br_if(1);
    b.local_get(start);
    b.i32_const(1);
    b.i32_add();
    b.local_set(start);
    b.br(0);
    b.end();
    b.end();

    // Retreat end over ASCII whitespace
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(end);
    b.local_get(start);
    b.i32_le_s();
    b.br_if(1);
    b.local_get(ptr);
    b.local_get(end);
    b.i32_const(1);
    b.i32_sub();
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(ch);
    emit_is_ascii_ws(&mut b, ch);
    b.i32_eqz();
    b.br_if(1);
    b.local_get(end);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(end);
    b.br(0);
    b.end();
    b.end();

    // Pack ((end - start) << 32) | (ptr + start)
    b.local_get(end);
    b.local_get(start);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.local_get(ptr);
    b.local_get(start);
    b.i32_add();
    b.i64_extend_i32_u();
    b.i64_or();
    m.set_func_body(rt.str_trim, b);
}

fn build_str_starts_with(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hay, 1=pre -> i32
    let mut b = FuncBody::new();
    let hl = 2 + b.add_local(ValType::I32);
    let pl = 2 + b.add_local(ValType::I32);
    let hp = 2 + b.add_local(ValType::I32);
    let pp = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(hl);
    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_tee(pl);
    b.local_get(hl);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(hp);
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(pp);
    b.i32_const(0);
    b.local_set(i);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(pl);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(hp);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_get(pp);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();
    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(1);
    m.set_func_body(rt.str_starts_with, b);
}

fn build_str_ends_with(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hay, 1=suf -> i32
    let mut b = FuncBody::new();
    let hl = 2 + b.add_local(ValType::I32);
    let sl = 2 + b.add_local(ValType::I32);
    let hp = 2 + b.add_local(ValType::I32);
    let sp = 2 + b.add_local(ValType::I32);
    let off = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(hl);
    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_tee(sl);
    b.local_get(hl);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(hp);
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(sp);
    b.local_get(hl);
    b.local_get(sl);
    b.i32_sub();
    b.local_set(off);
    b.i32_const(0);
    b.local_set(i);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(sl);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(hp);
    b.local_get(off);
    b.i32_add();
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_get(sp);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();
    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(1);
    m.set_func_body(rt.str_ends_with, b);
}

fn build_str_case(
    m: &mut WasmModule,
    rt: &RuntimeFuncs,
    fn_idx: u32,
    lo_ch: i32,
    hi_ch: i32,
    delta: i32,
) {
    // param 0: s (i64) -> packed i64
    let mut b = FuncBody::new();
    let src = 1 + b.add_local(ValType::I32);
    let len = 1 + b.add_local(ValType::I32);
    let dst = 1 + b.add_local(ValType::I32);
    let i = 1 + b.add_local(ValType::I32);
    let ch = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(src);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_tee(len);
    b.call(rt.alloc);
    b.local_set(dst);

    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(len);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(src);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(ch);

    b.local_get(ch);
    b.i32_const(lo_ch);
    b.i32_ge_s();
    b.local_get(ch);
    b.i32_const(hi_ch);
    b.i32_le_s();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(ch);
    b.i32_const(delta);
    b.i32_add();
    b.local_set(ch);
    b.end();

    b.local_get(dst);
    b.local_get(i);
    b.i32_add();
    b.local_get(ch);
    b.i32_store8(0, 0);

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.local_get(len);
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.local_get(dst);
    b.i64_extend_i32_u();
    b.i64_or();
    m.set_func_body(fn_idx, b);
}

fn emit_vec_push_i64(b: &mut FuncBody, rt: &RuntimeFuncs, vec_l: u32, val_l: u32, vlen_l: u32) {
    b.local_get(vec_l);
    b.i32_load(2, 4);
    b.local_set(vlen_l);
    b.local_get(vec_l);
    b.local_get(vlen_l);
    b.i32_const(1);
    b.i32_add();
    b.call(rt.vec_ensure_cap);

    b.local_get(vec_l);
    b.i32_load(2, 0);
    b.local_get(vlen_l);
    b.i32_const(8);
    b.i32_mul();
    b.i32_add();
    b.local_get(val_l);
    b.i64_store(3, 0);

    b.local_get(vec_l);
    b.local_get(vlen_l);
    b.i32_const(1);
    b.i32_add();
    b.i32_store(2, 4);
}

fn build_str_split(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hay, 1=sep -> Vec<String> hdr ptr (i32)
    let mut b = FuncBody::new();
    let hp = 2 + b.add_local(ValType::I32);
    let hl = 2 + b.add_local(ValType::I32);
    let sp = 2 + b.add_local(ValType::I32);
    let sl = 2 + b.add_local(ValType::I32);
    let vec = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);
    let j = 2 + b.add_local(ValType::I32);
    let seg_start = 2 + b.add_local(ValType::I32);
    let matched = 2 + b.add_local(ValType::I32);
    let vlen = 2 + b.add_local(ValType::I32);
    let packed = 2 + b.add_local(ValType::I64);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(hp);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(hl);
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(sp);
    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(sl);

    b.i32_const(8);
    b.i32_const(4);
    b.call(rt.vec_new);
    b.local_set(vec);

    // Empty separator -> return [hay]
    b.local_get(sl);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.local_set(packed);
    emit_vec_push_i64(&mut b, rt, vec, packed, vlen);
    b.local_get(vec);
    b.return_();
    b.end();

    b.i32_const(0);
    b.local_set(seg_start);
    b.i32_const(0);
    b.local_set(i);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(sl);
    b.i32_add();
    b.local_get(hl);
    b.i32_gt_u();
    b.br_if(1);

    // Go to the next place where the separator can start.
    b.local_get(hp);
    b.local_get(i);
    b.i32_add();
    b.local_get(hp);
    b.local_get(hl);
    b.i32_add();
    b.local_get(sp);
    b.i32_load8_u(0, 0);
    b.call(rt.find_byte);
    b.local_get(hp);
    b.i32_sub();
    b.local_tee(i);
    b.local_get(sl);
    b.i32_add();
    b.local_get(hl);
    b.i32_gt_u();
    b.br_if(1);

    b.i32_const(1);
    b.local_set(matched);
    b.i32_const(0);
    b.local_set(j);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(j);
    b.local_get(sl);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(hp);
    b.local_get(i);
    b.i32_add();
    b.local_get(j);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_get(sp);
    b.local_get(j);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_set(matched);
    b.br(2);
    b.end();
    b.local_get(j);
    b.i32_const(1);
    b.i32_add();
    b.local_set(j);
    b.br(0);
    b.end();
    b.end();

    b.local_get(matched);
    b.if_(BlockType::Empty);
    // pack ((i - seg_start) << 32) | (hp + seg_start)
    b.local_get(i);
    b.local_get(seg_start);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.local_get(hp);
    b.local_get(seg_start);
    b.i32_add();
    b.i64_extend_i32_u();
    b.i64_or();
    b.local_set(packed);
    emit_vec_push_i64(&mut b, rt, vec, packed, vlen);

    b.local_get(i);
    b.local_get(sl);
    b.i32_add();
    b.local_tee(i);
    b.local_set(seg_start);
    b.else_();
    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.end();

    b.br(0);
    b.end();
    b.end();

    // Push final tail segment (hl - seg_start)
    b.local_get(hl);
    b.local_get(seg_start);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.local_get(hp);
    b.local_get(seg_start);
    b.i32_add();
    b.i64_extend_i32_u();
    b.i64_or();
    b.local_set(packed);
    emit_vec_push_i64(&mut b, rt, vec, packed, vlen);

    b.local_get(vec);
    m.set_func_body(rt.str_split, b);
}

// ============================================================================
// Strict Explicit Parsing (`Decimal::parse`, `Int64::parse`)
// ============================================================================

fn build_dec_parse(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: s (packed i64) -> Result<Decimal, Error> ptr (i32)
    let mut b = FuncBody::new();
    let ptr = 1 + b.add_local(ValType::I32);
    let len = 1 + b.add_local(ValType::I32);
    let i = 1 + b.add_local(ValType::I32);
    let neg = 1 + b.add_local(ValType::I32);
    let int_digits = 1 + b.add_local(ValType::I32);
    let frac_digits = 1 + b.add_local(ValType::I32);
    let seen_dot = 1 + b.add_local(ValType::I32);
    let ch = 1 + b.add_local(ValType::I32);
    let dptr = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(ptr);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_tee(len);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(0);
    b.local_set(i);
    b.i32_const(0);
    b.local_set(neg);
    b.local_get(ptr);
    b.i32_load8_u(0, 0);
    b.local_tee(ch);
    b.i32_const(b'-' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(neg);
    b.i32_const(1);
    b.local_set(i);
    b.else_();
    b.local_get(ch);
    b.i32_const(b'+' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(i);
    b.end();
    b.end();

    b.local_get(i);
    b.local_get(len);
    b.i32_ge_u();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(S0);
    b.call(rt.big_zero);
    b.i32_const(0);
    b.local_set(int_digits);
    b.i32_const(0);
    b.local_set(frac_digits);
    b.i32_const(0);
    b.local_set(seen_dot);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(len);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(ptr);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(ch);

    // Digit?
    b.local_get(ch);
    b.i32_const(b'0' as i32);
    b.i32_ge_s();
    b.local_get(ch);
    b.i32_const(b'9' as i32);
    b.i32_le_s();
    b.i32_and();
    b.if_(BlockType::Empty);
    // S0 = S0 * 10 + digit
    b.i32_const(S0);
    b.i64_const(10);
    b.call(rt.big_mul_u64);
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(S1);
    b.local_get(ch);
    b.i32_const(b'0' as i32);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.i64_const(0);
    b.call(rt.big_from_u128);

    b.i32_const(S0);
    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_add);
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(seen_dot);
    b.if_(BlockType::Empty);
    b.local_get(frac_digits);
    b.i32_const(1);
    b.i32_add();
    b.local_set(frac_digits);
    b.else_();
    b.local_get(int_digits);
    b.i32_const(1);
    b.i32_add();
    b.local_set(int_digits);
    b.end();
    b.else_();
    // '.' allowed once and only after >=1 integer digit
    b.local_get(ch);
    b.i32_const(b'.' as i32);
    b.i32_eq();
    b.local_get(seen_dot);
    b.i32_eqz();
    b.i32_and();
    b.local_get(int_digits);
    b.i32_const(0);
    b.i32_gt_s();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(seen_dot);
    b.else_();
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();
    b.end();

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    // Validate int_digits > 0 && (!seen_dot || frac_digits > 0)
    b.local_get(int_digits);
    b.i32_eqz();
    b.local_get(seen_dot);
    b.local_get(frac_digits);
    b.i32_eqz();
    b.i32_and();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    // Check 128-bit max decimal precision (<= 10^38 - 1) and scale <= 38
    b.i32_const(S0);
    b.call(rt.big_fits_max_dec);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(frac_digits);
    b.i32_const(38);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidScale as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    // Normalize -0.00 -> neg = 0
    b.i32_const(S0);
    b.call(rt.big_is_zero);
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_set(neg);
    b.end();

    b.i32_const(S0);
    b.i64_load(3, 0);
    b.i32_const(S0);
    b.i64_load(3, 8);
    b.local_get(frac_digits);
    b.local_get(neg);
    b.call(rt.dec_new);
    b.local_set(dptr);

    b.local_get(dptr);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.dec_parse, b);
}

fn build_i64_parse(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: s (packed i64) -> Result<Int64, Error> ptr (i32)
    let mut b = FuncBody::new();
    let ptr = 1 + b.add_local(ValType::I32);
    let len = 1 + b.add_local(ValType::I32);
    let i = 1 + b.add_local(ValType::I32);
    let neg = 1 + b.add_local(ValType::I32);
    let ch = 1 + b.add_local(ValType::I32);
    let acc = 1 + b.add_local(ValType::I64);
    let max_div10 = 1 + b.add_local(ValType::I64);
    let max_rem10 = 1 + b.add_local(ValType::I64);
    let digit = 1 + b.add_local(ValType::I64);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(ptr);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_tee(len);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(0);
    b.local_set(i);
    b.i32_const(0);
    b.local_set(neg);
    b.local_get(ptr);
    b.i32_load8_u(0, 0);
    b.local_tee(ch);
    b.i32_const(b'-' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(neg);
    b.i32_const(1);
    b.local_set(i);
    b.else_();
    b.local_get(ch);
    b.i32_const(b'+' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(i);
    b.end();
    b.end();

    b.local_get(i);
    b.local_get(len);
    b.i32_ge_u();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i64_const(922_337_203_685_477_580);
    b.local_set(max_div10);
    b.i64_const(8);
    b.i64_const(7);
    b.local_get(neg);
    b.select();
    b.local_set(max_rem10);
    b.i64_const(0);
    b.local_set(acc);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(len);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(ptr);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(ch);

    b.local_get(ch);
    b.i32_const(b'0' as i32);
    b.i32_lt_s();
    b.local_get(ch);
    b.i32_const(b'9' as i32);
    b.i32_gt_s();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidFormat as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(ch);
    b.i32_const(b'0' as i32);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.local_set(digit);

    // Overflow guard: acc > max_div10 || (acc == max_div10 && digit > max_rem10)
    b.local_get(acc);
    b.local_get(max_div10);
    b.i64_gt_u();
    b.local_get(acc);
    b.local_get(max_div10);
    b.i64_eq();
    b.local_get(digit);
    b.local_get(max_rem10);
    b.i64_gt_u();
    b.i32_and();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(acc);
    b.i64_const(10);
    b.i64_mul();
    b.local_get(digit);
    b.i64_add();
    b.local_set(acc);

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.local_get(neg);
    b.if_(BlockType::Empty);
    b.i64_const(0);
    b.local_get(acc);
    b.i64_sub();
    b.local_set(acc);
    b.end();

    b.local_get(acc);
    b.call(rt.res_ok);
    m.set_func_body(rt.i64_parse, b);
}

// ============================================================================
// Deterministic Insertion-Ordered Open-Addressing `HashMap<K, V>`
// Header (40 bytes):
//   @0  buckets_ptr (i32)    @4  buckets_cap (i32)
//   @8  entries_ptr (i32)    @12 entries_len (i32)
//   @16 entries_cap (i32)    @20 live_count  (i32)
//   @24 used_buckets (i32)   @28 key_kind    (i32)
//   @32 val_size    (i32)    @36 stride      (i32)
// Entry (stride bytes):
//   @0  alive (i32: 0|1)     @8  key (i64)     @16 val_bytes
// ============================================================================

fn emit_fnv_byte_from_stack(b: &mut FuncBody, h_local: u32) {
    // Expects byte (i64, 0..=255) on top of stack; updates h_local = (h ^ byte) * FNV_PRIME
    b.local_get(h_local);
    b.i64_xor();
    b.i64_const(FNV_PRIME_I64);
    b.i64_mul();
    b.local_set(h_local);
}

fn emit_fnv_u64_le(b: &mut FuncBody, h_local: u32, word_local: u32, i_local: u32) {
    b.i32_const(0);
    b.local_set(i_local);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i_local);
    b.i32_const(8);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(word_local);
    b.local_get(i_local);
    b.i32_const(3);
    b.i32_shl();
    b.i64_extend_i32_u();
    b.i64_shr_u();
    b.i64_const(0xFF);
    b.i64_and();
    emit_fnv_byte_from_stack(b, h_local);

    b.local_get(i_local);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i_local);
    b.br(0);
    b.end();
    b.end();
}

fn build_map_hash_key(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=key_kind (i32), 1=key (i64) -> hash (i64)
    let mut b = FuncBody::new();
    let h = 2 + b.add_local(ValType::I64);
    let ptr = 2 + b.add_local(ValType::I32);
    let len = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);
    let lo = 2 + b.add_local(ValType::I64);
    let hi = 2 + b.add_local(ValType::I64);
    let scale = 2 + b.add_local(ValType::I32);
    let neg = 2 + b.add_local(ValType::I32);

    b.i64_const(FNV_OFFSET_I64);
    b.local_set(h);

    // key_kind == 0: String
    b.local_get(0);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(ptr);
    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(len);
    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(len);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(ptr);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i64_extend_i32_u();
    emit_fnv_byte_from_stack(&mut b, h);
    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();
    b.local_get(h);
    b.return_();
    b.end();

    // key_kind == 1: Int64
    b.local_get(0);
    b.i32_const(1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    emit_fnv_u64_le(&mut b, h, 1, i);
    b.local_get(h);
    b.return_();
    b.end();

    // key_kind == 2: Bool
    b.local_get(0);
    b.i32_const(2);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.i32_wrap_i64();
    b.i32_const(0);
    b.i32_ne();
    b.i64_extend_i32_u();
    emit_fnv_byte_from_stack(&mut b, h);
    b.local_get(h);
    b.return_();
    b.end();

    // key_kind == 3: Decimal (canonical normalized so 1.0 == 1.00)
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(ptr);
    b.local_get(ptr);
    b.i64_load(3, 0);
    b.local_set(lo);
    b.local_get(ptr);
    b.i64_load(3, 8);
    b.local_set(hi);
    b.local_get(ptr);
    b.i32_load(2, 16);
    b.local_set(scale);
    b.local_get(ptr);
    b.i32_load(2, 20);
    b.local_set(neg);

    b.local_get(lo);
    b.local_get(hi);
    b.i64_or();
    b.i64_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_set(neg);
    b.i32_const(0);
    b.local_set(scale);
    b.else_();
    b.i32_const(S0);
    b.local_get(lo);
    b.local_get(hi);
    b.call(rt.big_from_u128);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(scale);
    b.i32_const(0);
    b.i32_le_s();
    b.br_if(1);
    b.i32_const(S1);
    b.i32_const(S0);
    b.call(rt.big_copy);
    b.i32_const(S1);
    b.i64_const(10);
    b.call(rt.big_div_rem_u64);
    b.i64_const(0);
    b.i64_ne();
    b.br_if(1);
    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_copy);
    b.local_get(scale);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(scale);
    b.br(0);
    b.end();
    b.end();
    b.i32_const(S0);
    b.i64_load(3, 0);
    b.local_set(lo);
    b.i32_const(S0);
    b.i64_load(3, 8);
    b.local_set(hi);
    b.end();

    b.local_get(neg);
    b.i32_const(0);
    b.i32_ne();
    b.i64_extend_i32_u();
    emit_fnv_byte_from_stack(&mut b, h);
    b.local_get(scale);
    b.i64_extend_i32_u();
    emit_fnv_byte_from_stack(&mut b, h);
    emit_fnv_u64_le(&mut b, h, lo, i);
    emit_fnv_u64_le(&mut b, h, hi, i);
    b.local_get(h);
    m.set_func_body(rt.map_hash_key, b);
}

fn build_map_eq_key(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=key_kind (i32), 1=a (i64), 2=b (i64) -> i32 (1 if equal)
    let mut b = FuncBody::new();

    // 0: String
    b.local_get(0);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.local_get(2);
    b.call(rt.str_eq);
    b.return_();
    b.end();

    // 1: Int64
    b.local_get(0);
    b.i32_const(1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.local_get(2);
    b.i64_eq();
    b.return_();
    b.end();

    // 2: Bool
    b.local_get(0);
    b.i32_const(2);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.i32_wrap_i64();
    b.i32_const(0);
    b.i32_ne();
    b.local_get(2);
    b.i32_wrap_i64();
    b.i32_const(0);
    b.i32_ne();
    b.i32_eq();
    b.return_();
    b.end();

    // 3: Decimal
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_get(2);
    b.i32_wrap_i64();
    b.call(rt.dec_cmp);
    b.i32_eqz();
    m.set_func_body(rt.map_eq_key, b);
}

fn emit_fill_buckets_empty(b: &mut FuncBody, bptr: u32, bcap: u32, i: u32) {
    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(bcap);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(bptr);
    b.local_get(i);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_const(-1);
    b.i32_store(2, 0);
    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();
}

fn build_map_new(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=key_kind (i32), 1=val_size (i32) -> hdr (i32)
    let mut b = FuncBody::new();
    let hdr = 2 + b.add_local(ValType::I32);
    let bptr = 2 + b.add_local(ValType::I32);
    let eptr = 2 + b.add_local(ValType::I32);
    let stride = 2 + b.add_local(ValType::I32);
    let cap = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);

    b.i32_const(8);
    b.local_set(cap);

    b.local_get(1);
    b.i32_const(7);
    b.i32_add();
    b.i32_const(-8);
    b.i32_and();
    b.i32_const(16);
    b.i32_add();
    b.local_set(stride);

    b.i32_const(40);
    b.call(rt.alloc);
    b.local_set(hdr);

    b.local_get(cap);
    b.i32_const(4);
    b.i32_mul();
    b.call(rt.alloc);
    b.local_set(bptr);
    emit_fill_buckets_empty(&mut b, bptr, cap, i);

    b.local_get(cap);
    b.local_get(stride);
    b.i32_mul();
    b.call(rt.alloc);
    b.local_set(eptr);

    b.local_get(hdr);
    b.local_get(bptr);
    b.i32_store(2, 0);
    b.local_get(hdr);
    b.local_get(cap);
    b.i32_store(2, 4);
    b.local_get(hdr);
    b.local_get(eptr);
    b.i32_store(2, 8);
    b.local_get(hdr);
    b.i32_const(0);
    b.i32_store(2, 12);
    b.local_get(hdr);
    b.local_get(cap);
    b.i32_store(2, 16);
    b.local_get(hdr);
    b.i32_const(0);
    b.i32_store(2, 20);
    b.local_get(hdr);
    b.i32_const(0);
    b.i32_store(2, 24);
    b.local_get(hdr);
    b.local_get(0);
    b.i32_store(2, 28);
    b.local_get(hdr);
    b.local_get(1);
    b.i32_store(2, 32);
    b.local_get(hdr);
    b.local_get(stride);
    b.i32_store(2, 36);

    b.local_get(hdr);
    m.set_func_body(rt.map_new, b);
}

fn build_map_rehash(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: hdr (i32)
    let mut b = FuncBody::new();
    let old_bcap = 1 + b.add_local(ValType::I32);
    let new_bcap = 1 + b.add_local(ValType::I32);
    let old_eptr = 1 + b.add_local(ValType::I32);
    let old_elen = 1 + b.add_local(ValType::I32);
    let old_ecap = 1 + b.add_local(ValType::I32);
    let new_ecap = 1 + b.add_local(ValType::I32);
    let live = 1 + b.add_local(ValType::I32);
    let stride = 1 + b.add_local(ValType::I32);
    let kkind = 1 + b.add_local(ValType::I32);
    let new_bptr = 1 + b.add_local(ValType::I32);
    let new_eptr = 1 + b.add_local(ValType::I32);
    let new_elen = 1 + b.add_local(ValType::I32);
    let i = 1 + b.add_local(ValType::I32);
    let src_ep = 1 + b.add_local(ValType::I32);
    let dst_ep = 1 + b.add_local(ValType::I32);
    let mask = 1 + b.add_local(ValType::I32);
    let slot = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_load(2, 4);
    b.local_set(old_bcap);
    b.local_get(0);
    b.i32_load(2, 8);
    b.local_set(old_eptr);
    b.local_get(0);
    b.i32_load(2, 12);
    b.local_set(old_elen);
    b.local_get(0);
    b.i32_load(2, 16);
    b.local_set(old_ecap);
    b.local_get(0);
    b.i32_load(2, 20);
    b.local_set(live);
    b.local_get(0);
    b.i32_load(2, 28);
    b.local_set(kkind);
    b.local_get(0);
    b.i32_load(2, 36);
    b.local_set(stride);

    // new_bcap = if live * 2 >= old_bcap { old_bcap * 2 } else { old_bcap }
    b.local_get(old_bcap);
    b.i32_const(2);
    b.i32_mul();
    b.local_get(old_bcap);
    b.local_get(live);
    b.i32_const(2);
    b.i32_mul();
    b.local_get(old_bcap);
    b.i32_ge_s();
    b.select();
    b.local_set(new_bcap);

    // new_ecap = if live * 2 >= old_ecap { old_ecap * 2 } else { old_ecap }
    b.local_get(old_ecap);
    b.i32_const(2);
    b.i32_mul();
    b.local_get(old_ecap);
    b.local_get(live);
    b.i32_const(2);
    b.i32_mul();
    b.local_get(old_ecap);
    b.i32_ge_s();
    b.select();
    b.local_set(new_ecap);

    b.local_get(new_bcap);
    b.i32_const(4);
    b.i32_mul();
    b.call(rt.alloc);
    b.local_set(new_bptr);
    emit_fill_buckets_empty(&mut b, new_bptr, new_bcap, i);

    b.local_get(new_ecap);
    b.local_get(stride);
    b.i32_mul();
    b.call(rt.alloc);
    b.local_set(new_eptr);

    b.local_get(new_bcap);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(mask);

    b.i32_const(0);
    b.local_set(new_elen);
    b.i32_const(0);
    b.local_set(i);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(old_elen);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(old_eptr);
    b.local_get(i);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(src_ep);
    b.i32_load(2, 0);
    b.if_(BlockType::Empty);
    // Compact alive entry into new_eptr[new_elen]
    b.local_get(new_eptr);
    b.local_get(new_elen);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(dst_ep);
    b.local_get(src_ep);
    b.local_get(stride);
    b.call(rt.mem_copy);

    // Hash key and probe empty bucket
    b.local_get(kkind);
    b.local_get(dst_ep);
    b.i64_load(3, 8);
    b.call(rt.map_hash_key);
    b.i32_wrap_i64();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(new_bptr);
    b.local_get(slot);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_load(2, 0);
    b.i32_const(0);
    b.i32_lt_s();
    b.br_if(1);
    b.local_get(slot);
    b.i32_const(1);
    b.i32_add();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);
    b.br(0);
    b.end();
    b.end();

    b.local_get(new_bptr);
    b.local_get(slot);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.local_get(new_elen);
    b.i32_store(2, 0);

    b.local_get(new_elen);
    b.i32_const(1);
    b.i32_add();
    b.local_set(new_elen);
    b.end();

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    // Write updated fields into hdr
    b.local_get(0);
    b.local_get(new_bptr);
    b.i32_store(2, 0);
    b.local_get(0);
    b.local_get(new_bcap);
    b.i32_store(2, 4);
    b.local_get(0);
    b.local_get(new_eptr);
    b.i32_store(2, 8);
    b.local_get(0);
    b.local_get(new_elen);
    b.i32_store(2, 12);
    b.local_get(0);
    b.local_get(new_ecap);
    b.i32_store(2, 16);
    b.local_get(0);
    b.local_get(new_elen);
    b.i32_store(2, 24);
    m.set_func_body(rt.map_rehash, b);
}

fn build_map_find_entry(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hdr (i32), 1=key (i64) -> entry_idx (i32) or -1
    let mut b = FuncBody::new();
    let bptr = 2 + b.add_local(ValType::I32);
    let mask = 2 + b.add_local(ValType::I32);
    let eptr = 2 + b.add_local(ValType::I32);
    let kkind = 2 + b.add_local(ValType::I32);
    let stride = 2 + b.add_local(ValType::I32);
    let slot = 2 + b.add_local(ValType::I32);
    let state = 2 + b.add_local(ValType::I32);
    let ep = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_load(2, 0);
    b.local_set(bptr);
    b.local_get(0);
    b.i32_load(2, 4);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(mask);
    b.local_get(0);
    b.i32_load(2, 8);
    b.local_set(eptr);
    b.local_get(0);
    b.i32_load(2, 28);
    b.local_set(kkind);
    b.local_get(0);
    b.i32_load(2, 36);
    b.local_set(stride);

    b.local_get(kkind);
    b.local_get(1);
    b.call(rt.map_hash_key);
    b.i32_wrap_i64();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(bptr);
    b.local_get(slot);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_load(2, 0);
    b.local_tee(state);
    b.i32_const(-1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(-1);
    b.return_();
    b.end();

    b.local_get(state);
    b.i32_const(0);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(eptr);
    b.local_get(state);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(ep);
    b.i32_load(2, 0);
    b.if_(BlockType::Empty);
    b.local_get(kkind);
    b.local_get(ep);
    b.i64_load(3, 8);
    b.local_get(1);
    b.call(rt.map_eq_key);
    b.if_(BlockType::Empty);
    b.local_get(state);
    b.return_();
    b.end();
    b.end();
    b.end();

    b.local_get(slot);
    b.i32_const(1);
    b.i32_add();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(-1);
    m.set_func_body(rt.map_find_entry, b);
}

fn build_map_insert_slot(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hdr (i32), 1=key (i64) -> val_ptr (i32)
    let mut b = FuncBody::new();
    let bptr = 2 + b.add_local(ValType::I32);
    let mask = 2 + b.add_local(ValType::I32);
    let eptr = 2 + b.add_local(ValType::I32);
    let kkind = 2 + b.add_local(ValType::I32);
    let stride = 2 + b.add_local(ValType::I32);
    let slot = 2 + b.add_local(ValType::I32);
    let state = 2 + b.add_local(ValType::I32);
    let first_tomb = 2 + b.add_local(ValType::I32);
    let ep = 2 + b.add_local(ValType::I32);
    let eidx = 2 + b.add_local(ValType::I32);
    let target_slot = 2 + b.add_local(ValType::I32);

    // Rehash if (used_buckets + 1) * 10 >= buckets_cap * 7 || entries_len >= entries_cap
    b.local_get(0);
    b.i32_load(2, 24);
    b.i32_const(1);
    b.i32_add();
    b.i32_const(10);
    b.i32_mul();
    b.local_get(0);
    b.i32_load(2, 4);
    b.i32_const(7);
    b.i32_mul();
    b.i32_ge_s();
    b.local_get(0);
    b.i32_load(2, 12);
    b.local_get(0);
    b.i32_load(2, 16);
    b.i32_ge_s();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.call(rt.map_rehash);
    b.end();

    b.local_get(0);
    b.i32_load(2, 0);
    b.local_set(bptr);
    b.local_get(0);
    b.i32_load(2, 4);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(mask);
    b.local_get(0);
    b.i32_load(2, 8);
    b.local_set(eptr);
    b.local_get(0);
    b.i32_load(2, 28);
    b.local_set(kkind);
    b.local_get(0);
    b.i32_load(2, 36);
    b.local_set(stride);

    b.i32_const(-1);
    b.local_set(first_tomb);
    b.local_get(kkind);
    b.local_get(1);
    b.call(rt.map_hash_key);
    b.i32_wrap_i64();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(bptr);
    b.local_get(slot);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_load(2, 0);
    b.local_set(state);

    // Empty bucket -> insert new entry
    b.local_get(state);
    b.i32_const(-1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(first_tomb);
    b.i32_const(0);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(first_tomb);
    b.local_set(target_slot);
    b.else_();
    b.local_get(slot);
    b.local_set(target_slot);
    b.local_get(0);
    b.local_get(0);
    b.i32_load(2, 24);
    b.i32_const(1);
    b.i32_add();
    b.i32_store(2, 24);
    b.end();

    b.local_get(0);
    b.i32_load(2, 12);
    b.local_set(eidx);
    b.local_get(0);
    b.local_get(eidx);
    b.i32_const(1);
    b.i32_add();
    b.i32_store(2, 12);
    b.local_get(0);
    b.local_get(0);
    b.i32_load(2, 20);
    b.i32_const(1);
    b.i32_add();
    b.i32_store(2, 20);

    b.local_get(bptr);
    b.local_get(target_slot);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.local_get(eidx);
    b.i32_store(2, 0);

    b.local_get(eptr);
    b.local_get(eidx);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(ep);
    b.i32_const(1);
    b.i32_store(2, 0); // alive = 1
    b.local_get(ep);
    b.local_get(1);
    b.i64_store(3, 8); // key
    b.local_get(ep);
    b.i32_const(16);
    b.i32_add();
    b.return_();
    b.end();

    // Tombstone bucket -> remember first
    b.local_get(state);
    b.i32_const(-2);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(first_tomb);
    b.i32_const(0);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.local_get(slot);
    b.local_set(first_tomb);
    b.end();
    b.else_();
    // Occupied bucket -> check key equality for in-place overwrite
    b.local_get(eptr);
    b.local_get(state);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(ep);
    b.i32_load(2, 0);
    b.if_(BlockType::Empty);
    b.local_get(kkind);
    b.local_get(ep);
    b.i64_load(3, 8);
    b.local_get(1);
    b.call(rt.map_eq_key);
    b.if_(BlockType::Empty);
    b.local_get(ep);
    b.i32_const(16);
    b.i32_add();
    b.return_();
    b.end();
    b.end();
    b.end();

    b.local_get(slot);
    b.i32_const(1);
    b.i32_add();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(0);
    m.set_func_body(rt.map_insert_slot, b);
}

fn build_map_get_val_ptr(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hdr (i32), 1=key (i64) -> val_ptr (i32) or 0
    let mut b = FuncBody::new();
    let eidx = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.local_get(1);
    b.call(rt.map_find_entry);
    b.local_tee(eidx);
    b.i32_const(0);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_load(2, 8);
    b.local_get(eidx);
    b.local_get(0);
    b.i32_load(2, 36);
    b.i32_mul();
    b.i32_add();
    b.i32_const(16);
    b.i32_add();
    m.set_func_body(rt.map_get_val_ptr, b);
}

fn build_map_remove_val_ptr(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hdr (i32), 1=key (i64) -> val_ptr (i32) or 0
    let mut b = FuncBody::new();
    let bptr = 2 + b.add_local(ValType::I32);
    let mask = 2 + b.add_local(ValType::I32);
    let eptr = 2 + b.add_local(ValType::I32);
    let kkind = 2 + b.add_local(ValType::I32);
    let stride = 2 + b.add_local(ValType::I32);
    let slot = 2 + b.add_local(ValType::I32);
    let state = 2 + b.add_local(ValType::I32);
    let ep = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_load(2, 0);
    b.local_set(bptr);
    b.local_get(0);
    b.i32_load(2, 4);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(mask);
    b.local_get(0);
    b.i32_load(2, 8);
    b.local_set(eptr);
    b.local_get(0);
    b.i32_load(2, 28);
    b.local_set(kkind);
    b.local_get(0);
    b.i32_load(2, 36);
    b.local_set(stride);

    b.local_get(kkind);
    b.local_get(1);
    b.call(rt.map_hash_key);
    b.i32_wrap_i64();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(bptr);
    b.local_get(slot);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_load(2, 0);
    b.local_tee(state);
    b.i32_const(-1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(state);
    b.i32_const(0);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(eptr);
    b.local_get(state);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(ep);
    b.i32_load(2, 0);
    b.if_(BlockType::Empty);
    b.local_get(kkind);
    b.local_get(ep);
    b.i64_load(3, 8);
    b.local_get(1);
    b.call(rt.map_eq_key);
    b.if_(BlockType::Empty);
    // Mark entry dead + tombstone bucket + decrement live_count
    b.local_get(ep);
    b.i32_const(0);
    b.i32_store(2, 0);
    b.local_get(bptr);
    b.local_get(slot);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_const(-2);
    b.i32_store(2, 0);
    b.local_get(0);
    b.local_get(0);
    b.i32_load(2, 20);
    b.i32_const(1);
    b.i32_sub();
    b.i32_store(2, 20);

    b.local_get(ep);
    b.i32_const(16);
    b.i32_add();
    b.return_();
    b.end();
    b.end();
    b.end();

    b.local_get(slot);
    b.i32_const(1);
    b.i32_add();
    b.local_get(mask);
    b.i32_and();
    b.local_set(slot);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(0);
    m.set_func_body(rt.map_remove_val_ptr, b);
}

fn build_map_keys(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hdr (i32), 1=key_size (i32) -> Vec<K> hdr (i32)
    let mut b = FuncBody::new();
    let live = 2 + b.add_local(ValType::I32);
    let elen = 2 + b.add_local(ValType::I32);
    let eptr = 2 + b.add_local(ValType::I32);
    let stride = 2 + b.add_local(ValType::I32);
    let vec = 2 + b.add_local(ValType::I32);
    let vdata = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);
    let out_i = 2 + b.add_local(ValType::I32);
    let ep = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_load(2, 20);
    b.local_set(live);
    b.local_get(0);
    b.i32_load(2, 12);
    b.local_set(elen);
    b.local_get(0);
    b.i32_load(2, 8);
    b.local_set(eptr);
    b.local_get(0);
    b.i32_load(2, 36);
    b.local_set(stride);

    b.local_get(1);
    b.local_get(live);
    b.call(rt.vec_new);
    b.local_tee(vec);
    b.i32_load(2, 0);
    b.local_set(vdata);

    b.i32_const(0);
    b.local_set(i);
    b.i32_const(0);
    b.local_set(out_i);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(elen);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(eptr);
    b.local_get(i);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(ep);
    b.i32_load(2, 0);
    b.if_(BlockType::Empty);
    b.local_get(vdata);
    b.local_get(out_i);
    b.local_get(1);
    b.i32_mul();
    b.i32_add();
    b.local_get(ep);
    b.i32_const(8);
    b.i32_add();
    b.local_get(1);
    b.call(rt.mem_copy);
    b.local_get(out_i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(out_i);
    b.end();

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.local_get(vec);
    b.local_get(out_i);
    b.i32_store(2, 4);
    b.local_get(vec);
    m.set_func_body(rt.map_keys, b);
}

fn build_map_values(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: hdr (i32) -> Vec<V> hdr (i32)
    let mut b = FuncBody::new();
    let live = 1 + b.add_local(ValType::I32);
    let elen = 1 + b.add_local(ValType::I32);
    let eptr = 1 + b.add_local(ValType::I32);
    let vsz = 1 + b.add_local(ValType::I32);
    let stride = 1 + b.add_local(ValType::I32);
    let vec = 1 + b.add_local(ValType::I32);
    let vdata = 1 + b.add_local(ValType::I32);
    let i = 1 + b.add_local(ValType::I32);
    let out_i = 1 + b.add_local(ValType::I32);
    let ep = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_load(2, 20);
    b.local_set(live);
    b.local_get(0);
    b.i32_load(2, 12);
    b.local_set(elen);
    b.local_get(0);
    b.i32_load(2, 8);
    b.local_set(eptr);
    b.local_get(0);
    b.i32_load(2, 32);
    b.local_set(vsz);
    b.local_get(0);
    b.i32_load(2, 36);
    b.local_set(stride);

    b.local_get(vsz);
    b.local_get(live);
    b.call(rt.vec_new);
    b.local_tee(vec);
    b.i32_load(2, 0);
    b.local_set(vdata);

    b.i32_const(0);
    b.local_set(i);
    b.i32_const(0);
    b.local_set(out_i);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(elen);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(eptr);
    b.local_get(i);
    b.local_get(stride);
    b.i32_mul();
    b.i32_add();
    b.local_tee(ep);
    b.i32_load(2, 0);
    b.if_(BlockType::Empty);
    b.local_get(vdata);
    b.local_get(out_i);
    b.local_get(vsz);
    b.i32_mul();
    b.i32_add();
    b.local_get(ep);
    b.i32_const(16);
    b.i32_add();
    b.local_get(vsz);
    b.call(rt.mem_copy);
    b.local_get(out_i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(out_i);
    b.end();

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.local_get(vec);
    b.local_get(out_i);
    b.i32_store(2, 4);
    b.local_get(vec);
    m.set_func_body(rt.map_values, b);
}

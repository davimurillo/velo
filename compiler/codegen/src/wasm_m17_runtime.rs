//! WebAssembly runtime primitives for M17 (`VELO-SPEC-020`):
//! - Unsigned 64-bit decimal printing (`print_u64`)
//! - `String::as_bytes` (`Vec<UInt8>` with 1 byte per element)
//! - Strict RFC 3629 UTF-8 validation (`String::from_utf8` -> `AbiStatus::InvalidUtf8 = 17`)
//! - O(1) bounds-checked byte lookup (`String::byte_at` -> `Option<UInt8>`)

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use crate::wasm_runtime::{FMT_BUF, RuntimeFuncs};
use velo_rt_abi::AbiStatus;

pub(crate) fn emit_m17_runtime(m: &mut WasmModule, rt: &RuntimeFuncs) {
    build_print_u64(m, rt);
    build_str_as_bytes(m, rt);
    build_str_from_utf8(m, rt);
    build_str_byte_at(m, rt);
}

fn build_print_u64(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: v (i64 interpreted as unsigned u64)
    let mut b = FuncBody::new();
    let v = 1 + b.add_local(ValType::I64);
    let pos = 1 + b.add_local(ValType::I32);
    let end_pos = FMT_BUF + 32;

    b.local_get(0);
    b.local_set(v);

    // Store trailing '\n' at FMT_BUF + 31
    b.i32_const(FMT_BUF + 31);
    b.local_tee(pos);
    b.i32_const(b'\n' as i32);
    b.i32_store8(0, 0);

    b.local_get(v);
    b.i64_eqz();
    b.if_(BlockType::Empty);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.i32_const(b'0' as i32);
    b.i32_store8(0, 0);
    b.else_();
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(v);
    b.i64_eqz();
    b.br_if(1);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.local_get(v);
    b.i64_const(10);
    b.i64_rem_u();
    b.i32_wrap_i64();
    b.i32_const(b'0' as i32);
    b.i32_add();
    b.i32_store8(0, 0);
    b.local_get(v);
    b.i64_const(10);
    b.i64_div_u();
    b.local_set(v);
    b.br(0);
    b.end();
    b.end();
    b.end();

    // fd_write(1, pos, end_pos - pos)
    b.i32_const(1);
    b.local_get(pos);
    b.i32_const(end_pos);
    b.local_get(pos);
    b.i32_sub();
    b.call(rt.write_fd);

    m.set_func_body(rt.print_u64, b);
}

fn build_str_as_bytes(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: s (packed ptr | len<<32) -> Vec<UInt8> hdr (i32)
    let mut b = FuncBody::new();
    let ptr = 1 + b.add_local(ValType::I32);
    let len = 1 + b.add_local(ValType::I32);
    let cap = 1 + b.add_local(ValType::I32);
    let vec = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(ptr);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(len);

    // cap = max(len, 4)
    b.local_get(len);
    b.i32_const(4);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    b.local_get(len);
    b.local_set(cap);
    b.else_();
    b.i32_const(4);
    b.local_set(cap);
    b.end();

    b.i32_const(1); // elem_size = 1 byte
    b.local_get(cap);
    b.call(rt.vec_new);
    b.local_set(vec);

    b.local_get(len);
    b.i32_const(0);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_get(ptr);
    b.local_get(len);
    b.call(rt.mem_copy);
    b.local_get(vec);
    b.local_get(len);
    b.i32_store(2, 4);
    b.end();

    b.local_get(vec);
    m.set_func_body(rt.str_as_bytes, b);
}

fn emit_is_cont_byte(b: &mut FuncBody, local: u32) {
    // (byte & 0xC0) == 0x80
    b.local_get(local);
    b.i32_const(0xC0);
    b.i32_and();
    b.i32_const(0x80);
    b.i32_eq();
}

fn emit_in_range(b: &mut FuncBody, local: u32, lo: i32, hi: i32) {
    b.local_get(local);
    b.i32_const(lo);
    b.i32_ge_u();
    b.local_get(local);
    b.i32_const(hi);
    b.i32_le_u();
    b.i32_and();
}

fn emit_return_invalid_utf8(b: &mut FuncBody, rt: &RuntimeFuncs) {
    b.i32_const(AbiStatus::InvalidUtf8 as i32);
    b.call(rt.res_err);
    b.return_();
}

fn build_str_from_utf8(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: vec_ptr (i32) -> Result<String, Error> ptr (i32)
    let mut b = FuncBody::new();
    let data = 1 + b.add_local(ValType::I32);
    let len = 1 + b.add_local(ValType::I32);
    let i = 1 + b.add_local(ValType::I32);
    let b0 = 1 + b.add_local(ValType::I32);
    let b1 = 1 + b.add_local(ValType::I32);
    let b2 = 1 + b.add_local(ValType::I32);
    let b3 = 1 + b.add_local(ValType::I32);
    let out_ptr = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_load(2, 0);
    b.local_set(data);
    b.local_get(0);
    b.i32_load(2, 4);
    b.local_set(len);
    b.i32_const(0);
    b.local_set(i);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(len);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(data);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(b0);

    // 1-byte ASCII: 0x00..=0x7F
    b.local_get(b0);
    b.i32_const(0x7F);
    b.i32_le_u();
    b.if_(BlockType::Empty);
    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(1); // continue loop
    b.end();

    // 2-byte: 0xC2..=0xDF, then 0x80..=0xBF
    emit_in_range(&mut b, b0, 0xC2, 0xDF);
    b.if_(BlockType::Empty);
    b.local_get(i);
    b.i32_const(2);
    b.i32_add();
    b.local_get(len);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.local_get(data);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 1);
    b.local_set(b1);
    emit_is_cont_byte(&mut b, b1);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.local_get(i);
    b.i32_const(2);
    b.i32_add();
    b.local_set(i);
    b.br(1);
    b.end();

    // 3-byte: 0xE0..=0xEF
    emit_in_range(&mut b, b0, 0xE0, 0xEF);
    b.if_(BlockType::Empty);
    b.local_get(i);
    b.i32_const(3);
    b.i32_add();
    b.local_get(len);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.local_get(data);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 1);
    b.local_set(b1);
    b.local_get(data);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 2);
    b.local_set(b2);
    emit_is_cont_byte(&mut b, b2);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    // E0: b1 in A0..=BF; ED: b1 in 80..=9F; else: b1 in 80..=BF
    b.local_get(b0);
    b.i32_const(0xE0);
    b.i32_eq();
    b.if_(BlockType::Empty);
    emit_in_range(&mut b, b1, 0xA0, 0xBF);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.else_();
    b.local_get(b0);
    b.i32_const(0xED);
    b.i32_eq();
    b.if_(BlockType::Empty);
    emit_in_range(&mut b, b1, 0x80, 0x9F);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.else_();
    emit_is_cont_byte(&mut b, b1);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.end();
    b.end();
    b.local_get(i);
    b.i32_const(3);
    b.i32_add();
    b.local_set(i);
    b.br(1);
    b.end();

    // 4-byte: 0xF0..=0xF4
    emit_in_range(&mut b, b0, 0xF0, 0xF4);
    b.if_(BlockType::Empty);
    b.local_get(i);
    b.i32_const(4);
    b.i32_add();
    b.local_get(len);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.local_get(data);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 1);
    b.local_set(b1);
    b.local_get(data);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 2);
    b.local_set(b2);
    b.local_get(data);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 3);
    b.local_set(b3);
    emit_is_cont_byte(&mut b, b2);
    emit_is_cont_byte(&mut b, b3);
    b.i32_and();
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    // F0: b1 in 90..=BF; F4: b1 in 80..=8F; F1..=F3: b1 in 80..=BF
    b.local_get(b0);
    b.i32_const(0xF0);
    b.i32_eq();
    b.if_(BlockType::Empty);
    emit_in_range(&mut b, b1, 0x90, 0xBF);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.else_();
    b.local_get(b0);
    b.i32_const(0xF4);
    b.i32_eq();
    b.if_(BlockType::Empty);
    emit_in_range(&mut b, b1, 0x80, 0x8F);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.else_();
    emit_is_cont_byte(&mut b, b1);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    emit_return_invalid_utf8(&mut b, rt);
    b.end();
    b.end();
    b.end();
    b.local_get(i);
    b.i32_const(4);
    b.i32_add();
    b.local_set(i);
    b.br(1);
    b.end();

    // Any other leading byte (0x80..=0xC1, 0xF5..=0xFF) is invalid UTF-8
    emit_return_invalid_utf8(&mut b, rt);

    b.end(); // loop
    b.end(); // block

    // Valid UTF-8 -> clone bytes to fresh owned string storage
    b.local_get(len);
    b.i32_const(0);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    b.local_get(data);
    b.local_get(len);
    b.call(rt.mem_clone);
    b.local_set(out_ptr);
    b.else_();
    b.i32_const(0);
    b.local_set(out_ptr);
    b.end();

    b.local_get(len);
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.local_get(out_ptr);
    b.i64_extend_i32_u();
    b.i64_or();
    b.call(rt.res_ok);

    m.set_func_body(rt.str_from_utf8, b);
}

fn build_str_byte_at(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0 = s (packed i64), 1 = idx (i64) -> Option<UInt8> ptr (i32, 8 bytes: tag@0, u8@4)
    let mut b = FuncBody::new();
    let ptr = 2 + b.add_local(ValType::I32);
    let len = 2 + b.add_local(ValType::I64);
    let opt = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(ptr);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.local_set(len);

    b.i32_const(8);
    b.call(rt.alloc);
    b.local_set(opt);

    // Out of bounds: idx < 0 || idx >= len
    b.local_get(1);
    b.i64_const(0);
    b.i64_lt_s();
    b.local_get(1);
    b.local_get(len);
    b.i64_ge_s();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.local_get(opt);
    b.i32_const(0);
    b.i32_store(2, 0);
    b.else_();
    b.local_get(opt);
    b.i32_const(1);
    b.i32_store(2, 0);
    b.local_get(opt);
    b.local_get(ptr);
    b.local_get(1);
    b.i32_wrap_i64();
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_store8(0, 4);
    b.end();

    b.local_get(opt);
    m.set_func_body(rt.str_byte_at, b);
}

//! `InstKind::Sys` in WASM: text without copies, and files in parts (VELO-SPEC-050).
//!
//! Only the functions the program uses are emitted.

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use crate::wasm_runtime::{IO_IOVEC, IO_NWRITTEN, RuntimeFuncs};
use velo_ir::SysOp;
use velo_rt_abi::AbiStatus;

/// Functions by `SysOp as usize`.
pub(crate) type SysFuncs = [Option<u32>; SysOp::ALL.len()];

const ERRNO_INTR: i32 = 27;

pub(crate) fn reserve(m: &mut WasmModule, used: [bool; SysOp::ALL.len()]) -> SysFuncs {
    use ValType::{I32, I64};
    let mut f = SysFuncs::default();
    for (op, _) in SysOp::ALL.into_iter().filter(|(op, _)| used[*op as usize]) {
        let (params, results) = match op {
            // The text is already a pointer and a length, as the slice is.
            SysOp::StrBytes => continue,
            SysOp::StrAdopt => (vec![I32], vec![I32]),
            SysOp::BytesAppend => (vec![I32, I64], vec![]),
            SysOp::BytesZero => (vec![I64], vec![I32]),
            SysOp::BytesClear => (vec![I32], vec![]),
            SysOp::BytesFind => (vec![I64, I64, I64], vec![I64]),
            SysOp::FsOpenRead => (vec![I64], vec![I32]),
            SysOp::FsOpenWrite => (vec![I64, I32], vec![I32]),
            SysOp::FsRead | SysOp::FsWrite => (vec![I64, I64], vec![I32]),
            SysOp::FsClose | SysOp::IoWrite => (vec![I64], vec![I32]),
        };
        f[op as usize] = Some(m.reserve_func(params, results));
    }
    f
}

pub(crate) fn emit(m: &mut WasmModule, rt: &RuntimeFuncs, funcs: &SysFuncs) {
    for (op, _) in SysOp::ALL {
        let Some(f) = funcs[op as usize] else { continue };
        let b = match op {
            SysOp::StrBytes => continue,
            SysOp::StrAdopt => str_adopt(rt),
            SysOp::BytesAppend => bytes_append(rt),
            SysOp::BytesZero => bytes_zero(rt),
            SysOp::BytesClear => bytes_clear(),
            SysOp::BytesFind => bytes_find(rt),
            SysOp::FsOpenRead => open(rt, false),
            SysOp::FsOpenWrite => open(rt, true),
            SysOp::FsRead => read(rt),
            SysOp::FsWrite => write(rt, false),
            SysOp::FsClose => close(rt),
            SysOp::IoWrite => write(rt, true),
        };
        m.set_func_body(f, b);
    }
}

/// Pushes the pointer and then the length of the text or slice in local `v`.
pub(crate) fn unpack(b: &mut FuncBody, v: u32) {
    b.local_get(v);
    b.i32_wrap_i64();
    unpack_len(b, v);
}

fn unpack_len(b: &mut FuncBody, v: u32) {
    b.local_get(v);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
}

fn str_adopt(rt: &RuntimeFuncs) -> FuncBody {
    let mut b = FuncBody::new();
    b.local_get(0);
    b.i32_load(2, 0);
    b.local_get(0);
    b.i32_load(2, 4);
    b.call(rt.str_from_utf8);
    b
}

fn bytes_append(rt: &RuntimeFuncs) -> FuncBody {
    let mut b = FuncBody::new();
    let len = 2 + b.add_local(ValType::I32);
    let new = 2 + b.add_local(ValType::I32);
    b.local_get(0);
    b.i32_load(2, 4);
    b.local_tee(len);
    unpack_len(&mut b, 1);
    b.i32_add();
    b.local_set(new);
    b.local_get(0);
    b.local_get(new);
    b.call(rt.vec_ensure_cap);
    b.local_get(0);
    b.i32_load(2, 0);
    b.local_get(len);
    b.i32_add();
    unpack(&mut b, 1);
    b.call(rt.mem_copy);
    b.local_get(0);
    b.local_get(new);
    b.i32_store(2, 4);
    b
}

fn bytes_zero(rt: &RuntimeFuncs) -> FuncBody {
    let mut b = FuncBody::new();
    let len = 1 + b.add_local(ValType::I32);
    let vec = 1 + b.add_local(ValType::I32);
    let p = 1 + b.add_local(ValType::I32);
    let end = 1 + b.add_local(ValType::I32);
    // Negative sizes give an empty list, and those beyond the address space can not be served.
    b.local_get(0);
    b.i64_const(0);
    b.local_get(0);
    b.i64_const(0);
    b.i64_gt_s();
    b.select();
    b.local_set(0);
    b.local_get(0);
    b.i64_const(i64::from(i32::MAX) - 64);
    b.i64_gt_s();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.trap);
    b.end();
    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(len);
    b.i32_const(1);
    b.local_get(len);
    b.call(rt.vec_new);
    b.local_tee(vec);
    b.local_get(len);
    b.i32_store(2, 4);
    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_tee(p);
    b.local_get(len);
    b.i32_add();
    b.local_set(end);
    // Blocks take whole groups of 8 bytes.
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(p);
    b.local_get(end);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(p);
    b.i64_const(0);
    b.i64_store(3, 0);
    b.local_get(p);
    b.i32_const(8);
    b.i32_add();
    b.local_set(p);
    b.br(0);
    b.end();
    b.end();
    b.local_get(vec);
    b
}

fn bytes_clear() -> FuncBody {
    let mut b = FuncBody::new();
    b.local_get(0);
    b.i32_const(0);
    b.i32_store(2, 4);
    b
}

fn bytes_find(rt: &RuntimeFuncs) -> FuncBody {
    let mut b = FuncBody::new();
    let base = 3 + b.add_local(ValType::I32);
    let end = 3 + b.add_local(ValType::I32);
    let at = 3 + b.add_local(ValType::I32);
    // As unsigned, a negative position is beyond the end.
    b.local_get(2);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i64_ge_u();
    b.if_(BlockType::Empty);
    b.i64_const(-1);
    b.return_();
    b.end();
    unpack(&mut b, 0);
    b.local_set(end);
    b.local_tee(base);
    b.local_get(end);
    b.i32_add();
    b.local_set(end);
    b.local_get(base);
    b.local_get(2);
    b.i32_wrap_i64();
    b.i32_add();
    b.local_get(end);
    b.local_get(1);
    b.i32_wrap_i64();
    b.call(rt.find_byte);
    b.local_tee(at);
    b.local_get(base);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.i64_const(-1);
    b.local_get(at);
    b.local_get(end);
    b.i32_ne();
    b.select();
    b
}

fn open(rt: &RuntimeFuncs, write: bool) -> FuncBody {
    let mut b = FuncBody::new();
    let params = if write { 2 } else { 1 };
    let fd = params + b.add_local(ValType::I32);
    unpack(&mut b, 0);
    if write {
        // CREAT, and then APPEND (in the high half) or TRUNC.
        b.i32_const(1 | 1 << 16);
        b.i32_const(1 | 8);
        b.local_get(1);
        b.select();
        b.i64_const(64); // RIGHT_FD_WRITE
    } else {
        b.i32_const(0);
        b.i64_const(2); // RIGHT_FD_READ
    }
    b.call(rt.m19.wasi_open_path.unwrap());
    b.local_tee(fd);
    b.i32_const(0);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_get(fd);
    b.i32_sub();
    b.call(rt.res_err);
    b.return_();
    b.end();
    b.local_get(fd);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    b
}

fn return_error_if(b: &mut FuncBody, rt: &RuntimeFuncs) {
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();
}

fn read(rt: &RuntimeFuncs) -> FuncBody {
    let mut b = FuncBody::new();
    let err = 2 + b.add_local(ValType::I32);
    b.i32_const(IO_IOVEC);
    b.local_get(1);
    b.i64_store(3, 0); // the slice is already a pointer and a length
    b.loop_(BlockType::Empty);
    b.local_get(0);
    b.i32_wrap_i64();
    b.i32_const(IO_IOVEC);
    b.i32_const(1);
    b.i32_const(IO_NWRITTEN);
    b.call(rt.m19.wasi_fd_read.unwrap());
    b.local_tee(err);
    b.i32_const(ERRNO_INTR);
    b.i32_eq();
    b.br_if(0);
    b.end();
    b.local_get(err);
    return_error_if(&mut b, rt);
    b.i32_const(IO_NWRITTEN);
    b.i32_load(2, 0);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    b
}

/// Writes everything, in as many steps as it takes, to the file in the first parameter or, if there
/// is none, to standard output.
fn write(rt: &RuntimeFuncs, stdout: bool) -> FuncBody {
    let mut b = FuncBody::new();
    let data = if stdout { 0 } else { 1 };
    let p = data + 1 + b.add_local(ValType::I32);
    let left = data + 1 + b.add_local(ValType::I32);
    let err = data + 1 + b.add_local(ValType::I32);
    let n = data + 1 + b.add_local(ValType::I32);
    unpack(&mut b, data);
    b.local_set(left);
    b.local_set(p);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(left);
    b.i32_eqz();
    b.br_if(1);
    b.i32_const(IO_IOVEC);
    b.local_get(p);
    b.i32_store(2, 0);
    b.i32_const(IO_IOVEC);
    b.local_get(left);
    b.i32_store(2, 4);
    if stdout {
        b.i32_const(1);
    } else {
        b.local_get(0);
        b.i32_wrap_i64();
    }
    b.i32_const(IO_IOVEC);
    b.i32_const(1);
    b.i32_const(IO_NWRITTEN);
    b.call(rt.wasi_fd_write);
    b.local_tee(err);
    b.i32_const(ERRNO_INTR);
    b.i32_eq();
    b.br_if(0);
    b.local_get(err);
    return_error_if(&mut b, rt);
    b.i32_const(IO_NWRITTEN);
    b.i32_load(2, 0);
    b.local_tee(n);
    b.i32_eqz();
    return_error_if(&mut b, rt);
    b.local_get(p);
    b.local_get(n);
    b.i32_add();
    b.local_set(p);
    b.local_get(left);
    b.local_get(n);
    b.i32_sub();
    b.local_set(left);
    b.br(0);
    b.end();
    b.end();
    b.i64_const(0);
    b.call(rt.res_ok);
    b
}

fn close(rt: &RuntimeFuncs) -> FuncBody {
    let mut b = FuncBody::new();
    b.local_get(0);
    b.i32_wrap_i64();
    b.call(rt.m19.wasi_fd_close.unwrap());
    return_error_if(&mut b, rt);
    b.i64_const(0);
    b.call(rt.res_ok);
    b
}

/// `(from, end, byte)`: where `byte` is first, or `end`. It looks at 8 bytes at a time.
pub(crate) fn find_byte() -> FuncBody {
    const ONES: i64 = 0x0101_0101_0101_0101;
    let mut b = FuncBody::new();
    let all = 3 + b.add_local(ValType::I64);
    let x = 3 + b.add_local(ValType::I64);
    b.local_get(2);
    b.i64_extend_i32_u();
    b.i64_const(ONES);
    b.i64_mul();
    b.local_set(all);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(1);
    b.local_get(0);
    b.i32_sub();
    b.i32_const(8);
    b.i32_lt_u();
    b.br_if(1);
    // A byte of `x` is zero where it is the one searched.
    b.local_get(0);
    b.i64_load(0, 0);
    b.local_get(all);
    b.i64_xor();
    b.local_tee(x);
    b.i64_const(ONES);
    b.i64_sub();
    b.local_get(x);
    b.i64_const(-1);
    b.i64_xor();
    b.i64_and();
    b.i64_const(ONES << 7);
    b.i64_and();
    b.i64_eqz();
    b.i32_eqz();
    b.br_if(1);
    b.local_get(0);
    b.i32_const(8);
    b.i32_add();
    b.local_set(0);
    b.br(0);
    b.end();
    b.end();
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(0);
    b.local_get(1);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(0);
    b.i32_load8_u(0, 0);
    b.local_get(2);
    b.i32_eq();
    b.br_if(1);
    b.local_get(0);
    b.i32_const(1);
    b.i32_add();
    b.local_set(0);
    b.br(0);
    b.end();
    b.end();
    b.local_get(0);
    b
}

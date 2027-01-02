//! Modular WebAssembly + WASI Preview 1 runtime primitives for M19 (`VELO-SPEC-022`):
//! - Real OS/WASI filesystem (`fs_read_bytes`, `fs_write_bytes`, `fs_exists`)
//! - `stderr` (`eprint_str`) & `stdin` (`io_read_line_bytes`)
//! - CLI args (`env_args`) & environment variables (`env_var`)
//! - OS/WASI CSPRNG (`crypto_random_bytes` via `random_get`)
//!
//! All extra WASI imports are strictly modular: modules that do not use M19
//! instructions emit zero extra WASI imports, preserving full compatibility with
//! minimal browser/Node.js WASI shims (`fd_write` + `proc_exit`).

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use crate::wasm_runtime::{IO_IOVEC, IO_NL_BYTE, IO_NWRITTEN, MOCK_RNG_INIT, MOCK_RNG_STATE, RuntimeFuncs, StaticData};
use velo_ir::{InstKind, IrModule, SysOp};
use velo_rt_abi::AbiStatus;

/// Which modular WASI Preview 1 capability families the IR module actually uses.
#[derive(Debug, Clone, Copy, Default)]
pub struct WasiImportNeeds {
    pub need_fs: bool,
    pub need_stdin: bool,
    pub need_env_args: bool,
    pub need_env_var: bool,
    pub need_random: bool,
    pub need_clock: bool,
    /// Operations of `InstKind::Sys` by their number.
    pub sys: [bool; SysOp::ALL.len()],
}

impl WasiImportNeeds {
    pub fn scan(ir: &IrModule) -> Self {
        let mut needs = Self::default();
        for func in &ir.functions {
            for bb in &func.blocks {
                for inst in &bb.instructions {
                    match inst.kind {
                        InstKind::FsReadBytes(_)
                        | InstKind::FsWriteBytes { .. }
                        | InstKind::FsExists(_) => needs.need_fs = true,
                        InstKind::Sys { op, .. } => {
                            needs.sys[op as usize] = true;
                            needs.need_fs |= !op.is_pure() && op != SysOp::IoWrite;
                        }
                        InstKind::IoReadLineBytes => needs.need_stdin = true,
                        InstKind::EnvArgs => needs.need_env_args = true,
                        InstKind::EnvVar(_) => needs.need_env_var = true,
                        InstKind::CryptoRandomBytes(_) => needs.need_random = true,
                        InstKind::ClockNowMs => needs.need_clock = true,
                        _ => {}
                    }
                }
            }
        }
        needs
    }

    pub fn need_fd_read(self) -> bool {
        self.need_fs || self.need_stdin
    }

    pub fn need_environ(self) -> bool {
        self.need_env_args || self.need_env_var || self.need_random || self.need_clock
    }
}

/// Optional M19 WASI imports & runtime helper function indices.
#[derive(Debug, Clone, Copy, Default)]
pub struct M19RuntimeFuncs {
    pub wasi_fd_read: Option<u32>,
    pub wasi_fd_close: Option<u32>,
    pub wasi_fd_prestat_get: Option<u32>,
    pub wasi_fd_prestat_dir_name: Option<u32>,
    pub wasi_path_open: Option<u32>,
    pub wasi_args_sizes_get: Option<u32>,
    pub wasi_args_get: Option<u32>,
    pub wasi_environ_sizes_get: Option<u32>,
    pub wasi_environ_get: Option<u32>,
    pub wasi_random_get: Option<u32>,
    pub wasi_clock_time_get: Option<u32>,

    pub eprint_str: u32,
    pub wasi_open_path: Option<u32>,
    pub fs_read_bytes: Option<u32>,
    pub fs_write_bytes: Option<u32>,
    pub fs_exists: Option<u32>,
    pub io_read_line_bytes: Option<u32>,
    pub wasi_env_lookup: Option<u32>,
    pub wasi_sandbox_allows: Option<u32>,
    pub env_args: Option<u32>,
    pub env_var: Option<u32>,
    pub crypto_random_bytes: Option<u32>,
    pub clock_now_ms: Option<u32>,
}

/// Phase 1 (MUST run before any `reserve_func`): register only needed WASI imports.
pub(crate) fn register_m19_wasi_imports(
    m: &mut WasmModule,
    needs: WasiImportNeeds,
) -> M19RuntimeFuncs {
    let mut f = M19RuntimeFuncs::default();
    if needs.need_fd_read() {
        f.wasi_fd_read = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "fd_read",
            vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
    }
    if needs.need_fs {
        f.wasi_fd_close = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "fd_close",
            vec![ValType::I32],
            vec![ValType::I32],
        ));
        f.wasi_fd_prestat_get = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "fd_prestat_get",
            vec![ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
        f.wasi_fd_prestat_dir_name = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "fd_prestat_dir_name",
            vec![ValType::I32, ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
        f.wasi_path_open = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "path_open",
            vec![
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I64,
                ValType::I64,
                ValType::I32,
                ValType::I32,
            ],
            vec![ValType::I32],
        ));
    }
    if needs.need_env_args {
        f.wasi_args_sizes_get = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "args_sizes_get",
            vec![ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
        f.wasi_args_get = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "args_get",
            vec![ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
    }
    if needs.need_environ() {
        f.wasi_environ_sizes_get = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "environ_sizes_get",
            vec![ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
        f.wasi_environ_get = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "environ_get",
            vec![ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
    }
    if needs.need_random {
        f.wasi_random_get = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "random_get",
            vec![ValType::I32, ValType::I32],
            vec![ValType::I32],
        ));
    }
    if needs.need_clock {
        f.wasi_clock_time_get = Some(m.add_import_func(
            "wasi_snapshot_preview1",
            "clock_time_get",
            vec![ValType::I32, ValType::I64, ValType::I32],
            vec![ValType::I32],
        ));
    }
    f
}

/// Phase 2: reserve needed defined runtime helpers.
pub(crate) fn reserve_m19_funcs(
    m: &mut WasmModule,
    needs: WasiImportNeeds,
    f: &mut M19RuntimeFuncs,
) {
    f.eprint_str = m.reserve_func(vec![ValType::I64], vec![]);
    if needs.need_fs {
        f.wasi_open_path = Some(m.reserve_func(
            vec![ValType::I32, ValType::I32, ValType::I32, ValType::I64],
            vec![ValType::I32],
        ));
        f.fs_read_bytes = Some(m.reserve_func(vec![ValType::I64], vec![ValType::I32]));
        f.fs_write_bytes = Some(m.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]));
        f.fs_exists = Some(m.reserve_func(vec![ValType::I64], vec![ValType::I32]));
    }
    if needs.need_stdin {
        f.io_read_line_bytes = Some(m.reserve_func(vec![], vec![ValType::I32]));
    }
    if needs.need_environ() {
        f.wasi_env_lookup = Some(m.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I64]));
        f.wasi_sandbox_allows =
            Some(m.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]));
    }
    if needs.need_env_args {
        f.env_args = Some(m.reserve_func(vec![], vec![ValType::I32]));
    }
    if needs.need_env_var {
        f.env_var = Some(m.reserve_func(vec![ValType::I64], vec![ValType::I32]));
    }
    if needs.need_random {
        f.crypto_random_bytes = Some(m.reserve_func(vec![ValType::I64], vec![ValType::I32]));
    }
    if needs.need_clock {
        f.clock_now_ms = Some(m.reserve_func(vec![], vec![ValType::I32]));
    }
}

/// Phase 3: emit function bodies for all reserved M19 helpers.
pub(crate) fn emit_m19_runtime(
    m: &mut WasmModule,
    rt: &RuntimeFuncs,
    data: &StaticData,
    needs: WasiImportNeeds,
) {
    build_eprint_str(m, rt);
    if needs.need_fs {
        build_wasi_open_path(m, rt);
        build_fs_read_bytes(m, rt);
        build_fs_write_bytes(m, rt);
        build_fs_exists(m, rt);
    }
    if needs.need_stdin {
        build_io_read_line_bytes(m, rt);
    }
    if needs.need_environ() {
        build_wasi_env_lookup(m, rt);
        build_wasi_sandbox_allows(m, rt, data);
    }
    if needs.need_env_args {
        build_env_args(m, rt, data);
    }
    if needs.need_env_var {
        build_env_var(m, rt, data);
    }
    if needs.need_random {
        build_crypto_random_bytes(m, rt, data);
    }
    if needs.need_clock {
        build_clock_now_ms(m, rt, data);
    }
}

fn build_eprint_str(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: packed i64 (lo32 = ptr, hi32 = len) -> writes to fd 2 (stderr) + '\n'
    let mut b = FuncBody::new();
    b.i32_const(2);
    b.local_get(0);
    b.i32_wrap_i64();
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.call(rt.write_fd);

    b.i32_const(2);
    b.i32_const(IO_NL_BYTE);
    b.i32_const(1);
    b.call(rt.write_fd);
    m.set_func_body(rt.m19.eprint_str, b);
}

fn build_wasi_open_path(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=path_ptr(i32), 1=path_len(i32), 2=oflags(i32), 3=rights(i64)
    // returns: opened_fd (>= 0) or -(AbiStatus as i32) (< 0)
    let mut b = FuncBody::new();
    let prestat = 4 + b.add_local(ValType::I32);
    let out_fd = 4 + b.add_local(ValType::I32);
    let fd = 4 + b.add_local(ValType::I32);
    let dlen = 4 + b.add_local(ValType::I32);
    let dbuf = 4 + b.add_local(ValType::I32);
    let matched = 4 + b.add_local(ValType::I32);
    let rel_ptr = 4 + b.add_local(ValType::I32);
    let rel_len = 4 + b.add_local(ValType::I32);
    let idx = 4 + b.add_local(ValType::I32);
    let oerr = 4 + b.add_local(ValType::I32);

    // Reject empty path
    b.local_get(1);
    b.i32_const(0);
    b.i32_le_s();
    b.if_(BlockType::Empty);
    b.i32_const(-(AbiStatus::IoError as i32));
    b.return_();
    b.end();

    b.i32_const(16);
    b.call(rt.alloc);
    b.local_set(prestat);
    b.i32_const(8);
    b.call(rt.alloc);
    b.local_set(out_fd);

    b.i32_const(3);
    b.local_set(fd);

    b.block(BlockType::Empty); // outer break when prestat fails
    b.loop_(BlockType::Empty);
    b.local_get(fd);
    b.local_get(prestat);
    b.call(rt.m19.wasi_fd_prestat_get.unwrap());
    b.i32_const(0);
    b.i32_ne();
    b.br_if(1);

    // Only directory preopens (tag == 0)
    b.local_get(prestat);
    b.i32_load8_u(0, 0);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(prestat);
    b.i32_load(2, 4);
    b.local_set(dlen);
    b.local_get(dlen);
    b.i32_const(1);
    b.i32_add();
    b.call(rt.alloc);
    b.local_set(dbuf);

    b.local_get(fd);
    b.local_get(dbuf);
    b.local_get(dlen);
    b.call(rt.m19.wasi_fd_prestat_dir_name.unwrap());
    b.i32_eqz();
    b.if_(BlockType::Empty);
    // Strip trailing NUL bytes if any
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(dlen);
    b.i32_eqz();
    b.br_if(1);
    b.local_get(dbuf);
    b.local_get(dlen);
    b.i32_add();
    b.i32_const(1);
    b.i32_sub();
    b.i32_load8_u(0, 0);
    b.i32_const(0);
    b.i32_ne();
    b.br_if(1);
    b.local_get(dlen);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(dlen);
    b.br(0);
    b.end();
    b.end();

    // Strip trailing '/' while dlen > 1
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(dlen);
    b.i32_const(1);
    b.i32_le_s();
    b.br_if(1);
    b.local_get(dbuf);
    b.local_get(dlen);
    b.i32_add();
    b.i32_const(1);
    b.i32_sub();
    b.i32_load8_u(0, 0);
    b.i32_const(b'/' as i32);
    b.i32_ne();
    b.br_if(1);
    b.local_get(dlen);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(dlen);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(0);
    b.local_set(matched);

    // Case A: preopen is "." and requested path is relative (first byte != '/')
    b.local_get(dlen);
    b.i32_const(1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(dbuf);
    b.i32_load8_u(0, 0);
    b.i32_const(b'.' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.i32_load8_u(0, 0);
    b.i32_const(b'/' as i32);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(matched);
    b.local_get(0);
    b.local_set(rel_ptr);
    b.local_get(1);
    b.local_set(rel_len);
    // Strip leading "./"
    b.local_get(rel_len);
    b.i32_const(2);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(rel_ptr);
    b.i32_load8_u(0, 0);
    b.i32_const(b'.' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(rel_ptr);
    b.i32_load8_u(0, 1);
    b.i32_const(b'/' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(rel_ptr);
    b.i32_const(2);
    b.i32_add();
    b.local_set(rel_ptr);
    b.local_get(rel_len);
    b.i32_const(2);
    b.i32_sub();
    b.local_set(rel_len);
    b.end();
    b.end();
    b.end();
    b.end();
    b.end();

    // Case B: preopen is "/" and requested path starts with '/'
    b.local_get(matched);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(dbuf);
    b.i32_load8_u(0, 0);
    b.i32_const(b'/' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.i32_load8_u(0, 0);
    b.i32_const(b'/' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(matched);
    b.local_get(0);
    b.i32_const(1);
    b.i32_add();
    b.local_set(rel_ptr);
    b.local_get(1);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(rel_len);
    b.end();
    b.end();
    b.end();
    b.end();

    // Case C: path starts with `dbuf` followed by '/'
    b.local_get(matched);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.local_get(dlen);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.local_get(dlen);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_const(b'/' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(matched);
    b.i32_const(0);
    b.local_set(idx);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(idx);
    b.local_get(dlen);
    b.i32_ge_s();
    b.br_if(1);
    b.local_get(0);
    b.local_get(idx);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_get(dbuf);
    b.local_get(idx);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_set(matched);
    b.br(2);
    b.end();
    b.local_get(idx);
    b.i32_const(1);
    b.i32_add();
    b.local_set(idx);
    b.br(0);
    b.end();
    b.end();
    b.local_get(matched);
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.local_get(dlen);
    b.i32_add();
    b.i32_const(1);
    b.i32_add();
    b.local_set(rel_ptr);
    b.local_get(1);
    b.local_get(dlen);
    b.i32_sub();
    b.i32_const(1);
    b.i32_sub();
    b.local_set(rel_len);
    b.end();
    b.end();
    b.end();
    b.end();

    // If matched, strip any repeated leading '/' and call WASI `path_open`
    b.local_get(matched);
    b.if_(BlockType::Empty);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(rel_len);
    b.i32_const(0);
    b.i32_le_s();
    b.br_if(1);
    b.local_get(rel_ptr);
    b.i32_load8_u(0, 0);
    b.i32_const(b'/' as i32);
    b.i32_ne();
    b.br_if(1);
    b.local_get(rel_ptr);
    b.i32_const(1);
    b.i32_add();
    b.local_set(rel_ptr);
    b.local_get(rel_len);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(rel_len);
    b.br(0);
    b.end();
    b.end();

    b.local_get(rel_len);
    b.i32_const(0);
    b.i32_le_s();
    b.if_(BlockType::Empty);
    b.i32_const(-(AbiStatus::IoError as i32));
    b.return_();
    b.end();

    b.local_get(fd);
    b.i32_const(1); // LOOKUP_SYMLINK_FOLLOW
    b.local_get(rel_ptr);
    b.local_get(rel_len);
    b.local_get(2); // oflags, with the fdflags in the high half
    b.i32_const(0xFFFF);
    b.i32_and();
    b.local_get(3); // fs_rights_base
    b.local_get(3); // fs_rights_inheriting
    b.local_get(2);
    b.i32_const(16);
    b.i32_shr_u(); // fdflags
    b.local_get(out_fd);
    b.call(rt.m19.wasi_path_open.unwrap());
    b.local_set(oerr);

    b.local_get(oerr);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(out_fd);
    b.i32_load(2, 0);
    b.return_();
    b.end();

    // Map WASI errno -> -AbiStatus
    b.local_get(oerr);
    b.i32_const(44); // ENOENT
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(-(AbiStatus::NotFound as i32));
    b.return_();
    b.end();

    b.local_get(oerr);
    b.i32_const(2); // EACCES
    b.i32_eq();
    b.local_get(oerr);
    b.i32_const(63); // EPERM
    b.i32_eq();
    b.i32_or();
    b.local_get(oerr);
    b.i32_const(76); // ENOTCAPABLE
    b.i32_eq();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(-(AbiStatus::PermissionDenied as i32));
    b.return_();
    b.end();

    b.i32_const(-(AbiStatus::IoError as i32));
    b.return_();
    b.end(); // if matched
    b.end(); // if dir_name ok
    b.end(); // if tag == 0

    b.local_get(fd);
    b.i32_const(1);
    b.i32_add();
    b.local_set(fd);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(-(AbiStatus::PermissionDenied as i32));
    m.set_func_body(rt.m19.wasi_open_path.unwrap(), b);
}

fn build_fs_read_bytes(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: path (packed i64) -> Result<Bytes, Error> (i32)
    let mut b = FuncBody::new();
    let fd = 1 + b.add_local(ValType::I32);
    let vec = 1 + b.add_local(ValType::I32);
    let nread = 1 + b.add_local(ValType::I32);
    let cur_len = 1 + b.add_local(ValType::I32);
    let err = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.i32_const(0); // oflags = 0
    b.i64_const(2); // RIGHT_FD_READ
    b.call(rt.m19.wasi_open_path.unwrap());
    b.local_set(fd);

    b.local_get(fd);
    b.i32_const(0);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_get(fd);
    b.i32_sub();
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(1);
    b.i32_const(4096);
    b.call(rt.vec_new);
    b.local_set(vec);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(vec);
    b.i32_load(2, 4);
    b.local_set(cur_len);
    b.local_get(vec);
    b.local_get(cur_len);
    b.i32_const(1);
    b.i32_add();
    b.call(rt.vec_ensure_cap);

    // Directly to the free part of the buffer.
    b.i32_const(IO_IOVEC);
    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_get(cur_len);
    b.i32_add();
    b.i32_store(2, 0);
    b.i32_const(IO_IOVEC);
    b.local_get(vec);
    b.i32_load(2, 8);
    b.local_get(cur_len);
    b.i32_sub();
    b.i32_store(2, 4);

    b.local_get(fd);
    b.i32_const(IO_IOVEC);
    b.i32_const(1);
    b.i32_const(IO_NWRITTEN);
    b.call(rt.m19.wasi_fd_read.unwrap());
    b.local_set(err);

    b.local_get(err);
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.local_get(fd);
    b.call(rt.m19.wasi_fd_close.unwrap());
    b.drop_();
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(IO_NWRITTEN);
    b.i32_load(2, 0);
    b.local_tee(nread);
    b.i32_eqz();
    b.br_if(1);

    b.local_get(vec);
    b.local_get(cur_len);
    b.local_get(nread);
    b.i32_add();
    b.i32_store(2, 4);
    b.br(0);
    b.end();
    b.end();

    b.local_get(fd);
    b.call(rt.m19.wasi_fd_close.unwrap());
    b.drop_();

    b.local_get(vec);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.m19.fs_read_bytes.unwrap(), b);
}

fn build_fs_write_bytes(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=path (packed i64), 1=data slice (packed i64) -> Result<Unit, Error> (i32)
    let mut b = FuncBody::new();
    let fd = 2 + b.add_local(ValType::I32);
    let dptr = 2 + b.add_local(ValType::I32);
    let dlen = 2 + b.add_local(ValType::I32);
    let written = 2 + b.add_local(ValType::I32);
    let iov = 2 + b.add_local(ValType::I32);
    let nw_ptr = 2 + b.add_local(ValType::I32);
    let nw = 2 + b.add_local(ValType::I32);
    let err = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.i32_const(1 | 8); // OFLAGS_CREAT | OFLAGS_TRUNC
    b.i64_const(64); // RIGHT_FD_WRITE
    b.call(rt.m19.wasi_open_path.unwrap());
    b.local_set(fd);

    b.local_get(fd);
    b.i32_const(0);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_get(fd);
    b.i32_sub();
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(dptr);
    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(dlen);

    b.i32_const(16);
    b.call(rt.alloc);
    b.local_set(iov);
    b.local_get(iov);
    b.i32_const(8);
    b.i32_add();
    b.local_set(nw_ptr);
    b.i32_const(0);
    b.local_set(written);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(written);
    b.local_get(dlen);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(iov);
    b.local_get(dptr);
    b.local_get(written);
    b.i32_add();
    b.i32_store(2, 0);
    b.local_get(iov);
    b.local_get(dlen);
    b.local_get(written);
    b.i32_sub();
    b.i32_store(2, 4);

    b.local_get(fd);
    b.local_get(iov);
    b.i32_const(1);
    b.local_get(nw_ptr);
    b.call(rt.wasi_fd_write);
    b.local_set(err);

    b.local_get(err);
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.local_get(fd);
    b.call(rt.m19.wasi_fd_close.unwrap());
    b.drop_();
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(nw_ptr);
    b.i32_load(2, 0);
    b.local_set(nw);
    b.local_get(nw);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(fd);
    b.call(rt.m19.wasi_fd_close.unwrap());
    b.drop_();
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(written);
    b.local_get(nw);
    b.i32_add();
    b.local_set(written);
    b.br(0);
    b.end();
    b.end();

    b.local_get(fd);
    b.call(rt.m19.wasi_fd_close.unwrap());
    b.drop_();

    b.i64_const(0);
    b.call(rt.res_ok);
    m.set_func_body(rt.m19.fs_write_bytes.unwrap(), b);
}

fn build_fs_exists(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: path (packed i64) -> Result<Bool, Error> (i32)
    let mut b = FuncBody::new();
    let fd = 1 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.i32_const(0);
    b.i64_const(2); // RIGHT_FD_READ
    b.call(rt.m19.wasi_open_path.unwrap());
    b.local_set(fd);

    b.local_get(fd);
    b.i32_const(0);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(fd);
    b.call(rt.m19.wasi_fd_close.unwrap());
    b.drop_();
    b.i64_const(1);
    b.call(rt.res_ok);
    b.return_();
    b.end();

    b.local_get(fd);
    b.i32_const(-(AbiStatus::NotFound as i32));
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i64_const(0);
    b.call(rt.res_ok);
    b.return_();
    b.end();

    b.i32_const(0);
    b.local_get(fd);
    b.i32_sub();
    b.call(rt.res_err);
    m.set_func_body(rt.m19.fs_exists.unwrap(), b);
}

fn build_io_read_line_bytes(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // () -> Result<Bytes, Error> (i32) reading fd 0 (stdin) up to '\n' (stripping '\r\n')
    let mut b = FuncBody::new();
    let vec = b.add_local(ValType::I32);
    let scratch = b.add_local(ValType::I32); // [0..8]: iov, [8..12]: nread, [12]: byte
    let err = b.add_local(ValType::I32);
    let ch = b.add_local(ValType::I32);
    let cur_len = b.add_local(ValType::I32);

    b.i32_const(1);
    b.i32_const(64);
    b.call(rt.vec_new);
    b.local_set(vec);

    b.i32_const(16);
    b.call(rt.alloc);
    b.local_set(scratch);

    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(scratch);
    b.local_get(scratch);
    b.i32_const(12);
    b.i32_add();
    b.i32_store(2, 0);
    b.local_get(scratch);
    b.i32_const(1);
    b.i32_store(2, 4);

    b.i32_const(0); // stdin
    b.local_get(scratch);
    b.i32_const(1);
    b.local_get(scratch);
    b.i32_const(8);
    b.i32_add();
    b.call(rt.m19.wasi_fd_read.unwrap());
    b.local_set(err);

    b.local_get(err);
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(scratch);
    b.i32_load(2, 8);
    b.i32_eqz();
    b.br_if(1); // EOF

    b.local_get(scratch);
    b.i32_load8_u(0, 12);
    b.local_set(ch);
    b.local_get(ch);
    b.i32_const(b'\n' as i32);
    b.i32_eq();
    b.br_if(1);

    b.local_get(vec);
    b.i32_load(2, 4);
    b.local_set(cur_len);
    b.local_get(vec);
    b.local_get(cur_len);
    b.i32_const(1);
    b.i32_add();
    b.call(rt.vec_ensure_cap);

    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_get(cur_len);
    b.i32_add();
    b.local_get(ch);
    b.i32_store8(0, 0);

    b.local_get(vec);
    b.local_get(cur_len);
    b.i32_const(1);
    b.i32_add();
    b.i32_store(2, 4);
    b.br(0);
    b.end();
    b.end();

    // Strip trailing '\r' if present
    b.local_get(vec);
    b.i32_load(2, 4);
    b.local_set(cur_len);
    b.local_get(cur_len);
    b.i32_const(0);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_get(cur_len);
    b.i32_add();
    b.i32_const(1);
    b.i32_sub();
    b.i32_load8_u(0, 0);
    b.i32_const(b'\r' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(vec);
    b.local_get(cur_len);
    b.i32_const(1);
    b.i32_sub();
    b.i32_store(2, 4);
    b.end();
    b.end();

    b.local_get(vec);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.m19.io_read_line_bytes.unwrap(), b);
}

fn build_wasi_env_lookup(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=name_ptr(i32), 1=name_len(i32)
    // returns: packed i64 (ptr | (len << 32)) if found, or -1i64 if not found
    let mut b = FuncBody::new();
    let sizes = 2 + b.add_local(ValType::I32);
    let count = 2 + b.add_local(ValType::I32);
    let buf_sz = 2 + b.add_local(ValType::I32);
    let ptrs = 2 + b.add_local(ValType::I32);
    let buf = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);
    let entry = 2 + b.add_local(ValType::I32);
    let j = 2 + b.add_local(ValType::I32);
    let matched = 2 + b.add_local(ValType::I32);
    let ch = 2 + b.add_local(ValType::I32);
    let val_ptr = 2 + b.add_local(ValType::I32);
    let val_len = 2 + b.add_local(ValType::I32);

    b.i32_const(8);
    b.call(rt.alloc);
    b.local_set(sizes);

    b.local_get(sizes);
    b.local_get(sizes);
    b.i32_const(4);
    b.i32_add();
    b.call(rt.m19.wasi_environ_sizes_get.unwrap());
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i64_const(-1);
    b.return_();
    b.end();

    b.local_get(sizes);
    b.i32_load(2, 0);
    b.local_set(count);
    b.local_get(sizes);
    b.i32_load(2, 4);
    b.local_set(buf_sz);

    b.local_get(count);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i64_const(-1);
    b.return_();
    b.end();

    b.local_get(count);
    b.i32_const(4);
    b.i32_mul();
    b.call(rt.alloc);
    b.local_set(ptrs);
    b.local_get(buf_sz);
    b.i32_const(1);
    b.i32_add();
    b.call(rt.alloc);
    b.local_set(buf);

    b.local_get(ptrs);
    b.local_get(buf);
    b.call(rt.m19.wasi_environ_get.unwrap());
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i64_const(-1);
    b.return_();
    b.end();

    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(count);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(ptrs);
    b.local_get(i);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_load(2, 0);
    b.local_set(entry);

    b.i32_const(1);
    b.local_set(matched);
    b.i32_const(0);
    b.local_set(j);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(j);
    b.local_get(1);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(entry);
    b.local_get(j);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(ch);

    b.local_get(ch);
    b.i32_eqz();
    b.local_get(ch);
    b.local_get(0);
    b.local_get(j);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_ne();
    b.i32_or();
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
    b.local_get(entry);
    b.local_get(1);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_const(b'=' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(entry);
    b.local_get(1);
    b.i32_add();
    b.i32_const(1);
    b.i32_add();
    b.local_set(val_ptr);
    b.i32_const(0);
    b.local_set(val_len);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(val_ptr);
    b.local_get(val_len);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_eqz();
    b.br_if(1);
    b.local_get(val_len);
    b.i32_const(1);
    b.i32_add();
    b.local_set(val_len);
    b.br(0);
    b.end();
    b.end();
    // pack (val_ptr | (val_len << 32))
    b.local_get(val_ptr);
    b.i64_extend_i32_u();
    b.local_get(val_len);
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.i64_or();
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

    b.i64_const(-1);
    m.set_func_body(rt.m19.wasi_env_lookup.unwrap(), b);
}

fn build_wasi_sandbox_allows(m: &mut WasmModule, rt: &RuntimeFuncs, data: &StaticData) {
    // params: 0=allow_key_ptr(i32), 1=allow_key_len(i32) -> i32 (1=allowed, 0=denied)
    let mut b = FuncBody::new();
    let v = 2 + b.add_local(ValType::I64);
    let vp = 2 + b.add_local(ValType::I32);
    let vl = 2 + b.add_local(ValType::I32);

    b.i32_const(data.sandbox_key.0);
    b.i32_const(data.sandbox_key.1);
    b.call(rt.m19.wasi_env_lookup.unwrap());
    b.local_set(v);

    // If __VELO_SANDBOX is not set -> allowed
    b.local_get(v);
    b.i64_const(-1);
    b.i64_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();

    b.local_get(v);
    b.i32_wrap_i64();
    b.local_set(vp);
    b.local_get(v);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(vl);

    // If __VELO_SANDBOX != "1" -> allowed
    b.local_get(vl);
    b.i32_const(1);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();
    b.local_get(vp);
    b.i32_load8_u(0, 0);
    b.i32_const(b'1' as i32);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();

    // Sandboxed! Check allow_key == "1"
    b.local_get(0);
    b.local_get(1);
    b.call(rt.m19.wasi_env_lookup.unwrap());
    b.local_set(v);
    b.local_get(v);
    b.i64_const(-1);
    b.i64_eq();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(v);
    b.i32_wrap_i64();
    b.local_set(vp);
    b.local_get(v);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(vl);

    b.local_get(vl);
    b.i32_const(1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(vp);
    b.i32_load8_u(0, 0);
    b.i32_const(b'1' as i32);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();
    b.end();

    b.i32_const(0);
    m.set_func_body(rt.m19.wasi_sandbox_allows.unwrap(), b);
}

fn build_env_args(m: &mut WasmModule, rt: &RuntimeFuncs, data: &StaticData) {
    // () -> Result<Vec<String>, Error> (i32)
    let mut b = FuncBody::new();
    let sizes = b.add_local(ValType::I32);
    let argc = b.add_local(ValType::I32);
    let buf_sz = b.add_local(ValType::I32);
    let argv = b.add_local(ValType::I32);
    let buf = b.add_local(ValType::I32);
    let vec = b.add_local(ValType::I32);
    let i = b.add_local(ValType::I32);
    let sptr = b.add_local(ValType::I32);
    let slen = b.add_local(ValType::I32);
    let cur_len = b.add_local(ValType::I32);

    b.i32_const(data.allow_env_key.0);
    b.i32_const(data.allow_env_key.1);
    b.call(rt.m19.wasi_sandbox_allows.unwrap());
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::PermissionDenied as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(8);
    b.call(rt.alloc);
    b.local_set(sizes);

    b.local_get(sizes);
    b.local_get(sizes);
    b.i32_const(4);
    b.i32_add();
    b.call(rt.m19.wasi_args_sizes_get.unwrap());
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(sizes);
    b.i32_load(2, 0);
    b.local_set(argc);
    b.local_get(sizes);
    b.i32_load(2, 4);
    b.local_set(buf_sz);

    b.i32_const(8); // elem_size for packed String (i64)
    b.i32_const(4);
    b.call(rt.vec_new);
    b.local_set(vec);

    b.local_get(argc);
    b.i32_const(1);
    b.i32_le_s();
    b.if_(BlockType::Empty);
    b.local_get(vec);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    b.return_();
    b.end();

    b.local_get(argc);
    b.i32_const(4);
    b.i32_mul();
    b.call(rt.alloc);
    b.local_set(argv);
    b.local_get(buf_sz);
    b.i32_const(1);
    b.i32_add();
    b.call(rt.alloc);
    b.local_set(buf);

    b.local_get(argv);
    b.local_get(buf);
    b.call(rt.m19.wasi_args_get.unwrap());
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    // Skip argv[0] for WASM/Native parity: push argv[1..argc]
    b.i32_const(1);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(argc);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(argv);
    b.local_get(i);
    b.i32_const(4);
    b.i32_mul();
    b.i32_add();
    b.i32_load(2, 0);
    b.local_set(sptr);

    b.i32_const(0);
    b.local_set(slen);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(sptr);
    b.local_get(slen);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_eqz();
    b.br_if(1);
    b.local_get(slen);
    b.i32_const(1);
    b.i32_add();
    b.local_set(slen);
    b.br(0);
    b.end();
    b.end();

    b.local_get(vec);
    b.i32_load(2, 4);
    b.local_set(cur_len);
    b.local_get(vec);
    b.local_get(cur_len);
    b.i32_const(1);
    b.i32_add();
    b.call(rt.vec_ensure_cap);

    // store packed String at vec.data + cur_len * 8
    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_get(cur_len);
    b.i32_const(8);
    b.i32_mul();
    b.i32_add();
    b.local_get(sptr);
    b.i64_extend_i32_u();
    b.local_get(slen);
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.i64_or();
    b.i64_store(3, 0);

    b.local_get(vec);
    b.local_get(cur_len);
    b.i32_const(1);
    b.i32_add();
    b.i32_store(2, 4);

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.local_get(vec);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.m19.env_args.unwrap(), b);
}

fn build_env_var(m: &mut WasmModule, rt: &RuntimeFuncs, data: &StaticData) {
    // param 0: name (packed i64) -> Result<String, Error> (i32)
    let mut b = FuncBody::new();
    let nptr = 1 + b.add_local(ValType::I32);
    let nlen = 1 + b.add_local(ValType::I32);
    let idx = 1 + b.add_local(ValType::I32);
    let is_internal = 1 + b.add_local(ValType::I32);
    let found = 1 + b.add_local(ValType::I64);

    b.i32_const(data.allow_env_key.0);
    b.i32_const(data.allow_env_key.1);
    b.call(rt.m19.wasi_sandbox_allows.unwrap());
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::PermissionDenied as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(nptr);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(nlen);

    // Hide internal `__VELO_` sandbox variables -> NotFound (13)
    b.local_get(nlen);
    b.i32_const(data.velo_prefix.1);
    b.i32_ge_u();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(is_internal);
    b.i32_const(0);
    b.local_set(idx);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(idx);
    b.i32_const(data.velo_prefix.1);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(nptr);
    b.local_get(idx);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_const(data.velo_prefix.0);
    b.local_get(idx);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_set(is_internal);
    b.br(2);
    b.end();
    b.local_get(idx);
    b.i32_const(1);
    b.i32_add();
    b.local_set(idx);
    b.br(0);
    b.end();
    b.end();

    b.local_get(is_internal);
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::NotFound as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();
    b.end();

    b.local_get(nptr);
    b.local_get(nlen);
    b.call(rt.m19.wasi_env_lookup.unwrap());
    b.local_set(found);

    b.local_get(found);
    b.i64_const(-1);
    b.i64_eq();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::NotFound as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(found);
    b.call(rt.res_ok);
    m.set_func_body(rt.m19.env_var.unwrap(), b);
}

fn build_crypto_random_bytes(m: &mut WasmModule, rt: &RuntimeFuncs, data: &StaticData) {
    // param 0: len (i64) -> Result<Bytes, Error> (i32)
    let mut b = FuncBody::new();
    let n = 1 + b.add_local(ValType::I32);
    let vec = 1 + b.add_local(ValType::I32);
    let err = 1 + b.add_local(ValType::I32);
    let sbx = 1 + b.add_local(ValType::I64);
    let env_val = 1 + b.add_local(ValType::I64);
    let vp = 1 + b.add_local(ValType::I32);
    let vl = 1 + b.add_local(ValType::I32);
    let j = 1 + b.add_local(ValType::I32);
    let ch = 1 + b.add_local(ValType::I32);
    let seed = 1 + b.add_local(ValType::I64);
    let st = 1 + b.add_local(ValType::I64);
    let word = 1 + b.add_local(ValType::I64);
    let off = 1 + b.add_local(ValType::I32);
    let k = 1 + b.add_local(ValType::I32);
    let data_ptr = 1 + b.add_local(ValType::I32);

    // Reject len < 0 or len > 64 MiB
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

    // Enforce Default-Deny sandbox gate (`__VELO_ALLOW_RANDOM == "1"`)
    b.i32_const(data.allow_random_key.0);
    b.i32_const(data.allow_random_key.1);
    b.call(rt.m19.wasi_sandbox_allows.unwrap());
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::PermissionDenied as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(n);

    b.i32_const(1);
    b.local_get(n);
    b.i32_const(4);
    b.i32_gt_u();
    b.if_(BlockType::Val(ValType::I32));
    b.local_get(n);
    b.else_();
    b.i32_const(4);
    b.end();
    b.call(rt.vec_new);
    b.local_set(vec);

    b.local_get(n);
    b.i32_const(0);
    b.i32_gt_s();
    b.if_(BlockType::Empty);

    // Check deterministic test harness override (`__VELO_SANDBOX=1` + `__VELO_MOCK_RANDOM_SEED=<u64>`)
    b.i32_const(data.sandbox_key.0);
    b.i32_const(data.sandbox_key.1);
    b.call(rt.m19.wasi_env_lookup.unwrap());
    b.local_set(sbx);

    b.i32_const(data.mock_random_seed_key.0);
    b.i32_const(data.mock_random_seed_key.1);
    b.call(rt.m19.wasi_env_lookup.unwrap());
    b.local_set(env_val);

    b.local_get(sbx);
    b.i64_const(-1);
    b.i64_ne();
    b.local_get(env_val);
    b.i64_const(-1);
    b.i64_ne();
    b.i32_and();
    b.if_(BlockType::Empty);
    // Initialize SplitMix64 state once from decimal `__VELO_MOCK_RANDOM_SEED`
    b.i32_const(MOCK_RNG_INIT);
    b.i32_load(2, 0);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.local_get(env_val);
    b.i32_wrap_i64();
    b.local_set(vp);
    b.local_get(env_val);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(vl);
    b.i64_const(0);
    b.local_set(seed);
    b.i32_const(0);
    b.local_set(j);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(j);
    b.local_get(vl);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(vp);
    b.local_get(j);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_set(ch);
    b.local_get(ch);
    b.i32_const(b'0' as i32);
    b.i32_ge_u();
    b.local_get(ch);
    b.i32_const(b'9' as i32);
    b.i32_le_u();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(seed);
    b.i64_const(10);
    b.i64_mul();
    b.local_get(ch);
    b.i32_const(b'0' as i32);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.i64_add();
    b.local_set(seed);
    b.end();
    b.local_get(j);
    b.i32_const(1);
    b.i32_add();
    b.local_set(j);
    b.br(0);
    b.end();
    b.end();
    b.i32_const(MOCK_RNG_STATE);
    b.local_get(seed);
    b.i64_store(3, 0);
    b.i32_const(MOCK_RNG_INIT);
    b.i32_const(1);
    b.i32_store(2, 0);
    b.end();

    // Fill `vec.data[0..n]` using bit-exact SplitMix64 little-endian words
    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_set(data_ptr);
    b.i32_const(0);
    b.local_set(off);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(off);
    b.local_get(n);
    b.i32_ge_s();
    b.br_if(1);

    // st = MOCK_RNG_STATE + 0x9e3779b97f4a7c15
    b.i32_const(MOCK_RNG_STATE);
    b.i64_load(3, 0);
    b.i64_const(0x9e37_79b9_7f4a_7c15_u64 as i64);
    b.i64_add();
    b.local_set(st);
    b.i32_const(MOCK_RNG_STATE);
    b.local_get(st);
    b.i64_store(3, 0);

    // word = SplitMix64 finalize(st)
    b.local_get(st);
    b.local_get(st);
    b.i64_const(30);
    b.i64_shr_u();
    b.i64_xor();
    b.i64_const(0xbf58_476d_1ce4_e5b9_u64 as i64);
    b.i64_mul();
    b.local_set(word);

    b.local_get(word);
    b.local_get(word);
    b.i64_const(27);
    b.i64_shr_u();
    b.i64_xor();
    b.i64_const(0x94d0_49bb_1331_11eb_u64 as i64);
    b.i64_mul();
    b.local_set(word);

    b.local_get(word);
    b.local_get(word);
    b.i64_const(31);
    b.i64_shr_u();
    b.i64_xor();
    b.local_set(word);

    b.i32_const(0);
    b.local_set(k);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(k);
    b.i32_const(8);
    b.i32_ge_s();
    b.local_get(off);
    b.local_get(n);
    b.i32_ge_s();
    b.i32_or();
    b.br_if(1);

    b.local_get(data_ptr);
    b.local_get(off);
    b.i32_add();
    b.local_get(word);
    b.i64_store8(0, 0);

    b.local_get(word);
    b.i64_const(8);
    b.i64_shr_u();
    b.local_set(word);

    b.local_get(off);
    b.i32_const(1);
    b.i32_add();
    b.local_set(off);

    b.local_get(k);
    b.i32_const(1);
    b.i32_add();
    b.local_set(k);
    b.br(0);
    b.end();
    b.end();

    b.br(0);
    b.end();
    b.end();

    b.else_();
    // Standard OS/WASI CSPRNG path
    b.local_get(vec);
    b.i32_load(2, 0);
    b.local_get(n);
    b.call(rt.m19.wasi_random_get.unwrap());
    b.local_set(err);

    b.local_get(err);
    b.i32_const(0);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();
    b.end();

    b.local_get(vec);
    b.local_get(n);
    b.i32_store(2, 4);
    b.end();

    b.local_get(vec);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.m19.crypto_random_bytes.unwrap(), b);
}

fn build_clock_now_ms(m: &mut WasmModule, rt: &RuntimeFuncs, data: &StaticData) {
    // -> Result<Int64, Error> (i32)
    let mut b = FuncBody::new();
    let ptr = b.add_local(ValType::I32);
    b.i32_const(data.allow_clock_key.0);
    b.i32_const(data.allow_clock_key.1);
    b.call(rt.m19.wasi_sandbox_allows.unwrap());
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::PermissionDenied as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(8);
    b.call(rt.alloc);
    b.local_set(ptr);
    b.i32_const(0); // CLOCK_REALTIME
    b.i64_const(1_000_000); // 1 ms precision
    b.local_get(ptr);
    b.call(rt.m19.wasi_clock_time_get.unwrap());
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::IoError as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(ptr);
    b.i64_load(3, 0);
    b.i64_const(1_000_000);
    b.i64_div_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.m19.clock_now_ms.unwrap(), b);
}

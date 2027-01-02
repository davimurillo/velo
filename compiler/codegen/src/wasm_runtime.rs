//! Modular WebAssembly + WASI runtime primitives emitted into `.wasm` targets.
//!
//! All decimal arithmetic executes strictly in exact 512-bit / 128-bit base-10 integer
//! arithmetic inside WASM linear memory with zero `f32`/`f64` instructions.

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use velo_rt_abi::AbiStatus;
use velo_rt_decimal::MAX_MANTISSA_U128;

/// Scratch linear memory layout (strictly below static data at `0x0400`):
/// - `0x0000..0x000F`: WASI `iovec` (ptr: u32, len: u32) and `nwritten` (u32)
/// - `0x0010`: newline byte `b'\n'`
/// - `0x0020..0x00BF`: number/decimal ASCII formatting buffer (160 bytes)
/// - `0x0100..0x031F`: 8 × 64-byte `BigU512` scratch registers (`S0..S7`)
/// - `0x0320..0x03BF`: precomputed `POW10_U64` table (`10^0 ..= 10^18`, 19 × 8 bytes)
pub(crate) const IO_IOVEC: i32 = 0x0000;
pub(crate) const IO_NWRITTEN: i32 = 0x0008;
pub(crate) const IO_NL_BYTE: i32 = 0x0010;
pub(crate) const FMT_BUF: i32 = 0x0020;

pub(crate) const S0: i32 = 0x0100;
pub(crate) const S1: i32 = 0x0140;
const S2: i32 = 0x0180;
const S3: i32 = 0x01C0;
const S4: i32 = 0x0200;
const S5: i32 = 0x0240;
const S6: i32 = 0x0280;
const S7: i32 = 0x02C0;
const POW10_TABLE: i32 = 0x0320;
pub(crate) const MOCK_RNG_INIT: i32 = 0x03C0;
pub(crate) const MOCK_RNG_STATE: i32 = 0x03C8;

const FAST_LIM_ADD: i64 = 9_000_000_000;
const FAST_LIM_MUL: i64 = 3_000_000_000;
const FAST_LIM_HALF: i64 = 9_000_000_000_000_000_000;

const MAX_LO: i64 = MAX_MANTISSA_U128 as u64 as i64;
const MAX_HI: i64 = (MAX_MANTISSA_U128 >> 64) as u64 as i64;

/// Indices of runtime functions embedded in the WASM module.
#[derive(Debug, Clone, Copy)]
pub struct RuntimeFuncs {
    pub wasi_fd_write: u32,
    pub wasi_proc_exit: u32,
    pub heap_global: u32,

    pub alloc: u32,
    pub mem_copy: u32,
    pub mem_clone: u32,
    pub str_eq: u32,
    pub str_concat: u32,
    pub str_contains: u32,
    pub str_trim: u32,
    pub str_starts_with: u32,
    pub str_ends_with: u32,
    pub str_to_upper: u32,
    pub str_to_lower: u32,
    pub str_split: u32,
    pub str_as_bytes: u32,
    pub str_from_utf8: u32,
    pub str_byte_at: u32,
    pub dec_parse: u32,
    pub i64_parse: u32,
    pub map_hash_key: u32,
    pub map_eq_key: u32,
    pub map_new: u32,
    pub map_rehash: u32,
    pub map_find_entry: u32,
    pub map_insert_slot: u32,
    pub map_get_val_ptr: u32,
    pub map_remove_val_ptr: u32,
    pub map_keys: u32,
    pub map_values: u32,
    pub vec_new: u32,
    pub vec_ensure_cap: u32,
    pub vec_elem_ptr: u32,
    pub slice_check_bounds: u32,
    pub slice_elem_ptr: u32,
    pub write_fd: u32,
    pub trap: u32,
    pub print_str: u32,
    /// `fmt_*(v) -> ptr | len << 32`: text of `v` plus `\n`, in the shared `FMT_BUF`.
    pub fmt_i64: u32,
    pub fmt_u64: u32,
    pub fmt_dec: u32,
    /// Copies the text of `fmt_*` to the heap without its `\n`.
    pub fmt_to_str: u32,
    pub bool_to_str: u32,
    pub print_i64: u32,
    pub print_u64: u32,
    pub print_bool: u32,
    pub print_dec: u32,

    // Exact BigU512 scratch ops
    pub big_zero: u32,
    pub big_from_u128: u32,
    pub big_copy: u32,
    pub big_is_zero: u32,
    pub big_cmp: u32,
    pub big_add: u32,
    pub big_sub: u32,
    pub big_shl1: u32,
    pub big_mul_u64: u32,
    pub big_div_rem_u64: u32,
    pub big_fits_max_dec: u32,
    pub big_mul_u128: u32,
    pub big_div_rem: u32,

    // Exact Decimal128 runtime ops (24-byte struct: lo:i64, hi:i64, scale:i32, neg:i32)
    pub dec_new: u32,
    pub dec_from_i64: u32,
    pub dec_neg: u32,
    pub dec_add_sub: u32,
    pub dec_mul: u32,
    pub dec_cmp: u32,
    pub dec_div_exact: u32,
    pub dec_div_round: u32,
    pub dec_round: u32,
    pub dec_box: u32,
    pub dec_align: u32,
    pub region_reset: u32,

    // Result<T, E> helpers (16-byte struct: tag:i32, err:i32, payload:i64)
    pub res_ok: u32,
    pub res_err: u32,
    pub res_unwrap: u32,

    // Modular M19 WASI OS I/O & CSPRNG helpers
    pub m19: crate::wasm_m19_runtime::M19RuntimeFuncs,
    pub(crate) sys: crate::wasm_sys::SysFuncs,
    pub find_byte: u32,
    // M20 Systems Arena & Cryptographic Constant-Time / Zeroize helpers
    pub m20: crate::wasm_m20_runtime::M20RuntimeFuncs,
}

/// Static data pool starting at `0x0400`.
pub struct StaticData {
    pub next_offset: u32,
    pub true_lit: (i32, i32),
    pub false_lit: (i32, i32),
    pub trap_msg: (i32, i32),
    pub sandbox_key: (i32, i32),
    pub allow_env_key: (i32, i32),
    pub allow_random_key: (i32, i32),
    pub allow_clock_key: (i32, i32),
    pub mock_random_seed_key: (i32, i32),
    pub velo_prefix: (i32, i32),
}

impl StaticData {
    pub fn new(module: &mut WasmModule) -> Self {
        // Put '\n' at IO_NL_BYTE
        module.add_data(IO_NL_BYTE as u32, vec![b'\n']);
        // Precompute exact POW10_U64 table (10^0 ..= 10^18) at POW10_TABLE
        let mut pow10_bytes = Vec::with_capacity(19 * 8);
        let mut p: u64 = 1;
        for i in 0..19 {
            pow10_bytes.extend_from_slice(&p.to_le_bytes());
            if i < 18 {
                p *= 10;
            }
        }
        module.add_data(POW10_TABLE as u32, pow10_bytes);
        let mut s = Self {
            next_offset: 0x0400,
            true_lit: (0, 0),
            false_lit: (0, 0),
            trap_msg: (0, 0),
            sandbox_key: (0, 0),
            allow_env_key: (0, 0),
            allow_random_key: (0, 0),
            allow_clock_key: (0, 0),
            mock_random_seed_key: (0, 0),
            velo_prefix: (0, 0),
        };
        s.true_lit = s.intern(module, b"true");
        s.false_lit = s.intern(module, b"false");
        s.trap_msg = s.intern(module, b"VELO runtime error: status ");
        s.sandbox_key = s.intern(module, b"__VELO_SANDBOX");
        s.allow_env_key = s.intern(module, b"__VELO_ALLOW_ENV");
        s.allow_random_key = s.intern(module, b"__VELO_ALLOW_RANDOM");
        s.allow_clock_key = s.intern(module, b"__VELO_ALLOW_CLOCK");
        s.mock_random_seed_key = s.intern(module, b"__VELO_MOCK_RANDOM_SEED");
        s.velo_prefix = s.intern(module, b"__VELO_");
        s
    }

    pub fn intern(&mut self, module: &mut WasmModule, bytes: &[u8]) -> (i32, i32) {
        let ptr = self.next_offset;
        module.add_data(ptr, bytes.to_vec());
        self.next_offset = (ptr + bytes.len() as u32 + 7) & !7;
        (ptr as i32, bytes.len() as i32)
    }
}

/// Registers and emits all modular runtime functions into `module`.
pub fn emit_runtime(
    module: &mut WasmModule,
    data: &StaticData,
    heap_start: i32,
    wasi_needs: crate::wasm_m19_runtime::WasiImportNeeds,
) -> RuntimeFuncs {
    // 1. Minimal Default-Deny WASI imports: base fd_write & proc_exit + ONLY modularly needed M19 imports
    let wasi_fd_write = module.add_import_func(
        "wasi_snapshot_preview1",
        "fd_write",
        vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        vec![ValType::I32],
    );
    let wasi_proc_exit = module.add_import_func(
        "wasi_snapshot_preview1",
        "proc_exit",
        vec![ValType::I32],
        vec![],
    );
    let mut m19 = crate::wasm_m19_runtime::register_m19_wasi_imports(module, wasi_needs);

    let heap_global = module.add_global_i32(true, heap_start);

    let rt = RuntimeFuncs {
        wasi_fd_write,
        wasi_proc_exit,
        heap_global,
        alloc: module.reserve_func(vec![ValType::I32], vec![ValType::I32]),
        mem_copy: module.reserve_func(vec![ValType::I32, ValType::I32, ValType::I32], vec![]),
        mem_clone: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        str_eq: module.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]),
        str_concat: module.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I64]),
        str_contains: module.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]),
        str_trim: module.reserve_func(vec![ValType::I64], vec![ValType::I64]),
        str_starts_with: module.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]),
        str_ends_with: module.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]),
        str_to_upper: module.reserve_func(vec![ValType::I64], vec![ValType::I64]),
        str_to_lower: module.reserve_func(vec![ValType::I64], vec![ValType::I64]),
        str_split: module.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]),
        str_as_bytes: module.reserve_func(vec![ValType::I64], vec![ValType::I32]),
        str_from_utf8: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        find_byte: module
            .reserve_func(vec![ValType::I32, ValType::I32, ValType::I32], vec![ValType::I32]),
        sys: crate::wasm_sys::reserve(module, wasi_needs.sys),
        str_byte_at: module.reserve_func(vec![ValType::I64, ValType::I64], vec![ValType::I32]),
        dec_parse: module.reserve_func(vec![ValType::I64], vec![ValType::I32]),
        i64_parse: module.reserve_func(vec![ValType::I64], vec![ValType::I32]),
        map_hash_key: module.reserve_func(vec![ValType::I32, ValType::I64], vec![ValType::I64]),
        map_eq_key: module.reserve_func(
            vec![ValType::I32, ValType::I64, ValType::I64],
            vec![ValType::I32],
        ),
        map_new: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        map_rehash: module.reserve_func(vec![ValType::I32], vec![]),
        map_find_entry: module.reserve_func(vec![ValType::I32, ValType::I64], vec![ValType::I32]),
        map_insert_slot: module.reserve_func(vec![ValType::I32, ValType::I64], vec![ValType::I32]),
        map_get_val_ptr: module.reserve_func(vec![ValType::I32, ValType::I64], vec![ValType::I32]),
        map_remove_val_ptr: module.reserve_func(
            vec![ValType::I32, ValType::I64],
            vec![ValType::I32],
        ),
        map_keys: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        map_values: module.reserve_func(vec![ValType::I32], vec![ValType::I32]),
        vec_new: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        vec_ensure_cap: module.reserve_func(vec![ValType::I32, ValType::I32], vec![]),
        vec_elem_ptr: module.reserve_func(vec![ValType::I32, ValType::I64], vec![ValType::I32]),
        slice_check_bounds: module.reserve_func(
            vec![ValType::I64, ValType::I64, ValType::I64],
            vec![],
        ),
        slice_elem_ptr: module.reserve_func(
            vec![ValType::I32, ValType::I64, ValType::I32, ValType::I64],
            vec![ValType::I32],
        ),
        write_fd: module.reserve_func(vec![ValType::I32, ValType::I32, ValType::I32], vec![]),
        trap: module.reserve_func(vec![ValType::I32], vec![]),
        print_str: module.reserve_func(vec![ValType::I64], vec![]),
        fmt_i64: module.reserve_func(vec![ValType::I64], vec![ValType::I64]),
        fmt_u64: module.reserve_func(vec![ValType::I64], vec![ValType::I64]),
        fmt_dec: module.reserve_func(vec![ValType::I32], vec![ValType::I64]),
        fmt_to_str: module.reserve_func(vec![ValType::I64], vec![ValType::I64]),
        bool_to_str: module.reserve_func(vec![ValType::I32], vec![ValType::I64]),
        print_i64: module.reserve_func(vec![ValType::I64], vec![]),
        print_u64: module.reserve_func(vec![ValType::I64], vec![]),
        print_bool: module.reserve_func(vec![ValType::I32], vec![]),
        print_dec: module.reserve_func(vec![ValType::I32], vec![]),

        big_zero: module.reserve_func(vec![ValType::I32], vec![]),
        big_from_u128: module.reserve_func(vec![ValType::I32, ValType::I64, ValType::I64], vec![]),
        big_copy: module.reserve_func(vec![ValType::I32, ValType::I32], vec![]),
        big_is_zero: module.reserve_func(vec![ValType::I32], vec![ValType::I32]),
        big_cmp: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        big_add: module.reserve_func(vec![ValType::I32, ValType::I32, ValType::I32], vec![ValType::I32]),
        big_sub: module.reserve_func(vec![ValType::I32, ValType::I32, ValType::I32], vec![]),
        big_shl1: module.reserve_func(vec![ValType::I32], vec![]),
        big_mul_u64: module.reserve_func(vec![ValType::I32, ValType::I64], vec![ValType::I32]),
        big_div_rem_u64: module.reserve_func(vec![ValType::I32, ValType::I64], vec![ValType::I64]),
        big_fits_max_dec: module.reserve_func(vec![ValType::I32], vec![ValType::I32]),
        big_mul_u128: module.reserve_func(
            vec![ValType::I32, ValType::I64, ValType::I64, ValType::I64, ValType::I64],
            vec![],
        ),
        big_div_rem: module.reserve_func(
            vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            vec![],
        ),

        dec_new: module.reserve_func(
            vec![ValType::I64, ValType::I64, ValType::I32, ValType::I32],
            vec![ValType::I32],
        ),
        dec_from_i64: module.reserve_func(vec![ValType::I64], vec![ValType::I32]),
        dec_neg: module.reserve_func(vec![ValType::I32], vec![ValType::I32]),
        dec_add_sub: module.reserve_func(
            vec![ValType::I32, ValType::I32, ValType::I32],
            vec![ValType::I32],
        ),
        dec_mul: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        dec_cmp: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        dec_div_exact: module.reserve_func(vec![ValType::I32, ValType::I32], vec![ValType::I32]),
        dec_div_round: module.reserve_func(
            vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            vec![ValType::I32],
        ),
        dec_round: module.reserve_func(
            vec![ValType::I32, ValType::I32, ValType::I32],
            vec![ValType::I32],
        ),

        dec_box: module.reserve_func(vec![ValType::I64, ValType::I32], vec![ValType::I32]),
        dec_align: module.reserve_func(vec![ValType::I64, ValType::I32], vec![ValType::I64]),
        region_reset: module.reserve_func(vec![ValType::I32], vec![]),

        res_ok: module.reserve_func(vec![ValType::I64], vec![ValType::I32]),
        res_err: module.reserve_func(vec![ValType::I32], vec![ValType::I32]),
        res_unwrap: module.reserve_func(vec![ValType::I32], vec![ValType::I64]),
        m19: {
            crate::wasm_m19_runtime::reserve_m19_funcs(module, wasi_needs, &mut m19);
            m19
        },
        m20: crate::wasm_m20_runtime::reserve_m20_funcs(module),
    };

    build_alloc(module, &rt);
    build_mem_copy(module, &rt);
    build_mem_clone(module, &rt);
    build_str_eq(module, &rt);
    build_str_concat(module, &rt);
    build_str_contains(module, &rt);
    build_vec_helpers(module, &rt);
    build_write_fd(module, &rt);
    build_trap(module, &rt, data);
    build_print_str(module, &rt);
    build_fmt_i64(module, &rt);
    build_print_fmt(module, &rt, rt.print_i64, rt.fmt_i64);
    build_print_fmt(module, &rt, rt.print_u64, rt.fmt_u64);
    build_print_fmt(module, &rt, rt.print_dec, rt.fmt_dec);
    build_fmt_to_str(module, &rt);
    build_print_bool(module, &rt, data);
    build_fmt_dec(module, &rt);

    build_big_zero(module, &rt);
    build_big_from_u128(module, &rt);
    build_big_copy(module, &rt);
    build_big_is_zero(module, &rt);
    build_big_cmp(module, &rt);
    build_big_add(module, &rt);
    build_big_sub(module, &rt);
    build_big_shl1(module, &rt);
    build_big_mul_u64(module, &rt);
    build_big_div_rem_u64(module, &rt);
    build_big_fits_max_dec(module, &rt);
    build_big_mul_u128(module, &rt);
    build_big_div_rem(module, &rt);

    build_dec_new(module, &rt);
    build_dec_from_i64(module, &rt);
    build_dec_neg(module, &rt);
    build_dec_add_sub(module, &rt);
    build_dec_mul(module, &rt);
    build_dec_cmp(module, &rt);
    build_dec_div_exact(module, &rt);
    build_dec_div_round(module, &rt);
    build_dec_round(module, &rt);
    build_dec_unboxed_helpers(module, &rt);
    crate::wasm_region::build_region_reset(module, &rt);

    build_res_helpers(module, &rt);
    crate::wasm_m14_runtime::emit_m14_runtime(module, &rt);
    crate::wasm_m17_runtime::emit_m17_runtime(module, &rt);
    crate::wasm_m19_runtime::emit_m19_runtime(module, &rt, data, wasi_needs);
    crate::wasm_sys::emit(module, &rt, &rt.sys);
    module.set_func_body(rt.find_byte, crate::wasm_sys::find_byte());
    crate::wasm_m20_runtime::emit_m20_runtime(module, &rt);

    rt
}

// ============================================================================
// Core & I/O Runtime
// ============================================================================

fn build_alloc(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: size (i32) -> i32 (with geometric memory growth to avoid page-by-page churn)
    let mut b = FuncBody::new();
    let ptr = 1 + b.add_local(ValType::I32);
    let next = 1 + b.add_local(ValType::I32);
    let cur_pages = 1 + b.add_local(ValType::I32);
    let cap = 1 + b.add_local(ValType::I32);
    let needed = 1 + b.add_local(ValType::I32);

    b.global_get(rt.heap_global);
    b.local_set(ptr);

    // next = (ptr + size + 7) & !7
    b.local_get(ptr);
    b.local_get(0);
    b.i32_add();
    b.i32_const(7);
    b.i32_add();
    b.i32_const(-8);
    b.i32_and();
    b.local_set(next);

    // Geometric growth: grow by max(needed_pages, cur_pages)
    b.memory_size();
    b.local_tee(cur_pages);
    b.i32_const(16);
    b.i32_shl();
    b.local_set(cap);

    b.local_get(next);
    b.local_get(cap);
    b.i32_gt_u();
    b.if_(BlockType::Empty);
    b.local_get(next);
    b.local_get(cap);
    b.i32_sub();
    b.i32_const(65535);
    b.i32_add();
    b.i32_const(16);
    b.i32_shr_u();
    b.local_set(needed);

    // grow by max(needed, cur_pages)
    b.local_get(needed);
    b.local_get(cur_pages);
    b.local_get(needed);
    b.local_get(cur_pages);
    b.i32_gt_u();
    b.select();
    b.memory_grow();
    b.i32_const(-1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    // A small device may not have twice the memory, but still have what is needed.
    b.local_get(needed);
    b.memory_grow();
    b.i32_const(-1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.unreachable();
    b.end();
    b.end();
    b.end();

    b.local_get(next);
    b.global_set(rt.heap_global);
    b.local_get(ptr);
    m.set_func_body(rt.alloc, b);
}

fn build_mem_copy(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=dst, 1=src, 2=len (all aggregate sizes are multiples of 4, byte tail for safety)
    let mut b = FuncBody::new();
    let i = 3 + b.add_local(ValType::I32);
    b.i32_const(0);
    b.local_set(i);

    // 4-byte word copy loop: while (i + 4) <= len
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.i32_const(4);
    b.i32_add();
    b.local_get(2);
    b.i32_gt_u();
    b.br_if(1);

    b.local_get(0);
    b.local_get(i);
    b.i32_add();
    b.local_get(1);
    b.local_get(i);
    b.i32_add();
    b.i32_load(2, 0);
    b.i32_store(2, 0);

    b.local_get(i);
    b.i32_const(4);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    // Byte tail loop: while i < len
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(2);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(0);
    b.local_get(i);
    b.i32_add();
    b.local_get(1);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_store8(0, 0);

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    m.set_func_body(rt.mem_copy, b);
}

fn build_mem_clone(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=src, 1=len -> i32 dst
    let mut b = FuncBody::new();
    let dst = 2 + b.add_local(ValType::I32);
    b.local_get(1);
    b.call(rt.alloc);
    b.local_tee(dst);
    b.local_get(0);
    b.local_get(1);
    b.call(rt.mem_copy);
    b.local_get(dst);
    m.set_func_body(rt.mem_clone, b);
}

fn build_str_eq(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a (packed ptr|len<<32), 1=b (packed ptr|len<<32) -> i32 (1 if equal, 0 otherwise)
    let mut b = FuncBody::new();
    let len_a = 2 + b.add_local(ValType::I32);
    let len_b = 2 + b.add_local(ValType::I32);
    let ptr_a = 2 + b.add_local(ValType::I32);
    let ptr_b = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(len_a);

    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(len_b);

    b.local_get(len_a);
    b.local_get(len_b);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_wrap_i64();
    b.local_set(ptr_a);
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_set(ptr_b);

    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(len_a);
    b.i32_ge_u();
    b.br_if(1);

    b.local_get(ptr_a);
    b.local_get(i);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_get(ptr_b);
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
    m.set_func_body(rt.str_eq, b);
}

fn build_str_concat(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a, 1=b (packed ptr|len<<32) -> packed concatenated string
    let mut b = FuncBody::new();
    let la = 2 + b.add_local(ValType::I32);
    let lb = 2 + b.add_local(ValType::I32);
    let total = 2 + b.add_local(ValType::I32);
    let out = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(la);

    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(lb);

    b.local_get(la);
    b.local_get(lb);
    b.i32_add();
    b.local_tee(total);
    b.call(rt.alloc);
    b.local_set(out);

    b.local_get(out);
    b.local_get(0);
    b.i32_wrap_i64();
    b.local_get(la);
    b.call(rt.mem_copy);

    b.local_get(out);
    b.local_get(la);
    b.i32_add();
    b.local_get(1);
    b.i32_wrap_i64();
    b.local_get(lb);
    b.call(rt.mem_copy);

    // pack ((total as u64) << 32) | (out as u32 as u64)
    b.local_get(total);
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.local_get(out);
    b.i64_extend_i32_u();
    b.i64_or();
    m.set_func_body(rt.str_concat, b);
}

fn build_str_contains(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=hay, 1=needle -> i32 (1 if found, 0 otherwise)
    let mut b = FuncBody::new();
    let hl = 2 + b.add_local(ValType::I32);
    let nl = 2 + b.add_local(ValType::I32);
    let hp = 2 + b.add_local(ValType::I32);
    let np = 2 + b.add_local(ValType::I32);
    let i = 2 + b.add_local(ValType::I32);
    let j = 2 + b.add_local(ValType::I32);
    let limit = 2 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_set(hl);

    b.local_get(1);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.local_tee(nl);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();

    b.local_get(nl);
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
    b.local_set(np);

    b.local_get(hl);
    b.local_get(nl);
    b.i32_sub();
    b.local_set(limit);

    b.i32_const(0);
    b.local_set(i);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(i);
    b.local_get(limit);
    b.i32_gt_u();
    b.br_if(1);

    b.i32_const(0);
    b.local_set(j);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(j);
    b.local_get(nl);
    b.i32_ge_u();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();

    b.local_get(hp);
    b.local_get(i);
    b.i32_add();
    b.local_get(j);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.local_get(np);
    b.local_get(j);
    b.i32_add();
    b.i32_load8_u(0, 0);
    b.i32_ne();
    b.br_if(1);

    b.local_get(j);
    b.i32_const(1);
    b.i32_add();
    b.local_set(j);
    b.br(0);
    b.end();
    b.end();

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_set(i);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(0);
    m.set_func_body(rt.str_contains, b);
}

fn build_vec_helpers(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // 1. vec_new(elem_size: i32, init_cap: i32) -> i32 hdr { data@0, len@4, cap@8, elem_size@12 }
    {
        let mut b = FuncBody::new();
        let cap = 2 + b.add_local(ValType::I32);
        let hdr = 2 + b.add_local(ValType::I32);
        let data = 2 + b.add_local(ValType::I32);

        // cap = max(4, init_cap)
        b.local_get(1);
        b.i32_const(4);
        b.local_get(1);
        b.i32_const(4);
        b.i32_gt_s();
        b.select();
        b.local_set(cap);

        b.i32_const(16);
        b.call(rt.alloc);
        b.local_set(hdr);

        b.local_get(cap);
        b.local_get(0);
        b.i32_mul();
        b.call(rt.alloc);
        b.local_set(data);

        b.local_get(hdr);
        b.local_get(data);
        b.i32_store(2, 0);
        b.local_get(hdr);
        b.i32_const(0);
        b.i32_store(2, 4);
        b.local_get(hdr);
        b.local_get(cap);
        b.i32_store(2, 8);
        b.local_get(hdr);
        b.local_get(0);
        b.i32_store(2, 12);
        b.local_get(hdr);
        m.set_func_body(rt.vec_new, b);
    }

    // 2. vec_ensure_cap(hdr: i32, min_cap: i32)
    {
        let mut b = FuncBody::new();
        let cap = 2 + b.add_local(ValType::I32);
        let esz = 2 + b.add_local(ValType::I32);
        let new_data = 2 + b.add_local(ValType::I32);

        b.local_get(0);
        b.i32_load(2, 8);
        b.local_tee(cap);
        b.local_get(1);
        b.i32_ge_s();
        b.if_(BlockType::Empty);
        b.return_();
        b.end();

        // Geometric doubling until cap >= min_cap
        b.block(BlockType::Empty);
        b.loop_(BlockType::Empty);
        b.local_get(cap);
        b.local_get(1);
        b.i32_ge_s();
        b.br_if(1);
        b.local_get(cap);
        b.i32_const(2);
        b.i32_mul();
        b.local_set(cap);
        b.br(0);
        b.end();
        b.end();

        b.local_get(0);
        b.i32_load(2, 12);
        b.local_set(esz);

        // Nothing was allocated after the buffer: it only has to get longer.
        b.local_get(0);
        b.i32_load(2, 0);
        b.local_get(0);
        b.i32_load(2, 8);
        b.local_get(esz);
        b.i32_mul();
        b.local_tee(new_data);
        b.i32_add();
        b.i32_const(7);
        b.i32_add();
        b.i32_const(-8);
        b.i32_and();
        b.global_get(rt.heap_global);
        b.i32_eq();
        b.if_(BlockType::Empty);
        b.local_get(cap);
        b.local_get(esz);
        b.i32_mul();
        b.local_get(new_data);
        b.i32_const(7);
        b.i32_add();
        b.i32_const(-8);
        b.i32_and();
        b.i32_sub();
        b.call(rt.alloc);
        b.drop_();
        b.local_get(0);
        b.local_get(cap);
        b.i32_store(2, 8);
        b.return_();
        b.end();

        b.local_get(cap);
        b.local_get(esz);
        b.i32_mul();
        b.call(rt.alloc);
        b.local_set(new_data);

        b.local_get(new_data);
        b.local_get(0);
        b.i32_load(2, 0);
        b.local_get(0);
        b.i32_load(2, 4);
        b.local_get(esz);
        b.i32_mul();
        b.call(rt.mem_copy);

        b.local_get(0);
        b.local_get(new_data);
        b.i32_store(2, 0);
        b.local_get(0);
        b.local_get(cap);
        b.i32_store(2, 8);
        m.set_func_body(rt.vec_ensure_cap, b);
    }

    // 3. vec_elem_ptr(hdr: i32, idx: i64) -> i32 (traps AbiStatus::IndexOutOfBounds = 9 on OOB!)
    {
        let mut b = FuncBody::new();
        b.local_get(1);
        b.i64_const(0);
        b.i64_lt_s();
        b.local_get(1);
        b.local_get(0);
        b.i32_load(2, 4);
        b.i64_extend_i32_s();
        b.i64_ge_s();
        b.i32_or();
        b.if_(BlockType::Empty);
        b.i32_const(AbiStatus::IndexOutOfBounds as i32);
        b.call(rt.trap);
        b.end();

        b.local_get(0);
        b.i32_load(2, 0);
        b.local_get(1);
        b.i32_wrap_i64();
        b.local_get(0);
        b.i32_load(2, 12);
        b.i32_mul();
        b.i32_add();
        m.set_func_body(rt.vec_elem_ptr, b);
    }

    // 4. slice_check_bounds(len: i64, start: i64, end: i64) -> traps IndexOutOfBounds (9)
    {
        let mut b = FuncBody::new();
        b.local_get(1);
        b.i64_const(0);
        b.i64_lt_s();
        b.local_get(2);
        b.local_get(1);
        b.i64_lt_s();
        b.i32_or();
        b.local_get(2);
        b.local_get(0);
        b.i64_gt_s();
        b.i32_or();
        b.if_(BlockType::Empty);
        b.i32_const(AbiStatus::IndexOutOfBounds as i32);
        b.call(rt.trap);
        b.end();
        m.set_func_body(rt.slice_check_bounds, b);
    }

    // 5. slice_elem_ptr(data_ptr: i32, len: i64, elem_size: i32, idx: i64) -> i32
    {
        let mut b = FuncBody::new();
        b.local_get(3);
        b.i64_const(0);
        b.i64_lt_s();
        b.local_get(3);
        b.local_get(1);
        b.i64_ge_s();
        b.i32_or();
        b.if_(BlockType::Empty);
        b.i32_const(AbiStatus::IndexOutOfBounds as i32);
        b.call(rt.trap);
        b.end();

        b.local_get(0);
        b.local_get(3);
        b.i32_wrap_i64();
        b.local_get(2);
        b.i32_mul();
        b.i32_add();
        m.set_func_body(rt.slice_elem_ptr, b);
    }
}

fn build_write_fd(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=fd, 1=ptr, 2=len
    let mut b = FuncBody::new();
    b.i32_const(IO_IOVEC);
    b.local_get(1);
    b.i32_store(2, 0);
    b.i32_const(IO_IOVEC);
    b.local_get(2);
    b.i32_store(2, 4);
    b.local_get(0);
    b.i32_const(IO_IOVEC);
    b.i32_const(1);
    b.i32_const(IO_NWRITTEN);
    b.call(rt.wasi_fd_write);
    b.drop_();
    m.set_func_body(rt.write_fd, b);
}

fn build_trap(m: &mut WasmModule, rt: &RuntimeFuncs, data: &StaticData) {
    // param 0: status (i32)
    let mut b = FuncBody::new();
    let v = 1 + b.add_local(ValType::I32);
    let pos = 1 + b.add_local(ValType::I32);
    let end_pos = FMT_BUF + 16;

    b.i32_const(2); // stderr
    b.i32_const(data.trap_msg.0);
    b.i32_const(data.trap_msg.1);
    b.call(rt.write_fd);

    // Format arbitrary multi-digit unsigned status + '\n' into FMT_BUF..FMT_BUF+16
    b.local_get(0);
    b.local_set(v);
    b.i32_const(end_pos - 1);
    b.local_tee(pos);
    b.i32_const(b'\n' as i32);
    b.i32_store8(0, 0);

    b.local_get(v);
    b.i32_eqz();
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
    b.i32_eqz();
    b.br_if(1);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.local_get(v);
    b.i32_const(10);
    b.i32_rem_u();
    b.i32_const(b'0' as i32);
    b.i32_add();
    b.i32_store8(0, 0);
    b.local_get(v);
    b.i32_const(10);
    b.i32_div_u();
    b.local_set(v);
    b.br(0);
    b.end();
    b.end();
    b.end();

    b.i32_const(2);
    b.local_get(pos);
    b.i32_const(end_pos);
    b.local_get(pos);
    b.i32_sub();
    b.call(rt.write_fd);

    b.local_get(0);
    b.call(rt.wasi_proc_exit);
    b.unreachable();
    m.set_func_body(rt.trap, b);
}

fn build_print_str(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: packed i64 (lo32 = ptr, hi32 = len)
    let mut b = FuncBody::new();
    b.i32_const(1); // stdout
    b.local_get(0);
    b.i32_wrap_i64();
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.call(rt.write_fd);

    b.i32_const(1);
    b.i32_const(IO_NL_BYTE);
    b.i32_const(1);
    b.call(rt.write_fd);
    m.set_func_body(rt.print_str, b);
}

fn build_print_bool(m: &mut WasmModule, rt: &RuntimeFuncs, data: &StaticData) {
    let mut b = FuncBody::new();
    let out = 1 + b.add_local(ValType::I64);
    b.i64_const(packed_lit(data.false_lit));
    b.local_set(out);
    b.local_get(0);
    b.if_(BlockType::Empty);
    b.i64_const(packed_lit(data.true_lit));
    b.local_set(out);
    b.end();
    b.local_get(out);
    m.set_func_body(rt.bool_to_str, b);

    let mut b = FuncBody::new();
    b.local_get(0);
    b.call(rt.bool_to_str);
    b.call(rt.print_str);
    m.set_func_body(rt.print_bool, b);
}

fn packed_lit((ptr, len): (i32, i32)) -> i64 {
    ptr as i64 | (len as i64) << 32
}

/// Pushes the text at `pos..end` as `ptr | len << 32`.
pub(crate) fn pack_text(b: &mut FuncBody, pos: u32, end: i32) {
    b.local_get(pos);
    b.i64_extend_i32_u();
    b.i32_const(end);
    b.local_get(pos);
    b.i32_sub();
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.i64_or();
}

fn build_print_fmt(m: &mut WasmModule, rt: &RuntimeFuncs, print: u32, fmt: u32) {
    let mut b = FuncBody::new();
    let text = 1 + b.add_local(ValType::I64);
    b.local_get(0);
    b.call(fmt);
    b.local_set(text);
    b.i32_const(1); // stdout
    b.local_get(text);
    b.i32_wrap_i64();
    b.local_get(text);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.call(rt.write_fd);
    m.set_func_body(print, b);
}

fn build_fmt_to_str(m: &mut WasmModule, rt: &RuntimeFuncs) {
    let mut b = FuncBody::new();
    let len = 1 + b.add_local(ValType::I32);
    b.local_get(0);
    b.i64_const(32);
    b.i64_shr_u();
    b.i32_wrap_i64();
    b.i32_const(1);
    b.i32_sub();
    b.local_set(len);
    b.local_get(0);
    b.i32_wrap_i64();
    b.local_get(len);
    b.call(rt.mem_clone);
    b.i64_extend_i32_u();
    b.local_get(len);
    b.i64_extend_i32_u();
    b.i64_const(32);
    b.i64_shl();
    b.i64_or();
    m.set_func_body(rt.fmt_to_str, b);
}

fn build_fmt_i64(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: val (i64)
    let mut b = FuncBody::new();
    let pos = 1 + b.add_local(ValType::I32);
    let neg = 1 + b.add_local(ValType::I32);
    let mag = 1 + b.add_local(ValType::I64);

    b.i32_const(FMT_BUF + 64);
    b.local_set(pos);

    // trailing '\n'
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.i32_const(b'\n' as i32);
    b.i32_store8(0, 0);

    b.local_get(0);
    b.i64_const(0);
    b.i64_lt_s();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(neg);
    b.i64_const(0);
    b.local_get(0);
    b.i64_sub();
    b.local_set(mag);
    b.else_();
    b.i32_const(0);
    b.local_set(neg);
    b.local_get(0);
    b.local_set(mag);
    b.end();

    b.local_get(mag);
    b.i64_eqz();
    b.if_(BlockType::Empty);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.i32_const(b'0' as i32);
    b.i32_store8(0, 0);
    b.else_();
    b.loop_(BlockType::Empty);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.local_get(mag);
    b.i64_const(10);
    b.i64_rem_u();
    b.i32_wrap_i64();
    b.i32_const(b'0' as i32);
    b.i32_add();
    b.i32_store8(0, 0);

    b.local_get(mag);
    b.i64_const(10);
    b.i64_div_u();
    b.local_tee(mag);
    b.i64_const(0);
    b.i64_ne();
    b.br_if(0);
    b.end();
    b.end();

    b.local_get(neg);
    b.if_(BlockType::Empty);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.i32_const(b'-' as i32);
    b.i32_store8(0, 0);
    b.end();

    pack_text(&mut b, pos, FMT_BUF + 64);
    m.set_func_body(rt.fmt_i64, b);
}

fn build_fmt_dec(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: dec_ptr (i32)
    let mut b = FuncBody::new();
    let pos = 1 + b.add_local(ValType::I32);
    let scale = 1 + b.add_local(ValType::I32);
    let neg = 1 + b.add_local(ValType::I32);
    let digits = 1 + b.add_local(ValType::I32);
    let rem = 1 + b.add_local(ValType::I32);

    // Load dec into S7
    b.i32_const(S7);
    b.local_get(0);
    b.i64_load(3, 0);
    b.local_get(0);
    b.i64_load(3, 8);
    b.call(rt.big_from_u128);

    b.local_get(0);
    b.i32_load(2, 16);
    b.local_set(scale);
    b.local_get(0);
    b.i32_load(2, 20);
    b.local_set(neg);

    b.i32_const(FMT_BUF + 96);
    b.local_set(pos);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.i32_const(b'\n' as i32);
    b.i32_store8(0, 0);

    b.i32_const(0);
    b.local_set(digits);

    // Emit digits from right to left, inserting '.' when digits == scale (and scale > 0)
    b.loop_(BlockType::Empty);
    b.i32_const(S7);
    b.i64_const(10);
    b.call(rt.big_div_rem_u64);
    b.i32_wrap_i64();
    b.local_set(rem);

    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.local_get(rem);
    b.i32_const(b'0' as i32);
    b.i32_add();
    b.i32_store8(0, 0);

    b.local_get(digits);
    b.i32_const(1);
    b.i32_add();
    b.local_set(digits);

    b.local_get(scale);
    b.i32_const(0);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.local_get(digits);
    b.local_get(scale);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.i32_const(b'.' as i32);
    b.i32_store8(0, 0);
    b.end();
    b.end();

    // Continue while !big_is_zero(S7) || digits <= scale
    b.i32_const(S7);
    b.call(rt.big_is_zero);
    b.i32_eqz();
    b.local_get(scale);
    b.i32_const(0);
    b.i32_gt_s();
    b.local_get(digits);
    b.local_get(scale);
    b.i32_le_s();
    b.i32_and();
    b.i32_or();
    b.br_if(0);
    b.end();

    b.local_get(neg);
    b.if_(BlockType::Empty);
    b.local_get(pos);
    b.i32_const(1);
    b.i32_sub();
    b.local_tee(pos);
    b.i32_const(b'-' as i32);
    b.i32_store8(0, 0);
    b.end();

    pack_text(&mut b, pos, FMT_BUF + 96);
    m.set_func_body(rt.fmt_dec, b);
}

// ============================================================================
// Exact 512-bit Unsigned Integer Primitives (16 x u32 little-endian limbs = 64B)
// ============================================================================

fn build_big_zero(m: &mut WasmModule, rt: &RuntimeFuncs) {
    let mut b = FuncBody::new();
    for i in 0..8 {
        b.local_get(0);
        b.i64_const(0);
        b.i64_store(3, i * 8);
    }
    m.set_func_body(rt.big_zero, b);
}

fn build_big_from_u128(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=dst, 1=lo, 2=hi
    let mut b = FuncBody::new();
    b.local_get(0);
    b.local_get(1);
    b.i64_store(3, 0);
    b.local_get(0);
    b.local_get(2);
    b.i64_store(3, 8);
    for i in 2..8 {
        b.local_get(0);
        b.i64_const(0);
        b.i64_store(3, i * 8);
    }
    m.set_func_body(rt.big_from_u128, b);
}

fn build_big_copy(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=dst, 1=src
    let mut b = FuncBody::new();
    for i in 0..8 {
        b.local_get(0);
        b.local_get(1);
        b.i64_load(3, i * 8);
        b.i64_store(3, i * 8);
    }
    m.set_func_body(rt.big_copy, b);
}

fn build_big_is_zero(m: &mut WasmModule, rt: &RuntimeFuncs) {
    let mut b = FuncBody::new();
    b.local_get(0);
    b.i64_load(3, 0);
    for i in 1..8 {
        b.local_get(0);
        b.i64_load(3, i * 8);
        b.i64_or();
    }
    b.i64_eqz();
    m.set_func_body(rt.big_is_zero, b);
}

fn build_big_cmp(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a, 1=b -> -1, 0, 1
    let mut b = FuncBody::new();
    let i = 2 + b.add_local(ValType::I32);
    let av = 2 + b.add_local(ValType::I64);
    let bv = 2 + b.add_local(ValType::I64);

    b.i32_const(56);
    b.local_set(i);
    b.loop_(BlockType::Empty);
    b.local_get(0);
    b.local_get(i);
    b.i32_add();
    b.i64_load(3, 0);
    b.local_set(av);

    b.local_get(1);
    b.local_get(i);
    b.i32_add();
    b.i64_load(3, 0);
    b.local_set(bv);

    b.local_get(av);
    b.local_get(bv);
    b.i64_lt_u();
    b.if_(BlockType::Empty);
    b.i32_const(-1);
    b.return_();
    b.end();

    b.local_get(av);
    b.local_get(bv);
    b.i64_gt_u();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();

    b.local_get(i);
    b.i32_const(0);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.local_get(i);
    b.i32_const(8);
    b.i32_sub();
    b.local_set(i);
    b.br(1);
    b.end();
    b.end();

    b.i32_const(0);
    m.set_func_body(rt.big_cmp, b);
}

fn build_big_add(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=dst, 1=a, 2=b -> carry (i32) using 16 x u32 limbs (zero overflow!)
    let mut b = FuncBody::new();
    let off = 3 + b.add_local(ValType::I32);
    let carry = 3 + b.add_local(ValType::I64);
    let sum = 3 + b.add_local(ValType::I64);

    b.i32_const(0);
    b.local_set(off);
    b.i64_const(0);
    b.local_set(carry);

    b.loop_(BlockType::Empty);
    b.local_get(1);
    b.local_get(off);
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.local_get(2);
    b.local_get(off);
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.i64_add();
    b.local_get(carry);
    b.i64_add();
    b.local_set(sum);

    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.local_get(sum);
    b.i32_wrap_i64();
    b.i32_store(2, 0);

    b.local_get(sum);
    b.i64_const(32);
    b.i64_shr_u();
    b.local_set(carry);

    b.local_get(off);
    b.i32_const(4);
    b.i32_add();
    b.local_tee(off);
    b.i32_const(64);
    b.i32_lt_u();
    b.br_if(0);
    b.end();

    b.local_get(carry);
    b.i32_wrap_i64();
    m.set_func_body(rt.big_add, b);
}

fn build_big_sub(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=dst, 1=a, 2=b (assumes a >= b) using 16 x u32 limbs
    let mut b = FuncBody::new();
    let off = 3 + b.add_local(ValType::I32);
    let borrow = 3 + b.add_local(ValType::I64);
    let av = 3 + b.add_local(ValType::I64);
    let bv = 3 + b.add_local(ValType::I64);

    b.i32_const(0);
    b.local_set(off);
    b.i64_const(0);
    b.local_set(borrow);

    b.loop_(BlockType::Empty);
    b.local_get(1);
    b.local_get(off);
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.local_set(av);

    b.local_get(2);
    b.local_get(off);
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.local_get(borrow);
    b.i64_add();
    b.local_set(bv);

    b.local_get(av);
    b.local_get(bv);
    b.i64_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.local_get(av);
    b.local_get(bv);
    b.i64_sub();
    b.i32_wrap_i64();
    b.i32_store(2, 0);
    b.i64_const(0);
    b.local_set(borrow);
    b.else_();
    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.i64_const(1i64 << 32);
    b.local_get(av);
    b.i64_add();
    b.local_get(bv);
    b.i64_sub();
    b.i32_wrap_i64();
    b.i32_store(2, 0);
    b.i64_const(1);
    b.local_set(borrow);
    b.end();

    b.local_get(off);
    b.i32_const(4);
    b.i32_add();
    b.local_tee(off);
    b.i32_const(64);
    b.i32_lt_u();
    b.br_if(0);
    b.end();
    m.set_func_body(rt.big_sub, b);
}

fn build_big_shl1(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: ptr (shifts 512-bit integer left by 1 bit in place)
    let mut b = FuncBody::new();
    let off = 1 + b.add_local(ValType::I32);
    let carry = 1 + b.add_local(ValType::I64);
    let v = 1 + b.add_local(ValType::I64);

    b.i32_const(0);
    b.local_set(off);
    b.i64_const(0);
    b.local_set(carry);

    b.loop_(BlockType::Empty);
    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.i64_load(3, 0);
    b.local_set(v);

    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.local_get(v);
    b.i64_const(1);
    b.i64_shl();
    b.local_get(carry);
    b.i64_or();
    b.i64_store(3, 0);

    b.local_get(v);
    b.i64_const(63);
    b.i64_shr_u();
    b.local_set(carry);

    b.local_get(off);
    b.i32_const(8);
    b.i32_add();
    b.local_tee(off);
    b.i32_const(64);
    b.i32_lt_u();
    b.br_if(0);
    b.end();
    m.set_func_body(rt.big_shl1, b);
}

fn build_big_mul_u64(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=ptr, 1=factor (<= 2^31) -> overflow (0 or 1)
    let mut b = FuncBody::new();
    let off = 2 + b.add_local(ValType::I32);
    let carry = 2 + b.add_local(ValType::I64);
    let prod = 2 + b.add_local(ValType::I64);

    b.i32_const(0);
    b.local_set(off);
    b.i64_const(0);
    b.local_set(carry);

    b.loop_(BlockType::Empty);
    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.local_get(1);
    b.i64_mul();
    b.local_get(carry);
    b.i64_add();
    b.local_set(prod);

    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.local_get(prod);
    b.i32_wrap_i64();
    b.i32_store(2, 0);

    b.local_get(prod);
    b.i64_const(32);
    b.i64_shr_u();
    b.local_set(carry);

    b.local_get(off);
    b.i32_const(4);
    b.i32_add();
    b.local_tee(off);
    b.i32_const(64);
    b.i32_lt_u();
    b.br_if(0);
    b.end();

    b.local_get(carry);
    b.i64_const(0);
    b.i64_ne();
    m.set_func_body(rt.big_mul_u64, b);
}

fn build_big_div_rem_u64(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=ptr, 1=divisor (1..=2^31) -> rem (i64)
    let mut b = FuncBody::new();
    let off = 2 + b.add_local(ValType::I32);
    let rem = 2 + b.add_local(ValType::I64);
    let cur = 2 + b.add_local(ValType::I64);

    b.i32_const(60);
    b.local_set(off);
    b.i64_const(0);
    b.local_set(rem);

    b.loop_(BlockType::Empty);
    b.local_get(rem);
    b.i64_const(32);
    b.i64_shl();
    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.i64_or();
    b.local_set(cur);

    b.local_get(0);
    b.local_get(off);
    b.i32_add();
    b.local_get(cur);
    b.local_get(1);
    b.i64_div_u();
    b.i32_wrap_i64();
    b.i32_store(2, 0);

    b.local_get(cur);
    b.local_get(1);
    b.i64_rem_u();
    b.local_set(rem);

    b.local_get(off);
    b.i32_const(0);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.local_get(off);
    b.i32_const(4);
    b.i32_sub();
    b.local_set(off);
    b.br(1);
    b.end();
    b.end();

    b.local_get(rem);
    m.set_func_body(rt.big_div_rem_u64, b);
}

fn build_big_fits_max_dec(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: ptr -> 1 if value <= MAX_MANTISSA (10^38 - 1), else 0
    let mut b = FuncBody::new();
    let hi = 1 + b.add_local(ValType::I64);

    // Check limbs[2..8] are all zero
    b.local_get(0);
    b.i64_load(3, 16);
    for i in 3..8 {
        b.local_get(0);
        b.i64_load(3, i * 8);
        b.i64_or();
    }
    b.i64_const(0);
    b.i64_ne();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(0);
    b.i64_load(3, 8);
    b.local_set(hi);

    b.local_get(hi);
    b.i64_const(MAX_HI);
    b.i64_lt_u();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.return_();
    b.end();

    b.local_get(hi);
    b.i64_const(MAX_HI);
    b.i64_gt_u();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(0);
    b.i64_load(3, 0);
    b.i64_const(MAX_LO);
    b.i64_le_u();
    m.set_func_body(rt.big_fits_max_dec, b);
}

fn build_big_mul_u128(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=dst, 1=a_lo, 2=a_hi, 3=b_lo, 4=b_hi
    // Uses S6 for a (16B) and S6+16 for b (16B), writes exact 256-bit result into dst
    let mut b = FuncBody::new();
    let i = 5 + b.add_local(ValType::I32);
    let j = 5 + b.add_local(ValType::I32);
    let carry = 5 + b.add_local(ValType::I64);
    let prod = 5 + b.add_local(ValType::I64);
    let idx = 5 + b.add_local(ValType::I32);

    b.local_get(0);
    b.call(rt.big_zero);

    b.i32_const(S6);
    b.local_get(1);
    b.i64_store(3, 0);
    b.i32_const(S6);
    b.local_get(2);
    b.i64_store(3, 8);
    b.i32_const(S6);
    b.local_get(3);
    b.i64_store(3, 16);
    b.i32_const(S6);
    b.local_get(4);
    b.i64_store(3, 24);

    b.i32_const(0);
    b.local_set(i);
    b.loop_(BlockType::Empty);
    b.i64_const(0);
    b.local_set(carry);
    b.i32_const(0);
    b.local_set(j);

    b.loop_(BlockType::Empty);
    // idx = (i + j) * 4
    b.local_get(i);
    b.local_get(j);
    b.i32_add();
    b.i32_const(2);
    b.i32_shl();
    b.local_set(idx);

    // prod = a[i] * b[j] + dst[i+j] + carry
    b.i32_const(S6);
    b.local_get(i);
    b.i32_const(2);
    b.i32_shl();
    b.i32_add();
    b.i64_load32_u(2, 0);

    b.i32_const(S6 + 16);
    b.local_get(j);
    b.i32_const(2);
    b.i32_shl();
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.i64_mul();

    b.local_get(0);
    b.local_get(idx);
    b.i32_add();
    b.i64_load32_u(2, 0);
    b.i64_add();

    b.local_get(carry);
    b.i64_add();
    b.local_set(prod);

    b.local_get(0);
    b.local_get(idx);
    b.i32_add();
    b.local_get(prod);
    b.i32_wrap_i64();
    b.i32_store(2, 0);

    b.local_get(prod);
    b.i64_const(32);
    b.i64_shr_u();
    b.local_set(carry);

    b.local_get(j);
    b.i32_const(1);
    b.i32_add();
    b.local_tee(j);
    b.i32_const(4);
    b.i32_lt_u();
    b.br_if(0);
    b.end();

    // dst[i + 4] = carry
    b.local_get(0);
    b.local_get(i);
    b.i32_const(4);
    b.i32_add();
    b.i32_const(2);
    b.i32_shl();
    b.i32_add();
    b.local_get(carry);
    b.i32_wrap_i64();
    b.i32_store(2, 0);

    b.local_get(i);
    b.i32_const(1);
    b.i32_add();
    b.local_tee(i);
    b.i32_const(4);
    b.i32_lt_u();
    b.br_if(0);
    b.end();

    m.set_func_body(rt.big_mul_u128, b);
}

fn build_big_div_rem(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=q_dst, 1=r_dst, 2=num, 3=den
    // Restoring binary long division starting from the actual highest non-zero bit of `num`.
    let mut b = FuncBody::new();
    let bit = 4 + b.add_local(ValType::I32);
    let word_off = 4 + b.add_local(ValType::I32);
    let bit_in_word = 4 + b.add_local(ValType::I32);
    let w = 4 + b.add_local(ValType::I32);

    b.local_get(0);
    b.call(rt.big_zero);
    b.local_get(1);
    b.call(rt.big_zero);

    // Find highest non-zero u32 word in num (word_off = 60 down to 0)
    b.i32_const(60);
    b.local_set(word_off);
    b.i32_const(-1);
    b.local_set(bit);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(2);
    b.local_get(word_off);
    b.i32_add();
    b.i32_load(2, 0);
    b.local_tee(w);
    b.if_(BlockType::Empty);
    // bit = (word_off << 3) + (31 - clz(w))
    b.local_get(word_off);
    b.i32_const(3);
    b.i32_shl();
    b.i32_const(31);
    b.local_get(w);
    b.i32_clz();
    b.i32_sub();
    b.i32_add();
    b.local_set(bit);
    b.br(2);
    b.end();
    b.local_get(word_off);
    b.i32_eqz();
    b.br_if(1);
    b.local_get(word_off);
    b.i32_const(4);
    b.i32_sub();
    b.local_set(word_off);
    b.br(0);
    b.end();
    b.end();

    // If num == 0, return immediately (q=0, r=0)
    b.local_get(bit);
    b.i32_const(0);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.return_();
    b.end();

    b.loop_(BlockType::Empty);

    // r <<= 1
    b.local_get(1);
    b.call(rt.big_shl1);

    // word_off = (bit >> 5) << 2, bit_in_word = bit & 31
    b.local_get(bit);
    b.i32_const(5);
    b.i32_shr_u();
    b.i32_const(2);
    b.i32_shl();
    b.local_set(word_off);

    b.local_get(bit);
    b.i32_const(31);
    b.i32_and();
    b.local_set(bit_in_word);

    // if (num[word_off] >> bit_in_word) & 1 != 0 -> r[0] |= 1
    b.local_get(2);
    b.local_get(word_off);
    b.i32_add();
    b.i32_load(2, 0);
    b.local_get(bit_in_word);
    b.i32_shr_u();
    b.i32_const(1);
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.local_get(1);
    b.i32_load(2, 0);
    b.i32_const(1);
    b.i32_or();
    b.i32_store(2, 0);
    b.end();

    // if r >= den { r -= den; q[word_off] |= 1 << bit_in_word }
    b.local_get(1);
    b.local_get(3);
    b.call(rt.big_cmp);
    b.i32_const(0);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(1);
    b.local_get(1);
    b.local_get(3);
    b.call(rt.big_sub);

    b.local_get(0);
    b.local_get(word_off);
    b.i32_add();
    b.local_get(0);
    b.local_get(word_off);
    b.i32_add();
    b.i32_load(2, 0);
    b.i32_const(1);
    b.local_get(bit_in_word);
    b.i32_shl();
    b.i32_or();
    b.i32_store(2, 0);
    b.end();

    b.local_get(bit);
    b.i32_const(0);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.local_get(bit);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(bit);
    b.br(1);
    b.end();
    b.end();

    m.set_func_body(rt.big_div_rem, b);
}

// ============================================================================
// Exact Decimal128 Runtime (VELO-SPEC-004)
// ============================================================================

fn build_dec_new(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=lo, 1=hi, 2=scale, 3=neg -> ptr (24B)
    let mut b = FuncBody::new();
    let ptr = 4 + b.add_local(ValType::I32);

    b.i32_const(24);
    b.call(rt.alloc);
    b.local_set(ptr);

    b.local_get(ptr);
    b.local_get(0);
    b.i64_store(3, 0);
    b.local_get(ptr);
    b.local_get(1);
    b.i64_store(3, 8);
    b.local_get(ptr);
    b.local_get(2);
    b.i32_store(2, 16);

    // Normalize -0 to neg=0
    b.local_get(ptr);
    b.local_get(0);
    b.local_get(1);
    b.i64_or();
    b.i64_eqz();
    b.if_(BlockType::Val(ValType::I32));
    b.i32_const(0);
    b.else_();
    b.local_get(3);
    b.end();
    b.i32_store(2, 20);

    b.local_get(ptr);
    m.set_func_body(rt.dec_new, b);
}

fn build_dec_from_i64(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: val (i64) -> dec_ptr
    let mut b = FuncBody::new();
    let neg = 1 + b.add_local(ValType::I32);
    let mag = 1 + b.add_local(ValType::I64);

    b.local_get(0);
    b.i64_const(0);
    b.i64_lt_s();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(neg);
    b.i64_const(0);
    b.local_get(0);
    b.i64_sub();
    b.local_set(mag);
    b.else_();
    b.i32_const(0);
    b.local_set(neg);
    b.local_get(0);
    b.local_set(mag);
    b.end();

    b.local_get(mag);
    b.i64_const(0);
    b.i32_const(0);
    b.local_get(neg);
    b.call(rt.dec_new);
    m.set_func_body(rt.dec_from_i64, b);
}

fn build_dec_neg(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // param 0: dec_ptr -> dec_ptr
    let mut b = FuncBody::new();
    b.local_get(0);
    b.i64_load(3, 0);
    b.local_get(0);
    b.i64_load(3, 8);
    b.local_get(0);
    b.i32_load(2, 16);
    b.i32_const(1);
    b.local_get(0);
    b.i32_load(2, 20);
    b.i32_xor();
    b.call(rt.dec_new);
    m.set_func_body(rt.dec_neg, b);
}

/// Unboxed helpers (VELO-SPEC-041).
fn build_dec_unboxed_helpers(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // dec_box(mantissa: i64, scale: i32) -> dec_ptr
    {
        let mut b = FuncBody::new();
        let neg = 2 + b.add_local(ValType::I32);
        b.i64_const(0);
        b.local_get(0);
        b.i64_sub();
        b.local_get(0);
        b.local_get(0);
        b.i64_const(0);
        b.i64_lt_s();
        b.local_tee(neg);
        b.select();
        b.i64_const(0);
        b.local_get(1);
        b.local_get(neg);
        b.call(rt.dec_new);
        m.set_func_body(rt.dec_box, b);
    }
    // dec_align(mantissa: i64, d: i32) -> mantissa * 10^d, or i64::MIN when it may not fit
    {
        let mut b = FuncBody::new();
        let p = 2 + b.add_local(ValType::I64);
        b.local_get(1);
        b.i32_const(18);
        b.i32_le_u();
        b.if_(BlockType::Empty);
        emit_pow10_u64(&mut b, 1);
        b.local_set(p);
        b.local_get(0);
        b.local_get(0);
        b.i64_const(63);
        b.i64_shr_s();
        b.i64_xor();
        b.i64_clz();
        b.local_get(p);
        b.i64_clz();
        b.i64_add();
        b.i64_const(crate::wasm_unbox::MIN_MUL_CLZ);
        b.i64_ge_u();
        b.if_(BlockType::Empty);
        b.local_get(0);
        b.local_get(p);
        b.i64_mul();
        b.return_();
        b.end();
        b.end();
        b.i64_const(i64::MIN);
        m.set_func_body(rt.dec_align, b);
    }
}

fn emit_scale_up(b: &mut FuncBody, rt: &RuntimeFuncs, reg: i32, count_local: u32) {
    // Multiplies BigU512 at `reg` by 10 `count_local` times (clobbers count_local)
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(count_local);
    b.i32_const(0);
    b.i32_le_s();
    b.br_if(1);
    b.i32_const(reg);
    b.i64_const(10);
    b.call(rt.big_mul_u64);
    b.drop_();
    b.local_get(count_local);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(count_local);
    b.br(0);
    b.end();
    b.end();
}

fn emit_pow10_u64(b: &mut FuncBody, exp_local: u32) {
    // Loads POW10_U64[exp_local] (requires 0 <= exp_local <= 18)
    b.i32_const(POW10_TABLE);
    b.local_get(exp_local);
    b.i32_const(3);
    b.i32_shl();
    b.i32_add();
    b.i64_load(3, 0);
}

fn build_dec_add_sub(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a_ptr, 1=b_ptr, 2=flip_b (0 for add, 1 for sub) -> dec_ptr
    let mut b = FuncBody::new();
    let sa = 3 + b.add_local(ValType::I32);
    let sb = 3 + b.add_local(ValType::I32);
    let scale = 3 + b.add_local(ValType::I32);
    let diff = 3 + b.add_local(ValType::I32);
    let na = 3 + b.add_local(ValType::I32);
    let nb = 3 + b.add_local(ValType::I32);
    let res_neg = 3 + b.add_local(ValType::I32);
    let cmp = 3 + b.add_local(ValType::I32);
    let alo = 3 + b.add_local(ValType::I64);
    let blo = 3 + b.add_local(ValType::I64);
    let ahi = 3 + b.add_local(ValType::I64);
    let bhi = 3 + b.add_local(ValType::I64);
    let fast_ok = 3 + b.add_local(ValType::I32);

    b.local_get(0);
    b.i64_load(3, 0);
    b.local_set(alo);
    b.local_get(0);
    b.i64_load(3, 8);
    b.local_set(ahi);
    b.local_get(1);
    b.i64_load(3, 0);
    b.local_set(blo);
    b.local_get(1);
    b.i64_load(3, 8);
    b.local_set(bhi);
    b.local_get(0);
    b.i32_load(2, 16);
    b.local_set(sa);
    b.local_get(1);
    b.i32_load(2, 16);
    b.local_set(sb);
    b.local_get(0);
    b.i32_load(2, 20);
    b.local_set(na);

    // Effective sign of b (0 if b == 0)
    b.local_get(blo);
    b.local_get(bhi);
    b.i64_or();
    b.i64_eqz();
    b.if_(BlockType::Val(ValType::I32));
    b.i32_const(0);
    b.else_();
    b.local_get(1);
    b.i32_load(2, 20);
    b.local_get(2);
    b.i32_xor();
    b.end();
    b.local_set(nb);

    // Exact u64 hardware fast-path (zero BigU512 loops when ahi == 0 && bhi == 0)
    b.local_get(ahi);
    b.local_get(bhi);
    b.i64_or();
    b.i64_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_set(fast_ok);

    b.local_get(sa);
    b.local_get(sb);
    b.i32_eq();
    b.if_(BlockType::Empty);
    // Same scale: fits if both < 9e18
    b.local_get(alo);
    b.i64_const(FAST_LIM_HALF);
    b.i64_le_u();
    b.local_get(blo);
    b.i64_const(FAST_LIM_HALF);
    b.i64_le_u();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(sa);
    b.local_set(scale);
    b.i32_const(1);
    b.local_set(fast_ok);
    b.end();
    b.else_();
    b.local_get(sa);
    b.local_get(sb);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    // Scale up alo by 10^(sb - sa) if diff <= 9 && alo <= 9e9 && blo <= 9e18
    b.local_get(sb);
    b.local_get(sa);
    b.i32_sub();
    b.local_set(diff);
    b.local_get(diff);
    b.i32_const(9);
    b.i32_le_s();
    b.local_get(alo);
    b.i64_const(FAST_LIM_ADD);
    b.i64_le_u();
    b.i32_and();
    b.local_get(blo);
    b.i64_const(FAST_LIM_HALF);
    b.i64_le_u();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(alo);
    emit_pow10_u64(&mut b, diff);
    b.i64_mul();
    b.local_set(alo);
    b.local_get(sb);
    b.local_set(scale);
    b.i32_const(1);
    b.local_set(fast_ok);
    b.end();
    b.else_();
    // Scale up blo by 10^(sa - sb) if diff <= 9 && blo <= 9e9 && alo <= 9e18
    b.local_get(sa);
    b.local_get(sb);
    b.i32_sub();
    b.local_set(diff);
    b.local_get(diff);
    b.i32_const(9);
    b.i32_le_s();
    b.local_get(blo);
    b.i64_const(FAST_LIM_ADD);
    b.i64_le_u();
    b.i32_and();
    b.local_get(alo);
    b.i64_const(FAST_LIM_HALF);
    b.i64_le_u();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(blo);
    emit_pow10_u64(&mut b, diff);
    b.i64_mul();
    b.local_set(blo);
    b.local_get(sa);
    b.local_set(scale);
    b.i32_const(1);
    b.local_set(fast_ok);
    b.end();
    b.end();
    b.end();

    b.local_get(fast_ok);
    b.if_(BlockType::Empty);
    b.local_get(na);
    b.local_get(nb);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(alo);
    b.local_get(blo);
    b.i64_add();
    b.i64_const(0);
    b.local_get(scale);
    b.local_get(na);
    b.call(rt.dec_new);
    b.return_();
    b.else_();
    b.local_get(alo);
    b.local_get(blo);
    b.i64_ge_u();
    b.if_(BlockType::Empty);
    b.local_get(alo);
    b.local_get(blo);
    b.i64_sub();
    b.i64_const(0);
    b.local_get(scale);
    b.local_get(na);
    b.call(rt.dec_new);
    b.return_();
    b.else_();
    b.local_get(blo);
    b.local_get(alo);
    b.i64_sub();
    b.i64_const(0);
    b.local_get(scale);
    b.local_get(nb);
    b.call(rt.dec_new);
    b.return_();
    b.end();
    b.end();
    b.end();
    b.end();

    // Slow exact 512-bit path (full 38-digit precision & overflow verification)
    b.i32_const(S0);
    b.local_get(alo);
    b.local_get(ahi);
    b.call(rt.big_from_u128);

    b.i32_const(S1);
    b.local_get(blo);
    b.local_get(bhi);
    b.call(rt.big_from_u128);

    // Align scales in BigU512 (zero intermediate overflow!)
    b.local_get(sa);
    b.local_get(sb);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.local_get(sb);
    b.local_set(scale);
    b.local_get(sb);
    b.local_get(sa);
    b.i32_sub();
    b.local_set(diff);
    emit_scale_up(&mut b, rt, S0, diff);
    b.else_();
    b.local_get(sa);
    b.local_set(scale);
    b.local_get(sa);
    b.local_get(sb);
    b.i32_sub();
    b.local_set(diff);
    emit_scale_up(&mut b, rt, S1, diff);
    b.end();

    // Signed addition into S2
    b.local_get(na);
    b.local_get(nb);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(na);
    b.local_set(res_neg);
    b.i32_const(S2);
    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_add);
    b.drop_();
    b.else_();
    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_cmp);
    b.local_set(cmp);
    b.local_get(cmp);
    b.i32_const(0);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(na);
    b.local_set(res_neg);
    b.i32_const(S2);
    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_sub);
    b.else_();
    b.local_get(nb);
    b.local_set(res_neg);
    b.i32_const(S2);
    b.i32_const(S1);
    b.i32_const(S0);
    b.call(rt.big_sub);
    b.end();
    b.end();

    // While S2 doesn't fit in MAX_MANTISSA, try lossless trailing-zero trim
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.i32_const(S2);
    b.call(rt.big_fits_max_dec);
    b.br_if(1);

    b.local_get(scale);
    b.i32_const(0);
    b.i32_le_s();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.trap);
    b.end();

    b.i32_const(S2);
    b.i64_const(10);
    b.call(rt.big_div_rem_u64);
    b.i64_const(0);
    b.i64_ne();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.trap);
    b.end();

    b.local_get(scale);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(scale);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(S2);
    b.i64_load(3, 0);
    b.i32_const(S2);
    b.i64_load(3, 8);
    b.local_get(scale);
    b.local_get(res_neg);
    b.call(rt.dec_new);
    m.set_func_body(rt.dec_add_sub, b);
}

fn build_dec_mul(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a_ptr, 1=b_ptr -> dec_ptr
    let mut b = FuncBody::new();
    let scale = 2 + b.add_local(ValType::I32);
    let res_neg = 2 + b.add_local(ValType::I32);
    let alo = 2 + b.add_local(ValType::I64);
    let ahi = 2 + b.add_local(ValType::I64);
    let blo = 2 + b.add_local(ValType::I64);
    let bhi = 2 + b.add_local(ValType::I64);

    b.local_get(0);
    b.i64_load(3, 0);
    b.local_set(alo);
    b.local_get(0);
    b.i64_load(3, 8);
    b.local_set(ahi);
    b.local_get(1);
    b.i64_load(3, 0);
    b.local_set(blo);
    b.local_get(1);
    b.i64_load(3, 8);
    b.local_set(bhi);

    b.local_get(0);
    b.i32_load(2, 16);
    b.local_get(1);
    b.i32_load(2, 16);
    b.i32_add();
    b.local_set(scale);

    b.local_get(0);
    b.i32_load(2, 20);
    b.local_get(1);
    b.i32_load(2, 20);
    b.i32_xor();
    b.local_set(res_neg);

    // Exact u64 hardware fast-path: ahi==0 && bhi==0 && alo<=3e9 && blo<=3e9 && scale<=38
    b.local_get(ahi);
    b.local_get(bhi);
    b.i64_or();
    b.i64_eqz();
    b.local_get(scale);
    b.i32_const(38);
    b.i32_le_s();
    b.i32_and();
    b.local_get(alo);
    b.i64_const(FAST_LIM_MUL);
    b.i64_le_u();
    b.i32_and();
    b.local_get(blo);
    b.i64_const(FAST_LIM_MUL);
    b.i64_le_u();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(alo);
    b.local_get(blo);
    b.i64_mul();
    b.i64_const(0);
    b.local_get(scale);
    b.local_get(res_neg);
    b.call(rt.dec_new);
    b.return_();
    b.end();

    b.i32_const(S0);
    b.local_get(alo);
    b.local_get(ahi);
    b.local_get(blo);
    b.local_get(bhi);
    b.call(rt.big_mul_u128);

    // If product is zero, clamp scale to 38
    b.i32_const(S0);
    b.call(rt.big_is_zero);
    b.if_(BlockType::Empty);
    b.local_get(scale);
    b.i32_const(38);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    b.i32_const(38);
    b.local_set(scale);
    b.end();
    b.i64_const(0);
    b.i64_const(0);
    b.local_get(scale);
    b.i32_const(0);
    b.call(rt.dec_new);
    b.return_();
    b.end();

    // Losslessly trim trailing zeros only while scale > 38 or S0 > MAX_MANTISSA
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(scale);
    b.i32_const(38);
    b.i32_le_s();
    b.i32_const(S0);
    b.call(rt.big_fits_max_dec);
    b.i32_and();
    b.br_if(1);

    b.local_get(scale);
    b.i32_const(0);
    b.i32_le_s();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.trap);
    b.end();

    b.i32_const(S0);
    b.i64_const(10);
    b.call(rt.big_div_rem_u64);
    b.i64_const(0);
    b.i64_ne();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.trap);
    b.end();

    b.local_get(scale);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(scale);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(S0);
    b.i64_load(3, 0);
    b.i32_const(S0);
    b.i64_load(3, 8);
    b.local_get(scale);
    b.local_get(res_neg);
    b.call(rt.dec_new);
    m.set_func_body(rt.dec_mul, b);
}

fn build_dec_cmp(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a_ptr, 1=b_ptr -> -1, 0, 1
    let mut b = FuncBody::new();
    let sa = 2 + b.add_local(ValType::I32);
    let sb = 2 + b.add_local(ValType::I32);
    let diff = 2 + b.add_local(ValType::I32);
    let na = 2 + b.add_local(ValType::I32);
    let nb = 2 + b.add_local(ValType::I32);
    let za = 2 + b.add_local(ValType::I32);
    let zb = 2 + b.add_local(ValType::I32);
    let ord = 2 + b.add_local(ValType::I32);

    b.i32_const(S0);
    b.local_get(0);
    b.i64_load(3, 0);
    b.local_get(0);
    b.i64_load(3, 8);
    b.call(rt.big_from_u128);

    b.i32_const(S1);
    b.local_get(1);
    b.i64_load(3, 0);
    b.local_get(1);
    b.i64_load(3, 8);
    b.call(rt.big_from_u128);

    b.i32_const(S0);
    b.call(rt.big_is_zero);
    b.local_set(za);
    b.i32_const(S1);
    b.call(rt.big_is_zero);
    b.local_set(zb);

    b.local_get(za);
    b.local_get(zb);
    b.i32_and();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_load(2, 20);
    b.local_set(na);
    b.local_get(1);
    b.i32_load(2, 20);
    b.local_set(nb);

    // If signs differ
    b.local_get(na);
    b.local_get(nb);
    b.i32_ne();
    b.if_(BlockType::Empty);
    b.local_get(na);
    b.if_(BlockType::Empty);
    b.i32_const(-1);
    b.return_();
    b.else_();
    b.i32_const(1);
    b.return_();
    b.end();
    b.end();

    b.local_get(0);
    b.i32_load(2, 16);
    b.local_set(sa);
    b.local_get(1);
    b.i32_load(2, 16);
    b.local_set(sb);

    b.local_get(sa);
    b.local_get(sb);
    b.i32_lt_s();
    b.if_(BlockType::Empty);
    b.local_get(sb);
    b.local_get(sa);
    b.i32_sub();
    b.local_set(diff);
    emit_scale_up(&mut b, rt, S0, diff);
    b.else_();
    b.local_get(sa);
    b.local_get(sb);
    b.i32_sub();
    b.local_set(diff);
    emit_scale_up(&mut b, rt, S1, diff);
    b.end();

    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_cmp);
    b.local_set(ord);

    b.local_get(na);
    b.if_(BlockType::Val(ValType::I32));
    b.i32_const(0);
    b.local_get(ord);
    b.i32_sub();
    b.else_();
    b.local_get(ord);
    b.end();
    m.set_func_body(rt.dec_cmp, b);
}

fn build_dec_div_exact(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a_ptr, 1=b_ptr -> Result<Decimal, DecimalError> ptr
    let mut b = FuncBody::new();
    let res_neg = 2 + b.add_local(ValType::I32);
    let twos = 2 + b.add_local(ValType::I32);
    let fives = 2 + b.add_local(ValType::I32);
    let needed = 2 + b.add_local(ValType::I32);
    let scale = 2 + b.add_local(ValType::I32);
    let dec_ptr = 2 + b.add_local(ValType::I32);

    b.i32_const(S0);
    b.local_get(0);
    b.i64_load(3, 0);
    b.local_get(0);
    b.i64_load(3, 8);
    b.call(rt.big_from_u128);

    b.i32_const(S1);
    b.local_get(1);
    b.i64_load(3, 0);
    b.local_get(1);
    b.i64_load(3, 8);
    b.call(rt.big_from_u128);

    // b == 0 -> DivisionByZero
    b.i32_const(S1);
    b.call(rt.big_is_zero);
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::DivisionByZero as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    // a == 0 -> Ok(0)
    b.i32_const(S0);
    b.call(rt.big_is_zero);
    b.if_(BlockType::Empty);
    b.i64_const(0);
    b.i64_const(0);
    b.i32_const(0);
    b.i32_const(0);
    b.call(rt.dec_new);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_load(2, 20);
    b.local_get(1);
    b.i32_load(2, 20);
    b.i32_xor();
    b.local_set(res_neg);

    // Strip factors of 2 and 5 from copy of |b| in S2 to test exact base-10 termination:
    // a / b terminates in base 10 iff remaining d' divides a evenly!
    b.i32_const(S2);
    b.i32_const(S1);
    b.call(rt.big_copy);

    b.i32_const(0);
    b.local_set(twos);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.i32_const(S2);
    b.i32_load(2, 0);
    b.i32_const(1);
    b.i32_and();
    b.br_if(1);
    b.i32_const(S2);
    b.i64_const(2);
    b.call(rt.big_div_rem_u64);
    b.drop_();
    b.local_get(twos);
    b.i32_const(1);
    b.i32_add();
    b.local_set(twos);
    b.br(0);
    b.end();
    b.end();

    b.i32_const(0);
    b.local_set(fives);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.i32_const(S3);
    b.i32_const(S2);
    b.call(rt.big_copy);
    b.i32_const(S3);
    b.i64_const(5);
    b.call(rt.big_div_rem_u64);
    b.i64_const(0);
    b.i64_ne();
    b.br_if(1);
    b.i32_const(S2);
    b.i32_const(S3);
    b.call(rt.big_copy);
    b.local_get(fives);
    b.i32_const(1);
    b.i32_add();
    b.local_set(fives);
    b.br(0);
    b.end();
    b.end();

    // Check if d' (S2) divides |a| (S0): (S4=q, S5=rem) = S0 / S2
    b.i32_const(S4);
    b.i32_const(S5);
    b.i32_const(S0);
    b.i32_const(S2);
    b.call(rt.big_div_rem);

    b.i32_const(S5);
    b.call(rt.big_is_zero);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::NonTerminatingDivision as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    // Terminates! needed = max(twos, fives); scale up S0 by 10^needed and divide by S1
    b.local_get(twos);
    b.local_get(fives);
    b.i32_gt_s();
    b.if_(BlockType::Val(ValType::I32));
    b.local_get(twos);
    b.else_();
    b.local_get(fives);
    b.end();
    b.local_set(needed);

    b.local_get(0);
    b.i32_load(2, 16);
    b.local_get(1);
    b.i32_load(2, 16);
    b.i32_sub();
    b.local_get(needed);
    b.i32_add();
    b.local_set(scale);

    emit_scale_up(&mut b, rt, S0, needed);

    // (S2=q, S3=rem) = S0 / S1
    b.i32_const(S2);
    b.i32_const(S3);
    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_div_rem);

    // If scale < 0, multiply q by 10^(-scale)
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(scale);
    b.i32_const(0);
    b.i32_ge_s();
    b.br_if(1);
    b.i32_const(S2);
    b.i64_const(10);
    b.call(rt.big_mul_u64);
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();
    b.local_get(scale);
    b.i32_const(1);
    b.i32_add();
    b.local_set(scale);
    b.br(0);
    b.end();
    b.end();

    // Trim lossless trailing zeros while scale > 0
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(scale);
    b.i32_const(0);
    b.i32_le_s();
    b.br_if(1);
    b.i32_const(S3);
    b.i32_const(S2);
    b.call(rt.big_copy);
    b.i32_const(S3);
    b.i64_const(10);
    b.call(rt.big_div_rem_u64);
    b.i64_const(0);
    b.i64_ne();
    b.br_if(1);
    b.i32_const(S2);
    b.i32_const(S3);
    b.call(rt.big_copy);
    b.local_get(scale);
    b.i32_const(1);
    b.i32_sub();
    b.local_set(scale);
    b.br(0);
    b.end();
    b.end();

    b.local_get(scale);
    b.i32_const(38);
    b.i32_gt_s();
    b.i32_const(S2);
    b.call(rt.big_fits_max_dec);
    b.i32_eqz();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(S2);
    b.i64_load(3, 0);
    b.i32_const(S2);
    b.i64_load(3, 8);
    b.local_get(scale);
    b.local_get(res_neg);
    b.call(rt.dec_new);
    b.local_set(dec_ptr);

    b.local_get(dec_ptr);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.dec_div_exact, b);
}

fn build_dec_div_round(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a_ptr, 1=b_ptr, 2=target_scale (i32), 3=mode (i32) -> Result<Decimal, DecimalError> ptr
    let mut b = FuncBody::new();
    let res_neg = 4 + b.add_local(ValType::I32);
    let shift = 4 + b.add_local(ValType::I32);
    let round_up = 4 + b.add_local(ValType::I32);
    let cmp = 4 + b.add_local(ValType::I32);
    let alo = 4 + b.add_local(ValType::I64);
    let ahi = 4 + b.add_local(ValType::I64);
    let blo = 4 + b.add_local(ValType::I64);
    let bhi = 4 + b.add_local(ValType::I64);
    let fnum = 4 + b.add_local(ValType::I64);
    let fden = 4 + b.add_local(ValType::I64);
    let fq = 4 + b.add_local(ValType::I64);
    let frem = 4 + b.add_local(ValType::I64);
    let f2rem = 4 + b.add_local(ValType::I64);
    let fast_ok = 4 + b.add_local(ValType::I32);
    let neg_shift = 4 + b.add_local(ValType::I32);

    // Validate 0 <= target_scale <= 38
    b.local_get(2);
    b.i32_const(0);
    b.i32_lt_s();
    b.local_get(2);
    b.i32_const(38);
    b.i32_gt_s();
    b.i32_or();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::InvalidScale as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.local_get(0);
    b.i64_load(3, 0);
    b.local_set(alo);
    b.local_get(0);
    b.i64_load(3, 8);
    b.local_set(ahi);
    b.local_get(1);
    b.i64_load(3, 0);
    b.local_set(blo);
    b.local_get(1);
    b.i64_load(3, 8);
    b.local_set(bhi);

    // b == 0 -> DivisionByZero
    b.local_get(blo);
    b.local_get(bhi);
    b.i64_or();
    b.i64_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::DivisionByZero as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    // a == 0 -> Ok(0)
    b.local_get(alo);
    b.local_get(ahi);
    b.i64_or();
    b.i64_eqz();
    b.if_(BlockType::Empty);
    b.i64_const(0);
    b.i64_const(0);
    b.local_get(2);
    b.i32_const(0);
    b.call(rt.dec_new);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    b.return_();
    b.end();

    b.local_get(0);
    b.i32_load(2, 20);
    b.local_get(1);
    b.i32_load(2, 20);
    b.i32_xor();
    b.local_set(res_neg);

    // shift = target_scale + b.scale - a.scale
    b.local_get(2);
    b.local_get(1);
    b.i32_load(2, 16);
    b.i32_add();
    b.local_get(0);
    b.i32_load(2, 16);
    b.i32_sub();
    b.local_set(shift);

    // Exact u64 hardware division + exact 6-mode rounding fast path
    b.local_get(ahi);
    b.local_get(bhi);
    b.i64_or();
    b.i64_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(0);
    b.local_set(fast_ok);

    b.local_get(shift);
    b.i32_const(0);
    b.i32_ge_s();
    b.if_(BlockType::Empty);
    b.local_get(shift);
    b.i32_const(9);
    b.i32_le_s();
    b.local_get(alo);
    b.i64_const(FAST_LIM_ADD);
    b.i64_le_u();
    b.i32_and();
    b.local_get(blo);
    b.i64_const(FAST_LIM_HALF);
    b.i64_le_u();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(alo);
    emit_pow10_u64(&mut b, shift);
    b.i64_mul();
    b.local_set(fnum);
    b.local_get(blo);
    b.local_set(fden);
    b.i32_const(1);
    b.local_set(fast_ok);
    b.end();
    b.else_();
    b.i32_const(0);
    b.local_get(shift);
    b.i32_sub();
    b.local_set(neg_shift);
    b.local_get(neg_shift);
    b.i32_const(9);
    b.i32_le_s();
    b.local_get(blo);
    b.i64_const(FAST_LIM_ADD);
    b.i64_le_u();
    b.i32_and();
    b.local_get(alo);
    b.i64_const(FAST_LIM_HALF);
    b.i64_le_u();
    b.i32_and();
    b.if_(BlockType::Empty);
    b.local_get(alo);
    b.local_set(fnum);
    b.local_get(blo);
    emit_pow10_u64(&mut b, neg_shift);
    b.i64_mul();
    b.local_set(fden);
    b.i32_const(1);
    b.local_set(fast_ok);
    b.end();
    b.end();

    b.local_get(fast_ok);
    b.if_(BlockType::Empty);
    b.local_get(fnum);
    b.local_get(fden);
    b.i64_div_u();
    b.local_set(fq);
    b.local_get(fnum);
    b.local_get(fden);
    b.i64_rem_u();
    b.local_set(frem);

    b.i32_const(0);
    b.local_set(round_up);

    b.local_get(frem);
    b.i64_const(0);
    b.i64_ne();
    b.if_(BlockType::Empty);
    b.local_get(frem);
    b.i64_const(1);
    b.i64_shl();
    b.local_set(f2rem);

    // 0: HalfUp
    b.local_get(3);
    b.i32_const(0);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(f2rem);
    b.local_get(fden);
    b.i64_ge_u();
    b.local_set(round_up);
    b.end();
    // 1: HalfEven
    b.local_get(3);
    b.i32_const(1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(f2rem);
    b.local_get(fden);
    b.i64_gt_u();
    b.local_get(f2rem);
    b.local_get(fden);
    b.i64_eq();
    b.local_get(fq);
    b.i64_const(1);
    b.i64_and();
    b.i32_wrap_i64();
    b.i32_and();
    b.i32_or();
    b.local_set(round_up);
    b.end();
    // 3: Up
    b.local_get(3);
    b.i32_const(3);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(round_up);
    b.end();
    // 4: Floor
    b.local_get(3);
    b.i32_const(4);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(res_neg);
    b.local_set(round_up);
    b.end();
    // 5: Ceiling
    b.local_get(3);
    b.i32_const(5);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(res_neg);
    b.i32_eqz();
    b.local_set(round_up);
    b.end();
    b.end();

    b.local_get(fq);
    b.local_get(round_up);
    b.i64_extend_i32_u();
    b.i64_add();
    b.i64_const(0);
    b.local_get(2);
    b.local_get(res_neg);
    b.call(rt.dec_new);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    b.return_();
    b.end();
    b.end();

    // Slow exact 512-bit path (full 38-digit arbitrary scale domain)
    b.i32_const(S0);
    b.local_get(alo);
    b.local_get(ahi);
    b.call(rt.big_from_u128);

    b.i32_const(S1);
    b.local_get(blo);
    b.local_get(bhi);
    b.call(rt.big_from_u128);

    b.local_get(shift);
    b.i32_const(0);
    b.i32_gt_s();
    b.if_(BlockType::Empty);
    emit_scale_up(&mut b, rt, S0, shift);
    b.else_();
    b.i32_const(0);
    b.local_get(shift);
    b.i32_sub();
    b.local_set(shift);
    emit_scale_up(&mut b, rt, S1, shift);
    b.end();

    // (S2=q, S3=rem) = S0 / S1
    b.i32_const(S2);
    b.i32_const(S3);
    b.i32_const(S0);
    b.i32_const(S1);
    b.call(rt.big_div_rem);

    b.i32_const(0);
    b.local_set(round_up);

    // Apply exact 6-mode financial rounding if rem != 0
    b.i32_const(S3);
    b.call(rt.big_is_zero);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    // mode 0 = HalfUp
    b.local_get(3);
    b.i32_const(0);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(S3);
    b.call(rt.big_shl1);
    b.i32_const(S3);
    b.i32_const(S1);
    b.call(rt.big_cmp);
    b.i32_const(0);
    b.i32_ge_s();
    b.local_set(round_up);
    b.end();

    // mode 1 = HalfEven
    b.local_get(3);
    b.i32_const(1);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(S3);
    b.call(rt.big_shl1);
    b.i32_const(S3);
    b.i32_const(S1);
    b.call(rt.big_cmp);
    b.local_set(cmp);
    b.local_get(cmp);
    b.i32_const(0);
    b.i32_gt_s();
    b.local_get(cmp);
    b.i32_const(0);
    b.i32_eq();
    b.i32_const(S2);
    b.i32_load(2, 0);
    b.i32_const(1);
    b.i32_and();
    b.i32_and();
    b.i32_or();
    b.local_set(round_up);
    b.end();

    // mode 2 = Down -> round_up stays 0
    // mode 3 = Up -> round_up = 1
    b.local_get(3);
    b.i32_const(3);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.i32_const(1);
    b.local_set(round_up);
    b.end();

    // mode 4 = Floor -> round_up = res_neg
    b.local_get(3);
    b.i32_const(4);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(res_neg);
    b.local_set(round_up);
    b.end();

    // mode 5 = Ceiling -> round_up = !res_neg
    b.local_get(3);
    b.i32_const(5);
    b.i32_eq();
    b.if_(BlockType::Empty);
    b.local_get(res_neg);
    b.i32_eqz();
    b.local_set(round_up);
    b.end();
    b.end();

    b.local_get(round_up);
    b.if_(BlockType::Empty);
    b.i32_const(S4);
    b.i64_const(1);
    b.i64_const(0);
    b.call(rt.big_from_u128);
    b.i32_const(S2);
    b.i32_const(S2);
    b.i32_const(S4);
    b.call(rt.big_add);
    b.drop_();
    b.end();

    b.i32_const(S2);
    b.call(rt.big_fits_max_dec);
    b.i32_eqz();
    b.if_(BlockType::Empty);
    b.i32_const(AbiStatus::Overflow as i32);
    b.call(rt.res_err);
    b.return_();
    b.end();

    b.i32_const(S2);
    b.i64_load(3, 0);
    b.i32_const(S2);
    b.i64_load(3, 8);
    b.local_get(2);
    b.local_get(res_neg);
    b.call(rt.dec_new);
    b.i64_extend_i32_u();
    b.call(rt.res_ok);
    m.set_func_body(rt.dec_div_round, b);
}

fn build_dec_round(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // params: 0=a_ptr, 1=target_scale, 2=mode -> Result<Decimal, DecimalError> ptr
    // Reuses dec_div_round(a, 1, target_scale, mode) so rounding rules have a single implementation!
    let mut b = FuncBody::new();
    let one = 3 + b.add_local(ValType::I32);
    b.i64_const(1);
    b.i64_const(0);
    b.i32_const(0);
    b.i32_const(0);
    b.call(rt.dec_new);
    b.local_set(one);

    b.local_get(0);
    b.local_get(one);
    b.local_get(1);
    b.local_get(2);
    b.call(rt.dec_div_round);
    m.set_func_body(rt.dec_round, b);
}

// ============================================================================
// Result<T, E> Runtime Helpers
// ============================================================================

fn build_res_helpers(m: &mut WasmModule, rt: &RuntimeFuncs) {
    // res_ok(payload: i64) -> ptr
    {
        let mut b = FuncBody::new();
        let ptr = 1 + b.add_local(ValType::I32);
        b.i32_const(16);
        b.call(rt.alloc);
        b.local_set(ptr);
        b.local_get(ptr);
        b.i32_const(0);
        b.i32_store(2, 0); // tag = Ok
        b.local_get(ptr);
        b.i32_const(0);
        b.i32_store(2, 4);
        b.local_get(ptr);
        b.local_get(0);
        b.i64_store(3, 8);
        b.local_get(ptr);
        m.set_func_body(rt.res_ok, b);
    }

    // res_err(status: i32) -> ptr
    {
        let mut b = FuncBody::new();
        let ptr = 1 + b.add_local(ValType::I32);
        b.i32_const(16);
        b.call(rt.alloc);
        b.local_set(ptr);
        b.local_get(ptr);
        b.i32_const(1);
        b.i32_store(2, 0); // tag = Err
        b.local_get(ptr);
        b.local_get(0);
        b.i32_store(2, 4);
        b.local_get(ptr);
        b.i64_const(0);
        b.i64_store(3, 8);
        b.local_get(ptr);
        m.set_func_body(rt.res_err, b);
    }

    // res_unwrap(ptr: i32) -> payload: i64 (traps with err status if Err)
    {
        let mut b = FuncBody::new();
        b.local_get(0);
        b.i32_load(2, 0);
        b.if_(BlockType::Empty);
        b.local_get(0);
        b.i32_load(2, 4);
        b.call(rt.trap);
        b.end();
        b.local_get(0);
        b.i64_load(3, 8);
        m.set_func_body(rt.res_unwrap, b);
    }
}

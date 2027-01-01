//! Versioned C-ABI Native Runtime Bridge (`VELO_ABI_V0_1`) for LLVM native binaries.
//!
//! Wraps the `#![no_std]` `velo-rt-decimal` engine directly so native binaries produced by
//! the LLVM backend execute the exact same base-10 arithmetic as the compiler constant folder.

#![allow(clippy::missing_safety_doc)]

#[cfg(unix)]
mod parallel;
#[cfg(not(unix))]
mod sequential;
mod region;
#[cfg(unix)]
mod threads;

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process;
use std::slice;
use velo_rt_abi::{AbiStatus, VELO_ABI_VERSION};
use velo_rt_decimal::{Decimal, DecimalError, RoundingMode};

/// C-ABI decimal representation (24 bytes, portable across arm64/x86_64):
/// `lo` + `hi` form the unsigned 128-bit magnitude, `scale` is `0..=38`, `neg` is `0` or `1`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AbiDecimal {
    pub lo: u64,
    pub hi: u64,
    pub scale: u32,
    pub neg: u32,
}

impl AbiDecimal {
    fn to_decimal(self) -> Decimal {
        let mag = (self.lo as u128) | ((self.hi as u128) << 64);
        let signed = if self.neg != 0 && mag != 0 {
            -(mag as i128)
        } else {
            mag as i128
        };
        Decimal::from_parts(signed, self.scale as u8).unwrap_or(Decimal::ZERO)
    }

    fn from_decimal(d: Decimal) -> Self {
        let (neg, mag, scale) = d.into_sign_magnitude();
        Self {
            lo: mag as u64,
            hi: (mag >> 64) as u64,
            scale: scale as u32,
            neg: if neg { 1 } else { 0 },
        }
    }
}

/// C-ABI Result representation for scalar or boxed payloads (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AbiResult {
    pub tag: u32,    // 0 = Ok, 1 = Err
    pub status: u32, // AbiStatus code on Err
    pub payload: u64,
}

/// C-ABI Result representation specifically carrying a stack-allocated `AbiDecimal` (32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AbiDecimalResult {
    pub tag: u32,
    pub status: u32,
    pub value: AbiDecimal,
}

fn decode_mode(mode: i32) -> RoundingMode {
    match mode {
        0 => RoundingMode::HalfUp,
        1 => RoundingMode::HalfEven,
        2 => RoundingMode::Down,
        3 => RoundingMode::Up,
        4 => RoundingMode::Floor,
        5 => RoundingMode::Ceiling,
        _ => RoundingMode::HalfEven,
    }
}

fn trap_status(status: AbiStatus) -> ! {
    trap_exit(status as i32)
}

/// Prints `VELO runtime error: status N` to stderr and exits with `N`. On Unix this goes
/// straight to fd 2 and libc `exit`, so the trap path does not link `std::io`/`std::process`
/// (panic-free, VELO-SPEC-039 §2.4); `process::exit` would not flush Rust buffers either.
fn trap_exit(status: i32) -> ! {
    region::trapping(status, &[]);
    #[cfg(unix)]
    {
        const PREFIX: &[u8] = b"VELO runtime error: status ";
        let mut line = [0u8; 64];
        let lp = line.as_mut_ptr();
        let mut buf = [0u8; 24];
        let mut i = fmt_u64(status.unsigned_abs() as u64, &mut buf);
        if status < 0 {
            i -= 1;
            unsafe { *buf.as_mut_ptr().add(i) = b'-' };
        }
        let nd = 24 - i;
        unsafe {
            core::ptr::copy_nonoverlapping(PREFIX.as_ptr(), lp, PREFIX.len());
            core::ptr::copy_nonoverlapping(buf.as_ptr().add(i), lp.add(PREFIX.len()), nd);
            *lp.add(PREFIX.len() + nd) = b'\n';
            write_all_fd(2, lp, PREFIX.len() + nd + 1);
            libc_exit(status)
        }
    }
    #[cfg(not(unix))]
    {
        let _ = writeln!(io::stderr(), "VELO runtime error: status {status}");
        process::exit(status)
    }
}

#[cfg(unix)]
unsafe extern "C" {
    #[link_name = "exit"]
    fn libc_exit(status: i32) -> !;
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_version() -> u32 {
    VELO_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_trap(status: i32) -> ! {
    trap_exit(status)
}

// ----------------------------------------------------------------------------
// Line output to stdout (VELO-SPEC-039 §2.4). Every VELO print emits one complete line, and
// Rust's stdout is line-buffered, so writing each line straight to fd 1 keeps the same
// ordering while avoiding `std::io::stdout` (lock, `LineWriter`, `fmt` machinery). That keeps
// a printing native binary's start-up within noise of C.
// ----------------------------------------------------------------------------

#[cfg(unix)]
unsafe extern "C" {
    fn write(fd: i32, buf: *const core::ffi::c_void, count: usize) -> isize;
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    #[link_name = "__error"]
    fn errno_ptr() -> *mut i32;
}

#[cfg(all(unix, not(target_os = "macos")))]
unsafe extern "C" {
    #[link_name = "__errno_location"]
    fn errno_ptr() -> *mut i32;
}

#[cfg(unix)]
const EINTR: i32 = 4;

/// Writes `head` followed by `\n` to stdout as one line, retrying partial writes and `EINTR`.
/// Panic-free by construction (raw pointers only), so linking it does not pull in the
/// standard library's panic, backtrace and `io` machinery.
fn out_line(head: &[u8]) {
    #[cfg(unix)]
    {
        let n = head.len();
        let mut stack = core::mem::MaybeUninit::<[u8; 256]>::uninit();
        if n < 256 {
            let sp = stack.as_mut_ptr().cast::<u8>();
            unsafe {
                core::ptr::copy_nonoverlapping(head.as_ptr(), sp, n);
                *sp.add(n) = b'\n';
                write_all_fd(1, sp, n + 1);
            }
        } else {
            unsafe {
                write_all_fd(1, head.as_ptr(), n);
                write_all_fd(1, b"\n".as_ptr(), 1);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let mut out = io::stdout().lock();
        let _ = out.write_all(head);
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }
}

/// # Safety
/// `p..p+len` must be readable.
#[cfg(unix)]
unsafe fn write_all_fd(fd: i32, mut p: *const u8, mut len: usize) {
    while len > 0 {
        let n = unsafe { write(fd, p.cast(), len) };
        if n > 0 {
            let w = n as usize;
            p = unsafe { p.add(w) };
            len -= w;
        } else if n < 0 && unsafe { *errno_ptr() } == EINTR {
            continue;
        } else {
            return;
        }
    }
}

/// Formats an unsigned magnitude in base 10 into the tail of `buf`; returns the start index.
fn fmt_u64(mut v: u64, buf: &mut [u8; 24]) -> usize {
    let mut i = 24usize;
    let p = buf.as_mut_ptr();
    loop {
        i -= 1;
        unsafe { *p.add(i) = b'0' + (v % 10) as u8 };
        v /= 10;
        if v == 0 {
            return i;
        }
    }
}

fn with_i64<R>(val: i64, f: impl FnOnce(&[u8]) -> R) -> R {
    let mut buf = [0u8; 24];
    let mut i = fmt_u64(val.unsigned_abs(), &mut buf);
    if val < 0 {
        i -= 1;
        unsafe { *buf.as_mut_ptr().add(i) = b'-' };
    }
    f(unsafe { core::slice::from_raw_parts(buf.as_ptr().add(i), 24 - i) })
}

/// Renders a `Decimal` exactly like `impl Display for Decimal` (sign only for a non-zero
/// magnitude, `0.` plus leading zeros when `digits <= scale`), straight from the ABI value.
/// Invalid ABI values (scale above `MAX_PRECISION`, magnitude above `MAX_MANTISSA`) render as
/// `0`, matching `AbiDecimal::to_decimal`. Panic-free: raw pointer writes into an 88-byte buffer
/// (worst case `-` + 39 digits + `.` + 38 zeros).
fn with_dec<R>(d: &AbiDecimal, f: impl FnOnce(&[u8]) -> R) -> R {
    let mut mag = (d.lo as u128) | ((d.hi as u128) << 64);
    let mut scale = d.scale as usize;
    if d.scale > velo_rt_decimal::MAX_PRECISION as u32 || mag > velo_rt_decimal::MAX_MANTISSA_U128 {
        mag = 0;
        scale = 0;
    }
    let neg = d.neg != 0 && mag != 0;
    let mut rev = [0u8; 40];
    let rp = rev.as_mut_ptr();
    let mut len = 0usize;
    if mag == 0 {
        unsafe { *rp = b'0' };
        len = 1;
    } else {
        while mag > 0 && len < 40 {
            unsafe { *rp.add(len) = b'0' + (mag % 10) as u8 };
            mag /= 10;
            len += 1;
        }
    }
    let mut out = [0u8; 88];
    let op = out.as_mut_ptr();
    let mut o = 0usize;
    let mut put = |b: u8| {
        if o < 88 {
            unsafe { *op.add(o) = b };
            o += 1;
        }
    };
    if neg {
        put(b'-');
    }
    if scale == 0 {
        for k in (0..len).rev() {
            put(unsafe { *rp.add(k) });
        }
    } else if len <= scale {
        put(b'0');
        put(b'.');
        for _ in 0..(scale - len) {
            put(b'0');
        }
        for k in (0..len).rev() {
            put(unsafe { *rp.add(k) });
        }
    } else {
        let split = len - scale;
        for (i, k) in (0..len).rev().enumerate() {
            if i == split {
                put(b'.');
            }
            put(unsafe { *rp.add(k) });
        }
    }
    f(unsafe { core::slice::from_raw_parts(op, o) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_print_str(ptr: *const u8, len: u64) {
    if ptr.is_null() {
        out_line(b"");
        return;
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len as usize) };
    out_line(bytes);
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_print_i64(val: i64) {
    with_i64(val, out_line);
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_print_bool(val: i32) {
    out_line(if val != 0 { b"true" } else { b"false" });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_print_dec(dec: *const AbiDecimal) {
    with_dec(unsafe { &*dec }, out_line);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_assert_fail(ptr: *const u8, len: u64) -> ! {
    let message = unsafe { raw_bytes(ptr, len) };
    region::trapping(AbiStatus::AssertionFailed as i32, message);
    fail(AbiStatus::AssertionFailed as i32, message)
}

/// Ends the program with `status`, after printing `message` if there is one.
fn fail(status: i32, message: &[u8]) -> ! {
    if !message.is_empty() {
        #[cfg(unix)]
        for part in [message, b"\n"] {
            unsafe { write_all_fd(2, part.as_ptr(), part.len()) };
        }
        #[cfg(not(unix))]
        {
            let mut err = io::stderr().lock();
            let _ = err.write_all(message);
            let _ = err.write_all(b"\n");
        }
    }
    trap_exit(status)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_from_i64(val: i64, out: *mut AbiDecimal) {
    unsafe {
        *out = AbiDecimal::from_decimal(Decimal::from_i64(val));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_neg(a: *const AbiDecimal, out: *mut AbiDecimal) {
    let da = unsafe { (*a).to_decimal() };
    unsafe {
        *out = AbiDecimal::from_decimal(da.neg());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_add(
    a: *const AbiDecimal,
    b: *const AbiDecimal,
    out: *mut AbiDecimal,
) {
    let da = unsafe { (*a).to_decimal() };
    let db = unsafe { (*b).to_decimal() };
    match da.checked_add(db) {
        Ok(res) => unsafe {
            *out = AbiDecimal::from_decimal(res);
        },
        Err(e) => trap_status(e.to_abi_status()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_sub(
    a: *const AbiDecimal,
    b: *const AbiDecimal,
    out: *mut AbiDecimal,
) {
    let da = unsafe { (*a).to_decimal() };
    let db = unsafe { (*b).to_decimal() };
    match da.checked_sub(db) {
        Ok(res) => unsafe {
            *out = AbiDecimal::from_decimal(res);
        },
        Err(e) => trap_status(e.to_abi_status()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_mul(
    a: *const AbiDecimal,
    b: *const AbiDecimal,
    out: *mut AbiDecimal,
) {
    let da = unsafe { (*a).to_decimal() };
    let db = unsafe { (*b).to_decimal() };
    match da.checked_mul(db) {
        Ok(res) => unsafe {
            *out = AbiDecimal::from_decimal(res);
        },
        Err(e) => trap_status(e.to_abi_status()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_cmp(
    a: *const AbiDecimal,
    b: *const AbiDecimal,
) -> i32 {
    let da = unsafe { (*a).to_decimal() };
    let db = unsafe { (*b).to_decimal() };
    match da.cmp_exact(db) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

fn write_dec_result(res: Result<Decimal, DecimalError>, out: *mut AbiDecimalResult) {
    match res {
        Ok(d) => unsafe {
            *out = AbiDecimalResult {
                tag: 0,
                status: 0,
                value: AbiDecimal::from_decimal(d),
            };
        },
        Err(e) => unsafe {
            *out = AbiDecimalResult {
                tag: 1,
                status: e.to_abi_status() as u32,
                value: AbiDecimal::from_decimal(Decimal::ZERO),
            };
        },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_div_exact(
    a: *const AbiDecimal,
    b: *const AbiDecimal,
    out: *mut AbiDecimalResult,
) {
    let da = unsafe { (*a).to_decimal() };
    let db = unsafe { (*b).to_decimal() };
    write_dec_result(da.checked_div_exact(db), out);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_div_round(
    a: *const AbiDecimal,
    b: *const AbiDecimal,
    scale: i32,
    mode: i32,
    out: *mut AbiDecimalResult,
) {
    let da = unsafe { (*a).to_decimal() };
    let db = unsafe { (*b).to_decimal() };
    if !(0..=38).contains(&scale) {
        write_dec_result(Err(DecimalError::InvalidScale), out);
        return;
    }
    write_dec_result(
        da.checked_div_round(db, scale as u8, decode_mode(mode)),
        out,
    );
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_dec_round(
    a: *const AbiDecimal,
    scale: i32,
    mode: i32,
    out: *mut AbiDecimalResult,
) {
    let da = unsafe { (*a).to_decimal() };
    if !(0..=38).contains(&scale) {
        write_dec_result(Err(DecimalError::InvalidScale), out);
        return;
    }
    write_dec_result(da.round(scale as u8, decode_mode(mode)), out);
}

/// VELO_ABI_V0_2: Exact UTF-8 byte equality for `String` values (`1` if equal, `0` otherwise).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_2_str_eq(
    p1: *const u8,
    l1: u64,
    p2: *const u8,
    l2: u64,
) -> i32 {
    if l1 != l2 {
        return 0;
    }
    if l1 == 0 {
        return 1;
    }
    if p1.is_null() || p2.is_null() {
        return 0;
    }
    let s1 = unsafe { slice::from_raw_parts(p1, l1 as usize) };
    let s2 = unsafe { slice::from_raw_parts(p2, l2 as usize) };
    if s1 == s2 { 1 } else { 0 }
}

/// C-ABI String struct matching LLVM `%VeloStr = type { ptr, i64 }`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AbiStr {
    pub ptr: *const u8,
    pub len: u64,
}

/// VELO_ABI_V0_2: Allocates a concatenated UTF-8 string on the Owned Heap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_2_str_concat(
    p1: *const u8,
    l1: u64,
    p2: *const u8,
    l2: u64,
    out: *mut AbiStr,
) {
    let s1 = if l1 == 0 || p1.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(p1, l1 as usize) }
    };
    let s2 = if l2 == 0 || p2.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(p2, l2 as usize) }
    };
    let p = region::alloc(s1.len() + s2.len());
    unsafe {
        std::ptr::copy_nonoverlapping(s1.as_ptr(), p, s1.len());
        std::ptr::copy_nonoverlapping(s2.as_ptr(), p.add(s1.len()), s2.len());
        *out = AbiStr {
            ptr: p,
            len: (s1.len() + s2.len()) as u64,
        };
    }
}

/// VELO_ABI_V0_2: Exact UTF-8 substring search (`1` if `haystack` contains `needle`, else `0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_2_str_contains(
    hp: *const u8,
    hl: u64,
    np: *const u8,
    nl: u64,
) -> i32 {
    if nl == 0 {
        return 1;
    }
    if nl > hl || hp.is_null() || np.is_null() {
        return 0;
    }
    let hay = unsafe { slice::from_raw_parts(hp, hl as usize) };
    let needle = unsafe { slice::from_raw_parts(np, nl as usize) };
    if hay.windows(needle.len()).any(|w| w == needle) {
        1
    } else {
        0
    }
}

/// C-ABI generic Owned-Heap `Vec<T>` header (VELO_ABI_V0_2).
#[repr(C)]
#[derive(Debug)]
pub struct AbiVec {
    pub data: *mut u8,
    pub len: i64,
    pub cap: i64,
    pub elem_size: i64,
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_2_vec_new(elem_size: i64, init_cap: i64) -> *mut AbiVec {
    let esz = elem_size.max(1) as usize;
    let cap = init_cap.max(4) as usize;
    let byte_len = cap.checked_mul(esz).unwrap_or_else(|| trap_status(AbiStatus::Overflow));
    let v = region::alloc(std::mem::size_of::<AbiVec>()).cast::<AbiVec>();
    let data = region::alloc(byte_len);
    unsafe {
        v.write(AbiVec {
            data,
            len: 0,
            cap: cap as i64,
            elem_size: esz as i64,
        });
    }
    v
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_2_vec_len(v: *const AbiVec) -> i64 {
    unsafe { (*v).len }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_2_vec_push(v: *mut AbiVec, elem_ptr: *const u8) {
    let vec_ref = unsafe { &mut *v };
    let esz = vec_ref.elem_size as usize;
    if vec_ref.len >= vec_ref.cap {
        let new_cap = (vec_ref.cap as usize)
            .checked_mul(2)
            .unwrap_or_else(|| trap_status(AbiStatus::Overflow))
            .max(4);
        let new_bytes = new_cap
            .checked_mul(esz)
            .unwrap_or_else(|| trap_status(AbiStatus::Overflow));
        let old_bytes = (vec_ref.cap as usize) * esz;
        let used = (vec_ref.len as usize) * esz;
        vec_ref.data = unsafe { region::grow(vec_ref.data, old_bytes, used, new_bytes) };
        vec_ref.cap = new_cap as i64;
    }
    let dst = unsafe { vec_ref.data.add((vec_ref.len as usize) * esz) };
    unsafe {
        std::ptr::copy_nonoverlapping(elem_ptr, dst, esz);
    }
    vec_ref.len += 1;
}

/// Returns a pointer to element `idx`, trapping deterministically with `IndexOutOfBounds` (9).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_2_vec_elem_ptr(v: *const AbiVec, idx: i64) -> *mut u8 {
    let vec_ref = unsafe { &*v };
    if idx < 0 || idx >= vec_ref.len {
        trap_status(AbiStatus::IndexOutOfBounds);
    }
    unsafe { vec_ref.data.add((idx as usize) * (vec_ref.elem_size as usize)) }
}

/// Pops the last element, returning a pointer to it or `null` if the vector is empty.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_2_vec_pop_ptr(v: *mut AbiVec) -> *const u8 {
    let vec_ref = unsafe { &mut *v };
    if vec_ref.len <= 0 {
        return std::ptr::null();
    }
    vec_ref.len -= 1;
    unsafe { vec_ref.data.add((vec_ref.len as usize) * (vec_ref.elem_size as usize)) }
}

/// VELO_ABI_V0_3: Allocates a zeroed heap buffer for closure capture environments.
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_3_alloc(size: u64, align: u64) -> *mut u8 {
    let sz = (size as usize).max(1);
    let al = align as usize;
    debug_assert!(al <= 16);
    region::alloc(sz)
}

/// VELO_ABI_V0_3: Returns the backing contiguous data pointer of an `AbiVec`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_vec_data_ptr(v: *const AbiVec) -> *const u8 {
    unsafe { (*v).data as *const u8 }
}

/// VELO_ABI_V0_3: Validates `[start..end]` bounds against `len`, trapping `IndexOutOfBounds` (9).
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_3_slice_check_bounds(len: i64, start: i64, end: i64) {
    if start < 0 || end < start || end > len {
        trap_status(AbiStatus::IndexOutOfBounds);
    }
}

/// VELO_ABI_V0_3: Bounds-checked element pointer for immutable slices `&[T]`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_slice_elem_ptr(
    data: *const u8,
    len: i64,
    elem_size: i64,
    idx: i64,
) -> *const u8 {
    if idx < 0 || idx >= len {
        trap_status(AbiStatus::IndexOutOfBounds);
    }
    unsafe { data.add((idx as usize) * (elem_size as usize)) }
}

// ============================================================================
// VELO_ABI_V0_3: Deterministic String Ops, Safe Parsing & HashMap<K, V> (M14)
// ============================================================================

unsafe fn raw_bytes<'a>(ptr: *const u8, len: u64) -> &'a [u8] {
    if len == 0 || ptr.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, len as usize) }
    }
}

fn new_abi_str(text: &[u8]) -> AbiStr {
    let p = region::alloc(text.len());
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len()) };
    AbiStr {
        ptr: p,
        len: text.len() as u64,
    }
}

fn is_ascii_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_str_trim(p: *const u8, l: u64, out: *mut AbiStr) {
    let s = unsafe { raw_bytes(p, l) };
    let mut start = 0usize;
    let mut end = s.len();
    while start < end && is_ascii_ws(s[start]) {
        start += 1;
    }
    while end > start && is_ascii_ws(s[end - 1]) {
        end -= 1;
    }
    let slice_len = (end - start) as u64;
    let slice_ptr = if slice_len == 0 {
        p
    } else {
        unsafe { p.add(start) }
    };
    unsafe {
        *out = AbiStr {
            ptr: slice_ptr,
            len: slice_len,
        };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_str_starts_with(
    hp: *const u8,
    hl: u64,
    pp: *const u8,
    pl: u64,
) -> i32 {
    let hay = unsafe { raw_bytes(hp, hl) };
    let pre = unsafe { raw_bytes(pp, pl) };
    if hay.starts_with(pre) { 1 } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_str_ends_with(
    hp: *const u8,
    hl: u64,
    sp: *const u8,
    sl: u64,
) -> i32 {
    let hay = unsafe { raw_bytes(hp, hl) };
    let suf = unsafe { raw_bytes(sp, sl) };
    if hay.ends_with(suf) { 1 } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_str_to_upper(p: *const u8, l: u64, out: *mut AbiStr) {
    let s = unsafe { raw_bytes(p, l) };
    let buf: Vec<u8> = s.iter().map(|&b| b.to_ascii_uppercase()).collect();
    unsafe {
        *out = new_abi_str(&buf);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_str_to_lower(p: *const u8, l: u64, out: *mut AbiStr) {
    let s = unsafe { raw_bytes(p, l) };
    let buf: Vec<u8> = s.iter().map(|&b| b.to_ascii_lowercase()).collect();
    unsafe {
        *out = new_abi_str(&buf);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_str_split(
    hp: *const u8,
    hl: u64,
    sp: *const u8,
    sl: u64,
) -> *mut AbiVec {
    let hay = unsafe { raw_bytes(hp, hl) };
    let sep = unsafe { raw_bytes(sp, sl) };
    let vec_ptr = velo_abi_v0_2_vec_new(std::mem::size_of::<AbiStr>() as i64, 4);
    if sep.is_empty() {
        let item = AbiStr { ptr: hp, len: hl };
        unsafe {
            velo_abi_v0_2_vec_push(vec_ptr, (&item as *const AbiStr).cast::<u8>());
        }
        return vec_ptr;
    }
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i + sep.len() <= hay.len() {
        if &hay[i..i + sep.len()] == sep {
            let seg_len = (i - seg_start) as u64;
            let seg_ptr = if seg_len == 0 {
                hp
            } else {
                unsafe { hp.add(seg_start) }
            };
            let item = AbiStr {
                ptr: seg_ptr,
                len: seg_len,
            };
            unsafe {
                velo_abi_v0_2_vec_push(vec_ptr, (&item as *const AbiStr).cast::<u8>());
            }
            i += sep.len();
            seg_start = i;
        } else {
            i += 1;
        }
    }
    let tail_len = (hay.len() - seg_start) as u64;
    let tail_ptr = if tail_len == 0 {
        hp
    } else {
        unsafe { hp.add(seg_start) }
    };
    let tail = AbiStr {
        ptr: tail_ptr,
        len: tail_len,
    };
    unsafe {
        velo_abi_v0_2_vec_push(vec_ptr, (&tail as *const AbiStr).cast::<u8>());
    }
    vec_ptr
}

fn is_strict_decimal_syntax(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let mut i = 0usize;
    if matches!(bytes[0], b'+' | b'-') {
        i = 1;
    }
    if i >= bytes.len() {
        return false;
    }
    let mut int_digits = 0usize;
    let mut frac_digits = 0usize;
    let mut seen_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            if seen_dot {
                frac_digits += 1;
            } else {
                int_digits += 1;
            }
        } else if b == b'.' && !seen_dot {
            if int_digits == 0 {
                return false;
            }
            seen_dot = true;
        } else {
            return false;
        }
        i += 1;
    }
    int_digits > 0 && (!seen_dot || frac_digits > 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_dec_parse(
    p: *const u8,
    l: u64,
    out: *mut AbiDecimalResult,
) {
    let bytes = unsafe { raw_bytes(p, l) };
    if !is_strict_decimal_syntax(bytes) {
        write_dec_result(Err(DecimalError::InvalidFormat), out);
        return;
    }
    let Ok(s) = std::str::from_utf8(bytes) else {
        write_dec_result(Err(DecimalError::InvalidFormat), out);
        return;
    };
    write_dec_result(Decimal::parse_str(s), out);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_i64_parse(p: *const u8, l: u64, out: *mut AbiResult) {
    let bytes = unsafe { raw_bytes(p, l) };
    if bytes.is_empty() {
        unsafe {
            *out = AbiResult {
                tag: 1,
                status: AbiStatus::InvalidFormat as u32,
                payload: 0,
            };
        }
        return;
    }
    let mut i = 0usize;
    let neg = match bytes[0] {
        b'-' => {
            i = 1;
            true
        }
        b'+' => {
            i = 1;
            false
        }
        _ => false,
    };
    if i >= bytes.len() {
        unsafe {
            *out = AbiResult {
                tag: 1,
                status: AbiStatus::InvalidFormat as u32,
                payload: 0,
            };
        }
        return;
    }
    let limit: u64 = if neg {
        (i64::MAX as u64) + 1
    } else {
        i64::MAX as u64
    };
    let max_div10 = limit / 10;
    let max_rem10 = limit % 10;
    let mut acc: u64 = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !b.is_ascii_digit() {
            unsafe {
                *out = AbiResult {
                    tag: 1,
                    status: AbiStatus::InvalidFormat as u32,
                    payload: 0,
                };
            }
            return;
        }
        let d = (b - b'0') as u64;
        if acc > max_div10 || (acc == max_div10 && d > max_rem10) {
            unsafe {
                *out = AbiResult {
                    tag: 1,
                    status: AbiStatus::Overflow as u32,
                    payload: 0,
                };
            }
            return;
        }
        acc = acc * 10 + d;
        i += 1;
    }
    let signed_bits = if neg { 0u64.wrapping_sub(acc) } else { acc };
    unsafe {
        *out = AbiResult {
            tag: 0,
            status: 0,
            payload: signed_bits,
        };
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

unsafe fn hash_map_key(key_kind: i32, key_ptr: *const u8, key_size: usize) -> u64 {
    match key_kind {
        0 => {
            // String (`AbiStr`)
            let s = unsafe { *(key_ptr.cast::<AbiStr>()) };
            let bytes = unsafe { raw_bytes(s.ptr, s.len) };
            fnv1a_update(FNV_OFFSET, bytes)
        }
        1 => {
            // Any fixed-width integer (`Int8..Int64`, `UInt8..UInt64`, 1/2/4/8 LE bytes)
            let bytes = unsafe { slice::from_raw_parts(key_ptr, key_size) };
            fnv1a_update(FNV_OFFSET, bytes)
        }
        2 => {
            // Bool (i32)
            let v = unsafe { *(key_ptr.cast::<i32>()) };
            fnv1a_update(FNV_OFFSET, &[if v != 0 { 1u8 } else { 0u8 }])
        }
        3 => {
            // Decimal (`AbiDecimal`, canonical normalized value so 1.0 == 1.00)
            let d = unsafe { *(key_ptr.cast::<AbiDecimal>()) }.to_decimal();
            let (mut neg, mut mag, mut scale) = d.into_sign_magnitude();
            if mag == 0 {
                neg = false;
                scale = 0;
            } else {
                while scale > 0 && mag.is_multiple_of(10) {
                    mag /= 10;
                    scale -= 1;
                }
            }
            let h = fnv1a_update(FNV_OFFSET, &[if neg { 1u8 } else { 0u8 }, scale]);
            fnv1a_update(h, &mag.to_le_bytes())
        }
        _ => FNV_OFFSET,
    }
}

unsafe fn eq_map_key(key_kind: i32, a_ptr: *const u8, b_ptr: *const u8, key_size: usize) -> bool {
    match key_kind {
        0 => {
            let sa = unsafe { *(a_ptr.cast::<AbiStr>()) };
            let sb = unsafe { *(b_ptr.cast::<AbiStr>()) };
            let ba = unsafe { raw_bytes(sa.ptr, sa.len) };
            let bb = unsafe { raw_bytes(sb.ptr, sb.len) };
            ba == bb
        }
        1 => unsafe {
            slice::from_raw_parts(a_ptr, key_size) == slice::from_raw_parts(b_ptr, key_size)
        },
        2 => unsafe { (*(a_ptr.cast::<i32>()) != 0) == (*(b_ptr.cast::<i32>()) != 0) },
        3 => {
            let da = unsafe { *(a_ptr.cast::<AbiDecimal>()) }.to_decimal();
            let db = unsafe { *(b_ptr.cast::<AbiDecimal>()) }.to_decimal();
            da.cmp_exact(db) == std::cmp::Ordering::Equal
        }
        _ => false,
    }
}

#[derive(Debug)]
struct MapEntry {
    alive: bool,
    key: Vec<u8>,
    val: Vec<u8>,
}

/// Deterministic insertion-ordered open-addressing `HashMap<K, V>` (`VELO_ABI_V0_3`).
#[derive(Debug)]
pub struct AbiHashMap {
    key_kind: i32,
    key_size: usize,
    val_size: usize,
    buckets: Vec<i32>, // -1 = empty, -2 = tombstone, >= 0 = entry index
    entries: Vec<MapEntry>,
    live_count: usize,
    used_buckets: usize,
}

impl AbiHashMap {
    fn rehash(&mut self) {
        let mut new_entries = Vec::with_capacity(self.live_count);
        for e in self.entries.drain(..) {
            if e.alive {
                new_entries.push(e);
            }
        }
        self.entries = new_entries;
        let new_cap = if self.live_count * 2 >= self.buckets.len() {
            (self.buckets.len() * 2).max(8)
        } else {
            self.buckets.len().max(8)
        };
        self.buckets = vec![-1; new_cap];
        self.used_buckets = 0;
        let mask = new_cap - 1;
        for (idx, e) in self.entries.iter().enumerate() {
            let h = unsafe { hash_map_key(self.key_kind, e.key.as_ptr(), self.key_size) };
            let mut slot = (h as usize) & mask;
            while self.buckets[slot] >= 0 {
                slot = (slot + 1) & mask;
            }
            self.buckets[slot] = idx as i32;
            self.used_buckets += 1;
        }
    }

    unsafe fn find_slot(&self, key_ptr: *const u8) -> Option<(usize, usize)> {
        let h = unsafe { hash_map_key(self.key_kind, key_ptr, self.key_size) };
        let mask = self.buckets.len() - 1;
        let mut slot = (h as usize) & mask;
        loop {
            let state = self.buckets[slot];
            if state == -1 {
                return None;
            }
            if state >= 0 {
                let eidx = state as usize;
                let entry = &self.entries[eidx];
                if entry.alive
                    && unsafe {
                        eq_map_key(self.key_kind, entry.key.as_ptr(), key_ptr, self.key_size)
                    }
                {
                    return Some((slot, eidx));
                }
            }
            slot = (slot + 1) & mask;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_3_map_new(
    key_kind: i32,
    key_size: i64,
    val_size: i64,
) -> *mut AbiHashMap {
    Box::into_raw(Box::new(AbiHashMap {
        key_kind,
        key_size: key_size.max(1) as usize,
        val_size: val_size.max(1) as usize,
        buckets: vec![-1; 8],
        entries: Vec::new(),
        live_count: 0,
        used_buckets: 0,
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_map_len(m: *const AbiHashMap) -> i64 {
    unsafe { (*m).live_count as i64 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_map_insert(
    m: *mut AbiHashMap,
    key_ptr: *const u8,
    val_ptr: *const u8,
) {
    let map = unsafe { &mut *m };
    if (map.used_buckets + 1) * 10 >= map.buckets.len() * 7 {
        map.rehash();
    }
    let h = unsafe { hash_map_key(map.key_kind, key_ptr, map.key_size) };
    let mask = map.buckets.len() - 1;
    let mut slot = (h as usize) & mask;
    let mut first_tomb: Option<usize> = None;
    loop {
        let state = map.buckets[slot];
        if state == -1 {
            let target_slot = first_tomb.unwrap_or(slot);
            if first_tomb.is_none() {
                map.used_buckets += 1;
            }
            let eidx = map.entries.len();
            let kbytes = unsafe { slice::from_raw_parts(key_ptr, map.key_size) }.to_vec();
            let vbytes = unsafe { slice::from_raw_parts(val_ptr, map.val_size) }.to_vec();
            map.entries.push(MapEntry {
                alive: true,
                key: kbytes,
                val: vbytes,
            });
            map.buckets[target_slot] = eidx as i32;
            map.live_count += 1;
            return;
        }
        if state == -2 {
            if first_tomb.is_none() {
                first_tomb = Some(slot);
            }
        } else {
            let eidx = state as usize;
            if map.entries[eidx].alive
                && unsafe {
                    eq_map_key(
                        map.key_kind,
                        map.entries[eidx].key.as_ptr(),
                        key_ptr,
                        map.key_size,
                    )
                }
            {
                let vbytes = unsafe { slice::from_raw_parts(val_ptr, map.val_size) };
                map.entries[eidx].val.copy_from_slice(vbytes);
                return;
            }
        }
        slot = (slot + 1) & mask;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_map_get_ptr(
    m: *const AbiHashMap,
    key_ptr: *const u8,
) -> *const u8 {
    let map = unsafe { &*m };
    if let Some((_, eidx)) = unsafe { map.find_slot(key_ptr) } {
        map.entries[eidx].val.as_ptr()
    } else {
        std::ptr::null()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_map_contains(
    m: *const AbiHashMap,
    key_ptr: *const u8,
) -> i32 {
    let map = unsafe { &*m };
    if unsafe { map.find_slot(key_ptr) }.is_some() {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_map_remove_ptr(
    m: *mut AbiHashMap,
    key_ptr: *const u8,
) -> *const u8 {
    let map = unsafe { &mut *m };
    if let Some((slot, eidx)) = unsafe { map.find_slot(key_ptr) } {
        map.entries[eidx].alive = false;
        map.buckets[slot] = -2;
        map.live_count -= 1;
        map.entries[eidx].val.as_ptr()
    } else {
        std::ptr::null()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_map_keys(m: *const AbiHashMap) -> *mut AbiVec {
    let map = unsafe { &*m };
    let vec_ptr = velo_abi_v0_2_vec_new(map.key_size as i64, map.live_count.max(4) as i64);
    for e in &map.entries {
        if e.alive {
            unsafe {
                velo_abi_v0_2_vec_push(vec_ptr, e.key.as_ptr());
            }
        }
    }
    vec_ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_map_values(m: *const AbiHashMap) -> *mut AbiVec {
    let map = unsafe { &*m };
    let vec_ptr = velo_abi_v0_2_vec_new(map.val_size as i64, map.live_count.max(4) as i64);
    for e in &map.entries {
        if e.alive {
            unsafe {
                velo_abi_v0_2_vec_push(vec_ptr, e.val.as_ptr());
            }
        }
    }
    vec_ptr
}

// ============================================================================
// VELO_ABI_V0_4: Fixed-Width Unsigned Print & UTF-8 / Bytes Primitives (M17)
// ============================================================================

/// Prints an unsigned 64-bit integer followed by `\n` to stdout (`VELO_ABI_V0_4`).
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_4_print_u64(v: u64) {
    let mut buf = [0u8; 24];
    let i = fmt_u64(v, &mut buf);
    out_line(unsafe { core::slice::from_raw_parts(buf.as_ptr().add(i), 24 - i) });
}

/// `.to_string()` of a signed integer (`VELO_ABI_V0_9`): the text `print` writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_9_i64_to_str(v: i64, out: *mut AbiStr) {
    unsafe { *out = with_i64(v, new_abi_str) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_9_u64_to_str(v: u64, out: *mut AbiStr) {
    let mut buf = [0u8; 24];
    let i = fmt_u64(v, &mut buf);
    let text = unsafe { core::slice::from_raw_parts(buf.as_ptr().add(i), 24 - i) };
    unsafe { *out = new_abi_str(text) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_9_dec_to_str(dec: *const AbiDecimal, out: *mut AbiStr) {
    unsafe { *out = with_dec(&*dec, new_abi_str) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_9_bool_to_str(v: i32, out: *mut AbiStr) {
    let s: &'static [u8] = if v != 0 { b"true" } else { b"false" };
    unsafe { *out = AbiStr { ptr: s.as_ptr(), len: s.len() as u64 } };
}

/// Copies a string's exact UTF-8 bytes into a newly allocated `Bytes` (`Vec<UInt8>`, `elem_size = 1`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_str_as_bytes(p: *const u8, l: u64) -> *mut AbiVec {
    let bytes = unsafe { raw_bytes(p, l) };
    let cap = (bytes.len().max(4)) as i64;
    let vec_ptr = velo_abi_v0_2_vec_new(1, cap);
    if !bytes.is_empty() {
        let vec_ref = unsafe { &mut *vec_ptr };
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), vec_ref.data, bytes.len());
        }
        vec_ref.len = bytes.len() as i64;
    }
    vec_ptr
}

/// Validates RFC 3629 UTF-8 bytes from a `Vec<UInt8>` and writes an owned `AbiStr`.
/// Returns `AbiStatus::Ok (0)` on valid UTF-8 or `AbiStatus::InvalidUtf8 (17)` otherwise.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_str_from_utf8(
    v: *const AbiVec,
    out_str: *mut AbiStr,
) -> u32 {
    let vec_ref = unsafe { &*v };
    let len = vec_ref.len.max(0) as usize;
    let bytes = if len == 0 || vec_ref.data.is_null() {
        &[][..]
    } else {
        unsafe { slice::from_raw_parts(vec_ref.data, len) }
    };
    match std::str::from_utf8(bytes) {
        Ok(_) => {
            let owned = new_abi_str(bytes);
            unsafe {
                *out_str = owned;
            }
            AbiStatus::Ok as u32
        }
        Err(_) => {
            unsafe {
                *out_str = AbiStr {
                    ptr: std::ptr::null(),
                    len: 0,
                };
            }
            AbiStatus::InvalidUtf8 as u32
        }
    }
}

/// O(1) bounds-checked byte lookup on `String` (`s.byte_at(idx) -> Option<UInt8>`).
/// Returns `1` and writes `*out_byte` if in bounds; returns `0` (`None`) otherwise.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_str_byte_at(
    p: *const u8,
    l: u64,
    idx: i64,
    out_byte: *mut u8,
) -> i32 {
    if idx < 0 || (idx as u64) >= l {
        return 0;
    }
    let bytes = unsafe { raw_bytes(p, l) };
    unsafe {
        *out_byte = bytes[idx as usize];
    }
    1
}

// ============================================================================
// VELO_ABI_V0_4: Real OS I/O, Env, Process & OS CSPRNG under Default Deny (M19)
// ============================================================================

const MAX_RANDOM_BYTES: usize = 64 * 1024 * 1024;

fn sandbox_active() -> bool {
    std::env::var_os("__VELO_SANDBOX").as_deref() == Some(OsStr::new("1"))
}

fn map_io_err(err: &io::Error) -> AbiStatus {
    match err.kind() {
        io::ErrorKind::NotFound => AbiStatus::NotFound,
        io::ErrorKind::PermissionDenied => AbiStatus::PermissionDenied,
        _ => AbiStatus::IoError,
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn canonicalize_with_tail(abs: &Path) -> Result<PathBuf, AbiStatus> {
    let norm = normalize_lexical(abs);
    if let Ok(c) = fs::canonicalize(&norm) {
        return Ok(c);
    }
    let mut cur = norm.as_path();
    let mut tail = Vec::new();
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        match cur.parent() {
            Some(p) => {
                cur = p;
                if let Ok(mut base) = fs::canonicalize(cur) {
                    for seg in tail.into_iter().rev() {
                        base.push(seg);
                    }
                    return Ok(base);
                }
            }
            None => break,
        }
    }
    Err(AbiStatus::PermissionDenied)
}

fn check_fs_path(raw: &str) -> Result<PathBuf, AbiStatus> {
    if raw.is_empty() || raw.as_bytes().contains(&0) {
        return Err(AbiStatus::IoError);
    }
    let p = Path::new(raw);
    if !sandbox_active() {
        return Ok(p.to_path_buf());
    }
    let Some(allow_raw) = std::env::var_os("__VELO_ALLOW_FS") else {
        return Err(AbiStatus::PermissionDenied);
    };
    let allow_str = allow_raw.to_string_lossy();
    let mut allowed_dirs: Vec<PathBuf> = Vec::new();
    for entry in allow_str.split('\x1f') {
        if !entry.is_empty()
            && let Ok(c) = fs::canonicalize(entry)
        {
            allowed_dirs.push(c);
        }
    }
    if allowed_dirs.is_empty() {
        return Err(AbiStatus::PermissionDenied);
    }
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        let cwd = std::env::current_dir().map_err(|_| AbiStatus::IoError)?;
        cwd.join(p)
    };
    let resolved = canonicalize_with_tail(&abs)?;
    if allowed_dirs.iter().any(|dir| resolved.starts_with(dir)) {
        Ok(resolved)
    } else {
        Err(AbiStatus::PermissionDenied)
    }
}

fn check_env_sandbox() -> Result<(), AbiStatus> {
    if sandbox_active()
        && std::env::var_os("__VELO_ALLOW_ENV").as_deref() != Some(OsStr::new("1"))
    {
        return Err(AbiStatus::PermissionDenied);
    }
    Ok(())
}

fn check_random_sandbox() -> Result<(), AbiStatus> {
    if sandbox_active()
        && std::env::var_os("__VELO_ALLOW_RANDOM").as_deref() != Some(OsStr::new("1"))
    {
        return Err(AbiStatus::PermissionDenied);
    }
    Ok(())
}

fn bytes_to_abi_vec(data: &[u8]) -> *mut AbiVec {
    let cap = (data.len().max(4)) as i64;
    let vec_ptr = velo_abi_v0_2_vec_new(1, cap);
    if !data.is_empty() {
        let vec_ref = unsafe { &mut *vec_ptr };
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), vec_ref.data, data.len());
        }
        vec_ref.len = data.len() as i64;
    }
    vec_ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_fs_read_bytes(
    p: *const u8,
    l: u64,
    out_vec: *mut *mut AbiVec,
) -> u32 {
    let raw = unsafe { raw_bytes(p, l) };
    let Ok(path_str) = std::str::from_utf8(raw) else {
        unsafe {
            *out_vec = std::ptr::null_mut();
        }
        return AbiStatus::InvalidUtf8 as u32;
    };
    let path = match check_fs_path(path_str) {
        Ok(p) => p,
        Err(st) => {
            unsafe {
                *out_vec = std::ptr::null_mut();
            }
            return st as u32;
        }
    };
    match fs::read(&path) {
        Ok(bytes) => {
            unsafe {
                *out_vec = bytes_to_abi_vec(&bytes);
            }
            AbiStatus::Ok as u32
        }
        Err(e) => {
            unsafe {
                *out_vec = std::ptr::null_mut();
            }
            map_io_err(&e) as u32
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_fs_write_bytes(
    pp: *const u8,
    pl: u64,
    dp: *const u8,
    dl: i64,
) -> u32 {
    let raw_path = unsafe { raw_bytes(pp, pl) };
    let Ok(path_str) = std::str::from_utf8(raw_path) else {
        return AbiStatus::InvalidUtf8 as u32;
    };
    let path = match check_fs_path(path_str) {
        Ok(p) => p,
        Err(st) => return st as u32,
    };
    let data = if dl <= 0 || dp.is_null() {
        &[][..]
    } else {
        unsafe { slice::from_raw_parts(dp, dl as usize) }
    };
    match fs::write(&path, data) {
        Ok(()) => AbiStatus::Ok as u32,
        Err(e) => map_io_err(&e) as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_fs_exists(
    p: *const u8,
    l: u64,
    out_bool: *mut i32,
) -> u32 {
    let raw = unsafe { raw_bytes(p, l) };
    let Ok(path_str) = std::str::from_utf8(raw) else {
        unsafe {
            *out_bool = 0;
        }
        return AbiStatus::InvalidUtf8 as u32;
    };
    let path = match check_fs_path(path_str) {
        Ok(p) => p,
        Err(st) => {
            unsafe {
                *out_bool = 0;
            }
            return st as u32;
        }
    };
    match fs::metadata(&path) {
        Ok(_) => {
            unsafe {
                *out_bool = 1;
            }
            AbiStatus::Ok as u32
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            unsafe {
                *out_bool = 0;
            }
            AbiStatus::Ok as u32
        }
        Err(e) => {
            unsafe {
                *out_bool = 0;
            }
            map_io_err(&e) as u32
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_io_eprint_str(p: *const u8, l: u64) {
    let bytes = unsafe { raw_bytes(p, l) };
    let mut stderr = io::stderr().lock();
    let _ = stderr.write_all(bytes);
    let _ = stderr.write_all(b"\n");
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_io_read_line_bytes(out_vec: *mut *mut AbiVec) -> u32 {
    let mut stdin = io::stdin().lock();
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stdin.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    break;
                }
                buf.push(byte[0]);
            }
            Err(e) => {
                unsafe {
                    *out_vec = std::ptr::null_mut();
                }
                return map_io_err(&e) as u32;
            }
        }
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    unsafe {
        *out_vec = bytes_to_abi_vec(&buf);
    }
    AbiStatus::Ok as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_env_args(out_vec: *mut *mut AbiVec) -> u32 {
    if let Err(st) = check_env_sandbox() {
        unsafe {
            *out_vec = std::ptr::null_mut();
        }
        return st as u32;
    }
    let vec_ptr = velo_abi_v0_2_vec_new(std::mem::size_of::<AbiStr>() as i64, 4);
    for arg in std::env::args_os().skip(1) {
        let Some(s) = arg.to_str() else {
            unsafe {
                *out_vec = std::ptr::null_mut();
            }
            return AbiStatus::InvalidUtf8 as u32;
        };
        let abi_s = new_abi_str(s.as_bytes());
        unsafe {
            velo_abi_v0_2_vec_push(vec_ptr, (&abi_s as *const AbiStr).cast::<u8>());
        }
    }
    unsafe {
        *out_vec = vec_ptr;
    }
    AbiStatus::Ok as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_env_var(
    p: *const u8,
    l: u64,
    out_str: *mut AbiStr,
) -> u32 {
    if let Err(st) = check_env_sandbox() {
        unsafe {
            *out_str = AbiStr {
                ptr: std::ptr::null(),
                len: 0,
            };
        }
        return st as u32;
    }
    let raw = unsafe { raw_bytes(p, l) };
    let Ok(name) = std::str::from_utf8(raw) else {
        unsafe {
            *out_str = AbiStr {
                ptr: std::ptr::null(),
                len: 0,
            };
        }
        return AbiStatus::InvalidUtf8 as u32;
    };
    if name.starts_with("__VELO_") {
        unsafe {
            *out_str = AbiStr {
                ptr: std::ptr::null(),
                len: 0,
            };
        }
        return AbiStatus::NotFound as u32;
    }
    match std::env::var(name) {
        Ok(val) => {
            unsafe {
                *out_str = new_abi_str(val.as_bytes());
            }
            AbiStatus::Ok as u32
        }
        Err(std::env::VarError::NotPresent) => {
            unsafe {
                *out_str = AbiStr {
                    ptr: std::ptr::null(),
                    len: 0,
                };
            }
            AbiStatus::NotFound as u32
        }
        Err(std::env::VarError::NotUnicode(_)) => {
            unsafe {
                *out_str = AbiStr {
                    ptr: std::ptr::null(),
                    len: 0,
                };
            }
            AbiStatus::InvalidUtf8 as u32
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_4_process_exit(code: i32) -> ! {
    process::exit(code);
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
fn fill_os_random(buf: &mut [u8]) -> Result<(), AbiStatus> {
    unsafe extern "C" {
        fn arc4random_buf(buf: *mut u8, nbytes: usize);
    }
    if !buf.is_empty() {
        unsafe {
            arc4random_buf(buf.as_mut_ptr(), buf.len());
        }
    }
    Ok(())
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
)))]
fn fill_os_random(buf: &mut [u8]) -> Result<(), AbiStatus> {
    if buf.is_empty() {
        return Ok(());
    }
    let mut f = fs::File::open("/dev/urandom").map_err(|e| map_io_err(&e))?;
    f.read_exact(buf).map_err(|e| map_io_err(&e))
}

static MOCK_RNG_STATE: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn try_fill_mock_random(buf: &mut [u8]) -> bool {
    if !sandbox_active() {
        return false;
    }
    let Ok(seed_str) = std::env::var("__VELO_MOCK_RANDOM_SEED") else {
        return false;
    };
    let Ok(seed) = seed_str.parse::<u64>() else {
        return false;
    };
    let mut guard = MOCK_RNG_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert(seed);
    let mut off = 0usize;
    while off < buf.len() {
        let word = splitmix64_next(state);
        let bytes = word.to_le_bytes();
        let take = (buf.len() - off).min(8);
        buf[off..off + take].copy_from_slice(&bytes[..take]);
        off += take;
    }
    true
}

/// Milliseconds since 1970-01-01T00:00Z (`VELO_ABI_V0_9`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_9_clock_now_ms(out: *mut i64) -> u32 {
    if sandbox_active()
        && std::env::var_os("__VELO_ALLOW_CLOCK").as_deref() != Some(OsStr::new("1"))
    {
        return AbiStatus::PermissionDenied as u32;
    }
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => {
            unsafe { *out = d.as_millis() as i64 };
            AbiStatus::Ok as u32
        }
        Err(_) => AbiStatus::IoError as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_crypto_random_bytes(
    len: i64,
    out_vec: *mut *mut AbiVec,
) -> u32 {
    if len < 0 || (len as usize) > MAX_RANDOM_BYTES {
        unsafe {
            *out_vec = std::ptr::null_mut();
        }
        return AbiStatus::InvalidFormat as u32;
    }
    if let Err(st) = check_random_sandbox() {
        unsafe {
            *out_vec = std::ptr::null_mut();
        }
        return st as u32;
    }
    let n = len as usize;
    let mut buf = vec![0u8; n];
    if !try_fill_mock_random(&mut buf)
        && let Err(st) = fill_os_random(&mut buf)
    {
        unsafe {
            *out_vec = std::ptr::null_mut();
        }
        return st as u32;
    }
    unsafe {
        *out_vec = bytes_to_abi_vec(&buf);
    }
    AbiStatus::Ok as u32
}

// ============================================================================
// VELO_ABI_V0_4: Deterministic Arena & Cryptographic Zeroize / Constant-Time (M20)
// ============================================================================

/// Volatile byte-by-byte zeroization with full compiler fence so LLVM `-O1`/`-O2`
/// cannot dead-store-eliminate secret buffer erasure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_crypto_zeroize(ptr: *mut u8, len: i64) {
    if ptr.is_null() || len <= 0 {
        return;
    }
    let n = len as usize;
    for i in 0..n {
        unsafe {
            std::ptr::write_volatile(ptr.add(i), 0u8);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Constant-time byte-slice equality (accumulates XOR diff over every byte without early exit).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_crypto_ct_eq(
    ap: *const u8,
    al: i64,
    bp: *const u8,
    bl: i64,
) -> i32 {
    if al != bl || al < 0 {
        return 0;
    }
    let n = al as usize;
    if n == 0 {
        return 1;
    }
    let mut diff: u8 = 0;
    for i in 0..n {
        let x = unsafe { *ap.add(i) };
        let y = unsafe { *bp.add(i) };
        diff |= std::hint::black_box(x ^ y);
    }
    let d = std::hint::black_box(diff as u32);
    (((d | d.wrapping_neg()) >> 31) ^ 1) as i32
}

/// Branchless constant-time integer selection: returns `a` if `choice != 0`, else `b`.
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_4_crypto_ct_select_u64(choice: i32, a: u64, b: u64) -> u64 {
    let c = std::hint::black_box(u64::from(choice != 0));
    let mask = 0u64.wrapping_sub(c);
    (a & mask) | (b & !mask)
}

#[repr(C)]
#[derive(Debug)]
pub struct AbiArena {
    pub data: *mut u8,
    pub cap: i64,
    pub used: i64,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_arena_new(
    cap: i64,
    out_arena: *mut *mut AbiArena,
) -> u32 {
    if cap < 0 || (cap as usize) > MAX_RANDOM_BYTES {
        unsafe {
            *out_arena = std::ptr::null_mut();
        }
        return AbiStatus::InvalidFormat as u32;
    }
    let alloc_len = (cap as usize).max(1);
    let data = velo_abi_v0_3_alloc(alloc_len as u64, 16);
    let arena = Box::into_raw(Box::new(AbiArena { data, cap, used: 0 }));
    unsafe {
        *out_arena = arena;
    }
    AbiStatus::Ok as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_arena_cap(a: *const AbiArena) -> i64 {
    unsafe { (*a).cap }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_arena_used(a: *const AbiArena) -> i64 {
    unsafe { (*a).used }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_arena_reset(a: *mut AbiArena, zeroize: i32) {
    let arena = unsafe { &mut *a };
    if zeroize != 0 && arena.used > 0 {
        unsafe {
            velo_abi_v0_4_crypto_zeroize(arena.data, arena.used);
        }
    }
    arena.used = 0;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_arena_alloc(
    a: *mut AbiArena,
    size: i64,
    align: i64,
    out_ptr: *mut *mut u8,
) -> u32 {
    if size < 0 || align <= 0 || (align & (align - 1)) != 0 {
        unsafe {
            *out_ptr = std::ptr::null_mut();
        }
        return AbiStatus::InvalidFormat as u32;
    }
    let arena = unsafe { &mut *a };
    let used = arena.used as u64;
    let cap = arena.cap as u64;
    let mask = (align as u64) - 1;
    let Some(sum) = used.checked_add(mask) else {
        unsafe {
            *out_ptr = std::ptr::null_mut();
        }
        return AbiStatus::OutOfMemory as u32;
    };
    let aligned = sum & !mask;
    let Some(end) = aligned.checked_add(size as u64) else {
        unsafe {
            *out_ptr = std::ptr::null_mut();
        }
        return AbiStatus::OutOfMemory as u32;
    };
    if end > cap {
        unsafe {
            *out_ptr = std::ptr::null_mut();
        }
        return AbiStatus::OutOfMemory as u32;
    }
    arena.used = end as i64;
    let ptr = unsafe { arena.data.add(aligned as usize) };
    if size > 0 {
        unsafe {
            velo_abi_v0_4_crypto_zeroize(ptr, size);
        }
    }
    unsafe {
        *out_ptr = ptr;
    }
    AbiStatus::Ok as u32
}

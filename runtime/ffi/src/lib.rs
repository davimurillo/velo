//! Versioned C-ABI Native Runtime Bridge (`VELO_ABI_V0_1`) for LLVM native binaries.
//!
//! Wraps the `#![no_std]` `velo-rt-decimal` engine directly so native binaries produced by
//! the LLVM backend execute the exact same base-10 arithmetic as the compiler constant folder.

#![allow(clippy::missing_safety_doc)]

use std::io::{self, Write};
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
    let _ = writeln!(io::stderr(), "VELO runtime error: status {}", status as i32);
    process::exit(status as i32);
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_version() -> u32 {
    VELO_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_trap(status: i32) -> ! {
    let _ = writeln!(io::stderr(), "VELO runtime error: status {status}");
    process::exit(status);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_print_str(ptr: *const u8, len: u64) {
    if ptr.is_null() {
        println!();
        return;
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len as usize) };
    let mut out = io::stdout().lock();
    let _ = out.write_all(bytes);
    let _ = out.write_all(b"\n");
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_print_i64(val: i64) {
    println!("{val}");
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_1_print_bool(val: i32) {
    if val != 0 {
        println!("true");
    } else {
        println!("false");
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_print_dec(dec: *const AbiDecimal) {
    let d = unsafe { (*dec).to_decimal() };
    println!("{d}");
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_1_assert_fail(ptr: *const u8, len: u64) -> ! {
    if !ptr.is_null() && len > 0 {
        let bytes = unsafe { slice::from_raw_parts(ptr, len as usize) };
        let mut err = io::stderr().lock();
        let _ = err.write_all(bytes);
        let _ = err.write_all(b"\n");
    }
    trap_status(AbiStatus::AssertionFailed);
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

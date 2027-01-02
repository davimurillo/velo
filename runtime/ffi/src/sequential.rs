//! Systems without regions make every call of a batch on the main thread (VELO-SPEC-049).

use std::ptr::null_mut;

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_batch_start(
    _site: *mut u8,
    _n: i64,
    _stride: i64,
    _tasks: i32,
    _body: *const u8,
    _safe: *const u8,
    _ctx: *const u8,
) -> *mut u8 {
    null_mut()
}

/// Never called, because there is no batch.
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_batch_get(_batch: *const u8, _i: i64, _range: *mut u8) -> *const u8 {
    null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_batch_end(_batch: *mut u8) {}

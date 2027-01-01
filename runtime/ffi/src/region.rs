//! Memory region of a native program (VELO-SPEC-048).
//!
//! Everything a program allocates goes one after another in a single reserved address range, so
//! that the code of a loop or of a call can release what it no longer needs by lowering the top.
//! Released memory is cleared: allocations are always zeroed and no old data is left behind.
//! Unoptimized builds fill it with `0xA5` instead, so that using released memory shows.
//!
//! The region has no locks. Only `main` enables it, in programs that export no C functions; until
//! then, and if the system gives no address space, every allocation is a separate one that lives
//! until the program ends, and nothing is released.

use crate::{AbiStatus, trap_status};
use std::ptr::{copy_nonoverlapping, null_mut};

/// Every block starts at a multiple of this, and so does the top.
const ALIGN: usize = 16;
#[cfg(target_pointer_width = "64")]
const MAX_RESERVE: usize = 1 << 36;
#[cfg(not(target_pointer_width = "64"))]
const MAX_RESERVE: usize = 1 << 30;
const MIN_RESERVE: usize = 1 << 20;

#[unsafe(no_mangle)]
pub static mut velo_region_base: *mut u8 = null_mut();
#[unsafe(no_mangle)]
pub static mut velo_region_top: *mut u8 = null_mut();
static mut REGION_END: *mut u8 = null_mut();

/// Reserves the address range. Memory is only used as it is touched.
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_region_init() {
    #[cfg(unix)]
    unsafe {
        if !velo_region_base.is_null() {
            return;
        }
        let mut size = MAX_RESERVE;
        while size >= MIN_RESERVE {
            if let Some(base) = reserve(size) {
                velo_region_base = base;
                velo_region_top = base;
                REGION_END = base.add(size);
                return;
            }
            size /= 2;
        }
    }
}

#[cfg(unix)]
unsafe fn reserve(size: usize) -> Option<*mut u8> {
    use core::ffi::c_void;
    unsafe extern "C" {
        fn mmap(a: *mut c_void, n: usize, prot: i32, flags: i32, fd: i32, off: isize) -> *mut c_void;
    }
    const READ_WRITE: i32 = 1 | 2;
    // MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const FLAGS: i32 = 0x2 | 0x20 | 0x4000;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const FLAGS: i32 = 0x2 | 0x1000 | 0x40;
    let p = unsafe { mmap(null_mut(), size, READ_WRITE, FLAGS, -1, 0) };
    (p as isize != -1).then_some(p.cast())
}

fn round(size: usize) -> usize {
    size.checked_add(ALIGN - 1).unwrap_or_else(|| trap_status(AbiStatus::Overflow)) & !(ALIGN - 1)
}

/// Takes `size` bytes (already rounded) from the region.
#[inline(always)]
unsafe fn bump(size: usize) -> Option<*mut u8> {
    unsafe {
        let p = velo_region_top;
        if size > REGION_END as usize - p as usize {
            return None;
        }
        velo_region_top = p.add(size);
        Some(p)
    }
}

/// Allocates zeroed memory.
#[inline]
pub(crate) fn alloc(size: usize) -> *mut u8 {
    let size = round(size.max(1));
    match unsafe { bump(size) } {
        Some(p) => {
            #[cfg(debug_assertions)]
            unsafe {
                p.write_bytes(0, size);
            }
            p
        }
        None => alloc_apart(size),
    }
}

/// An allocation outside the region: it is never moved nor released.
#[cold]
fn alloc_apart(size: usize) -> *mut u8 {
    let p = match std::alloc::Layout::from_size_align(size.max(ALIGN), ALIGN) {
        Ok(layout) => unsafe { std::alloc::alloc_zeroed(layout) },
        Err(_) => null_mut(),
    };
    if p.is_null() {
        trap_status(AbiStatus::Overflow);
    }
    p
}

/// Grows a block to `new` bytes, in place when nothing was allocated after it.
pub(crate) unsafe fn grow(p: *mut u8, old: usize, used: usize, new: usize) -> *mut u8 {
    unsafe {
        let (old, size) = (round(old), round(new));
        if p >= velo_region_base
            && p < velo_region_top
            && p.add(old) == velo_region_top
            && let Some(q) = bump(size - old)
        {
            #[cfg(debug_assertions)]
            q.write_bytes(0, size - old);
            #[cfg(not(debug_assertions))]
            let _ = q;
            return p;
        }
        let q = alloc(new);
        copy_nonoverlapping(p, q, used);
        q
    }
}

/// Copies `used` bytes to a new block of `size` on top of the region, for a value that survives.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_region_clone(p: *const u8, used: u64, size: u64) -> *mut u8 {
    unsafe {
        let Some(q) = bump(round(size as usize)) else { trap_status(AbiStatus::Overflow) };
        copy_nonoverlapping(p, q, used as usize);
        q
    }
}

/// Ends a release: moves `[from, top)` down to `mark` and clears what follows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_region_slide(mark: *mut u8, from: *mut u8) {
    unsafe {
        let top = velo_region_top;
        let size = top as usize - from as usize;
        core::ptr::copy(from, mark, size);
        let new_top = mark.add(size);
        let released = top as usize - new_top as usize;
        new_top.write_bytes(if cfg!(debug_assertions) { 0xA5 } else { 0 }, released);
        velo_region_top = new_top;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// One test, because the region is global.
    #[test]
    fn region_grows_in_place_and_releases() {
        unsafe {
            let apart = alloc(8);
            velo_abi_v0_10_region_init();
            assert!(!velo_region_base.is_null());
            assert!(apart < velo_region_base || apart >= REGION_END);

            let a = alloc(10);
            assert_eq!(a as usize % ALIGN, 0);
            a.write_bytes(7, 10);
            assert_eq!(grow(a, 10, 10, 100), a);
            let mark = alloc(0);
            let b = grow(a, 100, 10, 200);
            assert_ne!(b, a);
            assert_eq!(std::slice::from_raw_parts(b, 10), [7; 10]);
            assert!(std::slice::from_raw_parts(b.add(10), 190).iter().all(|x| *x == 0));

            let from = velo_region_top;
            let kept = velo_abi_v0_10_region_clone(b, 10, 32);
            assert_eq!(kept, from);
            velo_abi_v0_10_region_slide(mark, from);
            let top = velo_region_top;
            assert_eq!(top, mark.add(32));
            assert_eq!(std::slice::from_raw_parts(mark, 10), [7; 10]);
            assert!(std::slice::from_raw_parts(alloc(500), 500).iter().all(|x| *x == 0));
        }
    }
}

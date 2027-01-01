//! Memory region of a native program (VELO-SPEC-048).
//!
//! Everything a program allocates goes one after another in a single reserved address range, so
//! that the code of a loop or of a call can release what it no longer needs by lowering the top.
//! Released memory is cleared: allocations are always zeroed and no old data is left behind.
//! Unoptimized builds fill it with `0xA5` instead, so that using released memory shows.
//!
//! Each thread has its own region, so there are no locks. Only `main` enables them, in programs
//! that export no C functions; until then, and if the system gives no address space, every
//! allocation is a separate one that lives until the program ends, and nothing is released.

use crate::{AbiStatus, trap_status};
use std::cell::Cell;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};

/// Every block starts at a multiple of this, and so does the top.
const ALIGN: usize = 16;
#[cfg(target_pointer_width = "64")]
const MAX_RESERVE: usize = 1 << 36;
#[cfg(not(target_pointer_width = "64"))]
const MAX_RESERVE: usize = 1 << 30;
const MIN_RESERVE: usize = 1 << 20;

/// The region of one thread. Native code reads `base` and `top`.
#[repr(C)]
#[derive(Debug)]
pub struct Region {
    pub base: *mut u8,
    pub top: *mut u8,
    end: *mut u8,
    /// Like `end`, but null if the region has to be looked up (see `velo_region_main`).
    limit: *mut u8,
}

const EMPTY: Region =
    Region { base: null_mut(), top: null_mut(), end: null_mut(), limit: null_mut() };

/// The region of the main thread. The code of a program that never starts threads uses it directly.
///
/// Its `limit` becomes null before the first thread starts, and never changes again. Every function
/// reads it first: while it is not null there is only one thread and no need to ask which one.
#[unsafe(no_mangle)]
pub static mut velo_region_main: Region = EMPTY;

/// What a worker does when its call traps. Only set if there are threads, so that a program
/// without them does not include their code; atomic, or the optimizer would call it directly.
static ON_TRAP: AtomicPtr<()> = AtomicPtr::new(null_mut());

thread_local! {
    /// Null in the main thread.
    static REGION: Cell<*mut Region> = const { Cell::new(null_mut()) };
}

/// The region of the current thread; the address never changes during the life of the thread.
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_region() -> *mut Region {
    only().unwrap_or_else(of_thread)
}

/// The region, if there is only one thread.
#[inline(always)]
fn only() -> Option<*mut Region> {
    let r = &raw mut velo_region_main;
    (!unsafe { (*r).limit }.is_null()).then_some(r)
}

/// The same as `velo_abi_v0_10_region`, without assuming that there is only one thread.
fn of_thread() -> *mut Region {
    let own = REGION.get();
    if own.is_null() { &raw mut velo_region_main } else { own }
}

/// Reserves the address range of the current thread. Memory is only used as it is touched.
#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_region_init() {
    init(MAX_RESERVE);
}

/// Called before creating threads. Only the first time changes anything, and then there is no other
/// thread that could be reading.
pub(crate) fn threads_start(on_trap: fn(i32, &[u8])) {
    if only().is_none() {
        return;
    }
    unsafe { velo_region_main.limit = null_mut() };
    ON_TRAP.store(on_trap as *mut (), Relaxed);
}

/// Called before the program ends with an error. Does not return if the thread is a worker.
pub(crate) fn trapping(status: i32, message: &[u8]) {
    let on_trap = ON_TRAP.load(Relaxed);
    if !on_trap.is_null() && is_worker() {
        // SAFETY: only `threads_start` stores it.
        let on_trap: fn(i32, &[u8]) = unsafe { std::mem::transmute(on_trap) };
        on_trap(status, message);
    }
}

pub(crate) fn is_worker() -> bool {
    !REGION.get().is_null()
}

/// The main thread has a region.
pub(crate) fn is_enabled() -> bool {
    unsafe { !velo_region_main.base.is_null() }
}

/// Gives a new thread its own region.
pub(crate) fn init_worker() {
    // All zeros is a region that has not been reserved.
    REGION.set(alloc_apart(size_of::<Region>()).cast());
    init(MAX_RESERVE / 4);
}

/// Start and size of the memory in use in the region of the current thread.
pub(crate) fn used() -> (usize, usize) {
    let r = unsafe { &*velo_abi_v0_10_region() };
    (r.base as usize, r.top as usize - r.base as usize)
}

/// Releases what the current thread allocated from address `from` on.
pub(crate) fn release_from(from: usize) {
    unsafe {
        let r = velo_abi_v0_10_region();
        let mark = (*r).base.with_addr(from);
        if mark != (*r).top {
            velo_abi_v0_10_region_slide(mark, (*r).top);
        }
    }
}

/// Releases the whole region of the current thread.
pub(crate) fn clear() {
    release_from(used().0);
}

fn init(max: usize) {
    #[cfg(not(unix))]
    let _ = max;
    #[cfg(unix)]
    unsafe {
        let r = &mut *velo_abi_v0_10_region();
        if !r.base.is_null() {
            return;
        }
        let mut size = max;
        while size >= MIN_RESERVE {
            if let Some(base) = reserve(size) {
                let end = base.add(size);
                // Workers never use the limit of their own region.
                *r = Region { base, top: base, end, limit: end };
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
    match only() {
        Some(r) => unsafe { bump_in(r, size) },
        None => unsafe { bump_of_thread(size) },
    }
}

// Apart, so that the usual path does not save registers for them.
#[cold]
#[inline(never)]
unsafe fn bump_of_thread(size: usize) -> Option<*mut u8> {
    unsafe { bump_in(of_thread(), size) }
}
#[cold]
#[inline(never)]
unsafe fn grow_of_thread(p: *mut u8, old: usize, used: usize, new: usize) -> *mut u8 {
    unsafe { grow_in(of_thread(), p, old, used, new) }
}
#[cold]
#[inline(never)]
unsafe fn slide_of_thread(mark: *mut u8, from: *mut u8) {
    unsafe { slide_in(of_thread(), mark, from) }
}

#[inline(always)]
unsafe fn bump_in(r: *mut Region, size: usize) -> Option<*mut u8> {
    unsafe {
        let r = &mut *r;
        let p = r.top;
        if size > r.end as usize - p as usize {
            return None;
        }
        r.top = p.add(size);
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
    let p = try_alloc_apart(size);
    if p.is_null() {
        trap_status(AbiStatus::Overflow);
    }
    p
}

/// The same, but returns null if there is no memory. `free_apart` releases it.
pub(crate) fn try_alloc_apart(size: usize) -> *mut u8 {
    match std::alloc::Layout::from_size_align(size.max(ALIGN), ALIGN) {
        Ok(layout) => unsafe { std::alloc::alloc_zeroed(layout) },
        Err(_) => null_mut(),
    }
}

#[cfg(unix)]
pub(crate) unsafe fn free_apart(p: *mut u8, size: usize) {
    if let Ok(layout) = std::alloc::Layout::from_size_align(size.max(ALIGN), ALIGN) {
        unsafe { std::alloc::dealloc(p, layout) };
    }
}

/// Grows a block to `new` bytes, in place when nothing was allocated after it.
pub(crate) unsafe fn grow(p: *mut u8, old: usize, used: usize, new: usize) -> *mut u8 {
    match only() {
        Some(r) => unsafe { grow_in(r, p, old, used, new) },
        None => unsafe { grow_of_thread(p, old, used, new) },
    }
}

#[inline(always)]
unsafe fn grow_in(r: *mut Region, p: *mut u8, old: usize, used: usize, new: usize) -> *mut u8 {
    unsafe {
        let (old, size) = (round(old), round(new));
        let (base, top) = ((*r).base, (*r).top);
        if p >= base
            && p < top
            && p.add(old) == top
            && let Some(q) = bump_in(r, size - old)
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

/// A copy that does not fit in the region. If nothing will slide, it may be anywhere.
#[cold]
#[inline(never)]
fn full(size: usize, back: i64) -> *mut u8 {
    if back == 0 { alloc_apart(size) } else { trap_status(AbiStatus::Overflow) }
}

/// Copies `used` bytes to a new block of `size` on top of the region, for a value that survives.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_region_clone(
    p: *const u8,
    used: u64,
    size: u64,
    back: i64,
) -> *mut u8 {
    unsafe {
        let q = match bump(round(size as usize)) {
            Some(q) => q,
            None => full(size as usize, back),
        };
        copy_nonoverlapping(p, q, used as usize);
        q
    }
}

/// Ends a release: moves `[from, top)` down to `mark` and clears what follows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_region_slide(mark: *mut u8, from: *mut u8) {
    match only() {
        Some(r) => unsafe { slide_in(r, mark, from) },
        None => unsafe { slide_of_thread(mark, from) },
    }
}

#[inline(always)]
unsafe fn slide_in(r: *mut Region, mark: *mut u8, from: *mut u8) {
    unsafe {
        let r = &mut *r;
        let top = r.top;
        let size = top as usize - from as usize;
        core::ptr::copy(from, mark, size);
        let new_top = mark.add(size);
        let released = top as usize - new_top as usize;
        new_top.write_bytes(if cfg!(debug_assertions) { 0xA5 } else { 0 }, released);
        r.top = new_top;
    }
}

/// A call returned the text in `slot`: releases everything it allocated from `mark` on, except that
/// text. Unlike cloning and sliding, it copies the text at most once. Returns 0, without changing
/// anything, if the text is not in that memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_region_keep_str(slot: *mut crate::AbiStr, mark: *mut u8) -> i32 {
    unsafe {
        let r = &mut *velo_abi_v0_10_region();
        let (p, len) = ((*slot).ptr.cast_mut(), (*slot).len as usize);
        if p < mark || p >= r.top {
            return 0;
        }
        (*slot).ptr = keep(r, mark, p, len, len);
        1
    }
}

/// The same for a `Vec` whose elements hold no pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_region_keep_vec(
    slot: *mut *mut crate::AbiVec,
    mark: *mut u8,
) -> i32 {
    unsafe {
        let r = &mut *velo_abi_v0_10_region();
        let to = mark.cast::<crate::AbiVec>();
        let after = mark.add(round(size_of::<crate::AbiVec>()));
        let v = *slot;
        if v.cast() < mark || v.cast() >= r.top || (*v).data < after || (*v).data >= r.top {
            return 0;
        }
        let mut h = v.read();
        let (used, size) = ((h.len * h.elem_size) as usize, (h.cap * h.elem_size) as usize);
        // The data goes first: the new header may be where the data was.
        h.data = keep(r, after, h.data, used, size);
        to.write(h);
        *slot = to;
        1
    }
}

/// Moves `p[..used]`, in a block of `size`, down to `to`, and releases what follows. If it would gain
/// little, the block stays where it is.
unsafe fn keep(r: &mut Region, to: *mut u8, p: *mut u8, used: usize, size: usize) -> *mut u8 {
    unsafe {
        let top = r.top;
        let to = if (p as usize - to as usize) < used / 16 { p } else { to };
        core::ptr::copy(p, to, used);
        let end = to.add(size.max(1));
        let end = end.add(round(end as usize) - end as usize).min(top);
        slide_in(r, end, top);
        to
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn region_grows_in_place_and_releases() {
        unsafe {
            let apart = alloc(8);
            velo_abi_v0_10_region_init();
            let r = velo_abi_v0_10_region();
            assert!(!(*r).base.is_null());
            assert!(apart < (*r).base || apart >= (*r).end);

            let a = alloc(10);
            assert_eq!(a as usize % ALIGN, 0);
            a.write_bytes(7, 10);
            assert_eq!(grow(a, 10, 10, 100), a);
            let mark = alloc(0);
            let b = grow(a, 100, 10, 200);
            assert_ne!(b, a);
            assert_eq!(std::slice::from_raw_parts(b, 10), [7; 10]);
            assert!(std::slice::from_raw_parts(b.add(10), 190).iter().all(|x| *x == 0));

            let from = (*r).top;
            let kept = velo_abi_v0_10_region_clone(b, 10, 32, -32);
            assert_eq!(kept, from);
            velo_abi_v0_10_region_slide(mark, from);
            let top = (*r).top;
            assert_eq!(top, mark.add(32));
            assert_eq!(std::slice::from_raw_parts(mark, 10), [7; 10]);
            assert!(std::slice::from_raw_parts(alloc(500), 500).iter().all(|x| *x == 0));
        }
    }
}

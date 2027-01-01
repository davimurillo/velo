//! The few thread operations of the system that the runtime needs. `std::thread` would add half a
//! megabyte to every program that uses a batch.

use core::ffi::{c_char, c_int, c_long, c_void};
use std::cell::UnsafeCell;

/// Room for any of the opaque types of pthread, which take at most 64 bytes.
#[repr(C, align(16))]
struct Opaque(UnsafeCell<[u8; 128]>);
// SAFETY: pthread synchronizes the access to its own objects.
unsafe impl Sync for Opaque {}

impl Opaque {
    const fn new() -> Self {
        Opaque(UnsafeCell::new([0; 128]))
    }
    fn get(&self) -> *mut c_void {
        self.0.get().cast()
    }
}

unsafe extern "C" {
    fn pthread_mutex_init(m: *mut c_void, attr: *const c_void) -> c_int;
    fn pthread_mutex_lock(m: *mut c_void) -> c_int;
    fn pthread_mutex_unlock(m: *mut c_void) -> c_int;
    fn pthread_cond_init(c: *mut c_void, attr: *const c_void) -> c_int;
    fn pthread_cond_wait(c: *mut c_void, m: *mut c_void) -> c_int;
    fn pthread_cond_signal(c: *mut c_void) -> c_int;
    fn pthread_cond_broadcast(c: *mut c_void) -> c_int;
    fn pthread_attr_init(a: *mut c_void) -> c_int;
    fn pthread_attr_setstacksize(a: *mut c_void, size: usize) -> c_int;
    fn pthread_attr_destroy(a: *mut c_void) -> c_int;
    fn pthread_create(
        t: *mut *mut c_void,
        a: *const c_void,
        f: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> c_int;
    fn pthread_detach(t: *mut c_void) -> c_int;
    fn usleep(us: u32) -> c_int;
    fn pause() -> c_int;
    fn getenv(name: *const c_char) -> *const c_char;
    fn atoi(s: *const c_char) -> c_int;
    fn sysconf(name: c_int) -> c_long;
    fn clock_gettime(clock: c_int, now: *mut [c_long; 2]) -> c_int;
}

/// Data shared by threads, with a lock and two conditions. `init` must be called before use.
pub(crate) struct Shared<T> {
    lock: Opaque,
    pub(crate) work: Condition,
    pub(crate) progress: Condition,
    data: UnsafeCell<T>,
}
// SAFETY: `data` is only reached through a `Guard`, which holds the lock.
unsafe impl<T> Sync for Shared<T> {}

pub(crate) struct Condition(Opaque);

pub(crate) struct Guard<T: 'static>(&'static Shared<T>);

impl<T> Shared<T> {
    pub(crate) const fn new(data: T) -> Self {
        Shared {
            lock: Opaque::new(),
            work: Condition(Opaque::new()),
            progress: Condition(Opaque::new()),
            data: UnsafeCell::new(data),
        }
    }

    pub(crate) fn init(&self) {
        unsafe {
            pthread_mutex_init(self.lock.get(), std::ptr::null());
            pthread_cond_init(self.work.0.get(), std::ptr::null());
            pthread_cond_init(self.progress.0.get(), std::ptr::null());
        }
    }

    pub(crate) fn lock(&'static self) -> Guard<T> {
        unsafe { pthread_mutex_lock(self.lock.get()) };
        Guard(self)
    }
}

impl Condition {
    pub(crate) fn wait<T>(&self, guard: &mut Guard<T>) {
        unsafe { pthread_cond_wait(self.0.get(), guard.0.lock.get()) };
    }
    pub(crate) fn notify_one(&self) {
        unsafe { pthread_cond_signal(self.0.get()) };
    }
    pub(crate) fn notify_all(&self) {
        unsafe { pthread_cond_broadcast(self.0.get()) };
    }
}

impl<T> std::ops::Deref for Guard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.0.data.get() }
    }
}
impl<T> std::ops::DerefMut for Guard<T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.0.data.get() }
    }
}
impl<T> Drop for Guard<T> {
    fn drop(&mut self) {
        unsafe { pthread_mutex_unlock(self.0.lock.get()) };
    }
}

/// Starts a thread that is never joined. Returns whether it could be created.
pub(crate) fn spawn(stack: usize, f: extern "C" fn(*mut c_void) -> *mut c_void) -> bool {
    let attr = Opaque::new();
    let mut thread = std::ptr::null_mut();
    unsafe {
        if pthread_attr_init(attr.get()) != 0 {
            return false;
        }
        let created = pthread_attr_setstacksize(attr.get(), stack) == 0
            && pthread_create(&mut thread, attr.get(), f, std::ptr::null_mut()) == 0;
        pthread_attr_destroy(attr.get());
        if created {
            pthread_detach(thread);
        }
        created
    }
}

/// Nanoseconds from some moment in the past.
pub(crate) fn now_ns() -> u64 {
    const MONOTONIC: c_int = if cfg!(target_os = "linux") { 1 } else { 6 };
    let mut now = [0; 2];
    unsafe { clock_gettime(MONOTONIC, &mut now) };
    (now[0] as u64).wrapping_mul(1_000_000_000).wrapping_add(now[1] as u64)
}

pub(crate) fn sleep_us(us: u32) {
    unsafe { usleep(us) };
}

/// Stops the current thread until the program ends.
pub(crate) fn stop() -> ! {
    loop {
        unsafe { pause() };
    }
}

/// The value of `VELO_THREADS`, or 0.
pub(crate) fn asked() -> usize {
    unsafe {
        let v = getenv(c"VELO_THREADS".as_ptr());
        if v.is_null() { 0 } else { atoi(v).max(0) as usize }
    }
}

/// Cores this process may use.
pub(crate) fn cores() -> usize {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn sched_getaffinity(pid: c_int, size: usize, mask: *mut u64) -> c_int;
        }
        let mut mask = [0u64; 16];
        if unsafe { sched_getaffinity(0, size_of_val(&mask), mask.as_mut_ptr()) } >= 0 {
            return mask.iter().map(|m| m.count_ones() as usize).sum::<usize>().max(1);
        }
    }
    const ONLINE: c_int = if cfg!(target_os = "linux") { 84 } else { 58 };
    unsafe { sysconf(ONLINE) }.max(1) as usize
}

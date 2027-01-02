//! Calls on several threads with the result of one (VELO-SPEC-049).
//!
//! A batch is a list of independent calls without effects whose results the main thread collects
//! in order. Workers run calls ahead of time. The main thread only runs a call when every earlier
//! one has finished, so what it does is never speculative; if a call traps in a worker, the trap
//! happens when, and only if, the main thread reaches that call.
//!
//! Each worker allocates from its own region. The main thread copies what it needs from there
//! before it ends the batch.

use crate::threads::now_ns;
use crate::{region, threads};
use core::ffi::c_void;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::*};

/// Calls `[from, to)` and stores each result at `out + i * stride`.
type Body = unsafe extern "C" fn(ctx: *const u8, from: i64, to: i64, out: *mut u8);
/// Whether every call of the batch may run on another thread.
type Safe = unsafe extern "C" fn(ctx: *const u8, n: i64) -> i32;

/// What is known about a place of the program that makes batches.
#[repr(C)]
#[derive(Debug)]
pub struct Site {
    /// Picoseconds per call in the last measurement; 0 if unknown.
    cost: u64,
    /// Batches to make on one thread before measuring again.
    skip: u64,
}

/// Memory that a result may point to and that is only valid until the batch ends.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Range {
    start: usize,
    size: usize,
}
const NOWHERE: Range = Range { start: 0, size: 0 };

/// Unoptimized builds use threads whenever it is allowed, so that the tests exercise them.
const ALWAYS: bool = cfg!(debug_assertions);
/// Least work worth sharing. Waking the workers takes tens of microseconds.
const WORTH_NS: u64 = 150_000;
/// Work that justifies one more worker.
const WORKER_NS: u64 = 50_000;
/// Work a worker takes each time.
const CHUNK_NS: u64 = 20_000;
/// Least cost of a call worth sharing, besides what it takes to collect a result of its size.
const WORTH_CALL_PS: u64 = 20_000;
/// Results cheaper than this are made again instead of being collected, if nothing is shared.
const CHEAP_CALL_PS: u64 = 1_000_000;
/// A site that was not worth it is measured again after so many batches.
const SKIP: u64 = 1024;
/// The same, if it seemed to be worth it but it did not save time.
const SKIP_BEATEN: u64 = 16;
/// How long a task group of unknown cost runs before more threads join.
const UNKNOWN_WAIT_US: u32 = 50;
/// Like the default of the main thread on most systems, with room to spare.
const STACK: usize = 16 << 20;

const FREE: u8 = 0;
const TAKEN: u8 = 1;
const DONE: u8 = 2;
const TRAPPED: u8 = 3;

/// All zeros is a free chunk.
struct Chunk {
    state: AtomicU8,
    range: Cell<Range>,
    /// Status and message of the trap.
    trap: Cell<(i32, *const u8, usize)>,
}

#[allow(missing_debug_implementations)]
pub struct Batch {
    site: *mut Site,
    body: Body,
    ctx: *const u8,
    out: *mut u8,
    stride: usize,
    n: usize,
    /// Calls the main thread made to measure the cost, before sharing the rest.
    first: usize,
    chunk: usize,
    chunks: *mut Chunk,
    count: usize,
    next: AtomicUsize,
    stop: AtomicBool,
    /// Chunk the main thread is waiting for, plus one.
    awaited: AtomicUsize,
    start: u64,
    /// Time and number of the calls made by the main thread after the first ones.
    busy: Cell<u64>,
    calls: Cell<u64>,
}

/// A batch shared with the workers, which only use it between joining and leaving.
#[derive(Clone, Copy)]
struct Shared(*const Batch);
// SAFETY: the main thread frees a batch only after every worker has left it, and a chunk is only
// written by the thread that changed its state to `TAKEN`.
unsafe impl Send for Shared {}

struct Pool {
    batch: Option<Shared>,
    /// Distinguishes one batch from the next.
    turn: u64,
    /// Workers that may still join the batch.
    wanted: usize,
    /// The next worker to wake waits before joining, and then calls the others.
    scout: bool,
    joined: usize,
    idle: usize,
    alive: usize,
    /// Time and number of the calls made by workers in this batch.
    busy: u64,
    calls: u64,
}

static POOL: threads::Shared<Pool> = threads::Shared::new(Pool {
    batch: None,
    turn: 0,
    wanted: 0,
    scout: false,
    joined: 0,
    idle: 0,
    alive: 0,
    busy: 0,
    calls: 0,
});

/// Only used by the main thread.
static mut ACTIVE: bool = false;
static mut LIMIT: usize = 0;

thread_local! {
    /// What a worker is running.
    static RUNNING: Cell<(*const Batch, usize)> = const { Cell::new((null(), 0)) };
}

/// Threads to use: as many as cores, or `VELO_THREADS`.
fn limit() -> usize {
    unsafe {
        if LIMIT == 0 {
            LIMIT = match threads::asked() {
                0 if ALWAYS => threads::cores().max(4),
                0 => threads::cores(),
                n => n,
            };
            LIMIT = LIMIT.min(256);
            if LIMIT > 1 {
                POOL.init();
            }
        }
        LIMIT
    }
}

/// Starts a batch of `n` calls. Returns null if the caller should simply make them one by one.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn velo_abi_v0_10_batch_start(
    site: *mut Site,
    n: i64,
    stride: i64,
    tasks: i32,
    body: Body,
    safe: Safe,
    ctx: *const u8,
) -> *mut Batch {
    let info = unsafe { &mut *site };
    if n < 2 || region::is_worker() || unsafe { ACTIVE } || !region::is_enabled() {
        return null_mut();
    }
    let worth_call = WORTH_CALL_PS + stride as u64 * 125;
    let worth = |cost, n| ALWAYS || (cost >= worth_call && total_ns(cost, n) >= WORTH_NS);
    if info.cost != 0 && !worth(info.cost, n as usize) {
        info.skip = info.skip.saturating_sub(1);
        if info.skip > 0 {
            return null_mut();
        }
        info.cost = 0;
    }
    if limit() < 2 || unsafe { safe(ctx, n) } == 0 {
        return null_mut();
    }
    let (n, stride) = (n as usize, stride as usize);
    let Some(size) = n.checked_mul(stride) else { return null_mut() };
    let memory: *mut Batch = region::try_alloc_apart(size_of::<Batch>()).cast();
    if memory.is_null() {
        return null_mut();
    }
    let out = region::try_alloc_apart(size);
    if out.is_null() {
        unsafe { region::free_apart(memory.cast(), size_of::<Batch>()) };
        return null_mut();
    }
    unsafe { ACTIVE = true };

    let new = Batch {
        site,
        body,
        ctx,
        out,
        stride,
        n,
        first: 0,
        chunk: 1,
        chunks: null_mut(),
        count: 0,
        next: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
        awaited: AtomicUsize::new(0),
        start: now_ns(),
        busy: Cell::new(0),
        calls: Cell::new(0),
    };
    let batch = unsafe {
        memory.write(new);
        &mut *memory
    };
    let unknown = info.cost == 0;
    let (base, used) = region::used();
    let mark = base + used;
    if unknown && tasks == 0 {
        info.cost = batch.measure();
        info.skip = SKIP;
    }
    let left = n - batch.first;
    let scout = unknown && tasks != 0 && !ALWAYS;
    let work = total_ns(info.cost, left);
    let share = scout || worth(info.cost, left);
    if left > 0 && !share && tasks == 0 && info.cost < CHEAP_CALL_PS {
        region::release_from(mark);
        unsafe { free(memory) };
        return null_mut();
    }
    if left > 0 && share {
        let threads = limit();
        if tasks == 0 {
            let fits = (CHUNK_NS * 1000 / info.cost.max(1)) as usize;
            batch.chunk = fits.min(left / (threads * 4).max(1)).max(1);
        }
        let count = left.div_ceil(batch.chunk.max(1));
        batch.chunks = region::try_alloc_apart(count.saturating_mul(size_of::<Chunk>())).cast();
        if batch.chunks.is_null() {
            return memory;
        }
        batch.count = count;
        let mut wanted = threads.min(count);
        if !ALWAYS && !scout {
            wanted = wanted.min((work / WORKER_NS) as usize);
        }
        share_with(Shared(memory), wanted, scout);
    }
    memory
}

fn total_ns(cost: u64, n: usize) -> u64 {
    (cost as u128 * n as u128 / 1000).min(u64::MAX as u128) as u64
}

fn share_with(batch: Shared, wanted: usize, scout: bool) {
    let mut p = POOL.lock();
    p.batch = Some(batch);
    p.turn += 1;
    (p.busy, p.calls) = (0, 0);
    p.wanted = wanted;
    p.scout = scout;
    call_workers(p, if scout { 1 } else { wanted });
}

/// Wakes `count` workers, creating those that do not exist yet.
fn call_workers(mut p: threads::Guard<Pool>, count: usize) {
    let asleep = p.idle.min(count);
    let missing = (count - asleep).min(limit().saturating_sub(p.alive));
    p.alive += missing;
    drop(p);
    if asleep == 1 {
        POOL.work.notify_one();
    } else if asleep > 1 {
        POOL.work.notify_all();
    }
    if missing > 0 {
        region::threads_start(trap_in_worker);
    }
    for created in 0..missing {
        // Without more threads the main thread still makes every call.
        if !threads::spawn(STACK, worker) {
            POOL.lock().alive -= missing - created;
            return;
        }
    }
}

extern "C" fn worker(_: *mut c_void) -> *mut c_void {
    region::init_worker();
    let mut last = 0;
    let mut p = POOL.lock();
    loop {
        while p.batch.is_none() || p.turn == last || p.wanted == 0 {
            p.idle += 1;
            POOL.work.wait(&mut p);
            p.idle -= 1;
        }
        let turn = p.turn;
        if p.scout {
            p.scout = false;
            drop(p);
            threads::sleep_us(UNKNOWN_WAIT_US);
            p = POOL.lock();
            if p.batch.is_some() && p.turn == turn {
                let others = p.wanted.saturating_sub(1);
                call_workers(p, others);
                p = POOL.lock();
            }
            continue;
        }
        last = turn;
        let Some(batch) = p.batch else { continue };
        p.wanted -= 1;
        p.joined += 1;
        drop(p);
        region::clear();
        let (busy, calls) = unsafe { (*batch.0).help() };
        p = POOL.lock();
        p.busy += busy;
        p.calls += calls;
        leave(&mut p);
    }
}

fn leave(p: &mut Pool) {
    p.joined -= 1;
    if p.joined == 0 {
        POOL.progress.notify_all();
    }
}

impl Batch {
    /// Makes the first calls until their cost is clear. Returns picoseconds per call.
    fn measure(&mut self) -> u64 {
        let (mut step, mut cost) = (1, 1);
        while self.first < self.n {
            let to = (self.first + step).min(self.n);
            let start = now_ns();
            unsafe { (self.body)(self.ctx, self.first as i64, to as i64, self.out) };
            let ns = now_ns() - start;
            cost = (ns * 1000 / ((to - self.first) as u64).max(1)).max(1);
            self.first = to;
            if ns > CHUNK_NS / 2 {
                break;
            }
            step *= 2;
        }
        cost
    }

    /// Makes the calls of chunk `c`. Returns their time and number.
    fn run(&self, c: usize) -> (u64, u64) {
        let from = self.first + c * self.chunk;
        let to = (from + self.chunk).min(self.n);
        let start = now_ns();
        unsafe { (self.body)(self.ctx, from as i64, to as i64, self.out) };
        (now_ns() - start, (to - from) as u64)
    }

    fn chunk(&self, c: usize) -> &Chunk {
        debug_assert!(c < self.count);
        unsafe { &*self.chunks.add(c) }
    }

    fn take(&self, c: usize) -> bool {
        self.chunk(c).state.compare_exchange(FREE, TAKEN, Acquire, Relaxed).is_ok()
    }

    /// The part of a worker.
    fn help(&self) -> (u64, u64) {
        let mut total = (0, 0);
        while !self.stop.load(Relaxed) {
            let c = self.next.fetch_add(1, Relaxed);
            if c >= self.count {
                break;
            }
            if self.take(c) {
                RUNNING.set((self, c));
                let (busy, calls) = self.run(c);
                total = (total.0 + busy, total.1 + calls);
                let (start, size) = region::used();
                self.chunk(c).range.set(Range { start, size });
                self.finish(c, DONE);
            }
        }
        RUNNING.set((null(), 0));
        total
    }

    fn finish(&self, c: usize, state: u8) {
        self.chunk(c).state.store(state, SeqCst);
        if self.awaited.load(SeqCst) == c + 1 {
            drop(POOL.lock());
            POOL.progress.notify_all();
        }
    }

    /// Waits until chunk `c` is finished.
    fn wait(&self, c: usize) -> u8 {
        let state = &self.chunk(c).state;
        for _ in 0..500 {
            let s = state.load(Acquire);
            if s != TAKEN {
                return s;
            }
            std::hint::spin_loop();
        }
        self.awaited.store(c + 1, SeqCst);
        let mut p = POOL.lock();
        while state.load(SeqCst) == TAKEN {
            POOL.progress.wait(&mut p);
        }
        self.awaited.store(0, Relaxed);
        state.load(Acquire)
    }
}

/// The result of call `i`, which must be asked for in order. `range` receives the memory that is
/// only valid until the batch ends.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_batch_get(
    batch: *const Batch,
    i: i64,
    range: *mut Range,
) -> *const u8 {
    let b = unsafe { &*batch };
    let i = i as usize;
    let mut from = NOWHERE;
    if i >= b.first {
        if b.count == 0 {
            unsafe { (b.body)(b.ctx, i as i64, i as i64 + 1, b.out) };
        } else {
            let c = (i - b.first) / b.chunk.max(1);
            let chunk = b.chunk(c);
            let mut state = chunk.state.load(Acquire);
            if state == FREE && b.take(c) {
                let (busy, calls) = b.run(c);
                b.busy.set(b.busy.get() + busy);
                b.calls.set(b.calls.get() + calls);
                chunk.state.store(DONE, Relaxed);
                state = DONE;
            }
            if state != DONE {
                state = b.wait(c);
            }
            if state == TRAPPED {
                let (status, message, len) = chunk.trap.get();
                crate::fail(status, unsafe { std::slice::from_raw_parts(message, len) });
            }
            from = chunk.range.get();
        }
    }
    unsafe {
        *range = from;
        b.out.add(i * b.stride)
    }
}

/// Ends a batch, even if some results were not asked for.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_batch_end(batch: *mut Batch) {
    if batch.is_null() {
        return;
    }
    let b = unsafe { &*batch };
    let (mut busy, mut calls) = (b.busy.get(), b.calls.get());
    if b.count > 0 {
        b.stop.store(true, Relaxed);
        let mut p = POOL.lock();
        p.batch = None;
        while p.joined > 0 {
            POOL.progress.wait(&mut p);
        }
        #[cfg(debug_assertions)]
        for c in 0..b.count {
            // Nothing may point to the memory of the workers any more.
            let Range { start, size } = b.chunk(c).range.get();
            unsafe { std::ptr::with_exposed_provenance_mut::<u8>(start).write_bytes(0xA5, size) };
        }
        busy += p.busy;
        calls += p.calls;
        drop(p);
        let site = unsafe { &mut *b.site };
        if let Some(cost) = (busy * 1000).checked_div(calls) {
            (site.cost, site.skip) = (cost.max(1), SKIP);
            // Includes the first calls and collecting the results, so it only fails when sharing
            // was clearly useless.
            if now_ns() - b.start > busy + total_ns(cost, b.first) {
                (site.cost, site.skip) = (1, SKIP_BEATEN);
            }
        }
    }
    unsafe { free(batch) };
}

unsafe fn free(batch: *mut Batch) {
    unsafe {
        let b = batch.read();
        if !b.chunks.is_null() {
            region::free_apart(b.chunks.cast(), b.count * size_of::<Chunk>());
        }
        region::free_apart(b.out, b.n * b.stride);
        region::free_apart(batch.cast(), size_of::<Batch>());
        ACTIVE = false;
    }
}

/// A trap in a worker: leaves it for the main thread and never returns. Native code cannot be
/// unwound, so the thread stays parked until the program ends.
fn trap_in_worker(status: i32, message: &[u8]) {
    let (batch, c) = RUNNING.get();
    if batch.is_null() {
        return;
    }
    let b = unsafe { &*batch };
    // The message may be in the region of this thread, which is not used any more.
    b.chunk(c).trap.set((status, message.as_ptr(), message.len()));
    b.finish(c, TRAPPED);
    let mut p = POOL.lock();
    p.alive -= 1;
    leave(&mut p);
    drop(p);
    threads::stop();
}

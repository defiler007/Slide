// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Work on a thread of its own that can be given up.
//!
//! The formula engine cannot be told to stop, and no thread can be ended from outside. But whatever
//! the engine does, it soon asks for memory. So the allocator of the program is wrapped here: it
//! lets a thread that was given up wait for ever where it asks next. The same goes for one that has
//! taken too much memory, or gone too deep, where the program would end otherwise. Such a thread
//! costs no more time, only the memory that it had. How much all of them have together is limited:
//! see [`room`].

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::Duration;

use parking_lot::Mutex;

use super::guarded::prepare;

/// The engine goes down into a formula with the stack: with a sum of a thousand numbers, further
/// than the stack of a window's thread goes.
const STACK: usize = 128 << 20;
/// How much of it can be used. What is left is for the way to where memory is asked for next.
const DEEPEST: usize = STACK - (32 << 20);
/// How much memory all threads that were given up can have. New work gets half of what is left, so
/// that there is some for other formulas after it was too much.
const MOST_MEMORY: usize = 2 << 30;
/// With less than this, formulas that can take much are not tried.
const LEAST_MEMORY: usize = 64 << 20;
/// What there is for formulas that take little, however much was given up.
const LIGHT_MEMORY: usize = 256 << 20;
/// How long a formula can take that is only tried out.
const LONGEST_TRY: Duration = Duration::from_secs(5);
/// How often is looked whether the work waits for ever.
const STEP: Duration = Duration::from_millis(50);
/// How many threads that were given up can still be busy, on their way to where they wait.
const MOST_BUSY: usize = 2;
/// How many threads can be given up until formulas that can take much are not tried any more.
const MOST_GIVEN_UP: usize = 32;

/// Why work came to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failed {
    /// It takes too long, too much memory or too many steps.
    TooMuch,
    /// It could not be done.
    Broken,
}

impl From<String> for Failed {
    fn from(_: String) -> Self {
        Self::Broken
    }
}

/// What is known of a thread that works.
#[derive(Default)]
struct Work {
    /// How much memory it can take.
    most: isize,
    /// It waits for ever.
    waits: AtomicBool,
    /// It came to its end.
    done: AtomicBool,
    /// How much memory it has. Only the thread itself changes it. It is below 0 where the thread
    /// gives back what others took.
    held: AtomicIsize,
    /// Where its stack begins.
    top: AtomicUsize,
    /// How far down its stack can go. Above all of it once the work is given up.
    floor: AtomicUsize,
}

// This is done for each piece of memory that the engine asks for, so there is no more of it than it
// takes.
impl Work {
    /// Notes that the thread has `bytes` more memory, or less. Does not return if it is not to go
    /// on.
    #[inline]
    fn take(&self, bytes: isize) {
        let held = self.held.load(Ordering::Relaxed).wrapping_add(bytes);
        self.held.store(held, Ordering::Relaxed);
        if held > self.most || here() < self.floor.load(Ordering::Relaxed) {
            self.too_much(bytes);
        }
    }

    #[inline]
    fn give_back(&self, bytes: isize) {
        let held = self.held.load(Ordering::Relaxed).wrapping_sub(bytes);
        self.held.store(held, Ordering::Relaxed);
    }

    #[cold]
    fn too_much(&self, bytes: isize) {
        // A thread that panics holds what others need to panic, and is soon at its end.
        if std::thread::panicking() {
            return;
        }
        // Not once more for what waiting itself may ask for.
        WORK.set(std::ptr::null());
        // It does not get these any more, but keeps its stack.
        self.give_back(bytes);
        let stack = self.top.load(Ordering::Relaxed).abs_diff(here());
        self.held.fetch_add(stack.cast_signed(), Ordering::Relaxed);
        self.waits.store(true, Ordering::Release);
        loop {
            std::thread::sleep(Duration::from_hours(1));
        }
    }
}

/// How many bytes `layout` is about. No more than this can be asked for.
#[inline]
const fn size_of(layout: Layout) -> isize {
    layout.size().cast_signed()
}

/// Roughly where the stack is.
#[inline]
fn here() -> usize {
    let mark = 0_u8;
    (&raw const mark).addr()
}

thread_local! {
    /// The work that this thread is there for. Null on all other threads.
    static WORK: Cell<*const Work> = const { Cell::new(std::ptr::null()) };
}

/// Has the allocator watch this thread until it is dropped.
struct Watched(Arc<Work>);

impl Watched {
    fn new(work: Arc<Work>) -> Self {
        let top = here();
        work.top.store(top, Ordering::Relaxed);
        work.floor
            .store(top.saturating_sub(DEEPEST), Ordering::Relaxed);
        WORK.set(Arc::as_ptr(&work));
        Self(work)
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        WORK.set(std::ptr::null());
        self.0.done.store(true, Ordering::Release);
    }
}

/// The allocator of the system, which can have a thread wait.
struct Allocator;

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

/// Has `what` done with the work of this thread, if it is watched.
#[inline]
fn watched(what: impl FnOnce(&Work)) {
    let work = WORK.get();
    if !work.is_null() {
        // SAFETY: `Watched` sets it on this very thread and holds the `Arc` until it takes it back.
        what(unsafe { &*work });
    }
}

// SAFETY: every call goes on to the system's allocator as it came. Before that a thread may only
// be made to wait, which an allocator is free to do.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        watched(|work| work.take(size_of(layout)));
        // SAFETY: as the caller promises.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        watched(|work| work.take(size_of(layout)));
        // SAFETY: as the caller promises.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        watched(|work| work.give_back(size_of(layout)));
        // SAFETY: as the caller promises.
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        watched(|work| {
            // Both are there for a moment.
            work.take(size.cast_signed());
            work.give_back(size_of(layout));
        });
        // SAFETY: as the caller promises.
        unsafe { System.realloc(at, layout, size) }
    }
}

/// The threads that were given up and did not come to their end.
static GIVEN_UP: Mutex<Vec<Arc<Work>>> = Mutex::new(Vec::new());

/// How many of them there are, how many are still busy, and how much memory all have.
fn given_up() -> [usize; 3] {
    let mut all = GIVEN_UP.lock();
    all.retain(|work| !work.done.load(Ordering::Acquire));
    let busy = |work: &&Arc<Work>| !work.waits.load(Ordering::Acquire);
    let held = |work: &Arc<Work>| work.held.load(Ordering::Relaxed).max(0).cast_unsigned();
    [
        all.len(),
        all.iter().filter(busy).count(),
        all.iter().map(held).sum(),
    ]
}

/// How much memory there is for new work. `None` if none may be started until the program is
/// started again, or until what was given up is no longer busy. For formulas that take little
/// (`light`) there is some for much longer.
pub(super) fn room(light: bool) -> Option<usize> {
    let [all, busy, held] = given_up();
    let share = MOST_MEMORY.saturating_sub(held) / 2;
    if all < MOST_GIVEN_UP && busy < MOST_BUSY && share >= LEAST_MEMORY {
        return Some(share);
    }
    (light && all < 2 * MOST_GIVEN_UP && held < 2 * MOST_MEMORY).then_some(LIGHT_MEMORY)
}

/// Has something tried out, which must not take long.
pub(super) fn try_apart<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Failed> + Send + 'static,
) -> Result<T, Failed> {
    let memory = room(false).ok_or(Failed::TooMuch)?;
    apart(LONGEST_TRY, memory, work)
}

/// Does `work` on a thread with a large stack, and gives it up after `limit` or with more `memory`.
pub(super) fn apart<T: Send + 'static>(
    limit: Duration,
    memory: usize,
    work: impl FnOnce() -> Result<T, Failed> + Send + 'static,
) -> Result<T, Failed> {
    let known = Arc::new(Work {
        most: memory.cast_signed(),
        ..Work::default()
    });
    let own = Arc::clone(&known);
    let (send, receive) = sync_channel(1);
    let thread = std::thread::Builder::new()
        .name("formulas".to_owned())
        .stack_size(STACK)
        .spawn(move || {
            // What all threads share is there before this one can come to wait.
            prepare();
            let watched = Watched::new(own);
            let result = work();
            drop(watched);
            let _ = send.send(result);
        });
    if thread.is_err() {
        return Err(Failed::Broken);
    }
    // By steps and not by the clock, which also goes on while the PC sleeps.
    let mut left = limit;
    loop {
        match receive.recv_timeout(STEP) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Disconnected) => return Err(Failed::Broken),
            Err(RecvTimeoutError::Timeout) => {}
        }
        left = left.saturating_sub(STEP);
        if left.is_zero() || known.waits.load(Ordering::Acquire) {
            known.floor.store(usize::MAX, Ordering::Relaxed);
            GIVEN_UP.lock().push(known);
            return Err(Failed::TooMuch);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::panic,
        reason = "a test may stop at the first thing that is not as it should be"
    )]

    use super::*;

    const LONG: Duration = Duration::from_secs(60);
    const MUCH: usize = 1 << 30;

    /// Waits until what was given up is not busy any more.
    fn rest() {
        for _ in 0..200 {
            if given_up()[1] == 0 {
                return;
            }
            std::thread::sleep(STEP);
        }
        panic!("a thread that was given up is still busy");
    }

    /// Goes down further than any stack, and asks for memory on the way.
    fn deeper(from: usize) -> usize {
        let next = std::hint::black_box(Box::new(from + 1));
        if *next == usize::MAX {
            return 0;
        }
        deeper(*next) + *next
    }

    #[test]
    fn work_that_comes_to_its_end_gives_its_result() {
        assert_eq!(apart(LONG, MUCH, || Ok(vec![1, 2])), Ok(vec![1, 2]));
        let failed = apart(LONG, MUCH, || Err::<(), _>(Failed::from(String::new())));
        assert_eq!(failed, Err(Failed::Broken));
        assert_eq!(given_up(), [0; 3]);
    }

    #[test]
    fn work_that_takes_too_long_is_given_up_and_stops() {
        let work = || {
            loop {
                std::hint::black_box(vec![1_u8; 100]);
            }
        };
        let limit = Duration::from_millis(200);
        assert_eq!(apart::<()>(limit, MUCH, work), Err(Failed::TooMuch));
        rest();
    }

    #[test]
    fn work_that_takes_too_much_memory_is_given_up() {
        let work = || {
            let mut held = Vec::new();
            loop {
                held.push(vec![1_u8; 1 << 20]);
            }
        };
        assert_eq!(apart::<()>(LONG, 50 << 20, work), Err(Failed::TooMuch));
        rest();
        assert!(given_up()[2] < 60 << 20, "{:?}", given_up());
    }

    #[test]
    fn work_that_goes_too_deep_does_not_end_the_program() {
        let work = || Ok(deeper(0));
        assert_eq!(apart(LONG, MUCH, work), Err(Failed::TooMuch));
        rest();
    }

    #[test]
    fn work_that_panics_is_broken() {
        let work = || -> Result<(), Failed> { panic!("as a test") };
        assert_eq!(apart(LONG, MUCH, work), Err(Failed::Broken));
    }
}

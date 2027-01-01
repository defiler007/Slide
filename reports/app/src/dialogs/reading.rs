// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reads a project on a thread of its own, as a large one takes seconds. The dialog is there
//! meanwhile, and says so.

use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use reports_cells::Gone;

use crate::joint::reason;

/// What a dialog says until the project is there.
pub(super) const READING: &str = "The project is still being read.";
/// The same of a list of projects.
pub(super) const READING_LIST: &str = "The projects are still being looked for.";

/// How long a dialog waits before it opens without the project. Most are read by then, and it does
/// not open twice for the eye.
const SHORT: Duration = Duration::from_millis(50);

/// What was read, or what is wrong. That is `None` if there is nothing to read.
pub(super) type Read<T> = Result<T, Option<String>>;

/// Has all windows drawn, as a dialog may be in any of them.
pub(super) fn wake(ctx: &egui::Context) {
    let windows = ctx.input(|input| input.raw.viewports.keys().copied().collect());
    let windows: Vec<egui::ViewportId> = windows;
    for window in windows {
        ctx.request_repaint_of(window);
    }
    ctx.request_repaint();
}

/// Something that is being read. Who drops it does not want it any more.
pub(super) struct Reading<T>(Receiver<Read<T>>);

impl<T: Send + 'static> Reading<T> {
    /// Has `read` run on its own thread, and the windows drawn once it is done.
    pub(super) fn start(
        ctx: &egui::Context,
        read: impl FnOnce() -> Read<T> + Send + 'static,
    ) -> Self {
        let (tell, done) = channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("project".into())
            .spawn(move || {
                #[cfg(test)]
                let _held = hold::wait();
                let _ = tell.send(read());
                wake(&ctx);
            });
        if let Err(why) = started {
            // Nothing will come, which is said as for a project that cannot be read.
            log::error!("a project is not read: {why}");
        }
        Self(done)
    }

    /// Waits for a moment. What was read, if that was enough.
    pub(super) fn wait(held: &mut Option<Self>) -> Option<Read<T>> {
        let done = match held.as_ref()?.0.recv_timeout(SHORT) {
            Ok(done) => done,
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => stopped(),
        };
        *held = None;
        Some(done)
    }

    /// What was read, once it is there.
    pub(super) fn take(held: &mut Option<Self>) -> Option<Read<T>> {
        let done = match held.as_ref()?.0.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => stopped(),
        };
        *held = None;
        Some(done)
    }
}

/// The thread ended without a word.
fn stopped<T>() -> Read<T> {
    Err(Some(reason(Gone::Unreadable).to_owned()))
}

/// Lets a test look at a dialog whose project is not there yet.
#[cfg(test)]
pub(crate) mod hold {
    use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

    static HELD: RwLock<()> = RwLock::new(());

    pub(super) fn wait() -> RwLockReadGuard<'static, ()> {
        HELD.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Nothing is read until this is dropped.
    pub(crate) fn all() -> RwLockWriteGuard<'static, ()> {
        HELD.write().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_held() -> bool {
        matches!(HELD.try_read(), Err(std::sync::TryLockError::WouldBlock))
    }
}

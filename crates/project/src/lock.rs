// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Exclusive lock files held only for the duration of a save.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::Error;

/// How long a lock may sit before a later save treats it as leftover from a crash.
const STALE_AFTER: Duration = Duration::from_secs(15);
/// How many times to retry while another save holds the lock.
const TRIES: u32 = 200;
/// After how many tries the disk is asked again how old a lock is that is from the future here.
const ASK_EVERY: u32 = 40;
/// Pause between tries.
const WAIT: Duration = Duration::from_millis(25);

/// Holds an exclusive lock file until dropped.
pub(crate) struct FileLock {
    path: PathBuf,
    /// What this holder wrote in the file.
    stamp: String,
}

impl FileLock {
    /// Creates `path` exclusively, waiting briefly if another save holds it.
    pub(crate) fn acquire(path: &Path) -> Result<Self, Error> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let mut refused = None;
        let stamp = format!("{}-{}", std::process::id(), crate::ids::new_id());
        for tried in 1..=TRIES {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(stamp.as_bytes()) {
                        drop(file);
                        let _ = fs::remove_file(path);
                        return Err(Error::io(path, error));
                    }
                    return Ok(Self {
                        path: path.to_path_buf(),
                        stamp,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    refused = None;
                    let left = fs::read(path).ok();
                    if stale(path, tried % ASK_EVERY == 0) {
                        // Another waiter may have cleared it away and hold a new one by now.
                        if fs::read(path).ok() == left {
                            let _ = fs::remove_file(path);
                        }
                    } else {
                        thread::sleep(WAIT);
                    }
                }
                // Windows refuses the name for a moment while the last holder's delete finishes.
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                    refused = Some(error);
                    thread::sleep(WAIT);
                }
                Err(error) => return Err(Error::io(path, error)),
            }
        }
        Err(refused.map_or(Error::Busy, |error| Error::io(path, error)))
    }
}

/// Keeps a lock from going stale during work that can take longer than [`STALE_AFTER`].
pub(crate) struct KeptLock {
    /// Its end stops the thread.
    stop: Option<Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
    _lock: FileLock,
}

impl FileLock {
    pub(crate) fn kept(self) -> KeptLock {
        let (path, stamp) = (self.path.clone(), self.stamp.clone());
        let (stop, stopped) = channel::<()>();
        let thread = thread::spawn(move || {
            while stopped.recv_timeout(STALE_AFTER / 5) == Err(RecvTimeoutError::Timeout) {
                // Writing gives the file a new time. One that another took over is left alone.
                if fs::read(&path).is_ok_and(|held| held == stamp.as_bytes()) {
                    let _ = fs::write(&path, &stamp);
                }
            }
        });
        KeptLock {
            stop: Some(stop),
            thread: Some(thread),
            _lock: self,
        }
    }
}

impl Drop for KeptLock {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for FileLock {
    /// A save slower than [`STALE_AFTER`] may have lost its lock to another, which holds it now.
    fn drop(&mut self) {
        let taken = fs::read(&self.path).is_ok_and(|held| held != self.stamp.as_bytes());
        if !taken {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Whether the lock is a leftover. `asks` is whether to find out also where this computer cannot
/// tell, because its clock is behind.
fn stale(path: &Path, asks: bool) -> bool {
    let Some(written) = written(path) else {
        return false;
    };
    match SystemTime::now().duration_since(written) {
        Ok(age) if age <= STALE_AFTER => return false,
        Err(_) if !asks => return false,
        _ => {}
    }
    // On a share the time comes from the server. A computer whose clock is ahead of it would take the
    // lock of a save that is still going on, so the server is asked what time it is.
    let now = path.parent().map_or_else(SystemTime::now, time_at);
    now.duration_since(written)
        .is_ok_and(|age| age > STALE_AFTER)
}

fn written(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

/// What time it is by the clock of the disk that `dir` is on, or by this computer's if nothing can
/// be written there.
pub(crate) fn time_at(dir: &Path) -> SystemTime {
    let asked = dir.join(format!(".{}.tmp", crate::ids::new_id()));
    let now = fs::write(&asked, b"").ok().and_then(|()| written(&asked));
    let _ = fs::remove_file(&asked);
    now.unwrap_or_else(SystemTime::now)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failing test should stop right there")]
mod tests {
    use super::*;

    /// Gives a file the time that a disk has whose clock is this much ahead of ours.
    fn written_later(path: &Path, seconds: u64) {
        let time = SystemTime::now() + Duration::from_secs(seconds);
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }

    #[test]
    fn a_lock_from_the_future_is_looked_into() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.lock");
        let _held = FileLock::acquire(&path).unwrap();
        assert!(!stale(&path, true));
        written_later(&path, 60);
        assert!(!stale(&path, false));
        // Here the disk has the same clock, so it is no leftover.
        assert!(!stale(&path, true));
        let time = SystemTime::now().checked_sub(STALE_AFTER * 2).unwrap();
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
        assert!(stale(&path, false));
    }

    #[test]
    fn a_lock_taken_over_by_another_save_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.lock");
        let slow = FileLock::acquire(&path).unwrap();
        // Held for so long that another computer took it for a leftover and has it now.
        fs::remove_file(&path).unwrap();
        let theirs = FileLock::acquire(&path).unwrap();
        drop(slow);
        assert!(path.exists(), "the other save still holds its lock");
        drop(theirs);
        assert!(!path.exists());
    }
}

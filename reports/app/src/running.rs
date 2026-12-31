// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! One program for all reports: a further start hands its files to the program that runs.
//!
//! That one holds a lock in the settings folder, which the system releases however it ends. A
//! further start puts a note with its files in a folder beside it, and the end of the note's name
//! says how it stands. Who has the files is decided by a second file, which only one side can create,
//! so they are neither lost nor opened twice. Renaming the note would not do: on Windows two may do
//! that at once, and both are told that it worked. It is no connection, as what filters a computer's
//! network gets in the way of those, also within it.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

use notify::Watcher as _;
use serde_json::{Value, json};

const LOCK: &str = "running.lock";
const NOTES: &str = "further-starts";

/// How a note stands, as its extension: still being written,
const WRITTEN: &str = "part";
/// not seen by the program that runs,
const NEW: &str = "new";
/// seen by it, with a window that will take it soon,
const SEEN: &str = "seen";
/// or before there is one,
const EARLY: &str = "early";
/// or not to be taken any more.
const REFUSED: &str = "refused";

/// The file beside a note that decides about it: who creates it has the files.
const DECIDED: &str = "decided";

/// How long it may take until a note is seen.
const PATIENCE: Duration = Duration::from_secs(1);
/// How long the window may take for the files, when it does something else.
const BUSY: Duration = Duration::from_secs(2);
/// How long it may take before there is a window, as when several files are opened at once.
const STARTING: Duration = Duration::from_secs(20);
/// How long it may keep from being decided, as while something looks the folder over.
const STUCK: Duration = Duration::from_secs(5);
/// After that long nobody waits for a note.
const OLD: Duration = Duration::from_mins(1);
/// How often is looked how a note stands.
const LOOK: Duration = Duration::from_millis(10);

enum Word {
    Look,
    End,
}

/// A note that was seen.
struct Handed {
    note: PathBuf,
    files: Vec<String>,
}

/// That this is the program that further starts hand their files to.
pub(crate) struct Running {
    handed: Receiver<Handed>,
    has_window: Arc<AtomicBool>,
    words: Sender<Word>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Held until all else is gone.
    _lock: File,
}

impl Running {
    /// Becomes that program, if there is none yet with this settings folder. `wake` has the window
    /// look for files.
    pub(crate) fn new(dir: &Path, wake: impl Fn() + Send + 'static) -> io::Result<Option<Self>> {
        std::fs::create_dir_all(dir)?;
        let lock = File::create(dir.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(why)) => return Err(why),
        }
        let notes = dir.join(NOTES);
        std::fs::create_dir_all(&notes)?;
        forget_old(&notes);

        let (words, heard) = mpsc::channel();
        let (sender, handed) = mpsc::channel();
        let has_window = Arc::new(AtomicBool::new(false));
        let watcher = watch(&notes, words.clone())
            .inspect_err(|why| log::warn!("further starts are looked for now and then: {why}"))
            .ok();
        let is_shown = Arc::clone(&has_window);
        let thread = std::thread::Builder::new()
            .name("further starts".into())
            .spawn(move || {
                let often = Duration::from_millis(if watcher.is_some() { 2000 } else { 200 });
                loop {
                    let mut has_more = false;
                    for note in notes_with(&notes, NEW) {
                        match see(&note, is_shown.load(Ordering::Relaxed)) {
                            Ok(Some(seen)) => {
                                let _ = sender.send(seen);
                                wake();
                            }
                            Ok(None) => {}
                            Err(why) => {
                                log::info!("a further start: {why}");
                                has_more = true;
                            }
                        }
                    }
                    let wait = if has_more { LOOK } else { often };
                    match heard.recv_timeout(wait) {
                        Ok(Word::Look) | Err(RecvTimeoutError::Timeout) => {}
                        Ok(Word::End) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })?;
        Ok(Some(Self {
            handed,
            has_window,
            words,
            thread: Some(thread),
            _lock: lock,
        }))
    }

    /// The files of each start since the last time, which has none if no file was named.
    pub(crate) fn take(&self) -> Vec<Vec<String>> {
        self.has_window.store(true, Ordering::Relaxed);
        let starts = self.handed.try_iter();
        starts
            .filter(|handed| is_mine(&handed.note))
            .map(|handed| handed.files)
            .collect()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.words.send(Word::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // Those need not wait any longer.
        for handed in self.handed.try_iter() {
            let _ = std::fs::rename(&handed.note, handed.note.with_extension(REFUSED));
        }
    }
}

fn watch(notes: &Path, words: Sender<Word>) -> notify::Result<notify::RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |_| {
        let _ = words.send(Word::Look);
    })?;
    watcher.watch(notes, notify::RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

fn notes_with(notes: &Path, state: &str) -> Vec<PathBuf> {
    let held = std::fs::read_dir(notes).into_iter().flatten().flatten();
    held.map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|held| held == state))
        .collect()
}

/// Those of programs that crashed: nobody waits for them, and their files are not wanted now.
fn forget_old(notes: &Path) {
    for entry in std::fs::read_dir(notes).into_iter().flatten().flatten() {
        let made = entry.metadata().and_then(|about| about.modified()).ok();
        let age = made.and_then(|made| SystemTime::now().duration_since(made).ok());
        if age.is_some_and(|age| age > OLD) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Reads a new note. `None` if it was taken back, or holds nothing that can be read.
///
/// # Errors
///
/// Fails if it cannot be had just now.
fn see(note: &Path, has_window: bool) -> io::Result<Option<Handed>> {
    let gone = |why: io::Error| match why.kind() {
        io::ErrorKind::NotFound => Ok(None),
        _ => Err(why),
    };
    let text = match std::fs::read(note) {
        Ok(text) => text,
        Err(why) => return gone(why),
    };
    let sent: Option<Value> = serde_json::from_slice(&text).ok();
    let files = sent.as_ref().and_then(|sent| sent["files"].as_array());
    let state = match files {
        None => REFUSED,
        Some(_) if has_window => SEEN,
        Some(_) => EARLY,
    };
    let seen = note.with_extension(state);
    if let Err(why) = std::fs::rename(note, &seen) {
        return gone(why);
    }
    Ok(files.map(|files| Handed {
        note: seen,
        files: files
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    }))
}

/// Whether the files of a note are for whoever asks. An error if that cannot be said just now.
fn decide(note: &Path) -> io::Result<bool> {
    match only_mine(&note.with_extension(DECIDED)) {
        Ok(_) => Ok(true),
        Err(why) if why.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(why) => Err(why),
    }
}

/// Whether the window has the files of a note. If not, the further start took them back.
fn is_mine(note: &Path) -> bool {
    for _ in 0..20 {
        match decide(note) {
            Ok(true) => return true,
            Ok(false) => {
                // The further start left that for this one to see.
                let _ = std::fs::remove_file(note);
                let _ = std::fs::remove_file(note.with_extension(DECIDED));
                return false;
            }
            Err(_) => std::thread::sleep(LOOK),
        }
    }
    false
}

/// Hands the files to the program that runs with this settings folder. `false` if it has not taken
/// them: then they are for this one.
pub(crate) fn hand_over(dir: &Path, files: &[String]) -> bool {
    // The other one may be in another folder.
    let files = files.iter().map(|file| {
        let whole = std::path::absolute(file);
        whole.map_or_else(|_| file.clone(), |file| file.to_string_lossy().into_owned())
    });
    let files: Vec<_> = files.collect();
    let note = match write_note(&dir.join(NOTES), &files) {
        Ok(note) => note,
        Err(why) => {
            log::warn!("no note for the program that runs: {why}");
            return false;
        }
    };
    let is_taken = is_taken(&note);
    for state in [NEW, SEEN, EARLY, REFUSED] {
        let _ = std::fs::remove_file(note.with_extension(state));
    }
    // If they were taken back, the window may come to the note only now, and has to find this.
    if is_taken {
        let _ = std::fs::remove_file(note.with_extension(DECIDED));
    }
    is_taken
}

fn write_note(notes: &Path, files: &[String]) -> io::Result<PathBuf> {
    // The program that runs may have started just now, and not be that far.
    std::fs::create_dir_all(notes)?;
    let mut id = [0; 16];
    getrandom::fill(&mut id).map_err(|why| io::Error::other(why.to_string()))?;
    let note = notes.join(format!("{:032x}.{NEW}", u128::from_le_bytes(id)));
    let part = note.with_extension(WRITTEN);
    let text = json!({"files": files}).to_string();
    let done = only_mine(&part)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&part, &note));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done.map(|()| note)
}

/// Waits until a note is taken, or takes it back.
fn is_taken(note: &Path) -> bool {
    let mut state = NEW;
    let mut until = Instant::now() + PATIENCE;
    loop {
        let stands = |state: &&str| note.with_extension(state).exists();
        match [DECIDED, REFUSED, SEEN, EARLY].into_iter().find(stands) {
            Some(DECIDED) => return true,
            Some(REFUSED) => return false,
            Some(now) if now != state => {
                state = now;
                until = Instant::now() + if now == SEEN { BUSY } else { STARTING };
            }
            _ => {}
        }
        let now = Instant::now();
        if now >= until {
            if let Ok(is_back) = decide(note) {
                if is_back {
                    log::warn!("the program that runs does not take the files");
                }
                // Or the window took them at this moment.
                return !is_back;
            }
            if now >= until + STUCK {
                log::warn!("it cannot be said who has the files");
                return false;
            }
        }
        std::thread::sleep(LOOK);
    }
}

/// A new file that no other user can read.
fn only_mine(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // On Windows the folder already is only the user's.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The project's history: one file per event, written once and never changed.

use std::ffi::OsString;
use std::io::Read as _;

use super::{BTreeMap, DATA_DIR, Error, HISTORY_DIR, HistoryEvent, Path, PathBuf, SystemTime, fs};

/// The events already read, so that reading the history again only opens the files that are new.
#[derive(Debug, Default)]
pub struct HistoryCache {
    root: PathBuf,
    events: BTreeMap<OsString, Held>,
    unread: usize,
}

/// One event and the size and time its file had. A file that differs since is read again.
#[derive(Debug)]
struct Held {
    size: u64,
    modified: Option<SystemTime>,
    event: HistoryEvent,
}

/// An event that is still to be read, with what the folder says about its file.
struct New {
    path: PathBuf,
    name: OsString,
    size: u64,
    modified: Option<SystemTime>,
}

impl New {
    /// `None` if there is no event in it.
    fn read(&self) -> Option<(OsString, Held)> {
        let event = self.read_once();
        let held = Held {
            size: self.size,
            modified: self.modified,
            event: event.or_else(|| super::read_json(&self.path).ok())?,
        };
        Some((self.name.clone(), held))
    }

    /// Reads the file in one go: there are thousands of them. `None` if it is not of the size that
    /// the folder says, or not what it should be.
    fn read_once(&self) -> Option<HistoryEvent> {
        let size = usize::try_from(self.size).ok()?;
        if size > LARGE {
            return None;
        }
        // With room for one more, to see that nothing follows.
        let mut bytes = vec![0; size + 1];
        let read = fs::File::open(&self.path).ok()?.read(&mut bytes).ok()?;
        if read != size || bytes.first() != Some(&b'{') {
            return None;
        }
        serde_json::from_slice(&bytes[..size]).ok()
    }
}

/// A file with more bytes than this is not read in one go.
const LARGE: usize = 64 * 1024;

/// How many files are read at a time. On a network drive that is waiting more than work.
const AT_ONCE: usize = 8;

/// So few files are read one after the other.
const FEW: usize = 32;

/// Reads the events in these files. One that has none is left out.
fn read_all(new: &[New]) -> Vec<(OsString, Held)> {
    let read = |some: &[New]| some.iter().filter_map(New::read).collect::<Vec<_>>();
    if new.len() <= FEW {
        return read(new);
    }
    std::thread::scope(|scope| {
        let begin = |some| {
            let thread = std::thread::Builder::new().spawn_scoped(scope, move || read(some));
            (some, thread.ok())
        };
        let parts = new.chunks(new.len().div_ceil(AT_ONCE)).map(begin);
        let parts: Vec<_> = parts.collect();
        let mut events = Vec::with_capacity(new.len());
        for (some, thread) in parts {
            // Where no more threads can be had, it is done here.
            let done = thread.and_then(|thread| thread.join().ok());
            events.extend(done.unwrap_or_else(|| read(some)));
        }
        events
    })
}

impl HistoryCache {
    /// How many events could not be read the last time and are left out.
    #[must_use]
    pub const fn unread(&self) -> usize {
        self.unread
    }

    /// Every event of the project at `root`, oldest first, as [`load_history`] reads them.
    ///
    /// # Errors
    ///
    /// Fails when the history folder cannot be read.
    pub fn load(&mut self, root: &Path) -> Result<Vec<HistoryEvent>, Error> {
        if self.root != root {
            *self = Self {
                root: root.to_path_buf(),
                ..Self::default()
            };
        }
        let dir = root.join(DATA_DIR).join(HISTORY_DIR);
        if !dir.is_dir() {
            self.events.clear();
            self.unread = 0;
            return Ok(Vec::new());
        }
        let entries = fs::read_dir(&dir).map_err(|e| Error::io(&dir, e))?;
        let mut events = BTreeMap::new();
        let mut new = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let name = entry.file_name();
            let (size, modified) = entry
                .metadata()
                .map_or((0, None), |meta| (meta.len(), meta.modified().ok()));
            let known = self.events.remove(&name).filter(|held| {
                modified.is_some() && (held.size, held.modified) == (size, modified)
            });
            if let Some(held) = known {
                events.insert(name, held);
            } else {
                new.push(New {
                    path,
                    name,
                    size,
                    modified,
                });
            }
        }
        let read = read_all(&new);
        self.unread = new.len() - read.len();
        events.extend(read);
        self.events = events;
        Ok(self
            .events
            .values()
            .map(|held| held.event.clone())
            .collect())
    }
}

/// Every event of the project at `root`, oldest first.
///
/// # Errors
///
/// Fails when the history folder cannot be read.
pub fn load_history(root: &Path) -> Result<Vec<HistoryEvent>, Error> {
    HistoryCache::default().load(root)
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The project's history: one file per event, written once and never changed.

use std::ffi::OsString;

use super::{BTreeMap, DATA_DIR, Error, HISTORY_DIR, HistoryEvent, Path, PathBuf, SystemTime, fs};

/// The events already read, so that reading the history again only opens the files that are new.
#[derive(Debug, Default)]
pub struct HistoryCache {
    root: PathBuf,
    events: BTreeMap<OsString, Held>,
}

/// One event and the size and time its file had. A file that differs since is read again.
#[derive(Debug)]
struct Held {
    size: u64,
    modified: Option<SystemTime>,
    event: HistoryEvent,
}

impl HistoryCache {
    /// Every event of the project at `root`, oldest first, as [`load_history`] reads them.
    ///
    /// # Errors
    ///
    /// Fails when the history folder cannot be read.
    pub fn load(&mut self, root: &Path) -> Result<Vec<HistoryEvent>, Error> {
        if self.root != root {
            *self = Self {
                root: root.to_path_buf(),
                events: BTreeMap::new(),
            };
        }
        let dir = root.join(DATA_DIR).join(HISTORY_DIR);
        if !dir.is_dir() {
            self.events.clear();
            return Ok(Vec::new());
        }
        let entries = fs::read_dir(&dir).map_err(|e| Error::io(&dir, e))?;
        let mut events = BTreeMap::new();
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
            let held = known.or_else(|| {
                Some(Held {
                    size,
                    modified,
                    event: super::read_json(&path).ok()?,
                })
            });
            if let Some(held) = held {
                events.insert(name, held);
            }
        }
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

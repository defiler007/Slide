// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Entries of the history that could not be written right after what they tell of. That was done and
//! counts, so they wait here and are written later, under the time at which it was done.

use super::{
    BTreeMap, DATA_DIR, Error, HISTORY_DIR, HistoryEvent, LazyLock, Mutex, Path, PathBuf,
    make_inside, write_json,
};

/// By project, and then by the name of the file.
static LATE: LazyLock<Mutex<BTreeMap<PathBuf, BTreeMap<String, HistoryEvent>>>> =
    LazyLock::new(Mutex::default);

/// Writes an entry into the file `name`, with those that wait. If it cannot be written now, it
/// waits too.
pub(super) fn note(root: &Path, name: String, event: HistoryEvent) -> Result<(), Error> {
    // While the others cannot be written, this one cannot either.
    let written = write_late_history(root) == 0;
    match written.then(|| write(root, &name, &event)) {
        None | Some(Err(Error::Io { .. })) => {
            LATE.lock()
                .entry(root.to_path_buf())
                .or_default()
                .insert(name, event);
            Ok(())
        }
        Some(done) => done,
    }
}

/// Writes an entry into the file `name`, or fails.
pub(super) fn write(root: &Path, name: &str, event: &HistoryEvent) -> Result<(), Error> {
    let dir = root.join(DATA_DIR).join(HISTORY_DIR);
    make_inside(&dir)?;
    write_json(&dir.join(name), event)
}

/// Writes the entries of the project at `root` that wait. Returns how many still do.
pub fn write_late_history(root: &Path) -> usize {
    // Not under the lock: on a network drive that is away it takes long.
    let waiting = LATE.lock().get(root).cloned().unwrap_or_default();
    for (name, event) in &waiting {
        if write(root, name, event).is_err() {
            break;
        }
        if let Some(late) = LATE.lock().get_mut(root) {
            late.remove(name);
        }
    }
    let mut all = LATE.lock();
    all.retain(|_, late| !late.is_empty());
    all.get(root).map_or(0, BTreeMap::len)
}

/// The projects that entries of the history wait for, with these.
#[must_use]
pub fn late_history() -> Vec<(PathBuf, Vec<HistoryEvent>)> {
    let all = LATE.lock();
    let events = |late: &BTreeMap<String, HistoryEvent>| late.values().cloned().collect();
    all.iter()
        .map(|(root, late)| (root.clone(), events(late)))
        .collect()
}

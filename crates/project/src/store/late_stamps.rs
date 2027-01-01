// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Checksums of files that Slide saved and that could not be recorded right then, as another
//! program held the record or a lock was left behind. They are recorded the next time: without them
//! what was saved here would be shown as changed outside Slide.

use super::{
    Actor, BTreeMap, CHECKSUM_LOCK, ChecksumFile, FileFacts, HashMap, LazyLock, Mutex, Path,
    PathBuf, lock_shared, place_in, read_checksums, stamp_of, unix_now, write_checksums,
};

/// What a file was like when it was saved here, and by whom.
struct Late {
    hash: String,
    facts: FileFacts,
    actor: Actor,
    at: u64,
    /// It changed while that person had it open.
    open: bool,
}

/// By project and then by file.
static LATE: LazyLock<Mutex<HashMap<PathBuf, BTreeMap<String, Late>>>> =
    LazyLock::new(Mutex::default);

/// Keeps what `actor` saved for the next time.
pub(super) fn keep(
    root: &Path,
    saved: impl IntoIterator<Item = (String, (String, FileFacts))>,
    actor: &Actor,
    open: bool,
) {
    let saved = saved.into_iter().map(|(key, (hash, facts))| {
        let late = Late {
            hash,
            facts,
            actor: actor.clone(),
            at: unix_now(),
            open,
        };
        (key, late)
    });
    let saved: Vec<_> = saved.collect();
    LATE.lock()
        .entry(root.to_path_buf())
        .or_default()
        .extend(saved);
}

/// Puts what was kept into the record `file`, and writes it. For whoever holds the record's lock.
/// Whether it is written; if not, all that was kept still is.
pub(super) fn write_with(root: &Path, file: &mut ChecksumFile) -> bool {
    let late = LATE.lock().remove(root).unwrap_or_default();
    for (key, late) in &late {
        let is_newer = file.items.get(key).is_none_or(|held| held.at <= late.at);
        // One that was moved or deleted since has nothing to record.
        if is_newer && place_in(root, key).is_some_and(|path| path.is_file()) {
            let mut stamp = stamp_of(late.facts, &late.hash, Some(&late.actor), file.sealed);
            stamp.at = late.at;
            stamp.open = late.open;
            file.items.insert(key.clone(), stamp);
        }
    }
    let written = write_checksums(root, file);
    if !written && !late.is_empty() {
        let newer = LATE.lock().insert(root.to_path_buf(), late);
        if let Some(newer) = newer {
            LATE.lock()
                .entry(root.to_path_buf())
                .or_default()
                .extend(newer);
        }
    }
    written
}

/// Records what was kept, if there is anything.
pub(super) fn catch_up(root: &Path) {
    if !LATE.lock().contains_key(root) {
        return;
    }
    let Ok(_lock) = lock_shared(root, CHECKSUM_LOCK) else {
        return;
    };
    let (mut file, trusted) = read_checksums(root);
    if trusted {
        write_with(root, &mut file);
    }
}

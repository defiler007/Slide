// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What saves leave behind when Slide or the computer stops in the middle of them: hidden files
//! with a name that only Slide gives, `.<id>.tmp`, and folders with what an update had fetched.

use std::ffi::OsStr;
use std::time::Duration;

use super::links::is_link;
use super::{
    Actor, DATA_DIR, Error, MemberStatus, Path, Role, SystemTime, docs_dir, fs, load_writable,
    require_identity,
};
use crate::lock::time_at;

/// No save takes that long, not even on a computer that slept in the middle of it.
const OLD: Duration = Duration::from_hours(24);

/// How the names of folders begin that updates fetch files into.
pub(super) const FETCHED: &str = "update-";

/// Deletes what saves left behind in the project at `root` more than a day ago. Nothing else has
/// names like that, and nothing outside the folders of the project is touched: links are not
/// followed, and another project among the documents is left to whoever opens that. Returns how
/// many files went.
///
/// # Errors
///
/// Fails for someone who may not write in the project, and if it is archived or cannot be read.
pub fn clear_leftovers(root: &Path, actor: &Actor) -> Result<usize, Error> {
    require_identity(actor)?;
    let state = load_writable(root)?.state;
    let member = state.member(&actor.account);
    if member
        .is_none_or(|member| member.status != MemberStatus::Approved || member.role == Role::Viewer)
    {
        return Err(Error::ChecklistLocked);
    }
    let data = root.join(DATA_DIR);
    // By the clock of the disk: that of this computer may be wrong.
    let Some(before) = time_at(&data).checked_sub(OLD) else {
        return Ok(0);
    };
    let clear = Clear { before };
    let mut gone = clear.files(root) + clear.documents(&docs_dir(root)) + clear.files(&data);
    for entry in fs::read_dir(&data).into_iter().flatten().flatten() {
        if is_link(&entry) || !entry.path().is_dir() {
            continue;
        }
        if entry.file_name().to_string_lossy().starts_with(FETCHED) {
            if clear.is_old(&entry) {
                gone += remove_fetched(&entry.path());
            }
        } else {
            gone += clear.files(&entry.path());
        }
    }
    Ok(gone)
}

/// Deletes what was written last before this time.
struct Clear {
    before: SystemTime,
}

impl Clear {
    fn is_old(&self, entry: &fs::DirEntry) -> bool {
        let Ok(meta) = entry.metadata() else {
            return false;
        };
        // A copy has the time of what it was copied from, but it was made when it was.
        meta.modified().is_ok_and(|at| at < self.before)
            && meta.created().ok().is_none_or(|at| at < self.before)
    }

    /// Those right in `folder`.
    fn files(&self, folder: &Path) -> usize {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let own = entries.filter(|entry| is_own(&entry.file_name()));
        let old = own.filter(|entry| is_file(entry) && self.is_old(entry));
        old.filter(|entry| fs::remove_file(entry.path()).is_ok())
            .count()
    }

    /// Those in `folder` and all folders in it.
    fn documents(&self, folder: &Path) -> usize {
        let mut gone = self.files(folder);
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if !is_link(&entry) && path.is_dir() && !path.join(DATA_DIR).exists() {
                gone += self.documents(&path);
            }
        }
        gone
    }
}

/// Deletes the folder of an update, which has only files that are named by their number.
fn remove_fetched(folder: &Path) -> usize {
    let Ok(entries) = fs::read_dir(folder) else {
        return 0;
    };
    let entries: Vec<_> = entries.flatten().collect();
    let own = |entry: &fs::DirEntry| {
        let name = entry.file_name();
        is_file(entry)
            && name
                .to_string_lossy()
                .bytes()
                .all(|sign| sign.is_ascii_digit())
    };
    if !entries.iter().all(own) {
        return 0;
    }
    let paths = entries.iter().map(fs::DirEntry::path);
    let gone = paths.filter(|path| fs::remove_file(path).is_ok()).count();
    // Only if it is empty now.
    let _ = fs::remove_dir(folder);
    gone
}

fn is_file(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_file())
}

/// Whether it is `.<id>.tmp`, with an id as [`crate::ids::new_id`] makes them.
fn is_own(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    let id = name
        .strip_prefix('.')
        .and_then(|name| name.strip_suffix(".tmp"));
    id.is_some_and(crate::ids::is_made)
}

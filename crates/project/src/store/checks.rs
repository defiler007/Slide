// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What the recorded checksums can say beyond one file: files gone without Slide, and a record
//! that is itself missing or damaged.

use super::{
    Actor, BTreeMap, CHECKSUM_LOCK, ChecksumFile, Error, FileFacts, MemberStatus, PROJECT_LOCK,
    Path, PathBuf, Records, Role, SealedChecksums, append_history, checksum_path, collect_files,
    docs_dir, every_file, file_facts, file_was_opened, fs, hash_file, inside_project, load_project,
    load_writable, lock_shared, new_stamp, open_checksums, place_in, read_checksums, read_soon,
    require_structure, signoff_key, stamp_fresh, stamp_matches_file, write_checksums,
    write_project_state,
};

/// Documents Slide knows that are no longer there, though nobody moved or deleted them in Slide.
#[must_use]
pub fn missing_files(root: &Path) -> Vec<PathBuf> {
    missing_but(root, |_| false)
}

/// [`missing_files`], for when those whose keys are `found` were just seen to be there. Any other is
/// looked for: it can be there in other capitals, or have come since.
pub(super) fn missing_but(root: &Path, found: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    // A project folder that cannot be reached is not a project whose files were deleted.
    if fs::read_dir(docs_dir(root)).is_err() {
        return Vec::new();
    }
    let (file, trusted) = read_checksums(root);
    if !trusted {
        return Vec::new();
    }
    file.items
        .keys()
        .filter(|key| !found(key))
        .filter(|key| !super::is_passing(key.rsplit('/').next().unwrap_or(key)))
        .filter_map(|key| place_in(root, key))
        .filter(|path| matches!(path.try_exists(), Ok(false)))
        .collect()
}

/// Accepts that these documents are gone, and records it. One that is there again is left alone.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the history cannot be written.
pub fn forget_missing(root: &Path, paths: &[PathBuf], actor: &Actor) -> Result<(), Error> {
    require_structure(root, actor)?;
    for path in paths {
        if !matches!(path.try_exists(), Ok(false)) {
            continue;
        }
        let marks = Records::hold(root)?.relocate(path, None)?;
        let key = signoff_key(root, path);
        let detail = match super::told::signed_by(&marks.signoffs, &key) {
            Some(who) => format!("removed outside Slide, signed off by {who}"),
            None => "removed outside Slide".to_owned(),
        };
        append_history(root, actor, "missing", &key, &detail)?;
    }
    Ok(())
}

/// The keys of the files at `path` that are not as they were recorded, and that nobody has open from
/// the project: whoever that is accounts for theirs later.
pub(super) fn changed_outside(root: &Path, path: &Path) -> Vec<String> {
    if !path.exists() {
        return Vec::new();
    }
    // What was saved here and could not be recorded yet is no change from outside.
    super::late_stamps::catch_up(root);
    let (file, trusted) = read_checksums(root);
    if !trusted {
        return Vec::new();
    }
    let mut paths = Vec::new();
    every_file(path, &mut paths);
    paths.retain(|path| inside_project(root, path));
    let changed = |path: PathBuf| {
        let key = signoff_key(root, &path);
        let stamp = file.items.get(&key)?;
        let FileFacts { size, mtime, ctime } = file_facts(&path);
        if stamp_fresh(stamp, size, mtime, ctime) {
            return None;
        }
        let same = stamp_matches_file(&path, stamp, &hash_file(&path)?, file.sealed, &mut |_| {});
        (!same && !file_was_opened(root, &key)).then_some(key)
    };
    paths.into_iter().filter_map(changed).collect()
}

/// Says in the history that these were changed by nobody knows whom. What covers the change, such as
/// a save over it, takes its warning away.
pub(super) fn note_outside(root: &Path, keys: &[String]) -> Result<(), Error> {
    for key in keys {
        let nobody = Actor::nobody();
        append_history(root, &nobody, "outside", key, "changed outside Slide")?;
    }
    Ok(())
}

/// Of how many new files in a folder each has a line of its own in the history.
const TOLD_ALONE: usize = 20;

/// Says in the history that `who` found these new files.
pub(super) fn note_found(root: &Path, keys: &[String], who: &Actor) {
    let mut folders: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for key in keys {
        let folder = key.rsplit_once('/').map_or("", |(folder, _)| folder);
        folders.entry(folder).or_default().push(key);
    }
    let say = |target: &str, detail: &str| {
        // They are recorded by now, and stay so.
        let _ = append_history(root, who, "found", target, detail);
    };
    for (folder, keys) in folders {
        if keys.len() > TOLD_ALONE {
            say(folder, &format!("found new files: {}", keys.len()));
        } else {
            for key in keys {
                say(key, "found a new file");
            }
        }
    }
}

/// The recorded checksums as they are on disk.
pub(super) enum Record {
    /// Read, or a new project's that has none yet.
    Read(ChecksumFile),
    /// Missing though the project had them, or damaged.
    Lost,
    /// Not readable just now, such as while a network drive is away.
    Unreachable,
}

pub(super) fn read_record(root: &Path) -> Record {
    let bytes = match read_soon(&checksum_path(root)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return if checks_were_kept(root) {
                Record::Lost
            } else {
                Record::Read(ChecksumFile::default())
            };
        }
        Err(_) => return Record::Unreachable,
    };
    if let Ok(sealed) = serde_json::from_slice::<SealedChecksums>(&bytes) {
        return open_checksums(&sealed).map_or(Record::Lost, Record::Read);
    }
    match serde_json::from_slice::<ChecksumFile>(&bytes) {
        Ok(file) if file.inventoried || !checks_were_kept(root) => Record::Read(file),
        _ => Record::Lost,
    }
}

/// Whether the checksums the project once had are missing or damaged, so that nothing can be said
/// about changes made outside Slide.
#[must_use]
pub fn checks_lost(root: &Path) -> bool {
    matches!(read_record(root), Record::Lost)
}

/// Whether this project has had its documents recorded before.
pub(super) fn checks_were_kept(root: &Path) -> bool {
    load_project(root).is_ok_and(|project| project.state.checks_kept)
}

/// Notes in the project that its documents are recorded, so that losing the record shows.
pub(super) fn note_checks_kept(root: &Path) {
    if checks_were_kept(root) {
        return;
    }
    let Ok(_lock) = lock_shared(root, PROJECT_LOCK) else {
        return;
    };
    if let Ok(mut project) = load_writable(root)
        && !project.state.checks_kept
    {
        project.state.checks_kept = true;
        let _ = write_project_state(root, &project.state);
    }
}

/// Records every document as it is now, in place of a record that was lost.
///
/// # Errors
///
/// Fails when the record is not lost, or when `actor` is not an administrator.
pub fn rebuild_checks(root: &Path, actor: &Actor) -> Result<(), Error> {
    let project = load_writable(root)?;
    if !project
        .state
        .member(&actor.account)
        .is_some_and(|member| member.role == Role::Admin && member.status == MemberStatus::Approved)
    {
        return Err(Error::NotAdmin);
    }
    if !checks_lost(root) {
        return Ok(());
    }
    let mut paths = Vec::new();
    collect_files(&docs_dir(root), &mut paths);
    let mut items = BTreeMap::new();
    for path in paths {
        if let Some(hash) = hash_file(&path) {
            items.insert(
                signoff_key(root, &path),
                new_stamp(&path, &hash, Some(actor), true),
            );
        }
    }
    let lock = lock_shared(root, CHECKSUM_LOCK)?;
    if !checks_lost(root) {
        return Ok(());
    }
    write_checksums(
        root,
        &mut ChecksumFile {
            inventoried: true,
            sealed: true,
            items,
        },
    );
    drop(lock);
    append_history(
        root,
        actor,
        "checks",
        "",
        "accepted the files as they are, as the record of their checks was lost",
    )
}

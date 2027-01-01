// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a sign-off means: a signed checklist is locked until someone unlocks it, the project's
//! sign-off policies, and archiving.

use super::members::known;
use super::{
    Actor, BTreeMap, DATA_DIR, Deserialize, Error, ItemSignOff, MemberStatus, PROJECT_LOCK, Path,
    ProjectState, Role, SIGNOFF_LOCK, Serialize, append_history_now, collect_files,
    find_project_root, hash_file, load_project, load_writable, lock_shared, project_state_path,
    read_signoffs, require_identity, seal_hash, sign_matches_file, signoff_key, signoff_path,
    unix_now, write_told,
};
use std::collections::BTreeSet;

/// A signed checklist opened for changes again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Unlock {
    account: String,
    name: String,
    at: u64,
    #[serde(default)]
    reason: String,
}

/// Keys (path relative to the project root) of the checklists a sign-off keeps from changing.
///
/// # Errors
///
/// Fails when the sign-offs cannot be read: any checklist may be signed then.
pub fn locked_lists(root: &Path) -> Result<BTreeSet<String>, Error> {
    let file = read_signoffs(root)?;
    Ok(file
        .items
        .iter()
        .filter(|(key, _)| super::is_list_path(Path::new(key)))
        .filter(|(key, _)| !file.unlocked.contains_key(*key))
        .map(|(key, _)| key.clone())
        .collect())
}

/// Whether a sign-off keeps the checklist at `path` from changing, or may do so because the
/// sign-offs cannot be read.
#[must_use]
pub fn list_is_locked(root: &Path, path: &Path) -> bool {
    locked_lists(root).map_or(true, |locked| holds_key(&locked, &signoff_key(root, path)))
}

/// Whether one of the `keys` is of the item with this `key`. On Windows an item keeps being the
/// same one when only the capitals in its name change, and a page can still have it as it was.
#[must_use]
pub fn holds_key(keys: &BTreeSet<String>, key: &str) -> bool {
    let same = |held: &String| held.to_lowercase() == key.to_lowercase();
    keys.contains(key) || (cfg!(windows) && keys.iter().any(same))
}

/// The key that `items` have an item with this `key` by, as [`holds_key`] tells them apart, or this
/// one if they do not have it.
pub(super) fn held_key<V>(items: &BTreeMap<String, V>, key: String) -> String {
    if items.contains_key(&key) || !cfg!(windows) {
        return key;
    }
    let mut held = items.keys();
    let held = held.find(|held| held.to_lowercase() == key.to_lowercase());
    held.cloned().unwrap_or(key)
}

/// Whether `actor` may unlock a checklist with these sign-offs.
#[must_use]
pub fn may_unlock(state: &ProjectState, actor: &Actor, marks: &[ItemSignOff]) -> bool {
    if state.archived.is_some() {
        return false;
    }
    let Some(member) = state.member(&actor.account) else {
        return false;
    };
    member.status == MemberStatus::Approved
        && member.role != Role::Viewer
        && (state.policies.unlock_anyone
            || member.role == Role::Admin
            || marks
                .iter()
                .any(|mark| mark.account.eq_ignore_ascii_case(&actor.account)))
}

/// Whether `actor` may open a checklist with these sign-offs where nobody asks for a reason.
///
/// # Errors
///
/// Fails when `actor` may not unlock it, or the project wants to know why.
pub(super) fn may_open_unasked(
    state: &ProjectState,
    actor: &Actor,
    marks: &[ItemSignOff],
) -> Result<(), Error> {
    if !may_unlock(state, actor, marks) {
        return Err(Error::UnlockRefused);
    }
    if state.policies.unlock_needs_reason {
        return Err(Error::SignedLocked);
    }
    Ok(())
}

/// Opens a signed checklist for changes. Its sign-offs stay; signing it again locks it again.
///
/// # Errors
///
/// Fails when the project does not let `actor` unlock, when it wants a reason and `reason` is
/// empty, or when the file cannot be written.
pub fn unlock_checklist(path: &Path, reason: &str, actor: &Actor) -> Result<(), Error> {
    require_identity(actor)?;
    let root = find_project_root(path).ok_or_else(|| Error::NotProject(path.to_path_buf()))?;
    let state = load_writable(&root)?.state;
    let key = signoff_key(&root, path);
    let reason = reason.trim();
    let lock = lock_shared(&root, SIGNOFF_LOCK)?;
    let mut file = read_signoffs(&root)?;
    let key = held_key(&file.items, key);
    let marks = file
        .items
        .get(&key)
        .map_or_default(|marks| marks.clone().into_vec());
    if !may_unlock(&state, actor, &marks) {
        return Err(Error::UnlockRefused);
    }
    if state.policies.unlock_needs_reason && reason.is_empty() {
        return Err(Error::ReasonRequired);
    }
    if marks.is_empty() {
        return Ok(());
    }
    let actor = &known(&state, actor);
    file.unlocked.insert(
        key.clone(),
        Unlock {
            account: actor.account.clone(),
            name: actor.name.clone(),
            at: unix_now(),
            reason: reason.to_owned(),
        },
    );
    let detail = if reason.is_empty() {
        "unlocked a signed checklist".to_owned()
    } else {
        format!("unlocked a signed checklist: {reason}")
    };
    write_told(&root, &signoff_path(&root), &file, || {
        append_history_now(&root, actor, "unlock", &key, &detail)
    })?;
    drop(lock);
    // Only tidied up: signing it again does so too.
    let _ = super::frozen::thaw(&root, path);
    let _ = super::tags::catch_up(&root, path, actor);
    Ok(())
}

/// Checks the project's rules on who signs, and in what order, before `actor` signs `path`.
pub(super) fn check_sign_policies(
    state: &ProjectState,
    path: &Path,
    actor: &Actor,
    sign_role: &str,
    digest: &str,
    marks: &[ItemSignOff],
) -> Result<(), Error> {
    let policies = &state.policies;
    let other = match sign_role {
        "preparer" => "reviewer",
        "reviewer" => "preparer",
        _ => return Ok(()),
    };
    if !policies.same_person_prepare_review
        && marks.iter().any(|mark| {
            sign_role_of(mark) == other && mark.account.eq_ignore_ascii_case(&actor.account)
        })
    {
        return Err(Error::SamePerson);
    }
    if policies.sign_off_order_matters
        && sign_role == "reviewer"
        && state.sign_rules.role("preparer").is_some()
        && !marks
            .iter()
            .any(|mark| sign_role_of(mark) == "preparer" && sign_is_current(path, mark, digest))
    {
        return Err(Error::PreparerFirst);
    }
    Ok(())
}

/// The sign role of a mark; older marks only know the member's role.
pub(super) fn sign_role_of(mark: &ItemSignOff) -> &str {
    if mark.sign_role.is_empty() {
        super::sign_role_for(mark.role)
    } else {
        &mark.sign_role
    }
}

/// Whether what `mark` signed is what is there now. `digest` is the item's own, not sealed.
fn sign_is_current(path: &Path, mark: &ItemSignOff, digest: &str) -> bool {
    mark.hash.is_empty() || (!mark.outdated && is_about(path, mark, digest))
}

/// Whether `mark` signed the item with this `digest`, which is not sealed.
pub(super) fn is_about(path: &Path, mark: &ItemSignOff, digest: &str) -> bool {
    if path.is_dir() {
        mark.hash == seal_hash(digest)
    } else {
        sign_matches_file(path, mark, digest, &mut |_| {})
    }
}

/// One digest over a folder: every file in it by its place in the folder and its sealed checksum.
pub(super) fn folder_digest<'a>(files: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut hasher = crc32fast::Hasher::new();
    let mut count = 0_u64;
    for (place, sealed) in files {
        hasher.update(place.as_bytes());
        hasher.update(&[0]);
        hasher.update(sealed.as_bytes());
        hasher.update(&[0]);
        count += 1;
    }
    format!("{:08x}-{count}", hasher.finalize())
}

/// [`folder_digest`] of the folder at `path` as it is on disk, or [`Error::Busy`] while a file in it
/// cannot be read.
pub(super) fn read_folder_digest(root: &Path, path: &Path) -> Result<String, Error> {
    let prefix = format!("{}/", signoff_key(root, path));
    let mut paths = Vec::new();
    collect_files(path, &mut paths);
    let files: BTreeMap<String, String> = paths
        .iter()
        .map(|file| {
            let key = signoff_key(root, file);
            let place = key.strip_prefix(&prefix).unwrap_or(&key).to_owned();
            let crc = hash_file(file).ok_or(Error::Busy)?;
            Ok((place, seal_hash(&crc)))
        })
        .collect::<Result<_, Error>>()?;
    Ok(folder_digest(
        files.iter().map(|(place, sealed)| (&**place, &**sealed)),
    ))
}

/// Whether `actor` may archive the project.
#[must_use]
pub fn may_archive(state: &ProjectState, actor: &Actor) -> bool {
    state.archived.is_none()
        && state.library.is_none()
        && state.member(&actor.account).is_some_and(|member| {
            member.status == MemberStatus::Approved
                && (member.role == Role::Admin
                    || (state.policies.archive_anyone && member.role != Role::Viewer))
        })
}

/// Closes the project for good: it can be read, but nothing in it can be changed any more.
///
/// # Errors
///
/// Fails when the project does not let `actor` archive it or the file cannot be written.
pub fn archive_project(root: &Path, actor: &Actor) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut project = load_writable(root)?;
    if !may_archive(&project.state, actor) {
        return Err(match project.state.member(&actor.account) {
            None => Error::NotMember,
            Some(member) if member.status != MemberStatus::Approved => Error::RolePending,
            Some(_) => Error::ArchiveRefused,
        });
    }
    let actor = &known(&project.state, actor);
    project.state.archived = Some(crate::Archived {
        account: actor.account.clone(),
        name: actor.name.clone(),
        at: unix_now(),
    });
    write_told(root, &project_state_path(root), &project.state, || {
        append_history_now(root, actor, "archive", "", "archived the project")
    })?;
    Ok(project.state)
}

/// Whether the project was archived. One that cannot be read is not said to be.
pub(super) fn is_archived(root: &Path) -> bool {
    root.join(DATA_DIR).is_dir()
        && load_project(root).is_ok_and(|project| project.state.archived.is_some())
}

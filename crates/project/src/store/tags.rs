// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Deleting a tag of the project.
//!
//! It goes from all that is not signed: what has it, the rules that hide by it, and the formulas
//! that go by it, which say that it is missing. A signed checklist stays as it was signed, and is
//! rid of the tag as soon as it is unlocked. Its number is never given to another tag: something
//! that was in the bin meanwhile would have that one.

use std::path::{Path, PathBuf};

use super::copies::{drop_tags, used_tags};
use super::{
    Actor, Checklist, Error, PROJECT_LOCK, ProjectState, append_history, frozen, list_checklists,
    load_checklist, load_project, load_writable, lock_checklist, lock_shared, locked_lists,
    require_project_edit, signing, signoff_key, stamp_path, write_list, write_project_state,
};
use crate::format::{AnswerType, StepRule};
use crate::table::{Book, tags_in};

/// Where a tag is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagUses {
    /// Files, folders, checklists, groups, steps and cells that have it.
    pub items: usize,
    /// Rules that hide what has it.
    pub rules: usize,
    /// Formulas that go by it.
    pub formulas: usize,
}

/// Where the tag with this `id` is used in the project with this `state` and these `lists`.
#[must_use]
pub fn tag_uses(state: &ProjectState, lists: &[&Checklist], id: u64) -> TagUses {
    let has = |tags: &[u64]| usize::from(tags.contains(&id));
    let rules = |rules: &[StepRule]| -> usize { rules.iter().map(|rule| has(&rule.tags)).sum() };
    let mut out = TagUses {
        items: state.file_tags.values().map(|tags| has(tags)).sum(),
        ..TagUses::default()
    };
    let book = Book::of_lists(lists.iter().copied());
    for list in lists {
        for group in &list.groups {
            out.items += has(&group.tags);
            out.rules += rules(&group.rules);
            for step in &group.steps {
                out.items += has(&step.tags);
                out.rules += rules(&step.rules);
                // One without a table is there with its answer, which has the tags of the step.
                if step.answer_type == AnswerType::Table {
                    out.items += book.cells_with(id, &step.id);
                }
            }
        }
        let formulas = book.formulas_of(list);
        out.formulas += formulas
            .filter(|(_, _, formula)| tags_in(formula).any(|tag| tag == id))
            .count();
    }
    out
}

/// The id for a new tag: one that no other tag has or had.
pub(super) fn next_tag(state: &ProjectState) -> u64 {
    let held = state.tags.iter().map(|tag| tag.id);
    let placed = state.file_tags.values().flatten().copied();
    let all = held.chain(placed).chain(state.retired_tags.iter().copied());
    all.max().unwrap_or(0).saturating_add(1)
}

/// Deletes the tag with this `id`.
///
/// # Errors
///
/// Fails when the role cannot edit the project, or a checklist or the project cannot be written.
/// The tag is there then, and can be deleted again.
pub fn delete_project_tag(root: &Path, id: u64, actor: &Actor) -> Result<ProjectState, Error> {
    require_project_edit(root, actor)?;
    let state = load_project(root)?.state;
    // Someone else did.
    let Some(tag) = state.tags.iter().find(|tag| tag.id == id) else {
        return Ok(state);
    };
    let lists = list_checklists(root);
    let locked = locked_lists(root)?;
    let is_open = |path: &Path| !signing::holds_key(&locked, &signoff_key(root, path));
    let changes: Vec<(PathBuf, Option<Checklist>)> = lists
        .iter()
        .filter(|(path, _)| is_open(path))
        .filter_map(|(path, list)| {
            let mut next = list.clone();
            drop_tags(&mut next, &[id]).then(|| (path.clone(), Some(next)))
        })
        .collect();
    frozen::keep_results(root, &changes, actor, &lists)?;
    for (path, _) in &changes {
        match take_out(root, path, &[id], actor, false) {
            // Signed meanwhile: it stays as that.
            Ok(()) | Err(Error::SignedLocked) => {}
            Err(_) if !path.exists() => {}
            Err(error) => return Err(error),
        }
    }
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut project = load_writable(root)?;
    let state = &mut project.state;
    state.tags.retain(|held| held.id != id);
    if !state.retired_tags.contains(&id) {
        state.retired_tags.push(id);
    }
    if !tag.guid.is_empty() {
        state.retired_guids.push(tag.guid.clone());
    }
    state.origins.tags.retain(|from| from.here != id);
    state.file_tags.retain(|_, tags| {
        tags.retain(|held| *held != id);
        !tags.is_empty()
    });
    write_project_state(root, state)?;
    append_history(
        root,
        actor,
        "delete_tag",
        &tag.name,
        "deleted a project tag",
    )?;
    Ok(project.state)
}

/// Takes the tags that were deleted while the checklist at `path` was signed out of it.
pub(super) fn catch_up(root: &Path, path: &Path, actor: &Actor) -> Result<(), Error> {
    let retired = load_project(root)?.state.retired_tags;
    if retired.is_empty() || !super::is_list_path(path) {
        return Ok(());
    }
    let used = used_tags(&load_checklist(path)?);
    if retired.iter().any(|tag| used.contains(tag)) {
        take_out(root, path, &retired, actor, true)?;
    }
    Ok(())
}

/// Takes these `tags` out of the checklist at `path`. With `keep`, signed ones elsewhere keep what
/// they come to with them.
fn take_out(
    root: &Path,
    path: &Path,
    tags: &[u64],
    actor: &Actor,
    keep: bool,
) -> Result<(), Error> {
    let _lock = lock_checklist(path, root)?.kept();
    let mut list = load_checklist(path)?;
    let before = list.clone();
    if drop_tags(&mut list, tags) {
        if keep {
            frozen::before_write(root, path, &before, &list, actor)?;
        }
        list.revision = list.revision.saturating_add(1);
        write_list(root, path, &mut list)?;
        stamp_path(root, path, actor);
    }
    Ok(())
}

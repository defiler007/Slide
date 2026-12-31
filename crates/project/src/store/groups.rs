// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking a whole group out of a checklist.

use super::{
    Actor, Checklist, ChecklistRight, Error, Path, append_history, frozen, load_checklist,
    lock_checklist, require_right, stamp_path, write_list,
};

/// Removes a group with the steps in it. `known` are the ids of those the caller saw there: one
/// that someone else added since stays, and so does the group then.
///
/// # Errors
///
/// Fails when the role cannot remove steps, a step of the group is complete, or the file cannot be
/// written.
pub fn delete_group(
    path: &Path,
    group_id: &str,
    known: &[String],
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::RemoveSteps)?;
    let _lock = lock_checklist(path, &root)?.kept();
    let mut list = load_checklist(path)?;
    let Some(at) = list.groups.iter().position(|group| group.id == group_id) else {
        // Someone else deleted it already.
        return Ok(list);
    };
    let group = &list.groups[at];
    if group.steps.iter().any(|step| step.answer.complete) {
        return Err(Error::StepComplete);
    }
    let title = group.title.clone();
    let was = list.clone();
    list.groups[at]
        .steps
        .retain(|step| !known.contains(&step.id));
    if list.groups[at].steps.is_empty() {
        list.groups.remove(at);
    }
    list.revision = list.revision.saturating_add(1);
    frozen::before_write(&root, path, &was, &list, actor)?;
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "delete_group", &title, "deleted a group")?;
    Ok(list)
}

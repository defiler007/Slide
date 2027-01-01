// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How a project writes numbers and dates.

use std::path::{Path, PathBuf};

use super::{
    DATA_DIR, Error, FileLock, LOCKS_DIR, append_history, load_writable, require_identity,
    write_project_state,
};
use crate::table::answer_figure;
use crate::{Actor, Checklist, MemberStatus, NumberStyle, ProjectState, Role};

/// An answer that is a number, and another one once the project writes numbers differently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherNumber {
    /// The file of its checklist.
    pub path: PathBuf,
    /// The id of the step.
    pub step: String,
    /// The code of the step.
    pub code: String,
    /// The answer, as it was typed.
    pub text: String,
}

/// The answers in `lists` that formulas would take for something else if the project wrote numbers
/// as in `next`. Tables have none of these: what is in their cells is stored in one way for all.
#[must_use]
pub fn other_numbers(
    lists: &[(PathBuf, Checklist)],
    next: Option<&NumberStyle>,
) -> Vec<OtherNumber> {
    let mut out = Vec::new();
    for (path, list) in lists {
        for step in list.groups.iter().flat_map(|group| &group.steps) {
            let Some(value) = &step.answer.value else {
                continue;
            };
            let crate::AnswerValue::Text(text) = value else {
                continue;
            };
            if answer_figure(value, list.numbers.as_ref()) != answer_figure(value, next) {
                out.push(OtherNumber {
                    path: path.clone(),
                    step: step.id.clone(),
                    code: step.code.clone(),
                    text: text.trim().to_owned(),
                });
            }
        }
    }
    out
}

/// Has the project at `root` write numbers and dates like this. Without a style each does as on
/// their own computer. An administrator only.
///
/// # Errors
///
/// Fails when the actor is not an approved administrator, the style is not one that everyone can
/// write in, or the file cannot be written.
pub fn save_numbers(
    root: &Path,
    actor: &Actor,
    numbers: Option<NumberStyle>,
) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_writable(root)?;
    let refuse = |message: &str| Error::Format {
        path: root.to_path_buf(),
        message: message.into(),
    };
    let admin = project.state.member(&actor.account).is_some_and(|member| {
        member.role == Role::Admin && member.status == MemberStatus::Approved
    });
    if !admin {
        return Err(refuse(
            "only an administrator can change how numbers are written",
        ));
    }
    if project.state.library.is_some() {
        return Err(refuse("a library leaves it to the projects"));
    }
    if numbers.is_some_and(|style| !style.is_sound()) {
        return Err(refuse("numbers cannot be told apart like this"));
    }
    if project.state.numbers == numbers {
        return Ok(project.state);
    }
    project.state.numbers = numbers;
    write_project_state(root, &project.state)?;
    let sample = numbers.map_or_default(|style| style.sample());
    append_history(
        root,
        actor,
        "numbers",
        &sample,
        "changed how numbers are written",
    )?;
    Ok(project.state)
}

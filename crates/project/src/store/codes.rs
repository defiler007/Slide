// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The codes of the steps: what a new step gets, and giving the steps of a checklist others.
//!
//! A code is only what people call a step by. Rules and formulas hold its id, wherever they are,
//! so they mean the same step after its code changed.

use std::collections::HashSet;
use std::path::Path;

use super::{
    Actor, append_history, load_checklist, lock_checklist, require_right, stamp_path, write_list,
};
use crate::Error;
use crate::format::{Checklist, ChecklistRight, Step};

/// How many letters of a checklist's title begin the codes of its new steps.
const CODE_LETTERS: usize = 5;

/// How long the beginning of the codes can be.
const LONGEST: usize = 20;

/// Which steps get another code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renumber {
    /// Those without a code, or with that of a step before them.
    Gaps,
    /// All of them, in their order.
    All,
}

/// The code that a step gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCode {
    /// The step.
    pub step_id: String,
    /// The code it has.
    pub was: String,
    /// The code it gets.
    pub code: String,
}

/// What the codes of the steps best begin with in a checklist with this title: what its first word
/// does.
#[must_use]
pub fn recommended_code(title: &str) -> String {
    let mut words = title.split(|c: char| !c.is_alphanumeric());
    let word = words.find(|word| word.chars().any(char::is_alphabetic));
    let start: String = word.unwrap_or("NEW").chars().take(CODE_LETTERS).collect();
    // Some letters are written as several signs in capitals, of which not all are letters.
    let begin = start.to_uppercase();
    begin.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn numbered(begin: &str, n: usize) -> String {
    format!("{begin}-{n:03}")
}

/// The code of the first step of a new checklist with this title.
pub(super) fn first_code(title: &str) -> String {
    numbered(&recommended_code(title), 1)
}

/// What the codes of the steps begin with that Slide gave in this checklist, now or before it was
/// told another beginning, each with its hyphen.
pub(super) fn given_begins(list: &Checklist) -> [String; 2] {
    [recommended_code(&list.title), code_begin(list)].map(|begin| format!("{begin}-"))
}

/// What the codes of new steps begin with: as was chosen for the checklist, or by its title.
#[must_use]
pub fn code_begin(list: &Checklist) -> String {
    if list.code_begin.is_empty() {
        recommended_code(&list.title)
    } else {
        list.code_begin.clone()
    }
}

/// Whether a step of `list` has a code as the new steps of `other` get.
pub(super) fn begins_codes(other: &Checklist, list: &Checklist) -> bool {
    let begin = format!("{}-", code_begin(other));
    steps(list).any(|step| step.code.starts_with(&begin))
}

/// `typed` as the beginning of codes, without a hyphen or number sign at its end. `None` if it
/// cannot be one: formulas name a step by its code, so it has only letters, digits, spaces and
/// `-`, `_`, `.` or `/`.
#[must_use]
pub fn clean_code_begin(typed: &str) -> Option<String> {
    let begin = typed.trim().trim_end_matches(['-', ' ']);
    let fits = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '/');
    let some = begin.chars().any(char::is_alphanumeric);
    (some && begin.chars().count() <= LONGEST && begin.chars().all(fits)).then(|| begin.to_owned())
}

/// Codes are the same whatever their case, as in formulas.
fn key(code: &str) -> String {
    code.trim().to_lowercase()
}

fn steps(list: &Checklist) -> impl Iterator<Item = &Step> {
    list.groups.iter().flat_map(|group| &group.steps)
}

/// The first code with this beginning that is not `taken`, from the number `n` on.
fn free_code(begin: &str, n: &mut usize, taken: &HashSet<String>) -> String {
    loop {
        *n += 1;
        let code = numbered(begin, *n);
        if !taken.contains(&key(&code)) {
            return code;
        }
    }
}

/// The code of a step that is added.
pub(super) fn next_new_code(list: &Checklist) -> String {
    let taken = steps(list).map(|step| key(&step.code)).collect();
    free_code(&code_begin(list), &mut 0, &taken)
}

/// The steps of a checklist whose code changes, with what it becomes, in their order.
#[must_use]
pub fn new_codes(list: &Checklist, begin: &str, which: Renumber) -> Vec<NewCode> {
    let mut taken: HashSet<String> = match which {
        Renumber::Gaps => steps(list).map(|step| key(&step.code)).collect(),
        Renumber::All => HashSet::new(),
    };
    let (mut n, mut seen, mut out) = (0, HashSet::new(), Vec::new());
    for step in steps(list) {
        let held = key(&step.code);
        let keeps = which == Renumber::Gaps && !held.is_empty() && seen.insert(held);
        if keeps {
            continue;
        }
        let code = free_code(begin, &mut n, &taken);
        taken.insert(key(&code));
        if code != step.code {
            out.push(NewCode {
                step_id: step.id.clone(),
                was: step.code.clone(),
                code,
            });
        }
    }
    out
}

/// Gives the steps of a checklist other codes, that begin with `begin`, as those of its new steps
/// do from then on. Completed steps too: what they ask and their answers stay as they are. The
/// history tells which code became which.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist, it is signed, `begin` is no beginning of a code
/// ([`clean_code_begin`]), or the file cannot be written.
pub fn renumber_steps(
    path: &Path,
    begin: &str,
    which: Renumber,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::EditSteps)?;
    let begin = clean_code_begin(begin).ok_or_else(|| Error::Format {
        path: path.to_path_buf(),
        message: "that is no code for steps".into(),
    })?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let codes = new_codes(&list, &begin, which);
    // Without one of its own it follows the title.
    let kept = if begin == recommended_code(&list.title) {
        String::new()
    } else {
        begin
    };
    if codes.is_empty() && kept == list.code_begin {
        return Ok(list);
    }
    list.code_begin = kept;
    let mut told = Vec::new();
    for new in codes {
        let was = if new.was.trim().is_empty() {
            "(none)"
        } else {
            new.was.trim()
        };
        told.push(format!("{was} > {}", new.code));
        if let Some(step) = list.step_mut(&new.step_id) {
            step.code = new.code;
        }
    }
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    let detail = format!("renumbered steps in {}: {}", list.title, told.join(", "));
    append_history(&root, actor, "renumber_steps", &list.id, &detail)?;
    Ok(list)
}

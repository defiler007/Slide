// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Answers tried out in a library, to see what its rules do. They are never written: a project made
//! from the library starts without answers.

use std::collections::HashMap;
use std::sync::LazyLock;

use parking_lot::Mutex;

use super::{Checklist, Path, PathBuf, find_project_root};
use crate::Answer;

/// Answers by step id.
type Answers = HashMap<String, Answer>;

/// The answers tried out in each library, by its folder.
static TRIALS: LazyLock<Mutex<HashMap<PathBuf, Answers>>> = LazyLock::new(Mutex::default);

/// Keeps the answers in `list` for as long as Slide runs, or until [`forget_trial`].
pub(super) fn keep(root: &Path, list: &Checklist) {
    let mut trials = TRIALS.lock();
    let answers = trials.entry(root.to_path_buf()).or_default();
    for step in list.groups.iter().flat_map(|group| &group.steps) {
        if step.answer == Answer::default() {
            answers.remove(&step.id);
        } else {
            answers.insert(step.id.clone(), step.answer.clone());
        }
    }
    drop(trials);
}

/// Puts the answers tried out in the library at `root` into a checklist read from it.
pub(super) fn show(root: &Path, list: &mut Checklist) {
    let Some(held) = TRIALS.lock().get(root).cloned() else {
        return;
    };
    for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
        // The step may take other answers by now.
        if let Some(answer) = held.get(&step.id)
            && step.answer_type.takes(answer.value.as_ref())
        {
            step.answer = answer.clone();
        }
    }
}

/// Puts the answers tried out in a library into `list`, which was read from the file at `path`. A
/// project's checklist stays as it is.
pub fn show_trial(path: &Path, list: &mut Checklist) {
    if TRIALS.lock().is_empty() {
        return;
    }
    if let Some(root) = find_project_root(path) {
        show(&root, list);
    }
}

/// How many pages show each library.
static SHOWN: LazyLock<Mutex<HashMap<PathBuf, usize>>> = LazyLock::new(Mutex::default);

/// Says that one more page shows the library at `root`: its answers last as long as one does.
pub fn hold_trial(root: &Path) {
    *SHOWN.lock().entry(root.to_path_buf()).or_default() += 1;
}

/// Says that a page that [`hold_trial`] was called for is closed. The last one takes the answers
/// with it.
pub fn release_trial(root: &Path) {
    let mut shown = SHOWN.lock();
    if let Some(count) = shown.get_mut(root) {
        *count = count.saturating_sub(1);
        if *count > 0 {
            return;
        }
        shown.remove(root);
    }
    drop(shown);
    forget_trial(root);
}

/// Forgets the answers tried out in the library at `root`. Whether there were any.
pub fn forget_trial(root: &Path) -> bool {
    TRIALS.lock().remove(root).is_some()
}

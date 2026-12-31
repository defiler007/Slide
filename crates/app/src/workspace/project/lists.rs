// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The checklists of the open project, and whether they are still as they were.

use std::collections::HashMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};

use arke_project::Checklist;

/// The checklists as they are on disk, each with a number that it has only while nothing in it is
/// different. Each frame asks whether anything changed: with many checklists it would take long to
/// look at all that is in them.
#[derive(Default)]
pub(super) struct Lists {
    held: Vec<(PathBuf, Checklist)>,
    /// One for each of `held`.
    numbers: Vec<u64>,
    last: u64,
}

/// To read only: a change has to go through [`Lists::set`] or [`Lists::put`].
impl Deref for Lists {
    type Target = [(PathBuf, Checklist)];

    fn deref(&self) -> &Self::Target {
        &self.held
    }
}

impl Lists {
    /// Takes the checklists as they were read just now. Whether anything is different.
    pub(super) fn set(&mut self, lists: Vec<(PathBuf, Checklist)>) -> bool {
        if self.held == lists {
            return false;
        }
        let was = std::mem::replace(&mut self.held, lists).into_iter();
        let was = was.zip(std::mem::take(&mut self.numbers));
        let mut was: HashMap<_, _> = was
            .map(|((path, list), number)| (path, (list, number)))
            .collect();
        for (path, list) in &self.held {
            let number = match was.remove(path) {
                Some((was, number)) if was == *list => number,
                _ => {
                    self.last += 1;
                    self.last
                }
            };
            self.numbers.push(number);
        }
        true
    }

    /// Puts `list` in the place of the one at `path`, if that is there.
    pub(super) fn put(&mut self, path: &Path, list: Checklist) {
        if let Some(at) = self.held.iter().position(|(held, _)| held == path) {
            self.held[at].1 = list;
            self.last += 1;
            self.numbers[at] = self.last;
        }
    }

    /// The numbers of all checklists in their order: the same ones mean that nothing changed. The
    /// one at `open` has none, for what is typed in it is not here.
    pub(super) fn numbers(&self, open: Option<&Path>) -> Vec<Option<u64>> {
        let all = self.held.iter().zip(&self.numbers);
        all.map(|((path, _), number)| (open != Some(path.as_path())).then_some(*number))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checklist_has_its_number_until_something_is_different() {
        let list = |title: &str| -> (PathBuf, Checklist) {
            let made = serde_json::json!({
                "format": 1, "id": title, "title": title, "revision": 1, "groups": []
            });
            (PathBuf::from(title), serde_json::from_value(made).unwrap())
        };
        let mut lists = Lists::default();
        assert!(lists.set(vec![list("a"), list("b"), list("c")]));
        let was = lists.numbers(None);
        assert!(!lists.set(vec![list("a"), list("b"), list("c")]));
        assert_eq!(lists.numbers(None), was);
        // One that moved up keeps its own, and one that is new has another.
        let mut changed = list("c");
        changed.1.revision = 2;
        assert!(lists.set(vec![list("b"), changed, list("d")]));
        let now = lists.numbers(None);
        assert_eq!(now[0], was[1]);
        assert!(!was.contains(&now[1]) && !was.contains(&now[2]) && now[1] != now[2]);
        assert_eq!(lists.numbers(Some(Path::new("c"))), [now[0], None, now[2]]);
        lists.put(Path::new("c"), list("c").1);
        assert!(!now.contains(&lists.numbers(None)[1]));
        assert_eq!(lists[1], list("c"));
    }
}

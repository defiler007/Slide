// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Where the rows and columns were that a table has not any more.
//!
//! A formula has the ends of a range by their ids. Those of the author's in the same table are
//! moved when an end goes, but the formula can as well be in another checklist, which may be signed
//! or open elsewhere, in what a user entered, or in a project that has its table from a library. So
//! the table keeps what was beside each line that went, and a range that ends in one is what is left
//! of it.

use serde::{Deserialize, Serialize};

use super::MAX_ROWS;

/// The rows, or the columns, that went. It counts for nothing when tables are compared: what is in
/// them says whether they are alike.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Gone(Vec<Line>);

impl PartialEq for Gone {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Gone {}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Line {
    id: String,
    /// The one above or to the left, which can have gone since. `None` if it was the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    /// The one below or to the right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<String>,
}

impl Gone {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether these are no more than are kept.
    pub(crate) fn fits(&self) -> bool {
        self.0.len() <= MAX_ROWS
    }

    /// Before those of `ids` go for which `goes` holds. `ids` are all, in order.
    pub(super) fn note(&mut self, ids: &[&str], goes: impl Fn(&str) -> bool) {
        for (ix, id) in ids.iter().enumerate().filter(|(_, id)| goes(id)) {
            let stays = |id: &&&str| !goes(id);
            let line = Line {
                id: (*id).to_owned(),
                before: ids[..ix].iter().rfind(stays).map(ToString::to_string),
                after: ids[ix + 1..].iter().find(stays).map(ToString::to_string),
            };
            self.0.retain(|held| held.id != line.id);
            self.0.push(line);
        }
        self.trim();
    }

    /// Takes over what only `other` knows.
    pub(super) fn add(&mut self, other: &Self) {
        for line in &other.0 {
            if self.line(&line.id).is_none() {
                self.0.push(line.clone());
            }
        }
        self.trim();
    }

    /// The first ones to go are forgotten first.
    fn trim(&mut self) {
        let over = self.0.len().saturating_sub(MAX_ROWS);
        self.0.drain(..over);
    }

    fn line(&self, id: &str) -> Option<&Line> {
        self.0.iter().find(|line| line.id == id)
    }

    /// Moves the ends of a range off what went. They stay if nothing is left of it. `ids` are those
    /// that are there, in order.
    pub(super) fn draw_in(&self, ids: &[&str], from: &mut String, to: &mut String) {
        let at = |id: &str| ids.iter().position(|held| *held == id);
        if at(from).is_some() && at(to).is_some() {
            return;
        }
        // The nearest one there on a side of one that went, or `None` if it was at the edge. The
        // outer one is `None` if nobody knows.
        let beside = |id: &str, side: fn(&Line) -> &Option<String>| {
            let mut next = side(self.line(id)?).as_deref();
            // Each went once, so that a way that is longer goes in circles.
            for _ in 0..=self.0.len() {
                let Some(id) = next else {
                    return Some(None);
                };
                if let Some(at) = at(id) {
                    return Some(Some(at));
                }
                next = side(self.line(id)?).as_deref();
            }
            None
        };
        let before = |id: &str| beside(id, |line| &line.before);
        let after = |id: &str| beside(id, |line| &line.after);
        // Twice as fine as the places, for what went is between two of them.
        let place = |id: &str| match at(id) {
            Some(at) => Some(at * 2 + 1),
            None => before(id).map(|at| at.map_or(0, |at| at * 2 + 2)),
        };
        let (Some(a), Some(b)) = (place(from), place(to)) else {
            return;
        };
        let turned = a > b;
        let (low, high) = if turned {
            (&*to, &*from)
        } else {
            (&*from, &*to)
        };
        let first = at(low).or_else(|| after(low)?);
        let last = at(high).or_else(|| before(high)?);
        let (Some(first), Some(last)) = (first, last) else {
            return;
        };
        if first > last {
            return;
        }
        let (first, last) = if turned { (last, first) } else { (first, last) };
        ids[first].clone_into(from);
        ids[last].clone_into(to);
    }
}

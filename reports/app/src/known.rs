// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What was found last for the cells of a document.
//!
//! Undo and redo bring back the document as it was, and with it the values of that time. Newer ones
//! were read since, and they must not get lost, as the project may be out of reach by now.

use std::collections::{HashMap, HashSet};

use reports_cells::{Cell, Kind, Place, Report, Shown, Tag};

use crate::doc_cells;

/// What was found, and for which cells.
pub(crate) struct Known {
    /// Without the values that the document had.
    pub(crate) report: Report,
    pub(crate) cells: Vec<Shown>,
    pub(crate) tags: Vec<Tag>,
    pub(crate) places: Vec<Place>,
}

impl Known {
    /// Gives `report` the values that are known by now. `bare` is the same one without values.
    /// Returns what its cells show until they are worked out again.
    pub(crate) fn give(&self, report: &mut Report, bare: &Report) -> Vec<Shown> {
        let id = |report: &Report| report.project.as_ref().map(|project| project.id.clone());
        if id(&self.report) != id(bare) {
            return Vec::new();
        }
        let before = self.report.cells.iter();
        let before: HashMap<&str, &Cell> = before.map(|cell| (cell.id.as_str(), cell)).collect();
        let shown = self.cells.iter();
        let shown: HashMap<&str, &Shown> = shown.map(|shown| (shown.id.as_str(), shown)).collect();
        let (mut same, mut others) = (HashMap::new(), HashSet::new());
        for (cell, now) in report.cells.iter_mut().zip(&bare.cells) {
            let id = now.id.as_str();
            let Some(before) = before.get(id) else {
                continue;
            };
            if *before == now {
                same.insert(id, now);
            } else {
                others.insert(id);
            }
            if let Some(shown) = shown.get(id)
                && before.kind == cell.kind
            {
                cell.last.clone_from(&shown.held);
            }
        }
        let mut tags = self.tags.clone();
        let is_other = |tag: &&Tag| self.tags.iter().all(|known| known.id != tag.id);
        tags.extend(report.tags.iter().filter(is_other).cloned());
        report.set_tags(&tags);
        doc_cells::add_places(report, &self.places);
        if self.report.numbers != bare.numbers {
            return Vec::new();
        }
        // A formula may work with a cell that is another one now.
        let is_right =
            |cell: &&Cell| others.is_empty() || !matches!(cell.kind, Kind::Formula { .. });
        let shown = self.cells.iter();
        let kept = shown.filter(|shown| same.get(shown.id.as_str()).is_some_and(is_right));
        kept.cloned().collect()
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Results of signed checklists that stay as they were.
//!
//! When a row, a column, a step or a checklist is deleted that a formula takes something from, its
//! result is another one from then on. Who signed the checklist signed the one before. So the cell
//! keeps that, with what happened, in a file beside the checklist: the signed one is not written.
//!
//! It counts only while what was deleted is not there. So it can be written down before the
//! deletion, and an undo needs nothing of its own.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{Book, CellId, Figure, Shape, answer_cell, column_name, is_formula};
use crate::format::{Checklist, Group, Step};

/// A cell with a formula whose result stays as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrozenCell {
    /// Its step.
    pub step: String,
    /// The cell.
    pub cell: CellId,
    /// The formula in it, as it is kept: it counts for no other.
    pub(super) formula: String,
    result: Kept,
    /// What was deleted, first things first.
    pub lost: Vec<Lost>,
}

// The number in it comes from a file or the engine, and both have only real ones.
impl Eq for FrozenCell {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kept {
    Empty,
    Text(String),
    Number(f64, Shape),
}

/// Something that formulas took from and that is not there any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lost {
    /// When, in Unix seconds.
    pub at: u64,
    /// Who did it.
    pub by: String,
    /// The title of the checklist it was in.
    pub list: String,
    /// The id of its step.
    pub step: String,
    /// The code of the step, or how its words begin.
    pub name: String,
    /// What went.
    pub what: Went,
    /// The rows, with where they were, from 0. If it was all, the first one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rows: BTreeMap<String, usize>,
    /// The columns.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub columns: BTreeMap<String, usize>,
}

/// What of a step went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Went {
    /// Rows or columns of its table.
    Lines,
    /// All that was in it: it has a new table, or is answered in another way.
    Answer,
    /// The step.
    Step,
    /// The checklist.
    List,
}

impl FrozenCell {
    /// Keeps `figure`. `None` if it is no result.
    pub(crate) fn new(
        step: &str,
        cell: &CellId,
        formula: &str,
        figure: &Figure,
        lost: Vec<Lost>,
    ) -> Option<Self> {
        let result = match figure {
            Figure::Empty => Kept::Empty,
            Figure::Text(text) => Kept::Text(text.clone()),
            Figure::Number(number, shape) => Kept::Number(*number, *shape),
            Figure::Fault(_) => return None,
        };
        Some(Self {
            step: step.to_owned(),
            cell: cell.clone(),
            formula: formula.to_owned(),
            result,
            lost,
        })
    }

    /// The result it keeps.
    #[must_use]
    pub fn figure(&self) -> Figure {
        match &self.result {
            Kept::Empty => Figure::Empty,
            Kept::Text(text) => Figure::Text(text.clone()),
            Kept::Number(number, shape) => Figure::Number(*number, *shape),
        }
    }
}

impl Lost {
    /// The rows that went, as they were numbered.
    #[must_use]
    pub fn row_names(&self) -> String {
        let mut places: Vec<usize> = self.rows.values().copied().collect();
        places.sort_unstable();
        let names = places.iter().map(|at| (at + 1).to_string());
        names.collect::<Vec<_>>().join(", ")
    }

    /// The columns that went, by their letters.
    #[must_use]
    pub fn column_names(&self) -> String {
        let mut places: Vec<usize> = self.columns.values().copied().collect();
        places.sort_unstable();
        let names = places.into_iter().map(column_name);
        names.collect::<Vec<_>>().join(", ")
    }

    /// Whether it and `other` have something in common.
    pub(crate) fn meets(&self, other: &Self) -> bool {
        let is_all = self.what != Went::Lines || other.what != Went::Lines;
        self.step == other.step
            && (is_all
                || self.rows.keys().any(|id| other.rows.contains_key(id))
                || self.columns.keys().any(|id| other.columns.contains_key(id)))
    }

    /// Whether it was in `group`, and rules went with it or go by another answer without it.
    pub(crate) fn has_rules(&self, group: &Group) -> bool {
        let Some(step) = group.steps.iter().find(|step| step.id == self.step) else {
            return false;
        };
        let of_group = matches!(self.what, Went::Step | Went::List) && !group.rules.is_empty();
        of_group
            || step.rules.iter().any(|rule| {
                self.what != Went::Lines
                    || rule.cell.as_ref().is_some_and(|cell| {
                        self.rows.contains_key(&cell.row) || self.columns.contains_key(&cell.column)
                    })
            })
    }

    /// What of it is among `cells`, each with its step. `None` if nothing is.
    pub(crate) fn among(&self, cells: &[(&str, &CellId)]) -> Option<Self> {
        let of_step = || cells.iter().filter(|(step, _)| *step == self.step);
        if self.what != Went::Lines {
            of_step().next()?;
            return Some(self.clone());
        }
        let rows: HashSet<&str> = of_step().map(|(_, cell)| cell.row.as_str()).collect();
        let columns: HashSet<&str> = of_step().map(|(_, cell)| cell.column.as_str()).collect();
        let mut out = self.clone();
        out.rows.retain(|id, _| rows.contains(id.as_str()));
        out.columns.retain(|id, _| columns.contains(id.as_str()));
        (!out.rows.is_empty() || !out.columns.is_empty()).then_some(out)
    }
}

/// How many letters of a step's words stand for a code that it has not.
const SHORT: usize = 40;

fn short_name(step: &Step) -> String {
    let code = step.code.trim();
    if !code.is_empty() {
        return code.to_owned();
    }
    let text = step.text.lines().next().unwrap_or_default().trim();
    if text.chars().count() <= SHORT {
        return text.to_owned();
    }
    text.chars().take(SHORT).chain(['…']).collect()
}

/// What formulas could take from `was` and cannot any more from `now`, or if that is `None` with
/// the whole checklist gone. `is_there` says whether a step is in another checklist by now.
pub(crate) fn lost_between(
    was: &Checklist,
    now: Option<&Checklist>,
    is_there: &dyn Fn(&str) -> bool,
    (by, at): (&str, u64),
) -> Vec<Lost> {
    let mut out = Vec::new();
    for step in was.groups.iter().flat_map(|group| &group.steps) {
        let lost = |what| Lost {
            at,
            by: by.to_owned(),
            list: was.title.clone(),
            step: step.id.clone(),
            name: short_name(step),
            what,
            rows: BTreeMap::new(),
            columns: BTreeMap::new(),
        };
        let Some(next) = now.and_then(|now| now.step(&step.id)) else {
            if !is_there(&step.id) {
                let what = if now.is_some() {
                    Went::Step
                } else {
                    Went::List
                };
                out.push(lost(what));
            }
            continue;
        };
        if step.answer_type != next.answer_type {
            let is_table = |step: &Step| step.answer_type == crate::AnswerType::Table;
            if is_table(step) != is_table(next) {
                let grid = step
                    .grid(step.answer.value.as_ref())
                    .filter(|_| is_table(step));
                let first =
                    grid.and_then(|grid| Some(grid.rows.first()?.cells.first()?.id.clone()));
                out.push(replaced(
                    lost(Went::Answer),
                    first.unwrap_or_else(answer_cell),
                ));
            } else if step.is_answered(step.answer.value.as_ref())
                && step.answer.value != next.answer.value
            {
                // The answer went, though not the cell it was in. So no cell stands for it, and
                // it is not there again before the checklist is unlocked.
                let mut lost = lost(Went::Answer);
                lost.rows.insert(String::new(), 0);
                out.push(lost);
            }
            continue;
        }
        if step.table == next.table && step.answer.value == next.answer.value {
            continue;
        }
        let grids = step
            .grid(step.answer.value.as_ref())
            .zip(next.grid(next.answer.value.as_ref()));
        let Some((grid, next)) = grids else {
            continue;
        };
        let mut lines = lost(Went::Lines);
        let held: HashSet<&str> = next.rows.iter().map(|row| row.id.as_str()).collect();
        let rows = grid.rows.iter().zip(0..);
        lines.rows = rows
            .filter(|(row, _)| !held.contains(row.id.as_str()))
            .map(|(row, at)| (row.id.clone(), at))
            .collect();
        let held: HashSet<&str> = next.columns.iter().map(|one| one.id.as_str()).collect();
        let columns = grid.columns.iter().zip(0..);
        lines.columns = columns
            .filter(|(column, _)| !held.contains(column.id.as_str()))
            .map(|(column, at)| (column.id.clone(), at))
            .collect();
        if lines.rows.len() == grid.rows.len() || lines.columns.len() == grid.columns.len() {
            let first = grid.rows.first().and_then(|row| row.cells.first());
            out.extend(first.map(|cell| replaced(lost(Went::Answer), cell.id.clone())));
        } else if !lines.rows.is_empty() || !lines.columns.is_empty() {
            out.push(lines);
        }
    }
    out
}

/// `lost`, known by the first cell of what it was.
fn replaced(mut lost: Lost, first: CellId) -> Lost {
    lost.rows.insert(first.row, 0);
    lost.columns.insert(first.column, 0);
    lost
}

impl Book {
    /// Why the result of a cell stays as it was, if it does.
    #[must_use]
    pub fn frozen(&self, step: &str, cell: &CellId) -> Option<&FrozenCell> {
        self.sheet(step)?.frozen.get(cell)
    }

    /// Lets go of the results that are kept though what was deleted is there again, and tells of
    /// the others only what is not.
    pub(super) fn settle_frozen(&mut self) {
        let is_missing = |lost: &Lost| {
            let Some(sheet) = self.sheet(&lost.step) else {
                return true;
            };
            match lost.what {
                Went::Step | Went::List => false,
                Went::Answer | Went::Lines => {
                    let (rows, columns) = (&sheet.grid.rows, &sheet.grid.columns);
                    let row = |id: &String| rows.iter().any(|row| row.id == *id);
                    let column = |id: &String| columns.iter().any(|one| one.id == *id);
                    !lost.rows.keys().all(row) || !lost.columns.keys().all(column)
                }
            }
        };
        let back: Vec<(usize, CellId, Vec<Lost>)> = self
            .sheets
            .iter()
            .enumerate()
            .flat_map(|(ix, sheet)| {
                let frozen = sheet.frozen.iter();
                frozen.map(move |(id, held)| (ix, id, held))
            })
            .filter(|(_, _, held)| !held.lost.iter().all(is_missing))
            .map(|(ix, id, held)| {
                let lost = held.lost.iter().filter(|lost| is_missing(lost));
                (ix, id.clone(), lost.cloned().collect())
            })
            .collect();
        for (ix, id, lost) in back {
            let frozen = &mut self.sheets[ix].frozen;
            if lost.is_empty() {
                frozen.remove(&id);
            } else if let Some(held) = frozen.get_mut(&id) {
                held.lost = lost;
            }
        }
    }

    /// The cells with a formula in the tables of `list`, with their steps and what is in them.
    pub(crate) fn formulas_of<'a>(
        &'a self,
        list: &'a Checklist,
    ) -> impl Iterator<Item = (&'a str, &'a CellId, &'a str)> {
        let steps = list.groups.iter().flat_map(|group| &group.steps);
        let sheets = steps.filter_map(|step| self.sheet(&step.id));
        sheets.flat_map(|sheet| {
            let cells = sheet.grid.rows.iter().flat_map(|row| &row.cells);
            cells
                .filter(|cell| is_formula(&cell.text))
                .map(|cell| (sheet.step.as_str(), &cell.id, cell.text.as_str()))
        })
    }
}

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
//!
//! Since 0.21 all results are kept as the checklist is signed, and stay until it is unlocked. What
//! is deleted later is only added to them, to tell why they would be others now. Checklists that
//! were signed before that have what is said above.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use super::{
    Book, CellId, Fault, Figure, Grid, Shape, answer_cell, column_name, is_formula, tags_in,
};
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
    /// Whether it is what the formula came to when the checklist was signed. It stays whatever
    /// changes then, also if nothing was deleted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signed: bool,
}

// The number in it comes from a file or the engine, and both have only real ones.
impl Eq for FrozenCell {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kept {
    Empty,
    Text(String),
    Number(f64, Shape),
    /// It had none when it was signed.
    Fault(Fault),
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
    /// The tag that was taken off, by its id in the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<u64>,
    /// What that was called: it can be deleted.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag_name: String,
    /// The cells that it was taken off. For a step without a table, its answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<LostCell>,
}

/// A cell that a tag was taken off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostCell {
    /// Which one.
    pub cell: CellId,
    /// Where it was, from 0.
    pub row: usize,
    /// Where it was, from 0.
    pub column: usize,
}

/// What of a step went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Went {
    /// Rows or columns of its table.
    Lines,
    /// All that was in it: it has a new table, or is answered in another way.
    Answer,
    /// A tag on some of its cells, or on its answer.
    Tag,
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
            signed: false,
        })
    }

    /// Keeps `figure` as what is signed. `None` if it was not worked out.
    pub(crate) fn at_signing(
        step: &str,
        cell: &CellId,
        formula: &str,
        figure: &Figure,
    ) -> Option<Self> {
        let made = match figure {
            Figure::Fault(Fault::Waiting) => return None,
            Figure::Fault(fault) => Self {
                result: Kept::Fault(*fault),
                ..Self::new(step, cell, formula, &Figure::Empty, Vec::new())?
            },
            figure => Self::new(step, cell, formula, figure, Vec::new())?,
        };
        Some(Self {
            signed: true,
            ..made
        })
    }

    /// Stands for the result that was signed, while that cannot be read. It is never written down.
    fn unread(step: &str, cell: &CellId, formula: &str) -> Self {
        Self {
            step: step.to_owned(),
            cell: cell.clone(),
            formula: formula.to_owned(),
            result: Kept::Fault(Fault::Waiting),
            lost: Vec::new(),
            signed: true,
        }
    }

    /// Whether the result that was signed cannot be read now, so that there is none to show.
    #[must_use]
    pub fn is_unread(&self) -> bool {
        self.result == Kept::Fault(Fault::Waiting)
    }

    /// The result it keeps.
    #[must_use]
    pub fn figure(&self) -> Figure {
        match &self.result {
            Kept::Empty => Figure::Empty,
            Kept::Text(text) => Figure::Text(text.clone()),
            Kept::Number(number, shape) => Figure::Number(*number, *shape),
            Kept::Fault(fault) => Figure::Fault(*fault),
        }
    }

    /// Whether the result it keeps says the same as `other`.
    #[must_use]
    pub fn is_as(&self, other: &Figure) -> bool {
        self.figure().says(other)
    }
}

impl Figure {
    /// Whether two results say the same: how a number is written is no part of it, nor is
    /// what is left over from adding up in another order.
    pub(crate) fn says(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Number(one, _), Self::Number(other, _)) => {
                let room = (one.abs().max(other.abs()) * 1e-12).max(1e-9);
                (one - other).abs() <= room
            }
            _ => self == other,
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

    /// The cells that the tag was taken off, such as `B2`. None if that was an answer.
    #[must_use]
    pub fn cell_names(&self) -> String {
        let cells = self.cells.iter().filter(|one| one.cell != answer_cell());
        let names = cells.map(|one| format!("{}{}", column_name(one.column), one.row + 1));
        names.collect::<Vec<_>>().join(", ")
    }

    /// Whether it and `other` have something in common.
    pub(crate) fn meets(&self, other: &Self) -> bool {
        let is_part = |one: &Self| matches!(one.what, Went::Lines | Went::Tag);
        self.step == other.step
            && (!is_part(self)
                || !is_part(other)
                || self.rows.keys().any(|id| other.rows.contains_key(id))
                || self.columns.keys().any(|id| other.columns.contains_key(id))
                || self.tag == other.tag
                    && (self.cells.iter()).any(|one| other.cells.iter().any(|two| one == two)))
    }

    /// Whether it was in `group`, and rules went with it or go by another answer without it.
    pub(crate) fn has_rules(&self, group: &Group) -> bool {
        let Some(step) = group.steps.iter().find(|step| step.id == self.step) else {
            return false;
        };
        let of_group = matches!(self.what, Went::Step | Went::List) && !group.rules.is_empty();
        of_group
            || self.what != Went::Tag
                && step.rules.iter().any(|rule| {
                    self.what != Went::Lines
                        || rule.cell.as_ref().is_some_and(|cell| {
                            self.rows.contains_key(&cell.row)
                                || self.columns.contains_key(&cell.column)
                        })
                })
    }

    /// What of it is among `cells`, each with its step, or among those that are taken by one of
    /// `tags`. `None` if nothing is.
    pub(crate) fn among(&self, cells: &[(&str, &CellId)], tags: &BTreeSet<u64>) -> Option<Self> {
        if let Some(tag) = &self.tag {
            return tags.contains(tag).then(|| self.clone());
        }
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
            tag: None,
            tag_name: String::new(),
            cells: Vec::new(),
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
        let untagged = |tags: BTreeMap<u64, Vec<LostCell>>| {
            let tags = tags.into_iter();
            tags.map(|(tag, cells)| Lost {
                tag: Some(tag),
                cells,
                ..lost(Went::Tag)
            })
        };
        if step.answer_type != crate::AnswerType::Table {
            let tags = step.tags.iter().filter(|tag| !next.tags.contains(tag));
            let answer = LostCell {
                cell: answer_cell(),
                row: 0,
                column: 0,
            };
            out.extend(untagged(
                tags.map(|tag| (*tag, vec![answer.clone()])).collect(),
            ));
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
        } else {
            if !lines.rows.is_empty() || !lines.columns.is_empty() {
                out.push(lines);
            }
            out.extend(untagged(tags_off(&grid, &next)));
        }
    }
    out
}

/// The tags that cells of `was` have and do not have any more in `now`, where they still are.
fn tags_off(was: &Grid, now: &Grid) -> BTreeMap<u64, Vec<LostCell>> {
    let mut out: BTreeMap<u64, Vec<LostCell>> = BTreeMap::new();
    for (line, row) in was.rows.iter().zip(0..) {
        for (cell, column) in line.cells.iter().zip(0..) {
            if cell.tags.is_empty() {
                continue;
            }
            let Some(next) = now.cell(&cell.id) else {
                continue;
            };
            for tag in cell.tags.iter().filter(|tag| !next.tags.contains(tag)) {
                out.entry(*tag).or_default().push(LostCell {
                    cell: cell.id.clone(),
                    row,
                    column,
                });
            }
        }
    }
    out
}

/// Has the formulas in `list`, which is signed, show no results: those that it was signed with
/// cannot be read now, and what they come to now is something else.
pub(crate) fn hide_results(list: &mut Checklist) {
    let book = Book::of_lists([&*list]);
    let cells = book.formulas_of(list);
    let unread = cells.map(|(step, cell, formula)| FrozenCell::unread(step, cell, formula));
    list.frozen = unread.collect();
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

    /// As it would be without the results that the checklist with the id `list` keeps.
    #[must_use]
    pub fn without_kept(&self, list: &str) -> Self {
        let mut out = self.clone();
        for sheet in out.sheets.iter_mut().filter(|sheet| sheet.list == list) {
            sheet.frozen.clear();
        }
        out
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
                Went::Tag => lost.cells.iter().any(|one| {
                    let cell = sheet.grid.cell(&one.cell);
                    cell.is_none_or(|cell| !lost.tag.is_some_and(|tag| cell.tags.contains(&tag)))
                }),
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
            .filter(|(_, _, held)| {
                let none = held.lost.is_empty() && !held.signed;
                none || !held.lost.iter().all(is_missing)
            })
            .map(|(ix, id, held)| {
                let lost = held.lost.iter().filter(|lost| is_missing(lost));
                (ix, id.clone(), lost.cloned().collect())
            })
            .collect();
        for (ix, id, lost) in back {
            let frozen = &mut self.sheets[ix].frozen;
            if lost.is_empty() && frozen.get(&id).is_none_or(|held| !held.signed) {
                frozen.remove(&id);
            } else if let Some(held) = frozen.get_mut(&id) {
                held.lost = lost;
            }
        }
    }

    /// The tags that the formulas in `cells`, each with its step, go by.
    pub(crate) fn tags_by(&self, cells: &[(&str, &CellId)]) -> BTreeSet<u64> {
        let cells = cells
            .iter()
            .filter_map(|(step, id)| self.sheet(step)?.grid.cell(id));
        cells.flat_map(|cell| tags_in(&cell.text)).collect()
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

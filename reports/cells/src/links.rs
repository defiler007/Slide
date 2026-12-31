// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What stored formulas of a report name.
//!
//! They are kept as those of Slide's tables are, with what they name by ids between `⟦` and `⟧`:
//!
//! - `⟦a.value⟧` is the cell `a` of the report, and `⟦a.value:c.value⟧` all from `a` to `c` in the
//!   order of the record. That never changes, wherever the cells go in the text.
//! - `⟦a.value;c.value;b.value⟧` are cells that stood below each other in the text when they were
//!   typed as `R1:R3`, but not in the record.
//! - `⟦step!row.column⟧` is a cell of a checklist, `⟦step!from:to⟧` all between two, and
//!   `⟦step!answer.answer⟧` the answer of a step without a table: as in Slide.
//! - `⟦#12⟧` is a tag of the project.

use arke_project::{CellId, answer_cell};

/// The column of the table that stands for the report.
pub(crate) const COLUMN: &str = "value";

/// A piece of a stored formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    Text(&'a str),
    /// A tag, by its id in the project.
    Tag(u64),
    /// A cell of the report by its id, as it is kept: with a `$` for each part that has one.
    One(&'a str),
    /// All cells of the report from one to another, by their ids.
    Range(&'a str, &'a str),
    /// Cells of the report, one after the other.
    List(Vec<&'a str>),
    /// Cells of a checklist: what is between the brackets.
    Direct(&'a str),
    /// Nothing that this program knows.
    Unknown,
}

impl<'a> Piece<'a> {
    fn parse(text: &'a str) -> Self {
        let id = |end: &'a str| own_id(end);
        if let Some(tag) = text.strip_prefix('#') {
            return tag.parse().map_or(Self::Unknown, Self::Tag);
        }
        if let Some((step, cells)) = text.split_once('!') {
            let is_good = !step.is_empty() && ends(cells).is_some();
            return if is_good {
                Self::Direct(text)
            } else {
                Self::Unknown
            };
        }
        if text.contains(';') {
            let ids: Option<Vec<&str>> = text.split(';').map(id).collect();
            return ids.map_or(Self::Unknown, Self::List);
        }
        match text.split_once(':') {
            Some((from, to)) => match (id(from), id(to)) {
                (Some(from), Some(to)) => Self::Range(from, to),
                _ => Self::Unknown,
            },
            None if id(text).is_some() => Self::One(text),
            None => Self::Unknown,
        }
    }
}

/// The id of a cell of the report in `a.value`, also with `$`.
pub(crate) fn own_id(end: &str) -> Option<&str> {
    let (row, column) = end.trim_start_matches('$').split_once('.')?;
    (column.trim_start_matches('$') == COLUMN && !row.is_empty()).then_some(row)
}

/// The cells at both ends of `row.column` or `row.column:row.column`.
pub(crate) fn ends(cells: &str) -> Option<(CellId, Option<CellId>)> {
    let cell = |text: &str| {
        let (row, column) = text.split_once('.')?;
        let (row, column) = (row.trim_start_matches('$'), column.trim_start_matches('$'));
        (!row.is_empty() && !column.is_empty()).then(|| CellId::new(row, column))
    };
    Some(match cells.split_once(':') {
        Some((from, to)) => (cell(from)?, Some(cell(to)?)),
        None => (cell(cells)?, None),
    })
}

pub(crate) fn pieces(formula: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = formula;
    while let Some((before, after)) = rest.split_once('⟦') {
        let Some((piece, after)) = after.split_once('⟧') else {
            break;
        };
        out.push(Piece::Text(before));
        out.push(Piece::parse(piece));
        rest = after;
    }
    out.push(Piece::Text(rest));
    out
}

/// The formula with what `to` has in the place of each thing that it names. `None` leaves that as it
/// is.
pub(crate) fn with_each(formula: &str, mut to: impl FnMut(Piece<'_>) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = formula;
    while let Some((before, after)) = rest.split_once('⟦') {
        let Some((piece, after)) = after.split_once('⟧') else {
            break;
        };
        let new = to(Piece::parse(piece));
        out.push_str(before);
        out.push('⟦');
        out.push_str(new.as_deref().unwrap_or(piece));
        out.push('⟧');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The tags that a formula goes by. One may be there more than once.
pub(crate) fn tags(formula: &str) -> impl Iterator<Item = u64> {
    pieces(formula).into_iter().filter_map(|piece| match piece {
        Piece::Tag(tag) => Some(tag),
        _ => None,
    })
}

/// The cells of checklists that a formula names. Some may be there more than once.
pub(crate) fn direct(formula: &str) -> impl Iterator<Item = &str> {
    pieces(formula).into_iter().filter_map(|piece| match piece {
        Piece::Direct(link) => Some(link),
        _ => None,
    })
}

/// The one cell of a checklist, or answer, that `formula` is and nothing else.
pub(crate) fn only(formula: &str) -> Option<&str> {
    match pieces(formula).as_slice() {
        [Piece::Text("="), Piece::Direct(link), Piece::Text("")] if !is_range(link) => Some(link),
        _ => None,
    }
}

pub(crate) fn is_range(link: &str) -> bool {
    link.contains(':')
}

/// The formula with the cells `to` wherever it names `was`.
pub(crate) fn relinked(formula: &str, was: &str, to: &str) -> String {
    formula.replace(&format!("⟦{was}⟧"), &format!("⟦{to}⟧"))
}

/// How formulas keep a cell of a table, or the answer of a step.
pub fn link_to(step: &str, cell: Option<&CellId>) -> String {
    let answer = answer_cell();
    let cell = cell.unwrap_or(&answer);
    format!("{step}!{}.{}", cell.row, cell.column)
}

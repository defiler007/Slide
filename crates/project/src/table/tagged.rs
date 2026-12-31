// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tags on the cells of tables, and the functions that go by them.
//!
//! - `TAGVALUE("Materiality")` is what the one cell with the tag has, `SUMTAG("Cash")` adds up all
//!   cells with it, and `COUNTTAG("Cash")` says how many there are.
//! - A step without a table counts with its answer. A tag on a step with one says nothing of its
//!   cells: which of them counts is for its author to say.
//! - What rules hide has no tag here, be it a cell, a step, or the group or checklist it is in.
//! - In a formula a tag is kept by its id in the project, as `⟦#12⟧`, so it can be renamed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use super::formula::{Piece, Put, Sheet, pieces};
use super::{
    Book, CellId, Fault, Figure, Hidden, Shape, Table, TableEntries, column_name, is_formula,
    is_truth,
};
use crate::Error;
use crate::format::{AnswerValue, ProjectTag, Step};

/// Stands in a formula for a tag that the project does not have.
const NO_TAG: u64 = 0;
/// How many ranges the engine adds up at once.
const AT_ONCE: usize = 60;

/// A function that goes by a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ByTag {
    Value,
    Sum,
    Count,
}

impl ByTag {
    const ALL: [Self; 3] = [Self::Value, Self::Sum, Self::Count];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Value => "TAGVALUE",
            Self::Sum => "SUMTAG",
            Self::Count => "COUNTTAG",
        }
    }

    pub(super) fn called(name: &str) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|kind| kind.name().eq_ignore_ascii_case(name))
    }

    /// The one that `text`, which is what comes before a tag, ends with, and where it begins.
    pub(super) fn before(text: &str) -> Option<(Self, usize)> {
        let text = text.trim_end().strip_suffix('(')?.trim_end();
        let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
        let name = text.rfind(|c| !is_part(c));
        let name = name.map_or(0, |at| {
            at + text[at..].chars().next().map_or(0, char::len_utf8)
        });
        Some((Self::called(&text[name..])?, name))
    }
}

/// Whether what follows `before` in a formula, as both are typed, is the name of a tag.
#[must_use]
pub fn is_before_tag(before: &str) -> bool {
    ByTag::before(before).is_some()
}

/// What the functions about a tag come to, worked out elsewhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagFigures {
    /// What the one cell with it has.
    pub value: Figure,
    /// The sum of all cells with it.
    pub sum: Figure,
    /// How many have it.
    pub count: Figure,
}

/// A tag as a [`Book`] knows it.
#[derive(Clone, Debug)]
struct Known {
    id: u64,
    name: String,
}

/// Something with a tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Tagged {
    /// Its step.
    pub step: String,
    /// Its cell. For a step without a table, [`answer_cell`](super::answer_cell).
    pub cell: CellId,
    /// How its number is written, if its author said so.
    pub shape: Option<Shape>,
    /// What it comes to.
    pub figure: Figure,
}

/// Cells with a tag that are below each other, by their places.
#[derive(Clone, Copy)]
struct Run {
    sheet: usize,
    column: usize,
    top: usize,
    bottom: usize,
}

impl Run {
    fn put(&self, out: &mut String) {
        let column = column_name(self.column);
        let _ = write!(out, "T{}!${column}${}", self.sheet, self.top + 1);
        if self.bottom > self.top {
            let _ = write!(out, ":${column}${}", self.bottom + 1);
        }
    }
}

/// What a [`Book`] knows of tags.
#[derive(Clone, Default)]
pub(super) struct Tags {
    names: Vec<Known>,
    given: Option<HashMap<u64, TagFigures>>,
    /// The cells with each tag: the table, the row and the column.
    held: HashMap<u64, Vec<(usize, usize, usize)>>,
}

impl Tags {
    pub(super) fn note(&mut self, ix: usize, sheet: &Sheet) {
        for (row, line) in sheet.grid.rows.iter().enumerate() {
            for (column, cell) in line.cells.iter().enumerate() {
                for tag in cell.tags.iter().collect::<BTreeSet<_>>() {
                    self.held.entry(*tag).or_default().push((ix, row, column));
                }
            }
        }
    }

    pub(super) fn places(&self, tag: u64) -> &[(usize, usize, usize)] {
        self.held.get(&tag).map_or(&[], Vec::as_slice)
    }
}

/// The tags that a stored formula goes by. One may be there more than once.
pub fn tags_in(formula: &str) -> impl Iterator<Item = u64> {
    let pieces = pieces(formula).into_iter();
    pieces.filter_map(|piece| match piece {
        Piece::Tag(tag) => Some(tag),
        Piece::Text(_) | Piece::Link(_) => None,
    })
}

/// The sheet of the engine that adds up what has a tag.
pub(super) fn page_name(tag: u64) -> String {
    format!("G{tag}")
}

impl Book {
    /// With the names of the project's tags, to read and write formulas about them. What formulas
    /// come to does not need them.
    #[must_use]
    pub fn with_tags<'a>(self, tags: impl IntoIterator<Item = &'a ProjectTag>) -> Self {
        self.with_tag_names(tags.into_iter().map(|tag| (tag.id, tag.name.as_str())))
    }

    /// As [`Self::with_tags`], by id and name.
    #[must_use]
    pub fn with_tag_names<'a>(mut self, tags: impl IntoIterator<Item = (u64, &'a str)>) -> Self {
        let known = |(id, name): (u64, &str)| Known {
            id,
            name: name.trim().to_owned(),
        };
        self.tags.names = tags.into_iter().map(known).collect();
        self
    }

    /// With what the functions about these tags come to, in place of what has them here.
    #[must_use]
    pub fn with_tag_figures(mut self, tags: impl IntoIterator<Item = (u64, TagFigures)>) -> Self {
        self.tags.given = Some(tags.into_iter().collect());
        self
    }

    /// The id of the tag called `name`.
    #[must_use]
    pub fn tag_id(&self, name: &str) -> Option<u64> {
        let name = name.trim().to_lowercase();
        let mut names = self.tags.names.iter();
        let found = names.find(|tag| tag.name.to_lowercase() == name);
        found.map(|tag| tag.id)
    }

    /// The names of the tags that formulas can go by, in order.
    #[must_use]
    pub fn tag_names(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .tags
            .names
            .iter()
            .map(|tag| tag.name.as_str())
            .collect();
        out.sort_by_key(|name| name.to_lowercase());
        out
    }

    /// How many cells in the table of `step` have a tag.
    pub(crate) fn cells_with(&self, tag: u64, step: &str) -> usize {
        let places = self.tags.places(tag).iter();
        places
            .filter(|(sheet, ..)| self.sheets[*sheet].step == step)
            .count()
    }

    /// The name of a tag between quotes, as formulas have it.
    pub(super) fn tag_typed(&self, tag: u64) -> Option<String> {
        let held = self.tags.names.iter().find(|held| held.id == tag)?;
        Some(format!("\"{}\"", held.name.replace('"', "\"\"")))
    }

    fn shown_places(&self, tag: u64, hidden: &Hidden) -> Vec<(usize, usize, usize)> {
        let is_there = |&&(ix, row, column): &&(usize, usize, usize)| {
            let (step, place) = (&self.sheets[ix].step, &self.sheets[ix].grid.rows[row]);
            let like = place.like.as_deref();
            !hidden.has_step(step) && !hidden.hides(step, &place.cells[column].id, like)
        };
        self.tags
            .places(tag)
            .iter()
            .filter(is_there)
            .copied()
            .collect()
    }

    /// The cells with a tag, as few ranges as they make.
    fn runs(&self, tag: u64, hidden: &Hidden) -> Vec<Run> {
        let mut places = self.shown_places(tag, hidden);
        places.sort_unstable_by_key(|&(sheet, row, column)| (sheet, column, row));
        let mut out: Vec<Run> = Vec::new();
        for (sheet, row, column) in places {
            match out.last_mut() {
                Some(last)
                    if last.sheet == sheet && last.column == column && last.bottom + 1 == row =>
                {
                    last.bottom = row;
                }
                _ => out.push(Run {
                    sheet,
                    column,
                    top: row,
                    bottom: row,
                }),
            }
        }
        out
    }

    /// Puts what a function comes to where its name was: `out` ends with that and its bracket.
    /// Returns why there is no result, if that is known by now.
    pub(super) fn put_tag(&self, tag: u64, hidden: &Hidden, out: &mut String) -> Option<Fault> {
        let Some((kind, from)) = ByTag::before(out) else {
            out.push_str(Fault::TagGone.sign());
            return Some(Fault::TagGone);
        };
        out.truncate(from);
        out.push('(');
        if tag == NO_TAG {
            out.push_str(Fault::TagGone.sign());
            return Some(Fault::TagGone);
        }
        let page = page_name(tag);
        if let Some(given) = &self.tags.given {
            let Some(given) = given.get(&tag) else {
                out.push_str(Fault::TagGone.sign());
                return Some(Fault::TagGone);
            };
            let _ = match (kind, &given.count) {
                (ByTag::Value, _) => write!(out, "{page}!$A$1"),
                (ByTag::Sum, _) => write!(out, "{page}!$B$1"),
                (ByTag::Count, Figure::Number(count, _)) => write!(out, "{count}"),
                (ByTag::Count, _) => write!(out, "{}", Fault::NotAvailable.sign()),
            };
            return None;
        }
        match kind {
            ByTag::Count => {
                let _ = write!(out, "{}", self.tag_count(tag, hidden));
            }
            ByTag::Sum => {
                let many = self.runs(tag, hidden).len().div_ceil(AT_ONCE);
                let _ = if many == 0 {
                    write!(out, "0")
                } else {
                    // The engine adds up the parts of the sum on a sheet of its own.
                    write!(out, "SUM({page}!$A$1:$A${many})")
                };
            }
            ByTag::Value => {
                let runs = self.runs(tag, hidden);
                let fault = match runs.as_slice() {
                    [run] if run.top == run.bottom => {
                        run.put(out);
                        return None;
                    }
                    [] => Fault::NoneTagged,
                    _ => Fault::ManyTagged,
                };
                out.push_str(fault.sign());
                return Some(fault);
            }
        }
        None
    }

    /// The tables of the cells with a tag.
    pub(super) fn tagged_sheets(&self, tag: u64) -> impl Iterator<Item = usize> {
        self.tags.places(tag).iter().map(|(ix, ..)| *ix)
    }

    /// What goes on the sheet of the engine for a tag, which is its `page`.
    pub(super) fn tag_page(
        &self,
        tag: u64,
        page: u32,
        hidden: &Hidden,
        puts: &mut Vec<((u32, i32, i32), Put)>,
    ) {
        if let Some(given) = &self.tags.given {
            let Some(given) = given.get(&tag) else {
                return;
            };
            for (figure, column) in [(&given.value, 1), (&given.sum, 2)] {
                let what = match figure {
                    Figure::Empty => continue,
                    Figure::Number(number, _) => Put::Number(*number),
                    // Mostly a formula made it, and then it is no text.
                    Figure::Text(text) if is_truth(text) => Put::Beside(format!("={text}")),
                    Figure::Text(text) => Put::Text(text.clone()),
                    // The engine has no sign for a circle.
                    Figure::Fault(Fault::Circle | Fault::Waiting) => {
                        Put::Beside(format!("={}", Fault::NotAvailable.sign()))
                    }
                    Figure::Fault(fault) => Put::Beside(format!("={}", fault.sign())),
                };
                puts.push(((page, 1, column), what));
            }
            return;
        }
        for (runs, row) in self.runs(tag, hidden).chunks(AT_ONCE).zip(1..) {
            let mut sum = "=SUM(".to_owned();
            for (ix, run) in runs.iter().enumerate() {
                if ix > 0 {
                    sum.push(',');
                }
                run.put(&mut sum);
            }
            sum.push(')');
            puts.push(((page, row, 1), Put::Beside(sum)));
        }
    }

    /// How the one cell with a tag writes its number.
    pub(super) fn tag_shape(&self, tag: u64, hidden: &Hidden) -> Shape {
        let shape = |own: Option<Shape>, figure: &Figure| match (own, figure) {
            (Some(shape), _) if shape.is_number() => shape,
            (_, Figure::Number(_, shape)) => *shape,
            _ => Shape::General,
        };
        if let Some(given) = &self.tags.given {
            let given = given.get(&tag);
            return given.map_or(Shape::General, |given| shape(None, &given.value));
        }
        match self.shown_places(tag, hidden).as_slice() {
            [(ix, row, column)] => {
                let cell = &self.sheets[*ix].grid.rows[*row].cells[*column];
                shape(cell.setup.shape, &cell.figure)
            }
            _ => Shape::General,
        }
    }

    /// How many have a tag that no rule hides.
    #[must_use]
    pub fn tag_count(&self, tag: u64, hidden: &Hidden) -> usize {
        self.shown_places(tag, hidden).len()
    }

    /// Everything with a tag that no rule hides, in the order of the checklists.
    #[must_use]
    pub fn tagged(&self, tag: u64, hidden: &Hidden) -> Vec<Tagged> {
        let places = self.shown_places(tag, hidden);
        let cells: Vec<_> = places
            .iter()
            .map(|(ix, row, column)| {
                let sheet = &self.sheets[*ix];
                (sheet, &sheet.grid.rows[*row].cells[*column])
            })
            .collect();
        let wanted: Vec<(&str, &CellId)> = cells
            .iter()
            .map(|(sheet, cell)| (sheet.step.as_str(), &cell.id))
            .collect();
        let figures = self.figures(&wanted, hidden);
        let tagged = |((sheet, cell), figure): (&(&Sheet, &super::GridCell), Figure)| Tagged {
            step: sheet.step.clone(),
            cell: cell.id.clone(),
            shape: cell.setup.shape,
            figure,
        };
        cells.iter().zip(figures).map(tagged).collect()
    }

    /// The tags that a stored formula goes by, with their names.
    #[must_use]
    pub fn tags_of(&self, formula: &str) -> Vec<(u64, &str)> {
        let ids: BTreeSet<u64> = tags_in(formula).collect();
        let names = self.tags.names.iter();
        names
            .filter(|tag| ids.contains(&tag.id))
            .map(|tag| (tag.id, tag.name.as_str()))
            .collect()
    }

    /// What the functions about these tags come to, by tag. For formulas outside the project.
    #[must_use]
    pub fn tag_figures(&self, tags: &[u64], hidden: &Hidden) -> BTreeMap<u64, TagFigures> {
        let formulas: Vec<String> = tags
            .iter()
            .flat_map(|tag| {
                let formula = |kind: ByTag| format!("={}(⟦#{tag}⟧)", kind.name());
                ByTag::ALL.map(formula)
            })
            .collect();
        let mut figures = self.beside(&formulas, hidden).into_iter();
        let mut next = || figures.next().unwrap_or(Figure::Fault(Fault::Value));
        let mut out = BTreeMap::new();
        for tag in tags {
            let (value, sum, count) = (next(), next(), next());
            out.insert(*tag, TagFigures { value, sum, count });
        }
        out
    }
}

/// Changes the tags that a formula names. One that `to` has nothing for is lost.
fn retag(formula: &mut String, to: &dyn Fn(u64) -> Option<u64>) {
    if tags_in(formula).next().is_none() {
        return;
    }
    let mut out = String::with_capacity(formula.len());
    for piece in pieces(formula) {
        match piece {
            Piece::Tag(tag) => Piece::Tag(to(tag).unwrap_or(NO_TAG)).put(&mut out),
            piece => piece.put(&mut out),
        }
    }
    *formula = out;
}

impl Table {
    /// The tags of its cells, and those that its formulas name.
    pub(crate) fn tags(&self) -> BTreeSet<u64> {
        let cells = self.rows.iter().flat_map(|row| row.cells.values());
        let mut out = BTreeSet::new();
        for cell in cells {
            out.extend(&cell.tags);
            if is_formula(&cell.text) {
                out.extend(tags_in(&cell.text));
            }
        }
        out.remove(&NO_TAG);
        out
    }

    /// Whether it needs a Slide that knows tags in tables: also for a tag that is gone.
    pub(crate) fn has_tags(&self) -> bool {
        let mut cells = self.rows.iter().flat_map(|row| row.cells.values());
        cells.any(|cell| !cell.tags.is_empty() || is_by_tag(&cell.text))
    }

    /// Takes the tags off its cells.
    pub(crate) fn take_cell_tags(&mut self) -> BTreeMap<CellId, BTreeSet<u64>> {
        let mut out = BTreeMap::new();
        for row in &mut self.rows {
            for (column, cell) in &mut row.cells {
                let tags = std::mem::take(&mut cell.tags);
                if !tags.is_empty() {
                    out.insert(CellId::new(&row.id, column), tags.into_iter().collect());
                }
            }
            row.cells.retain(|_, cell| !cell.is_empty());
        }
        out
    }

    /// Puts tags on those of the cells that it has.
    pub(crate) fn put_cell_tags(&mut self, tags: BTreeMap<CellId, BTreeSet<u64>>) {
        for (cell, tags) in tags {
            let _ = self.tag(&cell, |_| tags.into_iter().collect());
        }
    }

    /// The tags on its cells.
    #[must_use]
    pub fn cell_tags(&self) -> BTreeSet<u64> {
        let cells = self.rows.iter().flat_map(|row| row.cells.values());
        cells.flat_map(|cell| &cell.tags).copied().collect()
    }

    /// Puts other tags in place of its own: those that `to` has nothing for go.
    pub(crate) fn retag(&mut self, to: &dyn Fn(u64) -> Option<u64>) {
        for row in &mut self.rows {
            for cell in row.cells.values_mut() {
                cell.tags = cell.tags.iter().filter_map(|tag| to(*tag)).collect();
                cell.tags.sort_unstable();
                cell.tags.dedup();
                if is_formula(&cell.text) {
                    retag(&mut cell.text, to);
                }
            }
            row.cells.retain(|_, cell| !cell.is_empty());
        }
    }

    /// Changes the tags of a cell.
    pub(crate) fn tag(
        &mut self,
        id: &CellId,
        change: impl FnOnce(&[u64]) -> Vec<u64>,
    ) -> Result<(), Error> {
        let (row, _) = self.place(id)?;
        self.with_cell(row, &id.column, |cell| cell.tags = change(&cell.tags));
        Ok(())
    }

    /// With the tags that `other` has on the cells it has too.
    pub(crate) fn tagged_as(&self, other: &Self) -> Self {
        let mut out = self.clone();
        for row in &mut out.rows {
            let Some(there) = other.row(&row.id) else {
                continue;
            };
            for column in &self.columns {
                if other.column(&column.id).is_none() {
                    continue;
                }
                let tags = there.cells.get(&column.id);
                let tags = tags.map_or_default(|cell| cell.tags.clone());
                let mut cell = row.cells.remove(&column.id).unwrap_or_default();
                cell.tags = tags;
                if !cell.is_empty() {
                    row.cells.insert(column.id.clone(), cell);
                }
            }
        }
        out
    }
}

fn is_by_tag(text: &str) -> bool {
    is_formula(text) && tags_in(text).next().is_some()
}

impl TableEntries {
    pub(crate) fn has_tags(&self) -> bool {
        self.cells.values().any(|text| is_by_tag(text))
    }

    pub(crate) fn tags(&self) -> BTreeSet<u64> {
        let formulas = self.cells.values().filter(|text| is_formula(text));
        let mut out: BTreeSet<u64> = formulas.flat_map(|text| tags_in(text)).collect();
        out.remove(&NO_TAG);
        out
    }

    pub(crate) fn retag(&mut self, to: &dyn Fn(u64) -> Option<u64>) {
        for text in self.cells.values_mut().filter(|text| is_formula(text)) {
            retag(text, to);
        }
    }
}

/// The tags in the table of a step: those on its cells, and those that formulas in it name.
pub(crate) fn table_tags(step: &Step) -> BTreeSet<u64> {
    let mut out = step.table.as_ref().map_or_default(Table::tags);
    if let Some(AnswerValue::Table(entries)) = &step.answer.value {
        out.extend(entries.tags());
    }
    out
}

/// As [`Table::retag`], with what was entered.
pub(crate) fn retag_table(step: &mut Step, to: &dyn Fn(u64) -> Option<u64>) {
    if let Some(table) = &mut step.table {
        table.retag(to);
    }
    if let Some(AnswerValue::Table(entries)) = &mut step.answer.value {
        entries.retag(to);
    }
}

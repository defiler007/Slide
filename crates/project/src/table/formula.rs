// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Formulas in the cells of tables: how they are kept, written and worked out.
//!
//! - A formula is kept as it is typed in English, with `,` between values and `.` in numbers. Only
//!   the cells in it are kept by their ids, between `⟦` and `⟧`: `⟦row.column⟧`, `⟦from:to⟧`, and
//!   `⟦step!row.column⟧` for a cell in the table of another step. So it means the same cells
//!   wherever they go. A `$` before a row or a column says that it stays when the formula is copied.
//! - `⟦step!answer.answer⟧` is the answer of a step without a table: such a step is a table of one
//!   cell, which is typed as `'MAT-001'!ANSWER`.
//! - `⟦#12⟧` is a tag of the project, by its id, for the functions that go by one: see `tagged`.
//! - The step in `⟦step!…⟧` can also be a library's: it stands for the step that came from it. So a
//!   library's formulas need no change in a project, whichever of its checklists come first.
//! - Days before March 1900 have other numbers than in Excel, which has a 29 February 1900 that never
//!   was, and day 0 is no date: `YEAR` of an empty cell is a fault, and not 1900.
//! - A [`Book`] has the tables of a project as they are at the moment, and works out the formulas.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

use ironcalc_base::Model;
use ironcalc_base::cell::CellValue;
use ironcalc_base::types::CellType;
use serde::{Deserialize, Serialize};

use super::copied::Place;
use super::guarded::guard;
use super::stoppable::{Failed, apart, room, try_apart};
use super::tagged::{ByTag, Tags, page_name, tags_in};
use super::{
    CellId, Figure, FrozenCell, Gone, Grid, GridCell, GridColumn, GridRow, Hidden, NumberStyle,
    Setup, Shape, Spot, Table, TableEntries, column_name, is_formula,
};
use crate::format::{AnswerType, AnswerValue, Checklist, NO_EXCEPTIONS, SEE_COMMENT, Step};

pub(super) const OPEN: char = '⟦';
pub(super) const CLOSE: char = '⟧';
/// The longest formula, with the cells in it by their ids.
pub(super) const LONGEST: usize = 8_000;
/// The longest formula as the engine gets it.
pub(super) const LONGEST_PLAIN: usize = 4_000;
/// How long the formulas of a book can take. A large one is done in a part of a second.
const LONGEST_WORK: Duration = Duration::from_secs(15);
/// The same where these formulas took too much before, with other values.
const LONGEST_AGAIN: Duration = Duration::from_secs(1);
/// How deep brackets go in a formula.
pub(super) const DEEPEST: usize = 40;
/// A cell that is always empty: no table goes that far.
const NOWHERE: &str = "$AZ$2000";
/// What the answer of a step without a table is called in formulas. In lower case it is the id of
/// its row and column.
pub const ANSWER: &str = "ANSWER";
/// What stands for a cell that is not there any more.
const GONE: &str = "#REF!";

/// Why a formula has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// It was not worked out yet.
    Waiting,
    /// It divides by zero.
    Zero,
    /// It needs its own result.
    Circle,
    /// A cell in it is not there any more.
    CellGone,
    /// It is about a table that the project does not have.
    NoTable,
    /// It takes something from a checklist that cannot be read now, or may.
    ListUnread,
    /// It works with something that is no number.
    Value,
    /// A number is too large, or there is no such number.
    Number,
    /// There is nothing to be found.
    NotAvailable,
    /// It is to have the value with a tag, which nothing has.
    NoneTagged,
    /// It is to have the value with a tag, which more than one cell has.
    ManyTagged,
    /// It goes by a tag that the project does not have.
    TagGone,
    /// It takes too long, too much memory or too many steps, or makes a text that is too long.
    TooMuch,
    /// It cannot be read.
    Unreadable,
}

impl Fault {
    /// The sign for it that spreadsheets have.
    #[must_use]
    pub const fn sign(self) -> &'static str {
        match self {
            Self::Waiting => "…",
            Self::Zero => "#DIV/0!",
            Self::Circle => "#CIRC!",
            Self::CellGone | Self::NoTable | Self::TagGone => GONE,
            Self::Value | Self::ManyTagged => "#VALUE!",
            Self::Number | Self::TooMuch => "#NUM!",
            Self::NotAvailable | Self::NoneTagged | Self::ListUnread => "#N/A",
            Self::Unreadable => "#NAME?",
        }
    }

    /// The one with this sign, or one like it.
    #[must_use]
    pub fn of(sign: &str) -> Self {
        match sign {
            "#DIV/0!" => Self::Zero,
            "#CIRC!" => Self::Circle,
            GONE => Self::CellGone,
            "#NUM!" => Self::Number,
            "#N/A" => Self::NotAvailable,
            // What `guarded` puts in formulas.
            "#NULL!" => Self::TooMuch,
            "#NAME?" | "#ERROR!" | "#N/IMPL!" => Self::Unreadable,
            _ => Self::Value,
        }
    }
}

/// Why a formula cannot be entered as it was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BadFormula {
    /// It is not complete, or something is in it that has no place there.
    Unreadable,
    /// The table has no such cell.
    NoCell(String),
    /// There is no such table.
    NoTable(String),
    /// The step has no table: only its answer can be asked for.
    NoAnswer(String),
    /// A word in it means nothing.
    NoWord(String),
    /// A number such as `1.000`, which can be a thousand or one: this is it as a thousand, `1000`.
    Grouped(String),
    /// The project has no tag of this name.
    NoTag(String),
    /// A function in it is not known.
    NoFunction,
    /// It gives more than one value.
    ManyValues,
    /// It is too long.
    TooLong,
    /// What `#REF!` stands for in it is in a checklist that cannot be read now, and would be lost.
    ListUnread,
}

/// One end of what a formula points at.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Corner {
    row: String,
    column: String,
    stays_row: bool,
    stays_column: bool,
}

impl Corner {
    fn parse(text: &str) -> Option<Self> {
        let (row, column) = text.split_once('.')?;
        let part = |text: &str| {
            let (stays, id) = match text.strip_prefix('$') {
                Some(id) => (true, id),
                None => (false, text),
            };
            let plain =
                !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || "-_?".contains(c));
            plain.then(|| (stays, id.to_owned()))
        };
        let ((stays_row, row), (stays_column, column)) = (part(row)?, part(column)?);
        Some(Self {
            row,
            column,
            stays_row,
            stays_column,
        })
    }

    fn put(&self, out: &mut String) {
        let mark = |on| if on { "$" } else { "" };
        let (row, column) = (mark(self.stays_row), mark(self.stays_column));
        let _ = write!(out, "{row}{}.{column}{}", self.row, self.column);
    }
}

/// What a formula points at: a cell, or all from one to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Link {
    /// The step whose table it is in, unless that is the formula's own.
    step: Option<String>,
    from: Corner,
    to: Option<Corner>,
}

impl Link {
    fn parse(text: &str) -> Option<Self> {
        let (step, cells) = match text.split_once('!') {
            Some((step, cells)) => (Some(step.to_owned()), cells),
            None => (None, text),
        };
        let (from, to) = match cells.split_once(':') {
            Some((from, to)) => (from, Some(Corner::parse(to)?)),
            None => (cells, None),
        };
        Some(Self {
            step,
            from: Corner::parse(from)?,
            to,
        })
    }

    fn put(&self, out: &mut String) {
        out.push(OPEN);
        if let Some(step) = &self.step {
            out.push_str(step);
            out.push('!');
        }
        self.from.put(out);
        if let Some(to) = &self.to {
            out.push(':');
            to.put(out);
        }
        out.push(CLOSE);
    }

    fn corners(&mut self) -> impl Iterator<Item = &mut Corner> {
        std::iter::once(&mut self.from).chain(&mut self.to)
    }
}

/// Writes a link to a cell of a block, or from one to another, in a formula. `ids` gives the row
/// and column of each.
pub(super) fn copied_link(
    from: Place,
    to: Option<Place>,
    ids: &dyn Fn(usize, usize) -> CellId,
    out: &mut String,
) {
    let corner = |place: Place| {
        let CellId { row, column } = ids(place.row, place.column);
        Corner {
            row,
            column,
            stays_row: place.stays_row,
            stays_column: place.stays_column,
        }
    };
    let link = Link {
        step: None,
        from: corner(from),
        to: to.map(corner),
    };
    link.put(out);
}

pub(super) enum Piece<'a> {
    Text(&'a str),
    Link(Link),
    /// A tag, by its id in the project.
    Tag(u64),
}

impl Piece<'_> {
    fn parse(text: &str) -> Option<Self> {
        match text.strip_prefix('#') {
            Some(tag) => tag.parse().ok().map(Self::Tag),
            None => Link::parse(text).map(Self::Link),
        }
    }

    pub(super) fn put(&self, out: &mut String) {
        match self {
            Self::Text(text) => out.push_str(text),
            Self::Link(link) => link.put(out),
            Self::Tag(tag) => {
                let _ = write!(out, "{OPEN}#{tag}{CLOSE}");
            }
        }
    }
}

pub(super) fn pieces(formula: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = formula;
    while let Some((before, after)) = rest.split_once(OPEN) {
        let piece = after
            .split_once(CLOSE)
            .and_then(|(piece, after)| Some((Piece::parse(piece)?, after)));
        let Some((piece, after)) = piece else {
            break;
        };
        out.push(Piece::Text(before));
        out.push(piece);
        rest = after;
    }
    out.push(Piece::Text(rest));
    out
}

/// The formula with something done to each of the links in it.
fn relinked(formula: &str, mut change: impl FnMut(&mut Link)) -> String {
    let mut out = String::with_capacity(formula.len());
    for mut piece in pieces(formula) {
        if let Piece::Link(link) = &mut piece {
            change(link);
        }
        piece.put(&mut out);
    }
    out
}

fn links(formula: &str) -> impl Iterator<Item = Link> {
    let pieces = pieces(formula).into_iter();
    pieces.filter_map(|piece| match piece {
        Piece::Link(link) => Some(link),
        Piece::Text(_) | Piece::Tag(_) => None,
    })
}

/// Whether a formula of `list` works with something that may be in another checklist: a table there,
/// or whatever has a tag.
pub(crate) fn reaches_out(formula: &str, list: &Checklist) -> bool {
    pieces(formula).iter().any(|piece| match piece {
        Piece::Text(_) => false,
        Piece::Tag(_) => true,
        Piece::Link(link) => {
            let step = link.step.as_ref();
            step.is_some_and(|step| list.step(step).is_none())
        }
    })
}

/// A formula of the row `like` for the row `new`, which is one more of it: what it takes from its
/// own row it takes from the new one.
pub(super) fn for_row(formula: &str, like: &str, new: &str) -> String {
    relinked(formula, |link| {
        if link.step.is_none() {
            for corner in link.corners() {
                if corner.row == like && !corner.stays_row {
                    new.clone_into(&mut corner.row);
                }
            }
        }
    })
}

impl Table {
    /// Points the formulas at other steps: `to` says which, for the id of each step in them.
    pub(crate) fn aim(&mut self, to: &dyn Fn(&str) -> String) {
        let cells = self.rows.iter_mut().flat_map(|row| row.cells.values_mut());
        for cell in cells.filter(|cell| is_formula(&cell.text)) {
            aim(&mut cell.text, to);
        }
    }

    /// Before rows or columns go: what adds up a range from or to one of them does so for what is
    /// left of it.
    pub(super) fn draw_in(&mut self, goes: &dyn Fn(&Line<'_>) -> bool) {
        let rows: Vec<String> = self.rows.iter().map(|row| row.id.clone()).collect();
        let columns: Vec<String> = self
            .columns
            .iter()
            .map(|column| column.id.clone())
            .collect();
        let cells = self.rows.iter_mut().flat_map(|row| row.cells.values_mut());
        for cell in cells.filter(|cell| is_formula(&cell.text)) {
            let next = relinked(&cell.text, |link| {
                let Link {
                    step: None,
                    from,
                    to: Some(to),
                } = link
                else {
                    return;
                };
                shrink(&rows, &mut from.row, &mut to.row, |id| goes(&Line::Row(id)));
                shrink(&columns, &mut from.column, &mut to.column, |id| {
                    goes(&Line::Column(id))
                });
            });
            cell.text = next;
        }
    }
}

/// A row or a column, by its id.
pub(super) enum Line<'a> {
    Row(&'a str),
    Column(&'a str),
}

/// Moves the ends of a range off what goes. They stay if nothing else is in it.
fn shrink(ids: &[String], from: &mut String, to: &mut String, goes: impl Fn(&str) -> bool) {
    let at = |id: &String| ids.iter().position(|held| held == id);
    let (Some(a), Some(b)) = (at(from), at(to)) else {
        return;
    };
    let (first, last) = (a.min(b), a.max(b));
    let mut stay = ids[first..=last].iter().filter(|id| !goes(id));
    let Some(next) = stay.next() else {
        return;
    };
    let end = stay.next_back().unwrap_or(next);
    let (next, end) = if a <= b { (next, end) } else { (end, next) };
    from.clone_from(next);
    to.clone_from(end);
}

fn aim(formula: &mut String, to: &dyn Fn(&str) -> String) {
    *formula = relinked(formula, |link| {
        if let Some(step) = &mut link.step {
            *step = to(step);
        }
    });
}

impl TableEntries {
    /// As [`Table::aim`], for the formulas that users entered.
    pub(crate) fn aim(&mut self, to: &dyn Fn(&str) -> String) {
        for text in self.cells.values_mut().filter(|text| is_formula(text)) {
            aim(text, to);
        }
    }
}

/// A formula whose range was drawn in as a row or column at an end of it was deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// The checklist it is in, by its id.
    pub(crate) list: String,
    step: String,
    cell: CellId,
    /// Whether a user entered it.
    entered: bool,
    was: String,
    now: String,
}

impl Moved {
    /// Puts the formula back as it was, unless it was changed since. Whether it did.
    pub(crate) fn put_back(&self, list: &mut Checklist) -> bool {
        if list.id != self.list {
            return false;
        }
        let Some(step) = list.step_mut(&self.step) else {
            return false;
        };
        let mut formulas = formulas_in(step);
        let held = formulas.find(|(cell, entered, text)| {
            *cell == self.cell && *entered == self.entered && **text == self.now
        });
        held.map(|(_, _, text)| self.was.clone_into(text)).is_some()
    }
}

/// All formulas in a step's table: the author's, and with `true` those that users entered.
fn formulas_in(step: &mut Step) -> impl Iterator<Item = (CellId, bool, &mut String)> {
    let rows = step.table.iter_mut().flat_map(|table| &mut table.rows);
    let own = rows.flat_map(|row| {
        let id = &row.id;
        let cells = row.cells.iter_mut();
        cells.map(move |(column, cell)| (CellId::new(id, column), false, &mut cell.text))
    });
    let entries = match &mut step.answer.value {
        Some(AnswerValue::Table(entries)) => Some(entries),
        _ => None,
    };
    let entered = entries.into_iter().flat_map(|entries| &mut entries.cells);
    let entered = entered.map(|(cell, text)| (cell.clone(), true, text));
    own.chain(entered).filter(|(_, _, text)| is_formula(text))
}

/// Points all formulas in `list` at other steps.
pub(crate) fn aim_list(list: &mut Checklist, to: &dyn Fn(&str) -> String) {
    for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
        if let Some(table) = &mut step.table {
            table.aim(to);
        }
        if let Some(AnswerValue::Table(entries)) = &mut step.answer.value {
            entries.aim(to);
        }
    }
}

/// A row as it is in order, with those that were deleted.
#[derive(Clone)]
struct RowAt {
    id: String,
    added: bool,
    like: Option<String>,
    /// Where it is in the grid. `None` if it was deleted.
    at: Option<usize>,
}

/// A step with a table, to be put in a [`Book`].
#[derive(Clone, Copy, Debug)]
pub struct Leaf<'a> {
    /// The checklist it is in.
    pub list: &'a Checklist,
    /// The step.
    pub step: &'a Step,
    /// What is entered in its table.
    pub value: Option<&'a AnswerValue>,
}

#[derive(Clone)]
pub(super) struct Sheet {
    pub(super) step: String,
    pub(super) list: String,
    /// The step has no table: the one cell is its answer.
    answer: bool,
    /// What formulas in its own checklist call it. Empty if more than one there is called that.
    code: String,
    /// What formulas in other checklists call it.
    name: String,
    pub(super) grid: Grid,
    rows: Vec<RowAt>,
    /// The columns and the rows that are not there any more.
    gone: [Gone; 2],
    /// The cells whose result stays as it was.
    pub(super) frozen: HashMap<CellId, FrozenCell>,
}

impl Sheet {
    fn of(leaf: &Leaf<'_>) -> Option<Self> {
        if leaf.step.answer_type != AnswerType::Table {
            return Some(Self::of_answer(leaf));
        }
        let table = leaf.step.table.as_ref()?;
        let none = TableEntries::default();
        let entries = match leaf.value {
            Some(AnswerValue::Table(entries)) => entries,
            _ => &none,
        };
        let grid = leaf.step.grid(leaf.value)?;
        let at: HashMap<&str, usize> = grid
            .rows
            .iter()
            .zip(0..)
            .map(|(row, ix)| (row.id.as_str(), ix))
            .collect();
        let rows = entries.order(table).into_iter().map(|(id, added)| RowAt {
            id: id.to_owned(),
            added: added.is_some(),
            like: added.and_then(|added| added.like.clone()),
            at: at.get(id).copied(),
        });
        let rows = rows.collect();
        let mut gone_rows = table.gone_rows.clone();
        gone_rows.add(&entries.gone);
        let frozen = leaf.list.frozen.iter().filter(|held| {
            held.step == leaf.step.id
                && (grid.cell(&held.cell)).is_some_and(|cell| cell.text == held.formula)
        });
        let frozen = frozen.map(|held| (held.cell.clone(), held.clone()));
        Some(Self {
            frozen: frozen.collect(),
            step: leaf.step.id.clone(),
            list: leaf.list.id.clone(),
            answer: false,
            code: leaf.step.code.trim().to_owned(),
            name: String::new(),
            rows,
            grid,
            gone: [table.gone_columns.clone(), gone_rows],
        })
    }

    /// The answer of a step without a table, as the one cell of a table.
    fn of_answer(leaf: &Leaf<'_>) -> Self {
        let id = answer_cell();
        let style = leaf.list.numbers.as_ref();
        let figure = leaf.value;
        let figure = figure.map_or(Figure::Empty, |value| answer_figure(value, style));
        let row = RowAt {
            id: id.row.clone(),
            added: false,
            like: None,
            at: Some(0),
        };
        let column = GridColumn {
            id: id.column.clone(),
            width: None,
        };
        Self {
            step: leaf.step.id.clone(),
            list: leaf.list.id.clone(),
            answer: true,
            code: leaf.step.code.trim().to_owned(),
            name: String::new(),
            rows: vec![row],
            grid: Grid {
                columns: vec![column],
                rows: vec![GridRow {
                    id: id.row.clone(),
                    like: None,
                    added: false,
                    repeats: false,
                    cells: vec![GridCell {
                        id,
                        text: String::new(),
                        entered: false,
                        setup: Setup::default(),
                        figure,
                        hidden: false,
                        tags: leaf.step.tags.clone(),
                    }],
                }],
                fixed_rows: true,
                shows_formulas: false,
            },
            gone: <[Gone; 2]>::default(),
            frozen: HashMap::new(),
        }
    }

    /// A link to what is left of a range whose ends were taken out.
    fn left_of(&self, link: &Link) -> Link {
        let mut link = link.clone();
        if let Link {
            from, to: Some(to), ..
        } = &mut link
        {
            let [columns, rows] = &self.gone;
            let held: Vec<&str> = self.rows.iter().map(|row| row.id.as_str()).collect();
            rows.draw_in(&held, &mut from.row, &mut to.row);
            let held = self.grid.columns.iter().map(|column| column.id.as_str());
            columns.draw_in(&held.collect::<Vec<_>>(), &mut from.column, &mut to.column);
        }
        link
    }

    /// The corners of a link: the first row and column of it, and the last ones.
    fn in_order(&self, link: &Link) -> [Corner; 2] {
        let Link { mut from, to, .. } = self.left_of(link);
        let mut to = to.unwrap_or_else(|| from.clone());
        let row = |corner: &Corner| self.rows.iter().position(|row| row.id == corner.row);
        if row(&from) > row(&to) {
            std::mem::swap(&mut from.row, &mut to.row);
            std::mem::swap(&mut from.stays_row, &mut to.stays_row);
        }
        let column = |corner: &Corner| {
            let mut columns = self.grid.columns.iter();
            columns.position(|column| column.id == corner.column)
        };
        if column(&from) > column(&to) {
            std::mem::swap(&mut from.column, &mut to.column);
            std::mem::swap(&mut from.stays_column, &mut to.stays_column);
        }
        [from, to]
    }

    fn formulas(&self) -> impl Iterator<Item = &super::GridCell> {
        let cells = self.grid.rows.iter().flat_map(|row| &row.cells);
        cells.filter(|cell| is_formula(&cell.text))
    }

    /// The formulas that are worked out.
    fn at_work(&self) -> impl Iterator<Item = &super::GridCell> {
        self.formulas()
            .filter(|cell| !self.frozen.contains_key(&cell.id))
    }

    /// Which part of the table a link is, for a formula in `own`, which is a row of this table.
    fn area(&self, link: &Link, own: Option<&str>) -> Area {
        let link = &self.left_of(link);
        let row = |corner: &Corner| self.rows.iter().position(|row| row.id == corner.row);
        let column = |corner: &Corner| {
            let mut columns = self.grid.columns.iter();
            columns.position(|column| column.id == corner.column)
        };
        let (Some(first), Some(left)) = (row(&link.from), column(&link.from)) else {
            return Area::Gone;
        };
        let Some(to) = &link.to else {
            return self.rows[first].at.map_or(Area::Blank, |row| Area::Cells {
                top: row,
                bottom: row,
                left,
                right: left,
            });
        };
        let (Some(last), Some(right)) = (row(to), column(to)) else {
            return Area::Gone;
        };
        let (top, bottom) = if first <= last {
            (&link.from, to)
        } else {
            (to, &link.from)
        };
        let (mut first, mut last) = (first.min(last), first.max(last));
        // Rows that users added at its ends belong to it, unless the formula is in one: a running
        // sum goes no further than its own row. An end with a `$` is the same for every row.
        let is_own = |ix: usize| own == Some(self.rows[ix].id.as_str());
        let stops = |end: &Corner, ix: usize| !end.stays_row && is_own(ix);
        if !stops(bottom, last) {
            while last + 1 < self.rows.len()
                && self.rows[last + 1].added
                && !stops(bottom, last + 1)
            {
                last += 1;
            }
        }
        while first > 0 && !stops(top, first) && !stops(top, first - 1) {
            let above = &self.rows[first - 1];
            let like = above.like.as_ref();
            let within = |like: &String| self.rows[first..=last].iter().any(|row| row.id == *like);
            if !above.added || !like.is_some_and(within) {
                break;
            }
            first -= 1;
        }
        let shown = || self.rows[first..=last].iter().filter_map(|row| row.at);
        match (shown().min(), shown().max()) {
            (Some(top), Some(bottom)) => Area::Cells {
                top,
                bottom,
                left: left.min(right),
                right: left.max(right),
            },
            _ => Area::Blank,
        }
    }
}

/// The cell that stands for the answer of a step without a table.
#[must_use]
pub fn answer_cell() -> CellId {
    let id = ANSWER.to_lowercase();
    CellId::new(&id, &id)
}

/// What the answer of a step without a table is in formulas: a number if it is one. The choices
/// are the same words for all people of a project, whatever their language is.
#[must_use]
pub fn answer_figure(value: &AnswerValue, style: Option<&NumberStyle>) -> Figure {
    match value {
        AnswerValue::Text(text) => Figure::answered_in(text, style),
        AnswerValue::Choice(choice) => {
            let word = choice_word(choice);
            Figure::Text(word.map_or_else(|| choice.clone(), str::to_owned))
        }
        AnswerValue::Table(_) => Figure::Empty,
    }
}

/// Whether a result is what the engine calls TRUE or FALSE, which is shown as a text.
#[must_use]
pub fn is_truth(text: &str) -> bool {
    matches!(text, "TRUE" | "FALSE")
}

/// What formulas call the choice that is stored as `choice`.
#[must_use]
pub fn choice_word(choice: &str) -> Option<&'static str> {
    Some(match choice {
        "yes" => "Yes",
        "no" => "No",
        "na" => "N/A",
        NO_EXCEPTIONS => "No exceptions",
        SEE_COMMENT => "See comment",
        _ => return None,
    })
}

/// Which cells a link is about, by their places.
enum Area {
    Cells {
        top: usize,
        bottom: usize,
        left: usize,
        right: usize,
    },
    /// Rows that were deleted: nothing is in them.
    Blank,
    /// The author took them out.
    Gone,
}

/// What the formulas of some tables come to, and which cells of any table rules hide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    /// By step and cell.
    figures: HashMap<String, HashMap<CellId, Figure>>,
    hidden: Hidden,
}

impl Results {
    /// What a formula comes to.
    #[must_use]
    pub fn figure(&self, step: &str, cell: &CellId) -> Option<&Figure> {
        self.figures.get(step)?.get(cell)
    }

    /// Puts the results in the table of `step`, and takes out what rules hide.
    pub fn put_in(&self, step: &str, grid: &mut Grid) {
        if let Some(figures) = self.figures.get(step) {
            grid.fill_in(figures);
        }
        grid.hide(step, &self.hidden);
    }
}

/// A cell that a rule goes by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Look {
    pub(crate) step: String,
    pub(crate) cell: CellId,
    /// The author's row that its row is one more of.
    pub(crate) like: Option<String>,
}

/// A part of a formula to work out beside the tables.
struct Extra<'a> {
    /// The table and the cell that the formula is written in.
    at: usize,
    cell: &'a CellId,
    /// All of it, if it can be read.
    whole: Option<&'a str>,
}

/// A formula as the engine gets it.
struct Plain {
    text: String,
    /// Why it has no result, where the engine cannot know.
    why: Option<Fault>,
}

/// A cell by its table, row and column.
type CellAt = (usize, usize, usize);

/// The tables of a project as they are at the moment.
#[derive(Clone, Default)]
pub struct Book {
    pub(super) sheets: Vec<Sheet>,
    steps: HashMap<String, usize>,
    /// By the library step that they came from.
    mothers: HashMap<String, Vec<usize>>,
    pub(super) tags: Tags,
    /// A checklist of the project is not here, as it cannot be read.
    lacks: bool,
}

impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names = self.sheets.iter().map(|sheet| &sheet.name);
        f.debug_list().entries(names).finish()
    }
}

impl Book {
    /// The tables of these steps, and the answers of those without one.
    #[must_use]
    pub fn new<'a>(leaves: impl IntoIterator<Item = Leaf<'a>>) -> Self {
        let mut out = Self::default();
        let mut names = Vec::new();
        for leaf in leaves {
            let Some(sheet) = Sheet::of(&leaf) else {
                continue;
            };
            let ix = out.sheets.len();
            out.steps.insert(sheet.step.clone(), ix);
            for is in leaf.list.library.iter().chain(&leaf.list.taken) {
                if let Some(part) = is.parts.get(&sheet.step) {
                    out.mothers.entry(part.id.clone()).or_default().push(ix);
                }
            }
            out.tags.note(ix, &sheet);
            out.sheets.push(sheet);
            names.push((leaf.step.code.trim(), leaf.list.title.trim()));
        }
        let mut uses: HashMap<String, usize> = HashMap::new();
        let mut near: HashMap<(String, String), usize> = HashMap::new();
        for sheet in &out.sheets {
            let code = sheet.code.to_lowercase();
            *uses.entry(code.clone()).or_default() += 1;
            *near.entry((sheet.list.clone(), code)).or_default() += 1;
        }
        for sheet in &mut out.sheets {
            if near.get(&(sheet.list.clone(), sheet.code.to_lowercase())) != Some(&1) {
                sheet.code.clear();
            }
        }
        let mut taken = HashSet::new();
        let mut last: HashMap<String, usize> = HashMap::new();
        for (sheet, (code, title)) in out.sheets.iter_mut().zip(names) {
            let alone = !code.is_empty() && uses.get(&code.to_lowercase()) == Some(&1);
            let name = if alone {
                code.to_owned()
            } else {
                format!("[{title}]{code}")
            };
            let mut free = name.clone();
            // Many steps can be without a code: each goes on from the number before.
            let number = last.entry(name.to_lowercase()).or_insert(1);
            while !taken.insert(free.to_lowercase()) {
                *number += 1;
                free = format!("{name} ({number})");
            }
            sheet.name = free;
        }
        out.settle_frozen();
        out
    }

    /// Says whether checklists of the project are not here because they cannot be read. What may take
    /// something from them has no result then, as one without them would be wrong: see
    /// [`Self::may_lack`].
    #[must_use]
    pub const fn with_unread(mut self, lacks: bool) -> Self {
        self.lacks = lacks;
        self
    }

    /// The table of a step.
    pub(super) fn sheet(&self, step: &str) -> Option<&Sheet> {
        self.steps.get(step).map(|ix| &self.sheets[*ix])
    }

    /// All tables of these checklists, with what is saved in them.
    #[must_use]
    pub fn of_lists<'a>(lists: impl IntoIterator<Item = &'a Checklist>) -> Self {
        Self::new(lists.into_iter().flat_map(|list| {
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            steps.map(move |step| Leaf {
                list,
                step,
                value: step.answer.value.as_ref(),
            })
        }))
    }

    /// Whether any cell has a formula.
    #[must_use]
    pub fn has_formulas(&self) -> bool {
        self.sheets
            .iter()
            .any(|sheet| sheet.formulas().next().is_some())
    }

    /// Whether a formula takes something from a table that is not here.
    #[must_use]
    pub fn needs_more(&self) -> bool {
        self.sheets.iter().zip(0..).any(|(sheet, ix)| {
            let mut links = sheet.at_work().flat_map(|cell| links(&cell.text));
            links.any(|link| self.target(ix, &link).is_none())
        })
    }

    /// Whether what [`Self::work_out`] finds for these steps can be something else later, with
    /// nothing changed but the time.
    #[must_use]
    pub fn goes_by_time(&self, steps: &[&str]) -> bool {
        let by_time = |sheet: &Sheet| sheet.formulas().any(|cell| goes_by_time(&cell.text));
        // Few tables ask for the time, and then nothing is left to find out.
        self.sheets.iter().any(by_time)
            && self
                .needed(steps)
                .iter()
                .any(|ix| by_time(&self.sheets[*ix]))
    }

    /// What formulas in the table `from` call the table `to`.
    fn called(&self, from: usize, to: usize) -> &str {
        let sheet = &self.sheets[to];
        if sheet.list == self.sheets[from].list && !sheet.code.is_empty() {
            &sheet.code
        } else {
            &sheet.name
        }
    }

    /// The table that formulas in the table `from` call `name`.
    fn find(&self, from: usize, name: &str) -> Option<usize> {
        let name = name.trim().to_lowercase();
        let all = || self.sheets.iter().enumerate();
        let list = &self.sheets[from].list;
        let near = all().find(|(_, sheet)| {
            sheet.list == *list && !sheet.code.is_empty() && sheet.code.to_lowercase() == name
        });
        let any = || all().find(|(_, sheet)| sheet.name.to_lowercase() == name);
        near.or_else(any).map(|(ix, _)| ix)
    }

    /// The table that a link in the table `from` is about.
    fn target(&self, from: usize, link: &Link) -> Option<usize> {
        let Some(step) = &link.step else {
            return Some(from);
        };
        if let Some(ix) = self.steps.get(step) {
            return Some(*ix);
        }
        // The one that came along with this one, if there are more.
        let all = self.mothers.get(step)?;
        let list = &self.sheets[from].list;
        let near = all.iter().find(|ix| self.sheets[**ix].list == *list);
        near.or_else(|| all.first()).copied()
    }

    /// A formula of the table `at` as the engine gets it.
    fn plain(&self, at: usize, own: &str, formula: &str, hidden: &Hidden) -> Plain {
        let mut plain = self.spelled(at, own, formula, hidden);
        if plain.text.len() > LONGEST_PLAIN {
            // The file was not made by Slide.
            plain.text = format!("={GONE}");
        }
        plain
    }

    /// As [`Self::plain`], however long it is.
    fn spelled(&self, at: usize, own: &str, formula: &str, hidden: &Hidden) -> Plain {
        let (mut out, mut why) = (String::new(), None);
        for piece in pieces(formula) {
            let link = match piece {
                Piece::Text(text) => {
                    out.push_str(text);
                    continue;
                }
                Piece::Tag(tag) => {
                    let lacks = self.put_tag(tag, hidden, &mut out);
                    why = why.or(lacks);
                    continue;
                }
                Piece::Link(link) => link,
            };
            let Some(target) = self.target(at, &link) else {
                let gone = if self.lacks {
                    Fault::ListUnread
                } else {
                    Fault::NoTable
                };
                why = why.or(Some(gone));
                out.push_str(GONE);
                continue;
            };
            let own = (target == at).then_some(own);
            let _ = match self.sheets[target].area(&link, own) {
                Area::Gone => write!(out, "{GONE}"),
                Area::Blank => write!(out, "{NOWHERE}"),
                Area::Cells {
                    top,
                    bottom,
                    left,
                    right,
                } => {
                    let name = |row: usize, column| format!("${}${}", column_name(column), row + 1);
                    let from = name(top, left);
                    if link.to.is_some() {
                        write!(out, "T{target}!{from}:{}", name(bottom, right))
                    } else {
                        write!(out, "T{target}!{from}")
                    }
                }
            };
        }
        Plain { text: out, why }
    }

    /// The tables that these steps need, theirs with them.
    fn needed(&self, steps: &[&str]) -> Vec<usize> {
        let starts = steps
            .iter()
            .filter_map(|step| self.steps.get(*step).copied());
        self.needed_from(starts.collect())
    }

    fn needed_from(&self, mut wait: VecDeque<usize>) -> Vec<usize> {
        let mut out = Vec::new();
        let (mut seen, mut tags) = (HashSet::new(), HashSet::new());
        while let Some(ix) = wait.pop_front() {
            if !seen.insert(ix) {
                continue;
            }
            out.push(ix);
            for cell in self.sheets[ix].at_work() {
                wait.extend(self.taken_by(ix, &cell.text, &mut tags));
            }
        }
        // Whoever asks for the same tables asks for the same, whichever step they begin with.
        out.sort_unstable();
        out
    }

    /// The tables that a formula of the table `at` takes something from. Those of a tag in `tags`
    /// are left out, and each that it goes by is put there.
    fn taken_by(&self, at: usize, formula: &str, tags: &mut HashSet<u64>) -> Vec<usize> {
        let mut out = Vec::new();
        for piece in pieces(formula) {
            match piece {
                Piece::Link(link) => out.extend(self.target(at, &link)),
                Piece::Tag(tag) if tags.insert(tag) => out.extend(self.tagged_sheets(tag)),
                Piece::Text(_) | Piece::Tag(_) => {}
            }
        }
        out
    }

    /// Works out the formulas in the tables of these steps, and in those that they need.
    #[must_use]
    pub fn work_out(&self, steps: &[&str], hidden: &Hidden) -> Results {
        let needed = self.needed(steps);
        let mut formulas = needed.iter().flat_map(|ix| self.sheets[*ix].formulas());
        let any = formulas.next().is_some();
        let mut figures = if any {
            self.run(&needed, hidden, None, &[]).0
        } else {
            HashMap::new()
        };
        if self.lacks {
            for (ix, row, column) in self.lacking(&needed) {
                let sheet = &self.sheets[ix];
                let cell = &sheet.grid.rows[row].cells[column].id;
                let figures = figures.get_mut(&sheet.step);
                if let Some(figure) = figures.and_then(|held| held.get_mut(cell)) {
                    *figure = Figure::Fault(Fault::ListUnread);
                }
            }
        }
        Results {
            figures,
            hidden: hidden.clone(),
        }
    }

    /// What `part` of a formula that is being written in a cell of `step` comes to, as both are
    /// typed. For cells from one to another that is what each of them has.
    ///
    /// # Errors
    ///
    /// Says what cannot be read, and why.
    pub fn part(
        &self,
        step: &str,
        cell: &CellId,
        [part, whole]: [&str; 2],
        style: &NumberStyle,
        hidden: &Hidden,
    ) -> Result<Vec<Figure>, BadFormula> {
        let at = *self.steps.get(step).ok_or(BadFormula::Unreadable)?;
        let part = part.trim().trim_start_matches('=');
        let read = |typed: &str| self.read(step, cell, &format!("={typed}"), style);
        let (stored, many) = match read(part) {
            // More than one value by itself is what a range is.
            Err(BadFormula::ManyValues) => (self.stored(at, &format!("={part}"), style)?, true),
            read => (read?, false),
        };
        let whole = read(whole.trim().trim_start_matches('=')).ok();
        let mut needs = VecDeque::from([at]);
        let mut tags = HashSet::new();
        for formula in std::iter::once(&stored).chain(&whole) {
            needs.extend(self.taken_by(at, formula, &mut tags));
        }
        let needed = self.needed_from(needs);
        let extra = Extra {
            at,
            cell,
            whole: whole.as_deref(),
        };
        let beside = (stored.clone(), self.plain(at, &cell.row, &stored, hidden));
        let (figures, values) = self.run(&needed, hidden, Some(&extra), &[beside]);
        let value = values.into_iter().next().map(|figure| match figure {
            Figure::Number(number, _) => {
                Figure::Number(number, self.shape_of(at, &cell.row, &stored, hidden))
            }
            figure => figure,
        });
        let mut pieces = pieces(&stored).into_iter();
        let area = match (pieces.next(), pieces.next(), pieces.next()) {
            (Some(Piece::Text("=")), Some(Piece::Link(link)), Some(Piece::Text("")))
                if link.to.is_some() =>
            {
                self.target(at, &link).map(|target| {
                    let own = (target == at).then_some(cell.row.as_str());
                    (target, self.sheets[target].area(&link, own))
                })
            }
            _ => None,
        };
        let Some((
            target,
            Area::Cells {
                top,
                bottom,
                left,
                right,
            },
        )) = area
        else {
            if many {
                return Err(BadFormula::ManyValues);
            }
            return Ok(vec![value.unwrap_or(Figure::Fault(Fault::Value))]);
        };
        let sheet = &self.sheets[target];
        let made = figures.get(&sheet.step);
        let rows = sheet.grid.rows[top..=bottom].iter();
        let cells = rows.flat_map(|line| line.cells[left..=right].iter().map(move |c| (line, c)));
        let figure = |(line, held): (&GridRow, &GridCell)| {
            if hidden.hides(&sheet.step, &held.id, line.like.as_deref()) {
                return Figure::Empty;
            }
            let made = made.and_then(|made| made.get(&held.id));
            made.unwrap_or(&held.figure).clone()
        };
        Ok(cells.map(figure).collect())
    }

    /// What formulas come to that are in no table, and take from none but by tags.
    pub(super) fn beside(&self, formulas: &[String], hidden: &Hidden) -> Vec<Figure> {
        let tags: BTreeSet<u64> = formulas.iter().flat_map(|one| tags_in(one)).collect();
        let sheets = tags.iter().flat_map(|tag| self.tagged_sheets(*tag));
        let needed = self.needed_from(sheets.collect());
        let formulas: Vec<(String, Plain)> = formulas
            .iter()
            .map(|formula| (formula.clone(), self.plain(usize::MAX, "", formula, hidden)))
            .collect();
        let shape = |formula: &str| match pieces(formula).as_slice() {
            [Piece::Text(text), Piece::Tag(tag), _]
                if ByTag::before(text).is_some_and(|(kind, _)| kind == ByTag::Value) =>
            {
                self.tag_shape(*tag, hidden)
            }
            _ => Shape::General,
        };
        let (_, figures) = self.run(&needed, hidden, None, &formulas);
        let shaped =
            figures
                .into_iter()
                .zip(&formulas)
                .map(|(figure, (formula, _))| match figure {
                    Figure::Number(number, _) => Figure::Number(number, shape(formula)),
                    figure => figure,
                });
        shaped.collect()
    }

    /// The results of the formulas in the `needed` tables, and those of the formulas `beside` them,
    /// each as it is stored and as the engine gets it. Without the engine there are none.
    fn run(
        &self,
        needed: &[usize],
        hidden: &Hidden,
        extra: Option<&Extra<'_>>,
        beside: &[(String, Plain)],
    ) -> (HashMap<String, HashMap<CellId, Figure>>, Vec<Figure>) {
        let is_hidden = |ix: usize, line: &GridRow, cell: &GridCell| {
            hidden.hides(&self.sheets[ix].step, &cell.id, line.like.as_deref())
        };
        let mut puts = Vec::new();
        let mut whys = Vec::new();
        let mut made = Vec::new();
        let mut kept = Vec::new();
        let mut tags = BTreeSet::new();
        // The sheet that is there from the start stays empty.
        for (ix, page) in needed.iter().zip(1..) {
            for (line, row) in self.sheets[*ix].grid.rows.iter().zip(1..) {
                for (cell, column) in line.cells.iter().zip(1..) {
                    if is_hidden(*ix, line, cell) {
                        continue;
                    }
                    // The cell being written has what is written so far.
                    let written = extra.filter(|extra| extra.at == *ix && *extra.cell == cell.id);
                    let text = match written {
                        Some(extra) => extra.whole.unwrap_or_default(),
                        None => &cell.text,
                    };
                    let frozen = self.sheets[*ix].frozen.get(&cell.id);
                    let frozen = frozen.filter(|_| written.is_none()).map(FrozenCell::figure);
                    let figure = frozen.as_ref().unwrap_or(&cell.figure);
                    if let Some(figure) = &frozen {
                        kept.push((*ix, cell, figure.clone()));
                    }
                    let what = if is_formula(text) && frozen.is_none() {
                        let plain = self.plain(*ix, &line.id, text, hidden);
                        tags.extend(tags_in(text));
                        whys.push(plain.why);
                        made.push((*ix, line, cell));
                        Put::Formula(plain.text)
                    } else if written.is_some() {
                        continue;
                    } else {
                        match Put::held(cell, figure, frozen.is_some()) {
                            Some(held) => held,
                            None => continue,
                        }
                    };
                    puts.push(((page, row, column), what));
                }
            }
        }
        for ((stored, plain), row) in beside.iter().zip(1..) {
            tags.extend(tags_in(stored));
            whys.push(plain.why);
            puts.push(((0, row, 1), Put::Formula(plain.text.clone())));
        }
        let mut names: Vec<String> = needed.iter().map(|ix| format!("T{ix}")).collect();
        for tag in tags {
            names.push(page_name(tag));
            let page = u32::try_from(names.len()).unwrap_or(u32::MAX);
            self.tag_page(tag, page, hidden, &mut puts);
        }
        let Some(figures) = figures_of(names, puts) else {
            return (HashMap::new(), Vec::new());
        };
        let mut figures = figures
            .iter()
            .zip(whys)
            .map(|(figure, why)| match (figure, why) {
                (Figure::Fault(_), Some(why)) => Figure::Fault(why),
                (figure, _) => figure.clone(),
            });
        let mut out: HashMap<String, HashMap<CellId, Figure>> = needed
            .iter()
            .map(|ix| (self.sheets[*ix].step.clone(), HashMap::new()))
            .collect();
        for (ix, cell, figure) in kept {
            if let Some(held) = out.get_mut(&self.sheets[ix].step) {
                held.insert(cell.id.clone(), figure);
            }
        }
        for ((ix, line, cell), figure) in made.into_iter().zip(&mut figures) {
            let figure = match figure {
                Figure::Number(number, _) => {
                    let shape = self.shape_of(ix, &line.id, &cell.text, hidden);
                    Figure::Number(number, shape)
                }
                figure => figure,
            };
            if let Some(held) = out.get_mut(&self.sheets[ix].step) {
                held.insert(cell.id.clone(), figure);
            }
        }
        (out, figures.collect())
    }

    /// What the cells come to that `wanted` names with their steps. One that is hidden or not there
    /// comes to nothing.
    pub(crate) fn figures(&self, wanted: &[(&str, &CellId)], hidden: &Hidden) -> Vec<Figure> {
        let place = |step: &str, cell: &CellId| {
            let sheet = &self.sheets[*self.steps.get(step)?];
            let (row, column) = sheet.grid.place(cell)?;
            let line = &sheet.grid.rows[row];
            (!hidden.hides(step, cell, line.like.as_deref())).then(|| &line.cells[column])
        };
        let made = |(step, cell): &(&str, &CellId)| {
            place(step, cell).is_some_and(|held| is_formula(&held.text))
        };
        let steps: BTreeSet<&str> = wanted
            .iter()
            .filter(|one| made(one))
            .map(|(step, _)| *step)
            .collect();
        let steps: Vec<&str> = steps.into_iter().collect();
        let results = self.work_out(&steps, hidden);
        let figure = |(step, cell): &(&str, &CellId)| {
            let Some(held) = place(step, cell) else {
                return Figure::Empty;
            };
            let result = results.figure(step, cell);
            result.unwrap_or(&held.figure).clone()
        };
        wanted.iter().map(figure).collect()
    }

    /// The cells that the result of a cell depends on, with itself.
    pub(crate) fn needs(&self, step: &str, cell: &CellId) -> Vec<Look> {
        let name = |(ix, row, column): CellAt| {
            let sheet = &self.sheets[ix];
            let line = &sheet.grid.rows[row];
            Look {
                step: sheet.step.clone(),
                cell: line.cells[column].id.clone(),
                like: line.like.clone(),
            }
        };
        let needs = self.needs_until(step, &[cell], false).into_iter();
        needs.map(name).collect()
    }

    /// As [`Self::needs`], by their places. With `signed`, a result that stays as it was signed
    /// needs no others.
    fn needs_until(&self, step: &str, cells: &[&CellId], signed: bool) -> HashSet<CellAt> {
        let mut seen = HashSet::new();
        let start = cells.iter().filter_map(|cell| {
            let ix = *self.steps.get(step)?;
            let place = self.sheets[ix].grid.place(cell)?;
            Some((ix, place.0, place.1))
        });
        let mut wait: Vec<CellAt> = start.collect();
        while let Some(at) = wait.pop() {
            if !seen.insert(at) {
                continue;
            }
            let line = &self.sheets[at.0].grid.rows[at.1];
            if signed && self.sheets[at.0].frozen.contains_key(&line.cells[at.2].id) {
                continue;
            }
            for tag in tags_in(&line.cells[at.2].text) {
                wait.extend(self.tags.places(tag));
            }
            wait.extend(self.linked(at));
        }
        seen
    }

    /// The cells that the formula in the cell `at` has links to.
    fn linked(&self, at: CellAt) -> Vec<CellAt> {
        let line = &self.sheets[at.0].grid.rows[at.1];
        let mut out = Vec::new();
        for link in links(&line.cells[at.2].text) {
            let Some(target) = self.target(at.0, &link) else {
                continue;
            };
            let own = (target == at.0).then_some(line.id.as_str());
            if let Area::Cells {
                top,
                bottom,
                left,
                right,
            } = self.sheets[target].area(&link, own)
            {
                out.extend(
                    (top..=bottom)
                        .flat_map(|row| (left..=right).map(move |column| (target, row, column))),
                );
            }
        }
        out
    }

    /// Whether what one of `cells` comes to can be something else once other checklists are there
    /// too: it takes from a table that is not here, or goes by a tag. What it was signed with stays.
    #[must_use]
    pub fn may_lack(&self, step: &str, cells: &[&CellId]) -> bool {
        self.needs_until(step, cells, true).into_iter().any(|at| {
            let sheet = &self.sheets[at.0];
            let held = &sheet.grid.rows[at.1].cells[at.2];
            !sheet.frozen.contains_key(&held.id) && self.lacks_itself(at.0, &held.text)
        })
    }

    /// Whether a formula of the table `at` takes from one that is not here, or goes by a tag.
    fn lacks_itself(&self, at: usize, formula: &str) -> bool {
        tags_in(formula).next().is_some()
            || links(formula).any(|link| self.target(at, &link).is_none())
    }

    /// The cells of these tables that [`Self::may_lack`] is so for.
    fn lacking(&self, needed: &[usize]) -> HashSet<CellAt> {
        let made = |(ix, row, column): CellAt| {
            let sheet = &self.sheets[ix];
            let cell = &sheet.grid.rows[row].cells[column];
            let is_made = is_formula(&cell.text) && !sheet.frozen.contains_key(&cell.id);
            is_made.then_some(cell.text.as_str())
        };
        let mut wait = Vec::new();
        let mut users: HashMap<CellAt, Vec<CellAt>> = HashMap::new();
        for ix in needed {
            for (row, line) in self.sheets[*ix].grid.rows.iter().enumerate() {
                for at in (0..line.cells.len()).map(|column| (*ix, row, column)) {
                    let Some(formula) = made(at) else {
                        continue;
                    };
                    if self.lacks_itself(*ix, formula) {
                        wait.push(at);
                        continue;
                    }
                    for from in self.linked(at) {
                        if made(from).is_some() {
                            users.entry(from).or_default().push(at);
                        }
                    }
                }
            }
        }
        let mut out = HashSet::new();
        while let Some(at) = wait.pop() {
            if out.insert(at) {
                wait.extend(users.remove(&at).unwrap_or_default());
            }
        }
        out
    }

    /// The steps whose tables that of `step` needs, itself with them.
    #[must_use]
    pub fn needed_by(&self, step: &str) -> BTreeSet<&str> {
        let needed = self.needed(&[step]).into_iter();
        needed.map(|ix| self.sheets[ix].step.as_str()).collect()
    }

    /// The part of a table that `text` names, such as `B3`, the row `3`, the column `B`, in another
    /// table `'MAT-004'!3`, or `MAT-004` for all of it, as [`Self::spot_name`] calls them. `None`
    /// if there is none.
    #[must_use]
    pub fn spot(&self, step: &str, text: &str) -> Option<Spot> {
        let own = self.steps.get(step).copied();
        let table = |name: &str| {
            let name = name.trim();
            let bare = name.strip_prefix('\'');
            let bare = bare.and_then(|name| name.strip_suffix('\''));
            let name = bare.map_or_else(|| name.to_owned(), |name| name.replace("''", "'"));
            let found = if let Some(own) = own {
                self.find(own, &name)
            } else {
                let name = name.to_lowercase();
                let mut names = self.sheets.iter().map(|sheet| sheet.name.to_lowercase());
                names.position(|held| held == name)
            };
            // An answer has no parts, and is hidden with its step.
            found.filter(|at| !self.sheets[*at].answer)
        };
        let whole = |at: usize| Spot {
            step: self.sheets[at].step.clone(),
            row: None,
            column: None,
        };
        let text = text.trim();
        let (at, place) = match text.rsplit_once('!') {
            Some((name, "")) => return table(name).map(whole),
            Some((name, place)) => (table(name)?, place.trim()),
            // A step can be called 3 as well: the row goes first.
            None => {
                let here = own.and_then(|own| self.place_in(own, text));
                return here.or_else(|| table(text).filter(|_| !text.is_empty()).map(whole));
            }
        };
        self.place_in(at, place)
    }

    /// `B3`, the row `3` or the column `B` of a table.
    fn place_in(&self, at: usize, place: &str) -> Option<Spot> {
        let sheet = &self.sheets[at];
        let letters = place.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &place[letters.len()..];
        if place.is_empty() {
            return None;
        }
        let row = match digits {
            "" => None,
            digits => {
                let at: usize = digits.parse().ok()?;
                // What users add comes and goes.
                let row = sheet.grid.rows.get(at.checked_sub(1)?)?;
                Some((!row.added).then(|| row.id.clone())?)
            }
        };
        let column = match letters {
            "" => None,
            letters => {
                let mut columns = sheet.grid.columns.iter().enumerate();
                let named = |ix: usize| column_name(ix).eq_ignore_ascii_case(letters);
                Some(columns.find(|(ix, _)| named(*ix))?.1.id.clone())
            }
        };
        Some(Spot {
            step: sheet.step.clone(),
            row,
            column,
        })
    }

    /// The table and the place in it of a part of one, as formulas of `step` call them: `MAT-004`
    /// and `B3`, the row `3` or the column `B`. The table is `None` if it is the step's own, and
    /// the place empty for all of it. `None` if the part is not there any more.
    #[must_use]
    pub fn spot_name(&self, step: &str, spot: &Spot) -> Option<(Option<String>, String)> {
        let to = *self.steps.get(&spot.step)?;
        let from = self.steps.get(step).copied();
        let grid = &self.sheets[to].grid;
        let mut place = String::new();
        if let Some(column) = &spot.column {
            let at = grid.columns.iter().position(|held| held.id == *column)?;
            place.push_str(&column_name(at));
        }
        if let Some(row) = &spot.row {
            let at = grid.rows.iter().position(|held| held.id == *row)?;
            let _ = write!(place, "{}", at + 1);
        }
        let table = (from != Some(to)).then(|| {
            let name = from.map(|from| self.called(from, to));
            name.unwrap_or(&self.sheets[to].name).to_owned()
        });
        Some((table, place))
    }

    /// How a result is written if its cell does not say: as the cell it is simply taken from.
    fn shape_of(&self, at: usize, own: &str, formula: &str, hidden: &Hidden) -> Shape {
        let mut pieces = pieces(formula).into_iter();
        let (start, link, end) = (pieces.next(), pieces.next(), pieces.next());
        if let (Some(Piece::Text(start)), Some(Piece::Tag(tag)), Some(Piece::Text(")"))) =
            (&start, &link, &end)
            && pieces.next().is_none()
            && ByTag::before(start) == Some((ByTag::Value, 1))
        {
            return self.tag_shape(*tag, hidden);
        }
        let (Some(Piece::Text("=")), Some(Piece::Link(link)), Some(Piece::Text(""))) =
            (start, link, end)
        else {
            return Shape::General;
        };
        let Some(target) = self.target(at, &link) else {
            return Shape::General;
        };
        let sheet = &self.sheets[target];
        let Area::Cells { top, left, .. } = sheet.area(&link, (target == at).then_some(own)) else {
            return Shape::General;
        };
        let cell = &sheet.grid.rows[top].cells[left];
        match (cell.setup.shape, &cell.figure) {
            (Some(shape), _) if shape.is_number() => shape,
            (_, Figure::Number(_, shape)) => *shape,
            _ => Shape::General,
        }
    }

    /// What a formula of `step` calls a cell of the table of the step `other`.
    #[must_use]
    pub fn cell_name(&self, step: &str, other: &str, cell: &CellId) -> Option<String> {
        let (from, to) = (*self.steps.get(step)?, *self.steps.get(other)?);
        let sheet = &self.sheets[to];
        let mut name = sheet.grid.name(cell)?;
        if from == to {
            return Some(name);
        }
        if sheet.answer {
            ANSWER.clone_into(&mut name);
        }
        let table = self.called(from, to).replace('\'', "''");
        Some(format!("'{table}'!{name}"))
    }

    /// A formula of a cell of `step` as it is typed.
    #[must_use]
    pub fn typed(&self, step: &str, cell: &CellId, formula: &str, style: &NumberStyle) -> String {
        let mut out = String::new();
        let mut words = Local::new(style);
        for piece in pieces(formula) {
            match piece {
                Piece::Text(text) => words.put(text, &mut out),
                Piece::Tag(tag) => match self.tag_typed(tag) {
                    Some(name) => out.push_str(&name),
                    None => out.push_str(GONE),
                },
                Piece::Link(link) => {
                    let _ = write!(out, "{}", self.link_name(step, cell, &link));
                }
            }
        }
        out
    }

    fn link_name(&self, step: &str, cell: &CellId, link: &Link) -> String {
        let at = self.steps.get(step);
        let target = at.and_then(|at| Some((*at, self.target(*at, link)?)));
        let Some((at, target)) = target else {
            return GONE.to_owned();
        };
        let sheet = &self.sheets[target];
        let own = (target == at).then_some(cell.row.as_str());
        let Area::Cells {
            top,
            bottom,
            left,
            right,
        } = sheet.area(link, own)
        else {
            return GONE.to_owned();
        };
        let mark = |on| if on { "$" } else { "" };
        // From left to right and from top to bottom, whichever way it was typed: a `$` goes with its
        // row or column.
        let [from, to] = sheet.in_order(link);
        let name = |corner: &Corner, row: usize, column: usize| {
            let (fixed, stays) = (mark(corner.stays_column), mark(corner.stays_row));
            format!("{fixed}{}{stays}{}", column_name(column), row + 1)
        };
        let mut out = String::new();
        if target != at {
            let _ = write!(out, "'{}'!", self.called(at, target).replace('\'', "''"));
        }
        if sheet.answer {
            out.push_str(ANSWER);
            return out;
        }
        out.push_str(&name(&from, top, left));
        if link.to.is_some() {
            let _ = write!(out, ":{}", name(&to, bottom, right));
        }
        out
    }

    /// What was typed in a cell of `step`, as it is kept.
    ///
    /// # Errors
    ///
    /// Says what cannot be read, and why.
    pub fn read(
        &self,
        step: &str,
        cell: &CellId,
        typed: &str,
        style: &NumberStyle,
    ) -> Result<String, BadFormula> {
        let at = *self.steps.get(step).ok_or(BadFormula::Unreadable)?;
        if self.lacks && typed.contains(GONE) {
            return Err(BadFormula::ListUnread);
        }
        let out = self.stored(at, typed, style)?;
        if out.chars().count() > LONGEST
            || self
                .spelled(at, &cell.row, &out, &Hidden::default())
                .text
                .len()
                > LONGEST_PLAIN
        {
            return Err(BadFormula::TooLong);
        }
        self.try_out(at, cell, &out)?;
        Ok(out)
    }

    /// What was typed in the table `at`, with the cells in it by their ids.
    fn stored(&self, at: usize, typed: &str, style: &NumberStyle) -> Result<String, BadFormula> {
        if typed.trim() == "=" {
            return Err(BadFormula::Unreadable);
        }
        let mut reader = Reader {
            book: self,
            at,
            style,
            text: typed.trim().chars().collect(),
            ix: 0,
            within: Within::default(),
            out: String::new(),
        };
        reader.run()?;
        Ok(reader.out)
    }

    /// Has the engine read a formula, with all cells empty.
    fn try_out(&self, at: usize, cell: &CellId, formula: &str) -> Result<(), BadFormula> {
        let plain = self.plain(at, &cell.row, formula, &Hidden::default());
        let targets = self.taken_by(at, formula, &mut HashSet::new());
        let targets = targets.into_iter().collect::<BTreeSet<_>>();
        let mut names: Vec<String> = targets.iter().map(|ix| format!("T{ix}")).collect();
        let tags = tags_in(formula).collect::<BTreeSet<_>>();
        names.extend(tags.into_iter().map(page_name));
        let tried = move || -> Result<(Figure, bool, bool), Failed> {
            let mut model = Model::new_empty("try", "en", "UTC", "en")?;
            for name in names {
                model.add_sheet(&name)?;
            }
            model.set_user_input(0, 1, 1, whole(&plain.text))?;
            guard(&mut model, false)?;
            model.evaluate();
            let more = [(1, 2), (2, 1)].into_iter().any(|(row, column)| {
                let value = model.get_cell_value_by_index(0, row, column);
                !matches!(value, Ok(CellValue::None))
            });
            // Outside, one sign stands for this and for functions that are not known.
            let value = model.get_cell_value_by_index(0, 1, 1)?;
            let broken = matches!(value, CellValue::String(sign) if sign == "#ERROR!");
            Ok((result(&model, 0, 1, 1)?, more, broken))
        };
        match try_apart(tried) {
            Ok((_, true, _)) => Err(BadFormula::ManyValues),
            Err(Failed::Broken) | Ok((Figure::Fault(Fault::Unreadable), _, true)) => {
                Err(BadFormula::Unreadable)
            }
            Ok((Figure::Fault(Fault::Unreadable), ..)) => Err(BadFormula::NoFunction),
            // What takes too much is taken: its cell says so.
            Err(Failed::TooMuch) | Ok(_) => Ok(()),
        }
    }

    /// Has the formulas in `list` that take a range from the tables of the steps `about` say what
    /// is left of it, where an end is not there any more. Returns what they were.
    pub(crate) fn draw_in(&self, list: &mut Checklist, about: &HashSet<&str>) -> Vec<Moved> {
        let mut out = Vec::new();
        for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
            let Some(at) = self.steps.get(&step.id).copied() else {
                continue;
            };
            for (cell, entered, text) in formulas_in(step) {
                let next = relinked(text, |link| {
                    let target = self.target(at, link).map(|ix| &self.sheets[ix]);
                    if let Some(target) = target.filter(|one| about.contains(one.step.as_str())) {
                        *link = target.left_of(link);
                    }
                });
                if next == *text {
                    continue;
                }
                out.push(Moved {
                    list: list.id.clone(),
                    step: self.sheets[at].step.clone(),
                    cell,
                    entered,
                    now: next.clone(),
                    was: std::mem::replace(text, next),
                });
            }
        }
        out
    }

    /// The formula in the cell `from` of `step`, copied to the cell `to` of the same table: what it
    /// takes moves along with it, but for what has a `$`.
    #[must_use]
    pub fn copied(&self, step: &str, formula: &str, from: &CellId, to: &CellId) -> String {
        let Some(at) = self.steps.get(step).copied() else {
            return formula.to_owned();
        };
        let grid = &self.sheets[at].grid;
        let (Some(a), Some(b)) = (grid.place(from), grid.place(to)) else {
            return formula.to_owned();
        };
        relinked(formula, |link| {
            let Some(target) = self.target(at, link) else {
                return;
            };
            if self.sheets[target].answer {
                return;
            }
            *link = self.sheets[target].left_of(link);
            let grid = &self.sheets[target].grid;
            for corner in link.corners() {
                if !corner.stays_row {
                    let ids = grid.rows.iter().map(|row| &row.id);
                    corner.row = moved(ids, &corner.row, a.0, b.0);
                }
                if !corner.stays_column {
                    let ids = grid.columns.iter().map(|column| &column.id);
                    corner.column = moved(ids, &corner.column, a.1, b.1);
                }
            }
        })
    }

    /// As [`Self::copied`] for a cell that was cut out together with the `others`: it still takes
    /// what it took, but for what was cut out with it, which it takes where that goes.
    #[must_use]
    pub fn carried(
        &self,
        step: &str,
        formula: &str,
        (from, to): (&CellId, &CellId),
        others: &[&CellId],
    ) -> String {
        let Some(at) = self.steps.get(step).copied() else {
            return formula.to_owned();
        };
        let grid = &self.sheets[at].grid;
        let (Some(a), Some(b)) = (grid.place(from), grid.place(to)) else {
            return formula.to_owned();
        };
        relinked(formula, |link| {
            let is_cut = |corner: &Corner| {
                let mut others = others.iter();
                others.any(|id| id.row == corner.row && id.column == corner.column)
            };
            let own = self.target(at, link) == Some(at);
            if own {
                *link = self.sheets[at].left_of(link);
            }
            if !own || !link.corners().all(|corner| is_cut(corner)) {
                return;
            }
            for corner in link.corners() {
                let rows = grid.rows.iter().map(|row| &row.id);
                corner.row = moved(rows, &corner.row, a.0, b.0);
                let columns = grid.columns.iter().map(|column| &column.id);
                corner.column = moved(columns, &corner.column, a.1, b.1);
            }
        })
    }
}

/// What the engine gets in a cell.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Put {
    Formula(String),
    /// A formula whose result is only for other formulas.
    Beside(String),
    Number(f64),
    Text(String),
}

impl Put {
    /// What a cell without a formula at work has for the others.
    fn held(cell: &GridCell, figure: &Figure, frozen: bool) -> Option<Self> {
        Some(match figure {
            Figure::Number(number, _) => Self::Number(*number),
            // Others go on with what the formula gave: TRUE is no text for them, and a text without
            // letters is not nothing.
            Figure::Text(text) if frozen && is_truth(text) => Self::Beside(format!("={text}")),
            Figure::Empty if frozen => Self::Text(String::new()),
            Figure::Text(text) if cell.typed_truth().is_some() => Self::Beside(format!("={text}")),
            Figure::Text(text) => Self::Text(text.clone()),
            // One that cannot be read now has no sign that the engine knows.
            Figure::Fault(Fault::Waiting) if frozen => {
                Self::Beside(format!("={}", Fault::NotAvailable.sign()))
            }
            Figure::Fault(fault) if frozen => Self::Beside(format!("={}", fault.sign())),
            Figure::Empty | Figure::Fault(_) => return None,
        })
    }
}

/// All that the engine gets: the names of its sheets, and what is in their cells.
#[derive(PartialEq)]
struct Asked {
    sheets: Vec<String>,
    puts: Vec<((u32, i32, i32), Put)>,
    /// The minute it was asked in, if any of it goes by the time.
    minute: Option<u64>,
    /// The time zone that they tell it in.
    zone: String,
}

/// The time zone of this PC, by the name that the engine knows it by. Without one it is `UTC`.
fn zone_here() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned())
}

type Known = VecDeque<(Arc<Asked>, Arc<Vec<Figure>>)>;

/// What was worked out last. A window asks for the same with every frame it draws.
static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
/// How much of that is kept.
const MOST_KNOWN: usize = 12;

/// What was given up, and whether that is so without the formulas that can take much as well. It is
/// not tried again each minute.
static TOO_MUCH: Mutex<VecDeque<(Arc<Asked>, bool)>> = Mutex::new(VecDeque::new());

/// Whether a formula can come to something else later with nothing changed: these are all the
/// functions of the engine that ask for the time or for a random number. It may say so of one
/// that only has such a word in a text.
#[must_use]
pub fn goes_by_time(formula: &str) -> bool {
    let text = formula.as_bytes();
    let has = |word: &[u8]| {
        let mut parts = text.windows(word.len());
        parts.any(|part| part.eq_ignore_ascii_case(word))
    };
    // The last is also how `RANDBETWEEN` and `RANDARRAY` begin.
    has(b"TODAY") || has(b"NOW") || has(b"RAND")
}

/// What the formulas among `puts` come to, in their order. `None` if the engine fails.
fn figures_of(sheets: Vec<String>, puts: Vec<((u32, i32, i32), Put)>) -> Option<Arc<Vec<Figure>>> {
    // All that a formula can reach is here, however it names it.
    let by_time = puts.iter().any(|(_, what)| match what {
        Put::Formula(formula) | Put::Beside(formula) => goes_by_time(formula),
        Put::Number(_) | Put::Text(_) => false,
    });
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let asked = Arc::new(Asked {
        sheets,
        puts,
        minute: by_time.then(|| now.map_or(0, |now| now.as_secs() / 60)),
        zone: zone_here(),
    });
    let known = |held: &Known| {
        let held = held.iter().find(|(was, _)| *was == asked)?;
        Some(Arc::clone(&held.1))
    };
    let before = known(&KNOWN.lock());
    if before.is_some() {
        return before;
    }
    let figures = Arc::new(worked_out(&asked)?);
    let mut held = KNOWN.lock();
    held.truncate(MOST_KNOWN - 1);
    held.push_front((asked, Arc::clone(&figures)));
    drop(held);
    Some(figures)
}

/// Which formulas are worked out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    All,
    /// Those that are done soon. The others come to an error.
    Light,
    /// The same after all took too much: it is no use if those are all.
    LightOnly,
}

impl Asked {
    /// Whether nothing but the time is another.
    fn is_same(&self, other: &Self) -> bool {
        self.sheets == other.sheets && self.puts == other.puts
    }

    fn formulas(&self) -> impl Iterator<Item = &((u32, i32, i32), Put)> {
        let formulas = self.puts.iter();
        formulas.filter(|(_, what)| matches!(what, Put::Formula(_)))
    }
}

/// Has the engine work out all formulas, or what it can if they take too much.
fn worked_out(asked: &Arc<Asked>) -> Option<Vec<Figure>> {
    let (even_light, limit) = {
        let held = TOO_MUCH.lock();
        let same = held.iter().find(|(was, _)| was.is_same(asked));
        let same = same.map(|(_, even_light)| *even_light);
        let alike = held
            .iter()
            .any(|(was, _)| was.formulas().eq(asked.formulas()));
        drop(held);
        let limit = if alike { LONGEST_AGAIN } else { LONGEST_WORK };
        (same, limit)
    };
    let run = |which| {
        let memory = room(which != Run::All).ok_or(Failed::TooMuch)?;
        let asked = Arc::clone(asked);
        apart(limit, memory, move || engine(&asked, which))
    };
    let result = match even_light {
        Some(true) => Err(Failed::TooMuch),
        Some(false) => run(Run::LightOnly),
        None if room(false).is_none() => run(Run::Light),
        None => run(Run::All).or_else(|failed| {
            if failed == Failed::Broken {
                return Err(failed);
            }
            let light = run(Run::LightOnly);
            let mut held = TOO_MUCH.lock();
            held.truncate(MOST_KNOWN - 1);
            held.push_front((Arc::clone(asked), light == Err(Failed::TooMuch)));
            light
        }),
    };
    match result {
        Err(Failed::TooMuch) => {
            let figures = asked.formulas().map(|_| Figure::Fault(Fault::TooMuch));
            Some(figures.collect())
        }
        result => result.ok(),
    }
}

/// A formula as the engine has to get it. It reads one until it makes sense, and says nothing of
/// what is left: `=1 000` was 1. Between brackets all of it has to make sense.
pub(super) fn whole(formula: &str) -> String {
    format!("=({})", formula.strip_prefix('=').unwrap_or(formula))
}

fn engine(asked: &Asked, which: Run) -> Result<Vec<Figure>, Failed> {
    // Without a model no formula would have a result, just for a zone that the engine lacks.
    let mut model = Model::new_empty("book", "en", &asked.zone, "en")
        .or_else(|_| Model::new_empty("book", "en", "UTC", "en"))?;
    for name in &asked.sheets {
        model.add_sheet(name)?;
    }
    for ((page, row, column), what) in &asked.puts {
        match what {
            Put::Formula(formula) | Put::Beside(formula) => {
                model.set_user_input(*page, *row, *column, whole(formula))?;
            }
            Put::Number(number) => {
                model.update_cell_with_number(*page, *row, *column, *number)?;
            }
            Put::Text(text) => model.update_cell_with_text(*page, *row, *column, text)?,
        }
    }
    let left_out = guard(&mut model, which != Run::All)?;
    if which == Run::LightOnly && !left_out {
        return Err(Failed::TooMuch);
    }
    model.evaluate();
    let figures = asked.formulas();
    let figures = figures.map(|((page, row, column), _)| result(&model, *page, *row, *column));
    Ok(figures.collect::<Result<_, _>>()?)
}

/// The id as far from `id` as `to` is from `from`. One that means nothing if there is none.
fn moved<'a>(
    ids: impl Iterator<Item = &'a String> + Clone,
    id: &str,
    from: usize,
    to: usize,
) -> String {
    let at = ids.clone().position(|held| held == id);
    let at = at.and_then(|at| (at + to).checked_sub(from));
    let next = at.and_then(|at| ids.clone().nth(at));
    next.map_or_else(|| "?".to_owned(), String::clone)
}

/// What the engine has in a cell.
pub(super) fn result(
    model: &Model<'_>,
    page: u32,
    row: i32,
    column: i32,
) -> Result<Figure, String> {
    let value = model.get_cell_value_by_index(page, row, column)?;
    let kind = model.get_cell_type(page, row, column)?;
    Ok(match value {
        CellValue::None => Figure::Empty,
        CellValue::String(sign) if kind == CellType::ErrorValue => Figure::Fault(Fault::of(&sign)),
        CellValue::String(text) if text.is_empty() => Figure::Empty,
        CellValue::String(text) => Figure::Text(text),
        CellValue::Boolean(on) => Figure::Text(if on { "TRUE" } else { "FALSE" }.to_owned()),
        CellValue::Number(number) if number.is_finite() => {
            // With the digits that spreadsheets keep: 0.1 + 0.2 is 0.3.
            let number = format!("{number:.14e}").parse().unwrap_or(number);
            Figure::Number(if number == 0. { 0. } else { number }, Shape::General)
        }
        CellValue::Number(_) => Figure::Fault(Fault::Number),
    })
}

/// Writes the plain parts of a formula as the user does: where numbers have a comma, `;` is between
/// values.
struct Local<'a> {
    style: &'a NumberStyle,
    within: Within,
    comma: bool,
    quoted: bool,
    depth: usize,
    before: Before,
}

/// What is before a character of a formula.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    Digit,
    /// Part of a word, such as `T.DIST.2T`: its dots are no points.
    Word,
    Other,
}

impl<'a> Local<'a> {
    fn new(style: &'a NumberStyle) -> Self {
        Self {
            style,
            within: Within::default(),
            comma: style.decimal == ',',
            quoted: false,
            depth: 0,
            before: Before::Other,
        }
    }

    /// Writes the numbers and dates that functions take as texts: they are stored in one way, as in
    /// cells.
    fn values<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let style = self.style;
        let mut within = self.within.clone();
        let mut out = String::new();
        let parts: Vec<&str> = text.split('"').collect();
        // Every second part is between quotation marks. One without an end is none.
        if parts.len() < 3 || self.quoted {
            return Cow::Borrowed(text);
        }
        for (ix, part) in parts.iter().enumerate() {
            if ix > 0 {
                out.push('"');
            }
            if ix % 2 == 0 {
                part.chars().for_each(|c| within.goes_by(c));
            }
            // Two marks together are one within the text.
            let alone = |at: usize| at == 0 || at + 1 >= parts.len() || !parts[at].is_empty();
            let before = ix.checked_sub(1).and_then(|ix| parts.get(ix));
            let after = parts.get(ix + 1);
            let counts = || {
                before.is_some_and(|text| ends_in_sum(text))
                    || after.is_some_and(|text| begins_sum(text))
            };
            let shown = (ix % 2 == 1
                && (within.takes_texts() || counts())
                && alone(ix - 1)
                && alone(ix + 1))
            .then(|| style.typed_criterion(part))
            .flatten()
            .filter(|shown| style.stored_criterion(shown).as_deref() == Some(part));
            out.push_str(shown.as_deref().unwrap_or(part));
        }
        Cow::Owned(out)
    }

    fn put(&mut self, text: &str, out: &mut String) {
        let text = self.values(text);
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if !self.quoted {
                self.within.goes_by(c);
            }
            match c {
                '"' => self.quoted = !self.quoted,
                '{' if !self.quoted => self.depth += 1,
                '}' if !self.quoted => self.depth = self.depth.saturating_sub(1),
                _ => {}
            }
            let next_digit = chars.peek().is_some_and(char::is_ascii_digit);
            // Without a digit before it, the comma would be read as the one between two values.
            let begins = c == '.' && next_digit && self.before == Before::Other;
            if begins && self.comma && !self.quoted && self.depth == 0 {
                out.push('0');
            }
            let shown = match c {
                ',' if self.comma && !self.quoted && self.depth == 0 => ';',
                '.' if self.comma
                    && !self.quoted
                    && self.depth == 0
                    && self.before != Before::Word
                    && (self.before == Before::Digit || next_digit) =>
                {
                    ','
                }
                c => c,
            };
            self.before = if c.is_alphabetic() || self.before == Before::Word && is_word(c) {
                Before::Word
            } else if c.is_ascii_digit() {
                Before::Digit
            } else {
                Before::Other
            };
            out.push(shown);
        }
        self.before = Before::Other;
    }
}

/// Functions that take numbers and dates as texts.
const TAKES_TEXTS: &[&str] = &[
    "AVERAGEIF",
    "AVERAGEIFS",
    "COUNTIF",
    "COUNTIFS",
    "DATEDIF",
    "DATEVALUE",
    "DAY",
    "DAYS",
    "EDATE",
    "EOMONTH",
    "MAXIFS",
    "MINIFS",
    "MONTH",
    "NETWORKDAYS",
    "SUMIF",
    "SUMIFS",
    "VALUE",
    "WEEKDAY",
    "WEEKNUM",
    "WORKDAY",
    "YEAR",
    "YEARFRAC",
];

/// Whether a text behind this is added, or something else that needs a number.
fn ends_in_sum(before: &str) -> bool {
    before.trim_end().ends_with(['+', '-', '*', '/', '^'])
}

/// As [`ends_in_sum`], for what comes after the text.
fn begins_sum(after: &str) -> bool {
    after
        .trim_start()
        .starts_with(['+', '-', '*', '/', '^', '%'])
}

/// Which functions a part of a formula is within.
#[derive(Clone, Default)]
struct Within {
    word: String,
    takes: Vec<bool>,
}

impl Within {
    /// The next character, outside of a text.
    fn goes_by(&mut self, c: char) {
        match c {
            '(' => self.takes.push(TAKES_TEXTS.contains(&&*self.word)),
            ')' => {
                self.takes.pop();
            }
            _ => {}
        }
        if is_word(c) {
            self.word.extend(c.to_uppercase());
        } else {
            self.word.clear();
        }
    }

    /// A bracket that opens behind `before`.
    fn opens(&mut self, before: &str) {
        let name = before.trim_end().rsplit(|c| !is_word(c)).next();
        name.unwrap_or_default().clone_into(&mut self.word);
        self.goes_by('(');
    }

    /// Whether a text here may be a number or a date for the function.
    fn takes_texts(&self) -> bool {
        self.takes.last() == Some(&true)
    }
}

/// Reads a formula as it was typed.
struct Reader<'a> {
    book: &'a Book,
    at: usize,
    style: &'a NumberStyle,
    text: Vec<char>,
    ix: usize,
    within: Within,
    out: String,
}

const fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$') || !c.is_ascii()
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text.get(self.ix).copied()
    }

    fn run(&mut self) -> Result<(), BadFormula> {
        let (mut depth, mut braces) = (0_usize, 0_usize);
        while let Some(c) = self.peek() {
            match c {
                '"' => {
                    self.string()?;
                    continue;
                }
                '\'' => {
                    let name = self.quoted_name()?;
                    let target = self.table(&name);
                    let target = target.ok_or(BadFormula::NoTable(name))?;
                    self.link(target)?;
                    continue;
                }
                '#' => {
                    while let Some(c) = self
                        .peek()
                        .filter(|c| c.is_ascii_alphanumeric() || "#/!?".contains(*c))
                    {
                        self.out.push(c);
                        self.ix += 1;
                    }
                    continue;
                }
                '[' | ']' | OPEN | CLOSE | '@' => return Err(BadFormula::Unreadable),
                '(' => {
                    depth += 1;
                    self.within.opens(&self.out);
                }
                ')' => {
                    depth = depth.checked_sub(1).ok_or(BadFormula::Unreadable)?;
                    self.within.goes_by(c);
                }
                '{' => braces += 1,
                '}' => braces = braces.saturating_sub(1),
                ';' if braces == 0 => {
                    self.out.push(',');
                    self.ix += 1;
                    continue;
                }
                c if c.is_ascii_digit() => {
                    self.number(braces > 0)?;
                    continue;
                }
                c if c == self.style.decimal || c == '.' => {
                    let digit = self.text.get(self.ix + 1).is_some_and(char::is_ascii_digit);
                    // Between values, unless a number goes on: that is read above.
                    self.out.push(if digit && c == '.' { '.' } else { ',' });
                    self.ix += 1;
                    continue;
                }
                c if is_word(c) && !c.is_whitespace() => {
                    self.word()?;
                    continue;
                }
                _ => {}
            }
            if depth > DEEPEST {
                return Err(BadFormula::TooLong);
            }
            self.out.push(if c.is_whitespace() { ' ' } else { c });
            self.ix += 1;
        }
        // The engine would put in what is missing, not always where it was meant to be.
        if depth > 0 || braces > 0 {
            return Err(BadFormula::Unreadable);
        }
        Ok(())
    }

    fn string(&mut self) -> Result<(), BadFormula> {
        let from = self.ix;
        let rest = &self.text[from + 1..];
        let end = rest.iter().position(|c| *c == '"');
        let end = from + 1 + end.ok_or(BadFormula::Unreadable)?;
        let inside = self.text[from + 1..end].iter();
        let inside: String = inside.filter(|c| !matches!(**c, OPEN | CLOSE)).collect();
        // Two marks together are one within the text.
        let alone = !self.out.ends_with('"') && self.text.get(end + 1) != Some(&'"');
        let after: String = self.text[end + 1..].iter().take(20).collect();
        let counts = || ends_in_sum(&self.out) || begins_sum(&after);
        let stored = (alone && (self.within.takes_texts() || counts()))
            .then(|| self.style.stored_criterion(&inside))
            .flatten();
        let _ = write!(self.out, "\"{}\"", stored.unwrap_or(inside));
        self.ix = end + 1;
        Ok(())
    }

    /// The name between `'` and `'!`.
    fn quoted_name(&mut self) -> Result<String, BadFormula> {
        let mut name = String::new();
        self.ix += 1;
        loop {
            let c = self.peek().ok_or(BadFormula::Unreadable)?;
            self.ix += 1;
            if c != '\'' {
                name.push(c);
            } else if self.peek() == Some('\'') {
                name.push('\'');
                self.ix += 1;
            } else if self.peek() == Some('!') {
                self.ix += 1;
                return Ok(name);
            } else {
                return Err(BadFormula::Unreadable);
            }
        }
    }

    fn table(&self, name: &str) -> Option<usize> {
        self.book.find(self.at, name)
    }

    /// The table whose name is next, without `'` around it.
    fn bare_table(&self) -> Option<(usize, usize)> {
        let end = self.text[self.ix..].iter().position(|c| *c == '!')?;
        let name: String = self.text[self.ix..self.ix + end].iter().collect();
        Some((self.table(&name)?, self.ix + end + 1))
    }

    /// A number. In a list of them, between `{` and `}`, `,` is always what is between two: they
    /// are shown that way too.
    /// The digits that follow `first` in groups of three, each behind a dot. A number that begins
    /// with 0 has none.
    fn grouped(&self, first: &str) -> Option<String> {
        if first.len() > 3 || first.starts_with('0') {
            return None;
        }
        let rest = &self.text[self.ix..];
        let end = rest.iter().position(|c| *c != '.' && !c.is_ascii_digit());
        let rest: String = rest[..end.unwrap_or(rest.len())].iter().collect();
        let mut groups = rest.strip_prefix('.')?.split('.');
        let are_thousands = groups.all(|group| group.len() == 3);
        are_thousands.then(|| rest.replace('.', ""))
    }

    fn number(&mut self, listed: bool) -> Result<(), BadFormula> {
        let from = self.out.len();
        let digits = |reader: &mut Self| {
            while let Some(c) = reader.peek().filter(char::is_ascii_digit) {
                reader.out.push(c);
                reader.ix += 1;
            }
        };
        if let Some((target, next)) = self.bare_table() {
            self.ix = next;
            return self.link(target);
        }
        digits(self);
        if self.style.decimal != '.'
            && !listed
            && let Some(rest) = self.grouped(&self.out[from..])
        {
            return Err(BadFormula::Grouped(format!("{}{rest}", &self.out[from..])));
        }
        let follows = |reader: &Self, by: usize| reader.text.get(reader.ix + by).copied();
        let point = self
            .peek()
            .is_some_and(|c| c == self.style.decimal && !listed || c == '.');
        if point && follows(self, 1).is_some_and(|c| c.is_ascii_digit()) {
            self.out.push('.');
            self.ix += 1;
            digits(self);
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let sign = usize::from(matches!(follows(self, 1), Some('+' | '-')));
            if follows(self, 1 + sign).is_some_and(|c| c.is_ascii_digit()) {
                for _ in 0..=sign {
                    self.out.extend(self.peek());
                    self.ix += 1;
                }
                digits(self);
            }
        }
        // Whole rows, such as 3:3, or a word that starts with a digit.
        if self
            .peek()
            .is_some_and(|c| c == ':' || is_word(c) && c != '.')
        {
            return Err(BadFormula::NoWord(self.out[from..].to_owned()));
        }
        Ok(())
    }

    fn word(&mut self) -> Result<(), BadFormula> {
        if let Some((target, next)) = self.bare_table() {
            self.ix = next;
            return self.link(target);
        }
        let from = self.ix;
        while self.peek().is_some_and(is_word) {
            self.ix += 1;
        }
        let word: String = self.text[from..self.ix].iter().collect();
        let next = self.text[self.ix..].iter().find(|c| !c.is_whitespace());
        match next {
            Some('(') => {
                self.out.push_str(&word.to_uppercase());
                if ByTag::called(&word).is_some() {
                    return self.tag();
                }
            }
            Some('!') => return Err(BadFormula::NoTable(word)),
            _ if matches!(word.to_uppercase().as_str(), "TRUE" | "FALSE") => {
                self.out.push_str(&word.to_uppercase());
            }
            _ if cell_name(&word).is_some() => {
                self.ix = from;
                return self.link(self.at);
            }
            _ => return Err(BadFormula::NoWord(word)),
        }
        Ok(())
    }

    /// The tag that is next, with the brackets around it. Its name needs no quotes.
    fn tag(&mut self) -> Result<(), BadFormula> {
        let skip = |reader: &mut Self| {
            while reader.peek().is_some_and(char::is_whitespace) {
                reader.ix += 1;
            }
        };
        skip(self);
        self.ix += 1;
        skip(self);
        let mut name = String::new();
        let quoted = self.peek() == Some('"');
        self.ix += usize::from(quoted);
        loop {
            let c = self.peek().ok_or(BadFormula::Unreadable)?;
            if !quoted && c == ')' {
                break;
            }
            self.ix += 1;
            if quoted && c == '"' {
                if self.peek() != Some('"') {
                    break;
                }
                self.ix += 1;
            }
            name.push(c);
        }
        skip(self);
        if self.peek() != Some(')') {
            return Err(BadFormula::Unreadable);
        }
        self.ix += 1;
        let tag = self.book.tag_id(&name);
        let tag = tag.ok_or_else(|| BadFormula::NoTag(name.trim().to_owned()))?;
        self.out.push('(');
        Piece::Tag(tag).put(&mut self.out);
        self.out.push(')');
        Ok(())
    }

    /// The cell or cells that are next, in the table `target`.
    fn link(&mut self, target: usize) -> Result<(), BadFormula> {
        let from = self.corner(target)?;
        let to = if self.peek() == Some(':') {
            self.ix += 1;
            Some(self.corner(target)?)
        } else {
            None
        };
        let own = target == self.at;
        let link = Link {
            step: (!own).then(|| self.book.sheets[target].step.clone()),
            from,
            to,
        };
        link.put(&mut self.out);
        Ok(())
    }

    fn corner(&mut self, target: usize) -> Result<Corner, BadFormula> {
        let from = self.ix;
        while self.peek().is_some_and(is_word) {
            self.ix += 1;
        }
        let word: String = self.text[from..self.ix].iter().collect();
        let place = if self.book.sheets[target].answer {
            if !word.eq_ignore_ascii_case(ANSWER) || self.peek() == Some(':') {
                return Err(BadFormula::NoAnswer(word));
            }
            cell_name("A1")
        } else {
            cell_name(&word)
        };
        let grid = &self.book.sheets[target].grid;
        let held = place.and_then(|place| {
            Some(Corner {
                row: grid.rows.get(place.row)?.id.clone(),
                column: grid.columns.get(place.column)?.id.clone(),
                stays_row: place.stays_row,
                stays_column: place.stays_column,
            })
        });
        held.ok_or_else(|| BadFormula::NoCell(word.to_uppercase()))
    }
}

struct Named {
    row: usize,
    column: usize,
    stays_row: bool,
    stays_column: bool,
}

/// The name of a cell with Latin letters in place of the Greek and Cyrillic ones that look the same
/// as capitals: `Β1` cannot be told from `B1` where it was typed.
#[must_use]
pub fn in_latin(name: &str) -> Cow<'_, str> {
    if name.is_ascii() {
        return name.into();
    }
    let capitals = name.chars().flat_map(char::to_uppercase);
    let latin = capitals.map(|letter| match letter {
        'Α' | 'А' => 'A',
        'Β' | 'В' => 'B',
        'С' => 'C',
        'Ε' | 'Е' => 'E',
        'Η' | 'Н' => 'H',
        'Ι' | 'І' => 'I',
        'Κ' | 'К' => 'K',
        'Μ' | 'М' => 'M',
        'Ν' => 'N',
        'Ο' | 'О' => 'O',
        'Ρ' | 'Р' => 'P',
        'Τ' | 'Т' => 'T',
        'Χ' | 'Х' => 'X',
        'Υ' => 'Y',
        'Ζ' => 'Z',
        other => other,
    });
    latin.collect()
}

/// Reads `B3` or `$B$3`.
fn cell_name(word: &str) -> Option<Named> {
    let word = &*in_latin(word);
    let (stays_column, rest) = word
        .strip_prefix('$')
        .map_or((false, word), |rest| (true, rest));
    let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (letters, rest) = rest.split_at(letters);
    let (stays_row, digits) = rest
        .strip_prefix('$')
        .map_or((false, rest), |rest| (true, rest));
    if letters.is_empty() || letters.len() > 3 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let column = letters.bytes().fold(0, |sum, c| {
        sum * 26 + usize::from(c.to_ascii_uppercase() - b'A') + 1
    });
    Some(Named {
        row: digits.parse::<usize>().ok()?.checked_sub(1)?,
        column: column - 1,
        stays_row,
        stays_column,
    })
}

impl Grid {
    /// Puts in what the formulas come to.
    pub fn fill_in(&mut self, results: &HashMap<CellId, Figure>) {
        let cells = self.rows.iter_mut().flat_map(|row| &mut row.cells);
        for cell in cells.filter(|cell| is_formula(&cell.text)) {
            if let Some(figure) = results.get(&cell.id) {
                cell.figure = figure.clone();
            }
        }
    }
}

/// The ids that the steps of `lists` have in a project, by those of the library they came from.
/// The first of `lists` counts most.
pub(crate) fn by_mother<'a>(
    lists: impl Iterator<Item = &'a Checklist>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for list in lists {
        for is in list.library.iter().chain(&list.taken) {
            for (here, part) in &is.parts {
                if list.step(here).is_some() {
                    out.entry(part.id.clone()).or_insert_with(|| here.clone());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::panic,
        reason = "a test may stop at the first thing that is not as it should be"
    )]

    use super::*;

    /// What a formula comes to in a time zone.
    fn told(formula: &str, zone: &str) -> f64 {
        let asked = Asked {
            sheets: vec!["T1".to_owned()],
            puts: vec![((1, 1, 1), Put::Formula(formula.to_owned()))],
            minute: None,
            zone: zone.to_owned(),
        };
        match engine(&asked, Run::All).unwrap()[0] {
            Figure::Number(number, _) => number,
            ref other => panic!("{formula} in {zone}: {other:?}"),
        }
    }

    /// The day begins 26 hours apart in these two, so it is never the same day in both.
    #[test]
    fn a_formula_tells_the_day_of_its_time_zone() {
        let (first, last) = ("Pacific/Kiritimati", "Etc/GMT+12");
        assert!(told("=TODAY()", first) > told("=TODAY()", last));
        let apart = told("=NOW()", first) - told("=NOW()", last);
        assert!((apart * 24. - 26.).abs() < 0.1, "{apart}");
    }

    #[test]
    fn a_zone_that_the_engine_lacks_leaves_the_results() {
        let apart = told("=NOW()", "Atlantis/Capital") - told("=NOW()", "UTC");
        assert!(apart.abs() < 0.01, "{apart}");
    }

    /// What formulas come to beside the numbers 1E14, 5E13, 5, 2 and 3 and a text in column A.
    fn come_to(formulas: &[&str]) -> Vec<Figure> {
        let numbers = (1..).zip([1e14, 5e13, 5., 2., 3.]);
        let numbers = numbers.map(|(row, number)| ((1, row, 1), Put::Number(number)));
        let text = ((1, 6, 1), Put::Text("a-b-c".to_owned()));
        let formulas = (1..).zip(formulas);
        let formulas =
            formulas.map(|(row, formula)| ((1, row, 3), Put::Formula((*formula).to_owned())));
        let puts = numbers.chain([text]).chain(formulas).collect();
        figures_of(vec!["T1".to_owned()], puts).unwrap().to_vec()
    }

    #[test]
    fn a_number_that_is_too_large_for_a_function_is_a_fault() {
        let formulas = [
            "=FACT(A1)",
            "=FACT(1E15)",
            "=FACT(171)",
            "=IF(A1>5,SUM(1,FACT(A1)),0)",
            "=FACTDOUBLE(A1)",
            "=COMBIN(A1,A2)",
            "=COMBINA(A1,A2)",
            "=PERMUT(A1,A2)",
            "=MULTINOMIAL(A1,A2)",
            "=HYPGEOM.DIST(A2/10,A2,A2,A1,TRUE)",
            "=BASE(7,2,A1)",
            "=T.INV.2T(0.05,A1)",
            "=F.INV(0.05,A1,A1)",
            "=BETA.INV(0.05,1,A1)",
            "=GAMMA.INV(0.05,A1,1)",
            "=CONFIDENCE.T(0.05,1,A1)",
            "=BESSELJ(1,A1)",
            "=DB(1000,1,A1,A2)",
            "=DATE(2026,A1,1)",
        ];
        for (formula, figure) in formulas.iter().zip(come_to(&formulas)) {
            assert_eq!(figure, Figure::Fault(Fault::Number), "{formula}");
        }
    }

    #[test]
    fn a_formula_without_an_end_is_a_fault() {
        let formulas = [
            "=LET(f,LAMBDA(g,n,g(g,n+1)),f(f,1))",
            "=LET(f,LAMBDA(g,n,SUM(MAP(n,LAMBDA(x,g(g,x+1))))),f(f,1))",
            "=SUBSTITUTE(REPT(\"a\",32000),\"a\",REPT(\"b\",32000))",
            "=LEN(REDUCE(A6,SEQUENCE(100),LAMBDA(text,n,text&text)))",
            "=ROWS(EXPAND(1,A1,A1))",
            "=ROWS(WRAPROWS(1,A1))",
        ];
        for (formula, figure) in formulas.iter().zip(come_to(&formulas)) {
            assert_eq!(figure, Figure::Fault(Fault::TooMuch), "{formula}");
        }
    }

    #[test]
    fn ordinary_formulas_with_limits_come_to_the_same() {
        let all = [
            ("=FACT(A3)", 120.),
            ("=FACT(A3+0.9)", 120.),
            ("=SUM(FACT(A3:A5))", 128.),
            ("=FACTDOUBLE(7)", 105.),
            ("=COMBIN(A3,A4)", 10.),
            ("=COMBIN(A1,A1-1)", 1e14),
            ("=PERMUT(A3,A4)", 20.),
            ("=MULTINOMIAL(A3:A5)", 2520.),
            ("=LEN(SUBSTITUTE(A6,\"-\",\", \"))", 7.),
            ("=LEN(SUBSTITUTE(A6,\"-\",\", \",2))", 6.),
            ("=LEN(REPT(\"a\",32000)&REPT(\"b\",32000))", 64000.),
            ("=LEN(TEXTJOIN(\", \",TRUE,A3:A6))", 14.),
            ("=SUM(MAP(A3:A5,LAMBDA(x,x*2)))", 20.),
            ("=LET(twice,LAMBDA(x,x*2),SUM(MAP(A3:A5,twice)))", 20.),
            ("=REDUCE(1,A3:A5,LAMBDA(all,x,all*x))", 30.),
            ("=SUM(BYROW(A3:A5,LAMBDA(row,SUM(row)+1)))", 13.),
            ("=SUM(SCAN(0,A3:A5,LAMBDA(all,x,all+x)))", 22.),
            ("=SUM(MAKEARRAY(2,2,LAMBDA(row,column,row*column)))", 9.),
            ("=LAMBDA(x,y,x-y)(A3,A4)", 3.),
            (
                "=LET(twice,LAMBDA(f,x,f(f(x))),twice(LAMBDA(y,y*3),A3))",
                45.,
            ),
            ("=LET(f,LAMBDA(g,n,IF(n<2,1,n*g(g,n-1))),f(f,A3))", 120.),
            ("=LET(f,LAMBDA(g,n,IF(n<1,0,1+g(g,n-1))),f(f,1500))", 1500.),
            ("=IFERROR(LET(f,LAMBDA(g,n,g(g,n+1)),f(f,1)),7)", 7.),
            ("=ROWS(EXPAND(A3:A5,4,2,0))", 4.),
            ("=NETWORKDAYS(DATE(2026,1,1),DATE(2026,1,31),A3:A5)", 22.),
        ];
        let formulas = all.map(|(formula, _)| formula);
        for ((formula, is), figure) in all.iter().zip(come_to(&formulas)) {
            let right = matches!(figure, Figure::Number(number, _) if (number - is).abs() < 1e-6);
            assert!(right, "{formula}: {figure:?}");
        }
    }

    /// Each of the cells has the text above twice.
    #[test]
    fn a_text_that_doubles_from_cell_to_cell_gets_no_longer_than_allowed() {
        let texts = (2..=40).map(|row| {
            let above = row - 1;
            ((1, row, 1), Put::Formula(format!("=A{above}&A{above}")))
        });
        let first = ((1, 1, 1), Put::Text("abc".to_owned()));
        let last = ((1, 1, 2), Put::Formula("=LEN(A10)".to_owned()));
        let puts = std::iter::once(first).chain(texts).chain([last]).collect();
        let made = figures_of(vec!["T1".to_owned()], puts).unwrap();
        assert_eq!(made[0], Figure::Text("abcabc".to_owned()));
        assert_eq!(made[38], Figure::Fault(Fault::TooMuch));
        assert!(matches!(made[39], Figure::Number(1536., _)), "{made:?}");
    }

    /// One of them takes more memory than there is for all.
    #[test]
    fn the_other_formulas_go_on_when_one_takes_too_much() {
        let book = |first: f64| {
            let large = "=SUM(SEQUENCE(1000000)+TRANSPOSE(SEQUENCE(1000000)))";
            let puts = vec![
                ((1, 1, 1), Put::Number(first)),
                ((1, 1, 2), Put::Formula(large.to_owned())),
                ((1, 1, 3), Put::Formula("=A1*2".to_owned())),
                ((1, 1, 4), Put::Formula("=B1+1".to_owned())),
            ];
            figures_of(vec!["T1".to_owned()], puts).unwrap()
        };
        for first in [4., 5.] {
            let made = book(first);
            assert_eq!(made[0], Figure::Fault(Fault::TooMuch));
            let twice = first * 2.;
            assert!(
                matches!(made[1], Figure::Number(is, _) if (is - twice).abs() < 1e-9),
                "{made:?}"
            );
            assert_eq!(made[2], Figure::Fault(Fault::TooMuch));
        }
        // Nor does it take from the formulas of others.
        let other = Put::Formula("=SUM(MAP(SEQUENCE(3),LAMBDA(x,x*2)))".to_owned());
        let made = figures_of(vec!["T1".to_owned()], vec![((1, 1, 1), other)]).unwrap();
        assert!(matches!(made[0], Figure::Number(12., _)), "{made:?}");
    }

    /// Where the PC is in the zone `UTC` this says nothing.
    #[test]
    fn formulas_go_by_the_zone_of_the_pc() {
        let puts = vec![((1, 1, 1), Put::Formula("=NOW()".to_owned()))];
        let made = figures_of(vec!["T1".to_owned()], puts).unwrap();
        let Figure::Number(now, _) = made[0] else {
            panic!("{made:?}");
        };
        let here = told("=NOW()", &iana_time_zone::get_timezone().unwrap());
        assert!((now - here).abs() < 0.01, "{now} and {here}");
    }
}

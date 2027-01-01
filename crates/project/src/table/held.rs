// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What is in the cells that formulas take, and copies of them for the engine.
//!
//! Where the engine reads a list otherwise than Excel, a formula gets a copy of the list in which
//! that makes no difference: COUNTIF goes by the last bits of a number, so it gets a [`Copied::Kept`]
//! where they are rounded off. A copy is on the sheet of the list, far to the right of all tables.
//! All formulas that need the same one share it, and each of its cells is worked out once. Where
//! nothing in a list is read otherwise there is no copy.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ironcalc_base::Model;
use ironcalc_base::expressions::parser::Node;
use ironcalc_base::expressions::token::OpUnary;
use ironcalc_base::types::{Cell, Workbook};

use super::alike::KEPT;
use super::column_name;

/// How far to the right of a list its first copy is, and each one from the last. No table is as
/// wide, and the cell that is always empty is between them.
const APART: i32 = 64;

/// In a copy this stands for what the formula does not look for. Nobody types it.
pub(super) const OTHER: &str = "\u{f8ff}";

/// The functions that say what a value is.
pub(super) const KINDS: &[&str] = &[
    "ISBLANK",
    "ISERR",
    "ISERROR",
    "ISLOGICAL",
    "ISNA",
    "ISNONTEXT",
    "ISNUMBER",
    "ISTEXT",
];

/// What a copy of a list has for each of its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Copied {
    /// Numbers with the 15 digits that they have.
    Kept,
    /// Texts, and [`OTHER`] for all else.
    Texts,
    /// Nothing where nothing is, and [`OTHER`] for all else.
    Nothing,
    /// [`OTHER`] where nothing is.
    Filled,
    /// What comes after all others where nothing is.
    Last,
    /// Numbers, and one above all others for what is none.
    NumbersBelow,
    /// Numbers, and one below all others for what is none.
    NumbersAbove,
    /// Texts, and what comes after all of them for what is none.
    TextsBelow,
    /// Texts, and what comes before all of them for what is none.
    TextsAbove,
    /// Each as a text behind [`OTHER`], but for empty ones.
    Joined,
    /// What this one of [`KINDS`] says.
    Kind(usize),
}

impl Copied {
    fn place(self) -> i32 {
        let place = match self {
            Self::Kept => 1,
            Self::Texts => 2,
            Self::Nothing => 3,
            Self::Filled => 4,
            Self::NumbersBelow => 5,
            Self::NumbersAbove => 6,
            Self::TextsBelow => 7,
            Self::TextsAbove => 8,
            Self::Joined => 9,
            Self::Last => 10,
            Self::Kind(ix) => 11 + i32::try_from(ix).unwrap_or(0),
        };
        place * APART
    }

    /// What is in the copy for a cell called `name`.
    fn of(self, held: &Held<'_>, name: &str) -> Option<Put> {
        let other = || Put::Text(OTHER.to_owned());
        let formula = |text: &str| {
            let text = text.replace("\"{0}\"", name).replace("{other}", OTHER);
            Put::Formula(format!("={text}"))
        };
        Some(match (self, held) {
            (Self::Kind(ix), _) => formula(&format!("{}(\"{{0}}\")", KINDS.get(ix)?)),
            (Self::Kept, Held::Formula) => formula(KEPT),
            (Self::Kept | Self::Nothing | Self::Joined, Held::Nothing) => return None,
            (Self::Last, Held::Nothing) => Put::Formula("=NA()".to_owned()),
            (Self::Texts, Held::Text(text)) => Put::Text((*text).to_owned()),
            (Self::Texts, Held::Formula) => formula("IF(ISTEXT(\"{0}\"),\"{0}\",\"{other}\")"),
            (Self::Texts | Self::Nothing, _) | (Self::Filled, Held::Nothing) => other(),
            (Self::NumbersBelow | Self::NumbersAbove, Held::Number(number)) => Put::Number(*number),
            (Self::NumbersBelow, Held::Formula) => formula("IF(ISNUMBER(\"{0}\"),\"{0}\",1E+308)"),
            (Self::NumbersAbove, Held::Formula) => formula("IF(ISNUMBER(\"{0}\"),\"{0}\",-1E+308)"),
            (Self::NumbersBelow, _) => Put::Number(1e308),
            (Self::NumbersAbove, _) => Put::Number(-1e308),
            (Self::TextsBelow | Self::TextsAbove, Held::Text(text)) if !text.is_empty() => {
                Put::Text((*text).to_owned())
            }
            (Self::TextsBelow, Held::Formula) => {
                formula("IF(ISTEXT(\"{0}\"),IF(\"{0}\"=\"\",TRUE,\"{0}\"),TRUE)")
            }
            (Self::TextsAbove, Held::Formula) => {
                formula("IF(ISTEXT(\"{0}\"),IF(\"{0}\"=\"\",0,\"{0}\"),0)")
            }
            (Self::TextsBelow, _) => Put::Formula("=TRUE".to_owned()),
            (Self::TextsAbove, _) => Put::Number(0.),
            (Self::Joined, Held::Text("")) => Put::Text(String::new()),
            (Self::Joined, Held::Text(text)) => Put::Text(format!("{OTHER}{text}")),
            (Self::Joined, _) => {
                let text = format!("IF(\"{{0}}\"=\"\",\"\",\"{{other}}\"&{KEPT})");
                formula(&text)
            }
            (_, Held::Number(number)) => Put::Number(*number),
            (_, Held::Text(text)) => Put::Text((*text).to_owned()),
            _ => formula("\"{0}\""),
        })
    }
}

/// What is put in a cell of a copy.
enum Put {
    Number(f64),
    Text(String),
    Formula(String),
}

/// What is in a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Held<'a> {
    Nothing,
    Number(f64),
    Text(&'a str),
    Truth(bool),
    /// What it comes to is not known yet.
    Formula,
}

/// A part of a sheet, from 1, with its last row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Area {
    sheet: u32,
    rows: (i32, i32),
    columns: (i32, i32),
}

/// What there is in an area.
#[derive(Clone, Copy, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each says whether one kind of thing is there"
)]
pub(super) struct Kinds {
    pub(super) nothing: bool,
    pub(super) numbers: bool,
    pub(super) texts: bool,
    /// Texts without a character.
    pub(super) empty_texts: bool,
    pub(super) truths: bool,
    pub(super) formulas: bool,
}

pub(super) struct Cells<'a> {
    book: &'a Workbook,
    /// The formulas that only say TRUE or FALSE, by sheet.
    truths: Vec<HashMap<i32, bool>>,
    kinds: RefCell<HashMap<Area, Rc<Kinds>>>,
    copies: RefCell<HashSet<(Copied, Area)>>,
}

/// The formulas of a model that only say TRUE or FALSE, by sheet.
pub(super) fn truths(model: &Model<'_>) -> Vec<HashMap<i32, bool>> {
    let sheets = model.parsed_formulas.iter();
    let sheets = sheets.map(|formulas| {
        let truths = formulas
            .iter()
            .zip(0..)
            .filter_map(|((formula, _), ix)| match &**formula {
                Node::BooleanKind(on) => Some((ix, *on)),
                _ => None,
            });
        truths.collect()
    });
    sheets.collect()
}

fn area(node: &Node) -> Option<Area> {
    match node {
        Node::RangeKind {
            sheet_index,
            absolute_row1: true,
            absolute_column1: true,
            row1,
            column1,
            absolute_row2: true,
            absolute_column2: true,
            row2,
            column2,
            ..
        } => Some(Area {
            sheet: *sheet_index,
            rows: (*row1.min(row2), *row1.max(row2)),
            columns: (*column1.min(column2), *column1.max(column2)),
        }),
        Node::ReferenceKind {
            sheet_index,
            absolute_row: true,
            absolute_column: true,
            row,
            column,
            ..
        } => Some(Area {
            sheet: *sheet_index,
            rows: (*row, *row),
            columns: (*column, *column),
        }),
        _ => None,
    }
}

/// Whether it is known where a range is. It is in all formulas of a `Book`.
pub(super) fn can_copy(range: &Node) -> bool {
    area(range).is_some()
}

impl<'a> Cells<'a> {
    pub(super) fn new(book: &'a Workbook, truths: Vec<HashMap<i32, bool>>) -> Self {
        Self {
            book,
            truths,
            kinds: RefCell::default(),
            copies: RefCell::default(),
        }
    }

    fn at(&self, sheet: u32, row: i32, column: i32) -> Held<'a> {
        let ix = usize::try_from(sheet).unwrap_or(usize::MAX);
        let Some(page) = self.book.worksheets.get(ix) else {
            return Held::Formula;
        };
        match page.cell(row, column).as_deref() {
            None | Some(Cell::EmptyCell { .. }) => Held::Nothing,
            Some(Cell::NumberCell { v, .. }) => Held::Number(*v),
            Some(Cell::BooleanCell { v, .. }) => Held::Truth(*v),
            Some(Cell::SharedString { si, .. }) => {
                let text = usize::try_from(*si).ok();
                let text = text.and_then(|ix| self.book.shared_strings.get(ix));
                text.map_or(Held::Formula, |text| Held::Text(text))
            }
            Some(Cell::CellFormula { f, .. } | Cell::ArrayFormula { f, .. }) => {
                let on = self.truths.get(ix).and_then(|truths| truths.get(f));
                on.map_or(Held::Formula, |on| Held::Truth(*on))
            }
            Some(_) => Held::Formula,
        }
    }

    /// What a part of a formula comes to, if that is known before it is worked out.
    pub(super) fn known<'n>(&self, node: &'n Node) -> Held<'n>
    where
        'a: 'n,
    {
        match node {
            Node::NumberKind(number) => Held::Number(*number),
            Node::StringKind(text) => Held::Text(text),
            Node::BooleanKind(on) => Held::Truth(*on),
            Node::UnaryKind {
                kind: OpUnary::Minus,
                right,
            } => match &**right {
                Node::NumberKind(number) => Held::Number(-number),
                _ => Held::Formula,
            },
            Node::ReferenceKind { .. } => area(node).map_or(Held::Formula, |area| {
                self.at(area.sheet, area.rows.0, area.columns.0)
            }),
            _ => Held::Formula,
        }
    }

    /// What is in the cells of a range. Of one whose place is not known it can be anything.
    pub(super) fn kinds(&self, range: &Node) -> Rc<Kinds> {
        let Some(area) = area(range) else {
            return Rc::new(Kinds {
                nothing: true,
                numbers: true,
                texts: true,
                empty_texts: true,
                truths: true,
                formulas: true,
            });
        };
        if let Some(kinds) = self.kinds.borrow().get(&area) {
            return Rc::clone(kinds);
        }
        let mut kinds = Kinds::default();
        for row in area.rows.0..=area.rows.1 {
            for column in area.columns.0..=area.columns.1 {
                match self.at(area.sheet, row, column) {
                    Held::Nothing => kinds.nothing = true,
                    Held::Number(_) => kinds.numbers = true,
                    Held::Text("") => kinds.empty_texts = true,
                    Held::Text(_) => kinds.texts = true,
                    Held::Truth(_) => kinds.truths = true,
                    Held::Formula => kinds.formulas = true,
                }
            }
        }
        let kinds = Rc::new(kinds);
        self.kinds.borrow_mut().insert(area, Rc::clone(&kinds));
        kinds
    }

    /// The range that a formula gets for `range`: a copy, if anything in it is not as the copy has
    /// it.
    pub(super) fn copy(&self, what: Copied, range: &Node) -> Node {
        let kinds = self.kinds(range);
        let Kinds {
            nothing,
            numbers,
            texts,
            empty_texts,
            truths,
            formulas,
        } = *kinds;
        let differs = formulas
            || match what {
                Copied::Kept => false,
                Copied::Texts => nothing || numbers || truths,
                Copied::Nothing => numbers || texts || empty_texts || truths,
                Copied::Filled | Copied::Last => nothing,
                Copied::NumbersBelow | Copied::NumbersAbove => {
                    nothing || texts || empty_texts || truths
                }
                Copied::TextsBelow | Copied::TextsAbove => {
                    nothing || numbers || empty_texts || truths
                }
                Copied::Joined | Copied::Kind(_) => true,
            };
        if !differs {
            return range.clone();
        }
        let Some(place) = area(range) else {
            return range.clone();
        };
        self.copies.borrow_mut().insert((what, place));
        let mut out = range.clone();
        if let Node::RangeKind {
            column1, column2, ..
        } = &mut out
        {
            *column1 += what.place();
            *column2 += what.place();
        }
        out
    }

    /// The numbers of a line of cells, if they are beside each other, each larger than the one
    /// before, and all others are none: the range that has them, and how many cells are before it.
    pub(super) fn rising(&self, list: &Node) -> Option<(Node, i32)> {
        let place = area(list)?;
        let upright = place.columns.0 == place.columns.1;
        let (from, to) = if upright { place.rows } else { place.columns };
        if self.kinds(list).formulas || !upright && place.rows.0 != place.rows.1 {
            return None;
        }
        let mut block: Option<(i32, i32, f64)> = None;
        for at in from..=to {
            let (row, column) = if upright {
                (at, place.columns.0)
            } else {
                (place.rows.0, at)
            };
            let Held::Number(number) = self.at(place.sheet, row, column) else {
                continue;
            };
            block = Some(match block {
                None => (at, at, number),
                Some((top, end, before)) if end + 1 == at && before < number => (top, at, number),
                Some(_) => return None,
            });
        }
        let (top, end, _) = block?;
        let mut out = list.clone();
        if let Node::RangeKind {
            row1,
            column1,
            row2,
            column2,
            ..
        } = &mut out
        {
            if upright {
                (*row1, *row2) = (top, end);
            } else {
                (*column1, *column2) = (top, end);
            }
        }
        Some((out, top - from))
    }

    /// The copies that formulas got. They are still to be put in the model.
    pub(super) fn copies(self) -> Copies {
        let mut puts = HashMap::new();
        for (what, area) in self.copies.take() {
            for row in area.rows.0..=area.rows.1 {
                for column in area.columns.0..=area.columns.1 {
                    let at = (area.sheet, row, column + what.place());
                    puts.entry(at).or_insert_with(|| {
                        let held = self.at(area.sheet, row, column);
                        let name = usize::try_from(column - 1).map(column_name);
                        what.of(&held, &format!("{}{row}", name.unwrap_or_default()))
                    });
                }
            }
        }
        Copies(puts)
    }
}

/// What is in the cells of all copies, by sheet, row and column.
pub(super) struct Copies(HashMap<(u32, i32, i32), Option<Put>>);

impl Copies {
    pub(super) fn put_in(self, model: &mut Model<'_>) -> Result<(), String> {
        for ((sheet, row, column), put) in self.0 {
            match put {
                None => {}
                Some(Put::Number(number)) => {
                    model.update_cell_with_number(sheet, row, column, number)?;
                }
                Some(Put::Text(text)) => model.update_cell_with_text(sheet, row, column, &text)?,
                Some(Put::Formula(formula)) => {
                    model.update_cell_with_formula(sheet, row, column, formula)?;
                }
            }
        }
        Ok(())
    }
}

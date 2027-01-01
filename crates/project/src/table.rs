// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tables that steps are answered in.
//!
//! - The author writes the [`Table`]: its columns, its rows and what each cell says. What users
//!   enter is kept apart from it, as [`TableEntries`] in the step's answer.
//! - A column and a row have an id that stays when others come or go, and is the same in a library
//!   and in every copy. A cell is known by its row and column.
//! - A cell that is not locked is open to users; text in it is what they start from. A text that
//!   starts with `=` is a formula.
//! - What is set for the table, a column, a row and a cell comes together in [`Setup`]: the most
//!   exact one counts.

mod alike;
mod copied;
mod criteria;
mod edits;
mod entries;
mod figures;
mod formula;
mod frozen;
mod gone;
mod guarded;
mod outline;
mod stoppable;
mod tagged;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use copied::{Brought, CopiedSheet};
pub use edits::{Change, Part, TableEdit};
pub use entries::{AddedRow, Pasted, TableEntries};
pub(crate) use figures::sound_style;
pub use figures::{DateOrder, Figure, NumberStyle, Shape, clipboard_cells, clipboard_text};

pub use formula::Moved;
pub(crate) use formula::answer_figure;
pub use formula::{
    ANSWER, BadFormula, Book, Fault, Leaf, Results, answer_cell, choice_word, goes_by_time,
    in_latin, is_truth,
};
pub(crate) use formula::{Look, aim_list, by_mother, reaches_out};
pub use frozen::{FrozenCell, Lost, LostCell, Went};
pub(crate) use frozen::{hide_results, lost_between};
pub use gone::Gone;
pub use outline::{Token, outline};
pub use tagged::{TagFigures, Tagged, is_before_tag, tags_in};
pub(crate) use tagged::{retag_table, table_tags};

/// The most columns a table has.
pub const MAX_COLUMNS: usize = 26;
/// The most rows a table has, with those that users add.
pub const MAX_ROWS: usize = 500;

/// What a step with a table asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    /// From left to right.
    pub columns: Vec<TableColumn>,
    /// From top to bottom.
    pub rows: Vec<TableRow>,
    /// What holds for all cells.
    #[serde(default, skip_serializing_if = "Setup::is_empty")]
    pub setup: Setup,
    /// Whether users may not add or delete rows.
    #[serde(default, skip_serializing_if = "is_off")]
    pub fixed_rows: bool,
    /// Whether users see the formula bar, with the letters and numbers of the cells.
    #[serde(default, skip_serializing_if = "is_off")]
    pub shows_formulas: bool,
    /// The columns that the author took out, for ranges that end in one.
    #[serde(default, skip_serializing_if = "Gone::is_empty")]
    pub gone_columns: Gone,
    /// The rows that the author took out.
    #[serde(default, skip_serializing_if = "Gone::is_empty")]
    pub gone_rows: Gone,
}

/// A column of a [`Table`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableColumn {
    /// Its id, which no other column of the table has.
    pub id: String,
    /// How wide it is, before the scale of the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u16>,
    /// What holds for its cells.
    #[serde(default, skip_serializing_if = "Setup::is_empty")]
    pub setup: Setup,
}

/// A row of a [`Table`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableRow {
    /// Its id, which no other row of the table has.
    pub id: String,
    /// What holds for its cells.
    #[serde(default, skip_serializing_if = "Setup::is_empty")]
    pub setup: Setup,
    /// Its cells by column, without those of which there is nothing to say.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cells: BTreeMap<String, TableCell>,
}

/// What the author wrote in a cell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableCell {
    /// A title, a formula, or what users start from; numbers and dates as [`NumberStyle::stored`]
    /// writes them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// What holds for this cell alone.
    #[serde(default, skip_serializing_if = "Setup::is_empty")]
    pub setup: Setup,
    /// The tags on it, by id: formulas can go by them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<u64>,
}

impl TableCell {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.setup.is_empty() && self.tags.is_empty()
    }
}

/// Which cell of a table: its row and its column. As text it is `row.column`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct CellId {
    /// The row's id.
    pub row: String,
    /// The column's id.
    pub column: String,
}

impl CellId {
    /// The cell in `row` and `column`.
    #[must_use]
    pub fn new(row: &str, column: &str) -> Self {
        Self {
            row: row.to_owned(),
            column: column.to_owned(),
        }
    }
}

impl From<CellId> for String {
    fn from(id: CellId) -> Self {
        format!("{}.{}", id.row, id.column)
    }
}

impl TryFrom<String> for CellId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let (row, column) = text.split_once('.').ok_or("no row and column")?;
        Ok(Self::new(row, column))
    }
}

/// What is set for cells. Where nothing is set, what holds for more cells counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    /// Whether users may not change it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    /// Whether the step is complete only once it is filled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    /// A ready look.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    /// Bold letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    /// Slanted letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    /// Which side the text is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    /// The color of the letters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Paint>,
    /// The color behind them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Paint>,
    /// How numbers are written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
}

impl Setup {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// This, and `wider` where nothing is set.
    #[must_use]
    pub fn over(self, wider: Self) -> Self {
        Self {
            locked: self.locked.or(wider.locked),
            required: self.required.or(wider.required),
            preset: self.preset.or(wider.preset),
            bold: self.bold.or(wider.bold),
            italic: self.italic.or(wider.italic),
            align: self.align.or(wider.align),
            color: self.color.or(wider.color),
            fill: self.fill.or(wider.fill),
            shape: self.shape.or(wider.shape),
        }
    }
}

/// A look with a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// Like a cell that nothing is set for.
    Plain,
    /// A heading.
    Title,
    /// Something to fill in.
    Input,
    /// A sum.
    Total,
}

/// Which side of its cell a text is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    /// Numbers right, everything else left.
    Auto,
    /// Left.
    Left,
    /// In the middle.
    Center,
    /// Right.
    Right,
}

/// A color of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paint {
    /// The one that goes with what the cell is.
    Auto,
    /// `0xRRGGBB`.
    Rgb(u32),
}

/// What a cell is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    /// Its text stays as it is.
    Title,
    /// Users fill it in.
    Input,
    /// It is worked out.
    Formula,
}

/// A table with what was entered in it: what there is to show, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    /// The columns.
    pub columns: Vec<GridColumn>,
    /// The rows, without those that users deleted and with those they added.
    pub rows: Vec<GridRow>,
    /// Whether users may not add or delete rows.
    pub fixed_rows: bool,
    /// Whether users see the formula bar.
    pub shows_formulas: bool,
}

/// A column of a [`Grid`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridColumn {
    /// Its id.
    pub id: String,
    /// Its width, if the author set one.
    pub width: Option<u16>,
}

/// Part of a table: all of it, a row, a column or a cell.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Spot {
    /// The step with the table.
    pub step: String,
    /// The row's id. Without one, all rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    /// The column's id. Without one, all columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
}

impl Spot {
    /// Whether the cell is in it.
    #[must_use]
    pub fn covers(&self, cell: &CellId) -> bool {
        self.row.as_ref().is_none_or(|row| *row == cell.row)
            && self
                .column
                .as_ref()
                .is_none_or(|column| *column == cell.column)
    }
}

/// Part of a table that a rule hides, and the cells in it that stay: those the rule goes by.
type One = (Spot, BTreeSet<CellId>);

/// What rules hide in tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hidden {
    /// By step.
    spots: BTreeMap<String, BTreeSet<One>>,
    /// Steps that are hidden as a whole. A formula that names one goes on with what is in it, but
    /// one that goes by a tag does not find it.
    steps: BTreeSet<String>,
}

impl Hidden {
    /// Whether nothing is hidden.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.spots.is_empty() && self.steps.is_empty()
    }

    /// Whether this step is hidden as a whole.
    pub(crate) fn has_step(&self, step: &str) -> bool {
        self.steps.contains(step)
    }

    pub(crate) fn add_steps(&mut self, steps: impl IntoIterator<Item = String>) {
        self.steps.extend(steps);
    }

    /// Whether `other` hides something else of this step.
    pub(crate) fn differs(&self, other: &Self, step: &str) -> bool {
        self.has_step(step) != other.has_step(step) || self.spots.get(step) != other.spots.get(step)
    }

    /// Whether something in the table of this step is hidden.
    #[must_use]
    pub fn is_in(&self, step: &str) -> bool {
        self.spots.contains_key(step)
    }

    /// Whether a cell in the table of `step` is hidden. `like` is the row that this one, which a
    /// user added, is one more of.
    #[must_use]
    pub fn hides(&self, step: &str, cell: &CellId, like: Option<&str>) -> bool {
        self.spots.get(step).is_some_and(|spots| {
            spots.iter().any(|(spot, stays)| {
                let as_like =
                    || like.is_some_and(|like| spot.covers(&CellId::new(like, &cell.column)));
                !stays.contains(cell) && (spot.covers(cell) || as_like())
            })
        })
    }

    pub(crate) fn add(&mut self, spot: Spot, stays: BTreeSet<CellId>) {
        let held = self.spots.entry(spot.step.clone()).or_default();
        held.insert((spot, stays));
    }

    pub(crate) fn holds(&self, one: &One) -> bool {
        self.spots
            .get(&one.0.step)
            .is_some_and(|held| held.contains(one))
    }

    /// Keeps what `other` hides too.
    pub(crate) fn keep_common(&mut self, other: &Self) {
        for held in self.spots.values_mut() {
            held.retain(|one| other.holds(one));
        }
        self.spots.retain(|_, held| !held.is_empty());
        self.steps.retain(|step| other.steps.contains(step));
    }
}

/// A row of a [`Grid`].
#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    /// Its id.
    pub id: String,
    /// The author's row that it is one more of.
    pub like: Option<String>,
    /// Whether a user added it.
    pub added: bool,
    /// Whether it is one of many alike, which users may delete and add more of: it has something to
    /// fill in, and no title of its own.
    pub repeats: bool,
    /// Its cells, one for each column.
    pub cells: Vec<GridCell>,
}

/// A cell of a [`Grid`].
#[derive(Clone, Debug, PartialEq)]
pub struct GridCell {
    /// Which one.
    pub id: CellId,
    /// What is in it, as it is stored.
    pub text: String,
    /// Whether a user entered that.
    pub entered: bool,
    /// All that holds for it.
    pub setup: Setup,
    /// What that comes to.
    pub figure: Figure,
    /// A rule hides it: it counts as empty, and nobody can fill it in.
    pub hidden: bool,
    /// The tags on it, by id. A row that a user added has those of the author's row it is like.
    pub tags: Vec<u64>,
}

impl GridCell {
    /// Whether TRUE or FALSE was typed, which is no text for formulas: unless it has the mark of
    /// one, or the cell is for texts.
    #[must_use]
    pub fn typed_truth(&self) -> Option<bool> {
        let is = is_truth(&self.text) && self.setup.shape != Some(Shape::Text);
        is.then(|| self.text == "TRUE")
    }

    fn new(id: CellId, text: &str, entered: bool, setup: Setup) -> Self {
        Self {
            id,
            text: text.to_owned(),
            entered,
            setup,
            figure: if is_formula(text) {
                Figure::Fault(Fault::Waiting)
            } else {
                Figure::read(text)
            },
            hidden: false,
            tags: Vec::new(),
        }
    }

    fn with_tags(mut self, row: Option<&TableRow>) -> Self {
        let own = row.and_then(|row| row.cells.get(&self.id.column));
        self.tags = own.map_or_default(|cell| cell.tags.clone());
        self
    }

    /// Whether users may change it.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.setup.locked != Some(true) && !self.hidden
    }

    /// What the cell is for.
    #[must_use]
    pub fn kind(&self) -> CellKind {
        if is_formula(&self.text) {
            CellKind::Formula
        } else if self.setup.locked != Some(true) {
            CellKind::Input
        } else {
            CellKind::Title
        }
    }

    /// Whether users should put a number or a date in it and something else is there. A title in a
    /// column of numbers is not theirs to change.
    #[must_use]
    pub fn is_misfit(&self) -> bool {
        let wants = self.is_open() && self.setup.shape.is_some_and(Shape::is_number);
        wants && !is_formula(&self.text) && matches!(self.figure, Figure::Text(_))
    }
}

/// What still has to be done in a cell before its step is complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenCell {
    /// Which one.
    pub id: CellId,
    /// Its name, such as `B3`.
    pub name: String,
    /// Whether something is in it that is no number. Otherwise it is empty.
    pub misfit: bool,
}

const fn is_off(on: &bool) -> bool {
    !*on
}

/// Whether what is stored in a cell is a formula.
#[must_use]
pub fn is_formula(text: &str) -> bool {
    text.starts_with('=')
}

/// The name of the column at `ix`: `A` is the first.
#[must_use]
pub fn column_name(ix: usize) -> String {
    let mut name = String::new();
    let mut left = ix + 1;
    while left > 0 {
        let letter = u8::try_from((left - 1) % 26).unwrap_or_default();
        name.insert(0, char::from(b'A' + letter));
        left = (left - 1) / 26;
    }
    name
}

/// An id that none of `held` is.
fn free_id<'a>(held: impl Iterator<Item = &'a str> + Clone) -> String {
    loop {
        let id: String = crate::ids::new_id().chars().take(8).collect();
        if held.clone().all(|held| held != id) {
            return id;
        }
    }
}

impl Table {
    /// An empty table, with at least one column and row and no more than there can be.
    #[must_use]
    pub fn new(columns: usize, rows: usize) -> Self {
        let mut out = Self::default();
        for _ in 0..columns.clamp(1, MAX_COLUMNS) {
            let id = free_id(out.columns.iter().map(|column| column.id.as_str()));
            out.columns.push(TableColumn {
                id,
                ..TableColumn::default()
            });
        }
        for _ in 0..rows.clamp(1, MAX_ROWS) {
            let id = free_id(out.rows.iter().map(|row| row.id.as_str()));
            out.rows.push(TableRow {
                id,
                ..TableRow::default()
            });
        }
        out
    }

    /// The row `id`.
    #[must_use]
    pub fn row(&self, id: &str) -> Option<&TableRow> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// The column `id`.
    #[must_use]
    pub fn column(&self, id: &str) -> Option<&TableColumn> {
        self.columns.iter().find(|column| column.id == id)
    }

    /// Whether the author wrote anything in it.
    #[must_use]
    pub fn has_text(&self) -> bool {
        let mut cells = self.rows.iter().flat_map(|row| row.cells.values());
        cells.any(|cell| !cell.text.is_empty())
    }

    /// All that holds for a cell of `row`.
    fn setup_of(&self, row: &TableRow, column: &TableColumn) -> Setup {
        let own = row.cells.get(&column.id).map_or_default(|cell| cell.setup);
        own.over(row.setup).over(column.setup).over(self.setup)
    }

    /// The table with what was entered.
    #[must_use]
    pub fn grid(&self, entries: Option<&TableEntries>) -> Grid {
        let none = TableEntries::default();
        let entries = entries.unwrap_or(&none);
        let columns = self.columns.iter().map(|column| GridColumn {
            id: column.id.clone(),
            width: column.width,
        });
        Grid {
            columns: columns.collect(),
            rows: entries.rows_in(self),
            fixed_rows: self.fixed_rows,
            shows_formulas: self.shows_formulas,
        }
    }

    /// A row of the table with what was entered in it.
    fn grid_row(&self, row: &TableRow, entries: &TableEntries) -> GridRow {
        let cells: Vec<GridCell> = self
            .columns
            .iter()
            .map(|column| {
                let id = CellId::new(&row.id, &column.id);
                let setup = self.setup_of(row, column);
                let own = row.cells.get(&column.id).map_or("", |cell| &cell.text);
                // What users entered before the cell was locked does not count.
                let entry = entries.cells.get(&id);
                let entry = entry.filter(|_| setup.locked != Some(true));
                let text = entry.map_or(own, String::as_str);
                GridCell::new(id, text, entry.is_some(), setup).with_tags(Some(row))
            })
            .collect();
        GridRow {
            id: row.id.clone(),
            like: None,
            added: false,
            repeats: self.repeats(row),
            cells,
        }
    }

    /// Whether `row` is one of many alike: see [`GridRow::repeats`].
    fn repeats(&self, row: &TableRow) -> bool {
        let mut open = false;
        for column in &self.columns {
            let text = row.cells.get(&column.id).map_or("", |cell| &cell.text);
            if self.setup_of(row, column).locked == Some(true) {
                if !text.is_empty() && !is_formula(text) {
                    return false;
                }
            } else {
                open = true;
            }
        }
        open
    }
}

impl Grid {
    /// Empties the cells of the table of `step` that rules hide.
    pub fn hide(&mut self, step: &str, hidden: &Hidden) {
        if !hidden.is_in(step) {
            return;
        }
        for row in &mut self.rows {
            for cell in &mut row.cells {
                if hidden.hides(step, &cell.id, row.like.as_deref()) {
                    cell.hidden = true;
                    cell.figure = Figure::Empty;
                    cell.text.clear();
                }
            }
        }
    }

    /// The cell `id`, if it is there.
    #[must_use]
    pub fn cell(&self, id: &CellId) -> Option<&GridCell> {
        let (row, column) = self.place(id)?;
        self.rows[row].cells.get(column)
    }

    /// The row and column of the cell `id`, counted from 0.
    #[must_use]
    pub fn place(&self, id: &CellId) -> Option<(usize, usize)> {
        let row = self.rows.iter().position(|row| row.id == id.row)?;
        let column = self.columns.iter();
        let column = column.clone().position(|column| column.id == id.column)?;
        Some((row, column))
    }

    /// The name of the cell `id` as it is now, such as `B3`.
    #[must_use]
    pub fn name(&self, id: &CellId) -> Option<String> {
        let (row, column) = self.place(id)?;
        Some(format!("{}{}", column_name(column), row + 1))
    }

    /// What is left to do before the step is complete. If the author marked no cell as required,
    /// that is to fill at least one, unless there is none to fill.
    #[must_use]
    pub fn open_cells(&self) -> Vec<OpenCell> {
        let cells = || self.rows.iter().flat_map(|row| &row.cells);
        let open = |cell: &GridCell| {
            let required = cell.setup.required == Some(true) && cell.is_open();
            let empty = required && cell.figure == Figure::Empty;
            (empty || cell.is_misfit()).then(|| OpenCell {
                id: cell.id.clone(),
                name: self.name(&cell.id).unwrap_or_default(),
                misfit: !empty,
            })
        };
        let out: Vec<OpenCell> = cells().filter_map(open).collect();
        let mut inputs = cells().filter(|cell| cell.is_open() && !is_formula(&cell.text));
        // One that rules hide counts here: the author asked for no more than those.
        let mut required = cells().filter(|cell| cell.setup.locked != Some(true));
        if !out.is_empty() || required.any(|cell| cell.setup.required == Some(true)) {
            return out;
        }
        let entered = |cell: &GridCell| cell.entered && cell.figure != Figure::Empty;
        if cells().any(entered) {
            return out;
        }
        let empty = inputs.find(|cell| cell.figure == Figure::Empty);
        let first = empty.and_then(|cell| {
            Some(OpenCell {
                id: cell.id.clone(),
                name: self.name(&cell.id)?,
                misfit: false,
            })
        });
        first.into_iter().collect()
    }
}

#[cfg(test)]
mod tests;

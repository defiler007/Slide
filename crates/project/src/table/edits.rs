// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What an author changes in a table. Each change is made to the table as it is in the file by
//! then, so that two authors in one table keep each other's work.

use super::formula::{LONGEST, Line};
use super::{
    Align, Brought, CellId, MAX_COLUMNS, MAX_ROWS, Paint, Preset, Setup, Shape, Table, TableCell,
    TableColumn, TableRow, free_id, is_formula,
};
use crate::Error;

/// Which cells something is set for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// All of them.
    Table,
    /// Those of a row.
    Row(String),
    /// Those of a column.
    Column(String),
    /// Just these.
    Cells(Vec<CellId>),
}

/// Something to set for cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Whether users may not change them.
    Locked(bool),
    /// Whether they have to be filled.
    Required(bool),
    /// A ready look, without anything else that was set for how they look.
    Preset(Preset),
    /// Bold letters.
    Bold(bool),
    /// Slanted letters.
    Italic(bool),
    /// Which side the text is on.
    Align(Align),
    /// The color of the letters.
    Color(Paint),
    /// The color behind them.
    Fill(Paint),
    /// How numbers are written.
    Shape(Shape),
}

impl Change {
    fn put(self, setup: &mut Setup) {
        match self {
            Self::Locked(on) => setup.locked = Some(on),
            Self::Required(on) => setup.required = Some(on),
            Self::Preset(preset) => {
                *setup = Setup {
                    preset: Some(preset),
                    bold: None,
                    italic: None,
                    align: None,
                    color: None,
                    fill: None,
                    ..*setup
                }
            }
            Self::Bold(on) => setup.bold = Some(on),
            Self::Italic(on) => setup.italic = Some(on),
            Self::Align(align) => setup.align = Some(align),
            Self::Color(paint) => setup.color = Some(paint),
            Self::Fill(paint) => setup.fill = Some(paint),
            Self::Shape(shape) => setup.shape = Some(shape),
        }
    }

    /// Takes out what is set for the same thing.
    fn clear(self, setup: &mut Setup) {
        match self {
            Self::Locked(_) => setup.locked = None,
            Self::Required(_) => setup.required = None,
            Self::Preset(_) => {
                *setup = Setup {
                    locked: setup.locked,
                    required: setup.required,
                    shape: setup.shape,
                    ..Setup::default()
                }
            }
            Self::Bold(_) => setup.bold = None,
            Self::Italic(_) => setup.italic = None,
            Self::Align(_) => setup.align = None,
            Self::Color(_) => setup.color = None,
            Self::Fill(_) => setup.fill = None,
            Self::Shape(_) => setup.shape = None,
        }
    }

    /// What `setup` says of the same thing, and nothing else.
    fn part_of(self, setup: Setup) -> Setup {
        let mut rest = setup;
        self.clear(&mut rest);
        Setup {
            locked: setup.locked.filter(|_| rest.locked.is_none()),
            required: setup.required.filter(|_| rest.required.is_none()),
            preset: setup.preset.filter(|_| rest.preset.is_none()),
            bold: setup.bold.filter(|_| rest.bold.is_none()),
            italic: setup.italic.filter(|_| rest.italic.is_none()),
            align: setup.align.filter(|_| rest.align.is_none()),
            color: setup.color.filter(|_| rest.color.is_none()),
            fill: setup.fill.filter(|_| rest.fill.is_none()),
            shape: setup.shape.filter(|_| rest.shape.is_none()),
        }
    }
}

/// One change of a table by its author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableEdit {
    /// Writes in cells, as [`NumberStyle::stored`](super::NumberStyle::stored) gives it.
    Write(Vec<(CellId, String)>),
    /// Writes a block of cells with its first one in `at`. Rows and columns are added for what
    /// goes over the edge.
    Paste {
        /// The first cell.
        at: CellId,
        /// The rows of the block.
        cells: Vec<Vec<String>>,
        /// The formulas of it, if it was copied in a spreadsheet: these cells have the results.
        brought: Brought,
    },
    /// Sets something for cells.
    Set(Part, Change),
    /// Whether users may not add or delete rows.
    FixRows(bool),
    /// Whether users see the formula bar.
    ShowFormulas(bool),
    /// How wide a column is.
    Width(String, Option<u16>),
    /// A new row next to one.
    InsertRow {
        /// The row it goes next to.
        beside: String,
        /// Whether it goes below it.
        after: bool,
    },
    /// A new column next to one.
    InsertColumn {
        /// The column it goes next to.
        beside: String,
        /// Whether it goes to the right of it.
        after: bool,
    },
    /// Takes rows out. One always stays.
    DeleteRows(Vec<String>),
    /// Takes columns out. One always stays.
    DeleteColumns(Vec<String>),
}

impl Table {
    /// Makes one change.
    ///
    /// # Errors
    ///
    /// [`Error::CellGone`] when it is about a cell, row or column that is not there any more, and
    /// [`Error::TableFull`] when there would be too many.
    pub fn edit(&mut self, edit: &TableEdit) -> Result<(), Error> {
        match edit {
            TableEdit::Write(cells) => {
                for (id, _) in cells {
                    self.place(id)?;
                }
                for (id, text) in cells {
                    self.write(id, text)?;
                }
            }
            TableEdit::Paste { at, cells, brought } => self.paste(at, cells, brought)?,
            TableEdit::Set(part, change) => self.set(part, *change)?,
            TableEdit::FixRows(on) => self.fixed_rows = *on,
            TableEdit::ShowFormulas(on) => self.shows_formulas = *on,
            TableEdit::Width(id, width) => {
                let ix = self.column_at(id)?;
                self.columns[ix].width = *width;
            }
            TableEdit::InsertRow { beside, after } => {
                let ix = self.row_at(beside)?;
                self.insert_row(ix, ix + usize::from(*after))?;
            }
            TableEdit::InsertColumn { beside, after } => {
                let ix = self.column_at(beside)?;
                self.insert_column(ix, ix + usize::from(*after))?;
            }
            TableEdit::DeleteRows(ids) => {
                if self.rows.iter().all(|row| ids.contains(&row.id)) {
                    return Err(Error::LastOfTable);
                }
                self.draw_in(
                    &|line| matches!(line, Line::Row(id) if ids.iter().any(|gone| gone == id)),
                );
                let held: Vec<&str> = self.rows.iter().map(|row| row.id.as_str()).collect();
                self.gone_rows
                    .note(&held, |id| ids.iter().any(|gone| gone == id));
                self.rows.retain(|row| !ids.contains(&row.id));
            }
            TableEdit::DeleteColumns(ids) => {
                if self.columns.iter().all(|column| ids.contains(&column.id)) {
                    return Err(Error::LastOfTable);
                }
                self.draw_in(
                    &|line| matches!(line, Line::Column(id) if ids.iter().any(|gone| gone == id)),
                );
                let held = self.columns.iter().map(|column| column.id.as_str());
                let held: Vec<&str> = held.collect();
                self.gone_columns
                    .note(&held, |id| ids.iter().any(|gone| gone == id));
                self.columns.retain(|column| !ids.contains(&column.id));
                for row in &mut self.rows {
                    row.cells.retain(|column, _| !ids.contains(column));
                }
            }
        }
        Ok(())
    }

    fn row_at(&self, id: &str) -> Result<usize, Error> {
        let at = self.rows.iter().position(|row| row.id == id);
        at.ok_or(Error::CellGone)
    }

    fn column_at(&self, id: &str) -> Result<usize, Error> {
        let at = self.columns.iter().position(|column| column.id == id);
        at.ok_or(Error::CellGone)
    }

    pub(super) fn place(&self, id: &CellId) -> Result<(usize, usize), Error> {
        Ok((self.row_at(&id.row)?, self.column_at(&id.column)?))
    }

    fn write(&mut self, id: &CellId, text: &str) -> Result<(), Error> {
        let (row, column) = self.place(id)?;
        let setup = self.setup_of(&self.rows[row], &self.columns[column]);
        let had = self.rows[row].cells.get(&id.column);
        let was_formula = had.is_some_and(|cell| is_formula(&cell.text));
        // A new formula is the author's: users change it only if it is unlocked for them.
        let locks = is_formula(text) && !was_formula && setup.locked != Some(true);
        // That lock goes with it, or nobody could fill the cell in.
        let unlocks = was_formula && text.is_empty();
        self.with_cell(row, &id.column, |cell| {
            text.clone_into(&mut cell.text);
            if locks {
                cell.setup.locked = Some(true);
            } else if unlocks {
                cell.setup.locked = None;
            }
        });
        Ok(())
    }

    /// Changes a cell, which is made if there was nothing to say of it, and goes if there is not
    /// any more.
    pub(super) fn with_cell(
        &mut self,
        row: usize,
        column: &str,
        change: impl FnOnce(&mut TableCell),
    ) {
        let cells = &mut self.rows[row].cells;
        let mut cell = cells.remove(column).unwrap_or_default();
        change(&mut cell);
        if !cell.is_empty() {
            cells.insert(column.to_owned(), cell);
        }
    }

    fn paste(
        &mut self,
        at: &CellId,
        cells: &[Vec<String>],
        brought: &Brought,
    ) -> Result<(), Error> {
        let (top, left) = self.place(at)?;
        let wide = cells.iter().map(Vec::len).max().unwrap_or(0);
        if top + cells.len() > MAX_ROWS || left + wide > MAX_COLUMNS {
            return Err(Error::TableFull);
        }
        while self.rows.len() < top + cells.len() {
            self.insert_row(self.rows.len() - 1, self.rows.len())?;
        }
        while self.columns.len() < left + wide {
            self.insert_column(self.columns.len() - 1, self.columns.len())?;
        }
        for (down, line) in cells.iter().enumerate() {
            for (right, text) in line.iter().enumerate() {
                let id = |down: usize, right: usize| {
                    let (row, column) = (&self.rows[top + down], &self.columns[left + right]);
                    CellId::new(&row.id, &column.id)
                };
                let formula = brought.formula((down, right), &id);
                let formula = formula.filter(|text| text.chars().count() <= LONGEST);
                let id = id(down, right);
                self.write(&id, formula.as_ref().unwrap_or(text))?;
                // As it was written there, unless the author said how it is here.
                let row = top + down;
                let said = self.setup_of(&self.rows[row], &self.columns[left + right]);
                if let (None, Some(shape)) = (said.shape, brought.shape((down, right))) {
                    self.with_cell(row, &id.column, |cell| cell.setup.shape = Some(shape));
                }
            }
        }
        Ok(())
    }

    /// A new row at `at`. It is set up like the one at `like`, unless that is all titles.
    fn insert_row(&mut self, like: usize, at: usize) -> Result<(), Error> {
        if self.rows.len() >= MAX_ROWS {
            return Err(Error::TableFull);
        }
        let model = &self.rows[like];
        let mut columns = self.columns.iter();
        let open = columns.any(|column| self.setup_of(model, column).locked != Some(true));
        let mut row = TableRow {
            id: free_id(self.rows.iter().map(|row| row.id.as_str())),
            ..TableRow::default()
        };
        if open {
            row.setup = model.setup;
            for (column, cell) in &model.cells {
                let cell = TableCell {
                    text: String::new(),
                    setup: without_formula_lock(cell),
                    ..TableCell::default()
                };
                if !cell.is_empty() {
                    row.cells.insert(column.clone(), cell);
                }
            }
        }
        self.rows.insert(at, row);
        Ok(())
    }

    /// A new column at `at`, set up like the one at `like`.
    fn insert_column(&mut self, like: usize, at: usize) -> Result<(), Error> {
        if self.columns.len() >= MAX_COLUMNS {
            return Err(Error::TableFull);
        }
        let model = self.columns[like].clone();
        let id = free_id(self.columns.iter().map(|column| column.id.as_str()));
        for row in &mut self.rows {
            if let Some(cell) = row.cells.get(&model.id) {
                let cell = TableCell {
                    text: String::new(),
                    setup: without_formula_lock(cell),
                    ..TableCell::default()
                };
                if !cell.is_empty() {
                    row.cells.insert(id.clone(), cell);
                }
            }
        }
        self.columns.insert(at, TableColumn { id, ..model });
        Ok(())
    }

    fn set(&mut self, part: &Part, change: Change) -> Result<(), Error> {
        match part {
            Part::Table => {
                self.clear_cells(change, |_, _| true);
                for row in &mut self.rows {
                    change.clear(&mut row.setup);
                }
                for column in &mut self.columns {
                    change.clear(&mut column.setup);
                }
                change.put(&mut self.setup);
            }
            Part::Row(id) => {
                let at = self.row_at(id)?;
                self.clear_cells(change, |row, _| row == id);
                change.put(&mut self.rows[at].setup);
                self.settle(change, |row, _| row == id);
            }
            Part::Column(id) => {
                let at = self.column_at(id)?;
                self.clear_cells(change, |_, column| column == id);
                change.put(&mut self.columns[at].setup);
                self.settle(change, |_, column| column == id);
            }
            Part::Cells(ids) => {
                for id in ids {
                    self.place(id)?;
                }
                for id in ids {
                    let row = self.row_at(&id.row)?;
                    self.with_cell(row, &id.column, |cell| change.put(&mut cell.setup));
                }
                self.settle(change, |row, column| {
                    ids.iter().any(|id| id.row == row && id.column == column)
                });
            }
        }
        Ok(())
    }

    fn clear_cells(&mut self, change: Change, which: impl Fn(&str, &str) -> bool) {
        for row in &mut self.rows {
            let id = &row.id;
            for (column, cell) in &mut row.cells {
                if which(id, column) {
                    change.clear(&mut cell.setup);
                }
            }
            row.cells.retain(|_, cell| !cell.is_empty());
        }
    }

    /// Sets a change for each cell for which something else counts by now: a row counts more than
    /// its columns.
    fn settle(&mut self, change: Change, which: impl Fn(&str, &str) -> bool) {
        let mut want = Setup::default();
        change.put(&mut want);
        if matches!(change, Change::Preset(_)) {
            // It leaves nothing of what was set for the look.
            want = Setup {
                bold: Some(false),
                italic: Some(false),
                align: Some(Align::Auto),
                color: Some(Paint::Auto),
                fill: Some(Paint::Auto),
                ..want
            };
        }
        let columns = self.columns.clone();
        for row in 0..self.rows.len() {
            for column in &columns {
                if !which(&self.rows[row].id, &column.id) {
                    continue;
                }
                let is = change.part_of(self.setup_of(&self.rows[row], column));
                // Nothing said is as good as saying that there is nothing.
                let is = neutral(is, want);
                if is != want {
                    self.with_cell(row, &column.id, |cell| {
                        cell.setup = want.over(cell.setup);
                    });
                }
            }
        }
    }
}

/// `is`, with what `want` says where nothing is said and `want` is what goes without saying.
fn neutral(is: Setup, want: Setup) -> Setup {
    fn or<T: PartialEq + Copy>(is: Option<T>, want: Option<T>, default: T) -> Option<T> {
        if is.is_none() && want == Some(default) {
            want
        } else {
            is
        }
    }
    Setup {
        locked: or(is.locked, want.locked, false),
        required: or(is.required, want.required, false),
        bold: or(is.bold, want.bold, false),
        italic: or(is.italic, want.italic, false),
        align: or(is.align, want.align, Align::Auto),
        color: or(is.color, want.color, Paint::Auto),
        fill: or(is.fill, want.fill, Paint::Auto),
        ..is
    }
}

/// How a cell is set up, for a new one beside it: a formula's lock is about the formula.
fn without_formula_lock(cell: &TableCell) -> Setup {
    let mut setup = cell.setup;
    if is_formula(&cell.text) {
        setup.locked = None;
    }
    setup
}

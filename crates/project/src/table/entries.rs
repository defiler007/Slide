// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What users enter in a table: figures by cell, rows they added and rows they deleted.
//!
//! Something entered in a cell that is locked or gone by now is kept but does not count, so that
//! it is back when the author takes that back.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::formula::for_row;
use super::{
    CellId, Gone, Grid, GridCell, GridRow, Hidden, MAX_ROWS, Setup, Table, TableColumn, TableRow,
    free_id, is_formula,
};

/// What users entered in a [`Table`]: the answer to its step.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableEntries {
    /// By cell, as [`NumberStyle::stored`](super::NumberStyle::stored) writes it. An empty one says
    /// that what the author had there was taken out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cells: BTreeMap<CellId, String>,
    /// Rows that users added, each placed after those before it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<AddedRow>,
    /// The author's rows that users deleted.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removed: BTreeSet<String>,
    /// The rows that users added and deleted again, for ranges that end in one.
    #[serde(default, skip_serializing_if = "Gone::is_empty")]
    pub gone: Gone,
}

/// A row that a user added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedRow {
    /// Its id.
    pub id: String,
    /// The row it is right below; the first one if there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The author's row that it is one more of, with the same formulas and looks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
}

/// What came of [`TableEntries::paste`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    /// How many cells were filled.
    pub filled: usize,
    /// How many had no cell to go to that is open to users.
    pub left_out: usize,
}

impl TableEntries {
    /// Whether nothing was entered, added or deleted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }

    /// The rows of `table` with what was entered, in order.
    pub(super) fn rows_in(&self, table: &Table) -> Vec<GridRow> {
        self.order(table)
            .into_iter()
            .filter(|(id, _)| !self.removed.contains(*id))
            .filter_map(|(id, added)| match added {
                Some(added) => Some(self.added_row(table, added)),
                None => Some(table.grid_row(table.row(id)?, self)),
            })
            .collect()
    }

    /// All rows in order: the author's, with those that were deleted, and those that users added.
    pub(super) fn order<'a>(&'a self, table: &'a Table) -> Vec<(&'a str, Option<&'a AddedRow>)> {
        let mut out: Vec<(&str, Option<&AddedRow>)> = table
            .rows
            .iter()
            .map(|row| (row.id.as_str(), None))
            .collect();
        for added in &self.added {
            let find = |id: &Option<String>| {
                let id = id.as_deref()?;
                out.iter().position(|(held, _)| *held == id)
            };
            let at = match (&added.after, find(&added.after)) {
                (None, _) => 0,
                (_, Some(at)) => at + 1,
                // The author took that row out since.
                (Some(_), None) => find(&added.like).map_or(out.len(), |at| at + 1),
            };
            out.insert(at, (added.id.as_str(), Some(added)));
        }
        out
    }

    fn added_row(&self, table: &Table, added: &AddedRow) -> GridRow {
        let like = added.like.as_deref().and_then(|id| table.row(id));
        let cells = table.columns.iter().map(|column| {
            let id = CellId::new(&added.id, &column.id);
            let (setup, own) = like.map_or_else(
                || (free_setup(table, column), String::new()),
                |like| like_cell(table, like, &added.id, column),
            );
            let entry = self.cells.get(&id);
            let entry = entry.filter(|_| setup.locked != Some(true));
            let text = entry.map_or(own.as_str(), String::as_str);
            GridCell::new(id, text, entry.is_some(), setup).with_tags(like)
        });
        GridRow {
            id: added.id.clone(),
            like: like.map(|like| like.id.clone()),
            added: true,
            repeats: true,
            cells: cells.collect(),
        }
    }

    /// What the author has in a cell that is open to users. `None` if it is not.
    fn own_text(&self, table: &Table, id: &CellId) -> Option<String> {
        let column = table.column(&id.column)?;
        if let Some(row) = table.row(&id.row) {
            if self.removed.contains(&id.row) || table.setup_of(row, column).locked == Some(true) {
                return None;
            }
            let cell = row.cells.get(&id.column);
            return Some(cell.map_or_default(|cell| cell.text.clone()));
        }
        let added = self.added.iter().find(|added| added.id == id.row)?;
        let Some(like) = added.like.as_deref().and_then(|id| table.row(id)) else {
            return Some(String::new());
        };
        let (setup, text) = like_cell(table, like, &added.id, column);
        (setup.locked != Some(true)).then_some(text)
    }

    /// Writes in a cell. Whether it is open to users.
    pub fn write(&mut self, table: &Table, id: &CellId, text: &str) -> bool {
        let Some(own) = self.own_text(table, id) else {
            return false;
        };
        if own == text {
            self.cells.remove(id);
        } else {
            self.cells.insert(id.clone(), text.to_owned());
        }
        true
    }

    /// Writes a block of cells with its first one in `at`. Locked cells stay as they are, and so do
    /// those that `hidden` has in this table, which is the one of `step`. Among
    /// rows that are many alike, and where users may add rows, there is room for all of it: rows
    /// are added for what goes past the last one of them. So they are at the end of a table whose
    /// last row is one of many.
    pub fn paste(
        &mut self,
        table: &Table,
        at: &CellId,
        cells: &[Vec<String>],
        (step, hidden): (&str, &Hidden),
    ) -> Pasted {
        let mut done = Pasted::default();
        let grid = table.grid(Some(self));
        let Some((top, left)) = grid.place(at) else {
            done.left_out = cells.iter().map(Vec::len).sum();
            return done;
        };
        let alike = grid.rows[top..].iter().take_while(|row| row.repeats);
        let mut rows: Vec<String> = alike.map(|row| row.id.clone()).collect();
        let mut grows = !rows.is_empty();
        if rows.is_empty() || (table.fixed_rows && rows.len() < cells.len()) {
            rows = grid.rows[top..].iter().map(|row| row.id.clone()).collect();
            grows = grid.rows.last().is_some_and(|row| row.repeats);
        }
        if grows {
            while rows.len() < cells.len() {
                let last = rows[rows.len() - 1].clone();
                let Some(next) = self.add_row(table, &last, true) else {
                    break;
                };
                rows.push(next);
            }
        }
        for (down, line) in cells.iter().enumerate() {
            for (right, text) in line.iter().enumerate() {
                let column = table.columns.get(left + right);
                let id = rows.get(down).zip(column);
                let id = id.map(|(row, column)| CellId::new(row, &column.id));
                let id = id.filter(|id| {
                    let added = self.added.iter().find(|added| added.id == id.row);
                    !hidden.hides(step, id, added.and_then(|added| added.like.as_deref()))
                });
                if id.is_some_and(|id| self.write(table, &id, text)) {
                    done.filled += 1;
                } else if !text.is_empty() {
                    done.left_out += 1;
                }
            }
        }
        done
    }

    /// Adds a row next to `beside`, and gives its id. `None` if users may not, or if there are
    /// too many. Beside one of many alike it is one more of them; elsewhere all its cells are open.
    pub fn add_row(&mut self, table: &Table, beside: &str, below: bool) -> Option<String> {
        if table.fixed_rows {
            return None;
        }
        let order = self.order(table);
        let shown: Vec<&str> = order
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !self.removed.contains(*id))
            .collect();
        if shown.len() >= MAX_ROWS {
            return None;
        }
        let at = order.iter().position(|(id, _)| *id == beside)?;
        let after = if below {
            Some(beside.to_owned())
        } else {
            at.checked_sub(1).map(|at| order[at].0.to_owned())
        };
        let like = if let Some(added) = order[at].1 {
            added.like.clone()
        } else {
            let row = table.row(beside)?;
            table.repeats(row).then(|| beside.to_owned())
        };
        let id = free_id(order.iter().map(|(id, _)| *id));
        self.added.push(AddedRow {
            id: id.clone(),
            after,
            like,
        });
        Some(id)
    }

    /// Deletes those of `rows` that users may, and says how many. One row always stays, and so do
    /// the author's rows that have a title or nothing to fill in.
    pub fn delete_rows(&mut self, table: &Table, rows: &[String]) -> usize {
        if table.fixed_rows {
            return 0;
        }
        let mut count = 0;
        let mut left = self.rows_in(table).len();
        for id in rows {
            if left <= 1 {
                break;
            }
            if let Some(at) = self.added.iter().position(|added| added.id == *id) {
                let mut gone = std::mem::take(&mut self.gone);
                let held: Vec<&str> = self.order(table).iter().map(|(id, _)| *id).collect();
                gone.note(&held, |held| held == id);
                self.gone = gone;
                self.drop_added(at);
            } else if table.row(id).is_some_and(|row| table.repeats(row))
                && !self.removed.contains(id)
            {
                self.removed.insert(id.clone());
            } else {
                continue;
            }
            self.cells.retain(|cell, _| cell.row != *id);
            count += 1;
            left -= 1;
        }
        count
    }

    /// Takes an added row out. Those that come after it take its place among the others, so that
    /// all of them stay in order.
    fn drop_added(&mut self, at: usize) {
        let gone = self.added.remove(at);
        let after = |added: &AddedRow| added.after.as_ref() == Some(&gone.id);
        let (mut next, rest): (Vec<_>, Vec<_>) = self.added.drain(at..).partition(after);
        for added in &mut next {
            added.after.clone_from(&gone.after);
        }
        self.added.extend(next);
        self.added.extend(rest);
    }

    /// `self`, as someone sent it, with only what users may change since `held`.
    #[must_use]
    pub(crate) fn allowed(&self, table: &Table, held: &Self) -> Self {
        let mut out = held.clone();
        if !table.fixed_rows {
            let mut new = self.clone();
            new.added.truncate(MAX_ROWS);
            out.added = new.added;
            out.gone.add(&new.gone);
            // A row that is to stay does.
            let may = |id: &&String| {
                held.removed.contains(*id) || table.row(id).is_some_and(|row| table.repeats(row))
            };
            out.removed = self.removed.iter().filter(may).cloned().collect();
            let rows = out.rows_in(table).len();
            if rows == 0 || rows > MAX_ROWS {
                (out.added, out.removed) = (held.added.clone(), held.removed.clone());
            }
        }
        let ids: BTreeSet<&CellId> = self.cells.keys().chain(held.cells.keys()).collect();
        for id in ids {
            let new = self.cells.get(id);
            if new == held.cells.get(id) {
                continue;
            }
            let own = out.own_text(table, id);
            match new {
                Some(text) if own.is_some_and(|own| own != *text) => {
                    out.cells.insert(id.clone(), text.clone());
                }
                Some(_) => {}
                None => {
                    out.cells.remove(id);
                }
            }
        }
        out
    }

    /// Whether everything that was entered still counts in `table`, which another table became.
    pub(crate) fn fits(&self, table: &Table) -> bool {
        let rows = self.added.iter().all(|added| {
            let like = added.like.as_deref();
            like.is_none_or(|id| table.row(id).is_some())
        });
        rows && self.cells.iter().all(|(id, text)| {
            text.trim().is_empty()
                || self.own_text(table, id).is_some()
                || (self.removed.contains(&id.row))
        })
    }

    /// `mine` and `theirs`, which both came from `base`. Where both changed the same cell, mine
    /// stays. Whether that was so anywhere.
    #[must_use]
    pub fn merged(base: &Self, mine: &Self, theirs: &Self) -> (Self, bool) {
        let mut clash = false;
        // Nothing to put together: all is as the one who did something has it.
        for (one, other) in [(mine, theirs), (theirs, mine)] {
            if other == base {
                let mut out = one.clone();
                out.gone.add(&other.gone);
                return (out, clash);
            }
        }
        let mut out = theirs.clone();
        out.gone.add(&mine.gone);
        let ids = base.cells.keys().chain(mine.cells.keys());
        for id in ids.collect::<BTreeSet<_>>() {
            let (was, my) = (base.cells.get(id), mine.cells.get(id));
            if was == my {
                continue;
            }
            let their = theirs.cells.get(id);
            clash |= their != was && their != my;
            match my {
                Some(text) => out.cells.insert(id.clone(), text.clone()),
                None => out.cells.remove(id),
            };
        }
        let had = |rows: &Self, id: &str| rows.added.iter().any(|added| added.id == id);
        for added in &mine.added {
            if !had(base, &added.id) && !had(theirs, &added.id) {
                out.added.push(added.clone());
            }
        }
        // A row goes with whoever deleted it, unless the other one wrote in it meanwhile.
        let wrote = |who: &Self, row: &str| {
            let of = |all: &Self| -> BTreeMap<CellId, String> {
                let cells = all.cells.iter().filter(|(id, _)| id.row == row);
                cells.map(|(id, text)| (id.clone(), text.clone())).collect()
            };
            of(who) != of(base)
        };
        for added in &base.added {
            let (here, there) = (had(mine, &added.id), had(theirs, &added.id));
            if here == there {
                continue;
            }
            let (keeps, by) = if here {
                (mine, &added.id)
            } else {
                (theirs, &added.id)
            };
            if wrote(keeps, by) {
                clash = true;
                if !had(&out, by) {
                    out.added.push(added.clone());
                }
                let cells = keeps.cells.iter().filter(|(id, _)| id.row == *by);
                out.cells
                    .extend(cells.map(|(id, text)| (id.clone(), text.clone())));
            } else {
                if let Some(at) = out.added.iter().position(|held| held.id == *by) {
                    out.drop_added(at);
                }
                out.cells.retain(|id, _| id.row != *by);
            }
        }
        for row in mine.removed.symmetric_difference(&theirs.removed) {
            let mine_has = mine.removed.contains(row);
            let was = base.removed.contains(row);
            // Who changed it says how it is.
            let gone = !was;
            let other = if mine_has { theirs } else { mine };
            if gone && wrote(other, row) {
                clash = true;
                out.removed.remove(row);
                let cells = other.cells.iter().filter(|(id, _)| id.row == *row);
                out.cells
                    .extend(cells.map(|(id, text)| (id.clone(), text.clone())));
            } else if gone {
                out.removed.insert(row.clone());
                out.cells.retain(|id, _| id.row != *row);
            } else {
                out.removed.remove(row);
            }
        }
        let stay: BTreeSet<&str> = out.added.iter().map(|added| added.id.as_str()).collect();
        out.added = Self::in_order(mine, theirs, &stay);
        (out, clash)
    }

    /// The rows among those that `mine` and `theirs` added which are in `stay`, so that each one
    /// finds them in the order they had. What one row was put next to can have gone meanwhile.
    fn in_order(mine: &Self, theirs: &Self, stay: &BTreeSet<&str>) -> Vec<AddedRow> {
        let mut order = theirs.added_after();
        for rows in order.values_mut() {
            rows.retain(|row| stay.contains(row.id.as_str()));
        }
        for (after, rows) in mine.added_after() {
            let there = order.entry(after).or_default();
            let mut next = 0;
            for row in rows {
                if let Some(at) = there.iter().position(|held| held.id == row.id) {
                    next = at + 1;
                } else if stay.contains(row.id.as_str()) {
                    there.insert(next, row);
                    next += 1;
                }
            }
        }
        let mut out: Vec<AddedRow> = Vec::new();
        for (first, rows) in order {
            let mut after = first.map(str::to_owned);
            for row in rows {
                let id = row.id.clone();
                out.push(AddedRow {
                    after: after.replace(id),
                    ..row.clone()
                });
            }
        }
        out
    }

    /// The added rows in order, by the author's row that they come after; the first ones by none.
    fn added_after(&self) -> BTreeMap<Option<&str>, Vec<&AddedRow>> {
        let mut out: BTreeMap<Option<&str>, Vec<&AddedRow>> = BTreeMap::new();
        for added in &self.added {
            let after = added.after.as_deref();
            let beside = out.values_mut().find_map(|rows| {
                let at = rows.iter().position(|row| Some(row.id.as_str()) == after)?;
                Some((rows, at + 1))
            });
            match beside {
                Some((rows, at)) => rows.insert(at, added),
                None => out.entry(after).or_default().insert(0, added),
            }
        }
        out
    }
}

/// How a cell of the row `new`, which is one more of `like`, is set up, and what is in it to begin
/// with.
fn like_cell(table: &Table, like: &TableRow, new: &str, column: &TableColumn) -> (Setup, String) {
    let setup = table.setup_of(like, column);
    let text = like.cells.get(&column.id).map_or("", |cell| &cell.text);
    let text = if is_formula(text) {
        for_row(text, &like.id, new)
    } else {
        String::new()
    };
    (setup, text)
}

/// How a cell of a row that is like no other is set up: open, and as its column looks.
fn free_setup(table: &Table, column: &TableColumn) -> Setup {
    Setup {
        locked: None,
        required: None,
        ..column.setup.over(table.setup)
    }
}

impl Grid {
    /// The rows of the cells from `from` to `to`, in order.
    #[must_use]
    pub fn between(&self, from: &CellId, to: &CellId) -> Vec<Vec<&GridCell>> {
        let (Some(a), Some(b)) = (self.place(from), self.place(to)) else {
            return Vec::new();
        };
        let (top, bottom) = (a.0.min(b.0), a.0.max(b.0));
        let (left, right) = (a.1.min(b.1), a.1.max(b.1));
        let rows = self.rows[top..=bottom].iter();
        rows.map(|row| row.cells[left..=right].iter().collect())
            .collect()
    }
}

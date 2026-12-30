// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Any changes of tables, in any order: the results have to be those that a plain reckoning of the
//! same changes comes to, and what is signed has to stay as it was signed.
//!
//! With `SLIDE_RANDOM_RUNS=500`, or `501-1000` for others than those, `cargo test -p arke-project
//! --test random_changes` tries many more of them.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, CellId, Change, Checklist, DateOrder, Edited, Figure,
    Grid, GridCell, Hidden, ItemIntegrity, Leaf, NumberStyle, Part, Renumber, Shape, Step, Table,
    TableEdit, TableEntries, add_table_step, clipboard_cells, clipboard_text, create_checklist,
    create_project, delete_project_tag, docs_dir, edit_table, list_checklists, load_checklist,
    rename_item, renumber_steps, replace_table, save_project_tag, scan_integrity, set_cell_tags,
    set_sign_mark, unlock_checklist, update_step,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

/// Which runs to do of what is quick with `usual` of them.
fn runs(usual: u64) -> std::ops::RangeInclusive<u64> {
    let asked = std::env::var("SLIDE_RANDOM_RUNS").unwrap_or_default();
    let (from, to) = asked.split_once('-').unwrap_or(("1", &asked));
    from.parse().unwrap_or(1)..=to.parse().unwrap_or(usual)
}

/// Numbers that look like chance and are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % limit
    }

    fn of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())].clone()
    }

    /// Two places below `limit`, the first one first.
    fn two(&mut self, limit: usize) -> (usize, usize) {
        let (a, b) = (self.below(limit), self.below(limit));
        (a.min(b), a.max(b))
    }
}

/// Which of the two tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Which {
    Loans,
    Sums,
}

/// What a formula adds up.
#[derive(Clone, Debug)]
enum Term {
    Cell(Which, CellId),
    /// All from one to another. Without ends once nothing is left of it.
    Range(Which, Option<(CellId, CellId)>),
    /// All with the tag, if the project has it.
    Tagged,
    /// How many there are with the tag.
    Count,
}

/// What is in a cell.
#[derive(Clone, Debug)]
enum What {
    Number(i32),
    Text,
    Formula(Vec<Term>),
}

/// A table as the plain reckoning has it. `Loans` has numbers in all columns but the last one of
/// `made`, where sums over its rows are; `Sums` has formulas over `Loans` in the first column, and
/// over the first column in the second.
#[derive(Clone, Debug, Default)]
struct Plain {
    rows: Vec<String>,
    columns: Vec<String>,
    cells: BTreeMap<CellId, What>,
    tagged: BTreeSet<CellId>,
}

/// A result; `None` for any sign of a fault.
type Sum = Option<f64>;

#[derive(Clone, Debug)]
struct Reckoning {
    loans: Plain,
    sums: Plain,
    /// The column of `Loans` with formulas.
    made: String,
    has_tag: bool,
}

impl Reckoning {
    fn of(&self, which: Which) -> &Plain {
        match which {
            Which::Loans => &self.loans,
            Which::Sums => &self.sums,
        }
    }

    fn of_mut(&mut self, which: Which) -> &mut Plain {
        match which {
            Which::Loans => &mut self.loans,
            Which::Sums => &mut self.sums,
        }
    }

    /// What a cell counts for in a sum, or alone.
    fn worth(&self, which: Which, cell: &CellId, alone: bool) -> Sum {
        match self.of(which).cells.get(cell) {
            None => Some(0.),
            Some(What::Number(number)) => Some(f64::from(*number) / 4.),
            // A sum passes texts by, but nothing can be added to one.
            Some(What::Text) => (!alone).then_some(0.),
            Some(What::Formula(terms)) => terms
                .iter()
                .map(|term| self.term(term))
                .try_fold(0., |sum, term| Some(sum + term?)),
        }
    }

    fn term(&self, term: &Term) -> Sum {
        match term {
            Term::Cell(which, cell) => {
                let plain = self.of(*which);
                let is_there =
                    plain.rows.contains(&cell.row) && plain.columns.contains(&cell.column);
                is_there.then(|| self.worth(*which, cell, true))?
            }
            Term::Range(which, ends) => {
                let (from, to) = ends.as_ref()?;
                let plain = self.of(*which);
                let row = |id: &str| plain.rows.iter().position(|row| row == id);
                let column = |id: &str| plain.columns.iter().position(|column| column == id);
                let rows = row(&from.row)?..=row(&to.row)?;
                let columns = column(&from.column)?..=column(&to.column)?;
                let mut sum = 0.;
                for row in &plain.rows[rows] {
                    for column in &plain.columns[columns.clone()] {
                        sum += self.worth(*which, &CellId::new(row, column), false)?;
                    }
                }
                Some(sum)
            }
            Term::Tagged => {
                let tagged = self.loans.tagged.iter().filter(|_| self.has_tag);
                let sum = tagged
                    .map(|cell| self.worth(Which::Loans, cell, false))
                    .try_fold(0., |sum, one| Some(sum + one?));
                sum.filter(|_| self.has_tag)
            }
            Term::Count => {
                let count = u32::try_from(self.loans.tagged.len()).unwrap();
                self.has_tag.then(|| f64::from(count))
            }
        }
    }

    /// Takes rows or columns out: a range that ends in one is what is left of it.
    fn delete(&mut self, which: Which, gone: &[String], are_rows: bool) {
        let plain = self.of(which);
        let lines = if are_rows {
            plain.rows.clone()
        } else {
            plain.columns.clone()
        };
        let part = |cell: &CellId| {
            if are_rows {
                cell.row.clone()
            } else {
                cell.column.clone()
            }
        };
        for plain in [&mut self.loans, &mut self.sums] {
            for what in plain.cells.values_mut() {
                let What::Formula(terms) = what else { continue };
                for term in terms {
                    let Term::Range(about, ends) = term else {
                        continue;
                    };
                    let Some((from, to)) = ends.as_mut().filter(|_| *about == which) else {
                        continue;
                    };
                    let at = |id: &str| lines.iter().position(|line| line == id).unwrap();
                    let mut left = lines[at(&part(from))..=at(&part(to))]
                        .iter()
                        .filter(|line| !gone.contains(line));
                    let Some(first) = left.next() else {
                        *ends = None;
                        continue;
                    };
                    let last = left.next_back().unwrap_or(first);
                    if are_rows {
                        (from.row, to.row) = (first.clone(), last.clone());
                    } else {
                        (from.column, to.column) = (first.clone(), last.clone());
                    }
                }
            }
        }
        let plain = self.of_mut(which);
        let lines = if are_rows {
            &mut plain.rows
        } else {
            &mut plain.columns
        };
        lines.retain(|line| !gone.contains(line));
        plain.cells.retain(|cell, _| !gone.contains(&part(cell)));
        plain.tagged.retain(|cell| !gone.contains(&part(cell)));
    }
}

/// The same tables in a project.
struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    loans: PathBuf,
    sums: PathBuf,
    tag: u64,
    plain: Reckoning,
    /// What `Sums` was signed with.
    signed: Option<Vec<Vec<String>>>,
    /// What was done, to tell when it goes wrong.
    done: String,
}

fn step(path: &Path) -> Step {
    let list = load_checklist(path).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps
        .find(|step| step.answer_type == AnswerType::Table)
        .unwrap()
        .clone()
}

/// The ids of the rows and columns as they are in the file.
fn lines(path: &Path) -> (Vec<String>, Vec<String>) {
    let table = step(path).table.unwrap();
    let rows = table.rows.into_iter().map(|row| row.id).collect();
    let columns = table.columns.into_iter().map(|column| column.id).collect();
    (rows, columns)
}

fn letter(column: usize) -> char {
    char::from(b'A' + u8::try_from(column).unwrap())
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = create_project(dir.path(), "Client", &me()).unwrap().root;
        let list = |title: &str, code: &str, columns| {
            let path = create_checklist(&root, &docs_dir(&root), title, &me()).unwrap();
            let made = add_table_step(&path, None, columns, 6, &me()).unwrap();
            let step = made.groups.last().unwrap().steps.last().unwrap();
            update_step(&path, &step.id, code, "Work", step.answer_type, &me()).unwrap();
            path
        };
        let (loans, sums) = (list("Loans", "LOA", 5), list("Sums", "SUM", 2));
        let state = save_project_tag(&root, &me(), None, "Cash", "", 0).unwrap();
        let plain = |path: &Path| {
            let (rows, columns) = lines(path);
            Plain {
                rows,
                columns,
                ..Plain::default()
            }
        };
        let plain = Reckoning {
            made: lines(&loans).1[4].clone(),
            loans: plain(&loans),
            sums: plain(&sums),
            has_tag: true,
        };
        Self {
            tag: state.tags.last().unwrap().id,
            _dir: dir,
            root,
            loans,
            sums,
            plain,
            signed: None,
            done: String::new(),
        }
    }

    fn path(&self, which: Which) -> &Path {
        match which {
            Which::Loans => &self.loans,
            Which::Sums => &self.sums,
        }
    }

    fn lists(&self) -> Vec<Checklist> {
        let lists = list_checklists(&self.root).into_iter();
        lists.map(|(_, list)| list).collect()
    }

    fn book(lists: &[Checklist]) -> Book {
        Book::of_lists(lists).with_tag_names([])
    }

    /// The name of a cell, as `Sums` or `Loans` calls it.
    fn name(&self, from: Which, which: Which, cell: &CellId) -> String {
        let plain = self.plain.of(which);
        let row = plain.rows.iter().position(|row| *row == cell.row).unwrap();
        let mut columns = plain.columns.iter();
        let column = columns.position(|column| *column == cell.column).unwrap();
        let sheet = match which {
            _ if which == from => "",
            Which::Loans => "LOA!",
            Which::Sums => "SUM!",
        };
        format!("{sheet}{}{}", letter(column), row + 1)
    }

    fn typed(&self, which: Which, terms: &[Term]) -> String {
        let one = |term: &Term| match term {
            Term::Cell(at, cell) => self.name(which, *at, cell),
            Term::Range(at, ends) => {
                let (from, to) = ends.as_ref().unwrap();
                let to = self.name(which, *at, to);
                let to = to.rsplit('!').next().unwrap();
                format!("SUM({}:{to})", self.name(which, *at, from))
            }
            Term::Tagged => "SUMTAG(\"Cash\")".into(),
            Term::Count => "COUNTTAG(\"Cash\")".into(),
        };
        let terms: Vec<String> = terms.iter().map(one).collect();
        format!("={}", terms.join("+"))
    }

    fn edit(&self, which: Which, edit: TableEdit) -> Edited {
        let path = self.path(which);
        edit_table(path, &step(path).id, &[edit], &me()).unwrap()
    }

    fn put(&mut self, which: Which, cell: CellId, what: What) {
        let text = match &what {
            What::Number(number) => (f64::from(*number) / 4.).to_string(),
            What::Text => "many".into(),
            What::Formula(terms) => self.typed(which, terms),
        };
        let place = self.name(Which::Loans, which, &cell);
        let _ = writeln!(self.done, "{which:?}: {place} gets {text}");
        let stored = if text.starts_with('=') {
            let lists = self.lists();
            let state = arke_project::load_project(&self.root).unwrap().state;
            let book = Book::of_lists(&lists).with_tags(&state.tags);
            let style = NumberStyle::default();
            let id = step(self.path(which)).id;
            let stored = book.read(&id, &cell, &text, &style).unwrap();
            // Shown for editing it is what was typed.
            let again = book.typed(&id, &cell, &stored, &style);
            assert_eq!(again.replace('\'', ""), text);
            stored
        } else {
            text
        };
        self.edit(which, TableEdit::Write(vec![(cell.clone(), stored)]));
        self.plain.of_mut(which).cells.insert(cell, what);
    }

    /// A cell of `Loans` that is for a number.
    fn number_cell(&self, dice: &mut Dice) -> CellId {
        let plain = &self.plain.loans;
        let columns = plain.columns.iter();
        let columns: Vec<&String> = columns
            .filter(|column| **column != self.plain.made)
            .collect();
        CellId::new(&dice.of(&plain.rows), dice.of(&columns).as_str())
    }

    /// A range of `Loans` without the column of formulas: those take from such ranges themselves.
    fn numbers(&self, dice: &mut Dice) -> Term {
        let plain = &self.plain.loans;
        let made = plain.columns.iter().position(|id| *id == self.plain.made);
        let sides = match made {
            Some(at) => vec![(0, at), (at + 1, plain.columns.len())],
            None => vec![(0, plain.columns.len())],
        };
        let sides: Vec<_> = sides.into_iter().filter(|(from, to)| from < to).collect();
        let (from, to) = dice.of(&sides);
        let (left, right) = dice.two(to - from);
        let (top, bottom) = dice.two(plain.rows.len());
        let cell = |row: usize, column: usize| {
            CellId::new(&plain.rows[row], &plain.columns[from + column])
        };
        Term::Range(Which::Loans, Some((cell(top, left), cell(bottom, right))))
    }

    /// A range over any of the columns that are there.
    fn any_range(&self, dice: &mut Dice, which: Which, columns: usize) -> Term {
        let plain = self.plain.of(which);
        let (left, right) = dice.two(columns);
        let (top, bottom) = dice.two(plain.rows.len());
        let cell =
            |row: usize, column: usize| CellId::new(&plain.rows[row], &plain.columns[column]);
        Term::Range(which, Some((cell(top, left), cell(bottom, right))))
    }

    fn write(&mut self, dice: &mut Dice) {
        let is_signed = self.signed.is_some();
        match dice.below(if is_signed { 3 } else { 6 }) {
            0 | 1 => {
                let cell = self.number_cell(dice);
                let what = match dice.below(8) {
                    0 => What::Text,
                    _ => What::Number(i32::try_from(dice.below(4000)).unwrap() - 2000),
                };
                self.put(Which::Loans, cell, what);
            }
            2 if self.plain.loans.columns.contains(&self.plain.made) => {
                let row = dice.of(&self.plain.loans.rows);
                let terms = (0..=dice.below(2)).map(|_| self.numbers(dice)).collect();
                let cell = CellId::new(&row, &self.plain.made);
                self.put(Which::Loans, cell, What::Formula(terms));
            }
            2 => {}
            3 | 4 => {
                let loans = &self.plain.loans;
                let terms = (0..=dice.below(3)).map(|_| match dice.below(6) {
                    0 => {
                        let row = dice.of(&loans.rows);
                        Term::Cell(Which::Loans, CellId::new(&row, &dice.of(&loans.columns)))
                    }
                    1 if self.plain.has_tag => Term::Tagged,
                    2 if self.plain.has_tag => Term::Count,
                    _ => self.any_range(dice, Which::Loans, loans.columns.len()),
                });
                let what = What::Formula(terms.collect());
                let sums = &self.plain.sums;
                let cell = CellId::new(&dice.of(&sums.rows), &sums.columns[0]);
                self.put(Which::Sums, cell, what);
            }
            _ => {
                let terms = vec![self.any_range(dice, Which::Sums, 1), self.numbers(dice)];
                let sums = &self.plain.sums;
                let cell = CellId::new(&dice.of(&sums.rows), &sums.columns[1]);
                self.put(Which::Sums, cell, What::Formula(terms));
            }
        }
    }

    fn insert(&mut self, dice: &mut Dice) {
        let which = if self.signed.is_none() && dice.below(3) == 0 {
            Which::Sums
        } else {
            Which::Loans
        };
        let rows = which == Which::Sums || dice.below(2) == 0;
        let after = dice.below(2) == 0;
        let plain = self.plain.of(which);
        let held = if rows { &plain.rows } else { &plain.columns };
        if held.len() > 12 {
            return;
        }
        let at = dice.below(held.len());
        let beside = held[at].clone();
        let what = if rows { "row" } else { "column" };
        let side = if after { "after" } else { "before" };
        let _ = writeln!(self.done, "{which:?}: a {what} {side} number {}", at + 1);
        self.edit(
            which,
            if rows {
                TableEdit::InsertRow { beside, after }
            } else {
                TableEdit::InsertColumn { beside, after }
            },
        );
        let (now_rows, now_columns) = lines(self.path(which));
        let new = if rows { &now_rows } else { &now_columns }[at + usize::from(after)].clone();
        let plain = self.plain.of_mut(which);
        let held = if rows {
            &mut plain.rows
        } else {
            &mut plain.columns
        };
        held.insert(at + usize::from(after), new);
        assert_eq!((&plain.rows, &plain.columns), (&now_rows, &now_columns));
    }

    /// Deletes some rows or columns, and sometimes takes that back.
    fn delete(&mut self, dice: &mut Dice) {
        let which = if self.signed.is_none() && dice.below(4) == 0 {
            Which::Sums
        } else {
            Which::Loans
        };
        let rows = which == Which::Sums || dice.below(3) > 0;
        let plain = self.plain.of(which);
        let held = if rows { &plain.rows } else { &plain.columns };
        // Numbers have to go somewhere.
        let most = held.len().saturating_sub(3).min(3);
        if most == 0 {
            return;
        }
        let gone: BTreeSet<usize> = (0..=dice.below(most))
            .map(|_| dice.below(held.len()))
            .collect();
        let gone: Vec<String> = gone.into_iter().map(|at| held[at].clone()).collect();
        let places: Vec<usize> = held
            .iter()
            .enumerate()
            .filter_map(|(at, line)| gone.contains(line).then_some(at + 1))
            .collect();
        let what = if rows { "rows" } else { "columns" };
        let _ = writeln!(self.done, "{which:?}: {what} {places:?} go");
        let was = self.plain.clone();
        let edited = self.edit(
            which,
            if rows {
                TableEdit::DeleteRows(gone.clone())
            } else {
                TableEdit::DeleteColumns(gone.clone())
            },
        );
        self.plain.delete(which, &gone, rows);
        if dice.below(3) == 0 {
            self.compare();
            let _ = writeln!(self.done, "and come back");
            let path = self.path(which);
            let id = step(path).id;
            let now = edited.list.step(&id).unwrap().table.clone().unwrap();
            replace_table(path, &id, [&now, &edited.was], &edited.moved, &me()).unwrap();
            self.plain = was;
        }
    }

    /// Something that is no change of what is in the tables.
    fn rename(&mut self, dice: &mut Dice, turn: usize) {
        if dice.below(2) == 0 {
            let _ = writeln!(self.done, "Loans gets another name");
            let name = format!("Loans {turn}");
            self.loans = rename_item(&self.root, &self.loans, &name, &me()).unwrap();
        } else if self.signed.is_none() {
            let _ = writeln!(self.done, "Sums gets other codes, and its code back");
            let was = step(&self.sums).code;
            renumber_steps(&self.sums, "NEW", Renumber::All, &me()).unwrap();
            self.compare();
            let step = step(&self.sums);
            update_step(&self.sums, &step.id, &was, "Work", step.answer_type, &me()).unwrap();
        }
    }

    fn sign(&mut self) {
        if self.signed.is_some() {
            let _ = writeln!(self.done, "Sums is unlocked");
            unlock_checklist(&self.sums, "", &me()).unwrap();
            self.signed = None;
        } else {
            let _ = writeln!(self.done, "Sums is signed");
            // An unlocked one still has the sign-off that it had.
            for on in [false, true] {
                set_sign_mark(&self.root, &self.sums, &me(), "preparer", on).unwrap();
            }
            self.signed = Some(self.shown(Which::Sums));
        }
    }

    fn tag(&mut self, dice: &mut Dice) {
        if !self.plain.has_tag {
            return;
        }
        if dice.below(12) == 0 {
            let _ = writeln!(self.done, "the tag is deleted");
            delete_project_tag(&self.root, self.tag, &me()).unwrap();
            self.plain.has_tag = false;
            self.plain.loans.tagged.clear();
            return;
        }
        let cell = self.number_cell(dice);
        let has = self.plain.loans.tagged.contains(&cell);
        let place = self.name(Which::Loans, Which::Loans, &cell);
        let _ = writeln!(self.done, "{place} has the tag: {}", !has);
        let tags = if has { vec![] } else { vec![self.tag] };
        let id = step(&self.loans).id;
        set_cell_tags(
            &self.loans,
            &id,
            std::slice::from_ref(&cell),
            &tags,
            None,
            &me(),
        )
        .unwrap();
        if has {
            self.plain.loans.tagged.remove(&cell);
        } else {
            self.plain.loans.tagged.insert(cell);
        }
    }

    fn grid(&self, which: Which) -> arke_project::Grid {
        let lists = self.lists();
        let step = step(self.path(which));
        let results = Self::book(&lists).work_out(&[&step.id], &Hidden::default());
        let mut grid = step.grid(step.answer.value.as_ref()).unwrap();
        results.put_in(&step.id, &mut grid);
        grid
    }

    /// Everything in a table as people see it.
    fn shown(&self, which: Which) -> Vec<Vec<String>> {
        let style = NumberStyle::default();
        let rows = self.grid(which).rows.into_iter();
        rows.map(|row| {
            let cells = row.cells.iter();
            cells.map(|cell| cell.figure.shown(None, &style)).collect()
        })
        .collect()
    }

    fn compare(&self) {
        let done = &self.done;
        for which in [Which::Loans, Which::Sums] {
            if which == Which::Sums
                && let Some(signed) = &self.signed
            {
                assert_eq!(&self.shown(which), signed, "signed, after:\n{done}");
                let marks = scan_integrity(&self.root);
                let mut marks = marks.iter().filter(|(key, _)| key.contains("Sums"));
                assert!(
                    marks.any(|(_, mark)| matches!(mark, ItemIntegrity::Signed(_))),
                    "no longer signed, after:\n{done}"
                );
                continue;
            }
            let grid = self.grid(which);
            let plain = self.plain.of(which);
            assert_eq!(grid.rows.len(), plain.rows.len(), "after:\n{done}");
            for cell in grid.rows.iter().flat_map(|row| &row.cells) {
                let want = match plain.cells.get(&cell.id) {
                    Some(What::Text) => {
                        assert_eq!(cell.figure, Figure::Text("many".into()), "after:\n{done}");
                        continue;
                    }
                    _ => self.plain.worth(which, &cell.id, true),
                };
                let is = match &cell.figure {
                    Figure::Number(number, _) => Some(*number),
                    Figure::Empty => Some(0.),
                    Figure::Fault(_) | Figure::Text(_) => None,
                };
                let same = match (is, want) {
                    (Some(is), Some(want)) => (is - want).abs() < 1e-6,
                    (None, None) => true,
                    _ => false,
                };
                let place = self.name(Which::Loans, which, &cell.id);
                assert!(
                    same,
                    "{place} is {:?} and should be {want:?}, with {:?} in it, after:\n{done}",
                    cell.figure,
                    plain.cells.get(&cell.id)
                );
            }
        }
    }
}

#[test]
fn random_changes_of_tables_come_to_what_a_plain_reckoning_does() {
    for seed in runs(2) {
        let mut dice = Dice(seed);
        let mut world = World::new();
        let _ = writeln!(world.done, "seed {seed}");
        for _ in 0..12 {
            world.write(&mut dice);
        }
        for turn in 0..40 {
            match dice.below(16) {
                0..=5 => world.write(&mut dice),
                6..=8 => world.insert(&mut dice),
                9..=11 => world.delete(&mut dice),
                12 => world.rename(&mut dice, turn),
                13 => world.sign(),
                _ => world.tag(&mut dice),
            }
            world.compare();
        }
    }
}

/// A title, three rows to fill in, and a total over them; the third column has twice the second.
fn ledger() -> Table {
    let mut table = Table::new(3, 5);
    let cell =
        |row: usize, column: usize| CellId::new(&table.rows[row].id, &table.columns[column].id);
    let link = |from: (usize, usize), to: (usize, usize)| {
        let name = |(row, column)| String::from(cell(row, column));
        format!("=SUM(\u{27e6}{}:{}\u{27e7})", name(from), name(to))
    };
    let mut texts = vec![
        (cell(0, 0), "Item".to_owned()),
        (cell(4, 0), "Total".to_owned()),
        (cell(4, 1), link((1, 1), (3, 1))),
        (cell(4, 2), link((1, 2), (3, 2))),
    ];
    for row in 1..4 {
        let amount = String::from(cell(row, 1));
        texts.push((cell(row, 2), format!("=\u{27e6}{amount}\u{27e7}*2")));
    }
    let titles = [Part::Row(cell(0, 0).row), Part::Row(cell(4, 0).row)];
    table.edit(&TableEdit::Write(texts)).unwrap();
    for part in titles {
        table
            .edit(&TableEdit::Set(part, Change::Locked(true)))
            .unwrap();
    }
    table
}

/// A checklist with these tables, each with its id and code.
fn list_of(tables: &[(&str, &str, &Table)]) -> Checklist {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let path = create_checklist(&root, &docs_dir(&root), "Tables", &me()).unwrap();
    let mut list = add_table_step(&path, None, 1, 1, &me()).unwrap();
    let group = list.groups.last_mut().unwrap();
    let step = group.steps.pop().unwrap();
    group.steps = tables
        .iter()
        .map(|(id, code, table)| {
            let mut step = step.clone();
            (step.id, step.code) = ((*id).into(), (*code).into());
            step.table = Some((*table).clone());
            step
        })
        .collect();
    list
}

fn worked_out(ledger: &Ledger, entries: &TableEntries) -> Grid {
    let answer = AnswerValue::Table(entries.clone());
    let list = &ledger.list;
    let leaf = Leaf {
        list,
        step: list.step("ledger").unwrap(),
        value: Some(&answer),
    };
    let results = Book::new([leaf]).work_out(&["ledger"], &Hidden::default());
    let mut grid = ledger.table.grid(Some(entries));
    results.put_in("ledger", &mut grid);
    grid
}

/// The table of [`ledger`], and a checklist with it.
struct Ledger {
    table: Table,
    list: Checklist,
}

/// The total has to be that of the rows that are there, whoever added them and wherever.
fn check_total(ledger: &Ledger, entries: &TableEntries, done: &str) {
    let grid = worked_out(ledger, entries);
    let number = |cell: &GridCell| match cell.figure {
        Figure::Number(number, _) => number,
        Figure::Empty => 0.,
        _ => panic!("{cell:?}, after:\n{done}"),
    };
    for (column, times) in [(1, 1.), (2, 2.)] {
        let rows = grid.rows.iter().filter(|row| row.repeats);
        let sum: f64 = rows.map(|row| number(&row.cells[1]) * times).sum();
        let total = number(&grid.rows.last().unwrap().cells[column]);
        assert!(
            (total - sum).abs() < 1e-6,
            "{total} instead of {sum}, after:\n{done}\n{grid:#?}"
        );
    }
}

/// Fills in, adds or deletes something, as a user does.
fn fill_in(dice: &mut Dice, table: &Table, entries: &mut TableEntries, done: &mut String) {
    let grid = table.grid(Some(entries));
    let open: Vec<(usize, String)> = grid
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.repeats)
        .map(|(at, row)| (at + 1, row.id.clone()))
        .collect();
    if open.is_empty() {
        return;
    }
    let (at, row) = dice.of(&open);
    match dice.below(8) {
        0 | 1 => {
            let below = dice.below(2) == 0;
            entries.add_row(table, &row, below).unwrap();
            let _ = writeln!(done, "a row next to {at}, below: {below}");
        }
        2 => {
            assert_eq!(entries.delete_rows(table, &[row]), 1);
            let _ = writeln!(done, "row {at} goes");
        }
        _ => {
            let amount = dice.below(900).to_string();
            let _ = writeln!(done, "row {at} gets {amount}");
            let cell = CellId::new(&row, &table.columns[1].id);
            assert!(entries.write(table, &cell, &amount), "after:\n{done}");
        }
    }
}

#[test]
fn random_work_of_two_people_is_put_together_without_a_loss() {
    let table = ledger();
    let list = list_of(&[("ledger", "LED", &table)]);
    let ledger = Ledger { table, list };
    let table = &ledger.table;
    for seed in runs(30) {
        let mut dice = Dice(seed);
        let mut base = TableEntries::default();
        for round in 0..6 {
            let mut done = format!("seed {seed}, round {round}, one:\n");
            let (mut mine, mut theirs) = (base.clone(), base.clone());
            for _ in 0..dice.below(6) {
                fill_in(&mut dice, table, &mut mine, &mut done);
                check_total(&ledger, &mine, &done);
            }
            done.push_str("the other:\n");
            for _ in 0..dice.below(6) {
                fill_in(&mut dice, table, &mut theirs, &mut done);
                check_total(&ledger, &theirs, &done);
            }
            let (both, clash) = TableEntries::merged(&base, &mine, &theirs);
            let _ = writeln!(done, "together, at odds: {clash}");
            check_total(&ledger, &both, &done);
            check_merged(table, [&base, &mine, &theirs, &both], clash, &done);
            assert_eq!(TableEntries::merged(&base, &mine, &base).0, mine, "{done}");
            assert_eq!(
                TableEntries::merged(&base, &base, &theirs),
                (theirs, false),
                "{done}"
            );
            base = both;
        }
    }
}

/// Whether what two people did is all in what came of it.
fn check_merged(table: &Table, four: [&TableEntries; 4], clash: bool, done: &str) {
    let rows = |entries: &TableEntries| -> Vec<String> {
        let rows = table.grid(Some(entries)).rows.into_iter();
        rows.map(|row| row.id).collect()
    };
    let [base, mine, theirs, _] = four;
    let [was, my, their, now] = four.map(rows);
    let wrote = |entries: &TableEntries, row: &str| {
        let of = |entries: &TableEntries| -> Vec<(CellId, String)> {
            let cells = entries.cells.iter().filter(|(cell, _)| cell.row == row);
            cells
                .map(|(cell, text)| (cell.clone(), text.clone()))
                .collect()
        };
        of(entries) != of(base)
    };
    let mut odds = false;
    for row in was.iter().chain(&my).chain(&their) {
        let deleted = |rows: &[String]| was.contains(row) && !rows.contains(row);
        // Who deleted a row in which the other one wrote meanwhile does not take that along.
        let saved = (deleted(&my) && wrote(theirs, row) && !deleted(&their))
            || (deleted(&their) && wrote(mine, row) && !deleted(&my));
        let stays = saved || !(deleted(&my) || deleted(&their));
        odds |= saved;
        assert_eq!(now.contains(row), stays, "row {row}, after:\n{done}");
        for column in table.columns.iter().filter(|_| stays) {
            let cell = CellId::new(row, &column.id);
            let [a, b, c, is] = four.map(|entries| entries.cells.get(&cell));
            let want = if saved && deleted(&my) {
                c
            } else if saved || b != a {
                odds |= !saved && c != a && c != b;
                b
            } else {
                c
            };
            assert_eq!(is, want, "{cell:?}, after:\n{done}");
        }
    }
    assert_eq!(clash, odds, "after:\n{done}");
    // Each one finds the rows in the order they had.
    for one in [&my, &their] {
        let left: Vec<&String> = one.iter().filter(|row| now.contains(row)).collect();
        let is: Vec<&String> = now.iter().filter(|row| one.contains(row)).collect();
        assert_eq!(is, left, "after:\n{done}");
    }
}

/// Ways of writing numbers and dates.
const STYLES: [NumberStyle; 4] = [
    NumberStyle {
        decimal: '.',
        group: ',',
        order: DateOrder::MonthDayYear,
        date: '/',
    },
    NumberStyle {
        decimal: ',',
        group: '.',
        order: DateOrder::DayMonthYear,
        date: '/',
    },
    NumberStyle {
        decimal: ',',
        group: '\u{a0}',
        order: DateOrder::DayMonthYear,
        date: '.',
    },
    NumberStyle {
        decimal: '.',
        group: '\'',
        order: DateOrder::YearMonthDay,
        date: '-',
    },
];

const SHAPES: [Option<Shape>; 6] = [
    None,
    Some(Shape::General),
    Some(Shape::Number(2)),
    Some(Shape::Percent(1)),
    Some(Shape::Date),
    Some(Shape::Text),
];

/// Opening a cell and leaving it again changes nothing, whatever is in it.
#[test]
fn random_entries_stay_when_a_cell_is_opened_and_left() {
    let letters: Vec<char> = "0123456789012345.,-%/ '=e+aΩ€()\u{a0}\"".chars().collect();
    let mut dice = Dice(*runs(1).end());
    for _ in 0..40_000 {
        let typed: String = (0..=dice.below(12)).map(|_| dice.of(&letters)).collect();
        for style in STYLES {
            let shape = dice.of(&SHAPES);
            let stored = style.stored(&typed, shape);
            if stored.starts_with('=') {
                continue;
            }
            let shown = style.typed(&stored);
            let again = style.stored(&shown, shape);
            assert_eq!(
                Figure::read(&again),
                Figure::read(&stored),
                "{typed:?} is stored as {stored:?} and opened as {shown:?}, {shape:?}, {style:?}"
            );
        }
    }
}

/// A number is the same one for people who write numbers in other ways.
#[test]
fn random_numbers_are_read_as_they_are_shown() {
    let mut dice = Dice(*runs(1).end());
    for _ in 0..20_000 {
        let decimals = dice.below(5);
        let most = dice.of(&[10, 1000, 100_000, 100_000_000]);
        let whole = u32::try_from(dice.below(most)).unwrap();
        let power = i32::try_from(decimals).unwrap();
        let sign = if dice.below(2) == 0 { 1. } else { -1. };
        let number = sign * f64::from(whole) / 10_f64.powi(power);
        let shapes = [
            Shape::General,
            Shape::Number(u8::try_from(decimals).unwrap()),
            Shape::Percent(u8::try_from(decimals).unwrap()),
        ];
        for style in STYLES {
            for shape in shapes {
                let shown = style.number(number, shape);
                let stored = style.stored(&shown, None);
                let Figure::Number(is, _) = Figure::read(&stored) else {
                    panic!("{number} is shown as {shown:?} and read as {stored:?}, {style:?}");
                };
                assert!(
                    (is - number).abs() < 1e-7,
                    "{number} is shown as {shown:?} and read as {is}, {style:?}"
                );
            }
        }
    }
}

#[test]
fn random_cells_come_back_from_the_clipboard() {
    let letters: Vec<char> = "ab \"\"\"\t\n,;'=Ω".chars().collect();
    let mut dice = Dice(*runs(1).end());
    for _ in 0..40_000 {
        let columns = 1 + dice.below(3);
        let mut rows: Vec<Vec<String>> = Vec::new();
        for _ in 0..=dice.below(3) {
            let mut text = || (0..dice.below(6)).map(|_| dice.of(&letters)).collect();
            rows.push((0..columns).map(|_| text()).collect());
        }
        // An empty last line is how a spreadsheet ends a text.
        if rows.len() > 1 && rows.last().unwrap().iter().all(String::is_empty) {
            continue;
        }
        let text = clipboard_text(&rows);
        assert_eq!(clipboard_cells(&text), rows, "{text:?}");
    }
}

/// A formula that is opened and left stays what it is, for each way of writing numbers and with any
/// code of the step it takes from.
#[test]
fn random_formulas_stay_when_a_cell_is_opened_and_left() {
    let table = ledger();
    let (row, column) = (&table.rows[2].id, &table.columns[1].id);
    let home = CellId::new(row, column);
    let beside = CellId::new(&table.rows[1].id, &table.columns[2].id);
    for code in [
        "LOA", "A 1", "it's", "Ω-1.2", "12", "B2", "x!y", "R\"1", "SUM", "TRUE",
    ] {
        let other = Table::new(4, 6);
        let list = list_of(&[("home", "HERE", &table), ("other", code, &other)]);
        let book = Book::of_lists([&list]).with_tag_names([(3, "Cash \"net\"")]);
        let name = format!("'{}'", code.replace('\'', "''"));
        let mut dice = Dice(*runs(1).end());
        for _ in runs(25) {
            let style = dice.of(&STYLES);
            let typed = format!("={}", formula(&mut dice, &style, &name, 0));
            let stored = book
                .read("home", &home, &typed, &style)
                .unwrap_or_else(|error| panic!("{typed}: {error:?}, {style:?}"));
            let shown = book.typed("home", &home, &stored, &style);
            let again = book.read("home", &home, &shown, &style);
            // A range that was typed from right to left is not any more. It has to be the same one
            // also where the formula is copied to.
            let copied = |formula: &String| {
                let text = book.copied("home", formula, &home, &beside);
                book.typed("home", &beside, &text, &style).replace('$', "")
            };
            assert_eq!(
                again.as_ref().map(copied),
                Ok(copied(&stored)),
                "{typed} is opened as {shown}, {style:?}"
            );
            let stored = again.unwrap();
            // And for someone else.
            let theirs = dice.of(&STYLES);
            let shown = book.typed("home", &home, &stored, &theirs);
            let again = book.read("home", &home, &shown, &theirs);
            assert_eq!(again, Ok(stored), "{typed} is shown as {shown}, {theirs:?}");
        }
    }
}

/// A formula that means something, as it is typed.
fn formula(dice: &mut Dice, style: &NumberStyle, name: &str, deep: usize) -> String {
    let between = if style.decimal == ',' { ';' } else { ',' };
    let place = |dice: &mut Dice| {
        let mark = |dice: &mut Dice| if dice.below(4) == 0 { "$" } else { "" };
        let (left, top) = (mark(dice), mark(dice));
        format!("{left}{}{top}{}", letter(dice.below(3)), dice.below(5) + 1)
    };
    if deep > 2 {
        return "1".into();
    }
    let part = |dice: &mut Dice| formula(dice, style, name, deep + 1);
    match dice.below(10) {
        0 => format!("{}{}5", dice.below(100), style.decimal),
        1 => format!("{name}!{}", place(dice)),
        2 => format!("SUM({name}!{}:{})", place(dice), place(dice)),
        3 => format!("({}-{})", part(dice), part(dice)),
        4 => format!("{}*{}%", part(dice), dice.below(40)),
        5 => format!(
            "IF({}>{}{between}{}{between}\"no, 1.5; or \"\"x\"\"\")",
            part(dice),
            part(dice),
            part(dice)
        ),
        6 => format!("ROUND({}{between}2)", part(dice)),
        7 => "SUMTAG(\"Cash \"\"net\"\"\")".into(),
        8 => format!("MAX({}{between}{})", part(dice), part(dice)),
        _ => format!("-{}", part(dice)),
    }
}

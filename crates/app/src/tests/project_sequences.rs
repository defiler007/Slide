// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Work in a project's window in any order, with a colleague who works in the same checklists:
//! after each thing done, the tables show what is in the files, and the totals are right.

use std::fmt::Write as _;

use arke_project::{
    AnswerValue, Book, CellId, Grid, NumberStyle, Step, StepPatch, TableEdit, TableEntries,
    clipboard_cells,
};

use super::project_library::{open_row, right_click};
use super::project_tables::{Sheet, loans};
use super::projects::{
    drawn, let_refresh, open_sign_menu, press_drawn, project_actor, wait_for, wait_for_row,
};
use super::*;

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
}

/// A checklist whose first step has a table.
struct Paper {
    path: PathBuf,
    step: String,
    /// Its row in the tree.
    row: &'static str,
}

impl Paper {
    fn now(&self) -> Step {
        let list = arke_project::load_checklist(&self.path).unwrap();
        list.step(&self.step).unwrap().clone()
    }

    fn entries(&self) -> TableEntries {
        match self.now().answer.value {
            Some(AnswerValue::Table(entries)) => entries,
            _ => TableEntries::default(),
        }
    }

    /// The table as someone finds it who opens the project now.
    fn grid(&self, root: &Path) -> Grid {
        let lists = arke_project::list_checklists(root);
        let lists: Vec<_> = lists.into_iter().map(|(_, list)| list).collect();
        let step = lists.iter().find_map(|list| list.step(&self.step)).unwrap();
        let mut grid = step.grid(step.answer.value.as_ref()).unwrap();
        let hidden = arke_project::Hidden::default();
        let results = Book::of_lists(&lists).work_out(&[&self.step], &hidden);
        results.put_in(&self.step, &mut grid);
        grid
    }

    fn texts(&self, root: &Path) -> Vec<Vec<String>> {
        let style = NumberStyle::default();
        let rows = self.grid(root).rows.into_iter();
        rows.map(|row| {
            let cells = row.cells.iter();
            let shown = cells.map(|cell| cell.figure.shown(cell.setup.shape, &style));
            shown.collect()
        })
        .collect()
    }

    fn at(&self, cell: &CellId) -> &'static str {
        drawn(format!("cell-{}-{}.{}", self.step, cell.row, cell.column))
    }
}

struct Desk<'a> {
    cx: &'a mut VisualTestContext,
    root: PathBuf,
    loans: Paper,
    sums: Paper,
    /// Whether `sums` is the one that is open.
    sums_open: bool,
    /// What `sums` was signed with.
    signed: Option<Vec<Vec<String>>>,
    tag: Option<u64>,
    done: String,
}

impl Desk<'_> {
    fn open(&self) -> &Paper {
        if self.sums_open {
            &self.sums
        } else {
            &self.loans
        }
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    /// All of the open table as it is on the screen, by copying it.
    fn screen(&mut self, grid: &Grid) -> Option<Vec<Vec<String>>> {
        let at = self.open().at(&grid.rows[0].cells[0].id);
        let at = self.cx.debug_bounds(at)?.center();
        self.cx.simulate_click(at, gpui::Modifiers::none());
        for _ in 1..grid.columns.len() {
            self.keys("shift-right");
        }
        for _ in 1..grid.rows.len() {
            self.keys("shift-down");
        }
        self.keys("ctrl-c");
        let item = self.cx.update(|_, cx| cx.read_from_clipboard());
        Some(clipboard_cells(&item?.text()?))
    }

    /// Waits until the screen shows what is in the files, and reckons the totals.
    fn compare(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let grid = self.open().grid(&self.root);
            let mut screen = self.screen(&grid);
            let files = self.open().texts(&self.root);
            let mut cells = grid.rows.iter().flat_map(|row| &row.cells);
            let is_drawn = cells.all(|cell| {
                let at = self.open().at(&cell.id);
                self.cx.debug_bounds(at).is_some()
            });
            // An empty row at the end does not count among copied ones.
            if let (Some(rows), true) = (&mut screen, is_drawn) {
                let empty = vec![String::new(); grid.columns.len()];
                let last = files.last().filter(|last| **last == empty);
                if last.is_some() && rows.len() + 1 == files.len() {
                    rows.push(empty);
                }
            }
            if screen.as_ref() == Some(&files) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the screen has {screen:?}, the files {files:?}, after:\n{}",
                self.done
            );
            self.cx.executor().advance_clock(Duration::from_millis(400));
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        let sums = self.sums.texts(&self.root);
        if let Some(signed) = &self.signed {
            assert_eq!(&sums, signed, "signed, after:\n{}", self.done);
            return;
        }
        let rows = self.loans.texts(&self.root);
        let total: u32 = rows
            .iter()
            .filter_map(|row| row[0].parse::<u32>().ok())
            .sum();
        let shown = sums[1][1].replace(',', "");
        assert_eq!(shown, format!("{total}.00"), "after:\n{}", self.done);
        let tagged = if self.tag.is_some() { "1.00" } else { "#REF!" };
        assert_eq!(sums[2][1], tagged, "after:\n{}", self.done);
    }

    fn turn_to(&mut self, sums: bool) {
        let paper = if sums { &self.sums } else { &self.loans };
        let _ = writeln!(self.done, "{} is opened", paper.row);
        let first = paper.at(&paper.grid(&self.root).rows[0].cells[0].id);
        open_row(self.cx, paper.row);
        wait_for_row(self.cx, first);
        self.sums_open = sums;
    }

    /// Types a number where a user may.
    fn type_number(&mut self, dice: &mut Dice) {
        let grid = self.open().grid(&self.root);
        let cell = if self.sums_open {
            grid.rows[3].cells[1].id.clone()
        } else {
            grid.rows[dice.below(grid.rows.len())].cells[0].id.clone()
        };
        let number = dice.below(900).to_string();
        let _ = writeln!(self.done, "{number} is typed in {cell:?}");
        press_drawn(self.cx, self.open().at(&cell).into());
        self.cx.simulate_input(&number);
        self.keys("enter");
        if self.sums_open && self.signed.is_some() {
            let_refresh(self.cx);
            return;
        }
        let paper = if self.sums_open {
            &self.sums
        } else {
            &self.loans
        };
        wait_for(self.cx, &format!("{number}, after:\n{}", self.done), || {
            let step = paper.now();
            let grid = step.grid(step.answer.value.as_ref()).unwrap();
            let mut cells = grid.rows.iter().flat_map(|row| &row.cells);
            cells.any(|held| held.id == cell && held.text == number)
        });
    }

    fn add_or_delete_row(&mut self, dice: &mut Dice) {
        if self.sums_open {
            self.turn_to(false);
        }
        let grid = self.loans.grid(&self.root);
        let rows = grid.rows.len();
        let more = rows < 3 || dice.below(2) == 0;
        if more {
            let _ = writeln!(self.done, "a row is added");
            press_drawn(self.cx, format!("table-add-row-{}", self.loans.step));
        } else {
            let at = dice.below(rows);
            let _ = writeln!(self.done, "row {} is deleted", at + 1);
            // All is still selected, and would go.
            let cell = self.loans.at(&grid.rows[at].cells[0].id);
            press_drawn(self.cx, cell.into());
            right_click(self.cx, cell);
            press_drawn(self.cx, "cell-menu-row-delete".into());
        }
        let want = if more { rows + 1 } else { rows - 1 };
        let (loans, root) = (&self.loans, &self.root);
        wait_for(
            self.cx,
            &format!("{want} rows, after:\n{}", self.done),
            || loans.grid(root).rows.len() == want,
        );
        if dice.below(3) == 0 {
            let _ = writeln!(self.done, "and that is undone");
            self.cx.run_until_parked();
            self.keys("ctrl-z");
            let (loans, root) = (&self.loans, &self.root);
            wait_for(
                self.cx,
                &format!("{rows} rows, after:\n{}", self.done),
                || loans.grid(root).rows.len() == rows,
            );
            if dice.below(2) == 0 {
                let _ = writeln!(self.done, "and done again");
                self.cx.run_until_parked();
                self.keys("ctrl-y");
                let (loans, root) = (&self.loans, &self.root);
                wait_for(
                    self.cx,
                    &format!("{want} rows, after:\n{}", self.done),
                    || loans.grid(root).rows.len() == want,
                );
            }
        }
    }

    fn sign_or_unlock(&mut self) {
        let me = project_actor();
        let (root, path) = (self.root.clone(), self.sums.path.clone());
        if self.signed.is_some() {
            let _ = writeln!(self.done, "Planning is unlocked");
            if self.sums_open {
                wait_for_row(self.cx, "project-unlock");
                press_drawn(self.cx, "project-unlock".into());
            } else {
                arke_project::unlock_checklist(&path, "", &me).unwrap();
            }
            wait_for(self.cx, "the checklist is unlocked", || {
                !arke_project::list_is_locked(&root, &path)
            });
            self.signed = None;
            arke_project::set_sign_mark(&root, &path, &me, "preparer", false).unwrap();
            let_refresh(self.cx);
        } else {
            let _ = writeln!(self.done, "Planning is signed");
            open_sign_menu(self.cx, self.sums.row);
            press_drawn(self.cx, "project-menu-sign-preparer".into());
            wait_for(self.cx, "the checklist is signed", || {
                arke_project::list_is_locked(&root, &path)
            });
            self.signed = Some(self.sums.texts(&root));
        }
    }

    /// A colleague does something, on another computer.
    fn colleague(&mut self, dice: &mut Dice) {
        let me = project_actor();
        let step = self.loans.now();
        let table = step.table.clone().unwrap();
        match dice.below(4) {
            0 if table.rows.len() > 1 => {
                let row = table.rows[dice.below(table.rows.len())].id.clone();
                let _ = writeln!(self.done, "a colleague takes row {row} out");
                let delete = TableEdit::DeleteRows(vec![row]);
                arke_project::edit_table(&self.loans.path, &step.id, &[delete], &me).unwrap();
            }
            1 if dice.below(3) == 0 => {
                if let Some(tag) = self.tag.take() {
                    let _ = writeln!(self.done, "a colleague deletes the tag");
                    arke_project::delete_project_tag(&self.root, tag, &me).unwrap();
                }
            }
            _ => {
                let mut entries = self.loans.entries();
                let grid = table.grid(Some(&entries));
                let cell = grid.rows[dice.below(grid.rows.len())].cells[0].id.clone();
                let number = dice.below(900).to_string();
                let _ = writeln!(self.done, "a colleague has {number} in {cell:?}");
                assert!(entries.write(&table, &cell, &number));
                let patch = StepPatch {
                    step_id: step.id.clone(),
                    expected_revision: step.answer.revision,
                    value: Some(AnswerValue::Table(entries)),
                    comment: step.answer.comment,
                    complete: false,
                };
                arke_project::save_answers(&self.loans.path, &[patch], &me).unwrap();
            }
        }
    }
}

/// `Planning` adds up what is in `Loans`, where users fill in numbers and add rows.
fn work_at_random(cx: &mut TestAppContext, seed: u64) {
    let sheet = Sheet::new();
    let (root, me) = (sheet.project.root.clone(), project_actor());
    let (path, step, rows) = loans(&sheet);
    let state = arke_project::save_project_tag(&root, &me, None, "Cash", "", 0).unwrap();
    let tag = state.tags.last().unwrap().id;
    let cell = |place| sheet.id(place);
    arke_project::set_cell_tags(&sheet.list, &sheet.step, &[cell("A3")], &[tag], None, &me)
        .unwrap();
    assert_eq!(rows.len(), 3);
    let lists = arke_project::list_checklists(&root);
    let book = Book::of_lists(lists.iter().map(|(_, list)| list)).with_tags(&state.tags);
    let style = NumberStyle::default();
    let formulas = [("B2", "=SUM(LOA!A1:A3)"), ("B3", "=COUNTTAG(\"Cash\")")];
    let formulas = formulas.map(|(place, typed)| {
        let text = book.read(&sheet.step, &cell(place), typed, &style).unwrap();
        (cell(place), text)
    });
    sheet.edit(&[TableEdit::Write(formulas.into())]);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let mut desk = Desk {
        cx,
        root,
        loans: Paper {
            path,
            step,
            row: "project-row-Loans.list",
        },
        sums: Paper {
            path: sheet.list.clone(),
            step: sheet.step.clone(),
            row: "project-row-Planning.list",
        },
        sums_open: true,
        signed: None,
        tag: Some(tag),
        done: format!("seed {seed}\n"),
    };
    let mut dice = Dice(seed);
    desk.compare();
    for _ in 0..14 {
        match dice.below(12) {
            0..=2 => desk.type_number(&mut dice),
            3 | 4 => desk.turn_to(!desk.sums_open),
            5 | 6 => desk.add_or_delete_row(&mut dice),
            7 | 8 => desk.sign_or_unlock(),
            _ => desk.colleague(&mut dice),
        }
        desk.compare();
    }
}

/// The run to do in place of `usual`, to look for more: `SLIDE_RANDOM_RUNS=17`.
fn seed(usual: u64) -> u64 {
    let asked = std::env::var("SLIDE_RANDOM_RUNS").ok();
    asked.and_then(|seed| seed.parse().ok()).unwrap_or(usual)
}

#[gpui::test]
fn the_screen_follows_all_work_in_any_order(cx: &mut TestAppContext) {
    work_at_random(cx, seed(1));
}

#[gpui::test]
fn the_screen_follows_all_work_in_another_order(cx: &mut TestAppContext) {
    work_at_random(cx, seed(2));
}

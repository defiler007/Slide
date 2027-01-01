// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tables that the steps of the open checklist are answered in: picking cells, writing in them,
//! copying and pasting, and taking changes back.
//!
//! In author mode a table is shown as its author made it, and every change goes to the checklist;
//! in user mode it is shown with what was entered, and that is saved as the step's answer.

mod builder;
mod draw;
mod enter;
mod formulas;
mod functions;
mod menu;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use arke_project::{
    Actor, AnswerValue, BadFormula, Brought, CellId, Checklist, ChecklistRight, CopiedSheet, Error,
    Grid, Moved, NumberStyle, OpenCell, Results, Step, Table, TableEdit, TableEntries, is_formula,
};
use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, Focusable as _, KeyBinding, KeyDownEvent, Pixels,
    Point, ScrollHandle, Subscription, Task, Window, actions, prelude::*,
};
use parking_lot::Mutex;

use self::builder::Builder;
use self::formulas::{Copied, Pointed, Sums, bad_text};
pub(super) use self::formulas::{table_of, table_steps};
use self::menu::{CellMenu, Sizing, Styling};
use super::undo::{Back, Done, Way};
use super::{ProjectPane, actor, error_text};
use crate::text_input::{InputEvent, TextInput};
use crate::workspace::sidebar_keys::{FocusNextStop, FocusPrevStop};

/// How long a change that could not be written for now waits for its next try.
pub(super) const RETRY: Duration = Duration::from_secs(2);

/// How many lines of what is typed in a cell are shown at once.
const MOST_LINES: usize = 8;

actions!(
    project_tables,
    [
        /// Tab in a table: the next cell to fill in.
        NextCell,
        /// Shift+Tab in a table: the cell before.
        PrevCell,
    ]
);

/// Tab goes along the cells while one is picked, and passes on where there is no other.
pub(crate) fn bind_keys(cx: &mut App) {
    let page = Some("ProjectPage");
    cx.bind_keys([
        KeyBinding::new("tab", NextCell, page),
        KeyBinding::new("shift-tab", PrevCell, page),
    ]);
}

/// The picked cells: all between two corners. The first one is written in.
#[derive(Clone, PartialEq, Eq)]
struct Picked {
    step: String,
    from: CellId,
    to: CellId,
}

impl Picked {
    fn one(step: &str, cell: CellId) -> Self {
        Self {
            step: step.to_owned(),
            from: cell.clone(),
            to: cell,
        }
    }
}

/// A picked range by its place in the grid.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Block {
    top: usize,
    bottom: usize,
    left: usize,
    right: usize,
}

impl Block {
    fn of(grid: &Grid, picked: &Picked) -> Option<Self> {
        let (a, b) = (grid.place(&picked.from)?, grid.place(&picked.to)?);
        Some(Self {
            top: a.0.min(b.0),
            bottom: a.0.max(b.0),
            left: a.1.min(b.1),
            right: a.1.max(b.1),
        })
    }

    fn holds(self, row: usize, column: usize) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&column)
    }

    fn cells(self, grid: &Grid) -> Vec<&arke_project::GridCell> {
        let rows = grid.rows[self.top..=self.bottom].iter();
        rows.flat_map(|row| &row.cells[self.left..=self.right])
            .collect()
    }

    fn rows(self, grid: &Grid) -> Vec<String> {
        let rows = grid.rows[self.top..=self.bottom].iter();
        rows.map(|row| row.id.clone()).collect()
    }

    fn columns(self, grid: &Grid) -> Vec<String> {
        let columns = grid.columns[self.left..=self.right].iter();
        columns.map(|column| column.id.clone()).collect()
    }
}

/// What this person may do in a table as it is shown now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    /// Look at it.
    Look,
    /// Fill in the cells that are open.
    Fill,
    /// Change the table itself.
    Define,
}

/// The cell being written in.
struct Editor {
    step: String,
    cell: CellId,
    /// Whether it is the table that is written, not an answer.
    defines: bool,
    /// What was in the cell, as it would be typed.
    was: String,
    /// The same as it is stored.
    held: String,
    input: Entity<TextInput>,
    /// It is written in the formula bar, and the cell only shows it.
    in_bar: bool,
    /// The other cells that get the formula too.
    fill: Vec<CellId>,
    /// Enter was pressed: they get it even if it is as it was.
    confirmed: bool,
    pointed: Option<Pointed>,
    _events: [Subscription; 2],
}

/// A change of a table on its way to the file. They go one after the other: two for the same cell
/// must not arrive the other way round.
pub(super) struct Job {
    path: PathBuf,
    /// The id of the checklist, which it keeps when it is moved.
    list: String,
    step: String,
    work: Work,
}

/// The change being written. It is locked until that is done, and holds it still if it failed:
/// whoever waits for it can then write it instead, so that it is written once.
pub(super) type Running = Arc<Mutex<Option<Job>>>;

struct Writing {
    job: Running,
    /// What is unsaved was taken with it: it is up to who has that now if it fails.
    given: bool,
}

#[derive(Clone)]
enum Work {
    Edit(Vec<TableEdit>),
    /// Puts the second one in place of the first, and the formulas elsewhere back as they were, for
    /// Undo or Redo.
    Put(Box<(Table, Table)>, Vec<Moved>, Back),
}

/// What a table was before a change, with the formulas elsewhere that changed with it.
type Was = (Table, Vec<Moved>);

/// What came of writing a change.
struct Written {
    list: String,
    step: String,
    work: Work,
    done: Result<(Checklist, Was), Error>,
    /// The checklist as it is in the file, if the change is not in it.
    now: Option<Checklist>,
}

impl Written {
    /// Writes the change in `running`, unless that was done instead by who waited for it.
    fn write(running: &Running, who: &Actor) -> Option<Self> {
        let mut held = running.lock();
        let job = held.as_ref()?;
        let done = job.run(who);
        // What is shown went ahead of the file: it is put right.
        let now = done
            .is_err()
            .then(|| arke_project::load_checklist(&job.path).ok())
            .flatten();
        let written = Self {
            list: job.list.clone(),
            step: job.step.clone(),
            work: job.work.clone(),
            done,
            now,
        };
        if written.done.is_ok() {
            *held = None;
        }
        drop(held);
        Some(written)
    }
}

/// Whether the same change can still be written later: somebody else has the file for now, or it
/// cannot be reached.
pub(super) const fn may_pass(error: &Error) -> bool {
    matches!(error, Error::Busy | Error::Io { .. })
}

impl Job {
    /// Whether it is for the checklist with this id.
    pub(super) fn is_for(&self, list: &str) -> bool {
        self.list == list
    }

    /// Makes the change. Returns the checklist, and what the table was, to take it back.
    pub(super) fn run(&self, who: &Actor) -> Result<(Checklist, Was), Error> {
        let done = match &self.work {
            Work::Edit(edits) => arke_project::edit_table(&self.path, &self.step, edits, who),
            Work::Put(both, moved, _) => {
                let both = [&both.0, &both.1];
                arke_project::replace_table(&self.path, &self.step, both, moved, who)
            }
        };
        done.map(|done| (done.list, (done.was, done.moved)))
    }
}

/// A column being made wider or narrower with the mouse.
struct Resize {
    step: String,
    column: String,
    from: Pixels,
    start: f32,
    now: f32,
}

/// A grid as it was made last, with what it was made from.
struct Made {
    table: Table,
    entries: Option<TableEntries>,
    shown: Rc<Shown>,
}

/// A grid with what it takes time to find out about it.
struct Shown {
    grid: Rc<Grid>,
    /// How wide its columns are by what is in them, before the interface scale.
    widths: Vec<f32>,
    /// How many cells are still to be filled in.
    open: usize,
    /// What its formulas were worked out with.
    worked: Rc<formulas::Worked>,
}

/// The rows drawn so far, by step and row: how high each was.
type Heights = Rc<RefCell<HashMap<(String, String), Pixels>>>;

/// Where something was drawn.
type Drawn = Rc<RefCell<Option<Bounds<Pixels>>>>;

/// What the page knows of the tables in its checklist.
pub(super) struct Tables {
    style: NumberStyle,
    /// How numbers are written on this computer, and so in its spreadsheets.
    sheet: NumberStyle,
    picked: Option<Picked>,
    /// The cells that were picked until the mouse button went down.
    before: Option<Picked>,
    dragging: bool,
    editor: Option<Editor>,
    /// The field it was typed in, until the keyboard went on from there.
    field: Option<gpui::FocusHandle>,
    builder: Option<Builder>,
    pub(super) builder_frame: super::frame::Frame,
    /// Those of the builder, until the keyboard went on from there.
    fields: Vec<gpui::FocusHandle>,
    menu: Option<CellMenu>,
    styling: Option<Styling>,
    sizing: Option<Sizing>,
    /// The answer type that a filled table is about to be given up for.
    convert: Option<arke_project::AnswerType>,
    jobs: VecDeque<Job>,
    writing: Option<Writing>,
    /// Tries those in line again after a while.
    retry: Option<Task<()>>,

    /// A library's tables are filled in, to try them out.
    trying: bool,
    resize: Option<Resize>,
    /// By step, as its author made it (`true`) and as it is filled in.
    grids: RefCell<HashMap<(String, bool), Made>>,
    sums: RefCell<Sums>,
    copied: Option<Copied>,
    heights: Heights,
    tops: Rc<RefCell<HashMap<String, Pixels>>>,
    scrolls: RefCell<HashMap<String, (ScrollHandle, crate::scrollbar::ScrollbarDrag)>>,
    /// The picked cell is to be scrolled into view when it is drawn.
    reveal: Rc<Cell<bool>>,
    picked_at: Drawn,
    sub_rows: [Drawn; 3],
}

impl Tables {
    pub(super) fn new(style: NumberStyle) -> Self {
        Self {
            style,
            sheet: style,
            picked: None,
            before: None,
            dragging: false,
            editor: None,
            field: None,
            builder: None,
            builder_frame: super::frame::Frame::default(),
            fields: Vec::new(),
            menu: None,
            styling: None,
            sizing: None,
            convert: None,

            jobs: VecDeque::new(),
            writing: None,
            retry: None,

            trying: false,
            resize: None,
            grids: RefCell::default(),
            sums: RefCell::default(),
            copied: None,
            heights: Rc::default(),
            tops: Rc::default(),
            scrolls: RefCell::default(),
            reveal: Rc::default(),
            picked_at: Rc::default(),
            sub_rows: Default::default(),
        }
    }

    /// How numbers are written.
    pub(super) const fn numbers(&self) -> NumberStyle {
        self.style
    }

    /// How they are written on this computer, whatever the project says.
    pub(super) const fn sheet(&self) -> NumberStyle {
        self.sheet
    }

    /// Numbers are written like this from now on, or as on this computer. What is typed in an open
    /// cell is finished first.
    pub(super) fn write_in(&mut self, style: Option<NumberStyle>) {
        let style = style.unwrap_or(self.sheet);
        if self.style != style && self.editor.is_none() && self.builder.is_none() {
            self.style = style;
            self.grids.borrow_mut().clear();
            *self.sums.borrow_mut() = Sums::default();
        }
    }

    /// Whether cells of a table are picked: the arrow keys go from one to the next there.
    pub(super) const fn has_picked(&self) -> bool {
        self.picked.is_some()
    }

    /// The page begins to be drawn, or is.
    pub(super) fn draw(&self, drawing: bool) {
        self.sums.borrow_mut().draw(drawing);
    }

    /// Whether the step has the picked cell, which has to be drawn to be followed.
    pub(super) fn holds(&self, step: &str) -> bool {
        self.picked.as_ref().is_some_and(|held| held.step == step)
            || self.editor.as_ref().is_some_and(|held| held.step == step)
    }

    /// The mouse button went down somewhere: what is pressed says whether the cells stay picked.
    pub(super) fn pressed(&mut self) {
        self.before.clone_from(&self.picked);
        self.dragging = false;
        if self.menu.is_none() && self.styling.is_none() {
            self.picked = None;
        }
    }

    /// The cells stay picked after all.
    fn keep(&mut self) {
        if self.picked.is_none() {
            self.picked.clone_from(&self.before);
        }
    }

    /// Whether a menu or card of the tables is open.
    pub(super) fn menu_open(&self) -> bool {
        self.menu.is_some() || self.styling.is_some() || self.sizing.is_some()
    }

    /// Closes the menus and cards of the tables.
    pub(super) fn close_menus(&mut self) {
        self.convert = None;
        self.menu = None;
        self.styling = None;
        self.sizing = None;
    }

    /// Nothing is picked or open any more.
    pub(super) fn dismiss(&mut self) {
        self.close_menus();
        self.builder = None;
        self.picked = None;
        self.before = None;
    }

    /// Another checklist is shown.
    pub(super) fn leave(&mut self) {
        self.dismiss();
        self.editor = None;

        self.trying = false;
        self.resize = None;
        self.scrolls.borrow_mut().clear();
        self.forget_drawn();
    }

    pub(super) fn forget_drawn(&self) {
        self.grids.borrow_mut().clear();
        self.heights.borrow_mut().clear();
        self.tops.borrow_mut().clear();
    }

    /// Whether a cell is being written in.
    pub(super) fn typing(&self, window: &Window, cx: &App) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|held| held.input.focus_handle(cx).is_focused(window))
            || self.building(window, cx)
    }

    /// The changes that did not get to the file yet.
    pub(super) fn take_jobs(&mut self) -> Vec<Job> {
        self.jobs.drain(..).collect()
    }

    /// The change being written now, for who takes the others: it has to be waited for.
    pub(super) fn give_running(&mut self) -> Option<Running> {
        let writing = self.writing.as_mut()?;
        writing.given = true;
        Some(Arc::clone(&writing.job))
    }

    /// Puts changes that were taken but could not be written back in line, before those made since.
    pub(super) fn put_back(&mut self, jobs: Vec<Job>) {
        for job in jobs.into_iter().rev() {
            self.jobs.push_front(job);
        }
    }

    /// The checklist is at `path` now: what waits to be written goes there.
    pub(super) fn follow_moved(&mut self, path: &Path) {
        for job in &mut self.jobs {
            path.clone_into(&mut job.path);
        }
    }

    /// Whether a cell is open to be typed in.
    pub(super) const fn cell_is_open(&self) -> bool {
        self.editor.is_some()
    }

    /// Whether a change is still on its way to the file.
    pub(super) fn is_writing(&self) -> bool {
        self.writing.is_some() || !self.jobs.is_empty()
    }
}

/// What is pasted, as it is to be stored.
enum PastedCells {
    /// For each of these cells.
    Each(Vec<(CellId, String)>),
    /// A block, from the first cell picked.
    Block(Vec<Vec<String>>),
}

pub(super) const fn entries_of(value: Option<&AnswerValue>) -> Option<&TableEntries> {
    match value {
        Some(AnswerValue::Table(entries)) => Some(entries),
        _ => None,
    }
}

/// One step from `at` along `0..=last`, or all the way.
fn along(at: usize, by: i8, all: bool, last: usize) -> usize {
    match by {
        0 => at,
        1 if all => last,
        1 => (at + 1).min(last),
        _ if all => 0,
        _ => at.saturating_sub(1),
    }
}

impl ProjectPane {
    /// Whether tables are shown as their author makes them, not as they are filled in.
    fn defines_tables(&self, cx: &App) -> bool {
        self.authoring(cx) && !(self.tables.trying && self.is_library())
    }

    fn table_access(&self, step: &Step, cx: &App) -> Access {
        let draft = self.drafts.get(&step.id);
        if draft.map_or(step.answer.complete, |draft| draft.complete) {
            Access::Look
        } else if self.defines_tables(cx) {
            if self.may_author(ChecklistRight::EditSteps, cx) {
                Access::Define
            } else {
                Access::Look
            }
        } else if self.may_in_list(ChecklistRight::Answer, cx) {
            Access::Fill
        } else {
            Access::Look
        }
    }

    fn open_step(&self, id: &str) -> Option<&Step> {
        self.checklist.as_ref()?.step(id)
    }

    /// Whether users see the formula bar of the step's table, if it has one, and whether that can
    /// be changed now.
    pub(super) fn table_bar_shown(&self, step: &str, cx: &App) -> Option<(bool, bool)> {
        let step = self.open_step(step)?;
        let table = step.table.as_ref()?;
        let changes = self.table_access(step, cx) == Access::Define;
        Some((table.shows_formulas, changes))
    }

    pub(super) fn show_table_bar(&mut self, step: &str, on: bool, cx: &mut Context<Self>) {
        self.edit_step_table(step, vec![TableEdit::ShowFormulas(on)], cx);
    }

    /// The step's table as its author made it, or with what was entered.
    fn table_grid(&self, step: &Step, defines: bool) -> Option<Rc<Grid>> {
        Some(Rc::clone(&self.shown_table(step, defines)?.grid))
    }

    fn shown_table(&self, step: &Step, defines: bool) -> Option<Rc<Shown>> {
        let table = step.table.as_ref()?;
        if step.answer_type != arke_project::AnswerType::Table {
            return None;
        }
        let draft = self.drafts.get(&step.id);
        let value = draft.map_or(step.answer.value.as_ref(), |draft| draft.value.as_ref());
        let entries = entries_of(value).filter(|_| !defines);
        let worked = self.worked(defines);
        let mut grids = self.tables.grids.borrow_mut();
        let key = (step.id.clone(), defines);
        if let Some(made) = grids.get(&key)
            && made.table == *table
            && made.entries.as_ref() == entries
            && Rc::ptr_eq(&made.shown.worked, &worked)
        {
            return Some(Rc::clone(&made.shown));
        }
        let mut grid = table.grid(entries);
        worked.results.put_in(&step.id, &mut grid);
        let shown = Rc::new(Shown {
            worked,
            widths: draw::auto_widths(&grid, &self.tables.style),
            open: grid.open_cells().len(),
            grid: Rc::new(grid),
        });
        let made = Made {
            table: table.clone(),
            entries: entries.cloned(),
            shown: Rc::clone(&shown),
        };
        grids.insert(key, made);
        Some(shown)
    }

    /// The picked cells, what they may be used for, and the table they are in.
    fn picked_cells(&self, cx: &App) -> Option<(Picked, Access, Rc<Grid>, Block)> {
        let picked = self.tables.picked.clone()?;
        let step = self.open_step(&picked.step)?;
        let grid = self.table_grid(step, self.defines_tables(cx))?;
        let block = Block::of(&grid, &picked)?;
        Some((picked, self.table_access(step, cx), grid, block))
    }

    fn pick_cell(&mut self, step: &str, cell: CellId) {
        self.tables.picked = Some(Picked::one(step, cell));
        self.tables.reveal.set(true);
    }

    /// Picks the cell at a place of the step's table as it is by now, or the last one before it.
    fn pick_place(&mut self, step: &str, row: usize, column: usize, cx: &App) {
        let grid = self.open_step(step);
        let grid = grid.and_then(|step| self.table_grid(step, self.defines_tables(cx)));
        let cell = grid.and_then(|grid| {
            let row = grid.rows.get(row).or_else(|| grid.rows.last())?;
            let cell = row.cells.get(column).or_else(|| row.cells.last())?;
            Some(cell.id.clone())
        });
        match cell {
            Some(cell) => self.pick_cell(step, cell),
            None => self.tables.picked = None,
        }
    }

    /// Moves to the cell next to the picked one, or with `extend` picks up to it.
    fn move_cell(&mut self, by: (i8, i8), extend: bool, all: bool, cx: &mut Context<Self>) {
        let Some((picked, _, grid, _)) = self.picked_cells(cx) else {
            return;
        };
        let at = if extend { &picked.to } else { &picked.from };
        let Some((row, column)) = grid.place(at) else {
            return;
        };
        let row = along(row, by.0, all, grid.rows.len() - 1);
        let column = along(column, by.1, all, grid.columns.len() - 1);
        let cell = grid.rows[row].cells[column].id.clone();
        let from = if extend { picked.from } else { cell.clone() };
        self.tables.picked = Some(Picked {
            step: picked.step,
            from,
            to: cell,
        });
        self.tables.reveal.set(true);
        cx.notify();
    }

    /// Goes to the next cell in reading order that can be written in. Whether there was one.
    fn step_cell(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // There it goes from one control to the next.
        if self.tables.builds() {
            return false;
        }
        let typing = self.tables.typing(window, cx);
        if !typing && (!self.focus.is_focused(window) || self.steps_covered(cx)) {
            return false;
        }
        if !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return true;
        }
        let Some((picked, access, grid, _)) = self.picked_cells(cx) else {
            return false;
        };
        let cells: Vec<_> = grid.rows.iter().flat_map(|row| &row.cells).collect();
        let at = cells.iter().position(|cell| cell.id == picked.from);
        let fits = |cell: &&&arke_project::GridCell| access != Access::Fill || cell.is_open();
        let next = at.and_then(|at| {
            if forward {
                cells[at + 1..].iter().find(fits)
            } else {
                cells[..at].iter().rev().find(fits)
            }
        });
        window.focus(&self.focus, cx);
        let Some(next) = next else {
            return false;
        };
        self.pick_cell(&picked.step, next.id.clone());
        cx.notify();
        true
    }

    pub(super) fn next_cell(&mut self, _: &NextCell, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tab_in_name(window, cx)
            && !self.tab_in_question(true, window, cx)
            && !self.step_cell(true, window, cx)
        {
            window.dispatch_action(Box::new(FocusNextStop), cx);
        }
    }

    pub(super) fn prev_cell(&mut self, _: &PrevCell, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tab_in_name(window, cx)
            && !self.tab_in_question(false, window, cx)
            && !self.step_cell(false, window, cx)
        {
            window.dispatch_action(Box::new(FocusPrevStop), cx);
        }
    }

    /// A key while cells are picked, or one is written in. Whether it was for them.
    pub(super) fn table_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let used = self.size_key(event, window, cx)
            || (!self.steps_covered(cx)
                && !self.in_tree(window)
                && (self.cell_key(event, window, cx) || self.enter_table_key(event, window, cx)));
        if used {
            // Or the letter that begins an entry would be typed in it a second time.
            cx.stop_propagation();
            cx.notify();
        }
        used
    }

    fn cell_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;
        let by = match key {
            "up" => Some((-1, 0)),
            "down" => Some((1, 0)),
            "left" => Some((0, -1)),
            "right" => Some((0, 1)),
            _ => None,
        };
        if self.tables.typing(window, cx) {
            // The field uses the arrows it has a line or a letter for.
            let Some(by) = by.filter(|by| by.0 != 0 && !mods.modified()) else {
                return false;
            };
            if self.finish_cell(cx) {
                window.focus(&self.focus, cx);
                self.move_cell(by, false, false, cx);
            }
            return true;
        }
        if !self.focus.is_focused(window) || mods.platform {
            return false;
        }
        let Some((picked, _, grid, _)) = self.picked_cells(cx) else {
            return false;
        };
        if let Some(by) = by.filter(|_| !mods.alt) {
            self.move_cell(by, mods.shift, mods.control, cx);
            return true;
        }
        match key {
            "home" | "end" if !mods.alt => {
                let side = if key == "home" { -1 } else { 1 };
                let down = if mods.control { side } else { 0 };
                self.move_cell((down, side), mods.shift, true, cx);
            }
            "enter" if !mods.control && !mods.alt => {
                let down = if mods.shift { -1 } else { 1 };
                self.move_cell((down, 0), false, false, cx);
            }
            "f2" if !mods.modified() => self.write_cell(None, window, cx),
            "delete" | "backspace" if !mods.modified() => self.clear_cells(cx),
            "menu" | "f10" if key == "menu" || mods.shift => self.open_cell_menu_by_key(cx),
            _ if Way::of(event).is_some() => {
                if let Some(way) = Way::of(event) {
                    self.press_step_back(way, window, cx);
                }
            }
            "a" | "c" | "x" | "v" if mods.control && !mods.shift && !mods.alt => match key {
                "a" => {
                    let last = grid.rows.last().and_then(|row| row.cells.last());
                    let first = grid.rows.first().and_then(|row| row.cells.first());
                    if let Some((first, last)) = first.zip(last) {
                        self.tables.picked = Some(Picked {
                            step: picked.step,
                            from: first.id.clone(),
                            to: last.id.clone(),
                        });
                    }
                }
                "c" => self.copy_cells(cx),
                "x" => self.cut_cells(cx),
                _ => self.paste_cells(cx),
            },
            _ => {
                // With both Ctrl and Alt a key can still type: they are what AltGr is.
                let typed = event.keystroke.key_char.as_deref();
                let typed = typed
                    .filter(|text| mods.control == mods.alt && !text.chars().any(char::is_control));
                let Some(typed) = typed.filter(|text| !text.is_empty()) else {
                    return false;
                };
                self.write_cell(Some(typed), window, cx);
            }
        }
        true
    }

    /// Opens the picked cell to write in, with `typed` in place of what it held.
    fn write_cell(&mut self, typed: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return;
        }
        let Some((picked, access, grid, _)) = self.picked_cells(cx) else {
            return;
        };
        let Some(cell) = grid.cell(&picked.from) else {
            return;
        };
        if access == Access::Look || (access == Access::Fill && !cell.is_open()) {
            self.say_locked(&picked.step, cx);
            cx.notify();
            return;
        }
        let was = self.typed_text(&picked.step, cell, access == Access::Define);
        let held = cell.text.clone();
        let text = typed.unwrap_or(&was).to_owned();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx).multiline();
            input.set_text(text, cx);
            input.set_wrap_left(Some(MOST_LINES), cx);
            input
        });
        let handle = input.focus_handle(cx);
        let events = [
            cx.subscribe_in(&input, window, |pane, _, event, window, cx| match event {
                InputEvent::Confirm => {
                    if let Some(editor) = &mut pane.tables.editor {
                        editor.confirmed = true;
                    }
                    if pane.finish_cell(cx) {
                        window.focus(&pane.focus, cx);
                        pane.move_cell((1, 0), false, false, cx);
                    }
                }
                InputEvent::Cancel => {
                    pane.tables.editor = None;
                    window.focus(&pane.focus, cx);
                    cx.notify();
                }
                InputEvent::Changed => {
                    pane.fit_field(cx);
                    cx.notify();
                }
            }),
            cx.on_blur(&handle, window, |pane, _, cx| {
                pane.finish_cell(cx);
            }),
        ];
        self.tables.picked = Some(Picked::one(&picked.step, picked.from.clone()));
        self.tables.reveal.set(true);
        self.tables.field = Some(handle.clone());
        self.tables.editor = Some(Editor {
            step: picked.step,
            cell: picked.from,
            defines: access == Access::Define,
            was,
            held,
            input,
            in_bar: false,
            fill: Vec::new(),
            confirmed: false,
            pointed: None,
            _events: events,
        });
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Goes on in the formula bar with the open cell, or opens the picked one there. The caret
    /// goes where the bar was clicked.
    fn write_in_bar(
        &mut self,
        step: &str,
        clicked: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = |pane: &Self| {
            let editor = pane.tables.editor.as_ref();
            editor.is_some_and(|editor| editor.step == step)
        };
        if !open(self) {
            self.write_cell(None, window, cx);
        }
        if !open(self) {
            return;
        }
        if let Some(editor) = &mut self.tables.editor {
            editor.in_bar = true;
            // What is under the mouse is known once the field was drawn there, from the start of
            // what is in it, as the bar showed it when it was clicked.
            let input = editor.input.downgrade();
            window.on_next_frame(move |window, cx| {
                let _ = input.update(cx, |input, cx| input.select_range(0..0, cx));
                window.on_next_frame(move |_, cx| {
                    let _ = input.update(cx, |input, cx| input.place_caret(clicked, cx));
                });
                window.refresh();
            });
        }
        self.fit_field(cx);
        // Going to a cell far down would take the bar out of sight.
        self.tables.reveal.set(false);
        cx.notify();
    }

    /// Lays out the field of the open cell for where it is. A formula in the bar stays on one line:
    /// with each other one, the cells under it would move while they are clicked for it.
    fn fit_field(&self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.tables.editor {
            let is_formula = is_formula(editor.input.read(cx).text().trim_start());
            let lines = (!editor.in_bar || !is_formula).then_some(MOST_LINES);
            editor
                .input
                .update(cx, |input, cx| input.set_wrap_left(lines, cx));
        }
    }

    /// Takes the keyboard from the field of a cell that is not written in any more, whatever it
    /// was closed by. One in a step that a rule hides now is closed too.
    pub(super) fn leave_closed_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_builder(window, cx);
        let step = self.tables.editor.as_ref().map(|editor| &editor.step);
        if step.is_some_and(|id| !self.show_all_steps && !self.judged().shows_step(id)) {
            self.finish_cell(cx);
            self.tables.editor = None;
        }
        if self.tables.editor.is_none()
            && let Some(field) = self.tables.field.take()
            && field.is_focused(window)
        {
            window.focus(&self.focus, cx);
        }
    }

    /// Says why a cell of the step's table cannot be changed.
    fn say_locked(&mut self, step: &str, cx: &App) {
        let right = if self.defines_tables(cx) {
            ChecklistRight::EditSteps
        } else {
            ChecklistRight::Answer
        };
        let complete = self.open_step(step).is_some_and(|step| {
            let draft = self.drafts.get(&step.id);
            draft.map_or(step.answer.complete, |draft| draft.complete)
        });
        let closed = self.closed_reason(right, cx);
        self.notice = Some(closed.unwrap_or_else(|| {
            if complete {
                t!("project.step_complete").into_owned()
            } else {
                t!("table.cell_locked").into_owned()
            }
        }));
    }

    /// Says that `cell` got something else while it was written in, if it no longer has what it
    /// `held` then: it is about to be replaced.
    fn say_replaced(
        &mut self,
        step: &str,
        cell: &arke_project::GridCell,
        (held, defines): (&str, bool),
        cx: &App,
    ) {
        if cell.text != held {
            let value = self.typed_text(step, cell, defines);
            let said = t!("table.cell_replaced", value = value);
            self.notice = Some(crate::commands::with_key(said, "undo", cx));
        }
    }

    /// Takes what was typed out of the open cell, without saving it yet. Returns its step, and
    /// whether it is the table that changed.
    pub(super) fn settle_cell(&mut self, cx: &App) -> Option<(String, bool)> {
        let editor = self.tables.editor.take()?;
        if editor.input.read(cx).text() == editor.was && !editor.confirmed {
            return None;
        }
        let step = self.open_step(&editor.step)?;
        let grid = self.table_grid(step, editor.defines)?;
        let Some(cell) = grid.cell(&editor.cell) else {
            self.notice = Some(t!("table.cell_gone").into_owned());
            return None;
        };
        let write = match self.typed_cell(&editor, cx)? {
            Ok(write) => write,
            Err(bad) => {
                self.error = Some(bad_text(&bad));
                // It stays open, to be put right.
                self.tables.editor = Some(editor);
                return None;
            }
        };
        if write.iter().any(|(id, _)| *id == editor.cell) {
            self.say_replaced(&editor.step, cell, (&editor.held, editor.defines), cx);
        }
        if editor.defines {
            self.queue_edits(&editor.step, vec![TableEdit::Write(write)]);
        } else {
            self.enter(&editor.step, |entries, table| {
                for (id, text) in &write {
                    entries.write(table, id, text);
                }
            })?;
        }
        Some((editor.step, editor.defines))
    }

    /// Saves what was typed in the open cell, before something that would lose it or needs it in
    /// the file. If that is a formula that cannot be read this is `false`, and the keyboard is back
    /// in the cell.
    pub(super) fn cell_is_done(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let done = self.finish_cell(cx);
        if !done {
            self.back_to_cell(window, cx);
        }
        done
    }

    /// Goes on writing in the open cell.
    pub(super) fn back_to_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.tables.editor {
            self.tables.picked = Some(Picked::one(&editor.step, editor.cell.clone()));
            self.tables.reveal.set(!editor.in_bar);
            window.focus(&editor.input.focus_handle(cx), cx);
        }
    }

    /// Saves what was typed in the open cell and closes it. It stays open, and this is `false`, if
    /// that is a formula that cannot be read.
    pub(super) fn finish_cell(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &self.tables.editor else {
            return true;
        };
        if let Some(Err(bad)) = self.typed_cell(editor, cx) {
            self.error = Some(bad_text(&bad));
            cx.notify();
            return false;
        }
        match self.settle_cell(cx) {
            Some((_, true)) => self.write_next_job(cx),
            Some((step, false)) => self.save_step(&step, cx),
            None => {}
        }
        cx.notify();
        true
    }

    /// Changes what is entered in a step's table. `None` if there is no such table to fill in.
    fn enter<R>(
        &mut self,
        step_id: &str,
        change: impl FnOnce(&mut TableEntries, &Table) -> R,
    ) -> Option<R> {
        let list = self.checklist.as_ref()?;
        let table = list.step(step_id)?.table.as_ref()?;
        let draft = self.drafts.get_mut(step_id)?;
        if draft.complete {
            return None;
        }
        let was = entries_of(draft.value.as_ref())
            .cloned()
            .unwrap_or_default();
        let mut next = was.clone();
        let out = change(&mut next, table);
        if next != was {
            draft.value = AnswerValue::Table(next.clone()).unless_blank();
            let done = Done::Entries {
                step: step_id.to_owned(),
                both: Box::new((was, next)),
            };
            self.undos.note(&list.id, None, done);
        }
        Some(out)
    }

    /// Puts changes of a step's table in line for the file, and shows them already where they come
    /// out the same there.
    fn queue_edits(&mut self, step: &str, edits: Vec<TableEdit>) {
        self.queue_job(step.to_owned(), Work::Edit(edits));
        self.show_jobs();
    }

    fn queue_job(&mut self, step: String, work: Work) {
        if let (Some(path), Some(list)) = (self.checklist_path.clone(), &self.checklist) {
            self.tables.jobs.push_back(Job {
                path,
                list: list.id.clone(),
                step,
                work,
            });
        }
    }

    fn edit_step_table(&mut self, step: &str, edits: Vec<TableEdit>, cx: &mut Context<Self>) {
        self.queue_edits(step, edits);
        self.write_next_job(cx);
        cx.notify();
    }

    /// Makes the changes in line in the checklist shown. New rows and columns get their ids in the
    /// file: from the first of them on, the others wait for it.
    pub(super) fn show_jobs(&mut self) {
        let Some(list) = &mut self.checklist else {
            return;
        };
        for job in &self.tables.jobs {
            if self.checklist_path.as_ref() != Some(&job.path) {
                continue;
            }
            let steps = list.groups.iter_mut().flat_map(|group| &mut group.steps);
            let step = steps.into_iter().find(|step| step.id == job.step);
            let Some(table) = step.and_then(|step| step.table.as_mut()) else {
                continue;
            };
            match &job.work {
                Work::Edit(edits) => {
                    for edit in edits {
                        let waits = matches!(
                            edit,
                            TableEdit::Paste { .. }
                                | TableEdit::InsertRow { .. }
                                | TableEdit::InsertColumn { .. }
                        );
                        if waits || table.edit(edit).is_err() {
                            return;
                        }
                    }
                }
                Work::Put(both, ..) => table.clone_from(&both.1),
            }
        }
    }

    fn write_next_job(&mut self, cx: &mut Context<Self>) {
        if self.tables.writing.is_some() {
            return;
        }
        let Some(job) = self.tables.jobs.pop_front() else {
            return;
        };
        let running: Running = Arc::new(Mutex::new(Some(job)));
        self.tables.writing = Some(Writing {
            job: Arc::clone(&running),
            given: false,
        });
        let who = actor(cx);
        cx.spawn(async move |this, cx| {
            let written = cx
                .background_spawn({
                    let running = Arc::clone(&running);
                    async move { Written::write(&running, &who) }
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                let writing = pane.tables.writing.take();
                let given = writing.is_some_and(|writing| writing.given);
                let failed = written
                    .as_ref()
                    .and_then(|written| written.done.as_ref().err());
                let waits = !given && failed.is_some_and(may_pass);
                if waits {
                    let job = running.lock().take();
                    pane.keep_refused(job.into_iter().collect(), cx);
                }
                if let Some(written) = written.filter(|written| !given || written.done.is_ok()) {
                    pane.job_done(written, cx);
                }
                if !waits {
                    pane.write_next_job(cx);
                }
                pane.tell_waiting();
                cx.notify();
            });
        })
        .detach();
    }

    /// Tries what is in line again after a while.
    pub(super) fn retry_jobs(&mut self, cx: &mut Context<Self>) {
        self.tables.retry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RETRY).await;
            let _ = this.update(cx, Self::write_next_job);
        }));
    }

    fn job_done(&mut self, written: Written, cx: &mut Context<Self>) {
        let open = self.checklist.as_ref().map(|list| &list.id) == Some(&written.list);
        let waits = t!("table.waits");
        let way = match &written.work {
            Work::Edit(_) => None,
            Work::Put(.., way) => Some(*way),
        };
        let list = match written.done {
            Ok((list, (was, moved))) => {
                if self.error.as_deref() == Some(&*waits) {
                    self.error = None;
                }
                let next = list.step(&written.step);
                let next = next.and_then(|step| step.table.clone());
                if let Some(next) = next.filter(|next| was != *next) {
                    let done = Done::Table {
                        step: written.step,
                        both: Box::new((was, next)),
                        moved,
                    };
                    self.undos.note(&written.list, way, done);
                }
                Some(list)
            }
            Err(error) => {
                if may_pass(&error) {
                    self.error = Some(waits.into_owned());
                } else if let Work::Put(both, moved, way) = written.work {
                    let (now, next) = *both;
                    let done = Done::Table {
                        step: written.step,
                        both: Box::new((next, now)),
                        moved,
                    };
                    self.not_taken_back(&written.list, done, way, &error);
                } else {
                    self.error = Some(error_text(&error));
                }
                written.now
            }
        };
        let Some(list) = list.filter(|list| open && !self.holds_newer(list)) else {
            return;
        };
        self.list_saved_at = self.reload_token;
        self.refresh_open_checklist(list, cx);
        self.refresh_lists(cx);
    }

    /// Writes in cells of one table, where that is allowed.
    fn write_cells(&mut self, step: &str, cells: Vec<(CellId, String)>, cx: &mut Context<Self>) {
        let access = self.open_step(step).map(|step| self.table_access(step, cx));
        match access {
            _ if cells.is_empty() => {}
            Some(Access::Define) => self.edit_step_table(step, vec![TableEdit::Write(cells)], cx),
            Some(Access::Fill) => {
                self.enter(step, |entries, table| {
                    for (id, text) in &cells {
                        entries.write(table, id, text);
                    }
                });
                self.save_step(step, cx);
            }
            _ => self.say_locked(step, cx),
        }
        cx.notify();
    }

    fn clear_cells(&mut self, cx: &mut Context<Self>) {
        let Some((picked, access, grid, block)) = self.picked_cells(cx) else {
            return;
        };
        let cells = block.cells(&grid);
        let open = |cell: &&&arke_project::GridCell| access != Access::Fill || cell.is_open();
        let full = cells.iter().filter(open).filter(|c| !c.text.is_empty());
        let full: Vec<_> = full.map(|cell| (cell.id.clone(), String::new())).collect();
        if full.is_empty() && !cells.iter().any(|cell| open(&cell)) {
            self.say_locked(&picked.step, cx);
        }
        self.write_cells(&picked.step, full, cx);
    }

    /// Copies the picked cells as a spreadsheet does, the way they are shown.
    fn cut_cells(&mut self, cx: &mut Context<Self>) {
        self.copy_cells(cx);
        if let Some(copied) = &mut self.tables.copied {
            copied.cut = true;
        }
        self.clear_cells(cx);
    }

    fn copy_cells(&mut self, cx: &mut Context<Self>) {
        let Some((picked, _, grid, _)) = self.picked_cells(cx) else {
            return;
        };
        // Excel on this computer reads them, whatever the project's own way is.
        let style = &self.tables.sheet;
        let cells = grid.between(&picked.from, &picked.to);
        let rows: Vec<Vec<String>> = cells
            .iter()
            .map(|row| {
                let cells = row.iter();
                cells
                    .map(|cell| cell.figure.shown(cell.setup.shape, style))
                    .collect()
            })
            .collect();
        let text = arke_project::clipboard_text(&rows);
        let cells = cells.into_iter();
        self.tables.copied = Some(Copied {
            shown: arke_project::clipboard_cells(&text),
            step: picked.step,
            cells: cells
                .map(|row| row.into_iter().cloned().collect())
                .collect(),
            cut: false,
        });
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn paste_cells(&mut self, cx: &mut Context<Self>) {
        let since = self.shell.clipboard_seq();
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let Some((picked, access, grid, block)) = self.picked_cells(cx) else {
            return;
        };
        // Formulas are the author's. Not if something else was copied just now.
        let sheet = (access == Access::Define).then(|| self.shell.clipboard_sheet());
        let sheet = sheet
            .flatten()
            .filter(|_| since == self.shell.clipboard_seq());
        let sheet = sheet.and_then(|sheet| CopiedSheet::read(&sheet));
        if sheet.is_some() {
            // Not from here, even if the cells look like those copied here before.
            self.tables.copied = None;
        }
        let typed = arke_project::clipboard_cells(&text);
        let read = self.read_pasted(&typed, &picked.step, access, &grid, block);
        let cells = match read {
            Ok(cells) => {
                // From now on they are as if copied: only the first paste moves them.
                if let Some(copied) = &mut self.tables.copied {
                    copied.cut = false;
                }
                cells
            }
            Err(bad) => {
                self.error = Some(bad_text(&bad));
                cx.notify();
                return;
            }
        };
        let cells = match cells {
            PastedCells::Each(mut cells) => {
                if cells.is_empty() {
                    self.say_locked(&picked.step, cx);
                }
                if let (Some(sheet), Some((_, text))) = (sheet, cells.first()) {
                    let brought = sheet.bring(&mut [vec![text.clone()]]);
                    if let Some(formula) = brought.alone() {
                        for (_, text) in &mut cells {
                            text.clone_from(&formula);
                        }
                    }
                    self.say_left_out(&brought);
                }
                self.write_cells(&picked.step, cells, cx);
                return;
            }
            PastedCells::Block(cells) => cells,
        };
        let at = grid.rows[block.top].cells[block.left].id.clone();
        match access {
            Access::Define => {
                let mut cells = cells;
                let brought = sheet.map(|sheet| sheet.bring(&mut cells));
                let brought = brought.unwrap_or_default();
                self.say_left_out(&brought);
                let paste = TableEdit::Paste { at, cells, brought };
                self.edit_step_table(&picked.step, vec![paste], cx);
            }
            Access::Fill => {
                let judged = self.judged();
                let hidden = (picked.step.as_str(), judged.cells());
                let done = self.enter(&picked.step, |entries, table| {
                    entries.paste(table, &at, &cells, hidden)
                });
                if let Some(done) = done.filter(|done| done.left_out > 0) {
                    self.notice =
                        Some(t!("table.paste_left_out", count = done.left_out).into_owned());
                }
                self.save_step(&picked.step, cx);
            }
            Access::Look => self.say_locked(&picked.step, cx),
        }
        cx.notify();
    }

    fn say_left_out(&mut self, brought: &Brought) {
        if brought.left_out > 0 {
            let count = brought.left_out;
            self.notice = Some(t!("table.paste_results", count = count).into_owned());
        }
    }

    /// What was on the clipboard, for the cells it is pasted in.
    fn read_pasted(
        &self,
        typed: &[Vec<String>],
        step: &str,
        access: Access,
        grid: &Grid,
        block: Block,
    ) -> Result<PastedCells, BadFormula> {
        let defines = access == Access::Define;
        let copied = self.tables.copied.as_ref();
        let copied = copied.filter(|copied| copied.shown == typed);
        let source = |down: usize, right: usize| {
            let copied = copied?;
            let cell = copied.cells.get(down)?.get(right)?;
            Some((copied.step.as_str(), cell))
        };
        // One value goes in every cell picked.
        if let [row] = typed
            && let [value] = row.as_slice()
        {
            let cells = block.cells(grid).into_iter();
            let cells = cells.filter(|cell| access != Access::Fill || cell.is_open());
            let cells = cells.map(|cell| {
                let text = self.pasted_text(step, cell, value, source(0, 0), defines)?;
                Ok((cell.id.clone(), text))
            });
            return cells.collect::<Result<_, _>>().map(PastedCells::Each);
        }
        // Past the last of rows that are many alike, others are added before what comes below.
        let alike = grid.rows[block.top..].iter();
        let alike = alike.take_while(|row| row.repeats).count();
        let adds = access == Access::Fill && alike > 0 && !grid.fixed_rows;
        let read = |down: usize, right: usize, text: &String| {
            let there = grid.rows.get(block.top + down);
            let there = there.filter(|_| !adds || down < alike);
            let row = there.unwrap_or(&grid.rows[block.top]);
            let cell = row.cells.get(block.left + right);
            let is_there = there.is_some() && cell.is_some();
            // The cells of a row that is yet to be added cannot be told apart.
            let from = source(down, right).filter(|(_, from)| is_there || !is_formula(&from.text));
            let cell = cell.unwrap_or(&row.cells[block.left]);
            self.pasted_text(step, cell, text, from, defines)
        };
        let rows = typed.iter().enumerate().map(|(down, row)| {
            let cells = row.iter().enumerate();
            cells.map(|(right, text)| read(down, right, text)).collect()
        });
        rows.collect::<Result<_, _>>().map(PastedCells::Block)
    }

    /// Whether what is entered in the step's table may be changed now.
    pub(super) fn may_fill(&self, step: &str, cx: &App) -> bool {
        let step = self.open_step(step);
        step.is_some_and(|step| self.table_access(step, cx) == Access::Fill)
    }

    /// Whether the step's table itself may be changed now.
    pub(super) fn may_define(&self, step: &str, cx: &App) -> bool {
        let step = self.open_step(step);
        step.is_some_and(|step| self.table_access(step, cx) == Access::Define)
    }

    /// Puts a table back as it was before a change.
    pub(super) fn put_table_back(
        &mut self,
        step: String,
        (was, next): (Table, Table),
        moved: Vec<Moved>,
        back: Back,
        cx: &mut Context<Self>,
    ) {
        self.queue_job(step, Work::Put(Box::new((next, was)), moved, back));
        self.write_next_job(cx);
    }

    fn add_row_beside(&mut self, below: bool, cx: &mut Context<Self>) {
        let Some((picked, access, grid, block)) = self.picked_cells(cx) else {
            return;
        };
        let at = if below { block.bottom } else { block.top };
        let beside = grid.rows[at].id.clone();
        self.add_row_at(&picked.step, access, beside, below, Some(block.left), cx);
    }

    /// Adds a row next to another, and picks it at `column` if there is one given.
    fn add_row_at(
        &mut self,
        step: &str,
        access: Access,
        beside: String,
        below: bool,
        column: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        match access {
            Access::Define => {
                let after = below;
                self.edit_step_table(step, vec![TableEdit::InsertRow { beside, after }], cx);
            }
            Access::Fill => {
                let row = self.enter(step, |entries, table| {
                    entries.add_row(table, &beside, below)
                });
                let Some(row) = row.flatten() else {
                    self.error = Some(t!("table.full").into_owned());
                    cx.notify();
                    return;
                };
                let grid = self.open_step(step);
                let grid = grid.and_then(|step| self.table_grid(step, false));
                let at = grid.and_then(|grid| {
                    let row = grid.rows.iter().position(|held| held.id == row)?;
                    let open = grid.rows[row]
                        .cells
                        .iter()
                        .position(arke_project::GridCell::is_open);
                    Some((row, column.or(open)?))
                });
                if let Some((row, column)) = at {
                    self.pick_place(step, row, column, cx);
                }
                self.save_step(step, cx);
            }
            Access::Look => {}
        }
        cx.notify();
    }

    fn delete_picked_rows(&mut self, cx: &mut Context<Self>) {
        let Some((picked, access, grid, block)) = self.picked_cells(cx) else {
            return;
        };
        let rows = block.rows(&grid);
        match access {
            Access::Define => {
                self.edit_step_table(&picked.step, vec![TableEdit::DeleteRows(rows)], cx);
            }
            Access::Fill => {
                // What is in a hidden row cannot be seen, so it isn't deleted by looking empty.
                let seen = |id: &&String| {
                    let row = grid.rows.iter().find(|row| row.id == **id);
                    row.is_some_and(|row| row.cells.iter().any(|cell| !cell.hidden))
                };
                let seen: Vec<String> = rows.iter().filter(seen).cloned().collect();
                let gone = self.enter(&picked.step, |entries, table| {
                    entries.delete_rows(table, &seen)
                });
                if gone.is_some_and(|gone| gone < rows.len()) {
                    self.notice = Some(t!("table.rows_stay").into_owned());
                }
                self.save_step(&picked.step, cx);
            }
            Access::Look => return,
        }
        self.pick_place(&picked.step, block.top, block.left, cx);
        cx.notify();
    }

    /// Why a step can't be completed yet, if it can't: which cells of its table are open, or that
    /// it has no answer. Goes to the first of the cells.
    pub(super) fn answer_wanted(
        &mut self,
        step_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !self.finish_cell(cx) {
            return self.error.clone();
        }
        self.pull_comments(cx);
        let step = self.checklist.as_ref()?.step(step_id)?;
        let value = self.drafts.get(step_id)?.value.as_ref();
        let judged = self.judged();
        if step.is_answered_with(value, judged.cells()) {
            return None;
        }
        let Some(mut grid) = step.grid(value) else {
            return Some(t!("project.answer_first").into_owned());
        };
        grid.hide(step_id, judged.cells());
        let open = grid.open_cells();
        if let Some(first) = open.first() {
            self.pick_cell(step_id, first.id.clone());
            window.focus(&self.focus, cx);
        }
        // Nobody can find a cell by its name in a table that does not show them.
        if !self.defines_tables(cx) && !grid.shows_formulas {
            let first = open.first().and_then(|cell| grid.cell(&cell.id));
            // Its author marked none: any one that is filled in will do.
            if first.is_some_and(|cell| cell.setup.required != Some(true) && !cell.is_misfit()) {
                return Some(t!("project.answer_first").into_owned());
            }
            return Some(count_open(&open));
        }
        let named = |misfit: bool| {
            let cells = open.iter().filter(|cell| cell.misfit == misfit);
            let mut names: Vec<&str> = cells.map(|cell| cell.name.as_str()).collect();
            let more = names.len() > 12;
            names.truncate(12);
            let text = names.join(", ");
            if more { format!("{text}…") } else { text }
        };
        let (empty, wrong) = (named(false), named(true));
        let mut out = Vec::new();
        if !empty.is_empty() {
            out.push(t!("table.fill_first", cells = empty).into_owned());
        }
        if !wrong.is_empty() {
            out.push(t!("table.not_numbers", cells = wrong).into_owned());
        }
        Some(out.join(" "))
    }
}

/// How many cells are open, for a table without names for them. The first one is picked.
fn count_open(open: &[OpenCell]) -> String {
    let wrong = open.iter().filter(|cell| cell.misfit).count();
    let empty = open.len() - wrong;
    let mut out = Vec::new();
    if empty > 0 {
        out.push(t!("table.fill_first_count", count = empty));
    }
    if wrong > 0 {
        out.push(t!("table.not_numbers_count", count = wrong));
    }
    out.push(t!("table.first_picked"));
    out.join(" ")
}

/// A table with its answer as text: one line for each row, for searching and to show it apart from
/// a checklist.
pub(super) fn table_rows(
    step: &Step,
    value: Option<&AnswerValue>,
    results: &Results,
    style: &NumberStyle,
) -> Option<Vec<Vec<String>>> {
    let mut grid = step.grid(value)?;
    results.put_in(&step.id, &mut grid);
    let rows = grid.rows.iter().map(|row| {
        let cells = row.cells.iter();
        cells
            .map(|cell| cell.figure.shown(cell.setup.shape, style))
            .collect()
    });
    Some(rows.collect())
}

/// The table of a step in Markdown, if it has one.
pub(super) fn markdown(step: &Step, results: &Results, style: &NumberStyle) -> Option<String> {
    let rows = table_rows(step, step.answer.value.as_ref(), results, style)?;
    let line = |cells: &Vec<String>| {
        let cells = cells.iter().map(|text| {
            let text = text.replace('\\', "\\\\").replace('|', "\\|");
            text.replace(['\r', '\n'], " ")
        });
        format!("| {} |\n", cells.collect::<Vec<_>>().join(" | "))
    };
    let mut out = String::new();
    for (ix, row) in rows.iter().enumerate() {
        out.push_str(&line(row));
        if ix == 0 {
            out.push('|');
            out.push_str(&" --- |".repeat(row.len()));
            out.push('\n');
        }
    }
    Some(out)
}

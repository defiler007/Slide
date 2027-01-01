// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Steps that are answered in a table: making one, filling it in, its keys and its menu.

use arke_project::{
    AnswerType, AnswerValue, CellId, Change, GridCell, Part, Preset, RuleWhen, Shape, Spot, Step,
    StepRule, TableEdit, TableEntries,
};
use gpui::{ClipboardItem, Modifiers, MouseButton};

use super::project_damaged::wait_for_word;
use super::project_library::{library, open_design, open_row, right_click};
use super::projects::{
    answer_all, colleague, drawn, first_step, let_refresh, open_planning, open_ready_project,
    open_sign_menu, planning_list, press_drawn, project_actor, ready_project, type_comment,
    wait_for, wait_for_row,
};
use super::*;

/// The project's planning checklist, with a table as its first step:
/// locked titles `Item`, `Amount` and `Stock` around cells whose second column is for a number.
pub(super) struct Sheet {
    pub(super) dir: tempfile::TempDir,
    pub(super) project: arke_project::OpenProject,
    pub(super) list: PathBuf,
    pub(super) step: String,
}

impl Sheet {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Tables");
        let list = planning_list(&project);
        answer_all(&list);
        let step = first_step(&list).id;
        let me = project_actor();
        arke_project::set_table(&list, &step, 2, 4, &me).unwrap();
        let sheet = Self {
            dir,
            project,
            list,
            step,
        };
        let at = |place| sheet.id(place);
        let titles = [("A1", "Item"), ("B1", "Amount"), ("A2", "Stock")];
        let amounts = ["B2", "B3", "B4"].map(at).to_vec();
        let locked = titles.map(|(place, _)| at(place)).to_vec();
        sheet.edit(&[
            TableEdit::Write(titles.map(|(place, text)| (at(place), text.into())).into()),
            TableEdit::Set(Part::Cells(locked), Change::Locked(true)),
            TableEdit::Set(Part::Cells(amounts), Change::Shape(Shape::Number(2))),
        ]);
        sheet
    }

    pub(super) fn edit(&self, edits: &[TableEdit]) {
        arke_project::edit_table(&self.list, &self.step, edits, &project_actor()).unwrap();
    }

    fn now(&self) -> Step {
        let list = arke_project::load_checklist(&self.list).unwrap();
        list.step(&self.step).unwrap().clone()
    }

    /// The cell at `A1` as it is saved, with what was entered.
    pub(super) fn cell(&self, place: &str) -> GridCell {
        let step = self.now();
        let grid = step.grid(step.answer.value.as_ref()).unwrap();
        let column = usize::from(place.as_bytes()[0] - b'A');
        let row: usize = place[1..].parse().unwrap();
        grid.rows[row - 1].cells[column].clone()
    }

    pub(super) fn id(&self, place: &str) -> CellId {
        self.cell(place).id
    }

    pub(super) fn text(&self, place: &str) -> String {
        self.cell(place).text
    }

    fn rows(&self) -> usize {
        let step = self.now();
        step.grid(step.answer.value.as_ref()).unwrap().rows.len()
    }

    /// What the cell at `A1` is drawn as.
    pub(super) fn at(&self, place: &str) -> &'static str {
        let id = self.id(place);
        drawn(format!("cell-{}-{}.{}", self.step, id.row, id.column))
    }

    fn click(&self, cx: &mut VisualTestContext, place: &str) {
        press_drawn(cx, self.at(place).into());
    }

    fn wait(&self, cx: &mut VisualTestContext, place: &str, text: &str) {
        let row: usize = place[1..].parse().unwrap();
        wait_for(cx, &format!("{text:?} in {place}"), || {
            self.rows() >= row && self.text(place) == text
        });
        cx.run_until_parked();
    }

    fn done(&self) -> bool {
        self.now().answer.complete
    }

    pub(super) fn open<'a>(&self, cx: &'a mut TestAppContext) -> super::projects::Opened<'a> {
        let opened = open_ready_project(cx, self.dir.path(), &self.project);
        opened.3.update(|window, _| window.activate_window());
        open_planning(opened.3, &self.step);
        opened
    }
}

fn write(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    let item = cx.update(|_, cx| cx.read_from_clipboard());
    item.unwrap().text().unwrap_or_default()
}

#[gpui::test]
fn a_user_fills_in_a_table_with_the_keyboard(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    assert!(
        cx.debug_bounds(drawn(format!("table-row-{}-1", sheet.step)))
            .is_none(),
        "row numbers are for the author"
    );
    sheet.click(cx, "B2");
    write(cx, "1200");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "1200");
    // Enter went on to the cell below, and typing puts one letter in for each key.
    write(cx, "abc");
    keys(cx, "tab");
    sheet.wait(cx, "B3", "abc");
    assert!(sheet.cell("B3").is_misfit());
    // Tab passed by what is locked: from B3 to A4.
    write(cx, "Other");
    keys(cx, "enter");
    sheet.wait(cx, "A4", "Other");
    // Escape gives up what was typed.
    sheet.click(cx, "B2");
    write(cx, "9");
    keys(cx, "escape");
    let_refresh(cx);
    assert_eq!(sheet.text("B2"), "1200");
    sheet.click(cx, "B2");
    keys(cx, "f2 end 5 enter");
    sheet.wait(cx, "B2", "12005");
    // A title stays as it is.
    sheet.click(cx, "A2");
    write(cx, "x");
    keys(cx, "enter delete");
    let_refresh(cx);
    assert_eq!(sheet.text("A2"), "Stock");
    // Delete empties, and Ctrl+Z puts back.
    sheet.click(cx, "B2");
    keys(cx, "delete");
    sheet.wait(cx, "B2", "");
    keys(cx, "ctrl-z");
    sheet.wait(cx, "B2", "12005");
    let step = sheet.now();
    assert_eq!(step.table.unwrap().grid(None).rows.len(), 4);
    assert!(
        cx.debug_bounds(drawn(format!("project-step-{}", sheet.step)))
            .is_some()
    );
}

#[gpui::test]
fn a_table_is_complete_once_its_cells_are_filled_in(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let required = Part::Cells(vec![sheet.id("B2"), sheet.id("B3")]);
    sheet.edit(&[TableEdit::Set(required, Change::Required(true))]);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let done = format!("done-{}", sheet.step);
    let left = drawn(format!("project-table-open-{}", sheet.step));
    assert!(cx.debug_bounds(left).is_some());
    press_drawn(cx, done.clone());
    wait_for_row(cx, "project-error");
    assert!(!sheet.done());
    sheet.click(cx, "B2");
    write(cx, "5");
    keys(cx, "enter");
    write(cx, "many");
    // Ticking with a cell still open takes what is typed in it: not a number.
    press_drawn(cx, done.clone());
    sheet.wait(cx, "B3", "many");
    assert!(!sheet.done());
    sheet.click(cx, "B3");
    write(cx, "6");
    press_drawn(cx, done);
    wait_for(cx, "the step to be complete", || sheet.done());
    cx.run_until_parked();
    assert_eq!(sheet.text("B3"), "6");
    assert!(cx.debug_bounds(left).is_none());
    // A completed table takes no more changes.
    sheet.click(cx, "B3");
    write(cx, "7");
    keys(cx, "enter delete");
    let_refresh(cx);
    assert_eq!(sheet.text("B3"), "6");
}

#[gpui::test]
fn cells_are_copied_and_pasted_as_a_spreadsheet_does(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let text = "Cash\t1,234.50\nLoans\t7\nRent\t8\nTax\t9\n";
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.into())));
    sheet.click(cx, "A2");
    keys(cx, "ctrl-v");
    // More rows than there are: the last one repeats, so the table grows. A2 is locked.
    sheet.wait(cx, "B5", "9");
    assert_eq!(sheet.text("A2"), "Stock");
    assert_eq!(
        (sheet.text("B2"), sheet.text("A4")),
        ("1234.50".into(), "Rent".into())
    );
    // Copied as shown, from cells picked with Shift.
    sheet.click(cx, "A2");
    keys(cx, "shift-right shift-down ctrl-c");
    assert_eq!(clipboard(cx), "Stock\t1,234.50\r\nLoans\t7.00");
    // One value goes in all the cells picked with the mouse.
    let (from, to) = (sheet.at("B2"), sheet.at("B4"));
    let [from, to] = [from, to].map(|cell| cx.debug_bounds(cell).unwrap().center());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("3".into())));
    keys(cx, "ctrl-v");
    sheet.wait(cx, "B4", "3");
    assert_eq!(
        (sheet.text("B2"), sheet.text("B3")),
        ("3".into(), "3".into())
    );
    keys(cx, "ctrl-z");
    sheet.wait(cx, "B2", "1234.50");
}

#[gpui::test]
fn users_add_and_delete_rows_unless_the_author_keeps_them(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let add = format!("table-add-row-{}", sheet.step);
    press_drawn(cx, add.clone());
    wait_for(cx, "a fifth row", || sheet.rows() == 5);
    cx.run_until_parked();
    write(cx, "New");
    keys(cx, "enter");
    sheet.wait(cx, "A5", "New");
    right_click(cx, sheet.at("B5"));
    press_drawn(cx, "cell-menu-row-delete".into());
    wait_for(cx, "the row to go", || sheet.rows() == 4);
    cx.run_until_parked();
    keys(cx, "ctrl-z");
    sheet.wait(cx, "A5", "New");
    // The row with the author's title stays.
    right_click(cx, sheet.at("B2"));
    press_drawn(cx, "cell-menu-row-delete".into());
    let_refresh(cx);
    assert_eq!(sheet.rows(), 5);
    keys(cx, "escape");
    sheet.edit(&[TableEdit::FixRows(true)]);
    super::project_library::wait_until_gone_refreshing(cx, drawn(add));
    right_click(cx, sheet.at("B2"));
    assert!(cx.debug_bounds("cell-menu-copy").is_some());
    assert!(cx.debug_bounds("cell-menu-row-delete").is_none());
    assert!(
        cx.debug_bounds("cell-menu-cells-open").is_none(),
        "for the author"
    );
}

#[gpui::test]
fn an_author_makes_a_table(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Author");
    let list = planning_list(&project);
    let before = arke_project::load_checklist(&list).unwrap();
    let steps = |list: &arke_project::Checklist| -> Vec<Step> {
        list.groups
            .iter()
            .flat_map(|group| group.steps.clone())
            .collect()
    };
    let old: Vec<String> = steps(&before).into_iter().map(|step| step.id).collect();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &old[0]);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, "bar-add".into());
    press_drawn(cx, "bar-add-table".into());
    wait_for_row(cx, "project-table-size");
    press_drawn(cx, "table-size-2-3".into());
    let mut made = None;
    wait_for(cx, "the step to be added", || {
        let now = steps(&arke_project::load_checklist(&list).unwrap());
        made = now.into_iter().find(|step| !old.contains(&step.id));
        made.is_some()
    });
    let step = made.unwrap().id;
    let sheet = Sheet {
        dir,
        project,
        list,
        step,
    };
    let table = sheet.now().table.unwrap();
    assert_eq!((table.columns.len(), table.rows.len()), (2, 3));
    wait_for_row(cx, sheet.at("A1"));

    sheet.click(cx, "A1");
    write(cx, "Item");
    keys(cx, "tab");
    write(cx, "Amount");
    keys(cx, "enter");
    sheet.wait(cx, "B1", "Amount");
    // Users may change it all until the author locks it, here the row of the titles.
    assert!(sheet.cell("A1").is_open());
    right_click(cx, sheet.at("A1"));
    press_drawn(cx, "cell-menu-row".into());
    press_drawn(cx, "cell-menu-row-open".into());
    wait_for(cx, "the titles to be locked", || {
        !sheet.cell("B1").is_open()
    });
    cx.run_until_parked();
    assert!(sheet.cell("A2").is_open());

    right_click(cx, sheet.at("B2"));
    press_drawn(cx, "cell-menu-cells-required".into());
    wait_for(cx, "the cell to be required", || {
        sheet.cell("B2").setup.required == Some(true)
    });
    cx.run_until_parked();
    // A whole column by its letter, styled in the card.
    let column = sheet.id("B1").column;
    right_click(cx, drawn(format!("table-column-{}-{column}", sheet.step)));
    press_drawn(cx, "cell-menu-column".into());
    press_drawn(cx, "cell-menu-column-style".into());
    wait_for_row(cx, "project-cell-styles");
    press_drawn(cx, "cell-style-shape-percent".into());
    press_drawn(cx, "cell-style-for-row".into());
    press_drawn(cx, "cell-style-title".into());
    wait_for(cx, "the styles to be saved", || {
        let row = sheet.cell("A1").setup.preset == Some(Preset::Title);
        row && sheet.cell("B3").setup.shape == Some(Shape::Percent(0))
    });
    cx.run_until_parked();
    press_drawn(cx, "cell-style-close".into());
    assert!(cx.debug_bounds("project-cell-styles").is_none());

    // The row, the column and the table have menus of their own.
    right_click(cx, sheet.at("A2"));
    press_drawn(cx, "cell-menu-row".into());
    press_drawn(cx, "cell-menu-row-below".into());
    wait_for(cx, "the row", || sheet.rows() == 4);
    cx.run_until_parked();
    keys(cx, "ctrl-z");
    wait_for(cx, "the row to go", || sheet.rows() == 3);
    cx.run_until_parked();
    right_click(cx, sheet.at("A2"));
    press_drawn(cx, "cell-menu-table".into());
    press_drawn(cx, "cell-menu-table-rows".into());
    wait_for(cx, "the rows to be fixed", || {
        sheet.now().table.unwrap().grid(None).fixed_rows
    });
    cx.run_until_parked();
    // In user mode only the look is left of all this.
    press_drawn(cx, "bar-author-mode".into());
    assert!(
        cx.debug_bounds(drawn(format!("table-column-{}-{column}", sheet.step)))
            .is_none()
    );
    assert!(
        cx.debug_bounds(drawn(format!("table-add-row-{}", sheet.step)))
            .is_none()
    );
    sheet.click(cx, "B2");
    write(cx, "5%");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "5%");
}

#[gpui::test]
fn giving_up_a_filled_table_is_asked_about(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let kind = format!("step-type-{}", sheet.step);
    press_drawn(cx, kind.clone());
    press_drawn(cx, "step-type-yesno".into());
    wait_for_row(cx, "project-table-convert");
    press_drawn(cx, "table-convert-no".into());
    let_refresh(cx);
    assert!(sheet.now().table.is_some());
    press_drawn(cx, kind);
    press_drawn(cx, "step-type-yesno".into());
    press_drawn(cx, "table-convert-yes".into());
    wait_for(cx, "another type", || {
        sheet.now().answer_type == arke_project::AnswerType::YesNo
    });
    assert!(sheet.now().table.is_none());
}

#[gpui::test]
fn two_people_fill_in_one_table(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let eleni = colleague(&sheet.project);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    sheet.click(cx, "B2");
    write(cx, "1");
    let step = sheet.now();
    let mut entries = TableEntries::default();
    entries.write(step.table.as_ref().unwrap(), &sheet.id("B3"), "2");
    let patch = arke_project::StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: Some(AnswerValue::Table(entries)),
        comment: step.answer.comment.clone(),
        complete: false,
    };
    arke_project::save_answers(&sheet.list, &[patch], &eleni).unwrap();
    // Saved on top of what this window has not seen yet.
    keys(cx, "enter");
    sheet.wait(cx, "B2", "1");
    assert_eq!(sheet.text("B3"), "2");
    // Quickly one after the other: each entry stays.
    for text in ["4", "5", "6"] {
        write(cx, text);
        keys(cx, "enter up");
    }
    sheet.wait(cx, "B3", "6");
    let_refresh(cx);
    assert_eq!(
        (sheet.text("B2"), sheet.text("B3")),
        ("1".into(), "6".into())
    );
    assert!(cx.debug_bounds("project-error").is_none());
}

impl Sheet {
    /// Somebody else enters `text` in a cell. With `complete` they tick the step too.
    fn enter_as(&self, who: &arke_project::Actor, place: &str, text: &str, complete: bool) {
        let step = self.now();
        let mut entries = match &step.answer.value {
            Some(AnswerValue::Table(entries)) => entries.clone(),
            _ => TableEntries::default(),
        };
        entries.write(step.table.as_ref().unwrap(), &self.id(place), text);
        let patch = arke_project::StepPatch {
            step_id: step.id.clone(),
            expected_revision: step.answer.revision,
            value: Some(AnswerValue::Table(entries)),
            comment: step.answer.comment.clone(),
            complete,
        };
        arke_project::save_answers(&self.list, &[patch], who).unwrap();
    }
}

/// Clicks without waiting for what goes on in the background.
fn click_at_once(position: gpui::Point<gpui::Pixels>, window: &mut gpui::Window, cx: &mut App) {
    let (modifiers, button) = (Modifiers::none(), MouseButton::Left);
    let down = gpui::MouseDownEvent {
        position,
        modifiers,
        button,
        click_count: 1,
        first_mouse: false,
    };
    let up = gpui::MouseUpEvent {
        position,
        modifiers,
        button,
        click_count: 1,
    };
    window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
    window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
}

/// Who ticks a step signs for the figures in it: not for one that came while they did.
#[gpui::test]
fn a_step_is_not_completed_over_figures_that_were_not_seen(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let eleni = colleague(&sheet.project);
    sheet.enter_as(&eleni, "B2", "100", false);
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let done = format!("done-{}", sheet.step);
    // What is entered here is saved all the same.
    sheet.click(cx, "B3");
    write(cx, "7");
    let at = cx.debug_bounds(drawn(done.clone())).unwrap().center();
    // This window has no time to see it.
    sheet.enter_as(&eleni, "B2", "900", false);
    cx.update(|window, cx| click_at_once(at, window, cx));
    sheet.wait(cx, "B3", "7");
    let_refresh(cx);
    assert!(!sheet.done());
    let said = ws.read_with(cx, Workspace::project_errors_for_test);
    assert_eq!(said, [t!("project.changed_before_tick")]);
    assert_eq!(sheet.shown(cx, "B2"), "900.00");
    // Now they have.
    press_drawn(cx, done);
    wait_for(cx, "the step to be complete", || sheet.done());
    cx.run_until_parked();
    assert_eq!(sheet.text("B2"), "900");
    assert!(cx.debug_bounds("project-error").is_none());
}

/// The same when the tab closes before the first try came back.
#[gpui::test]
fn a_tick_that_closing_saves_is_not_for_figures_that_were_not_seen(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let eleni = colleague(&sheet.project);
    sheet.enter_as(&eleni, "B2", "100", false);
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let done = cx
        .debug_bounds(drawn(format!("done-{}", sheet.step)))
        .unwrap()
        .center();
    sheet.enter_as(&eleni, "B2", "900", false);
    cx.update(|window, cx| {
        click_at_once(done, window, cx);
        ws.update(cx, |ws, cx| ws.close_tab(ws.active, window, cx));
    });
    cx.run_until_parked();
    assert_eq!((sheet.done(), sheet.text("B2")), (false, "900".into()));
}

/// What somebody else put in the cell that is written in is told, and can be brought back.
#[gpui::test]
fn an_entry_that_another_took_the_place_of_is_told(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let eleni = colleague(&sheet.project);
    sheet.enter_as(&eleni, "B2", "100", false);
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let notice = |cx: &mut VisualTestContext| ws.read_with(cx, Workspace::project_notice_for_test);
    sheet.click(cx, "B2");
    write(cx, "120");
    sheet.enter_as(&eleni, "B2", "150", false);
    let_refresh(cx);
    assert_eq!(notice(cx), None);
    keys(cx, "enter");
    sheet.wait(cx, "B2", "120");
    let said = notice(cx).unwrap();
    assert!(said.contains("150"), "{said}");
    keys(cx, "ctrl-z");
    sheet.wait(cx, "B2", "150");
}

/// Its author did not lock the cells: that is not why a signed table takes no entries.
#[gpui::test]
fn a_signed_table_says_that_it_is_signed(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (root, me) = (&sheet.project.root, project_actor());
    arke_project::set_sign_mark(root, &sheet.list, &me, "preparer", true).unwrap();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let notice = |cx: &mut VisualTestContext| ws.read_with(cx, Workspace::project_notice_for_test);
    sheet.click(cx, "B2");
    write(cx, "5");
    let signed = t!("project.list_signed").into_owned();
    assert_eq!(notice(cx).as_ref(), Some(&signed));
    arke_project::unlock_checklist(&sheet.list, "", &me).unwrap();
    let_refresh(cx);
    sheet.click(cx, "A2");
    write(cx, "5");
    assert_eq!(notice(cx), Some(t!("table.cell_locked").into_owned()));
    super::projects::become_role(&sheet.project, arke_project::Role::Viewer);
    cx.deactivate_window();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    let_refresh(cx);
    sheet.click(cx, "B2");
    write(cx, "5");
    assert_eq!(notice(cx), Some(t!("project.answer_locked").into_owned()));
    assert_eq!(sheet.text("B2"), "");
}

/// In a table without names for its cells, none are said. Either way the first one is gone to.
#[gpui::test]
fn completing_a_table_goes_to_the_first_cell_to_fill_in(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let errors = |cx: &mut VisualTestContext| {
        ws.read_with(cx, Workspace::project_errors_for_test)
            .join(" ")
    };
    let done = format!("done-{}", sheet.step);
    let first = t!("table.first_picked").into_owned();
    // Nothing is marked: any cell will do.
    press_drawn(cx, done.clone());
    assert_eq!(errors(cx), t!("project.answer_first"));
    let required = Part::Cells(vec![sheet.id("B3"), sheet.id("B4")]);
    sheet.edit(&[TableEdit::Set(required, Change::Required(true))]);
    let_refresh(cx);
    press_drawn(cx, done.clone());
    let count = t!("table.fill_first_count", count = 2);
    assert_eq!(errors(cx), format!("{count} {first}"));
    // What is typed goes in the cell that is picked.
    write(cx, "many");
    keys(cx, "enter");
    sheet.wait(cx, "B3", "many");
    press_drawn(cx, done.clone());
    let one = t!("table.fill_first_count", count = 1);
    let wrong = t!("table.not_numbers_count", count = 1);
    assert_eq!(errors(cx), format!("{one} {wrong} {first}"));
    sheet.edit(&[TableEdit::ShowFormulas(true)]);
    let_refresh(cx);
    press_drawn(cx, done);
    let said = errors(cx);
    assert!(said.contains("B3") && said.contains("B4"), "{said}");
    write(cx, "7");
    keys(cx, "enter");
    sheet.wait(cx, "B3", "7");
}

#[gpui::test]
fn a_long_table_draws_the_rows_in_view(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let rows: Vec<Vec<String>> = (0..300).map(|ix| vec![format!("Row {ix}")]).collect();
    let at = sheet.id("A3");
    sheet.edit(&[TableEdit::Paste {
        at,
        cells: rows,
        brought: arke_project::Brought::default(),
    }]);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    let step = sheet.now();
    let grid = step.grid(None).unwrap();
    let names: Vec<&'static str> = grid
        .rows
        .iter()
        .map(|row| {
            let id = &row.cells[0].id;
            drawn(format!("cell-{}-{}.{}", sheet.step, id.row, id.column))
        })
        .collect();
    let drawn_rows = |cx: &mut VisualTestContext| {
        let ixs = (0..names.len()).filter(|ix| cx.debug_bounds(names[*ix]).is_some());
        ixs.collect::<Vec<_>>()
    };
    let first = drawn_rows(cx);
    assert!(
        first.contains(&0) && first.len() < 150,
        "{} rows",
        first.len()
    );
    // Ctrl+End goes to the last one, which is scrolled to and drawn.
    sheet.click(cx, "A2");
    keys(cx, "ctrl-end");
    for _ in 0..4 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    let view = cx.debug_bounds("project-body").unwrap();
    let last = cx.debug_bounds(names[names.len() - 1]).unwrap();
    assert!(
        last.bottom() <= view.bottom() + gpui::px(1.),
        "{last:?} in {view:?}"
    );
    let end = drawn_rows(cx);
    assert!(end.len() < 150 && !end.contains(&20), "{} rows", end.len());
    let gaps = end.windows(2).filter(|pair| pair[1] != pair[0] + 1).count();
    assert_eq!(gaps, 0, "{end:?}");
}

#[gpui::test]
fn tables_of_a_library_can_be_tried_out(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let me = project_actor();
    let docs = arke_project::docs_dir(&root);
    let list = arke_project::create_checklist(&root, &docs, "Scope", &me).unwrap();
    let made = arke_project::add_table_step(&list, None, 2, 2, &me).unwrap();
    let step = made.groups[0].steps.last().unwrap().id.clone();
    let project = arke_project::load_project(&root).unwrap();
    let sheet = Sheet {
        dir,
        project,
        list,
        step,
    };
    let (_ws, _view, _shell, cx) = open_design(cx, sheet.dir.path());
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "project-row-Scope.list");
    open_row(cx, "project-row-Scope.list");
    wait_for_row(cx, sheet.at("A1"));
    sheet.click(cx, "A1");
    write(cx, "Title");
    keys(cx, "enter");
    sheet.wait(cx, "A1", "Title");
    press_drawn(cx, format!("table-try-{}", sheet.step));
    sheet.click(cx, "B2");
    write(cx, "tried");
    keys(cx, "enter");
    let tried = || {
        let mut held = arke_project::load_checklist(&sheet.list).unwrap();
        arke_project::show_trial(&sheet.list, &mut held);
        held.step(&sheet.step).unwrap().answer.value.clone()
    };
    wait_for(cx, "the entry to be tried out", || tried().is_some());
    assert_eq!(sheet.now().answer.value, None, "nothing is saved");
    assert_eq!(sheet.text("B2"), "");
}

#[gpui::test]
fn what_is_typed_in_a_cell_is_saved_when_the_checklist_closes(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    sheet.click(cx, "B2");
    write(cx, "77");
    press_drawn(cx, "bar-author-mode".into());
    sheet.wait(cx, "B2", "77");
    sheet.click(cx, "A3");
    write(cx, "Cash");
    press_drawn(cx, "project-close-corner".into());
    sheet.wait(cx, "A3", "Cash");
    let shown = crate::workspace::project::preview_markdown(
        &sheet.list,
        &arke_project::NumberStyle::default(),
    );
    let shown = shown.unwrap();
    assert!(shown.contains("| Item | Amount |"), "{shown}");
    assert!(shown.contains("| Stock | 77.00 |"), "{shown}");
}

impl Sheet {
    /// The formula in a cell, as it is typed.
    fn formula(&self, place: &str) -> String {
        let list = arke_project::load_checklist(&self.list).unwrap();
        let cell = self.cell(place);
        let style = arke_project::NumberStyle::default();
        let book = arke_project::Book::of_lists([&list]);
        book.typed(&self.step, &cell.id, &cell.text, &style)
    }

    fn wait_formula(&self, cx: &mut VisualTestContext, place: &str, typed: &str) {
        wait_for(cx, &format!("{typed} in {place}"), || {
            self.formula(place) == typed
        });
        cx.run_until_parked();
    }

    /// Copies a cell to see what is shown in it.
    fn shown(&self, cx: &mut VisualTestContext, place: &str) -> String {
        self.click(cx, place);
        keys(cx, "ctrl-c");
        clipboard(cx)
    }
}

#[gpui::test]
fn an_author_types_and_points_formulas(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "A4");
    write(cx, "10");
    keys(cx, "enter");
    sheet.wait(cx, "A4", "10");
    // Clicked cells go where the formula has a place for one, and in place of the last clicked.
    sheet.click(cx, "B4");
    write(cx, "=");
    sheet.click(cx, "A3");
    sheet.click(cx, "A4");
    write(cx, "*2");
    keys(cx, "enter");
    sheet.wait_formula(cx, "B4", "=A4*2");
    assert!(
        !sheet.cell("B4").is_open(),
        "its author's formula is locked"
    );
    assert_eq!(sheet.shown(cx, "B4"), "20.00");
    // One that cannot be read stays to be put right.
    sheet.click(cx, "A3");
    write(cx, "=B4+(");
    keys(cx, "enter");
    write(cx, "1)");
    keys(cx, "enter");
    sheet.wait_formula(cx, "A3", "=B4+(1)");
    assert_eq!(sheet.shown(cx, "A3"), "21");
    // Copied, it takes from the cells as far from it as before; undone, it is gone.
    sheet.click(cx, "B4");
    keys(cx, "ctrl-c");
    sheet.click(cx, "B3");
    keys(cx, "ctrl-v");
    sheet.wait_formula(cx, "B3", "=A3*2");
    assert_eq!(sheet.shown(cx, "B3"), "42.00");
    keys(cx, "ctrl-z");
    wait_for(cx, "the formula to go", || sheet.formula("B3") != "=A3*2");
}

#[gpui::test]
fn a_formula_fills_a_column_and_follows_what_users_enter(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let first = sheet.now();
    let me = project_actor();
    let table = first.table.unwrap();
    let (last_row, last) = (table.rows.last().unwrap(), table.columns.last().unwrap());
    let cell = CellId::new(&last_row.id, &last.id);
    let edits = [TableEdit::InsertColumn {
        beside: cell.column,
        after: true,
    }];
    arke_project::edit_table(&sheet.list, &sheet.step, &edits, &me).unwrap();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let new = char::from(b'A' + u8::try_from(table.columns.len()).unwrap());
    let at = |row: usize| format!("{new}{row}");
    sheet.click(cx, &at(1));
    write(cx, "Double");
    keys(cx, "enter");
    sheet.wait(cx, &at(1), "Double");
    right_click(cx, sheet.at(&at(2)));
    press_drawn(cx, "cell-menu-column".into());
    press_drawn(cx, "cell-menu-column-formula".into());
    write(cx, "B2*2");
    keys(cx, "enter");
    sheet.wait_formula(cx, &at(3), "=B3*2");
    assert_eq!(sheet.formula(&at(2)), "=B2*2");
    assert_eq!(sheet.text(&at(1)), "Double", "the title stays");
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    write(cx, "21");
    keys(cx, "enter");
    assert_eq!(sheet.shown(cx, &at(2)), "42.00");
    // Locked for users.
    sheet.click(cx, &at(2));
    write(cx, "5");
    assert_eq!(sheet.formula(&at(2)), "=B2*2");
    let shown = crate::workspace::project::preview_markdown(
        &sheet.list,
        &arke_project::NumberStyle::default(),
    );
    assert!(shown.unwrap().contains("| 42.00 |"));
}

#[gpui::test]
fn a_formula_that_cannot_be_read_is_not_left_behind(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "A3");
    write(cx, "=B2+(");
    press_drawn(cx, "project-close-corner".into());
    // It is still open there, to be put right.
    write(cx, "1)");
    keys(cx, "enter");
    sheet.wait_formula(cx, "A3", "=B2+(1)");
    // Cut out, a formula takes what it took before.
    sheet.click(cx, "A3");
    keys(cx, "ctrl-x");
    wait_for(cx, "the formula to go", || sheet.text("A3").is_empty());
    sheet.click(cx, "A4");
    keys(cx, "ctrl-v");
    sheet.wait_formula(cx, "A4", "=B2+(1)");
    // Pasted again, it is a copy: it takes from the cells as far from it as before.
    sheet.click(cx, "A2");
    keys(cx, "ctrl-v");
    sheet.wait_formula(cx, "A2", "=B1+(1)");
}

/// Nothing leaves the open checklist, or signs it, over the head of a formula that cannot be read.
#[gpui::test]
fn a_formula_that_cannot_be_read_holds_up_what_would_lose_it(cx: &mut TestAppContext) {
    const LIST: &str = "project-row-Planning.list";
    let sheet = Sheet::new();
    let (root, me) = (&sheet.project.root, project_actor());
    arke_project::create_checklist(root, &arke_project::docs_dir(root), "Loans", &me).unwrap();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    wait_for_row(cx, "project-row-Loans.list");
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "A3");
    write(cx, "=B2+(");
    open_sign_menu(cx, LIST);
    press_drawn(cx, "project-menu-sign-preparer".into());
    assert!(!arke_project::list_is_locked(root, &sheet.list));
    // It goes on where it was, every time.
    write(cx, "1+(");
    for (row, item) in [
        ("project-row-Loans.list", "project-menu-open"),
        (LIST, "project-menu-open-tab"),
    ] {
        right_click(cx, row);
        press_drawn(cx, "project-menu-open-sub".into());
        wait_for_row(cx, item);
        press_drawn(cx, item.into());
        assert!(cx.debug_bounds("project-tree").is_some());
        write(cx, "1+(");
    }
    right_click(cx, LIST);
    press_drawn(cx, "project-menu-rename".into());
    wait_for_row(cx, "place-rename-box");
    write(cx, "Other");
    keys(cx, "enter");
    assert!(sheet.list.exists(), "it keeps its name for now");
    write(cx, "1+(1)))))");
    keys(cx, "enter");
    sheet.wait_formula(cx, "A3", "=B2+(1+(1+(1+(1+(1)))))");
}

/// Takes the file of the checklist away while `doing`, as a server does that cannot be reached.
fn while_away(cx: &mut VisualTestContext, list: &Path, doing: impl FnOnce(&mut VisualTestContext)) {
    let away = list.with_extension("away");
    std::fs::rename(list, &away).unwrap();
    doing(cx);
    std::fs::rename(&away, list).unwrap();
}

#[gpui::test]
fn a_change_of_a_table_waits_until_it_can_be_written(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    write(cx, "5");
    while_away(cx, &sheet.list, |cx| {
        keys(cx, "enter");
        assert!(cx.debug_bounds("project-error").is_some(), "it says so");
    });
    // Those made since come after it, and it is taken back after they are.
    write(cx, "6");
    let_refresh(cx);
    sheet.wait(cx, "B2", "5");
    assert!(cx.debug_bounds("project-error").is_none());
    keys(cx, "enter");
    sheet.wait(cx, "B3", "6");
    keys(cx, "ctrl-z");
    sheet.wait(cx, "B3", "");
    assert_eq!(sheet.text("B2"), "5");
}

/// A program that keeps folders the same on several computers takes a file away for a moment. One
/// that stays away is closed.
#[gpui::test]
fn a_checklist_that_is_back_in_a_moment_stays_open(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let cell = sheet.at("A1");
    let read_again = |cx: &mut VisualTestContext, name: &str| {
        let docs = arke_project::docs_dir(&sheet.project.root);
        arke_project::create_checklist(&sheet.project.root, &docs, name, &project_actor()).unwrap();
        let row = drawn(format!("project-row-{name}.list"));
        ws.update_in(cx, |ws, window, cx| {
            ws.read_project_again_for_test(window, cx);
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        // The clock stands still, so the file is not away for long.
        while cx.debug_bounds(row).is_none() {
            assert!(Instant::now() < deadline, "{row} is listed");
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    while_away(cx, &sheet.list, |cx| {
        read_again(cx, "Second");
        assert!(cx.debug_bounds(cell).is_some());
    });
    let_refresh(cx);
    assert!(cx.debug_bounds(cell).is_some());
    assert!(cx.debug_bounds("project-error").is_none());

    while_away(cx, &sheet.list, |cx| {
        read_again(cx, "Third");
        let deadline = Instant::now() + Duration::from_secs(20);
        while cx.debug_bounds(cell).is_some() {
            assert!(Instant::now() < deadline, "it is closed");
            let_refresh(cx);
        }
        assert!(cx.debug_bounds("project-error").is_some(), "it says so");
    });
}

/// A change of what somebody else deleted can never be written: that is said, and the next one
/// does not wait for it.
#[gpui::test]
fn a_change_that_can_never_be_written_is_given_up(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let last = sheet.id("B4");
    sheet.click(cx, "B4");
    write(cx, "5");
    sheet.edit(&[TableEdit::DeleteRows(vec![last.row])]);
    keys(cx, "enter");
    assert!(cx.debug_bounds("project-error").is_some());
    sheet.click(cx, "B2");
    write(cx, "6");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "6");
    assert_eq!(sheet.rows(), 3);
}

#[gpui::test]
fn a_change_that_waits_goes_along_when_the_checklist_moves(cx: &mut TestAppContext) {
    let mut sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    write(cx, "5");
    while_away(cx, &sheet.list, |cx| keys(cx, "enter"));
    // Where the project was read meanwhile, it is not listed at once.
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.debug_bounds("project-row-Planning.list").is_none() {
        assert!(Instant::now() < deadline, "it is listed again");
        let_refresh(cx);
    }
    right_click(cx, "project-row-Planning.list");
    press_drawn(cx, "project-menu-cut".into());
    right_click(cx, "project-row-Fieldwork");
    press_drawn(cx, "project-menu-paste".into());
    let docs = arke_project::docs_dir(&sheet.project.root);
    sheet.list = docs.join("Fieldwork").join("Planning.list");
    wait_for(cx, "the checklist is moved", || sheet.list.exists());
    let_refresh(cx);
    sheet.wait(cx, "B2", "5");
}

/// What was typed beside an answer waits just as a change of a table does.
#[gpui::test]
fn a_comment_is_kept_when_its_checklist_was_closed(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    type_comment(cx, &sheet.step, "Seen");
    while_away(cx, &sheet.list, |cx| {
        press_drawn(cx, "project-close-corner".into());
    });
    let comment = || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        list.step(&sheet.step).unwrap().answer.comment.clone()
    };
    assert_eq!(comment(), "");
    let_refresh(cx);
    wait_for(cx, "the comment is saved", || comment() == "Seen");
}

/// A program that keeps folders the same on several computers can take a file away and put it back.
#[gpui::test]
fn what_was_typed_is_saved_once_a_checklist_that_was_gone_is_back(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    type_comment(cx, &sheet.step, "Seen");
    while_away(cx, &sheet.list, |cx| {
        let docs = arke_project::docs_dir(&sheet.project.root);
        std::fs::write(docs.join("later.txt"), "later").unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        let step = drawn(format!("project-step-{}", sheet.step));
        while cx.debug_bounds(step).is_some() {
            assert!(Instant::now() < until, "it is still open");
            cx.executor().advance_clock(Duration::from_millis(400));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let_refresh(cx);
    wait_for(cx, "the comment is saved", || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        list.step(&sheet.step).unwrap().answer.comment == "Seen"
    });
}

/// Nothing can be saved later once Slide has quit, so it waits for a moment.
#[gpui::test]
fn what_was_typed_is_saved_as_slide_quits_though_its_file_is_in_use(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, window) = sheet.open(cx);
    type_comment(window, &sheet.step, "Seen");
    let away = sheet.list.with_extension("away");
    std::fs::rename(&sheet.list, &away).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            std::fs::rename(&away, &sheet.list).unwrap();
        });
        window.quit();
    });
    let list = arke_project::load_checklist(&sheet.list).unwrap();
    assert_eq!(list.step(&sheet.step).unwrap().answer.comment, "Seen");
}

/// A checklist that cannot be read is named, and what takes from it says so.
#[gpui::test]
fn a_formula_says_that_what_it_takes_from_cannot_be_read(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    let root = &sheet.project.root;
    let docs = arke_project::docs_dir(root);
    let other = arke_project::create_checklist(root, &docs, "Other", &me).unwrap();
    let list = arke_project::add_table_step(&other, None, 1, 1, &me).unwrap();
    let taken = list.groups.last().unwrap().steps.last().unwrap();
    let cell = taken.grid(None).unwrap().rows[0].cells[0].id.clone();
    let amount = TableEdit::Write(vec![(cell.clone(), "5".into())]);
    arke_project::edit_table(&other, &taken.id, &[amount], &me).unwrap();
    let formula = format!("=IFERROR(⟦{}!{}.{}⟧,0)", taken.id, cell.row, cell.column);
    sheet.edit(&[TableEdit::Write(vec![(sheet.id("B2"), formula)])]);

    let (ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    assert_eq!(sheet.shown(cx, "B2"), "5.00");
    let whole = std::fs::read(&other).unwrap();
    std::fs::write(&other, &whole[..whole.len() / 2]).unwrap();
    wait_for_word(&ws, cx, "Other.list", true);
    assert_eq!(sheet.shown(cx, "B2"), "#N/A");
    std::fs::write(&other, whole).unwrap();
    wait_for_word(&ws, cx, "Other.list", false);
    assert_eq!(sheet.shown(cx, "B2"), "5.00");
}

/// Runs `doing` while nothing can be written to the history of the project.
fn without_history(root: &Path, doing: impl FnOnce()) {
    let history = root.join(arke_project::DATA_DIR).join("history");
    let away = history.with_file_name("history-away");
    std::fs::rename(&history, &away).unwrap();
    std::fs::write(&history, "").unwrap();
    doing();
    std::fs::remove_file(&history).unwrap();
    std::fs::rename(&away, &history).unwrap();
}

/// Waits until the page says that the history lacks something, or no longer does.
fn wait_for_lack(cx: &mut VisualTestContext, lacks: bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while cx.debug_bounds("project-history-lack").is_some() != lacks {
        assert!(Instant::now() < until, "lacks something: {}", !lacks);
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
    }
}

fn in_history(root: &Path) -> usize {
    arke_project::load_history(root).unwrap().len()
}

#[gpui::test]
fn what_the_history_could_not_take_is_told_and_written_later(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let root = sheet.project.root.clone();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "project-history".into());
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    write(cx, "5");
    let was = in_history(&root);
    without_history(&root, || {
        keys(cx, "enter");
        sheet.wait(cx, "B2", "5");
        wait_for_lack(cx, true);
    });
    assert_eq!(in_history(&root), was);
    let_refresh(cx);
    wait_for(cx, "it is in the history", || in_history(&root) > was);
    wait_for_lack(cx, false);
}

#[gpui::test]
fn what_the_history_could_not_take_is_written_as_slide_quits(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let root = sheet.project.root.clone();
    let (_ws, _view, _shell, window) = sheet.open(cx);
    let was = in_history(&root);
    type_comment(window, &sheet.step, "Seen");
    std::thread::scope(|scope| {
        let (tell, told) = std::sync::mpsc::channel();
        let root = &root;
        scope.spawn(move || {
            without_history(root, || {
                tell.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(1000));
            });
        });
        told.recv().unwrap();
        window.quit();
    });
    assert!(in_history(&root) > was);
}

#[gpui::test]
fn a_change_of_a_table_is_kept_when_its_checklist_was_closed(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    write(cx, "5");
    while_away(cx, &sheet.list, |cx| {
        press_drawn(cx, "project-close-corner".into());
    });
    let_refresh(cx);
    sheet.wait(cx, "B2", "5");
}

/// A change that is being written when the tab closes is in the file once it is closed, and only
/// once.
#[gpui::test]
fn closing_the_tab_waits_for_the_change_being_written(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    write(cx, "5");
    // Neither waits for what goes on in the background.
    cx.update(|window, cx| {
        window.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx);
    });
    assert_eq!(sheet.text("B2"), "", "it is on its way");
    cx.update(|window, cx| {
        ws.update(cx, |ws, cx| ws.close_tab(ws.active, window, cx));
    });
    assert_eq!(sheet.text("B2"), "5");
    let writes = || {
        let events = arke_project::load_history(&sheet.project.root).unwrap();
        let writes = events.iter().filter(|event| event.action == "edit_table");
        writes.count()
    };
    let before = writes();
    cx.run_until_parked();
    assert_eq!(writes(), before);
}

/// A formula that cannot be read is not in the file, so the list of operations says that it is lost.
#[gpui::test]
fn a_formula_that_cannot_be_read_is_told_when_its_tab_closes(cx: &mut TestAppContext) {
    use crate::op_center::{JobState, OpCenter};
    let sheet = Sheet::new();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    write(cx, "=SUM(");
    ws.update_in(cx, |ws, window, cx| ws.close_tab(ws.active, window, cx));
    cx.run_until_parked();
    let told = cx.update(|_, cx| {
        let job = OpCenter::jobs(cx).last()?;
        Some((job.verb, matches!(job.state, JobState::Failed(_))))
    });
    assert_eq!(told, Some(("op.save_changes", true)));
    assert_eq!(sheet.text("B2"), "");
}

/// The builder takes over the open cell with all that it writes, and leaves it as it was.
#[gpui::test]
fn the_builder_goes_on_with_the_open_cell(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let builder = format!("table-fx-{}", sheet.step);
    for (place, text) in [("B2", "3"), ("B3", "4"), ("B4", "5"), ("A3", "old")] {
        sheet.click(cx, place);
        write(cx, text);
        keys(cx, "enter");
        sheet.wait(cx, place, text);
    }
    // A whole formula over an old text: closing the window and the cell keeps the old one.
    sheet.click(cx, "A3");
    write(cx, "=B2");
    press_drawn(cx, builder.clone());
    keys(cx, "escape");
    assert!(cx.debug_bounds("formula-builder").is_none());
    keys(cx, "escape");
    let_refresh(cx);
    assert_eq!(sheet.text("A3"), "old");
    sheet.click(cx, "A3");
    keys(cx, "delete");
    sheet.wait(cx, "A3", "");
    // In all empty rows: the window writes it in each.
    right_click(cx, sheet.at("A2"));
    press_drawn(cx, "cell-menu-column".into());
    press_drawn(cx, "cell-menu-column-formula".into());
    press_drawn(cx, builder.clone());
    write(cx, "B3*2");
    // Tab goes on to the signs, and from there to the search of the window.
    keys(cx, "tab tab");

    write(cx, "xlook");
    assert!(cx.debug_bounds("builder-fn-SUM").is_none());
    assert!(cx.debug_bounds("builder-fn-XLOOKUP").is_some());
    press_drawn(cx, "builder-save".into());
    sheet.wait_formula(cx, "A4", "=B4*2");
    // A formula that is taken away is gone.
    sheet.click(cx, "A4");
    press_drawn(cx, builder);
    keys(cx, "ctrl-a backspace enter");
    sheet.wait(cx, "A4", "");
    assert_eq!(sheet.formula("A3"), "=B3*2");
}

impl Sheet {
    fn rules(&self) -> Vec<StepRule> {
        self.now().rules
    }

    /// Whether the cell is drawn with the sign that rules can hide it. Without a row or a column
    /// it is the one at the letter or the number.
    fn is_marked(
        &self,
        cx: &mut VisualTestContext,
        row: Option<&str>,
        column: Option<&str>,
    ) -> bool {
        let (row, column) = (row.unwrap_or_default(), column.unwrap_or_default());
        let id = drawn(format!("table-hides-{}-{row}.{column}", self.step));
        cx.debug_bounds(id).is_some()
    }
}

/// The rule for a row is written from the row's menu, and does its work when a user fills in the
/// table.
#[gpui::test]
fn a_row_gets_a_rule_from_its_menu(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let required = Part::Cells(vec![sheet.id("B4")]);
    sheet.edit(&[TableEdit::Set(required, Change::Required(true))]);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let menu = |cx: &mut VisualTestContext| {
        right_click(cx, sheet.at("B4"));
        press_drawn(cx, "cell-menu-row".into());
        press_drawn(cx, "cell-menu-row-rules".into());
    };
    menu(cx);
    // Nothing was written, so there is nothing to save.
    press_drawn(cx, "rule-save".into());
    cx.run_until_parked();
    assert!(cx.debug_bounds("project-rule-edit").is_none());
    assert!(sheet.rules().is_empty());

    menu(cx);
    press_drawn(cx, "rule-add".into());
    assert!(
        cx.debug_bounds("rule-problem").is_some(),
        "its own table needs a cell"
    );
    press_drawn(cx, "rule-cell".into());
    write(cx, "Z9");
    press_drawn(cx, "rule-when-at-most".into());
    press_drawn(cx, "rule-value".into());
    write(cx, "5%");
    press_drawn(cx, "rule-save".into());
    assert!(cx.debug_bounds("rule-problem").is_some(), "no such cell");
    press_drawn(cx, "rule-cell".into());
    keys(cx, "ctrl-a");
    write(cx, "b2");
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "the rule to be saved", || !sheet.rules().is_empty());
    cx.run_until_parked();
    let last = sheet.id("B4");
    let rules = sheet.rules();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].when, RuleWhen::AtMost("5%".into()));
    assert_eq!(rules[0].cell, Some(sheet.id("B2")));
    let row = Spot {
        step: sheet.step.clone(),
        row: Some(last.row.clone()),
        column: None,
    };
    assert_eq!(rules[0].spots, [row]);
    assert!(sheet.is_marked(cx, Some(&last.row), None));
    assert!(!sheet.is_marked(cx, Some(&last.row), Some(&last.column)));

    // Changing it again: what was written is there.
    menu(cx);
    press_drawn(cx, "rule-change-0".into());
    press_drawn(cx, "rule-when-less".into());
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "the rule to be changed", || {
        sheet.rules()[0].when == RuleWhen::Less("5%".into())
    });
    assert_eq!(sheet.rules().len(), 1);
    assert_eq!(sheet.rules()[0].cell, Some(sheet.id("B2")));

    press_drawn(cx, "bar-author-mode".into());
    assert!(!sheet.is_marked(cx, Some(&last.row), None));
    sheet.click(cx, "A4");
    write(cx, "Other");
    keys(cx, "enter");
    sheet.wait(cx, "A4", "Other");
    assert_eq!(sheet.shown(cx, "A4"), "Other");
    let done = format!("done-{}", sheet.step);
    press_drawn(cx, done.clone());
    assert!(!sheet.done(), "a cell of the row has to be filled in");
    sheet.click(cx, "B2");
    write(cx, "4%");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "4%");
    // The row is empty now, and nobody can write in it.
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    assert_eq!(sheet.shown(cx, "A4"), "");
    sheet.click(cx, "A4");
    write(cx, "x");
    keys(cx, "enter delete");
    let_refresh(cx);
    assert_eq!(sheet.text("A4"), "Other", "it is only out of sight");
    press_drawn(cx, done);
    wait_for(cx, "the step to be complete", || sheet.done());
}

/// A question's rule hides parts of tables that are written as formulas call them.
#[gpui::test]
fn a_question_hides_a_column_of_a_table(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    let made = arke_project::add_step(&sheet.list, None, &me).unwrap();
    let steps = || made.groups.iter().flat_map(|group| &group.steps);
    let ask = steps().last().unwrap().id.clone();
    let update = |id: &str, code: &str, answer| {
        arke_project::update_step(&sheet.list, id, code, "Do it", answer, &me).unwrap();
    };
    update(&ask, "ASK", AnswerType::YesNo);
    update(&sheet.step, "MAT, 4", AnswerType::Table);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    super::project_rules::open_rules(cx, &ask);
    assert!(
        cx.debug_bounds("rule-cell").is_none(),
        "it has no table of its own"
    );
    press_drawn(cx, "rule-when-no".into());
    press_drawn(cx, "rule-spot".into());
    write(cx, "'MAT, 4'!Q");
    press_drawn(cx, "rule-spot-add".into());
    assert!(cx.debug_bounds("rule-problem").is_some());
    press_drawn(cx, "rule-spot".into());
    keys(cx, "ctrl-a");
    write(cx, "'MAT, 4'!B, 'MAT, 4'!A3");
    keys(cx, "enter");
    assert!(cx.debug_bounds("rule-spot-1").is_some());
    press_drawn(cx, "rule-spot-1".into());
    press_drawn(cx, "rule-save".into());
    let rules = || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        list.step(&ask).unwrap().rules.clone()
    };
    wait_for(cx, "the rule to be saved", || !rules().is_empty());
    cx.run_until_parked();
    let column = sheet.id("B1").column;
    let spots = rules().remove(0).spots;
    assert_eq!(spots.len(), 1, "one of the two was unticked");
    assert_eq!(spots[0].column.as_ref(), Some(&column));
    assert!(sheet.is_marked(cx, None, Some(&column)));
}

/// A rule for the cells of a whole row, from the menu at its number, is one for the row. The
/// number also has the sign if each cell has a rule of its own.
#[gpui::test]
fn the_number_of_a_row_shows_that_it_has_rules(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let row = sheet.id("A3").row;
    right_click(cx, drawn(format!("table-row-{}-{row}", sheet.step)));
    press_drawn(cx, "cell-menu-cells-rules".into());
    // Only a condition is a rule begun: it is not dropped without a word.
    press_drawn(cx, "rule-when-filled".into());
    press_drawn(cx, "rule-save".into());
    assert!(cx.debug_bounds("rule-problem").is_some());
    press_drawn(cx, "rule-cell".into());
    write(cx, "B2");
    press_drawn(cx, "rule-when-empty".into());
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "the rule to be saved", || !sheet.rules().is_empty());
    cx.run_until_parked();
    let spots = sheet.rules().remove(0).spots;
    assert_eq!(spots.len(), 1);
    assert_eq!(
        (spots[0].row.as_ref(), &spots[0].column),
        (Some(&row), &None)
    );
    assert!(sheet.is_marked(cx, Some(&row), None));

    let table = sheet.now().table.unwrap();
    let last = sheet.id("A4").row;
    let cell = |column: &str| Spot {
        step: sheet.step.clone(),
        row: Some(last.clone()),
        column: Some(column.to_owned()),
    };
    let mut cells: Vec<Spot> = table.columns.iter().map(|held| cell(&held.id)).collect();
    let spare = cells.pop().unwrap();
    for (more, whole) in [(cells, false), (vec![spare], true)] {
        let mut rules = sheet.rules();
        let rule = StepRule {
            id: String::new(),
            spots: more,
            ..rules[0].clone()
        };
        rules.push(rule);
        let held = sheet.rules();
        arke_project::set_step_rules(&sheet.list, &sheet.step, &held, rules, &project_actor())
            .unwrap();
        let_refresh(cx);
        assert_eq!(sheet.is_marked(cx, Some(&last), None), whole);
    }
}

impl Sheet {
    /// Hides `spots`, each a row, a column or both, by the number in `B2`.
    fn hide_by_b2(&self, when: RuleWhen, spots: &[(Option<&str>, Option<&str>)]) {
        let spots = spots.iter().map(|(row, column)| Spot {
            step: self.step.clone(),
            row: row.map(|place| self.id(place).row),
            column: column.map(|place| self.id(place).column),
        });
        let rule = StepRule {
            id: "b2".into(),
            when,
            targets: Vec::new(),
            tags: Vec::new(),
            cell: Some(self.id("B2")),
            spots: spots.collect(),
        };
        let was = self.rules();
        arke_project::set_step_rules(&self.list, &self.step, &was, vec![rule], &project_actor())
            .unwrap();
    }

    fn preview(&self) -> String {
        let style = arke_project::NumberStyle::default();
        crate::workspace::project::preview_markdown(&self.list, &style).unwrap()
    }
}

/// Who may change steps but not rules cannot open them from a cell.
#[gpui::test]
fn rules_of_a_cell_need_the_right_to_write_them(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    super::projects::become_role(&sheet.project, arke_project::Role::Author);
    let mut state = arke_project::load_project(&sheet.project.root)
        .unwrap()
        .state;
    let author = arke_project::Role::Author;
    state
        .policies
        .set_right(arke_project::ChecklistRight::RulesTags, author, false);
    let data = sheet.project.root.join(arke_project::DATA_DIR);
    let text = serde_json::to_vec(&state).unwrap();
    std::fs::write(data.join(arke_project::PROJECT_STATE), text).unwrap();
    let project = arke_project::load_project(&sheet.project.root).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, sheet.dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &sheet.step);
    press_drawn(cx, "bar-author-mode".into());
    right_click(cx, sheet.at("B2"));
    press_drawn(cx, "cell-menu-cells-rules".into());
    assert!(cx.debug_bounds("rule-cell").is_none());
    press_drawn(cx, "cell-menu-cells-required".into());
    wait_for(cx, "the cell to be required", || {
        sheet.cell("B2").setup.required == Some(true)
    });
}

/// What is hidden comes back as it was, is not in the preview, and formulas follow at once, before
/// anything is saved.
#[gpui::test]
fn what_a_rule_hides_comes_back_as_it_was(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (b4, a4) = (sheet.id("B4"), sheet.id("A4"));
    let list = arke_project::load_checklist(&sheet.list).unwrap();
    let book = arke_project::Book::of_lists([&list]);
    let style = arke_project::NumberStyle::default();
    let sum = book.read(&sheet.step, &b4, "=B2+B3", &style).unwrap();
    sheet.edit(&[TableEdit::Write(vec![(b4, sum), (a4, "Total".into())])]);
    sheet.hide_by_b2(RuleWhen::More("100".into()), &[(Some("B3"), None)]);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    for (place, text) in [("B2", "50"), ("B3", "7")] {
        sheet.click(cx, place);
        write(cx, text);
        keys(cx, "enter");
        sheet.wait(cx, place, text);
    }
    assert_eq!(sheet.shown(cx, "B4"), "57.00");
    assert!(sheet.preview().contains("7.00"), "{}", sheet.preview());
    sheet.click(cx, "B2");
    write(cx, "150");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "150");
    assert_eq!(sheet.shown(cx, "B4"), "150.00", "hidden, it adds nothing");
    assert_eq!(sheet.shown(cx, "B3"), "");
    assert!(!sheet.preview().contains(" 7.00"), "{}", sheet.preview());
    // Pasting over all of it leaves what cannot be seen.
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("120\r\n8".into())));
    sheet.click(cx, "B2");
    keys(cx, "ctrl-v");
    let_refresh(cx);
    assert_eq!(sheet.text("B3"), "7");
    sheet.click(cx, "B2");
    write(cx, "60");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "60");
    assert_eq!(sheet.shown(cx, "B3"), "7.00");
    assert_eq!(sheet.shown(cx, "B4"), "67.00");
}

/// A rule stays when its row is deleted, and works again when that is undone.
#[gpui::test]
fn a_deleted_row_comes_back_with_its_rule(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    sheet.hide_by_b2(RuleWhen::Filled, &[(Some("B3"), None)]);
    let row = sheet.id("B3").row;
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    assert!(sheet.is_marked(cx, Some(&row), None));
    right_click(cx, sheet.at("A3"));
    press_drawn(cx, "cell-menu-row".into());
    press_drawn(cx, "cell-menu-row-delete".into());
    wait_for(cx, "the row to go", || sheet.rows() == 3);
    cx.run_until_parked();
    assert!(!sheet.is_marked(cx, Some(&row), None));
    // The dialog still opens, and tells of what is gone.
    super::project_rules::open_rules(cx, &sheet.step);
    assert!(cx.debug_bounds("rule-change-0").is_some());
    press_drawn(cx, "rule-close".into());
    sheet.click(cx, "A2");
    keys(cx, "ctrl-z");
    wait_for(cx, "the row to be back", || sheet.rows() == 4);
    let_refresh(cx);
    assert!(sheet.is_marked(cx, Some(&row), None));
}

/// A cell that is required comes back empty after the step was completed: the step says so.
#[gpui::test]
fn a_complete_step_tells_of_a_required_cell_that_came_back(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    let required = Part::Cells(vec![sheet.id("B4")]);
    sheet.edit(&[TableEdit::Set(required, Change::Required(true))]);
    let made = arke_project::add_step(&sheet.list, None, &me).unwrap();
    let steps = || made.groups.iter().flat_map(|group| &group.steps);
    let ask = steps().last().unwrap().id.clone();
    arke_project::update_step(&sheet.list, &ask, "ASK", "Any?", AnswerType::YesNo, &me).unwrap();
    let rule = StepRule {
        id: "ask".into(),
        when: RuleWhen::No,
        targets: Vec::new(),
        tags: Vec::new(),
        cell: None,
        spots: vec![Spot {
            step: sheet.step.clone(),
            row: Some(sheet.id("B4").row),
            column: None,
        }],
    };
    arke_project::set_step_rules(&sheet.list, &ask, &[], vec![rule], &me).unwrap();
    let say = |complete: bool| {
        let held = arke_project::load_checklist(&sheet.list).unwrap();
        let patch = arke_project::StepPatch {
            step_id: ask.clone(),
            expected_revision: held.step(&ask).unwrap().answer.revision,
            value: Some(AnswerValue::Choice("no".into())),
            comment: String::new(),
            complete,
        };
        arke_project::save_answers(&sheet.list, &[patch], &me).unwrap();
    };
    say(true);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    // The hidden row cannot be deleted either.
    right_click(cx, sheet.at("A4"));
    press_drawn(cx, "cell-menu-row-delete".into());
    let_refresh(cx);
    assert_eq!(sheet.rows(), 4);
    let left = drawn(format!("project-table-open-{}", sheet.step));
    press_drawn(cx, format!("done-{}", sheet.step));
    wait_for(cx, "the step to be complete", || sheet.done());
    cx.run_until_parked();
    assert!(cx.debug_bounds(left).is_none());
    press_drawn(cx, format!("done-{ask}"));
    wait_for(cx, "the question to be open", || {
        let held = arke_project::load_checklist(&sheet.list).unwrap();
        !held.step(&ask).unwrap().answer.complete
    });
    let_refresh(cx);
    assert!(sheet.done(), "it is up to who did it");
    assert!(cx.debug_bounds(left).is_some());
}

/// What menus and dialogs a checklist with tables has to press.
const MENUS: &str = "\
    cell-menu-cells cell-menu-cells-formula cell-menu-cells-open cell-menu-cells-required \
    cell-menu-cells-rules cell-menu-tags cell-menu-cells-style cell-menu-clear cell-menu-column \
    cell-menu-column-delete cell-menu-column-fit cell-menu-column-formula cell-menu-column-left \
    cell-menu-column-open cell-menu-column-required cell-menu-column-right \
    cell-menu-column-rules cell-menu-column-style cell-menu-copy cell-menu-cut cell-menu-paste \
    cell-menu-row cell-menu-row-above cell-menu-row-below cell-menu-row-delete \
    cell-menu-row-formula cell-menu-row-open cell-menu-row-required cell-menu-row-rules \
    cell-menu-row-style cell-menu-table cell-menu-table-formula cell-menu-table-open \
    cell-menu-table-required cell-menu-table-bar cell-menu-table-rows cell-menu-table-rules cell-menu-table-style \
    builder-cell-A1 builder-cell-B2 builder-close builder-fn-SUM builder-fn-TODAY \
    builder-fn-SUMTAG builder-tags builder-tag-1 tag-pick-1 tag-save \
    builder-formula builder-list builder-lists builder-part-0 builder-part-1 builder-save \
    builder-sign-plus builder-sign-open formula-builder-resize-bottom formula-builder-resize-top-left \
    cell-style-bold cell-style-close cell-style-italic group-menu-delete group-menu-down group-menu-rename \
    group-menu-rules group-menu-tags group-menu-up rule-add rule-cell rule-cell-picked \
    rule-change rule-change-0 rule-circle rule-circles rule-circles-close rule-circles-list \
    rule-close rule-delete-0 project-rule-edit-body rule-find rule-problem rule-remove rule-remove-0 \
    project-rule-edit-resize-bottom-right project-rule-edit-resize-left rule-save rule-spot rule-spot-0 rule-spot-1 rule-spot-add rule-value \
    rule-when-at-least rule-when-at-most rule-when-complete rule-when-contains \
    rule-when-differs rule-when-empty rule-when-equals rule-when-filled rule-when-less \
    rule-when-more rule-when-no rule-when-yes step-menu-complete step-menu-delete \
    step-menu-down step-menu-rules step-menu-table-bar step-menu-tags step-menu-up";

const KEYS: &str = "enter escape tab shift-tab delete f2 up down left right shift-down shift-right \
    ctrl-a ctrl-c ctrl-x ctrl-v ctrl-z ctrl-end ctrl-home shift-f10 backspace home end space";

const TYPED: [&str; 10] = [
    "7",
    "=B2*2",
    "=",
    "5%",
    "text",
    "=A1+(",
    "'MAT",
    "-3,5",
    "B3",
    "=SUMTAG(\"Cash\")",
];

/// Someone who clicks and types at random. `SEED` and `TURNS` in the environment make it another
/// one, and one with more time.
struct Monkey {
    seed: u64,
    turns: usize,
}

impl Monkey {
    fn new(seed: u64) -> Self {
        let set = |name: &str| std::env::var(name).ok().map(|text| text.parse().unwrap());
        Self {
            seed: set("SEED").unwrap_or(seed),
            turns: set("TURNS").map_or(200, |turns: u64| usize::try_from(turns).unwrap()),
        }
    }

    fn below(&mut self, limit: usize) -> usize {
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.seed >> 33).unwrap() % limit
    }

    fn click(&mut self, cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
        let right = self.below(4) == 0;
        let button = if right {
            MouseButton::Right
        } else {
            MouseButton::Left
        };
        cx.simulate_mouse_down(at, button, Modifiers::none());
        cx.simulate_mouse_up(at, button, Modifiers::none());
    }

    fn click_in(&mut self, cx: &mut VisualTestContext, area: gpui::Bounds<gpui::Pixels>) {
        let mut part = |size: gpui::Pixels| size * (self.below(1000) as f32 / 1000.);
        let at = area.origin + gpui::point(part(area.size.width), part(area.size.height));
        self.click(cx, at);
    }

    /// Clicks one of the controls that are there.
    fn press<'a>(&mut self, cx: &mut VisualTestContext, ids: impl IntoIterator<Item = &'a str>) {
        let there: Vec<_> = ids
            .into_iter()
            .filter_map(|id| cx.debug_bounds(drawn(id.to_owned())))
            .collect();
        if !there.is_empty() {
            let at = there[self.below(there.len())].center();
            cx.simulate_click(at, Modifiers::none());
        }
    }

    fn key(&mut self, cx: &mut VisualTestContext) {
        let keys: Vec<&str> = KEYS.split_whitespace().collect();
        cx.simulate_keystrokes(keys[self.below(keys.len())]);
    }

    fn type_text(&mut self, cx: &mut VisualTestContext) {
        cx.simulate_input(TYPED[self.below(TYPED.len())]);
    }
}

/// Clicks and keys at random in a checklist with tables, formulas and rules, as its author and as
/// a user: nothing breaks, and the checklist can still be read.
#[gpui::test]
fn random_clicks_and_keys_break_nothing(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    let made = arke_project::add_table_step(&sheet.list, None, 3, 4, &me).unwrap();
    let other = made.groups.last().unwrap().steps.last().unwrap().clone();
    let style = arke_project::NumberStyle::default();
    for (place, typed) in [
        ("B4", "=SUM(B2:B3)".to_owned()),
        ("A4", format!("='[Planning]{}'!B2+1", other.code)),
    ] {
        let held = arke_project::load_checklist(&sheet.list).unwrap();
        let book = arke_project::Book::of_lists([&held]);
        let cell = sheet.id(place);
        let text = book.read(&sheet.step, &cell, &typed, &style);
        sheet.edit(&[TableEdit::Write(vec![(cell, text.unwrap_or_default())])]);
    }
    sheet.hide_by_b2(
        RuleWhen::More("5".into()),
        &[(Some("B3"), None), (None, Some("A1"))],
    );
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let mut monkey = Monkey::new(3);
    for _ in 0..monkey.turns {
        let Some(body) = cx.debug_bounds("project-body") else {
            break;
        };
        match monkey.below(14) {
            0..=3 => monkey.click_in(cx, body),
            4 | 5 => {
                let place = ["A1", "B2", "B3", "A4", "B4"][monkey.below(5)];
                // The step, or its table, can be gone by now.
                let held = arke_project::load_checklist(&sheet.list).ok();
                let step = held.as_ref().and_then(|list| list.step(&sheet.step));
                let there = step.and_then(|step| step.grid(step.answer.value.as_ref()));
                let row: usize = place[1..].parse().unwrap();
                let fits =
                    there.is_some_and(|grid| grid.rows.len() >= row && grid.columns.len() > 1);
                if fits && let Some(cell) = cx.debug_bounds(sheet.at(place)) {
                    monkey.click(cx, cell.center());
                }
            }
            6 | 7 => monkey.key(cx),
            8 => monkey.type_text(cx),
            9..=12 => monkey.press(cx, MENUS.split_whitespace()),
            _ => monkey.press(cx, ["bar-author-mode"]),
        }
        cx.run_until_parked();
    }
    let_refresh(cx);
    // It can have another name by now.
    let there = lists_in(&sheet.project.root);
    assert!(there.contains(&made.id), "the checklist is lost");
}

/// What the page of a project has to press beside [`MENUS`].
const PAGE: &str = "\
    bar-add bar-add-group bar-add-step bar-add-table bar-author-mode bar-clear-steps \
    bar-complete-steps bar-delete-steps bar-library-info bar-new bar-new-checklist bar-new-folder \
    bar-password bar-publish bar-select bar-select-all bar-close-setup bar-tag-steps \
    project-cancel project-delete-no project-delete-yes project-hit-0 project-list-close \
    project-list-signed project-menu-checklist project-menu-report bar-new-report project-menu-copy project-menu-cut \
    project-menu-delete project-menu-folder project-menu-open project-menu-paste \
    project-menu-rename project-menu-sign project-menu-sign-partner project-menu-sign-preparer \
    project-menu-sign-reviewer project-menu-tags project-paste project-setup-close bar-undo \
    setup-leave-no setup-leave-yes \
    project-unlock project-history tag-add tag-close tag-color-back tag-color-done \
    tag-custom tag-gallery-back tag-gallery-done tag-more tag-save";

/// The ids of all checklists in the folder. Each one can be read.
fn lists_in(folder: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(lists_in(&path));
        } else if path.extension().is_some_and(|end| end == "list") {
            out.push(arke_project::load_checklist(&path).unwrap().id);
        }
    }
    out
}

/// Clicks and keys at random all over a project, with folders, files, two checklists, steps of
/// all kinds and a search: nothing breaks, and all that is there can still be read.
#[gpui::test]
fn random_clicks_all_over_a_project_break_nothing(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    let folder = sheet.list.parent().unwrap().to_owned();
    for name in ["ledger.txt", "notes.md"] {
        std::fs::write(folder.join(name), name).unwrap();
    }
    let second =
        arke_project::create_checklist(&sheet.project.root, &folder, "Review", &me).unwrap();
    for list in [&sheet.list, &second] {
        let made = arke_project::add_group(list, "More", &me).unwrap();
        let group = made.groups.last().unwrap().id.clone();
        for kind in [
            AnswerType::YesNo,
            AnswerType::YesNoNa,
            AnswerType::Completion,
            AnswerType::Text,
            AnswerType::Table,
        ] {
            let made = arke_project::add_step(list, Some(&group), &me).unwrap();
            let step = made.groups.last().unwrap().steps.last().unwrap().clone();
            arke_project::update_step(list, &step.id, &step.code, "A step", kind, &me).unwrap();
        }
    }
    let (ws, _view, _shell, cx) = sheet.open(cx);
    cx.update(|window, _| window.activate_window());
    let ids = [&sheet.list, &second].map(|list| arke_project::load_checklist(list).unwrap().id);
    let mut monkey = Monkey::new(5);
    for _ in 0..monkey.turns {
        let Some(page) = cx.debug_bounds("project-page") else {
            // It was closed, or another tab was picked.
            let slide = sheet
                .project
                .root
                .join(format!("{}.slide", sheet.project.file.name));
            ws.update_in(cx, |ws, window, cx| {
                ws.open_project_tab(ws.active, slide, window, cx);
            });
            wait_for_row(cx, "project-page");
            continue;
        };
        match monkey.below(16) {
            0..=3 => monkey.click_in(cx, page),
            4 => {
                let rows = ["Planning.list", "Review.list", "ledger.txt", "notes.md"];
                let rows = rows.map(|name| format!("project-row-{name}"));
                monkey.press(cx, rows.iter().map(String::as_str));
                cx.run_until_parked();
                if monkey.below(3) > 0 {
                    cx.simulate_keystrokes("enter");
                }
            }
            5 | 6 => {
                let lists = [&sheet.list, &second].map(|list| arke_project::load_checklist(list));
                let steps = lists.iter().flatten().flat_map(|list| &list.groups);
                let steps = steps.flat_map(|group| &group.steps);
                let ids: Vec<String> = steps
                    .flat_map(|step| {
                        ["", "text-wrap-", "comment-wrap-", "answer-wrap-", "select-"]
                            .map(|part| format!("project-step-{part}{}", step.id))
                    })
                    .collect();
                monkey.press(cx, ids.iter().map(String::as_str));
            }
            7 | 8 => monkey.key(cx),
            9 => monkey.type_text(cx),
            10 if monkey.below(4) == 0 => cx.simulate_keystrokes("ctrl-f"),
            11 if monkey.below(8) == 0 => monkey.press(cx, ["bar-setup"]),
            _ => {
                // The second one may be in the menu that the first one opened.
                for _ in 0..3 {
                    let ids = MENUS.split_whitespace().chain(PAGE.split_whitespace());
                    monkey.press(cx, ids);
                    cx.run_until_parked();
                }
            }
        }
        cx.run_until_parked();
    }
    let_refresh(cx);
    let project = arke_project::load_project(&sheet.project.root).unwrap();
    assert!(!project.file.name.is_empty());
    // They can have another name or folder by now, but the shell here deletes nothing.
    let there = lists_in(&sheet.project.root);
    for id in ids {
        assert!(there.contains(&id), "a checklist is lost");
    }
}

/// With a changed text in a step's field, each entry of the step's menu does its work, and the
/// keyboard stays with the project.
#[gpui::test]
fn the_menu_of_a_step_is_used_while_its_text_is_typed(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    for _ in 0..3 {
        arke_project::add_step(&sheet.list, None, &me).unwrap();
    }
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let mut text = 0;
    for entry in ["up", "down", "rules", "tags", "complete", "delete"] {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        let steps: Vec<&Step> = list.groups.iter().flat_map(|group| &group.steps).collect();
        let step = steps[steps.len() - 2].id.clone();
        press_drawn(cx, format!("project-step-text-wrap-{step}"));
        text += 1;
        write(cx, &format!("typed {text}"));
        // At the end of the line: the field has a menu of its own.
        let row = cx
            .debug_bounds(drawn(format!("project-step-{step}")))
            .unwrap();
        let at = row.origin + gpui::point(gpui::px(3.), row.size.height / 2.);
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        press_drawn(cx, format!("step-menu-{entry}"));
        let_refresh(cx);
        for id in ["rule-close", "tag-close"] {
            if cx.debug_bounds(id).is_some() {
                press_drawn(cx, id.into());
            }
        }
        cx.run_until_parked();
    }
}

/// What a search found is shown in place of the checklist: Ctrl+A and Delete, or a paste, may not
/// change steps and cells that nobody sees then.
#[gpui::test]
fn no_key_changes_a_checklist_that_a_search_covers(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    for _ in 0..3 {
        arke_project::add_step(&sheet.list, None, &me).unwrap();
    }
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "bar-author-mode".into());
    let_refresh(cx);
    let before = arke_project::load_checklist(&sheet.list).unwrap();
    let picked = &before.groups[0].steps[1].id;
    press_drawn(cx, format!("project-step-select-{picked}"));
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("nothing is called this");
    wait_for_row(cx, "project-search-state");
    let_refresh(cx);
    let body = cx.debug_bounds("project-body").unwrap();
    cx.simulate_click(body.center(), Modifiers::none());
    cx.run_until_parked();
    for button in ["delete", "tag", "complete"] {
        press_drawn(cx, format!("bar-{button}-steps"));
    }
    for key in ["ctrl-a", "delete", "ctrl-z", "shift-tab", "tab"] {
        cx.simulate_keystrokes(key);
        let_refresh(cx);
        assert!(
            cx.debug_bounds("project-search-state").is_some(),
            "still searching after {key}"
        );
    }
    let after = arke_project::load_checklist(&sheet.list).unwrap();
    assert_eq!(after.revision, before.revision, "nothing was changed");
    // The squares for the size of a new table are over the page, and keep their keys.
    cx.simulate_click(body.center(), Modifiers::none());
    press_drawn(cx, "bar-add".into());
    press_drawn(cx, "bar-add-table".into());
    wait_for_row(cx, "project-table-size");
    cx.simulate_keystrokes("right enter");
    let tables = |list: &arke_project::Checklist| {
        let steps = list.groups.iter().flat_map(|group| &group.steps);
        steps.filter(|step| step.table.is_some()).count()
    };
    wait_for(cx, "the table is added", || {
        tables(&arke_project::load_checklist(&sheet.list).unwrap()) == tables(&before) + 1
    });
}

/// Wherever a table step is clicked, it is selected as any other step.
#[gpui::test]
fn a_table_step_is_selected_by_a_click(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let other = arke_project::add_step(&sheet.list, None, &project_actor()).unwrap();
    let other = other
        .groups
        .last()
        .unwrap()
        .steps
        .last()
        .unwrap()
        .id
        .clone();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let bounds = |cx: &mut VisualTestContext, id: String| cx.debug_bounds(drawn(id)).unwrap();
    for author in [false, true] {
        if author {
            press_drawn(cx, "bar-author-mode".into());
        }
        for spot in ["words", "table edge", "column", "row", "cell"] {
            let at = bounds(cx, format!("project-step-{other}")).origin;
            cx.simulate_click(
                at + gpui::point(gpui::px(4.), gpui::px(5.)),
                Modifiers::none(),
            );
            cx.run_until_parked();
            let picked = ws.update(cx, |ws, cx| ws.selected_steps_for_test(cx));
            assert_eq!(picked, [other.as_str()], "{spot}, author mode {author}");
            let row = bounds(cx, format!("project-step-{}", sheet.step));
            let table = bounds(cx, format!("project-table-{}", sheet.step));
            let cell = cx.debug_bounds(sheet.at("A1")).unwrap();
            let at = |x: gpui::Pixels, y: gpui::Pixels| gpui::point(x, y);
            let near = gpui::px(5.);
            let place = match spot {
                "words" => row.origin + at(near, near),
                "table edge" => at(row.right() - near * 4., table.bottom() - gpui::px(1.)),
                "column" => at(cell.center().x, cell.top() - near),
                "row" => at(cell.left() - near, cell.center().y),
                _ => cell.center(),
            };
            cx.simulate_click(place, Modifiers::none());
            cx.run_until_parked();
            let picked = ws.update(cx, |ws, cx| ws.selected_steps_for_test(cx));
            assert_eq!(
                picked,
                [sheet.step.as_str()],
                "{spot}, author mode {author}"
            );
        }
    }
}

/// Goes with the mouse over the middle of what is drawn there.
fn hover(cx: &mut VisualTestContext, selector: &str) {
    let at = cx
        .debug_bounds(drawn(selector.to_owned()))
        .unwrap()
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn users_see_the_formula_bar_once_its_author_shows_it(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let bar = drawn(format!("table-formula-{}", sheet.step));
    let step = sheet.now();
    let column = &step.table.unwrap().columns[1].id;
    let letter = drawn(format!("table-column-{}-{column}", sheet.step));
    assert!(cx.debug_bounds(bar).is_none());
    press_drawn(cx, "bar-author-mode".into());
    right_click(cx, sheet.at("B2"));
    press_drawn(cx, "cell-menu-table".into());
    press_drawn(cx, "cell-menu-table-bar".into());
    wait_for(cx, "the bar to be for users", || {
        sheet.now().table.unwrap().shows_formulas
    });
    press_drawn(cx, "bar-author-mode".into());
    assert!(cx.debug_bounds(bar).is_some() && cx.debug_bounds(letter).is_some());
    // They write in it what is theirs to write, and nothing else.
    let builder = format!("table-fx-{}", sheet.step);
    sheet.click(cx, "A1");
    press_drawn(cx, builder.clone());
    assert!(cx.debug_bounds("formula-builder").is_none(), "it is locked");
    sheet.click(cx, "B3");
    press_drawn(cx, bar.into());
    write(cx, "4");
    keys(cx, "enter");
    sheet.wait(cx, "B3", "4");
    sheet.click(cx, "B2");
    press_drawn(cx, builder);
    press_drawn(cx, "builder-cell-B3".into());
    write(cx, "*3");
    press_drawn(cx, "builder-save".into());
    assert_eq!(sheet.shown(cx, "B2"), "12.00");
}

/// What is typed after a click in the bar stays in the bar, and the cell shows it.
#[gpui::test]
fn a_cell_is_written_in_the_formula_bar(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let bar = drawn(format!("table-formula-{}", sheet.step));
    let field = "table-formula-field";
    let shown = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.debug_bounds(field).is_some()
    };
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "A3");
    write(cx, "10");
    keys(cx, "enter");
    sheet.wait(cx, "A3", "10");
    // An empty cell, a formula, and a cell that is clicked for it.
    sheet.click(cx, "B3");
    assert!(!shown(cx));
    press_drawn(cx, bar.into());
    assert!(shown(cx), "the field is in the bar");
    let below = sheet.at("B4");
    let below = |cx: &mut VisualTestContext| cx.debug_bounds(below).unwrap().top();
    let was = below(cx);
    write(cx, "=");
    assert!(shown(cx));
    sheet.click(cx, "A3");
    assert!(shown(cx), "it stays there");
    write(cx, "*2");
    cx.run_until_parked();
    assert_eq!(below(cx), was, "no cell moves under the mouse");
    // A click in the field itself does not close it.
    press_drawn(cx, field.into());
    keys(cx, "end");
    write(cx, "+1");
    assert!(shown(cx));
    keys(cx, "enter");
    sheet.wait_formula(cx, "B3", "=A3*2+1");
    assert!(!shown(cx));
    // One that is begun in the cell goes on in the bar with what was typed, and back again.
    sheet.click(cx, "B4");
    write(cx, "=A3");
    assert!(!shown(cx), "it is typed in the cell");
    // Far to the right of the text, and so after it.
    press_drawn(cx, bar.into());
    assert!(shown(cx));
    write(cx, "*3");
    sheet.click(cx, "B4");
    assert!(!shown(cx));
    write(cx, "+4");
    keys(cx, "enter");
    sheet.wait_formula(cx, "B4", "=A3*3+4");
    // The caret goes where the bar is clicked: here before all of it.
    let text = drawn(format!("table-formula-text-{}", sheet.step));
    let start = cx.debug_bounds(text).unwrap();
    let start = gpui::point(start.left() + gpui::px(1.), start.center().y);
    sheet.click(cx, "B4");
    cx.simulate_click(start, Modifiers::none());
    assert!(shown(cx));
    // The one that draws the field, and the next.
    for _ in 0..2 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
    }
    keys(cx, "right");
    write(cx, "2*");
    keys(cx, "enter");
    sheet.wait_formula(cx, "B4", "=2*A3*3+4");
    // Escape leaves the cell as it was, and one that cannot be read stays in the bar.
    sheet.click(cx, "B4");
    press_drawn(cx, bar.into());
    write(cx, "+(");
    keys(cx, "enter");
    assert!(shown(cx), "it is to be put right there");
    keys(cx, "escape");
    assert!(!shown(cx));
    assert_eq!(sheet.formula("B4"), "=2*A3*3+4");
}

/// The step's own menu has the setting too, only where there is a table and for its author.
/// A formula that is longer than the bar stays on its line, and only a mouse that is moved picks
/// more than the cell that was pressed.
#[gpui::test]
fn a_long_formula_in_the_bar_moves_no_cells(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let bar = drawn(format!("table-formula-{}", sheet.step));
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B4");
    press_drawn(cx, bar.into());
    let (upper, lower) = (sheet.at("A2"), sheet.at("A3"));
    let top = |cx: &mut VisualTestContext| cx.debug_bounds(lower).unwrap().top();
    let was = top(cx);
    let long = format!("=1{}", "+1".repeat(300));
    write(cx, &long);
    assert_eq!(top(cx), was, "while it is typed");
    write(cx, "+");
    // Pressed at the top of a cell, by a hand that is not quite still.
    let at = cx.debug_bounds(lower).unwrap();
    let press = gpui::point(at.center().x, at.top() + gpui::px(0.5));
    let above = gpui::point(press.x, press.y - gpui::px(1.));
    let left = Some(MouseButton::Left);
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(above, left, Modifiers::none());
    assert_eq!(top(cx), was, "while cells are clicked");
    cx.simulate_mouse_up(above, MouseButton::Left, Modifiers::none());
    write(cx, "+");
    // Moved on purpose, it takes all the cells it went over.
    let far = cx.debug_bounds(upper).unwrap().center();
    write(cx, "SUM(");
    cx.simulate_mouse_down(at.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(far, left, Modifiers::none());
    cx.simulate_mouse_up(far, MouseButton::Left, Modifiers::none());
    write(cx, ")");
    keys(cx, "enter");
    let_refresh(cx);
    assert_eq!(sheet.formula("B4"), format!("{long}+A3+SUM(A2:A3)"));
    // The bar shows such a formula from its start: the caret goes where that was clicked.
    let text = drawn(format!("table-formula-text-{}", sheet.step));
    sheet.click(cx, "B4");
    let start = cx.debug_bounds(text).unwrap();
    let start = gpui::point(start.left() + gpui::px(1.), start.center().y);
    cx.simulate_click(start, Modifiers::none());
    for _ in 0..2 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
    }
    keys(cx, "right");
    write(cx, "2*");
    keys(cx, "enter");
    let same = &long[1..];
    sheet.wait_formula(cx, "B4", &format!("=2*{same}+A3+SUM(A2:A3)"));
}

#[gpui::test]
fn the_menu_of_a_table_step_shows_users_the_formula_bar(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let plain = arke_project::add_step(&sheet.list, None, &project_actor()).unwrap();
    let plain = plain.groups[0].steps.last().unwrap().id.clone();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let row = "step-menu-table-bar";
    let menu = |cx: &mut VisualTestContext, step: &str| {
        cx.simulate_keystrokes("escape");
        // Before the code, whose field has a menu of its own.
        let row = drawn(format!("project-step-{step}"));
        let at = cx.debug_bounds(row).unwrap().origin + gpui::point(gpui::px(3.), gpui::px(9.));
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
    };
    menu(cx, &sheet.step);
    assert!(cx.debug_bounds(row).is_none(), "a user does not set it");
    press_drawn(cx, "bar-author-mode".into());
    menu(cx, &plain);
    assert!(cx.debug_bounds("step-menu-rules").is_some());
    assert!(cx.debug_bounds(row).is_none(), "it has no table");
    for shown in [true, false] {
        menu(cx, &sheet.step);
        press_drawn(cx, row.into());
        wait_for(cx, "the setting to be saved", || {
            sheet.now().table.unwrap().shows_formulas == shown
        });
    }
}

#[gpui::test]
fn the_builder_puts_functions_cells_and_answers_in_a_formula(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let me = project_actor();
    let docs = arke_project::docs_dir(&sheet.project.root);
    let other = arke_project::create_checklist(&sheet.project.root, &docs, "Risks", &me).unwrap();
    let asked = first_step(&other);
    let yes = AnswerType::YesNo;
    arke_project::update_step(&other, &asked.id, "RISK-1", "Is it risky?", yes, &me).unwrap();
    answer_all(&other);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    for (place, text) in [("B2", "3"), ("B3", "4")] {
        sheet.click(cx, place);
        write(cx, text);
        keys(cx, "enter");
    }
    let builder = format!("table-fx-{}", sheet.step);
    sheet.click(cx, "B4");
    press_drawn(cx, builder.clone());
    // A formula typed whole brings its own `=`: there is still one.
    write(cx, "=1");
    assert!(cx.debug_bounds("builder-part-1").is_some());
    assert!(cx.debug_bounds("builder-part-2").is_none());
    keys(cx, "backspace");
    // A function goes around the caret, and dragged cells in it.
    press_drawn(cx, "builder-fn-SUM".into());
    let [from, to] =
        ["builder-cell-B2", "builder-cell-B3"].map(|id| cx.debug_bounds(id).unwrap().center());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    keys(cx, "end");
    press_drawn(cx, "builder-sign-times".into());
    // The parts are under the mouse one after the other.
    for part in 0..6 {
        hover(cx, &format!("builder-part-{part}"));
    }
    press_drawn(cx, "builder-find".into());
    write(cx, "xlook");
    assert!(cx.debug_bounds("builder-fn-SUM").is_none());
    assert!(cx.debug_bounds("builder-fn-XLOOKUP").is_some());
    keys(cx, "ctrl-a");
    write(cx, "if");
    press_drawn(cx, "builder-fn-IF".into());
    press_drawn(cx, "builder-lists".into());
    let list = arke_project::load_checklist(&other).unwrap();
    press_drawn(cx, format!("builder-list-{}", list.id));
    press_drawn(cx, format!("builder-is-{}-yes", asked.id));
    write(cx, ",2,1");
    keys(cx, "enter");
    assert!(cx.debug_bounds("formula-builder").is_none());
    let typed = || {
        let lists = [&sheet.list, &other].map(|path| arke_project::load_checklist(path).unwrap());
        let cell = sheet.cell("B4");
        let style = arke_project::NumberStyle::default();
        arke_project::Book::of_lists(&lists).typed(&sheet.step, &cell.id, &cell.text, &style)
    };
    let wanted = "=SUM(B2:B3)*IF('RISK-1'!ANSWER=\"Yes\",2,1)";
    wait_for(cx, "the formula", || typed() == wanted);
    assert_eq!(sheet.shown(cx, "B4"), "14.00");
    // What was begun in the cell goes on in the window, and back when it is closed.
    sheet.click(cx, "A4");
    write(cx, "=B2+");
    press_drawn(cx, builder);
    press_drawn(cx, "builder-cell-B3".into());
    keys(cx, "escape");
    assert!(cx.debug_bounds("formula-builder").is_none());
    write(cx, "1");
    keys(cx, "enter");
    sheet.wait_formula(cx, "A4", "=B2+1");
}

/// A tag on cells is picked from the builder, and its functions say what they take.
#[gpui::test]
fn cells_get_tags_that_formulas_go_by(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (root, me) = (&sheet.project.root, project_actor());
    let state = arke_project::save_project_tag(root, &me, None, "Cash \"A\"", "", 1).unwrap();
    let tag = state.tags.last().unwrap().id;
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    right_click(cx, sheet.at("B2"));
    assert!(cx.debug_bounds("cell-menu-tags").is_none(), "for authors");
    keys(cx, "escape");
    press_drawn(cx, "bar-author-mode".into());
    for (place, text) in [("B2", "3"), ("B3", "4")] {
        sheet.click(cx, place);
        write(cx, text);
        keys(cx, "enter");
    }
    sheet.wait(cx, "B3", "4");
    sheet.click(cx, "B2");
    keys(cx, "shift-down");
    right_click(cx, sheet.at("B3"));
    press_drawn(cx, "cell-menu-tags".into());
    press_drawn(cx, format!("tag-pick-{tag}"));
    press_drawn(cx, "tag-save".into());
    wait_for(cx, "the tags", || sheet.cell("B3").tags == [tag]);
    cx.run_until_parked();
    assert_eq!(sheet.cell("B2").tags, [tag]);
    let id = sheet.id("B2");
    let sign = format!("table-tags-{}-{}.{}", sheet.step, id.row, id.column);
    let sign = drawn(sign);
    assert!(cx.debug_bounds(sign).is_some());

    sheet.click(cx, "B4");
    press_drawn(cx, format!("table-fx-{}", sheet.step));
    press_drawn(cx, "builder-find".into());
    write(cx, "counttag");
    press_drawn(cx, "builder-fn-COUNTTAG".into());
    // The tags are there to pick from: one goes in the function, and one after it gets its own.
    press_drawn(cx, format!("builder-tag-{tag}"));
    // In place of what is selected, as when typed.
    keys(cx, "ctrl-a");
    press_drawn(cx, format!("builder-tag-{tag}"));
    keys(cx, "ctrl-a");
    write(cx, "COUNTTAG(");
    press_drawn(cx, format!("builder-tag-{tag}"));
    write(cx, ")");
    keys(cx, "end");
    press_drawn(cx, "builder-sign-plus".into());
    press_drawn(cx, format!("builder-tag-{tag}"));
    keys(cx, "enter");
    let typed = || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        let cell = sheet.cell("B4");
        let book = arke_project::Book::of_lists([&list]).with_tags(&state.tags);
        let style = arke_project::NumberStyle::default();
        book.typed(&sheet.step, &cell.id, &cell.text, &style)
    };
    let wanted = "=COUNTTAG(\"Cash \"\"A\"\"\")+SUMTAG(\"Cash \"\"A\"\"\")";
    wait_for(cx, "the formula", || typed() == wanted);
    cx.run_until_parked();
    assert_eq!(sheet.shown(cx, "B4"), "9.00");
    hover(cx, sheet.at("B4"));
    // Users see what it comes to, and no signs of tags.
    press_drawn(cx, "bar-author-mode".into());
    assert!(cx.debug_bounds(sign).is_none());
    sheet.click(cx, "B2");
    write(cx, "10");
    keys(cx, "enter");
    assert_eq!(sheet.shown(cx, "B4"), "16.00");
}

/// Every menu of a project, by what opens it and one of its rows.
fn menus(sheet: &Sheet, group: &str) -> Vec<(MouseButton, &'static str, &'static str)> {
    let step = &sheet.step;
    let (left, right) = (MouseButton::Left, MouseButton::Right);
    vec![
        (right, "project-row-Planning.list", "project-menu-rename"),
        (right, "project-tree-header", "col-status"),
        (
            right,
            drawn(format!("project-step-{step}")),
            "step-menu-rules",
        ),
        (
            right,
            drawn(format!("project-group-{group}")),
            "group-menu-up",
        ),
        (right, sheet.at("B3"), "cell-menu-copy"),
        (left, drawn(format!("step-type-{step}")), "step-type-text"),
        (left, "bar-step-visibility", "steps-all"),
    ]
}

fn press_with(cx: &mut VisualTestContext, button: MouseButton, selector: &'static str) {
    let place = cx.debug_bounds(selector);
    let place = place.unwrap_or_else(|| panic!("{selector} is drawn"));
    // At its corner.
    let at = place.origin + gpui::point(gpui::px(4.), gpui::px(4.));
    cx.simulate_mouse_down(at, button, Modifiers::none());
    cx.simulate_mouse_up(at, button, Modifiers::none());
    cx.run_until_parked();
}

/// Whatever is pressed beside a menu, also what keeps the press to itself or is not in the
/// project at all, and with whichever button: the menu closes.
#[gpui::test]
fn a_press_anywhere_else_closes_a_menu(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let list = arke_project::load_checklist(&sheet.list).unwrap();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let text = drawn(format!("project-step-text-wrap-{}", sheet.step));
    let (left, right) = (MouseButton::Left, MouseButton::Right);
    let outside = [
        (left, text),
        (left, "bar-complete-steps"),
        (left, "project-tree-header"),
        (right, "sidebar-toggle"),
        (MouseButton::Middle, "sidebar-toggle"),
    ];
    for (button, opener, row) in menus(&sheet, &list.groups[0].id) {
        for (pressed, place) in outside {
            press_with(cx, button, opener);
            assert!(cx.debug_bounds(row).is_some(), "{opener} opens {row}");
            let area = cx.debug_bounds(place).unwrap();
            // The corner that no menu covers.
            let at = area.top_right() + gpui::point(gpui::px(-4.), gpui::px(4.));
            cx.simulate_mouse_down(at, pressed, Modifiers::none());
            cx.simulate_mouse_up(at, pressed, Modifiers::none());
            cx.run_until_parked();
            assert!(
                cx.debug_bounds(row).is_none(),
                "{row} stays after {pressed:?} on {place}"
            );
            keys(cx, "escape");
        }
        press_with(cx, button, opener);
        assert!(cx.debug_bounds(row).is_some(), "{opener} opens {row}");
        cx.deactivate_window();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(cx.debug_bounds(row).is_none(), "{row} stays with no window");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    }
}

/// One menu at a time, and a press in a submenu is a press in the menu.
#[gpui::test]
fn a_menu_takes_the_place_of_another_and_keeps_its_submenu(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, sheet.dir.path(), &sheet.project);
    press_drawn(cx, "bar-new".into());
    assert!(cx.debug_bounds("bar-new-folder").is_some());
    right_click(cx, "sidebar-toggle");
    assert!(cx.debug_bounds("bar-new-folder").is_none());
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &sheet.step);
    press_drawn(cx, "bar-author-mode".into());
    right_click(cx, "project-tree-header");
    right_click(cx, sheet.at("B3"));
    assert!(cx.debug_bounds("col-status").is_none());
    assert!(cx.debug_bounds("cell-menu-copy").is_some());
    right_click(cx, "project-tree-header");
    assert!(cx.debug_bounds("cell-menu-copy").is_none());
    press_drawn(cx, "col-group-by".into());
    press_drawn(cx, "col-group-type".into());
    assert!(cx.debug_bounds("col-status").is_none(), "it was chosen");
    let store = cx.update(|_, cx| crate::settings::SettingsStore::global(cx));
    let group = store.read_with(cx, |store, _| store.settings.project_tree_group.clone());
    assert_eq!(group, "type");
}

/// Another checklist, with a table whose first column has 1, 2 and 4. Returns it, and its rows.
pub(super) fn loans(sheet: &Sheet) -> (PathBuf, String, Vec<String>) {
    let (root, me) = (&sheet.project.root, project_actor());
    let docs = arke_project::docs_dir(root);
    let list = arke_project::create_checklist(root, &docs, "Loans", &me).unwrap();
    let step = first_step(&list).id;
    let made = arke_project::set_table(&list, &step, 1, 3, &me).unwrap();
    arke_project::update_step(&list, &step, "LOA", "Loans", AnswerType::Table, &me).unwrap();
    let table = made.step(&step).unwrap().table.clone().unwrap();
    let rows: Vec<String> = table.rows.iter().map(|row| row.id.clone()).collect();
    let cells = rows.iter().zip(["1", "2", "4"]);
    let cells = cells.map(|(row, text)| (CellId::new(row, &table.columns[0].id), text.into()));
    let write = TableEdit::Write(cells.collect());
    arke_project::edit_table(&list, &step, &[write], &me).unwrap();
    (list, step, rows)
}

/// What `typed` is in a cell of the first table of `list`, written there.
fn write_formula(sheet: &Sheet, list: &Path, cell: &CellId, typed: &str) {
    let lists = arke_project::list_checklists(&sheet.project.root);
    let book = arke_project::Book::of_lists(lists.iter().map(|(_, list)| list));
    let step = first_step(list).id;
    let style = arke_project::NumberStyle::default();
    let text = book.read(&step, cell, typed, &style).unwrap();
    let write = TableEdit::Write(vec![(cell.clone(), text)]);
    arke_project::edit_table(list, &step, &[write], &project_actor()).unwrap();
}

/// A signed checklist that is open keeps its results when something is deleted elsewhere, and says
/// so in the cell; unlocked, it works them out again.
#[gpui::test]
fn a_signed_result_has_a_snowflake_with_its_reason(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (root, me) = (sheet.project.root.clone(), project_actor());
    let (list, step, rows) = loans(&sheet);
    let cell = sheet.id("B2");
    write_formula(&sheet, &sheet.list, &cell, "=SUM(LOA!A1:A3)");
    arke_project::set_sign_mark(&root, &sheet.list, &me, "preparer", true).unwrap();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let sign = drawn(format!(
        "table-frozen-{}-{}.{}",
        sheet.step, cell.row, cell.column
    ));
    assert!(cx.debug_bounds(sign).is_none());
    assert_eq!(sheet.shown(cx, "B2"), "7.00");
    // It shows as soon as the signed result is not that of now, and goes when it is again.
    let first = |text: &str| {
        let table = first_step(&list).table.unwrap();
        let cell = CellId::new(&rows[0], &table.columns[0].id);
        let write = TableEdit::Write(vec![(cell, text.into())]);
        arke_project::edit_table(&list, &step, &[write], &me).unwrap();
    };
    first("10");
    let_refresh(cx);
    wait_for_row(cx, sign);
    assert_eq!(sheet.shown(cx, "B2"), "7.00");
    first("1");
    let_refresh(cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds(sign).is_none());

    let delete = TableEdit::DeleteRows(vec![rows[2].clone()]);
    arke_project::edit_table(&list, &step, &[delete], &me).unwrap();
    let_refresh(cx);
    wait_for_row(cx, sign);
    assert_eq!(sheet.shown(cx, "B2"), "7.00");
    hover(cx, sign);
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tooltip-card").is_some());

    arke_project::unlock_checklist(&sheet.list, "", &me).unwrap();
    let_refresh(cx);
    wait_for(cx, "the formula to work again", || {
        let lists = arke_project::list_checklists(&root);
        lists.iter().all(|(_, list)| list.frozen.is_empty())
    });
    cx.run_until_parked();
    assert_eq!(sheet.shown(cx, "B2"), "3.00");
    assert!(cx.debug_bounds(sign).is_none());
}

/// Results of now are not shown for signed ones that cannot be read, and the page says why.
#[gpui::test]
fn signed_results_that_cannot_be_read_are_told(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (root, me) = (sheet.project.root.clone(), project_actor());
    let (list, step, rows) = loans(&sheet);
    write_formula(&sheet, &sheet.list, &sheet.id("B2"), "=SUM(LOA!A1:A3)");
    arke_project::set_sign_mark(&root, &sheet.list, &me, "preparer", true).unwrap();
    let table = first_step(&list).table.unwrap();
    let cell = CellId::new(&rows[0], &table.columns[0].id);
    let write = TableEdit::Write(vec![(cell, "10".into())]);
    arke_project::edit_table(&list, &step, &[write], &me).unwrap();
    let kept = root.join(arke_project::DATA_DIR).join("frozen.json");
    let whole = std::fs::read(&kept).unwrap();
    std::fs::write(&kept, &whole[..whole.len() / 2]).unwrap();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let errors = |cx: &mut VisualTestContext| ws.read_with(cx, Workspace::project_errors_for_test);
    let said = errors(cx).join(" ");
    assert!(said.contains("frozen.json"), "{said}");
    assert_eq!(sheet.shown(cx, "B2"), "…");
    // It is said for as long as it is so.
    let_refresh(cx);
    assert!(!errors(cx).is_empty());
    std::fs::write(&kept, whole).unwrap();
    let_refresh(cx);
    cx.deactivate_window();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    let_refresh(cx);
    assert_eq!(errors(cx), Vec::<String>::new());
    assert_eq!(sheet.shown(cx, "B2"), "7.00");
}

/// A row that is deleted here shortens ranges elsewhere; Undo gives them their end back.
#[gpui::test]
fn undoing_a_deletion_puts_ranges_elsewhere_back(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (list, _, rows) = loans(&sheet);
    let me = project_actor();
    let step = sheet.now();
    let table = AnswerType::Table;
    arke_project::update_step(&sheet.list, &step.id, "HERE", &step.text, table, &me).unwrap();
    let cell = {
        let table = first_step(&list).table.unwrap();
        CellId::new(&rows[0], &table.columns[0].id)
    };
    write_formula(&sheet, &list, &cell, "=SUM(HERE!B2:B4)");
    let formula = || {
        let table = first_step(&list).table.unwrap();
        table.row(&cell.row).unwrap().cells[&cell.column]
            .text
            .clone()
    };
    let was = formula();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    right_click(cx, sheet.at("B4"));
    press_drawn(cx, "cell-menu-row".into());
    press_drawn(cx, "cell-menu-row-delete".into());
    wait_for(cx, "the shorter range", || formula() != was);
    cx.run_until_parked();
    assert_eq!(sheet.rows(), 3);
    keys(cx, "ctrl-z");
    wait_for(cx, "the range as it was", || formula() == was);
    assert_eq!(sheet.rows(), 4);
}

/// Undo in the bar takes back what was done last, without a cell picked for Ctrl+Z.
#[gpui::test]
fn the_bar_takes_back_the_last_change_of_a_checklist(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let steps = || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        list.groups[0].steps.len()
    };
    let more = arke_project::load_checklist(&sheet.list).unwrap();
    let group = &more.groups[0].id;
    arke_project::add_step(&sheet.list, Some(group), &project_actor()).unwrap();
    let was = steps();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    // There is nothing to take back yet.
    press_drawn(cx, "bar-undo".into());
    cx.run_until_parked();
    assert_eq!((sheet.rows(), steps()), (4, was));

    right_click(cx, sheet.at("B4"));
    press_drawn(cx, "cell-menu-row".into());
    press_drawn(cx, "cell-menu-row-delete".into());
    wait_for(cx, "the row to go", || sheet.rows() == 3);
    cx.run_until_parked();
    let last = arke_project::load_checklist(&sheet.list).unwrap();
    let last = last.groups[0].steps.last().unwrap().id.clone();
    press_drawn(cx, format!("project-step-{last}"));
    press_drawn(cx, "bar-delete-steps".into());
    wait_for(cx, "the step to go", || steps() == was - 1);
    cx.run_until_parked();

    press_drawn(cx, "bar-undo".into());
    wait_for(cx, "the step to come back", || steps() == was);
    cx.run_until_parked();
    assert_eq!(sheet.rows(), 3, "one change at a time");
    press_drawn(cx, "bar-undo".into());
    wait_for(cx, "the row to come back", || sheet.rows() == 4);
}

/// A cell shows the emoji of its tag, or the usual sign if the tag was given none.
#[gpui::test]
fn a_cell_shows_the_emoji_of_its_tag(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (root, me) = (&sheet.project.root, project_actor());
    let mut tags = Vec::new();
    for (name, emoji) in [("Cash", "🔥"), ("Tax", "")] {
        let state = arke_project::save_project_tag(root, &me, None, name, emoji, 1).unwrap();
        tags.push(state.tags.last().unwrap().id);
    }
    for (place, tag) in ["B2", "B3"].into_iter().zip(&tags) {
        let cell = [sheet.id(place)];
        arke_project::set_cell_tags(&sheet.list, &sheet.step, &cell, &[*tag], None, &me).unwrap();
    }
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let mut shows = |tag: u64| cx.debug_bounds(drawn(format!("tag-mark-{tag}"))).is_some();
    assert!(shows(tags[0]));
    assert!(!shows(tags[1]));
}

/// A cell with several tags shows up to three of them, a narrow one fewer.
#[gpui::test]
fn a_cell_shows_several_of_its_tags(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (root, me) = (&sheet.project.root, project_actor());
    let mut tags = Vec::new();
    for (name, emoji) in [("Cash", "🔥"), ("Tax", ""), ("Late", "⏳"), ("Old", "📚")] {
        let state = arke_project::save_project_tag(root, &me, None, name, emoji, 1).unwrap();
        tags.push(state.tags.last().unwrap().id);
    }
    let cell = sheet.id("B2");
    let column = cell.column.clone();
    arke_project::set_cell_tags(&sheet.list, &sheet.step, &[cell], &tags, None, &me).unwrap();
    for (width, shown) in [(160, 3), (40, 1)] {
        let edit = [arke_project::TableEdit::Width(column.clone(), Some(width))];
        arke_project::edit_table(&sheet.list, &sheet.step, &edit, &me).unwrap();
        let (_ws, _view, _shell, cx) = sheet.open(cx);
        press_drawn(cx, "bar-author-mode".into());
        let mut is_drawn = |id: String| cx.debug_bounds(drawn(id)).is_some();
        let count = tags.iter().filter(|tag| {
            is_drawn(format!("tag-mark-{tag}")) || is_drawn(format!("tag-sign-{tag}"))
        });
        assert_eq!(count.count(), shown, "{width} wide");
    }
}

/// A tag gets an emoji only if one is chosen, and the chosen one can be taken away again.
#[gpui::test]
fn a_tag_is_made_without_an_emoji(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let emojis = || {
        let held = arke_project::load_project(&sheet.project.root).unwrap();
        let tags = held.state.tags.into_iter();
        tags.map(|tag| (tag.name, tag.emoji)).collect::<Vec<_>>()
    };
    right_click(cx, sheet.at("B2"));
    press_drawn(cx, "cell-menu-tags".into());
    for (ix, (name, clicks)) in [("Star", 1), ("Plain", 0), ("Cleared", 2)]
        .into_iter()
        .enumerate()
    {
        cx.simulate_input(name);
        for _ in 0..clicks {
            press_drawn(cx, "tag-emoji-1".into());
        }
        press_drawn(cx, "tag-add".into());
        wait_for(cx, name, || emojis().len() == ix + 1);
        // The dialog has it a moment after the project.
        let_refresh(cx);
    }
    let made = emojis();
    let made: Vec<_> = made
        .iter()
        .map(|(name, emoji)| (&**name, &**emoji))
        .collect();
    assert_eq!(made, [("Star", "⭐"), ("Plain", ""), ("Cleared", "")]);
}

#[gpui::test]
fn a_tag_is_deleted_from_the_dialog(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (root, me) = (&sheet.project.root, project_actor());
    let mut tags = Vec::new();
    for name in ["Cash", "Tax"] {
        let state = arke_project::save_project_tag(root, &me, None, name, "", 1).unwrap();
        tags.push(state.tags.last().unwrap().id);
    }
    let cells = [sheet.id("B2")];
    arke_project::set_cell_tags(&sheet.list, &sheet.step, &cells, &tags, None, &me).unwrap();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    right_click(cx, sheet.at("B2"));
    press_drawn(cx, "cell-menu-tags".into());
    let delete = || format!("tag-delete-{}", tags[0]);
    press_drawn(cx, delete());
    assert!(cx.debug_bounds("tag-delete-page").is_some());
    press_drawn(cx, "tag-delete-no".into());
    press_drawn(cx, delete());
    keys(cx, "escape");
    assert!(cx.debug_bounds("tag-delete-page").is_none(), "back");
    assert!(cx.debug_bounds("project-tag-dialog").is_some());
    let left = || arke_project::load_project(root).unwrap().state.tags.len();
    assert_eq!(left(), 2);
    press_drawn(cx, delete());
    press_drawn(cx, "tag-delete-yes".into());
    wait_for(cx, "one tag is left", || left() == 1);
    cx.run_until_parked();
    assert_eq!(sheet.cell("B2").tags, [tags[1]]);
    // The dialog is still there for the others, and putting them on brings nothing back.
    assert!(cx.debug_bounds(drawn(delete())).is_none());
    press_drawn(cx, "tag-save".into());
    cx.run_until_parked();
    assert_eq!(sheet.cell("B2").tags, [tags[1]]);
}

/// Enter adds the tag that is typed, and Apply does both at once.
#[gpui::test]
fn a_typed_tag_is_added_by_enter_and_by_apply(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let root = &sheet.project.root;
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let names = || {
        let state = arke_project::load_project(root).unwrap().state;
        let names = state.tags.into_iter().map(|tag| tag.name);
        names.collect::<Vec<_>>()
    };
    let ask = |cx: &mut VisualTestContext| {
        right_click(cx, sheet.at("B2"));
        press_drawn(cx, "cell-menu-tags".into());
        assert!(cx.debug_bounds("project-tag-dialog").is_some());
    };
    ask(cx);
    write(cx, "Cash");
    keys(cx, "enter");
    wait_for(cx, "the tag is added", || names() == ["Cash"]);
    cx.run_until_parked();
    assert!(cx.debug_bounds("project-tag-dialog").is_some());
    keys(cx, "escape");
    assert!(sheet.cell("B2").tags.is_empty(), "it was not applied");

    ask(cx);
    write(cx, "Tax");
    press_drawn(cx, "tag-save".into());
    wait_for(cx, "the tag is on the cell", || {
        sheet.cell("B2").tags.len() == 1
    });
    cx.run_until_parked();
    assert_eq!(names(), ["Cash", "Tax"]);
    assert!(cx.debug_bounds("project-tag-dialog").is_none());

    // One that cannot be added leaves the dialog open, with what was typed.
    ask(cx);
    write(cx, "cash");
    press_drawn(cx, "tag-save".into());
    let_refresh(cx);
    assert_eq!(names(), ["Cash", "Tax"]);
    assert!(cx.debug_bounds("project-tag-dialog").is_some());
}

/// What is said about a cell is in sight however far the checklist is scrolled, until the next
/// click.
#[gpui::test]
fn a_notice_is_in_sight_far_down_in_a_checklist(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let body = cx.debug_bounds("project-body").unwrap();
    let top = |cx: &mut VisualTestContext| cx.debug_bounds(sheet.at("A2")).unwrap().top();
    let before = top(cx);
    super::projects::wheel(cx, body.center(), -60.);
    cx.run_until_parked();
    assert!(top(cx) < before, "the checklist is scrolled");
    let seen = |cx: &mut VisualTestContext| {
        let notice = cx.debug_bounds("project-notice")?;
        let bar = cx.debug_bounds("bar-undo").unwrap();
        assert!(notice.top() >= bar.bottom(), "{notice:?} is covered");
        Some(notice)
    };
    for _ in 0..2 {
        sheet.click(cx, "A2");
        assert_eq!(seen(cx), None);
        write(cx, "x");
        assert!(seen(cx).is_some(), "the cell is locked");
    }
    sheet.click(cx, "B3");
    assert_eq!(seen(cx), None);
}

/// Results are those of the checklist that is open, also right after another one was changed.
#[gpui::test]
fn a_checklist_opened_after_a_change_elsewhere_shows_its_results(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (list, step, _) = loans(&sheet);
    write_formula(&sheet, &sheet.list, &sheet.id("B2"), "=SUM(LOA!A1:A3)");
    let other = Sheet {
        dir: tempfile::tempdir().unwrap(),
        project: arke_project::load_project(&sheet.project.root).unwrap(),
        list,
        step,
    };
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    assert_eq!(sheet.shown(cx, "B2"), "7.00");
    open_row(cx, "project-row-Loans.list");
    wait_for_row(cx, other.at("A1"));
    other.click(cx, "A1");
    write(cx, "10");
    keys(cx, "enter");
    other.wait(cx, "A1", "10");
    open_row(cx, "project-row-Planning.list");
    wait_for_row(cx, sheet.at("B2"));
    assert_eq!(sheet.shown(cx, "B2"), "16.00");
}

/// Excel offers its cells with their formulas as well. Only an author gets those.
#[gpui::test]
fn formulas_of_excel_are_pasted_in_author_mode(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, shell, cx) = sheet.open(cx);
    let copied = "ID;PWXL;N;E\nB;Y9;X4;D7 1 8 3\nC;Y8;X2;K2.25\nC;X3;K3\nC;X4;K6.75;ERC[-2]*RC[-1]\n\
        C;Y9;X2;K1\nC;X3;K4\nC;X4;K11;ESUM(R[-7]C:RC[-1])\nE\n";
    *shell.sheet_clipboard.lock() = Some(copied.into());
    let text = "2.3\t3\t6.75\r\n1\t4\t11\r\n";
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.into())));
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "A3");
    keys(cx, "ctrl-v");
    sheet.wait(cx, "A4", "1");
    assert_eq!(sheet.text("A3"), "2.25");
    let (a, b) = (sheet.id("A3"), sheet.id("B3"));
    let wanted = format!("=⟦{}.{}⟧*⟦{}.{}⟧", a.row, a.column, b.row, b.column);
    assert_eq!((sheet.text("C3"), sheet.text("C4")), (wanted, "11".into()));
    let_refresh(cx);
    assert!(cx.debug_bounds("project-notice").is_some());

    // One cell with a formula that needs no other goes in all that are picked.
    let copied = "ID;PWXL;N;E\nB;Y1;X1;D0 0 0 0\nC;Y1;X1;K12;E3*4\nE\n";
    *shell.sheet_clipboard.lock() = Some(copied.into());
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("12".into())));
    sheet.click(cx, "A4");
    keys(cx, "shift-right ctrl-v");
    sheet.wait(cx, "B4", "=3*4");
    assert_eq!(sheet.text("A4"), "=3*4");

    // Who fills in gets the results.
    press_drawn(cx, "bar-author-mode".into());
    sheet.click(cx, "B2");
    keys(cx, "ctrl-v");
    sheet.wait(cx, "B2", "12");
}

/// The author sees what is written in the cells for users to start from: where they filled in
/// something else, a sign says what.
#[gpui::test]
fn the_author_sees_which_cells_users_filled_in(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    sheet.click(cx, "B2");
    write(cx, "1200");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "1200");
    let sign = |place: &str| {
        let id = sheet.id(place);
        let sign = format!("table-filled-{}-{}.{}", sheet.step, id.row, id.column);
        drawn(sign)
    };
    let_refresh(cx);
    assert!(cx.debug_bounds(sign("B2")).is_none(), "users see it itself");
    press_drawn(cx, "bar-author-mode".into());
    wait_for_row(cx, sign("B2"));
    assert!(cx.debug_bounds(sign("B3")).is_none());
}

/// Judging the rules of a large project takes a while. That is done once for an entry, and not at
/// all for a comment or a frame in which nothing changed.
#[gpui::test]
fn the_rules_are_judged_only_for_what_they_go_by(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let made = arke_project::add_step(&sheet.list, None, &project_actor()).unwrap();
    let ask = made.groups.last().unwrap().steps.last().unwrap().id.clone();
    sheet.hide_by_b2(RuleWhen::More("100".into()), &[(Some("B3"), None)]);
    let (ws, _view, _shell, cx) = sheet.open(cx);
    let_refresh(cx);
    let judged = |cx: &mut VisualTestContext| ws.read_with(cx, Workspace::verdicts_made_for_test);
    let before = judged(cx);
    super::projects::type_comment(cx, &ask, "Seen and agreed");
    sheet.click(cx, "B2");
    let comment = || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        list.step(&ask).unwrap().answer.comment.clone()
    };
    wait_for(cx, "the comment to be saved", || {
        comment() == "Seen and agreed"
    });
    let_refresh(cx);
    assert_eq!(judged(cx), before);
    write(cx, "150");
    assert_eq!(judged(cx), before, "it is not entered yet");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "150");
    let_refresh(cx);
    assert_eq!(judged(cx), before + 1);
    // What a colleague does counts.
    let (before, me) = (judged(cx), project_actor());
    arke_project::update_step(&sheet.list, &ask, "ASK", "Ask", AnswerType::YesNo, &me).unwrap();
    let_refresh(cx);
    assert_eq!(judged(cx), before + 1);
}

/// The history has a file for each change: the page is there before it was read, and it follows.
#[gpui::test]
fn the_history_comes_after_the_page(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "project-history".into());
    wait_for_row(cx, "project-history-line-0");
    let lines = |cx: &mut VisualTestContext| {
        let line = |ix: &usize| drawn(format!("project-history-line-{ix}"));
        (0..12)
            .take_while(|ix| cx.debug_bounds(line(ix)).is_some())
            .count()
    };
    let before = lines(cx);
    assert!(before < 12);
    sheet.click(cx, "B2");
    write(cx, "5");
    keys(cx, "enter");
    sheet.wait(cx, "B2", "5");
    let_refresh(cx);
    assert_eq!(lines(cx), before + 1);
}

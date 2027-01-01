// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a person does in an unusual order: the format of numbers changes under an open checklist,
//! keys come after a click elsewhere, and a page or tab is closed with something unsaved.

use arke_project::{AnswerType, AnswerValue, Book, DateOrder, NumberStyle, StepPatch, TableEdit};
use gpui::ClipboardItem;

use super::project_key_windows::{place, row};
use super::project_keys::{keys, shown};
use super::project_numbers::choose;
use super::project_rules::{Audit, audit};
use super::project_tables::Sheet;
use super::projects::{
    drawn, let_refresh, open_ready_project, press_drawn, project_actor, ready_project, wait_for,
    wait_for_row,
};
use super::screen::{self, Screen};
use super::*;

const GREEK: NumberStyle = NumberStyle {
    decimal: ',',
    group: '.',
    order: DateOrder::DayMonthYear,
    date: '/',
};

fn cells(cx: &mut VisualTestContext) -> Vec<String> {
    screen::connect(cx);
    let screen = Screen::read(cx);
    let names = screen.labels("Cell").into_iter();
    names.map(|name| name.trim().to_owned()).collect()
}

fn has_cell(cx: &mut VisualTestContext, name: &str) -> bool {
    for _ in 0..10 {
        let_refresh(cx);
        if cells(cx).iter().any(|cell| cell == name) {
            return true;
        }
    }
    false
}

/// Adds a step that is answered with `text`, and the formula in `B2` that is twice that.
fn double(sheet: &Sheet, text: &str) {
    let me = project_actor();
    let made = arke_project::add_step(&sheet.list, None, &me).unwrap();
    let steps = made.groups.iter().flat_map(|group| &group.steps);
    let step = steps.last().unwrap().id.clone();
    let list = &sheet.list;
    arke_project::update_step(list, &step, "LOA-9", "How much?", AnswerType::Text, &me).unwrap();
    let held = arke_project::load_checklist(list).unwrap();
    let answer = StepPatch {
        step_id: step.clone(),
        expected_revision: held.step(&step).unwrap().answer.revision,
        value: Some(AnswerValue::Text(text.into())),
        complete: false,
        comment: String::new(),
    };
    arke_project::save_answers(list, &[answer], &me).unwrap();
    let held = arke_project::load_checklist(list).unwrap();
    let style = NumberStyle::default();
    let (book, cell) = (Book::of_lists([&held]), sheet.id("B2"));
    let formula = book.read(&sheet.step, &cell, "='LOA-9'!ANSWER*2", &style);
    sheet.edit(&[TableEdit::Write(vec![(cell, formula.unwrap())])]);
}

/// The project gets the format that this computer has anyway. The open checklist goes on with the
/// figures that it had without one, until it is closed.
#[gpui::test]
fn an_open_checklist_is_worked_out_anew_with_a_format(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    double(&sheet, "1.500");
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    assert!(has_cell(cx, "B2 3,000.00"), "{:?}", cells(cx));
    let style = NumberStyle::default();
    arke_project::save_numbers(&sheet.project.root, &project_actor(), Some(style)).unwrap();
    assert!(has_cell(cx, "B2 3.00"), "1.500 is 1.5 now: {:?}", cells(cx));
}

/// Excel on this computer writes `,` between values. In a project with decimal commas that is
/// another formula.
#[gpui::test]
fn a_pasted_formula_is_read_as_this_computer_writes(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    arke_project::save_numbers(&sheet.project.root, &project_actor(), Some(GREEK)).unwrap();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let text = ClipboardItem::new_string("=SUM(1,5)".into());
    cx.update(|_, cx| cx.write_to_clipboard(text));
    press_drawn(cx, sheet.at("B3").into());
    keys(cx, "ctrl-v");
    wait_for(cx, "the formula", || sheet.text("B3").starts_with('='));
    assert_eq!(sheet.text("B3"), "=SUM(1,5)", "it is 6 there and 1.5 here");
}

/// Escape comes while the setup is being saved: the page is there, and every key on it is dead,
/// as a question is asked that nobody can see.
#[gpui::test]
fn no_question_is_left_over_when_the_setup_was_saved(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Setup");
    let docs = arke_project::docs_dir(&project.root);
    for name in ["a.txt", "b.txt"] {
        std::fs::write(docs.join(name), b"x").unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-a.txt");
    press_drawn(cx, "bar-setup".into());
    wait_for_row(cx, "setup-numbers-own");
    choose(cx, "1.234,50");
    let save = cx.debug_bounds("project-setup-save").unwrap().center();
    cx.update(|window, cx| {
        let (button, modifiers) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        let down = gpui::MouseDownEvent {
            position: save,
            modifiers,
            button,
            click_count: 1,
            first_mouse: false,
        };
        let up = gpui::MouseUpEvent {
            position: save,
            modifiers,
            button,
            click_count: 1,
        };
        window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
        window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
        window.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
    });
    wait_for(cx, "the format", || {
        let held = arke_project::load_project(&project.root);
        held.is_ok_and(|held| held.state.numbers.is_some())
    });
    let_refresh(cx);
    assert!(!shown(cx, "project-setup-close"), "the setup is closed");
    assert!(!shown(cx, "setup-leave-card"));
    press_drawn(cx, "project-row-a.txt".into());
    keys(cx, "down");
    assert!(row(cx).contains("b.txt"), "the arrow is dead: {}", row(cx));
}

fn open_scope<'a>(
    audit: &Audit,
    cx: &'a mut TestAppContext,
) -> (Arc<FakeShell>, &'a mut VisualTestContext) {
    let (_ws, _view, shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1300.), gpui::px(1400.)));
    press_drawn(cx, "project-row-Scope.list".into());
    wait_for_row(cx, drawn(format!("project-step-{}", audit.ask)));
    press_drawn(cx, "bar-author-mode".into());
    (shell, cx)
}

fn no_file_goes(shell: &FakeShell, cx: &mut VisualTestContext, why: &str) {
    let_refresh(cx);
    assert!(!shown(cx, "project-confirm-delete-card"), "{why}");
    assert!(shell.tracked_deletes.lock().is_empty(), "{why}");
}

/// The keyboard went from the tree back to the checklist with the mouse. Delete takes the file that
/// is still selected in the tree.
#[gpui::test]
fn delete_after_a_click_in_the_checklist_does_not_take_a_file(cx: &mut TestAppContext) {
    let audit = audit();
    let (shell, cx) = open_scope(&audit, cx);
    keys(cx, "f6 down");
    assert_eq!(place(cx), "project-tree");
    let other = row(cx);
    assert!(!other.contains("Scope"), "{other}");
    // Beside the title, where nothing is to be pressed.
    let tree = cx.debug_bounds("project-tree").unwrap();
    let mut at = cx.debug_bounds("project-content").map(|area| area.center());
    if at.is_none() {
        let last = audit.cash_steps.last().unwrap();
        let step = cx
            .debug_bounds(drawn(format!("project-step-{last}")))
            .unwrap();
        at = Some(gpui::point(step.center().x, step.bottom() + gpui::px(120.)));
    }
    let at = at.unwrap();
    assert!(!tree.contains(&at));
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    assert_ne!(place(cx), "project-tree", "the keyboard left the tree");
    keys(cx, "delete");
    no_file_goes(&shell, cx, &format!("{other} is not where the keyboard is"));
}

/// Shift+F6 gave the keyboard back to the steps. Enter there opens what is selected in the tree, in
/// place of the checklist that is being worked on.
#[gpui::test]
fn enter_on_the_steps_does_not_open_what_the_tree_has(cx: &mut TestAppContext) {
    let audit = audit();
    let (_shell, cx) = open_scope(&audit, cx);
    keys(cx, "f6 down shift-f6 down");
    assert!(row(cx).contains(&audit.ask), "{}", row(cx));
    keys(cx, "enter");
    let_refresh(cx);
    assert!(
        shown(cx, drawn(format!("project-step-{}", audit.ask))),
        "another checklist is open now"
    );
}

/// F2 there gives another item a new name.
#[gpui::test]
fn f2_on_the_steps_does_not_rename_what_the_tree_has(cx: &mut TestAppContext) {
    let audit = audit();
    let (_shell, cx) = open_scope(&audit, cx);
    keys(cx, "f6 down shift-f6 down f2");
    let_refresh(cx);
    assert!(!shown(cx, "place-rename-box"));
}

/// The tab is closed with the setup open and changed. Nothing is asked.
#[gpui::test]
fn closing_the_tab_asks_about_the_setup(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Setup");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "bar-setup".into());
    wait_for_row(cx, "setup-numbers-own");
    choose(cx, "1.234,50");
    let tab = ws.update(cx, |ws, _| ws.active);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(tab, window, cx));
    let_refresh(cx);
    assert!(shown(cx, "setup-leave-card"), "the change is gone unasked");
    press_drawn(cx, "setup-leave-no".into());

    // The window asks too, closed by the system or by anything else.
    assert!(!cx.simulate_close(), "the window goes unasked");
    cx.run_until_parked();
    press_drawn(cx, "setup-leave-no".into());
    cx.update(Workspace::close_window);
    cx.run_until_parked();
    press_drawn(cx, "setup-leave-yes".into());
    cx.update(Workspace::close_window);
    assert!(cx.windows().is_empty(), "it stays with nothing to ask");
}

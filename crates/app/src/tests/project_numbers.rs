// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project writes numbers and dates in one way for everyone in it. The tests' computer writes
//! them as `1,234.50`.

use arke_project::{AnswerType, AnswerValue, DateOrder, NumberStyle, StepPatch};
use gpui::ClipboardItem;

use super::kit::press;
use super::project_key_windows::{go, place};
use super::project_keys::{keys, shown};
use super::project_tables::Sheet;
use super::projects::{
    let_refresh, open_planning, open_ready_project, press_drawn, project_actor, ready_project,
    wait_for, wait_for_row,
};
use super::screen::{self, Screen};
use super::*;

const GREEK: NumberStyle = NumberStyle {
    decimal: ',',
    group: '.',
    order: DateOrder::DayMonthYear,
    date: '/',
};

fn saved(root: &Path) -> Option<NumberStyle> {
    arke_project::load_project(root).unwrap().state.numbers
}

/// The names of the table's cells on the screen, which are where they are and what they show.
fn cells(cx: &mut VisualTestContext) -> Vec<String> {
    screen::connect(cx);
    let screen = Screen::read(cx);
    let names = screen.labels("Cell").into_iter();
    names.map(|name| name.trim().to_owned()).collect()
}

fn wait_cell(cx: &mut VisualTestContext, name: &str) {
    for _ in 0..40 {
        let_refresh(cx);
        if cells(cx).iter().any(|cell| cell == name) {
            return;
        }
    }
    panic!("no {name}: {:?}", cells(cx));
}

/// Closes the checklist and opens the setup.
pub(super) fn set_up(cx: &mut VisualTestContext) {
    press_drawn(cx, "project-close-corner".into());
    let_refresh(cx);
    press_drawn(cx, "bar-setup".into());
    wait_for_row(cx, "setup-numbers-own");
}

/// Chooses the format by what it looks like, on the page of the setup.
pub(super) fn choose(cx: &mut VisualTestContext, look: &str) {
    screen::connect(cx);
    screen::click(cx, look);
    cx.run_until_parked();
}

#[gpui::test]
fn the_project_says_how_numbers_are_written(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let root = sheet.project.root.clone();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
    press_drawn(cx, sheet.at("B2").into());
    cx.simulate_input("1234.5");
    keys(cx, "enter");
    wait_for(cx, "the number", || sheet.text("B2") == "1234.5");
    wait_cell(cx, "B2 1,234.50");

    set_up(cx);
    assert!(!shown(cx, "setup-dates-0"), "as on each computer");
    choose(cx, "1.234,50");
    choose(cx, "31.12.2026");
    press_drawn(cx, "project-setup-save".into());
    let chosen = NumberStyle { date: '.', ..GREEK };
    wait_for(cx, "the format", || saved(&root) == Some(chosen));
    let_refresh(cx);
    open_planning(cx, &sheet.step);
    wait_cell(cx, "B2 1.234,50");

    // What is typed is read in it too.
    press_drawn(cx, sheet.at("B3").into());
    cx.simulate_input("2.400,5");
    keys(cx, "enter");
    wait_for(cx, "the number", || sheet.text("B3") == "2400.5");
    press_drawn(cx, sheet.at("A3").into());
    cx.simulate_input("5.1.2026");
    keys(cx, "enter");
    wait_for(cx, "the date", || sheet.text("A3") == "2026-01-05");
    wait_cell(cx, "A3 05.01.2026");

    // A spreadsheet on this computer has its own way.
    press_drawn(cx, sheet.at("B3").into());
    keys(cx, "ctrl-c");
    let copied = cx.update(|_, cx| cx.read_from_clipboard()).unwrap();
    assert_eq!(copied.text().unwrap(), "2,400.50");
    let text = ClipboardItem::new_string("7,000.25".into());
    cx.update(|_, cx| cx.write_to_clipboard(text));
    press_drawn(cx, sheet.at("B4").into());
    keys(cx, "ctrl-v");
    wait_for(cx, "the pasted number", || sheet.text("B4") == "7000.25");
    wait_cell(cx, "B4 7.000,25");

    // And the preview of a file goes by the project.
    let preview =
        crate::workspace::project::preview_markdown(&sheet.list, &NumberStyle::default()).unwrap();
    assert!(preview.contains("7.000,25"), "{preview}");

    // Back to each computer's own.
    set_up(cx);
    press_drawn(cx, "setup-numbers-own".into());
    press_drawn(cx, "project-setup-save".into());
    wait_for(cx, "no format", || saved(&root).is_none());
    let_refresh(cx);
    open_planning(cx, &sheet.step);
    wait_cell(cx, "B2 1,234.50");
}

/// A number that is being typed when the format changes is the one that was meant.
#[gpui::test]
fn an_open_cell_is_read_as_it_was_begun(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, sheet.at("B2").into());
    cx.simulate_input("1,234");
    arke_project::save_numbers(&sheet.project.root, &project_actor(), Some(GREEK)).unwrap();
    let_refresh(cx);
    keys(cx, "enter");
    wait_for(cx, "the number", || sheet.text("B2") == "1234");
    wait_cell(cx, "B2 1.234,00");
}

/// Has the project write numbers as this computer, and answers a step with a number in a text.
pub(super) fn answer_in_text(sheet: &Sheet) -> String {
    let me = project_actor();
    let root = &sheet.project.root;
    arke_project::save_numbers(root, &me, Some(NumberStyle::default())).unwrap();
    let made = arke_project::add_step(&sheet.list, None, &me).unwrap();
    let steps = made.groups.iter().flat_map(|group| &group.steps);
    let step = steps.last().unwrap().id.clone();
    arke_project::update_step(
        &sheet.list,
        &step,
        "LOA-9",
        "How much?",
        AnswerType::Text,
        &me,
    )
    .unwrap();
    let list = arke_project::load_checklist(&sheet.list).unwrap();
    let held = list.step(&step).unwrap();
    let answer = StepPatch {
        step_id: step.clone(),
        expected_revision: held.answer.revision,
        value: Some(AnswerValue::Text("2,400".into())),
        complete: false,
        comment: String::new(),
    };
    arke_project::save_answers(&sheet.list, &[answer], &me).unwrap();
    step
}

/// An answer that was typed as a text means another number then, which has to be seen first.
#[gpui::test]
fn answers_that_change_their_meaning_are_told_first(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let root = sheet.project.root.clone();
    let step = answer_in_text(&sheet);

    let (_ws, _view, _shell, cx) = sheet.open(cx);
    set_up(cx);
    choose(cx, "1.234,50");
    press_drawn(cx, "project-setup-save".into());
    wait_for_row(cx, "setup-numbers-card");
    let screen = Screen::read(cx);
    assert!(format!("{:?}", screen.labels("Dialog")).contains("typed as text"));
    drop(screen);
    assert!(place(cx).starts_with("setup-numbers-"), "{}", place(cx));
    keys(cx, "escape");
    assert!(!shown(cx, "setup-numbers-card"));
    assert_eq!(saved(&root), Some(NumberStyle::default()));

    press_drawn(cx, "project-setup-save".into());
    wait_for_row(cx, "setup-numbers-card");
    press_drawn(cx, "setup-numbers-yes".into());
    wait_for(cx, "the format", || saved(&root) == Some(GREEK));
    let_refresh(cx);
    let list = arke_project::load_checklist(&sheet.list).unwrap();
    let held = list.step(&step).unwrap().answer.value.clone();
    assert_eq!(held, Some(AnswerValue::Text("2,400".into())), "it stays");
}

/// The formats are one stop each with the arrows inside, and a choice is not lost unasked.
#[gpui::test]
fn the_format_is_chosen_by_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Keys");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "bar-setup".into());
    go(cx, "setup-numbers-own");
    keys(cx, "right");
    press(cx, "space");
    assert_eq!(place(cx), "setup-numbers-0");
    keys(cx, "tab");
    assert!(place(cx).starts_with("setup-dates-"), "{}", place(cx));
    keys(cx, "escape");
    assert!(shown(cx, "setup-leave-card"), "it is not saved");
    press_drawn(cx, "setup-leave-no".into());
    press_drawn(cx, "project-setup-save".into());
    wait_for(cx, "the format", || saved(&project.root) == Some(GREEK));
}

#[gpui::test]
fn a_new_project_writes_as_the_computer_it_is_made_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Old");
    assert_eq!(saved(&project.root), None, "older ones go on as they were");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, Workspace::ask_new_project);
    wait_for_row(cx, "project-create");
    go(cx, "text-input");
    keys(cx, "ctrl-a");
    cx.simulate_input("New one");
    keys(cx, "enter");
    let made = dir.path().join("New one");
    wait_for(cx, "the project", || {
        arke_project::load_project(&made)
            .is_ok_and(|project| project.state.numbers == Some(NumberStyle::default()))
    });
}

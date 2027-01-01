// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The bar under the ribbon: it shows what is in the cell at the caret, and takes another formula.

use egui::{Key, Modifiers, Rect};
use serde_json::json;
use wordcraft_doc::Pos;

use crate::dialogs::bar::{BUTTON, FIELD};
use crate::dialogs::reading::hold;
use crate::doc_cells;
use crate::testing::{Client, Window};

const PAGE: &str = "Document";
/// What is said of a cell that is not there.
const WRONG: &str = "The table has no cell";

fn report_of(client: &Client) -> Window {
    let mut window = Window::new();
    window.save_as(&client.report());
    window
}

/// A report with two cells, and a text behind them. The caret is at its end.
fn two(client: &Client) -> Window {
    let mut window = report_of(client);
    window.link("2400");
    window.write(" and ");
    insert(&mut window, "=R1*2");
    window.write(" in all");
    window.wait_for("2400 and 4800 in all");
    window
}

/// Types a formula in the dialog for a new cell.
fn insert(window: &mut Window, formula: &str) {
    window.ask("slide.insert");
    window.write_over(formula);
    window.click("Insert");
}

/// A cell of the checklist, as it is typed.
fn named(client: &Client, place: &str) -> String {
    let code = client.list().step(&client.table).unwrap().code.clone();
    format!("='{code}'!{place}")
}

fn click_cell(window: &mut Window, number: usize) {
    let at: Rect = window.cells()[number];
    window.click_at(at.center());
}

/// Where the page begins, which must not move.
fn top(window: &mut Window) -> f32 {
    window.cells()[0].top()
}

#[test]
fn the_bar_shows_the_cell_at_the_caret() {
    let client = Client::new();
    let mut window = two(&client);
    let before = top(&mut window);
    assert!(window.tells("No Cell") && !window.is_enabled(BUTTON));
    assert_eq!(window.field_called(FIELD), "");
    click_cell(&mut window, 0);
    assert!(window.tells("Cell R1") && window.is_enabled(BUTTON));
    assert_eq!(window.field_called(FIELD), named(&client, "B1"));
    click_cell(&mut window, 1);
    assert!(window.tells("Cell R2"));
    assert_eq!(window.field_called(FIELD), "=R1*2");
    window.press(Key::End);
    assert!(window.tells("No Cell"));
    assert!((top(&mut window) - before).abs() < f32::EPSILON);
}

#[test]
fn a_formula_is_typed_in_the_bar() {
    let client = Client::new();
    let mut window = two(&client);
    click_cell(&mut window, 1);
    window.press(Key::F2);
    assert_eq!(window.focused(), FIELD);
    window.write("=R1*3");
    window.press(Key::Enter);
    assert_eq!(window.focused(), PAGE);
    window.wait_for("2400 and 7200 in all");
    assert_eq!(window.field_called(FIELD), "=R1*3");
    // It is one step back, as from the dialog.
    window.ask("edit.undo");
    window.wait_for("2400 and 4800 in all");
    assert_eq!(window.field_called(FIELD), "=R1*2");

    // Escape puts it back.
    click_cell(&mut window, 1);
    window.press(Key::F2);
    window.write("=R1*9");
    assert_eq!(window.field_called(FIELD), "=R1*9");
    window.press(Key::Escape);
    assert_eq!(window.focused(), PAGE);
    assert_eq!(window.field_called(FIELD), "=R1*2");
    assert!(window.text().contains("4800"));

    // So it is with a link, as it is called in the project.
    window.press(Key::F2);
    window.write(&named(&client, "B2"));
    window.press(Key::Enter);
    window.wait_for("2400 and 5% in all");
    // A click elsewhere is as good as Enter.
    window.press(Key::F2);
    window.write("=R1/2");
    click_cell(&mut window, 0);
    window.wait_for("2400 and 1200 in all");
    assert!(window.tells("Cell R1"));
}

#[test]
fn what_is_wrong_in_the_bar_is_said() {
    let client = Client::new();
    let mut window = two(&client);
    click_cell(&mut window, 1);
    window.press(Key::F2);
    window.write(&named(&client, "Z9"));
    window.press(Key::Enter);
    // What is wrong is said there, and can be corrected.
    assert_eq!(window.focused(), FIELD);
    assert_eq!(window.field_called(FIELD), named(&client, "Z9"));
    assert!(window.shows(WRONG));
    window.press(Key::Backspace);
    window.press(Key::Backspace);
    assert!(!window.shows(WRONG));
    window.write("B1");
    window.press(Key::Enter);
    window.wait_for("2400 and 2400 in all");
    // Who goes elsewhere is told that nothing came of it.
    window.press(Key::F2);
    window.write("=R1+");
    click_cell(&mut window, 0);
    assert!(window.shows("R2 stays as it was"));
    click_cell(&mut window, 1);
    assert_eq!(window.field_called(FIELD), named(&client, "B1"));
}

#[test]
fn the_button_opens_the_dialog_with_what_is_typed() {
    let client = Client::new();
    let mut window = two(&client);
    click_cell(&mut window, 1);
    window.click(BUTTON);
    assert!(window.has_dialog() && window.shows("Edit Slide Cell"));
    assert_eq!(window.field(0), "=R1*2");
    window.click("Cancel");
    window.press(Key::F2);
    window.write("=R1*5");
    window.click(BUTTON);
    assert!(window.has_dialog());
    assert_eq!(window.field(0), "=R1*5");
    window.click("Change");
    window.wait_for("2400 and 12000 in all");
}

#[test]
fn a_locked_cell_is_shown_in_the_bar_and_stays() {
    let client = Client::new();
    let mut window = two(&client);
    click_cell(&mut window, 1);
    window.ask("slide.properties");
    window.click_box("Locked");
    window.click("Change");
    click_cell(&mut window, 1);
    let locked = format!("{FIELD}, locked");
    assert!(window.tells("Cell R2") && !window.is_enabled(BUTTON));
    assert_eq!(window.field_called(&locked), "=R1*2");
    let at = window.at(&locked);
    window.click_at(at);
    window.write("5");
    assert_eq!(window.field_called(&locked), "=R1*2");
    assert_eq!(window.text().trim_end(), "2400 and 4800 in all");
}

#[test]
fn the_bar_waits_for_a_project_that_is_still_read() {
    let client = Client::new();
    let mut window = two(&client);
    click_cell(&mut window, 1);
    let held = hold::all();
    window.press(Key::F2);
    window.write(&named(&client, "B1+1"));
    window.press(Key::Enter);
    assert!(window.text().contains("4800"));
    drop(held);
    window.wait_for("2400 and 2401 in all");
}

#[test]
fn the_keys_reach_the_bar_from_the_page() {
    let client = Client::new();
    let mut window = two(&client);
    // Beside a cell is at it.
    window.run("caret.set", json!({"pos": Pos::body(0, 0)}));
    window.press(Key::F2);
    assert_eq!(window.focused(), FIELD);
    window.press_with(Key::Tab, Modifiers::SHIFT);
    assert_eq!(window.focused(), BUTTON);
    window.press(Key::Enter);
    assert!(window.has_dialog());
    window.click("Cancel");
    // Without a cell it does nothing.
    window.press(Key::End);
    window.press(Key::F2);
    assert_eq!(window.focused(), PAGE);
    let report = doc_cells::report(&window.app.word.session.doc).unwrap();
    assert_eq!(report.cells.len(), 2);
}

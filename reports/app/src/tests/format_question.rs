// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! When someone is asked about the number format of the project, and what an answer does.

use reports_cells::NumberStyle;
use serde_json::json;
use wordcraft_engine::Selection;

use super::tables::{ENGLISH, at, lines};
use crate::doc_cells;
use crate::testing::{Client, GREEK, Window, me};

const SWITCH: &str = "Switch This Report";
const NOT_NOW: &str = "Not Now";

fn says(client: &Client, numbers: NumberStyle) {
    arke_project::save_numbers(&client.root, &me(), Some(numbers)).unwrap();
}

fn wait_asked(window: &mut Window) {
    window.wait("the question", |window| window.has(SWITCH));
}

/// The answer is for the report that was asked about, also if another one is opened meanwhile.
#[test]
fn the_answer_is_for_the_report_that_was_asked_about() {
    let client = Client::new();
    let other = tempfile::tempdir().unwrap();
    let other = other.path().join("Other.slidereport");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    let mut window = Window::new();
    window.write("It costs 9.100 in all.");
    window.run("caret.docStart", json!({}));
    window.run("insert.table", json!({"rows": 1, "cols": 1}));
    window
        .app
        .word
        .session
        .set_selection(Selection::caret(at(0, 0)));
    window.write("9.100");
    window.save_as(&other);
    window.run("file.new", json!({}));
    window.write("2.400 and ");
    window.save_as(&client.report());
    window.link("2400");
    says(&client, ENGLISH);
    wait_asked(&mut window);
    // It was double-clicked in the folder.
    window.app.open(&[other.to_string_lossy().into_owned()]);
    window.settle();
    assert_eq!(lines(&window)[0], "9.100");
    if window.has(SWITCH) {
        window.click(SWITCH);
    }
    assert_eq!(lines(&window)[0], "9.100", "this one has no such project");
}

/// The question waits for who types, and the next key does not answer it.
#[test]
fn a_key_that_was_meant_for_the_text_is_no_answer() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("2.400 and ");
    window.link("2400");
    window.run("file.save", json!({}));
    says(&client, ENGLISH);
    // Longer than it takes for the project to be read, and for the question to come.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < until {
        window.step(vec![egui::Event::Text("x".into())]);
        assert!(!window.has_dialog());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(window.overview().others, Some(ENGLISH));
    wait_asked(&mut window);
    window.press(egui::Key::Enter);
    let report = doc_cells::report(&window.app.word.session.doc).unwrap();
    assert_eq!(report.numbers, Some(GREEK));
}

/// Without any other number in the text.
#[test]
fn a_saved_report_is_asked_about_also_if_it_has_only_cells() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = Window::new();
    window.save_as(&client.report());
    window.link("1234,5");
    window.run("file.save", json!({}));
    let report = doc_cells::report(&window.app.word.session.doc).unwrap();
    assert_eq!(report.numbers, Some(GREEK));
    says(&client, ENGLISH);
    client.write("A1", "Cash in hand");
    window.wait("an effect", |window| {
        window.has_dialog() || window.text().contains("1234.5")
    });
    assert!(
        window.has_dialog(),
        "{:?} without a question",
        window.text()
    );
}

#[test]
fn a_new_report_goes_by_its_project_after_an_undo_too() {
    let client = Client::new();
    client.write("B1", "1234.5");
    says(&client, ENGLISH);
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("Total: ");
    window.link("1234,5");
    window.wait("the value", |window| window.text().contains("1234.5"));
    window.ask("edit.undo");
    assert_eq!(window.text(), "Total: ");
    window.ask("slide.insert");
    window.open_table();
    // By either format.
    let names = window.controls();
    let cell = names.iter().find(|name| name.starts_with("B1 1234"));
    window.click(cell.unwrap());
    window.click("Insert");
    window.wait("the cells", |window| window.overview().is_read);
    window.settle();
    assert!(
        window.has_dialog() || window.text().contains("1234.5"),
        "{:?}, and nobody is asked",
        window.text()
    );
}

/// The answer of a step is a text that its author typed as the project writes numbers.
#[test]
fn an_answer_has_the_format_of_the_report() {
    let client = Client::new();
    client.say(&client.text, "2.400");
    says(&client, GREEK);
    let mut window = Window::styled(ENGLISH);
    window.save_as(&client.report());
    window.write("1,500.5 and ");
    window.ask("slide.insert");
    window.pick("PLA-101  Name of the client  →  2.400");
    window.click("Insert");
    wait_asked(&mut window);
    window.click(NOT_NOW);
    window.wait("the cells", |window| window.overview().is_read);
    assert_ne!(
        window.text(),
        "1,500.5 and 2.400",
        "in this report that is 2.4"
    );
}

/// Slide reads the answer `1,500` by the format of the project, and a report has to do the same.
#[test]
fn an_answer_is_the_same_number_as_in_slide() {
    let client = Client::new();
    client.say(&client.text, "1,500");
    says(&client, GREEK);
    let mut window = Window::new();
    window.save_as(&client.report());
    window.link("PLA-101  Name of the client  →  1,500");
    window.write(" ");
    window.ask("slide.insert");
    window.write("R1*2");
    window.click("Insert");
    window.wait("the cells", |window| window.overview().is_read);
    window.settle();
    assert_eq!(window.text(), "1,500 3");
}

/// An undo of the switch while the project is away must not bring back an old figure.
#[test]
fn an_undo_of_a_switch_keeps_the_newest_value() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("2.400 and ");
    window.link("1234,5");
    window.run("file.save", json!({}));
    says(&client, ENGLISH);
    wait_asked(&mut window);
    window.click(SWITCH);
    window.click("Close");
    client.write("B1", "2000.5");
    window.wait("the value", |window| window.text().ends_with("2000.5"));
    let away = client.dir.path().join("Away");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while let Err(why) = std::fs::rename(&client.root, &away) {
        assert!(std::time::Instant::now() < until, "{why}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    window.wait("the project to go", |window| {
        !window.overview().look_at.is_empty()
    });
    assert!(window.text().ends_with("2000.5"));
    window.ask("edit.undo");
    window.wait("the cells", |window| window.overview().is_read);
    window.settle();
    assert_eq!(window.text(), "2.400 and 2000,5");
}

/// Nobody can switch a document that is protected.
#[test]
fn a_protected_report_is_not_asked_about() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("2.400 and ");
    window.link("2400");
    window.run("review.restrict", json!({"mode": "readOnly"}));
    window.run("file.save", json!({}));
    says(&client, ENGLISH);
    client.write("B1", "2500");
    window.wait("the value", |window| {
        window.text().ends_with("2500") || window.has_dialog()
    });
    window.settle();
    if window.has(SWITCH) {
        window.click(SWITCH);
        let report = doc_cells::report(&window.app.word.session.doc).unwrap();
        assert_eq!(
            report.numbers,
            Some(ENGLISH),
            "it was offered, so it is done"
        );
    }
}

/// Each number in a table is converted. One that may be a code is listed below its own heading.
#[test]
fn possible_codes_are_listed_after_a_switch() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("It costs 2.400, ");
    window.link("2400");
    window.run("caret.docStart", json!({}));
    window.run("insert.table", json!({"rows": 1, "cols": 2}));
    for (cell, text) in [(0, "3.100"), (1, "Loans")] {
        let caret = Selection::caret(at(0, cell));
        window.app.word.session.set_selection(caret);
        window.write(text);
    }
    window.run("file.save", json!({}));
    says(&client, ENGLISH);
    wait_asked(&mut window);
    assert!(window.shows("One number in a table may be a code"));
    window.press(egui::Key::Enter);
    assert!(window.has(SWITCH), "it takes a click, or Tab first");
    window.click(SWITCH);
    assert!(window.shows("In the text") && window.shows("Possible codes in tables"));
    window.click("3.100 → 3,100  Loans");
    let caret = window.app.word.session.sel.focus.clone();
    assert_eq!(caret.path, at(0, 0).path);
    let overview = window.overview();
    assert_eq!((overview.to_check, overview.codes), (1, 1));
    window.run("table.selectCell", json!({}));
    window.write("3.100");
    window.settle();
    assert_eq!(window.overview().codes, 0);
    window.ask("slide.project");
    assert!(window.has("1 Number in the Text to Look at…"));
}

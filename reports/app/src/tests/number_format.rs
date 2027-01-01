// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A report writes numbers as it says, and as its project once someone agrees.

use std::path::Path;

use reports_cells::{DateOrder, NumberStyle};
use serde_json::json;
use wordcraft_doc::{Pos, StoryRef};
use wordcraft_engine::Selection;

use crate::doc_cells;
use crate::testing::{Client, GREEK, Window, me};

const ENGLISH: NumberStyle = NumberStyle {
    decimal: '.',
    group: ',',
    order: DateOrder::DayMonthYear,
    date: '/',
};
const SWITCH: &str = "Switch This Report";
const NOT_NOW: &str = "Not Now";

fn says(client: &Client, numbers: Option<NumberStyle>) {
    arke_project::save_numbers(&client.root, &me(), numbers).unwrap();
}

fn saved(window: &Window) -> Option<NumberStyle> {
    let doc = &window.app.word.session.doc;
    doc_cells::report(doc).unwrap().numbers
}

/// Until the question is there.
fn wait_asked(window: &mut Window) {
    window.wait("the question", |window| window.has(SWITCH));
}

fn caret(window: &mut Window, row: u32) {
    let path = wordcraft_doc::Path(vec![0, row, 0, 0]);
    let at = Pos::new(StoryRef::Body, path, 0);
    window.app.word.session.set_selection(Selection::caret(at));
}

/// A saved report in the style `numbers`: a cell, a typed number and their total in a table, and a
/// sentence after it.
fn letter(client: &Client, numbers: NumberStyle, typed: &str) -> Window {
    let mut window = Window::styled(numbers);
    window.save_as(&client.report());
    window.write("See 2.400 in section 3.1.2 of 2026.");
    window.run("caret.docStart", json!({}));
    window.run("insert.table", json!({"rows": 3, "cols": 1}));
    caret(&mut window, 0);
    let value = if numbers.decimal == ',' {
        "1234,5"
    } else {
        "1234.5"
    };
    window.link(value);
    caret(&mut window, 1);
    window.write(typed);
    caret(&mut window, 2);
    window.run("table.formula", json!({"formula": "=SUM(ABOVE)"}));
    window.run("file.save", json!({}));
    window
}

fn lines(window: &Window) -> Vec<String> {
    window.text().lines().map(str::to_owned).collect()
}

/// Opens a report on a computer that writes numbers like this.
fn open(path: &Path, numbers: NumberStyle) -> Window {
    let mut window = Window::styled(numbers);
    window.app.open(&[path.to_string_lossy().into_owned()]);
    window.settle();
    window
}

const TEXT: &str = "See 2.400 in section 3.1.2 of 2026.";
const IN_GREEK: [&str; 4] = ["1234,5", "2.400", "3.634,50", TEXT];
const IN_ENGLISH: [&str; 4] = ["1234.5", "2,400", "3,634.50", TEXT];

#[test]
fn a_report_is_the_same_on_another_computer() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let window = letter(&client, GREEK, "2.400");
    assert_eq!(lines(&window), IN_GREEK);
    assert_eq!(saved(&window), Some(GREEK));
    drop(window);

    let mut window = open(&client.report(), ENGLISH);
    client.write("B1", "1000.5");
    window.wait("the value", |window| lines(window)[0] == "1000,5");
    assert_eq!(lines(&window)[2], "3.400,50");
    assert!(!window.has_dialog(), "the project does not say how");
    assert!(window.overview().others.is_none());
    // A new cell is made in it too.
    window.run("caret.docEnd", json!({}));
    window.link("1000,5");
    assert!(lines(&window)[3].ends_with("1000,5"));
}

#[test]
fn a_report_is_switched_once_someone_agrees() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = letter(&client, GREEK, "2.400");
    says(&client, Some(GREEK));
    client.write("A1", "Cash in hand");
    window.settle();
    assert!(!window.has_dialog(), "it is the same");

    says(&client, Some(ENGLISH));
    wait_asked(&mut window);
    assert_eq!(lines(&window), IN_GREEK, "nothing changes by itself");
    assert!(window.shows("One number in the text stays as it is"));
    let depth = window.app.word.session.undo_depth();
    window.click(SWITCH);
    assert_eq!(lines(&window), IN_ENGLISH);
    assert_eq!(saved(&window), Some(ENGLISH));
    assert!(window.app.word.session.dirty);
    assert_eq!(window.app.word.session.undo_depth(), depth + 1);

    // The number in the sentence is left to its author.
    window.click(TEXT);
    assert!(!window.has_dialog());
    let at = window.app.word.session.sel.focus.clone();
    assert_eq!(at.off, "See ".len());
    assert_eq!(window.overview().to_check, 1);
    window.ask("slide.project");
    window.click("1 Number in the Text to Look at…");
    window.click("Close");
    for _ in 0..5 {
        window.run("text.delete", json!({}));
    }
    window.write("2,400");
    window.settle();
    assert_eq!(window.overview().to_check, 0);

    window.wait("the cells", |window| window.overview().is_read);
    assert_eq!(lines(&window)[..3], IN_ENGLISH[..3]);
    client.write("B1", "2000.5");
    window.wait("the value", |window| lines(window)[2] == "4,400.50");
}

#[test]
fn a_switch_is_one_step_to_undo_and_is_not_asked_for_again() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = letter(&client, GREEK, "2.400");
    says(&client, Some(ENGLISH));
    wait_asked(&mut window);
    window.click(SWITCH);
    window.click("Close");
    window.ask("edit.undo");
    window.wait("the cells", |window| window.overview().is_read);
    assert_eq!(lines(&window), IN_GREEK);
    assert_eq!(saved(&window), Some(GREEK));
    assert!(!window.has_dialog());
    window.ask("edit.redo");
    window.wait("the cells", |window| window.overview().is_read);
    assert_eq!(lines(&window), IN_ENGLISH);
    assert!(!window.has_dialog());
}

#[test]
fn not_now_leaves_it_until_it_is_opened_again_or_asked_for() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = letter(&client, GREEK, "2.400");
    says(&client, Some(ENGLISH));
    wait_asked(&mut window);
    window.click(NOT_NOW);
    client.write("B1", "1000.5");
    window.wait("the value", |window| lines(window)[2] == "3.400,50");
    assert!(!window.has_dialog());
    assert!(!window.app.word.session.dirty);
    assert_eq!(window.overview().others, Some(ENGLISH));
    window.ask("slide.project");
    window.click("Switch This Report…");
    assert!(window.has(NOT_NOW));
    window.press(egui::Key::Escape);
    assert!(!window.has_dialog());
    drop(window);

    let mut window = open(&client.report(), GREEK);
    wait_asked(&mut window);
    window.click(SWITCH);
    window.click("Close");
    window.run("file.save", json!({}));
    drop(window);
    // It is the same on any computer now, and there is nothing to ask.
    let mut window = open(&client.report(), GREEK);
    window.wait("the cells", |window| window.overview().is_read);
    assert_eq!(lines(&window), ["1000.5", "2,400", "3,400.50", TEXT]);
    assert!(!window.has_dialog());
}

#[test]
fn a_new_report_writes_as_its_project_without_a_question() {
    let client = Client::new();
    client.write("B1", "1234.5");
    says(&client, Some(ENGLISH));
    let mut window = Window::styled(GREEK);
    window.save_as(&client.report());
    assert_eq!(saved(&window), None, "nothing is written in any way yet");
    window.write("Total: ");
    window.link("1234,5");
    window.wait("the value", |window| window.text().contains("1234.5"));
    assert!(!window.has_dialog());
    assert_eq!(saved(&window), Some(ENGLISH));

    // With a number that was typed before, someone is asked.
    window.run("file.new", json!({}));
    let path = client.report().with_file_name("Second.slidereport");
    window.write("2.400 and ");
    window.save_as(&path);
    assert_eq!(saved(&window), Some(GREEK));
    window.ask("slide.insert");
    window.pick("1234,5");
    window.click("Insert");
    wait_asked(&mut window);
}

#[test]
fn another_document_is_left_alone() {
    let mut window = Window::styled(GREEK);
    window.write("2.400");
    let folder = tempfile::tempdir().unwrap();
    window.save_as(&folder.path().join("Letter.docx"));
    assert!(window.app.word.session.doc.custom_props.is_empty());
}

/// Nothing in it tells how its numbers are written but what was typed.
#[test]
fn what_is_typed_keeps_its_look_and_codes_stay() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = letter(&client, GREEK, "A1.200 costs € 1.234,50 (1.000)");
    says(&client, Some(ENGLISH));
    wait_asked(&mut window);
    assert!(window.shows("3 numbers in the text stay as they are"));
    window.click(NOT_NOW);

    // One half of the number is bold.
    caret(&mut window, 1);
    window.run("table.selectCell", json!({}));
    window.write("€ 1.234,50");
    let path = wordcraft_doc::Path(vec![0, 1, 0, 0]);
    let doc = &mut window.app.word.session.doc;
    let para = doc.para_mut(StoryRef::Body, &path).unwrap();
    let end = para.len();
    para.format(end - 5, end, &|look| look.bold = Some(true))
        .unwrap();
    window.ask("slide.project");
    window.click("Switch This Report…");
    window.click(SWITCH);
    window.click("Close");
    let para = window.app.word.session.doc.para(StoryRef::Body, &path);
    let para = para.unwrap();
    assert_eq!(para.text, "€ 1,234.50");
    let bold = |at: usize| para.props_of_char(at).bold == Some(true);
    assert_eq!(
        [bold(end - 6), bold(end - 5), bold(end - 3)],
        [false, true, true]
    );
}

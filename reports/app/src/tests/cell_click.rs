// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Cells that are clicked on the page.

use egui::{Event, Key, Modifiers, Pos2, vec2};
use serde_json::json;
use wordcraft_doc::{PartKind, Rgb, StoryRef, TextColor};

use crate::dialogs::{InsertDialog, PropertiesDialog};
use crate::doc_cells;
use crate::testing::{Client, Window};

/// A report with `Sales: ` and a cell that shows 2400.
fn report_of(client: &Client) -> Window {
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("Sales: ");
    window.link("2400");
    window.wait("the value", |window| window.overview().is_read);
    window
}

/// The offsets in the paragraph that are selected.
fn selected(window: &Window) -> (usize, usize) {
    let (from, to) = window.app.word.session.sel.ordered();
    assert_eq!((from.story, &from.path), (to.story, &to.path));
    (from.off, to.off)
}

fn is_editing(window: &mut Window) -> bool {
    window.app.word.dialog_host_mut().is_open::<InsertDialog>()
}

/// Has the button pressed there, and let go at the other place. In one move, as the system is asked
/// whether the button of the real mouse is still held.
fn drag(window: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) {
    window.point_at(from);
    window.button(from, true, modifiers);
    window.step(vec![Event::PointerMoved(to)]);
    window.button(to, false, modifiers);
    window.settle();
}

#[test]
fn a_click_selects_the_whole_cell() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.write(" a year");
    let cell = window.cells()[0];
    let whole = (7, 7 + doc_cells::MARK);
    for x in [cell.left() + 2., cell.right() - 2.] {
        window.click_at(Pos2::new(x, cell.center().y));
        assert_eq!(selected(&window), whole);
        assert!(!is_editing(&mut window));
        // Beside it is not in it.
        window.click_at(Pos2::new(cell.left() - 15., cell.center().y));
        let (from, to) = selected(&window);
        assert!(from == to && from < 7, "{from} {to}");
    }
    // The keys go on from there.
    window.click_at(cell.center());
    window.press(Key::ArrowLeft);
    assert_eq!(selected(&window), (7, 7));
    window.press(Key::ArrowRight);
    assert_eq!(selected(&window), (whole.1, whole.1));
    // With Shift the selection goes to there, as in any text.
    window.press(Key::Home);
    window.button(cell.center() + vec2(4., 0.), true, Modifiers::SHIFT);
    window.button(cell.center() + vec2(4., 0.), false, Modifiers::SHIFT);
    window.settle();
    assert_eq!(selected(&window).0, 0);
    // One that is drawn with the mouse stays as it is.
    let left = Pos2::new(cell.left() - 20., cell.center().y);
    let right = Pos2::new(cell.right() + 15., cell.center().y);
    drag(&mut window, left, right, Modifiers::NONE);
    let (from, to) = selected(&window);
    assert!(from < 7 && to > whole.1, "{from} {to}");
    drag(&mut window, cell.center(), right, Modifiers::NONE);
    let (_, to) = selected(&window);
    assert!(to > whole.1, "{to}");
    // A cell that is inserted then goes behind it, and not in its place.
    window.click_at(cell.center());
    window.link("PLA-101  Name of the client  →  Alpha");
    window.wait_for("Sales: 2400Alpha a year");
    window.ask("edit.undo");
    window.wait_for("Sales: 2400 a year");
    // A key puts something else in its place, as it does with any selected text.
    window.click_at(cell.center());
    window.write("x");
    assert_eq!(window.text(), "Sales: x a year");
}

#[test]
fn a_color_for_a_clicked_cell_stays_with_new_values() {
    let client = Client::new();
    let mut window = report_of(&client);
    let cell = window.cells()[0];
    window.click_at(cell.center());
    window.run("format.color", json!({"color": "#C00000"}));
    window.run("format.bold", json!({}));
    client.write("B1", "3000");
    window.wait_for("Sales: 3000");
    let (at, doc) = (
        &window.app.word.session.sel.ordered().0,
        &window.app.word.session.doc,
    );
    let look = |off: usize| doc.para_at(at).unwrap().props_of_char(off);
    assert!(matches!(
        look(7).color,
        Some(TextColor::Rgb(Rgb(192, 0, 0)))
    ));
    assert_eq!(look(7).bold, Some(true));
    assert_eq!((look(0).color, look(0).bold), (None, None));
}

#[test]
fn a_double_click_edits_the_cell() {
    let client = Client::new();
    let mut window = report_of(&client);
    let cell = window.cells()[0];
    window.double_click_at(cell.center());
    assert!(is_editing(&mut window));
    assert_eq!(window.field(0), "='RECEI-002'!B1");
    window.press(Key::Escape);
    // On the text it selects a word as ever.
    window.double_click_at(Pos2::new(cell.left() - 25., cell.center().y));
    assert!(!window.has_dialog());
    assert!(selected(&window).1 > selected(&window).0);
    // A menu that is open over it gets the click itself.
    window.click_at(cell.center());
    window.app.word.ui.backstage = true;
    window.settle();
    window.double_click_at(cell.center());
    assert!(!is_editing(&mut window));
}

#[test]
fn a_locked_cell_is_not_lost_by_a_click_and_a_key() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask("slide.properties");
    window.click_box("Locked");
    window.click("Change");
    let before = window.text();
    let cell = window.cells()[0];
    window.click_at(cell.center());
    for key in [Key::Delete, Key::Backspace] {
        window.press(key);
        assert_eq!(window.text(), before, "{key:?}");
    }
    window.write("x");
    assert!(window.text().contains("2400"), "{}", window.text());
    let cell = window.cells()[0];
    window.double_click_at(cell.center());
    let host = window.app.word.dialog_host_mut();
    assert!(host.is_open::<PropertiesDialog>());
    assert!(!is_editing(&mut window));
}

#[test]
fn cells_in_tables_and_headers_and_text_boxes_are_clicked_too() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    // In a header.
    window.run("insert.editHeader", json!({}));
    window.write("Of ");
    window.link("2400");
    window.wait("the value", |window| window.overview().is_read);
    let header = window.cells()[0];
    window.double_click_at(header.center());
    assert!(is_editing(&mut window), "in the header");
    window.press(Key::Escape);
    window.run("insert.closeHeader", json!({}));
    let story = |window: &Window| window.app.word.session.sel.focus.story;
    assert_eq!(story(&window), StoryRef::Body);
    // Out of reach while the text is edited, but a double-click goes there.
    window.click_at(header.center());
    assert!(!is_editing(&mut window));
    window.double_click_at(header.center() + vec2(1., 0.));
    assert!(is_editing(&mut window), "in the header, from the text");
    assert_ne!(story(&window), StoryRef::Body);
    window.press(Key::Escape);
    window.run("insert.closeHeader", json!({}));
    // In a table.
    window.run("insert.table", json!({"rows": 2, "cols": 2}));
    window.link("2400");
    window.wait("the values", |window| window.overview().is_read);
    let cells = window.cells();
    let cell = cells.into_iter().max_by(|a, b| a.top().total_cmp(&b.top()));
    let cell = cell.unwrap();
    window.click_at(cell.center());
    assert_eq!(selected(&window), (0, doc_cells::MARK));
    window.double_click_at(cell.center());
    assert!(is_editing(&mut window), "in the table");
    window.press(Key::Escape);
    // In a text box.
    window.press(Key::ArrowRight);
    window.run("insert.textBox", json!({}));
    window.link("2400");
    let doc = &window.app.word.session.doc;
    let StoryRef::Part(part) = story(&window) else {
        panic!("not in the text box")
    };
    assert_eq!(doc.parts[&part].kind, PartKind::TextBox);
    window.wait("the values", |window| window.overview().is_read);
    let places = doc_cells::shown_places(&window.app.word.session.doc);
    let ix = places.iter().position(|(_, at)| at.story == story(&window));
    let cells = window.cells();
    assert_eq!(cells.len(), 3);
    let cell = cells[ix.unwrap()];
    window.click_at(cell.center());
    assert_eq!(selected(&window).1 - selected(&window).0, doc_cells::MARK);
    window.double_click_at(cell.center());
    assert!(is_editing(&mut window), "in the text box");
}

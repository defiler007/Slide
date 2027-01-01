// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! All that is Slide's in the window is done without a mouse.

use arke_project::{TableEdit, edit_table};
use egui::{Event, Key, Modifiers};
use reports_cells::{Look, Shape, When};
use serde_json::json;

use crate::doc_cells;
use crate::testing::{Client, LIST, Window, me};

const INSERT: &str = "slide.insert";
const EDIT: &str = "slide.edit";
const PROPERTIES: &str = "slide.properties";
const PROJECT: &str = "slide.project";
/// What has the keys when no dialog is open.
const PAGE: &str = "Document";
const FORMULA: &str = "Formula";
const ALPHA: &str = "PLA-101  Name of the client  →  Alpha";
const TABLE: &str = "table of 2 × 3";

fn report_of(client: &Client) -> Window {
    let mut window = Window::new();
    window.save_as(&client.report());
    window
}

/// Presses a key until this has the keys, which is some control whose name begins so.
fn go_to(window: &mut Window, key: Key, modifiers: Modifiers, begin: &str) {
    for _ in 0..60 {
        if window.focused().starts_with(begin) {
            return;
        }
        window.press_with(key, modifiers);
    }
    panic!(
        "{key:?} does not go to {begin:?}, but to {}",
        window.focused()
    );
}

fn tab_to(window: &mut Window, begin: &str) {
    go_to(window, Key::Tab, Modifiers::NONE, begin);
}

/// Where Tab goes until it is where it began.
fn round(window: &mut Window) -> Vec<String> {
    let first = window.focused();
    let mut all = vec![first.clone()];
    loop {
        window.press(Key::Tab);
        let now = window.focused();
        if now == first {
            return all;
        }
        assert!(all.len() < 40, "it does not come back: {all:?}");
        all.push(now);
    }
}

#[test]
fn the_tab_and_its_buttons_have_letters() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.write("Sales: ");
    window.link("2400");
    let buttons = [
        (Key::P, "Project of This Report"),
        (Key::I, "Insert Slide Cell"),
        (Key::E, "Edit Slide Cell"),
        (Key::C, "Shows:"),
        (Key::A, "github.com/defiler007/Slide"),
    ];
    for (letter, shown) in buttons {
        window.press(Key::F10);
        window.press(Key::L);
        assert_eq!(window.app.word.ui.tab, "Slide");
        window.press(letter);
        assert!(window.has_dialog() && window.shows(shown), "{letter:?}");
        window.press(Key::Escape);
        assert!(!window.has_dialog(), "{letter:?}");
        assert_eq!(window.focused(), PAGE);
    }
    window.write("!");
    assert_eq!(window.text().trim_end(), "Sales: 2400!");
}

#[test]
fn the_menu_of_a_cell_opens_at_the_caret() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    for (row, shown) in [
        ("Edit Cell…", "Edit Slide Cell"),
        ("Cell Properties…", "Shows:"),
    ] {
        window.press_with(Key::F10, Modifiers::SHIFT);
        go_to(&mut window, Key::ArrowDown, Modifiers::NONE, row);
        window.press(Key::Enter);
        assert!(window.has_dialog() && window.shows(shown), "{row}");
        window.press(Key::Escape);
        assert_eq!(window.focused(), PAGE);
    }
    window.write("!");
    assert_eq!(window.text().trim_end(), "2400!");
}

#[test]
fn tab_goes_through_the_window_in_the_order_it_is_read() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.write("1+1");
    let formats = ["As it comes", "1.234", "1.234,56", "12%", "12,34%", "Date"];
    let mut wanted = vec![FORMULA];
    wanted.extend(formats);
    wanted.extend(["Insert", "Cancel", "Close", "Choose project folder…"]);
    wanted.extend([
        "Find a function",
        "SUMTAG  Adds up all cells that have a tag",
    ]);
    wanted.extend(["Checklists", "Tags", "This report"]);
    wanted.extend(["Search codes, texts and answers", "Planning", "+"]);
    assert_eq!(round(&mut window), wanted);
    // Back to the formula, which is as it was.
    window.press_with(Key::Tab, Modifiers::SHIFT);
    assert_eq!(window.focused(), "+");
    window.press(Key::Tab);
    window.write("+1");
    assert_eq!(window.field(0), "=1+1+1");
    window.press(Key::Enter);
    assert_eq!(window.text().trim_end(), "3");
}

#[test]
fn a_range_of_a_table_is_taken_by_key() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.write("SUM()");
    window.press(Key::ArrowLeft);
    window.press(Key::F2);
    assert_eq!(window.focused(), "Planning");
    window.press(Key::ArrowDown);
    assert_eq!(window.focused(), LIST);
    window.press(Key::Enter);
    assert!(window.focused().starts_with("RECEI-001"));
    window.press(Key::ArrowDown);
    assert_eq!(window.focused(), ALPHA);
    window.press(Key::End);
    assert!(window.focused().contains(TABLE), "{}", window.focused());
    window.press(Key::Enter);
    assert_eq!(window.focused(), "A1 Cash");
    window.press(Key::ArrowRight);
    assert_eq!(window.focused(), "B1 2400");
    window.press_with(Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(window.focused(), "B2 5%");
    // Nothing is taken before it is said.
    assert_eq!(window.field(0), "=SUM()");
    window.press(Key::Enter);
    let name = |cells: &str| {
        let list = client.list();
        format!("'{}'!{cells}", list.step(&client.table).unwrap().code)
    };
    assert_eq!(window.field(0), format!("=SUM({})", name("B1:B2")));
    assert_eq!(window.focused(), FORMULA);
    // Another one takes its place, as with a click, from where the keys were.
    window.press(Key::F2);
    window.press(Key::ArrowUp);
    // The key also types a space, which is not for the formula.
    let space = Event::Key {
        key: Key::Space,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    window.step(vec![space, Event::Text(" ".into())]);
    window.settle();
    assert_eq!(window.field(0), format!("=SUM({})", name("B1")));
    window.write(";1");
    assert_eq!(window.field(0), format!("=SUM({};1)", name("B1")));
    // And back without taking anything.
    window.press(Key::F2);
    window.press(Key::F2);
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    assert_eq!(window.text().trim_end(), "2401");
    assert_eq!(window.focused(), PAGE);
}

#[test]
fn escape_goes_back_a_level_in_the_lists_and_closes_from_elsewhere() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(EDIT);
    window.press(Key::F2);
    assert_eq!(window.focused(), "B1 2400", "what it is linked to");
    window.press(Key::Escape);
    assert!(window.focused().contains(TABLE), "{}", window.focused());
    window.press(Key::Escape);
    assert_eq!(window.focused(), LIST);
    window.press(Key::Escape);
    assert!(!window.has_dialog());
    window.ask(EDIT);
    assert_eq!(window.focused(), FORMULA);
    window.press(Key::Escape);
    assert!(!window.has_dialog());
    assert_eq!(window.focused(), PAGE);
}

#[test]
fn functions_and_signs_are_put_in_the_formula_by_key() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.write(" ");
    window.ask(INSERT);
    window.write("1");
    go_to(&mut window, Key::Tab, Modifiers::SHIFT, "+");
    for key in [Key::ArrowRight, Key::ArrowRight, Key::ArrowLeft] {
        window.press(key);
    }
    assert_eq!(window.focused(), "-");
    window.press(Key::Enter);
    assert_eq!(
        (window.field(0), window.focused()),
        ("=1-".into(), FORMULA.into())
    );
    tab_to(&mut window, "Find a function");
    window.write("round");
    window.press(Key::ArrowDown);
    assert!(window.focused().starts_with("ROUND  "));
    window.press(Key::End);
    assert!(window.focused().starts_with("ROUNDDOWN  "));
    window.press(Key::Home);
    window.press(Key::Enter);
    assert_eq!(window.field(0), "=1-ROUND()");
    // The cell of the report goes between the brackets.
    tab_to(&mut window, "Checklists");
    window.press(Key::ArrowRight);
    window.press(Key::ArrowRight);
    assert_eq!(window.focused(), "This report");
    window.press(Key::Enter);
    assert!(window.is_on("This report"));
    window.press(Key::Tab);
    assert!(window.focused().starts_with("R1  "), "{}", window.focused());
    window.press(Key::Enter);
    window.write(";0");
    window.press(Key::Enter);
    assert_eq!(window.text().trim_end(), "2400 -2399");
}

#[test]
fn a_tag_is_put_in_the_formula_by_key() {
    let client = Client::new();
    for name in ["Bank", "Cash"] {
        arke_project::save_project_tag(&client.root, &me(), None, name, "", 0).unwrap();
    }
    let mut window = report_of(&client);
    window.ask(INSERT);
    tab_to(&mut window, "Tags");
    window.press(Key::Space);
    window.press(Key::F2);
    window.press(Key::F2);
    assert!(
        window.focused().starts_with("Bank  "),
        "{}",
        window.focused()
    );
    window.press(Key::ArrowDown);
    window.press(Key::Enter);
    assert_eq!(window.field(0), "=SUMTAG(\"Cash\")");
}

#[test]
fn what_the_keys_are_at_is_scrolled_to() {
    let client = Client::new();
    let rows = |_| TableEdit::InsertRow {
        beside: client.at("A3").row,
        after: true,
    };
    let rows: Vec<_> = (0..60).map(rows).collect();
    edit_table(&client.path, &client.table, &rows, &me()).unwrap();
    let mut window = report_of(&client);
    window.resize(egui::Vec2::new(760., 480.));
    window.ask(INSERT);
    let is_seen = |window: &mut Window| {
        // It glides there.
        for _ in 0..10 {
            window.settle();
        }
        let (top, bottom) = (window.at("Tags").y, window.at("+").y);
        let now = window.focused();
        let at = window.at(&now).y;
        assert!(
            top < at && at < bottom,
            "{now} is at {at}, not in {top}..{bottom}"
        );
        now
    };
    tab_to(&mut window, "SUMTAG");
    window.press(Key::End);
    assert!(is_seen(&mut window).starts_with("IRR  "));
    window.press(Key::Home);
    assert!(is_seen(&mut window).starts_with("SUMTAG  "));
    tab_to(&mut window, "Planning");
    window.press(Key::ArrowDown);
    window.press(Key::Enter);
    // The one below is not even drawn before.
    window.press(Key::End);
    assert!(is_seen(&mut window).contains("table of 2 × 63"));
    window.press(Key::Enter);
    window.press_with(Key::End, Modifiers::COMMAND);
    assert_eq!(is_seen(&mut window), "B63 empty");
    window.press(Key::PageUp);
    assert_eq!(is_seen(&mut window), "B53 empty");
    window.press(Key::Home);
    assert_eq!(is_seen(&mut window), "A53 empty");
    window.press_with(Key::Home, Modifiers::COMMAND);
    assert_eq!(is_seen(&mut window), "A1 Cash");
}

#[test]
fn the_properties_are_changed_by_key() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(PROPERTIES);
    assert_eq!(window.focused(), "As in the checklist");
    window.press(Key::ArrowRight);
    window.press(Key::Space);
    assert!(window.is_on("Number") && window.has_dialog());
    tab_to(&mut window, "Locked");
    window.press(Key::Space);
    tab_to(&mut window, "Add condition");
    window.press(Key::Enter);
    assert!(window.has_dialog() && window.has("Remove"));
    let all = round(&mut window);
    for name in ["Decimals", "Condition", "Compare with", "Green", "Remove"] {
        let count = all.iter().filter(|held| *held == name).count();
        assert_eq!(count, 1, "{name} in {all:?}");
    }
    tab_to(&mut window, "Condition");
    window.press(Key::Enter);
    go_to(&mut window, Key::ArrowDown, Modifiers::NONE, "is above");
    window.press(Key::Enter);
    assert!(window.has_dialog());
    assert_eq!(window.focused(), "Condition");
    assert!(!window.has("is not"), "the list is closed");
    // Escape closes the list first.
    window.press(Key::Enter);
    assert!(window.has("is not"));
    window.press(Key::Escape);
    assert!(window.has_dialog() && !window.has("is not"));
    tab_to(&mut window, "Compare with");
    window.write_over("100");
    tab_to(&mut window, "Green");
    window.press(Key::Space);
    tab_to(&mut window, "Compare with");
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    let report = doc_cells::report(&window.app.word.session.doc).unwrap();
    let cell = &report.cells[0];
    assert_eq!((cell.shape, cell.locked), (Some(Shape::Number(2)), true));
    let rule = &cell.looks[0];
    assert_eq!((rule.when, rule.limit.as_str()), (When::Above, "100"));
    assert_eq!(rule.look, Look::of([1, 119, 54]));
    assert_eq!(window.focused(), PAGE);
    window.write("!");
    window.wait_for("2.400,00!");
}

#[test]
fn the_dialog_of_the_project_is_used_by_key() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link(ALPHA);
    window.run("text.insert", json!({"text": " and more"}));
    window.ask(PROJECT);
    assert_eq!(window.focused(), "Close");
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    assert_eq!(window.focused(), PAGE);
    arke_project::delete_steps(&client.path, std::slice::from_ref(&client.text), &me()).unwrap();
    window.wait("the step to go", |window| {
        !window.overview().look_at.is_empty()
    });
    window.ask(PROJECT);
    assert_eq!(window.focused(), "R1: Receivables · PLA-101");
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    let at = doc_cells::at_caret(&window.app.word.session);
    assert!(at.is_some(), "it went there");
    // The project itself is gone.
    window.ask(PROJECT);
    std::fs::rename(&client.root, client.dir.path().join("Elsewhere")).unwrap();
    window.wait("the project to go", |window| window.overview().is_away);
    window.press(Key::Escape);
    window.ask(PROJECT);
    assert_eq!(window.focused(), "Find the project…");
    window.press(Key::Escape);
    assert!(!window.has_dialog());
}

#[test]
fn the_page_about_the_program_is_read_by_key() {
    let mut window = Window::new();
    window.ask("slide.about");
    let mut all = Vec::new();
    for _ in 0..8 {
        window.press(Key::Tab);
        all.push(window.focused());
    }
    assert!(
        all.iter().any(|name| name.starts_with("Slide: ")),
        "{all:?}"
    );
    assert!(!all.iter().any(|name| name.starts_with("Some(")), "{all:?}");
    window.press(Key::Escape);
    assert_eq!(window.focused(), PAGE);
}

#[test]
fn the_condition_that_the_keys_are_at_is_seen() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(PROPERTIES);
    tab_to(&mut window, "Add condition");
    for _ in 0..6 {
        window.press(Key::Enter);
    }
    // From the last one, which is far below what is seen, to the first.
    for _ in 0..6 {
        window.press_with(Key::Tab, Modifiers::SHIFT);
        go_to(&mut window, Key::Tab, Modifiers::SHIFT, "Condition");
        for _ in 0..10 {
            window.settle();
        }
        let above = "Must be filled in: it is marked in red while it is empty.";
        let (top, bottom) = (window.at(above).y, window.at("Add condition").y);
        let at = window.focused_at().y;
        assert!(top < at && at < bottom, "{at} is not in {top}..{bottom}");
    }
}

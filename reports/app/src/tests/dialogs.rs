// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The dialogs that make and change cells, from the button on the ribbon to the text of the report.

use arke_project::{TableEdit, edit_table};
use craft::color_ui::ui::{ColorPickerDialog, PickedColor};
use craft::theme::Srgba;
use egui::Key;
use reports_cells::{DateOrder, Kind, Look, LookRule, NumberStyle, Report, Shape, When, link_to};
use serde_json::json;
use wordcraft_doc::Rgb;

use crate::commands::PUT;
use crate::dialogs::reading::hold;
use crate::doc_cells;
use crate::testing::{Client, LIST, Window, me};

const INSERT: &str = "slide.insert";
const EDIT: &str = "slide.edit";
const PROPERTIES: &str = "slide.properties";
const PROJECT: &str = "slide.project";

/// A report in the folder of a project.
fn report_of(client: &Client) -> Window {
    let mut window = Window::new();
    window.save_as(&client.report());
    window
}

fn held(window: &Window) -> Report {
    doc_cells::report(&window.app.word.session.doc).unwrap()
}

const ALPHA: &str = "PLA-101  Name of the client  →  Alpha";
const RIGHT: &str = "PLA-102  Έλεγχος ταμείου  →  Σωστό";
const UNANSWERED: &str = "PLA-103  Is it listed?  →  —";

#[test]
fn an_answer_is_linked_from_the_list_of_the_project() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    assert!(window.shows("Project:") && window.shows("Client") && window.shows(LIST));
    // Nothing is chosen, so there is nothing to insert.
    assert!(!window.is_enabled("Insert"));
    window.press(Key::Enter);
    assert!(window.has_dialog());
    window.pick(UNANSWERED);
    assert_eq!(window.field(0), "='PLA-103'!ANSWER");
    assert!(window.shows("answer in a checklist: empty"));
    assert!(window.has(ALPHA) && window.has(RIGHT));
    // Another click takes the place of the one before.
    window.click(ALPHA);
    assert_eq!(window.field(0), "='PLA-101'!ANSWER");
    assert!(window.shows("answer in a checklist: Alpha"));
    window.click("Insert");
    assert!(!window.has_dialog());
    assert_eq!(window.text(), "Alpha");
    let report = held(&window);
    assert_eq!(report.project.unwrap().name, "Client");
    let [cell] = report.cells.as_slice() else {
        panic!("{:?}", report.cells)
    };
    assert_eq!(cell.label, "Receivables · PLA-101");
    let list = client.list().id;
    let step = client.text.clone();
    assert_eq!(
        cell.kind,
        Kind::Link {
            list,
            step,
            cell: None
        }
    );
    // One step back takes all of it away.
    window.run("edit.undo", json!({}));
    assert_eq!(window.text(), "");
}

#[test]
fn a_cell_of_a_table_is_linked_with_enter() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.pick("2400");
    assert!(window.field(0).ends_with("!B1"));
    assert!(window.shows("checklist cell: 2400"));
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    assert_eq!(window.text(), "2400");
    let report = held(&window);
    let Kind::Link { step, cell, .. } = &report.cells[0].kind else {
        panic!("it is a link")
    };
    assert_eq!((step, cell), (&client.table, &Some(client.at("B1"))));
}

#[test]
fn escape_and_cancel_leave_the_report_as_it_was() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link(ALPHA);
    window.save_as(&client.report());
    let before = held(&window);
    for command in [INSERT, PROPERTIES, EDIT, PROJECT] {
        for by_key in [true, false] {
            window.ask(command);
            assert!(window.has_dialog(), "{command}");
            match command {
                EDIT => window.pick(RIGHT),
                INSERT => window.write("1+1"),
                PROPERTIES => window.click("Percent"),
                _ => {}
            }
            if by_key {
                window.press(Key::Escape);
            } else if command == PROJECT {
                window.click("Close");
            } else {
                window.click("Cancel");
            }
            assert!(!window.has_dialog(), "{command}");
            assert_eq!(held(&window), before, "{command}");
            assert_eq!(window.text(), "Alpha");
            assert!(!window.app.word.session.dirty, "{command}");
        }
    }
}

#[test]
fn a_search_shows_only_the_steps_with_what_is_searched() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.click(LIST);
    window.click_field(1);
    // A code, a text without its accents, an answer, and a cell of a table.
    for (typed, alpha, right, table) in [
        ("pla-101", true, false, false),
        ("ΕΛΕΓΧΟΣ", false, true, false),
        (" alpha ", true, false, false),
        ("cash", false, false, true),
        ("PLA", true, true, false),
        ("nothing", false, false, false),
        ("", true, true, true),
    ] {
        window.write_over(typed);
        let seen = (window.has(ALPHA), window.has(RIGHT), window.has_table());
        assert_eq!(seen, (alpha, right, table), "{typed:?}");
    }
    window.write_over("102");
    window.pick(RIGHT);
    window.click("Insert");
    assert_eq!(window.text(), "Σωστό");
}

#[test]
fn another_link_keeps_the_cell_but_not_the_number_format() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(PROPERTIES);
    window.click("Number");
    window.click_box("Must be filled in");
    window.click("Change");
    window.wait_for("2.400,00");
    let before = held(&window).cells.remove(0);
    assert_eq!(before.shape, Some(Shape::Number(2)));
    // The same link again changes nothing.
    window.ask(EDIT);
    window.pick("2400");
    window.click("Change");
    let same = held(&window).cells.remove(0);
    assert_eq!((&same.id, same.shape), (&before.id, before.shape));
    window.ask(EDIT);
    window.pick(ALPHA);
    window.click("Change");
    let after = held(&window).cells.remove(0);
    assert_eq!((&after.id, after.shape), (&before.id, None));
    assert!(after.required);
    assert_eq!(after.label, "Receivables · PLA-101");
    assert_eq!(held(&window).cells.len(), 1);
    window.wait_for("Alpha");
}

#[test]
fn a_formula_works_with_the_cells_of_the_report() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.write(" ");
    window.link("5%");
    window.write(" ");
    window.ask(INSERT);
    assert_eq!(window.field(0), "=");
    assert!(!window.is_enabled("Insert"), "there is no formula yet");
    window.click("This report");
    window.click_box("R1  ");
    window.write("*");
    window.click_box("R2  ");
    assert_eq!(window.field(0), "=R1*R2");
    assert!(window.shows("cell of this report: 2400"));
    assert!(window.shows("120"));
    window.write("+0,5");
    assert!(window.shows("120,5"));
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    assert_eq!(window.text().trim_end(), "2400 5% 120,5");
    let report = held(&window);
    assert_eq!(report.cells[2].label, "=R1*R2+0,5");

    // The next time it is there as it was typed.
    window.ask(EDIT);
    assert_eq!(window.field(0), "=R1*R2+0,5");
    window.click_field(0);
    window.write_over("R1/2");
    window.click("1.234,56");
    assert!(window.shows("1.200,00"));
    window.click("Change");
    window.wait_for("2400 5% 1.200,00");
    let after = held(&window);
    assert_eq!(after.cells[2].id, report.cells[2].id);
    assert_eq!(after.cells[2].shape, Some(Shape::Number(2)));
    assert_eq!(after.cells.len(), 3);
}

#[test]
fn numbers_are_shown_as_the_region_writes_them() {
    let mut window = Window::styled(NumberStyle {
        order: DateOrder::MonthDayYear,
        ..NumberStyle::default()
    });
    window.ask(INSERT);
    for shown in ["1,234", "1,234.56", "12%", "12.34%"] {
        assert!(window.has(shown), "{shown}");
    }
    window.click_field(0);
    window.write_over("46386.5+0.5");
    window.click("1,234.56");
    assert!(window.shows("46,387.00"));
    window.click("Date");
    window.click("Insert");
    assert_eq!(window.text().trim_end(), "12/31/2026");
}

#[test]
fn what_is_wrong_with_a_formula_is_said_and_not_inserted() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.write(" ");
    window.ask(INSERT);
    window.click_field(0);
    for (typed, said) in [
        (
            "=R1*",
            "This formula cannot be read. Check its brackets and signs.",
        ),
        ("=R9", "This report has no cell R9."),
        (
            "=A1",
            "“A1” alone is no cell here. Cells of this report are called R1",
        ),
        ("=PLA-101!B7", "The step has no table with a cell “B7”"),
        ("=NONE!A1", "The project has no step “NONE”."),
        (
            "=NOSUCH(R1)",
            "The formula has a function that is not known.",
        ),
        (
            "=blue",
            "“blue” means nothing in a formula. Put texts in quotation marks.",
        ),
        ("=SUMTAG(\"Cash\")", "The project has no tag “Cash”."),
    ] {
        window.write_over(typed);
        assert!(window.shows(said), "{typed}: {said}");
        assert!(!window.is_enabled("Insert"), "{typed}");
        window.press(Key::Enter);
        assert!(window.has_dialog(), "{typed}");
    }
    window.write_over("=R1/0");
    assert!(window.shows("#DIV/0!"), "a result all the same");
    window.write_over("=R1");
    window.press(Key::Enter);
    assert_eq!(window.text().trim_end(), "2400 2400");
}

#[test]
fn tags_are_put_in_a_formula_with_a_click() {
    let client = Client::new();
    let tag = |name| {
        let state = arke_project::save_project_tag(&client.root, &me(), None, name, "", 0);
        state.unwrap().tags.last().unwrap().id
    };
    let bank = tag("Bank \"A\"");
    let cells = [client.at("B1")];
    let (path, table) = (&client.path, &client.table);
    arke_project::set_cell_tags(path, table, &cells, &[bank], None, &me()).unwrap();
    let mut window = report_of(&client);
    window.link(ALPHA);
    window.write(" ");
    window.ask(INSERT);
    window.click("Tags");
    window.click_box("Bank \"A\"");
    assert_eq!(window.field(0), "=SUMTAG(\"Bank \"\"A\"\"\")");
    assert!(window.shows("sum of the tag: 2400"));
    // Where a tag is wanted only its name comes.
    window.write_over("=COUNTTAG(");
    window.click_box("Bank \"A\"");
    window.write(")");
    assert_eq!(window.field(0), "=COUNTTAG(\"Bank \"\"A\"\"\")");
    window.click("Insert");
    assert_eq!(window.text().trim_end(), "Alpha 1");
}

#[test]
fn properties_change_how_a_cell_looks_and_behaves() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(PROPERTIES);
    assert!(window.shows("Shows:") && window.shows("Style by condition"));
    assert!(window.is_on("As in the checklist"));
    // What it is called, and what it is linked to.
    assert!(window.shows("Cell ID:") && window.shows("R1") && window.shows("=LOA!B1"));
    window.click("Number");
    assert!(window.is_on("Number") && window.shows("2.400,00"));
    window.click_box("Locked");
    window.click_box("Must be filled in");
    window.click("Add condition");
    window.click_field(0);
    window.write_over("3000,5");
    window.click("Green");
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    let cell = held(&window).cells.remove(0);
    assert_eq!(cell.shape, Some(Shape::Number(2)));
    assert!(cell.locked && cell.required);
    let [rule] = cell.looks.as_slice() else {
        panic!("{:?}", cell.looks)
    };
    assert_eq!(
        (rule.when, rule.look),
        (When::Below, Look::of([1, 119, 54]))
    );
    window.wait_for("2.400,00");

    // All of it is there the next time, as it was typed.
    window.ask(PROPERTIES);
    assert_eq!(window.field(0), "3000,5");
    assert!(window.is_on("Green") && !window.is_on("Red"));
    window.click("Remove");
    window.click("Percent");
    window.click("Change");
    let cell = held(&window).cells.remove(0);
    assert!(cell.looks.is_empty());
    assert_eq!(cell.shape, Some(Shape::Percent(2)));
    window.wait_for("240.000,00%");
}

#[test]
fn a_condition_can_have_a_style_of_its_own() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(PROPERTIES);
    window.click("Add condition");
    window.click_field(0);
    window.write_over("3000");
    assert!(window.is_on("Red") && !window.has("Bold"));
    window.click("Custom…");
    assert!(!window.is_on("Red") && window.is_on("Custom…"));
    window.click("Bold");
    window.click("Underline");
    // Any color at all, for the text and behind it.
    window.click("Text color #C10103");
    window.click("Black");
    window.click("Fill color No Color");
    window.click("More Colors…");
    let ctx = window.ctx.clone();
    let host = window.app.word.dialog_host_mut();
    let picker = host.get_mut::<ColorPickerDialog>().unwrap();
    picker.set_color(PickedColor::rgb(Srgba::rgb(1., 0.8, 0.)));
    assert!(host.confirm::<ColorPickerDialog>(&ctx));
    window.settle();
    assert!(window.has("Fill color #FFCC00"));
    assert_eq!(window.app.word.ui.recent_colors, ["FFCC00"]);
    window.click("Change");
    let look = Look {
        fill: Some([255, 204, 0]),
        bold: true,
        underline: true,
        ..Look::of([0, 0, 0])
    };
    assert_eq!(held(&window).cells[0].looks[0].look, look);
    window.wait("the style", |window| {
        held(window).cells[0].worn == Some(look)
    });

    // It is there the next time, and a color with a button takes its place.
    window.ask(PROPERTIES);
    assert!(window.is_on("Custom…") && window.is_on("Bold") && !window.is_on("Italic"));
    window.click("Green");
    assert!(window.is_on("Green") && !window.has("Bold"));
    window.click("Change");
    window.wait("the color", |window| {
        held(window).cells[0].worn == Some(Look::of([1, 119, 54]))
    });
}

#[test]
fn a_style_is_kept_in_each_kind_of_file() {
    let client = Client::new();
    for name in ["Letter.slidereport", "Letter.docx", "Letter.odt"] {
        let path = client.root.with_file_name(name);
        let mut window = Window::new();
        window.save_as(&client.report());
        window.link("2400");
        window.wait_for("2400");
        let mut cell = held(&window).cells.remove(0);
        let look = Look {
            fill: Some([255, 204, 0]),
            bold: true,
            ..Look::of([10, 20, 30])
        };
        cell.looks = vec![LookRule {
            when: When::Below,
            limit: "3000".into(),
            look,
        }];
        window.run(PUT, doc_cells::to_put(&cell, None, "2400", false));
        window.wait("the style", |window| {
            held(window).cells[0].worn == Some(look)
        });
        window.save_as(&path);
        let mut window = window.again(&[&path]);
        window.wait("the values", |window| window.overview().is_read);
        let (_, at) = doc_cells::places(&window.app.word.session.doc).remove(0);
        let look_of = |window: &Window| {
            let para = window.app.word.session.doc.para_at(&at).unwrap();
            para.props_of_char(at.off).clone()
        };
        let now = look_of(&window);
        assert_eq!(now.shading, Some(Rgb(255, 204, 0)), "{name}");
        assert_eq!(now.bold, Some(true), "{name}");
        client.write("B1", "4000");
        window.wait_for("4000");
        let now = look_of(&window);
        assert_eq!((now.color, now.shading), (None, None), "{name}");
        assert_eq!(now.bold, None, "{name}");
        client.write("B1", "2400");
    }
}

#[test]
fn properties_can_be_chosen_before_the_project_is_read() {
    let client = Client::new();
    let mut window = report_of(&client);
    let code = client.list().step(&client.table).unwrap().code.clone();
    window.link("2400");
    window.ask(PROPERTIES);
    window.click("Add condition");
    window.click_field(0);
    window.write_over(&format!("='{code}'!B1"));
    window.click("Change");
    assert_eq!(held(&window).cells[0].looks.len(), 1);
    // The cell of the condition goes, and another one is there now.
    let row = client.at("B1").row;
    let edits = [
        TableEdit::InsertRow {
            beside: row.clone(),
            after: true,
        },
        TableEdit::DeleteRows(vec![row]),
    ];
    edit_table(&client.path, &client.table, &edits, &me()).unwrap();
    window.wait("the cell to go", |window| {
        !window.overview().look_at.is_empty()
    });

    let held_back = hold::all();
    window.ask(PROPERTIES);
    assert!(window.shows("The project is still being read."));
    assert!(!window.is_enabled("Change"));
    window.press(Key::Escape);
    assert!(!window.has_dialog());
    window.ask(PROPERTIES);
    window.click_box("Locked");
    window.click("Add condition");
    window.click_field(0);
    window.write_over(&format!("='{code}'!B2"));
    drop(held_back);
    window.settle();
    assert!(!window.shows("The project is still being read."));
    assert_eq!(window.field(1), format!("='{code} (gone)'!B1"));
    assert_eq!(window.field(0), format!("='{code}'!B2"));
    window.click("Change");
    let cell = held(&window).cells.remove(0);
    assert!(cell.locked);
    let limits: Vec<&str> = cell.looks.iter().map(|rule| rule.limit.as_str()).collect();
    let link = |place: &str| format!("=⟦{}⟧", link_to(&client.table, Some(&client.at(place))));
    assert_eq!(limits.len(), 2);
    assert!(
        limits[0] != link("B1") && limits[1] == link("B2"),
        "{limits:?}"
    );
}

#[test]
fn a_wrong_condition_is_said_and_stops_the_change() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(PROPERTIES);
    window.click("Add condition");
    window.click("Add condition");
    window.click_field(0);
    for (typed, said) in [
        ("", "Condition 2 has nothing to compare with."),
        ("=R7", "Condition 2: This report has no cell R7."),
    ] {
        window.write_over(typed);
        assert!(window.shows(said), "{typed}: {said}");
        assert!(!window.is_enabled("Change"));
        window.press(Key::Enter);
        assert!(window.has_dialog());
    }
    // One that asks for nothing to compare with is right without it.
    window.write_over("");
    window.click_text("is below");
    assert!(window.has("is empty"));
    window.press(Key::Escape);
    assert!(window.has_dialog(), "only the list is closed");
    assert!(!window.has("is empty"));
    window.click_text("is below");
    window.click_text("is empty");
    assert!(window.is_enabled("Change"));
    window.click("Change");
    let cell = held(&window).cells.remove(0);
    let rules: Vec<_> = cell
        .looks
        .iter()
        .map(|rule| (rule.when, rule.limit.as_str()))
        .collect();
    assert_eq!(rules, [(When::Below, "0"), (When::Empty, "")]);
}

#[test]
fn a_limit_means_the_same_after_the_number_format_changed() {
    let client = Client::new();
    client.write("B3", "0.12");
    let mut window = report_of(&client);
    window.link("0,12");
    window.ask(PROPERTIES);
    window.click("Add condition");
    window.click_text("is below");
    window.click_text("is above");
    window.click_field(0);
    window.write_over("0,1");
    window.click("Change");
    let limit = |window: &Window| held(window).cells[0].looks[0].limit.clone();
    assert_eq!(limit(&window), "0.1");
    window.ask(EDIT);
    window.click("12%");
    window.click("Change");
    window.wait_for("12%");
    // It is typed as it is meant now, and another choice leaves it alone.
    window.ask(PROPERTIES);
    assert_eq!(window.field(0), "10%");
    window.click_box("Must be filled in");
    window.click("Change");
    let cell = held(&window).cells.remove(0);
    assert!(cell.required);
    assert_eq!(limit(&window), "0.1");
    // One that is typed counts as before, also if the format is chosen after that.
    window.ask(PROPERTIES);
    window.click_field(0);
    window.write_over("5");
    window.click("Number");
    assert_eq!(window.field(0), "5%");
    window.click_field(0);
    window.write_over("0,2");
    window.click("Percent");
    assert_eq!(window.field(0), "20%");
    window.click("Change");
    assert_eq!(limit(&window), "0.2");
}

/// What formulas call the cell A1 of the table of the client.
fn first_of_table(client: &Client) -> String {
    let list = client.list();
    format!("'{}'!A1", list.step(&client.table).unwrap().code)
}

#[test]
fn a_text_is_no_limit_to_be_above_or_below() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(PROPERTIES);
    window.click("Add condition");
    window.click_field(0);
    let there = first_of_table(&client);
    window.write_over(&there);
    assert!(window.shows("Condition 1: a cell can only be below or above a number or a date."));
    assert!(!window.is_enabled("Change"));
    for typed in ["31/12/2026", &format!("={there}"), "R1", "-5%"] {
        window.write_over(typed);
        assert!(window.is_enabled("Change"), "{typed}");
    }
    window.write_over("High");
    assert!(!window.is_enabled("Change"));
    window.click_text("is below");
    window.click_text("is not");
    assert!(window.is_enabled("Change"));
}

#[test]
fn a_condition_names_a_checklist_before_any_cell_is_linked() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.write("1200*2");
    window.click("Insert");
    assert_eq!(held(&window).project, None);
    window.ask(PROPERTIES);
    window.click("Add condition");
    window.click_field(0);
    window.write_over(&format!("={}+1", first_of_table(&client)));
    window.click("Change");
    assert!(!window.has_dialog());
    assert_eq!(held(&window).project.unwrap().path, client.root);
    assert!(held(&window).cells[0].is_of_project());

    // One that lies in no project says what to do.
    drop(window);
    let mut window = Window::new();
    window.ask(INSERT);
    window.write("1200*2");
    window.click("Insert");
    window.ask(PROPERTIES);
    window.click("Add condition");
    window.click_field(0);
    window.write_over("=LOA!B1");
    assert!(window.shows("Condition 1: This report has no project yet."));
    assert!(!window.is_enabled("Change"));
}

#[test]
fn a_cell_that_was_deleted_has_no_name_even_if_it_was_the_only_one() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.run("text.backspace", json!({}));
    assert_eq!(window.text(), "");
    window.ask(INSERT);
    window.click("This report");
    assert!(window.shows("This report has no Slide cells yet."));
    for typed in ["=R1*2", "=R2*2"] {
        window.click_field(0);
        window.write_over(typed);
        assert!(window.shows("This report has no cell R"), "{typed}");
        assert!(!window.is_enabled("Insert"), "{typed}");
    }
}

#[test]
fn a_locked_cell_is_not_given_another_link() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link(ALPHA);
    window.ask(PROPERTIES);
    window.click_box("Locked");
    window.click("Change");
    window.ask(EDIT);
    assert!(!window.has_dialog());
    assert!(window.shows("This cell is locked. Unlock it in Cell Properties first."));
    window.ask(PROPERTIES);
    window.click_box("Locked");
    window.click("Change");
    window.ask(EDIT);
    assert!(window.has_dialog());
}

#[test]
fn a_cell_that_changed_behind_the_dialog_is_not_written_over() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link(ALPHA);
    window.ask(EDIT);
    window.pick(RIGHT);
    // As from another window of the same report.
    let mut cell = held(&window).cells.remove(0);
    cell.required = true;
    window.run(PUT, doc_cells::to_put(&cell, None, "Alpha", false));
    assert!(window.has_dialog());
    window.click("Change");
    assert!(window.shows("This cell was changed meanwhile. Open it again to change it."));
    let now = held(&window).cells.remove(0);
    assert_eq!((now.kind, now.required), (cell.kind, true));
}

#[test]
fn the_dialog_of_the_project_goes_to_a_cell_that_needs_a_look() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(PROJECT);
    assert!(window.shows("This report is not tied to a project yet."));
    assert!(window.shows("The report has no cells."));
    window.click("Close");
    window.link(ALPHA);
    window.wait("the values", |window| window.overview().is_read);
    window.ask(PROJECT);
    assert!(window.shows("The report has 1 cell."));
    assert!(window.shows("It is up to date."));
    let place = client.root.file_name().unwrap().to_str().unwrap();
    assert!(window.shows(place));
    window.press(Key::Escape);
    window.run("text.insert", json!({"text": " and "}));
    window.link(RIGHT);
    window.write(" at the end");
    arke_project::delete_steps(&client.path, std::slice::from_ref(&client.text), &me()).unwrap();
    window.wait("the step to go", |window| {
        !window.overview().look_at.is_empty()
    });
    assert_eq!(window.text(), "Alpha and Σωστό at the end");
    window.ask(PROJECT);
    assert!(window.shows("The report has 2 cells."));
    assert!(window.shows("The step is no longer in the checklist."));
    window.click("R1: Receivables · PLA-101");
    assert!(!window.has_dialog());
    let first = &held(&window).cells[0];
    let at = doc_cells::at_caret(&window.app.word.session);
    assert_eq!(at.as_ref(), Some(&first.id));
}

#[test]
fn there_is_something_to_edit_only_beside_a_cell() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.write("Text ");
    window.link(ALPHA);
    window.run("caret.docStart", json!({}));
    for command in [EDIT, PROPERTIES] {
        let done = window.app.word.run(command, json!({}));
        assert!(done.is_err(), "{command}");
        window.settle();
        assert!(!window.has_dialog(), "{command}");
    }
}

#[test]
fn what_egui_draws_has_the_theme_of_the_window() {
    let client = Client::new();
    let mut window = report_of(&client);
    for (theme, shown) in [
        ("dark", egui::Theme::Dark),
        ("light", egui::Theme::Light),
        // The system of the tests has none.
        ("system", egui::Theme::Light),
    ] {
        window.run("ui.theme", json!({"value": theme}));
        window.settle();
        assert_eq!(window.ctx.theme(), shown, "{theme}");
    }
}

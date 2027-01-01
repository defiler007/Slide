// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use std::path::Path;
use std::sync::mpsc::channel;

use arke_project::{TableEdit, edit_table};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use reports_cells::{Look, LookRule, When, link_to};

use super::*;
use crate::commands::PUT;
use crate::dialogs::reading::hold;
use crate::doc_cells;
use crate::testing::{Client, LIST, Window, me};

const INSERT: &str = "slide.insert";
const EDIT: &str = "slide.edit";
const RELINK: &str = "Link to the cell that is there now";

fn report_of(client: &Client) -> Window {
    let mut window = Window::new();
    window.save_as(&client.report());
    window
}

fn held(window: &Window) -> Report {
    doc_cells::report(&window.app.word.session.doc).unwrap()
}

fn dialog(window: &mut Window) -> &mut InsertDialog {
    let host = window.app.word.dialog_host_mut();
    host.get_mut::<InsertDialog>().unwrap()
}

/// What formulas call the step with the table.
fn code(client: &Client) -> String {
    let list = client.list();
    format!("'{}'", list.step(&client.table).unwrap().code)
}

/// Answers the question for a folder, as the system would.
fn choose(window: &mut Window, folder: Option<&Path>) {
    let (tell, chosen) = channel();
    dialog(window).folder = Some(chosen);
    window.settle();
    assert!(
        !window.is_enabled("Choose project folder…"),
        "one at a time"
    );
    tell.send(folder.map(Path::to_path_buf)).unwrap();
    window.settle();
    assert!(window.is_enabled("Choose project folder…"));
}

/// Presses the mouse at the first place, and lets it go at the last.
fn drag(window: &mut Window, way: &[Pos2], modifiers: Modifiers) {
    let of = |button, pos, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    };
    let button = |pos, pressed| of(PointerButton::Primary, pos, pressed);
    window.point_at(way[0]);
    window.step(vec![
        Event::ModifiersChanged(modifiers),
        button(way[0], true),
    ]);
    for at in &way[1..] {
        // The window asks the mouse of this PC whether the button is still down, unless some
        // button is told of.
        let other = of(PointerButton::Extra2, *at, false);
        window.step(vec![Event::PointerMoved(*at), other.clone()]);
        window.step(vec![other]);
    }
    window.step(vec![button(way[way.len() - 1], false)]);
    window.settle();
}

#[test]
fn a_report_that_is_nowhere_yet_is_linked_to_the_folder_that_is_chosen() {
    let client = Client::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let mut window = Window::new();
    window.ask(INSERT);
    assert!(window.shows("No project"));
    assert!(window.shows("Choose the folder of a Slide project to see its checklists."));
    assert!(!window.shows("There is no Slide project"), "nobody asked");
    choose(&mut window, None);
    assert!(window.shows("No project"));
    choose(&mut window, Some(elsewhere.path()));
    assert!(window.shows("There is no Slide project in this folder."));
    // One inside the project will do.
    choose(&mut window, client.path.parent());
    assert!(!window.shows("There is no Slide project in this folder."));
    window.pick("2400");
    // Another folder that is none leaves what was there.
    choose(&mut window, Some(elsewhere.path()));
    assert!(window.shows("There is no Slide project in this folder."));
    window.click("Insert");
    assert_eq!(window.text(), "2400");
}

#[test]
fn a_report_is_linked_to_one_project_only() {
    let (client, other) = (Client::new(), Client::new());
    let mut window = report_of(&client);
    for _ in 0..2 {
        window.link("2400");
    }
    window.ask(INSERT);
    choose(&mut window, Some(&other.root));
    let why = "The other cells of this report are linked to the project “Client”, not to “Client”.";
    assert!(window.shows(why));
    window.press(Key::Escape);
    // The only cell may go to another project.
    window.run("edit.undo", serde_json::json!({}));
    window.ask(EDIT);
    choose(&mut window, Some(&other.root));
    window.pick("5%");
    window.click("Change");
    window.wait_for("5%");
    assert_eq!(held(&window).project.unwrap().path, other.root);
}

#[test]
fn a_project_that_is_gone_is_named() {
    let client = Client::new();
    let mut window = Window::new();
    let gone = ProjectRef {
        id: "gone".into(),
        name: "Old client".into(),
        path: client.dir.path().join("Old client"),
    };
    let kind = Kind::Link {
        list: "list".into(),
        step: "step".into(),
        cell: None,
    };
    let cell = Cell::new("a".into(), "Planning · LOA".into(), kind);
    window.run(PUT, doc_cells::to_put(&cell, Some(&gone), "5", true));
    let place = gone.path.display();
    let why = format!("The project “Old client” was not found. It was last in {place}.");
    // Also for a cell that could go to another project.
    for command in [INSERT, EDIT] {
        window.ask(command);
        assert!(window.shows("No project"), "{command}");
        assert!(window.shows(&format!("{why} Choose its folder.")));
        window.press(Key::Escape);
    }
    window.ask(INSERT);
    choose(&mut window, Some(&client.root));
    let why_not = "are linked to the project “Old client”, not to “Client”.";
    assert!(window.shows(why_not) && window.shows("No project"));
    window.press(Key::Escape);
    window.ask("slide.properties");
    window.click("Add condition");
    window.click_field(0);
    // The report knows a step of the one name and none of the other.
    for typed in ["=LOA!B1", "=MAT!B1"] {
        window.write_over(typed);
        assert!(window.shows("Condition 1: The project “Old client” was not found."));
    }
}

#[test]
fn a_report_in_the_folder_of_another_project_keeps_its_own() {
    let (client, other) = (Client::new(), Client::new());
    let mut window = report_of(&client);
    window.link("2400");
    window.save_as(&other.report());
    let before = held(&window);
    let shows = |window: &mut Window, format: &str, text: &str| {
        window.click(format);
        window.click("Change");
        window.wait_for(text);
        let after = held(window);
        assert_eq!(after.project, before.project);
        assert_eq!(after.cells[0].kind, before.cells[0].kind);
        window.wait("the values", |window| window.overview().is_read);
        // It keeps following its own project, and says that this is not the one it lies in.
        assert_eq!(window.overview().look_at.len(), 1);
    };
    window.ask(EDIT);
    assert_eq!(
        dialog(&mut window).source.as_ref().unwrap().project.path,
        client.root
    );
    assert!(window.is_on("B1 2400"));
    shows(&mut window, "1.234,56", "2.400,00");
    // Nor does it change over by the number format alone, if the other one is opened.
    window.ask(EDIT);
    choose(&mut window, Some(&other.root));
    shows(&mut window, "1.234", "2.400");
    // With a cell of the other one it does.
    window.ask(EDIT);
    choose(&mut window, Some(&other.root));
    window.pick("5%");
    window.click("Change");
    assert_eq!(held(&window).project.unwrap().path, other.root);
}

#[test]
fn enter_in_a_field_to_search_with_leaves_the_window_open() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(EDIT);
    window.click(LIST);
    for field in [1, 2] {
        window.click_field(field);
        window.write("sum");
        window.press(Key::Enter);
        assert!(window.has_dialog());
        // It goes on there.
        window.write("if");
        assert_eq!(window.field(field), "sumif");
        window.write_over("");
    }
    window.click_field(0);
    window.press(Key::Enter);
    assert!(!window.has_dialog());
}

#[test]
fn the_window_says_what_goes_between_the_brackets_at_the_caret() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.write("ROUND(2,55");
    assert!(window.shows("ROUND(R1;2)") && window.shows("Rounds to a number of decimals"));
    window.click(";");
    window.write("1)");
    assert_eq!(window.field(0), "=ROUND(2,55;1)");
    assert!(!window.shows("ROUND(R1;2)"), "the caret is behind it");
    window.click("<=");
    window.write("3");
    window.click("Insert");
    assert_eq!(window.text(), "TRUE");
}

#[test]
fn a_project_that_cannot_be_read_is_said() {
    let client = Client::new();
    let data = client.root.join(arke_project::DATA_DIR);
    let file = data.join(arke_project::PROJECT_STATE);
    std::fs::write(&file, "{").unwrap();
    let mut window = Window::new();
    window.ask(INSERT);
    choose(&mut window, Some(&client.root));
    assert!(window.shows("This project cannot be read"));
    assert!(!window.is_enabled("Insert"));
}

#[test]
fn one_cell_alone_is_a_link_and_anything_else_a_formula() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    let link = Kind::Link {
        list: client.list().id,
        step: client.table.clone(),
        cell: Some(client.at("B1")),
    };
    assert_eq!(held(&window).cells[0].kind, link);
    assert!(held(&window).places.is_empty(), "a link has its own value");
    window.write(" ");
    window.ask(INSERT);
    window.pick("2400");
    window.write("*2");
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    assert_eq!(window.text().trim_end(), "2400 4800");
    let report = held(&window);
    let own = link_to(&client.table, Some(&client.at("B1")));
    let formula = format!("=⟦{own}⟧*2");
    assert_eq!(report.cells[1].kind, Kind::Formula { formula });
    let place = report.place(&own).unwrap();
    assert_eq!(
        (format!("'{}'", place.code), place.at.as_str()),
        (code(&client), "B1")
    );

    // It goes on by the cell and not by its place, and the project may be away.
    let row = TableEdit::InsertRow {
        beside: client.at("A1").row,
        after: false,
    };
    edit_table(&client.path, &client.table, &[row], &me()).unwrap();
    client.write("B2", "2500");
    window.wait("the new values", |window| {
        window.text().trim_end() == "2500 5000"
    });
    window.ask(EDIT);
    assert_eq!(window.field(0), format!("={}!B2*2", code(&client)));
    // Without the rest it is a link again.
    window.write_over(&format!("={}!b2", code(&client)));
    window.click("Change");
    assert_eq!(held(&window).cells[1].kind, link);
    assert!(held(&window).places.is_empty());
}

#[test]
fn a_function_goes_around_the_caret_and_opens_the_page_for_it() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.write(" ");
    window.ask(INSERT);
    window.click("This report");
    assert!(window.has("Tags") && window.is_on("This report"));
    window.click_box("SUMTAG  ");
    assert!(window.is_on("Tags"));
    assert_eq!(window.field(0), "=SUMTAG()");
    assert!(window.shows("This project has no tags yet."));
    window.write_over("=");
    window.click_box("SUM  ");
    assert!(window.is_on("Checklists"));
    // Cells go between its brackets, and what comes then too.
    window.open_table();
    window.click("B1 2400");
    let code = code(&client);
    assert_eq!(window.field(0), format!("=SUM({code}!B1)"));
    window.click("B2 5%");
    assert_eq!(window.field(0), format!("=SUM({code}!B2)"));
    window.write(";");
    window.click("+");
    window.click("This report");
    window.click_box("R1  ");
    assert_eq!(window.field(0), format!("=SUM({code}!B2;+R1)"));
    assert!(window.shows("2400,05"));
    // What was just picked goes into a function.
    window.write_over("=");
    window.click_box("R1  ");
    window.click_box("ROUND  ");
    assert_eq!(window.field(0), "=ROUND(R1)");
    window.write(";0");
    assert_eq!(window.field(0), "=ROUND(R1;0)");
    // Not around a tag, which has no cells.
    window.write_over("=");
    window.click("This report");
    window.click_box("R1  ");
    window.click_box("COUNTTAG  ");
    assert_eq!(window.field(0), "=COUNTTAG()");
    // One without brackets to fill leaves the page.
    window.write_over("=");
    window.click_field(1);
    window.write("today");
    window.click_box("TODAY  ");
    assert!(window.is_on("Tags"));
    assert_eq!(window.field(0), "=TODAY()");
    window.click_field(1);
    window.write_over("");
    window.click_field(0);
    // What is selected goes into the next one.
    window.write_over("=1+1");
    window.press_with(Key::A, Modifiers::COMMAND);
    window.click_box("ABS  ");
    assert_eq!(window.field(0), "=ABS(1+1)");
}

#[test]
fn functions_are_found_by_what_they_do() {
    let mut window = Window::new();
    window.ask(INSERT);
    window.click_field(1);
    window.write("working days");
    window.click_box("NETWORKDAYS  ");
    assert!(!window.shows("ROUNDUP"));
    assert_eq!(window.field(0), "=NETWORKDAYS()");
    window.click_field(1);
    window.write_over("nothing of this");
    assert!(window.shows("No function matches."));
}

#[test]
fn a_range_is_dragged_or_ends_with_a_click_and_shift() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.click_box("SUM  ");
    window.open_table();
    let [a1, b1, b2] = ["A1 Cash", "B1 2400", "B2 5%"].map(|name| window.at(name));
    let code = code(&client);
    drag(&mut window, &[a1, b1, b2], Modifiers::NONE);
    assert_eq!(window.field(0), format!("=SUM({code}!A1:B2)"));
    assert!(window.is_on("A2 empty") && !window.is_on("A3 empty"));
    assert!(window.shows("checklist cells: Cash · 2400"));
    // Backwards it is the same.
    drag(&mut window, &[b2, b1], Modifiers::NONE);
    assert_eq!(window.field(0), format!("=SUM({code}!B1:B2)"));
    window.click("A1 Cash");
    assert_eq!(window.field(0), format!("=SUM({code}!A1)"));
    drag(&mut window, &[b2], Modifiers::SHIFT);
    assert_eq!(window.field(0), format!("=SUM({code}!A1:B2)"));
    // It goes on outside of the table, to the cell that is the nearest.
    let far = b2 + Vec2::new(300., 300.);
    drag(&mut window, &[b1, b2, far], Modifiers::NONE);
    assert_eq!(window.field(0), format!("=SUM({code}!B1:B3)"));
    window.click("Insert");
    assert_eq!(window.text(), "2400,05");
    // It is typed as well, and is no link.
    window.ask(EDIT);
    window.write_over(&format!("={code}!A1:B1"));
    assert!(window.shows("The formula gives more than one value."));
    assert!(!window.is_enabled("Change"));
}

#[test]
fn the_window_opens_where_the_cell_is_from() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(EDIT);
    assert!(window.is_on("B1 2400"), "its table is open");
    assert!(window.has(LIST), "and there is a way back");
    window.write_over("=1+1");
    window.click("Change");
    window.wait_for("2");
    window.write(" ");
    window.ask(INSERT);
    window.write("R1+1");
    window.click("Insert");
    window.ask(EDIT);
    assert!(window.is_on("This report"));
    assert!(window.shows("This is the cell itself."));
    window.write_over("=R2+1");
    assert!(window.shows("#CIRC!"));
}

#[test]
fn an_old_report_is_shown_with_the_new_names_and_not_changed() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.write(" ");
    window.link("5%");
    window.write(" ");
    // As the versions before kept it.
    let formula = format!("=⟦{}.value⟧*2", held(&window).cells[0].id);
    let kind = Kind::Formula {
        formula: formula.clone(),
    };
    let mut cell = Cell::new("old".into(), "=A1*2".into(), kind.clone());
    cell.looks = vec![LookRule {
        when: When::Above,
        limit: "100".into(),
        look: Look::of([193, 1, 3]),
    }];
    window.run(PUT, doc_cells::to_put(&cell, None, "4800", true));
    window.run("file.save", serde_json::json!({}));
    let before = held(&window).cells[2].clone();
    let mut window = window.again(&[&client.report()]);
    window.wait("the values", |window| window.overview().is_read);
    assert_eq!(window.text().trim_end(), "2400 5% 4800");
    assert!(!window.app.word.session.dirty);
    let after = held(&window).cells[2].clone();
    assert_eq!((&after.kind, &after.looks), (&kind, &before.looks));
    assert_eq!(after.label, "=R1*2");
    window.run("caret.docEnd", serde_json::json!({}));
    window.ask(EDIT);
    assert_eq!(window.field(0), "=R1*2");
    window.click("Change");
    assert_eq!(held(&window).cells[2].kind, kind, "it is as it was kept");
}

/// Deletes the column of `at`, and puts an empty one in its place.
fn replace_column(client: &Client, at: &str) {
    let column = client.at(at).column;
    let edits = [
        TableEdit::InsertColumn {
            beside: column.clone(),
            after: false,
        },
        TableEdit::DeleteColumns(vec![column]),
    ];
    edit_table(&client.path, &client.table, &edits, &me()).unwrap();
}

#[test]
fn a_link_whose_cell_is_gone_takes_the_one_there_now_on_a_click_only() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask("slide.properties");
    window.click("Number");
    window.click("Change");
    window.wait_for("2.400,00");
    replace_column(&client, "B1");
    client.write("B1", "3000");
    window.wait("the cell to go", |window| {
        !window.overview().look_at.is_empty()
    });
    assert_eq!(window.text(), "2.400,00");
    let look = window.overview().look_at.remove(0);
    assert!(look.why.contains("no longer in the table"), "{}", look.why);
    assert!(look.why.contains("Edit Cell can link to it"));
    window.ask(EDIT);
    let gone = format!("='{} (gone)'!B1", code(&client).trim_matches('\''));
    assert_eq!(window.field(0), gone);
    assert!(window.shows("It shows:") && window.shows("3000"));
    // Change alone takes nothing else.
    window.click("Change");
    window.settle();
    assert_eq!(window.text(), "2.400,00");
    window.ask(EDIT);
    window.click(RELINK);
    assert_eq!(window.field(0), format!("={}!B1", code(&client)));
    assert!(!window.has(RELINK));
    window.click("Change");
    window.wait_for("3.000,00");
    let cell = held(&window).cells.remove(0);
    assert!(matches!(&cell.kind, Kind::Link { cell: Some(at), .. } if *at == client.at("B1")));
    window.wait("nothing to look at", |window| {
        window.overview().look_at.is_empty()
    });
}

#[test]
fn each_lost_cell_of_a_formula_is_linked_anew() {
    let client = Client::new();
    let mut window = report_of(&client);
    let code = code(&client);
    window.ask(INSERT);
    window.write(&format!("{code}!B1+SUM({code}!B2:B3)+PLA-101!ANSWER"));
    window.write_over(&format!("={code}!B1+SUM({code}!B2:B3)"));
    window.click("Insert");
    assert_eq!(window.text(), "2400,05");
    replace_column(&client, "B1");
    client.write("B1", "10");
    client.write("B2", "20");
    window.wait("the cells to go", |window| {
        !window.overview().look_at.is_empty()
    });
    assert_eq!(window.overview().look_at[0].lost.len(), 2);
    window.ask(EDIT);
    window.click(RELINK);
    assert!(window.has(RELINK), "there is another one");
    window.click(RELINK);
    assert!(!window.has(RELINK));
    assert_eq!(window.field(0), format!("={code}!B1+SUM({code}!B2:B3)"));
    window.press(Key::Enter);
    window.wait_for("30");
}

/// The name of the one is also the beginning of the other.
#[test]
fn a_lost_cell_is_not_taken_for_a_range_from_it() {
    let client = Client::new();
    let mut window = report_of(&client);
    let code = code(&client);
    window.ask(INSERT);
    window.write_over(&format!("=SUM({code}!B1:B3)+{code}!B1"));
    window.click("Insert");
    replace_column(&client, "B1");
    client.write("B1", "10");
    window.wait("the cells to go", |window| {
        !window.overview().look_at.is_empty()
    });
    window.ask(EDIT);
    let gone = format!("'{} (gone)'", code.trim_matches('\''));
    assert_eq!(window.field(0), format!("=SUM({gone}!B1:B3)+{gone}!B1"));
    window.click(RELINK);
    let half = [
        format!("=SUM({code}!B1:B3)+{gone}!B1"),
        format!("=SUM({gone}!B1:B3)+{code}!B1"),
    ];
    assert!(half.contains(&window.field(0)), "{}", window.field(0));
    window.click(RELINK);
    assert_eq!(window.field(0), format!("=SUM({code}!B1:B3)+{code}!B1"));
    window.press(Key::Enter);
    window.wait_for("20");
}

#[test]
fn the_dialog_of_the_project_links_a_lost_cell_anew() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.write(" ");
    window.ask(INSERT);
    window.pick("2400");
    window.write("*2");
    window.click("Insert");
    // One that is locked stays as it is.
    window.ask("slide.properties");
    window.click_box("Locked");
    window.click("Change");
    replace_column(&client, "B1");
    client.write("B1", "7");
    window.wait("the cells to go", |window| {
        window.overview().look_at.len() == 2
    });
    window.ask("slide.project");
    window.click(RELINK);
    window.wait("the new value", |window| window.text().starts_with("7 "));
    window.wait("one to look at", |window| {
        window.overview().look_at.len() == 1
    });
    window.settle();
    assert!(window.has_dialog(), "there may be more to link");
    assert!(window.shows("It works with ") && !window.has(RELINK));
    window.press(Key::Escape);
    window.run("edit.undo", serde_json::json!({}));
    window.wait("it is as before", |window| {
        window.overview().look_at.len() == 2
    });
}

#[test]
fn a_condition_names_a_cell_of_a_checklist() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    let code = code(&client);
    window.ask("slide.properties");
    window.click("Add condition");
    window.click_field(0);
    window.write_over(&format!("={code}!B2*50000"));
    window.click("Change");
    let report = held(&window);
    assert_eq!(report.places.len(), 1);
    assert!(report.cells[0].looks[0].limit.contains(&client.table));
    window.ask("slide.properties");
    assert_eq!(window.field(0), format!("={code}!B2*50000"));
}

#[test]
fn a_small_window_has_all_of_it() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.resize(Vec2::new(760., 480.));
    window.ask(INSERT);
    // Not all steps are seen at once.
    window.click_field(1);
    window.write("cash");
    window.open_table();
    window.click("B1 2400");
    let screen = window.ctx.content_rect();
    for name in ["Insert", "Cancel", "B1 2400", "+", ";", "Date"] {
        assert!(screen.contains(window.at(name)), "{name}");
    }
    window.click("Insert");
    assert_eq!(window.text(), "2400");
}

#[test]
fn the_keys_do_what_they_do_in_every_dialog() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.ask(INSERT);
    // The caret is in the formula, and Tab leaves it.
    window.write("1+1");
    assert_eq!(window.field(0), "=1+1");
    window.press(Key::Tab);
    window.write("7");
    assert_eq!(window.field(0), "=1+1");
    // Escape closes it from any field at once, and nothing is inserted.
    window.click_field(1);
    window.write("cash");
    window.press(Key::Escape);
    assert!(!window.has_dialog());
    assert_eq!(window.text(), "");
    // Enter does nothing while the formula is wrong.
    window.ask(INSERT);
    window.write("1+");
    window.press(Key::Enter);
    assert!(window.has_dialog());
    window.click_field(0);
    window.write("2");
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    assert_eq!(window.text(), "3");
}

#[test]
fn a_dialog_is_there_before_its_project_and_keeps_what_is_typed() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    let code = code(&client);
    let held_back = hold::all();
    window.ask(INSERT);
    assert!(window.shows(READING) && !window.shows("No project"));
    assert!(!window.shows("Choose the folder of a Slide project"));
    assert!(!window.is_enabled("Insert") && !window.is_enabled("Choose project folder…"));
    // It can be closed.
    window.press(Key::Escape);
    assert!(!window.has_dialog());
    window.ask(INSERT);
    window.write(&format!("{code}!B1*2"));
    window.press(Key::Enter);
    assert!(window.has_dialog(), "there is no result yet");
    window.click("Tags");
    assert!(window.shows(READING));
    window.click_field(0);
    drop(held_back);
    window.settle();
    assert!(!window.shows(READING) && window.shows("Client"));
    assert!(
        window.shows("This project has no tags yet."),
        "the page stays"
    );
    assert_eq!(window.field(0), format!("={code}!B1*2"));
    window.write("+1");
    window.click("Insert");
    assert!(!window.has_dialog());
    assert!(window.text().contains("4801"), "{}", window.text());
}

/// In the place of a cell that is gone another one can stand by the time that the project is read.
#[test]
fn what_is_typed_before_the_project_is_read_means_the_same_after() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    replace_column(&client, "B1");
    client.write("B1", "3000");
    window.wait("the cell to go", |window| {
        !window.overview().look_at.is_empty()
    });
    let gone = format!("='{} (gone)'!B1", code(&client).trim_matches('\''));
    for typed in ["", "*2"] {
        let held_back = hold::all();
        window.ask(EDIT);
        assert!(window.field(0).ends_with("!B1"), "{}", window.field(0));
        assert!(!window.has(RELINK));
        if !typed.is_empty() {
            window.write(typed);
        }
        drop(held_back);
        window.settle();
        assert_eq!(window.field(0), format!("{gone}{typed}"));
        assert_eq!(window.has(RELINK), typed.is_empty());
        // The caret is still behind it.
        window.write("+1");
        assert_eq!(window.field(0), format!("{gone}{typed}+1"));
        window.press(Key::Escape);
    }
}

/// A dialog that was closed before its project was read leaves nothing to the next one.
#[test]
fn a_dialog_only_takes_the_project_that_it_asked_for() {
    let (client, other) = (Client::new(), Client::new());
    let mut window = report_of(&client);
    let held_back = hold::all();
    window.ask(INSERT);
    window.press(Key::Escape);
    window.save_as(&other.report());
    window.ask(INSERT);
    drop(held_back);
    window.settle();
    let source = dialog(&mut window).source.as_ref().unwrap();
    assert_eq!(source.project.path, other.root);
}

/// The first tag of each project has the same number.
#[test]
fn what_is_typed_stays_as_it_is_for_another_project() {
    let (client, other) = (Client::new(), Client::new());
    for (client, name) in [(&client, "Cash"), (&other, "Loans")] {
        arke_project::save_project_tag(&client.root, &me(), None, name, "", 0).unwrap();
    }
    let mut window = report_of(&client);
    window.ask(INSERT);
    window.write("SUMTAG(\"Cash\")");
    choose(&mut window, Some(&other.root));
    assert_eq!(window.field(0), "=SUMTAG(\"Cash\")");
    assert!(window.shows("The project has no tag “Cash”."));
}

/// Where the caret was in the window before does not count in this one.
#[test]
fn a_window_that_opens_has_its_caret_behind_the_formula() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.ask(EDIT);
    window.press(Key::Home);
    window.press(Key::ArrowRight);
    window.press(Key::Escape);
    let code = code(&client);
    window.ask(EDIT);
    window.click("B2 5%");
    assert_eq!(window.field(0), format!("={code}!B2"));
    window.press(Key::Home);
    window.press(Key::Escape);
    window.ask(EDIT);
    window.write("*2");
    assert_eq!(window.field(0), format!("={code}!B1*2"));
    // Nor is what was typed there brought back.
    window.write_over("=1+1");
    window.press(Key::Escape);
    window.ask(EDIT);
    window.press_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(window.field(0), format!("={code}!B1"));
}

#[test]
fn a_space_before_a_formula_changes_nothing() {
    let client = Client::new();
    let mut window = report_of(&client);
    window.link("2400");
    window.write(" ");
    window.ask(INSERT);
    window.click("This report");
    window.click_field(0);
    window.write_over(" =1+");
    window.click_box("R1  ");
    assert_eq!(window.field(0), " =1+R1");
    window.click("Insert");
    assert!(window.text().ends_with("2401"), "{}", window.text());
}

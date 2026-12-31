// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use std::sync::mpsc::channel;

use arke_project::{TableEdit, create_library, create_project, docs_dir, edit_table};
use egui::Key;
use reports_cells::Report;
use serde_json::json;

use super::*;
use crate::doc_cells;
use crate::testing::{Client, Window, me};

const PROJECT: &str = "slide.project";
const EDIT: &str = "slide.edit";
const RELINK: &str = "Link to the cell that is there now";
const RIGHT: &str = "All of them are up to date.";

fn held(window: &Window) -> Report {
    doc_cells::report(&window.app.word.session.doc).unwrap()
}

/// Answers the question for a folder, as the system would.
fn choose(window: &mut Window, folder: &Path) {
    let (tell, chosen) = channel();
    let host = window.app.word.dialog_host_mut();
    host.get_mut::<ProjectDialog>().unwrap().folder = Some(chosen);
    window.settle();
    assert!(!window.is_enabled(FIND), "one at a time");
    tell.send(Some(folder.to_path_buf())).unwrap();
    window.settle();
}

/// Moves the project, once no other program looks at it.
fn rename(from: &Path, to: &Path) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while let Err(why) = std::fs::rename(from, to) {
        assert!(std::time::Instant::now() < until, "{why}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_project_that_was_moved_is_found_with_all_its_cells() {
    let (client, other) = (Client::new(), Client::new());
    let mut window = Window::new();
    window.save_as(&client.report());
    window.link("2400");
    window.ask("slide.properties");
    window.click_box("Locked");
    window.click("Change");
    window.write(" / ");
    window.link("5%");
    window.save_as(&other.dir.path().join("Letter.slidereport"));
    window.wait("the values", |window| window.overview().is_read);
    window.ask(PROJECT);
    assert!(window.shows(RIGHT) && !window.has(FIND));

    // All of this while the dialog is open.
    let before = held(&window).cells;
    let there = client.dir.path().join("Moved");
    rename(&client.root, &there);
    window.wait("the project to go", |window| window.has(FIND));
    assert!(window.shows("“Client” was not found") && !window.shows(RIGHT));
    choose(&mut window, other.dir.path());
    assert!(window.shows("There is no Slide project in this folder."));
    choose(&mut window, &other.root);
    assert!(window.shows("This folder has another project, “Client”."));
    choose(&mut window, &docs_dir(&there));
    window.wait("the values", |window| window.shows(RIGHT));
    assert!(!window.has(FIND) && !window.shows("This folder has another project"));
    let report = held(&window);
    assert_eq!(report.project.as_ref().unwrap().path, there);
    assert_eq!(report.cells, before, "also the locked one");
    assert!(window.app.word.session.dirty, "the report has to be saved");
    window.press(Key::Escape);
    assert!(!window.has_dialog());
}

#[test]
fn the_open_dialog_goes_on_with_the_report() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    let table = client.list().step(&client.table).unwrap().code.clone();
    for typed in ["B1", "B2"] {
        window.ask("slide.insert");
        window.write(&format!("'{table}'!{typed}"));
        window.click("Insert");
        window.write(" ");
    }
    window.wait("the values", |window| window.overview().is_read);
    window.ask(PROJECT);
    assert!(window.shows(RIGHT));
    let beside = client.at("B1").column;
    let edits = [
        TableEdit::InsertColumn {
            beside: beside.clone(),
            after: true,
        },
        TableEdit::DeleteColumns(vec![beside]),
    ];
    for edit in edits {
        edit_table(&client.path, &client.table, &[edit], &me()).unwrap();
    }
    window.wait("both to go", |window| window.overview().look_at.len() == 2);
    window.settle();
    assert!(window.shows("These need a look.") && !window.shows(RIGHT));
    // Each stays gone until it is linked, and the dialog stays open for the next.
    for left in [1, 0] {
        window.click(RELINK);
        assert!(window.has_dialog());
        window.wait("the cell to be linked", |window| {
            let overview = window.overview();
            overview.is_read && overview.look_at.len() == left
        });
        window.settle();
    }
    assert!(window.shows(RIGHT) && !window.has(RELINK));
}

/// A library with a report, and a project that was made from it.
fn made_from_a_library() -> (Client, Window, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = create_library(dir.path(), "Audit", &me()).unwrap();
    let library = Client::of(dir, root);
    let mut window = Window::new();
    window.save_as(&library.report());
    window.link("2400");
    window.write(" / ");
    window.link("5%");
    window.save_as(&library.report());
    let folder = library.dir.path();
    let project = create_project(folder, "Client", &me()).unwrap().root;
    arke_project::import_library(&project, folder, "Audit", &me()).unwrap();
    (library, window, project)
}

#[test]
fn a_report_from_a_library_is_linked_to_its_project() {
    let (library, window, project) = made_from_a_library();
    let docs = docs_dir(&project);
    let path = docs.join("Receivables.list");
    let list = arke_project::load_checklist(&path).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    let table = steps.find_map(|step| Some((step.id.clone(), step.grid(None)?)));
    let (table, grid) = table.unwrap();
    let write = |row: usize, text: &str| {
        let cell = grid.rows[row].cells[1].id.clone();
        let edit = TableEdit::Write(vec![(cell, text.into())]);
        edit_table(&path, &table, &[edit], &me()).unwrap();
    };
    write(0, "77");
    let mut window = window.again(&[&docs.join("Letter.slidereport")]);
    window.wait("the values", |window| window.overview().is_read);
    window.settle();
    assert_eq!(window.text(), "2400 / 5%");
    let overview = window.overview();
    assert_eq!(overview.look_at.len(), 2);
    let why = &overview.look_at[0].why;
    assert!(why.contains("“Audit”, not from “Client”"), "{why}");
    assert!(window.shows("2 cells show what is in “Audit”, not in “Client”"));
    window.ask(PROJECT);
    assert!(window.shows("This report is in the project “Client”"));
    assert!(window.shows("All 2 cells can be linked."));
    window.click(LINK);
    window.wait("the values of the project", |window| {
        window.text() == "77 / 5%" && window.shows(RIGHT)
    });
    assert!(!window.has(LINK));
    write(1, "6%");
    window.wait("a new value", |window| window.text() == "77 / 6%");
    window.press(Key::Escape);
    window.run("edit.undo", json!({}));
    window.wait("the library", |window| window.overview().around.is_some());
    drop(library);
}

#[test]
fn a_cell_is_edited_from_the_menu_and_not_as_a_field() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.link("2400");
    for code in [json!({}), json!({"code": "TITLE"})] {
        let done = window.app.word.run("fields.setCode", code);
        assert!(done.unwrap_err().contains("use Edit Cell on the Slide tab"));
    }
    assert!(window.app.word.run("fields.toggleCode", json!({})).is_err());
    window.settle();
    assert!(!window.has_dialog());
    for (called, title) in [
        ("Edit Cell…", "Edit Cell"),
        ("Cell Properties…", "Cell Properties"),
    ] {
        window.run("ui.contextMenu", json!({}));
        assert!(!window.has("Edit Field…") && !window.has("Toggle Field Codes"));
        window.click(called);
        assert!(window.has_dialog() && window.shows(title), "{called}");
        window.press(Key::Escape);
        assert!(!window.has_dialog());
    }
    assert!(window.app.word.run(EDIT, json!({})).is_ok());
    window.settle();
    window.press(Key::Escape);
    // Any other field is as before.
    window.write(" and ");
    window.run("insert.field", json!({"instr": "PAGE"}));
    window.run("ui.contextMenu", json!({}));
    assert!(window.has("Edit Field…") && !window.has("Edit Cell…"));
}

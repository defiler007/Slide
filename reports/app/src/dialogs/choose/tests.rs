// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use std::sync::mpsc::channel;

use arke_project::create_project;
use egui::Key;

use super::*;
use crate::testing::{Client, LIST, Window, me};

const PROJECT: &str = "slide.project";
const NONE: &str = "No project yet";

/// What the button of the project says.
fn button(window: &Window) -> String {
    let registry = &window.app.word.session.registry;
    registry.get(PROJECT).unwrap().label.to_owned()
}

fn line_of(name: &str, root: &Path) -> String {
    format!("{name}, {}", root.display())
}

/// A window in which each of these projects was used, the last one first.
fn used(roots: &[&Path]) -> Window {
    let window = Window::new();
    for root in roots {
        recent::note(&recent::at(root).unwrap());
    }
    window
}

#[test]
fn a_report_without_a_project_gets_one_of_the_last() {
    let client = Client::new();
    let dir = tempfile::tempdir().unwrap();
    let other = create_project(dir.path(), "Other", &me()).unwrap().root;
    let gone = create_project(dir.path(), "Gone", &me()).unwrap().root;
    let mut window = used(&[&other, &gone, &client.root]);
    std::fs::remove_dir_all(&gone).unwrap();
    window.ask(PROJECT);
    let names = window.controls();
    let at = |name: &str, root: &Path| {
        let line = line_of(name, root);
        names.iter().position(|held| *held == line)
    };
    let (first, second) = (at("Client", &client.root), at("Other", &other));
    assert!(first.is_some() && first < second, "{names:?}");
    assert!(window.shows(client.root.to_str().unwrap()));
    assert_eq!(at("Gone", &gone), None);
    window.click(&line_of("Client", &client.root));
    assert!(!window.has_dialog());
    assert_eq!(button(&window), "Client");

    // It is a change as any other.
    assert!(window.app.word.session.dirty);
    window.ask("edit.undo");
    assert_eq!(button(&window), NONE);
    window.ask("edit.redo");
    assert_eq!(button(&window), "Client");

    // It is kept without a cell.
    let path = dir.path().join("Letter.slidereport");
    window.save_as(&path);
    let mut window = window.again(&[&path]);
    assert_eq!(button(&window), "Client");

    // New cells are of it at once.
    window.ask("slide.insert");
    assert!(window.has(LIST));
    window.click("Cancel");
    window.link("2400");
    window.wait_for("2400");
    window.ask(PROJECT);
    assert!(!window.has(OTHER), "a cell is linked to this one");
}

#[test]
fn the_keys_choose_a_project_too() {
    let client = Client::new();
    let mut window = used(&[&client.root]);
    window.ask(PROJECT);
    assert_eq!(window.focused(), line_of("Client", &client.root));
    window.press(Key::Tab);
    assert_eq!(window.focused(), BROWSE);
    window.press(Key::ArrowUp);
    assert_eq!(window.focused(), line_of("Client", &client.root));
    window.press(Key::Enter);
    assert!(!window.has_dialog());
    assert_eq!(button(&window), "Client");
}

#[test]
fn any_other_project_is_chosen_by_its_folder() {
    let client = Client::new();
    let dir = tempfile::tempdir().unwrap();
    let other = create_project(dir.path(), "Other", &me()).unwrap().root;
    let choose = |window: &mut Window, folder: &Path| {
        let (tell, chosen) = channel();
        let host = window.app.word.dialog_host_mut();
        let dialog = host.get_mut::<ProjectDialog>().unwrap();
        dialog.choice.as_mut().unwrap().folder = Some(chosen);
        window.settle();
        assert!(!window.is_enabled(BROWSE), "one at a time");
        tell.send(Some(folder.to_path_buf())).unwrap();
        window.settle();
    };
    let mut window = Window::new();
    window.ask(PROJECT);
    assert!(window.shows("No project was used lately."));
    choose(&mut window, dir.path());
    assert!(window.shows("There is no Slide project in this folder."));
    choose(&mut window, &other);
    assert_eq!(button(&window), "Other");
    // As long as no cell is linked to it, it can be another.
    window.ask(PROJECT);
    assert!(!window.has(BROWSE));
    window.click(OTHER);
    choose(&mut window, &client.root);
    assert_eq!(button(&window), "Client");
    window.link("2400");
    window.wait_for("2400");
}

#[test]
fn a_report_in_the_folder_of_another_project_has_the_chosen_one() {
    let (client, around) = (Client::new(), Client::new());
    let mut window = used(&[&client.root]);
    window.save_as(&around.report());
    window.ask(PROJECT);
    // The one that it lies in is offered first.
    assert_eq!(window.focused(), line_of("Client", &around.root));
    window.click(&line_of("Client", &client.root));
    window.link("2400");
    window.wait_for("2400");
    client.write("B1", "3000");
    window.wait_for("3000");
}

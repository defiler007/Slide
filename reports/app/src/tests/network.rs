// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reports whose project is on a server. No test looks at one: a folder here stands for it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use egui::Key;
use reports_cells::{Cell, Gone, Kind, ProjectRef, Value, load_project};

use crate::testing::{Client, Window};
use crate::{commands, doc_cells, network};

const SHARE: &str = r"\\server.invalid\share";
const CONNECT: &str = r"Connect to \\server.invalid\share";
const FIND: &str = "Find the project…";

/// The folder that stands for the one on the server, and how often it was looked at.
static SERVER: Mutex<(Option<PathBuf>, usize)> = Mutex::new((None, 0));

fn on_server(_: &str, last: &Path) -> Result<arke_project::OpenProject, Gone> {
    let mut server = SERVER.lock().unwrap();
    server.1 += 1;
    assert!(last.starts_with(SHARE), "{last:?}");
    load_project(server.0.as_ref().unwrap()).map_err(|_| Gone::Project)
}

/// A report with one cell, whose project is said to be at `place`.
fn report_with(window: &mut Window, client: &Client, place: PathBuf) {
    let project = ProjectRef {
        id: load_project(&client.root).unwrap().file.id,
        name: "Client".into(),
        path: place,
    };
    let kind = Kind::Link {
        list: client.list().id,
        step: client.table.clone(),
        cell: Some(client.at("B1")),
    };
    let mut cell = Cell::new("a".into(), "Receivables · B1".into(), kind);
    cell.last.value = Value::Text("old".into());
    let put = doc_cells::to_put(&cell, Some(&project), "old", true);
    window.run(commands::PUT, put);
}

#[test]
fn a_project_on_a_server_is_left_alone_until_it_is_connected_to() {
    let client = Client::new();
    let mut window = Window::new();
    *SERVER.lock().unwrap() = (Some(client.root.clone()), 0);
    window.app.joint.read_by(on_server);
    report_with(&mut window, &client, Path::new(SHARE).join("Client"));
    window.wait("word of the server", |window| {
        window.overview().share.is_some()
    });
    window.settle();
    let said = format!("The project is on the network, in {SHARE}, and is not connected yet.");
    assert!(window.shows(&said));
    let overview = window.overview();
    assert_eq!(overview.share.as_deref(), Some(SHARE));
    let why = &overview.look_at[0].why;
    assert!(why.contains("To connect to it, click it on the Slide tab. This is the last value"));
    for command in ["slide.edit", "slide.insert"] {
        window.ask(command);
        assert!(window.shows("No project") && window.shows("is not connected yet. To connect"));
        window.press(Key::Escape);
    }
    window.ask("slide.properties");
    window.press(Key::Escape);
    window.ask("slide.project");
    assert!(window.shows(&format!("This project is on the network, in {SHARE}.")));
    assert!(window.has(FIND));
    // Another share is no leave for this one.
    network::allow(Path::new(r"\\server.invalid\other"));
    window.settle();
    assert!(window.is_enabled(CONNECT));
    assert_eq!(window.text(), "old");
    assert_eq!(SERVER.lock().unwrap().1, 0, "nobody looked there");

    window.click(CONNECT);
    window.wait("the value", |window| window.text() == "2400");
    window.settle();
    assert!(window.shows("All of them are up to date."));
    assert!(!window.has(CONNECT) && !window.has(FIND));
    assert_eq!(network::shares(), [r"\\server.invalid\other", SHARE]);
}

#[test]
fn a_place_that_does_not_say_where_it_leads_is_not_looked_at() {
    let client = Client::new();
    let mut window = Window::new();
    // Windows does find the project there.
    let place = PathBuf::from(format!(r"\\.\{}", client.root.display()));
    assert_eq!(load_project(&place).is_ok(), cfg!(windows));
    report_with(&mut window, &client, place);
    window.wait("the project to be missed", |window| {
        window.overview().is_away
    });
    window.settle();
    assert_eq!(
        (window.text().as_str(), window.overview().share),
        ("old", None)
    );
    window.ask("slide.edit");
    assert!(window.shows("No project") && window.shows("“Client” was not found."));
    window.press(Key::Escape);
    window.ask("slide.project");
    assert!(window.has(FIND) && !window.shows("on the network"));
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reports whose project is on a server. No test looks at one: a folder here stands for it.

use std::sync::Mutex;

use arke_project::OpenProject;
use reports_cells::read_last;

use super::*;

/// The folder that stands for the one on the server, and how often it was looked at.
static SERVER: Mutex<(Option<PathBuf>, usize)> = Mutex::new((None, 0));

fn on_server(_: &str, _: &Path) -> Result<OpenProject, Gone> {
    let mut server = SERVER.lock().unwrap();
    server.1 += 1;
    load_project(server.0.as_ref().unwrap()).map_err(|_| Gone::Project)
}

fn report_at(client: &Client, place: PathBuf) -> Report {
    let cell = client.link("a", &client.table, Some(client.at("B1")));
    let mut report = client.report(vec![cell]);
    report.project.as_mut().unwrap().path = place;
    report
}

#[test]
fn a_server_is_not_looked_at_before_it_is_wanted() {
    let client = Client::new();
    *SERVER.lock().unwrap() = (Some(client.root.clone()), 0);
    let (tell, heard) = channel();
    let live = Live::start_with(GREEK, on_server, move |update| {
        let _ = tell.send(update);
    });
    let mut live = live.unwrap();
    let report = report_at(&client, r"\\server.invalid\share\Client".into());
    // A share of another name is no leave for this one.
    for shares in [Vec::new(), vec![r"\\server.invalid\other".to_owned()]] {
        live.allow(shares);
        let number = live.follow(report.clone(), Vec::new());
        let update = next(&heard, |update| update.report == number);
        assert_eq!((update.away, update.root), (Some(Gone::Remote), None));
        assert_eq!(update.cells[0].gone, Some(Gone::Remote));
        assert_eq!(update.cells[0].held, report.cells[0].last);
    }
    assert_eq!(SERVER.lock().unwrap().1, 0);
    live.allow(vec![r"\\SERVER.invalid\share".to_owned()]);
    let update = next(&heard, |update| update.away.is_none());
    assert_eq!(update.root.as_ref(), Some(&client.root));
    assert_eq!(update.cells[0].gone, None);
    assert_eq!(SERVER.lock().unwrap().1, 1);
}

#[test]
fn a_place_that_does_not_say_where_it_leads_is_not_looked_at() {
    let client = Client::new();
    let place = PathBuf::from(format!(r"\\.\{}", client.root.display()));
    let report = report_at(&client, place.clone());
    // Windows does find the project there.
    let id = &report.project.as_ref().unwrap().id;
    assert_eq!(read_last(id, &place).is_ok(), cfg!(windows));
    let (mut live, heard) = live();
    live.follow(report, Vec::new());
    let update = next(&heard, |_| true);
    assert_eq!((update.away, update.root), (Some(Gone::Project), None));
}

#[test]
fn a_report_that_is_not_in_use_does_not_look_again_by_itself() {
    let client = Client::new();
    let away = client.dir.path().join("Away");
    std::fs::rename(&client.root, &away).unwrap();
    let kept = Client {
        root: away.clone(),
        path: docs_dir(&away).join(client.path.file_name().unwrap()),
        ..client
    };
    let root = kept.dir.path().join("Client");
    let report = report_at(&kept, root.clone());
    let (mut live, heard) = live();
    live.rest(true);
    live.follow(report, Vec::new());
    next(&heard, |update| update.away == Some(Gone::Project));
    std::fs::rename(&away, &root).unwrap();
    let more_than_a_look = Duration::from_secs(6);
    assert!(heard.recv_timeout(more_than_a_look).is_err());
    live.rest(false);
    let update = next(&heard, |_| true);
    assert_eq!((update.away, update.root), (None, Some(root)));
}

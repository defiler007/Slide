// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Starting the program while it runs.

use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use egui::ViewportCommand;
use serde_json::json;
use wordcraft_doc::Document;
use wordcraft_engine::Session;

use crate::running::{Running, hand_over};
use crate::testing::Window;

fn written(path: &Path, text: &str) {
    let mut session = Session::new(Document::from_text(text));
    session.run("file.saveAs", &json!({"path": path})).unwrap();
}

fn count(window: &Window) -> usize {
    window.app.word.session.documents().len()
}

/// Starts the program once more with these files. Whether the window took them.
fn start_again(window: &mut Window, files: &[&str]) -> bool {
    let dir = window.settings.clone();
    let files: Vec<_> = files.iter().map(|file| (*file).to_owned()).collect();
    let other = std::thread::spawn(move || hand_over(&dir, &files));
    window.wait("the other program", |_| other.is_finished());
    let is_taken = other.join().unwrap();
    window.settle();
    is_taken
}

#[test]
fn one_program_has_all_reports() {
    let dir = tempfile::tempdir().unwrap();
    let [one, two] = ["Επιστολή.report.docx", "two.report.docx"].map(|name| dir.path().join(name));
    written(&one, "One");
    written(&two, "Two");
    let [one, two] = [&one, &two].map(|path| path.to_str().unwrap());
    let mut window = Window::open(&[Path::new(one)]);
    window.write("Mine: ");
    // The one that is open is only shown, with what was written there.
    assert!(start_again(&mut window, &[one]));
    assert_eq!((window.text().as_str(), count(&window)), ("Mine: One", 1));
    assert!(start_again(&mut window, &[two]));
    assert_eq!((window.text().as_str(), count(&window)), ("Two", 2));
    assert!(start_again(&mut window, &[one]));
    assert_eq!((window.text().as_str(), count(&window)), ("Mine: One", 2));
    // Without any file it is for a new one, and one new one is enough.
    for _ in 0..2 {
        assert!(start_again(&mut window, &[]));
        assert_eq!((window.text().as_str(), count(&window)), ("", 3));
    }
    // What cannot be opened is said here, as there is no other window for that.
    let gone = dir.path().join("gone.report.docx");
    assert!(start_again(&mut window, &[gone.to_str().unwrap()]));
    assert!(window.shows("gone.report.docx"));
}

#[test]
fn the_window_comes_to_the_front() {
    let mut window = Window::new();
    let other = {
        let dir = window.settings.clone();
        std::thread::spawn(move || hand_over(&dir, &[]))
    };
    let mut asked = Vec::new();
    while !other.is_finished() {
        asked.extend(window.step_window());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(other.join().unwrap());
    let shown = asked
        .iter()
        .position(|it| *it == ViewportCommand::Minimized(false));
    let front = asked.iter().position(|it| *it == ViewportCommand::Focus);
    assert!(shown.is_some() && shown < front, "{asked:?}");
}

#[test]
fn a_file_is_named_as_seen_from_the_other_folder() {
    let mut window = Window::new();
    assert!(start_again(&mut window, &["Cargo.toml.docx"]));
    let whole = std::path::absolute("Cargo.toml.docx").unwrap();
    assert!(window.shows(whole.parent().unwrap().to_str().unwrap()));
}

#[test]
fn it_starts_by_itself_if_none_takes_the_files() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let place = dir.join("running.json");
    let files = ["one.docx".to_owned()];
    let is_soon = |begin: Instant| begin.elapsed() < Duration::from_secs(10);

    // None runs, or it left something behind.
    let begin = Instant::now();
    assert!(!hand_over(dir, &files));
    std::fs::write(&place, "{\"port\": 1").unwrap();
    assert!(!hand_over(dir, &files));
    // Another program is there: silent, or with something else to say.
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let told = json!({"port": port, "token": "00"}).to_string();
    std::fs::write(&place, &told).unwrap();
    assert!(!hand_over(dir, &files));
    std::thread::spawn(move || {
        for stream in other.incoming() {
            let _ = stream.unwrap().write_all(b"HTTP/1.1 400 Bad Request\r\n");
        }
    });
    assert!(!hand_over(dir, &files));
    assert!(is_soon(begin), "{:?}", begin.elapsed());

    // One that does not know it.
    let running = Running::new(dir, || {}).unwrap().unwrap();
    assert!(running.take().is_empty());
    let right = std::fs::read_to_string(&place).unwrap();
    let mut wrong: serde_json::Value = serde_json::from_str(&right).unwrap();
    wrong["token"] = json!("00");
    std::fs::write(&place, wrong.to_string()).unwrap();
    assert!(!hand_over(dir, &files));
    assert!(running.take().is_empty());

    // Its window is busy for too long, and does not open them later as well.
    std::fs::write(&place, right).unwrap();
    let begin = Instant::now();
    assert!(!hand_over(dir, &files));
    assert!(is_soon(begin), "{:?}", begin.elapsed());
    assert!(running.take().is_empty());
}

#[test]
fn one_runs_at_a_time_and_the_next_can_follow() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let first = Running::new(dir, || {}).unwrap().unwrap();
    assert!(Running::new(dir, || {}).unwrap().is_none());
    // Files that come before there is a window wait for it, but not for one that never comes.
    let start = |name: &str| {
        let (dir, files) = (dir.to_owned(), [name.to_owned()]);
        std::thread::spawn(move || hand_over(&dir, &files))
    };
    let whole = |name: &str| {
        let path = std::path::absolute(name).unwrap();
        vec![path.to_str().unwrap().to_owned()]
    };
    let others = ["one.docx", "two.docx"].map(start);
    std::thread::sleep(Duration::from_millis(500));
    let mut taken = first.take();
    taken.sort();
    assert_eq!(taken, [whole("one.docx"), whole("two.docx")]);
    assert!(
        others
            .map(|other| other.join().unwrap())
            .iter()
            .all(|is_taken| *is_taken)
    );

    let late = start("late.docx");
    std::thread::sleep(Duration::from_millis(500));
    drop(first);
    assert!(!late.join().unwrap());
    let next = Running::new(dir, || {}).unwrap().unwrap();
    let last = start("last.docx");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(next.take(), [whole("last.docx")]);
    assert!(last.join().unwrap());
}

#[test]
fn a_window_that_closes_takes_no_more_files() {
    let mut window = Window::new();
    window.app.word.quit_requested = true;
    assert!(!start_again(&mut window, &["late.docx"]));
    assert_eq!(count(&window), 1);
}

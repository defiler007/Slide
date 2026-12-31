// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Starting the program while it runs.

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
    let [one, two] = ["Επιστολή.report.docx", "two.slidereport"].map(|name| dir.path().join(name));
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
    let gone = dir.path().join("gone.slidereport");
    assert!(start_again(&mut window, &[gone.to_str().unwrap()]));
    assert!(window.shows("gone.slidereport"));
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

/// What is left in the folder for notes.
fn notes(dir: &Path) -> Vec<String> {
    let held = std::fs::read_dir(dir.join("further-starts")).unwrap();
    held.map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn make_old(path: &Path) {
    let hour = std::time::SystemTime::now() - Duration::from_hours(1);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(hour).unwrap();
}

#[test]
fn it_starts_by_itself_if_none_takes_the_files() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let files = ["one.docx".to_owned()];
    let is_soon = |begin: Instant| begin.elapsed() < Duration::from_secs(10);

    // None runs. What was not taken does not open with the next one either. That it was taken back
    // stays to be seen, until it is old.
    let begin = Instant::now();
    assert!(!hand_over(dir, &files));
    assert!(is_soon(begin), "{:?}", begin.elapsed());
    let left = notes(dir);
    assert!(left.len() == 1 && left[0].ends_with(".decided"), "{left:?}");
    make_old(&dir.join("further-starts").join(&left[0]));

    // One that crashed left notes behind, and another one holds nothing that can be read.
    let old = dir.join("further-starts/old.new");
    std::fs::write(&old, json!({"files": ["old.docx"]}).to_string()).unwrap();
    make_old(&old);
    let running = Running::new(dir, || {}).unwrap().unwrap();
    std::fs::write(dir.join("further-starts/odd.new"), "{\"files\"").unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while notes(dir) != ["odd.refused"] && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(notes(dir), ["odd.refused"]);
    std::fs::remove_file(dir.join("further-starts/odd.refused")).unwrap();
    assert!(running.take().is_empty());

    // Its window is busy for too long, and does not open them later as well.
    let begin = Instant::now();
    assert!(!hand_over(dir, &files));
    assert!(is_soon(begin), "{:?}", begin.elapsed());
    assert!(running.take().is_empty());
    assert_eq!(notes(dir), [""; 0]);
}

/// The window takes a file at the same moment as the further start gives up waiting: one of them
/// opens it, and only one.
#[test]
fn a_file_is_opened_once_when_both_give_up_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let running = Running::new(dir, || {}).unwrap().unwrap();
    assert!(running.take().is_empty());
    for early in [0, 4, 8, 12, 16, 20] {
        let begin = Instant::now();
        let other = {
            let (dir, files) = (dir.to_owned(), ["one.docx".to_owned()]);
            std::thread::spawn(move || hand_over(&dir, &files))
        };
        std::thread::sleep(Duration::from_millis(1900));
        let around = Duration::from_millis(2000 + early);
        std::thread::sleep(around.saturating_sub(begin.elapsed()));
        let here = running.take().len();
        let there = usize::from(!other.join().unwrap());
        assert_eq!(here + there, 1, "{early} ms");
    }
    assert_eq!(notes(dir), [""; 0]);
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
    // Also on a computer that is busy.
    let take = |running: &Running, count: usize| {
        let mut taken = running.take();
        for _ in 0..200 {
            if taken.len() >= count {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            taken.extend(running.take());
        }
        taken
    };
    let others = ["one.docx", "two.docx"].map(start);
    let mut taken = take(&first, 2);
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
    assert_eq!(take(&next, 1), [whole("last.docx")]);
    assert!(last.join().unwrap());
}

#[test]
fn a_window_that_closes_takes_no_more_files() {
    let mut window = Window::new();
    window.app.word.quit_requested = true;
    assert!(!start_again(&mut window, &["late.docx"]));
    assert_eq!(count(&window), 1);
}

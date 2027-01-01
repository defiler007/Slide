// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A report that cannot be saved, or whose program is ended, is not lost.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs};

use serde_json::json;

use crate::doc_cells;
use crate::testing::{Client, SETTINGS, Window};

/// Tells the test that is run as a program of its own where its report is.
const REPORT: &str = "SLIDE_TEST_REPORT";

fn saves(window: &mut Window) -> bool {
    let done = window.app.word.run("file.save", json!({}));
    window.settle();
    done.is_ok()
}

fn names(folder: &Path) -> Vec<String> {
    let all = fs::read_dir(folder).unwrap();
    let mut all: Vec<_> = all
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

/// Tries to save while `stop` is in the way, and again once it is not.
fn is_refused_and_saved_later<T>(stop: impl FnOnce(&Path) -> T, go_on: impl FnOnce(&Path, T)) {
    let client = Client::new();
    let folder = client.report().with_file_name("Reports");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("Letter.slidereport");
    let mut window = Window::new();
    window.write("First ");
    window.save_as(&path);
    window.link("2400");
    let text = window.text();
    let cells = doc_cells::report(&window.app.word.session.doc).unwrap();
    assert!(!cells.cells.is_empty());
    let was = fs::read(&path).unwrap();
    let stopped = stop(&path);
    assert!(!saves(&mut window), "it says that it is not saved");
    assert!(window.app.word.session.dirty);
    assert_eq!(window.text(), text);
    go_on(&path, stopped);
    assert_eq!(fs::read(&path).unwrap(), was, "what was there stays");
    assert_eq!(names(&folder), ["Letter.slidereport"]);
    assert!(saves(&mut window));
    assert!(!window.app.word.session.dirty);
    let window = window.again(&[&path]);
    assert_eq!(window.text(), text);
    let read = doc_cells::report(&window.app.word.session.doc).unwrap();
    assert_eq!(read.cells.len(), cells.cells.len());
    assert_eq!(names(&folder), ["Letter.slidereport"]);
}

fn set_read_only(path: &Path, is_read_only: bool) {
    let mut rights = fs::metadata(path).unwrap().permissions();
    rights.set_readonly(is_read_only);
    fs::set_permissions(path, rights).unwrap();
}

#[test]
fn a_report_that_may_not_be_written_is_kept() {
    is_refused_and_saved_later(
        |path| set_read_only(path, true),
        |path, ()| set_read_only(path, false),
    );
}

#[test]
fn a_report_whose_folder_is_away_is_kept() {
    let away = |path: &Path| path.parent().unwrap().with_file_name("Away");
    is_refused_and_saved_later(
        |path| fs::rename(path.parent().unwrap(), away(path)).unwrap(),
        |path, ()| fs::rename(away(path), path.parent().unwrap()).unwrap(),
    );
}

#[cfg(windows)]
#[test]
fn a_report_that_another_program_holds_is_kept() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let hold = |path: &Path| {
        let mut held = fs::OpenOptions::new();
        held.read(true).share_mode(0).open(path).unwrap()
    };
    is_refused_and_saved_later(hold, |_, held| drop(held));
}

/// Whether a whole copy of a report is there.
fn has_copy(recovery: &Path) -> bool {
    let folders = fs::read_dir(recovery).into_iter().flatten().flatten();
    let mut files = folders.flat_map(|folder| fs::read_dir(folder.path()).into_iter().flatten());
    files.any(|file| {
        let name = file.unwrap().file_name();
        name.to_string_lossy().starts_with("snapshot-")
    })
}

/// The program that the next test ends: it types, and says when a copy of it is kept.
#[test]
fn a_program_that_is_ended() {
    let Some(path) = env::var_os(REPORT).map(PathBuf::from) else {
        return;
    };
    let mut window = Window::new();
    // One with a file is saved by itself after a moment, and one without is copied.
    window.write("Saved");
    window.save_as(&path);
    window.write(" and typed");
    let until = Instant::now() + Duration::from_secs(25);
    while window.app.word.session.dirty {
        assert!(Instant::now() < until, "it is not saved by itself");
        std::thread::sleep(Duration::from_millis(20));
        window.step(Vec::new());
    }
    window.run("file.new", json!({}));
    window.write("Never saved");
    let recovery = window.settings.join("recovery");
    let until = Instant::now() + Duration::from_secs(25);
    while !has_copy(&recovery) {
        let why = window.app.word.session.recovery_error();
        assert!(Instant::now() < until, "no copy is kept: {why:?}");
        std::thread::sleep(Duration::from_millis(20));
        window.step(Vec::new());
    }
    fs::write(path.with_extension("ready"), "").unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

fn copy_all(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_all(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

#[test]
fn what_was_typed_is_offered_after_the_program_was_ended() {
    let dir = tempfile::tempdir().unwrap();
    let (path, settings) = (
        dir.path().join("Letter.slidereport"),
        dir.path().join("set"),
    );
    fs::create_dir(&settings).unwrap();
    let mut program = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::kept::a_program_that_is_ended",
            "--nocapture",
        ])
        .env(REPORT, &path)
        .env(SETTINGS, &settings)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let ready = path.with_extension("ready");
    let until = Instant::now() + Duration::from_secs(50);
    while !ready.exists() && Instant::now() < until && program.try_wait().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(20));
    }
    program.kill().unwrap();
    program.wait().unwrap();
    let mut said = String::new();
    program
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(ready.exists(), "{said}");

    let mut window = Window::new().again_after(&[], |mine| copy_all(&settings, mine));
    window.wait("what can be recovered", |window| {
        window.app.word.session.recovery_ready()
    });
    window.settle();
    assert!(window.shows("Recover documents"));
    let copies = window.app.word.session.recovery_documents();
    assert_eq!(copies.len(), 1);
    window.run("file.recover", json!({"restore": copies[0].id}));
    window.wait("the copy", |window| window.text() == "Never saved");
    assert!(window.app.word.session.dirty, "it has no file yet");
    let window = window.again(&[&path]);
    assert_eq!(window.text(), "Saved and typed");
}

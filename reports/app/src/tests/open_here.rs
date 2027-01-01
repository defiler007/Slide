// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Opening a document from the File page, which goes in the place of the one that is there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::{Picked, ScriptedFiles};
use egui::Key;
use serde_json::json;
use wordcraft_doc::Document;
use wordcraft_engine::Session;

use crate::testing::Window;

const QUESTION: &str = "Don't Save";

fn written(dir: &Path, name: &str, text: &str, password: Option<&str>) -> PathBuf {
    let path = dir.join(name);
    let mut session = Session::new(Document::from_text(text));
    let params = json!({"path": path, "password": password});
    session.run("file.saveAs", &params).unwrap();
    path
}

/// How many documents are open, and how many windows they have.
fn count(window: &Window) -> (usize, usize) {
    let word = &window.app.word;
    (word.session.documents().len(), word.window_count())
}

/// Chooses a file with File › Open.
fn open(window: &mut Window, path: &Path) {
    let picked = Picked::Paths(vec![path.to_owned()]);
    window.answer_files(Arc::new(ScriptedFiles::answering([picked])));
    window.run("file.open", json!({}));
}

fn text_in(path: &Path) -> String {
    let mut session = Session::new(Document::new());
    session.run("file.open", &json!({"path": path})).unwrap();
    session.doc.shown_text(wordcraft_doc::StoryRef::Body)
}

#[test]
fn a_document_opens_in_the_window_that_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let one = written(dir.path(), "one.slidereport", "One", None);
    let two = written(dir.path(), "two.slidereport", "Two", None);
    let mut window = Window::open(&[&one]);
    open(&mut window, &two);
    assert_eq!((window.text().as_str(), count(&window)), ("Two", (1, 1)));
    // From the recent files too.
    window.app.word.ui.backstage = true;
    window.app.word.ui.backstage_page = "open".into();
    window.settle();
    window.click_text("one.slidereport");
    assert_eq!((window.text().as_str(), count(&window)), ("One", (1, 1)));
    assert!(!window.app.word.ui.backstage);
    window.write("Back to ");
    assert_eq!(window.text(), "Back to One");
}

#[test]
fn what_is_not_saved_is_asked_about_first() {
    let dir = tempfile::tempdir().unwrap();
    let one = written(dir.path(), "one.slidereport", "One", None);
    let two = written(dir.path(), "two.slidereport", "Two", None);
    let mut window = Window::open(&[&one]);
    window.write("Mine: ");
    open(&mut window, &two);
    assert!(window.has(QUESTION));
    window.press(Key::Escape);
    assert!(!window.has_dialog());
    let here = |window: &Window| (window.text(), count(window));
    assert_eq!(here(&window), ("Mine: One".to_owned(), (1, 1)));
    open(&mut window, &two);
    window.click("Save");
    assert_eq!(here(&window), ("Two".to_owned(), (1, 1)));
    assert_eq!(text_in(&one), "Mine: One");
    window.write("Not ");
    open(&mut window, &one);
    window.click(QUESTION);
    assert_eq!(here(&window), ("Mine: One".to_owned(), (1, 1)));
    assert_eq!(text_in(&two), "Two");
}

#[test]
fn a_file_that_does_not_open_leaves_the_document_there() {
    let dir = tempfile::tempdir().unwrap();
    let one = written(dir.path(), "one.slidereport", "One", None);
    let secret = written(dir.path(), "secret.slidereport", "Secret", Some("abc"));
    let bad = dir.path().join("bad.slidereport");
    std::fs::write(&bad, b"PK\x03\x04 and nothing of a report").unwrap();
    let mut window = Window::open(&[&one]);
    window.write("Mine: ");
    open(&mut window, &bad);
    window.click(QUESTION);
    let here = |window: &Window| (window.text(), count(window));
    let before = ("Mine: One".to_owned(), (1, 1));
    assert_eq!(here(&window), before);
    assert!(window.app.word.session.dirty);
    // One with a password asks for it, and only then takes the place.
    open(&mut window, &secret);
    window.click(QUESTION);
    assert_eq!(here(&window), before);
    window.press(Key::Escape);
    assert!(!window.has_dialog());
    assert_eq!(here(&window), before);
    open(&mut window, &secret);
    window.click(QUESTION);
    window.write("abc");
    window.press(Key::Enter);
    assert_eq!(here(&window), ("Secret".to_owned(), (1, 1)));
}

#[test]
fn what_is_open_already_only_comes_to_the_front() {
    let dir = tempfile::tempdir().unwrap();
    let one = written(dir.path(), "one.slidereport", "One", None);
    let two = written(dir.path(), "two.slidereport", "Two", None);
    let mut window = Window::open(&[&one, &two]);
    window.write("Mine: ");
    assert_eq!(count(&window), (2, 2));
    open(&mut window, &one);
    assert!(!window.has_dialog());
    assert_eq!((window.text().as_str(), count(&window)), ("One", (2, 2)));
    // The same one again changes nothing.
    open(&mut window, &one);
    assert_eq!((window.text().as_str(), count(&window)), ("One", (2, 2)));
}

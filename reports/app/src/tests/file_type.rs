// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reports as files of their own type, `.slidereport`, which are Word documents inside.

use std::path::Path;
use std::sync::Arc;

use craft::host::{Picked, ScriptedFiles};
use serde_json::{Value, json};

use crate::testing::Window;

fn run(window: &mut Window, command: &str, params: Value) -> Result<Value, String> {
    let done = window.app.word.run(command, params);
    window.settle();
    done
}

/// Where the document is and whether all of it is there.
fn is_saved_at(window: &Window, path: &Path) -> bool {
    let session = &window.app.word.session;
    session.path.as_deref() == Some(path) && !session.dirty
}

fn opened_text(path: &Path) -> String {
    Window::open(&[path]).text()
}

#[test]
fn a_new_document_is_saved_as_a_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Επιστολή.SlideReport");
    for command in ["file.save", "file.saveAs"] {
        let _ = std::fs::remove_file(&path);
        let mut window = Window::new();
        window.write("One");
        run(&mut window, command, json!({"path": path})).unwrap();
        assert!(is_saved_at(&window, &path), "{command}");
        assert!(window.app.word.autosaves(), "AutoSave covers it");
        window.write(" two");
        assert!(window.app.word.session.dirty);
        run(&mut window, "file.save", json!({"ifUnchanged": true})).unwrap();
        assert!(is_saved_at(&window, &path));
        drop(window);
        assert!(std::fs::read(&path).unwrap().starts_with(b"PK"));
        assert_eq!(opened_text(&path), "One two");
    }
}

#[test]
fn an_older_report_goes_on_and_can_become_one() {
    let dir = tempfile::tempdir().unwrap();
    let [old, new, copy] = [
        "Letter.report.docx",
        "Letter.slidereport",
        "Copy.slidereport",
    ]
    .map(|name| dir.path().join(name));
    let mut window = Window::new();
    window.write("One");
    window.save_as(&old);
    let mut window = window.again(&[&old]);
    window.write("Two ");
    run(&mut window, "file.save", json!({})).unwrap();
    assert!(is_saved_at(&window, &old));
    window.write("three ");
    // A copy leaves the document where it was.
    let params = json!({"path": copy, "copy": true});
    run(&mut window, "file.save", params).unwrap();
    assert_eq!(window.app.word.session.path.as_deref(), Some(&*old));
    assert!(window.app.word.session.dirty);
    window.save_as(&new);
    assert!(is_saved_at(&window, &new));
    drop(window);
    assert_eq!(opened_text(&old), "Two One");
    for path in [&copy, &new] {
        assert_eq!(opened_text(path), "Two three One");
    }
}

#[test]
fn a_save_that_fails_leaves_the_report_at_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    let nowhere = dir.path().join("gone").join("Letter.slidereport");
    let mut window = Window::new();
    window.write("One");
    assert!(run(&mut window, "file.save", json!({"path": nowhere})).is_err());
    assert_eq!(window.app.word.session.path, None);
    window.save_as(&path);
    window.write(" two");
    assert!(run(&mut window, "file.save", json!({"path": nowhere})).is_err());
    assert_eq!(window.app.word.session.path.as_ref(), Some(&path));
    assert!(window.app.word.session.dirty);
    // Nor is it taken for changed by another program.
    run(&mut window, "file.save", json!({})).unwrap();
    assert!(is_saved_at(&window, &path));
    drop(window);
    assert_eq!(opened_text(&path), "One two");
}

/// The questions for a file offer the type of a report first, for a new document.
#[test]
fn the_dialogs_offer_reports() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    let mut window = Window::new();
    window.write("Letter");
    let files = Arc::new(ScriptedFiles::answering([
        Picked::Saved {
            path: path.clone(),
            file_type: Some(0),
        },
        Picked::Cancelled,
        Picked::Cancelled,
    ]));
    window.answer_files(Arc::clone(&files));
    run(&mut window, "file.save", json!({})).unwrap();
    assert!(is_saved_at(&window, &path));
    run(&mut window, "file.saveAs", json!({})).unwrap();
    run(&mut window, "file.open", json!({})).unwrap();
    let asked = files.requests();
    assert_eq!(asked.len(), 3);
    for request in &asked[..2] {
        assert_eq!(request.file_name.as_deref(), Some("Letter.slidereport"));
        let first = &request.filters[0];
        assert_eq!(first.extensions, ["slidereport"]);
        assert_eq!(first.name, "Slide Report (*.slidereport)");
        let word = |filter: &&craft::host::FileFilter| filter.extensions == ["docx"];
        assert_eq!(request.filters.iter().filter(word).count(), 1);
    }
    let documents = &asked[2].filters[0].extensions;
    assert!(
        ["slidereport", "docx"]
            .iter()
            .all(|ext| documents.iter().any(|held| held == ext))
    );
}

#[test]
fn a_report_can_have_a_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    let mut window = Window::new();
    window.write("One");
    let secret = json!({"path": path, "password": "abc"});
    run(&mut window, "file.saveAs", secret).unwrap();
    assert!(is_saved_at(&window, &path));
    assert!(!std::fs::read(&path).unwrap().starts_with(b"PK"));
    let mut window = window.again(&[]);
    assert!(
        run(
            &mut window,
            "file.open",
            json!({"path": path, "password": "ab"})
        )
        .is_err()
    );
    run(
        &mut window,
        "file.open",
        json!({"path": path, "password": "abc"}),
    )
    .unwrap();
    assert_eq!(window.text(), "One");
}

/// Its copies are what the report shows, and it stays where it is.
#[test]
fn a_report_is_exported_as_a_word_document() {
    let dir = tempfile::tempdir().unwrap();
    let [path, word] = ["Letter.slidereport", "Letter.docx"].map(|name| dir.path().join(name));
    let mut window = Window::new();
    window.write("One");
    window.save_as(&path);
    let params = json!({"path": word, "copy": true});
    run(&mut window, "file.save", params).unwrap();
    assert!(is_saved_at(&window, &path));
    drop(window);
    assert_eq!(opened_text(&word), "One");
}

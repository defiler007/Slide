// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Saving over a file that another program wrote meanwhile.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use craft::host::{Picked, ScriptedFiles};
use craft::ui::dialog::HostedUnsavedChangesDialog;
use egui::Key;
use serde_json::json;
use wordcraft_doc::{Document, StoryRef};
use wordcraft_engine::Session;

use crate::testing::Window;

const QUESTION: &str = "was changed by another program";

/// Writes another text there, as another program does.
fn write_behind(path: &Path, text: &str) {
    let mut other = Session::new(Document::from_text(text));
    other.run("file.saveAs", &json!({"path": path})).unwrap();
}

fn text_in(path: &Path) -> String {
    let mut other = Session::new(Document::new());
    other.run("file.open", &json!({"path": path})).unwrap();
    other.doc.shown_text(StoryRef::Body)
}

/// Saves as with the keys, which may be refused.
fn save(window: &mut Window) -> Result<(), String> {
    let done = window.app.word.run("file.save", json!({}));
    window.settle();
    done.map(|_| ())
}

fn asks_to_save(window: &mut Window) -> bool {
    let dialogs = window.app.word.dialog_host_mut();
    dialogs.is_open::<HostedUnsavedChangesDialog>()
}

/// A window with a report that has changes of its own and was written by another program too.
fn both_changed(path: &Path) -> Window {
    let mut window = Window::new();
    window.write("Mine");
    window.save_as(path);
    write_behind(path, "Written by another");
    window.write(" and more");
    window
}

#[test]
fn saving_over_what_another_program_wrote_asks_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    let mut window = both_changed(&path);
    assert!(save(&mut window).is_err());
    assert_eq!(text_in(&path), "Written by another");
    assert!(window.shows(QUESTION) && window.shows("Letter.slidereport"));
    window.click("Cancel");
    assert!(!window.has_dialog());
    assert_eq!(text_in(&path), "Written by another");
    assert!(window.app.word.session.dirty, "it is still to be saved");

    // It asks again, and Escape is no answer either.
    assert!(save(&mut window).is_err());
    window.press(Key::Escape);
    assert_eq!(text_in(&path), "Written by another");
    assert!(save(&mut window).is_err());
    window.click("Overwrite");
    assert!(!window.has_dialog());
    assert_eq!(text_in(&path), "Mine and more");
    assert!(!window.app.word.session.dirty);

    // Its own saves are none of another program.
    window.write(".");
    save(&mut window).unwrap();
    assert!(!window.has_dialog());
    assert_eq!(text_in(&path), "Mine and more.");
}

#[test]
fn a_report_that_was_opened_is_asked_about_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    write_behind(&path, "First");
    let mut window = Window::open(&[&path]);
    window.write("Mine ");
    write_behind(&path, "Written by another");
    assert!(save(&mut window).is_err());
    assert!(window.shows(QUESTION));
    window.press(Key::Escape);
    // One that is no longer there has nothing to lose.
    std::fs::remove_file(&path).unwrap();
    save(&mut window).unwrap();
    assert_eq!(text_in(&path), "Mine First");
}

#[test]
fn closing_with_save_asks_as_well() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    let mut window = both_changed(&path);
    assert!(!window.may_close());
    window.settle();
    window.click("Save");
    assert!(window.shows(QUESTION));
    assert_eq!(text_in(&path), "Written by another");
    // Then it asks once more what to do with the changes.
    window.click("Cancel");
    assert!(asks_to_save(&mut window) && !window.app.word.quit_requested);
    window.click("Save");
    window.click("Overwrite");
    assert!(!window.has_dialog());
    assert_eq!(text_in(&path), "Mine and more");
    assert!(window.app.word.quit_requested, "it goes on with closing");
}

#[test]
fn saving_as_another_file_leaves_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    let copy = dir.path().join("Copy.slidereport");
    for is_closing in [false, true] {
        let _ = std::fs::remove_file(&copy);
        let mut window = both_changed(&path);
        let files = Arc::new(ScriptedFiles::answering([Picked::Saved {
            path: copy.clone(),
            file_type: None,
        }]));
        window.answer_files(Arc::clone(&files));
        if is_closing {
            assert!(!window.may_close());
            window.settle();
            window.click("Save");
        } else {
            assert!(save(&mut window).is_err());
        }
        // Enter is the answer that loses nothing.
        window.press(Key::Enter);
        assert_eq!(files.requests().len(), 1);
        assert!(!window.has_dialog() && !window.app.word.quit_requested);
        assert_eq!(text_in(&path), "Written by another");
        assert_eq!(text_in(&copy), "Mine and more");
        assert_eq!(window.app.word.session.path.as_ref(), Some(&copy));
    }
}

/// Writes another text there as Word does: in a file beside it, which takes its place.
fn write_as_word(path: &Path, text: &str) {
    let beside = path.with_file_name("~WRD0001.docx");
    write_behind(&beside, text);
    std::fs::rename(&beside, path).unwrap();
}

/// Each way to save the document in use.
const WAYS: [&str; 4] = ["keys", "quick access", "file page", "closing"];

fn save_by(window: &mut Window, way: &str) {
    match way {
        "keys" => window.press_with(Key::S, egui::Modifiers::COMMAND),
        "quick access" => window.click("Save"),
        "file page" => {
            window.click("File");
            window.click("Save");
        }
        _ => {
            assert!(!window.may_close());
            window.settle();
            window.click("Save");
        }
    }
    window.settle();
}

/// How the document in use came from its file.
#[derive(Clone, Copy, Debug)]
enum From {
    /// It was saved there.
    Save,
    /// The program was started with it.
    Start,
    /// It took the place of a document that was open.
    Here,
    /// It has a window beside that of another document.
    Beside,
}

fn open_from(from: From, path: &Path) -> Window {
    if let From::Save = from {
        let mut window = Window::new();
        window.write("First");
        window.save_as(path);
        return window;
    }
    write_as_word(path, "First");
    if let From::Start = from {
        return Window::open(&[path]);
    }
    let mut window = Window::new();
    window.write("Other");
    window.save_as(&path.with_file_name("Other.slidereport"));
    let path = path.to_str().unwrap();
    let opened = match from {
        From::Here => window.app.word.open_here(path, None).map(|_| ()),
        _ => window.app.word.open_from_platform(path, None).map(|_| ()),
    };
    opened.unwrap();
    window.settle();
    window
}

#[test]
fn a_report_without_cells_is_asked_about_by_each_way_to_save() {
    for name in ["Letter.slidereport", "Letter.docx"] {
        for from in [From::Save, From::Start, From::Here, From::Beside] {
            for way in WAYS {
                let what = format!("{name} {from:?} {way}");
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join(name);
                let mut window = open_from(from, &path);
                write_as_word(&path, "Written by Word");
                window.write("Mine ");
                save_by(&mut window, way);
                assert_eq!(text_in(&path), "Written by Word", "{what}");
                assert!(window.shows(QUESTION), "{what}");
                window.click("Overwrite");
                assert!(!window.has_dialog(), "{what}");
                assert!(text_in(&path).contains("Mine"), "{what}");
                assert!(!window.app.word.ui.backstage, "{what}");
            }
        }
    }
}

#[test]
fn saving_by_itself_does_not_write_over_what_word_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Letter.slidereport");
    let mut window = open_from(From::Save, &path);
    assert!(window.app.word.autosaves());
    write_as_word(&path, "Written by Word");
    window.write(" Mine");
    let until = Instant::now() + Duration::from_secs(20);
    while window.app.word.autosaves() {
        assert!(Instant::now() < until, "it gives up");
        std::thread::sleep(Duration::from_millis(100));
        window.step(Vec::new());
    }
    assert_eq!(text_in(&path), "Written by Word");
    save_by(&mut window, "keys");
    assert!(window.shows(QUESTION));
    window.click("Cancel");
    assert_eq!(text_in(&path), "Written by Word");
}

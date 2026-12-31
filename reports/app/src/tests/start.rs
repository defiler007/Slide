// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Starting with and without files, and what the next start finds.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::Key;
use reports_cells::{Kind, Report};
use serde_json::json;

use crate::doc_cells::RECORD;
use crate::testing::{Client, Window};
use crate::{commands, doc_cells, files, settings_dir};

/// What "New" in Slide makes.
const BLANK: &[u8] = include_bytes!("../../../../crates/app/assets/blank.report.docx");

const LONG_NAME: &str = "Επιστολή προς τη διοίκηση.report.docx";

fn held(window: &Window) -> Report {
    doc_cells::report(&window.app.word.session.doc).unwrap()
}

fn is_unsaved(window: &Window) -> bool {
    window.app.word.session.dirty
}

/// How many documents are open.
fn count(window: &Window) -> usize {
    window.app.word.session.documents().len()
}

/// A report with this text, saved by the program.
fn written(path: &Path, text: &str) {
    let mut window = Window::new();
    window.write(text);
    window.save_as(path);
}

#[test]
fn it_starts_with_an_empty_report_and_its_own_tab() {
    let mut window = Window::new();
    assert_eq!((window.text().as_str(), count(&window)), ("", 1));
    assert!(!is_unsaved(&window), "there is nothing to save yet");
    assert!(window.has("Slide") && !window.has("Help"));
    window.click("Slide");
    for button in ["No project yet", "Insert Slide Cell"] {
        assert!(window.has(button), "{button}");
    }
    window.click("Insert Slide Cell");
    assert!(window.has_dialog(), "the button does what it says");
    assert!(window.shows("No project"));
    window.press(Key::Escape);
    window.click("About Slide Reports");
    assert!(window.shows("Documents that show what is in Slide's checklists."));
    window.press(Key::Escape);
    assert!(!window.has_dialog());
}

#[test]
fn a_file_named_at_the_start_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(LONG_NAME);
    written(&path, "Dear Sirs");
    let window = Window::open(&[&path]);
    assert_eq!(window.text(), "Dear Sirs");
    assert_eq!(window.app.word.session.path.as_ref(), Some(&path));
    assert_eq!(count(&window), 1, "the empty one gave way to it");
    assert!(!is_unsaved(&window));
}

#[test]
fn many_files_are_all_opened_and_one_twice_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let [one, two] = ["one", "two"].map(|name| {
        let path = dir.path().join(format!("{name}.slidereport"));
        written(&path, name);
        path
    });
    let window = Window::open(&[&one, &two, &one]);
    let mut open: Vec<_> = window.app.word.session.documents();
    open.sort_by_key(|document| document.path.clone());
    let open: Vec<_> = open.into_iter().filter_map(|held| held.path).collect();
    assert_eq!(open, [one, two]);
}

#[test]
fn a_file_that_is_not_there_is_said_and_does_not_stop_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good.slidereport");
    written(&good, "Good");
    let missing = dir.path().join("missing.slidereport");
    let window = Window::open(&[&missing, &good]);
    assert_eq!(window.text(), "Good");
    assert!(!missing.exists());

    let mut window = window.again(&[&missing]);
    assert_eq!((window.text().as_str(), count(&window)), ("", 1));
    assert!(window.shows("missing.slidereport"));
    assert!(!missing.exists(), "nothing is made in its place");
}

#[test]
fn a_damaged_file_is_said_and_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("damaged.slidereport");
    written(&path, "All of it");
    let whole = std::fs::read(&path).unwrap();
    // Cut off, as after a copy that broke, and things that are no document at all.
    let cut = &whole[..whole.len() / 2];
    for bytes in [cut, b"PK\x03\x04", &[0; 5000]] {
        std::fs::write(&path, bytes).unwrap();
        let mut window = Window::open(&[&path]);
        let length = bytes.len();
        assert!(window.app.word.session.path.is_none(), "{length} bytes");
        assert!(window.shows("damaged.slidereport"), "{length} bytes");
        assert_eq!(window.text(), "");
        drop(window);
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{length} bytes");
    }
}

#[test]
fn a_folder_is_no_report() {
    let dir = tempfile::tempdir().unwrap();
    let window = Window::open(&[dir.path()]);
    assert_eq!((window.text().as_str(), count(&window)), ("", 1));
    assert!(window.app.word.session.path.is_none());
}

#[test]
fn a_report_from_slide_is_linked_to_the_project_that_it_is_in() {
    let client = Client::new();
    std::fs::write(client.report(), BLANK).unwrap();
    let mut window = Window::open(&[&client.report()]);
    assert_eq!(window.text(), "");
    assert_eq!(held(&window), Report::default());
    // The project is found without asking where it is.
    window.ask("slide.insert");
    window.pick("2400");
    window.click("Insert");
    assert_eq!(window.text(), "2400");
    window.run("file.save", json!({}));
    assert!(!is_unsaved(&window));

    // What changed while the report was closed is there when it opens, and is nothing to save.
    client.write("B1", "3000");
    let mut window = window.again(&[&client.report()]);
    window.wait("the new value", |window| window.text() == "3000");
    assert!(!is_unsaved(&window));
    assert_eq!(held(&window).project.unwrap().name, "Client");
    window.click("Slide");
    assert!(window.has("Client"), "the tab names the project");
}

#[test]
fn cells_that_cannot_be_read_are_said_and_kept_as_they_are() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.ask("slide.insert");
    window.pick("2400");
    window.click("Insert");
    let doc = &mut window.app.word.session.doc;
    assert!(doc.custom_prop(RECORD).is_some());
    doc.set_custom_prop(RECORD, "{\"cells\": [");
    window.run("text.insert", json!({"text": "."}));
    window.save_as(&client.report());
    let mut window = window.again(&[&client.report()]);
    assert_eq!(window.text(), "2400.", "what was shown last");
    assert!(window.shows("The Slide cells of this report cannot be read"));
    let done = window.app.word.run("slide.insert", json!({}));
    assert!(done.is_ok());
    window.settle();
    assert!(!window.has_dialog(), "a new cell would write over them");
    window.write("More ");
    window.run("file.save", json!({}));
    let window = window.again(&[&client.report()]);
    let doc = &window.app.word.session.doc;
    assert_eq!(doc.custom_prop(RECORD), Some("{\"cells\": ["));
}

#[test]
fn what_was_chosen_is_there_at_the_next_start() {
    let mut window = Window::new();
    window.app.word.session.author = "Μαρία".into();
    // Who shows WordCraft's own tab again keeps it.
    let ribbon = &mut window.app.word.session.ribbon;
    ribbon.set_hidden("Help", false).unwrap();
    window.settle();
    let window = window.again(&[]);
    assert!(window.settings.join("config.toml").is_file());
    let mut window = window.again(&[]);
    assert_eq!(window.app.word.session.author, "Μαρία");
    assert!(window.has("Help") && window.has("Slide"));
    let tabs = window.app.word.session.ribbon.tabs().into_owned();
    let own = tabs.iter().filter(|tab| tab.name == "Slide");
    assert_eq!(own.count(), 1);
}

#[test]
fn damaged_settings_do_not_stop_the_start() {
    let mut window = Window::new();
    window.app.word.session.author = "Maria".into();
    window.settle();
    let mut window = window.again_after(&[], |folder| {
        for name in ["config.toml", craft::window::restore::FILE_NAME] {
            std::fs::write(folder.join(name), "[\"").unwrap();
        }
    });
    assert!(window.has("Slide"));
    assert_ne!(window.app.word.session.author, "Maria");
    window.app.word.session.author = "New".into();
    window.settle();
    let window = window.again(&[]);
    assert_eq!(window.app.word.session.author, "New");
}

#[test]
fn the_name_of_wordcraft_goes_with_its_tab_put_back() {
    let mut window = Window::new();
    // As its options do.
    window.app.word.session.ribbon = wordcraft_engine::RibbonLayout::default();
    window.settle();
    assert!(window.has("Slide") && !window.has("Help"));
}

#[test]
fn a_dropped_report_is_opened() {
    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("it is opened by its path".into())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dropped.slidereport");
    written(&path, "Dropped");
    let mut window = Window::new();
    let mut raw = egui::RawInput {
        dropped_files: vec![Arc::new(Dropped(path.clone()))],
        ..egui::RawInput::default()
    };
    window.step_with(Vec::new(), &mut raw);
    window.wait("the file", |window| window.text() == "Dropped");
    assert_eq!(window.app.word.session.path, Some(path));
}

#[test]
fn unsaved_work_holds_the_window_open() {
    let mut window = Window::new();
    assert!(window.may_close());
    window.write("Not saved yet");
    assert!(!window.may_close());
    window.settle();
    assert!(window.has_dialog(), "it asks what to do");
    window.press(Key::Escape);
    assert_eq!(window.text(), "Not saved yet");
}

#[test]
fn the_settings_are_in_a_folder_of_their_own() {
    let dir = |held: &[(&str, &str)]| {
        let held = held.to_vec();
        settings_dir(move |name| {
            let found = held.iter().find(|(key, _)| *key == name)?;
            Some(OsString::from(found.1))
        })
    };
    let system = if cfg!(windows) {
        "APPDATA"
    } else {
        "XDG_CONFIG_HOME"
    };
    let own = dir(&[(system, "base")]).unwrap();
    assert_eq!(own, Path::new("base").join("Slide Reports"));
    assert!(!own.to_string_lossy().contains("WordCraft"));
    let named = dir(&[(system, "base"), ("SLIDE_REPORTS_DIR", "named")]);
    assert_eq!(named, Some("named".into()));
    // A variable of WordCraft is not for this program.
    let other = dir(&[(system, "base"), ("WORDCRAFT_PROFILE_DIR", "other")]);
    assert_eq!(other, Some(own));
    assert_eq!(dir(&[]), None);
}

#[test]
fn names_on_the_command_line_are_taken_as_they_are() {
    let args = ["slide-reports.exe", "a b.docx", "Επιστολή.docx", "-x"];
    let args = args.map(OsString::from);
    assert_eq!(files(args.into_iter()), ["a b.docx", "Επιστολή.docx", "-x"]);
    assert!(files(std::iter::empty()).is_empty());
}

/// Windows lets names have halves of letters, which are no text.
#[cfg(windows)]
#[test]
fn a_name_that_is_no_text_does_not_stop_the_start() {
    use std::os::windows::ffi::OsStringExt as _;
    let bad = OsString::from_wide(&[0x41, 0xD800, 0x42]);
    let args = [OsString::from("slide-reports.exe"), bad, "good.docx".into()];
    assert_eq!(files(args.into_iter()), ["A\u{FFFD}B", "good.docx"]);
}

#[test]
fn a_formula_is_worked_out_without_any_project() {
    let mut window = Window::new();
    window.ask("slide.insert");
    window.click_field(0);
    window.write_over("1,5*2");
    window.click("Insert");
    assert_eq!(window.text(), "3");
    let report = held(&window);
    assert!(report.project.is_none());
    assert!(matches!(report.cells[0].kind, Kind::Formula { .. }));
    assert!(commands::asked().is_empty());
}

#[test]
fn a_report_from_slide_has_the_paper_that_is_used_here() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["One", "Two"].map(|name| dir.path().join(format!("{name}.slidereport")));
    for file in &files {
        std::fs::write(file, BLANK).unwrap();
    }
    let paper = |window: &Window| {
        let section = &window.app.word.session.doc.last_section;
        (section.page_w, section.page_h)
    };
    let a4 = paper(&Window::new());
    let mut window = Window::open(&[&files[0], &files[1]]);
    assert_eq!(paper(&window), a4);
    assert!(!is_unsaved(&window));

    // What someone chose stays, also with nothing in the report yet.
    let letter = (612., 792.);
    let size = json!({"width": letter.0, "height": letter.1});
    window.run("layout.size", size);
    window.run("file.save", json!({}));
    let window = window.again(&[&files[1]]);
    assert_eq!(paper(&window), letter);
    let window = window.again(&[&files[0]]);
    assert_eq!(paper(&window), a4);
}

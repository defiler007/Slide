// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The windows for a cell, used in no sensible order, while people work in the project. What they
//! say that a cell shows is in the text after it. To cancel one, or to open one and choose nothing,
//! changes nothing.
//!
//! With `SLIDE_RANDOM_RUNS=100` many more are tried, and `SLIDE_RANDOM_FIRST=7` begins with another.

use std::time::Duration;

use arke_project::{TableEdit, edit_table, save_project_tag};
use egui::{Key, Modifiers};
use reports_cells::{Cell, Held, Report};

use crate::dialogs::{InsertDialog, PropertiesDialog};
use crate::doc_cells;
use crate::testing::{Client, Window, me};

const INSERT: &str = "slide.insert";
const EDIT: &str = "slide.edit";
const PROPERTIES: &str = "slide.properties";

/// Numbers that look like chance and are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % limit
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }
}

/// Parts of formulas, which make sense only now and then.
#[rustfmt::skip]
const PARTS: [&str; 21] = [
    "=", "1", "R1", "R2", "+", "*2", "(", ")", ";", "2,5", "\"Ω\"", "%", "!", "'", ":", "LOA!B1",
    "cash", " ", "SUMTAG(\"Cash\")", "31/12/2026", "-",
];

#[rustfmt::skip]
const WHOLE: [&str; 14] = [
    "=1+1", "=R1", "=R1*2", "=R2&\"x\"", "=SUM(R1:R2)", "0", "12%", "Text", "=IF(R1>5;R1;\"Ω\")",
    "=1/0", "=ANSWER", "=SUMTAG(\"Cash\")", "=COUNTTAG(\"Loans \"\"B\"\"\")", "=1000,5",
];

#[rustfmt::skip]
const KEYS: [Key; 17] = [
    Key::Tab, Key::Enter, Key::Space, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight,
    Key::Home, Key::End, Key::PageDown, Key::PageUp, Key::Backspace, Key::Delete, Key::F2,
    Key::Escape, Key::Z, Key::A,
];

fn held(window: &Window) -> Report {
    doc_cells::report(&window.app.word.session.doc).unwrap()
}

/// The same without what its cells show, which comes from the project at any time, and without how
/// numbers are written, which is noted when it is saved.
fn without_values(mut report: Report) -> Report {
    for cell in &mut report.cells {
        cell.last = Held::default();
    }
    report.numbers = None;
    report
}

/// The cell of the open window, and what it says that this shows.
fn said(window: &mut Window) -> Option<(String, String)> {
    let host = window.app.word.dialog_host_mut();
    if let Some(dialog) = host.get_mut::<InsertDialog>() {
        return dialog.says();
    }
    host.get_mut::<PropertiesDialog>()?.says()
}

/// Opens a window, if there is a cell for it, and one that is not locked to edit it.
fn open(window: &mut Window, command: &str) -> bool {
    let is_there = window.app.word.run(command, serde_json::json!({})).is_ok();
    window.settle();
    let at = doc_cells::at_caret(&window.app.word.session);
    let is_locked = at.is_some_and(|id| held(window).cell(&id).is_some_and(|cell| cell.locked));
    let opens = is_there && !(is_locked && command == EDIT);
    assert_eq!(window.has_dialog(), opens, "{command}, locked: {is_locked}");
    opens
}

/// Does something in the window that is open, and says what.
fn act(window: &mut Window, dice: &mut Dice) -> String {
    match dice.below(10) {
        0..=4 => {
            let mut names = window.controls();
            // Without what closes it, and what asks the system for a folder.
            names.retain(|name| {
                let closes = ["", "Cancel", "Insert", "Change"].contains(&name.as_str());
                !closes && !name.starts_with("Choose project")
            });
            let name = names.swap_remove(dice.below(names.len()));
            window.click(&name);
            format!("click {name}")
        }
        5..=6 => {
            let text = dice.of(&PARTS);
            window.write(text);
            format!("write {text}")
        }
        7 if window.has("Formula") || window.has("Compare with") => {
            let text = dice.of(&WHOLE);
            window.click_field(0);
            window.write_over(text);
            format!("write only {text}")
        }
        _ => {
            let mut key = dice.of(&KEYS);
            if key == Key::Escape && !dice.one_in(4) {
                key = Key::Tab;
            }
            let held = match key {
                Key::Z | Key::A => Modifiers::COMMAND,
                _ if dice.one_in(3) => Modifiers::SHIFT,
                _ => Modifiers::NONE,
            };
            window.press_with(key, held);
            format!("press {key:?} with {held:?}")
        }
    }
}

/// Changes something in the table of the project.
fn work(client: &Client, dice: &mut Dice) {
    if dice.one_in(3) {
        let edits = [
            TableEdit::InsertRow {
                beside: client.at("B2").row,
                after: dice.one_in(2),
            },
            TableEdit::DeleteRows(vec![client.at("B1").row]),
        ];
        edit_table(&client.path, &client.table, &edits, &me()).unwrap();
    }
    let place = dice.of(&["B1", "B2", "B3", "A1"]);
    client.write(place, dice.of(&["7", "", "0,5", "Text", "12%", "=B1*2"]));
}

/// Goes on for a moment, until the text of the report has this.
fn has_text(window: &mut Window, shown: &str) -> bool {
    for _ in 0..200 {
        if window.text().contains(shown) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
        window.step(Vec::new());
    }
    false
}

/// Opens the window again and takes what is in it as it is.
fn change_nothing(window: &mut Window, done: &[String]) {
    // What each cell is, without what it shows.
    let own = |window: &Window| {
        let cells = held(window).cells.into_iter();
        let cells = cells.map(|cell: Cell| (cell.id, cell.kind, cell.shape, cell.colors));
        cells.collect::<Vec<_>>()
    };
    let before = own(window);
    if !open(window, EDIT) {
        return;
    }
    if window.is_enabled("Change") {
        window.click("Change");
        assert_eq!(own(window), before, "{done:#?}");
    } else {
        window.click("Cancel");
    }
    assert!(!window.has_dialog(), "{done:#?}");
}

fn play(run: u64) {
    let mut dice = Dice(run);
    let client = Client::new();
    for name in ["Cash", "Loans \"B\""] {
        save_project_tag(&client.root, &me(), None, name, "", 0).unwrap();
    }
    let mut window = Window::new();
    window.save_as(&client.report());
    window.link("2400");
    for round in 0..10 {
        if dice.one_in(5) {
            work(&client, &mut dice);
        }
        let command = dice.of(&[INSERT, EDIT, PROPERTIES]);
        if command == INSERT {
            window.press_with(Key::End, Modifiers::COMMAND);
            window.write(" ");
        }
        if !open(&mut window, command) {
            continue;
        }
        let before = without_values(held(&window));
        let mut done = vec![format!("run {run}, round {round}: {command}")];
        for _ in 0..dice.below(25) {
            if window.has_dialog() {
                done.push(act(&mut window, &mut dice));
            }
        }
        if !window.has_dialog() {
            continue;
        }
        let said = said(&mut window);
        let ok = if command == INSERT {
            "Insert"
        } else {
            "Change"
        };
        assert_eq!(window.is_enabled(ok), said.is_some(), "{done:#?}");
        let Some((id, shown)) = said else {
            window.click("Cancel");
            assert!(!window.has_dialog(), "{done:#?}");
            assert_eq!(without_values(held(&window)), before, "{done:#?}");
            continue;
        };
        window.click(ok);
        assert!(!window.has_dialog(), "{done:#?}");
        assert!(held(&window).cell(&id).is_some(), "{done:#?}");
        let is_shown = has_text(&mut window, &shown);
        assert!(is_shown, "{shown:?} in {:?}: {done:#?}", window.text());
        change_nothing(&mut window, &done);
    }
}

#[test]
fn the_windows_for_a_cell_hold_whatever_is_done_in_them() {
    let number = |name: &str| std::env::var(name).ok()?.parse().ok();
    let first: u64 = number("SLIDE_RANDOM_FIRST").unwrap_or(1);
    let count: u64 = number("SLIDE_RANDOM_RUNS").unwrap_or(1);
    for run in first..first + count {
        play(run);
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What becomes of formulas when something is deleted that they take from: ranges in other
//! checklists are drawn in, and signed ones keep their results.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, CellId, Checklist, Edited, FrozenCell, Hidden,
    ItemIntegrity, NumberStyle, RuleWhen, Spot, Step, StepPatch, StepRule, TableEdit, TableEntries,
    Went, add_step, add_table_step, create_checklist, create_project, delete_item,
    delete_project_tag, delete_steps, docs_dir, edit_table, keep_before_delete, list_checklists,
    load_checklist, rename_item, replace_table, save_answers, save_project_tag, scan_integrity,
    set_cell_tags, set_sign_mark, set_step_rules, set_step_tags, set_table, unlock_checklist,
    update_step,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

/// A project whose checklist `Sums` takes from the table `LOA` in the checklist `Loans`, which has
/// 1, 2, 4, 8, 16 and 32 in its first column.
struct Place {
    _dir: tempfile::TempDir,
    root: PathBuf,
    loans: PathBuf,
    sums: PathBuf,
}

fn list(root: &Path, title: &str, code: &str) -> PathBuf {
    let path = create_checklist(root, &docs_dir(root), title, &me()).unwrap();
    let made = add_table_step(&path, None, 4, 6, &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap();
    update_step(&path, &step.id, code, "Work", step.answer_type, &me()).unwrap();
    path
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = create_project(dir.path(), "Client", &me()).unwrap().root;
        let place = Self {
            loans: list(&root, "Loans", "LOA"),
            sums: list(&root, "Sums", "SUM"),
            root,
            _dir: dir,
        };
        for (row, amount) in ["1", "2", "4", "8", "16", "32"].iter().enumerate() {
            place.write(&place.loans, &format!("A{}", row + 1), amount);
        }
        place
    }

    fn lists(&self) -> Vec<Checklist> {
        let lists = list_checklists(&self.root).into_iter();
        lists.map(|(_, list)| list).collect()
    }

    fn step(path: &Path) -> Step {
        let list = load_checklist(path).unwrap();
        let mut steps = list.groups.iter().flat_map(|group| &group.steps);
        steps
            .find(|step| step.answer_type == AnswerType::Table)
            .unwrap()
            .clone()
    }

    fn cell(path: &Path, place: &str) -> CellId {
        let step = Self::step(path);
        let grid = step.grid(step.answer.value.as_ref()).unwrap();
        let column = usize::from(place.as_bytes()[0] - b'A');
        let row: usize = place[1..].parse().unwrap();
        grid.rows[row - 1].cells[column].id.clone()
    }

    fn read(&self, path: &Path, cell: &CellId, typed: &str) -> String {
        let style = NumberStyle::default();
        let (lists, step) = (self.lists(), Self::step(path));
        if typed.starts_with('=') {
            let book = Book::of_lists(&lists);
            book.read(&step.id, cell, typed, &style).unwrap()
        } else {
            style.stored(typed, None)
        }
    }

    fn write(&self, path: &Path, place: &str, typed: &str) {
        let cell = Self::cell(path, place);
        let text = self.read(path, &cell, typed);
        let edit = TableEdit::Write(vec![(cell, text)]);
        edit_table(path, &Self::step(path).id, &[edit], &me()).unwrap();
    }

    fn shown(&self, path: &Path, place: &str) -> String {
        let (lists, step) = (self.lists(), Self::step(path));
        let results = Book::of_lists(&lists).work_out(&[&step.id], &Hidden::default());
        let mut grid = step.grid(step.answer.value.as_ref()).unwrap();
        results.put_in(&step.id, &mut grid);
        let cell = grid.cell(&Self::cell(path, place)).unwrap();
        cell.figure.shown(None, &NumberStyle::default())
    }

    /// The formula in a cell as it is in the file, with nothing of the tables around it.
    fn kept(path: &Path, place: &str) -> String {
        let step = Self::step(path);
        let grid = step.grid(step.answer.value.as_ref()).unwrap();
        grid.cell(&Self::cell(path, place)).unwrap().text.clone()
    }

    fn frozen(&self, place: &str) -> Option<FrozenCell> {
        let (lists, step) = (self.lists(), Self::step(&self.sums));
        let book = Book::of_lists(&lists);
        book.frozen(&step.id, &Self::cell(&self.sums, place))
            .cloned()
    }

    /// The same, if something it takes from is gone.
    fn why(&self, place: &str) -> Option<FrozenCell> {
        self.frozen(place).filter(|held| !held.lost.is_empty())
    }

    /// What the cell would show if the checklist were not signed.
    fn would_show(&self, place: &str) -> String {
        let (lists, step) = (self.lists(), Self::step(&self.sums));
        let book = Book::of_lists(&lists);
        let book = book.without_kept(&load_checklist(&self.sums).unwrap().id);
        let results = book.work_out(&[&step.id], &Hidden::default());
        let figure = results.figure(&step.id, &Self::cell(&self.sums, place));
        figure.unwrap().shown(None, &NumberStyle::default())
    }

    fn delete(&self, rows: &[&str]) -> Edited {
        let rows = rows.iter().map(|place| Self::cell(&self.loans, place).row);
        let edit = TableEdit::DeleteRows(rows.collect());
        edit_table(&self.loans, &Self::step(&self.loans).id, &[edit], &me()).unwrap()
    }

    fn undo(&self, edited: &Edited) {
        let step = Self::step(&self.loans);
        let now = edited.list.step(&step.id).unwrap().table.clone().unwrap();
        let both = [&now, &edited.was];
        replace_table(&self.loans, &step.id, both, &edited.moved, &me()).unwrap();
    }

    fn sign(&self, on: bool) {
        set_sign_mark(&self.root, &self.sums, &me(), "preparer", on).unwrap();
    }

    /// As Slide 0.20 did, which wrote no results down.
    fn sign_as_before(&self) {
        self.sign(true);
        fs::remove_file(self.root.join(arke_project::DATA_DIR).join("frozen.json")).unwrap();
    }

    fn sums_are_as_signed(&self) -> bool {
        let marks = scan_integrity(&self.root);
        let mut marks = marks.iter().filter(|(key, _)| key.contains("Sums"));
        marks.any(|(_, mark)| matches!(mark, ItemIntegrity::Signed(_)))
    }
}

#[test]
fn ranges_in_other_checklists_are_written_anew_and_an_undo_puts_them_back() {
    let place = Place::new();
    for (cell, typed) in [
        ("A1", "=SUM(LOA!A2:A5)"),
        ("A2", "=LOA!A5"),
        ("A3", "=SUM(LOA!A1:A3)"),
    ] {
        place.write(&place.sums, cell, typed);
    }
    let cells = ["A1", "A2", "A3"];
    let was = cells.map(|cell| Place::kept(&place.sums, cell));
    let edited = place.delete(&["A5"]);
    let now = cells.map(|cell| Place::kept(&place.sums, cell));
    assert_ne!(now[0], was[0], "its end went");
    assert!(now[0].contains(&Place::cell(&place.loans, "A4").row));
    assert_eq!(
        now[1..],
        was[1..],
        "a cell alone is not a range, and the other lost nothing"
    );
    assert_eq!(place.shown(&place.sums, "A1"), "14");
    assert_eq!(place.shown(&place.sums, "A2"), "#REF!");

    place.undo(&edited);
    assert_eq!(cells.map(|cell| Place::kept(&place.sums, cell)), was);
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    // One that was written anew meanwhile stays as it is.
    let edited = place.delete(&["A5"]);
    place.write(&place.sums, "A1", "=LOA!A1");
    let mine = Place::kept(&place.sums, "A1");
    place.undo(&edited);
    assert_eq!(Place::kept(&place.sums, "A1"), mine);
}

#[test]
fn a_formula_of_a_user_is_written_anew_and_can_still_be_saved_over() {
    let place = Place::new();
    let step = Place::step(&place.sums);
    let cell = Place::cell(&place.sums, "B1");
    let text = place.read(&place.sums, &cell, "=SUM(LOA!A2:A5)");
    let mut entries = TableEntries::default();
    assert!(entries.write(step.table.as_ref().unwrap(), &cell, &text));
    let patch = |entries: &TableEntries, revision| StepPatch {
        step_id: step.id.clone(),
        expected_revision: revision,
        value: Some(AnswerValue::Table(entries.clone())),
        comment: String::new(),
        complete: false,
    };
    save_answers(&place.sums, &[patch(&entries, 0)], &me()).unwrap();
    place.delete(&["A5"]);
    assert_ne!(Place::kept(&place.sums, "B1"), text);
    assert_eq!(place.shown(&place.sums, "B1"), "14");
    // Someone has the checklist open since before: nothing of theirs is in the way.
    let revision = Place::step(&place.sums).answer.revision;
    assert_eq!(revision, 1);
    save_answers(&place.sums, &[patch(&entries, 1)], &me()).unwrap();
    assert_eq!(place.shown(&place.sums, "B1"), "14");
}

#[test]
fn a_signed_checklist_keeps_its_results_and_says_why() {
    let place = Place::new();
    for (cell, typed) in [
        ("A1", "=SUM(LOA!A2:A5)"),
        ("A2", "=LOA!A5"),
        ("A3", "=A1*2"),
        ("A4", "=LOA!A1"),
        ("A5", "=LOA!A5/0"),
        ("A6", "=SUM(LOA!A4:B4)"),
    ] {
        place.write(&place.sums, cell, typed);
    }
    place.sign_as_before();
    let bytes = fs::read(&place.sums).unwrap();
    let edited = place.delete(&["A5"]);
    assert_eq!(fs::read(&place.sums).unwrap(), bytes, "it is signed");
    assert!(place.sums_are_as_signed());
    let shows = |cell| place.shown(&place.sums, cell);
    assert_eq!(["A1", "A2", "A3", "A6"].map(shows), ["30", "16", "60", "8"]);
    assert_eq!(shows("A5"), "#REF!", "there was no result to keep");

    let why = place.why("A1").unwrap();
    let [lost] = why.lost.as_slice() else {
        panic!("{:?}", why.lost);
    };
    assert_eq!((lost.what, lost.row_names().as_str()), (Went::Lines, "5"));
    assert_eq!(
        (&*lost.by, &*lost.list, &*lost.name),
        ("Maria", "Loans", "LOA")
    );
    assert!(lost.at > 0 && lost.columns.is_empty());
    // It is not only the formula that names the row, but each that depends on it.
    assert!(place.why("A2").is_some() && place.why("A3").is_some());
    assert!(place.why("A4").is_none() && place.why("A5").is_none() && place.why("A6").is_none());

    // What nothing was deleted from still follows.
    place.write(&place.loans, "A1", "100");
    assert_eq!(shows("A4"), "100");
    // Another deletion is told as well, and the first result stays.
    place.delete(&["A2"]);
    assert_eq!(shows("A1"), "30");
    let lost = place.why("A1").unwrap().lost;
    let rows: Vec<String> = lost.iter().map(arke_project::Lost::row_names).collect();
    assert_eq!(rows, ["5", "2"]);
    drop(edited);
}

/// All results stay as they were signed, whatever becomes of the numbers.
#[test]
fn signing_keeps_all_results() {
    let place = Place::new();
    for (cell, typed) in [
        ("A1", "=SUM(LOA!A2:A5)"),
        ("A2", "=A1*2"),
        ("A3", "=LOA!A1/LOA!B1"),
        ("A4", "=LOA!B2"),
        ("A5", "=\"Loans: \"&LOA!A1"),
    ] {
        place.write(&place.sums, cell, typed);
    }
    let more = list(&place.root, "More", "EXT1");
    place.write(&more, "A1", "=SUM!A1+1");
    place.write(&more, "A2", "=SUM!A3");
    let cells = ["A1", "A2", "A3", "A4", "A5"];
    let shows = || cells.map(|cell| place.shown(&place.sums, cell));
    let signed = shows();
    assert_eq!(signed[2], "#DIV/0!");
    let bytes = fs::read(&place.sums).unwrap();
    place.sign(true);
    assert_eq!(shows(), signed);

    place.write(&place.loans, "A2", "102");
    place.write(&place.loans, "B1", "1");
    place.write(&place.loans, "B2", "7");
    place.write(&place.loans, "A1", "50");
    assert_eq!(shows(), signed);
    let now = cells.map(|cell| place.would_show(cell));
    assert_eq!(now, ["130", "260", "50", "7", "Loans: 50"]);
    let held = place.frozen("A1").unwrap();
    assert!(held.signed && held.lost.is_empty());
    // Who takes from a signed cell gets what it shows.
    assert_eq!(place.shown(&more, "A1"), "31");
    assert_eq!(place.shown(&more, "A2"), "#DIV/0!");
    // Whoever signs after that signs the same, and one of two who takes it back changes nothing.
    let sign = |role, on| set_sign_mark(&place.root, &place.sums, &me(), role, on).unwrap();
    sign("partner", true);
    sign("preparer", false);
    assert_eq!(shows(), signed);
    assert_eq!(fs::read(&place.sums).unwrap(), bytes);

    unlock_checklist(&place.sums, "again", &me()).unwrap();
    assert_eq!(shows(), now);
    place.sign(true);
    place.write(&place.loans, "A2", "2");
    assert_eq!(shows(), now);
}

/// `TRUE` is shown as a text, but is none, and a text without letters is not nothing.
#[test]
fn signing_changes_no_result_of_another_checklist() {
    let place = Place::new();
    let made = [
        "=LOA!A1>5",
        "=LOA!A1<5",
        "=\"\"",
        "=LOA!A1/0",
        "=\"a\"&1",
        "=LOA!A2/3",
    ];
    for (row, typed) in made.iter().enumerate() {
        place.write(&place.sums, &format!("A{}", row + 1), typed);
    }
    let more = list(&place.root, "More", "EXT1");
    let uses = [
        ("A1", "=IF(SUM!A1=FALSE,1,0)"),
        ("A2", "=AND(SUM!A1,TRUE)"),
        ("A3", "=SUM!A2*1"),
        ("A4", "=COUNTA(SUM!A1:A6)"),
        ("A5", "=ISBLANK(SUM!A3)"),
        ("A6", "=IFERROR(SUM!A4,7)&SUM!A5"),
        ("B1", "=SUM!A2"),
        ("B2", "=SUM!A3"),
        ("B3", "=ROUND(SUM!A6,2)"),
    ];
    for (cell, typed) in uses {
        place.write(&more, cell, typed);
    }
    let shows = || uses.map(|(cell, _)| place.shown(&more, cell));
    let before = shows();
    assert_eq!(before[..4], ["1", "FALSE", "1", "6"]);
    place.sign(true);
    assert_eq!(shows(), before);
}

/// An older Slide unlocks a checklist and signs it again without a look at the results kept.
#[test]
fn results_of_another_revision_do_not_count() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    let file = place.root.join(arke_project::DATA_DIR).join("frozen.json");
    let kept = fs::read(&file).unwrap();
    unlock_checklist(&place.sums, "again", &me()).unwrap();
    place.write(&place.sums, "A2", "1");
    place.sign(true);
    fs::write(&file, kept).unwrap();
    place.write(&place.loans, "A2", "102");
    assert_eq!(place.shown(&place.sums, "A1"), "130");
}

#[test]
fn an_undo_leaves_no_reason_behind() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    let edited = place.delete(&["A5"]);
    assert!(place.why("A1").is_some());
    assert_eq!(place.would_show("A1"), "14");
    place.undo(&edited);
    assert!(place.why("A1").is_none());
    assert_eq!(place.would_show("A1"), "30");
    place.write(&place.loans, "A2", "102");
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    place.delete(&["A5"]);
    assert_eq!(place.why("A1").unwrap().lost.len(), 1);
}

#[test]
fn an_undo_lets_a_signed_result_go_on() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign_as_before();
    let edited = place.delete(&["A5"]);
    assert!(place.why("A1").is_some());
    place.undo(&edited);
    assert!(place.why("A1").is_none());
    place.write(&place.loans, "A2", "102");
    assert_eq!(place.shown(&place.sums, "A1"), "130");
    // Deleted again it keeps what it came to last, not what it kept before.
    place.delete(&["A5"]);
    assert_eq!(place.shown(&place.sums, "A1"), "130");
}

#[test]
fn an_unlocked_checklist_is_worked_out_again() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    place.delete(&["A5"]);
    unlock_checklist(&place.sums, "a row less", &me()).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "14");
    assert!(place.why("A1").is_none());
    // Signed again, that is what was signed.
    place.sign(true);
    assert_eq!(place.shown(&place.sums, "A1"), "14");
    place.delete(&["A4"]);
    assert_eq!(place.shown(&place.sums, "A1"), "14");
    assert_eq!(place.why("A1").unwrap().lost.len(), 1);
    // The last sign-off is taken off it.
    place.sign(false);
    assert_eq!(place.shown(&place.sums, "A1"), "6");
}

#[test]
fn results_are_kept_under_another_name_and_by_whoever_signs_after_that() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    place.delete(&["A5"]);
    let sums = rename_item(&place.root, &place.sums, "Totals", &me()).unwrap();
    assert_eq!(place.shown(&sums, "A1"), "30");
    let place = Place { sums, ..place };
    set_sign_mark(&place.root, &place.sums, &me(), "partner", true).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "30");
}

#[test]
fn a_deleted_step_or_checklist_leaves_signed_results_as_they_were() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    delete_steps(&place.loans, &[Place::step(&place.loans).id], &me()).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    assert_eq!(place.why("A1").unwrap().lost[0].what, Went::Step);

    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    // Asked for, but not done after all.
    keep_before_delete(&place.root, std::slice::from_ref(&place.loans), &me()).unwrap();
    assert!(place.why("A1").is_none());
    delete_item(&place.root, &place.loans, &me()).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    let why = place.why("A1").unwrap();
    assert_eq!(
        (why.lost[0].what, &*why.lost[0].list),
        (Went::List, "Loans")
    );

    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    let step = Place::step(&place.loans);
    set_table(&place.loans, &step.id, 3, 3, &me()).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    assert_eq!(place.why("A1").unwrap().lost[0].what, Went::Answer);
}

#[test]
fn a_step_answered_in_another_way_leaves_signed_results_as_they_were() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    let step = Place::step(&place.loans);
    update_step(
        &place.loans,
        &step.id,
        "LOA",
        "Work",
        AnswerType::Text,
        &me(),
    )
    .unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    assert_eq!(place.why("A1").unwrap().lost[0].what, Went::Answer);
}

#[test]
fn a_row_that_a_user_deletes_does_not_change_a_signed_sum() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A1:A6)");
    let step = Place::step(&place.loans);
    let table = step.table.clone().unwrap();
    let mut entries = TableEntries::default();
    let last = table.rows.last().unwrap().id.clone();
    let row = entries.add_row(&table, &last, true).unwrap();
    let cell = CellId::new(&row, &table.columns[0].id);
    assert!(entries.write(&table, &cell, "100"));
    let save = |entries: &TableEntries| {
        let patch = StepPatch {
            step_id: step.id.clone(),
            expected_revision: Place::step(&place.loans).answer.revision,
            value: Some(AnswerValue::Table(entries.clone())),
            comment: String::new(),
            complete: false,
        };
        save_answers(&place.loans, &[patch], &me()).unwrap();
    };
    save(&entries);
    assert_eq!(place.shown(&place.sums, "A1"), "163");
    place.sign(true);
    let with = entries.clone();
    assert_eq!(entries.delete_rows(&table, &[row]), 1);
    save(&entries);
    assert_eq!(place.shown(&place.sums, "A1"), "163");
    assert_eq!(place.why("A1").unwrap().lost[0].row_names(), "7");
    // Taken back, as the page does it.
    save(&with);
    assert!(place.why("A1").is_none());
    assert_eq!(place.shown(&place.sums, "A1"), "163");
}

#[test]
fn a_signed_sum_by_a_tag_is_kept_too() {
    let place = Place::new();
    let state = save_project_tag(&place.root, &me(), None, "Loan", "", 1).unwrap();
    let step = Place::step(&place.loans).id;
    let cells = ["A5", "A6"].map(|cell| Place::cell(&place.loans, cell));
    set_cell_tags(
        &place.loans,
        &step,
        &cells,
        &[state.tags[0].id],
        None,
        &me(),
    )
    .unwrap();
    let cell = Place::cell(&place.sums, "A1");
    let lists = place.lists();
    let book = Book::of_lists(&lists).with_tags(&state.tags);
    let sums = Place::step(&place.sums).id;
    let text = book
        .read(&sums, &cell, "=SUMTAG(\"Loan\")", &NumberStyle::default())
        .unwrap();
    edit_table(
        &place.sums,
        &sums,
        &[TableEdit::Write(vec![(cell, text)])],
        &me(),
    )
    .unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "48");
    place.sign(true);
    place.delete(&["A5"]);
    assert_eq!(place.shown(&place.sums, "A1"), "48");
    assert!(place.why("A1").is_some());
}

#[test]
fn nothing_is_written_down_where_nothing_is_signed_or_changes() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    let file = place.root.join(arke_project::DATA_DIR).join("frozen.json");
    place.delete(&["A6"]);
    assert!(!file.exists());
    place.sign_as_before();
    // Not in the sum; then a step that nothing takes from.
    place.delete(&["A1"]);
    let made = add_step(&place.loans, None, &me()).unwrap();
    let more = made.groups.last().unwrap().steps.last().unwrap().id.clone();
    delete_steps(&place.loans, &[more], &me()).unwrap();
    assert!(!file.exists());
}

#[test]
fn an_unreadable_file_of_kept_results_stops_a_deletion_that_needs_it() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    let file = place.root.join(arke_project::DATA_DIR).join("frozen.json");
    fs::write(&file, b"{").unwrap();
    let rows = vec![Place::cell(&place.loans, "A5").row];
    let step = Place::step(&place.loans).id;
    let edit = TableEdit::DeleteRows(rows);
    assert!(edit_table(&place.loans, &step, &[edit], &me()).is_err());
    assert_eq!(Place::step(&place.loans).table.unwrap().rows.len(), 6);
    assert_eq!(place.would_show("A1"), "30");
}

/// Whoever deletes something while another is about to leaves what the other has written down.
#[test]
fn two_deletions_at_once_keep_both_results() {
    let place = Place::new();
    let more = list(&place.root, "More", "EXT");
    place.write(&more, "A1", "5");
    place.write(&more, "A2", "6");
    place.write(&place.sums, "A1", "=SUM(EXT!A1:A2)");
    place.write(&place.sums, "A2", "=SUM(LOA!A2:A5)");
    place.write(&place.sums, "A3", "=A1+A2");
    place.sign(true);
    keep_before_delete(&place.root, std::slice::from_ref(&more), &me()).unwrap();
    place.delete(&["A5"]);
    let shows = |cell| place.shown(&place.sums, cell);
    assert_eq!(["A1", "A2", "A3"].map(shows), ["11", "30", "41"]);
    // It tells only of what is gone by now.
    assert!(place.why("A1").is_none());
    assert_eq!(place.why("A3").unwrap().lost.len(), 1);
    delete_item(&place.root, &more, &me()).unwrap();
    assert_eq!(["A1", "A2", "A3"].map(shows), ["11", "30", "41"]);
    assert_eq!(place.why("A1").unwrap().lost[0].what, Went::List);
    assert_eq!(place.why("A3").unwrap().lost.len(), 2);
}

/// A rule goes with its step: what it hid counts again, but not where it is signed.
#[test]
fn a_rule_that_goes_does_not_change_a_signed_result() {
    let place = Place::new();
    let path = create_checklist(&place.root, &docs_dir(&place.root), "Scope", &me()).unwrap();
    let made = add_step(&path, None, &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap().id.clone();
    update_step(&path, &step, "SCO", "Hide it?", AnswerType::YesNo, &me()).unwrap();
    let loans = Place::step(&place.loans).id;
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::Yes,
        targets: Vec::new(),
        tags: Vec::new(),
        cell: None,
        spots: vec![Spot {
            step: loans,
            row: Some(Place::cell(&place.loans, "A5").row),
            column: None,
        }],
    };
    set_step_rules(&path, &step, &[], vec![rule], &me()).unwrap();
    let answer = StepPatch {
        step_id: step.clone(),
        expected_revision: load_checklist(&path)
            .unwrap()
            .step(&step)
            .unwrap()
            .answer
            .revision,
        value: Some(AnswerValue::Choice("yes".into())),
        comment: String::new(),
        complete: true,
    };
    save_answers(&path, &[answer], &me()).unwrap();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    delete_item(&place.root, &path, &me()).unwrap();
    let why = place.why("A1").unwrap();
    assert_eq!(why.figure().shown(None, &NumberStyle::default()), "14");
    assert_eq!((&*why.lost[0].name, why.lost[0].what), ("SCO", Went::List));
}

#[test]
fn an_answer_that_goes_with_its_type_stays_in_signed_results() {
    let place = Place::new();
    let made = add_step(&place.loans, None, &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap().id.clone();
    let turn = |kind| update_step(&place.loans, &step, "ANS", "Say", kind, &me()).unwrap();
    let made = turn(AnswerType::Text);
    let answer = StepPatch {
        step_id: step.clone(),
        expected_revision: made.step(&step).unwrap().answer.revision,
        value: Some(AnswerValue::Text("12".into())),
        comment: String::new(),
        complete: false,
    };
    save_answers(&place.loans, &[answer], &me()).unwrap();
    place.write(&place.sums, "A1", "=ANS!ANSWER*2");
    assert_eq!(place.shown(&place.sums, "A1"), "24");
    place.sign(true);
    turn(AnswerType::YesNo);
    assert_eq!(place.shown(&place.sums, "A1"), "24");
    assert_eq!(place.why("A1").unwrap().lost[0].what, Went::Answer);
}

/// What a tag is taken off no longer counts, but not where the total is signed.
#[test]
fn a_tag_that_is_taken_off_leaves_signed_totals_as_they_were() {
    let place = Place::new();
    let tag = |name| {
        let state = save_project_tag(&place.root, &me(), None, name, "", 1).unwrap();
        state.tags.last().unwrap().clone()
    };
    let tags = [tag("Loan"), tag("Other")];
    let [loan, other] = [tags[0].id, tags[1].id];
    let step = Place::step(&place.loans).id;
    let cell = |at| Place::cell(&place.loans, at);
    let set = |cells: &[CellId], ids: &[u64]| {
        set_cell_tags(&place.loans, &step, cells, ids, None, &me()).unwrap();
    };
    set(&[cell("A5"), cell("A6")], &[loan]);
    let made = add_step(&place.loans, None, &me()).unwrap();
    let words = made.groups.last().unwrap().steps.last().unwrap().id.clone();
    let made = update_step(&place.loans, &words, "ANS", "Say", AnswerType::Text, &me()).unwrap();
    let answer = StepPatch {
        step_id: words.clone(),
        expected_revision: made.step(&words).unwrap().answer.revision,
        value: Some(AnswerValue::Text("100".into())),
        comment: String::new(),
        complete: false,
    };
    save_answers(&place.loans, &[answer], &me()).unwrap();
    let on_words = |ids: Vec<u64>| {
        set_step_tags(&place.loans, &[(words.clone(), ids)], None, &me()).unwrap();
    };
    on_words(vec![loan]);
    let sums = Place::step(&place.sums).id;
    for (at, typed) in [
        ("A1", "=SUMTAG(\"Loan\")"),
        ("A2", "=COUNTTAG(\"Loan\")"),
        ("A3", "=SUM(LOA!A5:A6)"),
        ("A4", "=A1*2"),
    ] {
        let cell = Place::cell(&place.sums, at);
        let lists = place.lists();
        let book = Book::of_lists(&lists).with_tags(&tags);
        let text = book.read(&sums, &cell, typed, &NumberStyle::default());
        let write = TableEdit::Write(vec![(cell, text.unwrap())]);
        edit_table(&place.sums, &sums, &[write], &me()).unwrap();
    }
    let shows = || ["A1", "A2", "A3", "A4"].map(|at| place.shown(&place.sums, at));
    assert_eq!(shows(), ["148", "3", "48", "296"]);
    place.sign(true);

    // Another tag than the one it goes by.
    set(&[cell("A1")], &[other]);
    set(&[cell("A1")], &[]);
    assert!(place.why("A1").is_none());

    set(&[cell("A5")], &[]);
    assert_eq!(shows(), ["148", "3", "48", "296"]);
    let why = place.why("A1").unwrap();
    let [lost] = why.lost.as_slice() else {
        panic!("{:?}", why.lost);
    };
    assert_eq!((lost.what, lost.tag), (Went::Tag, Some(loan)));
    assert_eq!((&*lost.name, &*lost.cell_names()), ("LOA", "A5"));
    assert!(place.why("A3").is_none() && place.why("A4").is_some());

    on_words(vec![]);
    let why = place.why("A1").unwrap();
    assert_eq!(why.lost.len(), 2);
    assert_eq!(
        (&*why.lost[1].name, &*why.lost[1].cell_names()),
        ("ANS", "")
    );
    assert_eq!(shows(), ["148", "3", "48", "296"]);
    // The row goes too that has had the tag: that is not the same loss.
    place.delete(&["A5"]);
    assert_eq!(shows(), ["148", "3", "48", "296"]);

    // With the tags on again there is nothing to keep but for the row.
    on_words(vec![loan]);
    assert_eq!(place.why("A1").unwrap().lost.len(), 1);
    unlock_checklist(&place.sums, "again", &me()).unwrap();
    assert_eq!(shows(), ["132", "2", "32", "264"]);
}

#[test]
fn a_tag_that_is_put_back_lets_a_signed_total_go_on() {
    let place = Place::new();
    let state = save_project_tag(&place.root, &me(), None, "Loan", "", 1).unwrap();
    let id = state.tags[0].id;
    let step = Place::step(&place.loans).id;
    let cells = ["A5", "A6"].map(|at| Place::cell(&place.loans, at));
    let set = |ids: &[u64]| {
        set_cell_tags(&place.loans, &step, &cells, ids, None, &me()).unwrap();
    };
    set(&[id]);
    let cell = Place::cell(&place.sums, "A1");
    let sums = Place::step(&place.sums).id;
    let lists = place.lists();
    let book = Book::of_lists(&lists).with_tags(&state.tags);
    let text = book.read(&sums, &cell, "=SUMTAG(\"Loan\")", &NumberStyle::default());
    let write = TableEdit::Write(vec![(cell, text.unwrap())]);
    edit_table(&place.sums, &sums, &[write], &me()).unwrap();
    place.sign_as_before();
    set(&[]);
    assert_eq!(place.shown(&place.sums, "A1"), "48");
    set(&[id]);
    assert!(place.why("A1").is_none());
    place.write(&place.loans, "A5", "17");
    assert_eq!(place.shown(&place.sums, "A1"), "49");
}

impl Place {
    fn frozen_file(&self) -> PathBuf {
        self.root.join(arke_project::DATA_DIR).join("frozen.json")
    }

    /// Has the first cell of `Sums` add up what has this tag.
    fn sum_by_tag(&self, tag: u64) {
        let text = format!("=SUMTAG(⟦#{tag}⟧)");
        let edit = TableEdit::Write(vec![(Self::cell(&self.sums, "A1"), text)]);
        edit_table(&self.sums, &Self::step(&self.sums).id, &[edit], &me()).unwrap();
    }

    fn unlock(path: &Path) {
        unlock_checklist(path, "again", &me()).unwrap();
    }
}

/// What they come to now was signed by nobody.
#[test]
fn results_that_cannot_be_read_are_not_replaced_by_those_of_now() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.write(&place.sums, "B1", "7");
    place.sign(true);
    place.write(&place.loans, "A2", "102");
    // What takes from a signed result is not signed itself.
    let more = list(&place.root, "More", "ADD");
    place.write(&more, "A1", "=SUM(SUM!A1:B1)");
    place.write(&more, "A2", "=SUM(LOA!A2:A5)");
    assert_eq!(place.shown(&more, "A1"), "37");
    let kept = fs::read(place.frozen_file()).unwrap();
    fs::write(place.frozen_file(), &kept[..kept.len() / 2]).unwrap();
    let tree = arke_project::list_tree(&place.root).unwrap();
    let arke_project::Checklists {
        lists,
        results: read,
        ..
    } = arke_project::checklists_with_results(&tree);
    assert_eq!(lists.len(), place.lists().len());
    assert!(read.unwrap_err().to_string().contains("frozen.json"));
    assert!(place.frozen("A1").unwrap().is_unread());
    let alone = load_checklist(&place.sums).unwrap();
    assert!(alone.frozen.iter().all(FrozenCell::is_unread) && !alone.frozen.is_empty());
    assert_eq!(place.shown(&place.sums, "A1"), "…");
    assert_eq!(place.shown(&place.sums, "B1"), "7");
    assert_eq!(place.shown(&more, "A1"), "#N/A");
    assert_eq!(place.shown(&more, "A2"), "130");
    // Nor is the file replaced by one that lacks them.
    let half = fs::read(place.frozen_file()).unwrap();
    assert!(set_sign_mark(&place.root, &more, &me(), "preparer", true).is_err());
    let row = TableEdit::DeleteRows(vec![Place::cell(&place.loans, "A3").row]);
    let _ = edit_table(&place.loans, &Place::step(&place.loans).id, &[row], &me());
    assert_eq!(fs::read(place.frozen_file()).unwrap(), half);
    fs::write(place.frozen_file(), &kept).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    assert_eq!(place.shown(&more, "A1"), "37");
}

/// An older Slide does not know of the results that were kept, and leaves them where they are.
#[test]
fn results_do_not_count_when_an_older_slide_signs_again() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    place.sign(true);
    let kept = fs::read(place.frozen_file()).unwrap();
    Place::unlock(&place.sums);
    place.write(&place.loans, "A2", "102");
    // Signed at another time, which goes by seconds.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    place.sign(true);
    fs::write(place.frozen_file(), &kept).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "130");
    assert_eq!(place.frozen("A1"), None);
}

#[test]
fn a_second_signature_keeps_the_results_of_the_first() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    let sign = |role: &str, on| set_sign_mark(&place.root, &place.sums, &me(), role, on).unwrap();
    // The first one with a Slide that kept none.
    place.sign_as_before();
    sign("partner", true);
    place.write(&place.loans, "A2", "102");
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    // Another one changes nothing, nor does one that is taken back.
    sign("reviewer", true);
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    // One that an older Slide adds, which does not know of them, does not take them away.
    let kept = fs::read(place.frozen_file()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    sign("reviewer", true);
    fs::write(place.frozen_file(), kept).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    sign("reviewer", true);
    sign("preparer", false);
    sign("partner", false);
    assert_eq!(place.shown(&place.sums, "A1"), "30");
    sign("reviewer", false);
    assert_eq!(place.shown(&place.sums, "A1"), "130");
}

#[test]
fn unlocking_one_checklist_leaves_what_another_was_signed_with() {
    let place = Place::new();
    let state = save_project_tag(&place.root, &me(), None, "Gone", "", 1).unwrap();
    let id = state.tags[0].id;
    let cells = [Place::cell(&place.loans, "A2")];
    let loans = Place::step(&place.loans).id;
    set_cell_tags(&place.loans, &loans, &cells, &[id], None, &me()).unwrap();
    place.sum_by_tag(id);
    set_sign_mark(&place.root, &place.loans, &me(), "preparer", true).unwrap();
    place.sign_as_before();
    delete_project_tag(&place.root, id, &me()).unwrap();
    assert_eq!(place.shown(&place.sums, "A1"), "2");
    Place::unlock(&place.loans);
    let table = Place::step(&place.loans).table.unwrap();
    let mut cells = table.rows.iter().flat_map(|row| row.cells.values());
    assert!(cells.all(|cell| cell.tags.is_empty()));
    assert_eq!(place.shown(&place.sums, "A1"), "2");
    assert_eq!(place.why("A1").unwrap().lost[0].what, Went::Tag);
}

/// Numbers that are added up in another order can leave another tiny rest.
#[test]
fn a_total_of_nothing_is_still_the_one_that_was_signed() {
    let place = Place::new();
    let state = save_project_tag(&place.root, &me(), None, "Check", "", 1).unwrap();
    let id = state.tags[0].id;
    let last = list(&place.root, "Zed", "ZED");
    for (path, amount) in [(&place.loans, "0.2"), (&place.sums, "0.1"), (&last, "-0.3")] {
        place.write(path, "B1", amount);
        let cells = [Place::cell(path, "B1")];
        set_cell_tags(path, &Place::step(path).id, &cells, &[id], None, &me()).unwrap();
    }
    place.sum_by_tag(id);
    place.sign(true);
    let (mut lists, step) = (place.lists(), Place::step(&place.sums));
    lists.reverse();
    let book = Book::of_lists(&lists);
    let cell = Place::cell(&place.sums, "A1");
    let held = book.frozen(&step.id, &cell).unwrap();
    let live = book.without_kept(&load_checklist(&place.sums).unwrap().id);
    let live = live.work_out(&[&step.id], &Hidden::default());
    assert!(held.is_as(live.figure(&step.id, &cell).unwrap()));
}

/// Whoever saves while it is being signed is before or after that, and then too late.
#[test]
fn a_save_while_it_is_signed_does_not_part_it_from_its_results() {
    let place = Place::new();
    place.write(&place.sums, "A1", "=SUM(LOA!A2:A5)");
    for ix in 0..20 {
        list(&place.root, &format!("X{ix}"), &format!("X{ix}"));
    }
    let (cell, step) = (Place::cell(&place.sums, "B4"), Place::step(&place.sums).id);
    for wait in 0..8 {
        std::thread::scope(|scope| {
            scope.spawn(|| place.sign(true));
            std::thread::sleep(std::time::Duration::from_millis(wait * 3));
            let edit = TableEdit::Write(vec![(cell.clone(), wait.to_string())]);
            let _ = edit_table(&place.sums, &step, &[edit], &me());
        });
        assert!(place.sums_are_as_signed(), "after {wait}");
        assert!(place.frozen("A1").is_some(), "after {wait}");
        Place::unlock(&place.sums);
    }
}

#[cfg(windows)]
#[test]
fn a_name_with_other_capitals_is_the_same_checklist() {
    let place = Place::new();
    place.sign(true);
    let low = place.sums.with_file_name("sums.list");
    let marks = set_sign_mark(&place.root, &low, &me(), "partner", true).unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks.values().next().unwrap().len(), 2);
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Steps that are answered in a table.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, CellId, Change, Checklist, Error, Part, Step, StepPatch, Table,
    TableEdit, TableEntries, add_table_step, copy_checklist, create_checklist, create_library,
    create_project, docs_dir, edit_table, import_library, library_changes, load_checklist,
    publish_library, replace_table, save_answers, set_table, update_step,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

fn step(list: &Path) -> Step {
    load_checklist(list)
        .unwrap()
        .groups
        .remove(0)
        .steps
        .remove(0)
}

fn table(list: &Path) -> Table {
    step(list).table.unwrap()
}

/// A project with a checklist whose first step has a table of two columns and three rows.
fn project(dir: &Path) -> (PathBuf, PathBuf) {
    let root = create_project(dir, "Client", &me()).unwrap().root;
    let list = create_checklist(&root, &docs_dir(&root), "Loans", &me()).unwrap();
    let id = step(&list).id;
    let made = set_table(&list, &id, 2, 3, &me()).unwrap();
    let made = made.step(&id).unwrap().table.clone().unwrap();
    assert_eq!((made.columns.len(), made.rows.len()), (2, 3));
    (root, list)
}

fn cell(table: &Table, column: usize, row: usize) -> CellId {
    CellId::new(&table.rows[row].id, &table.columns[column].id)
}

fn edit(list: &Path, edit: TableEdit) -> Result<Checklist, Error> {
    edit_table(list, &step(list).id, &[edit], &me()).map(|done| done.list)
}

fn save(list: &Path, entries: TableEntries, complete: bool) -> Result<(), Error> {
    let step = step(list);
    let patch = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value: Some(AnswerValue::Table(entries)),
        comment: step.answer.comment,
        complete,
    };
    save_answers(list, &[patch], &me()).map(|_| ())
}

fn entries(list: &Path) -> TableEntries {
    match step(list).answer.value {
        Some(AnswerValue::Table(entries)) => entries,
        _ => TableEntries::default(),
    }
}

#[test]
fn figures_are_saved_in_open_cells_and_the_step_waits_for_required_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (_, list) = project(dir.path());
    let table = table(&list);
    let (title, first, second) = (cell(&table, 0, 0), cell(&table, 1, 1), cell(&table, 1, 2));
    edit(
        &list,
        TableEdit::Write(vec![(title.clone(), "Loan".into())]),
    )
    .unwrap();
    let lock =
        |cell: &CellId| TableEdit::Set(Part::Cells(vec![cell.clone()]), Change::Locked(true));
    edit(&list, lock(&title)).unwrap();
    let must = Change::Required(true);
    edit(
        &list,
        TableEdit::Set(Part::Cells(vec![second.clone()]), must),
    )
    .unwrap();

    let mut mine = TableEntries::default();
    mine.cells.insert(title, "Mine".into());
    mine.cells.insert(first.clone(), "10".into());
    assert!(matches!(
        save(&list, mine.clone(), true),
        Err(Error::AnswerMissing)
    ));
    save(&list, mine.clone(), false).unwrap();
    assert_eq!(entries(&list).cells.keys().collect::<Vec<_>>(), [&first]);
    mine.cells.insert(second, "20".into());
    save(&list, mine.clone(), true).unwrap();
    // Complete: neither the figures nor the table can change.
    mine.cells.insert(first.clone(), "11".into());
    assert!(matches!(save(&list, mine, true), Err(Error::StepComplete)));
    assert!(matches!(
        edit(&list, lock(&first)),
        Err(Error::StepComplete)
    ));

    // A copy starts with the figures, not with the mark.
    let copy = list.with_file_name("Copy.list");
    copy_checklist(&list, &copy, &me()).unwrap();
    assert_eq!(entries(&copy).cells[&first], "10");
    assert!(!step(&copy).answer.complete);
    assert_eq!(step(&copy).table, step(&list).table);
}

#[test]
fn nothing_entered_is_no_answer() {
    let dir = tempfile::tempdir().unwrap();
    let (_, list) = project(dir.path());
    let table = table(&list);
    let mut mine = TableEntries::default();
    mine.write(&table, &cell(&table, 0, 0), "1");
    save(&list, mine, false).unwrap();
    save(&list, TableEntries::default(), false).unwrap();
    assert_eq!(step(&list).answer.value, None);
}

#[test]
fn another_kind_of_answer_ends_the_table_and_keeps_what_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let list = create_checklist(&root, &docs_dir(&root), "Loans", &me()).unwrap();
    let is = step(&list);
    let patch = StepPatch {
        step_id: is.id.clone(),
        expected_revision: 0,
        value: Some(AnswerValue::Text("See below".into())),
        comment: String::new(),
        complete: false,
    };
    save_answers(&list, &[patch], &me()).unwrap();
    set_table(&list, &is.id, 100, 0, &me()).unwrap();
    let now = step(&list);
    assert_eq!(
        (now.answer.value, now.answer.comment.as_str()),
        (None, "See below")
    );
    let made = now.table.unwrap();
    assert_eq!((made.columns.len(), made.rows.len()), (26, 1));
    update_step(&list, &is.id, "L", "Loans", AnswerType::YesNo, &me()).unwrap();
    assert_eq!(step(&list).table, None);
    assert!(matches!(
        edit(&list, TableEdit::FixRows(true)),
        Err(Error::CellGone)
    ));
}

#[test]
fn a_change_is_taken_back_only_while_nobody_made_another() {
    let dir = tempfile::tempdir().unwrap();
    let (_, list) = project(dir.path());
    let id = step(&list).id;
    let was = table(&list);
    edit(&list, TableEdit::FixRows(true)).unwrap();
    let now = table(&list);
    edit(&list, TableEdit::Width(was.columns[0].id.clone(), Some(90))).unwrap();
    assert!(replace_table(&list, &id, [&now, &was], &[], &me()).is_err());
    let now = table(&list);
    replace_table(&list, &id, [&now, &was], &[], &me()).unwrap();
    assert_eq!(table(&list), was);
    // Of two changes, one that cannot be made: neither is.
    let both = [
        TableEdit::FixRows(true),
        TableEdit::DeleteRows(was.rows.iter().map(|row| row.id.clone()).collect()),
    ];
    assert!(edit_table(&list, &id, &both, &me()).is_err());
    assert_eq!(table(&list), was);
}

#[test]
fn a_library_keeps_the_table_and_none_of_the_figures() {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    let list = create_checklist(&library, &docs_dir(&library), "Loans", &me()).unwrap();
    let id = step(&list).id;
    set_table(&list, &id, 2, 2, &me()).unwrap();
    let next = arke_project::Version::new([1, 0, 0, 0]);
    publish_library(&library, next, "", &me(), &|_, _| Ok(None)).unwrap();
    assert!(library_changes(&library).unwrap().is_empty());
    let table = table(&list);
    let mut mine = TableEntries::default();
    mine.write(&table, &cell(&table, 0, 0), "secret 1");
    save(&list, mine, false).unwrap();
    edit(&list, TableEdit::FixRows(true)).unwrap();
    assert!(!fs::read_to_string(&list).unwrap().contains("secret"));
    assert_eq!(library_changes(&library).unwrap().len(), 1);

    let client = create_project(dir.path(), "Client", &me()).unwrap().root;
    import_library(&client, dir.path(), "Audit", &me()).unwrap();
    let here = docs_dir(&client).join("Loans.list");
    assert_eq!(step(&here).table.unwrap().rows, table.rows);
    assert_ne!(step(&here).id, id);
}

#[test]
fn a_new_step_can_have_a_table() {
    let dir = tempfile::tempdir().unwrap();
    let (_, list) = project(dir.path());
    let made = add_table_step(&list, None, 3, 2, &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap().clone();
    let table = step.table.unwrap();
    assert_eq!(step.answer_type, AnswerType::Table);
    assert_eq!((table.columns.len(), table.rows.len()), (3, 2));
    assert_eq!(load_checklist(&list).unwrap(), made);
}

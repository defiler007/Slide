// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Formulas in the tables of checklists.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerValue, BadFormula, Book, CellId, Checklist, Fault, Figure, Grid, Hidden,
    NumberStyle, Shape, Step, TableEdit, TableEntries, add_table_step, copy_checklist,
    create_checklist, create_project, docs_dir, edit_table, load_checklist, update_step,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

/// A checklist with one table for each of `codes`, of four columns and six rows.
fn list(root: &Path, title: &str, codes: &[&str]) -> PathBuf {
    let path = create_checklist(root, &docs_dir(root), title, &me()).unwrap();
    for code in codes {
        let made = add_table_step(&path, None, 4, 6, &me()).unwrap();
        let step = made.groups.last().unwrap().steps.last().unwrap();
        update_step(
            &path,
            &step.id,
            code,
            "Work it out",
            step.answer_type,
            &me(),
        )
        .unwrap();
    }
    path
}

fn root(dir: &Path) -> PathBuf {
    create_project(dir, "Client", &me()).unwrap().root
}

fn step(list: &Checklist, code: &str) -> Step {
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.find(|step| step.code == code).unwrap().clone()
}

fn grid(step: &Step) -> Grid {
    step.grid(step.answer.value.as_ref()).unwrap()
}

fn id(step: &Step, place: &str) -> CellId {
    let column = usize::from(place.as_bytes()[0] - b'A');
    let row: usize = place[1..].parse().unwrap();
    grid(step).rows[row - 1].cells[column].id.clone()
}

/// Types in cells of the table `code` of the first of `lists`, as an author does.
fn write(lists: &[&Path], code: &str, cells: &[(&str, &str)]) {
    let style = NumberStyle::default();
    for (place, typed) in cells {
        let held: Vec<Checklist> = lists
            .iter()
            .map(|list| load_checklist(list).unwrap())
            .collect();
        let book = Book::of_lists(&held);
        let step = step(&held[0], code);
        let cell = id(&step, place);
        let text = if typed.starts_with('=') {
            book.read(&step.id, &cell, typed, &style).unwrap()
        } else {
            style.stored(typed, None)
        };
        let edit = TableEdit::Write(vec![(cell, text)]);
        edit_table(lists[0], &step.id, &[edit], &me()).unwrap();
    }
}

fn figure(lists: &[&Path], code: &str, place: &str) -> Figure {
    let held: Vec<Checklist> = lists
        .iter()
        .map(|list| load_checklist(list).unwrap())
        .collect();
    let step = step(&held[0], code);
    let results = Book::of_lists(&held).work_out(&[&step.id], &Hidden::default());
    let mut grid = grid(&step);
    results.put_in(&step.id, &mut grid);
    grid.cell(&id(&step, place)).unwrap().figure.clone()
}

fn shown(lists: &[&Path], code: &str, place: &str) -> String {
    figure(lists, code, place).shown(None, &NumberStyle::default())
}

/// The formula in a cell as it is typed.
fn typed(lists: &[&Path], code: &str, place: &str, style: &NumberStyle) -> String {
    let held: Vec<Checklist> = lists
        .iter()
        .map(|list| load_checklist(list).unwrap())
        .collect();
    let step = step(&held[0], code);
    let cell = id(&step, place);
    let text = grid(&step).cell(&cell).unwrap().text.clone();
    Book::of_lists(&held).typed(&step.id, &cell, &text, style)
}

const PLAIN: NumberStyle = NumberStyle {
    decimal: '.',
    group: ',',
    order: arke_project::DateOrder::DayMonthYear,
    date: '/',
};
const GREEK: NumberStyle = NumberStyle {
    decimal: ',',
    group: '.',
    ..PLAIN
};

#[test]
fn materiality_is_worked_out_and_used_in_other_tables() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let planning = list(&root, "Planning", &["MAT-004"]);
    let loans = list(&root, "Loans", &["LOA-001"]);
    write(
        &[&planning],
        "MAT-004",
        &[
            ("B1", "2,400,000"),
            ("B2", "5%"),
            ("B3", "75%"),
            ("B4", "=B1*B2"),
            ("B5", "=B4*B3"),
        ],
    );
    assert_eq!(shown(&[&planning], "MAT-004", "B4"), "120000");
    assert_eq!(shown(&[&planning], "MAT-004", "B5"), "90000");
    let both: [&Path; 2] = [&loans, &planning];
    write(
        &both,
        "LOA-001",
        &[
            ("A1", "95000"),
            ("B1", "='MAT-004'!B5"),
            ("C1", "=IF(A1>mat-004!$b$5, \"Test\", \"Pass\")"),
            ("D1", "='MAT-004'!B2"),
        ],
    );
    assert_eq!(shown(&both, "LOA-001", "B1"), "90000");
    assert_eq!(shown(&both, "LOA-001", "C1"), "Test");
    // What a cell is simply taken from says how it is written.
    assert_eq!(shown(&both, "LOA-001", "D1"), "5%");
    assert_eq!(
        typed(&both, "LOA-001", "C1", &PLAIN),
        "=IF(A1>'MAT-004'!$B$5, \"Test\", \"Pass\")"
    );
    // Without that checklist there is no wrong number, but word of what is missing.
    assert_eq!(
        figure(&[&loans], "LOA-001", "B1"),
        Figure::Fault(Fault::NoTable)
    );
    assert!(Book::of_lists([&load_checklist(&loans).unwrap()]).needs_more());
}

#[test]
fn formulas_follow_their_cells() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Sums", &["T"]);
    let on: [&Path; 1] = [&path];
    write(
        &on,
        "T",
        &[
            ("A1", "1"),
            ("A2", "2"),
            ("A3", "3"),
            ("A4", "=SUM(A1:A3)"),
            ("B1", "=A3*2"),
        ],
    );
    let edit = |edits: &[TableEdit]| {
        let step = step(&load_checklist(&path).unwrap(), "T");
        edit_table(&path, &step.id, edits, &me()).unwrap();
    };
    let at = |place: &str| id(&step(&load_checklist(&path).unwrap(), "T"), place);
    let beside = at("A2").row;
    edit(&[TableEdit::InsertRow {
        beside,
        after: false,
    }]);
    write(&on, "T", &[("A2", "10")]);
    assert_eq!(shown(&on, "T", "A5"), "16");
    assert_eq!(typed(&on, "T", "A5", &PLAIN), "=SUM(A1:A4)");
    // The last row of the sum goes: it adds up those that are left.
    edit(&[TableEdit::DeleteRows(vec![at("A4").row])]);
    assert_eq!(typed(&on, "T", "A4", &PLAIN), "=SUM(A1:A3)");
    assert_eq!(shown(&on, "T", "A4"), "13");
    assert_eq!(figure(&on, "T", "B1"), Figure::Fault(Fault::CellGone));
    // A formula of the author's is locked; another one in its place leaves it as it is.
    let now = step(&load_checklist(&path).unwrap(), "T");
    assert!(!grid(&now).cell(&id(&now, "A4")).unwrap().is_open());
}

#[test]
fn a_formula_is_copied_with_what_it_takes() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Copy", &["T"]);
    let on: [&Path; 1] = [&path];
    write(&on, "T", &[("C1", "=A1*$B$1+A$2")]);
    let held = load_checklist(&path).unwrap();
    let step = step(&held, "T");
    let book = Book::of_lists([&held]);
    let from = id(&step, "C1");
    let text = grid(&step).cell(&from).unwrap().text.clone();
    let copied = |to: &str| {
        let to = id(&step, to);
        let text = book.copied(&step.id, &text, &from, &to);
        book.typed(&step.id, &to, &text, &PLAIN)
    };
    assert_eq!(copied("C3"), "=A3*$B$1+A$2");
    assert_eq!(copied("D1"), "=B1*$B$1+B$2");
    assert_eq!(copied("B1"), "=#REF!*$B$1+#REF!");
}

#[test]
fn rows_of_users_count_in_the_sums() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Rows", &["T"]);
    let on: [&Path; 1] = [&path];
    write(
        &on,
        "T",
        &[
            ("C2", "=A2*B2"),
            ("C3", "=A3*B3"),
            ("A4", "Total"),
            ("C4", "=SUM(C2:C3)"),
        ],
    );
    let mut held = load_checklist(&path).unwrap();
    let mut step = step(&held, "T");
    let table = step.table.clone().unwrap();
    let mut entries = TableEntries::default();
    let row = |place: &str| id(&step, place).row;
    let new = entries.add_row(&table, &row("A3"), true).unwrap();
    let newer = entries.add_row(&table, &new, true).unwrap();
    for (row, factor) in [
        (row("A2"), "2"),
        (row("A3"), "3"),
        (new.clone(), "4"),
        (newer, "5"),
    ] {
        for (column, text) in [("A1", factor), ("B1", "10")] {
            let cell = CellId::new(&row, &id(&step, column).column);
            assert!(entries.write(&table, &cell, text));
        }
    }
    // One row above the sum's first belongs to it as well.
    let above = entries.add_row(&table, &row("A2"), false).unwrap();
    for column in ["A1", "B1"] {
        let cell = CellId::new(&above, &id(&step, column).column);
        assert!(entries.write(&table, &cell, "1"));
    }
    let total = id(&step, "C4");
    let own = CellId::new(&new, &total.column);
    let step_id = step.id.clone();
    let mut worked = |entries: &TableEntries| {
        step.answer.value = Some(AnswerValue::Table(entries.clone()));
        held.groups
            .iter_mut()
            .flat_map(|group| &mut group.steps)
            .for_each(|held| {
                if held.id == step.id {
                    held.clone_from(&step);
                }
            });
        Book::of_lists([&held]).work_out(&[&step.id], &Hidden::default())
    };
    let results = worked(&entries);
    assert_eq!(
        results.figure(&step_id, &own),
        Some(&Figure::Number(40., Shape::General))
    );
    assert_eq!(
        results.figure(&step_id, &total),
        Some(&Figure::Number(141., Shape::General))
    );
    // Deleted rows are left out, and are nothing to complain about.
    let gone = [row_of(&table, 1), row_of(&table, 2), new];
    assert_eq!(entries.delete_rows(&table, &gone), 3);
    assert_eq!(
        worked(&entries).figure(&step_id, &total),
        Some(&Figure::Number(51., Shape::General))
    );
}

fn row_of(table: &arke_project::Table, ix: usize) -> String {
    table.rows[ix].id.clone()
}

#[test]
fn faults_say_what_is_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Faults", &["T"]);
    let on: [&Path; 1] = [&path];
    write(
        &on,
        "T",
        &[
            ("A1", "=1/0"),
            ("A2", "=B2"),
            ("B2", "=A2+1"),
            ("A3", "=\"a\"+1"),
            ("A4", "=IFERROR(A1,7)"),
            ("A5", "=0.1+0.2"),
            ("A6", "=D6"),
            ("B1", "=NA()"),
            ("B3", "=1=1"),
        ],
    );
    let fault = |place| figure(&on, "T", place);
    assert_eq!(fault("A1"), Figure::Fault(Fault::Zero));
    assert_eq!(fault("A2"), Figure::Fault(Fault::Circle));
    assert_eq!(fault("A3"), Figure::Fault(Fault::Value));
    assert_eq!(fault("B1"), Figure::Fault(Fault::NotAvailable));
    assert_eq!(shown(&on, "T", "A4"), "7");
    assert_eq!(shown(&on, "T", "A5"), "0.3");
    assert_eq!(shown(&on, "T", "A6"), "0");
    assert_eq!(shown(&on, "T", "B3"), "TRUE");
}

#[test]
fn what_cannot_be_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Bad", &["T", "O'Neil"]);
    let held = load_checklist(&path).unwrap();
    let book = Book::of_lists([&held]);
    let step = step(&held, "T");
    let cell = id(&step, "D6");
    let read = |typed: &str| book.read(&step.id, &cell, typed, &PLAIN);
    assert_eq!(read("=A7"), Err(BadFormula::NoCell("A7".into())));
    assert_eq!(read("=SUM(A1:E2)"), Err(BadFormula::NoCell("E2".into())));
    assert_eq!(read("='X-1'!A1"), Err(BadFormula::NoTable("X-1".into())));
    assert_eq!(
        read("=benchmark*2"),
        Err(BadFormula::NoWord("benchmark".into()))
    );
    assert_eq!(read("=SUM(A:A)"), Err(BadFormula::NoWord("A".into())));
    for typed in [
        "=SUM(1:2)",
        "=1+",
        "=",
        "=(1",
        "=SUM(A1",
        "=\"a",
        "=[1]A1",
        "=A1 A2 A3(",
    ] {
        assert!(read(typed).is_err(), "{typed}");
    }
    assert_eq!(read("=NOPE(1)"), Err(BadFormula::NoFunction));
    assert_eq!(read("=A1:A3*2"), Err(BadFormula::ManyValues));
    // Up to where it is refused, the engine gets through.
    for long in [
        format!("=1{}", "+1".repeat(1990)),
        format!("={}1", "-".repeat(3990)),
    ] {
        assert!(read(&long).is_ok());
    }
    let refused = read(&format!("=1{}", "+1".repeat(2100))).err();
    assert_eq!(refused, Some(BadFormula::TooLong));
    let deep = format!("={}1{}", "(".repeat(100), ")".repeat(100));
    assert_eq!(read(&deep), Err(BadFormula::TooLong));
    for typed in [
        "=A1",
        "=-$A1*(B$2+1.5)%",
        "=SUM(A1:B3, 'O''Neil'!C2)",
        "=IF(A1>=2, \"B7; 1.5\", LOG10(5))",
        "=1.5E+3*TRUE",
        "=A1&\" EUR\"",
    ] {
        let kept = read(typed).unwrap_or_else(|bad| panic!("{typed}: {bad:?}"));
        assert_eq!(book.typed(&step.id, &cell, &kept, &PLAIN), typed);
    }
    // With a comma in numbers, `;` is between values. Both are understood.
    let greek = |typed: &str| book.read(&step.id, &cell, typed, &GREEK).unwrap();
    let kept = greek("=ROUND(A1*1,5;2)");
    assert_eq!(kept, read("=ROUND(A1*1.5,2)").unwrap());
    assert_eq!(
        book.typed(&step.id, &cell, &kept, &GREEK),
        "=ROUND(A1*1,5;2)"
    );
    assert_eq!(greek("=ROUND(A1, 2)"), read("=ROUND(A1, 2)").unwrap());
}

#[test]
fn a_copied_checklist_takes_from_its_own_tables() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "First", &["SRC", "USE"]);
    write(&[&path], "SRC", &[("A1", "5")]);
    write(&[&path], "USE", &[("A1", "=SRC!A1*2")]);
    let copy = path.with_file_name("Second.list");
    copy_checklist(&path, &copy, &me()).unwrap();
    write(&[&copy], "SRC", &[("A1", "50")]);
    let both: [&Path; 2] = [&copy, &path];
    assert_eq!(shown(&both, "USE", "A1"), "100");
    assert_eq!(shown(&[&path, &copy], "USE", "A1"), "10");
    assert_eq!(typed(&both, "USE", "A1", &PLAIN), "='SRC'!A1*2");
    // Another checklist has to say which of the two it means.
    let third = list(&root, "Third", &["ALL"]);
    let all: [&Path; 3] = [&third, &path, &copy];
    write(
        &all,
        "ALL",
        &[("A1", "='[First]SRC'!A1"), ("A2", "='[First]SRC (2)'!A1")],
    );
    assert_eq!(
        (shown(&all, "ALL", "A1"), shown(&all, "ALL", "A2")),
        ("5".into(), "50".into())
    );
}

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
    Actor, AnswerType, AnswerValue, BadFormula, Book, CellId, Checklist, Fault, Figure, Grid,
    Hidden, NumberStyle, Shape, Step, TableEdit, TableEntries, add_table_step, copy_checklist,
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
fn what_takes_from_a_checklist_that_cannot_be_read_has_no_result() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let planning = list(&root, "Planning", &["MAT-004"]);
    let loans = list(&root, "Loans", &["LOA-001"]);
    write(&[&planning], "MAT-004", &[("B1", "500")]);
    write(
        &[&loans, &planning],
        "LOA-001",
        &[
            ("A1", "7"),
            ("B1", "='MAT-004'!B1"),
            ("B2", "=IFERROR('MAT-004'!B1, 0)"),
            ("B3", "=B2+1"),
            ("B4", "=A1+1"),
        ],
    );
    // The sum of all with a tag would only be too small.
    let step = step(&load_checklist(&loans).unwrap(), "LOA-001");
    let sum = TableEdit::Write(vec![(id(&step, "C1"), "=SUM(⟦#1⟧)".into())]);
    edit_table(&loans, &step.id, &[sum], &me()).unwrap();
    let held = load_checklist(&loans).unwrap();
    let book = Book::of_lists([&held]);
    let all = |book: &Book| {
        let results = book.work_out(&[&step.id], &Hidden::default());
        let figure = |place| {
            results
                .figure(&step.id, &id(&step, place))
                .cloned()
                .unwrap()
        };
        ["B1", "B2", "B3", "C1", "B4"].map(figure)
    };
    let number = |number| Figure::Number(number, Shape::General);
    let [gone, no_tag] = [Fault::NoTable, Fault::TagGone].map(Figure::Fault);
    assert_eq!(
        all(&book),
        [gone, number(0.), number(1.), no_tag, number(8.)]
    );
    let book = book.with_unread(true);
    let unread = || Figure::Fault(Fault::ListUnread);
    assert_eq!(
        all(&book),
        [unread(), unread(), unread(), unread(), number(8.)]
    );

    // Nor can what it takes be lost by typing on in it.
    let cell = id(&step, "B1");
    let formula = grid(&step).cell(&cell).unwrap().text.clone();
    let typed = book.typed(&step.id, &cell, &formula, &PLAIN);
    let read = |typed: &str| book.read(&step.id, &cell, typed, &PLAIN);
    assert_eq!(read(&format!("{typed}+1")), Err(BadFormula::ListUnread));
    assert!(read("=A1+1").is_ok());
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

#[test]
fn a_share_is_of_the_whole_with_the_rows_of_users() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Shares", &["T"]);
    let on: [&Path; 1] = [&path];
    write(
        &on,
        "T",
        &[
            ("B2", "=A2/SUM(A$2:A$3)"),
            ("B3", "=A3/SUM(A$2:A$3)"),
            ("C2", "=SUM(A$2:A2)"),
            ("C3", "=SUM(A$2:A3)"),
        ],
    );
    let mut held = load_checklist(&path).unwrap();
    let mut step = step(&held, "T");
    let table = step.table.clone().unwrap();
    let mut entries = TableEntries::default();
    let first = id(&step, "A2").row;
    let last = id(&step, "A3").row;
    let new = entries.add_row(&table, &last, true).unwrap();
    let rows = [first, last, new];
    for (row, text) in rows.iter().zip(["1", "2", "5"]) {
        let cell = CellId::new(row, &id(&step, "A1").column);
        assert!(entries.write(&table, &cell, text));
    }
    step.answer.value = Some(AnswerValue::Table(entries));
    let steps = held.groups.iter_mut().flat_map(|group| &mut group.steps);
    for held in steps.filter(|held| held.id == step.id) {
        held.clone_from(&step);
    }
    let book = Book::of_lists([&held]);
    let results = book.work_out(&[&step.id], &Hidden::default());
    let column = |name: &str| -> Vec<f64> {
        let column = id(&step, name).column;
        let cells = rows.iter().map(|row| CellId::new(row, &column));
        cells
            .map(|cell| match results.figure(&step.id, &cell) {
                Some(Figure::Number(number, _)) => *number,
                other => panic!("{other:?}"),
            })
            .collect()
    };
    assert_eq!(column("B1"), [0.125, 0.25, 0.625]);
    assert_eq!(column("C1"), [1., 3., 8.], "a running sum ends in its row");
}

#[test]
fn a_formula_that_is_cut_out_still_takes_what_it_took() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Cut", &["T"]);
    let on: [&Path; 1] = [&path];
    write(&on, "T", &[("C1", "=A1*$B$1+SUM(A1:B1)")]);
    let held = load_checklist(&path).unwrap();
    let step = step(&held, "T");
    let book = Book::of_lists([&held]);
    let from = id(&step, "C1");
    let text = grid(&step).cell(&from).unwrap().text.clone();
    let cut = |with: &[&str], to: &str| {
        let to = id(&step, to);
        let with: Vec<CellId> = with.iter().map(|name| id(&step, name)).collect();
        let with: Vec<&CellId> = with.iter().collect();
        let text = book.carried(&step.id, &text, (&from, &to), &with);
        book.typed(&step.id, &to, &text, &PLAIN)
    };
    assert_eq!(cut(&["C1"], "C3"), "=A1*$B$1+SUM(A1:B1)");
    // What goes along is taken from where it goes.
    assert_eq!(cut(&["A1", "B1", "C1"], "C3"), "=A3*$B$3+SUM(A3:B3)");
    assert_eq!(cut(&["B1", "C1"], "C3"), "=A1*$B$3+SUM(A1:B1)");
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

/// With the keyboard in Greek or Russian, the same keys give letters that look the same.
#[test]
fn cells_can_be_typed_with_letters_that_look_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let held = load_checklist(&list(&root, "Greek", &["T"])).unwrap();
    let book = Book::of_lists([&held]);
    let step = step(&held, "T");
    let read = |typed: &str| book.read(&step.id, &id(&step, "D6"), typed, &PLAIN);
    for typed in [
        "=\u{391}1+\u{392}2",
        "=\u{3b1}1+$\u{392}$2",
        "=\u{410}1+\u{412}2",
    ] {
        let plain = read(if typed.contains('$') {
            "=A1+$B$2"
        } else {
            "=A1+B2"
        });
        assert_eq!(read(typed), Ok(plain.unwrap()), "{typed}");
    }
    let sum = read("=SUM(\u{391}1:\u{392}2)");
    assert_eq!(sum, read("=SUM(A1:B2)"));
    let word = "\u{394}1".to_owned();
    assert_eq!(read(&format!("={word}")), Err(BadFormula::NoWord(word)));
}

/// The engine would work out what is first, and say nothing of the rest.
#[test]
fn a_formula_with_something_left_behind_it_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let held = load_checklist(&list(&root, "Bad", &["T"])).unwrap();
    let book = Book::of_lists([&held]);
    let step = step(&held, "T");
    for more in [
        "=1 000",
        "=1,000.5",
        "=1.000,5",
        "=A1 A2",
        "=A1 \"a\"",
        "=SUM(A1:A2) SUM(B1:B2)",
        "=2(3)",
        "=A1|A2",
        "=A1 #N/A",
    ] {
        let read = book.read(&step.id, &id(&step, "D6"), more, &PLAIN);
        assert_eq!(read, Err(BadFormula::Unreadable), "{more}");
    }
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
    for unfinished in ["=1+", "=SUM(A1:B2)*", "==1", "=ROUND(SUM(A1:B2)*C2,0)+"] {
        let bad = read(unfinished);
        assert_eq!(bad, Err(BadFormula::Unreadable), "{unfinished}");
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
    // In a cell 1.000 is a thousand here. In a formula it would be 1.
    let refused = |typed: &str| book.read(&step.id, &cell, typed, &GREEK).err();
    for (typed, meant) in [
        ("=1.000*2", "1000"),
        ("=A1+12.345", "12345"),
        ("=ROUND(1.000.000,5;0)", "1000000"),
    ] {
        let meant = BadFormula::Grouped(meant.into());
        assert_eq!(refused(typed), Some(meant), "{typed}");
    }
    for typed in ["=A1*1.5", "=A1*0.125", "=A1*1.2345", "=1234.567", "=1000,5"] {
        assert_eq!(refused(typed), None, "{typed}");
    }
    // A list of numbers keeps `,` between them, and a dot can be part of a function's name.
    for typed in [
        "=SUM({10,20,30})*A1",
        "=LOOKUP(A1,{0,50,100},{1.5,2,3})",
        "=SUM({1,2;3,4})+1.5",
        "=T.DIST.2T(A1,10)*0.5",
    ] {
        let kept = read(typed).unwrap_or_else(|bad| panic!("{typed}: {bad:?}"));
        let shown = book.typed(&step.id, &cell, &kept, &GREEK);
        let again = book.read(&step.id, &cell, &shown, &GREEK);
        assert_eq!(again, Ok(kept), "{typed} is shown as {shown}");
    }
    // A number that begins with its point gets a digit before the comma, which would be the one
    // between two values.
    for (typed, shown, again) in [
        ("=MAX(A1,.5)", "=MAX(A1;0,5)", "=MAX(A1,0.5)"),
        ("=A1*.5+.25", "=A1*0,5+0,25", "=A1*0.5+0.25"),
        ("=.5", "=0,5", "=0.5"),
        ("=A1&\".5\"", "=A1&\".5\"", "=A1&\".5\""),
        ("=SUM({.5,2})", "=SUM({.5,2})", "=SUM({.5,2})"),
    ] {
        let kept = read(typed).unwrap_or_else(|bad| panic!("{typed}: {bad:?}"));
        assert_eq!(book.typed(&step.id, &cell, &kept, &GREEK), shown);
        assert_eq!(greek(shown), read(again).unwrap(), "{typed}");
    }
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

/// Adds a step without a table, answered with `value`.
fn ask(path: &Path, code: &str, kind: AnswerType, value: Option<AnswerValue>) {
    let made = arke_project::add_step(path, None, &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap();
    update_step(path, &step.id, code, "Ask", kind, &me()).unwrap();
    let given = arke_project::StepPatch {
        step_id: step.id.clone(),
        value,
        comment: String::new(),
        complete: false,
        expected_revision: load_checklist(path)
            .unwrap()
            .step(&step.id)
            .unwrap()
            .answer
            .revision,
    };
    arke_project::save_answers(path, &[given], &me()).unwrap();
}

#[test]
fn formulas_take_the_answers_of_steps_without_a_table() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let own = list(&root, "Materiality", &["MAT"]);
    let other = list(&root, "Planning", &[]);
    let text = |text: &str| Some(AnswerValue::Text(text.into()));
    ask(&own, "BASE-1", AnswerType::Text, text("€ 1.250.000,50"));
    ask(&own, "NOTE", AnswerType::Text, text("about 5"));
    ask(&own, "NONE", AnswerType::Text, None);
    let yes = Some(AnswerValue::Choice("yes".into()));
    ask(&other, "RISK", AnswerType::YesNoNa, yes);
    let lists = [own.as_path(), other.as_path()];
    write(
        &lists,
        "MAT",
        &[
            ("A1", "='BASE-1'!ANSWER*2%"),
            ("A2", "=IF(RISK!answer=\"yes\",1,2)"),
            ("A3", "='NOTE'!ANSWER*2"),
            ("A4", "=NONE!ANSWER+1"),
        ],
    );
    assert_eq!(shown(&lists, "MAT", "A1"), "25000.01");
    assert_eq!(shown(&lists, "MAT", "A2"), "1");
    assert_eq!(
        figure(&lists, "MAT", "A3"),
        Figure::Fault(Fault::Value),
        "words are no number"
    );
    assert_eq!(shown(&lists, "MAT", "A4"), "1", "no answer is nothing");
    assert_eq!(
        typed(&lists, "MAT", "A2", &GREEK),
        "=IF('RISK'!ANSWER=\"yes\";1;2)"
    );
    // The answer stays the same one wherever the formula or the step's code goes.
    let edit = {
        let held = [load_checklist(&own).unwrap()];
        let step = step(&held[0], "MAT");
        let (from, to) = (id(&step, "A1"), id(&step, "B3"));
        let text = grid(&step).cell(&from).unwrap().text.clone();
        let text = Book::of_lists(&held).copied(&step.id, &text, &from, &to);
        (step.id, TableEdit::Write(vec![(to, text)]))
    };
    edit_table(&own, &edit.0, &[edit.1], &me()).unwrap();
    assert_eq!(shown(&lists, "MAT", "B3"), "25000.01");
    let asked = step(&load_checklist(&own).unwrap(), "BASE-1");
    update_step(&own, &asked.id, "SALES", "Ask", AnswerType::Text, &me()).unwrap();
    assert_eq!(typed(&lists, "MAT", "B3", &PLAIN), "='SALES'!ANSWER*2%");
    // A copy takes from its own steps.
    let copy = docs_dir(&root).join("Copy.list");
    copy_checklist(&own, &copy, &me()).unwrap();
    let lists = [copy.as_path(), own.as_path(), other.as_path()];
    assert_eq!(typed(&lists, "MAT", "B3", &PLAIN), "='SALES'!ANSWER*2%");
    let held = [load_checklist(&own).unwrap()];
    let table = step(&held[0], "MAT");
    let book = Book::of_lists(&held);
    let read = |typed: &str| book.read(&table.id, &id(&table, "C1"), typed, &PLAIN);
    for typed in ["='SALES'!A1", "='SALES'!ANSWER:ANSWER"] {
        assert!(
            matches!(read(typed), Err(BadFormula::NoAnswer(_))),
            "{typed}"
        );
    }
    assert!(
        book.spot(&table.id, "SALES").is_none(),
        "no part of a table"
    );
}

#[test]
fn an_answer_is_a_number_if_it_reads_as_one() {
    for (answer, number) in [
        ("1500", 1500.),
        ("1,500", 1500.),
        ("1.500", 1500.),
        ("1,5", 1.5),
        ("1.50", 1.5),
        ("0,125", 0.125),
        ("1.234,5", 1234.5),
        ("1,234.567", 1234.567),
        ("1.234.567", 1_234_567.),
        ("-€ 12 000", -12000.),
        ("2,5%", 0.025),
        ("4.125%", 0.04125),
        ("4,125 %", 0.04125),
        ("(1,500)", -1500.),
        ("€ (1.500,25)", -1500.25),
        ("(€1,500)", -1500.),
        ("€-1,500", -1500.),
        ("\u{2212}3", -3.),
        ("5 %", 0.05),
        ("$3", 3.),
    ] {
        let Figure::Number(found, _) = Figure::answered(answer) else {
            panic!("{answer} is a number");
        };
        assert!((found - number).abs() < 1e-9, "{answer}: {found}");
    }
    assert!(matches!(
        Figure::answered("2026-12-31"),
        Figure::Number(_, Shape::Date)
    ));
    for text in [
        "12/2026",
        "1,23,4",
        "1.2.3",
        "five",
        "12 apples",
        "(1)(2)",
        "(-5)",
        "()",
        "-",
        "%",
        ".",
        "1e5",
        "12,34.5,6",
    ] {
        assert_eq!(Figure::answered(text), Figure::Text(text.into()));
    }
    assert_eq!(Figure::answered("  "), Figure::Empty);
}

#[test]
fn each_part_of_a_formula_says_what_it_comes_to() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let own = list(&root, "Materiality", &["MAT", "TM"]);
    let lists = [own.as_path()];
    write(&lists, "MAT", &[("A1", "10"), ("A2", "=A1*2"), ("A4", "x")]);
    write(&lists, "TM", &[("B1", "5%")]);
    let held = [load_checklist(&own).unwrap()];
    let table = step(&held[0], "MAT");
    let book = Book::of_lists(&held);
    let whole = "=SUM(A1:A3)*'TM'!B1";
    let part = |part: &str| {
        let cell = id(&table, "C1");
        let hidden = Hidden::default();
        let found = book.part(&table.id, &cell, [part, whole], &PLAIN, &hidden);
        found.map(|figures| {
            let shown = figures.iter().map(|figure| figure.shown(None, &PLAIN));
            shown.collect::<Vec<_>>().join("|")
        })
    };
    assert_eq!(part("A1:A4").unwrap(), "10|20||x");
    assert_eq!(part("SUM(A1:A3)").unwrap(), "30");
    assert_eq!(part("'TM'!B1").unwrap(), "5%");
    assert_eq!(part(whole).unwrap(), "1.5");
    assert_eq!(part("C1+1").unwrap(), "2.5", "itself, as it is written");
    assert_eq!(part("A2"), Ok("20".into()));
    assert!(part("SUM(").is_err());
    assert_eq!(part("A1:A3*2"), Err(BadFormula::ManyValues), "not one");
}

fn delete(path: &Path, code: &str, rows: &[usize], columns: &[usize]) {
    let table = step(&load_checklist(path).unwrap(), code).table.unwrap();
    let rows: Vec<String> = rows.iter().map(|ix| row_of(&table, *ix)).collect();
    let columns = columns.iter().map(|ix| table.columns[*ix].id.clone());
    let mut edits = Vec::new();
    if !rows.is_empty() {
        edits.push(TableEdit::DeleteRows(rows));
    }
    edits.extend(columns.map(|id| TableEdit::DeleteColumns(vec![id])));
    edit_table(
        path,
        &step(&load_checklist(path).unwrap(), code).id,
        &edits,
        &me(),
    )
    .unwrap();
}

#[test]
fn a_range_in_another_table_is_what_is_left_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let loans = list(&root, "Loans", &["LOA"]);
    let sums = list(&root, "Sums", &["SUM"]);
    let ones = ["A1", "A2", "A3", "A4", "A5", "A6"];
    let figures: Vec<(&str, &str)> = ones
        .into_iter()
        .zip(["1", "2", "4", "8", "16", "32"])
        .collect();
    write(&[&loans], "LOA", &figures);
    write(&[&loans], "LOA", &[("B2", "64"), ("C2", "128")]);
    let on: [&Path; 2] = [&sums, &loans];
    write(
        &on,
        "SUM",
        &[
            ("A1", "=SUM(LOA!A2:A5)"),
            ("A2", "=SUM(LOA!A5:A2)"),
            ("A3", "=SUM(LOA!A1:C3)"),
            ("A4", "=LOA!A5"),
            ("A5", "=SUM(LOA!$A$5:$A$6)"),
        ],
    );
    let says = |place: &str| (typed(&on, "SUM", place, &PLAIN), shown(&on, "SUM", place));
    let is = |range: &str, sum: &str| (format!("=SUM('LOA'!{range})"), sum.to_owned());

    // The last one, then the first one.
    delete(&loans, "LOA", &[4], &[]);
    assert_eq!(says("A1"), is("A2:A4", "14"));
    assert_eq!(says("A2"), is("A2:A4", "14"));
    assert_eq!(says("A5"), is("$A$5:$A$5", "32"));
    // One cell is not what is left of anything.
    assert_eq!(shown(&on, "SUM", "A4"), "#REF!");
    delete(&loans, "LOA", &[1], &[]);
    assert_eq!(says("A1"), is("A2:A3", "12"));
    // Columns alike.
    delete(&loans, "LOA", &[], &[2]);
    assert_eq!(says("A3"), is("A1:B2", "5"));
    // One after the other, until nothing is left.
    delete(&loans, "LOA", &[2], &[]);
    assert_eq!(says("A1"), is("A2:A2", "4"));
    delete(&loans, "LOA", &[1], &[]);
    assert_eq!(shown(&on, "SUM", "A1"), "#REF!");
    // What comes in its place is not in it.
    let table = step(&load_checklist(&loans).unwrap(), "LOA");
    let beside = row_of(table.table.as_ref().unwrap(), 0);
    let after = true;
    edit_table(
        &loans,
        &table.id,
        &[TableEdit::InsertRow { beside, after }],
        &me(),
    )
    .unwrap();
    assert_eq!(shown(&on, "SUM", "A1"), "#REF!");
}

#[test]
fn a_formula_of_a_user_keeps_what_is_left_of_its_range() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let path = list(&root, "Loans", &["LOA"]);
    let on: [&Path; 1] = [&path];
    write(&on, "LOA", &[("A1", "1"), ("A2", "2"), ("A3", "4")]);
    let mut list = load_checklist(&path).unwrap();
    let table = step(&list, "LOA").table.unwrap();
    let mut entries = TableEntries::default();
    let one = entries.add_row(&table, &row_of(&table, 5), true).unwrap();
    let two = entries.add_row(&table, &one, true).unwrap();
    let column = |ix: usize| table.columns[ix].id.clone();
    let cell = |row: &str, ix: usize| CellId::new(row, &column(ix));
    entries.cells.insert(cell(&one, 0), "8".into());
    entries.cells.insert(cell(&two, 0), "16".into());
    let total = cell(&row_of(&table, 0), 1);
    let put = |list: &mut Checklist, entries: &TableEntries| {
        let steps = list.groups.iter_mut().flat_map(|group| &mut group.steps);
        for step in steps.filter(|step| step.code == "LOA") {
            step.answer.value = Some(AnswerValue::Table(entries.clone()));
        }
    };
    let sums = |list: &Checklist| {
        let step = step(list, "LOA");
        let book = Book::of_lists([list]);
        let mut grid = grid(&step);
        let text = grid.cell(&total).unwrap().text.clone();
        let typed = book.typed(&step.id, &total, &text, &PLAIN);
        let results = book.work_out(&[&step.id], &Hidden::default());
        results.put_in(&step.id, &mut grid);
        let figure = grid.cell(&total).unwrap().figure.clone();
        (typed, figure.shown(None, &PLAIN))
    };
    let is = |range: &str, sum: &str| (format!("=SUM({range})"), sum.to_owned());
    put(&mut list, &entries);
    let id = step(&list, "LOA").id;
    let text = Book::of_lists([&list])
        .read(&id, &total, "=SUM(A2:A8)", &PLAIN)
        .unwrap();
    entries.cells.insert(total.clone(), text);
    put(&mut list, &entries);
    assert_eq!(sums(&list), is("A2:A8", "30"));

    // The row that the user added, on one side of a merge.
    let base = entries.clone();
    assert_eq!(entries.delete_rows(&table, &[two]), 1);
    put(&mut list, &entries);
    assert_eq!(sums(&list), is("A2:A7", "14"));
    let (merged, clash) = TableEntries::merged(&base, &entries, &base);
    assert!(!clash);
    put(&mut list, &merged);
    assert_eq!(sums(&list), is("A2:A7", "14"));
    let kept = serde_json::to_string(&list).unwrap();
    assert_eq!(
        sums(&serde_json::from_str(&kept).unwrap()),
        is("A2:A7", "14")
    );

    // Then the other one, and the author takes the first row of the range out.
    assert_eq!(entries.delete_rows(&table, &[one]), 1);
    put(&mut list, &entries);
    assert_eq!(sums(&list), is("A2:A6", "6"));
    let edit = TableEdit::DeleteRows(vec![row_of(&table, 1)]);
    let steps = list.groups.iter_mut().flat_map(|group| &mut group.steps);
    let mut tables = steps.filter_map(|step| step.table.as_mut());
    tables.next().unwrap().edit(&edit).unwrap();
    assert_eq!(sums(&list), is("A2:A5", "4"));
}

#[test]
fn a_formula_is_copied_with_what_is_left_of_its_range() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let loans = list(&root, "Loans", &["LOA"]);
    let sums = list(&root, "Sums", &["SUM"]);
    let on: [&Path; 2] = [&sums, &loans];
    write(&on, "SUM", &[("A1", "=SUM(LOA!A1:A4)")]);
    delete(&loans, "LOA", &[3], &[]);
    let held = [&sums, &loans].map(|path| load_checklist(path).unwrap());
    let step = step(&held[0], "SUM");
    let (from, to) = (id(&step, "A1"), id(&step, "A2"));
    let text = grid(&step).cell(&from).unwrap().text.clone();
    let book = Book::of_lists(&held);
    let copied = book.copied(&step.id, &text, &from, &to);
    assert_eq!(
        book.typed(&step.id, &to, &copied, &PLAIN),
        "=SUM('LOA'!A2:A4)"
    );
}

/// Someone types a zero too many, or a checklist comes from elsewhere with a formula that nobody
/// could type here.
#[test]
fn a_formula_that_takes_too_much_is_a_fault_and_the_others_go_on() {
    let dir = tempfile::tempdir().unwrap();
    let list = list(&root(dir.path()), "Large", &["LAR-001"]);
    let cells = [
        ("A1", "100000000000000"),
        ("B1", "=FACT(A1)"),
        ("B2", "=COMBIN(A1,A1/2)"),
        ("B3", "=A1/2"),
        (
            "B4",
            "=LEN(SUBSTITUTE(REPT(\"a\",32000),\"a\",REPT(\"b\",32000)))",
        ),
    ];
    write(&[&list], "LAR-001", &cells);
    let table = step(&load_checklist(&list).unwrap(), "LAR-001");
    let endless = "=LET(f,LAMBDA(g,n,g(g,n+1)),f(f,1))".to_owned();
    let edit = TableEdit::Write(vec![(id(&table, "B5"), endless)]);
    edit_table(&list, &table.id, &[edit], &me()).unwrap();
    let figure = |place| figure(&[&list], "LAR-001", place);
    assert_eq!(figure("B1"), Figure::Fault(Fault::Number));
    assert_eq!(figure("B2"), Figure::Fault(Fault::Number));
    assert!(matches!(figure("B3"), Figure::Number(5e13, _)));
    assert_eq!(figure("B4"), Figure::Fault(Fault::TooMuch));
    assert_eq!(figure("B5"), Figure::Fault(Fault::TooMuch));
    write(&[&list], "LAR-001", &[("A1", "10")]);
    assert_eq!(shown(&[&list], "LAR-001", "B1"), "3628800");
}

#[test]
fn what_functions_look_for_is_typed_like_in_cells() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let list = list(&root, "Audit", &["A-1"]);
    let greek = NumberStyle {
        decimal: ',',
        group: '.',
        ..NumberStyle::default()
    };
    let held = load_checklist(&list).unwrap();
    let step = step(&held, "A-1");
    let (book, cell) = (Book::of_lists([&held]), id(&step, "C1"));
    for (written, stored, again) in [
        ("=COUNTIF(A1:A3;\">0,5\")", ">0.5", ">0,5"),
        ("=COUNTIF(A1:A3;\">= 1.234,5\")", ">=1234.5", ">=1234,5"),
        ("=SUMIF(A1:A3;\"<>5,5%\";B1:B3)", "<>5.5%", "<>5,5%"),
        (
            "=COUNTIF(A1:A3;\"<1/2/2026\")",
            "<2026-02-01",
            "<01/02/2026",
        ),
        ("=YEAR(\"31/12/2026\")", "2026-12-31", "31/12/2026"),
        // Beside a sign they are numbers as well.
        ("=\"1/2/2026\"+0", "2026-02-01", "01/02/2026"),
        ("=A1 - \"1/2/2026\"", "2026-02-01", "01/02/2026"),
        ("=\"0,5\" * 2", "0.5", "0,5"),
        ("=A1-1&\"0,5\"", "0,5", "0,5"),
        // These are no numbers, or for a function that only takes texts.
        ("=COUNTIF(A1:A3;\"0,5 \"\"\")", "0,5 ", "0,5 "),
        ("=COUNTIF(A1:A3;\">007\")", ">007", ">007"),
        ("=IF(COUNTIF(A1:A3;1)=1;\"0,5\";\"1/2/2026\")", "0,5", "0,5"),
    ] {
        let read = book.read(&step.id, &cell, written, &greek).unwrap();
        assert!(read.contains(&format!("\"{stored}\"")), "{read}");
        let shown = book.typed(&step.id, &cell, &read, &greek);
        assert!(shown.contains(&format!("\"{again}\"")), "{shown}");
        // Opened and left, it stays as it is.
        let read_again = book.read(&step.id, &cell, &shown, &greek);
        assert_eq!(read_again.as_ref(), Ok(&read));
        // Others see it as they write.
        let shown = book.typed(&step.id, &cell, &read, &NumberStyle::default());
        let other = book.read(&step.id, &cell, &shown, &NumberStyle::default());
        assert_eq!(other, Ok(read));
    }
}

#[test]
fn true_that_is_typed_counts_as_true() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let list = list(&root, "Audit", &["A-1"]);
    let lists = [&*list];
    write(
        &lists,
        "A-1",
        &[
            ("A1", "TRUE"),
            ("A2", "FALSE"),
            ("B1", "=AND(A1,A2)"),
            ("B2", "=IF(A1,\"yes\",\"no\")"),
            ("B3", "=COUNTIF(A1:A2,TRUE)"),
            ("A3", "'TRUE"),
            ("B4", "=ISTEXT(A3)"),
        ],
    );
    assert_eq!(shown(&lists, "A-1", "B1"), "FALSE");
    assert_eq!(shown(&lists, "A-1", "B2"), "yes");
    assert_eq!(shown(&lists, "A-1", "B3"), "1");
    // With the mark of a text it is one.
    assert_eq!(shown(&lists, "A-1", "B4"), "TRUE");
}

#[test]
fn lists_of_results_are_searched_as_lists_that_are_typed() {
    let dir = tempfile::tempdir().unwrap();
    let root = root(dir.path());
    let list = list(&root, "Audit", &["A-1"]);
    let lists = [&*list];
    write(
        &lists,
        "A-1",
        &[
            ("A1", "=4.35*100"),
            ("A2", "435"),
            ("A3", "'1/2/2026"),
            ("B1", "=COUNTIF(A1:A4,435)"),
            ("B2", "=COUNTIF(A1:A4,\"=\")"),
            // Nobody knows whether it is January or February.
            ("B3", "=A3+0"),
            // It counts itself.
            ("B4", "=COUNTIF(B1:B4,\">0\")"),
            ("C1", "=IF(A2>1,\"Yes\",\"No\")"),
            ("C2", "No"),
            ("C4", "=COUNTIF(C1:C3,\"<>\"&C1)"),
        ],
    );
    assert_eq!(shown(&lists, "A-1", "B1"), "2");
    assert_eq!(shown(&lists, "A-1", "B2"), "1");
    assert_eq!(figure(&lists, "A-1", "B3"), Figure::Fault(Fault::Value));
    assert_eq!(figure(&lists, "A-1", "B4"), Figure::Fault(Fault::Circle));
    assert_eq!(shown(&lists, "A-1", "C4"), "2");
}

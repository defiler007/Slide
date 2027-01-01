// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Totals in tables that come from elsewhere, or that go by what is no plain number. None may be
//! wrong without saying so.

use serde_json::json;
use wordcraft_doc::{Block, Cell, Path, Pos, StoryRef};
use wordcraft_engine::{Selection, Session};

use super::tables::{ENGLISH, at, cell_text, lines, report, table};
use crate::testing::{Client, GREEK, Window};
use crate::totals;

/// Word writes a formula as its computer writes numbers: in Greece `;` is between what a function
/// gets. Such a total has the right result in the file.
#[test]
fn a_total_that_word_made_is_not_replaced_by_an_error() {
    let mut session = report(
        GREEK,
        &[&["10"], &["20"], &["=SUM(A1;A2)|30"], &["=A1*1,24|12,40"]],
    );
    totals::show(&mut session);
    let now = [cell_text(&session, 2, 0), cell_text(&session, 3, 0)];
    assert_eq!(now, ["30", "12,40"]);
}

#[test]
fn a_picture_of_a_greek_word_keeps_its_decimals() {
    let mut session = report(
        GREEK,
        &[
            &["2", "1.200"],
            &["0,5", "0,5"],
            &[
                "=SUM(ABOVE) \\# \"0,00\"|2,50",
                "=SUM(ABOVE) \\# \"#.##0,00\"|1.200,50",
            ],
        ],
    );
    totals::show(&mut session);
    let now = [cell_text(&session, 2, 0), cell_text(&session, 2, 1)];
    assert_eq!(now, ["2,50", "1.200,50"]);
}

/// A number that was changed while changes are tracked has the old one beside it.
#[test]
fn a_total_leaves_out_what_is_struck_out() {
    let mut session = report(GREEK, &[&["1000"], &["5"], &["=SUM(ABOVE)|1005"]]);
    session
        .run("review.trackChanges", &json!({"value": true}))
        .unwrap();
    let mut end = at(0, 0);
    end.off = 4;
    session.set_selection(Selection {
        anchor: at(0, 0),
        focus: end,
    });
    session
        .run("text.insert", &json!({"text": "1200"}))
        .unwrap();
    totals::show(&mut session);
    assert_eq!(cell_text(&session, 2, 0), "1205");
}

#[test]
fn a_total_is_not_that_of_a_part_when_another_has_an_error() {
    let mut session = report(
        GREEK,
        &[
            &["1.000", "4"],
            &["=A1/B2|500", "2"],
            &["50", ""],
            &["=SUM(ABOVE)|1.550", ""],
        ],
    );
    totals::show(&mut session);
    assert_eq!(cell_text(&session, 3, 0), "1.550");
    table(&mut session).rows[1].cells[1] = Cell::with_text("0");
    totals::show(&mut session);
    let now = [1, 3].map(|row| cell_text(&session, row, 0));
    assert_eq!(now, ["!division by zero"; 2]);
    table(&mut session).rows[1].cells[1] = Cell::with_text("4");
    totals::show(&mut session);
    assert_eq!(cell_text(&session, 3, 0), "1.300");
}

#[test]
fn a_bookmark_is_read_as_the_report_writes() {
    let mut session = report(GREEK, &[&["2.400", "=Fee*2|4.800"]]);
    session.set_selection(Selection {
        anchor: at(0, 0),
        focus: Pos { off: 5, ..at(0, 0) },
    });
    session
        .run("insert.bookmark", &json!({"name": "Fee"}))
        .unwrap();
    for cell in 0..2 {
        let para = session.doc.para_mut(StoryRef::Body, &at(0, cell).path);
        let para = para.unwrap();
        let end = para.len();
        para.format(0, end, &|look| look.lang = Some("en-US".into()))
            .unwrap();
    }
    totals::show(&mut session);
    assert_eq!(cell_text(&session, 0, 1), "4.800");
}

/// An apostrophe beside a table that is in a cell.
#[test]
fn a_table_in_a_cell_keeps_its_total() {
    let mut session = report(ENGLISH, &[&["1", "x"], &["=SUM(ABOVE)|1", ""]]);
    let inner = report(ENGLISH, &[&["2"], &["3"], &["=SUM(ABOVE)|5"]]);
    let inner = inner.doc.table(StoryRef::Body, &Path(vec![0])).unwrap();
    let inner = Block::Table(inner.clone());
    let cell = &mut table(&mut session).rows[0].cells[1];
    *cell = Cell::with_text("The client’s own");
    cell.blocks.insert(1, inner.into());
    totals::show(&mut session);
    let path = Path(vec![0, 0, 1, 1]);
    let held = session.doc.table(StoryRef::Body, &path).unwrap();
    let held = held.rows[2].cells[0].blocks[0].as_para().unwrap();
    assert_eq!(held.plain_text(), "5");
}

/// A cell of a checklist with a text in the middle of a column.
#[test]
fn a_total_does_not_end_at_a_cell_that_became_a_text() {
    let client = Client::new();
    client.write("B1", "1000");
    client.write("B2", "100");
    client.write("B3", "50");
    let mut window = Window::new();
    window.save_as(&client.report());
    window.run("insert.table", json!({"rows": 4, "cols": 1}));
    for (row, value) in [(0, "1000"), (1, "100"), (2, "50")] {
        window
            .app
            .word
            .session
            .set_selection(Selection::caret(at(row, 0)));
        window.link(value);
    }
    window
        .app
        .word
        .session
        .set_selection(Selection::caret(at(3, 0)));
    window.run("table.formula", json!({"formula": "=SUM(ABOVE)"}));
    window.wait("the sum", |window| lines(window)[3] == "1150");
    client.write("B2", "n/a");
    window.wait("the text", |window| lines(window)[1] == "n/a");
    window.settle();
    assert_eq!(lines(&window)[3], "1050", "{:?}", lines(&window));
}

/// A cell of a checklist that is empty now is no end of the column for a sum. It must not be one for
/// the others either.
#[test]
fn the_largest_number_is_found_behind_an_empty_cell_too() {
    let client = Client::new();
    client.write("B1", "1000");
    client.write("B2", "100");
    client.write("B3", "50");
    let mut window = Window::new();
    window.save_as(&client.report());
    window.run("insert.table", json!({"rows": 4, "cols": 1}));
    for (row, value) in [(0, "1000"), (1, "100"), (2, "50")] {
        window
            .app
            .word
            .session
            .set_selection(Selection::caret(at(row, 0)));
        window.link(value);
    }
    window
        .app
        .word
        .session
        .set_selection(Selection::caret(at(3, 0)));
    window.run("table.formula", json!({"formula": "=MAX(ABOVE)"}));
    window.wait("the largest", |window| lines(window)[3] == "1000");
    client.write("B2", "");
    window.wait("the empty cell", |window| lines(window)[1].is_empty());
    window.settle();
    assert_eq!(lines(&window)[3], "1000", "{:?}", lines(&window));
}

/// An English letter becomes a report on a Greek computer. Its language says how it is written.
#[test]
fn a_total_of_an_english_letter_stays_right_once_it_is_a_report() {
    let client = Client::new();
    let mut letter = report(
        ENGLISH,
        &[&["1,000"], &["2,400"], &["=SUM(ABOVE) \\# \"#,##0\"|3,400"]],
    );
    for row in 0..3 {
        let para = letter.doc.para_mut(StoryRef::Body, &at(row, 0).path);
        let para = para.unwrap();
        let end = para.len();
        para.format(0, end, &|look| look.lang = Some("en-US".into()))
            .unwrap();
    }
    // It is no report yet, so nothing of how it is written is kept in it.
    letter.path = None;
    let path = client.dir.path().join("Letter.docx");
    letter.run("file.saveAs", &json!({"path": &path})).unwrap();
    drop(letter);
    let mut window = Window::new();
    window.app.open(&[path.to_string_lossy().into_owned()]);
    window.settle();
    assert_eq!(lines(&window)[2], "3,400");
    window.save_as(&client.report());
    window.settle();
    assert_eq!(lines(&window)[2], "3,400", "{:?}", lines(&window));
}

/// How long a letter typed beside a table with a total in each row takes.
#[test]
fn a_large_table_does_not_hold_up_typing() {
    let mut took = Vec::new();
    for count in [100, 400, 900] {
        let rows: Vec<[String; 3]> = (0..count)
            .map(|row| ["1.200".into(), "2".into(), format!("=A{0}*B{0}|", row + 1)])
            .collect();
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|row| row.iter().map(String::as_str).collect())
            .collect();
        let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
        let mut session = report(GREEK, &rows);
        totals::show(&mut session);
        assert_eq!(cell_text(&session, 0, 2), "2.400");
        let once = || {
            let begin = std::time::Instant::now();
            totals::show(&mut session);
            begin.elapsed()
        };
        // Other tests run beside it.
        let fastest = std::iter::repeat_with(once).take(9).min();
        took.push((count, fastest.unwrap()));
    }
    println!("a letter beside totals takes {took:?}");
    assert!(took[1].1 < took[0].1 * 8, "{took:?}");
}

/// A total that cannot be read keeps what it showed, and its author is told.
#[test]
fn a_total_that_cannot_be_read_is_left_and_listed() {
    let rows: [&[&str]; 5] = [
        &["1.000", "=SUM(A1*1,24)|1.240", "=ROUNDUP(A1;2)|1.000"],
        &["5 or 6", "=A2*2|12", "=Fee*2|4.800"],
        // By the result of one that is left, and by one that has none.
        &["", "=B1+1|1.241", "=A1*2,5 \\# \"0.000\"|2500"],
        &["", "=SUM(A1:A3)|1.000", "=SUM(C1:C3)|8.300"],
        &["", "=A1*2+A4|2.000", "=NONE(1)"],
    ];
    let mut session = report(GREEK, &rows);
    for _ in 0..2 {
        let (_, left) = totals::show_all(&mut session);
        let now = [1, 2].map(|cell| [0, 1, 2, 3, 4].map(|row| cell_text(&session, row, cell)));
        assert_eq!(now[0], ["1.240", "12", "1.241", "1.000", "2.000"]);
        assert_eq!(now[1][..4], ["1.000", "4.800", "2500", "8.300"]);
        assert!(now[1][4].starts_with('!'), "{:?}", now[1][4]);
        let left: Vec<&str> = left.iter().map(|left| left.formula.as_str()).collect();
        assert_eq!(
            left,
            [
                "=SUM(A1*1,24)",
                "=ROUNDUP(A1;2)",
                "=A2*2",
                "=Fee*2",
                "=A1*2,5 \\# \"0.000\"",
            ]
        );
        // An update by hand, or before it is printed, is no reason to lose them.
        session.run(totals::UPDATE, &json!({"all": true})).unwrap();
    }
}

/// What a formula does not go by makes no difference to it.
#[test]
fn an_error_only_counts_for_who_works_with_it() {
    let mut session = report(
        GREEK,
        &[
            &["5", "=A1/0|1", "=IF(A1>1,A1,B1)|5"],
            &["6", "=COUNT(A1:A2)|2", "=SUM(A1:B2)|9"],
            &["", "", "=C2*2|18"],
        ],
    );
    totals::show(&mut session);
    let now = [0, 1, 2].map(|row| [1, 2].map(|cell| cell_text(&session, row, cell)));
    let none = "!division by zero";
    assert_eq!(now, [[none, "5"], ["2", none], ["", none]]);
}

#[test]
fn a_total_that_is_left_is_marked_and_can_be_found() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.run("insert.table", json!({"rows": 2, "cols": 1}));
    let held = report(GREEK, &[&["1.000"], &["=ROUNDUP(A1;2)|1.000"]]);
    let held = held.doc.table(StoryRef::Body, &Path(vec![0])).unwrap();
    *table(&mut window.app.word.session) = held.clone();
    window.app.word.session.touch();
    window.step(Vec::new());
    assert!(window.shows("1 total in a table keeps its last value"));
    window.settle();
    assert_eq!(lines(&window)[1], "1.000");
    let look = window.overview().look_at.remove(0);
    assert_eq!(look.what, "The total =ROUNDUP(A1;2)");
    assert!(
        look.why.starts_with("This is its last value"),
        "{}",
        look.why
    );
    let boxes = window.boxes(Vec::new());
    assert!(boxes.iter().any(|(_, fill)| *fill == crate::joint::OLD));

    window.ask("slide.project");
    window.click("The total =ROUNDUP(A1;2)");
    let at = &window.app.word.session.sel.focus;
    assert_eq!(at.path, super::tables::at(1, 0).path);
}

/// What is typed in the window for a formula is read as the report writes numbers.
#[test]
fn a_typed_formula_is_read_in_one_way_or_refused() {
    let mut session = report(GREEK, &[&["1.000", ""]]);
    let type_in = |session: &mut Session, formula: &str| {
        session.set_selection(Selection::caret(at(0, 1)));
        let done = session.run(totals::INSERT, &json!({"formula": formula}));
        let text = cell_text(session, 0, 1);
        if done.is_ok() {
            session.run("edit.undo", &json!({})).unwrap();
        }
        done.map(|_| text).map_err(|why| why.to_string())
    };
    for (formula, result) in [
        ("=a1*1,125", "1.125"),
        ("=Round(a1*1,2345;1)", "1.234,50"),
        ("=sum(a1;1,5)", "1.001,50"),
        ("=sum(a1,15)", "1.015"),
        ("=sum(a1*2) \\# \"#.##0,00 €\"", "2.000,00 €"),
    ] {
        assert_eq!(
            type_in(&mut session, formula).as_deref(),
            Ok(result),
            "{formula}"
        );
    }
    for formula in ["=sum(a1*1,24)", "=a1*1.240", "=sum(a1) \\# \"0.000\""] {
        let why = type_in(&mut session, formula).unwrap_err();
        assert!(why.contains("two ways"), "{formula}: {why}");
        assert_eq!(cell_text(&session, 0, 1), "");
    }
    assert!(type_in(&mut session, "=roundup(a1;2)").is_err());
}

/// Without a total, by what can only be read in one way, or by the language.
#[test]
fn a_letter_from_a_file_tells_how_it_is_written() {
    let client = Client::new();
    let path = client.dir.path().join("Letter.docx");
    for (text, lang, style) in [
        ("1,234.50 and 2.400", "el-GR", ENGLISH),
        ("1.234,50 and 2,400", "en-US", GREEK),
        ("2.400", "en-US", ENGLISH),
        ("2.400", "el-GR", GREEK),
        ("2400", "en-US", GREEK),
    ] {
        let mut letter = report(GREEK, &[&[text]]);
        letter.path = None;
        let para = letter.doc.para_mut(StoryRef::Body, &at(0, 0).path).unwrap();
        let end = para.len();
        para.format(0, end, &|look| look.lang = Some(lang.into()))
            .unwrap();
        letter.run("file.saveAs", &json!({"path": &path})).unwrap();
        drop(letter);
        let mut window = Window::new();
        window.app.open(&[path.to_string_lossy().into_owned()]);
        window.settle();
        window.save_as(&client.report());
        let held = crate::doc_cells::report(&window.app.word.session.doc).unwrap();
        assert_eq!(held.numbers, Some(style), "{text} in {lang}");
    }
    // One that was typed here is as this computer writes.
    let mut window = Window::new();
    window.write("2.400");
    window.save_as(&path);
    window.save_as(&client.report());
    let held = crate::doc_cells::report(&window.app.word.session.doc).unwrap();
    assert_eq!(held.numbers, Some(GREEK));
}

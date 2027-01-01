// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Totals in tables that come from elsewhere, or that go by what is no plain number. None may be
//! wrong without saying so.

use serde_json::json;
use wordcraft_doc::{Block, Cell, Path, Pos, StoryRef};
use wordcraft_engine::Selection;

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
    let mut session = report(GREEK, &[&["1000"], &["5"], &["=SUM(ABOVE)|1.005"]]);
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
    assert_eq!(cell_text(&session, 2, 0), "1.205");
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
    assert_ne!(
        cell_text(&session, 3, 0),
        "50",
        "{:?}",
        cell_text(&session, 1, 0)
    );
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
    assert_ne!(lines(&window)[3], "50", "{:?}", lines(&window));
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
        let begin = std::time::Instant::now();
        totals::show(&mut session);
        took.push((count, begin.elapsed()));
    }
    println!("TOOK {took:?}");
    assert!(took[1].1 < took[0].1 * 8, "{took:?}");
}

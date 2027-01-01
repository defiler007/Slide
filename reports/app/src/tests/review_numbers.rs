// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a review found in totals and in the number format of reports. Most of these fail until
//! that is mended.

use reports_cells::{DateOrder, NumberStyle};
use serde_json::json;
use wordcraft_doc::{Block, Cell, CharProps, Document, InlineObject, Path, Pos, StoryRef, Table};
use wordcraft_engine::{Selection, Session};

use crate::testing::{Client, GREEK, Window, me};
use crate::{commands, doc_cells, numbers, totals};

const ENGLISH: NumberStyle = NumberStyle {
    decimal: '.',
    group: ',',
    order: DateOrder::DayMonthYear,
    date: '/',
};
const SWITCH: &str = "Switch This Report";
const NOT_NOW: &str = "Not Now";

fn says(client: &Client, numbers: NumberStyle) {
    arke_project::save_numbers(&client.root, &me(), Some(numbers)).unwrap();
}

fn at(row: usize, cell: usize) -> Pos {
    let path = Path([0, row, cell, 0].map(|ix| ix.try_into().unwrap()).to_vec());
    Pos::new(StoryRef::Body, path, 0)
}

fn table(session: &mut Session) -> &mut Table {
    let table = session.doc.table_mut(StoryRef::Body, &Path(vec![0]));
    table.unwrap()
}

fn field(instr: &str, result: &str) -> InlineObject {
    InlineObject::Field {
        instr: instr.into(),
        result: result.into(),
        locked: false,
        dirty: false,
        code: false,
        form: String::new(),
    }
}

/// A report with a table, as it comes from a file: what begins with `=` is a total that shows
/// what follows a `|`.
fn report(style: NumberStyle, rows: &[&[&str]]) -> Session {
    totals::write_in(style);
    let mut session = Session::new(Document::new());
    commands::add_to(&mut session);
    session.path = Some("Letter.slidereport".into());
    let size = json!({"rows": rows.len(), "cols": rows[0].len()});
    session.run("insert.table", &size).unwrap();
    for (row, line) in rows.iter().enumerate() {
        for (ix, text) in line.iter().enumerate() {
            if text.starts_with('=') {
                let (instr, result) = text.split_once('|').unwrap_or((text, ""));
                let para = session.doc.para_mut(StoryRef::Body, &at(row, ix).path);
                let object = field(instr, result);
                let look = CharProps::default();
                para.unwrap().insert_object(0, object, &look).unwrap();
            } else {
                table(&mut session).rows[row].cells[ix] = Cell::with_text(text);
            }
        }
    }
    session
}

fn cell_text(session: &Session, row: usize, cell: usize) -> String {
    let table = session.doc.table(StoryRef::Body, &Path(vec![0])).unwrap();
    let blocks = table.rows[row].cells[cell].blocks.iter();
    let texts = blocks.filter_map(|block| block.as_para().map(|para| para.plain_text()));
    texts.collect::<Vec<_>>().join("\n")
}

fn switch(session: &mut Session, to: NumberStyle) {
    let params = json!({"numbers": to});
    session.run(commands::NUMBERS, &params).unwrap();
}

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

/// What a sum counts has to be the same number after the switch.
#[test]
fn a_switch_changes_no_total() {
    let mut wrong = Vec::new();
    for typed in [
        "2.400",
        "2.400 EUR",
        "EUR 2.400",
        "¥ 2.400",
        "\u{2013}2.400",
        "2.400 zł",
        "2.400.",
        "€ 2.400 ",
    ] {
        let mut session = report(GREEK, &[&["1.234,50"], &[typed], &["=SUM(ABOVE)"]]);
        totals::show(&mut session);
        let before = cell_text(&session, 2, 0);
        switch(&mut session, ENGLISH);
        let after = cell_text(&session, 2, 0);
        let expected = GREEK.rewritten(&before, &ENGLISH).unwrap();
        if after != expected {
            wrong.push((typed, before, after));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_switch_changes_no_total_over_a_number_with_a_comment() {
    let mut session = report(GREEK, &[&["1.234,50"], &["2.400"], &["=SUM(ABOVE)"]]);
    session.set_selection(Selection {
        anchor: at(1, 0),
        focus: Pos { off: 5, ..at(1, 0) },
    });
    session
        .run("review.newComment", &json!({"text": "Checked"}))
        .unwrap();
    totals::show(&mut session);
    assert_eq!(cell_text(&session, 2, 0), "3.634,50");
    switch(&mut session, ENGLISH);
    assert_eq!(cell_text(&session, 2, 0), "3,634.50");
}

#[test]
fn a_switch_changes_no_total_over_a_number_with_a_footnote() {
    let mut session = report(GREEK, &[&["1.234,50"], &["2.400"], &["=SUM(ABOVE)"]]);
    session.set_selection(Selection::caret(Pos { off: 5, ..at(1, 0) }));
    session
        .run("references.footnote", &json!({"text": "Estimated"}))
        .unwrap();
    totals::show(&mut session);
    assert_eq!(cell_text(&session, 2, 0), "3.634,50");
    switch(&mut session, ENGLISH);
    assert_eq!(cell_text(&session, 2, 0), "3,634.50");
}

/// The numbers in the text that are not listed for their author.
#[test]
fn all_numbers_that_mean_something_else_are_listed() {
    let mut missing = Vec::new();
    for text in [
        "between 1.000-2.000 euro",
        "1.000/2.000",
        "a sum of EUR1.234,50",
        "1.500kg",
        "paid 1.234,50€/2.400,10€",
        "see 1.234,50",
    ] {
        let doc = Document::from_text(text);
        let typed = numbers::Typed::new(&doc, &GREEK, &ENGLISH);
        if typed.checks.is_empty() {
            missing.push(text);
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

/// The references of an audit program in a table: nothing tells them from numbers, and nobody is
/// told that they were changed.
#[test]
fn what_may_be_a_code_in_a_table_is_shown_to_the_author() {
    let mut session = report(
        ENGLISH,
        &[&["3.1", "Cash"], &["3.10", "Loans"], &["38.03", "Bank"]],
    );
    let typed = numbers::Typed::new(&session.doc, &ENGLISH, &GREEK);
    let listed = typed.checks.len();
    switch(&mut session, GREEK);
    let now = [0, 1, 2].map(|row| cell_text(&session, row, 0));
    assert!(now == ["3.1", "3.10", "38.03"] || listed == 3, "{now:?}");
}

fn lines(window: &Window) -> Vec<String> {
    window.text().lines().map(str::to_owned).collect()
}

fn wait_asked(window: &mut Window) {
    window.wait("the question", |window| window.has(SWITCH));
}

/// This one is right. The answer is for the report that was asked about, also if another one is opened meanwhile.
#[test]
fn the_answer_is_for_the_report_that_was_asked_about() {
    let client = Client::new();
    let other = tempfile::tempdir().unwrap();
    let other = other.path().join("Other.slidereport");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    let mut window = Window::new();
    window.write("It costs 9.100 in all.");
    window.run("caret.docStart", json!({}));
    window.run("insert.table", json!({"rows": 1, "cols": 1}));
    window
        .app
        .word
        .session
        .set_selection(Selection::caret(at(0, 0)));
    window.write("9.100");
    window.save_as(&other);
    window.run("file.new", json!({}));
    window.write("2.400 and ");
    window.save_as(&client.report());
    window.link("2400");
    says(&client, ENGLISH);
    wait_asked(&mut window);
    // It was double-clicked in the folder.
    window.app.open(&[other.to_string_lossy().into_owned()]);
    window.settle();
    assert_eq!(lines(&window)[0], "9.100");
    if window.has(SWITCH) {
        window.click(SWITCH);
    }
    assert_eq!(lines(&window)[0], "9.100", "this one has no such project");
}

/// The question comes while someone types, and the next key answers it.
#[test]
fn a_key_that_was_meant_for_the_text_is_no_answer() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("2.400 and ");
    window.link("2400");
    window.run("file.save", json!({}));
    says(&client, ENGLISH);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !window.has_dialog() {
        assert!(std::time::Instant::now() < until);
        window.step(vec![egui::Event::Text("x".into())]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    window.press(egui::Key::Enter);
    let report = doc_cells::report(&window.app.word.session.doc).unwrap();
    assert_eq!(report.numbers, Some(GREEK));
}

/// Without any other number in the text.
#[test]
fn a_saved_report_is_asked_about_also_if_it_has_only_cells() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = Window::new();
    window.save_as(&client.report());
    window.link("1234,5");
    window.run("file.save", json!({}));
    let report = doc_cells::report(&window.app.word.session.doc).unwrap();
    assert_eq!(report.numbers, Some(GREEK));
    says(&client, ENGLISH);
    client.write("A1", "Cash in hand");
    window.wait("an effect", |window| {
        window.has_dialog() || window.text().contains("1234.5")
    });
    assert!(
        window.has_dialog(),
        "{:?} without a question",
        window.text()
    );
}

#[test]
fn a_new_report_goes_by_its_project_after_an_undo_too() {
    let client = Client::new();
    client.write("B1", "1234.5");
    says(&client, ENGLISH);
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("Total: ");
    window.link("1234,5");
    window.wait("the value", |window| window.text().contains("1234.5"));
    window.ask("edit.undo");
    assert_eq!(window.text(), "Total: ");
    window.ask("slide.insert");
    window.open_table();
    // By either format.
    let names = window.controls();
    let cell = names.iter().find(|name| name.starts_with("B1 1234"));
    window.click(cell.unwrap());
    window.click("Insert");
    window.wait("the cells", |window| window.overview().is_read);
    window.settle();
    assert!(
        window.has_dialog() || window.text().contains("1234.5"),
        "{:?}, and nobody is asked",
        window.text()
    );
}

/// The answer of a step is a text that its author typed as the project writes numbers.
#[test]
fn an_answer_has_the_format_of_the_report() {
    let client = Client::new();
    client.say(&client.text, "2.400");
    says(&client, GREEK);
    let mut window = Window::styled(ENGLISH);
    window.save_as(&client.report());
    window.write("1,500.5 and ");
    window.ask("slide.insert");
    window.pick("PLA-101  Name of the client  →  2.400");
    window.click("Insert");
    wait_asked(&mut window);
    window.click(NOT_NOW);
    window.wait("the cells", |window| window.overview().is_read);
    assert_ne!(
        window.text(),
        "1,500.5 and 2.400",
        "in this report that is 2.4"
    );
}

/// Slide reads the answer `1,500` by the format of the project, and a report has to do the same.
#[test]
fn an_answer_is_the_same_number_as_in_slide() {
    let client = Client::new();
    client.say(&client.text, "1,500");
    says(&client, GREEK);
    let mut window = Window::new();
    window.save_as(&client.report());
    window.link("PLA-101  Name of the client  →  1,500");
    window.write(" ");
    window.ask("slide.insert");
    window.write("R1*2");
    window.click("Insert");
    window.wait("the cells", |window| window.overview().is_read);
    window.settle();
    assert_eq!(window.text(), "1,500 3");
}

/// This one is right. An undo of the switch while the project is away must not bring back an old figure.
#[test]
fn an_undo_of_a_switch_keeps_the_newest_value() {
    let client = Client::new();
    client.write("B1", "1234.5");
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("2.400 and ");
    window.link("1234,5");
    window.run("file.save", json!({}));
    says(&client, ENGLISH);
    wait_asked(&mut window);
    window.click(SWITCH);
    window.click("Close");
    client.write("B1", "2000.5");
    window.wait("the value", |window| window.text().ends_with("2000.5"));
    let away = client.dir.path().join("Away");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while let Err(why) = std::fs::rename(&client.root, &away) {
        assert!(std::time::Instant::now() < until, "{why}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    window.wait("the project to go", |window| {
        !window.overview().look_at.is_empty()
    });
    assert!(window.text().ends_with("2000.5"));
    window.ask("edit.undo");
    window.wait("the cells", |window| window.overview().is_read);
    window.settle();
    assert_eq!(window.text(), "2.400 and 2000,5");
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

/// In France a narrow space is between groups, but everyone types a usual one.
#[test]
fn a_switch_writes_groups_with_a_typed_space_in_the_new_way() {
    let french = NumberStyle {
        group: '\u{202f}',
        ..GREEK
    };
    assert_eq!(
        french.rewritten("1 234,50", &ENGLISH).as_deref(),
        Some("1,234.50")
    );
}

/// A table whose number is changed with the changes tracked: the new one is read after the switch.
#[test]
fn a_switch_lists_or_converts_a_tracked_number() {
    let mut session = report(GREEK, &[&["1.000"], &["x"]]);
    session
        .run("review.trackChanges", &json!({"value": true}))
        .unwrap();
    session.set_selection(Selection {
        anchor: at(0, 0),
        focus: Pos { off: 5, ..at(0, 0) },
    });
    session
        .run("text.insert", &json!({"text": "2.400"}))
        .unwrap();
    let typed = numbers::Typed::new(&session.doc, &GREEK, &ENGLISH);
    switch(&mut session, ENGLISH);
    let now = cell_text(&session, 0, 0);
    assert!(now.contains("2,400") || !typed.checks.is_empty(), "{now:?}");
}

/// Nobody can switch a document that is protected.
#[test]
fn a_protected_report_is_not_asked_about() {
    let client = Client::new();
    let mut window = Window::new();
    window.save_as(&client.report());
    window.write("2.400 and ");
    window.link("2400");
    window.run("review.restrict", json!({"mode": "readOnly"}));
    window.run("file.save", json!({}));
    says(&client, ENGLISH);
    client.write("B1", "2500");
    window.wait("the value", |window| {
        window.text().ends_with("2500") || window.has_dialog()
    });
    window.settle();
    if window.has(SWITCH) {
        window.click(SWITCH);
        let report = doc_cells::report(&window.app.word.session.doc).unwrap();
        assert_eq!(
            report.numbers,
            Some(ENGLISH),
            "it was offered, so it is done"
        );
    }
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

/// Someone locked a total in Word. It keeps its value, but not the signs of the old format.
#[test]
fn a_locked_total_is_switched_or_listed() {
    let mut session = report(GREEK, &[&["1.000"], &["2.400"], &["=SUM(ABOVE)|3.400"]]);
    let para = session.doc.para_mut(StoryRef::Body, &at(2, 0).path);
    if let Some(InlineObject::Field { locked, .. }) = para.unwrap().object_at_mut(0) {
        *locked = true;
    }
    let typed = numbers::Typed::new(&session.doc, &GREEK, &ENGLISH);
    switch(&mut session, ENGLISH);
    let now = cell_text(&session, 2, 0);
    assert!(now == "3,400" || !typed.checks.is_empty(), "{now:?}");
}

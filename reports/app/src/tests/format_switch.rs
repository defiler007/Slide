// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A switch to another number format: each number stays the same one, or its author is told.

use reports_cells::NumberStyle;
use serde_json::json;
use wordcraft_doc::{CharProps, Document, InlineObject, Pos, StoryRef};
use wordcraft_engine::Selection;

use super::tables::{ENGLISH, at, cell_text, report, switch};
use crate::testing::GREEK;
use crate::{numbers, totals};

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
    switch(&mut session, GREEK);
    let now = [0, 1, 2].map(|row| cell_text(&session, row, 0));
    assert_eq!(now, ["3,1", "3,10", "38,03"]);
    let lines: Vec<&str> = typed.codes.iter().map(|code| code.line.as_str()).collect();
    assert_eq!(
        lines,
        [
            "3.1 → 3,1  Cash",
            "3.10 → 3,10  Loans",
            "38.03 → 38,03  Bank"
        ]
    );
}

/// In France a narrow space is between groups, but everyone types a usual one.
#[test]
fn a_switch_writes_groups_with_a_typed_space_in_the_new_way() {
    let french = NumberStyle {
        group: '\u{202f}',
        ..GREEK
    };
    for (typed, now) in [("1 234,50", "1,234.50"), ("€ 1 234 %", "€ 1,234 %")] {
        assert_eq!(french.rewritten(typed, &ENGLISH).as_deref(), Some(now));
    }
}

/// A table whose number is changed with the changes tracked: the new one is read after the switch.
#[test]
fn a_switch_converts_a_tracked_number() {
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
    switch(&mut session, ENGLISH);
    let now = cell_text(&session, 0, 0);
    assert_eq!(now, "2,4001.000", "the second is struck out");
}

/// Someone locked a total in Word. It keeps its value, but not the signs of the old format.
#[test]
fn a_locked_total_is_switched() {
    let mut session = report(GREEK, &[&["1.000"], &["2.400"], &["=SUM(ABOVE)|3.400"]]);
    let para = session.doc.para_mut(StoryRef::Body, &at(2, 0).path);
    if let Some(InlineObject::Field { locked, .. }) = para.unwrap().object_at_mut(0) {
        *locked = true;
    }
    switch(&mut session, ENGLISH);
    assert_eq!(cell_text(&session, 2, 0), "3,400");
}

/// What is counted in only one of the formats would make another sum.
#[test]
fn a_switch_that_would_change_a_total_is_not_made() {
    let mut session = report(ENGLISH, &[&["1,000"], &["1.200,50"], &["=SUM(ABOVE)"]]);
    totals::show(&mut session);
    assert_eq!(cell_text(&session, 2, 0), "1,000");
    let before = session.doc.clone();
    let why = session
        .run(crate::commands::NUMBERS, &json!({"numbers": GREEK}))
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("the total 1,000 in row 3 of a table (=SUM(ABOVE)) would become 2.200,50"),
        "{why}"
    );
    assert_eq!(session.doc, before);
}

/// One that was left as it was is the same number after a switch, and still left.
#[test]
fn a_switch_writes_a_total_that_was_left_in_the_new_way() {
    let mut session = report(GREEK, &[&["1.000", "=ROUNDUP(A1;2)|1.000"]]);
    switch(&mut session, ENGLISH);
    assert_eq!(cell_text(&session, 0, 1), "1,000");
    assert_eq!(totals::show_all(&mut session).1.len(), 1);
}

/// The number of a note is often beside what it is about.
#[test]
fn only_what_may_be_a_code_is_shown_as_one() {
    let session = report(
        ENGLISH,
        &[
            &["", "Note", "2026"],
            &["Cash", "3.10", "1.5"],
            &["Loans", "3.11", "1,234.50"],
            &["1,000.5", "$ 3.12", "-2.5"],
        ],
    );
    let typed = numbers::Typed::new(&session.doc, &ENGLISH, &GREEK);
    let codes: Vec<&str> = typed.codes.iter().map(|code| code.text.as_str()).collect();
    assert_eq!(codes, ["3,10", "3,11"]);
}

/// A space of another length takes the place of a point, and a new one comes between groups.
#[test]
fn each_part_of_a_number_keeps_its_look() {
    let french = NumberStyle {
        group: '\u{202f}',
        ..GREEK
    };
    let mut session = report(GREEK, &[&["€ 1.234,50"]]);
    let para = session.doc.para_mut(StoryRef::Body, &at(0, 0).path);
    let para = para.unwrap();
    let end = para.len();
    para.format(end - 2, end, &|look| look.bold = Some(true))
        .unwrap();
    switch(&mut session, french);
    let para = session.doc.para(StoryRef::Body, &at(0, 0).path).unwrap();
    assert_eq!(para.text, "€ 1\u{202f}234,50");
    let bold: Vec<bool> = para
        .text
        .char_indices()
        .map(|(at, _)| para.props_of_char(at).bold == Some(true))
        .collect();
    let is_bold = |at: usize| at + 2 >= bold.len();
    assert!(
        bold.iter()
            .enumerate()
            .all(|(at, bold)| *bold == is_bold(at))
    );
}

/// It tells what was there, as in a comparison of two reports, and nobody works it out again.
#[test]
fn a_cell_that_is_struck_out_keeps_its_text() {
    let mut session = report(GREEK, &[&["x", "y"]]);
    for (cell, is_struck) in [(0, true), (1, false)] {
        let para = session.doc.para_mut(StoryRef::Body, &at(0, cell).path);
        let para = para.unwrap();
        let object = super::tables::field("DOCPROPERTY \"Slide.a\"", "1234,5");
        para.insert_object(0, object, &CharProps::default())
            .unwrap();
        let change = is_struck.then_some(1);
        para.format(0, para.len(), &|look| look.del = change)
            .unwrap();
    }
    switch(&mut session, ENGLISH);
    let now = [0, 1].map(|cell| cell_text(&session, 0, cell));
    assert_eq!(now, ["1234,5x", "1234.5y"]);
}

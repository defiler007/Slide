// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A switch to another number format: each number stays the same one, or its author is told.

use reports_cells::NumberStyle;
use serde_json::json;
use wordcraft_doc::{Document, InlineObject, Pos, StoryRef};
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
    let listed = typed.checks.len();
    switch(&mut session, GREEK);
    let now = [0, 1, 2].map(|row| cell_text(&session, row, 0));
    assert!(now == ["3.1", "3.10", "38.03"] || listed == 3, "{now:?}");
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

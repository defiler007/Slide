// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A cell whose text is longer than the line: it goes on over lines like the text around it, while
//! the caret, the selection and the text still take it for the one character it is. This is what
//! `third_party/wordcraft-layout` changes in WordCraft.

#![allow(
    clippy::unwrap_used,
    clippy::many_single_char_names,
    clippy::float_cmp,
    missing_docs,
    unused_crate_dependencies
)]

use std::sync::Arc;
use wordcraft_doc::para::{InlineObject, OBJ};
use wordcraft_doc::{CharProps, Document, Path, Pos, StoryRef};
use wordcraft_layout::display::{DisplayOptions, Draw, page_display};
use wordcraft_layout::para::{ClKind, ParaLayout};
use wordcraft_layout::{DocLayout, LayoutCache, LayoutOptions, LineEnd, Placed};

fn lay(doc: &Document) -> DocLayout {
    wordcraft_layout::layout(doc, &mut LayoutCache::new(), &LayoutOptions::default())
}

fn in_wrap_test_font(doc: &mut Document) {
    Arc::make_mut(&mut doc.styles).default_chr.font = Some("Source Sans 3".into());
}

const LONG: &str = "The entity recognises revenue when control of the goods passes to the customer, which for most of \
    its contracts is on delivery. Variable consideration is estimated at the most likely amount and is constrained \
    until the uncertainty is resolved, as the policy approved by the board asks for.";

fn field(result: &str) -> InlineObject {
    InlineObject::Field {
        instr: "DOCPROPERTY \"Cell\"".into(),
        result: result.into(),
        locked: false,
        dirty: false,
        code: false,
        form: String::new(),
    }
}

/// `before`, a field showing `result` and `after`, in one paragraph.
fn doc(before: &str, result: &str, after: &str) -> Document {
    let mut d = Document::from_text(&format!("{before}{after}"));
    in_wrap_test_font(&mut d);
    let p = d.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
    p.insert_object(before.len(), field(result), &CharProps::default())
        .unwrap();
    d
}

/// The first paragraph as laid out.
fn para(l: &DocLayout) -> Arc<ParaLayout> {
    let mut items = l.pages.iter().flat_map(|p| &p.items);
    items
        .find_map(|it| {
            if let Placed::Lines { para, .. } = it {
                Some(para.clone())
            } else {
                None
            }
        })
        .unwrap()
}

/// The same words as plain text, line by line.
fn plain_lines(text: &str) -> Vec<(usize, f32)> {
    let mut d = Document::from_text(text);
    in_wrap_test_font(&mut d);
    para(&lay(&d))
        .lines
        .iter()
        .map(|l| (l.c1 - l.c0, l.end_x()))
        .collect()
}

#[test]
fn a_long_result_breaks_where_its_text_would() {
    let l = lay(&doc("Policy: ", LONG, " End."));
    let p = para(&l);
    let lines: Vec<(usize, f32)> = p.lines.iter().map(|l| (l.c1 - l.c0, l.end_x())).collect();
    assert!(lines.len() >= 3, "{lines:?}");
    let plain = plain_lines(&format!("Policy: {LONG} End."));
    assert_eq!(lines.len(), plain.len());
    for ((n, x), (pn, px)) in lines.iter().zip(&plain) {
        assert!(n == pn && (x - px).abs() < 0.05, "{lines:?} {plain:?}");
    }
}

#[test]
fn a_break_in_the_result_ends_its_line() {
    for text in ["one\ntwo", "one\r\ntwo"] {
        let p = para(&lay(&doc("", text, "")));
        assert_eq!(
            p.lines.iter().map(|l| l.end).collect::<Vec<_>>(),
            [LineEnd::LineBreak, LineEnd::Para]
        );
    }
    let p = para(&lay(&doc("", "one\n\nthree", "")));
    assert_eq!(p.lines.len(), 3);
}

#[test]
fn a_word_longer_than_the_line_breaks_in_it() {
    let p = para(&lay(&doc("", &"w".repeat(300), "")));
    assert!(p.lines.len() >= 3);
    assert!(p.lines.iter().all(|l| l.end_x() <= l.right + 0.1));
}

#[test]
fn punctuation_right_after_the_field_stays_with_its_last_word() {
    for pad in 50..90 {
        let before = format!("{} ", "x".repeat(pad));
        let l = lay(&doc(&before, "alpha beta", ", gamma delta"));
        let lines: Vec<usize> = para(&l).lines.iter().map(|l| l.c1 - l.c0).collect();
        let plain: Vec<usize> = plain_lines(&format!("{before}alpha beta, gamma delta"))
            .iter()
            .map(|l| l.0)
            .collect();
        assert_eq!(lines, plain, "{pad}");
    }
}

#[test]
fn the_caret_is_before_or_after_the_whole_result() {
    let l = lay(&doc("Policy: ", LONG, " End."));
    let p = para(&l);
    let (start, end) = (8, 8 + OBJ.len_utf8());
    let last = p.lines.len() - 1;
    assert_eq!((p.line_of(start), p.line_of(end)), (0, last));
    let (a, b) = (
        l.caret(&Pos::body(0, start)).unwrap(),
        l.caret(&Pos::body(0, end)).unwrap(),
    );
    assert!(b.top > a.top + 20.0 && b.x != a.x);
    // After the result's last word, before " End.".
    let c = l.caret(&Pos::body(0, end + 5)).unwrap();
    assert!((c.top - b.top).abs() < 0.01 && c.x > b.x + 5.0);
    // A click anywhere takes one of the places the caret can be.
    for li in 0..=last {
        for x in [0.0, 100.0, 300.0, 460.0] {
            let off = p.off_at_x(li, x);
            assert!(off <= start || off >= end, "line {li} at {x}: {off}");
        }
    }
}

#[test]
fn up_and_down_step_over_the_lines_the_caret_cannot_be_on() {
    let mut d = doc("Policy: ", LONG, " End.");
    let next = Document::from_text("Next");
    d.body.push(next.body[0].clone());
    let l = lay(&d);
    let last = para(&l).lines.len() - 1;
    let end = 8 + OBJ.len_utf8() + 5;
    let (pos, gx, _) = l.vertical(&Pos::body(1, 2), None, -1, 0).unwrap();
    assert_eq!(
        (pos.path.clone(), para(&l).line_of(pos.off)),
        (Path::top(0), last)
    );
    let (pos, gx, _) = l.vertical(&pos, Some(gx), -1, 0).unwrap();
    assert_eq!(para(&l).line_of(pos.off), 0, "{pos:?}");
    assert!(l.vertical(&pos, Some(gx), -1, 0).is_none());
    let (pos, gx, _) = l.vertical(&pos, Some(gx), 1, 0).unwrap();
    assert_eq!(para(&l).line_of(pos.off), last, "{pos:?}");
    let (pos, ..) = l.vertical(&pos, Some(gx), 1, 0).unwrap();
    assert_eq!(pos.path, Path::top(1));
    // Home and End on its first and last lines.
    let (home, stop) = l.line_bounds(&Pos::body(0, 0), 0).unwrap();
    assert_eq!((home.off, stop.off), (0, 8));
    let (_, stop) = l.line_bounds(&Pos::body(0, end), 0).unwrap();
    assert_eq!(stop.off, end);
}

#[test]
fn the_whole_result_is_selected_on_every_line() {
    for (before, after) in [("Policy: ", " End."), ("", "")] {
        let d = doc(before, LONG, after);
        let l = lay(&d);
        let p = para(&l);
        let (a, b) = (before.len(), before.len() + OBJ.len_utf8());
        let rects = l.selection_rects(&d, &Pos::body(0, a), &Pos::body(0, b), 0);
        assert_eq!(rects.len(), p.lines.len(), "{rects:?}");
        for (li, (_, r)) in rects.iter().enumerate() {
            assert!(r.w > 20.0, "line {li}: {r:?}");
            assert!(
                li == 0 || (r.x - rects[1].1.x).abs() < 0.01,
                "from the margin: {rects:?}"
            );
        }
        // The text around it alone selects nothing of it.
        if a > 0 {
            assert_eq!(
                l.selection_rects(&d, &Pos::body(0, 0), &Pos::body(0, a), 0)
                    .len(),
                1
            );
            let tail = l.selection_rects(&d, &Pos::body(0, b), &Pos::body(0, b + 5), 0);
            assert_eq!(tail.len(), 1);
            assert!((tail[0].1.x - rects[rects.len() - 1].1.right()).abs() < 0.01);
        }
    }
}

#[test]
fn every_word_is_drawn_and_read_once() {
    let d = doc("Policy: ", LONG, " End.");
    let l = lay(&d);
    let mut text = String::new();
    for draw in page_display(&d, &l.pages[0], &DisplayOptions::default()) {
        if let Draw::Glyphs {
            text: t,
            ranges,
            glyphs,
            ..
        } = draw
        {
            assert_eq!(ranges.len(), glyphs.len());
            text.push_str(&t);
        }
    }
    assert_eq!(text, format!("Policy: {LONG} End."));
}

#[test]
fn a_result_goes_on_over_a_page() {
    let at = 20;
    let long = [LONG; 12].join(" ");
    let mut d = Document::from_text(&format!("{}\nNext", "Filler\n".repeat(at)));
    in_wrap_test_font(&mut d);
    d.para_mut(StoryRef::Body, &Path::top(at))
        .unwrap()
        .insert_object(0, field(&long), &CharProps::default())
        .unwrap();
    let l = lay(&d);
    let pages: Vec<usize> = l
        .selection_rects(&d, &Pos::body(at, 0), &Pos::body(at, OBJ.len_utf8()), 0)
        .iter()
        .map(|r| r.0)
        .collect();
    assert!(pages.contains(&0) && pages.contains(&1), "{pages:?}");
    assert_eq!(l.caret(&Pos::body(at, 0)).unwrap().page, 0);
    assert_eq!(l.caret(&Pos::body(at, OBJ.len_utf8())).unwrap().page, 1);
    // Up from below it goes to its end, then over it to its start's line.
    let (pos, gx, page) = l.vertical(&Pos::body(at + 1, 0), None, -1, 1).unwrap();
    assert_eq!((pos.path.clone(), page), (Path::top(at), 1));
    let (pos, _, page) = l.vertical(&pos, Some(gx), -1, page).unwrap();
    assert_eq!((pos.off, page), (0, 0), "{pos:?}");
}

#[test]
fn justified_lines_of_a_result_reach_the_margin() {
    let mut d = doc("Policy: ", LONG, " End.");
    d.para_mut(StoryRef::Body, &Path::top(0))
        .unwrap()
        .props
        .align = Some(wordcraft_doc::props::Align::Justify);
    let p = para(&lay(&d));
    let (last, full) = p.lines.split_last().unwrap();
    for l in full {
        let k = (l.c0..l.c1)
            .rev()
            .find(|k| p.clusters[*k].kind != ClKind::Space)
            .unwrap();
        assert!(
            (l.cl_right(k).unwrap() - l.right).abs() < 0.1,
            "{:?} {}",
            l.cl_right(k),
            l.right
        );
    }
    assert!(last.end_x() < last.right);
}

#[test]
fn right_to_left_results_stay_in_a_piece() {
    let p = para(&lay(&doc("a ", "שלום עולם", " b")));
    assert_eq!(p.lines.len(), 1);
    let _ = lay(&doc("שלום ", LONG, " עולם"));
}

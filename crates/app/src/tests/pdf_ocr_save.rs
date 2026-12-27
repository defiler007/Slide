// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Recognized text saved into a PDF: where it lands, what it keeps, and when it refuses.

use std::sync::Arc;

use arke_core::pdf_text_layer::{PageLayer, TextRun};

use super::pdf_tab::{
    drawn, find_in_pdf, ocr_test_lock, open_written_pdf, scan_pdf, settle, wait_pdf, write_pdf,
};
use super::*;
use crate::pdf_ocr_save::{SaveTo, save, with_text};
use crate::workspace::pdf::PdfOcrState;

const LOCKED: &[u8] = include_bytes!("fixtures/locked.pdf");

/// A one-page PDF: `page` are the page's other entries, `pages` the page tree's.
fn pdf(page: &str, pages: &str, content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Count 1 /Kids [3 0 R] {pages} >>"),
        format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R {page} >>"),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ]
    .map(String::into_bytes);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.pdf");
    write_pdf(&path, &objects);
    std::fs::read(path).unwrap()
}

fn layer(page: usize) -> Vec<PageLayer> {
    let mut runs = Vec::new();
    for (row, line) in ["Hi there", "Total: 42"].iter().enumerate() {
        for (i, c) in line.chars().enumerate() {
            runs.push(TextRun {
                text: c.to_string(),
                x: 0.2 + i as f32 * 0.05,
                y: 0.1 + row as f32 * 0.3,
                w: 0.04,
                h: 0.05,
            });
        }
    }
    vec![PageLayer { page, runs }]
}

#[track_caller]
fn check(bytes: &[u8], password: &str, page: usize) {
    let opened = Arc::new(bytes.to_vec());
    let saved = with_text(&opened, password, &layer(page)).unwrap();
    assert!(saved.starts_with(bytes), "the original bytes stay");
    let doc = gpui_pdf::parse_with_password(Arc::new(saved), password).unwrap();
    let text = gpui_pdf::extract_page_text(&doc, page).unwrap();
    assert!(text.text().contains("Hi there"), "{:?}", text.text());
    assert!(text.text().contains("Total: 42"), "{:?}", text.text());
    // Where it was found, give or take the shape of the letters.
    for (word, x, y, w) in [("there", 0.35, 0.1, 0.24), ("42", 0.55, 0.4, 0.09)] {
        let rects = text.locate(word, 0);
        assert_eq!(rects.len(), 1, "{word} is on one line");
        let at = rects[0];
        assert!((at.x - x).abs() < 0.02, "{word}: {at:?}");
        assert!((at.w - w).abs() < 0.03, "{word}: {at:?}");
        assert!(at.y > y - 0.01 && at.y + at.h < y + 0.06, "{word}: {at:?}");
    }
}

#[test]
fn the_text_is_where_it_was_found_on_turned_and_cropped_pages() {
    for rotate in [0, 90, 180, 270, -90] {
        for size in [
            "/MediaBox [0 0 600 800]",
            "/MediaBox [-50 20 600 800] /CropBox [10 40 410 740]",
        ] {
            check(&pdf(&format!("{size} /Rotate {rotate}"), "", "q Q"), "", 0);
        }
    }
}

#[test]
fn what_a_page_leaves_undone_does_not_move_the_text() {
    check(
        &pdf("/MediaBox [0 0 600 800]", "", "q 0.1 0 0 0.1 5 5 cm"),
        "",
        0,
    );
}

#[test]
fn a_page_keeps_the_fonts_it_shares_with_others() {
    let shared = "/MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> >>";
    let bytes = pdf("", shared, "BT /F1 20 Tf 60 60 Td (Stamp) Tj ET");
    check(&bytes, "", 0);
    let saved = with_text(&Arc::new(bytes), "", &layer(0)).unwrap();
    let doc = gpui_pdf::parse(Arc::new(saved)).unwrap();
    let text = gpui_pdf::extract_page_text(&doc, 0).unwrap().text();
    assert!(text.contains("Stamp"), "{text:?}");
}

#[test]
fn a_locked_pdf_stays_locked() {
    check(LOCKED, "secret", 1);
    let opened = Arc::new(LOCKED.to_vec());
    let saved = with_text(&opened, "secret", &layer(1)).unwrap();
    assert!(matches!(
        gpui_pdf::parse(Arc::new(saved)),
        Err(gpui_pdf::LoadError::Locked)
    ));
    assert!(with_text(&opened, "wrong", &layer(1)).is_err());
}

#[test]
fn the_original_is_only_replaced_while_it_is_what_was_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scan.pdf");
    let opened = Arc::new(pdf("/MediaBox [0 0 600 800]", "", "q Q"));
    std::fs::write(&path, b"another version").unwrap();
    assert!(save(&path, &opened, "", &layer(0), SaveTo::Original).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"another version");

    std::fs::write(&path, &**opened).unwrap();
    let saved = save(&path, &opened, "", &layer(0), SaveTo::Original).unwrap();
    assert_eq!(saved, path);
    assert!(std::fs::read(&path).unwrap().len() > opened.len());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_copy_never_replaces_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scan.pdf");
    let opened = Arc::new(pdf("/MediaBox [0 0 600 800]", "", "q Q"));
    std::fs::write(&path, &**opened).unwrap();
    let first = save(&path, &opened, "", &layer(0), SaveTo::Copy).unwrap();
    let second = save(&path, &opened, "", &layer(0), SaveTo::Copy).unwrap();
    assert_eq!(first, dir.path().join("scan (OCR).pdf"));
    assert_ne!(first, second);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        **opened,
        "the original stays"
    );
}

#[test]
fn a_damaged_pdf_is_left_alone() {
    let mut bytes = pdf("/MediaBox [0 0 600 800]", "", "q Q");
    bytes.truncate(bytes.len() - 60);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scan.pdf");
    std::fs::write(&path, &bytes).unwrap();
    let opened = Arc::new(bytes);
    let _ = save(&path, &opened, "", &layer(0), SaveTo::Original);
    let now = std::fs::read(&path).unwrap();
    assert!(gpui_pdf::parse(Arc::new(now)).is_ok(), "it still opens");
}

fn ocr_state(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> PdfOcrState {
    ws.update(cx, |ws, _| ws.pdf_ocr_state()).unwrap()
}

/// Opens `bytes`, runs OCR and waits for it to end in `end`.
fn recognized(
    cx: &mut TestAppContext,
    bytes: Vec<u8>,
    end: PdfOcrState,
) -> (tempfile::TempDir, Entity<Workspace>, &mut VisualTestContext) {
    let (dir, ws, cx) = open_written_pdf(cx, bytes, "scan.pdf");
    wait_pdf(cx, "scan probe", |cx| {
        ocr_state(&ws, cx) == PdfOcrState::NoText
    });
    settle(cx);
    assert!(!drawn(cx, "pdf-ocr-save"), "nothing to save before OCR");
    click_drawn(cx, "pdf-ocr");
    wait_pdf(cx, "OCR", |cx| ocr_state(&ws, cx) == end);
    settle(cx);
    (dir, ws, cx)
}

fn files(dir: &tempfile::TempDir) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn text_of(path: &std::path::Path) -> String {
    let doc = gpui_pdf::parse(Arc::new(std::fs::read(path).unwrap())).unwrap();
    let text = gpui_pdf::extract_page_text(&doc, 0).unwrap().text();
    text.to_lowercase()
}

#[gpui::test]
fn recognized_text_is_saved_from_the_menu_after_a_warning(cx: &mut TestAppContext) {
    let _guard = ocr_test_lock();
    let scan = scan_pdf(2);
    let (dir, ws, cx) = recognized(cx, scan.clone(), PdfOcrState::Done);
    let path = dir.path().join("scan.pdf");
    assert!(drawn(cx, "pdf-ocr-save"), "the reader's bar offers it");

    // From the right-click menu, by keyboard: Esc changes nothing.
    let ask = |cx: &mut VisualTestContext| {
        let at = cx.debug_bounds("pdf-view").unwrap().center();
        cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
        cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
        settle(cx);
        click_drawn(cx, "pdf-menu-ocr-save");
        settle(cx);
        assert!(drawn(cx, "pdf-ocr-save-warning"), "it warns first");
    };
    ask(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!drawn(cx, "pdf-ocr-save-warning"));
    assert_eq!(files(&dir), ["scan.pdf"]);

    // Enter takes the careful answer: a copy.
    ask(cx);
    cx.simulate_keystrokes("enter");
    wait_pdf(cx, "copy", |cx| drawn(cx, "pdf-saved-note"));
    assert_eq!(files(&dir), ["scan (OCR).pdf", "scan.pdf"]);
    assert_eq!(std::fs::read(&path).unwrap(), scan, "the original stays");
    assert!(text_of(&dir.path().join("scan (OCR).pdf")).contains("invoice needle"));

    // The original can still be overwritten after that, and then there is nothing left to save.
    ask(cx);
    click_drawn(cx, "pdf-ocr-save-overwrite");
    wait_pdf(cx, "overwrite", |cx| {
        ocr_state(&ws, cx) == PdfOcrState::HasText
    });
    settle(cx);
    assert!(!drawn(cx, "pdf-ocr-save"));
    assert!(drawn(cx, "pdf-saved-note"));
    assert!(text_of(&path).contains("invoice needle"));
    assert_eq!(files(&dir), ["scan (OCR).pdf", "scan.pdf"]);

    // Opened again, it is searchable without OCR.
    ws.update_in(cx, |ws, window, cx| ws.open_pdf_tab(0, path, window, cx));
    wait_pdf(cx, "text probe", |cx| {
        ocr_state(&ws, cx) == PdfOcrState::HasText
    });
    find_in_pdf(cx, "needle");
    wait_pdf(cx, "search", |cx| {
        ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx).matches > 0)
    });
}

#[gpui::test]
fn a_pdf_changed_meanwhile_is_not_overwritten_and_says_so(cx: &mut TestAppContext) {
    let _guard = ocr_test_lock();
    let (dir, ws, cx) = recognized(cx, scan_pdf(1), PdfOcrState::Done);
    let path = dir.path().join("scan.pdf");
    std::fs::write(&path, b"somebody else's work").unwrap();
    click_drawn(cx, "pdf-ocr-save");
    settle(cx);
    click_drawn(cx, "pdf-ocr-save-overwrite");
    wait_pdf(cx, "refusal", |cx| drawn(cx, "pdf-print-error"));
    assert_eq!(std::fs::read(&path).unwrap(), b"somebody else's work");
    assert_eq!(ocr_state(&ws, cx), PdfOcrState::Done, "a copy still works");
}

#[gpui::test]
fn a_scan_without_words_offers_nothing_to_save(cx: &mut TestAppContext) {
    let _guard = ocr_test_lock();
    let blank = pdf("/MediaBox [0 0 600 800]", "", "q Q");
    let (_dir, _ws, cx) = recognized(cx, blank, PdfOcrState::Empty);
    assert!(!drawn(cx, "pdf-ocr-save"));
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The PDF reader on real files: pages, zoom, selection, passwords and the keyboard.

use std::path::{Path, PathBuf};

use gpui::{Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, point, px, size};

use super::pdf_tab::{find_in_pdf, open_written_pdf, settle, text_pdf, wait_pdf, write_pdf};
use super::*;
use crate::settings::SettingsStore;
use gpui::Focusable as _;

const LOCKED: &[u8] = include_bytes!("fixtures/locked.pdf");

/// A PDF of `count` empty pages, each `width` x `height` points.
fn blank_pdf(count: usize, width: u32, height: u32) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blank.pdf");
    let kids: Vec<_> = (0..count).map(|i| format!("{} 0 R", i + 3)).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {count} /Kids [{}] >>",
            kids.join(" ")
        )
        .into_bytes(),
    ];
    let page = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] >>");
    objects.extend((0..count).map(|_| page.clone().into_bytes()));
    write_pdf(&path, &objects);
    std::fs::read(&path).unwrap()
}

fn controls(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> gpui_pdf::ReaderState {
    ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx))
}

#[track_caller]
fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.run_until_parked();
    let Some(bounds) = cx.debug_bounds(selector) else {
        panic!("{selector} should be drawn");
    };
    bounds
}

fn wheel(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, x: f32, y: f32) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(x), px(y))),
        ..ScrollEvent::default()
    });
    settle(cx);
}

fn tab_count(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    ws.update(cx, |ws, cx| ws.session_snapshot(cx).tabs.len())
}

/// Opens the PDF over the folder of the active tab.
fn open_here(ws: &Entity<Workspace>, path: PathBuf, cx: &mut VisualTestContext) {
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.update(cx, |_, cx| {
        cx.emit(crate::explorer::ExplorerEvent::OpenPdfHere { path });
    });
}

fn shown_pdf(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.update(cx, |ws, _| ws.pdf_ocr_state().is_some())
}

#[gpui::test]
fn next_and_previous_step_one_page_when_several_pages_fit(cx: &mut TestAppContext) {
    let (_dir, ws, cx) = open_written_pdf(cx, blank_pdf(12, 800, 150), "flat.pdf");
    assert_eq!(controls(&ws, cx).page, 0, "a PDF opens on its first page");
    let mut seen = Vec::new();
    for _ in 0..4 {
        cx.simulate_keystrokes("pagedown");
        settle(cx);
        seen.push(controls(&ws, cx).page);
    }
    assert_eq!(seen, [1, 2, 3, 4]);
    cx.simulate_keystrokes("end");
    settle(cx);
    assert_eq!(controls(&ws, cx).page, 11);
    seen.clear();
    for _ in 0..11 {
        cx.simulate_keystrokes("pageup");
        settle(cx);
        seen.push(controls(&ws, cx).page);
    }
    assert_eq!(seen, [10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
}

#[gpui::test]
fn a_page_wider_than_the_window_can_be_scrolled_sideways(cx: &mut TestAppContext) {
    let (_dir, ws, cx) = open_written_pdf(cx, blank_pdf(3, 612, 792), "wide.pdf");
    cx.simulate_resize(size(px(900.), px(700.)));
    settle(cx);
    for _ in 0..3 {
        cx.simulate_keystrokes("ctrl-=");
        settle(cx);
    }
    assert!(controls(&ws, cx).zoom_percent > 150);
    let view = bounds(cx, "pdf-view");
    let page = bounds(cx, "pdf-slot-0");
    assert!(page.size.width > view.size.width, "the page is wider");
    let at = view.center();
    // Steps as a touchpad sends them; past the edge they would be a swipe back.
    let side = |cx: &mut VisualTestContext, step: f32, there: &dyn Fn(Bounds<Pixels>) -> bool| {
        for _ in 0..40 {
            if there(bounds(cx, "pdf-slot-0")) {
                return true;
            }
            wheel(cx, at, step, 0.);
        }
        false
    };
    let left = side(cx, 50., &|page| page.left() >= view.left());
    assert!(left, "the left edge is reachable");
    let right = side(cx, -50., &|page| page.right() <= view.right() + px(1.));
    assert!(right, "the right edge is reachable");
    // Back at a size that fits, the page is centered again.
    cx.simulate_keystrokes("ctrl-0");
    cx.simulate_resize(size(px(1200.), px(700.)));
    settle(cx);
    let (view, page) = (bounds(cx, "pdf-view"), bounds(cx, "pdf-slot-0"));
    let off = f32::from(page.center().x - view.center().x).abs();
    assert!(off < 2., "a page that fits is centered, off by {off}");
}

#[gpui::test]
fn zooming_keeps_the_place_that_is_being_read(cx: &mut TestAppContext) {
    let (_dir, ws, cx) = open_written_pdf(cx, blank_pdf(4, 612, 792), "zoom.pdf");
    let view = bounds(cx, "pdf-view");
    // Half way down page 2.
    cx.simulate_keystrokes("pagedown");
    settle(cx);
    wheel(cx, view.center(), 0., -400.);
    let spot = |cx: &mut VisualTestContext| {
        let page = bounds(cx, "pdf-slot-1");
        (view.center().y - page.top()) / page.size.height
    };
    let before = spot(cx);
    cx.simulate_keystrokes("ctrl-=");
    settle(cx);
    let after = spot(cx);
    assert_eq!(controls(&ws, cx).page, 1);
    assert!((before - after).abs() < 0.02, "{before} became {after}");
}

#[gpui::test]
fn releasing_the_mouse_outside_the_reader_ends_the_selection(cx: &mut TestAppContext) {
    let (_dir, ws, cx) = open_written_pdf(cx, text_pdf(false), "select.pdf");
    let page = bounds(cx, "pdf-slot-0");
    // The words sit about an eighth of the way down.
    let line = page.top() + page.size.height * 0.11;
    let from = point(page.left() + page.size.width * 0.12, line);
    let to = point(page.left() + page.size.width * 0.3, line);
    cx.simulate_mouse_move(from, None, Modifiers::none());
    settle(cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    // Let go over the title row, above the reader.
    let outside = bounds(cx, "pdf-ribbon").center();
    cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert!(
        controls(&ws, cx).has_selection,
        "the drag ends as a selection"
    );
    cx.simulate_keystrokes("ctrl-c");
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    let first = copied(cx);
    assert!(first.is_some());
    // Moving on without a button held leaves the selection as it is.
    cx.simulate_mouse_move(
        point(page.left() + page.size.width * 0.5, line),
        None,
        Modifiers::none(),
    );
    settle(cx);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(copied(cx), first);
}

#[gpui::test]
fn letters_that_are_reader_keys_can_be_typed_in_the_search_box(cx: &mut TestAppContext) {
    let (_dir, _ws, cx) = open_written_pdf(cx, text_pdf(false), "typing.pdf");
    find_in_pdf(cx, "");
    cx.simulate_keystrokes("n e x w p left z home a");
    settle(cx);
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let typed = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(typed.as_deref(), Some("anexwzp"));
}

/// Opens `locked.pdf` in a tab of its own and waits for the question about its password.
fn open_locked(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    PathBuf,
    Entity<Workspace>,
    &mut VisualTestContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.pdf");
    std::fs::write(&path, LOCKED).unwrap();
    let (ws, cx) = super::pdf_tab::open_pdf_tab(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    ws.update_in(cx, |ws, window, cx| {
        ws.open_pdf_tab(0, path.clone(), window, cx);
    });
    wait_pdf(cx, "the password question", |cx| {
        cx.debug_bounds("pdf-password-ok").is_some()
    });
    settle(cx);
    (dir, path, ws, cx)
}

#[gpui::test]
fn after_the_password_the_keys_work_in_the_pdf(cx: &mut TestAppContext) {
    let (_dir, _path, ws, cx) = open_locked(cx);
    cx.simulate_input("wrong");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(controls(&ws, cx).pages, 0);
    // The field has the keyboard again for another try.
    cx.simulate_input("secret");
    cx.simulate_keystrokes("enter");
    wait_pdf(cx, "the unlocked pages", |cx| controls(&ws, cx).pages == 2);
    settle(cx);
    cx.simulate_keystrokes("pagedown");
    settle(cx);
    assert_eq!(controls(&ws, cx).page, 1);
}

#[gpui::test]
fn a_locked_pdf_in_another_tab_leaves_the_keyboard_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.pdf");
    std::fs::write(&path, LOCKED).unwrap();
    let (ws, cx) = super::pdf_tab::open_pdf_tab(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    // The PDF opens, and another tab comes forward before the file was read.
    let ix = ws.update_in(cx, |ws, window, cx| {
        ws.open_pdf_tab(0, path, window, cx);
        let ix = ws.active;
        ws.activate(0, window, cx);
        ix
    });
    settle(cx);
    let list = ws.update(cx, |ws, _| ws.active_view().clone());
    let in_list = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| list.read(cx).focus_handle(cx).contains_focused(window, cx))
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    settle(cx);
    assert!(in_list(cx), "the list keeps the keyboard");
    // Going to the locked tab puts the keyboard in its password field.
    ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
    settle(cx);
    cx.simulate_input("secret");
    cx.simulate_keystrokes("enter");
    wait_pdf(cx, "the unlocked pages", |cx| controls(&ws, cx).pages == 2);
}

#[gpui::test]
fn cancelling_the_password_goes_back_to_the_folder(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.pdf");
    std::fs::write(&path, LOCKED).unwrap();
    let (ws, cx) = super::pdf_tab::open_pdf_tab(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    ws.update_in(cx, |ws, window, cx| {
        ws.activate(0, window, cx);
    });
    open_here(&ws, path, cx);
    let tabs = tab_count(&ws, cx);
    wait_pdf(cx, "the password question", |cx| {
        cx.debug_bounds("pdf-password-ok").is_some()
    });
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(tab_count(&ws, cx), tabs, "the tab stays");
    assert!(!shown_pdf(&ws, cx), "the folder is shown again");
}

#[gpui::test]
fn cancelling_the_password_in_its_own_tab_closes_that_tab(cx: &mut TestAppContext) {
    let (_dir, _path, ws, cx) = open_locked(cx);
    let tabs = tab_count(&ws, cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(tab_count(&ws, cx), tabs - 1);
}

#[gpui::test]
fn going_back_to_a_pdf_does_not_put_it_first_in_recents(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recent.pdf");
    std::fs::write(&path, blank_pdf(1, 612, 792)).unwrap();
    let (ws, cx) = super::pdf_tab::open_pdf_tab(cx);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    open_here(&ws, path.clone(), cx);
    wait_pdf(cx, "the PDF is the last thing opened", |cx| {
        shown_pdf(&ws, cx) && cx.update(|_, cx| recents(cx)).first() == Some(&path)
    });
    settle(cx);
    cx.simulate_keystrokes("alt-left");
    wait_pdf(cx, "the folder is shown again", |cx| !shown_pdf(&ws, cx));
    settle(cx);
    cx.update(|_, cx| {
        SettingsStore::global(cx)
            .read(cx)
            .state
            .remember(Path::new(r"C:\later"), true);
    });
    cx.simulate_keystrokes("alt-right");
    wait_pdf(cx, "the PDF is shown again", |cx| shown_pdf(&ws, cx));
    settle(cx);
    let after = cx.update(|_, cx| recents(cx));
    assert_eq!(after[0], PathBuf::from(r"C:\later"), "{after:?}");
}

fn recents(cx: &mut App) -> Vec<PathBuf> {
    SettingsStore::global(cx)
        .read(cx)
        .state
        .get()
        .recent
        .clone()
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_folder_named_like_a_pdf_opens_as_a_folder(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![dir("scans.pdf"), file("notes.pdf", 100)]);
    fs.insert_dir(r"C:\docs\scans.pdf", vec![file("one.txt", 1)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    view.update(cx, |e, cx| {
        e.navigate(PathBuf::from(r"C:\docs\scans.pdf"), NavKind::New, cx);
    });
    wait_until(cx, &view, "the folder", loaded(r"C:\docs\scans.pdf"));
    assert!(!shown_pdf(&ws, cx));
    // The same from "Open in new tab".
    ws.update_in(cx, |ws, window, cx| {
        ws.open_tab(PathBuf::from(r"C:\docs\scans.pdf"), 1, true, window, cx);
    });
    wait_screen(cx, "a second tab", |cx| tab_count(&ws, cx) == 2);
    assert!(!shown_pdf(&ws, cx));
    // A file of that name still opens as a PDF.
    view.update(cx, |e, cx| {
        e.navigate(PathBuf::from(r"C:\docs\notes.pdf"), NavKind::New, cx);
    });
    wait_screen(cx, "the PDF", |cx| shown_pdf(&ws, cx));
}

#[gpui::test]
fn a_print_that_fails_says_so(cx: &mut TestAppContext) {
    let (dir, _ws, cx) = open_written_pdf(cx, blank_pdf(1, 612, 792), "print.pdf");
    // Taken away before it could be printed.
    std::fs::remove_file(dir.path().join("print.pdf")).unwrap();
    cx.simulate_keystrokes("ctrl-p");
    wait_pdf(cx, "the reason", |cx| {
        cx.debug_bounds("pdf-print-error").is_some()
    });
}

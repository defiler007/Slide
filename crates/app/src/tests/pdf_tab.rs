//! A PDF tab keeps the window chrome: the tab strip, the title row with the close button, and
//! Ctrl+P to print.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{px, size};

use super::*;
use crate::assets::Icon;
use crate::saved_workspaces::WorkspaceStore;
use crate::settings::{SettingsStore, TabLayout, TabStripPlace};
use crate::workspace::pdf::PDF_PRINT_FOR_TEST;

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

/// A window on `C:\docs` with tabs on top in their own row, then `notes.pdf` opened in a tab.
fn open_pdf_tab(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    rust_i18n::set_locale("en");
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\docs",
        vec![file("notes.pdf", 100), file("readme.txt", 10)],
    );
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.tab_layout = TabLayout::Horizontal;
                    st.tab_strip_place = TabStripPlace::OwnRow;
                },
                cx,
            );
        });
    });
    settle(cx);
    ws.update_in(cx, |ws, window, cx| {
        ws.open_pdf_tab(0, PathBuf::from(r"C:\docs\notes.pdf"), window, cx);
    });
    settle(cx);
    (ws, cx)
}

#[gpui::test]
fn a_pdf_tab_keeps_the_tab_strip_and_the_close_button(cx: &mut TestAppContext) {
    let (ws, cx) = open_pdf_tab(cx);
    assert_eq!(
        ws.update(cx, |ws, _| ws.tab_views().count()),
        2,
        "the PDF opens in a tab of its own"
    );
    assert!(drawn(cx, "pdf-page"), "the PDF page is shown");
    assert!(drawn(cx, "tab-strip"), "the tab strip stays on a PDF tab");
    assert!(drawn(cx, "tab-0"), "the folder tab stays reachable");
    assert!(drawn(cx, "tab-1"), "the PDF tab is on the strip");
    assert!(drawn(cx, "title-row"), "the PDF tab keeps the title row");
    assert!(
        drawn(cx, "title-end"),
        "the PDF tab keeps the window close button"
    );
    assert!(
        drawn(cx, "title-search-slot"),
        "the PDF tab has the title search box"
    );
    assert!(
        drawn(cx, "open-workspaces"),
        "the Workspaces button stays on a PDF tab"
    );

    let folder = cx.debug_bounds("tab-0").expect("folder tab");
    cx.simulate_click(folder.center(), gpui::Modifiers::none());
    settle(cx);
    assert!(
        !drawn(cx, "pdf-page"),
        "clicking the folder tab leaves the PDF"
    );
    assert!(
        drawn(cx, "tab-strip"),
        "the tab strip stays after leaving the PDF"
    );
}

#[gpui::test]
fn ctrl_p_prints_the_open_pdf(cx: &mut TestAppContext) {
    *PDF_PRINT_FOR_TEST.lock() = None;
    let (_ws, cx) = open_pdf_tab(cx);
    cx.simulate_resize(size(px(1100.), px(700.)));
    settle(cx);
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    assert_eq!(
        PDF_PRINT_FOR_TEST.lock().clone(),
        Some(PathBuf::from(r"C:\docs\notes.pdf")),
        "Ctrl+P prints the PDF tab"
    );
}

#[gpui::test]
fn a_sidebar_folder_opens_from_a_pdf_tab(cx: &mut TestAppContext) {
    let (ws, cx) = open_pdf_tab(cx);
    ws.update_in(cx, |ws, window, cx| {
        ws.open_clicked(
            PathBuf::from(r"C:\docs"),
            gpui::Modifiers::none(),
            window,
            cx,
        );
    });
    settle(cx);
    assert!(
        !drawn(cx, "pdf-page"),
        "clicking a folder leaves the PDF and shows the folder"
    );
    assert_eq!(
        ws.update(cx, |ws, _| ws.tab_views().count()),
        2,
        "the folder tab already open comes forward"
    );
}

#[gpui::test]
fn a_workspace_keeps_pdf_and_folder_tabs(cx: &mut TestAppContext) {
    let (ws, cx) = open_pdf_tab(cx);
    let snapshot = ws.update(cx, |ws, cx| ws.session_snapshot(cx));
    assert!(
        snapshot.tabs.iter().any(|tab| tab.pdf.is_some()),
        "the snapshot stores the PDF tab"
    );
    assert!(
        snapshot.tabs.iter().any(|tab| tab.pdf.is_none()),
        "the snapshot stores the folder tab"
    );
    cx.update(|_, cx| {
        WorkspaceStore::global(cx).update(cx, |store, cx| {
            store.update(
                |w| {
                    w.save("Mixed", snapshot.tabs.clone(), snapshot.active)
                        .expect("save");
                },
                cx,
            );
        });
    });
    ws.update_in(cx, |ws, window, cx| {
        ws.open_tab(PathBuf::from(r"C:\docs"), 2, true, window, cx);
        ws.close_tab(1, window, cx);
        ws.close_tab(0, window, cx);
    });
    settle(cx);
    ws.update_in(cx, |ws, window, cx| {
        ws.open_saved_workspace("Mixed", window, cx);
    });
    settle(cx);
    assert!(
        drawn(cx, "pdf-page"),
        "opening the workspace restores the PDF"
    );
    assert_eq!(
        ws.update(cx, |ws, _| ws.tab_views().count()),
        2,
        "the folder tab comes back with the PDF"
    );
}

#[gpui::test]
fn all_tabs_lists_a_pdf_with_the_pdf_icon(cx: &mut TestAppContext) {
    let (ws, cx) = open_pdf_tab(cx);
    ws.update_in(cx, |ws, window, cx| {
        for _ in 0..6 {
            ws.open_tab(PathBuf::from(r"C:\docs"), 0, true, window, cx);
        }
    });
    settle(cx);
    cx.simulate_resize(size(px(720.), px(700.)));
    settle(cx);
    assert!(
        drawn(cx, "all-tabs"),
        "the tabs overflow: the All tabs list shows"
    );
    let at = cx.debug_bounds("all-tabs").expect("all-tabs").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    settle(cx);
    let labels = ws
        .update(cx, |ws, _| ws.menu_labels())
        .expect("the All tabs list opens");
    let glyphs = ws
        .update(cx, |ws, _| ws.menu_glyphs())
        .expect("the All tabs list opens");
    let pdf = labels
        .iter()
        .position(|label| label.contains("notes"))
        .unwrap_or_else(|| panic!("the PDF is listed: {labels:?}"));
    assert_eq!(
        glyphs[pdf],
        Some(Icon::Preview),
        "the PDF row uses the PDF icon: {labels:?} {glyphs:?}"
    );
    let folder = labels
        .iter()
        .position(|label| label == "docs")
        .unwrap_or_else(|| panic!("a folder tab is listed: {labels:?}"));
    assert_eq!(
        glyphs[folder],
        Some(Icon::TabOpen),
        "a folder row keeps the tab icon: {labels:?} {glyphs:?}"
    );
}

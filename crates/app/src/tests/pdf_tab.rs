// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A PDF tab keeps the window chrome: the tab strip, the title row with the close button, and
//! Ctrl+P to print.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{px, size};

use super::*;
use crate::assets::Icon;
use crate::saved_workspaces::WorkspaceStore;
use crate::settings::{SettingsStore, TabLayout, TabStripPlace};
use crate::workspace::pdf::PDF_PRINT_FOR_TEST;

pub(super) fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

pub(super) fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

/// A window on `C:\docs` with tabs on top in their own row, then `notes.pdf` opened in a tab.
pub(super) fn open_pdf_tab(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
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
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn pdf_menu_open_reverses_activation_and_back_restores_the_list(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![file("notes.PDF", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    let path = PathBuf::from(r"C:\docs\notes.PDF");
    for internal in [true, false] {
        cx.update(|_, cx| {
            SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(
                    |st| {
                        st.pdf_in_app = internal;
                        if !internal {
                            st.nav_scope = crate::settings::NavScope::WithinTab;
                        }
                    },
                    cx,
                );
            });
        });
        right_click(&view, cx, Some(0));
        view.update(cx, |v, _| {
            let menu = v.context_menu.open.as_ref().unwrap();
            assert!(menu.commands().contains(&MenuCommand::Open));
            let label = if internal {
                t!("menu.open_externally")
            } else {
                t!("menu.open_internally")
            };
            assert!(menu.labels().contains(&label.to_string()));
            assert_eq!(menu.shortcut_of(&label), None);
        });
        run_command(&view, cx, MenuCommand::Open);
        settle(cx);
        if internal {
            wait_shell_in(cx, "external PDF menu command", || {
                !shell.opened.lock().is_empty()
            });
            assert_eq!(shell.opened.lock().pop(), Some(path.clone()));
            assert!(!drawn(cx, "pdf-page"));
            continue;
        }
        assert!(drawn(cx, "pdf-page"));
        ws.update(cx, |ws, cx| {
            let tabs = ws.session_snapshot(cx).tabs;
            assert_eq!(ws.active, 0);
            assert_eq!(tabs.len(), 1);
            assert_eq!(tabs[0].pdf.as_ref(), Some(&path));
        });
        cx.simulate_keystrokes("alt-left");
        settle(cx);
        assert!(!drawn(cx, "pdf-page"));
        assert!(drawn(cx, "name:notes.PDF"));
        view.update(cx, |v, _| assert_eq!(selected_names(v), ["notes.PDF"]));
    }
    assert!(shell.opened.lock().is_empty());
    double_click_drawn(cx, "name:notes.PDF");
    wait_shell_in(cx, "external PDF double-click", || {
        !shell.opened.lock().is_empty()
    });
    assert_eq!(*shell.opened.lock(), [path]);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn open_externally_asks_for_another_app_when_slide_is_the_handler(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![file("notes.pdf", 1)]);
    let shell = Arc::new(FakeShell::default());
    shell.arke_types.lock().push("pdf".into());
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), r"C:\docs");
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    right_click(&view, cx, Some(0));
    run_command(&view, cx, MenuCommand::Open);
    wait_shell_in(cx, "app chooser", || !shell.chose_app.lock().is_empty());
    assert_eq!(
        *shell.chose_app.lock(),
        [PathBuf::from(r"C:\docs\notes.pdf")]
    );
    assert!(shell.opened.lock().is_empty());
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn pdf_activation_stays_here_and_back_restores_the_list(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![file("a.pdf", 1), file("b.pdf", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    double_click_drawn(cx, "name:a.pdf");
    settle(cx);
    assert!(drawn(cx, "pdf-page"));
    ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].pdf, Some(PathBuf::from(r"C:\docs\a.pdf")));
    });
    click_drawn(cx, "back");
    settle(cx);
    assert!(drawn(cx, "name:a.pdf"));
    view.update(cx, |v, _| assert_eq!(selected_names(v), ["a.pdf"]));

    click_drawn(cx, "name:b.pdf");
    cx.simulate_keystrokes("enter");
    settle(cx);
    ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].pdf, Some(PathBuf::from(r"C:\docs\b.pdf")));
    });
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    view.update(cx, |v, _| assert_eq!(selected_names(v), ["b.pdf"]));

    // Ctrl+Enter remains separate. Open reverses the in-app default and leaves this tab.
    cx.simulate_keystrokes("ctrl-enter");
    settle(cx);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 1);
    cx.simulate_keystrokes("ctrl-1");
    settle(cx);
    right_click(&view, cx, Some(1));
    run_command(&view, cx, MenuCommand::Open);
    wait_shell_in(cx, "external PDF menu command", || {
        !shell.opened.lock().is_empty()
    });
    assert_eq!(
        shell.opened.lock().pop(),
        Some(PathBuf::from(r"C:\docs\b.pdf"))
    );
    ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        assert_eq!(ws.active, 0);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].pdf, None);
        assert_eq!(tabs[1].pdf, Some(PathBuf::from(r"C:\docs\b.pdf")));
    });
    assert!(!drawn(cx, "pdf-page"));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn home_and_recycle_bin_leave_an_in_place_pdf_intact(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![file("notes.pdf", 1)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    double_click_drawn(cx, "name:notes.pdf");
    settle(cx);
    for recycle in [false, true] {
        assert!(drawn(cx, "pdf-page"));
        if recycle {
            open_recycle(cx);
        } else {
            open_home(cx, false);
        }
        settle(cx);
        assert!(!drawn(cx, "pdf-page"));
        ws.update(cx, |ws, cx| {
            let tabs = ws.session_snapshot(cx).tabs;
            assert_eq!(tabs.len(), 2);
            assert_eq!(tabs[0].pdf, Some(PathBuf::from(r"C:\docs\notes.pdf")));
        });
        cx.simulate_keystrokes("ctrl-w");
        settle(cx);
    }
    assert!(drawn(cx, "pdf-page"));
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert!(drawn(cx, "name:notes.pdf"));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_favorite_pdf_opens_over_the_current_folder(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\work", vec![file("readme.txt", 1)]);
    fs.insert_dir(r"C:\docs", vec![file("notes.pdf", 1)]);
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), r"C:\work");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\work"));
    let path = PathBuf::from(r"C:\docs\notes.pdf");
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.pin_file(&path);
                },
                cx,
            );
        });
    });
    ws.update_in(cx, |ws, window, cx| {
        ws.open_clicked(path.clone(), gpui::Modifiers::none(), window, cx);
    });
    settle(cx);
    ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].pdf.as_ref(), Some(&path));
    });
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert!(drawn(cx, "name:readme.txt"));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn enter_on_several_pdfs_keeps_the_first_here(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![file("a.pdf", 1), file("b.pdf", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    click_drawn(cx, "name:a.pdf");
    cx.simulate_keystrokes("shift-down enter");
    settle(cx);
    ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        assert_eq!(ws.active, 0);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].pdf, Some(PathBuf::from(r"C:\docs\a.pdf")));
        assert_eq!(tabs[1].pdf, Some(PathBuf::from(r"C:\docs\b.pdf")));
    });
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert!(drawn(cx, "name:a.pdf"));
    view.update(cx, |v, _| assert_eq!(selected_names(v), ["a.pdf", "b.pdf"]));
    assert!(shell.opened.lock().is_empty());
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn explicit_pdf_tabs_override_external_open(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\docs",
        vec![file("a.PDF", 1), file("b.pdf", 1), file("c.txt", 1)],
    );
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.pdf_in_app = false, cx);
        });
    });
    click_drawn(cx, "name:a.PDF");
    cx.simulate_keystrokes("enter");
    wait_shell_in(cx, "ordinary Enter uses the default app", || {
        !shell.opened.lock().is_empty()
    });
    let first = PathBuf::from(r"C:\docs\a.PDF");
    assert_eq!(shell.opened.lock().as_slice(), std::slice::from_ref(&first));
    cx.simulate_keystrokes("ctrl-enter");
    settle(cx);
    assert!(drawn(cx, "pdf-page"));
    ws.update(cx, |ws, cx| {
        assert_eq!(ws.active, 1);
        assert_eq!(ws.session_snapshot(cx).tabs[1].pdf.as_ref(), Some(&first));
    });

    cx.simulate_keystrokes("ctrl-1");
    settle(cx);
    right_click(&view, cx, Some(1));
    view.update(cx, |v, _| {
        let menu = v.context_menu.open.as_ref().unwrap();
        assert_eq!(
            menu.shortcut_of(&t!("menu.open_in_new_tab")),
            Some("Ctrl+Enter")
        );
        assert!(!menu.commands().contains(&MenuCommand::OpenAsFolder));
    });
    run_command(&view, cx, MenuCommand::OpenInNewTab);
    settle(cx);
    assert!(drawn(cx, "pdf-page"));
    ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        assert_eq!(ws.active, 1);
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[1].pdf, Some(PathBuf::from(r"C:\docs\b.pdf")));
        assert_eq!(tabs[2].pdf.as_ref(), Some(&first));
    });
    assert_eq!(*shell.opened.lock(), [first]);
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
        drawn(cx, "foot-save-workspace"),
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
fn pdf_find_stays_reachable_and_filters_in_a_crowded_title_bar(cx: &mut TestAppContext) {
    let (ws, cx) = open_pdf_tab(cx);
    ws.update_in(cx, |ws, window, cx| {
        for _ in 0..6 {
            ws.open_tab(PathBuf::from(r"C:\docs"), 0, false, window, cx);
        }
    });
    cx.simulate_resize(size(px(720.), px(640.)));
    settle(cx);
    assert!(drawn(cx, "title-search-slot"));
    assert!(drawn(cx, "pdf-ribbon"));
    click_drawn(cx, "pdf-find");
    settle(cx);
    assert!(drawn(cx, "pdf-find-options"));
    click_drawn(cx, "pdf-match-case");
    click_drawn(cx, "pdf-whole-words");
    click_drawn(cx, "pdf-current-page");
    let options = ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx).options);
    assert!(options.match_case && options.whole_words);
    assert_eq!(options.page, Some(0));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!drawn(cx, "pdf-find-options"));
    cx.simulate_keystrokes("ctrl-f");
    settle(cx);
    assert!(drawn(cx, "pdf-find-options"));
    cx.simulate_keystrokes("escape");
    click_drawn(cx, "page-search");
    settle(cx);
    assert!(drawn(cx, "pdf-find-options"));
}

#[gpui::test]
fn reader_rotation_and_page_navigation_work_on_a_real_document(cx: &mut TestAppContext) {
    use std::fmt::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("three.pdf");
    let mut doc = String::from("%PDF-1.4\n");
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600] >>";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>",
        page,
        page,
        page,
    ];
    let mut xref = String::from("xref\n0 6\n0000000000 65535 f \n");
    for (index, object) in objects.iter().enumerate() {
        writeln!(xref, "{:010} 00000 n ", doc.len()).unwrap();
        writeln!(doc, "{} 0 obj\n{object}\nendobj", index + 1).unwrap();
    }
    let offset = doc.len();
    writeln!(
        doc,
        "{xref}trailer\n<< /Root 1 0 R /Size 6 >>\nstartxref\n{offset}\n%%EOF"
    )
    .unwrap();
    std::fs::write(&path, &doc).unwrap();
    let (ws, cx) = open_pdf_tab(cx);
    cx.simulate_resize(size(px(1200.), px(650.)));
    ws.update_in(cx, |ws, window, cx| {
        ws.open_pdf_tab(0, path.clone(), window, cx);
    });
    let state = |cx: &mut VisualTestContext| ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx));
    wait_screen(cx, "three PDF pages", |cx| state(cx).pages == 3);
    settle(cx);
    click_drawn(cx, "pdf-last");
    settle(cx);
    assert_eq!(state(cx).page, 2);
    click_drawn(cx, "pdf-rotate-right");
    settle(cx);
    assert_eq!(state(cx).rotation, 1);
    assert_eq!(state(cx).page, 2);
    cx.simulate_keystrokes("ctrl-shift--");
    settle(cx);
    assert_eq!(state(cx).rotation, 0);
    cx.simulate_keystrokes("ctrl-shift-=");
    settle(cx);
    assert_eq!(state(cx).rotation, 1);
    click_drawn(cx, "pdf-rotate-left");
    click_drawn(cx, "pdf-first");
    settle(cx);
    assert_eq!(state(cx).page, 0);
    assert_eq!(state(cx).rotation, 0);
    assert_eq!(std::fs::read_to_string(path).unwrap(), doc);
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
        glyphs[pdf], None,
        "the PDF row uses the file's own icon, not a command glyph: {labels:?} {glyphs:?}"
    );
    assert_eq!(
        ws.update(cx, |ws, cx| ws.pdf_tab_look(cx)),
        Some(arke_core::file_look::Look::of(
            arke_core::filetype::FileKind::Pdf,
            "pdf"
        )),
        "the PDF tab uses the same icon as the file in the list"
    );
    let folder = labels
        .iter()
        .position(|label| label.contains("docs") && !label.contains("notes"))
        .unwrap_or_else(|| panic!("a folder tab is listed: {labels:?}"));
    assert_eq!(
        glyphs[folder],
        Some(Icon::TabOpen),
        "a folder row keeps the tab icon: {labels:?} {glyphs:?}"
    );
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn opening_a_pdf_puts_it_on_the_recent_list(cx: &mut TestAppContext) {
    let (_ws, cx) = open_pdf_tab(cx);
    cx.update(|_, cx| {
        let recent = SettingsStore::global(cx)
            .read(cx)
            .state
            .get()
            .recent
            .clone();
        assert!(
            recent
                .iter()
                .any(|path| path == &PathBuf::from(r"C:\docs\notes.pdf")),
            "opened PDFs join recent folders: {recent:?}"
        );
    });
}

pub(super) fn ocr_test_lock() -> parking_lot::MutexGuard<'static, ()> {
    static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    LOCK.lock()
}

pub(super) fn find_in_pdf(cx: &mut VisualTestContext, query: &str) {
    click_drawn(cx, "pdf-find");
    settle(cx);
    cx.simulate_input(query);
    settle(cx);
}

fn select_pdf_page(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let page = cx
        .debug_bounds("pdf-page")
        .unwrap_or_else(|| panic!("pdf-page should be drawn"));
    let ribbon = cx
        .debug_bounds("pdf-ribbon")
        .unwrap_or_else(|| panic!("pdf-ribbon should be drawn"));
    let from = gpui::point(
        page.origin.x + page.size.width * 0.3,
        ribbon.origin.y + ribbon.size.height + px(80.),
    );
    let to = gpui::point(
        page.origin.x + page.size.width * 0.7,
        ribbon.origin.y + ribbon.size.height + px(160.),
    );
    cx.simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
}

pub(super) fn wait_pdf(
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn write_pdf(path: &std::path::Path, objects: &[Vec<u8>]) {
    use std::fmt::Write as _;
    let mut doc = b"%PDF-1.4\n".to_vec();
    let mut xref = String::from("xref\n0 ");
    xref.push_str(&(objects.len() + 1).to_string());
    xref.push_str("\n0000000000 65535 f \n");
    for (index, object) in objects.iter().enumerate() {
        let _ = writeln!(xref, "{:010} 00000 n ", doc.len());
        doc.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        doc.extend_from_slice(object);
        doc.extend_from_slice(b"\nendobj\n");
    }
    let offset = doc.len();
    doc.extend_from_slice(xref.as_bytes());
    doc.extend_from_slice(
        format!(
            "trailer\n<< /Root 1 0 R /Size {} >>\nstartxref\n{offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    std::fs::write(path, doc).unwrap();
}

pub(super) fn text_pdf(invisible: bool) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("text.pdf");
    let render = if invisible { "3 Tr" } else { "0 Tr" };
    let content = format!("BT /F1 24 Tf {render} 72 700 Td (Invoice needle 42) Tj ET");
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
    ];
    write_pdf(&path, &objects);
    std::fs::read(&path).unwrap()
}

pub(super) fn scan_pdf(pages: usize) -> Vec<u8> {
    use image::ImageEncoder as _;
    let png = include_bytes!("fixtures/scan-needle.png");
    let image = image::ImageReader::new(std::io::Cursor::new(png.as_slice()))
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap()
        .into_rgb8();
    let (w, h) = image.dimensions();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .write_image(image.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {pages} /Kids [{}] >>",
            (0..pages)
                .map(|i| format!("{} 0 R", 3 + i * 3))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into_bytes(),
    ];
    for i in 0..pages {
        let page = 3 + i * 3;
        let image_obj = page + 1;
        let content_obj = page + 2;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /XObject << /Im0 {image_obj} 0 R >> >> /Contents {content_obj} 0 R >>"
            )
            .into_bytes(),
        );
        let mut image_body = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpeg.len()
        )
        .into_bytes();
        image_body.extend_from_slice(&jpeg);
        image_body.extend_from_slice(b"\nendstream");
        objects.push(image_body);
        let content = format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q");
        objects.push(
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
            .into_bytes(),
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scan.pdf");
    write_pdf(&path, &objects);
    std::fs::read(&path).unwrap()
}

pub(super) fn open_written_pdf<'a>(
    cx: &'a mut TestAppContext,
    bytes: Vec<u8>,
    name: &str,
) -> (
    tempfile::TempDir,
    Entity<Workspace>,
    &'a mut VisualTestContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let (ws, cx) = open_pdf_tab(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    ws.update_in(cx, |ws, window, cx| {
        ws.open_pdf_tab(0, path, window, cx);
    });
    wait_pdf(cx, "PDF pages", |cx| {
        ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx).pages > 0)
    });
    settle(cx);
    (dir, ws, cx)
}

#[gpui::test]
fn a_text_pdf_hides_the_ocr_button_and_search_uses_the_native_layer(cx: &mut TestAppContext) {
    let _guard = ocr_test_lock();
    let recognized = crate::pdf_ocr::pages_recognized();
    let (_dir, ws, cx) = open_written_pdf(cx, text_pdf(false), "text.pdf");
    wait_pdf(cx, "native text probe", |cx| {
        matches!(
            ws.update(cx, |ws, _| ws.pdf_ocr_state()),
            Some(crate::workspace::pdf::PdfOcrState::HasText)
        )
    });
    assert!(!drawn(cx, "pdf-ocr"), "a PDF with a text layer hides OCR");
    find_in_pdf(cx, "needle");
    wait_pdf(cx, "native search", |cx| {
        ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx).matches > 0)
    });
    assert_eq!(
        crate::pdf_ocr::pages_recognized(),
        recognized,
        "opening a text PDF does not run OCR"
    );
}

#[gpui::test]
fn an_invisible_text_layer_hides_the_ocr_button(cx: &mut TestAppContext) {
    let _guard = ocr_test_lock();
    let (_dir, ws, cx) = open_written_pdf(cx, text_pdf(true), "invisible.pdf");
    wait_pdf(cx, "invisible text probe", |cx| {
        matches!(
            ws.update(cx, |ws, _| ws.pdf_ocr_state()),
            Some(crate::workspace::pdf::PdfOcrState::HasText)
        )
    });
    assert!(
        !drawn(cx, "pdf-ocr"),
        "invisible OCR text already in the PDF counts as a text layer"
    );
}

#[gpui::test]
fn a_scanned_pdf_shows_ocr_and_search_works_after_the_click(cx: &mut TestAppContext) {
    let _guard = ocr_test_lock();
    let loaded_before = crate::pdf_ocr::engine_loaded();
    let recognized = crate::pdf_ocr::pages_recognized();
    let (_dir, ws, cx) = open_written_pdf(cx, scan_pdf(1), "scan.pdf");
    wait_pdf(cx, "scan probe", |cx| {
        matches!(
            ws.update(cx, |ws, _| ws.pdf_ocr_state()),
            Some(crate::workspace::pdf::PdfOcrState::NoText)
        )
    });
    settle(cx);
    assert!(drawn(cx, "pdf-ocr"), "a scan with no text layer shows OCR");
    assert_eq!(
        crate::pdf_ocr::pages_recognized(),
        recognized,
        "opening a scan does not OCR until the click"
    );
    if !loaded_before {
        assert!(
            !crate::pdf_ocr::engine_loaded(),
            "opening a scan does not load the OCR models"
        );
    }
    find_in_pdf(cx, "needle");
    settle(cx);
    assert_eq!(
        ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx).matches),
        0,
        "search finds nothing on a scan before OCR"
    );
    cx.simulate_keystrokes("escape");
    settle(cx);
    click_drawn(cx, "pdf-ocr");
    wait_pdf(cx, "OCR listed", |cx| {
        cx.update(|_, cx| {
            crate::op_center::OpCenter::jobs(cx)
                .iter()
                .any(|job| job.title().contains("scan.pdf"))
        })
    });
    wait_pdf(cx, "OCR finished", |cx| {
        matches!(
            ws.update(cx, |ws, _| ws.pdf_ocr_state()),
            Some(crate::workspace::pdf::PdfOcrState::Done)
        )
    });
    assert!(
        cx.update(|_, cx| {
            crate::op_center::OpCenter::jobs(cx)
                .iter()
                .any(|job| job.title().contains("scan.pdf") && !job.running())
        }),
        "finished OCR stays in the operations list"
    );
    settle(cx);
    assert!(!drawn(cx, "pdf-ocr"), "OCR hides after a successful pass");
    find_in_pdf(cx, "needle");
    wait_pdf(cx, "OCR search", |cx| {
        ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx).matches > 0)
    });
    cx.simulate_keystrokes("escape");
    settle(cx);
    select_pdf_page(cx);
    settle(cx);
    assert!(
        ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx).has_selection),
        "dragging across the page selects the OCR text"
    );
    click_drawn(cx, "pdf-copy");
    settle(cx);
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert!(
        copied
            .as_deref()
            .is_some_and(|text| { text.to_lowercase().contains("needle") && text.contains(' ') }),
        "selection copies the OCR text with its spaces: {copied:?}"
    );
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pdf_right_click_opens_a_menu_of_reader_commands(cx: &mut TestAppContext) {
    let (_dir, _ws, cx) = open_written_pdf(cx, text_pdf(false), "text.pdf");
    wait_pdf(cx, "native text", |cx| {
        cx.debug_bounds("pdf-ribbon").is_some()
    });
    settle(cx);
    let page = cx
        .debug_bounds("pdf-page")
        .unwrap_or_else(|| panic!("pdf-page should be drawn"));
    let ribbon = cx
        .debug_bounds("pdf-ribbon")
        .unwrap_or_else(|| panic!("pdf-ribbon should be drawn"));
    let at = gpui::point(
        page.origin.x + page.size.width * 0.5,
        ribbon.origin.y + ribbon.size.height + px(90.),
    );
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    settle(cx);
    assert!(drawn(cx, "pdf-menu"), "right-click opens the PDF menu");
    assert!(drawn(cx, "pdf-menu-copy"), "the menu offers copy");
    assert!(drawn(cx, "pdf-menu-find"), "the menu offers find");
    assert!(drawn(cx, "pdf-menu-print"), "the menu offers print");
    let away = gpui::point(page.origin.x + px(12.), page.origin.y + px(12.));
    for button in [
        gpui::MouseButton::Left,
        gpui::MouseButton::Right,
        gpui::MouseButton::Middle,
    ] {
        cx.simulate_mouse_down(away, button, gpui::Modifiers::none());
        cx.simulate_mouse_up(away, button, gpui::Modifiers::none());
        settle(cx);
        assert!(
            !drawn(cx, "pdf-menu"),
            "{button:?} outside the menu closes it"
        );
        cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
        cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
        settle(cx);
        assert!(drawn(cx, "pdf-menu"));
    }
    click_drawn(cx, "pdf-menu-find");
    settle(cx);
    assert!(
        !drawn(cx, "pdf-menu"),
        "choosing a command closes the PDF menu"
    );
    assert!(
        drawn(cx, "pdf-find") || drawn(cx, "page-search"),
        "Find from the menu opens the PDF search box"
    );
}

#[gpui::test]
fn closing_a_pdf_tab_cancels_ocr(cx: &mut TestAppContext) {
    let _guard = ocr_test_lock();
    let (_dir, ws, cx) = open_written_pdf(cx, scan_pdf(3), "scan3.pdf");
    wait_pdf(cx, "scan probe", |cx| {
        matches!(
            ws.update(cx, |ws, _| ws.pdf_ocr_state()),
            Some(crate::workspace::pdf::PdfOcrState::NoText)
        )
    });
    settle(cx);
    click_drawn(cx, "pdf-ocr");
    ws.update_in(cx, |ws, window, cx| {
        ws.close_tab(0, window, cx);
    });
    wait_pdf(cx, "OCR workers stopped", |_| {
        crate::pdf_ocr::workers_running() == 0
    });
}

/// Pages that show nothing, `text` on the one after them.
fn long_pdf(blank: usize, text: &str) -> Arc<gpui_pdf::Document> {
    let content = format!("BT /F1 24 Tf 72 700 Td ({text}) Tj ET");
    let kids: Vec<_> = (0..=blank)
        .map(|page| format!("{} 0 R", page + 5))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            blank + 1,
            kids.join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>";
    objects.extend(std::iter::repeat_n(page.to_owned(), blank));
    objects.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents 4 0 R >>".to_owned());
    let objects: Vec<_> = objects.into_iter().map(String::into_bytes).collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.pdf");
    write_pdf(&path, &objects);
    gpui_pdf::parse(Arc::new(std::fs::read(&path).unwrap())).unwrap()
}

/// OCR would put its own text in the place of what a late page has.
#[test]
fn text_far_into_a_pdf_counts_as_its_text() {
    let late = long_pdf(400, "Invoice needle");
    assert_eq!(late.pages().len(), 401);
    assert!(crate::pdf_ocr::document_has_text(&late));
    assert!(!crate::pdf_ocr::document_has_text(&long_pdf(400, "")));
}

#[gpui::test]
fn ocr_reads_a_long_scan_to_its_end(cx: &mut TestAppContext) {
    use crate::workspace::pdf::PdfOcrState;
    let _guard = ocr_test_lock();
    let (_dir, ws, cx) = open_written_pdf(cx, scan_pdf(302), "book.pdf");
    let state = |cx: &mut VisualTestContext| ws.update(cx, |ws, _| ws.pdf_ocr_state());
    wait_pdf(cx, "scan probe", |cx| {
        state(cx) == Some(PdfOcrState::NoText)
    });
    ws.update(cx, Workspace::start_pdf_ocr);
    let all = PdfOcrState::Running {
        done: 0,
        total: 302,
    };
    assert_eq!(state(cx), Some(all));
    ws.update_in(cx, |ws, window, cx| ws.close_tab(ws.active, window, cx));
    wait_pdf(cx, "OCR workers stopped", |_| {
        crate::pdf_ocr::workers_running() == 0
    });
}

/// Another program wrote the PDF anew while its tab was open.
#[gpui::test]
fn opening_a_pdf_again_shows_what_the_file_has_now(cx: &mut TestAppContext) {
    use crate::workspace::pdf::PdfOcrState;
    let _guard = ocr_test_lock();
    let (dir, ws, cx) = open_written_pdf(cx, scan_pdf(3), "report.pdf");
    let path = dir.path().join("report.pdf");
    let controls =
        |cx: &mut VisualTestContext| ws.update(cx, |ws, cx| ws.pdf_controls_for_test(cx));
    let state = |cx: &mut VisualTestContext| ws.update(cx, |ws, _| ws.pdf_ocr_state());
    let failed = |cx: &mut VisualTestContext| cx.debug_bounds("pdf-load-failed").is_some();
    let open_again = |cx: &mut VisualTestContext, bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        ws.update_in(cx, |ws, window, cx| {
            ws.activate(0, window, cx);
            ws.open_pdf_tab(0, path.clone(), window, cx);
        });
    };
    wait_pdf(cx, "scan probe", |cx| {
        state(cx) == Some(PdfOcrState::NoText)
    });
    click_drawn(cx, "pdf-zoom-in");
    settle(cx);
    let zoom = controls(cx).zoom_percent;
    let tabs = ws.update(cx, |ws, cx| ws.session_snapshot(cx).tabs.len());

    open_again(cx, &text_pdf(false));
    wait_pdf(cx, "the new page", |cx| controls(cx).pages == 1);
    wait_pdf(cx, "the new text", |cx| {
        state(cx) == Some(PdfOcrState::HasText)
    });
    assert_eq!(controls(cx).zoom_percent, zoom, "zoomed as it was");
    let after = ws.update(cx, |ws, cx| ws.session_snapshot(cx).tabs.len());
    assert_eq!(after, tabs, "in the tab it has");

    // What can't be read is said, and tried again the next time.
    open_again(cx, b"half written");
    wait_pdf(cx, "the failure", failed);
    open_again(cx, &scan_pdf(2));
    wait_pdf(cx, "the pages again", |cx| {
        !failed(cx) && controls(cx).pages == 2
    });
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn duplicating_a_pdf_tab_opens_the_pdf_twice(cx: &mut TestAppContext) {
    let (ws, cx) = open_pdf_tab(cx);
    ws.update_in(cx, |ws, window, cx| {
        assert_eq!(ws.active, 1);
        ws.duplicate_tab(1, window, cx);
    });
    settle(cx);
    let path = PathBuf::from(r"C:\docs\notes.pdf");
    ws.update_in(cx, |ws, window, cx| {
        let pdfs = |ws: &Workspace, cx: &App| {
            let tabs = ws.session_snapshot(cx).tabs;
            tabs.into_iter().map(|tab| tab.pdf).collect::<Vec<_>>()
        };
        let twice = [None, Some(path.clone()), Some(path.clone())];
        assert_eq!(pdfs(ws, cx), twice);
        assert_eq!(ws.active, 2, "the new one is shown");
        ws.open_pdf_tab(0, path, window, cx);
        assert_eq!(pdfs(ws, cx), twice, "opening it finds one of them");
    });
}

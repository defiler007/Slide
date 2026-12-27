// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A tab on a PDF or a project stays on it wherever the tab goes: to another window, away with
//! its workspace and back, closed and reopened. What it left running or marked ends with it.

use std::path::{Path, PathBuf};

use gpui::{Modifiers, point, px};

use super::pdf_tab::{open_pdf_tab, open_written_pdf, scan_pdf, settle, wait_pdf};
use super::projects::{
    first_step, open_planning, open_ready_project, planning_list, ready_project, wait_for,
    wait_for_row,
};
use super::tab_drag::{release_at, start_tab_drag, workspaces};
use super::*;
use crate::saved_workspaces::WorkspaceStore;
use crate::settings::{LastTabAction, SessionTab, SettingsStore};

fn snapshot(cx: &mut VisualTestContext, window: gpui::WindowHandle<Workspace>) -> Vec<SessionTab> {
    cx.cx
        .update(|cx| window.read(cx).unwrap().session_snapshot(cx).tabs)
}

/// Whether somebody's mark says that a checklist of the project is open.
fn marked_open(root: &Path, list: &Path) -> bool {
    arke_project::list_is_open(root, list)
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pdf_tab_dragged_out_still_shows_the_pdf(cx: &mut TestAppContext) {
    let (_ws, cx) = open_pdf_tab(cx);
    let first = workspaces(cx)[0];
    let before = snapshot(cx, first);
    let at = before.iter().position(|tab| tab.pdf.is_some()).unwrap();
    start_tab_drag(cx, ["tab-0", "tab-1"][at]);
    release_at(cx, point(px(-40.), px(300.)), Modifiers::none());
    settle(cx);
    let windows = workspaces(cx);
    assert_eq!(windows.len(), 2, "a window of its own");
    let after = snapshot(cx, windows[1]);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].pdf, Some(PathBuf::from(r"C:\docs\notes.pdf")));
    assert_eq!(after[0].histories, before[at].histories, "no step is added");
}

#[gpui::test]
fn a_project_tab_dragged_out_still_shows_its_checklist(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Moved");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step);
    let at = ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        tabs.iter().position(|tab| tab.project.is_some()).unwrap()
    });
    start_tab_drag(cx, ["tab-0", "tab-1"][at]);
    release_at(cx, point(px(-40.), px(300.)), Modifiers::none());
    let windows = workspaces(cx);
    assert_eq!(windows.len(), 2);
    assert!(snapshot(cx, windows[1])[0].project.is_some());
    let mut open = None;
    for _ in 0..500 {
        cx.run_until_parked();
        open = snapshot(cx, windows[1])[0].project_checklist.clone();
        if open.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(open, Some(list));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_closed_pdf_tab_comes_back_with_the_steps_it_had(cx: &mut TestAppContext) {
    let (ws, cx) = open_pdf_tab(cx);
    let pdf_tab = |cx: &mut VisualTestContext| {
        ws.update(cx, |ws, cx| {
            let tabs = ws.session_snapshot(cx).tabs;
            let at = tabs.iter().position(|tab| tab.pdf.is_some())?;
            let history = ws.tab_views().nth(at)?.read(cx).history.clone();
            Some((at, history))
        })
    };
    let (at, steps) = pdf_tab(cx).unwrap();
    ws.update_in(cx, |ws, window, cx| ws.close_tab(at, window, cx));
    settle(cx);
    assert_eq!(pdf_tab(cx), None);
    cx.dispatch_action(crate::workspace::ReopenClosedTab);
    settle(cx);
    assert_eq!(pdf_tab(cx), Some((at, steps)));
}

#[gpui::test]
fn a_closed_project_tab_comes_back_with_its_checklist(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Reopened");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step);
    wait_for(cx, "the mark", || marked_open(&project.root, &list));
    ws.update_in(cx, |ws, window, cx| ws.close_tab(ws.active, window, cx));
    // Nobody has it open now, so it can be moved or renamed at once.
    wait_for(cx, "no mark", || !marked_open(&project.root, &list));
    cx.dispatch_action(crate::workspace::ReopenClosedTab);
    wait_for(cx, "the checklist", || marked_open(&project.root, &list));
}

#[gpui::test]
fn closing_the_last_tab_leaves_the_project_for_home(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Last");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.last_tab = LastTabAction::Home, cx);
        });
    });
    ws.update_in(cx, |ws, window, cx| {
        let other = usize::from(ws.active == 0);
        ws.close_tab(other, window, cx);
        ws.close_tab(0, window, cx);
    });
    settle(cx);
    let tabs = ws.update(cx, |ws, cx| ws.session_snapshot(cx).tabs);
    assert_eq!(tabs.len(), 1);
    assert!(tabs[0].home);
    assert_eq!(tabs[0].project, None, "the project is closed");
}

#[gpui::test]
fn leaving_a_workspace_ends_the_ocr_of_its_pdf(cx: &mut TestAppContext) {
    let (_dir, ws, cx) = open_written_pdf(cx, scan_pdf(3), "scan3.pdf");
    let ocr = |cx: &mut VisualTestContext| ws.update(cx, |ws, _| ws.pdf_ocr_state());
    wait_pdf(cx, "scan probe", |cx| {
        ocr(cx) == Some(crate::workspace::pdf::PdfOcrState::NoText)
    });
    let other = ws.update(cx, |ws, cx| {
        let mut tabs = ws.session_snapshot(cx).tabs;
        tabs.retain(|tab| tab.pdf.is_none());
        tabs
    });
    cx.update(|_, cx| {
        WorkspaceStore::global(cx).update(cx, |store, cx| {
            store.update(|w| drop(w.save("Other", other, 0)), cx);
        });
    });
    settle(cx);
    ws.update(cx, Workspace::start_pdf_ocr);
    let running = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            crate::op_center::OpCenter::jobs(cx)
                .iter()
                .any(crate::op_center::Job::running)
        })
    };
    assert!(running(cx));
    ws.update_in(cx, |ws, window, cx| {
        ws.open_saved_workspace("Other", window, cx);
    });
    settle(cx);
    assert_eq!(ocr(cx), None);
    assert!(!running(cx), "the job ends with its tab");
}

/// Whatever is asked for with a project shown comes in front, and the project stays open.
#[gpui::test]
fn pages_and_searches_open_beside_an_open_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Kept");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let slide = project.root.join("Kept.slide");
    let tag = cx.update(|_, cx| {
        crate::tags::TagStore::global(cx)
            .update(cx, |store, cx| store.make_tag("Work", None, cx))
            .unwrap()
    });
    for asked in ["home", "recycle", "search", "hotkey", "tag", "folder"] {
        ws.update_in(cx, |ws, window, cx| {
            ws.open_project_tab(0, slide.clone(), window, cx);
        });
        wait_for_row(cx, "project-row-Planning");
        match asked {
            "home" => open_home(cx, false),
            "recycle" => open_recycle(cx),
            "search" => ws.update_in(cx, |ws, window, cx| {
                ws.search_computer("kept".to_owned(), window, cx);
            }),
            "hotkey" => ws.update_in(cx, Workspace::focus_computer_search),
            "tag" => ws.update_in(cx, |ws, window, cx| ws.open_tag(tag, window, cx)),
            _ => ws.update_in(cx, |ws, window, cx| {
                // The folder that is under the project.
                let here = ws
                    .active_view()
                    .read(cx)
                    .display_path()
                    .unwrap()
                    .to_path_buf();
                ws.api_open(here, false, Vec::new(), window, cx);
            }),
        }
        settle(cx);
        assert!(
            cx.debug_bounds("project-row-Planning").is_none(),
            "{asked} is behind the project"
        );
        let kept = ws.update(cx, |ws, cx| {
            let tabs = ws.session_snapshot(cx).tabs;
            tabs.iter().filter(|tab| tab.project.is_some()).count()
        });
        assert_eq!(kept, 1, "{asked}");
    }
}

/// With the project's settings open, the mouse's Back button closes those, as the key does.
#[gpui::test]
fn the_back_button_leaves_the_settings_of_a_project_first(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Back");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.simulate_resize(gpui::size(px(1300.), px(800.)));
    settle(cx);
    click_drawn(cx, "bar-setup");
    settle(cx);
    let shown = |cx: &mut VisualTestContext| cx.debug_bounds("project-row-Planning").is_some();
    assert!(!shown(cx), "the settings are in its place");
    let back = gpui::MouseButton::Navigate(gpui::NavigationDirection::Back);
    let at = point(px(900.), px(500.));
    cx.simulate_mouse_down(at, back, Modifiers::none());
    cx.simulate_mouse_up(at, back, Modifiers::none());
    settle(cx);
    assert!(shown(cx), "the project itself is still open");
    click_drawn(cx, "bar-setup");
    settle(cx);
    assert!(!shown(cx), "the settings are in its place");
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    assert!(shown(cx), "and with the key");
}

/// "New tab" lists the open tabs: a project by its own name, not as the folder under it.
#[gpui::test]
fn an_open_project_is_listed_by_its_name(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Named");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    cx.simulate_keystrokes("ctrl-t");
    settle(cx);
    cx.simulate_input("Named.slide");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("project-row-Planning").is_some());
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A checklist in a tab or a window of its own, without the tree of its project.

use super::project_library::right_click;
use super::projects::{
    Opened, drawn, first_step, let_refresh, open_planning, open_ready_project, planning_list,
    press_drawn, ready_project, type_comment, wait_for, wait_for_row,
};
use super::tab_drag::workspaces;
use super::*;
use crate::settings::{ChecklistOpen, SessionTab, SettingsStore};

const LIST: &str = "project-row-Planning.list";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    list: PathBuf,
    /// The selector of the first step of the checklist.
    step: &'static str,
}

fn open(cx: &mut TestAppContext, place: ChecklistOpen) -> (Fixture, Opened<'_>) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Alone");
    let list = planning_list(&project);
    let step = drawn(format!("project-step-{}", first_step(&list).id));
    let opened = open_ready_project(cx, dir.path(), &project);
    opened.3.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|st| st.project_checklist_open = place, cx);
        });
    });
    wait_for_row(opened.3, LIST);
    let fixture = Fixture {
        root: project.root,
        _dir: dir,
        list,
        step,
    };
    (fixture, opened)
}

fn tabs(cx: &mut VisualTestContext, window: usize) -> Vec<SessionTab> {
    let window = workspaces(cx)[window];
    cx.cx
        .update(|cx| window.read(cx).unwrap().session_snapshot(cx).tabs)
}

/// How many tabs of the window show the checklist and nothing else.
fn alone(cx: &mut VisualTestContext, window: usize, list: &Path) -> usize {
    let all = tabs(cx, window);
    let on_it = all.iter().filter(|tab| tab.project_alone);
    on_it
        .filter(|tab| tab.project.as_deref() == Some(list))
        .count()
}

fn double_click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).unwrap().center();
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
        });
    }
    cx.run_until_parked();
}

fn pick(cx: &mut VisualTestContext, row: &'static str) {
    right_click(cx, LIST);
    press_drawn(cx, "project-menu-open-sub".to_owned());
    wait_for_row(cx, row);
    press_drawn(cx, row.to_owned());
}

/// The tab of the project itself comes to the front.
fn show_project(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let at = tabs(cx, 0)
        .iter()
        .position(|tab| tab.project.is_some() && !tab.project_alone)
        .unwrap();
    ws.update_in(cx, |ws, window, cx| ws.activate(at, window, cx));
    wait_for_row(cx, LIST);
}

#[gpui::test]
fn the_menu_opens_a_checklist_in_a_tab_and_not_in_the_pane(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Pane);
    pick(cx, "project-menu-open-tab");
    wait_for_row(cx, held.step);
    assert_eq!(alone(cx, 0, &held.list), 1);
    assert!(
        cx.debug_bounds("project-tree").is_none(),
        "the checklist has the tab to itself"
    );
    show_project(&ws, cx);
    assert!(cx.debug_bounds(held.step).is_none(), "not in the pane too");
    let count = tabs(cx, 0).len();
    pick(cx, "project-menu-open-tab");
    wait_for_row(cx, held.step);
    assert_eq!(tabs(cx, 0).len(), count, "the tab that has it comes back");
}

#[gpui::test]
fn a_checklist_open_in_the_pane_moves_to_its_tab_with_what_was_typed(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Pane);
    let step = first_step(&held.list);
    open_planning(cx, &step.id);
    type_comment(cx, &step.id, "half typed");
    pick(cx, "project-menu-open-tab");
    wait_for(cx, "the comment", || {
        first_step(&held.list).answer.comment == "half typed"
    });
    wait_for_row(cx, held.step);
    assert_eq!(alone(cx, 0, &held.list), 1);
    show_project(&ws, cx);
    assert!(cx.debug_bounds(held.step).is_none(), "closed in the pane");
}

#[gpui::test]
fn a_double_click_opens_a_tab_when_the_settings_say_so(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    press_drawn(cx, LIST.to_owned());
    let_refresh(cx);
    assert!(
        cx.debug_bounds("project-opens-apart").is_some(),
        "one click only selects, and says what two do"
    );
    assert!(cx.debug_bounds(held.step).is_none());
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    assert_eq!(alone(cx, 0, &held.list), 1);
    show_project(&ws, cx);
    pick(cx, "project-menu-open");
    wait_for_row(cx, held.step);
    assert!(
        cx.debug_bounds("project-tree").is_some(),
        "the menu still opens it in the pane"
    );
}

#[gpui::test]
fn a_double_click_opens_one_window_when_the_settings_say_so(cx: &mut TestAppContext) {
    let (held, (_, _, _, cx)) = open(cx, ChecklistOpen::Window);
    double_click(cx, LIST);
    for _ in 0..500 {
        cx.run_until_parked();
        if workspaces(cx).len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(workspaces(cx).len(), 2);
    assert_eq!(alone(cx, 1, &held.list), 1);
    assert_eq!(tabs(cx, 1).len(), 1);
    assert_eq!(alone(cx, 0, &held.list), 0);
    double_click(cx, LIST);
    let_refresh(cx);
    assert_eq!(workspaces(cx).len(), 2, "that window comes forward");
}

#[gpui::test]
fn closing_the_checklist_closes_its_tab(cx: &mut TestAppContext) {
    let (held, (_, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    let before = tabs(cx, 0).len();
    press_drawn(cx, "project-close-corner".to_owned());
    wait_for_row(cx, LIST);
    assert_eq!(tabs(cx, 0).len(), before - 1);
    assert_eq!(alone(cx, 0, &held.list), 0);
}

#[gpui::test]
fn a_closed_checklist_tab_comes_back_without_the_tree(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(ws.active, window, cx));
    cx.run_until_parked();
    assert_eq!(alone(cx, 0, &held.list), 0);
    cx.dispatch_action(crate::workspace::ReopenClosedTab);
    wait_for_row(cx, held.step);
    assert_eq!(alone(cx, 0, &held.list), 1);
    assert!(cx.debug_bounds("project-tree").is_none());
}

#[gpui::test]
fn duplicating_a_checklist_tab_opens_the_checklist_twice(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    let before = tabs(cx, 0).len();
    ws.update_in(cx, |ws, window, cx| {
        ws.duplicate_tab(ws.active, window, cx);
    });
    wait_for_row(cx, held.step);
    assert_eq!(tabs(cx, 0).len(), before + 1);
    assert_eq!(alone(cx, 0, &held.list), 2);
    assert!(cx.debug_bounds("project-tree").is_none());
}

#[gpui::test]
fn duplicating_a_project_tab_shows_the_same_checklist_in_it(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Pane);
    open_planning(cx, &first_step(&held.list).id);
    ws.update_in(cx, |ws, window, cx| {
        ws.duplicate_tab(ws.active, window, cx);
    });
    wait_for_row(cx, held.step);
    assert!(cx.debug_bounds("project-tree").is_some());
    let mut twice = tabs(cx, 0);
    twice.retain(|tab| tab.project.is_some());
    assert_eq!(twice.len(), 2, "{twice:?}");
    assert_eq!(twice[0].project, twice[1].project);
    for tab in &twice {
        assert_eq!(tab.project_checklist.as_ref(), Some(&held.list));
    }
}

#[gpui::test]
fn keys_for_the_tree_leave_the_file_of_a_lone_checklist(cx: &mut TestAppContext) {
    let (held, (_, _, shell, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    for key in ["delete", "f2", "ctrl-x", "ctrl-v", "enter", "left", "right"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    let_refresh(cx);
    assert!(held.list.is_file());
    assert!(shell.ops.lock().is_empty());
    assert!(cx.debug_bounds(held.step).is_some());
}

#[gpui::test]
fn up_from_a_lone_checklist_shows_its_project(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    let count = tabs(cx, 0).len();
    cx.dispatch_action(crate::explorer::GoUp);
    wait_for_row(cx, LIST);
    assert_eq!(tabs(cx, 0).len(), count, "the project's own tab");
    // With that closed, the project opens again.
    ws.update_in(cx, |ws, window, cx| {
        ws.close_tab(ws.active, window, cx);
        let at = ws
            .session_snapshot(cx)
            .tabs
            .iter()
            .position(|tab| tab.project_alone)
            .unwrap();
        ws.activate(at, window, cx);
    });
    wait_for_row(cx, held.step);
    cx.dispatch_action(crate::explorer::GoUp);
    wait_for_row(cx, LIST);
    assert_eq!(tabs(cx, 0).len(), count);
}

#[gpui::test]
fn a_lone_checklist_follows_its_file(cx: &mut TestAppContext) {
    let (held, (_, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    let next = held.list.with_file_name("Plans.list");
    std::fs::rename(&held.list, &next).unwrap();
    for _ in 0..200 {
        cx.dispatch_action(crate::explorer::Refresh);
        let_refresh(cx);
        if alone(cx, 0, &next) == 1 {
            break;
        }
    }
    assert_eq!(alone(cx, 0, &next), 1);
    assert!(cx.debug_bounds(held.step).is_some());
    assert!(held.root.is_dir());
}

fn wait_windows(cx: &mut VisualTestContext, count: usize) {
    for _ in 0..500 {
        cx.run_until_parked();
        if workspaces(cx).len() == count {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{} windows, not {count}", workspaces(cx).len());
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "a read-only file is still replaced")]
fn what_was_typed_stays_in_the_pane_when_it_cannot_be_saved(cx: &mut TestAppContext) {
    let (held, (_, _, _, cx)) = open(cx, ChecklistOpen::Pane);
    let step = first_step(&held.list);
    open_planning(cx, &step.id);
    let read_only = |on: bool| {
        let mut rights = std::fs::metadata(&held.list).unwrap().permissions();
        rights.set_readonly(on);
        std::fs::set_permissions(&held.list, rights).unwrap();
    };
    read_only(true);
    type_comment(cx, &step.id, "keep me");
    let count = tabs(cx, 0).len();
    pick(cx, "project-menu-open-tab");
    wait_for_row(cx, "project-error");
    let_refresh(cx);
    assert_eq!(tabs(cx, 0).len(), count, "no tab opens without the text");
    assert!(cx.debug_bounds(held.step).is_some(), "still open here");
    read_only(false);
    pick(cx, "project-menu-open-tab");
    wait_for(cx, "the comment", || {
        first_step(&held.list).answer.comment == "keep me"
    });
    wait_for_row(cx, held.step);
    assert_eq!(alone(cx, 0, &held.list), 1);
}

#[gpui::test]
fn a_checklist_shown_twice_is_open_until_both_are_closed(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    let marked = || arke_project::list_is_open(&held.root, &held.list);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    show_project(&ws, cx);
    pick(cx, "project-menu-open");
    wait_for_row(cx, held.step);
    wait_for(cx, "the mark", marked);
    press_drawn(cx, "project-close-corner".to_owned());
    for _ in 0..30 {
        cx.run_until_parked();
        assert!(marked(), "the tab still shows it");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let at = tabs(cx, 0)
        .iter()
        .position(|tab| tab.project_alone)
        .unwrap();
    ws.update_in(cx, |ws, window, cx| ws.close_tab(at, window, cx));
    wait_for(cx, "no mark", || !marked());
}

#[gpui::test]
fn back_stays_on_a_lone_checklist_and_returns_to_it(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    // As after a restart, when nothing knows which tab it was opened from.
    ws.update_in(cx, |ws, window, cx| ws.close_tab(ws.active, window, cx));
    cx.dispatch_action(crate::workspace::ReopenClosedTab);
    wait_for_row(cx, held.step);
    cx.dispatch_action(crate::explorer::GoBack);
    let_refresh(cx);
    assert_eq!(alone(cx, 0, &held.list), 1, "nothing is behind it");
    // With Back across tabs it went to the tab before.
    let at = tabs(cx, 0)
        .iter()
        .position(|tab| tab.project_alone)
        .unwrap();
    ws.update_in(cx, |ws, window, cx| ws.activate(at, window, cx));
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.update(cx, |view, cx| {
        view.navigate(held.root.clone(), arke_core::NavKind::New, cx);
    });
    let_refresh(cx);
    assert_eq!(alone(cx, 0, &held.list), 0);
    ws.update_in(cx, |ws, window, cx| ws.go_in_history(true, window, cx));
    wait_for_row(cx, held.step);
    assert_eq!(alone(cx, 0, &held.list), 1, "without the tree again");
    assert!(cx.debug_bounds("project-tree").is_none());
}

#[gpui::test]
fn a_checklist_that_has_a_tab_or_window_opens_in_no_other(cx: &mut TestAppContext) {
    let (held, (ws, _, _, cx)) = open(cx, ChecklistOpen::Window);
    // Its own tab in this window, though a double click asks for a window.
    pick(cx, "project-menu-open-tab");
    wait_for_row(cx, held.step);
    show_project(&ws, cx);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    assert_eq!(workspaces(cx).len(), 1);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(ws.active, window, cx));
    show_project(&ws, cx);
    // Its own window, though the menu asks for a tab.
    double_click(cx, LIST);
    wait_windows(cx, 2);
    let count = tabs(cx, 0).len();
    pick(cx, "project-menu-open-tab");
    let_refresh(cx);
    assert_eq!(tabs(cx, 0).len(), count);
    assert_eq!(alone(cx, 1, &held.list), 1);
}

#[gpui::test]
fn one_click_opens_a_checklist_listed_beside_the_tree(cx: &mut TestAppContext) {
    let (held, (_, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    press_drawn(cx, "project-row-Planning".to_owned());
    wait_for_row(cx, "project-child-Planning.list");
    press_drawn(cx, "project-child-Planning.list".to_owned());
    wait_for_row(cx, held.step);
    assert_eq!(alone(cx, 0, &held.list), 1);
}

#[gpui::test]
fn a_lone_checklist_says_that_its_file_is_gone(cx: &mut TestAppContext) {
    let (held, (_, _, _, cx)) = open(cx, ChecklistOpen::Tab);
    double_click(cx, LIST);
    wait_for_row(cx, held.step);
    let text = std::fs::read(&held.list).unwrap();
    std::fs::remove_file(&held.list).unwrap();
    // Says what there is before the test runner gives up on it.
    let state = |cx: &mut VisualTestContext| {
        let docs = held.list.parent().unwrap();
        let files = std::fs::read_dir(docs).unwrap();
        let files: Vec<_> = files.map(|entry| entry.unwrap().file_name()).collect();
        let note = cx.debug_bounds("project-alone-note");
        let error = cx.debug_bounds("project-error");
        format!(
            "{files:?}, note {note:?}, error {error:?}, {:?}",
            tabs(cx, 0)
        )
    };
    for round in 0.. {
        cx.dispatch_action(crate::explorer::Refresh);
        let_refresh(cx);
        if cx.debug_bounds("project-alone-note").is_some() {
            break;
        }
        assert!(round < 25, "the page goes on: {}", state(cx));
    }
    press_drawn(cx, "project-body".to_owned());
    let note = cx.debug_bounds("project-alone-note").unwrap();
    assert!(note.size.height > gpui::px(0.), "a click leaves the line");
    std::fs::write(&held.list, text).unwrap();
    for round in 0.. {
        cx.dispatch_action(crate::explorer::Refresh);
        let_refresh(cx);
        if cx.debug_bounds(held.step).is_some() {
            return;
        }
        assert!(round < 25, "its page is not back: {}", state(cx));
    }
}

/// Deletes the checklist from the tree of its project while a tab or window of its own has it.
fn deleted_while_open_apart(cx: &mut TestAppContext, place: ChecklistOpen) {
    let (held, (ws, _, shell, cx)) = open(cx, place);
    double_click(cx, LIST);
    let apart = |cx: &mut VisualTestContext| -> usize {
        let windows = 0..workspaces(cx).len();
        windows.map(|window| alone(cx, window, &held.list)).sum()
    };
    for _ in 0..500 {
        cx.run_until_parked();
        if apart(cx) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(apart(cx), 1);
    show_project(&ws, cx);
    right_click(cx, LIST);
    press_drawn(cx, "project-menu-delete".to_owned());
    wait_for(cx, "it is deleted", || {
        shell.ops.lock().iter().any(|op| match op {
            FileOp::Delete { paths, .. } => *paths == [held.list.clone()],
            _ => false,
        })
    });
    let_refresh(cx);
    assert_eq!(apart(cx), 0);
}

#[gpui::test]
fn deleting_a_checklist_closes_its_tab(cx: &mut TestAppContext) {
    deleted_while_open_apart(cx, ChecklistOpen::Tab);
}

#[gpui::test]
fn deleting_a_checklist_closes_its_window(cx: &mut TestAppContext) {
    deleted_while_open_apart(cx, ChecklistOpen::Window);
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Several items selected in the tree of a project: with Ctrl and Shift and clicks, with the
//! keyboard, and what is done with all of them at once.

use gpui::{Modifiers, MouseButton, px};

use super::projects::{
    Opened, drawn, first_step, let_refresh, open_planning, open_ready_project, planning_list,
    press_drawn, project_actor, ready_project, tree_names, wait_for, wait_for_row,
};
use super::*;

const FILES: [&str; 4] = ["a.txt", "b.txt", "c.txt", "d.txt"];

/// A project with four files under its folders, and the folder that they are in.
fn with_files<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
) -> (arke_project::OpenProject, PathBuf, Opened<'a>) {
    let project = ready_project(dir, "Many");
    let docs = arke_project::docs_dir(&project.root);
    for name in FILES {
        std::fs::write(docs.join(name), name).unwrap();
    }
    let opened = open_ready_project(cx, dir, &project);
    *opened.2.on_op.lock() = Some(Box::new(|op| {
        if let FileOp::Delete { paths, .. } = op {
            for path in paths {
                let _ = std::fs::remove_file(path);
            }
        }
    }));
    wait_for_row(opened.3, "project-row-d.txt");
    (project, docs, opened)
}

fn click(cx: &mut VisualTestContext, name: &str, keys: Modifiers) {
    let row = cx.debug_bounds(drawn(format!("project-row-{name}")));
    cx.simulate_click(row.unwrap().center(), keys);
    cx.run_until_parked();
}

/// The rows that read as selected.
fn picked(cx: &mut VisualTestContext) -> Vec<String> {
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    let rows = screen.with_role("TreeItem");
    rows.filter(|row| row.selected() == Some(true))
        .map(|row| row.label().split(',').next().unwrap_or_default().to_owned())
        .collect()
}

/// The text files in `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "txt"))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[gpui::test]
fn ctrl_and_shift_select_several_rows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_project, _docs, (_ws, _view, _shell, cx)) = with_files(cx, dir.path());
    let (none, ctrl, shift) = (Modifiers::none(), Modifiers::control(), Modifiers::shift());
    click(cx, "a.txt", none);
    click(cx, "c.txt", ctrl);
    assert_eq!(picked(cx), ["a.txt", "c.txt"]);
    assert!(cx.debug_bounds("project-many-selected").is_some());
    click(cx, "a.txt", ctrl);
    assert_eq!(picked(cx), ["c.txt"], "once more takes it away");
    assert!(cx.debug_bounds("project-many-selected").is_none());

    // From the last one clicked; the other end of the range moves with each click.
    click(cx, "b.txt", none);
    click(cx, "d.txt", shift);
    assert_eq!(picked(cx), ["b.txt", "c.txt", "d.txt"]);
    click(cx, "a.txt", shift);
    assert_eq!(picked(cx), ["a.txt", "b.txt"]);
    click(cx, "d.txt", ctrl);
    assert_eq!(picked(cx), ["a.txt", "b.txt", "d.txt"]);
    click(cx, "d.txt", none);
    assert_eq!(picked(cx), ["d.txt"], "a click alone ends it");

    cx.simulate_keystrokes("shift-up shift-up");
    assert_eq!(picked(cx), ["b.txt", "c.txt", "d.txt"]);
    cx.simulate_keystrokes("shift-down");
    assert_eq!(picked(cx), ["c.txt", "d.txt"]);
    cx.simulate_keystrokes("up");
    assert_eq!(picked(cx), ["b.txt"]);
    cx.simulate_keystrokes("ctrl-a");
    let all = picked(cx);
    assert!(all.len() > 4 && FILES.iter().all(|name| all.contains(&(*name).to_owned())));
    cx.simulate_keystrokes("escape");
    assert_eq!(picked(cx), ["b.txt"]);
}

#[gpui::test]
fn what_is_selected_is_copied_cut_and_dragged_together(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (project, docs, (_ws, _view, _shell, cx)) = with_files(cx, dir.path());
    let (none, ctrl) = (Modifiers::none(), Modifiers::control());
    let select = |cx: &mut VisualTestContext, rows: [&str; 2]| {
        click(cx, rows[0], none);
        click(cx, rows[1], ctrl);
    };
    select(cx, ["a.txt", "c.txt"]);
    cx.simulate_keystrokes("ctrl-c");
    wait_for_row(cx, "project-notice");
    click(cx, "Fieldwork", none);
    cx.simulate_keystrokes("ctrl-v");
    let fieldwork = docs.join("Fieldwork");
    wait_for(cx, "both are copied", || {
        names(&fieldwork) == ["a.txt", "c.txt"]
    });
    assert_eq!(names(&docs), FILES);
    let_refresh(cx);

    click(cx, "b.txt", none);
    click(cx, "d.txt", ctrl);
    cx.simulate_keystrokes("ctrl-x");
    wait_for_row(cx, "project-notice");
    click(cx, "Planning", none);
    cx.simulate_keystrokes("ctrl-v");
    let planning = docs.join("Planning");
    wait_for(cx, "both are moved", || {
        names(&planning) == ["b.txt", "d.txt"] && names(&docs) == ["a.txt", "c.txt"]
    });
    let_refresh(cx);
    assert_eq!(picked(cx), ["b.txt", "d.txt"], "they stay selected");

    // By dragging any one of them, in the order that they have. Without Ctrl it moves.
    let center = |cx: &mut VisualTestContext, name: &str| {
        let row = drawn(format!("project-row-{name}"));
        cx.debug_bounds(row).unwrap().center()
    };
    let (from, to) = (center(cx, "b.txt"), center(cx, "Completion"));
    let left = MouseButton::Left;
    cx.simulate_mouse_down(from, left, none);
    cx.simulate_mouse_move(from + gpui::point(px(9.), px(0.)), left, none);
    cx.simulate_mouse_move(to, left, none);
    cx.run_until_parked();
    cx.simulate_mouse_up(to, left, none);
    let completion = docs.join("Completion");
    wait_for(cx, "both are dragged", || {
        names(&completion) == ["b.txt", "d.txt"] && names(&planning).is_empty()
    });
    assert!(tree_names(&project).contains(&"a.txt".to_owned()));
}

#[gpui::test]
fn what_is_selected_is_deleted_and_comes_back_together(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (project, docs, (_ws, _view, shell, cx)) = with_files(cx, dir.path());
    for name in ["a.txt", "b.txt"] {
        let (path, who) = (docs.join(name), project_actor());
        arke_project::set_sign_mark(&project.root, &path, &who, "preparer", true).unwrap();
    }
    let signed = arke_project::load_signoffs(&project.root);
    let_refresh(cx);
    click(cx, "a.txt", Modifiers::none());
    click(cx, "c.txt", Modifiers::shift());
    // The menu on one of them is for all, and has only what can be done with all.
    let at = cx.debug_bounds("project-row-b.txt").unwrap().center();
    super::kit::right_click_at(cx, at);
    for (row, shows) in [
        ("project-menu-delete", true),
        ("project-menu-tags", true),
        ("project-menu-rename", false),
        ("project-menu-open-sub", false),
    ] {
        assert_eq!(cx.debug_bounds(row).is_some(), shows, "{row}");
    }
    press_drawn(cx, "project-menu-delete".into());
    press_drawn(cx, "project-delete-yes".into());
    wait_for(cx, "all three are deleted", || {
        names(&docs) == ["d.txt"] && arke_project::load_signoffs(&project.root).is_empty()
    });
    assert_eq!(shell.tracked_deletes.lock().len(), 1, "in one go");
    let_refresh(cx);
    assert_eq!(picked(cx), ["d.txt"]);
    for name in &FILES[..3] {
        std::fs::write(docs.join(name), name).unwrap();
    }
    cx.simulate_keystrokes("ctrl-z");
    wait_for(cx, "the sign-offs of both are back", || {
        arke_project::load_signoffs(&project.root) == signed
    });
}

/// An open checklist stays open while more is selected, and goes along with what is done.
#[gpui::test]
fn an_open_checklist_is_one_of_several(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (project, docs, (_ws, _view, shell, cx)) = with_files(cx, dir.path());
    let list = planning_list(&project);
    let step = first_step(&list).id;
    open_planning(cx, &step);
    click(cx, "a.txt", Modifiers::control());
    assert!(
        cx.debug_bounds(drawn(format!("project-step-{step}")))
            .is_some()
    );
    assert_eq!(picked(cx).len(), 2);
    cx.simulate_keystrokes("ctrl-c");
    wait_for_row(cx, "project-notice");
    click(cx, "Fieldwork", Modifiers::none());
    cx.simulate_keystrokes("ctrl-v");
    let fieldwork = docs.join("Fieldwork");
    wait_for(cx, "both are copied", || {
        fieldwork.join("a.txt").is_file() && fieldwork.join("Planning.list").is_file()
    });
    let_refresh(cx);

    open_planning(cx, &step);
    click(cx, "b.txt", Modifiers::control());
    cx.simulate_keystrokes("delete");
    wait_for(cx, "both are deleted", || {
        !list.exists() && !docs.join("b.txt").exists()
    });
    assert_eq!(shell.tracked_deletes.lock().len(), 1);
    let_refresh(cx);
    assert!(
        cx.debug_bounds(drawn(format!("project-step-{step}")))
            .is_none()
    );
}

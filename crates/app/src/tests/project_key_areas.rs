// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a key does depends on where the keyboard is: in the tree of a project, on the steps of its
//! open checklist, or on a button. The setup of a project asks before changes are lost.

use arke_project::{ChecklistRight, Role};

use super::kit::press;
use super::project_key_windows::{go, place, row};
use super::project_keys::{keys, shown};
use super::project_rules::{Audit, audit};
use super::projects::{
    drawn, let_refresh, open_ready_project, press_drawn, ready_project, set_policies, step_ids,
    wait_for, wait_for_row,
};
use super::*;

/// The open checklist with its editing tools, and its second step selected by key.
fn second_step<'a>(audit: &Audit, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    keys(cx, "down down");
    cx
}

/// How many steps there are, or `None` at the moment in which the file is being replaced.
fn steps_left(list: &std::path::Path) -> Option<usize> {
    let list = arke_project::load_checklist(list).ok()?;
    Some(list.groups.iter().map(|group| group.steps.len()).sum())
}

fn of_setup(project: &arke_project::OpenProject) -> arke_project::ProjectPolicies {
    let project = arke_project::load_project(&project.root).unwrap();
    project.state.policies
}

/// Delete takes the selected steps from the page and from one of them, never from a control or
/// from a step that is not selected.
#[gpui::test]
fn delete_is_for_steps_only_where_the_keyboard_is(cx: &mut TestAppContext) {
    let audit = audit();
    let steps = step_ids(&audit.list);
    let cx = second_step(&audit, cx);
    for at in ["bar-tag-steps", "project-history", "project-close-corner"] {
        go(cx, at);
        keys(cx, "delete");
        let_refresh(cx);
        assert_eq!(step_ids(&audit.list), steps, "{at}");
    }
    go(cx, &format!("step-{}", steps[2]));
    keys(cx, "delete");
    let_refresh(cx);
    assert_eq!(step_ids(&audit.list), steps, "another step is selected");

    go(cx, &format!("step-{}", steps[1]));
    keys(cx, "delete");
    wait_for(cx, "the step is deleted", || {
        steps_left(&audit.list) == Some(steps.len() - 1)
    });
    assert!(!step_ids(&audit.list).contains(&steps[1]));
}

/// From the page it takes them too. Pressed once more it leaves the file alone that is selected in
/// the tree.
#[gpui::test]
fn delete_again_does_not_take_a_file(cx: &mut TestAppContext) {
    let audit = audit();
    let steps = step_ids(&audit.list);
    let (_ws, _view, shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "project-row-Scope.list".into());
    wait_for_row(cx, drawn(format!("project-step-{}", audit.ask)));
    press_drawn(cx, "bar-author-mode".into());
    keys(cx, "f6 down shift-f6 delete");
    let_refresh(cx);
    assert_eq!(step_ids(&audit.list), steps);
    keys(cx, "down down delete");
    wait_for(cx, "the step is deleted", || {
        steps_left(&audit.list) == Some(steps.len() - 1)
    });
    keys(cx, "delete");
    let_refresh(cx);
    assert!(shell.tracked_deletes.lock().is_empty());
    assert!(!shown(cx, "project-confirm-delete-card"));
}

/// A button has the keyboard: no file is deleted, cut or pasted by what is pressed there.
#[gpui::test]
fn files_are_changed_only_from_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Keys");
    let docs = arke_project::docs_dir(&project.root);
    std::fs::write(docs.join("keep.txt"), b"keep").unwrap();
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-keep.txt");
    press_drawn(cx, "project-row-keep.txt".into());
    let files = || std::fs::read_dir(&docs).unwrap().count();
    let before = files();
    keys(cx, "ctrl-c");
    go(cx, "bar-new");
    keys(cx, "ctrl-v delete");
    let_refresh(cx);
    assert_eq!(files(), before);
    assert!(shell.tracked_deletes.lock().is_empty());
    // In the tree the same key is for the file.
    press_drawn(cx, "project-row-keep.txt".into());
    keys(cx, "ctrl-v");
    wait_for(cx, "the file is pasted", || files() == before + 1);
}

/// F6 goes from the steps to the tree and on, and Shift+F6 back the same way.
#[gpui::test]
fn f6_goes_between_the_checklist_and_the_tree(cx: &mut TestAppContext) {
    let audit = audit();
    let steps = step_ids(&audit.list);
    let cx = second_step(&audit, cx);
    let step = row(cx);
    assert!(step.contains(&steps[1]), "{step}");

    keys(cx, "f6");
    assert_eq!(place(cx), "project-tree");
    let scope = row(cx);
    assert!(scope.contains("Scope"), "{scope}");
    keys(cx, "down");
    assert_eq!(place(cx), "project-tree");
    assert_ne!(row(cx), scope, "the arrow goes to the next row");
    assert!(shown(cx, drawn(format!("project-step-{}", audit.ask))));

    keys(cx, "shift-f6");
    assert_eq!(row(cx), step, "the same step is there");
    keys(cx, "f6 f6");
    assert_ne!(place(cx), "project-tree", "the sidebar is next");
    keys(cx, "shift-f6");
    assert_eq!(place(cx), "project-tree");
    keys(cx, "shift-f6");
    assert_eq!(row(cx), step);
}

/// In the tree beside an open checklist Enter opens what is selected, and its steps have the
/// keyboard then. Delete there is for the file, whatever step is selected.
#[gpui::test]
fn the_tree_is_used_beside_a_checklist(cx: &mut TestAppContext) {
    let audit = audit();
    let steps = step_ids(&audit.list);
    let cx = second_step(&audit, cx);
    keys(cx, "f6 down");
    assert!(row(cx).contains("Stock work"), "{}", row(cx));
    keys(cx, "f2");
    wait_for_row(cx, "place-rename-box");
    keys(cx, "enter");
    let_refresh(cx);
    assert_eq!(place(cx), "project-tree", "its name was written there");
    press(cx, "enter");
    let work = arke_project::docs_dir(&audit.project.root).join("Stock work.list");
    let list = ["Stock work.list", "Stock work/Stock work.list"];
    let docs = arke_project::docs_dir(&audit.project.root);
    let list = list.iter().map(|name| docs.join(name));
    let first = list
        .filter(|list| list.is_file())
        .map(|list| step_ids(&list)[0].clone())
        .next()
        .unwrap_or_else(|| panic!("{} is there", work.display()));
    wait_for_row(cx, drawn(format!("project-step-{first}")));
    assert_ne!(place(cx), "project-tree");
    keys(cx, "down");
    assert!(row(cx).contains(&first), "{}", row(cx));
    assert_eq!(step_ids(&audit.list), steps);
}

/// The setup closes with Escape. Changes that are not saved are asked about first, with the
/// keyboard on the button that keeps them.
#[gpui::test]
fn the_setup_asks_before_changes_are_lost(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Setup");
    let before = of_setup(&project);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "bar-setup".into());
    keys(cx, "escape");
    assert!(!shown(cx, "project-setup-close"), "nothing was changed");

    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    press_drawn(cx, "setup-skipped".into());
    let close = ["project-setup-close", "bar-close-setup", "project-up"];
    for button in close {
        press_drawn(cx, button.into());
        assert!(shown(cx, "setup-leave-card"), "{button}");
        assert_eq!(place(cx), "setup-leave-no");
        press(cx, "enter");
        assert!(!shown(cx, "setup-leave-card") && shown(cx, "project-setup-close"));
    }
    keys(cx, "escape");
    assert!(shown(cx, "setup-leave-card"));
    keys(cx, "escape");
    assert!(!shown(cx, "setup-leave-card") && shown(cx, "project-setup-close"));
    // Ticked back, there is nothing to lose.
    press_drawn(cx, "setup-skipped".into());
    keys(cx, "escape");
    assert!(!shown(cx, "project-setup-close"));

    // What was typed in a field counts as well, and Escape is heard from there.
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "project.detail_period".into());
    cx.simulate_input("2026");
    keys(cx, "escape");
    assert!(shown(cx, "setup-leave-card"));
    keys(cx, "shift-tab");
    assert_eq!(place(cx), "setup-leave-yes");
    press(cx, "enter");
    assert!(!shown(cx, "project-setup-close"));
    assert_eq!(of_setup(&project), before);
    press_drawn(cx, "bar-setup".into());
    keys(cx, "escape");
    assert!(!shown(cx, "project-setup-close"), "what was typed is gone");
}

/// The tabs, the table of rights and the boxes of a role are one stop each, with the arrows inside.
#[gpui::test]
fn the_setup_is_walked_with_the_arrows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Rights");
    set_policies(&project, |policies| {
        for role in [Role::Author, Role::Preparer, Role::Reviewer, Role::Viewer] {
            policies.set_right(ChecklistRight::AuthorMode, role, true);
        }
    });

    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "bar-setup".into());
    go(cx, "setup-tab-details");
    keys(cx, "right");
    assert_eq!(place(cx), "setup-tab-sign");
    press(cx, "space");
    keys(cx, "tab");
    assert!(!place(cx).starts_with("setup-tab-"), "{}", place(cx));

    go(cx, "right-");
    let at = |right: ChecklistRight, role: Role| format!("right-{right:?}-{role:?}");
    let first = ChecklistRight::ALL[0];
    let second = ChecklistRight::ALL[1];
    assert_eq!(place(cx), at(first, Role::Author));
    for (key, right, role) in [
        ("right", first, Role::Preparer),
        ("down", second, Role::Preparer),
        ("left", second, Role::Author),
        ("end", second, Role::Viewer),
        ("home", second, Role::Author),
        ("up", first, Role::Author),
        ("left", first, Role::Author),
        ("right", first, Role::Preparer),
    ] {
        keys(cx, key);
        assert_eq!(place(cx), at(right, role), "{key}");
    }
    press(cx, "space");
    assert_eq!(place(cx), at(first, Role::Preparer), "it stays there");
    // Without author mode a preparer's rights to edit cannot be ticked: they are passed over.
    for _ in ChecklistRight::ALL {
        keys(cx, "down");
        let now = place(cx);
        let right = ChecklistRight::ALL
            .into_iter()
            .find(|right| now == at(*right, Role::Preparer));
        assert!(
            right.is_some_and(|right| !right.needs_author_mode()),
            "{now}"
        );
    }
    keys(cx, "tab");
    assert!(!place(cx).starts_with("right-"), "{}", place(cx));

    go(cx, "sign-allow-0-");
    let box_at = place(cx);
    keys(cx, "down");
    let next = place(cx);
    assert!(
        next.starts_with("sign-allow-0-") && next != box_at,
        "{next}"
    );
    press(cx, "space");
    keys(cx, "tab");
    assert!(!place(cx).starts_with("sign-allow-0-"), "{}", place(cx));

    press_drawn(cx, "project-setup-save".into());
    wait_for(cx, "the tick is saved", || {
        !of_setup(&project).rights().ticked(first, Role::Preparer)
    });
}

/// With an item gone, the one under it is selected, so the keys go on from there.
#[gpui::test]
fn the_row_beside_a_deleted_one_is_selected(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Gone");
    let docs = arke_project::docs_dir(&project.root);
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(docs.join(name), b"x").unwrap();
    }
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    *shell.on_op.lock() = Some(Box::new(|op| {
        if let FileOp::Delete { paths, .. } = op {
            for path in paths {
                let _ = std::fs::remove_file(path);
            }
        }
    }));
    wait_for_row(cx, "project-row-b.txt");
    press_drawn(cx, "project-row-b.txt".into());
    for (gone, next) in [("b.txt", "c.txt"), ("c.txt", "a.txt")] {
        keys(cx, "delete");
        wait_for(cx, "it is deleted", || !docs.join(gone).exists());
        let_refresh(cx);
        assert!(row(cx).contains(next), "{}", row(cx));
    }
}

/// The lines of the history are moved by key.
#[gpui::test]
fn the_history_scrolls_by_key(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    go(cx, "project-history");
    press(cx, "enter");
    wait_for_row(cx, "project-history-line-0");
    go(cx, "project-history-lines");
    let top = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.debug_bounds("project-history-line-0").unwrap().top()
    };
    let first = top(cx);
    keys(cx, "down");
    assert!(top(cx) < first);
    keys(cx, "end");
    let last = top(cx);
    keys(cx, "pagedown");
    assert_eq!(top(cx), last);
    keys(cx, "home");
    assert_eq!(top(cx), first);
}

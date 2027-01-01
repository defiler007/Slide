// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Second versions of a checklist that a sync service kept, deleting what is open, and the lines
//! that Shift+Enter begins.

use super::project_library::right_click;
use super::projects::{
    drawn, first_step, let_refresh, open_planning, open_ready_project, planning_list, press_drawn,
    project_actor, ready_project, type_comment, wait_for, wait_for_row,
};
use super::*;

const COPY: &str = "project-row-Planning-DESKTOP-AB12CDE.list";

fn comment_on_disk(list: &Path, text: &str) {
    let step = first_step(list);
    let patch = arke_project::StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value: None,
        comment: text.into(),
        complete: false,
    };
    arke_project::save_answers(list, &[patch], &project_actor()).unwrap();
}

fn click_twice(cx: &mut VisualTestContext, row: &'static str) {
    let at = cx.debug_bounds(row).unwrap().center();
    super::kit::double_click_at(cx, at);
    cx.run_until_parked();
}

#[gpui::test]
fn a_second_version_is_named_compared_and_not_changed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Synced");
    let list = planning_list(&project);
    comment_on_disk(&list, "ours");
    let copy = list.with_file_name("Planning-DESKTOP-AB12CDE.list");
    let text = std::fs::read_to_string(&list).unwrap();
    std::fs::write(&copy, text.replace("ours", "theirs")).unwrap();
    let before = std::fs::read(&copy).unwrap();
    let step = first_step(&list).id;

    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-error");
    wait_for_row(cx, "project-row-Planning.list");
    wait_for_row(cx, COPY);
    let mark = "project-version-Planning-DESKTOP-AB12CDE.list";
    assert!(cx.debug_bounds(mark).is_some());
    assert!(
        cx.debug_bounds("project-version-Planning.list").is_none(),
        "the first one is as ever"
    );

    // It is there to be read.
    click_twice(cx, COPY);
    wait_for_row(cx, "project-versions");
    wait_for_row(cx, drawn(format!("project-step-{step}")));
    assert!(cx.debug_bounds("project-list-signed").is_none());
    let field = drawn(format!("project-step-comment-wrap-{step}"));
    let row = cx
        .debug_bounds(drawn(format!("project-step-{step}")))
        .unwrap();
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds(field).is_none(), "no field to type in");
    press_drawn(cx, "project-versions-compare".into());
    wait_for_row(cx, "project-differences");
    press_drawn(cx, "project-versions-compare".into());
    cx.run_until_parked();
    assert!(cx.debug_bounds("project-differences").is_none());

    press_drawn(cx, "project-versions-other".into());
    let_refresh(cx);
    wait_for_row(cx, "project-versions");
    type_comment(cx, &step, " and more");
    let_refresh(cx);
    assert_eq!(std::fs::read(&copy).unwrap(), before);

    // Once the second one is gone there is nothing to say.
    std::fs::remove_file(&copy).unwrap();
    wait_for_gone(cx, "project-versions");
    assert!(cx.debug_bounds("project-error").is_none());
}

fn wait_for_gone(cx: &mut VisualTestContext, selector: &'static str) {
    super::project_library::wait_until_gone_refreshing(cx, selector);
}

fn delete_by_menu(cx: &mut VisualTestContext, row: &'static str) {
    right_click(cx, row);
    wait_for_row(cx, "project-menu-delete");
    press_drawn(cx, "project-menu-delete".into());
    cx.run_until_parked();
}

#[gpui::test]
fn an_open_checklist_closes_and_is_deleted_with_what_was_typed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Deleted");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step);
    type_comment(cx, &step, "Typed last");
    let kept = list.clone();
    let typed = Arc::new(Mutex::new(String::new()));
    delete_by_menu(cx, "project-row-Planning.list");
    wait_for(cx, "it is deleted", || {
        let ops = shell.ops.lock();
        let deleted = ops.iter().any(|op| match op {
            FileOp::Delete { paths, .. } => *paths == [kept.clone()],
            _ => false,
        });
        if deleted && typed.lock().is_empty() && kept.is_file() {
            *typed.lock() = first_step(&kept).answer.comment;
        }
        deleted
    });
    assert!(
        cx.debug_bounds(drawn(format!("project-step-{step}")))
            .is_none(),
        "closed"
    );
    let typed = typed.lock().clone();
    assert!(typed.is_empty() || typed == "Typed last", "{typed}");
}

#[gpui::test]
fn what_someone_else_has_open_stays(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Shared");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let other = arke_project::Actor {
        account: "OFFICE\\nikos".into(),
        ..project_actor()
    };
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step);
    arke_project::mark_list_open(&list, &other).unwrap();
    delete_by_menu(cx, "project-row-Planning.list");
    wait_for_row(cx, "project-error");
    assert!(shell.ops.lock().is_empty());
    assert!(
        cx.debug_bounds(drawn(format!("project-step-{step}")))
            .is_some(),
        "and it stays open here"
    );
}

#[gpui::test]
fn shift_enter_begins_a_line_in_a_comment(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Lines");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step);
    type_comment(cx, &step, "One");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("Two");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "both lines are saved", || {
        first_step(&list).answer.comment == "One\nTwo"
    });
}

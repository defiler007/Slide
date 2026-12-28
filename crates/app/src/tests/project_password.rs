// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The password of a library and of a project's author mode.

use super::project_library::{library, open_design, show_design, wait_until_gone};
use super::projects::{
    drawn, first_step, open_planning, open_ready_project, planning_list, press_drawn,
    project_actor, ready_project, wait_for, wait_for_row,
};
use super::*;

pub(super) fn type_in(cx: &mut VisualTestContext, field: &str, text: &str) {
    press_drawn(cx, field.into());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
}

#[gpui::test]
fn a_protected_library_shows_nothing_until_its_password_is_typed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let protected = || {
        let state = arke_project::load_project(&root).unwrap().state;
        state.password.is_some()
    };
    let (ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "bar-password");
    press_drawn(cx, "bar-password".into());
    type_in(cx, "password-new", "Hope");
    type_in(cx, "password-again", "hope");
    press_drawn(cx, "password-save".into());
    assert!(cx.debug_bounds("library-error").is_some(), "they differ");
    assert!(!protected());
    type_in(cx, "password-again", "Hope");
    press_drawn(cx, "password-save".into());
    wait_until_gone(cx, "password-settings");
    assert!(protected());
    assert!(
        cx.debug_bounds("bar-publish").is_some(),
        "whoever set it goes on"
    );

    // Opened again, it asks.
    show_design(&ws, cx);
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-rename-0".into());
    type_in(cx, "library-password", "Hope");
    cx.simulate_keystrokes("enter");
    // The name is the same: only its tab was closed and opened.
    wait_for_row(cx, "password-ask");
    assert!(cx.debug_bounds("bar-publish").is_none());
    type_in(cx, "password-ask", "hope");
    cx.simulate_keystrokes("enter");
    wait_for_row(cx, "library-error");
    assert!(cx.debug_bounds("bar-publish").is_none());
    type_in(cx, "password-ask", "Hope");
    press_drawn(cx, "password-ok".into());
    wait_for_row(cx, "bar-publish");
}

#[gpui::test]
fn a_protected_library_is_deleted_only_with_its_password(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    arke_project::set_password(&root, &project_actor(), "", "Hope").unwrap();
    let (_ws, _view, shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    let deleted = || {
        let ops = shell.ops.lock();
        ops.iter().any(|op| matches!(op, FileOp::Delete { .. }))
    };
    press_drawn(cx, "library-delete-0".into());
    press_drawn(cx, "library-delete-yes".into());
    type_in(cx, "library-password", "hope");
    press_drawn(cx, "library-delete-yes".into());
    wait_for_row(cx, "library-error");
    assert!(!deleted());
    type_in(cx, "library-password", "Hope");
    press_drawn(cx, "library-delete-yes".into());
    wait_for(cx, "the delete", deleted);
}

#[gpui::test]
fn author_mode_asks_for_the_password_each_time(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Client");
    let step = first_step(&planning_list(&project));
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    press_drawn(cx, "setup-password".into());
    type_in(cx, "password-new", "Hope");
    type_in(cx, "password-again", "Hope");
    cx.simulate_keystrokes("enter");
    wait_until_gone(cx, "password-settings");
    press_drawn(cx, "project-setup-close".into());
    open_planning(cx, &step.id);
    let field = drawn(format!("project-step-text-wrap-{}", step.id));
    for _ in 0..2 {
        press_drawn(cx, "bar-author-mode".into());
        assert!(cx.debug_bounds(field).is_none(), "asked first");
        cx.simulate_input("Hope");
        cx.simulate_keystrokes("enter");
        wait_for_row(cx, field);
        press_drawn(cx, "bar-author-mode".into());
        wait_until_gone(cx, field);
    }
    press_drawn(cx, "bar-author-mode".into());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("password-ask").is_none());
    assert!(cx.debug_bounds(field).is_none());
}

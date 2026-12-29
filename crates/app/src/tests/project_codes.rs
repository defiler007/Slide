// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The box that gives the steps of a checklist other codes.

use arke_project::Step;

use super::projects::{
    first_step, open_planning, open_ready_project, planning_list, press_drawn, project_actor,
    ready_project, wait_for,
};
use super::*;

fn steps(list: &Path) -> Vec<Step> {
    let held = arke_project::load_checklist(list).unwrap();
    let steps = held.groups.iter().flat_map(|group| &group.steps);
    steps.cloned().collect()
}

fn codes(list: &Path) -> Vec<String> {
    steps(list).into_iter().map(|step| step.code).collect()
}

/// A project whose checklist has steps with these codes.
fn with_codes(dir: &Path, codes: &[&str]) -> (arke_project::OpenProject, PathBuf) {
    let project = ready_project(dir, "Codes");
    let list = planning_list(&project);
    let me = project_actor();
    while steps(&list).len() < codes.len() {
        arke_project::add_step(&list, None, &me).unwrap();
    }
    for (step, code) in steps(&list).iter().zip(codes) {
        arke_project::update_step(&list, &step.id, code, "Do it", step.answer_type, &me).unwrap();
    }
    (project, list)
}

fn write(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui::test]
fn blank_and_repeated_codes_are_filled_in_and_all_steps_renumbered(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (project, list) = with_codes(dir.path(), &["A", "a", "", "B"]);
    let held = steps(&list);
    let count = held.len();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &first_step(&list).id);
    assert!(cx.debug_bounds("bar-codes").is_none(), "authors renumber");
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, "bar-codes".into());

    // Only those that need it are listed, and pressing Escape changes nothing.
    let row = |cx: &mut VisualTestContext, ix: usize| {
        let id = super::projects::drawn(format!("codes-new-{}", held[ix].id));
        cx.debug_bounds(id).is_some()
    };
    let listed: Vec<usize> = (0..count).filter(|ix| row(cx, *ix)).collect();
    assert_eq!(listed, [1, 2]);
    keys(cx, "escape");
    assert!(cx.debug_bounds("codes-give").is_none());
    assert_eq!(codes(&list)[..4], ["A", "a", "", "B"]);

    press_drawn(cx, "bar-codes".into());
    press_drawn(cx, "codes-give".into());
    wait_for(cx, "the two codes", || {
        codes(&list)[..4] == ["A", "PLANN-001", "PLANN-002", "B"]
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("codes-give").is_none(), "it closed");

    // Nothing is blank any more: it opens for all steps, with a code of one's own.
    press_drawn(cx, "bar-codes".into());
    assert!(row(cx, 0) && row(cx, 3));
    keys(cx, "ctrl-a");
    write(cx, "A!");
    assert!(!row(cx, 0), "no such code");
    keys(cx, "enter");
    assert_eq!(codes(&list)[0], "A");
    keys(cx, "ctrl-a");
    write(cx, "PL");
    assert!(cx.debug_bounds("codes-recommended").is_some());
    keys(cx, "enter");
    let now: Vec<String> = (1..=count).map(|n| format!("PL-{n:03}")).collect();
    wait_for(cx, "all codes", || codes(&list) == now);
    cx.run_until_parked();

    // It is remembered, and the recommended one is a click away.
    press_drawn(cx, "bar-codes".into());
    press_drawn(cx, "codes-recommended".into());
    press_drawn(cx, "codes-give".into());
    let now: Vec<String> = (1..=count).map(|n| format!("PLANN-{n:03}")).collect();
    wait_for(cx, "the recommended codes", || codes(&list) == now);
}

/// A code or text that was just typed is saved first, and its field takes the new code.
#[gpui::test]
fn what_is_typed_does_not_overwrite_new_codes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (project, list) = with_codes(dir.path(), &["A", "B"]);
    let id = first_step(&list).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &id);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, format!("project-step-text-wrap-{id}"));
    keys(cx, "ctrl-a");
    write(cx, "Count the cash");
    press_drawn(cx, "bar-codes".into());
    press_drawn(cx, "codes-give".into());
    wait_for(cx, "the codes", || {
        codes(&list)[..2] == ["PLANN-001", "PLANN-002"]
    });
    cx.run_until_parked();
    // Leaving the field saves it as it is shown.
    press_drawn(cx, format!("project-step-text-wrap-{id}"));
    keys(cx, "enter");
    press_drawn(cx, "bar-codes".into());
    keys(cx, "escape");
    super::projects::let_refresh(cx);
    let step = first_step(&list);
    assert_eq!(
        (step.code.as_str(), step.text.as_str()),
        ("PLANN-001", "Count the cash")
    );
}

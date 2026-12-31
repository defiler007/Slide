// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking folders, files, checklists and steps of a library into a project.

use super::project_library::{library, wait_until_gone};
use super::projects::{
    Opened, first_step, open_planning, open_ready_project, planning_list, press_drawn,
    project_actor, ready_project, wait_for, wait_for_row,
};
use super::*;

/// A libraries folder with one library: a checklist whose first step hides the second.
pub(super) fn shelf(folder: &Path) -> PathBuf {
    let me = project_actor();
    let shelf = folder.join("Libraries");
    std::fs::create_dir(&shelf).unwrap();
    let root = library(&shelf, "Audit");
    let docs = arke_project::docs_dir(&root);
    let list = arke_project::create_checklist(&root, &docs, "Scope", &me).unwrap();
    let made = arke_project::add_step(&list, None, &me).unwrap();
    let [first, second] = [0, 1].map(|ix| made.groups[0].steps[ix].id.clone());
    let rule = arke_project::StepRule {
        id: "rule".into(),
        when: arke_project::RuleWhen::No,
        targets: vec![second],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_step_rules(&list, &first, &[], vec![rule], &me).unwrap();
    std::fs::write(docs.join("Letter.txt"), "Dear bank").unwrap();
    shelf
}

pub(super) fn opened<'a>(cx: &'a mut TestAppContext, folder: &Path, shelf: &Path) -> Opened<'a> {
    let project = ready_project(folder, "Client");
    let opened = open_ready_project(cx, folder, &project);
    let shelf = shelf.display().to_string();
    opened.3.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|settings| settings.project_libraries = shelf, cx);
        });
    });
    opened
}

#[gpui::test]
fn a_library_picked_for_a_new_project_can_be_left_out_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let shelf = shelf(dir.path());
    let (ws, _view, _shell, cx) = opened(cx, dir.path(), &shelf);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    cx.run_until_parked();
    cx.dispatch_action(crate::workspace::NewSlideProject);
    wait_for_row(cx, "project-create");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Fresh");
    wait_for_row(cx, "project-lib-Audit");
    super::projects::wheel(cx, gpui::point(gpui::px(600.), gpui::px(450.)), -2000.);
    cx.run_until_parked();
    press_drawn(cx, "project-lib-Audit".into());
    press_drawn(cx, "project-no-lib".into());
    press_drawn(cx, "project-create".into());
    let root = dir.path().join("Fresh");
    wait_for(cx, "the project is made", || {
        arke_project::load_project(&root).is_ok()
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("project-ask-error").is_none());
    let docs = arke_project::docs_dir(&root);
    assert!(!docs.join("Scope.list").exists() && !docs.join("Letter.txt").exists());
}

#[gpui::test]
fn a_rule_that_would_be_cut_is_shown_before_a_step_is_imported(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let shelf = shelf(dir.path());
    let (_ws, _view, _shell, cx) = opened(cx, dir.path(), &shelf);
    press_drawn(cx, "bar-new".into());
    press_drawn(cx, "bar-import-library".into());
    wait_for_row(cx, "import-lib-0");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-import").is_none());

    press_drawn(cx, "bar-new".into());
    press_drawn(cx, "bar-import-library".into());
    wait_for_row(cx, "import-lib-0");
    press_drawn(cx, "import-lib-0".into());
    // Everything, the checklist and the letter; then the group and its steps.
    wait_for_row(cx, "import-row-2");
    assert!(cx.debug_bounds("import-row-3").is_none());
    press_drawn(cx, "import-open-1".into());
    wait_for_row(cx, "import-row-5");
    press_drawn(cx, "import-row-3".into());
    press_drawn(cx, "import-now".into());
    wait_for_row(cx, "import-cuts");
    let list = arke_project::docs_dir(&dir.path().join("Client")).join("Scope.list");
    assert!(!list.exists(), "asked first");
    press_drawn(cx, "import-add-0".into());
    wait_until_gone(cx, "import-cuts");
    press_drawn(cx, "import-now".into());
    wait_until_gone(cx, "library-import");
    wait_for_row(cx, "project-row-Scope.list");
    let steps = &arke_project::load_checklist(&list).unwrap().groups[0].steps;
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].rules[0].targets, [steps[1].id.clone()]);
    assert!(!list.with_file_name("Letter.txt").exists(), "not ticked");
}

#[gpui::test]
fn steps_of_a_library_are_added_to_the_open_checklist(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let shelf = shelf(dir.path());
    let (_ws, _view, _shell, cx) = opened(cx, dir.path(), &shelf);
    let project = arke_project::open_project(&dir.path().join("Client")).unwrap();
    let planning = planning_list(&project);
    let groups = || {
        arke_project::load_checklist(&planning)
            .unwrap()
            .groups
            .len()
    };
    let before = groups();
    open_planning(cx, &first_step(&planning).id);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, "bar-add".into());
    press_drawn(cx, "bar-add-library".into());
    wait_for_row(cx, "import-lib-0");
    press_drawn(cx, "import-lib-0".into());
    wait_for_row(cx, "import-row-1");
    assert!(
        cx.debug_bounds("import-row-2").is_none(),
        "a file cannot go into a checklist"
    );
    press_drawn(cx, "import-row-0".into());
    press_drawn(cx, "import-now".into());
    wait_for(cx, "the new group", || groups() == before + 1);
    wait_until_gone(cx, "library-import");
}

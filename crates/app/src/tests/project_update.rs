// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking over what is new in the library a project was made from.

use super::project_library::{library, wait_until_gone};
use super::projects::{
    Opened, become_role, let_refresh, open_ready_project, press_drawn, project_actor,
    ready_project, set_policies, wait_for_row,
};
use super::*;
use arke_project::{AnswerType, Role, RuleWhen, Step, StepRule};

pub(super) struct World {
    dir: tempfile::TempDir,
    project: arke_project::OpenProject,
    pub(super) library: PathBuf,
    /// The checklist in the library, and the one the project took from it.
    pub(super) there: PathBuf,
    here: PathBuf,
}

fn steps(list: &Path) -> Vec<Step> {
    arke_project::load_checklist(list).unwrap().groups[0]
        .steps
        .clone()
}

pub(super) fn say(list: &Path, at: usize, text: &str) {
    let step = &steps(list)[at];
    let (code, kind) = (format!("S{at}"), AnswerType::YesNo);
    arke_project::update_step(list, &step.id, &code, text, kind, &project_actor()).unwrap();
}

fn hide(list: &Path, from: usize, to: usize) {
    let steps = steps(list);
    let rule = StepRule {
        id: format!("rule-{from}"),
        when: RuleWhen::No,
        targets: vec![steps[to].id.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    let me = project_actor();
    arke_project::set_step_rules(list, &steps[from].id, &[], vec![rule], &me).unwrap();
}

pub(super) fn publish(library: &Path) {
    let state = arke_project::load_project(library).unwrap().state;
    let next = state.library.unwrap().version.next();
    arke_project::publish_library(library, next, "", &project_actor(), &|_, _| Ok(None)).unwrap();
}

/// A project that took the checklist of two steps of a library's first version.
pub(super) fn world() -> World {
    let me = project_actor();
    let dir = tempfile::tempdir().unwrap();
    let shelf = dir.path().join("Libraries");
    std::fs::create_dir(&shelf).unwrap();
    let library = library(&shelf, "Audit");
    let docs = arke_project::docs_dir(&library);
    let there = arke_project::create_checklist(&library, &docs, "Scope", &me).unwrap();
    arke_project::add_step(&there, None, &me).unwrap();
    say(&there, 0, "One");
    say(&there, 1, "Two");
    publish(&library);
    let project = ready_project(dir.path(), "Client");
    arke_project::import_library(&project.root, &shelf, "Audit", &me).unwrap();
    let here = arke_project::docs_dir(&project.root).join("Scope.list");
    World {
        dir,
        project,
        library,
        there,
        here,
    }
}

impl World {
    /// A window with the project, that then hears where the libraries are.
    pub(super) fn open<'a>(&self, cx: &'a mut TestAppContext) -> Opened<'a> {
        let opened = open_ready_project(cx, self.dir.path(), &self.project);
        let folder = self.dir.path().join("Libraries").display().to_string();
        opened.3.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(|settings| settings.project_libraries = folder, cx);
            });
        });
        opened
    }
}

#[gpui::test]
fn updates_are_offered_picked_and_taken(cx: &mut TestAppContext) {
    let world = world();
    say(&world.there, 0, "First");
    say(&world.there, 1, "Second");
    publish(&world.library);
    let (_ws, _view, _shell, cx) = world.open(cx);
    wait_for_row(cx, "bar-library-updates");
    press_drawn(cx, "bar-library-updates".into());
    wait_for_row(cx, "update-row-0");
    press_drawn(cx, "update-open-0".into());
    wait_for_row(cx, "update-part-0-1");
    press_drawn(cx, "update-part-0-1".into());
    press_drawn(cx, "update-now".into());
    wait_until_gone(cx, "library-updates");
    let texts: Vec<_> = steps(&world.here).into_iter().map(|s| s.text).collect();
    assert_eq!(texts, ["First", "Two"], "only what was ticked");
    // What was left out is still on offer.
    wait_for_row(cx, "bar-library-updates");
    press_drawn(cx, "bar-library-updates".into());
    wait_for_row(cx, "update-row-0");
    press_drawn(cx, "update-now".into());
    wait_until_gone(cx, "library-updates");
    assert_eq!(steps(&world.here)[1].text, "Second");
    wait_until_gone(cx, "bar-library-updates");

    // With nothing new known, it can be looked whether there is: it says so, or what there is.
    say(&world.there, 1, "Third");
    publish(&world.library);
    wait_for_row(cx, "bar-library-check");
    press_drawn(cx, "bar-library-check".into());
    wait_for_row(cx, "update-row-0");
}

#[gpui::test]
fn a_project_without_a_library_has_nothing_to_look_for(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Own");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let_refresh(cx);
    assert!(cx.debug_bounds("bar-library-check").is_none());
}

#[gpui::test]
fn everything_is_picked_at_once_but_what_both_changed(cx: &mut TestAppContext) {
    let world = world();
    say(&world.here, 0, "Mine");
    say(&world.there, 0, "First");
    say(&world.there, 1, "Second");
    publish(&world.library);
    let (_ws, _view, _shell, cx) = world.open(cx);
    wait_for_row(cx, "bar-library-updates");
    press_drawn(cx, "bar-library-updates".into());
    wait_for_row(cx, "update-row-0");
    assert!(cx.debug_bounds("update-icon-0").is_some());
    // The notes of the versions are a page of their own.
    assert!(cx.debug_bounds("update-release-0").is_none());
    press_drawn(cx, "update-history".into());
    wait_for_row(cx, "update-release-1");
    assert!(cx.debug_bounds("update-row-0").is_none());
    press_drawn(cx, "update-back".into());
    wait_for_row(cx, "update-all");
    press_drawn(cx, "update-none".into());
    press_drawn(cx, "update-now".into());
    assert!(cx.debug_bounds("library-updates").is_some(), "none picked");
    press_drawn(cx, "update-all".into());
    // Nobody but the user can say whose wording of the first step stays.
    press_drawn(cx, "update-now".into());
    wait_until_gone(cx, "library-updates");
    let texts: Vec<_> = steps(&world.here).into_iter().map(|s| s.text).collect();
    assert_eq!(texts, ["Mine", "Second"]);
}

#[gpui::test]
fn nothing_new_shows_no_button(cx: &mut TestAppContext) {
    let world = world();
    let (_ws, _view, _shell, cx) = world.open(cx);
    let_refresh(cx);
    assert!(cx.debug_bounds("bar-library-updates").is_none());
    wait_for_row(cx, "bar-library-origin");
}

#[gpui::test]
fn a_role_that_may_not_update_gets_no_button(cx: &mut TestAppContext) {
    let world = world();
    say(&world.there, 0, "First");
    publish(&world.library);
    set_policies(&world.project, |policies| {
        policies.set_may_update(Role::Reviewer, false);
    });
    become_role(&world.project, Role::Reviewer);
    let (_ws, _view, _shell, cx) = world.open(cx);
    let_refresh(cx);
    assert!(cx.debug_bounds("bar-library-updates").is_none());
}

#[gpui::test]
fn a_circle_of_rules_is_told_before_anything_is_taken(cx: &mut TestAppContext) {
    let world = world();
    hide(&world.here, 0, 1);
    hide(&world.there, 1, 0);
    publish(&world.library);
    let (_ws, _view, _shell, cx) = world.open(cx);
    wait_for_row(cx, "bar-library-updates");
    press_drawn(cx, "bar-library-updates".into());
    wait_for_row(cx, "update-row-0");
    press_drawn(cx, "update-now".into());
    wait_for_row(cx, "update-issues");
    assert!(steps(&world.here)[1].rules.is_empty(), "asked first");
    press_drawn(cx, "update-back".into());
    wait_for_row(cx, "update-row-0");
    press_drawn(cx, "update-now".into());
    wait_for_row(cx, "update-anyway");
    press_drawn(cx, "update-anyway".into());
    wait_until_gone(cx, "library-updates");
    assert_eq!(steps(&world.here)[1].rules.len(), 1);
}

#[gpui::test]
fn what_the_library_dropped_goes_only_if_ticked(cx: &mut TestAppContext) {
    let world = world();
    std::fs::remove_file(&world.there).unwrap();
    publish(&world.library);
    let (_ws, _view, shell, cx) = world.open(cx);
    wait_for_row(cx, "bar-library-updates");
    press_drawn(cx, "bar-library-updates".into());
    wait_for_row(cx, "update-row-0");
    press_drawn(cx, "update-now".into());
    assert!(
        cx.debug_bounds("library-updates").is_some(),
        "nothing picked"
    );
    press_drawn(cx, "update-row-0".into());
    press_drawn(cx, "update-now".into());
    wait_until_gone(cx, "library-updates");
    let deleted = || {
        shell.ops.lock().iter().any(|op| match op {
            FileOp::Delete { paths, recycle } => *recycle && *paths == [world.here.clone()],
            _ => false,
        })
    };
    super::projects::wait_for(cx, "the checklist is recycled", deleted);
}

#[gpui::test]
fn who_may_update_is_set_in_the_projects_settings(cx: &mut TestAppContext) {
    let world = world();
    let (_ws, _view, _shell, cx) = world.open(cx);
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-library".into());
    wait_for_row(cx, "setup-update-reviewer");
    let may = || {
        let project = arke_project::load_project(&world.project.root).unwrap();
        project.state.policies.may_update(Role::Reviewer)
    };
    let before = may();
    press_drawn(cx, "setup-update-reviewer".into());
    press_drawn(cx, "project-setup-save".into());
    super::projects::wait_for(cx, "the setting is saved", || may() != before);
}

#[gpui::test]
fn what_both_changed_is_asked_about_where_it_can_be_seen(cx: &mut TestAppContext) {
    let world = world();
    say(&world.here, 0, "Mine");
    say(&world.there, 0, "First");
    say(&world.there, 1, "Second");
    publish(&world.library);
    let (_ws, _view, _shell, cx) = world.open(cx);
    wait_for_row(cx, "bar-library-updates");
    press_drawn(cx, "bar-library-updates".into());
    wait_for_row(cx, "update-row-0");
    // Off and on again: what both changed is shown, and still not decided.
    press_drawn(cx, "update-row-0".into());
    press_drawn(cx, "update-row-0".into());
    wait_for_row(cx, "update-part-0-0");
    press_drawn(cx, "update-now".into());
    wait_until_gone(cx, "library-updates");
    let texts: Vec<_> = steps(&world.here).into_iter().map(|s| s.text).collect();
    assert_eq!(texts, ["Mine", "Second"]);
    wait_for_row(cx, "bar-library-updates");
}

#[gpui::test]
fn a_dropped_folder_is_ticked_with_all_that_is_in_it(cx: &mut TestAppContext) {
    let world = world();
    let me = project_actor();
    let docs = arke_project::docs_dir(&world.library);
    let old = arke_project::create_folder(&world.library, &docs, "Old", &me).unwrap();
    let from = world.dir.path().join("Letter.txt");
    std::fs::write(&from, "Dear bank").unwrap();
    arke_project::add_file(&world.library, &old, &from, &me).unwrap();
    publish(&world.library);
    let held = world.dir.path().join("Libraries");
    let news = |project: &Path| arke_project::library_news(project, &held).unwrap();
    let root = &world.project.root;
    let found = news(root).remove(0);
    let picks: arke_project::Picks = found
        .items
        .iter()
        .map(|item| (item.key.clone(), arke_project::Take::Merge))
        .collect();
    let agreed = arke_project::preview_update(root, &held, &found.id, &picks).unwrap();
    arke_project::apply_update(root, &held, &found.id, &picks, &agreed.agreed, &me).unwrap();
    std::fs::remove_dir_all(&old).unwrap();
    publish(&world.library);
    let here = arke_project::docs_dir(root).join("Old");
    assert!(here.join("Letter.txt").exists());

    let (_ws, _view, shell, cx) = world.open(cx);
    wait_for_row(cx, "bar-library-updates");
    press_drawn(cx, "bar-library-updates".into());
    wait_for_row(cx, "update-row-1");
    let items = news(root).remove(0).items;
    let row = |name: &str| items.iter().position(|item| item.path == name).unwrap();
    let (folder, file) = (row("Old"), row("Old/Letter.txt"));
    // The file stays, and so the folder does.
    press_drawn(cx, format!("update-row-{folder}"));
    press_drawn(cx, format!("update-row-{file}"));
    press_drawn(cx, "update-now".into());
    assert!(
        cx.debug_bounds("library-updates").is_some(),
        "nothing picked"
    );
    press_drawn(cx, format!("update-row-{folder}"));
    press_drawn(cx, "update-now".into());
    wait_until_gone(cx, "library-updates");
    let deleted = || {
        shell.ops.lock().iter().any(|op| match op {
            FileOp::Delete { paths, .. } => *paths == [here.clone()],
            _ => false,
        })
    };
    super::projects::wait_for(cx, "the folder is recycled", deleted);
}

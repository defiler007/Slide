// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The start page of Slide Projects, its section in the sidebar, and the projects that are
//! remembered for both.

use gpui::{Modifiers, MouseButton};

use super::kit::{change, current, drawn, key};
use super::projects::{
    Opened, open_parent, open_ready_project, project_actor, ready_project, wait_for, wait_for_row,
};
use super::*;
use crate::session_state::RecentProject;
use crate::settings::{SettingsStore, SidebarSection};
use arke_core::fs::RealFs;

/// A window on `dir`.
fn open<'a>(cx: &'a mut TestAppContext, dir: &Path) -> Opened<'a> {
    open_parent(cx, dir, Arc::new(RealFs))
}

fn show(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update_in(cx, |ws, window, cx| {
        ws.open_external(
            arke_core::takeover::Target::Projects,
            Vec::new(),
            window,
            cx,
        );
    });
    wait_for_row(cx, "projects-page");
}

fn press(cx: &mut VisualTestContext, selector: &str) {
    super::projects::press_drawn(cx, selector.to_owned());
    cx.run_until_parked();
}

fn held(cx: &mut VisualTestContext) -> Vec<PathBuf> {
    cx.update(|_, cx| {
        let store = SettingsStore::global(cx).read(cx);
        let state = store.state.get();
        state
            .projects
            .iter()
            .map(|held| held.path.clone())
            .collect()
    })
}

fn remember(cx: &mut VisualTestContext, path: &Path, name: &str) {
    let project = RecentProject {
        path: path.to_path_buf(),
        name: name.to_owned(),
    };
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| store.remember_project(project, cx));
    });
    cx.run_until_parked();
}

fn side_row(root: &Path) -> String {
    format!("sidebar-project-{}", arke_core::path::key(root))
}

fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    screen
        .with_role("Button")
        .any(|button| button.label().contains(text))
}

/// A project that was opened is the first of the list, and its row opens it again. A library is
/// none of them.
#[gpui::test]
fn what_was_opened_is_listed_and_opens_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let first = ready_project(dir.path(), "First");
    let second = ready_project(dir.path(), "Second");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &first);
    assert_eq!(held(cx), std::slice::from_ref(&first.root));
    remember(cx, &second.root, "Second");
    assert_eq!(held(cx), [second.root.clone(), first.root.clone()]);
    show(&ws, cx);
    wait_for_row(cx, "projects-row-1");
    assert!(!drawn(cx, "projects-row-2"));
    assert!(says(cx, "Second"));
    let tabs = tab_names(cx).len();
    press(cx, "projects-row-0");
    wait_for_row(cx, "project-row-Planning");
    assert!(!drawn(cx, "projects-page"), "the project is in its place");
    assert_eq!(tab_names(cx).len(), tabs);
    // The first one has a tab, which comes forward.
    press(cx, &side_row(&first.root));
    super::projects::let_refresh(cx);
    assert_eq!(tab_names(cx).len(), tabs);

    let library = arke_project::create_library(dir.path(), "Templates", &project_actor()).unwrap();
    let file = arke_project::slide_file(&library).unwrap();
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, file, window, cx);
    });
    cx.run_until_parked();
    assert!(!held(cx).contains(&library));
}

/// One that is gone says so and can be taken out of the list; its row opens nothing.
#[gpui::test]
fn one_that_is_gone_says_so_and_can_be_taken_out(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("Gone");
    let (ws, _view, _shell, cx) = open(cx, dir.path());
    show(&ws, cx);
    assert!(drawn(cx, "projects-none"));
    remember(cx, &gone, "Long ago");
    wait_for_row(cx, "projects-row-0");
    for _ in 0..200 {
        if says(cx, "Not found") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
    }
    assert!(says(cx, "Long ago") && says(cx, "Not found"));
    press(cx, "projects-row-0");
    assert!(drawn(cx, "projects-page"));
    press(cx, "projects-forget-0");
    assert!(held(cx).is_empty());
    assert!(drawn(cx, "projects-none"));
}

/// A project that is only known from a folder that was visited is offered too.
#[gpui::test]
fn projects_of_visited_folders_are_offered(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Visited");
    let inside = arke_project::docs_dir(&project.root);
    let (ws, _view, _shell, cx) = open(cx, dir.path());
    cx.update(|_, cx| {
        let store = SettingsStore::global(cx).read(cx);
        store.state.change(|st| st.recent.insert(0, inside));
    });
    show(&ws, cx);
    wait_for_row(cx, "projects-row-0");
    assert!(says(cx, "Visited"));
    assert!(held(cx).is_empty(), "looking at it is not opening it");
    press(cx, "projects-forget-0");
    super::projects::let_refresh(cx);
    assert!(drawn(cx, "projects-none"), "it does not come back");
    // What was opened goes from an open page too when the history is cleared.
    remember(cx, &project.root, "Visited");
    assert!(drawn(cx, "projects-row-0"));
    cx.update(|_, cx| crate::session_state::clear_recent_folders(cx));
    cx.run_until_parked();
    assert!(drawn(cx, "projects-none"));
}

/// The keyboard starts on "New Slide project", reaches the list, and Escape goes back.
#[gpui::test]
fn the_keyboard_reaches_the_list_and_escape_goes_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Keys");
    let (_ws, _view, _shell, cx) = open(cx, dir.path());
    remember(cx, &project.root, "Keys");
    press(cx, "projects-start");
    wait_for_row(cx, "projects-row-0");
    key(cx, "escape");
    assert!(!drawn(cx, "projects-page"));
    press(cx, "projects-start");
    wait_for_row(cx, "projects-row-0");
    key(cx, "tab");
    key(cx, "tab");
    super::kit::press(cx, "enter");
    wait_for_row(cx, "project-row-Planning");
}

/// "Open Slide project" asks for a file, on the page and on Home, where no project is open.
#[gpui::test]
fn open_asks_for_a_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Chosen");
    let file = arke_project::slide_file(&project.root).unwrap();
    let (ws, _view, shell, cx) = open(cx, dir.path());
    show(&ws, cx);
    press(cx, "projects-open");
    wait_for(cx, "the dialog", || !shell.pick_requests.lock().is_empty());
    assert_eq!(&*shell.pick_requests.lock()[0].patterns, "*.slide");
    assert!(drawn(cx, "projects-page"), "nothing was chosen");
    shell.picks.lock().push(Some(file.clone()));
    press(cx, "projects-open");
    wait_for_row(cx, "project-row-Planning");

    press(cx, "open-home");
    shell.picks.lock().push(Some(file));
    wait_for_row(cx, "home-open-project");
    press(cx, "home-open-project");
    wait_for(cx, "Home's dialog", || {
        shell.pick_requests.lock().len() == 3
    });
}

/// The section folds to its heading like the tags', and goes and comes back from Settings.
#[gpui::test]
fn the_section_folds_and_hides(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Side");
    let (_ws, _view, _shell, cx) = open(cx, dir.path());
    remember(cx, &project.root, "Side");
    let row = side_row(&project.root);
    assert!(drawn(cx, "projects-start") && drawn(cx, &row));
    press(cx, "projects-header");
    assert!(current(cx).is_collapsed(SidebarSection::Projects));
    assert!(!drawn(cx, "projects-start") && !drawn(cx, &row));
    screen::connect(cx);
    screen::expand(cx, &t!("settings.page_projects"));
    cx.run_until_parked();
    assert!(drawn(cx, "projects-start") && drawn(cx, &row));
    change(cx, |st| st.set_hidden(SidebarSection::Projects, true));
    assert!(!drawn(cx, "projects-header"));
    change(cx, |st| st.set_hidden(SidebarSection::Projects, false));
    assert!(drawn(cx, "projects-header"));
}

/// The sidebar has the five used last; the middle button opens one in a tab beside this one.
#[gpui::test]
fn the_sidebar_has_the_last_five(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Newest");
    let (_ws, _view, _shell, cx) = open(cx, dir.path());
    let old: Vec<PathBuf> = (0..6)
        .map(|n| dir.path().join(format!("Old {n}")))
        .collect();
    for path in &old {
        remember(cx, path, "Old");
    }
    remember(cx, &project.root, "Newest");
    let row = side_row(&project.root);
    assert!(drawn(cx, &row) && drawn(cx, &side_row(&old[2])));
    assert!(!drawn(cx, &side_row(&old[1])));
    let at = super::kit::bounds(cx, &row).center();
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
    wait_for_row(cx, "project-row-Planning");
    assert_eq!(tab_names(cx).len(), 2);
}

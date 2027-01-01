// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project with a damaged file: the page names it, the rest goes on, and the file stays as it is
//! for whoever can rescue it.

use super::projects::{
    Opened, drawn, first_step, let_refresh, open_parent, open_planning, open_ready_project,
    planning_list, project_actor, ready_project, type_comment, wait_for, wait_for_row,
};
use super::*;
use arke_core::fs::RealFs;

struct Client {
    dir: tempfile::TempDir,
    project: arke_project::OpenProject,
    /// A checklist beside "Planning".
    other: PathBuf,
}

fn client() -> Client {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Client");
    let docs = arke_project::docs_dir(&project.root);
    let me = project_actor();
    let other = arke_project::create_checklist(&project.root, &docs, "Other", &me).unwrap();
    Client {
        dir,
        project,
        other,
    }
}

impl Client {
    fn data(&self, name: &str) -> PathBuf {
        self.project.root.join(arke_project::DATA_DIR).join(name)
    }

    fn open<'a>(&self, cx: &'a mut TestAppContext) -> Opened<'a> {
        let opened = open_ready_project(cx, self.dir.path(), &self.project);
        opened.3.update(|window, _| window.activate_window());
        opened
    }
}

/// Cuts a file off in the middle, and returns what it held and what is left.
fn cut(path: &Path) -> (Vec<u8>, Vec<u8>) {
    let whole = std::fs::read(path).unwrap();
    let left = whole[..whole.len() / 2].to_vec();
    std::fs::write(path, &left).unwrap();
    (whole, left)
}

fn errors(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, Workspace::project_errors_for_test)
}

/// Goes to another program and back, as whoever puts a file right does.
fn look_again(cx: &mut VisualTestContext) {
    cx.deactivate_window();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    let_refresh(cx);
}

/// Waits until the page says something about `name`, or no longer does.
#[track_caller]
pub(super) fn wait_for_word(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    name: &str,
    on: bool,
) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let said = errors(ws, cx);
        if said.iter().any(|text| text.contains(name)) == on {
            assert_eq!(cx.debug_bounds("project-error").is_some(), !said.is_empty());
            return;
        }
        assert!(Instant::now() < deadline, "{name}, {on}: {said:?}");
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
    }
}

fn double_click(cx: &mut VisualTestContext, selector: &'static str) {
    wait_for_row(cx, selector);
    let position = cx.debug_bounds(selector).unwrap().center();
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
        });
    }
    cx.run_until_parked();
}

#[gpui::test]
fn a_project_that_cannot_be_read_says_which_file_it_is(cx: &mut TestAppContext) {
    let client = client();
    let state = client.data("project.json");
    let (whole, left) = cut(&state);
    let (ws, _view, _shell, cx) = open_parent(cx, client.dir.path(), Arc::new(RealFs));
    let slide = client.project.root.join("Client.slide");
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, slide, window, cx);
    });
    wait_for_row(cx, "project-error");
    wait_for_word(&ws, cx, "project.json", true);
    let_refresh(cx);
    assert!(cx.debug_bounds("project-row-Planning").is_none());
    assert_eq!(std::fs::read(&state).unwrap(), left);
    // Opened again once it is rescued, all is there.
    std::fs::write(&state, whole).unwrap();
    look_again(cx);
    wait_for_word(&ws, cx, "project.json", false);
    wait_for_row(cx, "project-row-Planning");
}

#[gpui::test]
fn a_project_that_is_damaged_while_it_is_open_stays_in_view(cx: &mut TestAppContext) {
    let client = client();
    let (ws, _view, _shell, cx) = client.open(cx);
    let step = first_step(&planning_list(&client.project)).id;
    open_planning(cx, &step);
    let state = client.data("project.json");
    let (whole, left) = cut(&state);
    look_again(cx);
    wait_for_word(&ws, cx, "project.json", true);
    assert!(cx.debug_bounds("project-row-Planning").is_some());
    assert!(
        cx.debug_bounds(drawn(format!("project-step-{step}")))
            .is_some()
    );
    assert_eq!(std::fs::read(&state).unwrap(), left);
    std::fs::write(&state, whole).unwrap();
    look_again(cx);
    wait_for_word(&ws, cx, "project.json", false);
}

#[gpui::test]
fn a_damaged_checklist_is_named_and_the_others_go_on(cx: &mut TestAppContext) {
    let client = client();
    let (_, left) = cut(&client.other);
    let (ws, _view, _shell, cx) = client.open(cx);
    wait_for_word(&ws, cx, "Other", true);
    double_click(cx, "project-row-Other.list");
    wait_for_word(&ws, cx, "Other.list", true);
    let list = planning_list(&client.project);
    let step = first_step(&list).id;
    // The line of the error goes with the first click, and the rows move up under the second.
    open_planning(cx, &step);
    type_comment(cx, &step, "All is well here");
    double_click(cx, "project-row-Other.list");
    wait_for(cx, "the comment is saved", || {
        first_step(&list).answer.comment == "All is well here"
    });
    wait_for_word(&ws, cx, "Other.list", true);
    assert_eq!(std::fs::read(&client.other).unwrap(), left);
}

#[gpui::test]
fn a_checklist_with_a_table_that_is_too_large_says_so_and_stays_as_it_is(cx: &mut TestAppContext) {
    let client = client();
    let me = project_actor();
    arke_project::add_table_step(&client.other, None, 1, 500, &me).unwrap();
    let text = std::fs::read_to_string(&client.other).unwrap();
    let mut list: serde_json::Value = serde_json::from_str(&text).unwrap();
    let steps = list["groups"][0]["steps"].as_array_mut().unwrap();
    let rows = steps.last_mut().unwrap()["table"]["rows"].as_array_mut();
    rows.unwrap().push(serde_json::json!({"id": "one-more"}));
    let made = list.to_string();
    std::fs::write(&client.other, &made).unwrap();
    let (ws, _view, _shell, cx) = client.open(cx);
    double_click(cx, "project-row-Other.list");
    wait_for_word(&ws, cx, "Other.list has a table with more than", true);
    assert_eq!(std::fs::read_to_string(&client.other).unwrap(), made);
}

#[gpui::test]
fn damaged_sign_offs_lock_all_until_they_are_back(cx: &mut TestAppContext) {
    let client = client();
    let me = project_actor();
    let root = &client.project.root;
    arke_project::set_sign_mark(root, &client.other, &me, "preparer", true).unwrap();
    let signs = client.data("signoff.json");
    let (whole, left) = cut(&signs);
    let (ws, _view, _shell, cx) = client.open(cx);
    wait_for_word(&ws, cx, "signoff.json", true);
    let list = planning_list(&client.project);
    let step = first_step(&list).id;
    open_planning(cx, &step);
    let before = std::fs::read(&list).unwrap();
    // No answer can be given: any checklist may be signed now.
    let row = cx.debug_bounds(drawn(format!("project-step-{step}")));
    let at = row.unwrap().origin + gpui::point(gpui::px(90.), gpui::px(10.));
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.simulate_keystrokes("space");
    cx.simulate_input("Not now");
    let_refresh(cx);
    assert_eq!(std::fs::read(&list).unwrap(), before);
    assert_eq!(std::fs::read(&signs).unwrap(), left);
    std::fs::write(&signs, whole).unwrap();
    look_again(cx);
    // The page says it no longer, without a click on it.
    wait_for_word(&ws, cx, "signoff.json", false);
    open_planning(cx, &step);
    type_comment(cx, &step, "Now");
    double_click(cx, "project-row-Other.list");
    wait_for(cx, "the comment is saved", || {
        first_step(&list).answer.comment == "Now"
    });
    assert_eq!(arke_project::locked_lists(root).unwrap().len(), 1);
}

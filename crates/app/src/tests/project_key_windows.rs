// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The windows of a project without a mouse: Tab stays in them, what they offer is chosen by key,
//! and the keyboard is back where it was when they close.

use arke_project::RuleWhen;

use super::kit::press;
use super::project_keys::{keys, on, shown};
use super::project_rules::audit;
use super::project_tables::Sheet;
use super::projects::{
    drawn, let_refresh, open_ready_project, press_drawn, ready_project, step_ids, tree_names,
    wait_for, wait_for_row,
};
use super::screen::{self, Screen};
use super::*;

/// The control the keyboard is on.
pub(super) fn place(cx: &mut VisualTestContext) -> String {
    screen::connect(cx);
    let screen = Screen::read(cx);
    let held = screen.focus_holder();
    // `Name("rows")` is told as `rows`, and `NamedInteger("tab", 3)` as `tab-3`.
    let id = held.map_or_default(|node| node.element().to_owned());
    let mut parts = id.split('"').skip(1);
    let name = parts.next().unwrap_or_default();
    let number = parts.next().unwrap_or_default();
    let number = number.trim_matches([',', ' ', ')']);
    if number.is_empty() {
        name.to_owned()
    } else {
        format!("{name}-{number}")
    }
}

fn in_window(cx: &mut VisualTestContext) -> bool {
    screen::connect(cx);
    let screen = Screen::read(cx);
    let held = screen.focus_holder();
    held.is_some_and(|node| node.ancestors().iter().any(|up| up.role() == "Dialog"))
}

/// What is read as focused: in a list that is the row the arrow keys are on.
pub(super) fn row(cx: &mut VisualTestContext) -> String {
    screen::connect(cx);
    let screen = Screen::read(cx);
    let held = screen.focused();
    held.map_or_default(|node| node.element().to_owned())
}

/// Tabs to the control whose id begins with `id`. In what is one stop, the arrows go on from there.
pub(super) fn go(cx: &mut VisualTestContext, id: &str) {
    let mut seen = Vec::new();
    for _ in 0..90 {
        let now = place(cx);
        if now.starts_with(id) {
            return;
        }
        seen.push(now);
        keys(cx, "tab");
    }
    panic!("Tab never reached {id}: {seen:?}");
}

/// Goes round with Tab, and back, and never out of the window.
fn stays_in_window(cx: &mut VisualTestContext) {
    for key in ["tab"; 30].into_iter().chain(["shift-tab"; 5]) {
        keys(cx, key);
        assert!(in_window(cx), "{key} left the window for {}", place(cx));
    }
}

/// A tag is made with the keys alone: its emoji and its color are one stop each.
#[gpui::test]
fn a_tag_is_made_by_key(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    keys(cx, "down");
    go(cx, "bar-tag-steps");
    press(cx, "enter");
    assert!(shown(cx, "project-tag-dialog"));
    stays_in_window(cx);
    go(cx, "text-input");
    cx.simulate_input("Urgent");
    go(cx, "tag-emoji-");
    keys(cx, "home right right");
    assert_eq!(place(cx), "tag-emoji-2");
    press(cx, "space");
    keys(cx, "tab");
    assert_eq!(place(cx), "tag-more", "the emojis are one stop");
    go(cx, "tag-color-");
    keys(cx, "home right");
    press(cx, "enter");
    keys(cx, "tab");
    assert_eq!(place(cx), "tag-custom", "the colors are one stop");

    // All emojis: Escape gives up only them, and the button has the keyboard again.
    go(cx, "tag-more");
    press(cx, "enter");
    assert!(shown(cx, "project-tag-gallery-card"));
    stays_in_window(cx);
    keys(cx, "escape");
    assert!(!shown(cx, "project-tag-gallery-card") && shown(cx, "project-tag-dialog"));
    assert!(in_window(cx));

    go(cx, "tag-save");
    press(cx, "enter");
    let root = audit.project.root.clone();
    let made = || {
        let project = arke_project::open_project(&root).unwrap();
        let tags = project.state.tags;
        tags.into_iter().find(|tag| tag.name == "Urgent")
    };
    wait_for(cx, "the tag", || made().is_some());
    assert_eq!(made().unwrap().emoji, "📌");
    keys(cx, "escape");
    assert!(!shown(cx, "project-tag-dialog"));
    assert!(place(cx).starts_with("bar-tag-steps"), "{}", place(cx));
}

/// It is asked if a tag may go, on the button that keeps it.
#[gpui::test]
fn deleting_a_tag_is_asked_on_cancel(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    keys(cx, "down");
    go(cx, "bar-tag-steps");
    press(cx, "enter");
    go(cx, "tag-delete-");
    press(cx, "enter");
    assert!(shown(cx, "tag-delete-no"));
    assert_eq!(place(cx), "tag-delete-no");
    press(cx, "enter");
    assert!(!shown(cx, "tag-delete-no") && shown(cx, "project-tag-dialog"));
    assert!(in_window(cx));
}

/// When a rule counts is one stop, and taking a rule away leaves the keyboard in the window.
#[gpui::test]
fn rules_are_set_by_key(cx: &mut TestAppContext) {
    let audit = audit();
    audit.rule(RuleWhen::Complete, &[&audit.stock_steps[1]], &[]);
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    super::project_rules::open_rules(cx, &audit.ask);
    stays_in_window(cx);
    go(cx, "rule-when-");
    let before = place(cx);
    keys(cx, "home");
    let first = place(cx);
    keys(cx, "right");
    let second = place(cx);
    assert!(
        first != second && second.starts_with("rule-when-"),
        "{before} {first} {second}"
    );
    press(cx, "space");
    keys(cx, "tab");
    assert!(!place(cx).starts_with("rule-when-"), "{}", place(cx));
    go(cx, "rule-remove");
    press(cx, "enter");
    assert!(in_window(cx), "{}", place(cx));
    keys(cx, "escape");
    assert!(!shown(cx, "project-rule-edit"));
}

/// The box with what is known of an item has the keyboard until it closes.
#[gpui::test]
fn the_properties_have_the_keyboard(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-stock.txt");
    press_drawn(cx, "project-row-stock.txt".into());
    let before = place(cx);
    keys(cx, "alt-enter");
    let_refresh(cx);
    stays_in_window(cx);
    keys(cx, "escape");
    assert!(!in_window(cx));
    assert_eq!(place(cx), before);
}

/// In the setup: the ready colors are one stop, Escape in the color's field closes only the
/// picker, and a role's menu opens on its first row.
#[gpui::test]
fn sign_offs_are_set_up_by_key(cx: &mut TestAppContext) {
    let audit = audit();
    let _ = super::projects::colleague(&audit.project);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    go(cx, "bar-setup");
    press(cx, "enter");
    go(cx, "setup-tab-details");
    keys(cx, "right");
    press(cx, "enter");
    go(cx, "role-of-");
    press(cx, "enter");

    assert_eq!(Screen::read(cx).focused().unwrap().role(), "MenuItem");
    keys(cx, "escape");
    go(cx, "sign-custom");
    press(cx, "enter");
    assert!(shown(cx, "project-sign-color-card"));
    stays_in_window(cx);
    go(cx, "text-input");
    keys(cx, "escape");
    assert!(!shown(cx, "project-sign-color-card") && shown(cx, "project-setup-close"));
    assert!(place(cx).starts_with("sign-custom"), "{}", place(cx));
}

/// What Tab goes to in the long setup is brought into view.
#[gpui::test]
fn the_setup_scrolls_to_what_has_the_keyboard(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(420.)));
    go(cx, "bar-setup");
    press(cx, "enter");
    go(cx, "setup-tab-details");
    keys(cx, "right right");
    press(cx, "enter");
    let foot = cx.debug_bounds("project-setup-save").unwrap().top();
    let bottom = |cx: &mut VisualTestContext| cx.debug_bounds("setup-password").unwrap().bottom();
    assert!(bottom(cx) > foot, "it is below what is shown at first");
    go(cx, "setup-password");
    cx.run_until_parked();
    assert!(bottom(cx) <= foot);
}

/// What a search finds is gone through with the arrows, from the box it was written in.
#[gpui::test]
fn what_is_found_is_opened_by_key(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    keys(cx, "ctrl-f");
    cx.simulate_input("stock");
    wait_for_row(cx, "project-hit-0");
    let_refresh(cx);
    keys(cx, "down");
    let first = place(cx);
    assert!(first.starts_with("project-hit-"), "{first}");
    keys(cx, "down");
    assert_ne!(place(cx), first);
    keys(cx, "home");
    assert_eq!(place(cx), first);
    press(cx, "enter");
    assert!(!shown(cx, "project-hit-0"), "it is shown in the tree now");
    assert!(shown(cx, "project-tree-header"));
}

/// A version of a library is published with the keys alone, also when what it changes is only
/// known after the window opened.
#[gpui::test]
fn a_library_is_published_by_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = super::project_library::library(dir.path(), "Audit");
    let docs = arke_project::docs_dir(&root);
    let me = super::projects::project_actor();
    arke_project::create_checklist(&root, &docs, "Scope", &me).unwrap();
    let (_ws, _view, _shell, cx) = super::project_library::open_design(cx, dir.path());
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "library-row-0");
    go(cx, "library-open-0");
    press(cx, "enter");
    wait_for_row(cx, "bar-publish");
    go(cx, "bar-publish");
    press(cx, "enter");
    wait_for_row(cx, "library-publish-now");
    stays_in_window(cx);
    go(cx, "text-input");
    go(cx, "library-publish-now");
    press(cx, "enter");
    let version = || {
        let project = arke_project::load_project(&root).unwrap();
        project.state.library.unwrap().version.to_string()
    };
    wait_for(cx, "the version", || version() == "1.0.0.0");
}

/// The heads of the columns are one stop: Enter sorts by one, the Menu key opens its menu.
#[gpui::test]
fn the_tree_is_sorted_by_key(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-stock.txt");
    go(cx, "project-col-");
    let row = |cx: &mut VisualTestContext, name: &str| {
        cx.debug_bounds(drawn(format!("project-row-{name}")))
            .unwrap()
            .top()
    };
    keys(cx, "home");
    press(cx, "enter");
    cx.run_until_parked();
    let one = row(cx, "cash.txt") < row(cx, "stock.txt");
    press(cx, "enter");
    cx.run_until_parked();
    let other = row(cx, "cash.txt") < row(cx, "stock.txt");
    assert_ne!(one, other, "the second Enter turns the order round");
    keys(cx, "menu");
    assert_eq!(Screen::read(cx).focused().unwrap().role(), "MenuItem");
    keys(cx, "escape");
    assert!(place(cx).starts_with("project-col-"), "{}", place(cx));
}

/// A second Enter on the button that closed the checklist does not close the project too.
#[gpui::test]
fn closing_a_checklist_by_key_leaves_the_project_open(cx: &mut TestAppContext) {
    let audit = audit();
    let step = drawn(format!("project-step-{}", audit.stock_steps[0]));
    let cx = audit.open(cx);
    go(cx, "project-close-corner");
    press(cx, "enter");
    assert!(!shown(cx, step) && shown(cx, "project-tree-header"));
    press(cx, "enter");
    let_refresh(cx);
    assert!(
        shown(cx, "project-tree-header"),
        "the project is still open"
    );
    assert!(shown(cx, step), "the checklist is open again");
}

/// Tab keeps a new name as Enter does, and does not leave the box open behind it.
#[gpui::test]
fn tab_keeps_a_new_name(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-cash.txt");
    press_drawn(cx, "project-row-cash.txt".into());
    keys(cx, "f2 ctrl-a");
    cx.simulate_input("money.txt");
    keys(cx, "tab");
    wait_for(cx, "the new name", || {
        tree_names(&audit.project).contains(&"money.txt".to_owned())
    });
    let_refresh(cx);
    assert!(place(cx) != "text-input");
}

/// The history opens by key.
#[gpui::test]
fn the_history_opens_by_key(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    go(cx, "project-history");
    press(cx, "enter");
    wait_for_row(cx, "project-history-line-0");
    press(cx, "space");
    assert!(!shown(cx, "project-history-line-0"));
}

/// The arrow keys go on beside a step that was deleted, not from the first one.
#[gpui::test]
fn the_arrows_go_on_beside_a_deleted_step(cx: &mut TestAppContext) {
    let audit = audit();
    let steps = step_ids(&audit.list);
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let at = steps
        .iter()
        .position(|id| *id == audit.cash_steps[0])
        .unwrap();
    for _ in 0..=at {
        keys(cx, "down");
    }
    assert!(row(cx).contains(&steps[at]), "{}", row(cx));
    keys(cx, "delete");
    wait_for(cx, "one step less", || {
        step_ids(&audit.list).len() == steps.len() - 1
    });
    let_refresh(cx);
    keys(cx, "down");
    assert!(row(cx).contains(&steps[at + 1]), "{}", row(cx));
}

/// The colors of a cell are one stop for its letters and one for its ground.
#[gpui::test]
fn a_cell_is_colored_by_key(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, sheet.at("B2").into());
    keys(cx, "menu");
    while on(cx) != t!("table.style") {
        keys(cx, "down");
    }
    press(cx, "enter");
    go(cx, "cell-style-text-");
    keys(cx, "right right");
    assert_eq!(place(cx), "cell-style-text-1");
    press(cx, "space");
    wait_for(cx, "a color", || {
        matches!(
            sheet.cell("B2").setup.color,
            Some(arke_project::Paint::Rgb(_))
        )
    });
    keys(cx, "tab");
    assert!(place(cx).starts_with("cell-style-fill-"), "{}", place(cx));
    keys(cx, "escape");
    assert!(!shown(cx, "project-cell-styles"));
}

/// The window for a formula offers what it has by key, and gives the cell the keyboard back.
#[gpui::test]
fn a_formula_is_built_by_key(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, sheet.at("B2").into());
    press_drawn(cx, format!("table-fx-{}", sheet.step));
    stays_in_window(cx);
    cx.simulate_keystrokes("tab");
    go(cx, "builder-sign-");
    keys(cx, "right");
    assert!(place(cx).starts_with("builder-sign-"), "{}", place(cx));
    go(cx, "builder-fn-");
    let first = place(cx);
    keys(cx, "down");
    assert_ne!(place(cx), first);
    assert!(place(cx).starts_with("builder-fn-"));
    press(cx, "enter");
    keys(cx, "escape");
    assert!(!shown(cx, "formula-builder"));
}

/// The window that asks for a new project is filled in and left by key.
#[gpui::test]
fn a_new_project_is_asked_for_by_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Old");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    cx.run_until_parked();
    let ask = |cx: &mut VisualTestContext| {
        ws.update_in(cx, Workspace::ask_new_project);
        wait_for_row(cx, "project-create");
    };
    ask(cx);
    stays_in_window(cx);
    go(cx, "text-input");
    keys(cx, "escape");
    assert!(!shown(cx, "project-create"), "Escape in a field");
    assert!(!place(cx).is_empty());
    ask(cx);
    go(cx, "project-cancel");
    press(cx, "enter");
    assert!(!shown(cx, "project-create"));
    ask(cx);
    keys(cx, "ctrl-a");
    cx.simulate_input("By key");
    keys(cx, "enter");
    let made = dir.path().join("By key");
    wait_for(cx, "the project", || made.is_dir());
}

/// The window that lists the libraries: Escape ends what is asked in it, and then the window.
#[gpui::test]
fn the_libraries_are_managed_by_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = super::project_library::library(dir.path(), "Audit");
    let (_ws, _view, _shell, cx) = super::project_library::open_design(cx, dir.path());
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "library-row-0");
    stays_in_window(cx);
    go(cx, "library-rename-0");
    press(cx, "enter");
    keys(cx, "escape");
    assert!(!shown(cx, "library-name-ok") && shown(cx, "library-row-0"));
    go(cx, "library-delete-0");
    press(cx, "enter");
    assert_eq!(place(cx), "library-delete-no");
    press(cx, "enter");
    assert!(!shown(cx, "library-delete-no") && root.is_dir());
    go(cx, "library-delete-0");
    press(cx, "enter");
    keys(cx, "escape");
    assert!(!shown(cx, "library-delete-no") && shown(cx, "library-row-0"));
    keys(cx, "escape");
    assert!(!shown(cx, "library-design"));
    assert!(!place(cx).is_empty());
}

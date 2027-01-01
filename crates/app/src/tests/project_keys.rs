// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project without a mouse: its menus, the way into a table and back, and its questions.

use arke_project::{Change, Part, TableEdit};
use gpui::{Modifiers, MouseButton};

use super::kit::press;
use super::project_library::right_click;
use super::project_tables::Sheet;
use super::projects::{
    drawn, first_step, let_refresh, open_planning, open_ready_project, planning_list, press_drawn,
    ready_project, step_ids, tree_names, wait_for, wait_for_row,
};
use super::*;

/// What a screen reader reads as focused: in a menu that is the row the arrow keys are on.
pub(super) fn on(cx: &mut VisualTestContext) -> String {
    super::screen::connect(cx);
    let screen = super::screen::Screen::read(cx);
    screen
        .focused()
        .map_or_default(|node| node.label().to_owned())
}

pub(super) fn tab_to(cx: &mut VisualTestContext, label: &str) {
    let mut seen = Vec::new();
    for _ in 0..80 {
        if on(cx).starts_with(label) {
            return;
        }
        seen.push(on(cx));
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
    panic!("Tab never reached {label}: {seen:?}");
}

pub(super) fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

pub(super) fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// The menus of the bar open on the button's key, are walked with the arrows, and what they offer
/// is done.
#[gpui::test]
fn the_menus_of_the_bar_are_used_by_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Keys");
    let list = planning_list(&project);
    std::fs::write(arke_project::docs_dir(&project.root).join("notes.txt"), b"").unwrap();
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    let folders = || {
        let names = tree_names(&project);
        names.iter().filter(|name| !name.contains('.')).count()
    };
    let before = folders();
    wait_for_row(cx, "project-row-notes.txt");
    press_drawn(cx, "project-row-notes.txt".into());
    let new = t!("project.menu_new").to_string();
    tab_to(cx, &new);
    press(cx, "enter");
    assert!(shown(cx, "bar-new-folder"));
    assert_eq!(on(cx), t!("project.menu_new_checklist"));
    keys(cx, "down");
    assert_eq!(on(cx), t!("project.menu_new_folder"));
    // Escape gives up the menu only, and the button has the keyboard again.
    press(cx, "escape");
    assert!(!shown(cx, "bar-new-folder"));
    assert_eq!(on(cx), new);
    press(cx, "space");
    keys(cx, "down");
    press(cx, "enter");
    assert!(!shown(cx, "bar-new-folder"));
    wait_for(cx, "a new folder", || folders() == before + 1);
    // Enter pressed the button, and did not open what is selected in the tree.
    assert!(shell.opened.lock().is_empty());

    let step = first_step(&list).id;
    let_refresh(cx);
    open_planning(cx, &step);
    press_drawn(cx, "bar-author-mode".into());
    let steps = step_ids(&list).len();
    tab_to(cx, &t!("project.menu_add"));
    press(cx, "enter");
    keys(cx, "down");
    assert_eq!(on(cx), t!("table.add_step"));
    press(cx, "enter");
    assert!(shown(cx, "project-table-size"));
    // The squares have the arrows, whatever button the keyboard was on.
    press(cx, "right");
    press(cx, "delete");
    press(cx, "enter");
    assert!(!shown(cx, "project-table-size") && !shown(cx, "bar-add-step"));
    wait_for(cx, "a step with a table", || {
        steps_with_table(&list, 4) == 1
    });
    assert_eq!(step_ids(&list).len(), steps + 1);
    tab_to(cx, &t!("project.step_visibility"));
    press(cx, "space");
    assert_eq!(on(cx), t!("project.steps_all"));
    press(cx, "enter");
    assert!(!shown(cx, "steps-all"));
}

fn steps_with_table(list: &Path, columns: usize) -> usize {
    let held = arke_project::load_checklist(list).unwrap();
    let steps = held.groups.iter().flat_map(|group| &group.steps);
    let grids = steps.filter_map(|step| step.grid(None));
    grids.filter(|grid| grid.columns.len() == columns).count()
}

/// A press on a button opens its menu at once, and another one closes it.
#[gpui::test]
fn the_button_of_a_menu_closes_it_again(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let kind = drawn(format!("step-type-{}", sheet.step));
    for (button, row) in [
        ("bar-add", "bar-add-step"),
        ("bar-select", "bar-select-all"),
        ("bar-step-visibility", "steps-all"),
        (kind, "step-type-text"),
    ] {
        let at = cx.debug_bounds(button).unwrap().origin + gpui::point(gpui::px(4.), gpui::px(4.));
        for open in [true, false, true] {
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
            if button != kind {
                assert_eq!(shown(cx, row), open, "{button} on the press");
            }
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
            assert_eq!(shown(cx, row), open, "{button}");
        }
        // One menu makes room for another.
        press_drawn(cx, "bar-undo".into());
        press_drawn(cx, "bar-add".into());
        assert_eq!(shown(cx, row), button == "bar-add", "{button}");
        keys(cx, "escape");
    }
}

/// No key gets past the menu of a cell: the picked cell stays where it is, with what is in it.
#[gpui::test]
fn the_menu_of_a_cell_is_used_by_key(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, sheet.at("B2").into());
    cx.simulate_input("5");
    keys(cx, "enter up");
    wait_for(cx, "the number", || sheet.text("B2") == "5");
    keys(cx, "shift-f10");
    assert_eq!(on(cx), t!("menu.cut"));
    let menu = cx.debug_bounds("project-cell-menu").unwrap();
    keys(cx, "down down down delete x 7 left tab ctrl-a f2");
    assert_eq!(on(cx), t!("table.clear"));
    assert_eq!(cx.debug_bounds("project-cell-menu"), Some(menu));
    let_refresh(cx);
    assert_eq!(sheet.text("B2"), "5");
    keys(cx, "home");
    assert_eq!(on(cx), t!("menu.cut"));
    // Escape closes the menu and leaves the cell picked.
    keys(cx, "escape");
    assert!(!shown(cx, "project-cell-menu"));
    keys(cx, "menu home down down down enter");
    assert!(!shown(cx, "project-cell-menu"));
    wait_for(cx, "the cell is empty", || sheet.text("B2").is_empty());

    // The author's has menus beside it.
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, sheet.at("B2").into());
    keys(cx, "shift-f10 end");
    assert_eq!(on(cx), t!("table.whole"));
    keys(cx, "up right");
    assert!(shown(cx, "project-cell-submenu"));
    assert_eq!(on(cx), t!("table.allow_input"));
    for back in ["left", "escape"] {
        keys(cx, back);
        assert!(!shown(cx, "project-cell-submenu"), "{back}");
        assert!(shown(cx, "project-cell-menu"), "{back}");
        assert_eq!(on(cx), t!("table.column", name = "B"));
        press(cx, "enter");
        assert!(shown(cx, "project-cell-submenu"));
    }
    keys(cx, "end up up up enter");
    wait_for(cx, "a column on the left", || {
        steps_with_table(&sheet.list, 3) == 1
    });
}

/// The Menu key and Shift+F10 open the menu of the step, the group or the row of the tree that
/// the keyboard is at.
#[gpui::test]
fn steps_groups_and_files_have_their_menus_by_key(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let list = arke_project::load_checklist(&sheet.list).unwrap();
    let docs = arke_project::docs_dir(&sheet.project.root);
    std::fs::write(docs.join("notes.pdf"), b"").unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, sheet.dir.path(), &sheet.project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-notes.pdf");
    press_drawn(cx, "project-row-notes.pdf".into());
    for key in ["menu", "shift-f10"] {
        keys(cx, key);
        assert!(shown(cx, "project-menu-rename"), "{key}");
        let row = cx.debug_bounds("project-row-notes.pdf").unwrap();
        let menu = cx.debug_bounds("project-tree-menu").unwrap();
        assert!(menu.top() > row.top() && menu.top() <= row.bottom() + gpui::px(4.));
        // Down goes along the menu, not along the tree; Right opens what is beside a row.
        assert_eq!(on(cx), t!("project.menu_open"));
        keys(cx, "right");
        assert!(shown(cx, "project-menu-open-tab"));
        keys(cx, "down escape down");
        assert!(!shown(cx, "project-menu-open-tab"));
        assert_eq!(on(cx), t!("project.menu_rename"));
        keys(cx, "escape");
        assert!(!shown(cx, "project-menu-rename"));
    }
    open_planning(cx, &sheet.step);
    press_drawn(cx, "bar-author-mode".into());
    let steps = step_ids(&sheet.list);
    keys(cx, "down down");
    let first = drawn(format!("project-step-{}", steps[0]));
    keys(cx, "shift-f10");
    assert!(shown(cx, "project-step-menu"));
    assert!(cx.debug_bounds(first).is_some());
    assert_eq!(on(cx), t!("project.complete"));
    keys(cx, "down");
    assert_eq!(on(cx), t!("project.step_up"));
    press(cx, "enter");
    wait_for(cx, "the second step is first", || {
        step_ids(&sheet.list)[0] == steps[1]
    });
    let_refresh(cx);
    let group = &list.groups[0];
    tab_to(cx, &group.title);
    keys(cx, "menu down down");
    assert_eq!(on(cx), t!("project.menu_rename"));
    press(cx, "enter");
    keys(cx, "ctrl-a");
    cx.simulate_input("Renamed by key");
    keys(cx, "enter");
    wait_for(cx, "another title", || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        list.groups[0].title == "Renamed by key"
    });
}

/// Keys go to a menu that was opened with the mouse too, and a field has all of them again once
/// it is closed.
#[gpui::test]
fn a_menu_opened_with_the_mouse_takes_the_arrows(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    right_click(cx, "project-tree-header");
    keys(cx, "end up");
    assert!(on(cx).starts_with(&*t!("menu.group_by")));
    keys(cx, "right down down enter");
    assert!(!shown(cx, "col-status"));
    let store = cx.update(|_, cx| crate::settings::SettingsStore::global(cx));
    let group = store.read_with(cx, |store, _| store.settings.project_tree_group.clone());
    assert_eq!(group, "signed");
    let other = &step_ids(&sheet.list)[1];
    press_drawn(cx, format!("project-step-text-wrap-{other}"));
    keys(cx, "ctrl-a");
    cx.simulate_input("one  two");
    keys(cx, "home right delete end enter");
    wait_for(cx, "what was typed", || {
        let list = arke_project::load_checklist(&sheet.list).unwrap();
        list.step(other)
            .is_some_and(|step| step.text.starts_with("oe  two"))
    });
    drop(ws);
}

/// Enter or F2 goes from a selected step into its table, and Escape back.
#[gpui::test]
fn a_table_is_reached_and_left_by_key(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    for key in ["enter", "f2"] {
        keys(cx, "down up");
        keys(cx, key);
        // The first one that is open: the titles are locked.
        cx.simulate_input(key);
        keys(cx, "enter");
        wait_for(cx, "what was typed", || sheet.text("B2") == key);
        keys(cx, "escape down");
        // The arrows are for the steps again.
        cx.simulate_input("nothing");
        let_refresh(cx);
        assert_eq!(sheet.text("B3"), "");
    }
    // The step that was clicked has the keyboard itself: Enter goes in there too.
    keys(cx, "escape");
    press_drawn(cx, format!("project-step-select-{}", sheet.step));
    keys(cx, "up");
    tab_to(cx, &step_label(&sheet.list));
    press(cx, "enter");
    cx.simulate_input("6");
    keys(cx, "enter");
    wait_for(cx, "the number", || sheet.text("B2") == "6");
    keys(cx, "escape");
    press_drawn(cx, "bar-author-mode".into());
    keys(cx, "down up");
    press(cx, "enter");
    cx.simulate_input("Title");
    keys(cx, "enter");
    wait_for(cx, "the title", || sheet.text("A1") == "Title");
}

/// The cell that Enter goes to is scrolled to when it is far below.
#[gpui::test]
fn the_way_into_a_long_table_shows_the_cell(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    sheet.edit(&[TableEdit::Paste {
        at: sheet.id("A3"),
        cells: (0..80).map(|ix| vec![format!("Row {ix}")]).collect(),
        brought: arke_project::Brought::default(),
    }]);
    let list = arke_project::load_checklist(&sheet.list).unwrap();
    let grid = list.step(&sheet.step).unwrap().grid(None).unwrap();
    let mut all: Vec<_> = grid.rows.iter().flat_map(|row| &row.cells).collect();
    let open = all.pop().unwrap().id.clone();
    let others = all.iter().map(|cell| cell.id.clone()).collect();
    sheet.edit(&[TableEdit::Set(Part::Cells(others), Change::Locked(true))]);
    let cell = drawn(format!("cell-{}-{}.{}", sheet.step, open.row, open.column));
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    keys(cx, "down up");
    let view = cx.debug_bounds("project-body").unwrap();
    // How far the cell is below what is in view, if it is drawn.
    let below = |cx: &mut VisualTestContext| {
        let place = cx.debug_bounds(cell)?;
        Some(place.bottom() - view.bottom())
    };
    assert!(below(cx).is_none_or(|below| below > gpui::px(1.)));
    keys(cx, "enter");
    for _ in 0..4 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    let at = below(cx).expect("the cell is drawn");
    assert!(
        at <= gpui::px(1.) && at > -view.size.height,
        "{at:?} in {view:?}"
    );
}

fn step_label(list: &Path) -> String {
    let step = first_step(list);
    format!("{} {}", step.code, step.text)
}

/// The questions before deleting and archiving have the keyboard on Cancel and keep it.
#[gpui::test]
fn questions_have_the_keyboard_until_they_are_answered(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Ask");
    let file = arke_project::docs_dir(&project.root).join("keep.txt");
    std::fs::write(&file, b"keep").unwrap();
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    shell.no_bin.lock().push(dir.path().to_path_buf());
    wait_for_row(cx, "project-row-keep.txt");
    press_drawn(cx, "project-row-keep.txt".into());
    let (yes, no) = (t!("project.delete_forever"), t!("project.cancel"));
    keys(cx, "delete");
    assert!(shown(cx, "project-confirm-delete-card"));
    assert_eq!(on(cx), no);
    for forward in ["tab", "shift-tab"] {
        for expected in [&yes, &no] {
            keys(cx, forward);
            assert_eq!(on(cx), **expected, "{forward}");
        }
    }
    press(cx, "enter");
    assert!(!shown(cx, "project-confirm-delete-card"));
    assert!(shell.tracked_deletes.lock().is_empty());
    // The page has the keyboard again: the same key asks again. Escape is a no as well.
    keys(cx, "delete");
    assert_eq!(on(cx), no);
    keys(cx, "escape");
    assert!(!shown(cx, "project-confirm-delete-card"));
    assert!(shell.tracked_deletes.lock().is_empty());
    keys(cx, "delete");
    assert_eq!(on(cx), no);
    keys(cx, "tab");
    press(cx, "enter");
    assert!(!shown(cx, "project-confirm-delete-card"));
    wait_for(cx, "it is deleted", || {
        shell.tracked_deletes.lock().len() == 1
    });

    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    let archive = t!("project.archive");
    tab_to(cx, &archive);
    press(cx, "enter");
    assert_eq!(on(cx), no);
    press(cx, "enter");
    assert!(!shown(cx, "project-confirm-archive-card"));
    assert_eq!(on(cx), archive);
    press(cx, "space");
    keys(cx, "tab");
    press(cx, "space");
    wait_for(cx, "the project is archived", || {
        let project = arke_project::load_project(&project.root).unwrap();
        project.state.archived.is_some()
    });
}

/// A filled table is given up, or not, by key as well.
#[gpui::test]
fn giving_up_a_table_is_answered_by_key(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let kind = |sheet: &Sheet| first_step(&sheet.list).answer_type;
    tab_to(cx, &format!("Table: {}", first_step(&sheet.list).code));
    press(cx, "enter");
    press(cx, "enter");
    assert!(shown(cx, "project-table-convert"));
    assert_eq!(on(cx), t!("project.cancel"));
    press(cx, "enter");
    assert!(!shown(cx, "project-table-convert"));
    let_refresh(cx);
    assert_eq!(kind(&sheet), arke_project::AnswerType::Table);
    press(cx, "enter");
    press(cx, "enter");
    keys(cx, "tab");
    press(cx, "enter");
    wait_for(cx, "another type", || {
        kind(&sheet) == arke_project::AnswerType::YesNo
    });
}

/// The card for the look of cells, chosen by key, is used and left by key.
#[gpui::test]
fn the_look_of_cells_is_set_by_key(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, sheet.at("B2").into());
    keys(cx, "menu");
    while on(cx) != t!("table.style") {
        keys(cx, "down");
    }
    press(cx, "enter");
    assert!(shown(cx, "project-cell-styles"));
    tab_to(cx, &t!("table.bold"));
    press(cx, "space");
    keys(cx, "delete x");
    wait_for(cx, "bold", || sheet.cell("B2").setup.bold == Some(true));
    keys(cx, "escape");
    assert!(!shown(cx, "project-cell-styles"));
    cx.simulate_input("8");
    keys(cx, "enter");
    wait_for(cx, "the cell has the keys again", || {
        sheet.text("B2") == "8"
    });
}

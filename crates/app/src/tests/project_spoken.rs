// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project as a screen reader has it: what each part of the page is called, the state it is in,
//! and that it can be used from there.

use arke_project::{Change, Part, RuleWhen, TableEdit};

use super::kit::press;
use super::project_rules::{audit, open_rules};
use super::project_tables::Sheet;
use super::projects::{
    drawn, first_step, let_refresh, open_planning, open_ready_project, planning_list, press_drawn,
    ready_project, wait_for, wait_for_row,
};
use super::screen::{self, Node, Screen};
use super::*;

/// What can be clicked, typed in or chosen, but has no name.
fn unnamed(screen: &Screen) -> Vec<String> {
    const USED: [&str; 14] = [
        "Button",
        "CheckBox",
        "Cell",
        "ColumnHeader",
        "ComboBox",
        "Dialog",
        "Image",
        "MenuItem",
        "MultilineTextInput",
        "RadioButton",
        "RadioGroup",
        "RowHeader",
        "Tab",
        "TextInput",
    ];
    let nameless = |node: &Node<'_>| node.label().trim().is_empty();
    let used = |node: &Node<'_>| {
        USED.contains(&node.role())
            || node.actions().contains(&"Click")
            || node.role() == "TreeItem"
    };
    screen
        .nodes()
        .filter(|node| used(node) && nameless(node))
        .map(|node| format!("{} {} {}", node.role(), node.element(), node.source()))
        .collect()
}

/// The page as it is read now, on which everything has a name.
fn read(cx: &mut VisualTestContext, what: &str) -> Screen {
    let screen = Screen::read(cx);
    assert_eq!(unnamed(&screen), Vec::<String>::new(), "{what}");
    screen
}

/// The node called `name` that has this role.
fn node<'a>(screen: &'a Screen, role: &str, name: &str) -> Node<'a> {
    let mut found = screen
        .nodes()
        .filter(|node| node.role() == role && node.label() == name);
    let first = found.next();
    first.unwrap_or_else(|| panic!("no {role} {name:?}: {:#?}", screen.labels(role)))
}

/// The row of the tree whose name begins with `name`.
fn row<'a>(screen: &'a Screen, name: &str) -> Node<'a> {
    let mut rows = screen.with_role("TreeItem");
    let found = rows.find(|row| {
        let rest = row.label().strip_prefix(name);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(", "))
    });
    found.unwrap_or_else(|| panic!("no row {name:?}: {:#?}", screen.labels("TreeItem")))
}

fn number(node: &Node<'_>, key: &str) -> Option<u64> {
    node.json()["aria"][key].as_u64()
}

fn act(cx: &mut VisualTestContext, node: accesskit::NodeId, action: gpui::AccessibleAction) {
    cx.simulate_a11y_action(node, action);
    cx.run_until_parked();
}

#[gpui::test]
fn the_tree_is_read_as_a_tree(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1300.), gpui::px(900.)));
    screen::connect(cx);
    wait_for_row(cx, "project-row-Papers");
    press_drawn(cx, "project-row-stock.txt".into());

    let screen = read(cx, "the tree");
    let tree = screen
        .with_role("Tree")
        .find(|tree| tree.made_as("project-tree"));
    let tree = tree.expect("the tree is one");
    let papers = row(&screen, "Papers");
    let count = row(&screen, "count.txt");
    let stock = row(&screen, "stock.txt");
    assert_eq!(papers.parent().map(|node| node.id()), Some(tree.id()));
    assert_eq!(count.parent().map(|node| node.id()), Some(papers.id()));
    assert_eq!((papers.expanded(), count.expanded()), (Some(true), None));
    assert_eq!(
        (number(&papers, "level"), number(&count, "level")),
        (Some(0), Some(1))
    );
    assert_eq!(number(&count, "position_in_set"), Some(0));
    assert_eq!(
        (stock.selected(), papers.selected()),
        (Some(true), Some(false))
    );
    assert!(
        stock.label().contains("Stock"),
        "its tag: {}",
        stock.label()
    );
    // The arrow keys are at the selected row.
    assert_eq!(screen.focused().map(|node| node.id()), Some(stock.id()));

    let id = papers.id();
    act(cx, id, gpui::AccessibleAction::Collapse);
    let screen = Screen::read(cx);
    assert_eq!(row(&screen, "Papers").expanded(), Some(false));
    assert!(
        !screen
            .labels("TreeItem")
            .iter()
            .any(|name| name.starts_with("count.txt"))
    );
    act(cx, id, gpui::AccessibleAction::Expand);
    assert_eq!(row(&Screen::read(cx), "Papers").expanded(), Some(true));
}

#[gpui::test]
fn a_row_says_once_who_signed_it(cx: &mut TestAppContext) {
    let audit = audit();
    let file = arke_project::docs_dir(&audit.project.root).join("stock.txt");
    let me = super::projects::project_actor();
    arke_project::set_sign_mark(&audit.project.root, &file, &me, "preparer", true).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    screen::connect(cx);
    wait_for_row(cx, "project-row-stock.txt");
    let screen = read(cx, "the tree");
    let said = row(&screen, "stock.txt").label().to_owned();
    assert_eq!(said.matches(&me.name).count(), 1, "{said}");
}

#[gpui::test]
fn the_headers_of_the_tree_sort_it(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    screen::connect(cx);
    wait_for_row(cx, "project-row-Papers");
    let tags = t!("project.col_tags").to_string();
    let header = node(&Screen::read(cx), "ColumnHeader", &tags).id();
    for descending in [false, true] {
        act(cx, header, gpui::AccessibleAction::Click);
        let settings = super::kit::current(cx);
        assert_eq!(settings.project_tree_sort, "tags");
        assert_eq!(settings.project_tree_sort_desc, descending);
    }
}

#[gpui::test]
fn the_pages_of_the_setup_are_tabs(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Setup");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.simulate_resize(gpui::size(gpui::px(1300.), gpui::px(1800.)));
    screen::connect(cx);
    press_drawn(cx, "bar-setup".into());
    for (tab, name) in [
        ("setup-tab-details", t!("project.setup_tab_details")),
        ("setup-tab-access", t!("project.setup_tab_access")),
        ("setup-tab-library", t!("project.setup_tab_library")),
        ("setup-tab-sign", t!("project.setup_tab_sign")),
    ] {
        press_drawn(cx, tab.into());
        let screen = read(cx, tab);
        let tabs: Vec<_> = screen
            .with_role("Tab")
            .filter(|t| t.element().contains("setup-tab"))
            .collect();
        assert_eq!(tabs.len(), 4);
        assert!(
            tabs.iter()
                .all(|tab| tab.parent().unwrap().role() == "TabList")
        );
        let chosen: Vec<_> = tabs
            .iter()
            .filter(|tab| tab.selected() == Some(true))
            .collect();
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].label(), name);
    }
    // The colors of a role are told apart by name, and one is chosen.
    let screen = Screen::read(cx);
    let red = t!("accent.red").to_string();
    let color = node(&screen, "RadioButton", &red);
    let of: Vec<_> = color
        .ancestors()
        .iter()
        .map(|node| node.label().to_owned())
        .collect();
    assert!(
        of.contains(&t!("project.sign_theme_colors").to_string()),
        "{of:?}"
    );
    let role = color
        .ancestors()
        .iter()
        .find(|node| node.role() == "Group")
        .map(|node| node.label().to_owned());
    assert!(role.is_some_and(|role| !role.is_empty()));
    let id = color.id();
    act(cx, id, gpui::AccessibleAction::Click);
    let screen = Screen::read(cx);
    let now = screen.nodes().find(|node| node.id() == id).unwrap();
    assert_eq!(now.toggled(), Some("True"));
}

/// What a choice does is written under it, such as that it cannot be undone.
#[gpui::test]
fn what_is_explained_in_the_setup_is_read(cx: &mut TestAppContext) {
    let audit = audit();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
    screen::connect(cx);
    let_refresh(cx);
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    let screen = read(cx, "who may do what");
    let archive = node(&screen, "CheckBox", &t!("project.setup_archive"));
    assert_eq!(archive.description(), t!("project.setup_archive_desc"));
    drop(screen);
    press_drawn(cx, "setup-tab-sign".into());
    let screen = read(cx, "the people");
    assert!(says(&screen, &t!("project.members_desc")));
    assert!(says(&screen, &t!("project.members_title")));
    assert!(says(&screen, &t!("project.sign_rules_desc")));
    assert!(says(&screen, &t!("project.sign_color")));
    let me = super::projects::project_actor();
    let who = format!("{} ({}), {}", me.name, me.initials, me.account);
    let is_told = screen
        .with_role("Label")
        .any(|label| label.value().starts_with(&who));
    assert!(is_told);
    drop(screen);
    press_drawn(cx, "setup-tab-library".into());
    let screen = read(cx, "the libraries");
    assert!(says(&screen, &t!("project.setup_library_roles")));
    assert!(says(&screen, &t!("library.setup_update_roles")));
}

#[gpui::test]
fn the_tag_window_tells_emojis_and_colors_apart(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Tags");
    let step = first_step(&planning_list(&project)).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.simulate_resize(gpui::size(gpui::px(1300.), gpui::px(1000.)));
    open_planning(cx, &step);
    screen::connect(cx);
    press_drawn(cx, "bar-author-mode".into());
    let place = cx
        .debug_bounds(drawn(format!("project-step-{step}")))
        .unwrap();
    super::kit::right_click_at(cx, place.origin + gpui::point(gpui::px(3.), gpui::px(3.)));
    let screen = read(cx, "the menu of a step");
    let row = node(&screen, "MenuItem", &t!("project.step_tags"));
    assert!(row.ancestors().iter().any(|node| node.role() == "Menu"));
    drop(screen);
    press_drawn(cx, "step-menu-tags".into());

    let screen = read(cx, "the tag window");
    node(&screen, "Dialog", &t!("project.tags_title"));
    let star = node(&screen, "RadioButton", "⭐");
    assert_eq!(star.toggled(), Some("False"));
    assert_eq!(star.parent().unwrap().label(), t!("tag_editor.emoji"));
    let colors = node(&screen, "RadioGroup", &t!("tag_editor.color"));
    let mut names: Vec<_> = colors
        .children()
        .iter()
        .map(|color| color.label().to_owned())
        .collect();
    let all = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all, "each color has a name of its own");
    assert!(names.contains(&t!("project.color_black").to_string()));
    let id = star.id();
    act(cx, id, gpui::AccessibleAction::Click);
    let screen = Screen::read(cx);
    assert_eq!(node(&screen, "RadioButton", "⭐").toggled(), Some("True"));
    drop(screen);
    press_drawn(cx, "tag-more".into());
    let screen = read(cx, "all emojis");
    let gallery = node(&screen, "Dialog", &t!("tag_editor.emoji"));
    assert!(
        gallery
            .descendants()
            .iter()
            .filter(|node| node.role() == "RadioButton")
            .count()
            > 100
    );
}

#[gpui::test]
fn the_history_opens_from_its_heading(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "History");
    let step = first_step(&planning_list(&project)).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step);
    screen::connect(cx);
    let history = t!("project.history").to_string();
    let lines = |screen: &Screen| {
        let lines = screen
            .nodes()
            .filter(|node| node.made_as("project-history-line"));
        lines.filter(|line| !line.value().is_empty()).count()
    };
    let screen = read(cx, "a checklist");
    assert_eq!(node(&screen, "Button", &history).expanded(), Some(false));
    assert_eq!(lines(&screen), 0);
    screen::expand(cx, &history);
    let screen = Screen::read(cx);
    assert_eq!(node(&screen, "Button", &history).expanded(), Some(true));
    assert!(lines(&screen) > 0, "what happened can be read");
    // The lines have the same name as the button.
    let button = node(&screen, "Button", &history).id();
    cx.simulate_a11y_action(button, gpui::AccessibleAction::Collapse);
    cx.run_until_parked();
    assert_eq!(
        node(&Screen::read(cx), "Button", &history).expanded(),
        Some(false)
    );
}

#[gpui::test]
fn the_choices_of_rules_and_codes_say_which_is_chosen(cx: &mut TestAppContext) {
    let audit = audit();
    audit.rule(RuleWhen::Equals("no".into()), &[&audit.stock_steps[0]], &[]);
    let cx = audit.open(cx);
    screen::connect(cx);
    let screen = read(cx, "steps with rules");
    // The sign beside a step with rules is a picture.
    assert!(
        screen
            .labels("Image")
            .contains(&t!("project.rule_affected").to_string())
    );
    drop(screen);
    press_drawn(cx, "bar-author-mode".into());
    open_rules(cx, &audit.ask);
    let screen = read(cx, "the rules of a step");
    let when = node(&screen, "RadioGroup", &t!("project.rule_when"));
    let on = |group: &Node<'_>| {
        let all = group.descendants();
        let all = all.iter().filter(|node| node.role() == "RadioButton");
        let on: Vec<_> = all
            .filter(|node| node.toggled() == Some("True"))
            .map(Node::id)
            .collect();
        on
    };
    let first = on(&when);
    assert_eq!(first.len(), 1);
    let other = when
        .descendants()
        .into_iter()
        .find(|node| node.role() == "RadioButton" && node.toggled() == Some("False"));
    let other = other.expect("there are more").id();
    act(cx, other, gpui::AccessibleAction::Click);
    let screen = Screen::read(cx);
    assert_eq!(
        on(&node(&screen, "RadioGroup", &t!("project.rule_when"))),
        [other]
    );
}

#[gpui::test]
fn answers_say_which_is_chosen(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    screen::connect(cx);
    let answer = format!("{}: S-0", t!("project.yes"));
    let screen = read(cx, "the answers");
    assert_eq!(node(&screen, "Button", &answer).toggled(), Some("False"));
    screen::click(cx, &answer);
    let screen = Screen::read(cx);
    assert_eq!(node(&screen, "Button", &answer).toggled(), Some("True"));
}

#[gpui::test]
fn a_table_is_read_and_used_cell_by_cell(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
    screen::connect(cx);
    press_drawn(cx, "bar-author-mode".into());
    let_refresh(cx);
    let screen = read(cx, "a table");
    let column = t!("table.column", name = "B").to_string();
    let across = t!("table.row", name = 2).to_string();
    assert_eq!(node(&screen, "RowHeader", &across).selected(), Some(false));
    let head = node(&screen, "ColumnHeader", &column).id();
    act(cx, head, gpui::AccessibleAction::Click);
    let screen = Screen::read(cx);
    assert_eq!(
        node(&screen, "ColumnHeader", &column).selected(),
        Some(true)
    );
    let cells: Vec<_> = screen
        .with_role("Cell")
        .filter(|cell| cell.selected() == Some(true))
        .collect();
    assert_eq!(cells.len(), 4);

    let cell = node(&screen, "Cell", "A2 Stock").id();
    act(cx, cell, gpui::AccessibleAction::Click);
    let screen = Screen::read(cx);
    assert_eq!(
        screen.focused().map(|node| node.id()),
        Some(cell),
        "the arrow keys are there"
    );
    assert_eq!(
        node(&screen, "Button", "A2 Stock").role(),
        "Button",
        "the formula bar"
    );
    node(&screen, "Button", &t!("table.builder_open"));
    press(cx, "right");
    let screen = Screen::read(cx);
    assert_eq!(screen.focused().unwrap().label().trim(), "B2");

    // A field in a cell is called what the cell is.
    press(cx, "f2");
    let screen = read(cx, "writing in a cell");
    assert_eq!(screen.focused().unwrap().label(), "B2");
    drop(screen);
    press(cx, "escape");
    press_drawn(cx, format!("table-formula-text-{}", sheet.step));
    let screen = read(cx, "writing in the formula bar");
    assert_eq!(screen.focused().unwrap().label(), "B2");
}

/// What else only the star, the color and the tip of a cell say.
#[gpui::test]
fn a_cell_says_what_is_wanted_and_what_is_wrong(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    sheet.edit(&[
        TableEdit::Write(vec![(sheet.id("A3"), "=1/0".into())]),
        TableEdit::Set(Part::Cells(vec![sheet.id("B2")]), Change::Required(true)),
    ]);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
    screen::connect(cx);
    let_refresh(cx);
    let screen = read(cx, "a table with a fault");
    let cell = |name: &str| {
        let mut cells = screen.with_role("Cell");
        let found = cells.find(|cell| cell.label().starts_with(name));
        found.unwrap().label().to_owned()
    };
    let fault = cell("A3 ");
    assert!(fault.contains(&*t!("table.fault_zero")), "{fault}");
    let wanted = cell("B2");
    assert!(wanted.contains(&*t!("table.required")), "{wanted}");
    let other = cell("A2");
    assert!(!other.contains(&*t!("table.required")), "{other}");
}

/// The text of a line that is no control.
fn says(screen: &Screen, text: &str) -> bool {
    let mut labels = screen.with_role("Label");
    labels.any(|label| label.value() == text)
}

#[gpui::test]
fn a_step_says_its_tags_and_what_is_to_fill_in(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let who = super::projects::project_actor();
    let root = &sheet.project.root;
    for name in ["Cash", "Tax"] {
        arke_project::save_project_tag(root, &who, None, name, "*", 0).unwrap();
    }
    let tags = vec![(sheet.step.clone(), vec![1, 2])];
    arke_project::set_step_tags(&sheet.list, &tags, None, &who).unwrap();
    sheet.edit(&[TableEdit::Set(
        Part::Cells(vec![sheet.id("B2")]),
        Change::Required(true),
    )]);
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
    screen::connect(cx);
    let_refresh(cx);
    let screen = read(cx, "a step with tags");
    let tags = t!("project.col_tags");
    assert!(says(&screen, &format!("{tags}: Cash, Tax")));
    assert!(says(&screen, &t!("table.cells_left", count = 1)));
}

#[gpui::test]
fn a_complete_step_says_who_completed_it(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    screen::connect(cx);
    let me = super::projects::project_actor();
    let said = |cx: &mut VisualTestContext| {
        let screen = Screen::read(cx);
        let mut labels = screen.with_role("Label");
        labels.any(|label| label.value().starts_with(&format!("{}, ", me.name)))
    };
    assert!(!said(cx));
    screen::click(cx, &format!("{}: S-0", t!("project.yes")));
    press_drawn(cx, format!("done-{}", audit.ask));
    let_refresh(cx);
    wait_for_row(cx, drawn(format!("project-step-stamp-{}", audit.ask)));
    assert!(said(cx));
}

#[gpui::test]
fn the_looks_of_cells_and_the_size_of_a_table_are_read(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
    screen::connect(cx);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, sheet.at("B2").into());
    super::project_library::right_click(cx, sheet.at("B2"));
    press_drawn(cx, "cell-menu-cells-style".into());
    let screen = read(cx, "the looks of cells");
    assert_eq!(node(&screen, "Button", "B2").toggled(), Some("True"));
    assert_eq!(
        node(&screen, "Button", &t!("table.bold")).toggled(),
        Some("False")
    );
    let blue = format!("{}: {}", t!("table.fill"), t!("accent.blue"));
    screen::click(cx, &blue);
    wait_for(cx, "the cell is blue", || {
        sheet.cell("B2").setup.fill.is_some()
    });
    let_refresh(cx);
    let screen = Screen::read(cx);
    assert_eq!(node(&screen, "RadioButton", &blue).toggled(), Some("True"));
    drop(screen);
    press_drawn(cx, "cell-style-close".into());

    press_drawn(cx, "bar-add".into());
    let screen = read(cx, "the menu of the bar");
    let add = t!("project.menu_add").to_string();
    assert_eq!(node(&screen, "Button", &add).expanded(), Some(true));
    drop(screen);
    press_drawn(cx, "bar-add-table".into());
    let size =
        |columns: usize, rows: usize| t!("table.size", columns = columns, rows = rows).to_string();
    let screen = read(cx, "the size of a table");
    node(&screen, "Button", &size(5, 4));
    node(&screen, "Status", &size(3, 3));
    drop(screen);
    press(cx, "right");
    node(&Screen::read(cx), "Status", &size(4, 3));
}

#[gpui::test]
fn what_goes_wrong_is_read_out(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    screen::connect(cx);
    let said = |cx: &mut VisualTestContext| {
        let screen = Screen::read(cx);
        let mut alerts = screen.with_role("Alert");
        alerts.next().map(|node| node.label().to_owned())
    };
    assert_eq!(said(cx), None);
    // A step without an answer can't be completed.
    press_drawn(cx, format!("done-{}", audit.ask));
    assert!(said(cx).is_some_and(|said| !said.is_empty()));
}

#[gpui::test]
fn the_other_windows_of_a_project_have_names_for_everything(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
    screen::connect(cx);
    press_drawn(cx, "bar-author-mode".into());
    let_refresh(cx);
    let menu = |screen: &Screen| screen.with_role("Menu").count();
    super::project_library::right_click(cx, "project-tree-header");
    assert!(menu(&read(cx, "the menu of the columns")) > 0);
    press(cx, "escape");
    super::project_library::right_click(cx, "project-row-Planning.list");
    assert!(menu(&read(cx, "the menu of an item")) > 0);
    press(cx, "escape");

    press_drawn(cx, "bar-codes".into());
    let screen = read(cx, "new codes");
    node(&screen, "Dialog", &t!("project.codes_title"));
    let which = node(&screen, "RadioGroup", &t!("project.codes_title"));
    assert_eq!(which.descendants().len(), 2);
    drop(screen);
    press(cx, "escape");

    press_drawn(cx, sheet.at("B2").into());
    press_drawn(cx, format!("table-fx-{}", sheet.step));
    let screen = read(cx, "the formula builder");
    let builder = node(&screen, "Dialog", &t!("table.builder"));
    let cells = builder.descendants();
    let stock = cells.iter().find(|cell| cell.label() == "A2 Stock");
    let stock = stock.expect("its cells are told apart").id();
    act(cx, stock, gpui::AccessibleAction::Click);
    let screen = Screen::read(cx);
    let formula = screen.focused().unwrap().descendants();
    assert!(
        formula.iter().any(|run| run.value() == "=A2"),
        "it is put in the formula"
    );
}

/// Gives what is clicked a name: a component of Slide has one of its own.
const NAMING: [&str; 6] = [
    "a11y",
    "spoken::",
    "Button::new(",
    "MenuRow::new(",
    "Checkbox::new(",
    ".read_step(",
];

/// Where something is clicked that has its name from elsewhere, with where that is.
const NAMED_ELSEWHERE: [(&str, &str); 18] = [
    ("bar_menu_button", "it is a button of its own"),
    ("builder_list_lines", "`line` names it"),
    ("builder_signs", "`line` names it"),
    ("builder_step_line", "`line` names it"),
    ("builder_tag_lines", "`line` names it"),
    ("builder_way", "`line` names it"),
    ("cell_menu_row", "it is a row of a menu"),
    ("cell_mouse", "`table_cell` names the cell"),
    ("codes_choice", "it is named before its look"),
    ("formula_bar", "it is named if it can be clicked"),
    ("function_line", "`line` names it"),
    ("library_row", "they are buttons, made by `quiet`"),
    (
        "picks",
        "the heads of columns and rows are named by who makes them",
    ),
    ("render_filters", "the shared parts of the search name it"),
    ("render_panel", "the shared parts of the search name it"),
    ("step_control", "what is in it is clicked, and not this"),
    ("step_field", "the field in it has the name"),
    ("tree_row", "`read_tree_row` names it"),
];

/// The lines of the statement that line `at` is part of, without what is in its brackets.
fn statement(lines: &[&str], at: usize) -> String {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let level = indent(lines[at]);
    let filled = |line: &&&str| !line.trim().is_empty();
    let mut out = String::new();
    for line in lines[..at].iter().rev().filter(filled) {
        if indent(line) > level {
            continue;
        }
        out.push_str(line);
        if indent(line) < level || !line.trim_start().starts_with(['.', ')', '}', ']', '/']) {
            break;
        }
    }
    let after = lines[at..].iter().filter(filled);
    for line in after.take_while(|line| indent(line) >= level) {
        if indent(line) == level {
            out.push_str(line);
        }
    }
    out
}

/// What can be clicked on a project's page has a name for a screen reader, given where it is
/// made. A new one without it fails here.
#[test]
fn what_is_clicked_in_a_project_is_named() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut nameless = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (name, path) in rust_sources(&dir) {
        if name != "workspace/project.rs" && !name.starts_with("workspace/project/") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = source.lines().collect();
        let mut function = "";
        for (no, line) in lines.iter().enumerate() {
            if let Some((_, rest)) = line.split_once("fn ")
                && !line.trim_start().starts_with("//")
            {
                function = rest.split(['(', '<']).next().unwrap_or_default();
            }
            if !line.contains(".on_click(") {
                continue;
            }
            let made = statement(&lines, no);
            if NAMING.iter().any(|naming| made.contains(naming)) {
                continue;
            }
            if NAMED_ELSEWHERE.iter().any(|(held, _)| *held == function) {
                seen.insert(function.to_owned());
                continue;
            }
            nameless.push(format!("{name}:{} in {function}", no + 1));
        }
    }
    assert!(
        nameless.is_empty(),
        "give it a name with crate::a11y or project::spoken: {nameless:#?}"
    );
    let gone: Vec<_> = NAMED_ELSEWHERE
        .iter()
        .filter(|(held, _)| !seen.contains(*held))
        .collect();
    assert!(gone.is_empty(), "take these off the list: {gone:#?}");
}

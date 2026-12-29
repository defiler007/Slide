// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project's search box: the options under it, as under a folder's, and what it finds.

use arke_project::{RuleWhen, StepRule};

use super::projects::{
    Opened, drawn, first_step, let_refresh, open_ready_project, planning_list, press_drawn,
    project_actor, ready_project, set_policies, wait_for_row,
};
use super::*;

struct Papers {
    dir: tempfile::TempDir,
    project: arke_project::OpenProject,
    docs: PathBuf,
}

fn papers() -> Papers {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Search");
    set_policies(&project, |policies| policies.hide_skipped = true);
    let docs = arke_project::docs_dir(&project.root);
    std::fs::write(docs.join("ledger.txt"), b"the vault holds cash").unwrap();
    std::fs::write(docs.join("ledger.png"), b"picture").unwrap();
    std::fs::write(docs.join("Fieldwork").join("ledger notes.txt"), b"nothing").unwrap();
    Papers { dir, project, docs }
}

fn open<'a>(cx: &'a mut TestAppContext, papers: &Papers) -> Opened<'a> {
    let opened = open_ready_project(cx, papers.dir.path(), &papers.project);
    opened.3.update(|window, _| window.activate_window());
    opened
}

fn is_drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

fn hits(cx: &mut VisualTestContext) -> usize {
    let_refresh(cx);
    (0..20)
        .take_while(|ix| {
            cx.debug_bounds(drawn(format!("project-hit-{ix}")))
                .is_some()
        })
        .count()
}

/// Ctrl+F opens the same options as in a folder. They go once something is typed, Esc closes them,
/// and Alt+Down brings them back.
#[gpui::test]
fn the_box_opens_the_options_of_a_folder(cx: &mut TestAppContext) {
    let papers = papers();
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    assert!(!is_drawn(cx, "search-panel"));
    cx.simulate_keystrokes("ctrl-f");
    assert!(is_drawn(cx, "search-panel"));
    assert!(is_drawn(cx, "scope-group"));
    let field = cx.debug_bounds("page-search").unwrap();
    let panel = cx.debug_bounds("search-panel").unwrap();
    assert!(panel.top() >= field.bottom(), "under the box");
    cx.simulate_input("ledger");
    assert!(!is_drawn(cx, "search-panel"));
    assert_eq!(hits(cx), 3);
    cx.simulate_keystrokes("alt-down");
    assert!(is_drawn(cx, "search-panel"));
    cx.simulate_keystrokes("escape");
    assert!(!is_drawn(cx, "search-panel"));
    assert_eq!(hits(cx), 3, "the text stays");
    cx.simulate_keystrokes("escape");
    assert_eq!(hits(cx), 0, "Esc in the box empties it");
}

/// The keys go through the panel, and a filter picked there narrows the results.
#[gpui::test]
fn a_type_picked_with_the_keys_narrows_the_results(cx: &mut TestAppContext) {
    let papers = papers();
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("ledger");
    assert_eq!(hits(cx), 3);
    // To the filters, into the first one's menu, to its first choice: checklists.
    cx.simulate_keystrokes("alt-down down enter down enter");
    assert_eq!(hits(cx), 0);
    // Delete takes it away again.
    cx.simulate_keystrokes("delete");
    assert_eq!(hits(cx), 3);
}

#[gpui::test]
fn typed_conditions_find_files_and_checklists(cx: &mut TestAppContext) {
    let papers = papers();
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    for (typed, count) in [
        ("ledger type:image ", 1),
        ("ledger ext:txt ", 2),
        ("content:vault ", 1),
        ("engagement risks", 1),
        ("ext:list engagement risks", 1),
        ("type:image engagement risks", 0),
    ] {
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input(typed);
        assert_eq!(hits(cx), count, "{typed}");
        cx.simulate_keystrokes("escape");
    }
}

/// Ctrl+Shift+F keeps to the selected folder; Ctrl+F goes back to the whole project.
#[gpui::test]
fn a_folder_of_the_project_is_searched_alone(cx: &mut TestAppContext) {
    let papers = papers();
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    press_drawn(cx, "project-row-Fieldwork".into());
    cx.simulate_keystrokes("ctrl-shift-f");
    assert!(is_drawn(cx, "search-panel"));
    cx.simulate_input("ledger");
    assert_eq!(hits(cx), 1);
    cx.simulate_keystrokes("ctrl-f");
    assert_eq!(hits(cx), 3);
}

/// This PC is searched in a tab of its own, with the same text. The project stays open.
#[gpui::test]
fn this_pc_opens_in_a_new_tab(cx: &mut TestAppContext) {
    let papers = papers();
    let (ws, _view, _shell, cx) = open(cx, &papers);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("ledger");
    let_refresh(cx);
    let before = ws.read_with(cx, |ws, _| ws.tab_views().count());
    cx.simulate_keystrokes("ctrl-k");
    let_refresh(cx);
    assert_eq!(ws.read_with(cx, |ws, _| ws.tab_views().count()), before + 1);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    view.read_with(cx, |view, _| {
        assert_eq!(view.scope(), crate::explorer::scope::Scope::Computer);
        assert_eq!(view.query, "ledger");
    });
}

/// The project's tags find what has them; what a rule hides is found only among everything.
#[gpui::test]
fn tags_find_their_items_and_hidden_ones_stay_out(cx: &mut TestAppContext) {
    let papers = papers();
    let me = project_actor();
    let root = &papers.project.root;
    let state = arke_project::save_project_tag(root, &me, None, "Later", "🏷️", 0).unwrap();
    let tag = state.tags.last().unwrap().id;
    arke_project::set_file_tags(root, &papers.docs.join("ledger.txt"), &[tag], None, &me).unwrap();
    let list = planning_list(&papers.project);
    let steps = arke_project::load_checklist(&list).unwrap().groups[0]
        .steps
        .clone();
    arke_project::set_step_tags(&list, &[(steps[1].id.clone(), vec![tag])], None, &me).unwrap();
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("tag:later ");
    assert_eq!(hits(cx), 2, "the file and the step");
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::Incomplete,
        targets: Vec::new(),
        tags: vec![tag],
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_step_rules(&list, &first_step(&list).id, &[], vec![rule], &me).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while hits(cx) > 0 {
        assert!(Instant::now() < deadline, "hidden items are still found");
    }
    press_drawn(cx, "bar-step-visibility".into());
    press_drawn(cx, "steps-all".into());
    assert_eq!(hits(cx), 2);
    wait_for_row(cx, "project-hit-0");
}

/// A step with a table is found by the tags on its cells too.
#[gpui::test]
fn a_tag_on_a_cell_finds_its_step(cx: &mut TestAppContext) {
    let papers = papers();
    let me = project_actor();
    let root = &papers.project.root;
    let state = arke_project::save_project_tag(root, &me, None, "Later", "🏷️", 0).unwrap();
    let tag = state.tags.last().unwrap().id;
    let list = planning_list(&papers.project);
    let id = first_step(&list).id;
    arke_project::set_table(&list, &id, 2, 2, &me).unwrap();
    let cell = first_step(&list).grid(None).unwrap().rows[1].cells[1]
        .id
        .clone();
    let row = cell.row.clone();
    arke_project::set_cell_tags(&list, &id, &[cell], &[tag], None, &me).unwrap();
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("tag:later ");
    assert_eq!(hits(cx), 1);
    // Unless a rule hides that cell.
    let spot = arke_project::Spot {
        step: id,
        row: Some(row),
        column: None,
    };
    let other = arke_project::add_step(&list, None, &me).unwrap();
    let other = other.groups[0].steps.last().unwrap().id.clone();
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::Incomplete,
        targets: Vec::new(),
        tags: Vec::new(),
        cell: None,
        spots: vec![spot],
    };
    arke_project::set_step_rules(&list, &other, &[], vec![rule], &me).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while hits(cx) > 0 {
        assert!(Instant::now() < deadline, "a hidden cell is still found");
    }
}

/// A term without its text asks for nothing: the open checklist stays until there is one.
#[gpui::test]
fn an_unfinished_term_leaves_the_page(cx: &mut TestAppContext) {
    let papers = papers();
    let step = first_step(&planning_list(&papers.project)).id;
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    super::projects::open_planning(cx, &step);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("tag:");
    let_refresh(cx);
    assert!(is_drawn(cx, drawn(format!("project-step-{step}"))));
    assert!(!is_drawn(cx, "project-search-state"));
}

/// Esc ends the search of a folder: the next one is of the whole project.
#[gpui::test]
fn the_next_search_is_of_the_whole_project_again(cx: &mut TestAppContext) {
    let papers = papers();
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    press_drawn(cx, "project-row-Fieldwork".into());
    cx.simulate_keystrokes("ctrl-shift-f");
    cx.simulate_input("ledger");
    assert_eq!(hits(cx), 1);
    cx.simulate_keystrokes("escape");
    press_drawn(cx, "page-search".into());
    cx.simulate_input("ledger");
    assert_eq!(hits(cx), 3);
}

/// A tag given or taken while its results show brings them up to date, whatever is in its name.
#[gpui::test]
fn results_follow_the_tags(cx: &mut TestAppContext) {
    let papers = papers();
    let me = project_actor();
    let root = &papers.project.root;
    let state = arke_project::save_project_tag(root, &me, None, "VAT,2024", "", 0).unwrap();
    let tag = state.tags.last().unwrap().id;
    let file = papers.docs.join("ledger.txt");
    let (_ws, _view, _shell, cx) = open(cx, &papers);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("tag:\"VAT,2024\" ");
    assert_eq!(hits(cx), 0);
    for (tags, count) in [(vec![tag], 1), (Vec::new(), 0)] {
        arke_project::set_file_tags(root, &file, &tags, None, &me).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while hits(cx) != count {
            assert!(Instant::now() < deadline, "still not {count}");
        }
    }
}

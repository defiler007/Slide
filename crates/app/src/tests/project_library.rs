// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Libraries: the box that makes and lists them, their page, publishing and an item's properties.

use std::io::Write as _;

use super::projects::{
    Opened, drawn, open_parent, open_planning, planning_list, press_drawn, project_actor,
    ready_project, wait_for, wait_for_row,
};
use super::*;
use arke_core::RealFs;

/// A window whose libraries folder is `folder`, with the list of libraries open.
pub(super) fn open_design<'a>(cx: &'a mut TestAppContext, folder: &Path) -> Opened<'a> {
    let opened = open_parent(cx, folder, Arc::new(RealFs));
    let folder = folder.display().to_string();
    opened.3.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|settings| settings.project_libraries = folder, cx);
        });
    });
    show_design(&opened.0, opened.3);
    opened
}

pub(super) fn show_design(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update_in(cx, Workspace::open_library_design);
    wait_for_row(cx, "library-close");
}

pub(super) fn library(folder: &Path, name: &str) -> PathBuf {
    arke_project::create_library(folder, name, &project_actor()).unwrap()
}

fn version(root: &Path) -> arke_project::Version {
    let state = arke_project::load_project(root).unwrap().state;
    state.library.unwrap().version
}

pub(super) fn wait_until_gone(cx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.debug_bounds(selector).is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{selector} is still drawn");
}

/// As [`wait_until_gone`], with the project refreshing meanwhile.
pub(super) fn wait_until_gone_refreshing(cx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..500 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        if cx.debug_bounds(selector).is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{selector} is still drawn");
}

pub(super) fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).unwrap().center();
    for down in [true, false] {
        let (button, none) = (gpui::MouseButton::Right, gpui::Modifiers::none());
        if down {
            cx.simulate_mouse_down(at, button, none);
        } else {
            cx.simulate_mouse_up(at, button, none);
        }
    }
    cx.run_until_parked();
}

/// A Word document with nothing but what every one has.
fn write_docx(path: &Path) {
    let mut out = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, text) in [
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"></Types>",
        ),
        (
            "_rels/.rels",
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             </Relationships>",
        ),
        ("word/document.xml", "<document/>"),
    ] {
        out.start_file(name, options).unwrap();
        out.write_all(text.as_bytes()).unwrap();
    }
    out.finish().unwrap();
}

#[gpui::test]
fn a_library_is_made_renamed_copied_and_deleted_from_its_design_box(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (ws, _view, shell, cx) = open_design(cx, dir.path());
    press_drawn(cx, "library-new".into());
    cx.simulate_input("Audit");
    cx.simulate_keystrokes("enter");
    let root = dir.path().join("Audit");
    wait_for_row(cx, "bar-publish");
    assert!(
        arke_project::load_project(&root)
            .unwrap()
            .state
            .library
            .is_some()
    );
    assert!(cx.debug_bounds("library-close").is_none());

    show_design(&ws, cx);
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-duplicate-0".into());
    cx.simulate_keystrokes("enter");
    let copy = dir.path().join("Audit 2");
    wait_for(cx, "the copy", || copy.join("Audit 2.slidelib").is_file());
    let id = |root: &Path| arke_project::load_project(root).unwrap().state.id;
    assert_ne!(id(&root), id(&copy));

    wait_until_gone(cx, "library-close");
    show_design(&ws, cx);
    wait_for_row(cx, "library-row-1");
    press_drawn(cx, "library-rename-1".into());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Tax");
    press_drawn(cx, "library-name-ok".into());
    let tax = dir.path().join("Tax");
    wait_for(cx, "the new name", || tax.join("Tax.slidelib").is_file());

    // It was open, and is again.
    wait_until_gone(cx, "library-close");
    wait_for_row(cx, "bar-publish");
    show_design(&ws, cx);
    wait_for_row(cx, "library-row-1");
    press_drawn(cx, "library-delete-1".into());
    assert!(
        !shell
            .ops
            .lock()
            .iter()
            .any(|op| matches!(op, FileOp::Delete { .. })),
        "asked first"
    );
    press_drawn(cx, "library-delete-yes".into());
    wait_for(cx, "the delete", || {
        shell
            .ops
            .lock()
            .iter()
            .any(|op| matches!(op, FileOp::Delete { paths, .. } if *paths == [tax.clone()]))
    });
}

#[gpui::test]
fn a_library_is_always_edited_and_keeps_no_answers(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let me = project_actor();
    let docs = arke_project::docs_dir(&root);
    let list = arke_project::create_checklist(&root, &docs, "Scope", &me).unwrap();
    arke_project::add_step(&list, None, &me).unwrap();
    let made = arke_project::add_step(&list, None, &me).unwrap();
    let [step, other] = [0, 1].map(|ix| made.groups[0].steps[ix].id.clone());
    let kind = arke_project::AnswerType::YesNo;
    arke_project::update_step(&list, &step, "1", "Any?", kind, &me).unwrap();
    let (_ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "project-row-Scope.list");
    assert!(
        cx.debug_bounds("bar-setup").is_none(),
        "no members or roles"
    );
    open_row(cx, "project-row-Scope.list");
    wait_for_row(cx, drawn(format!("project-step-text-wrap-{step}")));
    assert!(
        cx.debug_bounds("bar-author-mode").is_none(),
        "nothing to switch"
    );
    wait_for_row(cx, "library-trial");
    let before = std::fs::read(&list).unwrap();
    press_drawn(cx, format!("{step}-yes"));
    press_drawn(cx, format!("done-{step}"));
    wait_for(cx, "the tick to be tried out", || {
        let mut held = arke_project::load_checklist(&list).unwrap();
        arke_project::show_trial(&list, &mut held);
        held.step(&step).unwrap().answer.complete
    });
    assert_eq!(std::fs::read(&list).unwrap(), before, "nothing is saved");
    // A change to the checklist itself is saved, and leaves the answers tried out as they are.
    cx.run_until_parked();
    press_drawn(cx, format!("project-step-text-wrap-{other}"));
    cx.simulate_keystrokes("end");
    cx.simulate_input("Any stock?");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "the wording to be saved", || {
        let saved = arke_project::load_checklist(&list).unwrap();
        let answered = saved.step(&step).unwrap().answer.complete;
        saved.step(&other).unwrap().text.contains("Any stock?") && !answered
    });
    super::projects::let_refresh(cx);
    // It is still ticked, so another click takes the tick away.
    press_drawn(cx, format!("done-{step}"));
    wait_for(cx, "the tick to go", || {
        let mut held = arke_project::load_checklist(&list).unwrap();
        arke_project::show_trial(&list, &mut held);
        !held.step(&step).unwrap().answer.complete
    });
    press_drawn(cx, format!("done-{step}"));
    cx.run_until_parked();
    press_drawn(cx, "library-trial-clear".into());
    let mut held = arke_project::load_checklist(&list).unwrap();
    arke_project::show_trial(&list, &mut held);
    assert!(!held.step(&step).unwrap().answer.complete);
}

pub(super) fn open_row(cx: &mut VisualTestContext, selector: &'static str) {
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
}

#[gpui::test]
fn publishing_gives_every_item_its_version(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let docs = arke_project::docs_dir(&root);
    let list = arke_project::create_checklist(&root, &docs, "Scope", &project_actor()).unwrap();
    let letter = docs.join("Letter.docx");
    write_docx(&letter);
    let (_ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "project-row-Letter.docx");
    press_drawn(cx, "bar-publish".into());
    wait_for_row(cx, "library-change-1");
    press_drawn(cx, "library-publish-now".into());
    wait_for(cx, "version 1", || version(&root).to_string() == "1.0.0.0");
    wait_for(cx, "the version in the document", || {
        let file = std::fs::File::open(&letter).unwrap();
        arke_core::office_properties::read(file)
            .and_then(|props| props.library)
            .is_some_and(|mark| mark.version == "1.0.0.0" && mark.name == "Audit")
    });
    let shown =
        crate::workspace::project::preview_markdown(&list, &arke_project::NumberStyle::default())
            .unwrap();
    assert!(shown.contains("Audit · Version 1.0.0.0"), "{shown}");

    // Its properties say so too, and Escape closes them.
    cx.run_until_parked();
    wait_for_row(cx, "project-row-Scope.list");
    right_click(cx, "project-row-Scope.list");
    press_drawn(cx, "project-menu-properties".into());
    wait_for_row(cx, "item-version");
    wait_for_row(cx, "item-guid");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("item-version").is_none());

    assert!(
        cx.debug_bounds("bar-library-origin").is_none(),
        "the library itself"
    );
    // With nothing changed there is nothing to publish.
    press_drawn(cx, "bar-publish".into());
    wait_for_row(cx, "library-box-close");
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-publish-now").is_none());
    assert_eq!(version(&root).to_string(), "1.0.0.0");
}

#[gpui::test]
fn the_version_to_publish_can_be_typed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let docs = arke_project::docs_dir(&root);
    let made = arke_project::create_checklist(&root, &docs, "Scope", &project_actor()).unwrap();
    let step = arke_project::add_step(&made, None, &project_actor()).unwrap();
    let step = step.groups[0].steps[0].id.clone();
    let (_ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "bar-publish");
    let typed = |cx: &mut VisualTestContext, text: &str| {
        press_drawn(cx, "bar-publish".into());
        wait_for_row(cx, "library-change-0");
        press_drawn(cx, "library-version-field".into());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(text);
        press_drawn(cx, "library-publish-now".into());
    };
    for wrong in ["one", "0.0.0.0"] {
        typed(cx, wrong);
        cx.run_until_parked();
        assert!(cx.debug_bounds("library-publish-now").is_some(), "{wrong}");
        assert!(!version(&root).is_published());
        press_drawn(cx, "library-box-close".into());
    }
    typed(cx, "2.1");
    wait_for(cx, "version 2.1", || {
        version(&root).to_string() == "2.1.0.0"
    });
    // Each step says which version it is.
    cx.run_until_parked();
    wait_for_row(cx, "project-row-Scope.list");
    open_row(cx, "project-row-Scope.list");
    wait_for_row(cx, drawn(format!("project-part-version-{step}")));
}

#[gpui::test]
fn details_of_a_library_are_kept(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let (_ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "bar-library-info");
    press_drawn(cx, "bar-library-info".into());
    wait_for_row(cx, "library-id");
    // The first field is the description.
    cx.simulate_input("For small clients");
    press_drawn(cx, "library-info-save".into());
    wait_for(cx, "the description", || {
        let state = arke_project::load_project(&root).unwrap().state;
        state.library.unwrap().description == "For small clients"
    });
}

/// Long texts are seen whole in their fields, with nothing over what comes under them, however
/// large the page and the window are.
#[gpui::test]
fn no_detail_of_a_library_is_cut_off(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let me = project_actor();
    let long = "Rules only hide. Answer and complete each optimizer question so hide rules take \
                effect. Core work and areas that always apply stay visible. This library is a \
                working paper aid; it does not replace professional judgement or the text of the \
                standards.";
    let info = arke_project::LibraryInfo {
        description: long.into(),
        author: "Ippo".into(),
        framework: "ISA, IFRS, ISQM 1, IESBA Code".into(),
        notes: long.into(),
        ..Default::default()
    };
    arke_project::save_library_info(&root, info, &me).unwrap();
    let (_ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "bar-library-info");
    let fields = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let one = |cx: &mut VisualTestContext, name: String| cx.debug_bounds(drawn(name)).unwrap();
        (0..9)
            .map(|ix| {
                let all = one(cx, format!("library-field-{ix}"));
                (all, one(cx, format!("library-field-box-{ix}")))
            })
            .collect::<Vec<_>>()
    };
    let check = |cx: &mut VisualTestContext, what: &str| {
        let fields = fields(cx);
        let line = fields[1].1.size.height;
        for ix in [0, 8] {
            let height = fields[ix].1.size.height;
            assert!(height > line * 1.5, "{what}: field {ix} is {height} high");
        }
        for (ix, (all, own)) in fields.iter().enumerate() {
            assert!(own.bottom() <= all.bottom() + gpui::px(1.), "{what}: {ix}");
            for (other, (next, _)) in fields.iter().enumerate().skip(ix + 1) {
                let apart = next.top() >= all.bottom() || next.left() >= all.right();
                assert!(apart, "{what}: field {other} is over field {ix}");
            }
        }
        fields
    };
    for height in [1400., 900., 500.] {
        cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(height)));
        press_drawn(cx, "bar-library-info".into());
        wait_for_row(cx, "library-id");
        let fields = check(cx, &format!("page {height} high"));
        assert_eq!(fields[1].0.top(), fields[2].0.top(), "two in a row");
        let card = cx.debug_bounds("library-info").unwrap();
        let save = cx.debug_bounds("library-info-save").unwrap();
        assert!(save.bottom() <= card.bottom(), "Save stays in sight");
        press_drawn(cx, "library-box-close".into());
        wait_until_gone(cx, "library-info");
    }
    // Typing more makes the field and the window higher.
    let page = gpui::size(gpui::px(1400.), gpui::px(1400.));
    cx.simulate_resize(page);
    press_drawn(cx, "bar-library-info".into());
    wait_for_row(cx, "library-id");
    let before = check(cx, "before typing");
    press_drawn(cx, "library-field-box-8".into());
    cx.simulate_input(long);
    let after = check(cx, "after typing");
    assert!(after[8].1.size.height > before[8].1.size.height);
    let body = cx.debug_bounds("library-info-body").unwrap();
    assert!(
        after[8].1.bottom() <= body.bottom(),
        "what is typed is seen"
    );
    press_drawn(cx, "library-box-close".into());
    wait_until_gone(cx, "library-info");
    // Made as narrow as it can be, everything still fits, one under the other.
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(900.)));
    press_drawn(cx, "bar-library-info".into());
    wait_for_row(cx, "library-id");
    let wide = cx.debug_bounds("library-info").unwrap();
    let from = cx.debug_bounds("library-info-resize-right").unwrap();
    let (from, held) = (from.center(), Some(gpui::MouseButton::Left));
    let to = from - gpui::point(gpui::px(900.), gpui::px(0.));
    cx.simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, held, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    let fields = check(cx, "narrow");
    let narrow = cx.debug_bounds("library-info").unwrap();
    assert!(narrow.size.width < wide.size.width);
    assert!(fields[2].0.top() > fields[1].0.top());
    // The next time it opens as it was left.
    press_drawn(cx, "library-box-close".into());
    wait_until_gone(cx, "library-info");
    press_drawn(cx, "bar-library-info".into());
    wait_for_row(cx, "library-id");
    cx.run_until_parked();
    let again = cx.debug_bounds("library-info").unwrap();
    assert_eq!(again.size.width, narrow.size.width);
}

#[gpui::test]
fn a_project_is_no_library(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Client");
    let list = planning_list(&project);
    let step = super::projects::first_step(&list);
    let (_ws, _view, _shell, cx) = super::projects::open_ready_project(cx, dir.path(), &project);
    assert!(cx.debug_bounds("bar-publish").is_none());
    open_planning(cx, &step.id);
    assert!(cx.debug_bounds("library-trial").is_none());
    assert!(cx.debug_bounds("bar-author-mode").is_some());
}

#[gpui::test]
fn answers_in_a_library_try_out_its_rules(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let me = project_actor();
    let docs = arke_project::docs_dir(&root);
    let list = arke_project::create_checklist(&root, &docs, "Scope", &me).unwrap();
    arke_project::add_step(&list, None, &me).unwrap();
    let made = arke_project::add_step(&list, None, &me).unwrap();
    let [ask, stock] = [0, 1].map(|ix| made.groups[0].steps[ix].id.clone());
    let kind = arke_project::AnswerType::YesNo;
    arke_project::update_step(&list, &ask, "1", "Stock?", kind, &me).unwrap();
    let rule = arke_project::StepRule {
        id: "rule".into(),
        when: arke_project::RuleWhen::No,
        targets: vec![stock.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_step_rules(&list, &ask, &[], vec![rule], &me).unwrap();
    let opened = arke_project::load_project(&root).unwrap();
    super::projects::set_policies(&opened, |policies| policies.hide_skipped = true);
    let (_ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "project-row-Scope.list");
    open_row(cx, "project-row-Scope.list");
    let hidden = drawn(format!("project-step-{stock}"));
    wait_for_row(cx, hidden);
    press_drawn(cx, format!("{ask}-no"));
    press_drawn(cx, format!("done-{ask}"));
    wait_until_gone(cx, hidden);
    let saved = arke_project::load_checklist(&list).unwrap();
    let answer = &saved.groups[0].steps[0].answer;
    assert_eq!((&answer.value, answer.complete), (&None, false));
}

#[gpui::test]
fn a_name_that_is_taken_leaves_the_library_open(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    library(dir.path(), "Audit");
    library(dir.path(), "Tax");
    let (ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-1");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "bar-publish");
    show_design(&ws, cx);
    wait_for_row(cx, "library-row-1");
    press_drawn(cx, "library-rename-0".into());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Tax");
    press_drawn(cx, "library-name-ok".into());
    wait_for_row(cx, "library-error");
    press_drawn(cx, "library-close".into());
    assert!(cx.debug_bounds("bar-publish").is_some(), "its tab stays");
}

#[gpui::test]
fn alt_enter_shows_an_items_properties(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Client");
    let (_ws, _view, _shell, cx) = super::projects::open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "project-row-Planning".into());
    cx.simulate_keystrokes("alt-enter");
    wait_for_row(cx, "item-place");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("item-place").is_none());
}

#[gpui::test]
fn what_is_tried_out_goes_along_when_the_tab_moves_to_another_window(cx: &mut TestAppContext) {
    use super::kit::open_tabs;
    use super::tab_drag::{release_at, start_tab_drag, workspaces};
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let me = project_actor();
    let docs = arke_project::docs_dir(&root);
    let list = arke_project::create_checklist(&root, &docs, "Scope", &me).unwrap();
    let made = arke_project::add_step(&list, None, &me).unwrap();
    let step = made.groups[0].steps[0].id.clone();
    let kind = arke_project::AnswerType::YesNo;
    arke_project::update_step(&list, &step, "1", "Any?", kind, &me).unwrap();
    let (ws, _view, _shell, cx) = open_design(cx, dir.path());
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "project-row-Scope.list");
    let tried = || {
        let mut shown = arke_project::load_checklist(&list).unwrap();
        arke_project::show_trial(&list, &mut shown);
        shown.groups[0].steps[0].answer.complete
    };
    open_row(cx, "project-row-Scope.list");
    wait_for_row(cx, drawn(format!("project-step-{step}")));
    press_drawn(cx, format!("{step}-yes"));
    press_drawn(cx, format!("done-{step}"));
    for _ in 0..200 {
        cx.run_until_parked();
        if tried() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(tried());
    open_tabs(&ws, cx, &[&dir.path().display().to_string()]);
    start_tab_drag(cx, "tab-0");
    release_at(
        cx,
        gpui::point(gpui::px(-40.), gpui::px(300.)),
        gpui::Modifiers::none(),
    );
    assert_eq!(workspaces(cx).len(), 2);
    cx.run_until_parked();
    assert!(tried());
}

#[gpui::test]
fn a_library_that_was_not_deleted_after_all_opens_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    library(dir.path(), "Audit");
    let (ws, _view, shell, cx) = open_design(cx, dir.path());
    // As when the question Windows asks is answered with no.
    *shell.on_op.lock() = None;
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-open-0".into());
    wait_for_row(cx, "bar-publish");
    show_design(&ws, cx);
    wait_for_row(cx, "library-row-0");
    press_drawn(cx, "library-delete-0".into());
    press_drawn(cx, "library-delete-yes".into());
    wait_until_gone(cx, "library-delete-yes");
    press_drawn(cx, "library-close".into());
    wait_for_row(cx, "bar-publish");
}

/// A library from before libraries had a file type: it opens by its old file, and gets the new one.
#[gpui::test]
fn an_older_library_opens_and_gets_its_own_file_type(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = library(dir.path(), "Audit");
    let (old, new) = (root.join("Audit.slide"), root.join("Audit.slidelib"));
    std::fs::rename(&new, &old).unwrap();
    let (ws, _view, _shell, cx) = open_design(cx, dir.path());
    press_drawn(cx, "library-close".into());
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, old.clone(), window, cx);
    });
    wait_for_row(cx, "bar-library-info");
    assert!(new.is_file() && !old.exists());

    // By either name it is the same library, in the tab it has.
    for path in [&new, &old] {
        ws.update_in(cx, |ws, window, cx| {
            ws.open_project_tab(0, path.clone(), window, cx);
        });
        wait_for_row(cx, "bar-library-info");
    }
    let tabs = ws.read_with(cx, |ws, cx| ws.session_snapshot(cx).tabs);
    let shown: Vec<_> = tabs.into_iter().filter_map(|tab| tab.project).collect();
    assert_eq!(shown, [new]);
}

#[gpui::test]
fn libraries_that_cannot_be_reached_are_not_called_none(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let away = dir.path().join("Away");
    let (ws, _view, _shell, cx) = open_design(cx, dir.path());
    press_drawn(cx, "library-close".into());
    cx.update(|_, cx| {
        let folder = away.display().to_string();
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|settings| settings.project_libraries = folder, cx);
        });
    });
    // The box with all libraries says so.
    show_design(&ws, cx);
    wait_for_row(cx, "library-error");
    press_drawn(cx, "library-close".into());
    cx.run_until_parked();
    assert!(cx.debug_bounds("library-error").is_none());

    // A new project too, until they are back.
    ws.update_in(cx, Workspace::ask_new_project);
    wait_for_row(cx, "library-error");
    library(&away, "Audit");
    ws.update_in(cx, Workspace::ask_new_project);
    wait_for_row(cx, "project-lib-Audit");
    assert!(cx.debug_bounds("library-error").is_none());
}

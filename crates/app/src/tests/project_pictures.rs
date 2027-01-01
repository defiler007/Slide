// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How the dialogs and menus of a project look: each is compared with its pictures, light and dark
//! in a usual and in a small window, and looked over in every language. [`super::pictures`] says
//! how the pictures are drawn anew.

use arke_project::{RuleWhen, StepRule};

use super::kit::{bounds, change, settle};
use super::pictures::Eye;
use super::project_import::{opened, shelf};
use super::project_library::{library, open_design, right_click};
use super::project_numbers::{answer_in_text, choose, set_up};
use super::project_password::type_in;
use super::project_rules::{audit, open_rules};
use super::project_tables::Sheet;
use super::project_update::{publish, say, world};
use super::projects::{
    let_refresh, open_planning, open_ready_project, planning_list, press_drawn, project_actor,
    ready_project, wait_for_row, wheel,
};
use super::*;
use crate::settings::ThemeMode;

/// A usual window, and one as small as it goes.
const WINDOWS: [(&str, f32, f32); 2] = [("", 1200., 900.), ("-small", 500., 480.)];

/// Compares what is drawn as `card` with its pictures, and looks it over in every language.
/// Everything that is wrong is told at once.
fn look(eye: &Eye, cx: &mut VisualTestContext, name: &str, card: &str) {
    look_at(eye, cx, name, card, |_| {});
}

/// [`look`] for a menu, which closes when the window gets another size: `open` opens it again.
fn look_at(
    eye: &Eye,
    cx: &mut VisualTestContext,
    name: &str,
    card: &str,
    open: impl Fn(&mut VisualTestContext),
) {
    let mut wrong = Vec::new();
    cx.simulate_scale_factor_change(1.);
    for (window, wide, high) in WINDOWS {
        cx.simulate_resize(gpui::size(gpui::px(wide), gpui::px(high)));
        settle(cx);
        if !super::kit::drawn(cx, card) {
            open(cx);
        }
        for (theme, mode) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
            change(cx, |settings| settings.theme = mode);
            // The mouse may have just left what is behind it.
            cx.update(|window, _| window.refresh());
            settle(cx);
            let name = format!("{name}{window}-{theme}");
            let at = eye.find(cx, &name, card);
            wrong.extend(eye.compare(cx, &name, at).err());
        }
        for lang in arke_lang::codes() {
            rust_i18n::set_locale(lang);
            settle(cx);
            let at = eye.find(cx, name, card);
            let faults = eye.faults(cx, at).into_iter();
            wrong.extend(faults.map(|fault| format!("{name}{window} in {lang}: {fault}")));
        }
        rust_i18n::set_locale("en");
    }
    // As it was found.
    let (_, wide, high) = WINDOWS[0];
    cx.simulate_resize(gpui::size(gpui::px(wide), gpui::px(high)));
    settle(cx);
    if !super::kit::drawn(cx, card) {
        open(cx);
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// Two tags, and a table with both on a cell.
fn tagged() -> (Sheet, u64) {
    let sheet = Sheet::new();
    let me = project_actor();
    let mut tags = Vec::new();
    for (name, emoji) in [("Cash", "💰"), ("Tax", "")] {
        let root = &sheet.project.root;
        let state =
            arke_project::save_project_tag(root, &me, None, name, emoji, 0x00_78D4).unwrap();
        tags.push(state.tags.last().unwrap().id);
    }
    let cells = [sheet.id("B2")];
    arke_project::set_cell_tags(&sheet.list, &sheet.step, &cells, &tags, None, &me).unwrap();
    (sheet, tags[0])
}

/// A cell of the table, once the page is scrolled to it: it is below the edge of a small window.
fn in_sight(cx: &mut VisualTestContext, sheet: &Sheet) -> &'static str {
    // The second column is beyond the side of it, too.
    let small = cx.update(|window, _| window.viewport_size().width) < gpui::px(600.);
    let cell = sheet.at(if small { "A3" } else { "B2" });
    for _ in 0..20 {
        let at = bounds(cx, cell).center();
        if at.y < gpui::px(360.) {
            break;
        }
        wheel(cx, gpui::point(at.x, gpui::px(300.)), -20.);
        settle(cx);
    }
    cell
}

#[gpui::test]
fn the_tags_window_and_its_pages(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let (sheet, tag) = tagged();
        let (_ws, _view, _shell, cx) = sheet.open(cx);
        press_drawn(cx, "bar-author-mode".into());
        let open = |cx: &mut VisualTestContext| {
            let cell = in_sight(cx, &sheet);
            right_click(cx, cell);
        };
        open(cx);
        look_at(eye, cx, "cell-menu", "project-cell-menu", open);
        press_drawn(cx, "cell-menu-tags".into());
        look(eye, cx, "tags", "project-tag-dialog");
        press_drawn(cx, format!("tag-delete-{tag}"));
        look(eye, cx, "tag-delete", "tag-delete-page");
    });
}

#[gpui::test]
fn picking_an_emoji_and_a_color_of_a_tag(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let (sheet, _) = tagged();
        let (_ws, _view, _shell, cx) = sheet.open(cx);
        press_drawn(cx, "bar-author-mode".into());
        right_click(cx, sheet.at("B2"));
        press_drawn(cx, "cell-menu-tags".into());
        press_drawn(cx, "tag-more".into());
        look(eye, cx, "tag-emojis", "project-tag-gallery-card");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        press_drawn(cx, "tag-custom".into());
        look(eye, cx, "tag-color", "project-tag-color-card");
    });
}

#[gpui::test]
fn making_a_project(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        // Over a project: a folder would show where this test is.
        let project = ready_project(dir.path(), "Held");
        let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.dispatch_action(crate::workspace::NewSlideProject);
        wait_for_row(cx, "project-create");
        // Not the folder this test is in, whose name is another each time.
        ws.update(cx, |ws, cx| {
            ws.set_project_folder_for_test("C:\\Audits", cx);
        });
        look(eye, cx, "project-new", "project-ask-card");
    });
}

#[gpui::test]
fn deleting_a_folder(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        // What a rule hides in the folder is told of before it goes with it.
        let audit = audit();
        let (root, me) = (&audit.project.root, project_actor());
        let papers = arke_project::docs_dir(root).join("Papers");
        arke_project::set_file_tags(root, &papers, &[], None, &me).unwrap();
        let count = papers.join("count.txt");
        arke_project::set_file_tags(root, &count, &[audit.stock], None, &me).unwrap();
        audit.rule(RuleWhen::Incomplete, &[], &[audit.stock]);
        let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
        cx.update(|window, _| window.activate_window());
        wait_for_row(cx, "project-row-Papers");
        press_drawn(cx, "project-row-Papers".into());
        cx.simulate_keystrokes("delete");
        let_refresh(cx);
        look(eye, cx, "delete", "project-confirm-delete-card");
    });
}

#[gpui::test]
fn archiving_and_protecting_a_project(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Client");
        let step = super::projects::first_step(&planning_list(&project)).id;
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        press_drawn(cx, "bar-setup".into());
        press_drawn(cx, "setup-tab-access".into());
        press_drawn(cx, "project-archive".into());
        look(eye, cx, "archive", "project-confirm-archive-card");
        press_drawn(cx, "project-archive-no".into());
        press_drawn(cx, "setup-password".into());
        type_in(cx, "password-new", "Hope");
        type_in(cx, "password-again", "hope");
        press_drawn(cx, "password-save".into());
        wait_for_row(cx, "library-error");
        look(eye, cx, "password-set", "password-settings-card");
        type_in(cx, "password-again", "Hope");
        cx.simulate_keystrokes("enter");
        super::project_library::wait_until_gone(cx, "password-settings");
        press_drawn(cx, "project-setup-close".into());
        open_planning(cx, &step);
        press_drawn(cx, "bar-author-mode".into());
        wait_for_row(cx, "password-ask");
        look(eye, cx, "password-ask", "password-box-card");
    });
}

#[gpui::test]
fn rules_of_a_step(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let audit = audit();
        // The step about cash hides, by its tag, all about stock; the question has that tag.
        let me = project_actor();
        let cash = &audit.cash_steps[0];
        let rule = StepRule {
            id: String::new(),
            when: RuleWhen::Yes,
            targets: Vec::new(),
            tags: vec![audit.stock],
            cell: None,
            spots: Vec::new(),
        };
        arke_project::set_step_rules(&audit.list, cash, &[], vec![rule], &me).unwrap();
        let tagged = [(audit.ask.clone(), vec![audit.stock])];
        arke_project::set_step_tags(&audit.list, &tagged, None, &me).unwrap();
        audit.rule(RuleWhen::No, &[cash], &[]);
        let cx = audit.open(cx);
        press_drawn(cx, "bar-author-mode".into());
        wait_for_row(cx, "bar-rule-circles");
        press_drawn(cx, "bar-rule-circles".into());
        look(eye, cx, "rule-circles", "rule-circles");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        open_rules(cx, &audit.ask);
        look(eye, cx, "rules", "project-rule-edit");
        press_drawn(cx, "rule-change-0".into());
        look(eye, cx, "rule-changed", "project-rule-edit");
    });
}

#[gpui::test]
fn libraries_and_publishing(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let root = library(dir.path(), "Audit");
        // The same number each time.
        let id = arke_project::load_project(&root).unwrap().file.id;
        let state = root
            .join(arke_project::DATA_DIR)
            .join(arke_project::PROJECT_STATE);
        for file in [root.join("Audit.slidelib"), state] {
            let text = std::fs::read_to_string(&file).unwrap();
            let text = text.replace(&id, "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d");
            std::fs::write(&file, text).unwrap();
        }
        let docs = arke_project::docs_dir(&root);
        arke_project::create_checklist(&root, &docs, "Scope", &project_actor()).unwrap();
        let (ws, _view, _shell, cx) = open_design(cx, dir.path());
        wait_for_row(cx, "library-row-0");
        // Not the folder this test is in, whose name is another each time.
        ws.update(cx, |ws, _| {
            ws.set_library_folder_for_test("C:\\Libraries".into());
        });
        look(eye, cx, "libraries", "library-design-card");
        press_drawn(cx, "library-open-0".into());
        wait_for_row(cx, "bar-publish");
        press_drawn(cx, "bar-publish".into());
        wait_for_row(cx, "library-publish-now");
        look(eye, cx, "publish", "library-publish-card");
        cx.simulate_keystrokes("escape");
        press_drawn(cx, "bar-library-info".into());
        wait_for_row(cx, "library-id");
        look(eye, cx, "library-details", "library-info");
    });
}

#[gpui::test]
fn what_is_new_in_a_library(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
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
        look(eye, cx, "updates", "library-updates-card");
    });
}

#[gpui::test]
fn importing_from_a_library(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let shelf = shelf(dir.path());
        let (_ws, _view, _shell, cx) = opened(cx, dir.path(), &shelf);
        press_drawn(cx, "bar-new".into());
        press_drawn(cx, "bar-import-library".into());
        wait_for_row(cx, "import-lib-0");
        press_drawn(cx, "import-lib-0".into());
        wait_for_row(cx, "import-row-2");
        press_drawn(cx, "import-open-1".into());
        wait_for_row(cx, "import-row-5");
        press_drawn(cx, "import-row-3".into());
        look(eye, cx, "import", "library-import-card");
    });
}

#[gpui::test]
fn tables_and_codes(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let sheet = Sheet::new();
        let (_ws, _view, _shell, cx) = sheet.open(cx);
        press_drawn(cx, "bar-author-mode".into());
        press_drawn(cx, "bar-codes".into());
        wait_for_row(cx, "step-codes");
        look(eye, cx, "codes", "step-codes-card");
        cx.simulate_keystrokes("escape");
        let add = |cx: &mut VisualTestContext| press_drawn(cx, "bar-add".into());
        add(cx);
        look_at(eye, cx, "add-menu", "project-bar-menu", add);
        press_drawn(cx, "bar-add-table".into());
        wait_for_row(cx, "project-table-size");
        look_at(eye, cx, "table-size", "project-table-size", |cx| {
            add(cx);
            press_drawn(cx, "bar-add-table".into());
        });
        cx.simulate_keystrokes("escape");
        press_drawn(cx, sheet.at("B2").into());
        press_drawn(cx, format!("table-fx-{}", sheet.step));
        look(eye, cx, "formula", "formula-builder");
        cx.simulate_keystrokes("escape");
        let style = |cx: &mut VisualTestContext| {
            let cell = in_sight(cx, &sheet);
            right_click(cx, cell);
            press_drawn(cx, "cell-menu-cells-style".into());
            wait_for_row(cx, "project-cell-styles");
        };
        style(cx);
        look_at(eye, cx, "cell-style", "project-cell-styles", style);
        press_drawn(cx, "cell-style-close".into());
        let kinds = |cx: &mut VisualTestContext| {
            press_drawn(cx, format!("step-type-{}", sheet.step));
        };
        kinds(cx);
        look_at(eye, cx, "step-type", "project-step-type-menu", kinds);
        let convert = |cx: &mut VisualTestContext| {
            if !super::kit::drawn(cx, "step-type-yesno") {
                kinds(cx);
            }
            press_drawn(cx, "step-type-yesno".into());
            wait_for_row(cx, "project-table-convert");
        };
        convert(cx);
        look_at(eye, cx, "table-convert", "project-table-convert", convert);
    });
}

#[gpui::test]
fn new_and_the_menus_of_the_tree(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Client");
        let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.update(|window, _| window.activate_window());
        shell
            .reports
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let new = |cx: &mut VisualTestContext| {
            press_drawn(cx, "bar-new".into());
            assert!(cx.debug_bounds("bar-new-report").is_some());
        };
        new(cx);
        look_at(eye, cx, "new-menu", "project-bar-menu", new);
        cx.simulate_keystrokes("escape");
        let tree = |cx: &mut VisualTestContext| {
            right_click(cx, "project-row-Planning");
            assert!(cx.debug_bounds("project-menu-report").is_some());
        };
        tree(cx);
        look_at(eye, cx, "tree-menu", "project-tree-menu", tree);
        cx.simulate_keystrokes("escape");
        let sign = |cx: &mut VisualTestContext| {
            right_click(cx, "project-row-Planning.list");
            wait_for_row(cx, "project-menu-sign");
            let sign = bounds(cx, "project-menu-sign").center();
            cx.simulate_mouse_move(sign, None, gpui::Modifiers::none());
            wait_for_row(cx, "project-menu-sign-preparer");
        };
        sign(cx);
        look_at(eye, cx, "sign-menu", "project-sign-submenu", sign);
    });
}

#[gpui::test]
fn how_a_project_writes_numbers(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let sheet = Sheet::new();
        answer_in_text(&sheet);
        let (_ws, _view, _shell, cx) = sheet.open(cx);
        set_up(cx);
        let mut wrong = Vec::new();
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(900.)));
        settle(cx);
        for (theme, mode) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
            change(cx, |settings| settings.theme = mode);
            settle(cx);
            let name = format!("number-format-{theme}");
            let at = eye.find(cx, &name, "setup-number-format");
            wrong.extend(eye.compare(cx, &name, at).err());
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
        choose(cx, "1.234,50");
        press_drawn(cx, "project-setup-save".into());
        look(eye, cx, "number-format-ask", "setup-numbers-card");
    });
}

/// A second version of a checklist, compared with the first.
#[gpui::test]
fn two_versions_of_a_checklist(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Client");
        let list = planning_list(&project);
        let steps = arke_project::load_checklist(&list).unwrap().groups[0]
            .steps
            .clone();
        let answer = |at: usize, value: &str, comment: &str| arke_project::StepPatch {
            step_id: steps[at].id.clone(),
            expected_revision: steps[at].answer.revision,
            value: Some(arke_project::AnswerValue::Choice(value.into())),
            comment: comment.into(),
            complete: false,
        };
        let copy = list.with_file_name("Planning-DESKTOP-AB12CDE.list");
        std::fs::copy(&list, &copy).unwrap();
        let theirs = [
            answer(0, "no", "Not received before the year end."),
            answer(1, "yes", ""),
        ];
        // Slide itself does not change a second version.
        let apart = dir.path().join("apart.list");
        std::fs::copy(&list, &apart).unwrap();
        arke_project::save_answers(&list, &[answer(0, "yes", "")], &project_actor()).unwrap();
        let mut other = arke_project::load_checklist(&apart).unwrap();
        for (step, patch) in other.groups[0].steps.iter_mut().zip(theirs) {
            step.answer.value = patch.value;
            step.answer.comment = patch.comment;
        }
        std::fs::write(&copy, serde_json::to_vec(&other).unwrap()).unwrap();
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        open_planning(cx, &steps[0].id);
        wait_for_row(cx, "project-versions");
        press_drawn(cx, "project-versions-compare".into());
        wait_for_row(cx, "project-differences");
        // It is a part of the page, not a card over it.
        cx.simulate_scale_factor_change(1.);
        for (theme, mode) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
            change(cx, |settings| settings.theme = mode);
            settle(cx);
            let name = format!("versions-{theme}");
            let at = eye.find(cx, &name, "project-versions");
            eye.compare(cx, &name, at).unwrap();
        }
    });
}

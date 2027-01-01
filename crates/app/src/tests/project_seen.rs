// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a project draws can be seen on what is behind it, as measured in its picture.

use super::kit::{bounds, change, settle};
use super::pictures::{Eye, What};
use super::project_key_windows::go;
use super::project_library::right_click;
use super::project_tables::Sheet;
use super::projects::{
    first_step, let_refresh, open_planning, open_ready_project, planning_list, press_drawn,
    project_actor, ready_project, wait_for_row,
};
use super::*;
use crate::settings::{DarkShade, ThemeMode};
use crate::theme;

/// The contrast of two colors, as WCAG has it.
fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let light = |color: [f32; 3]| {
        let [red, green, blue] = color.map(|part| {
            if part <= 0.040_45 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[gpui::test]
fn the_sign_of_a_file_changed_after_signing_is_seen_on_any_theme(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Changed");
        let file = arke_project::docs_dir(&project.root).join("signed.txt");
        std::fs::write(&file, b"signed").unwrap();
        arke_project::set_sign_mark(&project.root, &file, &project_actor(), "preparer", true)
            .unwrap();
        std::fs::write(&file, b"changed since").unwrap();
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.simulate_scale_factor_change(1.);
        wait_for_row(cx, "project-row-signed.txt");
        let_refresh(cx);
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            change(cx, |settings| settings.theme = mode);
            settle(cx);
            let inks = eye.inks(cx);
            let mut signs = inks
                .iter()
                .filter(|ink| matches!(ink.what, What::Letter('!')));
            let sign = signs.next().expect("the sign is drawn");
            let ratio = contrast(sign.color, sign.behind);
            assert!(ratio >= 4.5, "{mode:?}: {ratio:.2}");
        }
    });
}

/// The names in the window for the looks of cells, and the first choice beside each.
#[gpui::test]
fn large_text_does_not_run_under_the_choices_of_looks(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let sheet = Sheet::new();
        let (_ws, _view, _shell, cx) = sheet.open(cx);
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(1000.)));
        press_drawn(cx, "bar-author-mode".into());
        press_drawn(cx, sheet.at("B2").into());
        right_click(cx, sheet.at("B2"));
        press_drawn(cx, "cell-menu-cells-style".into());
        theme::set_text_size(Some(200));
        cx.update(|window, _| window.refresh());
        settle(cx);
        let card = bounds(cx, "project-cell-styles");
        let edge = f32::from(bounds(cx, "cell-style-for-cells").left());
        let inks = eye.inks(cx);
        theme::set_text_size(None);
        let (top, bottom) = (f32::from(card.top()), f32::from(card.bottom()));
        // What is on the page behind it is on another color.
        let card = theme::overlay();
        let card = [card.r, card.g, card.b];
        let is_on_card = |behind: [f32; 3]| {
            let mut parts = behind.into_iter().zip(card);
            parts.all(|(behind, card)| (behind - card).abs() < 0.002)
        };
        let under: Vec<_> = inks
            .iter()
            .filter(|ink| {
                let is_here =
                    is_on_card(ink.behind) && ink.whole.top > top && ink.whole.bottom < bottom;
                is_here && ink.whole.left < edge && ink.whole.right > edge
            })
            .collect();
        assert!(
            under.is_empty(),
            "a name goes on under the choices: {under:?}"
        );
    });
}

/// Looks at the letters and icons for which `is_one` is true in each theme, with the file selected
/// and not: each has at least the contrast `least`.
fn is_seen_in_the_tree(
    eye: &Eye,
    cx: &mut VisualTestContext,
    (wanted, least): (usize, f32),
    is_one: impl Fn(&What) -> bool,
) {
    for (mode, style) in [
        (ThemeMode::Light, DarkShade::Black),
        (ThemeMode::Dark, DarkShade::Black),
        (ThemeMode::Dark, DarkShade::Gray),
        (ThemeMode::Dark, DarkShade::Pure),
    ] {
        change(cx, |settings| {
            settings.theme = mode;
            settings.dark_shade = style;
        });
        settle(cx);
        let row = bounds(cx, "project-row-marked.txt");
        let (top, bottom) = (f32::from(row.top()), f32::from(row.bottom()));
        let found: Vec<_> = eye
            .inks(cx)
            .into_iter()
            .filter(|ink| is_one(&ink.what) && ink.whole.top >= top && ink.whole.bottom <= bottom)
            .collect();
        assert_eq!(found.len(), wanted, "{mode:?} {style:?}");
        for ink in found {
            let ratio = contrast(ink.color, ink.behind);
            assert!(ratio >= least, "{mode:?} {style:?}: {ratio:.2} for {ink:?}");
        }
    }
}

#[gpui::test]
fn the_names_of_tags_are_read_in_any_color(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Tagged");
        let (root, me) = (&project.root, project_actor());
        let file = arke_project::docs_dir(root).join("marked.txt");
        std::fs::write(&file, b"marked").unwrap();
        let tags = [0x00_0000, 0xff_ffff].map(|color| {
            let name = format!("Q{color}");
            let state = arke_project::save_project_tag(root, &me, None, &name, "", color).unwrap();
            state.tags.last().unwrap().id
        });
        arke_project::set_file_tags(root, &file, &tags, None, &me).unwrap();
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(gpui::px(1600.), gpui::px(900.)));
        wait_for_row(cx, "project-row-marked.txt");
        let_refresh(cx);
        // Only their signs are there until the column is wide enough for both names.
        let signs = tags.map(|tag| super::projects::drawn(format!("tag-sign-{tag}")));
        assert!(signs.iter().all(|sign| cx.debug_bounds(sign).is_some()));
        let edge = bounds(cx, "project-col-resize-tags").center();
        let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        let wider = edge + gpui::point(gpui::px(120.), gpui::px(0.));
        cx.simulate_mouse_down(edge, left, none);
        cx.simulate_mouse_move(wider, left, none);
        cx.simulate_mouse_up(wider, left, none);
        let_refresh(cx);
        assert!(signs.iter().all(|sign| cx.debug_bounds(sign).is_none()));
        let is_tag = |what: &What| matches!(what, What::Letter('Q'));
        is_seen_in_the_tree(eye, cx, (2, 4.5), is_tag);
        press_drawn(cx, "project-row-marked.txt".into());
        is_seen_in_the_tree(eye, cx, (2, 4.5), is_tag);
    });
}

#[gpui::test]
fn the_tick_of_who_signed_is_seen(cx: &mut TestAppContext) {
    Eye::open(cx, |eye, cx| {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Ticked");
        let (root, me) = (&project.root, project_actor());
        let file = arke_project::docs_dir(root).join("marked.txt");
        std::fs::write(&file, b"marked").unwrap();
        arke_project::set_sign_mark(root, &file, &me, "preparer", true).unwrap();
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(gpui::px(1600.), gpui::px(900.)));
        wait_for_row(cx, "project-row-marked.txt");
        let_refresh(cx);
        let is_tick = |what: &What| matches!(what, What::Letter('✓'));
        is_seen_in_the_tree(eye, cx, (1, 3.), is_tick);
        press_drawn(cx, "project-row-marked.txt".into());
        is_seen_in_the_tree(eye, cx, (1, 3.), is_tick);
    });
}

/// What is below the steps goes along with them where it would leave them no room.
#[gpui::test]
fn large_text_leaves_the_steps_their_room(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Large");
    let step = first_step(&planning_list(&project)).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.simulate_resize(gpui::size(gpui::px(1000.), gpui::px(700.)));
    open_planning(cx, &step);
    let fixed = bounds(cx, "project-body");
    assert!(bounds(cx, "project-history").top() >= fixed.bottom());
    theme::set_text_size(Some(200));
    cx.update(|window, _| window.refresh());
    settle(cx);
    let (body, history) = (bounds(cx, "project-body"), bounds(cx, "project-history"));
    let close = bounds(cx, "project-close-corner");
    cx.update(|window, _| window.activate_window());
    go(cx, "project-close-corner");
    settle(cx);
    let reached = bounds(cx, "project-close-corner");
    theme::set_text_size(None);
    assert!(body.bottom() > gpui::px(650.), "{body:?}");
    assert!(close.top() > history.top());
    assert!(
        reached.bottom() <= body.bottom(),
        "the keyboard is out of view"
    );
    assert_eq!(history.left(), close.left(), "both begin at the edge");
}

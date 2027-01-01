// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a project draws can be seen on what is behind it, as measured in its picture.

use super::kit::{bounds, change, settle};
use super::pictures::{Eye, What};
use super::project_library::right_click;
use super::project_tables::Sheet;
use super::projects::{
    let_refresh, open_ready_project, press_drawn, project_actor, ready_project, wait_for_row,
};
use super::*;
use crate::settings::ThemeMode;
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

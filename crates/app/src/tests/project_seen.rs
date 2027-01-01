// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a project draws can be seen on what is behind it, as measured in its picture.

use super::kit::{change, settle};
use super::pictures::{Eye, What};
use super::projects::{
    let_refresh, open_ready_project, project_actor, ready_project, wait_for_row,
};
use super::*;
use crate::settings::ThemeMode;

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

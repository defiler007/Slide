// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The projects that the dialog of the project offers to a report that is tied to none: those that
//! were used last, and any other in a folder that is chosen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Galley, ScrollArea, TextFormat, TextStyle, Ui, Vec2};
use reports_cells::{ProjectRef, find_project_root, load_project};

use super::reading::{READING_LIST, Reading};
use super::source::{choose_folder, take_chosen};
use super::{Chosen, ProjectDialog, call, follow};
use crate::{network, recent};

pub(super) const BROWSE: &str = "Browse…";
pub(super) const OTHER: &str = "Another Project…";
/// What is left below the list for the rest of the dialog.
const BELOW: f32 = 150.;

/// The projects that there are to choose from.
#[derive(Default)]
pub(super) struct Choice {
    reading: Option<Reading<Vec<ProjectRef>>>,
    projects: Vec<ProjectRef>,
    /// Another one that is asked for.
    folder: Option<Receiver<Option<PathBuf>>>,
}

impl Choice {
    /// For the report at `path`.
    pub(super) fn new(ctx: &egui::Context, path: Option<PathBuf>) -> Self {
        let shares = network::shares();
        let read = move || Ok(recent::list(path.as_deref(), &shares));
        let mut out = Self {
            reading: Some(Reading::start(ctx, read)),
            ..Self::default()
        };
        if let Some(found) = Reading::wait(&mut out.reading) {
            out.projects = found.unwrap_or_default();
        }
        out
    }
}

/// The project that the folder `place` is in.
fn project_in(place: &Path) -> Result<ProjectRef, String> {
    let root = place.ancestors().find_map(find_project_root);
    let root = root.ok_or("There is no Slide project in this folder.")?;
    let held = load_project(&root).map_err(|why| format!("This project cannot be read: {why}"))?;
    Ok(ProjectRef {
        id: held.file.id,
        name: held.file.name,
        path: held.root,
    })
}

/// A project as a line of the list: its name, and below it where it is, as far as there is room.
fn line(ui: &Ui, project: &ProjectRef) -> Arc<Galley> {
    let style = ui.style();
    let look = ui.visuals();
    let part = |font: TextStyle, color| TextFormat {
        font_id: font.resolve(style),
        color,
        valign: Align::Min,
        ..TextFormat::default()
    };
    let room = ui.available_width() - 2. * ui.spacing().button_padding.x;
    let mut job = LayoutJob {
        wrap: TextWrapping {
            max_rows: 2,
            break_anywhere: true,
            ..TextWrapping::wrap_at_width(room)
        },
        ..LayoutJob::default()
    };
    job.append(
        &project.name,
        0.,
        part(TextStyle::Body, look.strong_text_color()),
    );
    let path = format!("\n{}", project.path.display());
    job.append(&path, 0., part(TextStyle::Small, look.text_color()));
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

impl ProjectDialog {
    /// Offers the projects that a report can be tied to.
    pub(super) fn choose(&mut self, ui: &mut Ui) {
        let path = self.path.as_ref();
        let choice = self
            .choice
            .get_or_insert_with(|| Choice::new(ui.ctx(), path.cloned()));
        if let Some(found) = Reading::take(&mut choice.reading) {
            choice.projects = found.unwrap_or_default();
        }
        if let Some(chosen) = take_chosen(&mut choice.folder) {
            match project_in(&chosen) {
                Ok(project) => self.picked = Some(Chosen::Tie(project)),
                Err(why) => self.trouble = Some(why),
            }
        }
        let height = (ui.available_height() - BELOW).max(60.);
        ScrollArea::vertical()
            .id_salt("projects")
            .auto_shrink([false, true])
            .max_height(height)
            .show(ui, |ui| {
                for project in &choice.projects {
                    let wide = Vec2::new(ui.available_width(), 0.);
                    let button = egui::Button::new(line(ui, project))
                        .min_size(wide)
                        .right_text("");
                    let button = ui.add(button);
                    call(
                        &button,
                        &format!("{}, {}", project.name, project.path.display()),
                    );
                    if button.clicked() {
                        // Who chooses one on the network wants it to be looked at there.
                        network::allow(&project.path);
                        self.picked = Some(Chosen::Tie(project.clone()));
                    }
                }
                follow(ui);
            });
        if choice.reading.is_some() {
            ui.weak(READING_LIST);
        } else if choice.projects.is_empty() {
            ui.weak("No project was used lately.");
        }
        let button = egui::Button::new(BROWSE);
        if ui.add_enabled(choice.folder.is_none(), button).clicked() {
            self.trouble = None;
            choice.folder = Some(choose_folder(ui.ctx()));
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests;

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What the dialog of the project offers when the report has lost it: to say where the project is
//! now, to connect to it if it is on the network, or to link the report to the one that it lies in.

use std::path::Path;

use egui::{RichText, Ui};
use reports_cells::{ProjectRef, find_project_root, load_project};

use super::source::{choose_folder, take_chosen};
use super::{Chosen, ProjectDialog};
use crate::joint::Around;
use crate::network;

pub(super) const FIND: &str = "Find the project…";
pub(super) const CONNECT: &str = "Connect to";
pub(super) const LINK: &str = "Link to this project";

/// `project` as it is in the folder `place`, which has to be the same one.
fn found(place: &Path, project: &ProjectRef) -> Result<ProjectRef, String> {
    let root = place.ancestors().find_map(find_project_root);
    let root = root.ok_or("There is no Slide project in this folder.")?;
    let there = load_project(&root).map_err(|why| format!("This project cannot be read: {why}"))?;
    if there.file.id != project.id {
        return Err(format!(
            "This folder has another project, “{}”. Choose the one of “{}”, which this report is \
             linked to.",
            there.file.name, project.name
        ));
    }
    Ok(ProjectRef {
        id: there.file.id,
        name: there.file.name,
        path: there.root,
    })
}

/// How many of the cells can be linked to the project that the report lies in.
fn how_many(around: &Around) -> String {
    let (cells, known) = (around.cells, around.known);
    let by_hand = "with Edit Cell on the Slide tab";
    match (known, cells) {
        (_, 0) => "No cell in the text comes from a project.".to_owned(),
        (0, _) => format!(
            "No cell can be linked by itself, as nothing says what it stands for there. All stay \
             marked, and you can link them one by one {by_hand}."
        ),
        (1, 1) => "Its cell can be linked.".to_owned(),
        _ if known == cells => format!("All {cells} cells can be linked."),
        _ => format!(
            "{known} of {cells} cells can be linked. The others stay marked, and you can link \
             them {by_hand}."
        ),
    }
}

impl ProjectDialog {
    /// Asks where the project is now, as it was not found.
    pub(super) fn find(&mut self, ui: &mut Ui) {
        if let Some(chosen) = take_chosen(&mut self.folder)
            && let Some(project) = &self.overview.project
        {
            match found(&chosen, project) {
                Ok(project) => {
                    self.trouble = None;
                    self.picked = Some(Chosen::Moved(project));
                }
                Err(why) => self.trouble = Some(why),
            }
        }
        if !self.overview.is_away {
            return;
        }
        let share = self.overview.share.as_ref();
        if let (Some(share), Some(project)) = (share, &self.overview.project) {
            ui.label(format!(
                "This project is on the network, in {share}. Slide Reports connects to it only if \
                 you want that, as Windows may sign in there with your account. Until then, the \
                 cells keep their last values."
            ));
            let button = egui::Button::new(format!("{CONNECT} {share}")).wrap();
            if ui.add_enabled(!self.is_waiting, button).clicked() {
                self.trouble = None;
                network::allow(&project.path);
            }
        }
        let why = if share.is_some() {
            "If it is somewhere else now."
        } else {
            "It is not there now."
        };
        ui.horizontal_wrapped(|ui| {
            let button = egui::Button::new(FIND);
            if ui.add_enabled(self.folder.is_none(), button).clicked() {
                self.folder = Some(choose_folder(ui.ctx()));
            }
            ui.label(format!(
                "{why} All cells stay linked, also the locked ones."
            ));
        });
    }

    /// Offers to link the report to the project that it lies in.
    pub(super) fn link(&mut self, ui: &mut Ui) {
        let Some(around) = &self.overview.around else {
            return;
        };
        let own = self.overview.project.as_ref();
        let own = own.map_or("", |project| project.name.as_str());
        let name = &around.project.name;
        ui.separator();
        ui.label(RichText::new(format!("This report is in the project “{name}”")).strong());
        ui.label(format!(
            "Its cells show what is in “{own}”, and nothing of “{name}”."
        ));
        if ui
            .add_enabled(!self.is_waiting, egui::Button::new(LINK))
            .clicked()
        {
            self.trouble = None;
            self.picked = Some(Chosen::Link(around.project.clone()));
        }
        ui.label(how_many(around));
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests;

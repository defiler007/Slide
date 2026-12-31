// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The project that the cells of a report are linked to, as it is when a dialog opens.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use reports_cells::{ProjectRef, Snapshot, find_project_root, load_project};

/// A project, and what is in its checklists.
pub(crate) struct Source {
    pub(super) project: ProjectRef,
    pub(super) snapshot: Snapshot,
}

impl Source {
    /// Reads the project that `place` is in. If the report is linked to one already, only `that` will
    /// do.
    pub(super) fn open(place: &Path, that: Option<&str>) -> Result<Self, String> {
        let root = place.ancestors().find_map(find_project_root);
        let root = root.ok_or("There is no Slide project in this folder.")?;
        let project =
            load_project(&root).map_err(|why| format!("This project cannot be read: {why}"))?;
        if that.is_some_and(|id| *id != project.file.id) {
            return Err("The other cells are linked to another project.".into());
        }
        let snapshot = Snapshot::read(&project.root).map_err(|why| why.to_string())?;
        Ok(Self {
            project: ProjectRef {
                id: project.file.id,
                name: project.file.name,
                path: project.root,
            },
            snapshot,
        })
    }

    /// The first project that one of `places` is in, or what is wrong with the last of them.
    pub(crate) fn find(places: &[PathBuf], that: Option<&str>) -> Result<Self, String> {
        let mut trouble = String::new();
        for place in places {
            match Self::open(place, that) {
                Ok(source) => return Ok(source),
                Err(why) => trouble = why,
            }
        }
        Err(trouble)
    }
}

/// Asks for a folder on a thread of its own, as the window goes on meanwhile.
pub(super) fn choose_folder(ctx: &egui::Context) -> Receiver<Option<PathBuf>> {
    let (tell, chosen) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let folder = rfd::FileDialog::new()
            .set_title("Choose a Slide project")
            .pick_folder();
        let _ = tell.send(folder);
        ctx.request_repaint();
    });
    chosen
}

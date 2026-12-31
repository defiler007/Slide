// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The project that the cells of a report are linked to, as it is when a dialog opens.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use reports_cells::{ProjectRef, Report, Snapshot, find_project_root, load_project};

use super::reading::wake;
use crate::network;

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

    /// Whether this is the project of `report`. In another one, a tag or a cell that is kept in the
    /// same way is something else.
    pub(super) fn is_of(&self, report: &Report) -> bool {
        let own = report.project.as_ref();
        own.is_some_and(|own| own.id == self.project.id)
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
        wake(&ctx);
    });
    chosen
}

/// The folder that was chosen, once that is known. Who chooses one on the network wants that place
/// to be looked at, also later.
pub(super) fn take_chosen(folder: &mut Option<Receiver<Option<PathBuf>>>) -> Option<PathBuf> {
    let chosen = folder.as_ref()?.try_recv().ok()?;
    *folder = None;
    let chosen = chosen?;
    network::allow(&chosen);
    Some(chosen)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;
    use crate::testing::Window;

    #[test]
    fn a_share_where_a_folder_was_chosen_is_remembered() {
        let window = Window::new();
        let choose = |chosen: Option<&str>| {
            let (tell, folder) = channel();
            let mut folder = Some(folder);
            assert_eq!(take_chosen(&mut folder), None);
            assert!(folder.is_some(), "it is still asked for");
            tell.send(chosen.map(PathBuf::from)).unwrap();
            let taken = take_chosen(&mut folder);
            assert_eq!(taken.as_deref(), chosen.map(Path::new));
            assert!(folder.is_none());
        };
        choose(None);
        choose(Some(r"C:\Work\Client"));
        assert!(network::shares().is_empty());
        choose(Some(r"\\server.invalid\share\Client"));
        choose(Some(r"\\SERVER.invalid\Share\Other"));
        choose(Some(r"\\server.invalid\Πελάτες\Client"));
        let shares = [r"\\server.invalid\share", r"\\server.invalid\Πελάτες"];
        assert_eq!(network::shares(), shares);
        let window = window.again(&[]);
        assert_eq!(network::shares(), shares);
        // A damaged file is as none, and the next share is kept all the same.
        let window = window.again_after(&[], |settings| {
            std::fs::write(settings.join("network.json"), "[\"\\\\").unwrap();
        });
        assert!(network::shares().is_empty());
        choose(Some(r"\\server.invalid\share\Client"));
        drop(window.again(&[]));
        assert_eq!(network::shares(), [r"\\server.invalid\share"]);
    }
}

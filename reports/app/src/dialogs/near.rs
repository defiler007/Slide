// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Which project a dialog about a cell opens with.

use std::path::PathBuf;

use reports_cells::{Cell, ProjectRef, Report, find_project_root, load_project, share_of};

use super::Source;

/// The project that a cell of `report` is about: the one that other cells are linked to, which is
/// `tied`, or that the `cell` is linked to itself. Only if neither is known it is any that is
/// `near`, so that a report in the folder of another project does not change over to that. The place
/// where the project was last is only looked at if it is among those.
///
/// # Errors
///
/// Says which project is missing, and in the words of `how` where to choose its folder. `None` if
/// there is none to miss.
pub(crate) fn open_near(
    report: &Report,
    cell: Option<&Cell>,
    tied: Option<&ProjectRef>,
    near: &[PathBuf],
    how: &str,
) -> Result<Source, Option<String>> {
    // The one that was chosen for the report comes before one that it only lies in, but as long as
    // no cell is linked to it, any other will do.
    let chosen = report.project.as_ref().filter(|_| tied.is_none());
    if let Some(chosen) = chosen.filter(|chosen| near.contains(&chosen.path))
        && let Ok(source) = Source::open(&chosen.path, Some(chosen.id.as_str()))
    {
        return Ok(source);
    }
    let is_own = cell.is_some_and(Cell::is_of_project);
    let wanted = tied.or(report.project.as_ref().filter(|_| is_own));
    let found = Source::find(near, wanted.map(|project| project.id.as_str()));
    found.map_err(|why| {
        let project = wanted?;
        let (name, path) = (&project.name, project.path.display());
        let is_near = near.contains(&project.path);
        Some(match share_of(&project.path).filter(|_| !is_near) {
            Some(share) => format!(
                "The project “{name}” is on the network, in {share}, and is not connected yet. To \
                 connect to it, click it on the Slide tab."
            ),
            None if is_near && is_there(project) => why,
            None => format!("The project “{name}” was not found. It was last in {path}. {how}"),
        })
    })
}

/// Whether the project is where it was last, also if it cannot be read.
fn is_there(project: &ProjectRef) -> bool {
    find_project_root(&project.path)
        .is_some_and(|root| load_project(&root).map_or(true, |held| held.file.id == project.id))
}

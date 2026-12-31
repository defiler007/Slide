// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A report that lies in another project than the one its cells come from.
//!
//! It came there with a library that the project was made from, or somebody copied it. Its cells
//! still know the ids of where it was made, and those say nothing about the project it is in.

use std::collections::HashMap;
use std::path::PathBuf;

use arke_project::{DATA_DIR, find_project_root, is_formula};

use crate::links::{Piece, link_to, with_each};
use crate::places::places_now;
use crate::record::{ColorRule, Kind, ProjectRef, Report, Tag};
use crate::source::{Snapshot, head};

/// A tag that no project has. The number of one that is missing may be that of another tag there.
const NO_TAG: u64 = u64::MAX;

/// The project that a report lies in, if its cells come from another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Elsewhere {
    /// The project that it lies in.
    pub project: ProjectRef,
    /// The ids of the cells that can be linked to it: see [`Report::moved_to`].
    pub cells: Vec<String>,
}

/// The project that the first of `places` is in, also if it cannot be read now.
pub(crate) fn project_around(places: &[PathBuf]) -> Option<ProjectRef> {
    places.iter().find_map(|place| {
        let root = place.ancestors().find_map(find_project_root)?;
        // The entry file of a project may lie alone among the documents of someone.
        let head = head(&root).filter(|_| root.join(DATA_DIR).is_dir())?;
        Some(ProjectRef {
            id: head.id,
            name: head.name,
            path: root,
        })
    })
}

/// What stands in a project for what its cells were linked to.
struct Here<'a> {
    source: &'a Snapshot,
    /// The checklist and the id of each step here, by its id in the library. `None` if there is
    /// more than one: nobody knows which is meant.
    steps: HashMap<&'a str, Option<(&'a str, &'a str)>>,
    /// The tags as the report knows them.
    tags: &'a [Tag],
}

impl<'a> Here<'a> {
    fn new(report: &'a Report, source: &'a Snapshot) -> Self {
        let library = report.project.as_ref().map(|project| project.id.as_str());
        let mut steps = HashMap::new();
        for list in source.lists() {
            let taken = list.library.iter().chain(&list.taken);
            for version in taken.filter(|version| Some(version.library.as_str()) == library) {
                for (here, part) in &version.parts {
                    if list.step(here).is_some() {
                        let step = (list.id.as_str(), here.as_str());
                        steps
                            .entry(part.id.as_str())
                            .and_modify(|held| *held = None)
                            .or_insert(Some(step));
                    }
                }
            }
        }
        Self {
            source,
            steps,
            tags: &report.tags,
        }
    }

    fn step(&self, id: &str) -> Option<(&'a str, &'a str)> {
        self.steps.get(id).copied().flatten()
    }

    /// Works out the tables that the cells of `report` will take from here.
    fn work_out_for(&self, report: &Report) {
        let direct = report.direct().into_iter().filter_map(|link| {
            let (step, cells) = link.split_once('!')?;
            let (_, step) = self.step(step)?;
            Some((None, format!("{step}!{cells}")))
        });
        let linked = report.cells.iter().filter_map(|cell| match &cell.kind {
            Kind::Link { step, cell, .. } => {
                let (list, step) = self.step(step)?;
                Some((Some(list), link_to(step, cell.as_ref())))
            }
            Kind::Formula { .. } => None,
        });
        self.source.work_out_links(linked.chain(direct));
    }

    fn kind(&self, kind: &Kind) -> Option<Kind> {
        let Kind::Link { step, cell, .. } = kind else {
            return None;
        };
        let (list, step) = self.step(step)?;
        let kind = Kind::Link {
            list: list.to_owned(),
            step: step.to_owned(),
            cell: cell.clone(),
        };
        let is_there = self.source.value(&kind)?.is_ok();
        is_there.then_some(kind)
    }

    /// Cells of a checklist that a formula names, or an answer.
    fn link(&self, link: &str) -> Option<String> {
        let (step, cells) = link.split_once('!')?;
        let (_, step) = self.step(step)?;
        let link = format!("{step}!{cells}");
        self.source.place(&link, None).ok().map(|_| link)
    }

    /// The tag of the same name, as Slide has it when something comes from a library.
    fn tag(&self, tag: u64) -> Option<u64> {
        let name_of = |tag: &Tag| tag.name.trim().to_lowercase();
        let name = name_of(self.tags.iter().find(|held| held.id == tag)?);
        let here = self.source.tags().iter();
        here.clone()
            .find(|held| name_of(held) == name)
            .map(|held| held.id)
    }

    /// The formula with what stands here for all that it names, and whether nothing is missing.
    fn formula(&self, formula: &str) -> (String, bool) {
        let mut is_whole = true;
        let formula = with_each(formula, |piece| {
            let (here, or) = match piece {
                Piece::Tag(tag) => (
                    self.tag(tag).map(|tag| format!("#{tag}")),
                    Some(format!("#{NO_TAG}")),
                ),
                Piece::Direct(link) => (self.link(link), None),
                _ => return None,
            };
            is_whole &= here.is_some();
            here.or(or)
        });
        (formula, is_whole)
    }
}

impl Report {
    /// The report linked to `project`, that it lies in and that `source` was read from, and the
    /// ids of the cells that are linked to what they were linked to before. That is known of what
    /// the project took from the library that the report was linked to. All others keep their last
    /// values, and say that what they were linked to is gone.
    #[must_use]
    pub fn moved_to(&self, project: ProjectRef, source: &Snapshot) -> (Self, Vec<String>) {
        let here = Here::new(self, source);
        here.work_out_for(self);
        let mut report = self.clone();
        let mut moved = Vec::new();
        for cell in &mut report.cells {
            if !cell.is_of_project() {
                continue;
            }
            let mut is_whole = true;
            match &mut cell.kind {
                Kind::Formula { formula } => (*formula, is_whole) = here.formula(formula),
                link @ Kind::Link { .. } => match here.kind(link) {
                    Some(kind) => *link = kind,
                    None => is_whole = false,
                },
            }
            for ColorRule { limit, .. } in &mut cell.colors {
                if is_formula(limit) {
                    let (here, is_good) = here.formula(limit);
                    *limit = here;
                    is_whole &= is_good;
                }
            }
            if is_whole {
                moved.push(cell.id.clone());
            }
        }
        report.project = Some(project);
        report.set_tags(source.tags());
        report.places = places_now(&report, source);
        (report, moved)
    }
}

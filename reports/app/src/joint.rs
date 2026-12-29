// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keeps the cells of the open document up to date.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use egui::{Color32, PopupAnchor, Rect, Tooltip, Vec2};
use reports_cells::{Gone, Held, Kind, Live, NumberStyle, Report, Shown, Update};
use wordcraft_doc::Pos;
use wordcraft_ui_egui::{WordApp, canvas};

use crate::doc_cells;

const LINKED: Color32 = Color32::from_rgba_premultiplied(8, 22, 40, 40);
const WORKED_OUT: Color32 = Color32::from_rgba_premultiplied(8, 32, 14, 40);
const OLD: Color32 = Color32::from_rgba_premultiplied(74, 48, 0, 80);

const HIDDEN: &str = "A rule of the project hides this, so it counts as empty.";

/// What is followed for a document: all but the values, which change by themselves.
type Followed = (u64, Option<PathBuf>, Report);

/// Joins the open document to the thread that follows its project.
pub(crate) struct Joint {
    live: Live,
    updates: Receiver<Update>,
    followed: Option<Followed>,
    number: u64,
    now: Vec<Shown>,
    /// The document and its state that `places` are of.
    seen: Option<(u64, u64)>,
    places: Vec<(String, Pos)>,
    /// Which cells are formulas.
    formulas: HashMap<String, bool>,
    /// What is wrong with the record.
    trouble: Option<String>,
}

impl Joint {
    pub(crate) fn new(ctx: &egui::Context, style: NumberStyle) -> std::io::Result<Self> {
        let (tell, updates) = channel();
        let ctx = ctx.clone();
        let live = Live::start(style, move |update| {
            // It is only gone once the window is.
            let _ = tell.send(update);
            ctx.request_repaint();
        })?;
        Ok(Self {
            live,
            updates,
            followed: None,
            number: 0,
            now: Vec::new(),
            seen: None,
            places: Vec::new(),
            formulas: HashMap::new(),
            trouble: None,
        })
    }

    fn shown(&self, id: &str) -> Option<&Shown> {
        self.now.iter().find(|cell| cell.id == id)
    }

    /// What there is to say about a cell: what it is made of, and why its value is old.
    fn about(&self, id: &str) -> Option<(String, Option<String>)> {
        if let Some(trouble) = &self.trouble {
            return Some((trouble.clone(), None));
        }
        if !self.formulas.contains_key(id) {
            let what = "This cell is not linked in this report.";
            let why = "It was probably copied from another one. Make it again to link it.";
            return Some((what.into(), Some(why.into())));
        }
        let shown = self.shown(id)?;
        let why = match shown.gone {
            Some(gone) => Some(self.why(shown, gone)),
            None if shown.hidden => Some(HIDDEN.to_owned()),
            None => None,
        };
        Some((shown.label.clone(), why))
    }

    fn why(&self, shown: &Shown, gone: Gone) -> String {
        let project = self.followed.as_ref();
        let project = project.and_then(|(.., report)| report.project.as_ref());
        let name = project.map_or("", |project| project.name.as_str());
        let why = match gone {
            Gone::Project => {
                let path = project.map(|project| project.path.display().to_string());
                let path = path.unwrap_or_default();
                format!("The project “{name}” was not found. It was last in {path}.")
            }
            Gone::Unreadable => format!(
                "The project “{name}” cannot be read now. It may be in use, or protected by a \
                 password."
            ),
            Gone::List => format!("The checklist is no longer in the project “{name}”."),
            Gone::Step => "The step is no longer in the checklist.".to_owned(),
            Gone::Cell => "The cell is no longer in the table.".to_owned(),
        };
        let other = shown.gone_at.as_ref().filter(|at| **at != shown.id);
        let other = other.and_then(|at| self.shown(at));
        let from = other.map_or_else(String::new, |other| {
            format!("It works with {}. ", other.label)
        });
        format!("{from}{why} This is the last value that was known.")
    }

    /// Once before each frame: shows what is new, and follows what the document has now.
    pub(crate) fn step(&mut self, app: &mut WordApp) {
        let mut fresh = false;
        for update in self.updates.try_iter() {
            if update.report == self.number {
                self.now = update.cells;
                fresh = true;
            }
        }
        let before = (self.seen.map(|(id, _)| id), self.trouble.clone());
        let session = &mut app.session;
        let id = session.document_id();
        let is_same = self.seen == Some((id, session.rev()));
        if is_same && !fresh {
            return;
        }
        if !is_same {
            self.look(session);
        }
        doc_cells::show(session, &self.now);
        if !is_same {
            self.places = doc_cells::places(&session.doc);
        }
        self.seen = Some((session.document_id(), session.rev()));
        // Another document may have the same trouble.
        if before != (Some(id), self.trouble.clone())
            && let Some(trouble) = &self.trouble
        {
            app.status_long(trouble.clone());
        }
    }

    fn look(&mut self, session: &wordcraft_engine::Session) {
        let read = doc_cells::report(&session.doc);
        self.trouble = read.as_ref().err().cloned();
        let report = read.unwrap_or_default();
        let mut bare = report.clone();
        for cell in &mut bare.cells {
            cell.last = Held::default();
            cell.label.clear();
        }
        let followed = (session.document_id(), session.path.clone(), bare);
        if self.followed.as_ref() == Some(&followed) {
            return;
        }
        let formulas = report.cells.iter().map(|cell| {
            let is_formula = matches!(cell.kind, Kind::Formula { .. });
            (cell.id.clone(), is_formula)
        });
        self.formulas = formulas.collect();
        self.now.clear();
        // The project that the report is in, before the place where it was last.
        let places = session.path.iter().cloned().collect();
        self.number = self.live.follow(report, places);
        self.followed = Some(followed);
    }

    /// Once after each frame: marks the cells on the page. Nothing of it is in the document.
    pub(crate) fn mark(&self, app: &mut WordApp, ui: &egui::Ui) {
        if self.places.is_empty() || self.seen.is_none_or(|at| at.1 != app.session.rev()) {
            return;
        }
        let Some(view) = app.canvas.view_rect() else {
            return;
        };
        let painter = ui.painter().with_clip_rect(view);
        let (layout, page) = (app.session.layout(), app.session.page_hint);
        // Nothing is said of a cell with a menu or a dialog over it.
        let mouse = ui.input(|input| input.pointer.hover_pos());
        let mouse = mouse
            .filter(|at| view.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        let mut under = None;
        for (id, from) in &self.places {
            let mut to = from.clone();
            to.off += '\u{FFFC}'.len_utf8();
            let gone = self.shown(id).and_then(|cell| cell.gone);
            let color = match (gone, self.formulas.get(id)) {
                (Some(_), _) | (None, None) => OLD,
                (None, Some(true)) => WORKED_OUT,
                (None, Some(false)) => LINKED,
            };
            for (page, rect) in layout.selection_rects(&app.session.doc, from, &to, page) {
                let corners = [(rect.x, rect.y), (rect.x + rect.w, rect.y + rect.h)];
                let [a, b] = corners.map(|(x, y)| canvas::page_to_screen(app, page, x, y));
                if let (Some(a), Some(b)) = (a, b) {
                    // One without a value has no width.
                    let size = (b - a).max(Vec2::new(4., 0.));
                    let rect = Rect::from_min_size(a, size);
                    painter.rect_filled(rect, 2., color);
                    if mouse.is_some_and(|at| rect.contains(at)) {
                        under = Some((id, rect));
                    }
                }
            }
        }
        if let Some((id, rect)) = under
            && let Some(about) = self.about(id)
        {
            tell(ui, rect, &about);
        }
    }
}

/// Shows what there is to say about a cell, under its place on the page.
fn tell(ui: &egui::Ui, rect: Rect, (what, why): &(String, Option<String>)) {
    let (layer, id) = (ui.layer_id(), egui::Id::unique("slide-cell"));
    Tooltip::always_open(ui.ctx().clone(), layer, id, PopupAnchor::from(rect)).show(|ui| {
        ui.strong(what);
        if let Some(why) = why {
            ui.label(why);
        }
    });
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use reports_cells::ProjectRef;

    use super::*;

    fn shown(id: &str, label: &str, gone: Option<Gone>, at: Option<&str>) -> Shown {
        Shown {
            id: id.into(),
            text: "1".into(),
            held: Held::default(),
            label: label.into(),
            gone,
            gone_at: at.map(str::to_owned),
            hidden: false,
        }
    }

    #[test]
    fn a_cell_says_what_it_is_and_why_it_is_old() {
        let mut joint = Joint::new(&egui::Context::default(), NumberStyle::default()).unwrap();
        let project = ProjectRef {
            id: "p".into(),
            name: "Client".into(),
            path: "somewhere".into(),
        };
        let report = Report {
            project: Some(project),
            cells: Vec::new(),
        };
        joint.followed = Some((1, None, report));
        joint.formulas = [("a", false), ("b", true), ("c", false), ("d", false)]
            .map(|(id, is_formula)| (id.to_owned(), is_formula))
            .into();
        joint.now = vec![
            shown("a", "Planning · PLA-101", Some(Gone::Step), Some("a")),
            shown("b", "=A1*2", Some(Gone::Step), Some("a")),
            shown("c", "Planning · PLA-102", None, None),
        ];
        let last = "This is the last value that was known.";
        let step = "The step is no longer in the checklist.";
        let (what, why) = joint.about("a").unwrap();
        assert_eq!(what, "Planning · PLA-101");
        assert_eq!(why.unwrap(), format!("{step} {last}"));
        let (what, why) = joint.about("b").unwrap();
        assert_eq!(what, "=A1*2");
        assert_eq!(
            why.unwrap(),
            format!("It works with Planning · PLA-101. {step} {last}")
        );
        assert_eq!(joint.about("c").unwrap().1, None);
        assert_eq!(joint.about("d"), None, "it is not worked out yet");
        joint.now[2].hidden = true;
        assert_eq!(joint.about("c").unwrap().1.unwrap(), HIDDEN);
        joint.now[2].gone = Some(Gone::Project);
        let why = joint.about("c").unwrap().1.unwrap();
        assert!(why.contains("“Client” was not found") && why.contains("somewhere"));
        assert!(joint.about("other").unwrap().0.contains("not linked"));
        joint.trouble = Some("It cannot be read".into());
        assert_eq!(joint.about("a").unwrap().0, "It cannot be read");
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keeps the cells of the open document up to date.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Color32, PopupAnchor, Rect, Stroke, StrokeKind, Tooltip, Vec2, ViewportId};
use reports_cells::{Gone, Held, Kind, Live, NumberStyle, ProjectRef, Report, Shown, Update};
use wordcraft_doc::{CharProps, Pos, StoryRef};
use wordcraft_engine::Session;
use wordcraft_ui_egui::{WordApp, canvas};

use crate::{commands, doc_cells};

const LINKED: Color32 = Color32::from_rgba_premultiplied(8, 22, 40, 40);
const WORKED_OUT: Color32 = Color32::from_rgba_premultiplied(8, 32, 14, 40);
const OLD: Color32 = Color32::from_rgba_premultiplied(74, 48, 0, 80);

/// The border of each cell, and of one that must be filled in.
const BORDER: Color32 = Color32::from_rgb(47, 111, 208);
const MISSING: Color32 = Color32::from_rgb(200, 32, 32);
/// The least width of a cell on the page. One without a value has none of its own.
const LEAST: f32 = 4.;
const LEAST_MISSING: f32 = 24.;

const NOT_FILLED: &str = "This must be filled in.";
const HIDDEN: &str = "A rule of the project hides this, so it counts as empty.";

/// What is followed for a document: all but the values, which change by themselves.
type Followed = (u64, Option<PathBuf>, Report);

/// What the open report is tied to, and which of its cells need a look.
#[derive(Debug, PartialEq)]
pub(crate) struct Overview {
    pub(crate) project: Option<ProjectRef>,
    pub(crate) cells: usize,
    /// The id of each cell, what it is, and what is wrong with it.
    pub(crate) look_at: Vec<(String, String, String)>,
}

/// A cell on the screen.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    rect: Rect,
    fill: Color32,
    border: Color32,
    /// What there is to say, if the mouse is over it.
    said: Option<(String, Option<String>)>,
}

/// The cells on the screen, within the view of the document.
#[derive(Clone, Debug, PartialEq)]
struct Marks {
    view: Rect,
    cells: Vec<Mark>,
}

/// The marks of a further window. What is drawn there is over once this program gets to draw, so
/// they wait here for the next time.
type Further = Arc<Mutex<Option<(ViewportId, Marks)>>>;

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
    /// The look that each document has waiting for what is typed beside a cell.
    waiting: HashMap<u64, CharProps>,
    further: Further,
}

impl Joint {
    pub(crate) fn new(ctx: &egui::Context, style: NumberStyle) -> std::io::Result<Self> {
        let (tell, updates) = channel();
        let further = Further::default();
        let waiting = Arc::clone(&further);
        ctx.on_end_pass(
            "slide cells",
            Arc::new(move |ui| {
                let held = waiting.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some((window, marks)) = &*held
                    && *window == ui.ctx().viewport_id()
                {
                    marks.paint(ui);
                }
            }),
        );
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
            waiting: HashMap::new(),
            further,
        })
    }

    fn project(&self) -> Option<&ProjectRef> {
        let (.., report) = self.followed.as_ref()?;
        report.project.as_ref()
    }

    pub(crate) fn overview(&self) -> Overview {
        // One that was deleted is still in the record, as undo may bring it back.
        let is_there = |cell: &&Shown| self.places.iter().any(|(id, _)| *id == cell.id);
        let there = self.now.iter().filter(is_there);
        let look_at = there.clone().filter_map(|cell| {
            let (what, why) = self.about(&cell.id)?;
            // Of one that a rule hides nothing is wrong.
            let is_wrong = cell.gone.is_some() || cell.missing;
            is_wrong.then(|| (cell.id.clone(), what, why.unwrap_or_default()))
        });
        Overview {
            project: self.project().cloned(),
            cells: there.count(),
            look_at: look_at.collect(),
        }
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
            Some(gone) if shown.missing => Some(format!("{NOT_FILLED} {}", self.why(shown, gone))),
            Some(gone) => Some(self.why(shown, gone)),
            None if shown.missing => Some(NOT_FILLED.to_owned()),
            None if shown.hidden => Some(HIDDEN.to_owned()),
            None => None,
        };
        Some((shown.label.clone(), why))
    }

    fn why(&self, shown: &Shown, gone: Gone) -> String {
        let project = self.project();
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
            self.keep_plain(session);
            return;
        }
        if !is_same {
            self.look(session);
            commands::name_project(session, self.project().map(|held| held.name.as_str()));
        }
        doc_cells::show(session, &self.now);
        if !is_same {
            self.places = doc_cells::shown_places(&session.doc);
        }
        self.keep_plain(session);
        self.seen = Some((session.document_id(), session.rev()));
        // Another document may have the same trouble.
        if before != (Some(id), self.trouble.clone())
            && let Some(trouble) = &self.trouble
        {
            app.status_long(trouble.clone());
        }
    }

    fn keep_plain(&mut self, session: &mut Session) {
        let id = session.document_id();
        let mut held = self.waiting.remove(&id);
        doc_cells::keep_plain(session, &mut held);
        self.waiting.extend(held.map(|held| (id, held)));
    }

    fn look(&mut self, session: &Session) {
        let read = doc_cells::report(&session.doc);
        self.trouble = read.as_ref().err().cloned();
        let report = read.unwrap_or_default();
        let mut bare = report.clone();
        for cell in &mut bare.cells {
            cell.last = Held::default();
            cell.plain.clear();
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
        // The document is that of the window in use, which need not be the first.
        let window = app.active_viewport();
        let marks = self.marks(app, ui.ctx(), window);
        let is_here = window == ui.ctx().viewport_id();
        if is_here && let Some(marks) = &marks {
            marks.paint(ui);
        }
        let next = marks.filter(|_| !is_here).map(|marks| (window, marks));
        let mut held = self.further.lock().unwrap_or_else(PoisonError::into_inner);
        if *held != next {
            *held = next;
            ui.ctx().request_repaint();
        }
    }

    fn marks(&self, app: &mut WordApp, ctx: &egui::Context, window: ViewportId) -> Option<Marks> {
        // Then something else is drawn in the place of the page.
        let is_covered = app.ui.backstage || app.session.md_source.is_some();
        let is_old = self.seen.is_none_or(|at| at.1 != app.session.rev());
        if is_covered || is_old || self.places.is_empty() {
            return None;
        }
        let view = app.canvas.view_rect()?;
        let mouse = ctx.input_for(window, |input| input.pointer.hover_pos());
        let layout = app.session.layout();
        let pages: Vec<usize> = app.canvas.page_rects().map(|(page, _)| page).collect();
        let mut cells = Vec::new();
        for (id, from) in &self.places {
            let mut to = from.clone();
            to.off += doc_cells::MARK;
            let doc = &app.session.doc;
            let rects: Vec<_> = if from.story == StoryRef::Body {
                layout.selection_rects(doc, from, &to, app.session.page_hint)
            } else {
                // A header is on many pages, and each time only that of one is told.
                let on = |page: &usize| {
                    let rects = layout.selection_rects(doc, from, &to, *page);
                    let page = *page;
                    rects.into_iter().filter(move |(on, _)| *on == page)
                };
                pages.iter().flat_map(on).collect()
            };
            let shown = self.shown(id);
            let fill = match (shown.and_then(|cell| cell.gone), self.formulas.get(id)) {
                (Some(_), _) | (None, None) => OLD,
                (None, Some(true)) => WORKED_OUT,
                (None, Some(false)) => LINKED,
            };
            let is_missing = shown.is_some_and(|cell| cell.missing);
            let (border, least) = if is_missing {
                (MISSING, LEAST_MISSING)
            } else {
                (BORDER, LEAST)
            };
            for (page, rect) in rects {
                let corners = [(rect.x, rect.y), (rect.x + rect.w, rect.y + rect.h)];
                let [a, b] = corners.map(|(x, y)| canvas::page_to_screen(app, page, x, y));
                let (Some(a), Some(b)) = (a, b) else {
                    continue;
                };
                let rect = Rect::from_min_size(a, (b - a).max(Vec2::new(least, 0.)));
                if rect.intersects(view) {
                    let said = mouse.filter(|at| rect.contains(*at));
                    cells.push(Mark {
                        rect,
                        fill,
                        border,
                        said: said.and_then(|_| self.about(id)),
                    });
                }
            }
        }
        Some(Marks { view, cells })
    }
}

impl Marks {
    fn paint(&self, ui: &egui::Ui) {
        let painter = ui.painter().with_clip_rect(self.view);
        for cell in &self.cells {
            painter.rect(
                cell.rect,
                2.,
                cell.fill,
                Stroke::new(1., cell.border),
                StrokeKind::Outside,
            );
        }
        // Nothing is said of a cell with a menu or a dialog over it.
        let mouse = ui.input(|input| input.pointer.hover_pos());
        let mouse = mouse.filter(|at| {
            self.view.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id())
        });
        let under = self
            .cells
            .iter()
            .rfind(|cell| cell.said.is_some() && mouse.is_some_and(|at| cell.rect.contains(at)));
        if let Some(cell) = under
            && let Some(said) = &cell.said
        {
            tell(ui, cell.rect, said);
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
            missing: false,
            color: None,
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
        joint.now[2].hidden = false;
        joint.now[2].gone = None;
        let place = |id: &str| (id.to_owned(), Pos::body(0, 0));
        joint.places = ["a", "c", "c"].map(place).into();
        let overview = joint.overview();
        let told = (overview.cells, overview.look_at.len());
        assert_eq!(told, (2, 1), "one is no longer in the text");
        joint.places.push(place("b"));
        assert_eq!(joint.overview().look_at.len(), 2);
        joint.now[2].missing = true;
        assert_eq!(joint.about("c").unwrap().1.unwrap(), NOT_FILLED);
        let overview = joint.overview();
        assert_eq!(overview.project.unwrap().name, "Client");
        assert_eq!((overview.cells, overview.look_at.len()), (3, 3));
        assert!(joint.about("other").unwrap().0.contains("not linked"));
        joint.trouble = Some("It cannot be read".into());
        assert_eq!(joint.about("a").unwrap().0, "It cannot be read");
    }
}

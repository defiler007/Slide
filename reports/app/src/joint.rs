// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keeps the cells of the open document up to date.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use egui::{Color32, Rect, Vec2};
use reports_cells::{Gone, Held, Kind, Live, NumberStyle, Report, Shown, Update};
use wordcraft_doc::Pos;
use wordcraft_ui_egui::{WordApp, canvas};

use crate::doc_cells;

const LINKED: Color32 = Color32::from_rgba_premultiplied(8, 22, 40, 40);
const WORKED_OUT: Color32 = Color32::from_rgba_premultiplied(8, 32, 14, 40);
const OLD: Color32 = Color32::from_rgba_premultiplied(74, 48, 0, 80);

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
    /// What is wrong with the record, to say it once.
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

    /// Why a cell shows an old value.
    pub(crate) fn gone(&self, id: &str) -> Option<Gone> {
        self.now.iter().find(|cell| cell.id == id)?.gone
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
        let session = &mut app.session;
        let is_same = self.seen == Some((session.document_id(), session.rev()));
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
        if let Some(trouble) = self.trouble.take() {
            app.status_long(trouble);
        }
    }

    fn look(&mut self, session: &wordcraft_engine::Session) {
        let report = match doc_cells::report(&session.doc) {
            Ok(report) => report,
            Err(why) => {
                let is_new = self.seen.is_none_or(|(id, _)| id != session.document_id());
                self.trouble = is_new.then_some(why);
                Report::default()
            }
        };
        let mut bare = report.clone();
        for cell in &mut bare.cells {
            cell.last = Held::default();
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
        for (id, from) in &self.places {
            let mut to = from.clone();
            to.off += '\u{FFFC}'.len_utf8();
            let color = match (self.gone(id), self.formulas.get(id)) {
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
                    painter.rect_filled(Rect::from_min_size(a, size), 2., color);
                }
            }
        }
    }
}

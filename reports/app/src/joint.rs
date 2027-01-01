// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keeps the cells of the open document up to date.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{
    Color32, PopupAnchor, Pos2, Rangef, Rect, Stroke, StrokeKind, Tooltip, Vec2, ViewportId,
};
use reports_cells::{
    Elsewhere, Gone, Held, Kind, Live, Lost, NumberStyle, Place, ProjectRef, ReadLast, Report,
    Shown, Tag, Update, Value, may_read, read_last, share_of,
};
use wordcraft_doc::{CharProps, Document, InlineObject, PartKind, Pos, StoryRef};
use wordcraft_engine::layout::ViewMode;
use wordcraft_engine::layout::hit::Caret;
use wordcraft_engine::{Selection, Session};
use wordcraft_geom::Rect as PageRect;
use wordcraft_ui_egui::{WordApp, canvas};

use crate::dialogs::NumbersDialog;
use crate::known::Known;
use crate::numbers::{Check, Typed};
use crate::spoken::Told;
use crate::totals::Left;
use crate::{commands, doc_cells, looks, network, opened, recent, totals};

const LINKED: Color32 = Color32::from_rgba_premultiplied(8, 22, 40, 40);
const WORKED_OUT: Color32 = Color32::from_rgba_premultiplied(8, 32, 14, 40);
pub(crate) const OLD: Color32 = Color32::from_rgba_premultiplied(74, 48, 0, 80);

/// The border of each cell, of one that must be filled in or has no result, and of one with an old
/// value. That one is dashed too, for who does not see the colors.
const BORDER: Color32 = Color32::from_rgb(47, 111, 208);
const MISSING: Color32 = Color32::from_rgb(200, 32, 32);
const OLD_BORDER: Color32 = Color32::from_rgb(160, 84, 0);
const DASH: f32 = 4.;
const GAP: f32 = 3.;
/// The least width of a cell on the page. One without a value has none of its own.
const LEAST: f32 = 4.;
const LEAST_MISSING: f32 = 24.;

const NOT_FILLED: &str = "This must be filled in.";
const HIDDEN: &str = "A rule of the project hides this, so it counts as empty.";

const LONG: &str = "This text is longer than a line. Slide Reports cannot break text that is written \
                    from right to left, so the end may not be on the page. Word can.";
const RTF: &str = "Rich Text files cannot hold cells: in this file they are plain text and no longer \
                   change. Save it as a Word document to keep them.";
const OPEN_DOCUMENT: &str = "OpenDocument files can hold cells in the text and its tables only: those \
                             in headers, footers, notes and text boxes are plain text in this file \
                             and no longer change. Save it as a Word document to keep them.";
/// How long a text may be that surely fits on a line of a page, or nearly.
const LINE: usize = 100;

/// What to say if a file of this name cannot hold all of the cells at `places`.
fn loss(path: Option<&Path>, places: &[(String, Pos)]) -> Option<&'static str> {
    let ending = path?.extension()?.to_str()?.to_ascii_lowercase();
    let is_beside = |(_, at): &(String, Pos)| at.story != StoryRef::Body;
    match ending.as_str() {
        "rtf" => (!places.is_empty()).then_some(RTF),
        "odt" | "ott" | "fodt" => places.iter().any(is_beside).then_some(OPEN_DOCUMENT),
        _ => None,
    }
}

/// Whether it is a text that WordCraft leaves in one piece: Hebrew, Arabic and the like.
fn is_long(cell: &Shown) -> bool {
    let is_reversed = |letter: char| matches!(letter, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}');
    let is_more = cell.text.contains('\n') || cell.text.chars().count() > LINE;
    is_more && cell.text.contains(is_reversed)
}

/// What the sign means that a cell has in the place of a result.
fn fault(cell: &Shown, is_formula: bool) -> Option<String> {
    let Value::Fault(sign) = &cell.held.value else {
        return None;
    };
    let why = match sign.as_str() {
        "#DIV/0!" => "it divides by zero or by an empty cell",
        "#CIRC!" => "it needs its own result",
        "#REF!" => "a cell, a table or a tag that it works with is not there any more",
        "#VALUE!" => {
            "it works with something that is no number, or with a tag that several cells have"
        }
        "#NUM!" => {
            "a number is too large, there is no such number, or it takes too much to work out"
        }
        "#N/A" => "what it looks for was not found",
        "#NAME?" => "its formula cannot be read",
        _ => "it has no result",
    };
    let of = if is_formula {
        ""
    } else {
        "The checklist itself has an error here. "
    };
    Some(format!("{of}{sign}: {why}."))
}

/// What is followed for a document: all but the values, which change by themselves.
type Followed = (u64, Option<PathBuf>, Report);

/// What the open report is tied to, and which of its cells need a look.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Overview {
    pub(crate) project: Option<ProjectRef>,
    /// Some of what is in the text comes from it, so the report can have no other.
    pub(crate) is_tied: bool,
    /// All cells are worked out, so there is nothing more to come.
    pub(crate) is_read: bool,
    pub(crate) cells: usize,
    pub(crate) look_at: Vec<Look>,
    /// The project was not found, or not looked for as it is on `share`.
    pub(crate) is_away: bool,
    /// The share of a server that the project is on, if nobody here wanted to connect to it yet.
    pub(crate) share: Option<String>,
    /// The project that the report lies in, if its cells come from another.
    pub(crate) around: Option<Around>,
    /// How numbers are written in the report.
    pub(crate) numbers: NumberStyle,
    /// How its project writes them, if that is another way.
    pub(crate) others: Option<NumberStyle>,
    /// The numbers in the text that nobody looked at since the report was switched.
    pub(crate) to_check: usize,
    /// Those in tables that were written anew then, and may be codes.
    pub(crate) codes: usize,
}

/// The project that a report lies in, but that its cells do not come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Around {
    pub(crate) project: ProjectRef,
    /// How many of the cells in the text come from a project, and how many of those can be linked
    /// to this one.
    pub(crate) cells: usize,
    pub(crate) known: usize,
}

/// A cell that needs a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Look {
    pub(crate) id: String,
    /// What it is.
    pub(crate) what: String,
    /// What is wrong with it.
    pub(crate) why: String,
    /// The cells of checklists that it is about and that are gone, unless it is locked.
    pub(crate) lost: Vec<Lost>,
    /// Where it is, if it is no cell but a total in a table.
    pub(crate) total: Option<Pos>,
}

/// Why a cell of a checklist is no longer there.
pub(crate) const fn reason(gone: Gone) -> &'static str {
    match gone {
        Gone::Project => "The project was not found.",
        Gone::Remote => "The project is on the network and is not connected yet.",
        Gone::Unreadable => "The project cannot be read now.",
        Gone::Newer => "The project was made by a newer version of Slide.",
        Gone::Elsewhere => "It comes from another project than the one that the report is in.",
        Gone::List => "The checklist is no longer in the project.",
        Gone::Step => "The step is no longer in the checklist.",
        Gone::Cell => "The cell is no longer in the table.",
    }
}

/// A click on a cell of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clicked {
    /// It is selected now.
    Once,
    /// It is to be opened.
    Twice { is_locked: bool },
}

/// A cell on the screen.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    rect: Rect,
    /// Which cell it is, and where in the text. None for a total of a table.
    cell: Option<(String, Pos)>,
    /// From where to where the lines of the same cell right above and below it go: there it has no
    /// border, so that a cell on many lines looks like one.
    joins: [Option<Rangef>; 2],
    fill: Color32,
    border: Color32,
    is_dashed: bool,
    /// What there is to say, if the mouse is over it.
    said: Option<(String, Option<String>)>,
}

/// The cells on the screen, within the view of the document.
#[derive(Clone, Debug, PartialEq)]
struct Marks {
    view: Rect,
    cells: Vec<Mark>,
}

/// How numbers were written before the report was switched, and which of them are to be looked at.
/// One that was written anew since is not among them.
struct Before {
    style: NumberStyle,
    /// Those in the text, which were left.
    left: HashSet<String>,
    /// Those in tables that may be codes, as they are now.
    codes: HashSet<String>,
}

/// Joins one document to a thread that follows its project.
struct Tied {
    live: Live,
    updates: Receiver<Update>,
    /// It is not the document in use, so its project is only looked at when that changes.
    rests: bool,
    followed: Option<Followed>,
    number: u64,
    now: Vec<Shown>,
    /// What was found last, whatever became of the document since.
    known: Option<Known>,
    /// What cells show while there is nothing in `now` yet.
    kept: Vec<Shown>,
    /// Where each cell is in `now`.
    at: HashMap<String, usize>,
    /// The tags of the project, once it was looked at.
    tags: Option<Vec<Tag>>,
    /// The cells of checklists that formulas name, once they were looked at.
    named: Option<Vec<Place>>,
    /// Where the project is that was read.
    root: Option<PathBuf>,
    /// How that project writes numbers, if it says so.
    numbers: Option<NumberStyle>,
    /// The style that someone was asked about, or chose, while the document is open.
    asked: Option<NumberStyle>,
    before: Option<Before>,
    /// Why the project was not read, and the checklists in it that were not.
    away: Option<Gone>,
    damaged: Vec<String>,
    /// The project that the report lies in, if that is another one.
    elsewhere: Option<Elsewhere>,
    said: Said,
    /// Something in `now` is not in the document yet.
    is_fresh: bool,
    /// What was said of the file, as it cannot hold all of the cells.
    loss: Option<&'static str>,
    /// Which cells are formulas.
    formulas: HashMap<String, bool>,
    /// What is wrong with the record.
    trouble: Option<String>,
    /// The look that waits for what is typed beside a cell.
    waiting: Option<CharProps>,
    /// The totals in tables that were left as they were.
    left: Vec<Left>,
}

/// What was said of the document already.
#[derive(Default)]
struct Said {
    /// Some cells have an old value.
    has_old: bool,
    /// Some totals were left as they were.
    has_left: bool,
}

/// The marks of a further window. What is drawn there is over once this program gets to draw, so
/// they wait here for the next time.
type Further = Arc<Mutex<Option<(ViewportId, Marks)>>>;

/// Keeps the cells of all open documents up to date, and marks those of the one in use.
pub(crate) struct Joint {
    ctx: egui::Context,
    style: NumberStyle,
    /// By the id of the document.
    tied: HashMap<u64, Tied>,
    /// The document in use, and its state that `places` are of.
    seen: Option<(u64, u64)>,
    places: Vec<(String, Pos)>,
    further: Further,
    /// The shares of servers that all of them may look at.
    shares: Vec<String>,
    read_last: ReadLast,
    told: Told,
    /// Nobody types now, so that a key that is meant for the text answers no question.
    pub(crate) is_quiet: bool,
}

impl Joint {
    pub(crate) fn new(ctx: &egui::Context, style: NumberStyle) -> Self {
        totals::write_in(style);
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
        Self {
            ctx: ctx.clone(),
            style,
            tied: HashMap::new(),
            seen: None,
            places: Vec::new(),
            further,
            shares: Vec::new(),
            read_last,
            told: Told::default(),
            is_quiet: true,
        }
    }

    /// Has projects read in this way where they were last, as tests have no server.
    #[cfg(test)]
    pub(crate) fn read_by(&mut self, read_last: ReadLast) {
        self.read_last = read_last;
        self.tied.clear();
    }

    /// That of the document in use.
    fn here(&self) -> Option<&Tied> {
        self.tied.get(&self.seen?.0)
    }

    /// The tags of the project of the document in use, if it was read.
    pub(crate) fn tags(&self) -> Option<&[Tag]> {
        self.here()?.tags.as_deref()
    }

    pub(crate) fn overview(&self, doc: &Document) -> Overview {
        let Some(tied) = self.here() else {
            return Overview::default();
        };
        let numbers = tied.style(&self.style);
        let (left, codes) = self.to_check(doc, &numbers);
        let report = tied.followed.as_ref().map(|(.., report)| report);
        Overview {
            is_tied: report.is_some_and(|report| doc_cells::tied(doc, report, None).is_some()),
            numbers,
            others: tied.numbers.filter(|others| *others != numbers),
            to_check: left.len(),
            codes: codes.len(),
            ..tied.overview(&self.places)
        }
    }

    /// The numbers in the text that mean something else since the report was switched to `now`, and
    /// those in tables that were written anew but may be codes.
    pub(crate) fn to_check(&self, doc: &Document, now: &NumberStyle) -> (Vec<Check>, Vec<Check>) {
        let Some(before) = self.here().and_then(|tied| tied.before.as_ref()) else {
            return (Vec::new(), Vec::new());
        };
        let mut left = Typed::new(doc, &before.style, now).checks;
        left.retain(|check| before.left.contains(&check.text));
        let mut codes = Typed::switched_codes(doc, &before.style, now);
        codes.retain(|check| before.codes.contains(&check.text));
        (left, codes)
    }

    /// What to ask if the project of the document in use writes numbers and dates in another way
    /// than the report does. With `again`, also if someone was asked before.
    pub(crate) fn ask_numbers(
        &mut self,
        session: &mut Session,
        again: bool,
    ) -> Option<NumbersDialog> {
        let (id, rev) = self.seen?;
        if (id, rev) != (session.document_id(), session.rev()) {
            return None;
        }
        let tied = self.tied.get_mut(&id)?;
        let wanted = tied.numbers?;
        let now = tied.style(&self.style);
        let is_asked = tied.asked == Some(wanted);
        // In one that is protected nobody could agree.
        let is_closed = session.doc.settings.protection.is_some();
        if now == wanted || ((is_asked || is_closed) && !again) {
            return None;
        }
        // It says how since it was saved, which is no change that is followed.
        let report = doc_cells::report(&session.doc).ok()?;
        let waits = !self.is_quiet && !again;
        if waits && report.numbers.is_some() {
            return None;
        }
        let typed = Typed::new(&session.doc, &now, &wanted);
        // Nothing in it is written in one way or the other yet. An undo may take that back.
        if report.numbers.is_none() && typed.is_empty() {
            if let Err(why) = doc_cells::keep_numbers(&mut session.doc, wanted) {
                log::warn!("numbers: {why}");
            }
            self.seen = None;
            return None;
        }
        if waits {
            return None;
        }
        tied.asked = Some(wanted);
        let project = tied.project().map_or("", |project| project.name.as_str());
        Some(NumbersDialog::new(project, &now, wanted, &typed))
    }

    /// How numbers are written in the document in use.
    pub(crate) fn style(&self) -> NumberStyle {
        self.here()
            .map_or(self.style, |tied| tied.style(&self.style))
    }

    /// Notes that the document in use was switched from `before`, for what is left to look at.
    pub(crate) fn switched(&mut self, doc: &Document, before: NumberStyle, now: NumberStyle) {
        if let Some((id, _)) = self.seen
            && let Some(tied) = self.tied.get_mut(&id)
        {
            let texts = |checks: Vec<Check>| checks.into_iter().map(|check| check.text).collect();
            tied.before = Some(Before {
                style: before,
                left: texts(Typed::new(doc, &before, &now).checks),
                codes: texts(Typed::switched_codes(doc, &before, &now)),
            });
            tied.asked = Some(now);
        }
    }

    /// Once before each frame: shows what is new, and follows what each document has now.
    pub(crate) fn step(&mut self, app: &mut WordApp) {
        let session = &mut app.session;
        let here = session.document_id();
        self.tied.retain(|id, _| session.is_open(*id));
        let shares = network::shares();
        if self.shares != shares {
            self.shares = shares;
            for tied in self.tied.values_mut() {
                tied.allow(&self.shares);
            }
        }
        for id in session.documents().into_iter().map(|document| document.id) {
            let is_new = !self.tied.contains_key(&id);
            if is_new {
                match Tied::new(&self.ctx, self.style, self.read_last) {
                    Ok(mut tied) => {
                        tied.allow(&self.shares);
                        self.tied.insert(id, tied)
                    }
                    Err(why) => {
                        log::error!("cells: {why}");
                        continue;
                    }
                };
            }
            let Some(tied) = self.tied.get_mut(&id) else {
                continue;
            };
            tied.rest(id != here);
            let is_fresh = tied.hear();
            if id == here || !(is_new || is_fresh) {
                continue;
            }
            // One in another window, or that was opened behind this one.
            let done = session.with_document(id, |session| {
                if is_new {
                    opened::prepare(session);
                    tied.look(session);
                }
                tied.show(session);
            });
            if let Err(why) = done {
                log::warn!("cells: {why:?}");
            }
            for window in self
                .ctx
                .input(|input| input.raw.viewports.keys().copied().collect::<Vec<_>>())
            {
                self.ctx.request_repaint_of(window);
            }
            if is_new || is_fresh {
                // `here` is shown below all the same.
                tied.is_fresh = false;
            }
        }
        let Some(tied) = self.tied.get_mut(&here) else {
            return;
        };
        let is_first = tied.followed.is_none();
        // Saving a copy gives it another place, and is no change of the document.
        let is_same = self.seen == Some((here, session.rev()))
            && tied
                .followed
                .as_ref()
                .is_some_and(|held| held.1 == session.path);
        let is_fresh = std::mem::take(&mut tied.is_fresh);
        if let (Some(root), Some(project)) = (&tied.root, tied.project()) {
            recent::note(&ProjectRef {
                path: root.clone(),
                ..project.clone()
            });
        }
        if is_same && !is_fresh {
            looks::keep_plain(session, &mut tied.waiting);
            return;
        }
        let was = (self.seen.map(|(id, _)| id), tied.trouble.clone());
        let mut said = None;
        if is_same {
            tied.show(session);
        } else {
            if is_first {
                opened::prepare(session);
            }
            let from = tied.followed.as_ref().and_then(|held| held.1.clone());
            tied.look(session);
            commands::name_project(session, tied.project().map(|held| held.name.as_str()));
            tied.show(session);
            self.places = doc_cells::shown_places(&session.doc);
            let loss = loss(session.path.as_deref(), &self.places);
            let is_told = std::mem::replace(&mut tied.loss, loss) == loss && from == session.path;
            said = loss.filter(|_| !is_first && !is_told).map(str::to_owned);
        }
        looks::keep_plain(session, &mut tied.waiting);
        said = said
            .or_else(|| tied.news(&self.places))
            .or_else(|| tied.left_news());
        self.seen = Some((here, session.rev()));
        // Another document may have the same trouble.
        if was != (Some(here), tied.trouble.clone()) && tied.trouble.is_some() {
            said.clone_from(&tied.trouble);
        }
        if let Some(said) = said {
            app.status_long(said);
        }
    }

    /// Once after each frame: tells assistive programs of the cell that the caret came to.
    pub(crate) fn tell(&mut self, app: &WordApp, ctx: &egui::Context) {
        if app.active_viewport() != ctx.viewport_id() {
            return;
        }
        let session = &app.session;
        let now = (session.document_id(), session.rev());
        let at = match self.seen {
            // While it is typed in, and what the cells are is of before that, nothing is new.
            Some(seen) if seen.0 == now.0 && seen != now => return,
            Some(seen) if seen == now => doc_cells::at_caret(session),
            _ => None,
        };
        let tied = self.tied.get(&now.0);
        let at = at.map(|id| (now.0, id));
        self.told.tell(ctx, at, |id| tied?.told(id));
    }

    /// Once after each frame: selects the cell on the page that was clicked. For the word processor
    /// a cell is a character, and a click on it only puts the caret on one of its sides.
    pub(crate) fn click(&self, app: &mut WordApp, ctx: &egui::Context) -> Option<Clicked> {
        let click = app.canvas.text_click.take()?;
        if click.has_modifier || click.clicks > 2 {
            return None;
        }
        let Marks { view, mut cells } = self.marks(app, ctx, app.active_viewport())?;
        let under = cells.iter().rfind(|mark| mark.rect.contains(click.from))?;
        let cell = under.cell.clone()?;
        // From one line of it to another is a click too: part of a cell cannot be selected.
        cells.retain(|mark| mark.cell.as_ref() == Some(&cell));
        let (id, from) = cell;
        // While a header is edited the text is out of reach, and the other way round.
        let is_in_reach = app.session.sel.focus.story == from.story;
        if !is_in_reach || !cells.iter().any(|mark| mark.rect.contains(click.to)) {
            return None;
        }
        let mut to = from.clone();
        to.off += doc_cells::MARK;
        // The view goes to where the selection ends, and is not to move away from the mouse.
        let last = cells.last();
        let is_whole = last.is_some_and(|last| last.rect.bottom() <= view.bottom());
        let (anchor, focus) = if is_whole { (from, to) } else { (to, from) };
        app.session.set_selection(Selection { anchor, focus });
        Some(if click.clicks == 2 {
            let is_locked = self.here().is_some_and(|tied| tied.is_locked(&id));
            Clicked::Twice { is_locked }
        } else {
            Clicked::Once
        })
    }

    /// Where the cells are in the first window, in the order of the text.
    #[cfg(test)]
    pub(crate) fn rects(&self, app: &mut WordApp, ctx: &egui::Context) -> Vec<Rect> {
        let marks = self.marks(app, ctx, ViewportId::ROOT);
        let marks = marks.map_or_default(|marks| marks.cells);
        marks.into_iter().map(|mark| mark.rect).collect()
    }

    /// Once after each frame: marks the cells on the page. Nothing of it is in the document.
    pub(crate) fn mark(&self, app: &mut WordApp, ui: &egui::Ui) {
        // The document is that of the window in use, which need not be the first.
        let window = app.active_viewport();
        let is_here = window == ui.ctx().viewport_id();
        let now = (app.session.document_id(), app.session.rev());
        if !is_here && self.seen.is_some_and(|seen| seen.0 == now.0 && seen != now) {
            // It was just typed in. The marks stay until the next time, or they would blink.
            ui.ctx().request_repaint();
            return;
        }
        let marks = self.marks(app, ui.ctx(), window);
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

    /// The marks in `window`.
    fn marks(&self, app: &mut WordApp, ctx: &egui::Context, window: ViewportId) -> Option<Marks> {
        // Then something else is drawn in the place of the page.
        let is_covered = app.ui.backstage || app.session.md_source.is_some();
        let (id, rev) = self.seen?;
        if is_covered || id != app.session.document_id() {
            return None;
        }
        // It was just typed in, and the page shows that already. Without them the marks would blink.
        let is_old = rev != app.session.rev();
        let now = is_old.then(|| doc_cells::shown_places(&app.session.doc));
        let places = now.as_ref().unwrap_or(&self.places);
        let tied = self.here()?;
        let doc = &app.session.doc;
        let left = tied.left_in(doc);
        if places.is_empty() && left.is_empty() {
            return None;
        }
        let view = app.canvas.view_rect()?;
        let mouse = ctx.input_for(window, |input| input.pointer.hover_pos());
        // The menu opens next to the mouse, and what is said of the cell would cover it.
        let mouse = mouse.filter(|_| !app.canvas.context_menu_open);
        // With the white space hidden, headers are not on the page, though they have a place there.
        let look = &app.session.view;
        let is_cut = look.hide_white_space
            && look.mode == ViewMode::Print
            && app.session.sel.focus.story == StoryRef::Body;
        let places = places.iter().map(|(id, at)| (at, Ok(id)));
        let left = left.iter().map(|left| (&left.at, Err(*left)));
        let shown: Vec<_> = places
            .chain(left)
            .filter(|(at, _)| !(is_cut && is_edge(doc, at.story)))
            .collect();
        let layout = app.session.layout();
        let pages: Vec<usize> = app.canvas.page_rects().map(|(page, _)| page).collect();
        let mut cells = Vec::new();
        for (from, what) in shown {
            let mut to = from.clone();
            to.off += doc_cells::MARK;
            let doc = &app.session.doc;
            let on = |page: usize| {
                let rects = layout.selection_rects(doc, from, &to, page);
                if !rects.is_empty() {
                    return rects;
                }
                // One without a value has no place of its own, but the caret has one there.
                let caret = layout.caret_on(from, page);
                let at = |caret: Caret| {
                    let size = (caret.width, caret.height);
                    (
                        caret.page,
                        PageRect::new(caret.x, caret.top, size.0, size.1),
                    )
                };
                caret.into_iter().map(at).collect()
            };
            let rects: Vec<_> = if from.story == StoryRef::Body {
                on(app.session.page_hint)
            } else {
                // A header is on many pages, and each time only that of one is told.
                let on = |page: &usize| {
                    let page = *page;
                    on(page).into_iter().filter(move |(on, _)| *on == page)
                };
                pages.iter().flat_map(on).collect()
            };
            let (fill, border, least) = match what {
                Ok(id) => tied.look_of(id),
                Err(_) => (OLD, OLD_BORDER, LEAST),
            };
            let mut previous: Option<usize> = None;
            for (page, rect) in rects {
                let corners = [(rect.x, rect.y), (rect.x + rect.w, rect.y + rect.h)];
                let [a, b] = corners.map(|(x, y)| canvas::page_to_screen(app, page, x, y));
                let (Some(a), Some(b)) = (a, b) else {
                    continue;
                };
                let rect = Rect::from_min_size(a, (b - a).max(Vec2::new(least, 0.)));
                if rect.intersects(view) {
                    let said = mouse.filter(|at| rect.contains(*at));
                    let above = previous
                        .and_then(|ix| cells.get_mut(ix))
                        .filter(|above: &&mut Mark| is_next_line(above.rect, rect));
                    let above = above.map(|above| {
                        above.joins[1] = Some(rect.x_range());
                        above.rect.x_range()
                    });
                    previous = Some(cells.len());
                    cells.push(Mark {
                        rect,
                        cell: what.ok().map(|id| (id.clone(), from.clone())),
                        joins: [above, None],
                        fill,
                        border,
                        is_dashed: fill == OLD,
                        said: said.and_then(|_| match what {
                            Ok(id) => tied.about(id),
                            Err(left) => {
                                let (what, why) = about_left(left);
                                Some((what, Some(why)))
                            }
                        }),
                    });
                }
            }
        }
        Some(Marks { view, cells })
    }
}

/// Whether `story` is a header or a footer.
fn is_edge(doc: &Document, story: StoryRef) -> bool {
    let StoryRef::Part(id) = story else {
        return false;
    };
    let part = doc.parts.get(&id);
    part.is_some_and(|part| matches!(part.kind, PartKind::Header | PartKind::Footer))
}

impl Tied {
    /// The totals that were left, where they were a moment ago, unless there is something else now.
    fn left_in(&self, doc: &Document) -> Vec<&Left> {
        let is_there = |left: &&Left| {
            let object = doc
                .para_at(&left.at)
                .and_then(|para| para.object_at(left.at.off));
            matches!(object, Some(InlineObject::Field { instr, .. }) if *instr == left.formula)
        };
        self.left.iter().filter(is_there).collect()
    }

    fn new(ctx: &egui::Context, style: NumberStyle, read_last: ReadLast) -> std::io::Result<Self> {
        let (tell, updates) = channel();
        let ctx = ctx.clone();
        let live = Live::start_with(style, read_last, move |update| {
            // It is only gone once the document is.
            let _ = tell.send(update);
            ctx.request_repaint();
        })?;
        Ok(Self {
            live,
            updates,
            rests: false,
            followed: None,
            number: 0,
            now: Vec::new(),
            known: None,
            kept: Vec::new(),
            at: HashMap::new(),
            tags: None,
            named: None,
            root: None,
            numbers: None,
            asked: None,
            before: None,
            away: None,
            damaged: Vec::new(),
            elsewhere: None,
            said: Said::default(),
            is_fresh: false,
            loss: None,
            formulas: HashMap::new(),
            trouble: None,
            waiting: None,
            left: Vec::new(),
        })
    }

    fn rest(&mut self, rests: bool) {
        if std::mem::replace(&mut self.rests, rests) != rests {
            self.live.rest(rests);
        }
    }

    /// Looks for the project on these shares too.
    fn allow(&mut self, shares: &[String]) {
        self.live.allow(shares.to_vec());
        let is_wanted = self.followed.as_ref().is_some_and(|(_, place, report)| {
            let project = report.project.as_ref();
            project.is_some_and(|project| may_read(&project.path, place.as_slice(), shares))
        });
        if self.away == Some(Gone::Remote) && is_wanted {
            // A server can take a while. Until then there is more to come.
            self.kept = std::mem::take(&mut self.now);
        }
    }

    /// The share that the project is on, if it was not looked at for that.
    fn share(&self) -> Option<String> {
        let project = self.project().filter(|_| self.away == Some(Gone::Remote))?;
        share_of(&project.path)
    }

    /// Takes what came in. Whether there is something to show.
    fn hear(&mut self) -> bool {
        let mut is_new = false;
        for update in self.updates.try_iter() {
            if update.report == self.number {
                self.now = update.cells;
                self.at = places_in(&self.now);
                self.tags = Some(update.tags);
                self.named = Some(update.places);
                self.root = update.root;
                self.numbers = update.numbers;
                self.away = update.away;
                self.damaged = update.damaged;
                self.elsewhere = update.elsewhere;
                is_new = true;
            }
        }
        if is_new {
            self.know();
            self.is_fresh = true;
        }
        self.is_fresh
    }

    /// Remembers what came in, for the time after an undo.
    fn know(&mut self) {
        self.known = self.followed.as_ref().map(|(.., report)| Known {
            report: report.clone(),
            cells: self.now.clone(),
            tags: self.tags.clone().unwrap_or_default(),
            places: self.named.clone().unwrap_or_default(),
        });
    }

    /// The fill and the border of a cell, and its least width.
    fn look_of(&self, id: &str) -> (Color32, Color32, f32) {
        let shown = self.shown(id);
        let fill = match (shown.and_then(|cell| cell.gone), self.formulas.get(id)) {
            (Some(_), _) | (None, None) => OLD,
            (None, Some(true)) => WORKED_OUT,
            (None, Some(false)) => LINKED,
        };
        let is_missing = shown.is_some_and(|cell| cell.missing);
        let has_fault = shown.is_some_and(|cell| matches!(cell.held.value, Value::Fault(_)));
        let border = match (is_missing || has_fault, fill) {
            (true, _) => MISSING,
            (false, OLD) => OLD_BORDER,
            _ => BORDER,
        };
        let least = if is_missing { LEAST_MISSING } else { LEAST };
        (fill, border, least)
    }

    /// How numbers are written in the report, which is as `here` unless it says so.
    fn style(&self, here: &NumberStyle) -> NumberStyle {
        let report = self.followed.as_ref().map(|(.., report)| report);
        report.map_or(*here, |report| report.style(here))
    }

    fn project(&self) -> Option<&ProjectRef> {
        let (.., report) = self.followed.as_ref()?;
        report.project.as_ref()
    }

    /// What to say of the cells at `places` once some of them have an old value.
    fn news(&mut self, places: &[(String, Pos)]) -> Option<String> {
        if self.now.is_empty() {
            return None;
        }
        let is_in = |cell: &&Shown| places.iter().any(|(id, _)| *id == cell.id);
        let old = self.now.iter().filter(|cell| cell.gone.is_some());
        let count = old.filter(is_in).count();
        if std::mem::replace(&mut self.said.has_old, count > 0) || count == 0 {
            return None;
        }
        let (cells, show) = if count == 1 {
            ("cell", "shows")
        } else {
            ("cells", "show")
        };
        let what = match (&self.elsewhere, self.project()) {
            (Some(around), Some(project)) => format!(
                "what is in “{}”, not in “{}”, where this report is",
                project.name, around.project.name
            ),
            _ => "the last value that was known".to_owned(),
        };
        let network = self.share().map_or_else(String::new, |share| {
            format!(" The project is on the network, in {share}, and is not connected yet.")
        });
        Some(format!(
            "{count} {cells} {show} {what}.{network} On the Slide tab, click the project to see \
             more."
        ))
    }

    /// What to say once a total could not be worked out.
    fn left_news(&mut self) -> Option<String> {
        let count = self.left.len();
        if std::mem::replace(&mut self.said.has_left, count > 0) || count == 0 {
            return None;
        }
        let what = if count == 1 {
            "1 total in a table keeps its last value, as it".to_owned()
        } else {
            format!("{count} totals in tables keep their last value, as they")
        };
        Some(format!(
            "{what} cannot be worked out here. On the Slide tab, click the project to see more."
        ))
    }

    /// The project that the report lies in, if its cells at `ids` come from another.
    fn around(&self, ids: &[&String]) -> Option<Around> {
        let around = self.elsewhere.as_ref()?;
        let (.., report) = self.followed.as_ref()?;
        let of_project = report.cells.iter().filter(|cell| cell.is_of_project());
        let of_project: HashSet<&String> = of_project.map(|cell| &cell.id).collect();
        let known: HashSet<&String> = around.cells.iter().collect();
        Some(Around {
            project: around.project.clone(),
            cells: ids.iter().filter(|id| of_project.contains(*id)).count(),
            known: ids.iter().filter(|id| known.contains(*id)).count(),
        })
    }

    fn overview(&self, places: &[(String, Pos)]) -> Overview {
        // One that was deleted is still in the record, as undo may bring it back.
        let mut seen = HashSet::new();
        let ids = places.iter().map(|(id, _)| id);
        let ids: Vec<&String> = ids.filter(|id| seen.insert(*id)).collect();
        // This is asked for each frame while the dialog is open, so they are only numbered once.
        let report = self.followed.as_ref().map(|(.., report)| report);
        let names = report.map_or_default(Report::names);
        let name_of = |id: &str| names.get(id).cloned();
        let look_at = ids.iter().filter_map(|id| {
            let shown = self.shown(id);
            // Of one that a rule hides nothing is wrong.
            let is_right = |cell: &Shown| {
                let has_fault = matches!(cell.held.value, Value::Fault(_));
                cell.gone.is_none() && !cell.missing && !has_fault && !is_long(cell)
            };
            let is_wrong = match shown {
                Some(cell) => !is_right(cell),
                None => self.trouble.is_some() || !self.formulas.contains_key(*id),
            };
            if !is_wrong {
                return None;
            }
            let (what, why) = self.about_by(id, &name_of)?;
            // In another project there is nothing to link to.
            let own = shown.filter(|shown| shown.gone != Some(Gone::Elsewhere));
            let lost = own.map_or_else(Vec::new, |shown| shown.lost.clone());
            Some(Look {
                id: (*id).clone(),
                what,
                why: why.unwrap_or_default(),
                lost: if self.is_locked(id) { Vec::new() } else { lost },
                total: None,
            })
        });
        let left = self.left.iter().map(|left| {
            let (what, why) = about_left(left);
            Look {
                id: String::new(),
                what,
                why,
                lost: Vec::new(),
                total: Some(left.at.clone()),
            }
        });
        Overview {
            project: self.project().cloned(),
            is_read: self.now.len() == self.formulas.len(),
            cells: ids.len(),
            look_at: look_at.chain(left).collect(),
            is_away: matches!(self.away, Some(Gone::Project | Gone::Remote))
                && self.project().is_some(),
            share: self.share(),
            around: self.around(&ids),
            ..Overview::default()
        }
    }

    fn is_locked(&self, id: &str) -> bool {
        let report = self.followed.as_ref().map(|(.., report)| report);
        report
            .and_then(|report| report.cell(id))
            .is_some_and(|cell| cell.locked)
    }

    fn shown(&self, id: &str) -> Option<&Shown> {
        self.now.get(*self.at.get(id)?)
    }

    /// What there is to say about a cell: what it is made of, and why its value is old.
    fn about(&self, id: &str) -> Option<(String, Option<String>)> {
        self.about_by(id, &|id| {
            let (.., report) = self.followed.as_ref()?;
            report.name(id)
        })
    }

    /// As [`Self::about`], where `name_of` tells what formulas call a cell.
    fn about_by(
        &self,
        id: &str,
        name_of: &dyn Fn(&str) -> Option<String>,
    ) -> Option<(String, Option<String>)> {
        if let Some(trouble) = &self.trouble {
            return Some((trouble.clone(), None));
        }
        if !self.formulas.contains_key(id) {
            let what = "This cell is not linked in this report.";
            let why = "It was probably copied from another one. Make it again to link it.";
            return Some((what.into(), Some(why.into())));
        }
        let shown = self.shown(id)?;
        // One that must be filled in is so, but with something wrong.
        let bad = fault(shown, self.formulas.get(id) == Some(&true));
        let bad = bad.or_else(|| shown.missing.then(|| NOT_FILLED.to_owned()));
        let why = match shown.gone {
            Some(gone) => {
                let why = self.why(shown, gone, name_of);
                Some(bad.map_or_else(|| why.clone(), |bad| format!("{bad} {why}")))
            }
            None if bad.is_some() => bad,
            None if shown.hidden => Some(HIDDEN.to_owned()),
            None if is_long(shown) => Some(LONG.to_owned()),
            None => None,
        };
        Some((named(shown, name_of), why))
    }

    /// What a cell is for who does not see its border: what it is made of, whether it is locked, and
    /// what is wrong with it. `None` as long as that is not known.
    fn told(&self, id: &str) -> Option<String> {
        let (what, why) = self.about(id)?;
        let is_of = match self.formulas.get(id) {
            Some(true) => "Formula cell: ",
            Some(false) => "Linked cell: ",
            None => "",
        };
        let locked = if self.is_locked(id) { ". Locked" } else { "" };
        let why = why.map_or_else(String::new, |why| format!(". {why}"));
        Some(format!("{is_of}{what}{locked}{why}"))
    }

    fn why(&self, shown: &Shown, gone: Gone, name_of: &dyn Fn(&str) -> Option<String>) -> String {
        let project = self.project();
        let name = project.map_or("", |project| project.name.as_str());
        let why = match gone {
            Gone::Project => {
                let path = project.map(|project| project.path.display().to_string());
                let path = path.unwrap_or_default();
                format!(
                    "The project “{name}” was not found. It was last in {path}. If it is \
                     somewhere else now, click it on the Slide tab, and then “Find the project…”."
                )
            }
            Gone::Remote => format!(
                "The project “{name}” is on the network, in {}, and is not connected yet. To \
                 connect to it, click it on the Slide tab.",
                self.share().unwrap_or_default()
            ),
            Gone::Unreadable if self.damaged.is_empty() => format!(
                "The project “{name}” cannot be read now. One of its files may be damaged, in use \
                 or out of reach. Slide Reports tries again by itself."
            ),
            Gone::Unreadable => format!(
                "In the project “{name}”, this cannot be read: {}. It may be damaged, or made by a \
                 newer version of Slide.",
                self.damaged.join(", ")
            ),
            Gone::Newer => format!(
                "The project “{name}” was made or changed by a newer version of Slide. Update \
                 Slide Reports, or start it again if you just did."
            ),
            Gone::Elsewhere => return self.why_elsewhere(name),
            Gone::List => format!("The checklist is no longer in the project “{name}”."),
            gone => reason(gone).to_owned(),
        };
        let other = shown.gone_at.as_ref().filter(|at| **at != shown.id);
        let other = other.and_then(|at| self.shown(at));
        let is_formula = self.formulas.get(&shown.id) == Some(&true);
        let lost = shown.lost.iter().filter(|_| is_formula);
        let mut with: Vec<String> = lost.map(|lost| lost.name.clone()).collect();
        with.extend(other.map(|other| named(other, name_of)));
        let from = if with.is_empty() {
            String::new()
        } else {
            format!("It works with {}. ", with.join(", "))
        };
        // Nothing is linked elsewhere unless someone wants that.
        let stands = shown.lost.iter().any(|lost| lost.now.is_some()) && !self.is_locked(&shown.id);
        let then = if stands {
            " Another cell stands there now: Edit Cell can link to it."
        } else {
            ""
        };
        format!("{from}{why} This is the last value that was known.{then}")
    }

    /// Of a cell that comes from the project `name`, while the report is in another.
    fn why_elsewhere(&self, name: &str) -> String {
        let around = self.elsewhere.as_ref();
        let around = around.map_or("", |around| around.project.name.as_str());
        let away = if self.away.is_some() {
            " That cannot be read now, so this is the last value that was known."
        } else {
            ""
        };
        format!(
            "This comes from the project or library “{name}”, not from “{around}”, where this \
             report is.{away} To link it here, click “{name}” on the Slide tab."
        )
    }

    /// Shows the values in the document, which is the one in use for now.
    fn show(&mut self, session: &mut Session) {
        let is_read = !self.now.is_empty();
        doc_cells::show(
            session,
            if is_read { &self.now } else { &self.kept },
            self.tags.as_deref(),
            self.named.as_deref(),
        );
        self.left = totals::show_all(session).1;
        let Some(root) = &self.root else {
            return;
        };
        // Of several copies of a project it is this one, also if the report goes elsewhere.
        if let Some((.., report)) = &mut self.followed
            && let Some(project) = &mut report.project
            && project.path != *root
        {
            project.path.clone_from(root);
            doc_cells::keep_place(session, root);
        }
    }

    fn look(&mut self, session: &Session) {
        let read = doc_cells::report(&session.doc);
        self.trouble = read.as_ref().err().cloned();
        let mut report = read.unwrap_or_default();
        report.order = Some(doc_cells::order(&session.doc, &report));
        let mut bare = report.clone();
        bare.tags.clear();
        bare.places.clear();
        for cell in &mut bare.cells {
            cell.last = Held::default();
            cell.plain.clear();
            cell.worn = None;
            cell.label.clear();
        }
        let followed = (session.document_id(), session.path.clone(), bare);
        if self.followed.as_ref() == Some(&followed) {
            return;
        }
        let bare = &followed.2;
        let formulas = report.cells.iter().map(|cell| {
            let is_formula = matches!(cell.kind, Kind::Formula { .. });
            (cell.id.clone(), is_formula)
        });
        self.formulas = formulas.collect();
        self.now.clear();
        (self.tags, self.named, self.root) = (None, None, None);
        self.numbers = None;
        (self.away, self.elsewhere) = (None, None);
        self.damaged.clear();
        let known = self.known.as_ref();
        self.kept = known.map_or_default(|known| known.give(&mut report, bare));
        // The project that the report is in, before the place where it was last.
        let places = session.path.iter().cloned().collect();
        self.number = self.live.follow(report, places);
        self.followed = Some(followed);
    }
}

/// What there is to say about a total that was left: what it is, and why.
fn about_left(left: &Left) -> (String, String) {
    let what = format!("The total {}", left.formula.trim());
    let why = format!(
        "This is its last value. It does not follow the table, as {}.",
        left.why
    );
    (what, why)
}

/// Where each cell is among those that are shown.
fn places_in(shown: &[Shown]) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for (at, cell) in shown.iter().enumerate() {
        out.entry(cell.id.clone()).or_insert(at);
    }
    out
}

/// What a cell is, after what formulas call it: `R1: Planning · PLA-103`.
fn named(shown: &Shown, name_of: &dyn Fn(&str) -> Option<String>) -> String {
    match name_of(&shown.id) {
        Some(name) => format!("{name}: {}", shown.label),
        None => shown.label.clone(),
    }
}

/// Whether `rect` is on the line right below `above`, with some of it under that.
fn is_next_line(above: Rect, rect: Rect) -> bool {
    (above.bottom() - rect.top()).abs() < 1.
        && above.left() < rect.right()
        && rect.left() < above.right()
}

/// The parts of an edge that the next line of the same cell leaves open.
fn without(edge: Rangef, join: Option<Rangef>) -> Vec<Rangef> {
    let Some(join) = join else {
        return vec![edge];
    };
    let parts = [
        Rangef::new(edge.min, join.min.min(edge.max)),
        Rangef::new(join.max.max(edge.min), edge.max),
    ];
    parts.into_iter().filter(|part| part.span() > 1.).collect()
}

/// Draws a line from one point to another.
fn line(painter: &egui::Painter, ends: [Pos2; 2], stroke: Stroke, is_dashed: bool) {
    if is_dashed {
        painter.extend(egui::Shape::dashed_line(&ends, stroke, DASH, GAP));
    } else {
        painter.line_segment(ends, stroke);
    }
}

impl Marks {
    fn paint(&self, ui: &egui::Ui) {
        let painter = ui.painter().with_clip_rect(self.view);
        for cell in &self.cells {
            let stroke = Stroke::new(1., cell.border);
            if cell.joins == [None, None] && !cell.is_dashed {
                painter.rect(cell.rect, 2., cell.fill, stroke, StrokeKind::Outside);
                continue;
            }
            painter.rect_filled(cell.rect, 0., cell.fill);
            for x in [cell.rect.left() - 0.5, cell.rect.right() + 0.5] {
                let ends = [cell.rect.top(), cell.rect.bottom()].map(|y| Pos2::new(x, y));
                line(&painter, ends, stroke, cell.is_dashed);
            }
            let edges = [cell.rect.top() - 0.5, cell.rect.bottom() + 0.5];
            for (y, join) in edges.into_iter().zip(cell.joins) {
                for part in without(cell.rect.x_range(), join) {
                    let ends = [part.min, part.max].map(|x| Pos2::new(x, y));
                    line(&painter, ends, stroke, cell.is_dashed);
                }
            }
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
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;
    use crate::testing::{Client, Window, me};

    fn shown(id: &str, label: &str, gone: Option<Gone>, at: Option<&str>) -> Shown {
        Shown {
            id: id.into(),
            text: "1".into(),
            held: Held::default(),
            label: label.into(),
            gone,
            lost: Vec::new(),
            gone_at: at.map(str::to_owned),
            hidden: false,
            missing: false,
            look: None,
        }
    }

    #[test]
    fn a_cell_on_many_lines_has_one_border() {
        let line = |x0: f32, x1: f32, y: f32| {
            Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + 10.))
        };
        assert!(is_next_line(line(50., 100., 0.), line(0., 90., 10.2)));
        // It begins at the end of a line and ends before that on the next.
        assert!(!is_next_line(line(50., 100., 0.), line(0., 40., 10.)));
        // The next page.
        assert!(!is_next_line(line(50., 100., 0.), line(0., 90., 30.)));
        let edge = Rangef::new(0., 90.);
        assert_eq!(without(edge, None), [edge]);
        let open = without(edge, Some(Rangef::new(50., 100.)));
        assert_eq!(open, [Rangef::new(0., 50.)]);
        assert!(without(edge, Some(edge)).is_empty());
    }

    /// Goes on until `is_done`, as the window does.
    fn go_on(joint: &mut Joint, app: &mut WordApp, is_done: impl Fn(&mut WordApp) -> bool) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !is_done(app) {
            assert!(std::time::Instant::now() < until, "nothing came");
            joint.step(app);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn a_report_that_is_not_in_use_shows_new_values_too() {
        let mut session = Session::new(wordcraft_doc::Document::from_text("One "));
        commands::add_to(&mut session);
        let mut cell = reports_cells::Cell::new(
            "a".into(),
            String::new(),
            Kind::Formula {
                formula: "=1+1".into(),
            },
        );
        let add = |session: &mut Session, cell: &reports_cells::Cell| {
            let params = doc_cells::to_put(cell, None, "?", true);
            session.run(commands::PUT, &params).unwrap();
        };
        add(&mut session, &cell);
        let first = session.document_id();
        session.run("file.new", &serde_json::json!({})).unwrap();
        cell.kind = Kind::Formula {
            formula: "=2+3".into(),
        };
        add(&mut session, &cell);
        let second = session.document_id();
        assert_ne!(first, second);
        let mut app = WordApp::new(session, wordcraft_ui_egui::Services::default());
        let mut joint = Joint::new(&egui::Context::default(), NumberStyle::default());
        go_on(&mut joint, &mut app, |app| {
            [(first, "2"), (second, "5")].iter().all(|(id, value)| {
                let text = |session: &mut Session| session.doc.shown_text(StoryRef::Body);
                app.session
                    .with_document(*id, text)
                    .unwrap()
                    .contains(value)
            })
        });
        assert_eq!(app.session.document_id(), second);
        assert_eq!(joint.tied.len(), 2);
        app.session.close_document(second).unwrap();
        joint.step(&mut app);
        assert_eq!(joint.tied.len(), 1);
    }

    /// The marks of the cells on the page now.
    fn marked(window: &mut Window) -> Vec<Mark> {
        window.settle();
        let ctx = window.ctx.clone();
        let app = &mut window.app;
        let marks = app.joint.marks(&mut app.word, &ctx, ViewportId::ROOT);
        marks.map_or_default(|marks| marks.cells)
    }

    fn report_of(client: &Client) -> Window {
        let mut window = Window::new();
        window.save_as(&client.report());
        window
    }

    #[test]
    fn cells_are_marked_where_they_are_on_the_page() {
        let client = Client::new();
        let mut window = report_of(&client);
        assert!(marked(&mut window).is_empty());
        window.write("Sales: ");
        window.link("2400");
        window.wait("the value", |window| window.overview().is_read);
        let marks = marked(&mut window);
        let [link] = marks.as_slice() else {
            panic!("{marks:?}")
        };
        assert_eq!((link.fill, link.border), (LINKED, BORDER));
        assert!(link.rect.width() > 10. && link.said.is_none(), "{link:?}");
        let link = link.rect;

        window.ask("slide.insert");
        window.write("R1*2");
        window.click("Insert");
        window.wait("the result", |window| window.overview().is_read);
        let marks = marked(&mut window);
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].fill, marks[1].fill), (LINKED, WORKED_OUT));
        assert!(marks[1].rect.left() >= marks[0].rect.right() - 1.);

        // The mouse over one says what it is.
        window.point_at(link.center());
        window.settle();
        assert!(window.shows("Receivables · "), "what it is linked to");
        // A right click there offers what there is to do with a cell.
        for pressed in [true, false] {
            window.step(vec![egui::Event::PointerButton {
                pos: link.center(),
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        window.settle();
        assert!(window.has("Edit Cell…") && !window.has("Edit Field…"));
        // What was said of the cell does not cover the menu.
        assert!(!window.shows("Receivables · "));
        window.press(egui::Key::Escape);
        window.point_at(link.left_bottom() + Vec2::new(0., 200.));
        window.settle();
        assert!(!window.shows("Receivables · "));
        // Nothing is marked over what is in the place of the page.
        window.app.word.ui.backstage = true;
        assert!(marked(&mut window).is_empty());
    }

    #[test]
    fn an_empty_cell_that_must_be_filled_in_is_seen() {
        let client = Client::new();
        let mut window = report_of(&client);
        window.link("PLA-103  Is it listed?  →  —");
        window.wait("the value", |window| window.overview().is_read);
        let least = marked(&mut window)[0].rect.width();
        assert!((LEAST..LEAST_MISSING).contains(&least), "{least}");
        window.ask("slide.properties");
        window.click_box("Must be filled in");
        window.click("Change");
        window.wait("the mark", |window| !window.overview().look_at.is_empty());
        let marks = marked(&mut window);
        assert_eq!(marks[0].border, MISSING);
        assert!(marks[0].rect.width() >= LEAST_MISSING);
        assert_eq!(window.overview().look_at[0].why, NOT_FILLED);
    }

    #[test]
    fn a_cell_without_a_result_needs_a_look() {
        let client = Client::new();
        let mut window = report_of(&client);
        window.link("2400");
        window.ask("slide.insert");
        window.write("100/R1");
        window.click("Insert");
        window.wait("the values", |window| window.overview().is_read);
        assert!(window.overview().look_at.is_empty());
        client.write("B1", "0");
        window.wait("the fault", |window| window.text().contains("#DIV/0!"));
        let mut overview = window.overview();
        let look = overview.look_at.remove(0);
        assert!(look.why.starts_with("#DIV/0!: it divides"), "{}", look.why);
        assert_eq!(marked(&mut window)[1].border, MISSING);
        window.ask("slide.project");
        assert!(!window.shows("up to date."));
        // It is filled in, but with that.
        window.click("Close");
        window.ask("slide.properties");
        window.click_box("Must be filled in");
        window.click("Change");
        window.wait("the values", |window| window.overview().is_read);
        assert_eq!(window.overview().look_at, [look]);
    }

    #[test]
    fn old_values_are_seen_without_colors_and_said_once() {
        let client = Client::new();
        let mut window = report_of(&client);
        window.link("2400");
        window.write(" ");
        window.link("5%");
        window.wait("the values", |window| window.overview().is_read);
        assert!(marked(&mut window).iter().all(|mark| !mark.is_dashed));
        let table = std::slice::from_ref(&client.table);
        arke_project::delete_steps(&client.path, table, &me()).unwrap();
        window.wait("the cells to go", |window| {
            window.overview().look_at.len() == 2
        });
        let marks = marked(&mut window);
        assert!(marks.iter().all(|mark| mark.is_dashed));
        assert!(marks.iter().all(|mark| mark.border == OLD_BORDER));
        let said = "2 cells show the last value that was known.";
        assert!(window.shows(said));
        window.app.word.status_long("Something else");
        window.run("text.insert", serde_json::json!({"text": "More"}));
        window.link("PLA-101  Name of the client  →  Alpha");
        window.wait("the values", |window| window.overview().is_read);
        assert!(!window.shows(said) && !window.shows("cells show the last value"));
    }

    #[test]
    fn a_report_follows_what_is_done_in_slide() {
        let client = Client::new();
        let mut window = report_of(&client);
        window.link("PLA-101  Name of the client  →  Alpha");
        window.write(" / ");
        window.link("2400");
        window.save_as(&client.report());
        client.say(&client.text, "Beta");
        client.write("B1", "2500");
        window.wait("both values", |window| window.text() == "Beta / 2500");
        assert!(!window.app.word.session.dirty, "that is nothing to save");
        let undone = window.run("edit.undo", serde_json::json!({}));
        assert_ne!(window.text(), "Alpha / 2400", "{undone}");
        window.run("edit.redo", serde_json::json!({}));

        // A step that goes leaves its last value, and the report says so.
        let gone = std::slice::from_ref(&client.text);
        arke_project::delete_steps(&client.path, gone, &me()).unwrap();
        window.wait("the step to go", |window| {
            !window.overview().look_at.is_empty()
        });
        assert_eq!(window.text(), "Beta / 2500");
        let overview = window.overview();
        assert_eq!((overview.cells, overview.look_at.len()), (2, 1));
        assert!(
            overview.look_at[0]
                .why
                .contains("no longer in the checklist")
        );
        assert_eq!(marked(&mut window)[0].fill, OLD);
    }

    #[test]
    fn a_project_that_is_away_comes_back() {
        let client = Client::new();
        let place = tempfile::tempdir().unwrap();
        let mut window = Window::new();
        window.save_as(&client.report());
        window.link("2400");
        // The report goes elsewhere, and finds its project where it was.
        window.save_as(&place.path().join("elsewhere.slidereport"));
        client.write("B1", "2500");
        window.wait("the value", |window| window.text() == "2500");
        let away = client.dir.path().join("Away");
        // Another program may look at the folder just then.
        let moved = |from: &std::path::Path, to: &std::path::Path| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while let Err(why) = std::fs::rename(from, to) {
                assert!(std::time::Instant::now() < until, "{why}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        moved(&client.root, &away);
        window.wait("the project to go", |window| {
            !window.overview().look_at.is_empty()
        });
        assert_eq!(window.text(), "2500");
        let why = window.overview().look_at.remove(0).why;
        assert!(why.contains("“Client” was not found"), "{why}");
        moved(&away, &client.root);
        client.write("B1", "2600");
        window.wait("the project to come back", |window| {
            window.text() == "2600" && window.overview().look_at.is_empty()
        });
    }

    #[test]
    fn an_undo_does_not_bring_back_an_old_value() {
        let client = Client::new();
        let mut window = report_of(&client);
        window.link("2400");
        window.write(" ");
        window.link("5%");
        client.write("B1", "2500");
        window.wait("the value", |window| window.text() == "2500 5%");
        for (command, text) in [("edit.undo", "2500 "), ("edit.redo", "2500 5%")] {
            window.app.word.run(command, serde_json::json!({})).unwrap();
            // The project was not looked at again yet, and that can take long.
            window.step(Vec::new());
            assert_eq!(window.text(), text);
        }

        // Nor once the project is out of reach.
        let place = tempfile::tempdir().unwrap();
        window.save_as(&place.path().join("elsewhere.slidereport"));
        window.wait("the project", |window| window.overview().is_read);
        std::fs::remove_dir_all(&client.root).unwrap();
        window.wait("the project to go", |window| {
            !window.overview().look_at.is_empty()
        });
        window.ask("edit.undo");
        window.wait("the last value", |window| window.overview().is_read);
        assert_eq!(window.text(), "2500 ");
    }

    #[test]
    fn a_deleted_cell_comes_back_with_its_value_while_the_project_is_away() {
        let client = Client::new();
        let place = tempfile::tempdir().unwrap();
        let mut window = report_of(&client);
        window.link("2400");
        window.write(" ");
        window.save_as(&place.path().join("elsewhere.slidereport"));
        window.wait("the project", |window| window.overview().is_read);
        std::fs::remove_dir_all(&client.root).unwrap();
        window.wait("the project to go", |window| {
            !window.overview().look_at.is_empty()
        });
        for back in ["edit.undo", "edit.paste"] {
            window
                .app
                .word
                .session
                .run("select.all", &serde_json::json!({}))
                .unwrap();
            window
                .app
                .word
                .session
                .run("edit.cut", &serde_json::json!({}))
                .unwrap();
            window.wait("no cell", |window| {
                window.overview().is_read && window.overview().cells == 0
            });
            // The cells are read anew for another place, now without this one's value.
            let name = format!("{back}.slidereport");
            window.save_as(&place.path().join(name));
            window.wait("no cell", |window| window.overview().is_read);
            for _ in 0..20 {
                window.step(Vec::new());
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            window
                .app
                .word
                .session
                .run(back, &serde_json::json!({}))
                .unwrap();
            window.step(Vec::new());
            assert_eq!(window.text(), "2400 ", "{back}");
            window.wait("the last value", |window| window.overview().is_read);
            assert_eq!(window.text(), "2400 ", "{back}");
        }
    }

    #[test]
    fn the_marks_do_not_blink_while_someone_types() {
        let client = Client::new();
        let mut window = report_of(&client);
        window.link("2400");
        window.wait("the value", |window| window.overview().is_read);
        let mut marks = |events| {
            let boxes = window.boxes(events).into_iter();
            boxes.filter(|(_, fill)| *fill == LINKED).count()
        };
        assert_eq!(marks(Vec::new()), 1);
        for _ in 0..3 {
            assert_eq!(marks(vec![egui::Event::Text("x".into())]), 1);
        }
    }

    #[test]
    fn a_format_that_holds_no_cells_is_said() {
        let client = Client::new();
        let dir = tempfile::tempdir().unwrap();
        let mut window = Window::new();
        window.write("No cells");
        window.save_as(&dir.path().join("plain.docx"));
        window.save_as(&dir.path().join("plain.rtf"));
        assert!(!window.shows("Rich Text files cannot hold cells"));
        let mut window = window.again(&[]);
        window.save_as(&client.report());
        window.link("2400");
        window.save_as(&dir.path().join("cells.rtf"));
        window.wait("the warning", |window| {
            window.shows("Rich Text files cannot hold cells")
        });

        // In an OpenDocument file it depends on where they are, also of those that come later.
        let mut window = window.again(&[]);
        window.save_as(&client.report());
        window.link("2400");
        window.save_as(&dir.path().join("cells.odt"));
        let warning = "OpenDocument files can hold cells in the text";
        assert!(!window.shows(warning));
        window.ask("insert.createHeader");
        window.link("5%");
        window.wait("the warning", |window| window.shows(warning));
    }

    #[test]
    fn a_cell_says_what_it_is_and_why_it_is_old() {
        let mut joint =
            Tied::new(&egui::Context::default(), NumberStyle::default(), read_last).unwrap();
        let project = ProjectRef {
            id: "p".into(),
            name: "Client".into(),
            path: "somewhere".into(),
        };
        let report = Report {
            project: Some(project),
            ..Report::default()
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
        joint.at = places_in(&joint.now);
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
        assert!(why.contains("Find the project…"));
        joint.now[2].gone = Some(Gone::Unreadable);
        let why = joint.about("c").unwrap().1.unwrap();
        assert!(why.contains("tries again") && !why.contains("password"));
        joint.damaged = vec!["Loans".into()];
        let why = joint.about("c").unwrap().1.unwrap();
        assert!(why.contains("this cannot be read: Loans."), "{why}");
        joint.now[2].gone = Some(Gone::Newer);
        let why = joint.about("c").unwrap().1.unwrap();
        assert!(why.contains("newer version of Slide"), "{why}");
        joint.now[2].hidden = false;
        joint.now[2].gone = None;
        let place = |id: &str| (id.to_owned(), Pos::body(0, 0));
        let mut places = ["a", "c", "c"].map(place).to_vec();
        let overview = joint.overview(&places);
        let told = (overview.cells, overview.look_at.len());
        assert_eq!(told, (2, 1), "one is no longer in the text");
        assert!(!overview.is_read, "nothing is known of one yet");
        places.push(place("b"));
        assert_eq!(joint.overview(&places).look_at.len(), 2);
        joint.now[2].missing = true;
        assert_eq!(joint.about("c").unwrap().1.unwrap(), NOT_FILLED);
        let overview = joint.overview(&places);
        assert_eq!(overview.project.unwrap().name, "Client");
        assert_eq!((overview.cells, overview.look_at.len()), (3, 3));
        places.push(place("other"));
        let overview = joint.overview(&places);
        assert_eq!((overview.cells, overview.look_at.len()), (4, 4));
        joint.now[2].missing = false;
        joint.now[2].text = "One line\nand another".into();
        assert_eq!(joint.about("c").unwrap().1, None, "it takes two lines");
        joint.now[2].text = "שורה\nועוד אחת".into();
        assert_eq!(joint.about("c").unwrap().1.unwrap(), LONG);
        assert!(joint.about("other").unwrap().0.contains("not linked"));
        joint.trouble = Some("It cannot be read".into());
        assert_eq!(joint.about("a").unwrap().0, "It cannot be read");
    }

    /// The dialog of the project asks for this each frame.
    #[test]
    fn many_cells_that_need_a_look_are_told_soon() {
        let mut joint =
            Tied::new(&egui::Context::default(), NumberStyle::default(), read_last).unwrap();
        let kind = Kind::Link {
            list: "list".into(),
            step: "step".into(),
            cell: None,
        };
        let ids: Vec<String> = (0..3000).map(|ix| format!("cell {ix}")).collect();
        let cells = ids.iter().map(|id| {
            let mut cell = shown(id, "Planning", Some(Gone::Step), Some(id));
            cell.missing = true;
            cell
        });
        joint.now = cells.collect();
        joint.at = places_in(&joint.now);
        let of_record =
            |id: &String| reports_cells::Cell::new(id.clone(), String::new(), kind.clone());
        let report = Report {
            cells: ids.iter().map(of_record).collect(),
            order: Some(ids.iter().rev().cloned().collect()),
            ..Report::default()
        };
        joint.followed = Some((1, None, report));
        joint.formulas = ids.iter().map(|id| (id.clone(), false)).collect();
        let places = ids.iter().map(|id| (id.clone(), Pos::body(0, 0)));
        let places: Vec<_> = places.collect();
        let from = std::time::Instant::now();
        let overview = joint.overview(&places);
        assert!(from.elapsed().as_secs() < 5, "{:?}", from.elapsed());
        assert_eq!(overview.look_at.len(), ids.len());
        for (at, look) in overview.look_at.iter().enumerate().step_by(700) {
            let (what, why) = joint.about(&look.id).unwrap();
            assert_eq!((&look.what, &look.why), (&what, &why.unwrap()));
            assert_eq!(what, format!("R{}: Planning", ids.len() - at));
        }
    }
}

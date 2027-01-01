// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The window that makes a cell, or changes what it shows.
//!
//! All that it shows is typed in one formula. A formula that is nothing but one cell of a checklist
//! is a link to it, so that a click on it and Insert are enough. Functions, cells and tags are put
//! where the caret is.

mod grid;
mod pages;
mod walk;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use craft::ui::contract::ShowContainer as _;
use craft::ui::dialog::{Dialog, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::runtime::focus::Initial;
use egui::{Id, Key, Rect, Response, RichText, Role, ScrollArea, Ui, Vec2};
use reports_cells::{
    Cell, Gone, Kind, ListChoice, Lost, Named, Names, NumberStyle, ProjectRef, Report, Shape,
    Shown, Tag, is_before_tag, link_to, places_now, work_out, work_out_one,
};

use self::grid::At;
use self::pages::{View, go_to_lists};
use self::walk::{Walk, pressed};
use super::field::{self, Stands, marked, put_over, set_caret};
use super::functions::{SIGNS, around, between};
use super::near::open_near;
use super::reading::{READING, Read, Reading};
use super::source::{Source, choose_folder, take_chosen};
use super::{Keys, Made, body, call, cut, footer, new_id, say, short};
use crate::joint::reason;
use crate::spoken;

/// The most room it takes.
const SIZE: Vec2 = Vec2::new(880., 580.);
/// What is left free of the window around it, for its title, its buttons and an edge.
const AROUND: Vec2 = Vec2::new(60., 150.);
/// The least height of the lists.
const LISTS: f32 = 90.;

/// What a click in one of the lists puts in the formula.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// The answer of a step.
    Answer(String),
    /// The cells of its table from one to another.
    Cells { step: String, from: At, to: At },
    /// A cell of the report.
    Report(String),
    /// A tag, by its name.
    Tag(String),
}

/// What such a click put there last. While nothing else is typed the next one takes its place.
struct Picked {
    what: Target,
    /// Where it is, in characters.
    at: Range<usize>,
    /// The formula with it.
    typed: String,
}

/// What a part of the formula stands for, in words.
struct Told {
    at: Range<usize>,
    stands: Stands,
    /// What it is and what is in it.
    words: String,
}

/// What comes of the formula. It is only worked out again once something is different.
struct Worked {
    typed: String,
    shape: Option<Shape>,
    keeps_shape: bool,
    /// The cell and what it shows, or what is wrong. That is empty as long as nothing is typed.
    made: Result<(Cell, Shown), String>,
    told: Vec<Told>,
}

/// A project with all that the window shows of it.
struct Opened {
    source: Source,
    lists: Vec<ListChoice>,
    names: Names,
    shown: Vec<Shown>,
}

impl Opened {
    /// What the project comes to for `report`. All that takes long is done here.
    fn new(source: Source, mut report: Report, style: &NumberStyle) -> Self {
        let read = &source.snapshot;
        report.tags = read.tags().to_vec();
        let lists = read.choices(style);
        Self {
            lists,
            names: Names::new(&report, Some(read), style),
            shown: work_out(&report, Ok(read), style),
            source,
        }
    }
}

/// Makes a cell, or changes what it shows.
pub(crate) struct InsertDialog {
    /// The report with this cell in it.
    report: Report,
    id: String,
    /// What it was, unless it is a new one.
    before: Option<Cell>,
    style: NumberStyle,
    /// The only project that the report can be linked to, once it is linked to one.
    fixed: Option<ProjectRef>,
    /// The tags that the report had. Those in it are of the project that is open.
    tags: Vec<Tag>,
    source: Option<Source>,
    /// The project that is still being read.
    reading: Option<Reading<Opened>>,
    lists: Vec<ListChoice>,
    trouble: Option<String>,
    folder: Option<Receiver<Option<PathBuf>>>,
    names: Names,
    typed: String,
    /// How the cell as it was is typed.
    held: String,
    shape: Option<Shape>,
    /// The number format stays also if the cell shows something else.
    keeps_shape: bool,
    picked: Option<Picked>,
    worked: Option<Worked>,
    /// What each cell of the report shows.
    shown: Vec<Shown>,
    /// The cells of checklists that it is about and that are gone.
    lost: Vec<Lost>,
    view: View,
    /// How high all below the lists was.
    below: f32,
    /// The formula gets the caret.
    goes_on: bool,
}

impl InsertDialog {
    /// Without `id` it is a new cell. `tied` is the project that other cells are linked to, and
    /// `near` is where the report is, or where the project was last. `None` if the system gives no
    /// random numbers for the id of a new one, or the cell is not there.
    pub(crate) fn new(
        ctx: &egui::Context,
        report: Report,
        id: Option<&str>,
        tied: Option<&ProjectRef>,
        near: &[PathBuf],
        style: NumberStyle,
    ) -> Option<Self> {
        field::begin_anew(ctx);
        Self::unseen(ctx, report, id, tied, near, style)
    }

    /// The same for the bar under the ribbon, which has a field of its own for the formula and does
    /// not show the rest.
    pub(super) fn unseen(
        ctx: &egui::Context,
        mut report: Report,
        id: Option<&str>,
        tied: Option<&ProjectRef>,
        near: &[PathBuf],
        style: NumberStyle,
    ) -> Option<Self> {
        let before = match id {
            Some(id) => Some(report.cell(id)?.clone()),
            None => None,
        };
        let id = if let Some(cell) = &before {
            cell.id.clone()
        } else {
            let id = new_id()?;
            let formula = String::new();
            let kind = Kind::Formula { formula };
            let cell = Cell::new(id.clone(), String::new(), kind);
            report.cells.push(cell);
            id
        };
        let reading = {
            let (report, cell, tied) = (report.clone(), before.clone(), tied.cloned());
            let near = near.to_vec();
            Reading::start(ctx, move || {
                let how = "Choose its folder.";
                let source = open_near(&report, cell.as_ref(), tied.as_ref(), &near, how)?;
                Ok(Opened::new(source, report, &style))
            })
        };
        // What the report knows by itself is there at once.
        let names = Names::new(&report, None, &style);
        let shown = work_out(&report, Err(Gone::Project), &style);
        let held = match &before {
            Some(cell) => names.typed_kind(&cell.kind),
            None => "=".to_owned(),
        };
        let mut out = Self {
            shape: before.as_ref().and_then(|cell| cell.shape),
            tags: report.tags.clone(),
            report,
            id,
            before,
            style,
            fixed: tied.cloned(),
            source: None,
            reading: Some(reading),
            lists: Vec::new(),
            trouble: None,
            folder: None,
            names,
            typed: held.clone(),
            held,
            keeps_shape: false,
            picked: None,
            worked: None,
            shown,
            lost: Vec::new(),
            view: View::default(),
            below: 200.,
            goes_on: true,
        };
        if let Some(found) = Reading::wait(&mut out.reading) {
            out.arrived(ctx, found);
        }
        out.view.open_at(&out.names.parts(&out.typed), &out.lists);
        Some(out)
    }

    /// The cell and what it says that it shows.
    #[cfg(test)]
    pub(crate) fn says(&mut self) -> Option<(String, String)> {
        self.work();
        let (cell, shown) = self.made()?;
        Some((cell.id.clone(), shown.text.clone()))
    }

    pub(crate) const fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// What is typed now.
    pub(super) fn typed(&self) -> &str {
        &self.typed
    }

    /// Whether that is something else than it was.
    pub(super) fn is_changed(&self) -> bool {
        self.typed != self.held
    }

    /// Has this typed in the place of the formula.
    pub(crate) fn type_over(&mut self, typed: String) {
        self.typed = typed;
    }

    /// Takes the project, once it was read.
    pub(super) fn read(&mut self, ctx: &egui::Context) {
        if let Some(found) = Reading::take(&mut self.reading) {
            self.arrived(ctx, found);
        }
    }

    fn open(&mut self, ctx: &egui::Context, place: PathBuf) {
        let (report, style, fixed) = (self.report.clone(), self.style, self.fixed.clone());
        self.trouble = None;
        self.reading = Some(Reading::start(ctx, move || {
            // Another one than the report is linked to is opened too, to say which it is.
            let source = Source::open(&place, None).map_err(Some)?;
            if let Some(fixed) = fixed.filter(|fixed| fixed.id != source.project.id) {
                return Err(Some(format!(
                    "The other cells of this report are linked to the project “{}”, not to “{}”.",
                    fixed.name, source.project.name
                )));
            }
            Ok(Opened::new(source, report, &style))
        }));
        self.worked = None;
    }

    /// Takes the project once it was read. If it cannot be, the one from before stays.
    fn arrived(&mut self, ctx: &egui::Context, found: Read<Opened>) {
        self.worked = None;
        match found {
            Ok(opened) => self.set_source(ctx, opened),
            Err(why) => self.trouble = why,
        }
    }

    /// What was typed meanwhile stays, and means the same.
    fn set_source(&mut self, ctx: &egui::Context, opened: Opened) {
        let is_new = self.typed == self.held;
        let is_first = self.source.is_none();
        let is_own = opened.source.is_of(&self.report);
        self.report.tags = opened.source.snapshot.tags().to_vec();
        self.source = Some(opened.source);
        (self.lists, self.shown) = (opened.lists, opened.shown);
        let old = std::mem::replace(&mut self.names, opened.names);
        self.held = match &self.before {
            Some(cell) => self.names.typed_kind(&cell.kind),
            None => "=".to_owned(),
        };
        self.view.forget();
        (self.worked, self.picked) = (None, None);
        let caret = marked(ctx, Self::field(), &self.typed).1;
        let was = self.typed.chars().count();
        let typed = if is_new {
            self.held.clone()
        } else if is_own {
            self.names.renamed(&self.typed, &old)
        } else {
            self.typed.clone()
        };
        if self.typed != typed {
            self.typed = typed;
            let behind = if is_new { 0 } else { was - caret.min(was) };
            let now = self.typed.chars().count();
            set_caret(ctx, Self::field(), now.saturating_sub(behind));
        }
        if is_new {
            // Another click links it elsewhere.
            self.picked = self.linked();
            if is_first {
                let parts = self.names.parts(&self.typed);
                self.view.open_later(&parts, &self.lists);
            }
        }
    }

    /// What the cell is linked to, as if it was just clicked.
    fn linked(&self) -> Option<Picked> {
        let Kind::Link { step, cell, .. } = &self.before.as_ref()?.kind else {
            return None;
        };
        // Where the cell is, if it is still there.
        let at = cell.as_ref().and_then(|cell| {
            let rows = &pages::step(&self.lists, step)?.1.rows;
            rows.iter().enumerate().find_map(|(row, cells)| {
                let column = cells.iter().position(|(id, _)| id == cell)?;
                Some((row, column))
            })
        });
        let step = step.clone();
        let what = match at {
            None => Target::Answer(step),
            Some(at) => Target::Cells {
                step,
                from: at,
                to: at,
            },
        };
        Some(Picked {
            what,
            at: 1..self.typed.chars().count(),
            typed: self.typed.clone(),
        })
    }

    /// What a link is called in a formula.
    fn name_of(&self, link: &str) -> String {
        let typed = self.names.typed(&format!("=⟦{link}⟧"));
        typed.trim_start_matches('=').to_owned()
    }

    fn field() -> egui::Id {
        egui::Id::unique("slide-formula")
    }

    /// The last click, if nothing was typed after it.
    fn last(&self, ctx: &egui::Context) -> Option<&Picked> {
        let caret = marked(ctx, Self::field(), &self.typed);
        self.picked
            .as_ref()
            .filter(|last| last.typed == self.typed && caret == (last.at.end, last.at.end))
    }

    /// What is selected, behind the sign that a formula begins with.
    fn selected(&mut self, ctx: &egui::Context) -> Range<usize> {
        let (from, to) = marked(ctx, Self::field(), &self.typed);
        if self.typed.trim_start().starts_with('=') {
            let sign = self.typed.chars().position(|letter| letter == '=');
            let first = sign.map_or(0, |at| at + 1);
            return from.max(first)..to.max(first);
        }
        self.typed.insert(0, '=');
        from + 1..to + 1
    }

    /// Puts something around what is selected, or was just picked. The caret goes between the two
    /// if there was nothing.
    fn put(&mut self, ctx: &egui::Context, before: &str, after: &str) {
        let last = self.last(ctx).filter(|_| !after.is_empty());
        let last = last.map(|last| (last.what.clone(), last.at.clone()));
        let at = match &last {
            Some((_, at)) => at.clone(),
            None => self.selected(ctx),
        };
        let held: String = self.typed.chars().skip(at.start).take(at.len()).collect();
        self.typed = put_over(&self.typed, at.clone(), &format!("{before}{held}{after}"));
        let begin = at.start + before.chars().count();
        let end = begin + at.len();
        self.picked = last.map(|(what, _)| Picked {
            what,
            at: begin..end,
            typed: self.typed.clone(),
        });
        // Behind what was picked, more of it can still be.
        let is_done = !held.is_empty() && self.picked.is_none();
        let behind = if is_done { after.chars().count() } else { 0 };
        set_caret(ctx, Self::field(), end + behind);
        self.goes_on = true;
    }

    /// Puts what was clicked in a list where the caret is, or in place of the click before.
    fn pick(&mut self, ctx: &egui::Context, what: Target) {
        let last = self.last(ctx).map(|last| last.at.clone());
        let at = match last {
            Some(at) => at,
            None => self.selected(ctx),
        };
        let before: String = self.typed.chars().take(at.start).collect();
        let Some(name) = self.called(&what, &before) else {
            return;
        };
        self.typed = put_over(&self.typed, at.clone(), &name);
        let end = at.start + name.chars().count();
        self.picked = Some(Picked {
            what,
            at: at.start..end,
            typed: self.typed.clone(),
        });
        set_caret(ctx, Self::field(), end);
        self.goes_on = true;
    }

    /// What was clicked, as it is typed behind `before`.
    fn called(&self, what: &Target, before: &str) -> Option<String> {
        Some(match what {
            Target::Answer(step) => self.name_of(&link_to(step, None)),
            Target::Cells { step, from, to } => {
                let rows = &pages::step(&self.lists, step)?.1.rows;
                let ends = |of: fn(usize, usize) -> usize| (of(from.0, to.0), of(from.1, to.1));
                let id = |(row, column): At| Some(&rows.get(row)?.get(column)?.0);
                let (first, last) = (id(ends(usize::min))?, id(ends(usize::max))?);
                let mut link = link_to(step, Some(first));
                if first != last {
                    link = format!("{link}:{}.{}", last.row, last.column);
                }
                self.name_of(&link)
            }
            Target::Report(id) => self.report.name(id)?,
            Target::Tag(name) => {
                let name = format!("\"{}\"", name.replace('"', "\"\""));
                if is_before_tag(before) {
                    name
                } else {
                    format!("SUMTAG({name})")
                }
            }
        })
    }

    /// Takes what stands now where something was that is gone.
    fn relink(&mut self, lost: &Lost) {
        let Some(now) = &lost.now else {
            return;
        };
        let new = self.name_of(&now.link);
        let parts = self.names.parts(&self.typed).into_iter().rev();
        // `B1` is also in what `B12` is called.
        for part in parts.filter(|part| part.names == Named::Checklist(lost.link.clone())) {
            self.typed.replace_range(part.at, &new);
        }
        // Also in the conditions of its colors.
        self.report.relink(&self.id, &lost.link, now);
        self.keeps_shape = true;
        (self.worked, self.picked) = (None, None);
        self.goes_on = true;
    }

    /// What is typed, as a formula begins.
    fn whole(&self) -> String {
        let typed = self.typed.trim();
        if typed.starts_with('=') {
            typed.to_owned()
        } else {
            format!("={typed}")
        }
    }

    /// The project that the cell goes by. As long as it shows what it did, that is no other than
    /// its own: who opens another one and only changes the number format leaves the link alone.
    fn source_of_cell(&self) -> Option<&Source> {
        let is_kept = self.before.as_ref().is_some_and(Cell::is_of_project)
            && self.whole() == self.held.trim();
        let own = self.report.project.as_ref().filter(|_| is_kept);
        let source = self.source.as_ref();
        source.filter(|source| own.is_none_or(|own| own.id == source.project.id))
    }

    /// The tags that the cell goes by.
    fn tags_of_cell(&self) -> &[Tag] {
        let source = self.source_of_cell();
        source.map_or(&*self.tags, |_| &*self.report.tags)
    }

    /// The cell with what is typed now, and what that shows.
    fn make(&self) -> Result<(Cell, Shown), String> {
        let typed = self.whole();
        if self.is_reading() || typed.trim_start_matches('=').trim().is_empty() {
            return Err(String::new());
        }
        let snapshot = self.source_of_cell().map(|source| &source.snapshot);
        let held = self.before.as_ref().filter(|_| typed == self.held);
        let kind = if let Some(cell) = held {
            // It stays as it is kept.
            cell.kind.clone()
        } else {
            let formula = self.names.read(&typed);
            let formula = formula.map_err(|why| say(&why, self.source.is_some()))?;
            self.names.kind(formula, snapshot)
        };
        let mut report = self.report.clone();
        report.tags = self.tags_of_cell().to_vec();
        let cell = report.cells.iter_mut().find(|cell| cell.id == self.id);
        let cell = cell.ok_or("The cell is gone.")?;
        let was = self.before.as_ref().map(|cell| &cell.kind);
        let is_other_link =
            kind_is_link(&kind) && was.is_some_and(|was| kind_is_link(was) && *was != kind);
        // The number format was for what it showed before.
        let keeps_shape = self.keeps_shape || !is_other_link;
        cell.shape = self.shape.filter(|_| keeps_shape);
        cell.kind = kind;
        let mut cell = cell.clone();
        let shown = work_out_one(
            &report,
            snapshot.ok_or(Gone::Project),
            &self.style,
            &self.id,
        );
        let shown = shown.ok_or("The cell is gone.")?;
        cell.last.clone_from(&shown.held);
        cell.label.clone_from(&shown.label);
        Ok((cell, shown))
    }

    fn work(&mut self) {
        let is_same = self.worked.as_ref().is_some_and(|worked| {
            worked.typed == self.typed
                && worked.shape == self.shape
                && worked.keeps_shape == self.keeps_shape
        });
        if is_same {
            return;
        }
        let made = self.make();
        if let Ok((_, shown)) = &made {
            self.lost.clone_from(&shown.lost);
        }
        self.worked = Some(Worked {
            typed: self.typed.clone(),
            shape: self.shape,
            keeps_shape: self.keeps_shape,
            told: self.told(),
            made,
        });
    }

    /// The cell and what it shows, if nothing is wrong.
    fn made(&self) -> Option<&(Cell, Shown)> {
        self.worked.as_ref()?.made.as_ref().ok()
    }

    fn told(&self) -> Vec<Told> {
        let snapshot = self.source.as_ref().map(|source| &source.snapshot);
        let parts = self.names.parts(&self.typed).into_iter();
        let told = parts.map(|part| {
            let worth = self.names.worth(&part.names, snapshot, &self.shown);
            let worth = if worth.is_empty() { "empty" } else { &worth };
            let word = &self.typed[part.at.clone()];
            let many = word.contains(':');
            let what = match &part.names {
                Named::Checklist(_) if word.to_uppercase().ends_with("!ANSWER") => {
                    "answer in a checklist"
                }
                Named::Checklist(_) if many => "checklist cells",
                Named::Checklist(_) => "checklist cell",
                Named::Report(_) if many => "cells of this report",
                Named::Report(_) => "cell of this report",
                Named::Tag(_, function) => match function.as_str() {
                    "SUMTAG" => "sum of the tag",
                    "COUNTTAG" => "cells with the tag",
                    _ => "value of the tag",
                },
            };
            Told {
                stands: Stands::from(&part.names),
                words: format!("{what}: {}", cut(worth, 60)),
                at: part.at,
            }
        });
        told.collect()
    }

    fn body(&mut self, ui: &mut Ui) {
        if let Some(chosen) = take_chosen(&mut self.folder) {
            self.open(ui.ctx(), chosen);
            set_caret(ui.ctx(), Self::field(), self.typed.chars().count());
            self.goes_on = true;
        }
        // As in a spreadsheet: from the formula to the cells, and back.
        if pressed(ui, Key::F2) {
            if ui.memory(|memory| memory.has_focus(Self::field())) {
                go_to_lists(ui);
            } else {
                self.goes_on = true;
            }
        }
        let bottom = ui.max_rect().bottom();
        ui.horizontal(|ui| {
            let project = self.source.as_ref().map(|source| &source.project.name);
            match project {
                _ if self.is_reading() => {
                    ui.weak(READING);
                }
                Some(name) => {
                    ui.label("Project:");
                    ui.label(RichText::new(cut(name, 60)).strong());
                }
                None => {
                    ui.label(RichText::new("No project").strong());
                }
            }
            let button = egui::Button::new("Choose project folder…");
            let is_free = self.folder.is_none() && !self.is_reading();
            if ui.add_enabled(is_free, button).clicked() {
                self.folder = Some(choose_folder(ui.ctx()));
            }
        });
        if let Some(trouble) = &self.trouble {
            spoken::fault(ui, trouble);
        }
        ui.separator();
        let height = bottom - ui.cursor().top() - self.below - ui.spacing().item_spacing.y;
        self.pages(ui, height.max(LISTS));
        let top = ui.cursor().top();
        self.formula(ui);
        self.below = ui.cursor().top() - top;
    }

    /// The formula with all that belongs to it.
    fn formula(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Formula").strong());
            if let Some(sign) = self.signs(ui) {
                self.put(ui.ctx(), sign, "");
            }
        });
        let edit = self.show_field(ui, Self::field());
        call(&edit, "Formula");
        if std::mem::take(&mut self.goes_on) {
            // Not before the field was there, which gives up the caret with a click beside it.
            edit.request_focus();
        }
        self.work();
        self.legend(ui);
        let relinked = self.gone(ui);
        self.format(ui);
        if let Some(lost) = relinked {
            self.relink(&lost);
        }
        self.result(ui);
    }

    /// The field that the formula is typed in.
    pub(super) fn show_field(&mut self, ui: &mut Ui, id: egui::Id) -> Response {
        self.work();
        let mut typed = std::mem::take(&mut self.typed);
        let parts = self.worked.as_ref().map(|worked| {
            let told = worked.told.iter();
            let parts = told.map(|told| (told.at.clone(), told.stands));
            (worked.typed.as_str(), parts.collect::<Vec<_>>())
        });
        let (was, parts) = parts.unwrap_or_default();
        let edit = field::show(ui, id, &mut typed, (was, &parts));
        self.typed = typed;
        edit
    }

    /// The signs that go in the formula. The one that was clicked.
    fn signs(&mut self, ui: &mut Ui) -> Option<&'static str> {
        let signs = SIGNS.into_iter().chain([between(&self.style)]);
        let height = ui.spacing().interact_size.y;
        let room = Vec2::new(ui.available_width(), height);
        let room = Rect::from_min_size(ui.cursor().min, room);
        let walk = Walk::new(
            ui,
            Id::unique("slide-signs"),
            room,
            (Role::Toolbar, "Signs"),
        );
        let at = &mut self.view.sign_at;
        walk.among(ui, signs.clone(), at, [Key::ArrowLeft, Key::ArrowRight]);
        let takes = walk.takes(ui);
        let mut clicked = None;
        for text in signs {
            let button = egui::Button::new(RichText::new(text).monospace());
            let button = button.min_size(Vec2::new(26., 0.)).sense(Walk::SENSE);
            let button = ui.add(button);
            let is_at = walk.has_keys && at == text;
            if is_at {
                walk.mark(ui, &button);
            }
            if button.clicked() || is_at && takes {
                clicked = Some(text);
            }
        }
        clicked
    }

    /// Says what each part of the formula stands for.
    fn legend(&self, ui: &mut Ui) {
        let Some(worked) = &self.worked else {
            return;
        };
        let is_dark = ui.visuals().dark_mode;
        ScrollArea::vertical()
            .id_salt("parts")
            .auto_shrink([false, true])
            .max_height(42.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    // What goes between the brackets that the caret is in.
                    let caret = marked(ui.ctx(), Self::field(), &self.typed).1;
                    let at = self.typed.char_indices().nth(caret);
                    let at = at.map_or(self.typed.len(), |(at, _)| at);
                    let function = around(&self.typed, at, &self.style);
                    if let Some(function) = function {
                        let sample = function.sample_in(self.style);
                        ui.label(RichText::new(sample).monospace().strong());
                        ui.label(function.about);
                        ui.add_space(10.);
                    }
                    let mut said = Vec::new();
                    for part in &worked.told {
                        let Some(word) = worked.typed.get(part.at.clone()) else {
                            continue;
                        };
                        let line = (word, &part.words);
                        if said.contains(&line) {
                            continue;
                        }
                        said.push(line);
                        let name = RichText::new(short(word)).monospace();
                        ui.label(name.color(part.stands.color(is_dark)));
                        ui.label(&part.words);
                        ui.add_space(10.);
                    }
                    if said.is_empty() && function.is_none() {
                        ui.weak(
                            "Click an answer, a cell, a tag or a function, or type a formula. F2 \
                             goes to the lists and back.",
                        );
                    }
                });
            });
    }

    /// Says which cells are gone, and offers what stands there now. Returns the one to link to that.
    fn gone(&self, ui: &mut Ui) -> Option<Lost> {
        let mut relinked = None;
        let parts = self.names.parts(&self.typed);
        for lost in &self.lost {
            // It may be out of the formula by now, unless a condition of a color has it.
            let named = Named::Checklist(lost.link.clone());
            let is_there = parts.iter().any(|part| part.names == named)
                || self.report.cell(&self.id).is_some_and(|cell| {
                    let mut limits = cell.looks.iter().map(|rule| &rule.limit);
                    limits.any(|limit| limit.contains(&lost.link))
                });
            if is_there {
                ui.horizontal_wrapped(|ui| {
                    let why = format!("{}: {}", lost.name, reason(lost.why));
                    ui.colored_label(ui.visuals().warn_fg_color, why);
                    if let Some(now) = &lost.now
                        && super::offer(ui, now)
                    {
                        relinked = Some(lost.clone());
                    }
                });
            }
        }
        relinked
    }

    fn format(&mut self, ui: &mut Ui) {
        let own = self.made().map(|(cell, _)| cell);
        let is_link = own.is_some_and(|cell| kind_is_link(&cell.kind));
        let mut shape = own.map_or(self.shape, |cell| cell.shape);
        ui.horizontal_wrapped(|ui| {
            ui.label("Number format:");
            for (name, wanted) in shapes(&self.style, is_link) {
                if ui.selectable_value(&mut shape, wanted, name).clicked() {
                    self.shape = shape;
                    self.keeps_shape = true;
                }
            }
        });
    }

    fn result(&mut self, ui: &mut Ui) {
        self.work();
        let Some(worked) = &self.worked else {
            return;
        };
        ui.horizontal(|ui| match &worked.made {
            Ok((_, shown)) => {
                let text = if shown.text.is_empty() {
                    "empty".to_owned()
                } else {
                    short(&shown.text)
                };
                ui.label("Result:");
                ui.label(RichText::new(text).strong());
            }
            Err(why) if why.is_empty() => {
                ui.weak("There is no result yet.");
            }
            Err(why) => {
                spoken::fault(ui, why);
            }
        });
    }
}

impl InsertDialog {
    /// The cell as it is typed, or what is wrong. That is empty if nothing is typed, or as long as
    /// the project is read.
    pub(super) fn answer(&self) -> Result<Made, String> {
        let (cell, shown) = self.make()?;
        let mut report = self.report.clone();
        let place = report.cells.iter_mut().find(|held| held.id == cell.id);
        place.ok_or("The cell is gone.")?.clone_from(&cell);
        let source = self.source_of_cell();
        let places = source.map(|source| places_now(&report, &source.snapshot));
        Ok(Made {
            project: source
                .filter(|_| cell.is_of_project())
                .map(|source| source.project.clone()),
            cell,
            tags: self.tags_of_cell().to_vec(),
            places: places.unwrap_or(report.places),
            text: shown.text,
            before: self.before.clone(),
            is_new: self.before.is_none(),
        })
    }
}

const fn kind_is_link(kind: &Kind) -> bool {
    matches!(kind, Kind::Link { .. })
}

/// The ways to write a number that the window offers, each as it would look here.
fn shapes(style: &NumberStyle, is_link: bool) -> [(String, Option<Shape>); 6] {
    let shown = |number, shape| (style.number(number, shape), Some(shape));
    let own = if is_link {
        "As in the checklist"
    } else {
        "As it comes"
    };
    [
        (own.to_owned(), None),
        shown(1234., Shape::Number(0)),
        shown(1234.56, Shape::Number(2)),
        shown(0.12, Shape::Percent(0)),
        shown(0.1234, Shape::Percent(2)),
        ("Date".to_owned(), Some(Shape::Date)),
    ]
}

impl StackDialog for InsertDialog {
    type Result = Option<Made>;

    fn id(&self) -> DialogId {
        dialog_id("slide.insert")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let is_new = self.before.is_none();
        let (title, ok) = if is_new {
            ("Insert Slide Cell", "Insert")
        } else {
            ("Edit Slide Cell", "Change")
        };
        self.read(ui.ctx());
        self.work();
        let is_good = self.made().is_some();
        let keys = Keys::new(ui.ctx());
        // In a field to search with, Enter has nothing to do with the formula.
        let is_done = is_good && keys.field.is_none_or(|field| field == Self::field());
        let size = SIZE.min(ui.ctx().content_rect().size() - AROUND);
        let mut shown = Dialog::new(title.to_owned())
            .buttons(footer(ok, is_good))
            .close_on_enter(is_done)
            // The formula takes it.
            .initial_focus(Initial::Keep)
            .show(ui, |ui, _| body(ui, size, |ui| self.body(ui)));
        keys.close(
            ui.ctx(),
            &mut shown.output,
            stack.is_top(self.id()),
            is_done,
        );
        shown.output.result(|| self.answer().ok())
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests;

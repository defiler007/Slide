// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What can be put in the formula: functions on the left, and on the right the checklists of the
//! project, its tags, and the cells that are in the report already.

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Button, Id, Key, Layout, Rect, Response, RichText, Role, ScrollArea, TextStyle, Ui, Vec2,
};
use reports_cells::{Figure, ListChoice, Named, Part, StepChoice};

use super::super::field::Stands;
use super::super::functions::{FUNCTIONS, Function, Kind};
use super::super::reading::READING;
use super::super::{call, cut, fold, short};
use super::grid::{self, At, Hit};
use super::walk::{Walk, go_to, pressed};
use super::{InsertDialog, Target};

/// What the functions take of the width.
const FUNCTIONS_PART: f32 = 0.38;

/// The lists on the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Checklists,
    Tags,
    Report,
}

/// The arrows of a list.
const UP_AND_DOWN: [Key; 2] = [Key::ArrowUp, Key::ArrowDown];

fn functions_id() -> Id {
    Id::unique("slide-functions")
}

/// One for all that is shown on the right, so that the keys stay there when something else is.
fn values_id() -> Id {
    Id::unique("slide-values")
}

const PAGES: [(&str, Page); 3] = [
    ("Checklists", Page::Checklists),
    ("Tags", Page::Tags),
    ("This report", Page::Report),
];

/// What the lists show now.
#[derive(Default)]
pub(super) struct View {
    page: Page,
    /// The checklist that is open, and the step whose table is.
    list: Option<String>,
    step: Option<String>,
    function: String,
    search: String,
    /// The steps with what is searched, by checklist and place in it.
    found: Option<(String, Vec<(usize, usize)>)>,
    /// How wide the columns of the open table are.
    widths: Option<(String, Vec<f32>)>,
    /// The cells that were picked before the window opened are to be seen.
    reveals: bool,
    /// Where the keys are: at which function, sign, and line on the right.
    function_at: String,
    pub(super) sign_at: String,
    at: String,
    /// The cells of a step that they go through.
    cells: (String, [At; 2]),
}

impl View {
    /// Closes what is open, as the project may be another one now.
    pub(super) fn forget(&mut self) {
        (self.list, self.step) = (None, None);
        (self.found, self.widths) = (None, None);
        self.cells = Default::default();
    }

    /// Opens what the first part of a formula is from.
    pub(super) fn open_at(&mut self, parts: &[Part], lists: &[ListChoice]) {
        let Some(first) = parts.first() else {
            return;
        };
        match &first.names {
            Named::Report(_) => self.page = Page::Report,
            Named::Tag(..) => self.page = Page::Tags,
            Named::Checklist(link) => {
                let id = link.split_once('!').map_or("", |(step, _)| step);
                if let Some((list, step)) = step(lists, id) {
                    self.list = Some(list.id.clone());
                    self.step = (!step.rows.is_empty()).then(|| id.to_owned());
                    self.reveals = true;
                }
            }
        }
    }

    /// As [`Self::open_at`], once the project was read. The page stays, as another one may have been
    /// chosen meanwhile.
    pub(super) fn open_later(&mut self, parts: &[Part], lists: &[ListChoice]) {
        let page = self.page;
        self.open_at(parts, lists);
        self.page = page;
    }
}

/// The step with this id, and its checklist.
pub(super) fn step<'a>(
    lists: &'a [ListChoice],
    id: &str,
) -> Option<(&'a ListChoice, &'a StepChoice)> {
    lists.iter().find_map(|list| {
        let step = list.steps.iter().find(|step| step.id == id)?;
        Some((list, step))
    })
}

fn matches(step: &StepChoice, search: &str) -> bool {
    let holds = |text: &str| fold(text).contains(search);
    [&step.code, &step.text, &step.answer]
        .into_iter()
        .any(|text| holds(text))
        || step.rows.iter().flatten().any(|(_, text)| holds(text))
}

/// One line of a list as wide as the list, which begins with a word in the letters of a formula.
fn line(ui: &mut Ui, is_on: bool, (word, stands): (&str, Option<Stands>), rest: &str) -> Response {
    let look = ui.visuals();
    let plain = if is_on {
        look.selection.stroke.color
    } else {
        look.text_color()
    };
    let color = stands
        .filter(|_| !is_on)
        .map_or(plain, |stands| stands.color(look.dark_mode));
    let of = |style: TextStyle, color| TextFormat {
        valign: Align::Center,
        ..TextFormat::simple(style.resolve(ui.style()), color)
    };
    let mut job = LayoutJob::default();
    if !word.is_empty() {
        job.append(word, 0., of(TextStyle::Monospace, color));
        job.append("  ", 0., of(TextStyle::Body, plain));
    }
    job.append(rest, 0., of(TextStyle::Body, plain));
    let line = Button::selectable(is_on, job).truncate();
    ui.add(line.sense(Walk::SENSE))
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.);
    ui.label(RichText::new(text).weak().strong());
}

/// Shows a list that takes all the room that is left.
fn list<R>(ui: &mut Ui, id: Id, name: &str, show: impl FnOnce(&mut Ui, Walk) -> R) -> R {
    let walk = Walk::new(
        ui,
        id,
        ui.available_rect_before_wrap(),
        (Role::ListBox, name),
    );
    let area = ScrollArea::vertical().id_salt(name).auto_shrink(false);
    let shown = area.show(ui, |ui| {
        let lines = Layout::top_down_justified(Align::Min);
        ui.with_layout(lines, |ui| show(ui, walk)).inner
    });
    shown.inner
}

/// Shows a field to search `list` with. The arrow down goes on there.
fn search(ui: &mut Ui, text: &mut String, hint: &str, list: Id) {
    let field = egui::TextEdit::singleline(text)
        .hint_text(hint)
        .background_color(ui.visuals().widgets.inactive.bg_fill);
    let field = ui.add(field.desired_width(f32::INFINITY));
    call(&field, hint);
    if field.has_focus() && pressed(ui, Key::ArrowDown) {
        go_to(ui, list);
    }
}

/// What a line in a list of steps is about.
enum Line<'a> {
    Heading(String),
    List(&'a ListChoice),
    Step(&'a StepChoice),
}

impl Line<'_> {
    /// What it is told by, if anything can be done with it.
    fn id(&self) -> Option<&str> {
        match self {
            Self::Heading(_) => None,
            Self::List(list) => Some(&list.id),
            Self::Step(step) => Some(&step.id),
        }
    }
}

/// Moves the keys to what is on the right, or to the functions if there is no list.
pub(super) fn go_to_lists(ui: &Ui) {
    let is_there = ui.ctx().read_response(values_id()).is_some();
    go_to(
        ui,
        if is_there {
            values_id()
        } else {
            functions_id()
        },
    );
}

impl InsertDialog {
    pub(super) fn pages(&mut self, ui: &mut Ui, height: f32) {
        let gap = ui.spacing().item_spacing.x * 2.;
        let width = ui.available_width() - gap;
        let left = (width * FUNCTIONS_PART).floor();
        let size = Vec2::new(ui.available_width(), height);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Min), |ui| {
            let column = Layout::top_down(Align::Min);
            ui.allocate_ui_with_layout(Vec2::new(left, height), column, |ui| {
                ui.set_min_size(Vec2::new(left, height));
                self.functions(ui);
            });
            ui.add_space(gap / 2.);
            let right = Vec2::new(ui.available_width(), height);
            ui.allocate_ui_with_layout(right, column, |ui| {
                ui.set_min_size(right);
                self.values(ui);
            });
        });
    }

    fn functions(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Functions").strong());
        search(
            ui,
            &mut self.view.function,
            "Find a function",
            functions_id(),
        );
        let wanted = fold(self.view.function.trim());
        let holds = |function: &&Function| {
            let told = [function.name, function.about, function.kind.label()];
            told.iter().any(|text| fold(text).contains(&wanted))
        };
        let clicked = list(ui, functions_id(), "List of functions", |ui, walk| {
            let (mut kind, mut clicked) = (None, None);
            let names = FUNCTIONS.iter().filter(holds).map(|function| function.name);
            let at = &mut self.view.function_at;
            let came = walk.among(ui, names, at, UP_AND_DOWN);
            let takes = walk.takes(ui);
            for function in FUNCTIONS.iter().filter(holds) {
                if kind != Some(function.kind) {
                    kind = Some(function.kind);
                    heading(ui, function.kind.label());
                }
                let line = line(ui, false, (function.name, None), function.about);
                let told = format!("{}\n{}", function.sample_in(self.style), function.about);
                let is_at = walk.has_keys && *at == function.name;
                mark(ui, walk, &line, is_at, came);
                if line.on_hover_text(told).clicked() || is_at && takes {
                    clicked = Some(function);
                }
            }
            if kind.is_none() {
                ui.weak("No function matches. Others that you know can still be typed.");
            }
            clicked
        });
        if let Some(function) = clicked {
            self.put_function(ui, function);
        }
    }

    fn put_function(&mut self, ui: &Ui, function: &Function) {
        if function.kind == Kind::Tags {
            self.view.page = Page::Tags;
            // A tag goes in it, and not the cells of the last click.
            if let Some(at) = self.last(ui.ctx()).map(|last| last.at.clone()) {
                self.typed = super::put_over(&self.typed, at.clone(), "");
                super::set_caret(ui.ctx(), Self::field(), at.start);
            }
        } else if function.takes_cells() {
            self.view.page = Page::Checklists;
        }
        if function.is_whole() {
            self.put(ui.ctx(), &format!("{}()", function.name), "");
        } else {
            self.put(ui.ctx(), &format!("{}(", function.name), ")");
        }
    }

    fn values(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (name, page) in PAGES {
                ui.selectable_value(&mut self.view.page, page, name);
            }
        });
        let mut at = std::mem::take(&mut self.view.at);
        let picked = match self.view.page {
            Page::Checklists | Page::Tags if self.is_reading() => {
                ui.weak(READING);
                None
            }
            Page::Checklists => {
                let lists = std::mem::take(&mut self.lists);
                let picked = self.checklists(ui, &lists, &mut at);
                self.lists = lists;
                picked
            }
            Page::Tags => self.tags(ui, &mut at),
            Page::Report => self.cells(ui, &mut at),
        };
        self.view.at = at;
        if let Some(picked) = picked {
            self.pick(ui.ctx(), picked);
        }
    }

    /// What is picked now, to mark it.
    fn picked(&self) -> Option<&Target> {
        let last = self.picked.as_ref();
        last.filter(|last| last.typed == self.typed)
            .map(|last| &last.what)
    }

    fn checklists(&mut self, ui: &mut Ui, lists: &[ListChoice], at: &mut String) -> Option<Target> {
        if self.source.is_none() {
            ui.weak("Choose the folder of a Slide project to see its checklists.");
            return None;
        }
        if lists.is_empty() {
            ui.weak("The checklists of this project have no steps yet.");
            return None;
        }
        if let Some((list, step)) = self.view.step.as_ref().and_then(|id| step(lists, id)) {
            self.way(ui, lists, list, Some(step));
            ui.weak("Click a cell to use it, or drag over several.");
            return self.table(ui, step, at);
        }
        let hint = "Search codes, texts and answers";
        search(ui, &mut self.view.search, hint, values_id());
        let wanted = fold(self.view.search.trim());
        let mut lines = Vec::new();
        let mut is_inside = false;
        let mut open = self.view.list.as_ref();
        if lists.len() == 1 {
            open = Some(&lists[0].id);
        }
        let open = open.and_then(|id| lists.iter().find(|list| list.id == *id));
        if !wanted.is_empty() {
            self.find(lists, &wanted);
            let mut above = None;
            for (at, step) in self.view.found.iter().flat_map(|(_, found)| found) {
                let list = &lists[*at];
                if above != Some(&list.id) {
                    above = Some(&list.id);
                    lines.push(Line::Heading(titled(list)));
                }
                lines.push(Line::Step(&list.steps[*step]));
            }
            if lines.is_empty() {
                ui.weak("Nothing in the checklists matches.");
            }
        } else if let Some(open) = open {
            self.way(ui, lists, open, None);
            is_inside = lists.len() > 1;
            lines.extend(open.steps.iter().map(Line::Step));
        } else {
            let mut folder = "";
            for list in lists {
                if list.folder != folder {
                    folder = &list.folder;
                    let name = if folder.is_empty() {
                        "In no folder"
                    } else {
                        folder
                    };
                    lines.push(Line::Heading(name.to_owned()));
                }
                lines.push(Line::List(list));
            }
        }
        let room = ui.available_rect_before_wrap();
        let walk = Walk::new(
            ui,
            values_id(),
            room,
            (Role::ListBox, "Checklists and steps"),
        );
        if is_inside && walk.goes_back(ui) {
            *at = self.view.list.take().unwrap_or_default();
            return None;
        }
        self.lines(ui, &lines, walk, at)
    }

    /// Looks for the steps with what is searched, once.
    fn find(&mut self, lists: &[ListChoice], wanted: &str) {
        let found = self.view.found.as_ref();
        if found.is_some_and(|(searched, _)| searched == wanted) {
            return;
        }
        let mut found = Vec::new();
        for (ix, list) in lists.iter().enumerate() {
            let steps = list.steps.iter().enumerate();
            let steps = steps.filter(|(_, step)| matches(step, wanted));
            found.extend(steps.map(|(step, _)| (ix, step)));
        }
        self.view.found = Some((wanted.to_owned(), found));
    }

    /// Says where in the project this is, with the way back.
    fn way(
        &mut self,
        ui: &mut Ui,
        lists: &[ListChoice],
        list: &ListChoice,
        step: Option<&StepChoice>,
    ) {
        ui.horizontal_wrapped(|ui| {
            let color = Stands::Checklist.color(ui.visuals().dark_mode);
            let link = |ui: &mut Ui, text: &str| ui.link(RichText::new(text).color(color));
            if lists.len() > 1 {
                if link(ui, "All checklists").clicked() {
                    (self.view.list, self.view.step) = (None, None);
                }
                ui.weak("›");
            }
            if !list.folder.is_empty() {
                ui.weak(&list.folder);
                ui.weak("›");
            }
            let Some(step) = step else {
                ui.label(RichText::new(&list.title).strong());
                return;
            };
            if link(ui, &list.title).clicked() {
                self.view.list = Some(list.id.clone());
                self.view.step = None;
            }
            ui.weak("›");
            ui.label(RichText::new(short(&named(step))).strong());
        });
    }

    fn lines(
        &mut self,
        ui: &mut Ui,
        lines: &[Line],
        walk: Walk,
        at: &mut String,
    ) -> Option<Target> {
        let came = walk.among(ui, lines.iter().filter_map(Line::id), at, UP_AND_DOWN);
        let takes = walk.takes(ui);
        let picked = self.picked().cloned();
        let mut clicked = None;
        // What is in the step is seen too, however much it asks for.
        let letters = if ui.available_width() > 480. { 60 } else { 26 };
        let height = ui.spacing().interact_size.y;
        let area = ScrollArea::vertical().id_salt("steps").auto_shrink(false);
        // There may be thousands.
        area.show_rows(ui, height, lines.len(), |ui, seen| {
            if came && let Some(row) = lines.iter().position(|line| line.id() == Some(at)) {
                ui.scroll_to_rect(rect_of(ui, height, row, seen.start), None);
            }
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                for shown in &lines[seen] {
                    let is_at = walk.has_keys && shown.id() == Some(at);
                    let done = |ui: &Ui, line: &Response| {
                        mark(ui, walk, line, is_at, false);
                        line.clicked() || is_at && takes
                    };
                    let size = Vec2::new(ui.available_width(), height);
                    ui.allocate_ui(size, |ui| match shown {
                        Line::Heading(text) => {
                            ui.add(
                                egui::Label::new(RichText::new(text).weak().strong()).truncate(),
                            );
                        }
                        Line::List(list) => {
                            let line = line(ui, false, ("", None), &list.title);
                            if done(ui, &line) {
                                self.view.list = Some(list.id.clone());
                            }
                        }
                        Line::Step(step) if step.rows.is_empty() => {
                            let what = Target::Answer(step.id.clone());
                            let answer = if step.answer.is_empty() {
                                "—"
                            } else {
                                &step.answer
                            };
                            let is_on = picked.as_ref() == Some(&what);
                            let text = format!("{}  →  {}", told(step, letters), short(answer));
                            let line = line(ui, is_on, ("", None), &text);
                            if done(ui, &line) {
                                clicked = Some(what);
                            }
                        }
                        Line::Step(step) => {
                            let columns = step.rows.iter().map(Vec::len).max().unwrap_or(0);
                            let size = format!("table of {columns} × {}  ›", step.rows.len());
                            let text = format!("{}  {size}", told(step, letters));
                            let line = line(ui, false, ("", None), &text);
                            if done(ui, &line) {
                                self.view.step = Some(step.id.clone());
                            }
                        }
                    });
                }
            });
        });
        clicked
    }

    /// The table of a step.
    fn table(&mut self, ui: &mut Ui, step: &StepChoice, at: &mut String) -> Option<Target> {
        let room = ui.available_rect_before_wrap();
        let walk = Walk::new(ui, values_id(), room, (Role::Grid, "Table"));
        if walk.goes_back(ui) {
            step.id.clone_into(at);
            self.view.step = None;
            return None;
        }
        let held = self.view.widths.as_ref();
        if held.is_none_or(|(id, _)| *id != step.id) {
            self.view.widths = Some((step.id.clone(), grid::widths(ui, step)));
        }
        let picked = self.picked().and_then(|what| match what {
            Target::Cells { step: id, from, to } if *id == step.id => Some([*from, *to]),
            _ => None,
        });
        if self.view.cells.0 != step.id {
            self.view.cells = (step.id.clone(), picked.unwrap_or_default());
        }
        let cells = &mut self.view.cells.1;
        if walk.has_keys {
            grid::go(ui, step, cells);
        }
        let keys = grid::Keys {
            walk,
            at: *cells,
            came: walk.came(ui, &format!("{} {:?}", step.id, cells[1])),
        };
        let takes = walk.takes(ui);
        let reveals = std::mem::take(&mut self.view.reveals);
        let widths = self.view.widths.as_ref().map(|(_, widths)| widths);
        let hit = grid::show(ui, step, widths?, picked, reveals, keys);
        let (from, to) = match hit {
            None if takes => (keys.at[0], keys.at[1]),
            None => return None,
            Some(Hit::One(at)) => (at, at),
            Some(Hit::UpTo(at)) => (picked.map_or(at, |[from, _]| from), at),
            Some(Hit::Done) => {
                // The formula had to give up the caret for the click.
                self.goes_on = true;
                return None;
            }
        };
        // The keys go on where the mouse was.
        self.view.cells.1 = [from, to];
        Some(Target::Cells {
            step: step.id.clone(),
            from,
            to,
        })
    }

    fn tags(&self, ui: &mut Ui, at: &mut String) -> Option<Target> {
        let mut tags: Vec<_> = self.report.tags.iter().collect();
        if tags.is_empty() {
            ui.label(if self.source.is_some() {
                "This project has no tags yet. In Slide, right-click a cell of a table and choose \
                 Tags to make one."
            } else {
                "No tags are known yet. Choose the folder of a Slide project first."
            });
            return None;
        }
        tags.sort_by_key(|tag| tag.name.to_lowercase());
        let picked = self.picked();
        list(ui, values_id(), "List of tags", |ui, walk| {
            let mut clicked = None;
            let names = tags.iter().map(|tag| tag.name.as_str());
            let came = walk.among(ui, names, at, UP_AND_DOWN);
            let takes = walk.takes(ui);
            for tag in tags {
                let [sum, count] =
                    [&tag.sum, &tag.count].map(|of| Figure::from(of).shown(None, &self.style));
                let cells = if count == "1" { "cell" } else { "cells" };
                let told = format!("{count} {cells}, sum {sum}");
                let is_on = matches!(picked, Some(Target::Tag(name)) if *name == tag.name);
                let name = (tag.name.as_str(), Some(Stands::Tag));
                let line = line(ui, is_on, name, &told);
                let is_at = walk.has_keys && *at == tag.name;
                mark(ui, walk, &line, is_at, came);
                if line.clicked() || is_at && takes {
                    clicked = Some(Target::Tag(tag.name.clone()));
                }
            }
            clicked
        })
    }

    /// The cells of the report.
    fn cells(&self, ui: &mut Ui, at: &mut String) -> Option<Target> {
        let order = self.report.order.as_deref();
        let is_in_text = |id: &&str| order.is_none_or(|order| order.iter().any(|held| held == id));
        let others = |id: &&str| self.before.is_some() || *id != self.id;
        let ids = self.report.numbered().into_iter();
        let ids: Vec<&str> = ids.filter(is_in_text).filter(others).collect();
        if ids.is_empty() {
            ui.weak("This report has no Slide cells yet.");
            return None;
        }
        let picked = self.picked();
        list(ui, values_id(), "Cells of this report", |ui, walk| {
            let mut clicked = None;
            let others = ids.iter().copied().filter(|id| *id != self.id);
            let came = walk.among(ui, others, at, UP_AND_DOWN);
            let takes = walk.takes(ui);
            for (place, id) in ids.into_iter().enumerate() {
                let Some(shown) = self.shown.iter().find(|shown| shown.id == id) else {
                    continue;
                };
                let name = format!("R{}", place + 1);
                let name = (name.as_str(), Some(Stands::Report));
                if id == self.id {
                    ui.add_enabled_ui(false, |ui| {
                        line(ui, false, name, "This is the cell itself.")
                    });
                    continue;
                }
                let value = if shown.text.is_empty() {
                    "—".to_owned()
                } else {
                    short(&shown.text)
                };
                let told = format!("{}  →  {value}", short(&shown.label));
                let is_on = matches!(picked, Some(Target::Report(held)) if held == id);
                let line = line(ui, is_on, name, &told);
                let is_at = walk.has_keys && *at == id;
                mark(ui, walk, &line, is_at, came);
                if line.clicked() || is_at && takes {
                    clicked = Some(Target::Report(id.to_owned()));
                }
            }
            clicked
        })
    }
}

/// Marks a line of a list if the keys are at it, and scrolls to it if they `came` there now.
fn mark(ui: &Ui, walk: Walk, line: &Response, is_at: bool, came: bool) {
    if is_at {
        walk.mark(ui, line);
        if came {
            line.scroll_to_me(None);
        }
    }
}

/// Where a line is among lines of one height, of which `first` is the first that is seen.
#[expect(clippy::cast_precision_loss, reason = "no list is that long")]
fn rect_of(ui: &Ui, height: f32, line: usize, first: usize) -> Rect {
    let each = height + ui.spacing().item_spacing.y;
    let at = ui.max_rect().min + Vec2::new(0., (line as f32 - first as f32) * each);
    Rect::from_min_size(at, Vec2::new(ui.available_width(), height))
}

/// The code of a step, and so many letters of its text.
fn told(step: &StepChoice, letters: usize) -> String {
    let told = format!("{}  {}", step.code, cut(&step.text, letters));
    told.trim().to_owned()
}

/// The code and the text of a step.
fn named(step: &StepChoice) -> String {
    told(step, 90)
}

/// A checklist with its folder.
fn titled(list: &ListChoice) -> String {
    if list.folder.is_empty() {
        list.title.clone()
    } else {
        format!("{} › {}", list.folder, list.title)
    }
}

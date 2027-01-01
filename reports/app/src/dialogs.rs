// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The dialogs that make cells.

pub(crate) mod bar;
mod choose;
mod field;
mod functions;
mod insert;
mod looks;
mod moved;
mod near;
mod numbers;
pub(crate) mod reading;
mod source;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use craft::color_ui::ui::{ColorPickerDialog, ColorPickerResult};
use craft::ui::contract::ShowContainer as _;
use craft::ui::dialog::{
    Dialog, DialogId, DialogOutput, DialogResult, DialogStack, Prompt, StackDialog, dialog_id,
};
use craft::ui::runtime::focus::Initial;
use craft::ui::runtime::overlay::CloseReason;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{
    Id, Painter, Rect, Response, RichText, ScrollArea, Stroke, StrokeKind, Ui, Vec2, Visuals,
};
use reports_cells::{
    BadEntry, BadFormula, Cell, Figure, Gone, Kind, Look, LookRule, Names, NumberStyle, Place,
    ProjectRef, Report, Shape, Shown, Standing, Tag, When, places_now, work_out_one,
};
use wordcraft_doc::{Pos, Rgb};
use wordcraft_ui_egui::colors::Palette;

pub(crate) use self::bar::{Bar, Deed};
use self::choose::{Choice, OTHER};
pub(crate) use self::insert::InsertDialog;
use self::looks::Part;
use self::near::open_near;
pub(crate) use self::numbers::{ChecksDialog, NumbersDialog};
use self::reading::{READING, Read, Reading};
pub(crate) use self::source::Source;
use crate::joint::Overview;
use crate::looks::COLORS;
use crate::spoken;

const SIZE: Vec2 = Vec2::new(620., 460.);
const LOW: Vec2 = Vec2::new(620., 307.);
/// For the properties of a cell, with its conditions.
const HIGH: Vec2 = Vec2::new(620., 500.);

/// A cell that was made or changed in a dialog.
#[derive(Clone, Debug)]
pub(crate) struct Made {
    pub(crate) cell: Cell,
    pub(crate) project: Option<ProjectRef>,
    /// The tags that its formulas may go by.
    pub(crate) tags: Vec<Tag>,
    /// The cells of checklists that its formulas may name.
    pub(crate) places: Vec<Place>,
    pub(crate) text: String,
    /// It is not in the text yet.
    pub(crate) is_new: bool,
    /// What it was when the dialog opened.
    pub(crate) before: Option<Cell>,
}

/// An id that no other cell has.
fn new_id() -> Option<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn footer(ok: &str, enabled: bool) -> Vec<FooterButton> {
    vec![
        FooterButton::new(ok.to_owned(), DialogRole::Accept).enabled(enabled),
        FooterButton::new("Cancel".to_owned(), DialogRole::Cancel),
    ]
}

/// Shows the body of a dialog in a space of one size. The dialog is measured before it is shown,
/// and that must not run the body, or each control would be there twice.
fn body(ui: &mut Ui, size: Vec2, show: impl FnOnce(&mut Ui)) {
    if ui.is_sizing_pass() {
        ui.allocate_space(size);
        return;
    }
    let size = Vec2::new(size.x.min(ui.available_width()), size.y);
    ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_min_size(size);
        show(ui);
        // The look of egui for it can hardly be told from that of what is chosen.
        if let Some(at) = focused(ui)
            && at.interact_rect.is_positive()
            && !ui.ctx().text_edit_focused()
        {
            // It goes around a control at the edge too.
            let mut painter = ui.painter().clone();
            painter.set_clip_rect(ui.clip_rect().expand(5.));
            ring(&painter, ui.visuals(), at.interact_rect.expand(3.));
        }
    });
}

/// Gives a control without a text of its own a name for who hears the screen.
fn call(control: &Response, name: &str) {
    let ctx = &control.ctx;
    ctx.accesskit_node_builder(control.id, |node| node.set_label(name));
}

/// Marks where the keys are.
fn ring(painter: &Painter, look: &Visuals, at: Rect) {
    let line = Stroke::new(2., look.strong_text_color());
    painter.rect_stroke(at, 2., line, StrokeKind::Inside);
}

/// The control in this part of the dialog that has the keys, if a click does something there.
fn focused(ui: &Ui) -> Option<Response> {
    let id = ui.memory(egui::Memory::focused)?;
    let at = ui.ctx().read_response(id)?;
    let is_here = at.layer_id == ui.layer_id() && ui.min_rect().contains_rect(at.rect);
    (is_here && at.sense.senses_click()).then_some(at)
}

/// Scrolls to the control that the keys came to, at the end of what can be scrolled.
fn follow(ui: &Ui) {
    let now = focused(ui);
    let id = now.as_ref().map(|now| now.id);
    let last = ui.data_mut(|data| {
        let last = data.get_temp_mut_or_default::<Option<Id>>(ui.scope_id().with("focused"));
        std::mem::replace(last, id)
    });
    if let Some(now) = now.filter(|_| last != id) {
        ui.scroll_to_rect(now.rect.expand(4.), None);
    }
}

/// What the keys are about before a dialog is shown.
///
/// The dialogs know the keys of craft's own fields. A field of egui ends with Enter and Escape and
/// tells nobody, so without this each of them would have to be pressed twice.
struct Keys {
    /// The field for text that has the caret.
    field: Option<egui::Id>,
    /// A list to choose from is open, which Escape closes first.
    has_list: bool,
}

impl Keys {
    fn new(ctx: &egui::Context) -> Self {
        let in_field = ctx.text_edit_focused();
        Self {
            field: ctx.memory(|memory| memory.focused().filter(|_| in_field)),
            has_list: egui::Popup::is_any_open(ctx),
        }
    }

    /// Closes the dialog with a key that a field took. Enter closes only one that `is_good`.
    fn close(self, ctx: &egui::Context, shown: &mut DialogOutput, is_top: bool, is_good: bool) {
        if shown.closed.is_some() || !is_top {
            return;
        }
        let pressed = |key| ctx.input(|input| input.key_pressed(key));
        if pressed(egui::Key::Escape) && !self.has_list {
            shown.closed = Some(CloseReason::Escape);
        } else if let Some(field) = self.field
            && pressed(egui::Key::Enter)
        {
            if is_good {
                shown.closed = Some(CloseReason::Enter);
            } else {
                // What is wrong is corrected there.
                ctx.memory_mut(|memory| memory.request_focus(field));
            }
        }
    }
}

/// The first line of a text, not too long for a list.
fn short(text: &str) -> String {
    cut(text, 90)
}

fn cut(text: &str, most: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut out: String = line.chars().take(most).collect();
    if out.len() < text.trim_end().len() {
        out.push('…');
    }
    out
}

/// A text as it is searched: capitals, accents and the sigma at the end of a word make no difference.
fn fold(text: &str) -> String {
    let small = text.chars().flat_map(char::to_lowercase);
    let plain = small.map(|letter| match letter {
        'ά' => 'α',
        'έ' => 'ε',
        'ή' => 'η',
        'ί' | 'ϊ' | 'ΐ' => 'ι',
        'ό' => 'ο',
        'ύ' | 'ϋ' | 'ΰ' => 'υ',
        'ώ' => 'ω',
        'ς' => 'σ',
        other => other,
    });
    plain.collect()
}

/// What is wrong with a formula. Without a project there is more that cannot be known.
fn say(why: &BadEntry, has_project: bool) -> String {
    let why = match why {
        BadEntry::Formula(why) => why,
        BadEntry::Bare(name) => {
            return format!(
                "“{name}” alone is no cell here. Cells of this report are called R1, R2 and so on, \
                 and those of a checklist have the code of their step before them, such as \
                 LOA!{name}."
            );
        }
        BadEntry::NoCell(name) => return format!("This report has no cell {name}."),
        BadEntry::Lost(name) => {
            return format!("{name} is gone, and this report never had its value.");
        }
        BadEntry::ByPlace(name) => {
            return format!(
                "{name} goes by where a cell stands in a table, so it does not work in a report. \
                 Use it in the checklist, and link to that cell."
            );
        }
    };
    match why {
        BadFormula::NoTag(_) | BadFormula::NoTable(_) if !has_project => {
            "No project is open here. Choose its folder first.".into()
        }
        BadFormula::ListUnread => "A checklist of the project cannot be read now.".into(),
        BadFormula::NoTag(name) => format!("The project has no tag “{name}”."),
        BadFormula::Unreadable => {
            "This formula cannot be read. Check its brackets and signs.".into()
        }
        BadFormula::NoCell(name) => format!("The table has no cell {name}."),
        BadFormula::NoTable(name) => format!("The project has no step “{name}”."),
        BadFormula::NoAnswer(name) => {
            format!("The step has no table with a cell “{name}”. Write ANSWER for its answer.")
        }
        BadFormula::NoWord(word) => {
            format!("“{word}” means nothing in a formula. Put texts in quotation marks.")
        }
        BadFormula::Grouped(number) => {
            format!("Write {number} without a dot. In a formula it could also mean decimals.")
        }
        BadFormula::NoFunction => "The formula has a function that is not known.".into(),
        BadFormula::ManyValues => {
            "The formula gives more than one value. A cell can only show one.".into()
        }
        BadFormula::TooLong => "The formula is too long. Split it over several cells.".into(),
    }
}

/// Offers to link to what stands now where a cell of a checklist was. Whether that was taken.
fn offer(ui: &mut Ui, now: &Standing) -> bool {
    let is_taken = ui.button("Link to the cell that is there now").clicked();
    let text = if now.text.is_empty() {
        "empty".to_owned()
    } else {
        cut(&now.text, 40)
    };
    ui.label("It shows:");
    ui.label(RichText::new(text).strong());
    is_taken
}

const CONDITIONS: [(&str, When); 5] = [
    ("is below", When::Below),
    ("is above", When::Above),
    ("is", When::Equal),
    ("is not", When::Other),
    ("is empty", When::Empty),
];

/// What a condition needs that names something in a project, while the report has none.
const NO_PROJECT: &str =
    "This report has no project yet. Insert a cell of one of its checklists first.";

/// The most decimals that a number can be written with here.
const DECIMALS: u8 = 6;

/// A condition as it is typed.
#[derive(Clone, Debug, PartialEq)]
struct Condition {
    when: When,
    limit: String,
    look: Look,
    /// A style of one's own is being chosen.
    is_custom: bool,
    /// How the limit that is kept is typed, and that limit. It stays as it is until another one is
    /// typed: read anew it could mean something else, as 0.1 does once the cell is in hundredths.
    held: Option<(String, String)>,
}

impl Condition {
    /// The limit as it is kept, for the cell `id`.
    fn kept(&self, id: &str, names: &Names) -> Result<String, BadEntry> {
        match &self.held {
            Some((typed, kept)) if *typed == self.limit => Ok(kept.clone()),
            _ => names.read_limit(id, &self.limit),
        }
    }

    /// Shows a limit that is kept as it is typed for the cell `id`.
    fn hold(&mut self, id: &str, names: &Names, kept: String) {
        self.limit = names.typed_limit(id, &kept);
        self.held = Some((self.limit.clone(), kept));
    }
}

/// Changes how a cell looks and behaves.
pub(crate) struct PropertiesDialog {
    report: Report,
    cell: Cell,
    /// What formulas call the cell, such as `R2`.
    name: String,
    /// What is in it, as it is typed.
    typed: String,
    conditions: Vec<Condition>,
    style: NumberStyle,
    /// By the number format that is chosen now, for what is typed in a condition.
    names: Names,
    /// The project, if it can be read: conditions may name cells of its checklists.
    source: Option<Source>,
    /// The project that is still being read.
    reading: Option<Reading<Source>>,
    /// Why there is no project, and what to do about it.
    trouble: String,
    worked: Option<Judged>,
    /// The colors that are offered.
    palette: Palette,
    /// The condition, and the part of its look, that any other color is being chosen for.
    picking: Option<(usize, Part)>,
    /// The dialog for that, until it is shown.
    picker: Option<ColorPickerDialog>,
}

/// What comes of the choices, which is only worked out again once they are others.
struct Judged {
    cell: Cell,
    conditions: Vec<Condition>,
    made: Result<(Cell, Shown), String>,
}

impl PropertiesDialog {
    pub(crate) fn new(
        ctx: &egui::Context,
        report: Report,
        id: &str,
        tied: Option<&ProjectRef>,
        near: &[PathBuf],
        style: NumberStyle,
        palette: Palette,
    ) -> Option<Self> {
        let cell = report.cell(id)?.clone();
        let reading = {
            let (report, cell, tied) = (report.clone(), cell.clone(), tied.cloned());
            let near = near.to_vec();
            Reading::start(ctx, move || {
                let how = "Click it on the Slide tab, and then “Find the project…”.";
                let source = open_near(&report, Some(&cell), tied.as_ref(), &near, how)?;
                // Conditions may name any of them, and each would be waited for.
                source.snapshot.work_out_all();
                Ok(source)
            })
        };
        field::begin_anew(ctx);
        // What the report knows by itself is there at once.
        let names = Names::new(&report, None, &style);
        let conditions = cell.looks.iter().map(|rule| {
            let mut condition = Condition {
                when: rule.when,
                limit: String::new(),
                look: rule.look,
                is_custom: looks::is_custom(rule.look),
                held: None,
            };
            condition.hold(id, &names, rule.limit.clone());
            condition
        });
        let mut out = Self {
            conditions: conditions.collect(),
            name: report.name(id)?,
            typed: names.typed_kind(&cell.kind),
            report,
            cell,
            style,
            names,
            source: None,
            reading: Some(reading),
            trouble: String::new(),
            worked: None,
            palette,
            picking: None,
            picker: None,
        };
        if let Some(found) = Reading::wait(&mut out.reading) {
            out.set_source(found);
        }
        Some(out)
    }

    /// The dialog with all colors, once it is asked for.
    pub(crate) const fn take_picker(&mut self) -> Option<ColorPickerDialog> {
        self.picker.take()
    }

    /// Takes the color that was chosen there. Returns it, to offer it again.
    pub(crate) fn picked(&mut self, result: &ColorPickerResult) -> Option<[u8; 3]> {
        let (ix, part) = self.picking.take()?;
        let condition = self.conditions.get_mut(ix)?;
        let color = looks::picked(&mut condition.look, part, result);
        let recent = &mut self.palette.recent;
        let chosen = Rgb(color[0], color[1], color[2]);
        recent.retain(|other| *other != chosen);
        recent.insert(0, chosen);
        Some(color)
    }

    /// The cell and what it says that it shows.
    #[cfg(test)]
    pub(crate) fn says(&mut self) -> Option<(String, String)> {
        let (cell, shown) = self.made().ok()?;
        Some((cell.id.clone(), shown.text.clone()))
    }

    #[cfg(test)]
    pub(crate) const fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Takes the project once it was read. What was typed meanwhile stays, and means the same.
    fn set_source(&mut self, found: Read<Source>) {
        (self.source, self.trouble) = match found {
            Ok(source) => (Some(source), String::new()),
            Err(why) => (None, why.unwrap_or_else(|| NO_PROJECT.to_owned())),
        };
        let source = self.source.as_ref();
        let is_own = source.is_some_and(|source| source.is_of(&self.report));
        let old = self.name_anew();
        self.typed = self.names.typed_kind(&self.cell.kind);
        for condition in &mut self.conditions {
            match &condition.held {
                Some((typed, kept)) if *typed == condition.limit => {
                    let kept = kept.clone();
                    condition.hold(&self.cell.id, &self.names, kept);
                }
                _ if is_own && condition.limit.starts_with('=') => {
                    condition.limit = self.names.renamed(&condition.limit, &old);
                }
                _ => {}
            }
        }
        self.worked = None;
    }

    /// Says what is wrong with a condition.
    fn say(&self, why: &BadEntry) -> String {
        let is_of_project = matches!(
            why,
            BadEntry::Lost(_)
                | BadEntry::Formula(
                    BadFormula::NoTag(_)
                        | BadFormula::NoTable(_)
                        | BadFormula::NoCell(_)
                        | BadFormula::NoAnswer(_)
                )
        );
        // Nobody knows what it has then, and a folder cannot be chosen here.
        if is_of_project && self.source.is_none() {
            return self.trouble.clone();
        }
        say(why, self.source.is_some())
    }

    /// Reads and writes limits by the project and the number format that are there now. Returns how
    /// it was done until now.
    fn name_anew(&mut self) -> Names {
        let snapshot = self.source.as_ref().map(|source| &source.snapshot);
        let new = Names::new(&self.changed(), snapshot, &self.style);
        std::mem::replace(&mut self.names, new)
    }

    /// Writes the limits as they are typed with the number format that was just chosen. They mean
    /// the same as they did.
    fn write_limits(&mut self) {
        let old = self.name_anew();
        for condition in &mut self.conditions {
            if let Ok(kept) = condition.kept(&self.cell.id, &old) {
                condition.hold(&self.cell.id, &self.names, kept);
            }
        }
    }

    /// The report with this cell as it is chosen now, but for its conditions.
    fn changed(&self) -> Report {
        let mut report = self.report.clone();
        for cell in &mut report.cells {
            if cell.id == self.cell.id {
                cell.clone_from(&self.cell);
                cell.looks.clear();
            }
        }
        report
    }

    /// The cell with what is chosen now, and what that shows.
    fn make(&self) -> Result<(Cell, Shown), String> {
        let mut report = self.changed();
        let mut cell = self.cell.clone();
        cell.looks.clear();
        let snapshot = self.source.as_ref().map(|source| &source.snapshot);
        for (ix, condition) in self.conditions.iter().enumerate() {
            let limit = if condition.when == When::Empty {
                String::new()
            } else {
                let kept = condition.kept(&cell.id, &self.names);
                kept.map_err(|why| format!("Condition {}: {}", ix + 1, self.say(&why)))?
            };
            if limit.is_empty() && condition.when != When::Empty {
                return Err(format!("Condition {} has nothing to compare with.", ix + 1));
            }
            let is_text =
                !limit.starts_with('=') && matches!(Figure::read(&limit), Figure::Text(_));
            if is_text && matches!(condition.when, When::Below | When::Above) {
                return Err(format!(
                    "Condition {}: a cell can only be below or above a number or a date. Type = \
                     before a cell of a checklist, such as =LOA!B1.",
                    ix + 1
                ));
            }
            cell.looks.push(LookRule {
                when: condition.when,
                limit,
                look: condition.look,
            });
        }
        let place = report.cells.iter_mut().find(|held| held.id == cell.id);
        place.ok_or("The cell is gone.")?.clone_from(&cell);
        let shown = work_out_one(
            &report,
            snapshot.ok_or(Gone::Project),
            &self.style,
            &cell.id,
        );
        Ok((cell, shown.ok_or("The cell is gone.")?))
    }

    fn made(&mut self) -> Result<&(Cell, Shown), &str> {
        if self.reading.is_some() {
            return Err(READING);
        }
        let is_same = |held: &Judged| held.cell == self.cell && held.conditions == self.conditions;
        let held = self.worked.take().filter(is_same);
        let held = held.unwrap_or_else(|| Judged {
            cell: self.cell.clone(),
            conditions: self.conditions.clone(),
            made: self.make(),
        });
        let held = self.worked.insert(held);
        held.made.as_ref().map_err(String::as_str)
    }

    fn body(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Cell ID:").heading());
            ui.label(RichText::new(&self.name).heading().strong());
            ui.weak(format!(
                "Formulas of this report call it so, such as ={}*2.",
                self.name
            ));
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new(cut(&self.cell.label, 50)).strong());
            // Of a formula that is the label already.
            if self.typed != self.cell.label {
                ui.label(RichText::new(cut(&self.typed, 40)).monospace());
            }
        });
        let is_reading = self.reading.is_some();
        ui.horizontal_wrapped(|ui| match self.made() {
            _ if is_reading => {
                ui.weak(READING);
            }
            Ok((_, shown)) => {
                let text = if shown.text.is_empty() {
                    "empty".to_owned()
                } else {
                    short(&shown.text)
                };
                ui.label("Shows:");
                looks::preview(ui, text, shown.look);
            }
            Err(why) => {
                spoken::fault(ui, why);
            }
        });
        ui.separator();
        ui.label(RichText::new("Number format").strong());
        let before = self.cell.shape;
        self.format(ui);
        if self.cell.shape != before {
            self.write_limits();
        }
        ui.separator();
        ui.label(RichText::new("Behaviour").strong());
        ui.checkbox(
            &mut self.cell.locked,
            "Locked: it cannot be deleted, or given another link or formula. New values still come.",
        );
        ui.checkbox(
            &mut self.cell.required,
            "Must be filled in: it is marked in red while it is empty.",
        );
        ui.separator();
        ui.label(RichText::new("Style by condition").strong());
        ui.weak(
            "The first that holds counts. Compare with a number, a text or a cell: R2, or with = \
             before a cell of a checklist, =LOA!B1.",
        );
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(150.)
            .show(ui, |ui| {
                self.looks(ui);
                follow(ui);
            });
        if ui.button("Add condition").clicked() {
            self.conditions.push(Condition {
                when: When::Below,
                limit: "0".into(),
                look: Look::of(COLORS[0].1),
                is_custom: false,
                held: None,
            });
        }
    }

    fn format(&mut self, ui: &mut Ui) {
        let shape = &mut self.cell.shape;
        let mut decimals = match *shape {
            Some(Shape::Number(decimals) | Shape::Percent(decimals)) => Some(decimals),
            _ => None,
        };
        let now = decimals.unwrap_or(2);
        ui.horizontal(|ui| {
            let of_link = matches!(self.cell.kind, Kind::Link { .. });
            let own = if of_link {
                "As in the checklist"
            } else {
                "As it comes"
            };
            let shapes = [
                (own, None, shape.is_none()),
                (
                    "Number",
                    Some(Shape::Number(now)),
                    matches!(shape, Some(Shape::Number(_))),
                ),
                (
                    "Percent",
                    Some(Shape::Percent(now)),
                    matches!(shape, Some(Shape::Percent(_))),
                ),
                ("Date", Some(Shape::Date), *shape == Some(Shape::Date)),
            ];
            for (name, wanted, is_on) in shapes {
                if ui.radio(is_on, name).clicked() {
                    *shape = wanted;
                }
            }
            if let Some(decimals) = &mut decimals {
                let field = ui.add(egui::DragValue::new(decimals).range(0..=DECIMALS));
                call(&field, "Decimals");
                ui.label("decimals");
            }
        });
        if let (Some(chosen), Some(Shape::Number(held) | Shape::Percent(held))) = (decimals, shape)
        {
            *held = chosen;
        }
    }

    fn looks(&mut self, ui: &mut Ui) {
        let mut gone = None;
        for (ix, condition) in self.conditions.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                let name_of = |when| CONDITIONS.iter().find(|(_, held)| *held == when);
                let mut is_chosen = false;
                let list = egui::ComboBox::from_id_salt(("condition", ix))
                    .width(90.)
                    .selected_text(name_of(condition.when).map_or("", |(name, _)| name))
                    .show_ui(ui, |ui| {
                        for (name, when) in CONDITIONS {
                            let line = ui.selectable_value(&mut condition.when, when, name);
                            is_chosen |= line.clicked();
                        }
                        if is_chosen {
                            // A click closes it, but a key does not.
                            ui.close();
                        }
                    });
                call(&list.response, "Condition");
                if is_chosen {
                    list.response.request_focus();
                }
                let limit = egui::TextEdit::singleline(&mut condition.limit)
                    .background_color(ui.visuals().widgets.inactive.bg_fill)
                    .desired_width(120.);
                let limit = ui.add_enabled(condition.when != When::Empty, limit);
                call(&limit, "Compare with");
                looks::chips(ui, &mut condition.look, &mut condition.is_custom);
                if ui.button("Remove").clicked() {
                    gone = Some(ix);
                }
            });
            if condition.is_custom {
                let wanted = ui.push_id(("custom", ix), |ui| {
                    let row = |ui: &mut Ui| looks::custom(ui, &mut condition.look, &self.palette);
                    ui.horizontal_wrapped(row).inner
                });
                if let Some(part) = wanted.inner {
                    self.picking = Some((ix, part));
                    self.picker = Some(looks::all_colors(&condition.look, part));
                }
            }
        }
        if let Some(gone) = gone {
            self.conditions.remove(gone);
        }
    }
}

impl StackDialog for PropertiesDialog {
    type Result = Option<Made>;

    fn id(&self) -> DialogId {
        dialog_id("slide.properties")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Self::Result>> {
        if let Some(found) = Reading::take(&mut self.reading) {
            self.set_source(found);
        }
        let is_good = self.made().is_ok();
        let keys = Keys::new(ui.ctx());
        let mut shown = Dialog::new("Cell Properties".to_owned())
            .buttons(footer("Change", is_good))
            .close_on_enter(is_good)
            .initial_focus(Initial::First)
            .show(ui, |ui, _| body(ui, HIGH, |ui| self.body(ui)));
        keys.close(
            ui.ctx(),
            &mut shown.output,
            stack.is_top(self.id()),
            is_good,
        );
        shown.output.result(|| {
            let (cell, shown) = self.made().ok()?.clone();
            let mut report = self.changed();
            let place = report.cells.iter_mut().find(|held| held.id == cell.id);
            place?.clone_from(&cell);
            let source = self.source.as_ref();
            let places = source.map(|source| places_now(&report, &source.snapshot));
            Some(Made {
                project: source
                    .filter(|_| cell.is_of_project())
                    .map(|source| source.project.clone()),
                cell,
                tags: source.map_or(report.tags, |source| source.snapshot.tags().to_vec()),
                places: places.unwrap_or(report.places),
                text: shown.text,
                is_new: false,
                before: self.report.cell(&self.cell.id).cloned(),
            })
        })
    }
}

/// What was chosen of a cell that needs a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Chosen {
    /// To go to it.
    Go(String),
    /// To go to a total.
    GoTo(Pos),
    /// To link it to what stands now where `lost` was.
    Relink {
        cell: String,
        lost: String,
        now: Standing,
    },
    /// The project of the report is there now.
    Moved(ProjectRef),
    /// The report is to have this project.
    Tie(ProjectRef),
    /// To link the report to this project, in which it lies.
    Link(ProjectRef),
    /// To write numbers as the project does.
    Switch,
    /// To list the numbers in the text that are still to be looked at.
    Check,
}

/// Says which project the report is tied to, and which cells need a look.
pub(crate) struct ProjectDialog {
    overview: Overview,
    picked: Option<Chosen>,
    /// The cells are being read again. What there was to say of them stays until then, so that a
    /// list keeps its place.
    is_waiting: bool,
    /// Where the project is, once that was chosen.
    folder: Option<Receiver<Option<PathBuf>>>,
    trouble: Option<String>,
    /// Where the report is.
    path: Option<PathBuf>,
    /// The projects that it can be tied to, while they are offered.
    choice: Option<Choice>,
}

impl ProjectDialog {
    /// For the report at `path`.
    pub(crate) fn new(ctx: &egui::Context, overview: Overview, path: Option<PathBuf>) -> Self {
        let choice = overview.project.is_none();
        let choice = choice.then(|| Choice::new(ctx, path.clone()));
        Self {
            is_waiting: !overview.is_read,
            overview,
            picked: None,
            folder: None,
            trouble: None,
            path,
            choice,
        }
    }

    /// Takes how the report is now.
    pub(crate) fn set(&mut self, overview: Overview) {
        self.is_waiting = !overview.is_read;
        if overview.is_read || !self.overview.is_read {
            self.overview = overview;
        }
    }

    /// What is to be done while it stays open.
    pub(crate) fn take_picked(&mut self) -> Option<Chosen> {
        self.picked.take()
    }

    pub(crate) fn say(&mut self, trouble: String) {
        self.trouble = Some(trouble);
    }

    /// Says how numbers are written.
    fn numbers(&mut self, ui: &mut Ui) {
        let now = self.overview.numbers.sample();
        ui.label(format!("Numbers and dates are written like {now}."));
        if let Some(others) = &self.overview.others {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("The project writes them like {}.", others.sample()));
                if ui.button("Switch This Report…").clicked() {
                    self.picked = Some(Chosen::Switch);
                }
            });
        }
        let codes = self.overview.codes;
        let button = match self.overview.to_check {
            0 if codes == 0 => return,
            count if codes > 0 => match count + codes {
                1 => "1 Number to Look at…".to_owned(),
                count => format!("{count} Numbers to Look at…"),
            },
            1 => "1 Number in the Text to Look at…".to_owned(),
            count => format!("{count} Numbers in the Text to Look at…"),
        };
        if ui.button(button).clicked() {
            self.picked = Some(Chosen::Check);
        }
    }

    fn body(&mut self, ui: &mut Ui) {
        if let Some(project) = &self.overview.project {
            ui.label(RichText::new(&project.name).strong());
            let path = project.path.display().to_string();
            ui.add(egui::Label::new(path).selectable(true).wrap());
            self.find(ui);
            self.link(ui);
            // With cells of it in the text the report can have no other.
            if self.choice.is_some() && !self.overview.is_tied {
                self.choose(ui);
            } else if !self.overview.is_tied && ui.button(OTHER).clicked() {
                self.choice = Some(Choice::new(ui.ctx(), self.path.clone()));
            }
        } else {
            ui.label("This report is not tied to a project yet. Choose the one that it is about:");
            self.choose(ui);
        }
        if let Some(trouble) = &self.trouble {
            spoken::fault(ui, trouble);
        }
        self.numbers(ui);
        ui.separator();
        let count = match self.overview.cells {
            0 => "The report has no cells.".to_owned(),
            1 => "The report has 1 cell.".to_owned(),
            count => format!("The report has {count} cells."),
        };
        ui.label(count);
        if self.is_waiting {
            let is_one = self.overview.cells == 1;
            ui.weak(if is_one {
                "It is still being read."
            } else {
                "They are still being read."
            });
        }
        if self.overview.look_at.is_empty() {
            if self.overview.cells > 0 && !self.is_waiting {
                ui.label(if self.overview.cells == 1 {
                    "It is up to date."
                } else {
                    "All of them are up to date."
                });
            }
            return;
        }
        ui.label(if self.overview.look_at.len() == 1 {
            "This one needs a look. Click it to go there:"
        } else {
            "These need a look. Click one to go there:"
        });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for look in &self.overview.look_at {
                if ui.selectable_label(false, short(&look.what)).clicked() {
                    let go = look.total.clone().map(Chosen::GoTo);
                    self.picked = go.or_else(|| Some(Chosen::Go(look.id.clone())));
                }
                ui.weak(&look.why);
                for lost in &look.lost {
                    let Some(now) = &lost.now else {
                        continue;
                    };
                    let is_taken = ui.horizontal_wrapped(|ui| {
                        if self.is_waiting {
                            ui.disable();
                        }
                        if look.lost.len() > 1 {
                            ui.label(RichText::new(&lost.name).monospace());
                        }
                        offer(ui, now)
                    });
                    if is_taken.inner {
                        self.picked = Some(Chosen::Relink {
                            cell: look.id.clone(),
                            lost: lost.link.clone(),
                            now: now.clone(),
                        });
                    }
                }
            }
            follow(ui);
        });
    }
}

impl StackDialog for ProjectDialog {
    type Result = Option<Chosen>;

    fn id(&self) -> DialogId {
        dialog_id("slide.project")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let close = FooterButton::new("Close".to_owned(), DialogRole::Cancel);
        let keys = Keys::new(ui.ctx());
        // The list of the cells needs room below what there is to say of the project.
        let has_more = self.choice.is_some()
            || self.overview.is_away
            || self.overview.around.is_some()
            || self.overview.others.is_some()
            || self.overview.to_check + self.overview.codes > 0;
        let size = if has_more { SIZE } else { LOW };
        let mut shown = Dialog::new("Project of This Report".to_owned())
            .buttons(vec![close])
            .initial_focus(Initial::First)
            .show(ui, |ui, _| body(ui, size, |ui| self.body(ui)));
        keys.close(ui.ctx(), &mut shown.output, stack.is_top(self.id()), false);
        // All else is done while it stays open.
        if let Some(picked) = self.picked.take_if(|picked| {
            matches!(
                picked,
                Chosen::Go(_) | Chosen::GoTo(_) | Chosen::Switch | Chosen::Check | Chosen::Tie(_)
            )
        }) {
            return Some(DialogResult::Ok(Some(picked)));
        }
        shown.output.result(|| None)
    }
}

/// Asks what to do with a file that another program changed since it was opened or saved here.
pub(crate) struct OverwriteDialog {
    name: String,
}

/// What to do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overwrite {
    /// Write over it.
    Yes,
    /// Leave it, and save as another file.
    SaveAs,
}

impl OverwriteDialog {
    pub(crate) const fn new(name: String) -> Self {
        Self { name }
    }
}

impl StackDialog for OverwriteDialog {
    type Result = Overwrite;

    fn id(&self) -> DialogId {
        dialog_id("slide.overwrite")
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let message = format!(
            "“{}” was changed by another program after it was opened or saved here. If you \
             overwrite it, what is in it now is lost.",
            self.name
        );
        // Enter must not be what loses it.
        let answers = [
            FooterButton::new("Save As…".to_owned(), DialogRole::Accept),
            FooterButton::new("Overwrite".to_owned(), DialogRole::Destructive),
            FooterButton::new("Cancel".to_owned(), DialogRole::Cancel),
        ];
        let shown = Prompt::new("The File Was Changed".to_owned(), message)
            .answers(answers)
            .show(ui);
        match shown.picked {
            Some(0) => Some(DialogResult::Ok(Overwrite::SaveAs)),
            Some(1) => Some(DialogResult::Ok(Overwrite::Yes)),
            _ => shown.closed.map(|_| DialogResult::Cancel),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_cut_at_a_letter_and_says_so() {
        assert_eq!(short("One line"), "One line");
        assert_eq!(short("One line\n"), "One line");
        assert_eq!(short("One line\nand more"), "One line…");
        assert_eq!(cut("Έλεγχος", 3), "Έλε…");
        assert_eq!(cut("Έλεγχος", 7), "Έλεγχος");
        assert_eq!(cut("", 3), "");
    }

    #[test]
    fn a_search_goes_by_letters_not_by_accents() {
        for typed in ["ΕΛΕΓΧΟΣ", "ελεγχος", "Έλεγχος", "έλεγχοσ"] {
            assert_eq!(fold(typed), "ελεγχοσ");
        }
        assert!(fold("Προσωπικό").contains(&fold("ΠΡΟΣ")));
        assert_eq!(fold("ΰΐ"), "υι");
    }

    #[test]
    fn the_frame_around_a_control_at_the_edge_is_whole() {
        let ctx = egui::Context::default();
        let mut shown = |ui: &mut Ui| {
            let edge = Rect::from_min_size(egui::pos2(50., 50.), Vec2::splat(200.));
            let inside = egui::UiBuilder::new().max_rect(edge);
            ui.scope_builder(inside, |ui| {
                ui.set_clip_rect(edge);
                body(ui, edge.size(), |ui| {
                    ui.button("Close").request_focus();
                });
            });
        };
        let mut frame = || {
            let mut done = ctx.run_ui(egui::RawInput::default(), &mut shown);
            done.textures_delta.clear();
            done.shapes
        };
        frame();
        let shapes = frame();
        let is_frame = |shape: &&egui::epaint::ClippedShape| matches!(&shape.shape, egui::Shape::Rect(held) if held.rect.min == egui::pos2(47., 47.));
        let frame = shapes.iter().find(is_frame).unwrap();
        let drawn = frame.shape.visual_bounding_rect();
        assert!(frame.clip_rect.contains_rect(drawn), "{frame:?}");
    }
}

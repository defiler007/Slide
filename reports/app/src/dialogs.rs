// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The dialogs that make cells.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use craft::ui::contract::ShowContainer as _;
use craft::ui::dialog::{
    Dialog, DialogId, DialogOutput, DialogResult, DialogStack, Prompt, StackDialog, dialog_id,
};
use craft::ui::runtime::overlay::CloseReason;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Color32, RichText, ScrollArea, Ui};
use reports_cells::{
    BadFormula, Cell, CellId, ColorRule, Figure, Gone, Kind, ListChoice, NumberStyle, ProjectRef,
    Report, Shape, Shown, Snapshot, StepChoice, Tag, When, cell_name, find_project_root,
    is_before_tag, load_project, read_formula, read_limit, typed_formula, typed_limit, work_out,
};

use crate::doc_cells::COLORS;
use crate::joint::Overview;

const WIDTH: f32 = 620.;
const HEIGHT: f32 = 460.;

/// A cell that was made or changed in a dialog.
#[derive(Clone, Debug)]
pub(crate) struct Made {
    pub(crate) cell: Cell,
    pub(crate) project: Option<ProjectRef>,
    /// The tags that its formulas may go by.
    pub(crate) tags: Vec<Tag>,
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
fn body(ui: &mut Ui, height: f32, show: impl FnOnce(&mut Ui)) {
    if ui.is_sizing_pass() {
        ui.allocate_space(egui::vec2(WIDTH, height));
        return;
    }
    let size = egui::vec2(WIDTH.min(ui.available_width()), height);
    ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_min_size(size);
        show(ui);
    });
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

/// What was clicked in a step.
enum Clicked {
    Answer,
    /// A cell of its table, with its name and value.
    Cell(CellId, String, String),
}

/// Chooses what a cell is linked to.
pub(crate) struct LinkDialog {
    /// The cell that gets another link, else it is a new one.
    held: Option<Cell>,
    /// The only project that the report can be linked to, once it is linked to one.
    fixed: Option<String>,
    project: Option<ProjectRef>,
    choices: Vec<ListChoice>,
    trouble: Option<String>,
    search: String,
    picked: Option<(Kind, String, String)>,
    style: NumberStyle,
    folder: Option<Receiver<Option<PathBuf>>>,
}

impl LinkDialog {
    /// `tied` is the project that other cells are linked to. `near` is where the report is, or where
    /// the project was last.
    pub(crate) fn new(
        held: Option<Cell>,
        tied: Option<&ProjectRef>,
        near: &[PathBuf],
        style: NumberStyle,
    ) -> Self {
        let mut out = Self {
            held,
            fixed: tied.map(|project| project.id.clone()),
            project: None,
            choices: Vec::new(),
            trouble: None,
            search: String::new(),
            picked: None,
            style,
            folder: None,
        };
        for place in near {
            if out.project.is_none() {
                out.open(place);
            }
        }
        if out.project.is_none() && out.fixed.is_none() {
            out.trouble = None;
        }
        out
    }

    /// Reads the project that `place` is in.
    fn open(&mut self, place: &Path) {
        let Some(root) = place.ancestors().find_map(find_project_root) else {
            self.trouble = Some("There is no Slide project in this folder.".into());
            return;
        };
        let project = match load_project(&root) {
            Ok(project) => project,
            Err(why) => {
                self.trouble = Some(format!("This project cannot be read: {why}"));
                return;
            }
        };
        if self.fixed.as_ref().is_some_and(|id| *id != project.file.id) {
            self.trouble = Some("The other cells are linked to another project.".into());
            return;
        }
        match Snapshot::read(&project.root) {
            Ok(read) => {
                self.choices = read.choices(&self.style);
                self.trouble = None;
                self.picked = None;
                self.project = Some(ProjectRef {
                    id: project.file.id,
                    name: project.file.name,
                    path: project.root,
                });
            }
            Err(why) => self.trouble = Some(why.to_string()),
        }
    }

    fn body(&mut self, ui: &mut Ui) {
        if let Some(folder) = &self.folder
            && let Ok(chosen) = folder.try_recv()
        {
            self.folder = None;
            if let Some(chosen) = chosen {
                self.open(&chosen);
            }
        }
        ui.horizontal(|ui| {
            let name = self.project.as_ref().map(|project| project.name.as_str());
            ui.label(RichText::new(name.unwrap_or("No project")).strong());
            let button = egui::Button::new("Choose project folder…");
            if ui.add_enabled(self.folder.is_none(), button).clicked() {
                self.folder = Some(choose_folder(ui.ctx()));
            }
        });
        if let Some(trouble) = &self.trouble {
            ui.colored_label(ui.visuals().error_fg_color, trouble);
        }
        let search = egui::TextEdit::singleline(&mut self.search)
            .hint_text("Search codes, texts and answers")
            .desired_width(WIDTH);
        ui.add(search);
        ScrollArea::vertical()
            .auto_shrink(false)
            .max_height(HEIGHT - 90.)
            .show(ui, |ui| self.lists(ui));
        let what = self.picked.as_ref().map_or_else(
            || "Click an answer or a cell of a table.".to_owned(),
            |(_, label, text)| format!("{label}: {}", if text.is_empty() { "empty" } else { text }),
        );
        ui.label(what);
    }

    fn lists(&mut self, ui: &mut Ui) {
        let search = fold(self.search.trim());
        let mut clicked = None;
        for list in &self.choices {
            let steps: Vec<_> = list
                .steps
                .iter()
                .filter(|step| matches(step, &search))
                .collect();
            if steps.is_empty() {
                continue;
            }
            egui::CollapsingHeader::new(RichText::new(&list.title).strong())
                .id_salt(&list.id)
                .default_open(!search.is_empty() || self.choices.len() == 1)
                .open((!search.is_empty()).then_some(true))
                .show(ui, |ui| {
                    for step in steps {
                        if let Some(cell) = self.step(ui, step) {
                            clicked = Some((list, step, cell));
                        }
                    }
                });
        }
        if let Some((list, step, cell)) = clicked {
            let mut label = format!("{} · {}", list.title, step.code);
            let mut text = step.answer.clone();
            if let Clicked::Cell(_, name, shown) = &cell {
                label.push_str(" · ");
                label.push_str(name);
                text.clone_from(shown);
            }
            let kind = Kind::Link {
                list: list.id.clone(),
                step: step.id.clone(),
                cell: match cell {
                    Clicked::Answer => None,
                    Clicked::Cell(id, ..) => Some(id),
                },
            };
            self.picked = Some((kind, label, text));
        }
    }

    /// Shows a step, and says what was clicked in it.
    fn step(&self, ui: &mut Ui, step: &StepChoice) -> Option<Clicked> {
        let is_picked = |id: Option<&CellId>| {
            matches!(&self.picked, Some((Kind::Link { step: held, cell, .. }, ..))
                if *held == step.id && cell.as_ref() == id)
        };
        let title = format!("{}  {}", step.code, short(&step.text));
        if step.rows.is_empty() {
            let answer = if step.answer.is_empty() {
                "—"
            } else {
                &step.answer
            };
            let line = format!("{title}  →  {}", short(answer));
            return ui
                .selectable_label(is_picked(None), line)
                .clicked()
                .then_some(Clicked::Answer);
        }
        ui.label(title);
        let mut clicked = None;
        ScrollArea::horizontal().id_salt(&step.id).show(ui, |ui| {
            egui::Grid::new(&step.id).striped(true).show(ui, |ui| {
                for (row, cells) in step.rows.iter().enumerate() {
                    ui.weak((row + 1).to_string());
                    for (column, (id, text)) in cells.iter().enumerate() {
                        let shown = if text.is_empty() { "·" } else { text };
                        let label = ui.selectable_label(is_picked(Some(id)), short(shown));
                        if label.clicked() {
                            let name = cell_name(column, row);
                            clicked = Some(Clicked::Cell(id.clone(), name, text.clone()));
                        }
                    }
                    ui.end_row();
                }
            });
        });
        clicked
    }
}

fn matches(step: &StepChoice, search: &str) -> bool {
    let holds = |text: &str| fold(text).contains(search);
    search.is_empty()
        || [&step.code, &step.text, &step.answer]
            .into_iter()
            .any(|text| holds(text))
        || step.rows.iter().flatten().any(|(_, text)| holds(text))
}

/// Asks for a folder on a thread of its own, as the window goes on meanwhile.
fn choose_folder(ctx: &egui::Context) -> Receiver<Option<PathBuf>> {
    let (tell, chosen) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let folder = rfd::FileDialog::new()
            .set_title("Choose a Slide project")
            .pick_folder();
        let _ = tell.send(folder);
        ctx.request_repaint();
    });
    chosen
}

impl StackDialog for LinkDialog {
    type Result = Option<Made>;

    fn id(&self) -> DialogId {
        dialog_id("slide.link")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let ok = if self.held.is_some() {
            "Change"
        } else {
            "Insert"
        };
        let keys = Keys::new(ui.ctx());
        let is_good = self.picked.is_some();
        let mut shown = Dialog::new("Link to Slide".to_owned())
            .buttons(footer(ok, is_good))
            .close_on_enter(is_good)
            .show(ui, |ui, _| body(ui, HEIGHT, |ui| self.body(ui)));
        keys.close(
            ui.ctx(),
            &mut shown.output,
            stack.is_top(self.id()),
            is_good,
        );
        shown.output.result(|| {
            let (kind, label, text) = self.picked.clone()?;
            let is_new = self.held.is_none();
            let cell = match self.held.clone() {
                Some(held) => Cell {
                    label,
                    // The number format was for what it showed before.
                    shape: held.shape.filter(|_| held.kind == kind),
                    kind,
                    ..held
                },
                None => Cell::new(new_id()?, label, kind),
            };
            Some(Made {
                cell,
                project: self.project.clone(),
                tags: Vec::new(),
                text,
                before: self.held.clone(),
                is_new,
            })
        })
    }
}

/// The ways to write a number that the dialog offers, each as it would look here.
fn shapes(style: &NumberStyle) -> [(String, Option<Shape>); 6] {
    let shown = |number, shape| (style.number(number, shape), Some(shape));
    [
        ("As it comes".to_owned(), None),
        shown(1234., Shape::Number(0)),
        shown(1234.56, Shape::Number(2)),
        shown(0.12, Shape::Percent(0)),
        shown(0.1234, Shape::Percent(2)),
        ("Date".to_owned(), Some(Shape::Date)),
    ]
}

/// Types a formula over the cells of the report.
pub(crate) struct FormulaDialog {
    /// The report with this cell in it, last if it is new.
    report: Report,
    id: String,
    typed: String,
    is_new: bool,
    before: Option<Cell>,
    style: NumberStyle,
}

impl FormulaDialog {
    /// Without `id` it is a new cell. `None` if the system gives no random numbers for its id.
    pub(crate) fn new(mut report: Report, id: Option<&str>, style: NumberStyle) -> Option<Self> {
        let before = id.and_then(|id| report.cell(id)).cloned();
        let (id, typed, is_new) = if let Some(id) = id {
            let typed = match &report.cell(id)?.kind {
                Kind::Formula { formula } => typed_formula(&report, id, formula, &style),
                Kind::Link { .. } => return None,
            };
            (id.to_owned(), typed, false)
        } else {
            let id = new_id()?;
            let kind = Kind::Formula {
                formula: String::new(),
            };
            report
                .cells
                .push(Cell::new(id.clone(), String::new(), kind));
            (id, "=".to_owned(), true)
        };
        Some(Self {
            report,
            id,
            typed,
            is_new,
            before,
            style,
        })
    }

    /// The cell with what is typed now, and what that shows.
    fn made(&self) -> Result<(Cell, String), String> {
        let typed = self.typed.trim();
        let typed = if typed.starts_with('=') {
            typed.to_owned()
        } else {
            format!("={typed}")
        };
        let formula = read_formula(&self.report, &self.id, &typed, &self.style)
            .map_err(|why| say(&why, &self.report))?;
        let mut report = self.report.clone();
        let cell = report.cells.iter_mut().find(|cell| cell.id == self.id);
        let cell = cell.ok_or("The cell is gone.")?;
        cell.kind = Kind::Formula { formula };
        cell.label = typed;
        let mut cell = cell.clone();
        // With the last values of the links, which are those on the page.
        let shown = work_out(&report, Err(Gone::Project), &self.style);
        let shown = shown.into_iter().find(|shown| shown.id == self.id);
        let shown = shown.ok_or("The cell is gone.")?;
        cell.last = shown.held;
        Ok((cell, shown.text))
    }

    /// Shows the tags of the project. Returns the name of one that was clicked.
    fn tag(&self, ui: &mut Ui) -> Option<String> {
        if self.report.tags.is_empty() {
            return None;
        }
        let mut clicked = None;
        ui.label("Or a tag: SUMTAG adds up what has it, COUNTTAG counts it, TAGVALUE takes the only one.");
        ScrollArea::vertical()
            .id_salt("tags")
            .auto_shrink([false, true])
            .max_height(34.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for tag in &self.report.tags {
                        let about = [("Sum", &tag.sum), ("Count", &tag.count)].map(|(name, of)| {
                            format!("{name}: {}", Figure::from(of).shown(None, &self.style))
                        });
                        let button = ui.button(cut(&tag.name, 30));
                        if button.on_hover_text(about.join("\n")).clicked() {
                            clicked = Some(tag.name.clone());
                        }
                    }
                });
            });
        clicked
    }

    fn body(&mut self, ui: &mut Ui) {
        ui.label("Click a cell to put it in the formula.");
        let field = ui.scope_id().with("formula");
        let mut clicked = None;
        let shown = work_out(&self.report, Err(Gone::Project), &self.style);
        let for_tags = if self.report.tags.is_empty() { 0. } else { 60. };
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(HEIGHT / 1.5 - 110. - for_tags)
            .show(ui, |ui| {
                egui::Grid::new("cells").striped(true).show(ui, |ui| {
                    for (row, (cell, shown)) in self.report.cells.iter().zip(&shown).enumerate() {
                        if cell.id == self.id {
                            continue;
                        }
                        let name = format!("A{}", row + 1);
                        if ui.button(&name).clicked() {
                            clicked = Some(name);
                        }
                        ui.label(cut(&shown.text, 30));
                        ui.weak(cut(&cell.label, 50));
                        ui.end_row();
                    }
                });
            });
        let mut goes_on = false;
        if let Some(name) = clicked {
            type_in(ui, field, &mut self.typed, &name);
            goes_on = true;
        }
        if let Some(name) = self.tag(ui) {
            let name = format!("\"{}\"", name.replace('"', "\"\""));
            let before: String = self
                .typed
                .chars()
                .take(marked(ui, field, &self.typed).0)
                .collect();
            let new = if is_before_tag(&before) {
                name
            } else {
                format!("SUMTAG({name})")
            };
            type_in(ui, field, &mut self.typed, &new);
            goes_on = true;
        }
        let edit = egui::TextEdit::singleline(&mut self.typed)
            .id(field)
            .desired_width(WIDTH)
            .font(egui::TextStyle::Monospace);
        let edit = ui.add(edit);
        if goes_on {
            // Not before the field was there, which gives up the caret with a click beside it.
            edit.request_focus();
        }
        let cell = self.report.cells.iter_mut().find(|cell| cell.id == self.id);
        if let Some(cell) = cell {
            ui.horizontal(|ui| {
                for (name, shape) in shapes(&self.style) {
                    ui.selectable_value(&mut cell.shape, shape, name);
                }
            });
        }
        if self.typed.trim().trim_start_matches('=').is_empty() {
            return;
        }
        match self.made() {
            Ok((_, text)) => ui.label(RichText::new(format!("= {text}")).strong()),
            Err(why) => ui.colored_label(ui.visuals().error_fg_color, why),
        };
    }
}

/// The first and the last character of what is selected in a field, or where its caret is.
fn marked(ui: &Ui, field: egui::Id, text: &str) -> (usize, usize) {
    let count = text.chars().count();
    let state = egui::TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
    state.cursor.char_range().map_or((count, count), |range| {
        let ends = [range.primary.index, range.secondary.index].map(usize::from);
        let ends = ends.map(|end| end.min(count));
        (ends[0].min(ends[1]), ends[0].max(ends[1]))
    })
}

/// Puts `new` where the caret of a field is, or over what is selected in it, with the caret behind.
fn type_in(ui: &Ui, field: egui::Id, text: &mut String, new: &str) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
    let (from, to) = marked(ui, field, text);
    let head: String = text.chars().take(from).collect();
    let tail: String = text.chars().skip(to).collect();
    *text = format!("{head}{new}{tail}");
    let at = egui::text::CCursor::new(from + new.chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(at)));
    state.store(ui.ctx(), field);
}

/// What is wrong with a formula.
fn say(why: &BadFormula, report: &Report) -> String {
    match why {
        BadFormula::NoTag(_) if report.project.is_none() => {
            "This report knows no tags yet. Link a cell to the project first.".into()
        }
        BadFormula::NoTag(name) => format!("The project has no tag “{name}”."),
        BadFormula::Unreadable => "This is no complete formula.".into(),
        BadFormula::NoCell(name) => format!("There is no cell {name}."),
        BadFormula::NoTable(name) | BadFormula::NoAnswer(name) => {
            format!("{name} cannot be used here. Link a cell to it first.")
        }
        BadFormula::NoWord(word) => format!("“{word}” means nothing here."),
        BadFormula::NoFunction => "There is no such function.".into(),
        BadFormula::ManyValues => "This gives more than one value.".into(),
        BadFormula::TooLong => "This is too long.".into(),
    }
}

impl StackDialog for FormulaDialog {
    type Result = Option<Made>;

    fn id(&self) -> DialogId {
        dialog_id("slide.formula")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let ok = if self.is_new { "Insert" } else { "Change" };
        let is_good = self.made().is_ok();
        let keys = Keys::new(ui.ctx());
        let mut shown = Dialog::new("Formula Cell".to_owned())
            .buttons(footer(ok, is_good))
            .close_on_enter(is_good)
            .show(ui, |ui, _| body(ui, HEIGHT / 1.5, |ui| self.body(ui)));
        keys.close(
            ui.ctx(),
            &mut shown.output,
            stack.is_top(self.id()),
            is_good,
        );
        shown.output.result(|| {
            let (cell, text) = self.made().ok()?;
            Some(Made {
                cell,
                project: None,
                tags: self.report.tags.clone(),
                text,
                is_new: self.is_new,
                before: self.before.clone(),
            })
        })
    }
}

const CONDITIONS: [(&str, When); 5] = [
    ("is below", When::Below),
    ("is above", When::Above),
    ("is", When::Equal),
    ("is not", When::Other),
    ("is empty", When::Empty),
];

/// The most decimals that a number can be written with here.
const DECIMALS: u8 = 6;

/// A condition as it is typed.
struct Condition {
    when: When,
    limit: String,
    color: [u8; 3],
}

/// Changes how a cell looks and behaves.
pub(crate) struct PropertiesDialog {
    report: Report,
    cell: Cell,
    conditions: Vec<Condition>,
    style: NumberStyle,
}

impl PropertiesDialog {
    pub(crate) fn new(report: Report, id: &str, style: NumberStyle) -> Option<Self> {
        let cell = report.cell(id)?.clone();
        let conditions = cell.colors.iter().map(|rule| Condition {
            when: rule.when,
            limit: typed_limit(&report, id, &rule.limit, &style),
            color: rule.color,
        });
        Some(Self {
            conditions: conditions.collect(),
            report,
            cell,
            style,
        })
    }

    /// The cell with what is chosen now, and what that shows.
    fn made(&self) -> Result<(Cell, Shown), String> {
        let mut report = self.report.clone();
        let mut cell = self.cell.clone();
        cell.colors.clear();
        // How a limit is read goes by the number format that is chosen now.
        let place = report.cells.iter().position(|held| held.id == cell.id);
        let place = place.ok_or("The cell is gone.")?;
        report.cells[place].clone_from(&cell);
        for (ix, condition) in self.conditions.iter().enumerate() {
            let limit = if condition.when == When::Empty {
                String::new()
            } else {
                read_limit(&report, &cell.id, &condition.limit, &self.style)
                    .map_err(|why| format!("Condition {}: {}", ix + 1, say(&why, &self.report)))?
            };
            if limit.is_empty() && condition.when != When::Empty {
                return Err(format!("Condition {} has nothing to compare with.", ix + 1));
            }
            cell.colors.push(ColorRule {
                when: condition.when,
                limit,
                color: condition.color,
            });
        }
        report.cells[place].clone_from(&cell);
        let shown = work_out(&report, Err(Gone::Project), &self.style);
        let shown = shown.into_iter().find(|shown| shown.id == cell.id);
        Ok((cell, shown.ok_or("The cell is gone.")?))
    }

    fn body(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(short(&self.cell.label)).strong());
        ui.horizontal(|ui| match self.made() {
            Ok((_, shown)) => {
                let text = if shown.text.is_empty() {
                    "empty".to_owned()
                } else {
                    short(&shown.text)
                };
                ui.label("Shows:");
                // On white, as on the page.
                let [r, g, b] = shown.color.unwrap_or_default();
                let text = RichText::new(text)
                    .strong()
                    .color(Color32::from_rgb(r, g, b));
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .corner_radius(2)
                    .inner_margin(egui::Margin::symmetric(6, 1))
                    .show(ui, |ui| ui.label(text));
            }
            Err(why) => {
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
        });
        ui.separator();
        ui.label(RichText::new("Number format").strong());
        self.format(ui);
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
        ui.label(RichText::new("Color by condition").strong());
        ui.weak(
            "The first that holds counts. Compare with a number, a text or a cell, such as A2.",
        );
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(110.)
            .show(ui, |ui| self.colors(ui));
        if ui.button("Add condition").clicked() {
            self.conditions.push(Condition {
                when: When::Below,
                limit: "0".into(),
                color: COLORS[0].1,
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
                ui.add(egui::DragValue::new(decimals).range(0..=DECIMALS));
                ui.label("decimals");
            }
        });
        if let (Some(chosen), Some(Shape::Number(held) | Shape::Percent(held))) = (decimals, shape)
        {
            *held = chosen;
        }
    }

    fn colors(&mut self, ui: &mut Ui) {
        let mut gone = None;
        for (ix, condition) in self.conditions.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                let name_of = |when| CONDITIONS.iter().find(|(_, held)| *held == when);
                egui::ComboBox::from_id_salt(("condition", ix))
                    .width(90.)
                    .selected_text(name_of(condition.when).map_or("", |(name, _)| name))
                    .show_ui(ui, |ui| {
                        for (name, when) in CONDITIONS {
                            ui.selectable_value(&mut condition.when, when, name);
                        }
                    });
                let limit = egui::TextEdit::singleline(&mut condition.limit)
                    .background_color(ui.visuals().widgets.inactive.bg_fill)
                    .desired_width(120.);
                ui.add_enabled(condition.when != When::Empty, limit);
                for (name, color) in COLORS {
                    let [r, g, b] = color;
                    // White on the color is read in a light and in a dark window.
                    let is_on = condition.color == color;
                    let ring = if is_on {
                        egui::Stroke::new(2., ui.visuals().strong_text_color())
                    } else {
                        egui::Stroke::NONE
                    };
                    let chip = egui::Button::new(RichText::new(name).color(Color32::WHITE))
                        .fill(Color32::from_rgb(r, g, b))
                        .stroke(ring)
                        .selected(is_on);
                    if ui.add(chip).clicked() {
                        condition.color = color;
                    }
                }
                if ui.button("Remove").clicked() {
                    gone = Some(ix);
                }
            });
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
        let is_good = self.made().is_ok();
        let keys = Keys::new(ui.ctx());
        let mut shown = Dialog::new("Cell Properties".to_owned())
            .buttons(footer("Change", is_good))
            .close_on_enter(is_good)
            .show(ui, |ui, _| body(ui, HEIGHT, |ui| self.body(ui)));
        keys.close(
            ui.ctx(),
            &mut shown.output,
            stack.is_top(self.id()),
            is_good,
        );
        shown.output.result(|| {
            let (cell, shown) = self.made().ok()?;
            Some(Made {
                cell,
                project: None,
                tags: self.report.tags.clone(),
                text: shown.text,
                is_new: false,
                before: self.report.cell(&self.cell.id).cloned(),
            })
        })
    }
}

/// Says which project the report is tied to, and which cells need a look.
pub(crate) struct ProjectDialog {
    overview: Overview,
    picked: Option<String>,
}

impl ProjectDialog {
    pub(crate) const fn new(overview: Overview) -> Self {
        Self {
            overview,
            picked: None,
        }
    }

    fn body(&mut self, ui: &mut Ui) {
        if let Some(project) = &self.overview.project {
            ui.label(RichText::new(&project.name).strong());
            let path = project.path.display().to_string();
            ui.add(egui::Label::new(path).selectable(true).wrap());
        } else {
            ui.label("This report is not tied to a project yet.");
            ui.weak("The first cell that is linked to a checklist ties it to that project.");
        }
        ui.separator();
        let count = match self.overview.cells {
            0 => "The report has no cells.".to_owned(),
            1 => "The report has 1 cell.".to_owned(),
            count => format!("The report has {count} cells."),
        };
        ui.label(count);
        if !self.overview.is_read {
            ui.weak("They are still being read.");
        }
        if self.overview.look_at.is_empty() {
            if self.overview.cells > 0 && self.overview.is_read {
                ui.label("All of them are up to date.");
            }
            return;
        }
        ui.label("These need a look. Click one to go there:");
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (id, what, why) in &self.overview.look_at {
                let is_picked = self.picked.as_ref() == Some(id);
                if ui.selectable_label(is_picked, short(what)).clicked() {
                    self.picked = Some(id.clone());
                }
                ui.weak(why);
            }
        });
    }
}

impl StackDialog for ProjectDialog {
    /// The cell to go to.
    type Result = String;

    fn id(&self) -> DialogId {
        dialog_id("slide.project")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let close = FooterButton::new("Close".to_owned(), DialogRole::Cancel);
        let keys = Keys::new(ui.ctx());
        let mut shown = Dialog::new("Project of This Report".to_owned())
            .buttons(vec![close])
            .show(ui, |ui, _| body(ui, HEIGHT / 1.5, |ui| self.body(ui)));
        keys.close(ui.ctx(), &mut shown.output, stack.is_top(self.id()), false);
        if let Some(picked) = self.picked.take() {
            return Some(DialogResult::Ok(picked));
        }
        shown.output.result(String::new)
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
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;
    use crate::testing::{Client, Window};

    /// Answers the question for a folder, as the system would.
    fn choose(window: &mut Window, folder: Option<&Path>) {
        let (tell, chosen) = channel();
        let dialog = window.app.word.dialog_host_mut().get_mut::<LinkDialog>();
        dialog.unwrap().folder = Some(chosen);
        window.settle();
        assert!(
            !window.is_enabled("Choose project folder…"),
            "one at a time"
        );
        tell.send(folder.map(Path::to_path_buf)).unwrap();
        window.settle();
        assert!(window.is_enabled("Choose project folder…"));
    }

    #[test]
    fn a_report_that_is_nowhere_yet_is_linked_to_the_folder_that_is_chosen() {
        let client = Client::new();
        let elsewhere = tempfile::tempdir().unwrap();
        let mut window = Window::new();
        window.ask("slide.link");
        assert!(window.shows("No project"));
        assert!(!window.shows("There is no Slide project"), "nobody asked");
        choose(&mut window, None);
        assert!(window.shows("No project"));
        choose(&mut window, Some(elsewhere.path()));
        assert!(window.shows("There is no Slide project in this folder."));
        // One inside the project will do.
        choose(&mut window, client.path.parent());
        assert!(!window.shows("There is no Slide project in this folder."));
        window.pick("2400");
        // Another folder that is none leaves what was there.
        choose(&mut window, Some(elsewhere.path()));
        assert!(window.shows("There is no Slide project in this folder."));
        window.click("Insert");
        assert_eq!(window.text(), "2400");
    }

    #[test]
    fn a_report_is_linked_to_one_project_only() {
        let (client, other) = (Client::new(), Client::new());
        let mut window = Window::new();
        window.save_as(&client.report());
        for _ in 0..2 {
            window.ask("slide.link");
            window.pick("2400");
            window.click("Insert");
        }
        window.ask("slide.link");
        choose(&mut window, Some(&other.root));
        assert!(window.shows("The other cells are linked to another project."));
        window.press(egui::Key::Escape);
        // The only cell may go to another project.
        window.run("edit.undo", serde_json::json!({}));
        window.ask("slide.edit");
        choose(&mut window, Some(&other.root));
        window.pick("5%");
        window.click("Change");
        window.wait_for("5%");
        let report = crate::doc_cells::report(&window.app.word.session.doc).unwrap();
        assert_eq!(report.project.unwrap().path, other.root);
    }

    #[test]
    fn a_project_that_cannot_be_read_is_said() {
        let client = Client::new();
        let data = client.root.join(arke_project::DATA_DIR);
        let file = data.join(arke_project::PROJECT_STATE);
        std::fs::write(&file, "{").unwrap();
        let mut window = Window::new();
        window.ask("slide.link");
        choose(&mut window, Some(&client.root));
        assert!(window.shows("This project cannot be read"));
        assert!(!window.is_enabled("Insert"));
    }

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
    fn a_name_goes_where_the_caret_is() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let field = egui::Id::unique("field");
            let mut text = "=SUM()".to_owned();
            type_in(ui, field, &mut text, "A1");
            assert_eq!(text, "=SUM()A1", "nothing was clicked in it yet");
            let mut state = egui::TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
            let at = egui::text::CCursor::new(5);
            let range = egui::text::CCursorRange::one(at);
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), field);
            type_in(ui, field, &mut text, "A2");
            type_in(ui, field, &mut text, ";A3");
            assert_eq!(text, "=SUM(A2;A3)A1");
        });
        out.textures_delta.clear();
    }
}

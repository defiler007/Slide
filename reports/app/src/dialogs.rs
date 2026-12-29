// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The dialogs that make cells.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use craft::ui::contract::ShowContainer as _;
use craft::ui::dialog::{Dialog, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{RichText, ScrollArea, Ui};
use reports_cells::{
    BadFormula, Cell, CellId, Gone, Held, Kind, ListChoice, NumberStyle, ProjectRef, Report, Shape,
    Snapshot, StepChoice, find_project_root, load_project, read_formula, typed_formula, work_out,
};

const WIDTH: f32 = 620.;
const HEIGHT: f32 = 460.;

/// A cell that was made or changed in a dialog.
#[derive(Clone, Debug)]
pub(crate) struct Made {
    pub(crate) cell: Cell,
    pub(crate) project: Option<ProjectRef>,
    pub(crate) text: String,
    /// It is not in the text yet.
    pub(crate) is_new: bool,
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
    let size = egui::vec2(WIDTH, height);
    if ui.is_sizing_pass() {
        ui.allocate_space(size);
        return;
    }
    ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_min_size(size);
        show(ui);
    });
}

/// The first line of a text, not too long for a list.
fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut out: String = line.chars().take(90).collect();
    if out.len() < text.trim_end().len() {
        out.push('…');
    }
    out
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
    /// `near` is where the report is, or where the project was last.
    pub(crate) fn new(
        held: Option<Cell>,
        report: &Report,
        near: &[PathBuf],
        style: NumberStyle,
    ) -> Self {
        let mut out = Self {
            held,
            fixed: report.project.as_ref().map(|project| project.id.clone()),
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
        let project = place
            .ancestors()
            .find_map(find_project_root)
            .and_then(|root| load_project(&root).ok());
        let Some(project) = project else {
            self.trouble = Some("There is no Slide project in this folder.".into());
            return;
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
        let search = self.search.trim().to_lowercase();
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
                            let name = format!("{}{}", column_name(column), row + 1);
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
    let holds = |text: &str| text.to_lowercase().contains(search);
    search.is_empty()
        || [&step.code, &step.text, &step.answer]
            .into_iter()
            .any(|text| holds(text))
        || step.rows.iter().flatten().any(|(_, text)| holds(text))
}

fn column_name(column: usize) -> String {
    let mut left = column + 1;
    let mut name = String::new();
    while left > 0 {
        left -= 1;
        let letter = u8::try_from(left % 26).unwrap_or_default();
        name.insert(0, char::from(b'A' + letter));
        left /= 26;
    }
    name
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

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let ok = if self.held.is_some() {
            "Change"
        } else {
            "Insert"
        };
        let shown = Dialog::new("Link to Slide".to_owned())
            .buttons(footer(ok, self.picked.is_some()))
            .show(ui, |ui, _| body(ui, HEIGHT, |ui| self.body(ui)));
        shown.output.result(|| {
            let (kind, label, text) = self.picked.clone()?;
            let is_new = self.held.is_none();
            let cell = match self.held.clone() {
                Some(held) => Cell {
                    label,
                    kind,
                    ..held
                },
                None => Cell {
                    id: new_id()?,
                    label,
                    kind,
                    shape: None,
                    last: Held::default(),
                },
            };
            Some(Made {
                cell,
                project: self.project.clone(),
                text,
                is_new,
            })
        })
    }
}

/// The ways to write a number that the dialog offers.
const SHAPES: [(&str, Option<Shape>); 6] = [
    ("As it comes", None),
    ("1.234", Some(Shape::Number(0))),
    ("1.234,56", Some(Shape::Number(2))),
    ("12%", Some(Shape::Percent(0))),
    ("12,34%", Some(Shape::Percent(2))),
    ("Date", Some(Shape::Date)),
];

/// Types a formula over the cells of the report.
pub(crate) struct FormulaDialog {
    /// The report with this cell in it, last if it is new.
    report: Report,
    id: String,
    typed: String,
    is_new: bool,
    style: NumberStyle,
}

impl FormulaDialog {
    /// Without `id` it is a new cell. `None` if the system gives no random numbers for its id.
    pub(crate) fn new(mut report: Report, id: Option<&str>, style: NumberStyle) -> Option<Self> {
        let (id, typed, is_new) = if let Some(id) = id {
            let typed = match &report.cell(id)?.kind {
                Kind::Formula { formula } => typed_formula(&report, id, formula, &style),
                Kind::Link { .. } => return None,
            };
            (id.to_owned(), typed, false)
        } else {
            let id = new_id()?;
            report.cells.push(Cell {
                id: id.clone(),
                label: String::new(),
                kind: Kind::Formula {
                    formula: String::new(),
                },
                shape: None,
                last: Held::default(),
            });
            (id, "=".to_owned(), true)
        };
        Some(Self {
            report,
            id,
            typed,
            is_new,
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
        let formula =
            read_formula(&self.report, &self.id, &typed, &self.style).map_err(|why| say(&why))?;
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

    fn body(&mut self, ui: &mut Ui) {
        ui.label("Click a cell to put it in the formula.");
        let shown = work_out(&self.report, Err(Gone::Project), &self.style);
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(HEIGHT / 1.5 - 110.)
            .show(ui, |ui| {
                egui::Grid::new("cells").striped(true).show(ui, |ui| {
                    for (row, (cell, shown)) in self.report.cells.iter().zip(&shown).enumerate() {
                        if cell.id == self.id {
                            continue;
                        }
                        let name = format!("A{}", row + 1);
                        if ui.button(&name).clicked() {
                            self.typed.push_str(&name);
                        }
                        ui.label(short(&shown.text));
                        ui.weak(short(&cell.label));
                        ui.end_row();
                    }
                });
            });
        let edit = egui::TextEdit::singleline(&mut self.typed)
            .desired_width(WIDTH)
            .font(egui::TextStyle::Monospace);
        ui.add(edit);
        let cell = self.report.cells.iter_mut().find(|cell| cell.id == self.id);
        if let Some(cell) = cell {
            ui.horizontal(|ui| {
                for (name, shape) in SHAPES {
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

/// What is wrong with a formula.
fn say(why: &BadFormula) -> String {
    match why {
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

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let ok = if self.is_new { "Insert" } else { "Change" };
        let shown = Dialog::new("Formula Cell".to_owned())
            .buttons(footer(ok, self.made().is_ok()))
            .show(ui, |ui, _| body(ui, HEIGHT / 1.5, |ui| self.body(ui)));
        shown.output.result(|| {
            let (cell, text) = self.made().ok()?;
            Some(Made {
                cell,
                project: None,
                text,
                is_new: self.is_new,
            })
        })
    }
}

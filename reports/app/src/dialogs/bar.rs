// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The bar under the ribbon: what the cell at the caret is called, a button for its dialog, and its
//! formula, which can be typed over there. What is typed goes through the same dialog, which is only
//! not shown, so that both take and refuse the same.

use std::ops::Range;
use std::path::PathBuf;

use egui::text_edit::TextEditState;
use egui::{Align, Id, Key, Layout, Response, RichText, TextEdit, TextStyle, Ui, UiBuilder, Vec2};
use reports_cells::{Names, NumberStyle, ProjectRef, Report};
use wordcraft_engine::Session;
use wordcraft_ui_egui::WordApp;

use super::field::{self, Stands};
use super::insert::InsertDialog;
use super::{Made, call};
use crate::{LOCKED, doc_cells, spoken};

const NAME: &str = "Cell";
pub(crate) const FIELD: &str = "Formula of the cell";
pub(crate) const BUTTON: &str = "Open the formula editor";
const NONE: &str = "Click a Slide cell to see its formula here.";
/// How wide the name of the cell is, for some hundred of them.
const NAME_WIDTH: f32 = 56.;
const BUTTON_WIDTH: f32 = 30.;

/// A cell as the bar shows it.
struct Seen {
    id: String,
    name: String,
    formula: String,
    parts: Vec<(Range<usize>, Stands)>,
    is_locked: bool,
}

/// What a window shows, which is only worked out again once something is different.
struct Of {
    document: u64,
    rev: u64,
    id: Option<String>,
    cell: Option<Seen>,
}

/// How someone stopped typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Enter,
    /// Something else was clicked, or the keys went there.
    Left,
}

/// A formula that is being typed.
struct Editing {
    document: u64,
    cell: String,
    name: String,
    /// It was so at first.
    before: String,
    /// What is typed until the editor is there.
    text: String,
    editor: Option<Box<InsertDialog>>,
    end: Option<End>,
    trouble: String,
}

impl Editing {
    fn is_changed(&self) -> bool {
        let editor = self.editor.as_ref();
        editor.map_or(self.text != self.before, |editor| editor.is_changed())
    }
}

/// What is to be done after the bar was used.
pub(crate) enum Deed {
    /// The formula of this cell is typed from now on, which needs an editor.
    Begin(String),
    /// The dialog for the cell at the caret is to open, with this in it if something was typed.
    Open(Option<String>),
    /// The cell was given another formula. The page gets the keys then, or something else has them.
    Put(Box<Made>, bool),
    /// The page gets the keys, as nothing was changed.
    Leave,
    /// What was typed is no formula, and who typed it is elsewhere by now.
    Say(String),
}

/// The bar. All windows have it, and someone types in one of them.
pub(crate) struct Bar {
    style: NumberStyle,
    of: Vec<Of>,
    editing: Option<Editing>,
    /// The button was clicked.
    opens: bool,
    /// Someone pressed Escape, or Enter without a change.
    leaves: bool,
    /// The field gets the keys.
    goes_on: bool,
}

impl Bar {
    /// `style` is how numbers are written where the report does not say.
    pub(crate) const fn new(style: NumberStyle) -> Self {
        Self {
            style,
            of: Vec::new(),
            editing: None,
            opens: false,
            leaves: false,
            goes_on: false,
        }
    }

    /// The field gets the keys the next time it is drawn.
    pub(crate) const fn go_to(&mut self) {
        self.goes_on = true;
    }

    fn field() -> Id {
        Id::unique("slide-bar-formula")
    }

    /// Takes what is at the caret now. Whether that is something else.
    fn look(&mut self, session: &Session) -> bool {
        let (document, rev) = (session.document_id(), session.rev());
        let id = doc_cells::at_caret(session);
        let held = self.of.iter().position(|of| of.document == document);
        let is_same = |of: &Of| of.id == id && (id.is_none() || of.rev == rev);
        if held.is_some_and(|at| is_same(&self.of[at])) {
            return false;
        }
        if let Some(at) = held {
            self.of.swap_remove(at);
        }
        let cell = id.as_deref().and_then(|id| seen(session, id, &self.style));
        self.of.push(Of {
            document,
            rev,
            id,
            cell,
        });
        true
    }

    /// Shows the bar of the window that `app` has now, in the middle of the height there is.
    pub(crate) fn show(&mut self, ui: &mut Ui, app: &WordApp) {
        let middle = Layout::left_to_right(Align::Center);
        let room = ui.available_rect_before_wrap().shrink2(Vec2::new(8., 0.));
        let inside = UiBuilder::new().max_rect(room).layout(middle);
        ui.scope_builder(inside, |ui| self.parts(ui, app));
    }

    fn parts(&mut self, ui: &mut Ui, app: &WordApp) {
        let session = &app.session;
        self.look(session);
        let document = session.document_id();
        let of = self.of.iter().find(|of| of.document == document);
        let cell = of.and_then(|of| of.cell.as_ref());
        let editing = self
            .editing
            .as_mut()
            .filter(|editing| editing.document == document);
        let is_locked = editing.is_none() && cell.is_some_and(|cell| cell.is_locked);
        let is_open = editing.is_some() || cell.is_some_and(|cell| !cell.is_locked);
        let name = editing.as_ref().map(|editing| editing.name.as_str());
        let name = name.or_else(|| cell.map(|cell| cell.name.as_str()));
        ui.spacing_mut().item_spacing.x = 6.;
        show_name(ui, name);
        let button = egui::Button::new(RichText::new("fx").italics().strong());
        let high = ui.spacing().interact_size.y;
        let button = button.min_size(Vec2::new(BUTTON_WIDTH, high));
        let button = ui.add_enabled(is_open, button);
        call(&button, BUTTON);
        let button = button
            .on_hover_text(BUTTON)
            .on_disabled_hover_text(if is_locked { LOCKED } else { NONE });
        self.opens |= button.clicked();

        let Some(editing) = editing else {
            self.editing = begin(ui, document, cell, &mut self.goes_on);
            return;
        };
        let shown = if let Some(editor) = &mut editing.editor {
            editor.show_field(ui, Self::field())
        } else {
            field::show(ui, Self::field(), &mut editing.text, ("", &[]))
        };
        call(&shown, FIELD);
        if shown.changed() {
            editing.trouble.clear();
        }
        if std::mem::take(&mut self.goes_on) {
            shown.request_focus();
        }
        if !editing.trouble.is_empty() {
            show_trouble(&shown, &editing.trouble);
        }
        // Who clicks the button goes on with what was typed in the dialog.
        let goes_to_dialog = button.is_pointer_button_down_on() || self.opens;
        if shown.has_focus() || editing.end.is_some() || goes_to_dialog {
            return;
        }
        let pressed = |key| ui.input(|input| input.key_pressed(key));
        let is_enter = shown.lost_focus() && pressed(Key::Enter);
        let is_escape = shown.lost_focus() && pressed(Key::Escape);
        if is_escape || !editing.is_changed() {
            self.leaves = is_enter || is_escape;
            self.stop(ui.ctx());
        } else {
            editing.end = Some(if is_enter { End::Enter } else { End::Left });
        }
    }

    /// Nothing is typed any more. What was typed cannot be brought back in the field of another
    /// cell.
    fn stop(&mut self, ctx: &egui::Context) {
        self.editing = None;
        TextEditState::default().store(ctx, Self::field());
    }

    /// Once in each frame, after the windows were drawn: what is to be done now.
    pub(crate) fn step(&mut self, ctx: &egui::Context, session: &Session) -> Option<Deed> {
        self.of.retain(|of| session.is_open(of.document));
        if self.look(session) {
            ctx.request_repaint();
        }
        let gone = |editing: &Editing| !session.is_open(editing.document);
        if self.editing.as_ref().is_some_and(gone) {
            self.stop(ctx);
        }
        if std::mem::take(&mut self.opens) {
            let typed = self.editing.as_ref().filter(|editing| editing.is_changed());
            let typed = typed.map(|editing| match &editing.editor {
                Some(editor) => editor.typed().to_owned(),
                None => editing.text.clone(),
            });
            self.stop(ctx);
            return Some(Deed::Open(typed));
        }
        if std::mem::take(&mut self.leaves) {
            return Some(Deed::Leave);
        }
        let here = session.document_id();
        // The others are asked about once their window is the one in use.
        let editing = self.editing.as_mut().filter(|held| held.document == here)?;
        let Some(editor) = &mut editing.editor else {
            return Some(Deed::Begin(editing.cell.clone()));
        };
        editor.read(ctx);
        let end = editing.end.filter(|_| !editor.is_reading())?;
        match editor.answer() {
            Ok(made) => {
                self.stop(ctx);
                Some(Deed::Put(Box::new(made), end == End::Enter))
            }
            Err(why) => {
                let why = if why.is_empty() {
                    "A cell needs a formula, such as =R1*2.".to_owned()
                } else {
                    why
                };
                if end == End::Enter {
                    (editing.end, editing.trouble) = (None, why);
                    self.goes_on = true;
                    ctx.request_repaint();
                    return None;
                }
                let why = format!("{} stays as it was. {why}", editing.name);
                self.stop(ctx);
                Some(Deed::Say(why))
            }
        }
    }

    /// An editor for the formula of a cell. What it needs is as for its dialog.
    pub(crate) fn editor(
        ctx: &egui::Context,
        report: Report,
        id: &str,
        tied: Option<&ProjectRef>,
        near: &[PathBuf],
        style: NumberStyle,
    ) -> Option<InsertDialog> {
        InsertDialog::unseen(ctx, report, Some(id), tied, near, style)
    }

    /// Takes the editor for what is being typed, or why there is none.
    pub(crate) fn begin(&mut self, ctx: &egui::Context, editor: Result<InsertDialog, String>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        match editor {
            Ok(mut editor) => {
                if editing.text != editing.before {
                    editor.type_over(editing.text.clone());
                }
                editing.editor = Some(Box::new(editor));
                ctx.request_repaint();
            }
            Err(why) => {
                log::warn!("formula bar: {why}");
                self.stop(ctx);
            }
        }
    }
}

/// Shows the field of the bar while nobody types in it. Returns what is typed once someone does.
fn begin(ui: &mut Ui, document: u64, cell: Option<&Seen>, goes_on: &mut bool) -> Option<Editing> {
    let wanted = std::mem::take(goes_on);
    let id = Bar::field();
    let Some(cell) = cell else {
        let mut none = "";
        let empty = TextEdit::singleline(&mut none).desired_width(f32::INFINITY);
        let shown = ui.add_enabled(false, empty.id(id));
        call(&shown, FIELD);
        shown.on_disabled_hover_text(NONE);
        return None;
    };
    if cell.is_locked {
        // It can be read and copied.
        let mut text = cell.formula.as_str();
        let shown = TextEdit::singleline(&mut text)
            .id(id)
            .font(TextStyle::Monospace)
            .desired_width(f32::INFINITY);
        let shown = ui.add(shown);
        call(&shown, &format!("{FIELD}, locked"));
        shown.on_hover_text(LOCKED);
        return None;
    }
    let mut text = cell.formula.clone();
    let shown = field::show(ui, id, &mut text, (&cell.formula, &cell.parts));
    call(&shown, FIELD);
    if wanted {
        shown.request_focus();
        field::select_all(ui.ctx(), id, &text);
    }
    (wanted || shown.has_focus() || text != cell.formula).then(|| Editing {
        document,
        cell: cell.id.clone(),
        name: cell.name.clone(),
        before: cell.formula.clone(),
        text,
        editor: None,
        end: None,
        trouble: String::new(),
    })
}

/// A cell of the report as it is typed.
fn seen(session: &Session, id: &str, style: &NumberStyle) -> Option<Seen> {
    let mut report = doc_cells::report(&session.doc).ok()?;
    report.order = Some(doc_cells::order(&session.doc, &report));
    let cell = report.cell(id)?;
    let names = Names::new(&report, None, &report.style(style));
    let formula = names.typed_kind(&cell.kind);
    let parts = names.parts(&formula).into_iter();
    Some(Seen {
        id: id.to_owned(),
        name: report.name(id)?,
        parts: parts
            .map(|part| (part.at, Stands::from(&part.names)))
            .collect(),
        formula,
        is_locked: cell.locked,
    })
}

/// Shows what the cell is called.
fn show_name(ui: &mut Ui, name: Option<&str>) {
    let size = Vec2::new(NAME_WIDTH, ui.spacing().interact_size.y);
    let text = RichText::new(name.unwrap_or_default()).monospace().strong();
    let shown = ui.add_sized(size, egui::Label::new(text).truncate());
    let look = ui.visuals().widgets.noninteractive.bg_stroke;
    let inside = egui::StrokeKind::Inside;
    ui.painter().rect_stroke(shown.rect, 2., look, inside);
    let said = name.map_or_else(|| format!("No {NAME}"), |name| format!("{NAME} {name}"));
    // The text of a label is its value.
    ui.ctx()
        .accesskit_node_builder(shown.id, |node| node.set_value(said));
}

/// Says what is wrong under the field, over the page: that stays where it is.
fn show_trouble(field: &Response, why: &str) {
    egui::Area::new(field.id.with("trouble"))
        .order(egui::Order::Foreground)
        .fixed_pos(field.rect.left_bottom() + Vec2::new(0., 4.))
        .show(&field.ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(field.rect.width().min(600.));
                spoken::fault(ui, why);
            });
        });
}

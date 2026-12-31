// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The table of a step to take cells from, with a letter over each column and a number before each
//! row. Only what is seen of it is drawn: it may be long.

use egui::scroll_area::{DragScroll, ScrollSource};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align2, Color32, Event, Key, PointerButton, Pos2, Rect, Role, ScrollArea, Ui, Vec2, WidgetInfo,
};
use reports_cells::{StepChoice, cell_name};

use super::super::ring;
use super::walk::{PAGE, Walk};

/// A row and a column, from 0.
pub(super) type At = (usize, usize);

/// What was done in the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    /// A cell was clicked, and the mouse may go on from there.
    One(At),
    /// All up to here are meant.
    UpTo(At),
    /// The mouse was let go.
    Done,
}

const ROW: f32 = 22.;
/// The room of the numbers before the rows.
const NUMBERS: f32 = 38.;
const NARROW: f32 = 46.;
const WIDE: f32 = 200.;
/// How many rows are looked at to see how wide the columns are.
const LOOKED_AT: usize = 200;

/// How wide each column of the table is.
pub(super) fn widths(ui: &Ui, step: &StepChoice) -> Vec<f32> {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let columns = step.rows.iter().map(Vec::len).max().unwrap_or(0);
    let widest = |column: usize| {
        let texts = step
            .rows
            .iter()
            .take(LOOKED_AT)
            .filter_map(|row| row.get(column));
        let longest = texts.max_by_key(|(_, text)| text.chars().count());
        let text: String =
            longest.map_or_else(String::new, |(_, text)| text.chars().take(60).collect());
        let galley = ui
            .painter()
            .layout_no_wrap(text, font.clone(), Color32::PLACEHOLDER);
        (galley.size().x + 14.).clamp(NARROW, WIDE)
    };
    (0..columns).map(widest).collect()
}

/// Where the keys are in a table: from a cell to another one.
#[derive(Clone, Copy)]
pub(super) struct Keys {
    pub(super) walk: Walk,
    pub(super) at: [At; 2],
    /// They came to the last one now.
    pub(super) came: bool,
}

/// Goes through the cells of a table by key, as in a spreadsheet: with Shift the cells from where it
/// began are meant.
pub(super) fn go(ui: &Ui, step: &StepChoice, at: &mut [At; 2]) {
    let key = ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => Some((*key, *modifiers)),
            _ => None,
        })
    });
    let Some((key, held)) = key else {
        return;
    };
    let (row, column) = at[1];
    let end = |row: usize| {
        step.rows
            .get(row)
            .map_or(0, |row| row.len().saturating_sub(1))
    };
    let last = step.rows.len().saturating_sub(1);
    let to = match key {
        Key::ArrowUp => (row.saturating_sub(1), column),
        Key::ArrowDown => (row + 1, column),
        Key::ArrowLeft => (row, column.saturating_sub(1)),
        Key::ArrowRight => (row, column + 1),
        Key::PageUp => (row.saturating_sub(PAGE), column),
        Key::PageDown => (row + PAGE, column),
        Key::Home if held.command => (0, 0),
        Key::Home => (row, 0),
        Key::End if held.command => (last, end(last)),
        Key::End => (row, end(row)),
        _ => return,
    };
    let to = (to.0.min(last), to.1.min(end(to.0.min(last))));
    *at = [if held.shift { at[0] } else { to }, to];
}

/// Shows the table with the cells from one to the other of `picked` marked, and goes there first if
/// it `reveals` them.
pub(super) fn show(
    ui: &mut Ui,
    step: &StepChoice,
    widths: &[f32],
    picked: Option<[At; 2]>,
    reveals: bool,
    keys: Keys,
) -> Option<Hit> {
    let size = Vec2::new(
        NUMBERS + widths.iter().sum::<f32>() + 1.,
        height_of(step.rows.len() + 1) + 1.,
    );
    // The mouse drags over cells here.
    let by = ScrollSource {
        drag: DragScroll::Never,
        ..ScrollSource::default()
    };
    ScrollArea::both()
        .id_salt(("table", &step.id))
        .auto_shrink(false)
        .scroll_source(by)
        .show_viewport(ui, |ui, view| {
            ui.set_min_size(size);
            let table = Table {
                step,
                widths,
                picked,
                keys,
                corner: ui.min_rect().min,
                view: view.translate(ui.min_rect().min.to_vec2()),
            };
            let hit = table.cells(ui);
            table.heads(ui);
            if reveals && let Some([at, _]) = picked {
                ui.scroll_to_rect(table.rect(at), Some(egui::Align::Center));
            } else if keys.came {
                // What is under the letters and the numbers is not seen.
                let at = table.rect(keys.at[1]);
                let under = Vec2::new(NUMBERS, ROW);
                ui.scroll_to_rect(Rect::from_min_max(at.min - under, at.max), None);
            }
            hit
        })
        .inner
}

/// How high so many rows are.
#[expect(clippy::cast_precision_loss, reason = "no table is that long")]
fn height_of(rows: usize) -> f32 {
    rows as f32 * ROW
}

/// How many rows are above a place.
#[expect(clippy::cast_sign_loss, reason = "it is not below zero")]
fn rows_in(height: f32) -> usize {
    (height / ROW).max(0.) as usize
}

/// Draws a cell. Whether its text is longer than its place.
fn draw(ui: &Ui, rect: Rect, text: &str, is_picked: bool, is_under: bool, body: Rect) -> bool {
    let look = ui.visuals();
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(body));
    if is_picked {
        painter.rect_filled(rect, 0., look.selection.bg_fill);
    } else if is_under {
        painter.rect_filled(rect, 0., look.widgets.hovered.weak_bg_fill);
    }
    let line = look.widgets.noninteractive.bg_stroke;
    painter.hline(rect.x_range(), rect.bottom(), line);
    painter.vline(rect.right(), rect.y_range(), line);
    let color = if is_picked {
        look.selection.stroke.color
    } else {
        look.text_color()
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let first = text.lines().next().unwrap_or_default();
    let mut job = LayoutJob::single_section(first.into(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(rect.width() - 10.);
    let galley = painter.layout_job(job);
    let at = Pos2::new(rect.left() + 5., rect.center().y - galley.size().y / 2.);
    let is_cut = galley.elided || first.len() < text.trim_end().len();
    painter.galley(at, galley, color);
    is_cut
}

struct Table<'a> {
    step: &'a StepChoice,
    widths: &'a [f32],
    picked: Option<[At; 2]>,
    keys: Keys,
    corner: Pos2,
    /// What is seen, on the screen.
    view: Rect,
}

impl Table<'_> {
    fn left(&self, column: usize) -> f32 {
        self.corner.x + NUMBERS + self.widths[..column].iter().sum::<f32>()
    }

    fn rect(&self, (row, column): At) -> Rect {
        let at = Pos2::new(self.left(column), self.corner.y + height_of(row + 1));
        Rect::from_min_size(at, Vec2::new(self.widths[column], ROW))
    }

    /// The cell at a place, or the one nearest to it.
    fn near(&self, at: Pos2) -> At {
        let last = self.widths.len().saturating_sub(1);
        let column = (0..last).find(|column| at.x < self.left(column + 1));
        let row = rows_in(at.y - self.corner.y - ROW);
        (
            row.min(self.step.rows.len().saturating_sub(1)),
            column.unwrap_or(last),
        )
    }

    fn is_picked(&self, (row, column): At) -> bool {
        self.picked.is_some_and(|[a, b]| {
            (a.0.min(b.0)..=a.0.max(b.0)).contains(&row)
                && (a.1.min(b.1)..=a.1.max(b.1)).contains(&column)
        })
    }

    /// The rows that are seen.
    fn rows(&self) -> std::ops::Range<usize> {
        let row = |y: f32| rows_in(y - self.corner.y);
        row(self.view.top())..(row(self.view.bottom()) + 1).min(self.step.rows.len())
    }

    fn cells(&self, ui: &Ui) -> Option<Hit> {
        // What is under the letters and the numbers cannot be clicked.
        let body = Rect::from_min_max(self.view.min + Vec2::new(NUMBERS, ROW), self.view.max);
        // Whether the button was just pressed, and with the key.
        let press = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::PointerButton {
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                    ..
                } => Some(modifiers.shift),
                _ => None,
            })
        });
        let (is_down, mouse) = ui.input(|input| {
            (
                input.pointer.primary_down() && input.pointer.is_decidedly_dragging(),
                input.pointer.interact_pos(),
            )
        });
        let mut hit = None;
        let mut holds = false;
        for row in self.rows() {
            for (column, (_, text)) in self.step.rows[row].iter().enumerate() {
                let at = (row, column);
                let rect = self.rect(at);
                let seen = rect.intersect(body);
                if !seen.is_positive() {
                    continue;
                }
                let name = cell_name(column, row);
                let id = ui.scope_id().with(at);
                let cell = ui.interact(seen, id, Walk::SENSE);
                let is_picked = self.is_picked(at);
                cell.widget_info(|| {
                    let value = if text.is_empty() { "empty" } else { text };
                    let called = format!("{name} {value}");
                    WidgetInfo::selected(Role::Button, true, is_picked, called)
                });
                holds |= cell.is_pointer_button_down_on();
                if let Some(shift) = press.filter(|_| cell.is_pointer_button_down_on()) {
                    hit = Some(if shift { Hit::UpTo(at) } else { Hit::One(at) });
                } else if cell.clicked() && !ui.input(|input| input.pointer.any_released()) {
                    // By what reads the screen aloud.
                    hit = Some(Hit::One(at));
                }
                let is_cut = draw(ui, rect, text, is_picked, cell.hovered(), body);
                if self.keys.walk.has_keys && self.keys.at[1] == at {
                    self.keys.walk.tell(&cell);
                }
                if is_cut {
                    cell.on_hover_text(text);
                }
            }
        }
        if self.keys.walk.has_keys {
            let [from, to] = self.keys.at.map(|at| self.rect(at));
            let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(body));
            ring(&painter, ui.visuals(), from.union(to));
        }
        // It goes on where it began, also outside of the table, which moves along.
        let began = ui.scope_id().with("began");
        let went_on = ui.data(|data| data.get_temp::<bool>(began).unwrap_or_default());
        let goes_on = ui.input(|input| input.pointer.primary_down()) && (went_on || holds);
        if goes_on != went_on {
            ui.data_mut(|data| data.insert_temp(began, goes_on));
            if !goes_on {
                return hit.or(Some(Hit::Done));
            }
        }
        if hit.is_none()
            && goes_on
            && is_down
            && let Some(mouse) = mouse
        {
            let at = self.near(mouse);
            if self.picked.is_some_and(|[_, to]| to != at) {
                ui.scroll_to_rect(self.rect(at), None);
                hit = Some(Hit::UpTo(at));
            }
        }
        hit
    }

    /// The letters and the numbers, which stay where they are seen.
    fn heads(&self, ui: &Ui) {
        let look = ui.visuals();
        let (fill, color) = (look.faint_bg_color, look.weak_text_color());
        let (under, line) = (look.panel_fill, look.widgets.noninteractive.bg_stroke);
        let font = egui::TextStyle::Small.resolve(ui.style());
        let head = |rect: Rect, clip: Rect, text: String| {
            let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(clip));
            painter.rect_filled(rect, 0., under);
            painter.rect_filled(rect, 0., fill);
            painter.hline(rect.x_range(), rect.bottom(), line);
            painter.vline(rect.right(), rect.y_range(), line);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                font.clone(),
                color,
            );
        };
        let (left, top) = (self.view.left(), self.view.top());
        let numbers = Rect::from_min_max(Pos2::new(left, top + ROW), self.view.max);
        for row in self.rows() {
            let at = Pos2::new(left, self.corner.y + height_of(row + 1));
            let rect = Rect::from_min_size(at, Vec2::new(NUMBERS, ROW));
            head(rect, numbers, (row + 1).to_string());
        }
        let letters = Rect::from_min_max(Pos2::new(left + NUMBERS, top), self.view.max);
        for (column, width) in self.widths.iter().enumerate() {
            let at = Pos2::new(self.left(column), top);
            let rect = Rect::from_min_size(at, Vec2::new(*width, ROW));
            let name = cell_name(column, 0);
            head(rect, letters, name.trim_end_matches('1').to_owned());
        }
        let corner = Rect::from_min_size(self.view.min, Vec2::new(NUMBERS, ROW));
        head(corner, corner, String::new());
    }
}

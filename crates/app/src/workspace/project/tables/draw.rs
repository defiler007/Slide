// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How a step's table is drawn, and what the mouse does in it.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use arke_project::{
    Align, CellKind, ChecklistRight, Fault, Figure, FrozenCell, Grid, GridCell, GridRow, Lost,
    NumberStyle, Paint, Preset, Spot, Step, TableEdit, TableEntries, Went, column_name, is_formula,
    tags_in,
};
use gpui::accesskit::Role;
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    Pixels, Rgba, SharedString, anchored, canvas, deferred, div, prelude::*, px,
};

use super::super::rules::MarkTip;
use super::super::{ProjectPane, spoken, tag_color, tag_marks, tag_name, type_label};
use super::formulas::fault_text;
use super::{Access, Block, Editor, Picked, Resize, Shown};
use crate::a11y::{self, A11yExt as _};
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::splitter::{DragEnd, Look as SplitLook, Splitter};
use crate::theme;
use crate::workspace::TooltipBelowExt as _;

/// The widths that a column can be given, before the interface scale.
const NARROWEST: f32 = 32.;
const WIDEST: f32 = 900.;
/// The widths that a column takes by what is in it.
const AUTO_WIDTH: std::ops::RangeInclusive<f32> = 84. ..=320.;
/// The width of the row numbers.
const NUMBERS_WIDTH: f32 = 36.;
/// A table with more rows than this is drawn only where it is in view.
const ALL_ROWS: usize = 40;

/// How a cell looks.
struct Look {
    fill: Option<Rgba>,
    color: Rgba,
    bold: bool,
    italic: bool,
    side: Align,
    total: bool,
}

/// A tint that lets the page through, so that it goes with the light and the dark theme.
fn tint(rgb: u32, strength: f32) -> Rgba {
    Rgba {
        a: strength,
        ..tag_color(rgb)
    }
}

/// The star of a cell that has to be filled in.
fn wanted_sign() -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .right(theme::s_2())
        .text_size(theme::fs_12())
        .text_color(theme::danger())
        .child("*")
}

/// What is wrong with a cell, as its tip says it: a color and a tip are not for everyone.
fn cell_state(cell: &GridCell, unread: bool) -> Option<String> {
    if unread {
        return Some(t!("table.frozen_unread").into_owned());
    }
    if cell.is_misfit() {
        return Some(t!("table.not_number").into_owned());
    }
    match cell.figure {
        Figure::Fault(fault) => Some(fault_text(fault)),
        _ => None,
    }
}

/// What the star, the color and the tip of a cell say, for who sees none of them. `frozen` is what is
/// said of a result that a signature keeps.
fn cell_words(cell: &GridCell, wanted: bool, unread: bool, frozen: Option<String>) -> Vec<String> {
    let wanted = wanted.then(|| t!("table.required").into_owned());
    let state = frozen.or_else(|| cell_state(cell, unread));
    wanted.into_iter().chain(state).collect()
}

impl Look {
    fn of(cell: &GridCell) -> Self {
        if cell.hidden {
            return Self {
                fill: None,
                color: theme::text(),
                bold: false,
                italic: false,
                side: Align::Left,
                total: false,
            };
        }
        let setup = &cell.setup;
        let by_kind = match cell.kind() {
            CellKind::Title => Preset::Title,
            CellKind::Input => Preset::Input,
            CellKind::Formula => Preset::Plain,
        };
        let preset = setup.preset.unwrap_or(by_kind);
        let own = match preset {
            Preset::Title => Some(theme::wash_strong()),
            Preset::Input => Some(theme::signal_tint()),
            Preset::Total => Some(theme::wash()),
            Preset::Plain if setup.preset.is_none() => Some(tint(0x2E_7D32, 0.12)),
            Preset::Plain => None,
        };
        let fill = match setup.fill {
            Some(Paint::Rgb(rgb)) => Some(tag_color(rgb)),
            _ => own,
        };
        let color = match (setup.color, setup.fill) {
            _ if cell.is_misfit() => theme::danger(),
            _ if matches!(cell.figure, Figure::Fault(fault) if fault != Fault::Waiting) => {
                theme::danger()
            }
            (Some(Paint::Rgb(rgb)), _) => tag_color(rgb),
            (_, Some(Paint::Rgb(rgb))) => theme::ink_on(tag_color(rgb)),
            _ => theme::text(),
        };
        let side = match setup.align {
            Some(Align::Auto) | None => {
                if matches!(cell.figure, Figure::Number(..)) {
                    Align::Right
                } else {
                    Align::Left
                }
            }
            Some(side) => side,
        };
        // Only a ready look is bold by itself: whole columns of plain titles would shout.
        let heavy = matches!(setup.preset, Some(Preset::Title | Preset::Total));
        Self {
            fill,
            color,
            bold: setup.bold.unwrap_or(heavy),
            italic: setup.italic == Some(true),
            side,
            total: preset == Preset::Total,
        }
    }
}

/// About how wide `text` is, before the interface scale.
fn rough_width(text: &str) -> f32 {
    let wide = |c: char| if u32::from(c) >= 0x1100 { 14. } else { 7.6 };
    let lines = text.lines();
    lines
        .map(|line| line.chars().map(wide).sum())
        .fold(0., f32::max)
}

/// How wide the columns are by what is in them.
pub(super) fn auto_widths(grid: &Grid, style: &NumberStyle) -> Vec<f32> {
    let columns = 0..grid.columns.len();
    columns
        .map(|ix| {
            let texts = grid.rows.iter().filter_map(|row| row.cells.get(ix));
            let widest = texts.map(|cell| rough_width(&cell.figure.shown(cell.setup.shape, style)));
            (widest.fold(0., f32::max) + 24.).clamp(*AUTO_WIDTH.start(), *AUTO_WIDTH.end())
        })
        .collect()
}

/// What the rules say that can hide a part of a table: a cell, a row, a column or all of it.
type Marks<'a> = HashMap<(Option<&'a str>, Option<&'a str>), BTreeSet<&'a SharedString>>;

/// The marks by their part of the table. A row or column whose cells all have a mark of their own
/// has them too.
fn marks_of<'a>(grid: &'a Grid, spots: &'a [(Spot, SharedString)]) -> Marks<'a> {
    let mut out = Marks::new();
    for (spot, tip) in spots {
        let part = (spot.row.as_deref(), spot.column.as_deref());
        out.entry(part).or_default().insert(tip);
    }
    if !out.keys().any(|part| matches!(part, (Some(_), Some(_)))) {
        return out;
    }
    let rows = || grid.rows.iter().map(|row| Some(&*row.id));
    let columns = || grid.columns.iter().map(|column| Some(&*column.id));
    let whole = |cells: &mut dyn Iterator<Item = (Option<&'a str>, Option<&'a str>)>| {
        let tips: Option<Vec<_>> = cells.map(|cell| out.get(&cell)).collect();
        let tips: BTreeSet<_> = tips?.into_iter().flatten().copied().collect();
        (!tips.is_empty()).then_some(tips)
    };
    let mut lines = Vec::new();
    for row in rows() {
        let tips = whole(&mut columns().map(|column| (row, column)));
        lines.extend(tips.map(|tips| ((row, None), tips)));
    }
    for column in columns() {
        let tips = whole(&mut rows().map(|row| (row, column)));
        lines.extend(tips.map(|tips| ((None, column), tips)));
    }
    for (part, tips) in lines {
        out.entry(part).or_default().extend(tips);
    }
    out
}

/// What drawing the cells of a table needs to know of it.
struct Frame<'a> {
    step: &'a str,
    grid: &'a Rc<Grid>,
    access: Access,
    widths: &'a [f32],
    picked: Option<(Block, (usize, usize))>,
    /// The parts of it that rules can hide, with these rules. For its author.
    marks: &'a Marks<'a>,
    /// What users filled in. For its author, who sees the cells without that.
    filled: Option<&'a TableEntries>,
}

impl Frame<'_> {
    /// The sign that this part of the table has rules, with what they say: those that can hide
    /// just this part. It is before the number, the letter, or in the corner, and small in a cell.
    fn sign(&self, row: Option<&str>, column: Option<&str>) -> Option<AnyElement> {
        let tips = self.marks.get(&(row, column))?;
        let tip = match tips.first() {
            Some(tip) if tips.len() == 1 => (*tip).clone(),
            _ => {
                let tips: Vec<&str> = tips.iter().map(|tip| &***tip).collect();
                tips.join("\n").into()
            }
        };
        let id = format!(
            "table-hides-{}-{}.{}",
            self.step,
            row.unwrap_or_default(),
            column.unwrap_or_default()
        );
        let head = row.is_none() || column.is_none();
        Some(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .when(head, gpui::Styled::flex_none)
                .when(!head, |d| d.absolute().top_0().left_0())
                .child(
                    gpui::svg()
                        .path(Icon::Rule.path())
                        .size(theme::scaled_px(if head { 13. } else { 11. }))
                        .text_color(theme::signal()),
                )
                .tooltip_below(tip)
                .into_any_element(),
        )
    }
}

impl ProjectPane {
    /// The widths of the columns: as set, or by what is in them.
    fn cell_widths(&self, step: &str, shown: &Shown) -> Vec<f32> {
        let resize = self.tables.resize.as_ref().filter(|held| held.step == step);
        let columns = shown.grid.columns.iter().zip(&shown.widths);
        columns
            .map(|(column, auto)| {
                if let Some(held) = resize.filter(|held| held.column == column.id) {
                    return held.now;
                }
                let set = column.width.map(f32::from);
                set.map_or(*auto, |width| width.clamp(NARROWEST, WIDEST))
            })
            .collect()
    }

    /// The step's table, under its words.
    pub(in crate::workspace::project) fn render_table(
        &self,
        step: &Step,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shown = self.shown_table(step, self.defines_tables(cx))?;
        let grid = Rc::clone(&shown.grid);
        let access = self.table_access(step, cx);
        let widths = self.cell_widths(&step.id, &shown);
        let picked = self.tables.picked.as_ref();
        let picked = picked.filter(|picked| picked.step == step.id);
        let picked =
            picked.and_then(|picked| Some((Block::of(&grid, picked)?, grid.place(&picked.from)?)));
        let defines = self.defines_tables(cx);
        // What a formula says is of no use without the names of the cells.
        let headed = defines || grid.shows_formulas;
        let spots = defines.then(|| self.hiding_rules(&step.id));
        let marks = marks_of(&grid, spots.as_deref().unwrap_or_default());
        let frame = Frame {
            step: &step.id,
            grid: &grid,
            access,
            widths: &widths,
            picked,
            marks: &marks,
            filled: super::entries_of(step.answer.value.as_ref()).filter(|_| defines),
        };
        let (scroll, bar) = self
            .tables
            .scrolls
            .borrow_mut()
            .entry(step.id.clone())
            .or_default()
            .clone();
        let width: f32 = widths.iter().sum::<f32>() + if headed { NUMBERS_WIDTH } else { 0. };
        let mut rows = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(theme::scaled_px(width) + px(1.))
            // Nothing of the look of a selected step comes through the cells.
            .bg(theme::surface())
            .border_l_1()
            .border_t_1()
            .border_color(theme::line_strong());
        if headed {
            rows = rows.child(self.table_letters(&frame, cx));
        }
        rows = rows.children(self.table_rows(&frame, headed, cx));
        let selector = format!("project-table-{}", step.id);
        let area = div()
            .id(SharedString::from(format!("table-{}", step.id)))
            .debug_selector(move || selector)
            .a11y(Role::Table, step.text.clone())
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&scroll)
            .pb(theme::s_8())
            .child(rows);
        let places = if self.show_all_steps { 3. } else { 2. };
        let foot = self.table_foot(step, &frame, cx);
        // Also with no cell picked, or picking one would move the table.
        let bar_over = headed.then(|| {
            let picked = frame.picked.map(|(_, from)| from);
            self.formula_bar(step, &grid, picked, access, cx)
        });
        Some(
            div()
                .pl(theme::icon() * places + theme::s_4() * (places - 1.) + theme::s_8())
                .pb(theme::s_4())
                .flex()
                .flex_col()
                .cursor_default()
                // The step under it is not selected, dragged or given its menu from in here.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|pane, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        pane.tables.keep();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|pane, _: &MouseDownEvent, _, _| pane.tables.keep()),
                )
                // Beside the cells it is the step as anywhere else.
                .id(SharedString::from(format!("table-around-{}", step.id)))
                .a11y_lazy(Role::Group, || {
                    format!("{}: {}", type_label(step.answer_type), step.code)
                })
                .on_click(Self::picks_step(&step.id, cx))
                .children(bar_over)
                .child(
                    div()
                        .relative()
                        .child(area)
                        .child(crate::scrollbar::hscrollbar(scroll, bar)),
                )
                .children(foot)
                .into_any_element(),
        )
    }

    /// Under the table: a new row for who fills it in, and in a library the switch that tries the
    /// table out.
    fn table_foot(
        &self,
        step: &Step,
        frame: &Frame<'_>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut out = div().flex().gap(theme::s_8());
        let mut any = false;
        let last = frame.grid.rows.iter().rfind(|row| row.repeats);
        if let Some(last) = last.filter(|_| frame.access == Access::Fill && !frame.grid.fixed_rows)
        {
            any = true;
            let (id, beside) = (step.id.clone(), last.id.clone());
            out = out.child(
                Button::new(
                    SharedString::from(format!("table-add-row-{}", step.id)),
                    t!("table.add_row").into_owned(),
                )
                .key_stop()
                .size(ButtonSize::Small)
                .icon(Icon::Plus)
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    if !pane.finish_cell(cx) {
                        pane.back_to_cell(window, cx);
                        return;
                    }
                    window.focus(&pane.focus, cx);
                    pane.add_row_at(&id, Access::Fill, beside.clone(), true, None, cx);
                })),
            );
        }
        if self.is_library() && self.authoring(cx) {
            any = true;
            let trying = self.tables.trying;
            out = out.child(
                Button::new(
                    SharedString::from(format!("table-try-{}", step.id)),
                    t!("table.try").into_owned(),
                )
                .key_stop()
                .size(ButtonSize::Small)
                .variant(if trying {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Standard
                })
                .chosen(trying)
                .tooltip(crate::workspace::tooltip(t!("table.try_hint").into_owned()))
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    if !pane.finish_cell(cx) {
                        pane.back_to_cell(window, cx);
                        return;
                    }
                    pane.tables.trying = !trying;
                    pane.tables.dismiss();
                    pane.forget_drawn_steps();
                    cx.notify();
                })),
            );
        }
        any.then(|| out.into_any_element())
    }

    /// The letters of the columns, for the author. They pick a column and make it wider.
    fn table_letters(&self, frame: &Frame<'_>, cx: &mut Context<Self>) -> AnyElement {
        let sign = frame.sign(None, None);
        let corner = Self::head_cell(NUMBERS_WIDTH, false).children(sign);
        let mut line = div().flex().child(corner);
        for (ix, column) in frame.grid.columns.iter().enumerate() {
            let on = frame
                .picked
                .is_some_and(|(block, _)| (block.left..=block.right).contains(&ix));
            let ends = frame.grid.rows.first().zip(frame.grid.rows.last());
            let Some((first, last)) = ends else {
                continue;
            };
            let picked = Picked {
                step: frame.step.to_owned(),
                from: first.cells[ix].id.clone(),
                to: last.cells[ix].id.clone(),
            };
            let id = format!("table-column-{}-{}", frame.step, column.id);
            let head = Self::head_cell(frame.widths[ix], on)
                .children(frame.sign(None, Some(&column.id)))
                .child(column_name(ix));
            let mut head = Self::picks(id, head, picked, cx)
                .a11y_lazy(Role::ColumnHeader, || {
                    t!("table.column", name = column_name(ix)).into_owned()
                })
                .aria_selected(on);
            if frame.access == Access::Define {
                head = head.child(self.cell_width_handle(
                    frame.step,
                    &column.id,
                    frame.widths[ix],
                    cx,
                ));
            }
            line = line.child(head);
        }
        line.into_any_element()
    }

    fn head_cell(width: f32, on: bool) -> gpui::Div {
        div()
            .relative()
            .flex_none()
            .w(theme::scaled_px(width))
            .flex()
            .items_center()
            .justify_center()
            .gap(theme::s_2())
            .border_r_1()
            .border_b_1()
            .border_color(theme::line_strong())
            .bg(if on {
                theme::signal_wash()
            } else {
                theme::wash()
            })
            .text_size(theme::fs_12())
            .text_color(theme::text_subtle())
    }

    /// Makes `head` pick these cells when it is pressed, and open their menu.
    fn picks(
        id: String,
        head: gpui::Div,
        picked: Picked,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let selector = id.clone();
        let menu = picked.clone();
        let told = a11y::active().then(|| picked.clone());
        let step = picked.step.clone();
        head.id(SharedString::from(id))
            .debug_selector(move || selector)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    pane.press_cells(picked.clone(), event.modifiers.shift, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |pane, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let step = menu.step.clone();
                    pane.open_cell_menu(&step, event.position, menu.clone(), window, cx);
                }),
            )
            .on_click(Self::picks_step(&step, cx))
            .when_some(told, |this, told| {
                this.a11y_on_click(Self::picked_by_reader(told, cx))
            })
    }

    /// Picks these cells for an assistive program, which clicks without a press.
    fn picked_by_reader(
        picked: Picked,
        cx: &Context<Self>,
    ) -> impl Fn(&mut gpui::Window, &mut gpui::App) + 'static {
        let pane = cx.entity().downgrade();
        move |window, cx| {
            let _ = pane.update(cx, |pane, cx| {
                pane.press_cells(picked.clone(), false, window, cx);
            });
        }
    }

    /// Selects the step of a table that was clicked. Not on the press: the step opens under its
    /// table then, which moves what is below.
    fn picks_step(
        step: &str,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        let step = step.to_owned();
        cx.listener(move |pane, event: &ClickEvent, _, cx| {
            let held = event.modifiers();
            if pane.tables.editor.is_some() || held.shift {
                return;
            }
            if held.control || !pane.selected_steps.contains(&step) {
                pane.select_step_click(step.clone(), held.control, false);
                cx.notify();
            }
        })
    }

    fn press_cells(
        &mut self,
        picked: Picked,
        extend: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pointed) = self.tables.editor.as_mut().and_then(|e| e.pointed.as_mut()) {
            pointed.dragging = false;
        }
        if self.point_at(&picked, cx) {
            let editor = self.tables.editor.as_mut();
            if let Some(pointed) = editor.and_then(|editor| editor.pointed.as_mut()) {
                pointed.pressed = Some(window.mouse_position());
            }
            return;
        }
        if !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return;
        }
        self.tables.menu = None;
        self.tables.sizing = None;
        window.focus(&self.focus, cx);
        let before = self.tables.before.take();
        let before = before.filter(|before| extend && before.step == picked.step);
        self.tables.picked = Some(match before {
            Some(before) => Picked {
                from: before.from,
                ..picked
            },
            None => picked,
        });
        cx.notify();
    }

    fn cell_width_handle(
        &self,
        step: &str,
        column: &str,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let hit = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-5.))
            .w(theme::scaled_px(10.));
        let held = self.tables.resize.as_ref();
        let dragging = held.is_some_and(|held| held.step == step && held.column == column);
        let (step, id) = (step.to_owned(), column.to_owned());
        let (fit_step, fit_id) = (step.clone(), id.clone());
        Splitter::new(
            SharedString::from(format!("table-width-{step}-{id}")),
            gpui::CursorStyle::ResizeLeftRight,
        )
        .look(SplitLook::Subtle)
        .dragging(dragging)
        .on_start(cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            pane.tables.keep();
            pane.tables.resize = Some(Resize {
                step: step.clone(),
                column: id.clone(),
                from: event.position.x,
                start: width,
                now: width,
            });
            cx.notify();
        }))
        .on_drag(cx.listener(|pane, event: &MouseMoveEvent, _, cx| {
            if let Some(held) = &mut pane.tables.resize {
                let scale = f32::from(theme::scaled_px(1.)).max(0.01);
                let moved = f32::from(event.position.x - held.from) / scale;
                held.now = (held.start + moved).clamp(NARROWEST, WIDEST);
                cx.notify();
            }
        }))
        .on_end(cx.listener(|pane, _: &DragEnd, _, cx| {
            if let Some(held) = pane.tables.resize.take()
                && (held.now - held.start).abs() >= 1.
            {
                let edit = TableEdit::Width(held.column, Some(held.now.round() as u16));
                pane.edit_step_table(&held.step, vec![edit], cx);
            }
            cx.notify();
        }))
        .on_double_click(cx.listener(move |pane, _: &MouseDownEvent, _, cx| {
            pane.tables.resize = None;
            let edit = TableEdit::Width(fit_id.clone(), None);
            pane.edit_step_table(&fit_step, vec![edit], cx);
        }))
        .render(hit, div())
    }

    /// The rows. Of a long table only those around the view are drawn; the others are given their
    /// space, once it is known.
    fn table_rows(
        &self,
        frame: &Frame<'_>,
        numbered: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = &frame.grid.rows;
        let mut out = Vec::with_capacity(rows.len() + 1);
        let top = self.tables.tops.borrow().get(frame.step).copied();
        let view = self.step_window.view;
        let known = top.filter(|_| rows.len() > ALL_ROWS && view.size.height > px(0.));
        if rows.len() > ALL_ROWS {
            let (tops, step) = (Rc::clone(&self.tables.tops), frame.step.to_owned());
            let note =
                move |bounds: gpui::Bounds<Pixels>, _: &mut gpui::Window, _: &mut gpui::App| {
                    tops.borrow_mut().insert(step, bounds.top());
                };
            out.push(
                canvas(note, |_, (), _, _| {})
                    .w_full()
                    .h(px(0.))
                    .into_any_element(),
            );
        }
        let Some(top) = known else {
            let rows = rows.iter().enumerate();
            out.extend(rows.map(|(ix, row)| self.table_row(frame, ix, row, numbered, cx)));
            return out;
        };
        let near = view.size.height;
        let mut at = top + self.step_window.scrolled;
        let mut space = px(0.);
        let heights = self.tables.heights.borrow().clone();
        let editor = self.tables.editor.as_ref();
        let written = editor.filter(|held| held.step == frame.step);
        for (ix, row) in rows.iter().enumerate() {
            let height = heights
                .get(&(frame.step.to_owned(), row.id.clone()))
                .copied();
            let far = height
                .filter(|height| at + *height < view.top() - near || at > view.bottom() + near);
            let held = frame
                .picked
                .is_some_and(|(block, from)| from.0 == ix || block.bottom == ix || block.top == ix)
                || written.is_some_and(|editor| editor.cell.row == row.id);
            if let Some(height) = far.filter(|_| !held) {
                space += height;
                at += height;
                continue;
            }
            if space > px(0.) {
                out.push(self.row_space(std::mem::replace(&mut space, px(0.))));
            }
            at += height.unwrap_or_else(theme::h_row);
            out.push(self.table_row(frame, ix, row, numbered, cx));
        }
        if space > px(0.) {
            out.push(self.row_space(space));
        }
        out
    }

    /// The space of rows that are out of view. Should it come into view, they are drawn next.
    fn row_space(&self, height: Pixels) -> AnyElement {
        let scroll = self.body_scroll.clone();
        canvas(
            move |bounds, window, _| {
                if bounds.intersects(&scroll.bounds()) {
                    crate::redraw::after_this_frame(window);
                }
            },
            |_, (), _, _| {},
        )
        .w_full()
        .h(height)
        .flex_none()
        .into_any_element()
    }

    fn table_row(
        &self,
        frame: &Frame<'_>,
        ix: usize,
        row: &GridRow,
        numbered: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut line = div().relative().flex().flex_none();
        if frame.grid.rows.len() > ALL_ROWS {
            let heights = Rc::clone(&self.tables.heights);
            let key = (frame.step.to_owned(), row.id.clone());
            line = line.child(
                canvas(
                    move |bounds, _, _| {
                        heights.borrow_mut().insert(key, bounds.size.height);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            );
        }
        if numbered && let Some((first, last)) = row.cells.first().zip(row.cells.last()) {
            let on = frame
                .picked
                .is_some_and(|(block, _)| (block.top..=block.bottom).contains(&ix));
            let picked = Picked {
                step: frame.step.to_owned(),
                from: first.id.clone(),
                to: last.id.clone(),
            };
            let id = format!("table-row-{}-{}", frame.step, row.id);
            let head = Self::head_cell(NUMBERS_WIDTH, on)
                .children(frame.sign(Some(&row.id), None))
                .child((ix + 1).to_string());
            line = line.child(
                Self::picks(id, head, picked, cx)
                    .a11y_lazy(Role::RowHeader, || {
                        t!("table.row", name = ix + 1).into_owned()
                    })
                    .aria_selected(on),
            );
        }
        for (column, cell) in row.cells.iter().enumerate() {
            line = line.child(self.table_cell(frame, (ix, column), cell, cx));
        }
        line.into_any_element()
    }

    fn table_cell(
        &self,
        frame: &Frame<'_>,
        place: (usize, usize),
        cell: &GridCell,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::of(cell);
        let name = format!("{}{}", column_name(place.1), place.0 + 1);
        let id = format!("cell-{}-{}.{}", frame.step, cell.id.row, cell.id.column);
        let editor = self.tables.editor.as_ref();
        let editor = editor.filter(|held| held.step == frame.step && held.cell == cell.id);
        let active = frame.picked.is_some_and(|(_, from)| from == place);
        let within = frame
            .picked
            .is_some_and(|(block, _)| block.holds(place.0, place.1));
        let last = frame
            .picked
            .is_some_and(|(block, from)| Self::far_corner(block, from) == place);
        let mut out = div()
            .relative()
            .flex_none()
            .w(theme::scaled_px(frame.widths[place.1]))
            .min_h(theme::h_row())
            .px(theme::s_6())
            .py(theme::s_4())
            .flex()
            .items_center()
            .border_r_1()
            .border_b_1()
            .border_color(theme::line_strong())
            .when_some(look.fill, gpui::Styled::bg)
            .when(look.total, |d| {
                d.border_t_2().border_color(theme::line_strong())
            })
            .text_color(look.color)
            .when(look.bold, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(look.italic, gpui::Styled::italic);
        if let Some(editor) = editor {
            out = out
                .bg(theme::surface())
                .text_color(theme::text())
                .child(Self::cell_field(editor, frame.widths[place.1], &name, cx));
        } else {
            let text = cell.figure.shown(cell.setup.shape, &self.tables.style);
            out = out.child(
                div()
                    .w_full()
                    .min_w_0()
                    .when(look.side == Align::Right, gpui::Styled::text_right)
                    .when(look.side == Align::Center, gpui::Styled::text_center)
                    .child(text),
            );
        }
        out = out.children(frame.sign(Some(&cell.id.row), Some(&cell.id.column)));
        let worked = self.worked(self.defines_tables(cx));
        let frozen = worked.frozen(frame.step, &cell.id);
        let frozen = frozen.filter(|_| !cell.hidden);
        out = out.children(frozen.map(|_| Self::frozen_sign(frame.step, cell)));
        let filled = self.filled_sign(frame, cell);
        if frame.access == Access::Define {
            // Off a number, which is at the right, if that corner is free.
            let at_left = look.side == Align::Right && filled.is_none();
            let width = frame.widths[place.1];
            out = out.children(self.tag_sign(frame.step, cell, width, at_left));
        }
        out = out.children(filled);
        let wanted = cell.setup.required == Some(true)
            && cell.is_open()
            && (frame.access == Access::Define || cell.figure == Figure::Empty);
        out = out
            .when(wanted, |d| d.child(wanted_sign()))
            .when(within && editor.is_none_or(|editor| editor.in_bar), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .when(!active, |d| d.bg(theme::signal_wash()))
                        .when(active, |d| d.border_2().border_color(theme::signal())),
                )
            })
            .when(last, |d| d.child(self.reveal_cell(frame.step)));
        let style = self.tables.style;
        let (figure, shape) = (cell.figure.clone(), cell.setup.shape);
        let why = frozen.map(|(frozen, now)| self.frozen_text(frozen, &now.shown(shape, &style)));
        let unread = !cell.hidden && worked.is_unread(frame.step, &cell.id);
        let said = a11y::active().then(|| cell_words(cell, wanted, unread, why.clone()));
        let out = self
            .cell_mouse(id, out, frame.step, cell, cx)
            .a11y_lazy(Role::Cell, move || {
                let mut lines = vec![format!("{name} {}", figure.shown(shape, &style))];
                lines.extend(said.into_iter().flatten());
                lines.join("\n")
            })
            .aria_selected(within)
            // The arrow keys go from cell to cell while the page has the keyboard.
            .when(active && self.page_focused, |cell| {
                cell.aria_active_descendant()
            });
        if let Some(why) = why {
            return out.tooltip_below(why).into_any_element();
        }
        if unread {
            let why = t!("table.frozen_unread").into_owned();
            return out.tooltip_below(why).into_any_element();
        }
        let like = frame.grid.rows[place.0].like.as_deref();
        self.with_cell_tips(out, frame, cell, like, cx)
            .into_any_element()
    }

    /// The sign that a result stays as it was.
    fn frozen_sign(step: &str, cell: &GridCell) -> gpui::Div {
        let id = format!("table-frozen-{step}-{}.{}", cell.id.row, cell.id.column);
        div()
            .debug_selector(move || id)
            .absolute()
            .top_0()
            .left_0()
            .child(
                gpui::svg()
                    .path(Icon::Snowflake.path())
                    .size(theme::scaled_px(12.))
                    .text_color(theme::signal()),
            )
    }

    /// Why a result stays as it was: what it would be `now`, and what was deleted, where, by whom
    /// and when.
    fn frozen_text(&self, frozen: &FrozenCell, now: &str) -> String {
        let line = |lost: &Lost| {
            let from = if lost.what == Went::List {
                lost.list.clone()
            } else {
                format!("{} › {}", lost.list, lost.name)
            };
            let (who, when) = (lost.by.as_str(), self.day_text(lost.at));
            let mut said = Vec::new();
            let (rows, columns) = (lost.row_names(), lost.column_names());
            match lost.what {
                Went::Lines => {
                    if !rows.is_empty() {
                        said.push(t!("table.frozen_rows", from = from, which = rows));
                    }
                    if !columns.is_empty() {
                        said.push(t!("table.frozen_columns", from = from, which = columns));
                    }
                }
                Went::Answer => said.push(t!("table.frozen_answer", from = from)),
                Went::Tag => {
                    let tags = self.project_tags();
                    let tag = tags.iter().find(|tag| Some(tag.id) == lost.tag);
                    // It can be deleted since.
                    let tag = tag.map_or(lost.tag_name.as_str(), |tag| tag.name.as_str());
                    let which = lost.cell_names();
                    said.push(if which.is_empty() {
                        t!("table.frozen_tag", from = from, tag = tag)
                    } else {
                        t!(
                            "table.frozen_tag_cells",
                            from = from,
                            tag = tag,
                            which = which
                        )
                    });
                }
                Went::Step => said.push(t!("table.frozen_step", from = from)),
                Went::List => said.push(t!("table.frozen_list", from = from)),
            }
            let said = said.into_iter();
            said.map(|what| format!("• {what} ({who}, {when})"))
                .collect::<Vec<_>>()
        };
        let mut lines = vec![if !frozen.signed {
            t!("table.frozen").into_owned()
        } else if now.is_empty() {
            t!("table.frozen_signed_empty").into_owned()
        } else {
            t!("table.frozen_signed", now = now).into_owned()
        }];
        lines.extend(frozen.lost.iter().flat_map(line));
        lines.push(t!("table.frozen_until").into_owned());
        lines.join("\n")
    }

    /// Gives a cell what is to be said of it.
    fn with_cell_tips(
        &self,
        out: gpui::Stateful<gpui::Div>,
        frame: &Frame<'_>,
        cell: &GridCell,
        like: Option<&str>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let fault = match cell.figure {
            Figure::Fault(fault) => Some(fault),
            _ => None,
        };
        let defines = frame.access == Access::Define;
        let is_told = defines || frame.grid.shows_formulas;
        let goes_by_tag = is_told && is_formula(&cell.text) && tags_in(&cell.text).next().is_some();
        out.when(cell.is_misfit(), |d| {
            d.tooltip_below(t!("table.not_number").into_owned())
        })
        .when_some(fault, |d, fault| d.tooltip_below(fault_text(fault)))
        .when(goes_by_tag && fault.is_none(), |d| {
            d.tooltip_below_with(Self::tagged_tip(cx, frame.step, &cell.text, defines))
        })
        .when(
            cell.hidden && (self.show_all_steps || self.tables.trying),
            |d| {
                let like = like.map(str::to_owned);
                d.tooltip_below_with(Self::hidden_cell_tip(cx, frame.step, &cell.id, like))
            },
        )
    }

    /// The signs of the tags that a cell of this `width` has, with their names. Only its author
    /// sees them.
    fn tag_sign(
        &self,
        step: &str,
        cell: &GridCell,
        width: f32,
        at_left: bool,
    ) -> Option<AnyElement> {
        let tags = self.project_tags().iter();
        let tags: Vec<_> = tags
            .filter(|tag| cell.tags.contains(&tag.id))
            .cloned()
            .collect();
        if tags.is_empty() {
            return None;
        }
        let names: Vec<String> = tags.iter().map(tag_name).collect();
        let id = format!("table-tags-{step}-{}.{}", cell.id.row, cell.id.column);
        Some(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .absolute()
                .bottom_0()
                .when(at_left, gpui::Styled::left_0)
                .when(!at_left, gpui::Styled::right_0)
                .child(tag_marks(&tags, 11., width / 2.))
                .tooltip_below(names.join("\n"))
                .into_any_element(),
        )
    }

    /// The sign that users filled in something else than what the author wrote, with what that is:
    /// it is what counts for them.
    fn filled_sign(&self, frame: &Frame<'_>, cell: &GridCell) -> Option<AnyElement> {
        let text = frame.filled?.cells.get(&cell.id)?;
        if !cell.is_open() || *text == cell.text {
            return None;
        }
        let shown = Figure::read(text).shown(cell.setup.shape, &self.tables.style);
        let tip = if shown.is_empty() {
            t!("table.filled_empty").into_owned()
        } else {
            t!("table.filled", text = shown).into_owned()
        };
        let id = format!(
            "table-filled-{}-{}.{}",
            frame.step, cell.id.row, cell.id.column
        );
        Some(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .absolute()
                .bottom_0()
                .left_0()
                .child(
                    gpui::svg()
                        .path(Icon::KfUser.path())
                        .size(theme::scaled_px(11.))
                        .text_color(theme::signal()),
                )
                .tooltip_below(tip)
                .into_any_element(),
        )
    }

    /// What a formula takes by tags, told when it is asked for.
    fn tagged_tip(cx: &Context<Self>, step: &str, formula: &str, defines: bool) -> MarkTip {
        let pane = cx.entity().downgrade();
        let (step, formula) = (step.to_owned(), formula.to_owned());
        Box::new(move |cx| {
            let lines = pane.upgrade().map_or_default(|pane| {
                let pane = pane.read(cx);
                let worked = pane.worked(defines);
                worked.tag_lines(&step, &formula, &pane.tables.style)
            });
            lines.join("\n").into()
        })
    }

    /// The field of the open cell. For a formula it goes over the cells beside it. While it is in
    /// the formula bar here is what is typed there.
    fn cell_field(editor: &Editor, width: f32, name: &str, cx: &gpui::App) -> AnyElement {
        let field = editor.input.clone();
        let text = field.read(cx).text();
        if editor.in_bar {
            // A formula stays on one line, or the cells below move while they are clicked for it.
            let is_long = is_formula(text.trim_start());
            let typed = text.to_owned();
            return div()
                .w_full()
                .min_w_0()
                .when(is_long, gpui::Styled::truncate)
                .child(typed)
                .into_any_element();
        }
        if !is_formula(text.trim_start()) {
            let place = div().w_full().min_w_0();
            return spoken::field_in(place, || name.to_owned(), field).into_any_element();
        }
        let width = (rough_width(text) + 32.).clamp(width, width.max(460.));
        let over = div()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(theme::scaled_px(width))
            .px(theme::s_6())
            .py(theme::s_4())
            .border_1()
            .border_color(theme::signal())
            .bg(theme::surface())
            .text_color(theme::text());
        let over = spoken::field_in(over, || name.to_owned(), field);
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(deferred(anchored().snap_to_window().child(over)))
            .into_any_element()
    }

    /// The corner of the picked cells across from the first one.
    const fn far_corner(block: Block, from: (usize, usize)) -> (usize, usize) {
        let row = if from.0 == block.top {
            block.bottom
        } else {
            block.top
        };
        let column = if from.1 == block.left {
            block.right
        } else {
            block.left
        };
        (row, column)
    }

    fn cell_mouse(
        &self,
        id: String,
        cell: gpui::Div,
        step: &str,
        held: &GridCell,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let picked = Picked::one(step, held.id.clone());
        let (drag, menu) = (picked.clone(), picked.clone());
        let told = a11y::active().then(|| picked.clone());
        let selector = id.clone();
        let writing = self
            .tables
            .editor
            .as_ref()
            .is_some_and(|editor| editor.step == step && editor.cell == held.id);
        let cell = cell
            .id(SharedString::from(id))
            .debug_selector(move || selector);
        if writing {
            // The field takes the mouse itself. From the formula bar it comes here.
            return cell.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    pane.tables.picked = Some(picked.clone());
                    if let Some(editor) = &mut pane.tables.editor
                        && std::mem::take(&mut editor.in_bar)
                    {
                        window.prevent_default();
                        pane.fit_field(cx);
                        cx.notify();
                    }
                }),
            );
        }
        cell.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |pane, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                pane.press_cells(picked.clone(), event.modifiers.shift, window, cx);
                if pane.tables.editor.is_some() {
                    return;
                }
                if event.click_count == 2 {
                    pane.write_cell(None, window, cx);
                } else {
                    pane.tables.dragging = true;
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |pane, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let step = menu.step.clone();
                pane.open_cell_menu(&step, event.position, menu.clone(), window, cx);
            }),
        )
        .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
            if pane.tables.editor.is_some() {
                let down = event.pressed_button == Some(MouseButton::Left);
                pane.point_over(&drag, (event.position, down), cx);
                return;
            }
            if !pane.tables.dragging {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                pane.tables.dragging = false;
                return;
            }
            if let Some(held) = &mut pane.tables.picked
                && held.step == drag.step
                && held.to != drag.from
            {
                held.to = drag.from.clone();
                cx.notify();
            }
        }))
        .on_click(Self::picks_step(step, cx))
        .when_some(told, |this, told| {
            this.a11y_on_click(Self::picked_by_reader(told, cx))
        })
    }

    /// Notes where the picked cell is, and scrolls it into view if it was gone to.
    fn reveal_cell(&self, step: &str) -> impl IntoElement + use<> {
        let page = self.body_scroll.clone();
        let table = self
            .tables
            .scrolls
            .borrow()
            .get(step)
            .map(|held| held.0.clone());
        let reveal = Rc::clone(&self.tables.reveal);
        let place = Rc::clone(&self.tables.picked_at);
        canvas(
            move |bounds, window, _| {
                *place.borrow_mut() = Some(bounds);
                if !reveal.replace(false) {
                    return;
                }
                let mut moved = false;
                let view = page.bounds();
                let mut offset = page.offset();
                if bounds.top() < view.top() {
                    offset.y += view.top() - bounds.top();
                } else if bounds.bottom() > view.bottom() {
                    offset.y -= bounds.bottom() - view.bottom();
                }
                if offset != page.offset() {
                    page.set_offset(offset);
                    moved = true;
                }
                if let Some(table) = table {
                    let view = table.bounds();
                    let mut offset = table.offset();
                    if bounds.left() < view.left() {
                        offset.x += view.left() - bounds.left();
                    } else if bounds.right() > view.right() {
                        offset.x -= bounds.right() - view.right();
                    }
                    if offset != table.offset() {
                        table.set_offset(offset);
                        moved = true;
                    }
                }
                if moved {
                    crate::redraw::after_this_frame(window);
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// What a step with a table says at its end: how many cells are still to be filled in. A
    /// complete one says so too if an answer elsewhere brought back a cell that must be.
    pub(in crate::workspace::project) fn table_state(
        &self,
        step: &Step,
        complete: bool,
        cx: &gpui::App,
    ) -> Option<AnyElement> {
        if !complete && !self.may_in_list(ChecklistRight::Answer, cx) {
            return None;
        }
        let shown = self.shown_table(step, false)?;
        let open = if complete {
            let mut cells = shown.grid.rows.iter().flat_map(|row| &row.cells);
            let back = cells.any(|cell| {
                cell.is_open() && cell.setup.required == Some(true) && cell.figure == Figure::Empty
            });
            if back { shown.open } else { 0 }
        } else {
            shown.open
        };
        let selector = format!("project-table-open-{}", step.id);
        (open > 0).then(|| {
            let text = t!("table.cells_left", count = open).into_owned();
            let line = div()
                .debug_selector(move || selector)
                .flex_none()
                .text_size(theme::fs_12())
                .text_color(if complete {
                    theme::danger()
                } else {
                    theme::text_muted()
                })
                .child(text.clone());
            spoken::text_line(format!("step-open-{}", step.id), line, text)
        })
    }
}

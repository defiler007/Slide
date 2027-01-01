// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The window that helps to build a formula: functions by kind with what they do, the values of
//! all checklists to pick from, and what each part of the formula comes to.

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use arke_project::{
    BadFormula, CellId, Checklist, Figure, Grid, Leaf, Step, Token, answer_cell, choice_word,
    column_name, is_before_tag, outline,
};
use gpui::accesskit::Role;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable as _, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, SharedString, Stateful, Window, div, prelude::*,
    uniform_list,
};

use super::super::choices::Choices;
use super::super::frame::FrameOf;
use super::super::rules::look;
use super::super::{ProjectPane, choice_label, list_label, project_field, project_tag, spoken};
use super::formulas::{Pointed, Worked, bad_text, fault_text, table_of};
use super::functions::{FUNCTIONS, Function, Kind};
use super::{Access, Block, Picked, draw};
use crate::a11y::{self, A11yExt as _};
use crate::assets::Icon;
use crate::components::{Button, ButtonVariant};
use crate::keynav::KeyStop as _;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

/// How wide the window opens, before scaling.
const WIDTH: f32 = 920.;
/// How high its two lists are then.
const LISTS: f32 = 320.;
/// The widest column of a table to pick from.
const WIDEST: f32 = 180.;
/// The width of the row numbers.
const NUMBERS: f32 = 36.;
/// How many values of a part with more than one are said.
const VALUES: usize = 8;
/// What a click puts in between values.
const SIGNS: [(&str, &str); 15] = [
    ("plus", "+"),
    ("minus", "-"),
    ("times", "*"),
    ("divided", "/"),
    ("power", "^"),
    ("percent", "%"),
    ("open", "("),
    ("close", ")"),
    ("equal", "="),
    ("differs", "<>"),
    ("less", "<"),
    ("more", ">"),
    ("at-most", "<="),
    ("at-least", ">="),
    ("join", "&"),
];

/// The formula being built.
pub(in crate::workspace::project) struct Builder {
    step: String,
    cell: CellId,
    /// The other cells that get it too.
    fill: Vec<CellId>,
    defines: bool,
    input: Entity<TextInput>,
    /// Which functions are listed.
    find: Entity<TextInput>,
    /// What was typed in the open cell, to go on with there if the window is closed.
    typed: Option<String>,
    /// What was in the cell as it was begun, as it is stored.
    held: String,
    place: Place,
    pointed: Option<Pointed>,
    /// What the whole formula comes to, or why it does not.
    total: Result<String, String>,
    /// The part under the mouse, and what it comes to.
    told: Option<(Range<usize>, String)>,
    /// What `total` was worked out with.
    worked: Rc<Worked>,
}

/// What there is to pick from.
#[derive(Clone)]
enum Place {
    Lists,
    /// The steps of the checklist with this id.
    Steps(String),
    /// The cells of a step's table, in the checklist with the first id.
    Cells {
        list: String,
        step: String,
        grid: Rc<Grid>,
        widths: Rc<Vec<f32>>,
    },
    /// The project's tags, for the functions that go by one.
    Tags,
}

impl Builder {
    fn is_focused(&self, window: &Window, cx: &App) -> bool {
        let focused = |input: &Entity<TextInput>| input.focus_handle(cx).is_focused(window);
        focused(&self.input) || focused(&self.find)
    }
}

impl super::Tables {
    /// Whether the formula builder is open.
    pub(in crate::workspace::project) const fn builds(&self) -> bool {
        self.builder.is_some()
    }

    /// Whether something is being typed in the formula builder.
    pub(super) fn building(&self, window: &Window, cx: &App) -> bool {
        let builder = self.builder.as_ref();
        builder.is_some_and(|held| held.is_focused(window, cx))
    }
}

/// A list of its own in the window.
fn listed(id: &'static str, height: f32) -> Choices {
    let list = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .h(theme::scaled_px(height))
        .overflow_y_scroll()
        .border_1()
        .border_color(theme::line())
        .rounded(theme::r_4())
        .p(theme::s_4());
    Choices::new(list).scrolls()
}

/// Something in a list to click.
fn line(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Stateful<gpui::Div> {
    let id: SharedString = id.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .a11y(Role::Button, label)
        .px(theme::s_6())
        .py(theme::s_4())
        .rounded(theme::r_4())
        .cursor_pointer()
        .hover(|d| d.bg(theme::wash()))
}

fn muted(text: impl IntoElement) -> gpui::Div {
    div()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(text)
}

impl ProjectPane {
    /// Opens the builder for the picked cell of `step`, or for what is being typed there.
    pub(super) fn open_builder(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let elsewhere = self.tables.editor.as_ref();
        if elsewhere.is_some_and(|editor| editor.step != step) && !self.cell_is_done(window, cx) {
            return;
        }
        let editor = self.tables.editor.take();
        let begun = if let Some(editor) = editor.filter(|editor| editor.step == step) {
            let typed = editor.input.read(cx).text().to_owned();
            Some((editor.cell, editor.fill, Some((typed, editor.held))))
        } else {
            let picked = self.tables.picked.as_ref().or(self.tables.before.as_ref());
            let picked = picked.filter(|picked| picked.step == step);
            picked.map(|picked| (picked.from.clone(), Vec::new(), None))
        };
        let Some((cell, fill, typed)) = begun else {
            return;
        };
        let (typed, before) = typed.unzip();
        self.tables.picked = Some(Picked::one(step, cell.clone()));
        let Some((_, access, grid, _)) = self.picked_cells(cx) else {
            return;
        };
        let Some(held) = grid.cell(&cell) else {
            return;
        };
        if access == Access::Look || (access == Access::Fill && !held.is_open()) {
            self.say_locked(step, cx);
            cx.notify();
            return;
        }
        let defines = access == Access::Define;
        let was = self.typed_text(step, held, defines);
        let held = before.unwrap_or_else(|| held.text.clone());
        let begun = typed.clone().unwrap_or(was);
        let begun = Some(begun).filter(|text| text.trim_start().starts_with('='));
        let field = |hint: String, cx: &mut Context<Self>| {
            let input = cx.new(|cx| TextInput::new(hint, cx).key_stop().multiline());
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            input
        };
        let input = field(t!("table.formula_hint").into_owned(), cx);
        let find = field(t!("table.builder_find").into_owned(), cx);
        input.update(cx, |input, cx| {
            input.set_text(begun.unwrap_or_else(|| "=".to_owned()), cx);
            input.set_wrap_left(Some(5), cx);
        });
        cx.subscribe_in(&input, window, |pane, _, event, window, cx| match event {
            InputEvent::Confirm => pane.save_builder(window, cx),
            InputEvent::Cancel => pane.close_builder(window, cx),
            InputEvent::Changed => pane.builder_typed(cx),
        })
        .detach();
        cx.subscribe_in(&find, window, |pane, _, event, window, cx| {
            if matches!(event, InputEvent::Cancel) {
                pane.close_builder(window, cx);
            }
        })
        .detach();
        window.focus(&input.focus_handle(cx), cx);
        self.tables.fields = vec![input.focus_handle(cx), find.focus_handle(cx)];
        self.tables.builder = Some(Builder {
            step: step.to_owned(),
            cell,
            fill,
            defines,
            input,
            find,
            typed,
            held,
            place: self.cells_of(step, defines).unwrap_or(Place::Lists),
            pointed: None,
            total: Ok(String::new()),
            told: None,
            worked: self.worked(defines),
        });
        self.open_frame(FrameOf::Builder, WIDTH, cx);
        self.builder_changed(cx);
    }

    /// Closes the builder. What was typed in the cell before goes on there.
    fn close_builder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = self.tables.builder.take() else {
            return;
        };
        self.error = None;
        window.focus(&self.focus, cx);
        self.tables.picked = Some(Picked::one(&builder.step, builder.cell.clone()));
        if let Some(typed) = &builder.typed {
            self.write_cell(Some(typed), window, cx);
            if let Some(editor) = &mut self.tables.editor {
                editor.fill = builder.fill;
                editor.held = builder.held;
            }
        }
        cx.notify();
    }

    /// Puts the formula in its cell. The builder stays open if it cannot be read.
    fn save_builder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = &self.tables.builder else {
            return;
        };
        let typed = builder.input.read(cx).text().trim().to_owned();
        let step = builder.step.clone();
        // Nothing at all empties the cell, as it does there.
        if typed != "=" {
            let grid = self.open_step(&step);
            let grid = grid.and_then(|step| self.table_grid(step, builder.defines));
            let Some(grid) = grid else {
                return;
            };
            let Some(cell) = grid.cell(&builder.cell) else {
                self.error = Some(t!("table.cell_gone").into_owned());
                cx.notify();
                return;
            };
            match self.for_cells(&step, cell, &typed, &builder.fill, builder.defines) {
                Ok(cells) => {
                    let cells = cells.into_iter();
                    let new = cells
                        .filter(|(id, text)| grid.cell(id).is_some_and(|cell| cell.text != *text));
                    let new: Vec<_> = new.collect();
                    if new.iter().any(|(id, _)| *id == cell.id) {
                        let (held, defines) = (builder.held.clone(), builder.defines);
                        self.say_replaced(&step, cell, (&held, defines), cx);
                    }
                    self.write_cells(&step, new, cx);
                }
                Err(bad) => {
                    if let Some(builder) = &mut self.tables.builder {
                        builder.total = Err(bad_text(&bad));
                    }
                    cx.notify();
                    return;
                }
            }
        }
        if let Some(builder) = self.tables.builder.take() {
            self.tables.picked = Some(Picked::one(&step, builder.cell));
            self.tables.reveal.set(true);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Closes the builder if its cell cannot be written in any more, and works everything out again
    /// if something changed.
    pub(super) fn check_builder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(builder) = &self.tables.builder {
            let wanted = if builder.defines {
                Access::Define
            } else {
                Access::Fill
            };
            let step = self.open_step(&builder.step);
            let shows = self.show_all_steps || self.judged().shows_step(&builder.step);
            let writes = shows && step.is_some_and(|step| self.table_access(step, cx) == wanted);
            let worked = writes.then(|| self.worked(builder.defines));
            match worked {
                None => self.tables.builder = None,
                Some(worked) if !Rc::ptr_eq(&worked, &builder.worked) => self.refresh_builder(cx),
                Some(_) => {}
            }
        }
        if self.tables.builder.is_none() {
            let fields = std::mem::take(&mut self.tables.fields);
            if fields.iter().any(|field| field.is_focused(window)) {
                window.focus(&self.focus, cx);
            }
        }
    }

    /// The tables or answers changed.
    fn refresh_builder(&mut self, cx: &mut Context<Self>) {
        let Some(builder) = &self.tables.builder else {
            return;
        };
        let place = match &builder.place {
            Place::Cells { step, .. } => {
                let place = self.cells_of(step, builder.defines);
                Some(place.unwrap_or(Place::Lists))
            }
            Place::Lists | Place::Steps(_) | Place::Tags => None,
        };
        if let Some(builder) = &mut self.tables.builder
            && let Some(place) = place
        {
            builder.place = place;
        }
        self.builder_changed(cx);
    }

    /// Something was typed. The field begins with a `=`, so one more from a formula that was
    /// typed or pasted whole goes.
    fn builder_typed(&mut self, cx: &mut Context<Self>) {
        let Some(builder) = &self.tables.builder else {
            return;
        };
        builder.input.clone().update(cx, |input, cx| {
            let text = input.text();
            let Some(rest) = text.strip_prefix('=').map(str::trim_start) else {
                return;
            };
            if rest.starts_with('=') {
                let gone = text.len() - rest.len();
                let at = input.selection();
                let at = at.start.saturating_sub(gone).max(1)..at.end.saturating_sub(gone).max(1);
                input.replace_text(rest.to_owned(), cx);
                input.select_range(at, cx);
            }
        });
        self.builder_changed(cx);
    }

    /// Says again what the formula comes to.
    fn builder_changed(&mut self, cx: &mut Context<Self>) {
        let Some(builder) = &self.tables.builder else {
            return;
        };
        let worked = self.worked(builder.defines);
        let text = builder.input.read(cx).text();
        let total = if matches!(text.trim(), "" | "=") {
            Ok(String::new())
        } else {
            self.part_text(builder, &worked, text, text)
        };
        if let Some(builder) = &mut self.tables.builder {
            builder.total = total;
            builder.told = None;
            builder.worked = worked;
        }
        cx.notify();
    }

    /// What `part` of the formula comes to.
    fn part_text(
        &self,
        builder: &Builder,
        worked: &Worked,
        part: &str,
        whole: &str,
    ) -> Result<String, String> {
        let style = &self.tables.style;
        let found = worked.part(&builder.step, &builder.cell, [part, whole], style);
        let figures = found.map_err(|bad: BadFormula| bad_text(&bad))?;
        let shown = |figure: &Figure| match figure {
            Figure::Empty => t!("table.builder_empty").into_owned(),
            Figure::Fault(fault) => fault_text(*fault),
            figure => figure.shown(None, style),
        };
        let mut text = figures.iter().take(VALUES).map(shown).collect::<Vec<_>>();
        if figures.len() > VALUES {
            text.push("…".to_owned());
        }
        Ok(text.join(" · "))
    }

    /// The mouse is over a part of the formula, or left it.
    fn tell_part(&mut self, part: &Range<usize>, over: bool, cx: &mut Context<Self>) {
        let Some(builder) = &self.tables.builder else {
            return;
        };
        let held = builder.told.as_ref().map(|(held, _)| held);
        let told = if over {
            let text = builder.input.read(cx).text();
            let Some(words) = text.get(part.clone()) else {
                return;
            };
            let told = self.part_text(builder, &builder.worked, words, text);
            Some((part.clone(), told.unwrap_or_else(|bad| bad)))
        } else if held == Some(part) {
            None
        } else {
            // It is over the next one already.
            return;
        };
        if let Some(builder) = &mut self.tables.builder {
            builder.told = told;
        }
        cx.notify();
    }

    /// Puts something in the formula in place of what is selected.
    fn put_over(&mut self, new: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(builder) = &self.tables.builder {
            builder.input.update(cx, |input, cx| {
                let (mut text, at) = formula_at(input.text(), input.selection());
                text.replace_range(at.clone(), "");
                input.replace_text(text, cx);
                input.select_range(at.start..at.start, cx);
            });
        }
        self.put_in_formula(new, "", window, cx);
    }

    /// Puts something where the caret is, around what is selected. The caret goes between the two
    /// if nothing was.
    fn put_in_formula(
        &mut self,
        before: &str,
        after: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(builder) = &mut self.tables.builder else {
            return;
        };
        builder.pointed = None;
        let input = builder.input.clone();
        input.update(cx, |input, cx| {
            let (text, at) = formula_at(input.text(), input.selection());
            let held = &text[at.clone()];
            let within = at.start + before.len() + held.len();
            let caret = if held.is_empty() {
                within
            } else {
                within + after.len()
            };
            let text = format!(
                "{}{before}{held}{after}{}",
                &text[..at.start],
                &text[at.end..]
            );
            input.replace_text(text, cx);
            input.select_range(caret..caret, cx);
        });
        window.focus(&input.focus_handle(cx), cx);
        self.builder_changed(cx);
    }

    /// Puts cells in the formula: in place of those before while the mouse is dragged, or if
    /// nothing was typed after them.
    fn put_cells(&mut self, picked: Picked, dragging: bool, cx: &mut Context<Self>) {
        let Some(builder) = &self.tables.builder else {
            return;
        };
        let name = match &builder.place {
            Place::Cells { step, grid, .. } if *step == picked.step => {
                self.picked_name(&builder.step, grid, &picked, builder.defines)
            }
            _ => {
                let book = &builder.worked.book;
                book.cell_name(&builder.step, &picked.step, &picked.from)
            }
        };
        let Some(name) = name else {
            return;
        };
        let input = builder.input.clone();
        let caret = input.read(cx).selection();
        let last = builder.pointed.as_ref();
        let last = last.filter(|last| caret == (last.at.end..last.at.end));
        let last = last.map(|last| last.at.clone());
        let at = input.update(cx, |input, cx| {
            let (text, at) = formula_at(input.text(), last.unwrap_or(caret));
            let end = at.start + name.len();
            let text = format!("{}{name}{}", &text[..at.start], &text[at.end..]);
            input.replace_text(text, cx);
            input.select_range(end..end, cx);
            at.start..end
        });
        if let Some(builder) = &mut self.tables.builder {
            builder.pointed = Some(Pointed {
                at,
                from: picked,
                dragging,
                pressed: None,
            });
        }
        self.builder_changed(cx);
    }

    /// The mouse goes over a cell to pick with the button down: all from the first one are meant.
    fn drag_cells(&mut self, over: &CellId, down: bool, cx: &mut Context<Self>) {
        let builder = self.tables.builder.as_mut();
        let Some(pointed) = builder.and_then(|builder| builder.pointed.as_mut()) else {
            return;
        };
        pointed.dragging &= down;
        if !pointed.dragging || pointed.from.to == *over {
            return;
        }
        let picked = Picked {
            to: over.clone(),
            ..pointed.from.clone()
        };
        self.put_cells(picked, true, cx);
    }

    /// The cells of a step's table to pick from, as they are now.
    fn cells_of(&self, step: &str, defines: bool) -> Option<Place> {
        let leaves = self.leaves(defines);
        let leaf = leaves.iter().find(|leaf| leaf.step.id == step)?;
        let worked = self.worked(defines);
        let mut grid = table_of(leaf.step)?.grid(super::entries_of(leaf.value));
        worked.put_in(step, &mut grid);
        let widths = draw::auto_widths(&grid, &self.tables.style);
        Some(Place::Cells {
            list: leaf.list.id.clone(),
            step: step.to_owned(),
            grid: Rc::new(grid),
            widths: Rc::new(widths.into_iter().map(|width| width.min(WIDEST)).collect()),
        })
    }

    fn go_to(&mut self, place: Place, cx: &mut Context<Self>) {
        if let Some(builder) = &mut self.tables.builder {
            builder.place = place;
            builder.pointed = None;
        }
        cx.notify();
    }

    pub(in crate::workspace::project) fn render_builder(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let builder = self.tables.builder.as_ref()?;
        let step = self.open_step(&builder.step)?;
        let frame = &self.tables.builder_frame;
        let height = (LISTS + frame.grown()).max(LISTS / 2.);
        let column = || div().flex_1().min_w_0().flex().flex_col().gap(theme::s_8());
        let functions = column()
            .child(look::heading(t!("table.builder_functions").into_owned()))
            .child(Self::builder_field(
                &builder.find,
                "builder-find",
                window,
                cx,
            ))
            .child(self.function_lines(builder, height, cx));
        let values = column()
            .child(look::heading(t!("table.builder_values").into_owned()))
            .child(self.builder_way(builder, cx))
            .child(self.builder_values(builder, height, window, cx));
        // All but the formula scrolls, so that a low window has room for the lists too.
        let body = div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(Self::builder_signs(cx))
            .child(self.builder_parts(builder, cx))
            .child(Self::builder_result(builder, cx))
            .child(
                div()
                    .flex()
                    .gap(theme::s_16())
                    .child(functions)
                    .child(values),
            );
        let parts = [
            self.builder_head(builder, step, window, cx)
                .into_any_element(),
            body.into_any_element(),
            Self::builder_foot(cx).into_any_element(),
        ];
        let dialog = Self::framed(FrameOf::Builder, frame, "formula-builder", parts, cx);
        let dialog = spoken::dialog(dialog, t!("table.builder"));
        let dialog = dialog.on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                pane.close_builder(window, cx);
            }
        }));
        Some(dialog.into_any_element())
    }

    fn builder_field(
        input: &Entity<TextInput>,
        id: &'static str,
        window: &Window,
        cx: &App,
    ) -> gpui::Div {
        let focused = input.focus_handle(cx).is_focused(window);
        project_field(focused)
            .w_full()
            .debug_selector(move || id.to_owned())
            .child(div().w_full().min_w_0().child(input.clone()))
    }

    /// Whose formula it is, and the formula.
    fn builder_head(
        &self,
        builder: &Builder,
        step: &Step,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let grid = self.table_grid(step, builder.defines);
        let cell = grid.and_then(|grid| {
            let first = grid.name(&builder.cell)?;
            let last = builder.fill.last().and_then(|id| grid.name(id));
            Some(last.map_or_else(|| first.clone(), |last| format!("{first}–{last}")))
        });
        let title = div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("table.builder").into_owned()),
            )
            .children(cell.map(|cell| div().flex_none().child(cell)))
            .child(
                look::step_look(&step.code, &step.text, step.answer_type)
                    .flex_1()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_color(theme::text_muted()),
            );
        let title = title.debug_selector(|| "formula-builder-title".to_owned());
        div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(Self::frame_grip(FrameOf::Builder, title, cx))
            .child(Self::builder_field(
                &builder.input,
                "builder-formula",
                window,
                cx,
            ))
    }

    /// What a click puts in the formula between its values.
    fn builder_signs(cx: &mut Context<Self>) -> Choices {
        let signs = div().id("builder-signs").flex().flex_wrap();
        let mut signs = Choices::new(signs.gap(theme::s_4()));
        for (id, sign) in SIGNS {
            let id = format!("builder-sign-{id}");
            let sign = line(id, sign)
                .min_w(theme::scaled_px(26.))
                .flex()
                .justify_center()
                .border_1()
                .border_color(theme::line())
                .child(sign)
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.put_in_formula(sign, "", window, cx);
                }));
            signs = signs.choice(sign, false);
        }
        signs
    }

    /// The formula in pieces, each of which says what it comes to when the mouse is over it.
    fn builder_parts(&self, builder: &Builder, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let text = builder.input.read(cx).text();
        let told = builder.told.as_ref().map(|(part, _)| part);
        let mut out = div()
            .id("builder-parts")
            .flex()
            .flex_wrap()
            .max_h(theme::scaled_px(96.))
            .overflow_y_scroll();
        for (ix, Token { at, part }) in outline(text, &self.tables.style).into_iter().enumerate() {
            let on = told.is_some_and(|told| told.start <= at.start && at.end <= told.end);
            let selector = format!("builder-part-{ix}");
            let spaced = text[..at.start].ends_with(char::is_whitespace);
            out = out.child(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .min_w_0()
                    .py(theme::s_2())
                    .when(spaced, |d| d.ml(theme::s_4()))
                    .when(on, |d| d.bg(theme::signal_wash()))
                    .child(text[at].to_owned())
                    .on_hover(cx.listener(move |pane, over: &bool, _, cx| {
                        pane.tell_part(&part, *over, cx);
                    })),
            );
        }
        out
    }

    /// What the part under the mouse comes to, or else all of the formula.
    fn builder_result(builder: &Builder, cx: &App) -> AnyElement {
        let text = builder.input.read(cx).text();
        let (what, value, bad) = match (&builder.told, &builder.total) {
            (Some((part, value)), _) => (text.get(part.clone()).unwrap_or_default(), value, false),
            (None, Ok(value)) => ("", value, false),
            (None, Err(value)) => ("", value, true),
        };
        let what = what.trim_start_matches('=').replace(['\r', '\n'], " ");
        let line = div()
            .debug_selector(|| "builder-result".to_owned())
            .min_h(theme::h_row())
            .flex()
            .items_center()
            .gap(theme::s_6());
        if value.is_empty() && builder.told.is_none() {
            let line = line.child(muted(t!("table.builder_hover").into_owned()).min_w_0());
            return line.into_any_element();
        }
        let said = if bad {
            value.clone()
        } else {
            format!("{what} = {value}")
        };
        let line = line
            .children((!what.is_empty()).then(|| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme::text_muted())
                    .child(what)
            }))
            .children((!bad).then(|| div().flex_none().text_color(theme::text_muted()).child("=")))
            .child(
                div()
                    .min_w_0()
                    .when(bad, |d| d.text_color(theme::danger()))
                    .when(!bad, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(value.clone()),
            );
        spoken::text_line("builder-result", line, said)
    }

    fn builder_foot(cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .gap(theme::s_8())
            .child(
                Button::new("builder-save", t!("table.builder_insert").into_owned())
                    .key_stop()
                    .variant(ButtonVariant::Primary)
                    .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                        pane.save_builder(window, cx);
                    })),
            )
            .child(
                Button::new("builder-close", t!("project.cancel").into_owned())
                    .key_stop()
                    .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                        pane.close_builder(window, cx);
                    })),
            )
    }

    /// The functions that the search finds, under what they are for.
    fn function_lines(&self, builder: &Builder, height: f32, cx: &mut Context<Self>) -> Choices {
        let needle = builder.find.read(cx).text().trim().to_lowercase();
        let mut out = listed("builder-functions", height);
        let mut kind = None;
        for function in FUNCTIONS {
            let about = (function.about)();
            let found = [function.name, &about, &function.kind.label()];
            if !found
                .iter()
                .any(|text| text.to_lowercase().contains(&needle))
            {
                continue;
            }
            if kind.replace(function.kind) != Some(function.kind) {
                out = out.other(look::heading(function.kind.label()).px(theme::s_6()));
            }
            out = out.choice(self.function_line(function, about.into_owned(), cx), false);
        }
        if kind.is_none() {
            let none = t!("table.builder_none").into_owned();
            out = out.other(muted(none).px(theme::s_6()).py(theme::s_4()));
        }
        out
    }

    fn function_line(
        &self,
        function: &'static Function,
        about: String,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let sample = function.sample_in(&self.tables.style);
        // Nothing goes between its brackets.
        let bare = sample.ends_with("()");
        let name = function.name;
        line(format!("builder-fn-{name}"), format!("{name}: {about}"))
            .child(
                div()
                    .flex()
                    .gap(theme::s_8())
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(muted(sample).min_w_0().truncate()),
            )
            .child(muted(about))
            .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                if function.kind == Kind::Tags {
                    pane.go_to(Place::Tags, cx);
                }
                if bare {
                    pane.put_in_formula(&format!("{name}()"), "", window, cx);
                } else {
                    pane.put_in_formula(&format!("{name}("), ")", window, cx);
                }
            }))
    }

    /// Where the values are picked from, with the way back.
    fn builder_way(&self, builder: &Builder, cx: &mut Context<Self>) -> gpui::Div {
        let mut out = div()
            .flex()
            .flex_wrap()
            .items_center()
            .min_h(theme::h_ctl())
            .child(
                line("builder-lists", t!("table.builder_lists").into_owned())
                    .key_stop()
                    .child(t!("table.builder_lists").into_owned())
                    .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                        pane.go_to(Place::Lists, cx);
                    })),
            );
        let (list, step) = match &builder.place {
            Place::Lists => return out,
            Place::Tags => {
                return out
                    .child(look::sign(Icon::ChevronRight))
                    .child(t!("project.step_tags").into_owned());
            }
            Place::Steps(list) => (list, None),
            Place::Cells { list, step, .. } => (list, Some(step)),
        };
        let Some((path, held)) = self.list_with(list) else {
            return out;
        };
        let title = path.map_or_else(|| held.title.clone(), |path| list_label(path, &held.title));
        let id = list.clone();
        out = out.child(look::sign(Icon::ChevronRight)).child(
            line("builder-list", title.clone())
                .key_stop()
                .min_w_0()
                .truncate()
                .child(title)
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.go_to(Place::Steps(id.clone()), cx);
                })),
        );
        if let Some(step) = step.and_then(|step| held.step(step)) {
            out = out
                .child(look::sign(Icon::ChevronRight))
                .child(look::step_look(&step.code, &step.text, step.answer_type).truncate());
        }
        out
    }

    /// The checklist with this id.
    fn list_with(&self, id: &str) -> Option<(Option<&Path>, &Checklist)> {
        let mut lists = self.placed_lists(self.checklist.as_ref()?);
        lists.find(|(_, list)| list.id == id)
    }

    fn builder_values(
        &self,
        builder: &Builder,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &builder.place {
            Place::Lists => self
                .builder_list_lines(builder, height, window, cx)
                .into_any_element(),
            Place::Steps(list) => self
                .builder_step_lines(builder, list, height, cx)
                .into_any_element(),
            Place::Tags => self
                .builder_tag_lines(builder, height, cx)
                .into_any_element(),
            Place::Cells { grid, widths, .. } => {
                Self::builder_cells(grid, widths, height, cx).into_any_element()
            }
        }
    }

    /// What a user may not see now is not offered to them.
    fn builder_list_lines(
        &self,
        builder: &Builder,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Choices {
        let mut out = listed("builder-values", height);
        let Some(open) = &self.checklist else {
            return out;
        };
        let open_path = self.checklist_path.as_deref();
        for (path, list) in self.placed_lists(open) {
            let Some(path) = path else {
                continue;
            };
            if !builder.defines && open_path != Some(path) && self.out_of_sight(path) {
                continue;
            }
            let title = list_label(path, &list.title);
            let id = list.id.clone();
            out = out.choice(
                line(format!("builder-list-{id}"), title.clone())
                    .child(look::list_look(path, title, window, cx))
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        pane.go_to(Place::Steps(id.clone()), cx);
                    })),
                false,
            );
        }
        if self.project_tags().is_empty() {
            return out;
        }
        let tags = t!("project.step_tags").into_owned();
        out.choice(
            line("builder-tags", tags.clone())
                .flex()
                .items_center()
                .gap(theme::s_6())
                .child(look::sign(Icon::Tag))
                .child(tags)
                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                    pane.go_to(Place::Tags, cx);
                })),
            false,
        )
    }

    /// The project's tags with how many cells have each. A click puts one in the formula, with the
    /// function that adds up what has it unless there is one before it.
    fn builder_tag_lines(&self, builder: &Builder, height: f32, cx: &mut Context<Self>) -> Choices {
        let mut out = listed("builder-values", height);
        let mut tags: Vec<_> = self.project_tags().iter().collect();
        if tags.is_empty() {
            let none = t!("table.builder_no_tags").into_owned();
            return out.other(muted(none).px(theme::s_6()).py(theme::s_4()));
        }
        tags.sort_by_key(|tag| tag.name.to_lowercase());
        for tag in tags {
            let count = builder.worked.tag_count(tag.id);
            let name = format!("\"{}\"", tag.name.replace('"', "\"\""));
            out = out.choice(
                line(format!("builder-tag-{}", tag.id), tag.name.clone())
                    .flex()
                    .gap(theme::s_8())
                    .child(project_tag(tag).truncate())
                    .child(muted(count.to_string()).flex_none())
                    .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                        pane.put_tag(&name, window, cx);
                    })),
                false,
            );
        }
        out
    }

    fn put_tag(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = &self.tables.builder else {
            return;
        };
        let input = builder.input.read(cx);
        let before = input.text().get(..input.selection().start);
        if before.is_some_and(is_before_tag) {
            self.put_over(name, window, cx);
        } else {
            self.put_over(&format!("SUMTAG({name})"), window, cx);
        }
    }

    /// The steps of a checklist under their groups: a table opens, any other gives its answer.
    fn builder_step_lines(
        &self,
        builder: &Builder,
        list: &str,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Choices {
        let mut out = listed("builder-values", height);
        let held = self.list_with(list).map(|(_, held)| held);
        let judged = self.judged();
        let shows = |leaf: &Leaf<'_>| {
            leaf.list.id == list
                && (builder.defines || self.show_all_steps || judged.shows_step(&leaf.step.id))
        };
        let mut leaves = self
            .leaves(builder.defines)
            .into_iter()
            .filter(shows)
            .peekable();
        if leaves.peek().is_none() {
            let none = t!("table.builder_no_steps").into_owned();
            return out.other(muted(none).px(theme::s_6()).py(theme::s_4()));
        }
        for group in held.iter().flat_map(|held| &held.groups) {
            let mut title = Some(&group.title);
            while let Some(leaf) =
                leaves.next_if(|leaf| group.steps.iter().any(|step| step.id == leaf.step.id))
            {
                if let Some(title) = title.take().filter(|title| !title.is_empty()) {
                    out = out.other(look::group_look(title).p(theme::s_6()));
                }
                let (row, chips) = Self::builder_step_line(&leaf, cx);
                out = out.choice(row, false);
                if let Some(chips) = chips {
                    out = out.other(chips);
                }
            }
        }
        out
    }

    fn builder_step_line(
        leaf: &Leaf<'_>,
        cx: &mut Context<Self>,
    ) -> (Stateful<gpui::Div>, Option<gpui::Div>) {
        let step = leaf.step;
        let id = step.id.clone();
        let look = look::step_look(&step.code, &step.text, step.answer_type);
        let row = line(format!("builder-step-{id}"), step.text.clone());
        if table_of(step).is_some() {
            let row = row
                .child(look)
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    let builder = pane.tables.builder.as_ref();
                    let place = builder.and_then(|held| pane.cells_of(&id, held.defines));
                    if let Some(place) = place {
                        pane.go_to(place, cx);
                    }
                }));
            return (row, None);
        }
        let answer = match leaf.value {
            Some(arke_project::AnswerValue::Choice(choice)) => choice_label(choice),
            Some(arke_project::AnswerValue::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let picked = Picked::one(&id, answer_cell());
        let row = row
            .child(look)
            .children((!answer.is_empty()).then(|| muted(answer).truncate()))
            .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                pane.put_cells(picked.clone(), false, cx);
                pane.focus_formula(window, cx);
            }));
        let chips = step.answer_type.choices().iter().filter_map(|choice| {
            let word = choice_word(choice)?;
            let picked = Picked::one(&id, answer_cell());
            let label = format!("= {}", choice_label(choice));
            let chip = line(format!("builder-is-{id}-{choice}"), label.clone())
                .border_1()
                .border_color(theme::line())
                .text_size(theme::fs_12())
                .child(label)
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.put_cells(picked.clone(), false, cx);
                    pane.put_in_formula(&format!("=\"{word}\""), "", window, cx);
                }));
            Some(chip.into_any_element())
        });
        let chips: Vec<AnyElement> = chips.collect();
        let chips = (!chips.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(theme::s_4())
                .px(theme::s_6())
                .pb(theme::s_4())
                .children(chips)
        });
        (row, chips)
    }

    fn focus_formula(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(builder) = &self.tables.builder {
            window.focus(&builder.input.focus_handle(cx), cx);
        }
    }

    /// A table to pick cells from. Only the rows in view are drawn.
    fn builder_cells(
        grid: &Rc<Grid>,
        widths: &Rc<Vec<f32>>,
        height: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let part = |width: f32| {
            div()
                .flex_none()
                .w(theme::scaled_px(width))
                .h(theme::h_row())
                .px(theme::s_4())
                .flex()
                .items_center()
                .border_r_1()
                .border_b_1()
                .border_color(theme::line_strong())
        };
        let head = move |width: f32| {
            part(width)
                .justify_center()
                .bg(theme::wash())
                .text_size(theme::fs_12())
                .text_color(theme::text_subtle())
        };
        let letters = widths.iter().enumerate();
        let letters = letters.map(|(ix, width)| head(*width).child(column_name(ix)));
        let whole = NUMBERS + widths.iter().sum::<f32>();
        let (rows, wide) = (Rc::clone(grid), Rc::clone(widths));
        let lines = uniform_list(
            "builder-rows",
            grid.rows.len(),
            cx.processor(move |pane, range: Range<usize>, _, cx| {
                let mut out = Vec::with_capacity(range.len());
                for row in range {
                    let mut across = div()
                        .flex()
                        .child(head(NUMBERS).child((row + 1).to_string()));
                    for (column, width) in wide.iter().enumerate() {
                        let cell = pane.builder_cell(&rows, (row, column), part(*width), cx);
                        across = across.child(cell);
                    }
                    out.push(across);
                }
                out
            }),
        )
        .flex_1()
        .min_h_0();
        div()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(
                div()
                    .id("builder-values")
                    .a11y(Role::Table, t!("table.builder_values"))
                    .debug_selector(|| "builder-values".to_owned())
                    .h(theme::scaled_px(height))
                    .overflow_x_scroll()
                    .child(
                        div()
                            .w(theme::scaled_px(whole))
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .child(head(NUMBERS))
                                    .children(letters),
                            )
                            .child(lines),
                    ),
            )
            .child(muted(t!("table.builder_drag").into_owned()))
    }

    /// A cell of that table. A click puts it in the formula.
    fn builder_cell(
        &self,
        grid: &Grid,
        (row, column): (usize, usize),
        place: gpui::Div,
        cx: &Context<Self>,
    ) -> Stateful<gpui::Div> {
        let cell = &grid.rows[row].cells[column];
        let id = format!("builder-cell-{}{}", column_name(column), row + 1);
        let selector = id.clone();
        let picks = self.builder_picks(grid, (row, column));
        let (from, over) = (cell.id.clone(), cell.id.clone());
        let told = a11y::active().then(|| (cell.id.clone(), cx.entity().downgrade()));
        let shown = cell.figure.shown(cell.setup.shape, &self.tables.style);
        place
            .id(SharedString::from(id))
            .debug_selector(move || selector)
            .a11y_lazy(Role::Cell, || {
                format!("{}{} {shown}", column_name(column), row + 1)
            })
            .aria_selected(picks)
            .when_some(told, |this, (cell, pane)| {
                this.a11y_on_click(move |window, cx| {
                    let _ = pane.update(cx, |pane, cx| {
                        pane.press_builder_cell(&cell, window, cx);
                    });
                })
            })
            .cursor_pointer()
            .hover(|d| d.bg(theme::wash()))
            .when(picks, |d| d.bg(theme::signal_wash()))
            .child(div().min_w_0().truncate().child(shown))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    pane.press_builder_cell(&from, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                let down = event.pressed_button == Some(MouseButton::Left);
                pane.drag_cells(&over, down, cx);
            }))
    }

    /// Whether the cell at this place is one of those picked last.
    fn builder_picks(&self, grid: &Grid, (row, column): (usize, usize)) -> bool {
        let builder = self.tables.builder.as_ref();
        let pointed = builder.and_then(|builder| builder.pointed.as_ref());
        let block = pointed.and_then(|pointed| Block::of(grid, &pointed.from));
        block.is_some_and(|block| block.holds(row, column))
    }

    fn press_builder_cell(&mut self, cell: &CellId, window: &mut Window, cx: &mut Context<Self>) {
        let builder = self.tables.builder.as_ref();
        if let Some(Place::Cells { step, .. }) = builder.map(|builder| &builder.place) {
            let picked = Picked::one(step, cell.clone());
            self.put_cells(picked, true, cx);
            self.focus_formula(window, cx);
        }
    }
}

/// The text as a formula, and where `at` is in it: never before its `=`.
fn formula_at(text: &str, at: Range<usize>) -> (String, Range<usize>) {
    if text.trim_start().starts_with('=') {
        let first = text.len() - text.trim_start().len() + 1;
        let start = at.start.clamp(first, text.len());
        return (text.to_owned(), start..at.end.clamp(start, text.len()));
    }
    let end = text.len() + 1;
    (
        format!("={text}"),
        (at.start + 1).min(end)..(at.end + 1).min(end),
    )
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The menu of a table's cells, with one for the row, the column and the whole table; the card
//! that styles them; and the squares that a new table's size is picked with.

use std::rc::Rc;

use arke_project::{
    Align, AnswerType, CellId, Change, ChecklistRight, Grid, Paint, Part, Preset, Setup, Shape,
    Spot, Step, TableEdit, column_name,
};
use gpui::{
    AnyElement, ClickEvent, Context, KeyDownEvent, MouseButton, MouseMoveEvent, Pixels, Point,
    SharedString, Window, anchored, div, prelude::*, px,
};

use super::super::choices::Choices;
use super::super::menu_keys::is_arrow;
use super::super::rules::Offer;
use super::super::{
    ProjectPane, TagTarget, color_choices, menu_bounds_canvas, menu_split, project_menu, spoken,
    swatch,
};
use super::{Access, Block, Picked, entries_of};
use crate::a11y::{A11yExt as _, readable};
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, MenuRow};
use crate::theme;

/// The most columns and rows that the squares offer. More are added in the table.
const SQUARES: usize = 10;
/// How wide the names are beside the choices of looks, at the usual text size.
const NAME_WIDTH: f32 = 72.;

/// The open menu of the picked cells.
pub(super) struct CellMenu {
    pub(super) at: Point<Pixels>,
    /// The part of it that is open beside it.
    pub(super) sub: Option<Scope>,
}

/// The open card that styles cells.
#[derive(Clone, Copy)]
pub(super) struct Styling {
    at: Point<Pixels>,
    scope: Scope,
}

/// The open squares that a table's size is picked with.
#[derive(Clone)]
pub(super) struct Sizing {
    at: Point<Pixels>,
    /// The step that gets the table. A new one, if there is none.
    step: Option<String>,
    columns: usize,
    rows: usize,
}

/// Which cells something is for, going by those picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Cells,
    Row,
    Column,
    Table,
}

impl Scope {
    const ALL: [Self; 4] = [Self::Cells, Self::Row, Self::Column, Self::Table];

    const fn id(self) -> &'static str {
        match self {
            Self::Cells => "cells",
            Self::Row => "row",
            Self::Column => "column",
            Self::Table => "table",
        }
    }

    /// Its place among the parts of the menu that open beside it.
    const fn slot(self) -> usize {
        match self {
            Self::Cells | Self::Row => 0,
            Self::Column => 1,
            Self::Table => 2,
        }
    }

    fn parts(self, picked: &Picked, grid: &Grid, block: Block) -> Vec<Part> {
        match self {
            Self::Cells => {
                let cells = grid.between(&picked.from, &picked.to);
                let cells = cells.into_iter().flatten().map(|cell| cell.id.clone());
                vec![Part::Cells(cells.collect())]
            }
            Self::Row => block.rows(grid).into_iter().map(Part::Row).collect(),
            Self::Column => block.columns(grid).into_iter().map(Part::Column).collect(),
            Self::Table => vec![Part::Table],
        }
    }

    /// What a new rule from here is about.
    fn offer(self, picked: &Picked, grid: &Grid, block: Block) -> Offer {
        let spots = self.widened(picked, grid, block);
        let spots = spots.parts(picked, grid, block).into_iter();
        let spots = spots.flat_map(|part| {
            let spot = |row: Option<String>, column: Option<String>| Spot {
                step: picked.step.clone(),
                row,
                column,
            };
            match part {
                Part::Cells(cells) => cells
                    .into_iter()
                    .map(|cell| spot(Some(cell.row), Some(cell.column)))
                    .collect(),
                Part::Row(row) => vec![spot(Some(row), None)],
                Part::Column(column) => vec![spot(None, Some(column))],
                Part::Table => vec![spot(None, None)],
            }
        });
        Offer {
            spots: spots.collect(),
            cell: grid.name(&picked.from),
        }
    }

    /// Cells that are whole rows or columns are those: a rule for them goes on for what is added,
    /// and its sign is at the number or the letter.
    fn widened(self, picked: &Picked, grid: &Grid, block: Block) -> Self {
        if !matches!(self, Self::Cells) || picked.from == picked.to {
            return self;
        }
        // In a table of one row, a cell is not its whole column.
        let across = grid.columns.len() > 1 && block == Self::Row.block(grid, block);
        let down = grid.rows.len() > 1 && block == Self::Column.block(grid, block);
        match (across, down) {
            (true, true) => Self::Table,
            (true, false) => Self::Row,
            (false, true) => Self::Column,
            (false, false) => self,
        }
    }

    /// All its cells, by those picked.
    fn block(self, grid: &Grid, picked: Block) -> Block {
        let mut out = picked;
        if matches!(self, Self::Row | Self::Table) {
            (out.left, out.right) = (0, grid.columns.len() - 1);
        }
        if matches!(self, Self::Column | Self::Table) {
            (out.top, out.bottom) = (0, grid.rows.len() - 1);
        }
        out
    }

    /// Its name: `B3`, `Row 3`, `Column B`.
    fn name(self, block: Block) -> String {
        let range = |first: String, last: String| {
            if first == last {
                first
            } else {
                format!("{first}–{last}")
            }
        };
        let (top, bottom) = (block.top + 1, block.bottom + 1);
        let (left, right) = (column_name(block.left), column_name(block.right));
        match self {
            Self::Cells => range(format!("{left}{top}"), format!("{right}{bottom}")),
            Self::Row => t!(
                "table.row",
                name = range(top.to_string(), bottom.to_string())
            )
            .into_owned(),
            Self::Column => t!("table.column", name = range(left, right)).into_owned(),
            Self::Table => t!("table.whole").into_owned(),
        }
    }
}

/// What a row of the menu does.
#[derive(Clone, Copy)]
enum Act {
    Set(Scope, Change),
    Formula(Scope),
    Rules(Scope),
    /// The tags of the picked cells.
    Tags,
    Style(Scope),
    Copy,
    Cut,
    Paste,
    Clear,
    InsertRow(bool),
    InsertColumn(bool),
    DeleteRows,
    DeleteColumns,
    FitColumns,
    FixRows(bool),
    ShowFormulas(bool),
}

/// One row of the menu.
struct Entry {
    id: String,
    label: String,
    icon: Option<Icon>,
    act: Act,
    on: bool,
    checked: Option<bool>,
}

impl Entry {
    fn new(id: impl Into<String>, label: impl Into<String>, icon: Icon, act: Act) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: Some(icon),
            act,
            on: true,
            checked: None,
        }
    }

    fn check(id: impl Into<String>, label: impl Into<String>, checked: bool, act: Act) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            act,
            on: true,
            checked: Some(checked),
        }
    }

    const fn only_if(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
}

impl ProjectPane {
    /// The right mouse button on a cell, a row's number or a column's letter: its menu, for the
    /// picked cells if it is one of them.
    pub(super) fn open_cell_menu(
        &mut self,
        step: &str,
        at: Point<Pixels>,
        picked: Picked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return;
        }
        self.close_menus(cx);
        let held = self.tables.before.take().filter(|held| held.step == step);
        self.tables.picked = held.filter(|held| {
            let grid = self
                .open_step(step)
                .and_then(|step| self.table_grid(step, self.defines_tables(cx)));
            let place = |cell: &CellId| grid.as_ref()?.place(cell);
            let block = grid.as_ref().and_then(|grid| Block::of(grid, held));
            let holds = |cell: &CellId| {
                block
                    .zip(place(cell))
                    .is_some_and(|(block, (row, column))| block.holds(row, column))
            };
            holds(&picked.from) && holds(&picked.to)
        });
        if self.tables.picked.is_none() {
            self.tables.picked = Some(picked);
        }
        window.focus(&self.focus, cx);
        self.tables.menu = Some(CellMenu { at, sub: None });
        cx.notify();
    }

    pub(super) fn open_cell_menu_by_key(&mut self, cx: &mut Context<Self>) {
        let place = self.tables.picked_at.borrow().map(|cell| Point {
            x: cell.left(),
            y: cell.bottom(),
        });
        if let Some(at) = place {
            self.close_menus(cx);
            self.tables.menu = Some(CellMenu { at, sub: None });
            self.menu_keys.rows.open();
            cx.notify();
        }
    }

    fn run_cell_act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.tables.menu.take();
        window.focus(&self.focus, cx);
        let Some((picked, access, grid, block)) = self.picked_cells(cx) else {
            return;
        };
        let step = picked.step.clone();
        match act {
            Act::Copy => self.copy_cells(cx),
            Act::Cut => self.cut_cells(cx),
            Act::Paste => self.paste_cells(cx),
            Act::Clear => self.clear_cells(cx),
            Act::InsertRow(below) => self.add_row_beside(below, cx),
            Act::DeleteRows => self.delete_picked_rows(cx),
            _ if access != Access::Define => {}
            Act::Formula(scope) => {
                let block = scope.block(&grid, block);
                self.write_formula(&picked, &grid, block, window, cx);
            }
            Act::Rules(scope) => {
                let offer = scope.offer(&picked, &grid, block);
                self.open_rule_edit_for(step, offer, window, cx);
            }
            Act::Tags => {
                let cells = block.cells(&grid).into_iter();
                let cells = cells.map(|cell| cell.id.clone()).collect();
                self.open_tag_dialog(TagTarget::Cells { step, cells }, window, cx);
            }
            Act::Style(scope) => {
                self.tables.styling = menu.map(|menu| Styling { at: menu.at, scope });
            }
            Act::Set(scope, change) => {
                let parts = scope.parts(&picked, &grid, block).into_iter();
                let edits = parts.map(|part| TableEdit::Set(part, change)).collect();
                self.edit_step_table(&step, edits, cx);
            }
            Act::InsertColumn(after) => {
                let at = if after { block.right } else { block.left };
                let beside = grid.columns[at].id.clone();
                let edit = TableEdit::InsertColumn { beside, after };
                self.edit_step_table(&step, vec![edit], cx);
            }
            Act::DeleteColumns => {
                let edit = TableEdit::DeleteColumns(block.columns(&grid));
                self.edit_step_table(&step, vec![edit], cx);
                self.pick_place(&step, block.top, block.left, cx);
            }
            Act::FitColumns => {
                let columns = block.columns(&grid).into_iter();
                let edits = columns.map(|id| TableEdit::Width(id, None)).collect();
                self.edit_step_table(&step, edits, cx);
            }
            Act::FixRows(on) => {
                self.edit_step_table(&step, vec![TableEdit::FixRows(on)], cx);
            }
            Act::ShowFormulas(on) => {
                self.edit_step_table(&step, vec![TableEdit::ShowFormulas(on)], cx);
            }
        }
        cx.notify();
    }

    fn cell_menu_row(entry: Entry, cx: &Context<Self>) -> MenuRow {
        let act = entry.act;
        let mut row = MenuRow::new(entry.id, entry.label).disabled(!entry.on);
        if let Some(icon) = entry.icon {
            row = row.icon(icon);
        }
        if let Some(checked) = entry.checked {
            row = row.marks(true).checked(checked);
        }
        row.on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
            pane.run_cell_act(act, window, cx);
        }))
    }

    /// What can be set for the cells of `scope`, which are `setup` now.
    /// `rules` is whether the user may write rules.
    fn set_rows(scope: Scope, setup: Setup, rules: bool) -> Vec<Entry> {
        let id = scope.id();
        let open = setup.locked != Some(true);
        let required = setup.required == Some(true);
        let mut out = vec![
            Entry::check(
                format!("cell-menu-{id}-open"),
                t!("table.allow_input"),
                open,
                Act::Set(scope, Change::Locked(open)),
            ),
            Entry::check(
                format!("cell-menu-{id}-required"),
                t!("table.required"),
                required && open,
                Act::Set(scope, Change::Required(!required)),
            )
            .only_if(open),
            Entry::new(
                format!("cell-menu-{id}-style"),
                t!("table.style"),
                Icon::Brush,
                Act::Style(scope),
            ),
        ];
        out.push(
            Entry::new(
                format!("cell-menu-{id}-rules"),
                t!("table.rules"),
                Icon::Rule,
                Act::Rules(scope),
            )
            .only_if(rules),
        );
        if scope == Scope::Cells {
            out.push(
                Entry::new(
                    "cell-menu-tags",
                    t!("project.step_tags"),
                    Icon::Tag,
                    Act::Tags,
                )
                .only_if(rules),
            );
        }
        // One for all cells of a table would only be in its own way.
        if scope != Scope::Table {
            let label = t!("table.formula");
            let id = format!("cell-menu-{id}-formula");
            let entry = Entry::new(id, label, Icon::Rename, Act::Formula(scope));
            out.insert(2, entry);
        }
        out
    }

    pub(in crate::workspace::project) fn render_cell_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(menu) = &self.tables.menu else {
            return Vec::new();
        };
        let Some((picked, access, grid, block)) = self.picked_cells(cx) else {
            return Vec::new();
        };
        let author = access == Access::Define;
        let setup = grid.cell(&picked.from).map_or_default(|cell| cell.setup);
        let cells = block.cells(&grid);
        let writes = author || (access == Access::Fill && cells.iter().any(|cell| cell.is_open()));
        let mut rows = project_menu("project-cell-menu");
        if author {
            let rules = self.may_author(ChecklistRight::RulesTags, cx);
            for entry in Self::set_rows(Scope::Cells, setup, rules) {
                rows = rows.child(Self::cell_menu_row(entry, cx));
            }
            rows = rows.child(menu_split());
        }
        let edits = [
            Entry::new("cell-menu-cut", t!("menu.cut"), Icon::Cut, Act::Cut).only_if(writes),
            Entry::new("cell-menu-copy", t!("menu.copy"), Icon::Copy, Act::Copy),
            Entry::new("cell-menu-paste", t!("menu.paste"), Icon::Paste, Act::Paste)
                .only_if(writes),
            Entry::new(
                "cell-menu-clear",
                t!("table.clear"),
                Icon::Close,
                Act::Clear,
            )
            .only_if(writes),
        ];
        for entry in edits {
            rows = rows.child(Self::cell_menu_row(entry, cx));
        }
        if author {
            rows = rows.child(menu_split());
            for scope in [Scope::Row, Scope::Column, Scope::Table] {
                rows = rows.child(self.cell_menu_host(scope, scope.name(block), cx));
            }
        } else if access == Access::Fill && !grid.fixed_rows {
            rows = rows.child(menu_split());
            for entry in Self::row_rows(&grid, block, false) {
                rows = rows.child(Self::cell_menu_row(entry, cx));
            }
        }
        let mut out = vec![self.menu_panel(
            anchored().position(menu.at).snap_to_window(),
            spoken::menu(rows),
            0,
        )];
        if let Some(scope) = menu.sub.filter(|_| author) {
            let row = *self.tables.sub_rows[scope.slot()].borrow();
            let at = row.map_or(menu.at, |row| row.top_right());
            let rows = self.cell_submenu(scope, setup, &grid, block, cx);
            out.push(self.menu_panel(
                anchored().position(at).snap_to_window(),
                spoken::menu(rows),
                1,
            ));
        }
        out
    }

    /// A row that opens the menu of the row, the column or the table beside this one.
    fn cell_menu_host(&self, scope: Scope, name: String, cx: &Context<Self>) -> AnyElement {
        let open = move |pane: &mut Self, cx: &mut Context<Self>| {
            if let Some(menu) = &mut pane.tables.menu
                && menu.sub != Some(scope)
            {
                menu.sub = Some(scope);
                cx.notify();
            }
        };
        div()
            .relative()
            .child(menu_bounds_canvas(Rc::clone(
                &self.tables.sub_rows[scope.slot()],
            )))
            .child(
                MenuRow::new(format!("cell-menu-{}", scope.id()), name)
                    .submenu(false)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| open(pane, cx))),
            )
            .on_mouse_move(cx.listener(move |pane, _: &MouseMoveEvent, _, cx| open(pane, cx)))
            .into_any_element()
    }

    /// What can be done with rows as a whole.
    fn row_rows(grid: &Grid, block: Block, author: bool) -> [Entry; 3] {
        let rows = &grid.rows[block.top..=block.bottom];
        let gone = if author {
            grid.rows.len() > rows.len()
        } else {
            grid.rows.len() > 1 && rows.iter().any(|row| row.repeats || row.added)
        };
        [
            Entry::new(
                "cell-menu-row-above",
                t!("table.row_above"),
                Icon::ArrowUp,
                Act::InsertRow(false),
            ),
            Entry::new(
                "cell-menu-row-below",
                t!("table.row_below"),
                Icon::Plus,
                Act::InsertRow(true),
            ),
            Entry::new(
                "cell-menu-row-delete",
                t!("table.row_delete"),
                Icon::Trash,
                Act::DeleteRows,
            )
            .only_if(gone),
        ]
    }

    fn cell_submenu(
        &self,
        scope: Scope,
        setup: Setup,
        grid: &Grid,
        block: Block,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut menu = project_menu("project-cell-submenu");
        let rules = self.may_author(ChecklistRight::RulesTags, cx);
        for entry in Self::set_rows(scope, setup, rules) {
            menu = menu.child(Self::cell_menu_row(entry, cx));
        }
        menu = menu.child(menu_split());
        let more: Vec<Entry> = match scope {
            Scope::Row => Self::row_rows(grid, block, true).into(),
            Scope::Column => vec![
                Entry::new(
                    "cell-menu-column-left",
                    t!("table.column_left"),
                    Icon::ArrowLeft,
                    Act::InsertColumn(false),
                ),
                Entry::new(
                    "cell-menu-column-right",
                    t!("table.column_right"),
                    Icon::ArrowRight,
                    Act::InsertColumn(true),
                ),
                Entry::new(
                    "cell-menu-column-fit",
                    t!("table.column_fit"),
                    Icon::FitWidth,
                    Act::FitColumns,
                ),
                Entry::new(
                    "cell-menu-column-delete",
                    t!("table.column_delete"),
                    Icon::Trash,
                    Act::DeleteColumns,
                )
                .only_if(grid.columns.len() > block.right - block.left + 1),
            ],
            Scope::Cells | Scope::Table => vec![
                Entry::check(
                    "cell-menu-table-rows",
                    t!("table.user_rows"),
                    !grid.fixed_rows,
                    Act::FixRows(!grid.fixed_rows),
                ),
                Entry::check(
                    "cell-menu-table-bar",
                    t!("table.user_bar"),
                    grid.shows_formulas,
                    Act::ShowFormulas(!grid.shows_formulas),
                ),
            ],
        };
        for entry in more {
            menu = menu.child(Self::cell_menu_row(entry, cx));
        }
        menu
    }

    /// Sets something for the cells that the open card is about.
    fn style_cells(&mut self, change: Change, cx: &mut Context<Self>) {
        let Some(styling) = self.tables.styling else {
            return;
        };
        let Some((picked, Access::Define, grid, block)) = self.picked_cells(cx) else {
            return;
        };
        let parts = styling.scope.parts(&picked, &grid, block).into_iter();
        let edits = parts.map(|part| TableEdit::Set(part, change)).collect();
        self.edit_step_table(&picked.step, edits, cx);
    }

    fn style_button(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on: bool,
        change: Change,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id.into(), label)
            .key_stop()
            .size(ButtonSize::Small)
            .variant(if on {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Standard
            })
            .chosen(on)
            .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                pane.style_cells(change, cx);
            }))
    }

    /// A name and what it can be. What does not fit goes under the first choice, not the name.
    fn style_line(name: String, choices: Vec<AnyElement>) -> gpui::Div {
        Self::style_row(name, Self::style_choices().children(choices))
    }

    fn style_choices() -> gpui::Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s_4())
    }

    fn style_row(name: String, choices: impl IntoElement) -> gpui::Div {
        div()
            .flex()
            .items_start()
            .gap(theme::s_4())
            .child(
                div()
                    .w(theme::width_for_text(NAME_WIDTH))
                    .flex_none()
                    .min_h(theme::scaled_px(26.))
                    .flex()
                    .items_center()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(name),
            )
            .child(choices)
    }

    /// The card that says how the picked cells, their rows or columns, or all cells look.
    pub(in crate::workspace::project) fn render_cell_styles(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let styling = self.tables.styling?;
        let (picked, access, grid, block) = self.picked_cells(cx)?;
        if access != Access::Define {
            return None;
        }
        let setup = grid.cell(&picked.from)?.setup;
        let all = |buttons: Vec<Button>| {
            let buttons = buttons.into_iter();
            buttons.map(IntoElement::into_any_element).collect()
        };
        let by_key = self.chosen_by_key();
        let scopes = Scope::ALL.map(|scope| {
            Button::new(
                SharedString::from(format!("cell-style-for-{}", scope.id())),
                scope.name(block),
            )
            .key_stop()
            .when(by_key && scope == Scope::Cells, |button| {
                button.track_focus(&self.menu_keys.first)
            })
            .size(ButtonSize::Small)
            .variant(if scope == styling.scope {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Standard
            })
            .chosen(scope == styling.scope)
            .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                if let Some(styling) = &mut pane.tables.styling {
                    styling.scope = scope;
                    cx.notify();
                }
            }))
        });
        let title = t!("table.style").trim_end_matches('…').to_owned();
        let card = spoken::dialog(div().id("project-cell-styles"), title)
            .debug_selector(|| "project-cell-styles".to_owned())
            .when(by_key, |card| {
                let card = card.track_focus(&self.menu_keys.card);
                // The arrows are for the colors, not for the cells behind the card.
                card.on_key_down(|event, _, cx| {
                    if is_arrow(event.keystroke.key.as_str()) {
                        cx.stop_propagation();
                    }
                })
            })
            .occlude()
            // The names are wider with larger text, and the choices keep their room beside them.
            .w(theme::scaled_px(420. - NAME_WIDTH) + theme::width_for_text(NAME_WIDTH))
            .p(theme::s_12())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_menu())
            .text_size(theme::fs_14())
            .text_color(theme::text())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(Self::style_line(
                t!("table.style_for").into(),
                all(scopes.into()),
            ))
            .child(Self::style_line(
                t!("table.look").into(),
                all(Self::look_buttons(setup, cx)),
            ))
            .child(Self::style_line(
                t!("table.text").into(),
                all(Self::text_buttons(setup, cx)),
            ))
            .child(Self::style_row(
                t!("table.text_color").into(),
                Self::paint_choices("text", setup.color, Change::Color, cx),
            ))
            .child(Self::style_row(
                t!("table.fill").into(),
                Self::paint_choices("fill", setup.fill, Change::Fill, cx),
            ))
            .child(Self::style_line(
                t!("table.numbers").into(),
                all(self.shape_buttons(setup, cx)),
            ))
            .child(
                div().flex().justify_end().child(
                    Button::new("cell-style-close", t!("project.close_setup").to_string())
                        .key_stop()
                        .size(ButtonSize::Small)
                        .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                            pane.tables.styling = None;
                            cx.notify();
                        })),
                ),
            );
        let place = anchored().position(styling.at).snap_to_window();
        Some(self.menu_panel(place, card, 0))
    }

    fn look_buttons(setup: Setup, cx: &Context<Self>) -> Vec<Button> {
        [
            (Preset::Plain, "plain", t!("table.look_plain")),
            (Preset::Title, "title", t!("table.look_title")),
            (Preset::Input, "input", t!("table.look_input")),
            (Preset::Total, "total", t!("table.look_total")),
        ]
        .into_iter()
        .map(|(preset, id, label)| {
            let on = setup.preset == Some(preset);
            let id = format!("cell-style-{id}");
            Self::style_button(id, label.into_owned(), on, Change::Preset(preset), cx)
        })
        .collect()
    }

    fn text_buttons(setup: Setup, cx: &Context<Self>) -> Vec<Button> {
        let (bold, italic) = (setup.bold == Some(true), setup.italic == Some(true));
        let mut out = vec![
            Self::style_button(
                "cell-style-bold",
                t!("table.bold").into_owned(),
                bold,
                Change::Bold(!bold),
                cx,
            ),
            Self::style_button(
                "cell-style-italic",
                t!("table.italic").into_owned(),
                italic,
                Change::Italic(!italic),
                cx,
            ),
        ];
        let sides = [
            (Align::Auto, "auto", t!("table.automatic")),
            (Align::Left, "left", t!("table.align_left")),
            (Align::Center, "center", t!("table.align_center")),
            (Align::Right, "right", t!("table.align_right")),
        ];
        out.extend(sides.into_iter().map(|(side, id, label)| {
            let on = setup.align.unwrap_or(Align::Auto) == side;
            let id = format!("cell-style-align-{id}");
            Self::style_button(id, label.into_owned(), on, Change::Align(side), cx)
        }));
        out
    }

    fn paint_choices(
        kind: &'static str,
        now: Option<Paint>,
        change: fn(Paint) -> Change,
        cx: &Context<Self>,
    ) -> Choices {
        let now = now.unwrap_or(Paint::Auto);
        let kind_name = if kind == "fill" {
            t!("table.fill")
        } else {
            t!("table.text_color")
        };
        let auto = Self::style_button(
            format!("cell-style-{kind}-auto"),
            t!("table.automatic").into_owned(),
            now == Paint::Auto,
            change(Paint::Auto),
            cx,
        )
        .read_as(|| format!("{kind_name}: {}", t!("table.automatic")));
        let row = Self::style_choices().id(SharedString::from(format!("cell-style-{kind}")));
        let mut out = Choices::new(row).choice(auto.into_div(), now == Paint::Auto);
        for (ix, rgb) in color_choices(cx).into_iter().enumerate() {
            let id = format!("cell-style-{kind}-{ix}");
            let selector = id.clone();
            let on = now == Paint::Rgb(rgb);
            let one = swatch(rgb, 18., on).id(SharedString::from(id));
            let name = || format!("{kind_name}: {}", spoken::color_name(rgb));
            out = out.choice(
                spoken::choice(one, on, name)
                    .debug_selector(move || selector)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        pane.style_cells(change(Paint::Rgb(rgb)), cx);
                    })),
                on,
            );
        }
        out
    }

    fn shape_buttons(&self, setup: Setup, cx: &Context<Self>) -> Vec<Button> {
        let now = setup.shape.unwrap_or(Shape::General);
        let style = &self.tables.style;
        // Each shows what it does to a number.
        let mut out: Vec<Button> = [
            (
                "general",
                Shape::General,
                t!("table.automatic").into_owned(),
            ),
            (
                "number",
                Shape::Number(0),
                style.number(1234., Shape::Number(0)),
            ),
            (
                "number-2",
                Shape::Number(2),
                style.number(1234.5, Shape::Number(2)),
            ),
            (
                "percent",
                Shape::Percent(0),
                style.number(0.05, Shape::Percent(0)),
            ),
            (
                "percent-2",
                Shape::Percent(2),
                style.number(0.0525, Shape::Percent(2)),
            ),
            ("date", Shape::Date, style.number(46387., Shape::Date)),
            ("text", Shape::Text, t!("table.look_text").into_owned()),
        ]
        .into_iter()
        .map(|(id, shape, label)| {
            let id = format!("cell-style-shape-{id}");
            Self::style_button(id, label, now == shape, Change::Shape(shape), cx)
        })
        .collect();
        let decimals = |by: i8| {
            let change = |at: u8| at.saturating_add_signed(by).min(9);
            match now {
                Shape::Number(at) => Some(Shape::Number(change(at))),
                Shape::Percent(at) => Some(Shape::Percent(change(at))),
                _ => None,
            }
        };
        for (id, by, label) in [("fewer", -1, "−"), ("more", 1, "+")] {
            if let Some(shape) = decimals(by) {
                let id = format!("cell-style-decimals-{id}");
                let label = format!("{label} {}", t!("table.decimals"));
                out.push(Self::style_button(
                    id,
                    label,
                    false,
                    Change::Shape(shape),
                    cx,
                ));
            }
        }
        out
    }

    /// Opens the squares for the table of a step, or of a new step.
    pub(in crate::workspace::project) fn pick_table_size(
        &mut self,
        at: Point<Pixels>,
        step: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.close_menus(cx);
        self.tables.sizing = Some(Sizing {
            at,
            step,
            columns: 3,
            rows: 3,
        });
        cx.notify();
    }

    /// The arrows and Enter while the squares are open.
    pub(in crate::workspace::project) fn size_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(sizing) = &mut self.tables.sizing else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "left" => sizing.columns = sizing.columns.saturating_sub(1).max(1),
            "right" => sizing.columns = (sizing.columns + 1).min(SQUARES),
            "up" => sizing.rows = sizing.rows.saturating_sub(1).max(1),
            "down" => sizing.rows = (sizing.rows + 1).min(SQUARES),
            "enter" => self.make_table(window, cx),
            _ => return false,
        }
        true
    }

    fn make_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sizing) = self.tables.sizing.take() else {
            return;
        };
        let (columns, rows) = (sizing.columns, sizing.rows);
        let Some(step) = sizing.step else {
            self.add_step_with(Some((columns, rows)), window, cx);
            return;
        };
        self.edit_checklist(ChecklistRight::EditSteps, window, cx, move |path, who| {
            arke_project::set_table(path, &step, columns, rows, who)
        });
    }

    pub(in crate::workspace::project) fn render_table_size(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sizing = self.tables.sizing.clone()?;
        let mut squares = div().flex().flex_col().gap(theme::s_2());
        for row in 1..=SQUARES {
            let mut line = div().flex().gap(theme::s_2());
            for column in 1..=SQUARES {
                let on = row <= sizing.rows && column <= sizing.columns;
                let id = format!("table-size-{column}-{row}");
                let selector = id.clone();
                line = line.child(
                    div()
                        .id(SharedString::from(id))
                        .debug_selector(move || selector)
                        .a11y_lazy(gpui::Role::Button, || {
                            t!("table.size", columns = column, rows = row).into_owned()
                        })
                        .size(theme::scaled_px(18.))
                        .border_1()
                        .border_color(if on {
                            theme::signal_line()
                        } else {
                            theme::line()
                        })
                        .when(on, |d| d.bg(theme::signal_wash()))
                        .cursor_pointer()
                        .on_mouse_move(cx.listener(move |pane, _: &MouseMoveEvent, _, cx| {
                            if let Some(sizing) = &mut pane.tables.sizing
                                && (sizing.columns, sizing.rows) != (column, row)
                            {
                                (sizing.columns, sizing.rows) = (column, row);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                            if let Some(sizing) = &mut pane.tables.sizing {
                                (sizing.columns, sizing.rows) = (column, row);
                            }
                            pane.make_table(window, cx);
                        })),
                );
            }
            squares = squares.child(line);
        }
        let size = t!("table.size", columns = sizing.columns, rows = sizing.rows);
        let card = spoken::dialog(project_menu("project-table-size"), t!("table.add_step"))
            // The arrow keys choose, while the keyboard stays where it was.
            .a11y_announce(|| Some(size.clone().into_owned()))
            .px(theme::s_12())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(readable("table-size-now", size.clone()))
            .child(squares)
            .child(
                div()
                    .max_w(theme::scaled_px(200.))
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(t!("table.size_hint").into_owned()),
            );
        let place = anchored().position(sizing.at).snap_to_window();
        Some(self.menu_panel(place, card, 0))
    }

    /// Whether changing the answer type of `step` would lose what is in its table.
    fn table_holds_work(&self, step: &Step) -> bool {
        let draft = self.drafts.get(&step.id);
        let value = draft.map_or(step.answer.value.as_ref(), |draft| draft.value.as_ref());
        step.table
            .as_ref()
            .is_some_and(arke_project::Table::has_text)
            || entries_of(value).is_some_and(|entries| !entries.is_empty())
    }

    /// Another answer type was chosen for a step. A table with something in it is only given up
    /// once that is confirmed.
    pub(in crate::workspace::project) fn choose_step_type(
        &mut self,
        step_id: &str,
        answer_type: AnswerType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((at, _)) = self.step_type_menu.clone() else {
            return;
        };
        let Some(step) = self.open_step(step_id) else {
            self.step_type_menu = None;
            return;
        };
        if answer_type == AnswerType::Table {
            if step.answer_type == AnswerType::Table {
                self.step_type_menu = None;
            } else {
                self.pick_table_size(at, Some(step_id.to_owned()), cx);
            }
        } else if self.table_holds_work(step) && self.tables.convert != Some(answer_type) {
            self.tables.convert = Some(answer_type);
        } else {
            self.tables.convert = None;
            self.step_type_menu = None;
            self.set_step_type(step_id, answer_type, window, cx);
        }
        cx.notify();
    }

    /// In place of the answer types: asks whether the table may go.
    pub(in crate::workspace::project) fn render_table_convert(
        &self,
        at: Point<Pixels>,
        step_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let answer_type = self.tables.convert?;
        let step_id = step_id.to_owned();
        let card = spoken::dialog(project_menu("project-table-convert"), t!("table.convert"))
            .track_focus(&self.menu_keys.card)
            .w(theme::scaled_px(300.))
            .p(theme::s_12())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(t!("table.convert").into_owned())
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        Button::new("table-convert-yes", t!("table.convert_yes").to_string())
                            .key_stop()
                            .variant(ButtonVariant::Danger)
                            .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                                pane.choose_step_type(&step_id, answer_type, window, cx);
                            })),
                    )
                    .child(
                        Button::new("table-convert-no", t!("project.cancel").to_string())
                            .key_stop()
                            .track_focus(&self.menu_keys.first)
                            .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                                pane.tables.convert = None;
                                pane.step_type_menu = None;
                                cx.notify();
                            })),
                    ),
            );
        let place = anchored().position(at).snap_to_window();
        Some(self.menu_panel(place, card, 0))
    }
}

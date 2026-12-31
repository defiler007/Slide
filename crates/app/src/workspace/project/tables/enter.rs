// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! From a selected step into its table and back, by key.

use gpui::{Context, KeyDownEvent, Window};

use super::{Access, ProjectPane, Tables};

impl Tables {
    /// Whether the size of a new table is being picked.
    pub(in crate::workspace::project) const fn sizes(&self) -> bool {
        self.sizing.is_some()
    }

    /// Whether the card for the look of cells is open.
    pub(in crate::workspace::project) const fn styles(&self) -> bool {
        self.styling.is_some()
    }

    /// Whether it is asked if a filled table may go.
    pub(in crate::workspace::project) const fn converts(&self) -> bool {
        self.convert.is_some()
    }

    /// Closes what is open beside the menu of the cells.
    pub(in crate::workspace::project) const fn close_submenu(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.sub = None;
        }
    }
}

impl ProjectPane {
    /// Enter or F2 with one step selected and no cell picked: goes into the table of that step.
    pub(super) fn enter_table_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let used = match event.keystroke.key.as_str() {
            // On a button it presses that.
            "enter" => self.focus.is_focused(window),
            "f2" => true,
            _ => false,
        };
        if !used
            || event.keystroke.modifiers.modified()
            || self.editing_text(window, cx)
            || self.picked_cells(cx).is_some()
        {
            return false;
        }
        let step = self.selected_steps.iter().next().cloned();
        step.is_some_and(|step| self.enter_table(&step, window, cx))
    }

    /// Picks the first cell of the step's table that can be written in, or just the first one if
    /// there is none or the table itself is written. `false` if the step is not the only one
    /// selected or has no table.
    pub(in crate::workspace::project) fn enter_table(
        &mut self,
        step: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selected_steps.len() != 1 || !self.selected_steps.contains(step) {
            return false;
        }
        let cell = self.open_step(step).and_then(|step| {
            let fills = self.table_access(step, cx) == Access::Fill;
            let grid = self.table_grid(step, self.defines_tables(cx))?;
            let mut cells = grid.rows.iter().flat_map(|row| &row.cells);
            let first = cells.clone().next()?;
            let open = cells.find(|cell| fills && cell.is_open());
            Some(open.unwrap_or(first).id.clone())
        });
        let Some(cell) = cell else {
            return false;
        };
        self.pick_cell(step, cell);
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    /// The step whose cells Escape leaves now.
    pub(in crate::workspace::project) fn left_table(&self, window: &Window) -> Option<String> {
        let picked = self.tables.picked.as_ref()?;
        (self.focus.is_focused(window) && self.open_step(&picked.step).is_some())
            .then(|| picked.step.clone())
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What the keys are for: the tree, or the steps of the checklist that is open beside it. F6 goes
//! from one to the other. A key that changes something without a question does so only where the
//! keyboard is, not for what is merely selected elsewhere.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{App, Context, FocusHandle, MouseDownEvent, Window};

use super::{ProjectPane, is_group_path};

/// Where the keyboard can be on the page, other than in a control.
pub(super) struct Areas {
    /// The tree while a checklist is open. Without one the page's own focus is for the tree.
    pub(super) tree: FocusHandle,
    /// The steps and the boxes that select them, by id.
    steps: RefCell<HashMap<String, FocusHandle>>,
    /// The person went to the steps, or deleted some: with none selected, Delete must not take the
    /// item that is selected in the tree.
    pub(super) on_steps: bool,
}

impl Areas {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            tree: cx.focus_handle(),
            steps: RefCell::default(),
            on_steps: false,
        }
    }

    /// The focus of the step or the box with this id.
    pub(super) fn step(&self, id: String, cx: &App) -> FocusHandle {
        let mut steps = self.steps.borrow_mut();
        let step = steps.entry(id).or_insert_with(|| cx.focus_handle());
        step.clone()
    }

    /// Another checklist has other steps.
    pub(super) fn forget_steps(&self) {
        self.steps.borrow_mut().clear();
    }
}

/// The id of the box that selects a step.
pub(super) fn select_box(step: &str) -> String {
    format!("select-{step}")
}

impl ProjectPane {
    /// The mouse was pressed beside the tree: with a checklist there the keys are for that, and not
    /// for what is still selected in the tree.
    pub(super) fn went_to_steps(
        &mut self,
        _: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.checklist.is_some() && !self.is_searching(cx) {
            self.areas.on_steps = true;
        }
    }

    /// Whether the keyboard is in the tree beside an open checklist.
    pub(super) fn in_tree(&self, window: &Window) -> bool {
        self.areas.tree.is_focused(window)
    }

    /// Whether Delete and the keys to copy, cut and paste are for what is selected in the tree.
    /// With a step selected they are not, unless the person went to the tree.
    pub(super) fn acts_on_item(&self, window: &Window) -> bool {
        let in_steps =
            self.checklist.is_some() && (!self.selected_steps.is_empty() || self.areas.on_steps);
        self.in_tree(window) || (self.focus.is_focused(window) && !in_steps)
    }

    /// Whether Delete is for the selected steps: the keyboard is on the page, or on one of them.
    pub(super) fn acts_on_steps(&self, window: &Window, cx: &App) -> bool {
        if self.checklist.is_none() || self.selected_steps.is_empty() || self.in_tree(window) {
            return false;
        }
        let steps = self.areas.steps.borrow();
        let on = |step: &String| {
            let row = steps.get(step).is_some_and(|row| row.is_focused(window));
            let select = steps.get(&select_box(step));
            row || select.is_some_and(|select| select.contains_focused(window, cx))
        };
        self.focus.is_focused(window) || self.selected_steps.iter().any(on)
    }

    /// Takes the keyboard from the tree when there is no checklist beside it any more: the page
    /// itself has it then. Called while the page is drawn.
    pub(super) fn sync_area(&self, window: &mut Window, cx: &mut Context<Self>) {
        let beside = !self.alone && self.checklist.is_some() && !self.settings_showing();
        if self.in_tree(window) && !beside {
            window.focus(&self.focus, cx);
        }
    }

    /// Whether the tree and a checklist are beside each other, for F6 to go between them.
    pub(super) fn has_areas(&self) -> bool {
        !self.alone && self.checklist.is_some() && !self.page_covered()
    }

    /// F6 (`forward`) or Shift+F6: from the checklist to the tree, or back. `false` if it is to go
    /// on to the next part of the window.
    pub(in crate::workspace) fn step_area(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_areas() || self.in_tree(window) == forward {
            return false;
        }
        if forward {
            self.go_to_tree(window, cx);
        } else {
            self.areas.on_steps = true;
            window.focus(&self.focus, cx);
            cx.notify();
        }
        true
    }

    /// Puts the keyboard in the tree, if there is a checklist beside it.
    pub(in crate::workspace) fn go_to_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_areas() {
            return;
        }
        // What was typed in a cell is written, or stays to be put right.
        if !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return;
        }
        if self.selected.is_none() {
            self.selected.clone_from(&self.checklist_path);
        }
        if let Some(path) = self.selected.clone() {
            self.reveal_tree_path(&path);
            self.scroll_tree_to(&path);
        }
        window.focus(&self.areas.tree, cx);
        cx.notify();
    }

    /// Selects `beside`, the row to go on from, once `gone` is deleted, if that was selected.
    pub(super) fn select_beside(&mut self, gone: &[PathBuf], beside: Option<PathBuf>) {
        let held = self.selected.as_ref();
        if held.is_none_or(|held| is_in_any(held, gone)) {
            self.selected = beside;
            self.presented = None;
        }
    }

    /// The row under those of `gone`, or else the one above. It is asked before they are deleted:
    /// the tree can be read anew before the deletion is told of.
    pub(super) fn row_beside(&self, gone: &[PathBuf]) -> Option<PathBuf> {
        let rows = self.visible_tree_rows();
        let mut rows: Vec<PathBuf> = rows.into_iter().map(|(path, _, _)| path).collect();
        rows.retain(|path| !is_group_path(path));
        let at = rows.iter().rposition(|path| gone.contains(path))?;
        let stays = |path: &&PathBuf| !is_in_any(path, gone);
        let below = rows[at + 1..].iter().find(stays);
        below.or_else(|| rows[..at].iter().rfind(stays)).cloned()
    }
}

fn is_in_any(path: &Path, folders: &[PathBuf]) -> bool {
    let mut folders = folders.iter();
    folders.any(|folder| arke_core::path::is_within(path, folder))
}

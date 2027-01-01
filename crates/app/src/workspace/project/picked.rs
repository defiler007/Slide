// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Several items selected in the tree at once: with Ctrl and Shift and a click, with Shift and the
//! arrow keys, or all with Ctrl+A. What can be done with them goes by [`ProjectPane::items_with`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use arke_core::path::is_within;
use gpui::{AnyElement, Context, Window, div, prelude::*};

use super::{ProjectPane, is_group_path, item_name};
use crate::theme;

/// How many of the items a question is about are named in it.
const NAMED: usize = 3;

/// More than one selected item. It holds only while `lead` is what [`ProjectPane::selected`] is:
/// whatever selects another item selects that alone.
pub(super) struct Picked {
    /// Where the arrow keys go on from.
    lead: PathBuf,
    /// Where a range with Shift begins.
    anchor: PathBuf,
    paths: BTreeSet<PathBuf>,
}

impl ProjectPane {
    fn picked_now(&self) -> Option<&Picked> {
        let picked = self.picked.as_ref();
        picked.filter(|picked| self.selected.as_ref() == Some(&picked.lead))
    }

    /// Forgets the items that were selected together once another one is. Called while the page is
    /// drawn.
    pub(super) fn sync_picked(&mut self) {
        if self.picked_now().is_none() {
            self.picked = None;
        }
    }

    /// Whether the row of `path` is one of those selected.
    pub(super) fn is_picked(&self, path: &Path) -> bool {
        self.picked_now().map_or_else(
            || self.selected.as_deref() == Some(path),
            |picked| picked.paths.contains(path),
        )
    }

    /// Whether more than one item is selected.
    pub(super) fn picks_many(&self) -> bool {
        self.picked_now().is_some()
    }

    /// What a command given at `path` is for: all that is selected, if `path` is, and else `path`.
    /// In the order of the tree, without what is in a folder that is selected itself. An item whose
    /// row is not there any more, as in a folder that was closed, is left alone.
    pub(super) fn items_with(&self, path: &Path) -> Vec<PathBuf> {
        let Some(picked) = self
            .picked_now()
            .filter(|picked| picked.paths.contains(path))
        else {
            return vec![path.to_path_buf()];
        };
        let mut items: Vec<PathBuf> = Vec::new();
        for path in self.item_rows() {
            if picked.paths.contains(&path) && !items.iter().any(|held| is_within(&path, held)) {
                items.push(path);
            }
        }
        items
    }

    /// The rows of the tree that are items, and not headings.
    fn item_rows(&self) -> Vec<PathBuf> {
        let rows = self.visible_tree_rows().into_iter();
        rows.map(|(path, _, _)| path)
            .filter(|path| !is_group_path(path))
            .collect()
    }

    /// Selects `paths` together, with `lead` as the last of them.
    fn hold(&mut self, lead: PathBuf, anchor: PathBuf, paths: BTreeSet<PathBuf>) {
        self.picked = (paths.len() > 1).then(|| Picked {
            lead: lead.clone(),
            anchor,
            paths,
        });
        self.selected = Some(lead);
        self.presented = None;
        self.notice = None;
    }

    /// Selects what was just made or moved. The rows may be there only once the tree is read anew.
    pub(super) fn pick_items(&mut self, items: Vec<PathBuf>) {
        if let (Some(first), Some(last)) = (items.first().cloned(), items.last().cloned()) {
            let notice = self.notice.take();
            self.hold(last, first, items.into_iter().collect());
            self.notice = notice;
        }
    }

    /// Makes `path`, one of several that are selected, the one that the keys go on from.
    pub(super) fn lead_with(&mut self, path: &Path) {
        if let Some(picked) = &mut self.picked {
            picked.lead = path.to_path_buf();
        }
        self.selected = Some(path.to_path_buf());
    }

    /// A click on `path` with Ctrl or Shift: adds or takes away the one item, or selects all from
    /// the last one clicked to this. Nothing opens, and an open checklist stays.
    pub(super) fn pick_by_click(
        &mut self,
        path: &Path,
        keys: gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A formula that cannot be read stays to be put right.
        if !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return;
        }
        self.pick(path, keys.control || keys.platform, keys.shift);
        self.areas.on_steps = false;
        if self.has_areas() {
            window.focus(&self.areas.tree, cx);
        }
        cx.notify();
    }

    fn pick(&mut self, path: &Path, adds: bool, is_range: bool) {
        let rows = self.item_rows();
        let (mut paths, anchor) = self.picked_now().map_or_else(
            || {
                (
                    self.selected.iter().cloned().collect(),
                    self.selected.clone(),
                )
            },
            |picked| (picked.paths.clone(), Some(picked.anchor.clone())),
        );
        // Such as the project's own folder, or one that was closed meanwhile.
        paths.retain(|held| rows.contains(held));
        let at = |path: &Path| rows.iter().position(|row| row == path);
        let Some(to) = at(path) else {
            return;
        };
        if is_range {
            let from = anchor.as_deref().and_then(at).unwrap_or(to);
            if !adds {
                paths.clear();
            }
            paths.extend(rows[from.min(to)..=from.max(to)].iter().cloned());
            self.hold(path.to_path_buf(), rows[from].clone(), paths);
            return;
        }
        if paths.remove(path) {
            let last = rows.iter().rev().find(|row| paths.contains(*row));
            if let Some(last) = last.cloned() {
                self.hold(last, path.to_path_buf(), paths);
            } else {
                self.selected = None;
                self.presented = None;
            }
        } else {
            paths.insert(path.to_path_buf());
            self.hold(path.to_path_buf(), path.to_path_buf(), paths);
        }
    }

    /// Shift with Up, Down, Home or End: the range goes to the row there.
    pub(super) fn pick_to(&mut self, key: &str, cx: &mut Context<Self>) {
        let rows = self.item_rows();
        let held = self.selected.as_ref();
        let at = held.and_then(|path| rows.iter().position(|row| row == path));
        let last = rows.len().saturating_sub(1);
        let next = match (key, at) {
            ("home", _) | ("down", None) => 0,
            ("end", _) | ("up", None) => last,
            ("down", Some(ix)) => (ix + 1).min(last),
            (_, Some(ix)) => ix.saturating_sub(1),
            (_, None) => return,
        };
        let Some(next) = rows.get(next) else {
            return;
        };
        self.scroll_tree_to(next);
        self.pick(next, false, true);
        cx.notify();
    }

    /// Selects every row of the tree.
    pub(super) fn pick_all(&mut self, cx: &mut Context<Self>) {
        let rows = self.item_rows();
        let held = self.selected.clone().filter(|held| rows.contains(held));
        if let (Some(first), Some(last)) = (rows.first().cloned(), rows.last().cloned()) {
            self.hold(held.unwrap_or(last), first, rows.into_iter().collect());
            cx.notify();
        }
    }

    /// Beside the tree while several items are selected: how many.
    pub(super) fn render_picked(&self) -> Option<AnyElement> {
        let count = self.items_with(self.selected.as_ref()?).len();
        (self.picks_many() && count > 1).then(|| {
            div()
                .debug_selector(|| "project-many-selected".to_owned())
                .text_color(theme::text_muted())
                .child(t!("preview.selected_other", count = count).into_owned())
                .into_any_element()
        })
    }
}

/// The names of `paths` for a question about them.
pub(super) fn names_of(paths: &[PathBuf]) -> String {
    let names: Vec<String> = paths
        .iter()
        .take(NAMED)
        .map(|path| item_name(path))
        .collect();
    let more = paths.len().saturating_sub(NAMED);
    let names = names.join(", ");
    if more == 0 {
        names
    } else {
        format!("{names} (+{more})")
    }
}

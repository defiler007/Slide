// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What assistive programs are told of a project where no text on the screen says it: the names of
//! colors, what a row of the tree has in its columns and where it stands. All of it is worked out
//! only while such a program is there.

use std::path::Path;

use arke_project::{Step, TreeItem};
use gpui::{
    AnyElement, App, Context, Div, Role, SharedString, Stateful, WeakEntity, Window, prelude::*,
};

use super::{ProjectPane, column_label, item_type_label};
use crate::a11y::{self, A11yExt as _};
use crate::assets::Icon;
use crate::settings::Accent;
use crate::theme;

/// What a color is called. Several of those to choose from are blue or green, so each that is not
/// one of the accent colors has its number too.
pub(super) fn color_name(rgb: u32) -> String {
    let accent = theme::ACCENT_PRESETS.iter().find(|&&(_, held)| held == rgb);
    if let Some((name, _)) = accent {
        let key = format!("accent.{name}");
        return t!(key.as_str()).into_owned();
    }
    let word = match rgb {
        0x00_0000 => return t!("project.color_black").into_owned(),
        0xFF_FFFF => return t!("project.color_white").into_owned(),
        0xC6_2828 => t!("accent.red"),
        0xE6_5100 => t!("tag.orange"),
        0xF9_A825 => t!("tag.yellow"),
        0x2E_7D32 => t!("accent.green"),
        0x00_838F => t!("accent.teal"),
        0x15_65C0 => t!("accent.blue"),
        0x6A_1B9A => t!("accent.purple"),
        0x54_6E7A => t!("tag.gray"),
        _ => return Accent::hex(rgb),
    };
    format!("{word} {}", Accent::hex(rgb))
}

/// What the picture `icon` beside a step, a group or an item says.
pub(super) fn mark_name(icon: Icon) -> String {
    if icon == Icon::EyeOff {
        t!("project.step_hidden").into_owned()
    } else if icon == Icon::VersionConflict {
        t!("project.version_mark").into_owned()
    } else {
        t!("project.rule_affected").into_owned()
    }
}

/// Makes `choices` a set of which one is chosen, as its name says.
pub(super) fn one_of(
    id: impl Into<SharedString>,
    choices: Div,
    name: impl Into<SharedString>,
) -> Stateful<Div> {
    choices.id(id.into()).a11y(Role::RadioGroup, name)
}

/// One of the [`one_of`] a set.
pub(super) fn choice(
    this: Stateful<Div>,
    chosen: bool,
    name: impl FnOnce() -> String,
) -> Stateful<Div> {
    this.a11y_lazy(Role::RadioButton, name)
        .aria_toggled(a11y::toggled(chosen))
}

/// `line` as a message that is read out as it appears: at once if something is `wrong`.
pub(super) fn said(
    id: impl Into<SharedString>,
    line: Div,
    wrong: bool,
    text: impl Into<SharedString>,
) -> Stateful<Div> {
    let role = if wrong { Role::Alert } else { Role::Status };
    line.id(id.into()).a11y_live(role, text)
}

/// Puts `field` in `place`, named `name` where nothing in it says what it is for.
pub(super) fn field_in(place: Div, name: impl FnOnce() -> String, field: impl IntoElement) -> Div {
    if !a11y::active() {
        return place.child(field);
    }
    place
        .child(a11y::label_scope(name().into()))
        .child(field)
        .child(a11y::end_label_scope())
}

/// Makes `card` a window over the page, called `title`.
pub(super) fn dialog(card: Stateful<Div>, title: impl Into<SharedString>) -> Stateful<Div> {
    card.a11y(Role::Dialog, title)
}

/// Makes `panel` the menu that its rows are in.
pub(super) fn menu(panel: Stateful<Div>) -> Stateful<Div> {
    panel.role(Role::Menu).when(a11y::active(), |panel| {
        panel.aria_label(t!("a11y.context_menu"))
    })
}

/// A picture that says `name`.
pub(super) fn picture(this: Stateful<Div>, name: impl FnOnce() -> String) -> Stateful<Div> {
    this.a11y_lazy(Role::Image, name)
}

/// Where a row of the tree is among the others.
#[derive(Default)]
pub(super) struct Nest {
    parent: Option<SharedString>,
    at: usize,
}

/// Where each of `rows` is, which are listed with their depth. Nothing without a program that
/// reads it.
pub(super) fn nests(rows: &[(&TreeItem, usize)]) -> Vec<Nest> {
    if !a11y::active() {
        return Vec::new();
    }
    // The row last seen at each depth, and how many were beside it.
    let mut above: Vec<(SharedString, usize)> = Vec::new();
    let mut out = Vec::with_capacity(rows.len());
    for (item, depth) in rows {
        let level = depth.saturating_sub(1);
        let at = above.get(level).map_or(0, |(_, at)| at + 1);
        above.truncate(level);
        let parent = above.last().map(|(key, _)| key.clone());
        above.push((row_key(&item.path), at));
        out.push(Nest { parent, at });
    }
    out
}

fn row_key(path: &Path) -> SharedString {
    format!("project-tree:{}", path.display()).into()
}

/// Opens or closes a folder of the tree.
fn fold(pane: &WeakEntity<ProjectPane>, path: &Path, cx: &mut App) {
    let _ = pane.update(cx, |pane, cx| pane.toggle_folder(path, cx));
}

impl ProjectPane {
    /// The tree itself, with how many rows are not in another.
    pub(super) fn read_tree(&self, tree: Stateful<Div>, rows: usize) -> Stateful<Div> {
        tree.a11y_lazy(Role::Tree, || super::item_name(&self.path))
            .aria_size_of_set(rows)
    }

    /// Tells what a row of the tree is: its name with what is in its columns, whether it is open
    /// and which row it is in.
    pub(super) fn read_tree_row(
        &self,
        row: Stateful<Div>,
        item: &TreeItem,
        depth: usize,
        nest: Option<&Nest>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let row = row.a11y_lazy(Role::TreeItem, || self.tree_row_words(item));
        let Some(nest) = nest else {
            return row;
        };
        let path = item.path.clone();
        let selected = self.is_picked(&path);
        let leads = self.selected.as_ref() == Some(&path);
        let folds = item.is_dir && !item.children.is_empty();
        let open = folds && !self.collapsed.contains(&path);
        let key = row_key(&path);
        let pane = cx.entity().downgrade();
        row.aria_level(depth.saturating_sub(1))
            .aria_position_in_set(nest.at)
            .aria_selected(selected)
            .a11y_tree_row(open.then_some(&key), nest.parent.as_ref())
            // It is where the arrow keys are, while they are not in the open checklist.
            .when(leads && self.reads_tree(), |row| {
                row.aria_active_descendant()
            })
            .when(folds, |row| {
                row.aria_expanded(open)
                    .aria_size_of_set(item.children.len())
                    .a11y_on_expand(move |want, _: &mut Window, cx| {
                        if want != open {
                            fold(&pane, &path, cx);
                        }
                    })
            })
    }

    /// Whether the arrow keys go from row to row of the tree, and not from step to step.
    fn reads_tree(&self) -> bool {
        self.tree_focused || (self.page_focused && self.checklist.is_none())
    }

    /// Tells what a step's row is: its code and text, and whether it is selected.
    pub(super) fn read_step(
        &self,
        row: Stateful<Div>,
        step: &Step,
        selected: bool,
    ) -> Stateful<Div> {
        // Where the arrow keys are. In its table that is a cell.
        let here = selected
            && self.page_focused
            && !self.tables.has_picked()
            && self.step_cursor.as_deref() == Some(step.id.as_str());
        row.a11y_lazy(Role::Button, || format!("{} {}", step.code, step.text))
            .aria_selected(selected)
            .when(here, StatefulInteractiveElement::aria_active_descendant)
    }

    fn tree_row_words(&self, item: &TreeItem) -> String {
        let path = item.path.as_path();
        if super::is_group_path(path) {
            return item.name.clone();
        }
        let mut parts = Vec::from_iter(self.second_version_text(path));
        if self.judged().hides_item(path) {
            parts.push(mark_name(Icon::EyeOff));
        }
        let status = self.columns.iter().any(|column| column == "status");
        let status = status.then(|| self.status_of(path)).flatten();
        // The check mark says who signed it, which is all that is in that column.
        let says_who = status.as_ref().is_some_and(|(sign, ..)| sign == "✓");
        for column in &self.columns {
            parts.push(match column.as_str() {
                "status" => status.as_ref().map_or_default(|(_, _, tip)| tip.clone()),
                "signed" if says_who => String::new(),
                "tags" => self.file_tag_label(path),
                "signed" => {
                    let signed = self.signed_label(path);
                    if signed.is_empty() {
                        signed
                    } else {
                        format!("{}: {signed}", column_label("signed"))
                    }
                }
                "type" => item_type_label(path, item.is_dir),
                "path" => path.display().to_string(),
                "size" => self.size_label(path, item.is_dir),
                "modified" => self.modified_label(path),
                _ => String::new(),
            });
        }
        a11y::item_label(&item.name, &parts)
    }
}

/// A line of the page as text that can be read, as large as it is drawn.
pub(super) fn text_line(id: impl Into<SharedString>, line: Div, text: String) -> AnyElement {
    line.id(id.into())
        .a11y_text_only(move || text)
        .into_any_element()
}

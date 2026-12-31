// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Settings › Slide Projects: the name and initials written on completed steps, the
//! libraries folder, and the project tree's view and sort.

use std::borrow::Cow;

use gpui::{AnyElement, ClickEvent, Context, Focusable as _, IntoElement as _};

use super::rows::{card, choice, command_field, command_field_state, needs, switch, text_button};
use super::{Page, SettingsEvent, SettingsPanel};
use crate::assets::Icon;
use crate::components::Button;
use crate::settings::{ChecklistOpen, SettingsStore};

/// Display name written on completed steps.
pub(super) fn user_name(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let input = &p.panel.project_name_input;
    let focused = input.focus_handle(cx).is_focused(p.window);
    let invalid = p.panel.project_identity_needed && input.read(cx).text().trim().is_empty();
    card(
        Icon::SlideProject,
        t!("settings.project_user_name"),
        Some(t!("settings.project_user_name_desc")),
        command_field_state(input, focused, invalid),
    )
}

/// Unique initials written on completed steps.
pub(super) fn initials(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let input = &p.panel.project_initials_input;
    let focused = input.focus_handle(cx).is_focused(p.window);
    let invalid = p.panel.project_identity_needed && input.read(cx).text().trim().is_empty();
    card(
        Icon::SlideProject,
        t!("settings.project_initials"),
        Some(t!("settings.project_initials_desc")),
        command_field_state(input, focused, invalid),
    )
}

/// Folder that holds `.slidelib` packages.
pub(super) fn libraries(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let input = &p.panel.project_libraries_input;
    let focused = input.focus_handle(cx).is_focused(p.window);
    card(
        Icon::SlideLibrary,
        t!("settings.project_libraries"),
        Some(t!("settings.project_libraries_desc")),
        command_field((input, focused)),
    )
}

/// The button that lists the libraries, to make and edit them.
pub(super) fn library_design(_: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let open = Button::new("settings-library-design", t!("library.design").into_owned())
        .in_row()
        .key_stop()
        .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
            cx.emit(SettingsEvent::LibraryDesign);
        }));
    card(
        Icon::SlideLibrary,
        t!("library.design"),
        Some(t!("library.design_desc")),
        open.into_any_element(),
    )
}

/// Open a checklist over the current tab.
pub(super) fn open_here(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    super::files::project_open_here(p, cx)
}

pub(super) fn checklist_open_options() -> [(ChecklistOpen, Cow<'static, str>); 3] {
    [
        (
            ChecklistOpen::Pane,
            t!("settings.project_checklist_open_pane"),
        ),
        (
            ChecklistOpen::Tab,
            t!("settings.project_checklist_open_tab"),
        ),
        (
            ChecklistOpen::Window,
            t!("settings.project_checklist_open_window"),
        ),
    ]
}

/// Where a double click opens a checklist of a project.
pub(super) fn checklist_open(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    card(
        Icon::SlideChecklist,
        t!("settings.project_checklist_open"),
        Some(t!("settings.project_checklist_open_desc")),
        choice(
            "project-checklist-open",
            &checklist_open_options(),
            p.s.project_checklist_open,
            |st, v| st.project_checklist_open = v,
            p.ui,
        ),
    )
}

/// `.slide` files open with Slide. Only an installed copy registers the type
/// (`platform/windows/file_type.rs`): elsewhere the row is dimmed and says so.
pub(super) fn file_type(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    let can = crate::update::installed() && !crate::paths::is_portable();
    needs(
        can,
        card(
            Icon::SlideProject,
            t!("settings.project_file_type"),
            Some(if can {
                t!("settings.project_file_type_desc")
            } else {
                t!("settings.project_file_type_installed")
            }),
            switch("project-file-type", p.s.project_file_type, |st| {
                st.project_file_type = !st.project_file_type;
            }),
        ),
    )
}

fn tree_group_options() -> [(Cow<'static, str>, Cow<'static, str>); 4] {
    [
        ("folder".into(), t!("settings.project_group_folder")),
        ("type".into(), t!("settings.project_group_type")),
        ("signed".into(), t!("settings.project_group_signed")),
        ("status".into(), t!("settings.project_group_status")),
    ]
}

fn tree_sort_options() -> [(Cow<'static, str>, Cow<'static, str>); 9] {
    [
        ("manual".into(), t!("settings.project_sort_manual")),
        ("name".into(), t!("project.col_name")),
        ("modified".into(), t!("project.col_modified")),
        ("type".into(), t!("project.col_type")),
        ("size".into(), t!("project.col_size")),
        ("tags".into(), t!("project.col_tags")),
        ("signed".into(), t!("project.col_signed")),
        ("status".into(), t!("project.col_status")),
        ("path".into(), t!("project.col_path")),
    ]
}

/// How the project tree is grouped.
pub(super) fn tree_group(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    let current = p.s.project_tree_group.clone();
    let options: Vec<(String, Cow<'static, str>)> = tree_group_options()
        .into_iter()
        .map(|(id, label)| (id.into_owned(), label))
        .collect();
    let current = options
        .iter()
        .position(|(id, _)| id == &current)
        .unwrap_or(0);
    let ids: Vec<String> = options.iter().map(|(id, _)| id.clone()).collect();
    let labels: Vec<(usize, Cow<'static, str>)> = options
        .into_iter()
        .enumerate()
        .map(|(ix, (_, label))| (ix, label))
        .collect();
    card(
        Icon::Sort,
        t!("settings.project_tree_group"),
        Some(t!("settings.project_tree_group_desc")),
        choice(
            "project-tree-group",
            &labels,
            current,
            move |st, v| {
                if let Some(id) = ids.get(v) {
                    st.project_tree_group.clone_from(id);
                }
            },
            p.ui,
        ),
    )
}

/// Column the project tree is sorted by.
pub(super) fn tree_sort(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    let current = p.s.project_tree_sort.clone();
    let options: Vec<(String, Cow<'static, str>)> = tree_sort_options()
        .into_iter()
        .map(|(id, label)| (id.into_owned(), label))
        .collect();
    let current = options
        .iter()
        .position(|(id, _)| id == &current)
        .unwrap_or(0);
    let ids: Vec<String> = options.iter().map(|(id, _)| id.clone()).collect();
    let labels: Vec<(usize, Cow<'static, str>)> = options
        .into_iter()
        .enumerate()
        .map(|(ix, (_, label))| (ix, label))
        .collect();
    card(
        Icon::Sort,
        t!("settings.project_tree_sort"),
        Some(t!("settings.project_tree_sort_help")),
        choice(
            "project-tree-sort",
            &labels,
            current,
            move |st, v| {
                if let Some(id) = ids.get(v) {
                    // What was modified last comes first, until it is turned round.
                    if id == "modified" && st.project_tree_sort != *id {
                        st.project_tree_sort_desc = true;
                    }
                    st.project_tree_sort.clone_from(id);
                }
            },
            p.ui,
        ),
    )
}

/// Project tree sorts descending.
pub(super) fn tree_sort_desc(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    card(
        Icon::Sort,
        t!("settings.project_tree_sort_desc"),
        Some(t!("settings.project_tree_sort_desc_desc")),
        switch("project-tree-sort-desc", p.s.project_tree_sort_desc, |st| {
            st.project_tree_sort_desc = !st.project_tree_sort_desc;
        }),
    )
}

/// Puts grouping, sorting and columns back to their defaults.
pub(super) fn tree_reset(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let _ = (p, cx);
    card(
        Icon::Refresh,
        t!("settings.project_tree_reset"),
        Some(t!("settings.project_tree_reset_desc")),
        text_button(
            "project-tree-reset",
            t!("settings.project_tree_reset"),
            |_, _, cx| {
                SettingsStore::global(cx).update(cx, |store, cx| {
                    store.update(
                        |settings| {
                            settings.project_tree_columns = vec![
                                "status".into(),
                                "name".into(),
                                "tags".into(),
                                "signed".into(),
                            ];
                            settings.project_tree_sort = "manual".into();
                            settings.project_tree_sort_desc = false;
                            settings.project_tree_group = "folder".into();
                            settings.project_tree_column_widths = Vec::new();
                            settings.project_tree_sized_columns = Vec::new();
                        },
                        cx,
                    );
                });
            },
        ),
    )
}

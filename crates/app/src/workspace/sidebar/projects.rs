// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The Slide Projects heading, with the projects' start page and the ones used last under it.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{AnyElement, ClickEvent, Context, MouseButton, SharedString, div, prelude::*, svg};

use super::Sidebar;
use super::sections::{section_id, section_rule};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{IconButton, IconButtonSize};
use crate::settings::{SettingsStore, SidebarSection};
use crate::theme;
use crate::workspace::TooltipBelowExt as _;
use crate::workspace::Workspace;
use crate::workspace::pages::PageKind;
use crate::workspace::sidebar_keys::NavRow;

/// How many projects the sidebar has; the start page has them all.
const MOST: usize = 5;

impl Sidebar {
    pub(super) fn render_projects(
        &self,
        collapsed: bool,
        rule: bool,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let section = SidebarSection::Projects;
        if rule {
            out.push(section_rule(section_id(section).0));
        }
        let new = IconButton::new(
            "sidebar-new-project",
            Icon::Plus,
            t!("cmd.new_slide_project").into_owned(),
        )
        .size(IconButtonSize::Compact)
        .icon_color(theme::text_subtle())
        .into_div()
        .on_click(self.on_window(|ws, _: &ClickEvent, window, cx| ws.ask_new_project(window, cx)))
        .tooltip_below(t!("cmd.new_slide_project"));
        out.push(
            self.section_header(section, collapsed, vec![new.into_any_element()], cx)
                .into_any_element(),
        );
        if collapsed {
            return;
        }
        let start = out.len();
        out.push(self.start_page_row());
        let store = SettingsStore::global(cx).read(cx);
        let recent = store.state.get().projects.clone();
        for project in recent.into_iter().take(MOST) {
            out.push(self.project_row(project.path, project.name.into()));
        }
        self.drop_in(section, out, start);
    }

    /// Opens the start page here (Ctrl or the middle button: in a new tab behind).
    fn start_page_row(&self) -> AnyElement {
        let open = self.props.projects_open;
        let row = side_row(
            "projects-start".into(),
            Icon::SlideApp,
            t!("projects.start_page").into_owned().into(),
            open,
        )
        .on_click(self.on_window(|ws, e: &ClickEvent, window, cx| {
            if !ws.ctrl_clicked_page(PageKind::Projects, e.modifiers(), window, cx) {
                ws.open_projects(false, window, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Middle,
            self.on_window(|ws, e: &gpui::MouseDownEvent, window, cx| {
                let front = e.modifiers.control;
                ws.open_page_in_background(PageKind::Projects, front, window, cx);
            }),
        );
        self.nav_row(
            row,
            "projects-start".into(),
            open,
            || NavRow {
                depth: 1,
                expanded: None,
                open: Rc::new(|ws, window, cx| ws.open_projects(false, window, cx)),
                expand: None,
                menu: None,
                pin: None,
                section: None,
            },
            self.workspace.clone(),
        )
        .into_any_element()
    }

    fn project_row(&self, root: PathBuf, name: SharedString) -> AnyElement {
        let key = SharedString::from(format!("sidebar-project-{}", arke_core::path::key(&root)));
        let shown = self.props.project_root.as_ref();
        let here = shown.is_some_and(|shown| arke_core::path::same(shown, &root));
        let tip = arke_core::path::shown_text(&root);
        let (click, middle, by_key) = (root.clone(), root.clone(), root);
        let row = side_row(key.clone(), Icon::SlideProject, name, here)
            .tooltip(crate::workspace::tooltip(tip))
            .on_mouse_down(
                MouseButton::Middle,
                self.on_window(move |_, _: &gpui::MouseDownEvent, window, cx| {
                    Workspace::open_recent_project(middle.clone(), true, window, cx);
                }),
            )
            .on_click(self.on_window(move |_, e: &ClickEvent, window, cx| {
                if e.click_count() <= 1 {
                    Workspace::open_recent_project(
                        click.clone(),
                        e.modifiers().control,
                        window,
                        cx,
                    );
                }
            }));
        self.nav_row(
            row,
            key,
            here,
            move || NavRow {
                depth: 1,
                expanded: None,
                open: Rc::new(move |_, window, cx| {
                    Workspace::open_recent_project(by_key.clone(), false, window, cx);
                }),
                expand: None,
                menu: None,
                pin: None,
                section: None,
            },
            self.workspace.clone(),
        )
        .into_any_element()
    }
}

/// A row under the heading, as the tags' rows are.
fn side_row(
    key: SharedString,
    icon: Icon,
    name: SharedString,
    open: bool,
) -> gpui::Stateful<gpui::Div> {
    let selector = key.to_string();
    div()
        .id(key)
        .debug_selector(move || selector)
        .a11y_button(name.clone())
        .aria_selected(open)
        .h(theme::h_row_side())
        .flex()
        .flex_none()
        .items_center()
        .gap(theme::s_8())
        .pl(theme::s_20() + theme::s_8())
        .pr(theme::s_8())
        .rounded(theme::r_8())
        .cursor_pointer()
        .when(open, |d| d.bg(theme::selection()))
        .when(!open, |d| d.hover(|s| s.bg(theme::wash())))
        .child(
            svg()
                .path(icon.path())
                .flex_none()
                .size(theme::icon())
                .text_color(theme::text_muted()),
        )
        .child(div().flex_1().min_w_0().truncate().child(name))
}

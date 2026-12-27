// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The Tags heading and the saved tags that open their matching files.

use std::rc::Rc;

use gpui::{AnyElement, App, ClickEvent, Context, SharedString, Window, div, prelude::*};
use rust_i18n::t;

use super::Sidebar;
use super::sections::{section_id, section_rule};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{IconButton, IconButtonSize};
use crate::settings::SidebarSection;
use crate::slide_tags;
use crate::theme;
use crate::workspace::TooltipBelowExt as _;
use crate::workspace::sidebar_keys::NavRow;
use arke_core::tags::{Tag, TagId};

impl Sidebar {
    pub(super) fn render_tags(
        &self,
        collapsed: bool,
        rule: bool,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let section = SidebarSection::Tags;
        if rule {
            out.push(section_rule(section_id(section).0));
        }
        let manage = IconButton::new(
            "manage-tags",
            Icon::Plus,
            t!("sidebar.manage_tags").into_owned(),
        )
        .size(IconButtonSize::Compact)
        .icon_color(theme::text_subtle())
        .into_div()
        .on_click(self.on_window(|ws, _: &ClickEvent, window, cx| {
            // The editor is drawn by the folder view, which a page or PDF replaces.
            if ws.page_shown() {
                ws.open_folder_tab(ws.current_dir(cx), ws.active + 1, true, window, cx);
            }
            ws.active_view()
                .update(cx, |view, cx| view.edit_tags(window, cx));
        }))
        .tooltip_below(t!("sidebar.manage_tags"));
        out.push(
            self.section_header(section, collapsed, vec![manage.into_any_element()], cx)
                .into_any_element(),
        );
        if !collapsed && crate::tags::on(cx) {
            let start = out.len();
            out.extend(
                crate::tags::tags(cx)
                    .into_iter()
                    .map(|tag| self.tag_row(tag)),
            );
            self.drop_in(section, out, start);
        }
    }

    /// Keep the keyboard cursor and hover state on the same tag across renames.
    fn tag_row(&self, tag: Tag) -> AnyElement {
        let id = tag.id;
        let key = SharedString::from(format!("sidebar-tag-{}", id.0));
        let name = SharedString::from(tag.name.clone());
        let row = div()
            .id(key.clone())
            .debug_selector(move || format!("sidebar-tag-{}", id.0))
            .a11y_button(name.clone())
            .h(theme::h_row_side())
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_8())
            .pl(theme::s_20() + theme::s_8())
            .pr(theme::s_8())
            .rounded(theme::r_8())
            .cursor_pointer()
            .hover(|s| s.bg(theme::wash()))
            .text_color(slide_tags::color(tag.color))
            .child(Self::tag_glyph(&tag))
            .tooltip(crate::workspace::tooltip(name.clone()))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .on_click(self.tag_click(id));
        self.nav_row(
            row,
            key,
            false,
            || NavRow {
                depth: 1,
                expanded: None,
                open: Rc::new(move |ws, window, cx| ws.open_tag(id, window, cx)),
                expand: None,
                menu: None,
                pin: None,
                section: None,
            },
            self.workspace.clone(),
        )
        .into_any_element()
    }

    pub(in crate::workspace) fn tag_click(
        &self,
        id: TagId,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.on_window(move |ws, e: &ClickEvent, window, cx| {
            if e.click_count() <= 1 {
                ws.open_tag(id, window, cx);
            }
        })
    }

    pub(in crate::workspace) fn tag_glyph(tag: &Tag) -> AnyElement {
        div()
            .flex_none()
            .size(theme::icon())
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .child(crate::explorer::tag_look(
                &tag.emoji,
                tag.color,
                theme::scaled_px(9.),
            ))
            .into_any_element()
    }
}

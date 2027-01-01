// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Deleting a tag of the project, from the dialog that puts tags on things.

use arke_project::{Checklist, TagUses};
use gpui::{AnyElement, ClickEvent, Context, MouseButton, SharedString, Window, div, prelude::*};

use super::{ProjectPane, TagPage, Unsaved, actor, error_text, tag_overlay};
use crate::assets::Icon;
use crate::components::{Button, ButtonVariant, IconButton, IconButtonSize};
use crate::theme;

impl ProjectPane {
    /// The button beside a tag in the dialog.
    pub(super) fn delete_tag_button(id: u64, busy: bool, cx: &Context<Self>) -> IconButton {
        let label = t!("project.tag_delete").to_string();
        let name = SharedString::from(format!("tag-delete-{id}"));
        IconButton::new(name, Icon::Trash, label)
            .size(IconButtonSize::Small)
            .quiet()
            .danger(true)
            .disabled(busy)
            .key_stop()
            .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                pane.ask_delete_tag(id, cx);
                // On the button that keeps it: the next Enter is not to delete it.
                window.focus(&pane.menu_keys.first, cx);
            }))
    }

    fn ask_delete_tag(&mut self, id: u64, cx: &mut Context<Self>) {
        let (Some(project), Some(dialog)) = (&self.project, &mut self.tag_dialog) else {
            return;
        };
        dialog.page = TagPage::Delete(id, None);
        cx.notify();
        // That looks at every cell of the project.
        let state = project.state.clone();
        let lists: Vec<Checklist> = self.lists.iter().map(|(_, list)| list.clone()).collect();
        cx.spawn(async move |this, cx| {
            let uses = cx
                .background_spawn(async move {
                    let lists: Vec<&Checklist> = lists.iter().collect();
                    arke_project::tag_uses(&state, &lists, id)
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                let dialog = pane.tag_dialog.as_mut();
                if let Some(TagPage::Delete(asked, held)) = dialog.map(|dialog| &mut dialog.page)
                    && *asked == id
                {
                    *held = Some(uses);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Asks whether the tag is to go, with where it is used.
    pub(super) fn render_delete_tag(
        &self,
        id: u64,
        uses: Option<TagUses>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.project.as_ref()?.state;
        let tag = state.tags.iter().find(|tag| tag.id == id)?;
        let adding = self.tag_dialog.as_ref().is_some_and(|dialog| dialog.adding);
        let busy = adding || uses.is_none();
        let uses = uses.unwrap_or_default();
        let line = |text: String| div().text_color(theme::text_muted()).child(text);
        let counts = [
            (uses.items, "project.tag_delete_items"),
            (uses.rules, "project.tag_delete_rules"),
            (uses.formulas, "project.tag_delete_formulas"),
        ];
        let counts = counts.into_iter().filter(|(count, _)| *count > 0);
        let asked = t!("project.tag_delete_ask", name = tag.name);
        let card = super::spoken::dialog(div().id("tag-delete-page"), asked.clone())
            .debug_selector(|| "tag-delete-page".to_owned())
            .occlude()
            .w(theme::scaled_px(420.))
            .max_w_full()
            .p(theme::s_16())
            .rounded(theme::r_8())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(asked.into_owned()),
            )
            .children(counts.map(|(count, key)| line(t!(key, count = count).to_string())))
            .child(line(t!("project.tag_delete_signed").to_string()))
            .child(
                div()
                    .flex()
                    .gap(theme::s_8())
                    .child(
                        Button::new("tag-delete-yes", t!("project.tag_delete").to_string())
                            .variant(ButtonVariant::Primary)
                            .disabled(busy)
                            .key_stop()
                            .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                                pane.delete_tag(id, window, cx);
                            })),
                    )
                    .child(
                        Button::new("tag-delete-no", t!("project.cancel").to_string())
                            .track_focus(&self.menu_keys.first)
                            .key_stop()
                            .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                                if let Some(dialog) = &mut pane.tag_dialog {
                                    dialog.page = TagPage::Form;
                                    cx.notify();
                                }
                            })),
                    ),
            );
        Some(tag_overlay(card))
    }

    fn delete_tag(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        if !self.cell_is_done(window, cx) {
            self.tag_dialog = None;
            return;
        }
        let Some(dialog) = self.tag_dialog.as_mut().filter(|dialog| !dialog.adding) else {
            return;
        };
        dialog.adding = true;
        // Another dialog may be open by the time it is gone.
        let field = dialog.name.entity_id();
        let who = actor(cx);
        // The open checklist is written too: what was typed there goes first.
        let unsaved = self.unsaved(cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (deleted, refused) = cx
                .background_spawn(async move {
                    Unsaved::save_first(unsaved, || {
                        arke_project::delete_project_tag(&root, id, &who)
                    })
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.keep_refused(refused, cx);
                let dialog = pane.tag_dialog.as_mut();
                if let Some(dialog) = dialog.filter(|dialog| dialog.name.entity_id() == field) {
                    dialog.adding = false;
                    dialog.page = TagPage::Form;
                    if deleted.is_ok() {
                        dialog.selected.remove(&id);
                        dialog.touched.remove(&id);
                    }
                }
                match deleted {
                    Ok(state) => {
                        if let Some(project) = &mut pane.project {
                            project.state = state;
                        }
                    }
                    Err(error) => pane.error = Some(error_text(&error)),
                }
                // Also if not all could be written: some of it was.
                pane.reload_and_check(window, cx);
            });
        })
        .detach();
    }
}

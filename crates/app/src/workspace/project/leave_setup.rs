// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Leaving the setup of a project. With changes that are not saved, it is asked first.

use gpui::{AnyElement, App, ClickEvent, Context, Entity, Subscription, div, prelude::*};

use super::setup_edits::SetupEdits;
use super::{ProjectPane, spoken};
use crate::components::{Button, ButtonVariant};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

impl ProjectPane {
    /// What is on the page of the setup, each part as it was and as it is now.
    pub(super) fn setup_edits(&self, cx: &App) -> SetupEdits {
        SetupEdits {
            policies: [self.setup_was.clone(), self.setup.clone()],
            details: self.read_setup_details(cx),
            numbers: self.setup_numbers,
            rules: self
                .collected_sign_rules(cx)
                .map(|rules| [self.sign_was.clone(), rules]),
        }
    }

    /// Closes the setup, or asks first if changes may be lost. Not for a new project, which begins
    /// with what is there, and not where this person could not save them.
    pub(in crate::workspace) fn leave_settings(&mut self, cx: &mut Context<Self>) {
        if !self.ask_before_leaving(cx) {
            self.close_settings(cx);
        }
    }

    /// Asks about changes of the setup that would be lost now, and says whether there are any.
    pub(in crate::workspace) fn ask_before_leaving(&mut self, cx: &mut Context<Self>) -> bool {
        let can_lose = self.setup_open
            && !self.setup_needed
            && self.is_admin(cx)
            && self.archived().is_none()
            && self.setup_edits(cx).any();
        if can_lose {
            self.sign_pick = None;
            self.leaving = true;
            cx.notify();
        }
        can_lose
    }

    /// Whether Escape is for the setup itself, and not for what is open over it.
    pub(super) fn escape_leaves_setup(&self) -> bool {
        self.setup_open
            && !self.setup_needed
            && !self.leaving
            && self.other_numbers.is_empty()
            && !self.confirm_archive
            && self.library_box.is_none()
            && self.sign_pick.is_none()
            && !self.menu_open()
    }

    /// Escape in `field` is for the setup too: the field takes the key and only tells of it.
    pub(super) fn leave_from(field: &Entity<TextInput>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(field, |pane, _, event, cx| {
            if matches!(event, InputEvent::Cancel) && pane.escape_leaves_setup() {
                pane.leave_settings(cx);
            }
        })
    }

    pub(super) fn render_leaving(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.leaving {
            return None;
        }
        let asked = t!("project.setup_unsaved").to_string();
        let yes = Button::new("setup-leave-yes", t!("project.setup_leave").to_string())
            .key_stop()
            .variant(ButtonVariant::Primary)
            .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                pane.menu_keys.answered();
                pane.leaving = false;
                pane.close_settings(cx);
            }));
        let no = Button::new("setup-leave-no", t!("project.cancel").to_string())
            .key_stop()
            .track_focus(&self.menu_keys.first)
            .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                pane.leaving = false;
                cx.notify();
            }));
        let card = spoken::dialog(div().id("setup-leave-card"), asked.clone())
            .debug_selector(|| "setup-leave-card".to_owned())
            .track_focus(&self.menu_keys.card)
            .occlude()
            .w(theme::scaled_px(360.))
            .max_w_full()
            .p(theme::s_16())
            .rounded(theme::r_8())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(asked)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s_8())
                    .child(yes)
                    .child(no),
            );
        let over = div().id("setup-leave").absolute().inset_0();
        let over = over.flex().items_center().justify_center().child(card);
        Some(over.into_any_element())
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The card's own emoji and own color, as the tag editor has them: a button for each opens a page
//! in place of the card's contents, with every emoji or with the color field and its code. Taking
//! one, or Escape, goes back to the card.

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyDownEvent, Role,
    ScrollHandle, Subscription, Window, div, prelude::*,
};
use rust_i18n::t;

use super::WorkspaceCard;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::explorer::{gallery_emojis, rgb_of};
use crate::keynav::KeyStop as _;
use crate::settings::Accent;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::{ColorChange, Spectrum};
use crate::workspace_icon::WorkspaceIcon;
use arke_core::tags::TagColor;

/// How many emojis are side by side.
const COLUMNS: usize = 7;

/// What is drawn in the card instead of its own contents.
pub(super) enum Page {
    Emojis {
        /// The one the arrow keys are at.
        at: usize,
        scroll: ScrollHandle,
        focus: FocusHandle,
    },
    Color {
        spectrum: Spectrum,
        hex: Entity<TextInput>,
        _input: Subscription,
    },
}

impl WorkspaceCard {
    fn open_emojis(&mut self, cx: &mut Context<Self>) {
        let at = match &self.look.0 {
            Some(WorkspaceIcon::Emoji(now)) => gallery_emojis().position(|emoji| emoji == now),
            _ => None,
        }
        .unwrap_or(0);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(at / COLUMNS);
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        self.focus_next = Some(focus.clone());
        self.page = Some(Page::Emojis { at, scroll, focus });
        cx.notify();
    }

    fn open_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rgb = rgb_of(self.look.1);
        let hex = cx.new(|cx| {
            let mut input = TextInput::new("#RRGGBB", cx).key_stop();
            input.set_text(Accent::hex(rgb), cx);
            input.select_all_text(cx);
            input
        });
        let input = cx.subscribe_in(&hex, window, |this, hex, event, _, cx| match event {
            InputEvent::Confirm => this.take_color(cx),
            InputEvent::Cancel => this.leave_page(cx),
            InputEvent::Changed => {
                if let Some(Page::Color { spectrum, .. }) = &mut this.page
                    && let Some(rgb) = Accent::parse_hex(hex.read(cx).text())
                {
                    spectrum.adopt(rgb);
                }
                cx.notify();
            }
        });
        self.focus_next = Some(hex.focus_handle(cx));
        self.page = Some(Page::Color {
            spectrum: Spectrum::new(rgb),
            hex,
            _input: input,
        });
        cx.notify();
    }

    /// Back to the card, as it is.
    pub(super) fn leave_page(&mut self, cx: &mut Context<Self>) {
        self.page = None;
        self.focus_next = Some(self.name.read(cx).focus_handle(cx));
        cx.notify();
    }

    fn take_emoji(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(emoji) = gallery_emojis().nth(at) {
            self.look.0 = Some(WorkspaceIcon::Emoji(emoji.to_owned()));
        }
        self.leave_page(cx);
    }

    fn take_color(&mut self, cx: &mut Context<Self>) {
        let Some(Page::Color { hex, .. }) = &self.page else {
            return;
        };
        if let Some(rgb) = Accent::parse_hex(hex.read(cx).text()) {
            self.look.1 = TagColor::Custom(rgb);
            self.leave_page(cx);
        }
    }

    fn color_changed(&mut self, change: ColorChange, cx: &mut Context<Self>) {
        if let Some(Page::Color { spectrum, hex, .. }) = &mut self.page {
            let rgb = spectrum.apply(change);
            hex.update(cx, |input, cx| input.set_text(Accent::hex(rgb), cx));
            cx.notify();
        }
    }

    /// The two buttons, under the icons. A picture has its own colors.
    pub(super) fn render_own_buttons(picture: bool, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap(theme::s_4())
            .child(
                Button::new("workspace-card-emoji", t!("tag_editor.more").into_owned())
                    .variant(ButtonVariant::Subtle)
                    .size(ButtonSize::Small)
                    .key_stop()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_emojis(cx))),
            )
            .child(
                Button::new(
                    "workspace-card-color",
                    t!("settings.selection_picker").into_owned(),
                )
                .icon(Icon::Accent)
                .variant(ButtonVariant::Subtle)
                .size(ButtonSize::Small)
                .key_stop()
                .disabled(picture)
                .on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.open_color(window, cx)),
                ),
            )
            .into_any_element()
    }

    fn emoji_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(Page::Emojis { at, scroll, .. }) = &mut self.page else {
            return;
        };
        if event.keystroke.modifiers.modified() {
            return;
        }
        let last = gallery_emojis().count().saturating_sub(1);
        let to = match event.keystroke.key.as_str() {
            "enter" | "space" => {
                let at = *at;
                cx.stop_propagation();
                self.take_emoji(at, cx);
                return;
            }
            "left" => at.saturating_sub(1),
            "right" => (*at + 1).min(last),
            "up" => at.checked_sub(COLUMNS).unwrap_or(*at),
            "down" => (*at + COLUMNS).min(last),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        cx.stop_propagation();
        *at = to;
        scroll.scroll_to_item(to / COLUMNS);
        cx.notify();
    }

    fn render_emojis(
        at: usize,
        scroll: &ScrollHandle,
        focus: &FocusHandle,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let held = focus.is_focused(window);
        let emojis: Vec<&'static str> = gallery_emojis().collect();
        let rows = emojis.chunks(COLUMNS).enumerate().map(|(row, emojis)| {
            let cells = emojis.iter().enumerate().map(|(column, &emoji)| {
                let ix = row * COLUMNS + column;
                let picked = ix == at;
                div()
                    .id(("workspace-emoji", ix))
                    .debug_selector(move || format!("workspace-emoji-{ix}"))
                    .a11y(Role::RadioButton, emoji)
                    .aria_toggled(crate::a11y::toggled(picked))
                    .when(
                        held && picked,
                        gpui::StatefulInteractiveElement::aria_active_descendant,
                    )
                    .flex_1()
                    .h(theme::h_ctl())
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::r_8())
                    .cursor_pointer()
                    .text_size(theme::scaled_px(17.))
                    .when(picked, |d| d.bg(theme::wash_strong()))
                    .hover(|d| d.bg(theme::wash()))
                    .child(emoji)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.take_emoji(ix, cx);
                    }))
            });
            let missing = COLUMNS - emojis.len();
            div()
                .flex_none()
                .flex()
                .children(cells)
                .children((0..missing).map(|_| div().flex_1()))
        });
        div()
            .id("workspace-emojis")
            .debug_selector(|| "workspace-emojis".to_owned())
            .a11y(Role::RadioGroup, t!("tag_editor.emoji"))
            .track_focus(focus)
            .key_stop_plain()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.emoji_key(event, cx);
            }))
            .track_scroll(scroll)
            .max_h(theme::scaled_px(284.))
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }

    /// The icon and the name, at the top of the card.
    pub(super) fn render_name(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(self.render_icon(cx))
            .child(
                crate::components::field(&self.name, window, cx)
                    .debug_selector(|| "workspace-card-name".to_owned())
                    .flex_1()
                    .min_w_0(),
            )
    }

    /// The page that is open, with its buttons.
    pub(super) fn render_page(page: &Page, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (title, shown, done) = match page {
            Page::Emojis { at, scroll, focus } => (
                t!("tag_editor.emoji"),
                Self::render_emojis(*at, scroll, focus, window, cx),
                None,
            ),
            Page::Color { spectrum, hex, .. } => (
                t!("settings.selection_picker"),
                spectrum
                    .controls(hex, "workspace-color-code", window, cx, Self::color_changed)
                    .into_any_element(),
                Some(Accent::parse_hex(hex.read(cx).text()).is_some()),
            ),
        };
        div()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(
                theme::type_caption(div())
                    .flex_none()
                    .text_color(theme::text_muted())
                    .child(title.into_owned()),
            )
            .child(shown)
            .child(
                div()
                    .key_context(crate::components::dialog::BUTTONS_CONTEXT)
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(theme::s_6())
                    .child(
                        Button::new("workspace-page-back", t!("confirm.cancel").into_owned())
                            .variant(ButtonVariant::Quiet)
                            .size(ButtonSize::Regular)
                            .key_stop()
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.leave_page(cx)),
                            ),
                    )
                    .when_some(done, |d, fits| {
                        d.child(
                            Button::new(
                                "workspace-page-done",
                                t!("settings.selection_done").into_owned(),
                            )
                            .variant(ButtonVariant::Primary)
                            .size(ButtonSize::Regular)
                            .key_stop()
                            .disabled(!fits)
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.take_color(cx)),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }
}

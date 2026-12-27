// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The tag catalogue is edited one tag at a time. Picking a different tag only changes the
//! draft; Save and the confirmed Delete are the only writes to the shared store.

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyBinding, KeyDownEvent,
    MouseDownEvent, Role, ScrollHandle, Subscription, Window, actions, anchored, deferred, div,
    point, prelude::*, px,
};
use rust_i18n::t;

use super::Explorer;
use crate::a11y::A11yExt as _;
use crate::components::{Button, ButtonVariant, Dialog, DialogButtons, DialogWidth, error_line};
use crate::keynav::KeyStop as _;
use crate::net_dialog::{field, label};
use crate::settings::Accent;
use crate::slide_tags::{self as tags, Tag};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::{ColorChange, Spectrum};

actions!(explorer, [CancelTagEditor]);

const CONTEXT: &str = "TagEditor";
const EMOJIS: [&str; 12] = [
    "🏷️", "⭐", "📌", "❤️", "✅", "⏳", "🔥", "💡", "💼", "🏠", "📚", "🎨",
];

// Keep multi-codepoint icons together and only parse the full list when the gallery is open.
fn gallery_emojis() -> impl Iterator<Item = &'static str> {
    EMOJIS
        .into_iter()
        .chain(include_str!("tag_editor/emojis.txt").split_whitespace())
}

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CancelTagEditor, Some(CONTEXT))]);
}

#[derive(Clone, Copy)]
enum Group {
    Tags,
    Emoji,
    Color,
    Gallery,
}

enum Page {
    Form,
    Delete,
    Gallery(ScrollHandle),
    Color {
        spectrum: Spectrum,
        hex: Entity<TextInput>,
        _input: Subscription,
    },
}

pub(super) struct Editor {
    tags: Vec<Tag>,
    // Each radio group has one Tab stop. In the first group, zero means a new tag.
    selected: [usize; 4],
    groups: [FocusHandle; 4],
    extra_emoji: Option<String>,
    extra_color: Option<u32>,
    scroll: ScrollHandle,
    name: Entity<TextInput>,
    scope: FocusHandle,
    cancel: FocusHandle,
    invalid: bool,
    page: Page,
    _input: Subscription,
}

impl Explorer {
    pub(crate) fn edit_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_dialog.is_open() {
            return;
        }
        let name = cx.new(|cx| TextInput::new("", cx).key_stop());
        let input = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::Confirm => this.save_tag(window, cx),
            InputEvent::Cancel => this.cancel_tag_editor(window, cx),
            InputEvent::Changed => {
                if let Some(editor) = &mut this.confirm_dialog.tag_editor
                    && std::mem::take(&mut editor.invalid)
                {
                    cx.notify();
                }
            }
        });
        window.focus(&name.focus_handle(cx), cx);
        self.confirm_dialog.tag_editor = Some(Box::new(Editor {
            tags: tags::all(cx),
            selected: [0; 4],
            groups: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            extra_emoji: None,
            extra_color: None,
            scroll: ScrollHandle::new(),
            name,
            scope: cx.focus_handle(),
            cancel: cx.focus_handle().tab_stop(true),
            invalid: false,
            page: Page::Form,
            _input: input,
        }));
        cx.notify();
    }

    fn close_tag_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_dialog.tag_editor = None;
        window.focus(&self.list_focus, cx);
        cx.notify();
    }

    fn cancel_tag_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.confirm_dialog.tag_editor
            && !matches!(editor.page, Page::Form)
        {
            editor.back(window, cx);
        } else {
            self.close_tag_editor(window, cx);
        }
    }

    fn open_tag_gallery(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.confirm_dialog.tag_editor {
            let selected = editor.emoji();
            let index = gallery_emojis().position(|e| e == selected).unwrap_or(0);
            editor.selected[Group::Gallery as usize] = index;
            let scroll = ScrollHandle::new();
            scroll.scroll_to_item(index);
            editor.page = Page::Gallery(scroll);
            window.focus(&editor.groups[Group::Gallery as usize], cx);
            cx.notify();
        }
    }

    fn open_tag_color(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.confirm_dialog.tag_editor else {
            return;
        };
        let rgb = editor.color();
        let hex = cx.new(|cx| {
            let mut input = TextInput::new("#RRGGBB", cx).key_stop();
            input.set_text(Accent::hex(rgb), cx);
            input.select_all_text(cx);
            input
        });
        let input = cx.subscribe_in(&hex, window, |this, hex, event, window, cx| match event {
            InputEvent::Confirm => this.accept_tag_choice(window, cx),
            InputEvent::Cancel => this.cancel_tag_editor(window, cx),
            InputEvent::Changed => {
                if let Some(editor) = &mut this.confirm_dialog.tag_editor
                    && let Page::Color { spectrum, .. } = &mut editor.page
                    && let Some(rgb) = Accent::parse_hex(hex.read(cx).text())
                {
                    spectrum.adopt(rgb);
                }
                cx.notify();
            }
        });
        window.focus(&hex.focus_handle(cx), cx);
        editor.page = Page::Color {
            spectrum: Spectrum::new(rgb),
            hex,
            _input: input,
        };
        cx.notify();
    }

    fn tag_color_changed(&mut self, change: ColorChange, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.confirm_dialog.tag_editor
            && let Page::Color { spectrum, hex, .. } = &mut editor.page
        {
            let rgb = spectrum.apply(change);
            hex.update(cx, |input, cx| input.set_text(Accent::hex(rgb), cx));
            cx.notify();
        }
    }

    fn accept_tag_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.confirm_dialog.tag_editor else {
            return;
        };
        match &editor.page {
            Page::Color { hex, .. } => {
                let Some(rgb) = Accent::parse_hex(hex.read(cx).text()) else {
                    return;
                };
                editor.choose_color(rgb);
            }
            Page::Gallery(_) => {
                if let Some(emoji) = gallery_emojis().nth(editor.selected[Group::Gallery as usize])
                {
                    editor.choose_emoji(emoji);
                }
            }
            _ => return,
        }
        editor.back(window, cx);
    }

    fn save_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.confirm_dialog.tag_editor else {
            return;
        };
        let id = editor.tag().map(|tag| tag.id);
        let name = editor.name.read(cx).text().to_owned();
        if tags::save(id, &name, editor.emoji(), editor.color(), cx).is_some() {
            self.close_tag_editor(window, cx);
        } else {
            editor.invalid = true;
            window.focus(&editor.name.focus_handle(cx), cx);
            cx.notify();
        }
    }

    fn ask_delete_tag(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.confirm_dialog.tag_editor {
            editor.page = Page::Delete;
            window.focus(&editor.cancel, cx);
            cx.notify();
        }
    }
}

impl Editor {
    fn back(&mut self, window: &mut Window, cx: &mut Context<Explorer>) {
        let focus = match self.page {
            Page::Color { .. } => self.groups[Group::Color as usize].clone(),
            Page::Gallery(_) => self.groups[Group::Emoji as usize].clone(),
            _ => self.name.focus_handle(cx),
        };
        self.page = Page::Form;
        window.focus(&focus, cx);
        cx.notify();
    }

    fn tag(&self) -> Option<&Tag> {
        self.tags
            .get(self.selected[Group::Tags as usize].checked_sub(1)?)
    }

    // A saved tag can predate this palette. Keep its original choices available when renaming.
    fn emojis(&self) -> impl Iterator<Item = &str> {
        EMOJIS.into_iter().chain(self.extra_emoji.as_deref())
    }

    fn colors(&self) -> impl Iterator<Item = u32> {
        theme::ACCENT_PRESETS
            .map(|(_, rgb)| rgb)
            .into_iter()
            .chain(self.extra_color)
    }

    fn choose_emoji(&mut self, emoji: &str) {
        let preset = EMOJIS.iter().position(|&e| e == emoji);
        self.extra_emoji = preset.is_none().then(|| emoji.to_owned());
        self.selected[Group::Emoji as usize] = preset.unwrap_or(EMOJIS.len());
    }

    fn choose_color(&mut self, rgb: u32) {
        let preset = theme::ACCENT_PRESETS.iter().position(|&(_, c)| c == rgb);
        self.extra_color = preset.is_none().then_some(rgb);
        self.selected[Group::Color as usize] = preset.unwrap_or(theme::ACCENT_PRESETS.len());
    }

    fn emoji(&self) -> &str {
        self.emojis()
            .nth(self.selected[Group::Emoji as usize])
            .unwrap_or(EMOJIS[0])
    }

    fn color(&self) -> u32 {
        self.colors()
            .nth(self.selected[Group::Color as usize])
            .unwrap_or(theme::ACCENT_PRESETS[0].1)
    }

    fn pick(&mut self, group: Group, index: usize, cx: &mut Context<Explorer>) {
        if self.selected[group as usize] == index {
            return;
        }
        self.selected[group as usize] = index;
        if let Group::Tags = group {
            self.scroll.scroll_to_item(index);
            let tag = self.tag().cloned();
            self.choose_emoji(tag.as_ref().map_or(EMOJIS[0], |t| t.emoji.as_str()));
            self.choose_color(tag.as_ref().map_or(theme::ACCENT_PRESETS[0].1, |t| t.color));
            let name = tag.map_or_else(String::new, |t| t.name);
            self.invalid = false;
            self.name.update(cx, |input, cx| {
                input.set_text(name, cx);
                input.select_all_text(cx);
            });
        } else if let Page::Gallery(scroll) = &self.page {
            scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    #[expect(clippy::too_many_lines, reason = "tag editor option groups")]
    fn choices(
        &self,
        group: Group,
        title: String,
        items: impl Iterator<Item = (String, AnyElement)>,
        window: &Window,
        cx: &mut Context<Explorer>,
    ) -> gpui::Div {
        let (id, tags) = match group {
            Group::Tags => ("tag-list", true),
            Group::Emoji => ("tag-emoji", false),
            Group::Color => ("tag-color", false),
            Group::Gallery => ("tag-gallery", false),
        };
        let gallery = matches!(group, Group::Gallery);
        let focus = &self.groups[group as usize];
        let selected = self.selected[group as usize];
        let held = focus.is_focused(window);
        let items: Vec<_> = items
            .enumerate()
            .map(|(index, (text, item))| {
                let picked = index == selected;
                div()
                    .id((id, index))
                    .a11y(Role::RadioButton, text.clone())
                    .aria_toggled(crate::a11y::toggled(picked))
                    .when(
                        held && picked,
                        gpui::StatefulInteractiveElement::aria_active_descendant,
                    )
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(theme::h_ctl())
                    .when(tags, |d| d.px(theme::s_8()).max_w_full())
                    .when(!tags, |d| d.w(theme::h_ctl()))
                    .rounded(theme::r_8())
                    .border_2()
                    .border_color(if picked {
                        theme::signal()
                    } else {
                        theme::clear()
                    })
                    .when(picked, |d| d.bg(theme::wash_strong()))
                    .hover(|d| d.bg(theme::wash()))
                    .cursor_pointer()
                    .when(!gallery, |d| d.tooltip(crate::workspace::tooltip(text)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(editor) = &mut this.confirm_dialog.tag_editor {
                            editor.pick(group, index, cx);
                            if gallery {
                                this.accept_tag_choice(window, cx);
                                return;
                            }
                            let focus = if tags {
                                editor.name.focus_handle(cx)
                            } else {
                                editor.groups[group as usize].clone()
                            };
                            window.focus(&focus, cx);
                        }
                    }))
                    .child(item)
            })
            .collect();
        let count = items.len();
        // Match the wrapping layout when the window is narrower than a full form.
        let width = theme::dialog_w_wide().min(window.viewport_size().width - theme::s_16() * 2.)
            - theme::dialog_pad() * 2.;
        let columns = ((width + theme::s_4()) / (theme::h_ctl() + theme::s_4()))
            .floor()
            .max(1.) as usize;
        let row = div()
            .id(id)
            .a11y(Role::RadioGroup, title.clone())
            .track_focus(focus)
            .key_stop()
            .rounded(theme::r_8())
            .flex()
            .flex_wrap()
            .gap(theme::s_4())
            .when_some(
                if let Page::Gallery(scroll) = &self.page {
                    Some(scroll)
                } else {
                    None
                },
                |d, scroll| {
                    d.track_scroll(scroll)
                        .max_h(theme::scaled_px(284.))
                        .overflow_y_scroll()
                },
            )
            .when(tags, |d| {
                d.track_scroll(&self.scroll)
                    .max_h(theme::scaled_px(76.))
                    .overflow_y_scroll()
            })
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "enter" | "space" if gallery => {
                        cx.stop_propagation();
                        this.accept_tag_choice(window, cx);
                        return;
                    }
                    "up" if gallery => selected.saturating_sub(columns),
                    "down" if gallery => (selected + columns).min(count - 1),
                    "left" | "up" => (selected + count - 1) % count,
                    "right" | "down" => (selected + 1) % count,
                    "home" => 0,
                    "end" => count - 1,
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(editor) = &mut this.confirm_dialog.tag_editor {
                    editor.pick(group, next, cx);
                }
            }))
            .children(items);
        div()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .when(!tags && !gallery, |d| {
                let button = if matches!(group, Group::Emoji) {
                    Button::new("tag-more", t!("tag_editor.more").into_owned())
                        .on_click(cx.listener(Explorer::open_tag_gallery))
                } else {
                    Button::new("tag-custom", t!("settings.selection_picker").into_owned())
                        .icon(crate::assets::Icon::Accent)
                        .on_click(cx.listener(Explorer::open_tag_color))
                };
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            theme::type_caption(div())
                                .text_color(theme::text_muted())
                                .child(title),
                        )
                        .child(button.variant(ButtonVariant::Subtle).key_stop()),
                )
            })
            .child(row)
    }

    fn form(&self, dialog: Dialog, window: &Window, cx: &mut Context<Explorer>) -> Dialog {
        let new = t!("tag_editor.new").into_owned();
        let tags = std::iter::once((new.clone(), div().child(new).into_any_element())).chain(
            self.tags.iter().map(|tag| {
                let text = format!("{} {}", tag.emoji, tag.name);
                let item = div()
                    .min_w_0()
                    .truncate()
                    .text_color(tags::color(tag.color))
                    .child(text.clone());
                (text, item.into_any_element())
            }),
        );
        let emojis = self.emojis().map(|emoji| {
            (
                emoji.to_owned(),
                div()
                    .text_size(theme::fs_15())
                    .child(emoji.to_owned())
                    .into_any_element(),
            )
        });
        let colors = self.colors().enumerate().map(|(i, rgb)| {
            let text = theme::ACCENT_PRESETS.get(i).map_or_else(
                || crate::settings::Accent::hex(rgb),
                |(name, _)| {
                    let key = format!("accent.{name}");
                    t!(key.as_str()).into_owned()
                },
            );
            let dot = div()
                .size(theme::s_20())
                .rounded(theme::R_FULL)
                .border_1()
                .border_color(theme::line_strong())
                .bg(theme::rgb_color(rgb));
            (text, dot.into_any_element())
        });
        let buttons = DialogButtons::new(
            self.cancel_button(cx),
            Button::new("tag-save", t!("workspaces.save").into_owned()).on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.save_tag(window, cx)),
            ),
        )
        .when(self.tag().is_some(), |buttons| {
            buttons.child(
                Button::new("tag-delete", t!("menu.delete").into_owned())
                    .variant(ButtonVariant::DangerOutline)
                    .key_stop()
                    .on_click(cx.listener(Explorer::ask_delete_tag)),
            )
        });
        dialog
            .width(DialogWidth::Form)
            .when(!self.tags.is_empty(), |d| {
                d.child(self.choices(
                    Group::Tags,
                    t!("tag_editor.title").into_owned(),
                    tags,
                    window,
                    cx,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .child(label(t!("col.name").into_owned()))
                    .child(field(&self.name, window, cx))
                    .when(crate::a11y::active(), |d| {
                        d.child(crate::a11y::end_label_scope())
                    })
                    .when(self.invalid, |d| {
                        let error = t!("tag_editor.invalid").into_owned();
                        d.child(
                            error_line(error.clone())
                                .id("tag-error")
                                .a11y_live(Role::Alert, error),
                        )
                    }),
            )
            .child(self.choices(
                Group::Emoji,
                t!("tag_editor.emoji").into_owned(),
                emojis,
                window,
                cx,
            ))
            .child(self.choices(
                Group::Color,
                t!("tag_editor.color").into_owned(),
                colors,
                window,
                cx,
            ))
            .buttons(buttons)
    }

    fn cancel_button(&self, cx: &mut Context<Explorer>) -> Button {
        Button::new("tag-cancel", t!("confirm.cancel").into_owned())
            .track_focus(&self.cancel)
            .on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.cancel_tag_editor(window, cx)),
            )
    }

    pub(super) fn render(&self, window: &Window, cx: &mut Context<Explorer>) -> AnyElement {
        let title = match self.page {
            Page::Gallery(_) => t!("tag_editor.emoji"),
            Page::Color { .. } => t!("settings.selection_picker"),
            _ => t!("tag_editor.title"),
        };
        let dialog = Dialog::new("tag-editor", title.into_owned())
            .viewport(window.viewport_size())
            .key_context(CONTEXT)
            .focus_scope(&self.scope)
            .on_action(cx.listener(|this, _: &CancelTagEditor, window, cx| {
                this.cancel_tag_editor(window, cx);
            }))
            .on_dismiss(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.cancel_tag_editor(window, cx);
            }));
        let dialog = if matches!(self.page, Page::Gallery(_) | Page::Color { .. }) {
            let mut done = Button::new(
                "tag-picker-done",
                t!("settings.selection_done").into_owned(),
            )
            .on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.accept_tag_choice(window, cx)),
            );
            let dialog = if let Page::Color { spectrum, hex, .. } = &self.page {
                done = done.disabled(Accent::parse_hex(hex.read(cx).text()).is_none());
                dialog.w(Spectrum::dialog_width()).child(spectrum.controls(
                    hex,
                    "tag-color-code",
                    window,
                    cx,
                    Explorer::tag_color_changed,
                ))
            } else {
                let items = gallery_emojis().map(|emoji| {
                    (
                        emoji.to_owned(),
                        div()
                            .text_size(theme::scaled_px(19.))
                            .child(emoji)
                            .into_any_element(),
                    )
                });
                dialog.width(DialogWidth::Form).child(self.choices(
                    Group::Gallery,
                    t!("tag_editor.emoji").into_owned(),
                    items,
                    window,
                    cx,
                ))
            };
            dialog.buttons(DialogButtons::new(self.cancel_button(cx), done))
        } else if let Some(tag) = self.tag().filter(|_| matches!(self.page, Page::Delete)) {
            let id = tag.id;
            dialog
                .alert(true)
                .message(t!("tag_editor.delete", name = tag.name).into_owned())
                .buttons(
                    DialogButtons::new(
                        self.cancel_button(cx),
                        Button::new("tag-confirm-delete", t!("menu.delete").into_owned()).on_click(
                            cx.listener(move |this, _: &ClickEvent, window, cx| {
                                tags::delete(id, cx);
                                this.close_tag_editor(window, cx);
                            }),
                        ),
                    )
                    .danger(true)
                    .default_cancel(true),
                )
        } else {
            self.form(dialog, window, cx)
        };
        deferred(anchored().position(point(px(0.), px(0.))).child(dialog))
            .with_priority(2)
            .into_any_element()
    }
}

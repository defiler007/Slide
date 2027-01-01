// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The tag catalogue is edited one tag at a time. Picking a different tag only changes the
//! draft; Save and the confirmed Delete are the only writes to the shared store.

use arke_core::tags::{Tag, TagColor, TagId, clean_name};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyBinding, KeyDownEvent,
    MouseDownEvent, Role, ScrollHandle, Subscription, Window, actions, anchored, deferred, div,
    point, prelude::*, px,
};

use super::Explorer;
use super::view::tag_marks::tag_look;
use crate::a11y::A11yExt as _;
use crate::components::{Button, ButtonVariant, Dialog, DialogButtons, DialogWidth, error_line};
use crate::keynav::KeyStop as _;
use crate::net_dialog::{field, label};
use crate::settings::Accent;
use crate::slide_tags;
use crate::tags::TagStore;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::{ColorChange, Spectrum};

actions!(explorer, [CancelTagEditor]);

const CONTEXT: &str = "TagEditor";
const EMOJIS: [&str; 12] = [
    "🏷️", "⭐", "📌", "❤️", "✅", "⏳", "🔥", "💡", "💼", "🏠", "📚", "🎨",
];

/// In the group of emojis, after [`EMOJIS`]: none, for a bookmark in the tag's color.
const NO_EMOJI: usize = EMOJIS.len();

/// One of the emojis to pick from, and what it is called; none is a bookmark in `color`.
fn emoji_choice(emoji: &str, color: TagColor) -> (String, AnyElement) {
    if emoji.is_empty() {
        let bookmark = tag_look("", color, theme::scaled_px(10.));
        return (
            t!("tag_editor.no_emoji").into_owned(),
            bookmark.into_any_element(),
        );
    }
    let drawn = div().text_size(theme::fs_15()).child(emoji.to_owned());
    (emoji.to_owned(), drawn.into_any_element())
}

/// A tag's color as the picker has it.
pub(crate) fn rgb_of(color: TagColor) -> u32 {
    match color {
        TagColor::Custom(rgb) => rgb,
        of_the_set => {
            let shown = theme::tag(of_the_set);
            let part = |part: f32| (part * 255.).round() as u32;
            (part(shown.r) << 16) | (part(shown.g) << 8) | part(shown.b)
        }
    }
}

// Keep multi-codepoint icons together and only parse the full list when the gallery is open.
pub(crate) fn gallery_emojis() -> impl Iterator<Item = &'static str> {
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
    /// Asks before deleting the tag, which so many items have.
    Delete(usize),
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
    /// What is wrong with the name.
    invalid: Option<String>,
    page: Page,
    _input: Subscription,
}

impl Explorer {
    pub(crate) fn edit_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_tags_at(None, window, cx);
    }

    /// The editor, on the tag `at`, or on a new one.
    pub(crate) fn edit_tags_at(
        &mut self,
        at: Option<TagId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.confirm_dialog.is_open() {
            return;
        }
        let name = cx.new(|cx| TextInput::new("", cx).key_stop());
        let input = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::Confirm => this.save_tag(window, cx),
            InputEvent::Cancel => this.cancel_tag_editor(window, cx),
            InputEvent::Changed => {
                if let Some(editor) = &mut this.confirm_dialog.tag_editor
                    && editor.invalid.take().is_some()
                {
                    cx.notify();
                }
            }
        });
        window.focus(&name.focus_handle(cx), cx);
        self.confirm_dialog.tag_editor = Some(Box::new(Editor {
            tags: crate::tags::tags(cx),
            selected: [0, NO_EMOJI, 0, 0],
            groups: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            extra_emoji: None,
            extra_color: None,
            scroll: ScrollHandle::new(),
            name,
            scope: cx.focus_handle(),
            cancel: cx.focus_handle().tab_stop(true),
            invalid: None,
            page: Page::Form,
            _input: input,
        }));
        if let Some(editor) = &mut self.confirm_dialog.tag_editor
            && let Some(ix) = editor.tags.iter().position(|tag| Some(tag.id) == at)
        {
            editor.pick(Group::Tags, ix + 1, cx);
        }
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
        let tag = editor.tag().cloned();
        let typed = editor.name.read(cx).text().trim().to_owned();
        let emoji = editor.emoji().to_owned();
        let rgb = editor.color();
        // One of the set, from another PC, stays as it is until another color is picked.
        let color = match &tag {
            Some(tag) if rgb_of(tag.color) == rgb => tag.color,
            _ => TagColor::Custom(rgb),
        };
        // A name that can't be kept as typed is refused, not changed behind the user's back.
        let fine = !typed.is_empty() && clean_name(&typed) == typed;
        let saved = fine
            && TagStore::global(cx).update(cx, |store, cx| {
                let id = if let Some(tag) = &tag {
                    Some(tag.id)
                } else if arke_core::tags::named(&crate::tags::tags(cx), &typed).is_some() {
                    None
                } else {
                    store.make_tag(&typed, Some(color), cx)
                };
                id.is_some_and(|id| store.change_tag(id, &typed, color, &emoji, cx))
            });
        if saved {
            self.close_tag_editor(window, cx);
        } else {
            let known = crate::tags::tags(cx);
            let taken = arke_core::tags::named(&known, &typed).is_some();
            editor.invalid = Some(if taken {
                t!("tag.taken", name = typed).into_owned()
            } else {
                let max = arke_core::tags::NAME_MAX;
                t!("tag_editor.invalid", max = max).into_owned()
            });
            window.focus(&editor.name.focus_handle(cx), cx);
            cx.notify();
        }
    }

    fn ask_delete_tag(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.confirm_dialog.tag_editor.as_ref();
        let on = editor
            .and_then(|editor| editor.tag())
            .map_or(0, |tag| self.tagged_anywhere(tag.id, cx));
        if let Some(editor) = &mut self.confirm_dialog.tag_editor {
            editor.page = Page::Delete(on);
            window.focus(&editor.cancel, cx);
            cx.notify();
        }
    }

    /// Deletes `tag`, off everything that has it; the notice offers it back.
    fn delete_tag(&mut self, tag: &Tag, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tag_editor(window, cx);
        let undo = TagStore::global(cx).update(cx, |store, cx| store.remove_tag(tag.id, cx));
        if let Some(undo) = undo {
            let text = t!("tag.deleted", name = tag.name).into_owned();
            self.tags_changed(text, undo, cx);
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
        let none = std::iter::once("");
        let extra = self.extra_emoji.as_deref();
        EMOJIS.into_iter().chain(none).chain(extra)
    }

    fn colors(&self) -> impl Iterator<Item = u32> {
        theme::ACCENT_PRESETS
            .map(|(_, rgb)| rgb)
            .into_iter()
            .chain(self.extra_color)
    }

    fn choose_emoji(&mut self, emoji: &str) {
        let preset = if emoji.is_empty() {
            Some(NO_EMOJI)
        } else {
            EMOJIS.iter().position(|&e| e == emoji)
        };
        self.extra_emoji = preset.is_none().then(|| emoji.to_owned());
        self.selected[Group::Emoji as usize] = preset.unwrap_or(NO_EMOJI + 1);
    }

    fn choose_color(&mut self, rgb: u32) {
        let preset = theme::ACCENT_PRESETS.iter().position(|&(_, c)| c == rgb);
        self.extra_color = preset.is_none().then_some(rgb);
        self.selected[Group::Color as usize] = preset.unwrap_or(theme::ACCENT_PRESETS.len());
    }

    fn emoji(&self) -> &str {
        self.emojis()
            .nth(self.selected[Group::Emoji as usize])
            .unwrap_or_default()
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
            self.choose_emoji(tag.as_ref().map_or("", |t| t.emoji.as_str()));
            self.choose_color(
                tag.as_ref()
                    .map_or(theme::ACCENT_PRESETS[0].1, |t| rgb_of(t.color)),
            );
            let name = tag.map_or_else(String::new, |t| t.name);
            self.invalid = None;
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
                            // Once more on the emoji that is chosen takes it away.
                            let again = editor.selected[group as usize] == index;
                            if again && matches!(group, Group::Emoji) {
                                editor.choose_emoji("");
                                cx.notify();
                            } else {
                                editor.pick(group, index, cx);
                            }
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
                let text = slide_tags::label(tag);
                let item = div()
                    .min_w_0()
                    .truncate()
                    .text_color(slide_tags::color(tag.color))
                    .child(text.clone());
                (text, item.into_any_element())
            }),
        );
        let bookmark = TagColor::Custom(self.color());
        let emojis = self.emojis().map(|emoji| emoji_choice(emoji, bookmark));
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
                    .children(self.invalid.clone().map(|error| {
                        error_line(error.clone())
                            .id("tag-error")
                            .a11y_live(Role::Alert, error)
                    })),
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
            .scrolls()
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
        } else if let (Some(tag), Page::Delete(on)) = (self.tag(), &self.page) {
            let tag = tag.clone();
            let delete = if *on == 0 {
                t!("menu.delete").into_owned()
            } else {
                tn!("tag.delete_on", *on).into_owned()
            };
            dialog
                .alert(true)
                .message(t!("tag_editor.delete", name = tag.name).into_owned())
                .buttons(
                    DialogButtons::new(
                        self.cancel_button(cx),
                        Button::new("tag-confirm-delete", delete).on_click(cx.listener(
                            move |this, _: &ClickEvent, window, cx| {
                                this.delete_tag(&tag, window, cx);
                            },
                        )),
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

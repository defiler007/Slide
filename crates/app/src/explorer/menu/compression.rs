// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Compression settings live only for this selection. Quick commands use the same encoders
//! and job queue without opening the form.

use std::{borrow::Cow, cell::Cell, path::PathBuf, rc::Rc};

use arke_core::archive::{Compression, Container, Method};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyBinding, KeyDownEvent,
    MouseDownEvent, Role, Subscription, Window, actions, anchored, deferred, div, point,
    prelude::*, px,
};
use rust_i18n::t;

use super::archive::zip_stem_for_targets;
use crate::a11y::A11yExt as _;
use crate::components::{Button, Checkbox, Dialog, DialogButtons, error_line};
use crate::explorer::{Explorer, packed::folder_on_disk};
use crate::keynav::KeyStop as _;
use crate::net_dialog::{field, label};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::tooltip;

actions!(explorer, [CancelCompression]);

const CONTEXT: &str = "CompressionOptions";
const FORMATS: [Container; 2] = [Container::SevenZip, Container::Zip];
const DICTIONARIES: [Option<u32>; 7] = [
    None,
    Some(1),
    Some(4),
    Some(8),
    Some(16),
    Some(32),
    Some(64),
];

pub(in crate::explorer) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CancelCompression, Some(CONTEXT))]);
}

pub(in crate::explorer) struct OptionsDialog {
    targets: Vec<(PathBuf, bool)>,
    folder: PathBuf,
    settings: Compression,
    cpus: usize,
    name: Entity<TextInput>,
    password: Entity<TextInput>,
    confirm: Entity<TextInput>,
    error: Option<String>,
    scope: FocusHandle,
    groups: [FocusHandle; 2],
    dragging: [Rc<Cell<bool>>; 3],
    _inputs: [Subscription; 3],
}

impl Explorer {
    pub(super) fn compression_dialog(
        &mut self,
        targets: Vec<(PathBuf, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() || self.confirm_dialog.is_open() {
            return;
        }
        let Some(folder) = self.current_path().map(PathBuf::from) else {
            return;
        };
        let name = cx.new(|cx| {
            let mut input = TextInput::new("", cx).key_stop();
            input.set_text(zip_stem_for_targets(Some(&folder), &targets), cx);
            input.select_all_text(cx);
            input
        });
        let [password, confirm] = std::array::from_fn(|_| {
            cx.new(|cx| {
                let mut input = TextInput::new("", cx).key_stop();
                input.set_masked(true, cx);
                input
            })
        });
        let inputs = [&name, &password, &confirm].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::Confirm => this.finish_compression(true, window, cx),
                InputEvent::Cancel => this.finish_compression(false, window, cx),
                InputEvent::Changed => {
                    if let Some(form) = &mut this.confirm_dialog.compression {
                        form.error = None;
                        cx.notify();
                    }
                }
            })
        });
        let settings = Compression::new(Container::SevenZip);
        window.focus(&name.focus_handle(cx), cx);
        self.confirm_dialog.compression = Some(Box::new(OptionsDialog {
            folder,
            targets,
            cpus: settings.threads,
            settings,
            name,
            password,
            confirm,
            scope: cx.focus_handle(),
            groups: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            dragging: Default::default(),
            error: None,
            _inputs: inputs,
        }));
        cx.notify();
    }

    fn finish_compression(&mut self, submit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut form) = self.confirm_dialog.compression.take() else {
            return;
        };
        cx.notify();
        // A navigation while this was open must never redirect the output.
        if submit && self.current_path() == Some(form.folder.as_path()) {
            let stem = form.name.read(cx).text().to_owned();
            let file = format!("{stem}.{}", form.settings.container.extension());
            let valid = arke_core::path::validate_file_name(&stem)
                .and_then(|()| arke_core::path::validate_file_name(&file));
            if let Err(error) = valid {
                form.error = Some(error.to_string());
                window.focus(&form.name.focus_handle(cx), cx);
                self.confirm_dialog.compression = Some(form);
                return;
            }
            if form.password.read(cx).text() != form.confirm.read(cx).text() {
                form.error = Some(t!("compression.mismatch").into_owned());
                window.focus(&form.confirm.focus_handle(cx), cx);
                self.confirm_dialog.compression = Some(form);
                return;
            }
            form.settings.password = form.password.read(cx).text().into();
            self.start_compress(&form.targets, Some(stem), form.settings, cx);
        }
        for field in [form.password, form.confirm] {
            field.update(cx, |input, cx| input.set_text("", cx));
        }
        window.focus(&self.list_focus, cx);
    }
}

#[derive(Clone, Copy)]
enum Group {
    Format,
    Method,
}

#[derive(Clone, Copy)]
enum Scale {
    Level,
    Threads,
    Dictionary,
}

fn method_option(method: Method) -> (String, Cow<'static, str>) {
    let (name, tip) = match method {
        Method::Auto => (t!("compression.auto"), t!("compression_tip.auto")),
        Method::Store => (t!("compression.store"), t!("compression_tip.store")),
        Method::Lzma => ("LZMA".into(), t!("compression_tip.lzma")),
        Method::Lzma2 => ("LZMA2".into(), t!("compression_tip.lzma2")),
        Method::Deflate => ("Deflate".into(), t!("compression_tip.deflate")),
        Method::Bzip2 => ("BZip2".into(), t!("compression_tip.bzip2")),
        Method::Xz => ("XZ".into(), t!("compression_tip.xz")),
        Method::Ppmd => ("PPMd".into(), t!("compression_tip.ppmd")),
        Method::Zstd => ("Zstandard (Zstd)".into(), t!("compression_tip.zstd")),
        Method::Lz4 => ("LZ4".into(), t!("compression_tip.lz4")),
    };
    (name.into_owned(), tip)
}

impl OptionsDialog {
    fn select(&mut self, group: Group, at: usize) {
        let s = &mut self.settings;
        match group {
            Group::Format if FORMATS[at] != s.container => {
                *s = Compression {
                    threads: s.threads,
                    ..Compression::new(FORMATS[at])
                };
            }
            Group::Method if s.container.methods()[at] != s.method => {
                s.method = s.container.methods()[at];
                s.level = if s.method == Method::Zstd { 3 } else { 6 };
            }
            _ => {}
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one row per compression setting group"
    )]
    fn choices(&self, group: Group, window: &Window, cx: &mut Context<Explorer>) -> gpui::Div {
        let s = &self.settings;
        let (id, title, options, at) = match group {
            Group::Format => (
                "compression-format",
                t!("compression.format"),
                vec![
                    (String::from("7z"), t!("compression_tip.seven")),
                    (String::from("ZIP"), t!("compression_tip.zip")),
                ],
                usize::from(s.container == Container::Zip),
            ),
            Group::Method => (
                "compression-method",
                t!("compression.method"),
                s.container
                    .methods()
                    .iter()
                    .copied()
                    .map(method_option)
                    .collect(),
                s.container
                    .methods()
                    .iter()
                    .position(|&m| m == s.method)
                    .unwrap_or(0),
            ),
        };
        let focus = &self.groups[group as usize];
        let held = focus.is_focused(window);
        let count = options.len();
        let row = div()
            .id(id)
            .a11y(Role::RadioGroup, title.clone().into_owned())
            .track_focus(focus)
            .key_stop()
            .rounded(theme::r_8())
            .flex()
            .flex_wrap()
            .gap(theme::s_4())
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let index = match event.keystroke.key.as_str() {
                    "left" | "up" => (at + count - 1) % count,
                    "right" | "down" => (at + 1) % count,
                    "home" => 0,
                    "end" => count - 1,
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(form) = &mut this.confirm_dialog.compression {
                    form.select(group, index);
                    cx.notify();
                }
            }))
            .children(options.into_iter().enumerate().map(|(index, (text, tip))| {
                let picked = at == index;
                div()
                    .id((id, index))
                    .debug_selector(move || format!("{id}-{index}"))
                    .a11y(Role::RadioButton, text.clone())
                    .aria_description(tip.clone())
                    .tooltip(tooltip(tip))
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
                    .px(theme::s_12())
                    .rounded(theme::r_8())
                    .bg(theme::wash())
                    .cursor_pointer()
                    .when(picked, |d| {
                        d.bg(theme::signal()).text_color(theme::on_signal())
                    })
                    .when(!picked, |d| d.hover(|d| d.bg(theme::wash_strong())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(form) = &mut this.confirm_dialog.compression {
                            form.select(group, index);
                            window.focus(&form.groups[group as usize], cx);
                            cx.notify();
                        }
                    }))
                    .child(text)
            }));
        div()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(
                theme::type_caption(div())
                    .text_color(theme::text_muted())
                    .child(title.into_owned()),
            )
            .child(row)
    }

    fn adjust(&mut self, scale: Scale, value: usize) {
        match scale {
            Scale::Level => self.settings.level = value as u8,
            Scale::Threads => self.settings.threads = value,
            Scale::Dictionary => self.settings.dictionary_mib = DICTIONARIES[value - 1],
        }
    }

    fn slider(&self, scale: Scale, cx: &mut Context<Explorer>) -> impl IntoElement {
        let s = &self.settings;
        let (id, title, tip, at, last) = match scale {
            Scale::Level => (
                "compression-level",
                t!("compression.level"),
                t!("compression_tip.level"),
                usize::from(s.level),
                usize::from(s.method.max_level()),
            ),
            Scale::Threads => (
                "compression-threads",
                t!("compression.threads"),
                t!("compression_tip.threads"),
                s.threads,
                self.cpus,
            ),
            Scale::Dictionary => (
                "compression-dictionary",
                t!("compression.dictionary"),
                t!("compression_tip.dictionary"),
                1 + DICTIONARIES
                    .iter()
                    .position(|&d| d == s.dictionary_mib)
                    .unwrap_or(0),
                DICTIONARIES.len(),
            ),
        };
        let value = if matches!(scale, Scale::Dictionary) {
            s.dictionary_mib.map_or_else(
                || t!("compression.auto").into_owned(),
                |size| format!("{size} MiB"),
            )
        } else {
            format!("{at} / {last}")
        };
        let ws = cx.weak_entity();
        let steps = (last - 1) as f32;
        let track = crate::slider::slider(
            (at - 1) as f32 / steps,
            Rc::clone(&self.dragging[scale as usize]),
            Rc::new(move |fraction, _, cx| {
                let _ = ws.update(cx, |this, cx| {
                    if let Some(form) = &mut this.confirm_dialog.compression {
                        form.adjust(scale, 1 + (fraction * steps).round() as usize);
                        cx.notify();
                    }
                });
            }),
        )
        .w_full();
        let control = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .a11y(Role::Slider, title.clone().into_owned())
            .aria_description(tip.clone())
            .aria_value(value.clone())
            .key_stop()
            .rounded(theme::r_8())
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "left" | "down" => (at - 1).max(1),
                    "right" | "up" => (at + 1).min(last),
                    "home" => 1,
                    "end" => last,
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(form) = &mut this.confirm_dialog.compression {
                    form.adjust(scale, next);
                    cx.notify();
                }
            }))
            .child(track);
        div()
            .id(("compression-slider", scale as usize))
            .tooltip(tooltip(tip))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                theme::type_caption(div())
                    .flex()
                    .justify_between()
                    .gap(theme::s_8())
                    .child(
                        div()
                            .text_color(theme::text_muted())
                            .child(title.into_owned()),
                    )
                    .child(div().flex_none().child(value)),
            )
            .child(control)
    }

    fn input(
        id: &'static str,
        title: String,
        tip: Cow<'static, str>,
        input: &Entity<TextInput>,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement {
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .tooltip(tooltip(tip))
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(label(title))
            .child(field(input, window, cx))
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::end_label_scope())
            })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "compression dialog fields and actions"
    )]
    pub(in crate::explorer) fn render(
        &self,
        window: &Window,
        cx: &mut Context<Explorer>,
    ) -> AnyElement {
        let s = &self.settings;
        let seven = s.container == Container::SevenZip;
        let narrow = window.viewport_size().width < theme::scaled_px(580.);
        let pair = || {
            div()
                .flex()
                .gap(theme::s_16())
                .when(narrow, gpui::Styled::flex_col)
        };
        let solid = cx.weak_entity();
        let names = cx.weak_entity();
        let folder = folder_on_disk(&self.folder).display().to_string();
        let content = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .child(
                theme::type_caption(div())
                    .id("compression-destination")
                    .tooltip(tooltip(folder.clone()))
                    .truncate()
                    .text_color(theme::text_muted())
                    .child(folder),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(theme::s_8())
                    .child(Self::input(
                        "compression-name",
                        t!("col.name").into_owned(),
                        t!("compression_tip.name"),
                        &self.name,
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .id("compression-extension")
                            .tooltip(tooltip(t!("compression_tip.name")))
                            .h(theme::h_ctl())
                            .flex()
                            .items_center()
                            .child(format!(".{}", s.container.extension())),
                    ),
            )
            .child(self.choices(Group::Format, window, cx))
            .child(self.choices(Group::Method, window, cx))
            .when(
                seven && matches!(s.method, Method::Zstd | Method::Lz4),
                |d| {
                    d.child(
                        theme::type_caption(div())
                            .debug_selector(|| "compression-compatibility".to_owned())
                            .text_color(theme::text_muted())
                            .child(t!("compression.compatibility").into_owned()),
                    )
                },
            )
            .child(
                pair()
                    .when(s.method.max_level() > 1, |d| {
                        d.child(self.slider(Scale::Level, cx))
                    })
                    .when(self.cpus > 1, |d| d.child(self.slider(Scale::Threads, cx))),
            )
            .when(seven, |d| {
                d.child(
                    pair()
                        .when(matches!(s.method, Method::Lzma | Method::Lzma2), |d| {
                            d.child(self.slider(Scale::Dictionary, cx))
                        })
                        .child(
                            div()
                                .id("compression-solid-tip")
                                .tooltip(tooltip(t!("compression_tip.solid")))
                                .flex_1()
                                .flex()
                                .items_center()
                                .child(
                                    Checkbox::new(
                                        "compression-solid",
                                        t!("compression.solid").into_owned(),
                                        s.solid,
                                    )
                                    .key_stop()
                                    .on_toggle(
                                        move |want, _, cx| {
                                            let _ = solid.update(cx, |this, cx| {
                                                if let Some(form) =
                                                    &mut this.confirm_dialog.compression
                                                {
                                                    form.settings.solid = want;
                                                    cx.notify();
                                                }
                                            });
                                        },
                                    ),
                                ),
                        ),
                )
            })
            .child(
                pair()
                    .child(Self::input(
                        "compression-password",
                        t!("compression.password").into_owned(),
                        t!("compression_tip.password"),
                        &self.password,
                        window,
                        cx,
                    ))
                    .child(Self::input(
                        "compression-confirm",
                        t!("compression.confirm").into_owned(),
                        t!("compression_tip.confirm"),
                        &self.confirm,
                        window,
                        cx,
                    )),
            )
            .when(seven, |d| {
                d.child(
                    div()
                        .id("compression-names-tip")
                        .tooltip(tooltip(t!("compression_tip.names")))
                        .child(
                            Checkbox::new(
                                "compression-names",
                                t!("compression.names").into_owned(),
                                s.encrypt_names,
                            )
                            .key_stop()
                            .disabled(self.password.read(cx).text().is_empty())
                            .on_toggle(move |want, _, cx| {
                                let _ = names.update(cx, |this, cx| {
                                    if let Some(form) = &mut this.confirm_dialog.compression {
                                        form.settings.encrypt_names = want;
                                        cx.notify();
                                    }
                                });
                            }),
                        ),
                )
            })
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    error_line(error.clone())
                        .id("compression-error")
                        .a11y_live(Role::Alert, error),
                )
            });
        let dialog = Dialog::new("compression-options", t!("op.compress").into_owned())
            .viewport(window.viewport_size())
            .w(theme::scaled_px(640.))
            .key_context(CONTEXT)
            .focus_scope(&self.scope)
            .on_action(cx.listener(|this, _: &CancelCompression, window, cx| {
                this.finish_compression(false, window, cx);
            }))
            .on_dismiss(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.finish_compression(false, window, cx);
            }))
            .child(
                div()
                    .id("compression-fields")
                    .max_h(
                        (window.viewport_size().height - theme::scaled_px(182.))
                            .max(theme::h_ctl()),
                    )
                    .overflow_y_scroll()
                    .child(content),
            )
            .buttons(DialogButtons::new(
                Button::new("compression-cancel", t!("confirm.cancel").into_owned())
                    .tooltip(tooltip(t!("compression_tip.cancel")))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.finish_compression(false, window, cx);
                    })),
                Button::new("compression-start", t!("op.compress").into_owned())
                    .tooltip(tooltip(t!("compression_tip.start")))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.finish_compression(true, window, cx);
                    })),
            ));
        deferred(anchored().position(point(px(0.), px(0.))).child(dialog))
            .with_priority(2)
            .into_any_element()
    }
}

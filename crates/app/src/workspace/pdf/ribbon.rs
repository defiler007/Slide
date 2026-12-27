// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! One reader ribbon for both tab layouts. Keep each control group together on narrow windows.
use gpui::{KeyDownEvent, MouseButton, MouseDownEvent, anchored, deferred};
use gpui_pdf::{FitMode, SearchOptions};

use super::*;
use crate::components::{ButtonSize, ButtonVariant, Checkbox, IconButton, IconButtonSize};
use crate::pdf_ocr_save::SaveTo;
use crate::workspace::tooltip;

fn group() -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(theme::s_2())
        .px(theme::s_4())
        .border_r_1()
        .border_color(theme::line())
}

fn with_shortcut(label: impl Into<SharedString>, key: &str) -> SharedString {
    let label = label.into();
    if key.is_empty() {
        label
    } else {
        format!("{label}  ·  {key}").into()
    }
}

fn tool(
    id: &'static str,
    icon: Icon,
    label: impl Into<SharedString>,
    view: &Entity<PdfView>,
    run: impl Fn(&mut PdfView, &mut Context<PdfView>) + 'static,
) -> IconButton {
    tool_keyed(id, icon, label, "", view, run)
}

fn tool_keyed(
    id: &'static str,
    icon: Icon,
    label: impl Into<SharedString>,
    key: &str,
    view: &Entity<PdfView>,
    run: impl Fn(&mut PdfView, &mut Context<PdfView>) + 'static,
) -> IconButton {
    let view = view.clone();
    let text = label.into();
    let tip = with_shortcut(text.clone(), key);
    IconButton::new(id, icon, text)
        .size(IconButtonSize::Medium)
        .quiet()
        .key_stop()
        .tooltip(tooltip(tip))
        .on_click(move |_, _, cx| view.update(cx, |v, cx| run(v, cx)))
}

fn option(
    id: &'static str,
    label: String,
    checked: bool,
    view: &Entity<PdfView>,
    change: impl Fn(&mut SearchOptions, bool, usize) + 'static,
) -> Checkbox {
    let view = view.clone();
    Checkbox::new(id, label, checked).on_toggle(move |value, _, cx| {
        view.update(cx, |view, cx| {
            let state = view.reader_state();
            let mut options = state.options;
            change(&mut options, value, state.page);
            view.set_search_options(options, cx);
        });
    })
}

impl Workspace {
    #[cfg(test)]
    pub(crate) fn pdf_controls_for_test(&self, cx: &App) -> gpui_pdf::ReaderState {
        self.tabs[self.active]
            .pdf
            .as_ref()
            .unwrap()
            .view
            .read(cx)
            .reader_state()
    }

    #[expect(clippy::unused_self, reason = "workspace PDF ribbon section")]
    #[expect(clippy::too_many_lines, reason = "PDF ribbon groups and commands")]
    pub(super) fn pdf_ribbon(
        &self,
        pdf: &PdfPane,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = &pdf.view;
        let state = view.read(cx).reader_state();
        let loaded = state.pages > 0;
        let compact = window.viewport_size().width < theme::scaled_px(1100.);
        let command = |id: &'static str,
                       icon,
                       label: String,
                       key: &str,
                       selected: bool,
                       run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let tip = if key.is_empty() {
                label.clone()
            } else {
                format!("{label}  ·  {key}")
            };
            let click = cx.listener(move |ws, _: &ClickEvent, window, cx| run(ws, window, cx));
            if compact {
                IconButton::new(id, icon, label)
                    .size(IconButtonSize::Medium)
                    .selected(selected)
                    .key_stop()
                    .tooltip(tooltip(tip))
                    .on_click(click)
                    .into_any_element()
            } else {
                Button::new(id, label)
                    .variant(ButtonVariant::Quiet)
                    .size(ButtonSize::Small)
                    .icon(icon)
                    .key_stop()
                    .tooltip(tooltip(tip))
                    .on_click(click)
                    .into_div()
                    .when(selected, |d| d.bg(theme::signal_wash()))
                    .into_any_element()
            }
        };
        let shown = |id| crate::commands::key_now(id, cx).unwrap_or_default();
        let print_key = shown("print_pdf");
        let find_key = shown("focus_filter");
        let first_key = shown("pdf_first_page");
        let prev_key = shown("pdf_prev_page");
        let page_key = shown("pdf_go_to_page");
        let next_key = shown("pdf_next_page");
        let last_key = shown("pdf_last_page");
        let zoom_out_key = shown("pdf_zoom_out");
        let reset_key = shown("pdf_reset_zoom");
        let zoom_in_key = shown("pdf_zoom_in");
        let fit_width_key = shown("pdf_fit_width");
        let fit_page_key = shown("pdf_fit_page");
        let highlight_key = shown("pdf_highlight");
        let outline_key = shown("pdf_outline");
        let rotate_left_key = shown("pdf_rotate_left");
        let rotate_right_key = shown("pdf_rotate_right");
        let file = group()
            .child(command(
                "pdf-print",
                Icon::Print,
                t!("pdf.print").into_owned(),
                &print_key,
                false,
                Self::print_open_pdf,
            ))
            .child({
                let v = view.clone();
                IconButton::new("pdf-external", Icon::External, t!("pdf.open_external"))
                    .size(IconButtonSize::Medium)
                    .key_stop()
                    .tooltip(tooltip(t!("pdf.open_external").into_owned()))
                    .on_click(move |_, window, cx| {
                        v.update(cx, |v, cx| v.open_external(window, cx));
                    })
            });
        let page_label = match state.input.as_deref() {
            Some("") => "│".to_owned(),
            Some(s) => s.to_owned(),
            None => (state.page + usize::from(loaded)).to_string(),
        };
        let first = state.page == 0;
        let last = state.page + 1 >= state.pages;
        let navigation = group()
            .child(
                tool_keyed(
                    "pdf-first",
                    Icon::DoubleChevron,
                    t!("pdf.first_page"),
                    &first_key,
                    view,
                    |v, cx| v.go_to_page(0, cx),
                )
                .turn(std::f32::consts::PI)
                .disabled(first),
            )
            .child(
                tool_keyed(
                    "pdf-prev",
                    Icon::ChevronRight,
                    t!("preview.prev_page"),
                    &prev_key,
                    view,
                    PdfView::prev_page,
                )
                .turn(std::f32::consts::PI)
                .disabled(first),
            )
            .child({
                let v = view.clone();
                Button::new(
                    "pdf-page-counter",
                    format!("{page_label} / {}", state.pages),
                )
                .size(ButtonSize::Small)
                .key_stop()
                .disabled(!loaded)
                .tooltip(tooltip(with_shortcut(t!("pdf.go_to_page"), &page_key)))
                .on_click(move |_, window, cx| v.update(cx, |v, cx| v.edit_page(window, cx)))
            })
            .child(
                tool_keyed(
                    "pdf-next",
                    Icon::ChevronRight,
                    t!("preview.next_page"),
                    &next_key,
                    view,
                    PdfView::next_page,
                )
                .disabled(last),
            )
            .child(
                tool_keyed(
                    "pdf-last",
                    Icon::DoubleChevron,
                    t!("pdf.last_page"),
                    &last_key,
                    view,
                    |v, cx| v.go_to_page(usize::MAX, cx),
                )
                .disabled(last),
            );
        let zoom = group()
            .child(tool_keyed(
                "pdf-zoom-out",
                Icon::ZoomOut,
                t!("pdf.zoom_out"),
                &zoom_out_key,
                view,
                PdfView::zoom_out,
            ))
            .child({
                let v = view.clone();
                Button::new("pdf-zoom-reset", format!("{}%", state.zoom_percent))
                    .size(ButtonSize::Small)
                    .variant(ButtonVariant::Quiet)
                    .key_stop()
                    .tooltip(tooltip(with_shortcut(t!("pdf.reset_zoom"), &reset_key)))
                    .on_click(move |_, _, cx| v.update(cx, PdfView::reset_zoom))
            })
            .child(tool_keyed(
                "pdf-zoom-in",
                Icon::ZoomIn,
                t!("pdf.zoom_in"),
                &zoom_in_key,
                view,
                PdfView::zoom_in,
            ))
            .child(
                tool_keyed(
                    "pdf-fit-width",
                    Icon::FitWidth,
                    t!("pdf.fit_width"),
                    &fit_width_key,
                    view,
                    PdfView::fit_width,
                )
                .selected(state.fit == Some(FitMode::Width)),
            )
            .child(
                tool_keyed(
                    "pdf-fit-page",
                    Icon::FitPage,
                    t!("pdf.fit_page"),
                    &fit_page_key,
                    view,
                    PdfView::fit_page,
                )
                .selected(state.fit == Some(FitMode::Page)),
            );
        let rotation = group()
            .child(tool_keyed(
                "pdf-rotate-left",
                Icon::RotateLeft,
                t!("pdf.rotate_left"),
                &rotate_left_key,
                view,
                |v, cx| v.rotate(false, cx),
            ))
            .child(tool_keyed(
                "pdf-rotate-right",
                Icon::RotateRight,
                t!("pdf.rotate_right"),
                &rotate_right_key,
                view,
                |v, cx| v.rotate(true, cx),
            ));
        let mut review = group().child(
            tool_keyed(
                "pdf-copy",
                Icon::Copy,
                t!("pdf.copy_text"),
                crate::commands::key_now("copy", cx)
                    .as_deref()
                    .unwrap_or(""),
                view,
                |v, cx| {
                    if let Some(text) = v.selected_text() {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    }
                },
            )
            .disabled(!state.has_selection),
        );
        if matches!(
            pdf.ocr,
            PdfOcrState::NoText | PdfOcrState::Failed | PdfOcrState::Running { .. }
        ) {
            let running = matches!(pdf.ocr, PdfOcrState::Running { .. });
            let label = match pdf.ocr {
                PdfOcrState::Running { done, total } => {
                    t!("pdf.ocr_progress", done = done, total = total).into_owned()
                }
                _ => t!("pdf.ocr").into_owned(),
            };
            let click = cx.listener(|ws, _: &ClickEvent, window, cx| {
                ws.pdf_ocr_click(window, cx);
            });
            let button = if compact {
                IconButton::new("pdf-ocr", Icon::Ocr, label)
                    .size(IconButtonSize::Medium)
                    .disabled(running)
                    .key_stop()
                    .tooltip(tooltip(t!("pdf.ocr")))
                    .on_click(click)
                    .into_any_element()
            } else {
                Button::new("pdf-ocr", label)
                    .variant(ButtonVariant::Quiet)
                    .size(ButtonSize::Small)
                    .icon(Icon::Ocr)
                    .key_stop()
                    .disabled(running)
                    .tooltip(tooltip(t!("pdf.ocr")))
                    .on_click(click)
                    .into_div()
                    .into_any_element()
            };
            review = review.child(button);
        }
        if matches!(pdf.ocr, PdfOcrState::Done | PdfOcrState::Saving) {
            let saving = pdf.ocr == PdfOcrState::Saving;
            let label = t!("pdf.ocr_save").into_owned();
            let click = cx.listener(|ws, _: &ClickEvent, window, cx| ws.ask_save_ocr(window, cx));
            let button = if compact {
                IconButton::new("pdf-ocr-save", Icon::Ocr, label)
                    .size(IconButtonSize::Medium)
                    .disabled(saving)
                    .key_stop()
                    .tooltip(tooltip(t!("pdf.ocr_save")))
                    .on_click(click)
                    .into_any_element()
            } else {
                Button::new("pdf-ocr-save", label)
                    .variant(ButtonVariant::Quiet)
                    .size(ButtonSize::Small)
                    .icon(Icon::Ocr)
                    .key_stop()
                    .disabled(saving)
                    .on_click(click)
                    .into_div()
                    .into_any_element()
            };
            review = review.child(button);
        }
        let review = review
            .child(
                tool_keyed(
                    "pdf-mark",
                    Icon::Rename,
                    t!("pdf.highlight"),
                    &highlight_key,
                    view,
                    PdfView::toggle_select_mode,
                )
                .selected(state.selecting && !state.area)
                .disabled(!loaded),
            )
            .child(
                tool(
                    "pdf-area",
                    Icon::Dimensions,
                    t!("pdf.area"),
                    view,
                    PdfView::toggle_area_mode,
                )
                .selected(state.selecting && state.area)
                .disabled(!loaded),
            )
            .child(
                tool_keyed(
                    "pdf-undo-mark",
                    Icon::Undo,
                    t!("pdf.undo_mark"),
                    crate::commands::key_now("undo", cx)
                        .as_deref()
                        .unwrap_or(""),
                    view,
                    PdfView::undo_mark,
                )
                .disabled(!state.can_undo),
            );
        let panels = group()
            .child(
                tool_keyed(
                    "pdf-toc",
                    Icon::ViewList,
                    t!("pdf.outline"),
                    &outline_key,
                    view,
                    PdfView::toggle_toc,
                )
                .selected(state.outline_open)
                .disabled(!state.has_outline),
            )
            .child(command(
                "pdf-comments",
                Icon::Feedback,
                t!("pdf.comments").into_owned(),
                "",
                pdf.comments_open,
                |ws, _, cx| ws.toggle_pdf_comments(cx),
            ))
            .child(command(
                "pdf-find",
                Icon::Search,
                t!("pdf.find").into_owned(),
                &find_key,
                false,
                |ws, window, cx| {
                    ws.focus_pdf_search(window, cx);
                },
            ));
        div()
            .debug_selector(|| "pdf-ribbon".to_owned())
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .p(theme::s_4())
            .gap(theme::s_2())
            .border_b_1()
            .border_color(theme::line())
            .bg(theme::paper())
            .children([file, navigation, zoom, rotation, review, panels])
            .into_any_element()
    }

    #[expect(clippy::too_many_lines, reason = "PDF find bar and search options")]
    pub(in crate::workspace) fn pdf_search_box(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pdf = self.tabs.get(self.active)?.pdf.as_ref()?;
        let search = pdf.search.read(cx).search.clone();
        let focused = search.read(cx).is_focused(window, cx);
        let field = div()
            .relative()
            .key_context("PdfPage")
            .capture_key_down(cx.listener(Self::pdf_reader_key))
            .child(search.clone());
        if !focused {
            return Some(field.into_any_element());
        }
        let view = &pdf.view;
        let state = view.read(cx).reader_state();
        let options = state.options;
        let count = if state.searching {
            t!("list.searching").into_owned()
        } else if state.matches == 0 && !search.read(cx).query(cx).trim().is_empty() {
            t!("pdf.no_matches").into_owned()
        } else {
            format!("{} / {}", state.current_match, state.matches)
        };
        let panel = div()
            .id("pdf-find-options")
            .debug_selector(|| "pdf-find-options".to_owned())
            .occlude()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .p(theme::s_12())
            .min_w(theme::scaled_px(240.))
            .rounded(theme::r_8())
            .border_1()
            .border_color(theme::line())
            .bg(theme::surface())
            .shadow(theme::elev_float())
            .text_size(theme::fs_13())
            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(option(
                "pdf-match-case",
                t!("pdf.match_case").into_owned(),
                options.match_case,
                view,
                |o, on, _| o.match_case = on,
            ))
            .child(option(
                "pdf-whole-words",
                t!("pdf.whole_words").into_owned(),
                options.whole_words,
                view,
                |o, on, _| o.whole_words = on,
            ))
            .child(option(
                "pdf-current-page",
                t!("pdf.current_page").into_owned(),
                options.page.is_some(),
                view,
                |o, on, page| o.page = on.then_some(page),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_4())
                    .pt(theme::s_4())
                    .border_t_1()
                    .border_color(theme::line())
                    .child(div().flex_1().text_color(theme::text_muted()).child(count))
                    .child(
                        tool(
                            "pdf-find-prev",
                            Icon::ArrowUp,
                            t!("pdf.prev_match"),
                            view,
                            PdfView::prev_match,
                        )
                        .disabled(state.matches == 0),
                    )
                    .child(
                        tool(
                            "pdf-find-next",
                            Icon::ArrowUp,
                            t!("pdf.next_match"),
                            view,
                            PdfView::next_match,
                        )
                        .turn(std::f32::consts::PI)
                        .disabled(state.matches == 0),
                    ),
            );
        Some(
            field
                .child(
                    div()
                        .absolute()
                        .top(theme::h_ctl() + theme::s_4())
                        .left_0()
                        .child(
                            deferred(
                                anchored()
                                    .anchor(gpui::Anchor::TopLeft)
                                    .snap_to_window_with_margin(theme::s_8())
                                    .child(panel),
                            )
                            .with_priority(2),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(super) fn pdf_reader_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        if let Some(ask) = &pdf.save_ask {
            let on_dialog = ask.is_focused(window);
            match event.keystroke.key.as_str() {
                "escape" => self.close_save_ocr(window, cx),
                // On one of its buttons Enter presses that button.
                "enter" if on_dialog => self.save_ocr(SaveTo::Copy, window, cx),
                _ => return,
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if pdf.password_dialog.is_some() || pdf.view.read(cx).is_locked() {
            return;
        }
        let stroke = &event.keystroke;
        let mods = stroke.modifiers;
        if mods.alt || mods.platform {
            return;
        }
        let key = stroke.key.as_str();
        if key == "escape" && pdf.menu.is_some() {
            self.close_pdf_menu(cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if pdf.menu.is_none() && !mods.control && ((key == "f10" && mods.shift) || key == "menu") {
            let size = window.viewport_size();
            self.open_pdf_menu(gpui::point(size.width / 2., size.height / 2.), cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let search = pdf.search.read(cx).search.read(cx).is_focused(window, cx);
        // Shift+Enter in the find box is the previous match; the other reader keys are commands.
        if key == "enter" && search && mods.shift && !mods.control {
            pdf.view.update(cx, PdfView::prev_match);
            window.prevent_default();
            cx.stop_propagation();
        }
    }
}

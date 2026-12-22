//! One reader ribbon for both tab layouts. Keep each control group together on narrow windows.
use gpui::{KeyDownEvent, MouseButton, MouseDownEvent, anchored, deferred};
use gpui_pdf::{FitMode, SearchOptions};

use super::*;
use crate::components::{ButtonSize, ButtonVariant, Checkbox, IconButton, IconButtonSize};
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
                    .tooltip(tooltip(tip))
                    .on_click(click)
                    .into_any_element()
            } else {
                Button::new(id, label)
                    .variant(ButtonVariant::Quiet)
                    .size(ButtonSize::Small)
                    .icon(icon)
                    .tooltip(tooltip(tip))
                    .on_click(click)
                    .into_div()
                    .when(selected, |d| d.bg(theme::signal_wash()))
                    .into_any_element()
            }
        };
        let print_key = crate::commands::key_now("print_pdf", cx).unwrap_or_default();
        let find_key = crate::commands::key_now("focus_filter", cx).unwrap_or_default();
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
                    "Home",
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
                    "Left",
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
                .disabled(!loaded)
                .tooltip(tooltip(with_shortcut(t!("pdf.go_to_page"), "Ctrl+G")))
                .on_click(move |_, window, cx| v.update(cx, |v, cx| v.edit_page(window, cx)))
            })
            .child(
                tool_keyed(
                    "pdf-next",
                    Icon::ChevronRight,
                    t!("preview.next_page"),
                    "Right",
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
                    "End",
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
                "Ctrl+-",
                view,
                PdfView::zoom_out,
            ))
            .child({
                let v = view.clone();
                Button::new("pdf-zoom-reset", format!("{}%", state.zoom_percent))
                    .size(ButtonSize::Small)
                    .variant(ButtonVariant::Quiet)
                    .tooltip(tooltip(with_shortcut(t!("pdf.reset_zoom"), "Ctrl+0")))
                    .on_click(move |_, _, cx| v.update(cx, PdfView::reset_zoom))
            })
            .child(tool_keyed(
                "pdf-zoom-in",
                Icon::ZoomIn,
                t!("pdf.zoom_in"),
                "Ctrl+=",
                view,
                PdfView::zoom_in,
            ))
            .child(
                tool_keyed(
                    "pdf-fit-width",
                    Icon::FitWidth,
                    t!("pdf.fit_width"),
                    "W",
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
                    "P",
                    view,
                    PdfView::fit_page,
                )
                .selected(state.fit == Some(FitMode::Page)),
            );
        let rotation = group()
            .child(tool(
                "pdf-rotate-left",
                Icon::RotateLeft,
                format!("{}  ·  Ctrl+Shift+−", t!("pdf.rotate_left")),
                view,
                |v, cx| v.rotate(false, cx),
            ))
            .child(tool(
                "pdf-rotate-right",
                Icon::RotateRight,
                format!("{}  ·  Ctrl+Shift++", t!("pdf.rotate_right")),
                view,
                |v, cx| v.rotate(true, cx),
            ));
        let review = group()
            .child(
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
            )
            .child(
                tool_keyed(
                    "pdf-mark",
                    Icon::Rename,
                    t!("pdf.highlight"),
                    "Ctrl+Shift+H",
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
                    "Ctrl+Shift+O",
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
        if pdf.password_dialog.is_some() || pdf.view.read(cx).is_locked() {
            return;
        }
        let stroke = &event.keystroke;
        let mods = stroke.modifiers;
        if mods.alt || mods.platform {
            return;
        }
        let key = stroke.key.as_str();
        let search = pdf.search.read(cx).search.read(cx).is_focused(window, cx);
        let view = pdf.view.clone();
        if mods.control
            && (mods.shift || matches!(key, "+" | "_"))
            && matches!(key, "+" | "=" | "-" | "_")
        {
            view.update(cx, |v, cx| v.rotate(matches!(key, "+" | "="), cx));
        } else if key == "f3" || (key == "enter" && search && mods.shift) {
            view.update(
                cx,
                if mods.shift {
                    PdfView::prev_match
                } else {
                    PdfView::next_match
                },
            );
        } else if !search {
            // After a click the viewer has the keyboard; the tab's own focus is only until then.
            match (key, mods.control, mods.shift) {
                ("home", false, false) => view.update(cx, |v, cx| v.go_to_page(0, cx)),
                ("end", false, false) => view.update(cx, |v, cx| v.go_to_page(usize::MAX, cx)),
                ("pageup" | "left", false, false) => view.update(cx, PdfView::prev_page),
                ("pagedown" | "right", false, false) => view.update(cx, PdfView::next_page),
                ("=" | "+", true, false) => view.update(cx, PdfView::zoom_in),
                ("-" | "_", true, false) => view.update(cx, PdfView::zoom_out),
                ("0", true, false) => view.update(cx, PdfView::reset_zoom),
                ("g", true, false) => view.update(cx, |v, cx| v.edit_page(window, cx)),
                ("w", false, false) => view.update(cx, PdfView::fit_width),
                ("p", false, false) => view.update(cx, PdfView::fit_page),
                ("c", true, false) => {
                    if let Some(text) = view.read(cx).selected_text() {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    } else {
                        return;
                    }
                }
                ("z", true, false) => view.update(cx, PdfView::undo_mark),
                ("h", true, true) => view.update(cx, PdfView::toggle_select_mode),
                ("o", true, true) => view.update(cx, PdfView::toggle_toc),
                _ => return,
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

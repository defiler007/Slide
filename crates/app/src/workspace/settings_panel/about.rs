// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Settings › About and updates: the version, the settings file, updates, What's New, the setup
//! guide, reporting a problem, and removing Arke. The page's own state is the update route's box,
//! the report's scrolling and the removal's confirmation.

use std::borrow::Cow;
use std::rc::Rc;

use gpui::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, Focusable as _, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, SharedString,
    Window, div, prelude::*,
};

use super::rows::{
    Ui, card, choice_with, readable, set, sub_row_from, switch, text_button, under_title,
};
use super::{Page, SettingsEvent, SettingsPanel};
use crate::assets::Icon;
use crate::components::{Button, Dialog, DialogButtons, DialogWidth};
use crate::scrollbar::ScrollbarDrag;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

/// What Arke is, under its name: a file explorer for Windows, or for Linux.
const TAGLINE: &str = if cfg!(windows) {
    "settings.about_tagline"
} else {
    "settings.about_tagline_linux"
};

pub(super) fn header(_: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    about_header(cx)
}

pub(super) fn settings_file(_: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    card(
        Icon::FileExt,
        t!("settings.settings_file"),
        crate::settings::default_path().map(|p| Cow::Owned(p.display().to_string())),
        text_button(
            "reveal-settings",
            t!("settings.open_folder"),
            cx.listener(|_, _: &ClickEvent, _, cx| {
                if let Some(path) = crate::settings::default_path() {
                    cx.emit(SettingsEvent::Reveal(path));
                }
            }),
        ),
    )
}

pub(super) fn update(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    super::super::update_page::update_card(
        p.s,
        p.panel.expanded.contains("update"),
        p.panel
            .expanded
            .contains(super::super::update_page::HOW_AUTOMATIC),
        p.panel.shell.as_ref(),
        p.ui,
        cx,
    )
}

/// The download route, a row of the "Network and file locations" group (it was inside the update
/// card). Hidden while a package manager owns the exe, as the rest of the update card is.
pub(super) fn update_route(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let page = p.panel;
    let focused = page.route_input.focus_handle(cx).is_focused(p.window);
    super::super::update_page::route_row(&p.s.update_route, (&page.route_input, focused))
}

/// Where the rows under the update card start: in line with what it shows open, with its title
/// closed.
fn under_update(p: &Page<'_>) -> gpui::Pixels {
    if p.panel.expanded.contains("update") {
        theme::s_16()
    } else {
        under_title()
    }
}

/// "What's new in this version": a link under the update card, in its box.
pub(super) fn whats_new(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let title = t!("whats_new.link");
    let lit = super::search::note(&title, None);
    let line = div()
        .pl(under_update(p))
        .pr(theme::s_16())
        .pb(theme::s_12())
        .flex()
        .child(
            crate::components::Link::new("whats-new-show", title.into_owned())
                .key_stop()
                .text_size(theme::fs_13())
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    cx.emit(SettingsEvent::WhatsNew(
                        super::super::whats_new_page::Mode::Browse,
                    ));
                })),
        );
    super::search::light(line, lit)
}

pub(super) fn setup_guide(_: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    card(
        Icon::Explorer,
        t!("onboarding.settings_title"),
        Some(t!("onboarding.settings_desc")),
        text_button(
            "setup-guide-open",
            t!("onboarding.settings_open"),
            cx.listener(|_, _: &ClickEvent, window, cx| {
                // Closing it puts the focus back on this button (#322).
                super::super::welcome::open_guide(window.focused(cx), window, cx);
            }),
        ),
    )
}

pub(super) fn whats_new_auto(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    sub_row_from(
        under_update(p),
        t!("whats_new.auto"),
        Some(t!("whats_new.auto_desc")),
        switch("whats-new-auto", p.s.whats_new_auto, |st| {
            st.whats_new_auto = !st.whats_new_auto;
        }),
    )
}

pub(super) fn report(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let page = p.panel;
    super::super::report_page::report_card(
        page.expanded.contains("report"),
        &page.report_scroll,
        &page.report_scrollbar,
        cx,
    )
}

/// "Remove Arke from this PC", only drawn on Windows and in a copy that isn't portable
/// (`registry.rs`).
pub(super) fn uninstall(_: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    #[cfg(windows)]
    {
        super::super::uninstall_page::uninstall_card(cx)
    }
    #[cfg(not(windows))]
    {
        let _ = cx;
        div().into_any_element()
    }
}

/// About header: the app mark, the name and the version. The only place the version is shown.
fn about_header(cx: &mut Context<SettingsPanel>) -> AnyElement {
    div()
        .pt(theme::s_8())
        .pb(theme::s_16())
        .px(theme::s_4())
        .flex()
        .items_center()
        .gap(theme::s_16())
        .child(crate::brand::about_mark())
        .child(
            // As wide as the window leaves: the license line goes onto more lines past that.
            div()
                .debug_selector(|| "about-text".to_owned())
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(theme::s_2())
                .child(
                    div()
                        .text_size(theme::fs_20())
                        .font_weight(theme::FW_STRONG)
                        .child(readable("Slide")),
                )
                .child(
                    div()
                        .text_size(theme::fs_13())
                        .child(readable(t!(TAGLINE).into_owned())),
                )
                .child(
                    div()
                        .text_size(theme::fs_13())
                        .text_color(theme::text_muted())
                        .child(readable(
                            t!(
                                "settings.version_line",
                                version = crate::build_info::describe()
                            )
                            .into_owned(),
                        )),
                )
                .child(about_legal())
                .child(about_actions(cx)),
        )
        .into_any_element()
}

/// "Star Slide on GitHub" and "Program details", side by side.
fn about_actions(cx: &mut Context<SettingsPanel>) -> AnyElement {
    // A row of its own so the buttons keep their width instead of filling the column.
    div()
        .pt(theme::s_8())
        .flex()
        .flex_wrap()
        .gap(theme::s_8())
        .child(text_button(
            "about-star",
            t!("settings.star_on_github"),
            |_, _, cx| super::super::update_page::open_url(crate::build_info::SOURCE_URL, cx),
        ))
        .child(text_button(
            "about-details",
            t!("settings.program_details"),
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_details(window, cx);
            }),
        ))
        .into_any_element()
}

/// What Slide is based on, whose both are, and the license line, with links to the source code and
/// the license texts: the "Appropriate Legal Notices" of the AGPL. Arke's own copyright has to be
/// among them (NOTICE, section 7(b)).
fn about_legal() -> AnyElement {
    div()
        .pt(theme::s_4())
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(theme::s_12())
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(
            div()
                .debug_selector(|| "about-based-on".to_owned())
                .max_w_full()
                .child(readable(format!(
                    "{} · {}",
                    t!("settings.based_on_arke"),
                    crate::build_info::COPYRIGHT
                ))),
        )
        .child(
            crate::components::Link::new("about-website", crate::build_info::WEBSITE.0)
                .key_stop()
                .on_click(|_, _, cx| {
                    super::super::update_page::open_url(crate::build_info::WEBSITE.1, cx);
                }),
        )
        .child(
            crate::components::Link::new("about-source", t!("settings.source_code").into_owned())
                .key_stop()
                .on_click(|_, _, cx| {
                    super::super::update_page::open_url(crate::build_info::SOURCE_URL, cx);
                }),
        )
        .child(
            crate::components::Link::new("about-licenses", t!("settings.licenses").into_owned())
                .key_stop()
                .on_click(|_, _, cx| open_licenses(cx)),
        )
        .child(
            div()
                .debug_selector(|| "about-copyright".to_owned())
                .w_full()
                .child(readable(crate::build_info::OWN_COPYRIGHT)),
        )
        .child(
            div()
                .debug_selector(|| "about-legal".to_owned())
                .max_w_full()
                .child(readable(t!("settings.about_legal").into_owned())),
        )
        .into_any_element()
}

/// "Licenses": writes the embedded license texts and notices to `%LOCALAPPDATA%\Slide` as a `.txt`,
/// which every PC can open (Notepad by default), and opens it. Written on a background thread.
fn open_licenses(cx: &mut gpui::App) {
    let written = cx.background_spawn(async {
        let dir = crate::paths::local_dir()?;
        let path = dir.join("LICENSES.txt");
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&path, crate::build_info::licenses_text()));
        if let Err(err) = written {
            log::warn!("writing {}: {err}", path.display());
            return None;
        }
        // Windows' own way needs no window's thread.
        #[cfg(windows)]
        let _ = std::process::Command::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(&path)
            .spawn();
        Some(path)
    });
    #[cfg(windows)]
    written.detach();
    #[cfg(not(windows))]
    cx.spawn(async move |cx| {
        if let Some(path) = written.await {
            cx.update(|cx| cx.open_with_system(&path));
        }
    })
    .detach();
}

impl SettingsPanel {
    /// Background image path input: Enter applies (empty means no image), Esc cancels.
    /// The download route is saved as typed; Settings says under it when it can't be used.
    pub(super) fn on_route_input(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = input.read(cx).committed_text().trim().to_owned();
        set(cx, |s| {
            if s.update_route != text {
                s.update_route = text;
            }
        });
        if matches!(event, InputEvent::Confirm | InputEvent::Cancel) {
            window.focus(&self.focus, cx);
        }
    }
}

/// Which tab of Program details is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DetailsTab {
    Application,
    Assemblies,
    Assembly,
    Copyrights,
    License,
}

/// Program details, while the dialog is open.
pub(super) struct DetailsAsk {
    pub(super) focus: FocusHandle,
    pub(super) tab: DetailsTab,
    pub(super) selected: usize,
    pub(super) scroll: ScrollHandle,
    pub(super) scrollbar: ScrollbarDrag,
    pub(super) width: Pixels,
    pub(super) height: Pixels,
    resize: Option<DetailsResize>,
}

struct DetailsResize {
    start: Point<Pixels>,
    width: Pixels,
    height: Pixels,
}

impl SettingsPanel {
    pub(super) fn open_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        window.focus(&focus, cx);
        let viewport = window.viewport_size();
        self.details = Some(DetailsAsk {
            focus,
            tab: DetailsTab::Application,
            selected: 0,
            scroll: ScrollHandle::new(),
            scrollbar: ScrollbarDrag::default(),
            width: theme::dialog_w_wide().max(theme::scaled_px(640.)),
            height: (viewport.height - theme::scaled_px(80.)).min(theme::scaled_px(560.)),
            resize: None,
        });
        cx.notify();
    }

    fn close_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.details = None;
        self.dropdown = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Program details over the About page, or `None` when closed.
    #[expect(
        clippy::too_many_lines,
        reason = "tabs, picker, scroll body and resize grip of one dialog"
    )]
    pub(super) fn details_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ask = self.details.as_ref()?;
        let tab = ask.tab;
        let selected = ask.selected;
        let ui = Ui {
            open: self
                .dropdown
                .as_ref()
                .map(|d| (d.id, d.keyboard.then_some(d.cursor))),
            view: cx.entity().downgrade(),
            viewport: window.viewport_size(),
            list_scroll: self.list_scroll.clone(),
            list_scrollbar: Rc::clone(&self.list_scrollbar),
            panel: Rc::clone(&self.dropdown_panel),
            buttons: Rc::clone(&self.dropdown_buttons),
        };
        let tabs = [
            (DetailsTab::Application, "settings.details_application"),
            (DetailsTab::Assemblies, "settings.details_assemblies"),
            (DetailsTab::Assembly, "settings.details_assembly"),
            (DetailsTab::Copyrights, "settings.details_copyrights"),
            (DetailsTab::License, "settings.details_license"),
        ];
        let mut tab_row = div().flex().flex_wrap().gap(theme::s_4());
        for (id, key) in tabs {
            let on = tab == id;
            tab_row = tab_row.child(
                div()
                    .id(SharedString::from(format!("details-tab-{key}")))
                    .debug_selector(move || format!("details-tab-{key}"))
                    .px(theme::s_8())
                    .py(theme::s_4())
                    .rounded(theme::r_4())
                    .when(on, |d| d.bg(theme::signal_wash()))
                    .cursor_pointer()
                    .child(readable(t!(key).into_owned()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(ask) = &mut this.details {
                            ask.tab = id;
                            ask.scroll = ScrollHandle::new();
                            this.dropdown = None;
                            cx.notify();
                        }
                    })),
            );
        }
        let picker = (tab == DetailsTab::Assembly).then(|| assembly_picker(selected, &ui));
        let body = match tab {
            DetailsTab::Application => kv_table(&application_rows()),
            DetailsTab::Assemblies => assemblies_table(selected, cx),
            DetailsTab::Assembly => kv_table(&assembly_rows(selected)),
            DetailsTab::Copyrights => lines_table(
                t!("settings.details_copyright").into_owned(),
                &crate::build_info::copyright_lines(),
            ),
            DetailsTab::License => {
                // The license file pads its title with spaces; trim those so each line centers.
                let license = crate::build_info::APP_LICENSE
                    .lines()
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join("\n");
                div()
                    .id("details-license")
                    .debug_selector(|| "details-license".to_owned())
                    .w_full()
                    .text_center()
                    .text_size(theme::fs_12())
                    .child(div().w_full().text_center().child(license))
                    .into_any_element()
            }
        };
        let width = ask.width;
        let height = ask.height;
        Some(
            Dialog::new("about-details-dialog", t!("settings.program_details"))
                .width(DialogWidth::Form)
                .relative()
                .w(width)
                .h(height)
                // Of the settings page, which it is drawn over.
                .max_w_full()
                .max_h_full()
                .focus_scope(&ask.focus)
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.resize_details(event, window, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, cx| {
                        if let Some(ask) = &mut this.details
                            && ask.resize.take().is_some()
                        {
                            cx.notify();
                        }
                    }),
                )
                .on_dismiss(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.close_details(window, cx);
                }))
                .child(tab_row)
                .children(picker)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .mt(theme::s_8())
                        .child(
                            div()
                                .id("details-body")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&ask.scroll)
                                .pr(theme::s_12())
                                .child(body),
                        )
                        .child(crate::scrollbar::scrollbar(
                            ask.scroll.clone(),
                            Rc::clone(&ask.scrollbar),
                        )),
                )
                .child(
                    div()
                        .id("details-resize")
                        .debug_selector(|| "details-resize".to_owned())
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .w(theme::s_16())
                        .h(theme::s_16())
                        .cursor(gpui::CursorStyle::ResizeUpLeftDownRight)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                if let Some(ask) = &mut this.details {
                                    ask.resize = Some(DetailsResize {
                                        start: event.position,
                                        width: ask.width,
                                        height: ask.height,
                                    });
                                    cx.stop_propagation();
                                }
                            }),
                        ),
                )
                .buttons(DialogButtons::new(
                    Button::new(
                        "about-details-close",
                        t!("settings.details_close").into_owned(),
                    )
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.close_details(window, cx);
                        },
                    )),
                    Button::new("about-details-ok", t!("settings.details_ok").into_owned())
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.close_details(window, cx);
                        })),
                ))
                .into_any_element(),
        )
    }

    fn resize_details(&mut self, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(ask) = &mut self.details else {
            return;
        };
        let Some(drag) = &ask.resize else {
            return;
        };
        if !event.dragging() {
            ask.resize = None;
            return;
        }
        let viewport = window.viewport_size();
        let min_w = theme::scaled_px(420.);
        let min_h = theme::scaled_px(320.);
        // The room in the settings page, inside the veil's padding.
        let room_w = viewport.width - theme::sidebar_width() - theme::paper_gap() - theme::s_32();
        let room_h = viewport.height - theme::h_bar() - theme::paper_gap() - theme::s_32();
        let max_w = room_w.max(min_w);
        let max_h = room_h.max(min_h);
        ask.width = (drag.width + (event.position.x - drag.start.x)).clamp(min_w, max_w);
        ask.height = (drag.height + (event.position.y - drag.start.y)).clamp(min_h, max_h);
        cx.notify();
    }
}

fn assembly_picker(selected: usize, ui: &Ui) -> AnyElement {
    let options: Vec<(usize, Cow<'static, str>)> = assembly_list()
        .into_iter()
        .enumerate()
        .map(|(ix, (name, version, _))| (ix, Cow::Owned(format!("{name} {version}"))))
        .collect();
    let current = selected.min(options.len().saturating_sub(1));
    let view = ui.view.clone();
    div()
        .mt(theme::s_8())
        .w_full()
        .child(choice_with(
            "details-assembly",
            &options,
            current,
            move |ix, cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(ask) = &mut this.details {
                        ask.selected = ix;
                        ask.tab = DetailsTab::Assembly;
                        cx.notify();
                    }
                });
            },
            None,
            ui,
        ))
        .into_any_element()
}

fn application_rows() -> Vec<(String, String)> {
    let exe = std::env::current_exe().ok();
    let exe_name = exe
        .as_ref()
        .and_then(|p| p.file_name())
        .map_or_else(|| "slide.exe".into(), |n| n.to_string_lossy().into_owned());
    let exe_dir = exe
        .as_ref()
        .and_then(|p| p.parent())
        .map_or_default(|p| p.display().to_string());
    let exe_path = exe.as_ref().map_or_default(|p| p.display().to_string());
    let memory = crate::platform::sys::memory_use().map_or_else(
        || "—".into(),
        |(_, working, _, _)| format!("{} MB", working / (1024 * 1024)),
    );
    let settings = crate::settings::default_path().map_or_default(|p| p.display().to_string());
    let mut rows = vec![
        (
            t!("settings.details_app_name").into_owned(),
            exe_name.clone(),
        ),
        (t!("settings.details_app_base").into_owned(), exe_dir),
        (t!("settings.details_memory").into_owned(), memory),
        (
            t!("settings.details_architecture").into_owned(),
            std::env::consts::ARCH.to_owned(),
        ),
        (
            t!("settings.details_64bit").into_owned(),
            cfg!(target_pointer_width = "64").to_string(),
        ),
        (
            t!("settings.details_framework").into_owned(),
            "GPUI / Rust".into(),
        ),
        (t!("settings.details_config").into_owned(), settings),
        (t!("settings.details_friendly").into_owned(), exe_name),
        (
            t!("settings.details_version").into_owned(),
            crate::build_info::describe(),
        ),
        (
            t!("settings.details_commit").into_owned(),
            if crate::build_info::COMMIT.is_empty() {
                "—".into()
            } else {
                crate::build_info::COMMIT.to_owned()
            },
        ),
        (t!("settings.details_loaded").into_owned(), exe_path),
        (
            t!("settings.details_debuggable").into_owned(),
            cfg!(debug_assertions).to_string(),
        ),
        (
            t!("settings.details_culture").into_owned(),
            rust_i18n::locale().to_string(),
        ),
        (
            t!("settings.details_based_on").into_owned(),
            "Arke 0.15.2".into(),
        ),
    ];
    rows.retain(|(_, value)| !value.is_empty());
    rows
}

fn assembly_list() -> Vec<(String, String, String)> {
    let mut rows = vec![(
        "Slide".into(),
        crate::build_info::VERSION.to_owned(),
        std::env::current_exe()
            .ok()
            .map_or_default(|p| p.display().to_string()),
    )];
    for component in crate::build_info::components() {
        rows.push((component.name, component.version, component.url));
    }
    rows
}

fn assembly_rows(selected: usize) -> Vec<(String, String)> {
    let list = assembly_list();
    let Some((name, version, code_base)) = list.get(selected) else {
        return Vec::new();
    };
    vec![
        (
            t!("settings.details_assembly_name").into_owned(),
            name.clone(),
        ),
        (t!("settings.details_version").into_owned(), version.clone()),
        (
            t!("settings.details_code_base").into_owned(),
            code_base.clone(),
        ),
        (
            t!("settings.details_loaded").into_owned(),
            if selected == 0 {
                code_base.clone()
            } else {
                t!("settings.details_bundled").into_owned()
            },
        ),
    ]
}

fn kv_table(rows: &[(String, String)]) -> AnyElement {
    let mut table = div().flex().flex_col().w_full();
    table = table.child(header_row(&[
        t!("settings.details_key").into_owned(),
        t!("settings.details_value").into_owned(),
    ]));
    for (i, (key, value)) in rows.iter().enumerate() {
        table = table.child(data_row(i, &[key.clone(), value.clone()]));
    }
    table.into_any_element()
}

fn assemblies_table(selected: usize, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let list = assembly_list();
    let mut table = div().flex().flex_col().w_full();
    table = table.child(header_row(&[
        t!("settings.details_assembly_name").into_owned(),
        t!("settings.details_version").into_owned(),
        t!("settings.details_code_base").into_owned(),
    ]));
    for (i, (name, version, code_base)) in list.into_iter().enumerate() {
        let on = i == selected;
        table = table.child(
            div()
                .id(("details-asm", i))
                .flex()
                .w_full()
                .gap(theme::s_8())
                .px(theme::s_8())
                .py(theme::s_4())
                .when(on, |d| d.bg(theme::signal_wash()))
                .when(i % 2 == 1 && !on, |d| d.bg(theme::paper()))
                .cursor_pointer()
                .child(cell(name, 0.34))
                .child(cell(version, 0.16))
                .child(cell(code_base, 0.50))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(ask) = &mut this.details {
                        ask.selected = i;
                        ask.tab = DetailsTab::Assembly;
                        cx.notify();
                    }
                })),
        );
    }
    table.into_any_element()
}

fn lines_table(heading: String, lines: &[String]) -> AnyElement {
    let mut table = div().flex().flex_col().w_full();
    table = table.child(header_row(&[heading]));
    for (i, line) in lines.iter().enumerate() {
        table = table.child(data_row(i, std::slice::from_ref(line)));
    }
    table.into_any_element()
}

fn header_row(cells: &[String]) -> AnyElement {
    let mut row = div()
        .flex()
        .w_full()
        .gap(theme::s_8())
        .px(theme::s_8())
        .py(theme::s_4())
        .bg(theme::paper())
        .text_size(theme::fs_12())
        .font_weight(theme::FW_STRONG);
    let n = cells.len().max(1) as f32;
    for text in cells {
        row = row.child(cell(text.clone(), 1. / n));
    }
    row.into_any_element()
}

fn data_row(i: usize, cells: &[String]) -> AnyElement {
    let mut row = div()
        .flex()
        .w_full()
        .gap(theme::s_8())
        .px(theme::s_8())
        .py(theme::s_4())
        .text_size(theme::fs_12())
        .when(i % 2 == 1, |d| d.bg(theme::paper()));
    let n = cells.len().max(1) as f32;
    for text in cells {
        row = row.child(cell(text.clone(), 1. / n));
    }
    row.into_any_element()
}

fn cell(text: String, share: f32) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .when(share < 0.2, |d| d.flex_none().w(theme::scaled_px(80.)))
        .child(readable(text))
        .into_any_element()
}

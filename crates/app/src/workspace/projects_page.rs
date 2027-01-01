// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The start page of Slide Projects: a new project, one from the disk, and the ones used last. The
//! sidebar has it under Slide Projects, and `slide.exe --projects` (the shortcut the installer
//! makes) opens Slide on it. A window has one at most.
//!
//! The list is drawn at once from what is remembered (`session_state.rs`). What the projects are
//! called now, whom they are for and whether they are there is read in the background, one after
//! the other.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    ScrollHandle, SharedString, Subscription, Task, Window, div, prelude::*, svg,
};

use super::Workspace;
use super::pages::Owner;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonVariant, IconButton, IconButtonSize};
use crate::keynav::{RowFocus, list_row, list_stop};
use crate::session_state::RecentProject;
use crate::settings::SettingsStore;
use crate::theme;

/// What the page asks of the window.
enum ProjectsEvent {
    New,
    Pick,
    Open { root: PathBuf, new_tab: bool },
    Close,
}

/// What was read of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    Gone,
    There {
        name: String,
        /// The client and the period.
        about: String,
    },
}

/// The file of the project in the folder `root`, which is no library. Disk I/O.
fn project_file(root: &Path) -> Option<PathBuf> {
    let library = |file: &PathBuf| {
        let end = file.extension();
        end.is_some_and(|end| end.eq_ignore_ascii_case(arke_project::LIBRARY_EXT))
    };
    arke_project::slide_file(root).filter(|file| !library(file))
}

/// Reads the project in the folder `root`. Not for the UI thread.
fn look_at(root: &Path) -> Found {
    if project_file(root).is_none() {
        return Found::Gone;
    }
    let Ok(project) = arke_project::load_project(root) else {
        // It says why once it is opened.
        return Found::There {
            name: String::new(),
            about: String::new(),
        };
    };
    let details = &project.state.details;
    let about = [details.client.trim(), details.period.trim()];
    let about: Vec<&str> = about.into_iter().filter(|text| !text.is_empty()).collect();
    Found::There {
        name: project.file.name,
        about: about.join(" · "),
    }
}

/// Whether `path` is on a disk here. Looking for one on the network may take long.
fn near(path: &Path) -> bool {
    arke_core::net::server_of(path).is_none() && !arke_core::site::off_disk(path)
}

/// What the list is made of.
#[derive(Clone, Default, PartialEq, Eq)]
struct Remembered {
    /// The projects that were opened, the one used last first.
    opened: Vec<RecentProject>,
    /// The folders that were visited here: the projects around those come after, so that the page is
    /// of use right after an update.
    visited: Vec<PathBuf>,
    /// The projects that were taken out of the list.
    removed: Vec<PathBuf>,
}

impl Remembered {
    fn now(cx: &App) -> Self {
        let Some(store) = SettingsStore::try_global(cx) else {
            return Self::default();
        };
        let state = store.read(cx).state.get();
        let visited = state.recent.iter().filter(|path| near(path));
        Self {
            opened: state.projects.clone(),
            visited: visited.cloned().collect(),
            removed: state.projects_removed.clone(),
        }
    }
}

pub(super) struct ProjectsPage {
    projects: Vec<(RecentProject, Option<Found>)>,
    /// What they were listed from.
    from: Remembered,
    /// The rows' focus, and the one the keyboard was on last.
    stops: Vec<FocusHandle>,
    last: Option<PathBuf>,
    new: FocusHandle,
    scroll: ScrollHandle,
    reading: Task<()>,
    _store: Option<Subscription>,
}

impl EventEmitter<ProjectsEvent> for ProjectsPage {}

impl Focusable for ProjectsPage {
    /// "New Slide project": where the keyboard goes when the page shows.
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.new.clone()
    }
}

impl ProjectsPage {
    fn new(cx: &mut Context<Self>) -> Self {
        let store = SettingsStore::try_global(cx)
            .map(|store| cx.observe(&store, |this: &mut Self, _, cx| this.follow(cx)));
        let mut page = Self {
            projects: Vec::new(),
            from: Remembered::default(),
            stops: Vec::new(),
            last: None,
            new: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            reading: Task::ready(()),
            _store: store,
        };
        page.read(cx);
        page
    }

    /// The remembered projects changed: one was opened, or taken out of the list.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let now = Remembered::now(cx);
        if now.opened != self.from.opened || now.removed != self.from.removed {
            self.read(cx);
        }
    }

    /// Lists the projects, and reads each in the background.
    fn read(&mut self, cx: &mut Context<Self>) {
        self.from = Remembered::now(cx);
        let before = std::mem::take(&mut self.projects);
        let opened = self.from.opened.iter().cloned();
        self.projects = opened
            .map(|project| {
                let found = before.iter().find(|(held, _)| held.path == project.path);
                let found = found.and_then(|(_, found)| found.clone());
                (project, found)
            })
            .collect();
        let roots = self.from.opened.iter().map(|held| held.path.clone());
        let (here, far): (Vec<PathBuf>, Vec<PathBuf>) = roots.partition(|root| near(root));
        let places = self.from.visited.clone();
        self.reading = cx.spawn(async move |this, cx| {
            for root in here {
                let (look, at) = (root.clone(), root);
                let found = cx.background_spawn(async move { look_at(&look) }).await;
                let told = this.update(cx, |this, cx| this.found(&at, found, cx));
                if told.is_err() {
                    return;
                }
            }
            for place in places {
                let other = cx
                    .background_spawn(async move {
                        let root = arke_project::find_project_root(&place)?;
                        let found = look_at(&root);
                        (found != Found::Gone).then_some((root, found))
                    })
                    .await;
                let Some((root, found)) = other else {
                    continue;
                };
                let told = this.update(cx, |this, cx| this.add(root, found, cx));
                if told.is_err() {
                    return;
                }
            }
            // Last, as a server that is off keeps the others waiting.
            for root in far {
                let (look, at) = (root.clone(), root);
                let found = cx.background_spawn(async move { look_at(&look) }).await;
                let told = this.update(cx, |this, cx| this.found(&at, found, cx));
                if told.is_err() {
                    return;
                }
            }
        });
        cx.notify();
    }

    fn found(&mut self, root: &Path, found: Found, cx: &mut Context<Self>) {
        let held = self.projects.iter_mut().find(|(held, _)| held.path == root);
        if let Some((_, was)) = held
            && was.as_ref() != Some(&found)
        {
            *was = Some(found);
            cx.notify();
        }
    }

    /// Adds one that is only known from a folder that was visited.
    fn add(&mut self, root: PathBuf, found: Found, cx: &mut Context<Self>) {
        let same = |path: &PathBuf| arke_core::path::same(path, &root);
        if self.from.removed.iter().any(same) || self.projects.iter().any(|(p, _)| same(&p.path)) {
            return;
        }
        let project = RecentProject {
            path: root,
            name: String::new(),
        };
        self.projects.push((project, Some(found)));
        cx.notify();
    }

    /// Takes the project in `root` out of the list; its files stay.
    fn forget(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(store) = SettingsStore::try_global(cx) {
            store.update(cx, |store, cx| store.forget_project(root, cx));
        }
        window.focus(&self.new, cx);
        cx.notify();
    }

    fn row(&self, at: usize, stops: Rc<[FocusHandle]>, cx: &mut Context<Self>) -> AnyElement {
        let (project, found) = &self.projects[at];
        let root = project.path.clone();
        let (name, about, gone) = match found {
            Some(Found::There { name, about }) => (name.as_str(), about.clone(), false),
            Some(Found::Gone) => ("", t!("projects.gone").into_owned(), true),
            None => ("", String::new(), false),
        };
        let name = [name, project.name.as_str()]
            .into_iter()
            .find(|name| !name.trim().is_empty())
            .map_or_else(|| arke_core::path::shown_name(&root), str::to_owned);
        let place = arke_core::path::shown_text(&root);
        let spoken = crate::a11y::item_label(&name, &[about.as_str(), place.as_str()]);
        let by = [about, place];
        let below = by.into_iter().filter(|text| !text.is_empty());
        let below = below.collect::<Vec<_>>().join(" · ");
        let (open, middle, forget) = (root.clone(), root.clone(), root);
        let remove = IconButton::new(
            ("projects-forget", at),
            Icon::Close,
            t!("projects.forget").into_owned(),
        )
        .selector(format!("projects-forget-{at}"))
        .size(IconButtonSize::Medium)
        .quiet()
        .key_stop()
        .into_div()
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.forget(&forget, window, cx);
        }));
        let row = div()
            .id(("projects-row", at))
            .debug_selector(move || format!("projects-row-{at}"))
            .a11y_button(spoken)
            .flex()
            .items_center()
            .gap(theme::s_12())
            .px(theme::s_12())
            .py(theme::s_8())
            .rounded(theme::r_8())
            .cursor_pointer()
            .hover(|s| s.bg(theme::wash()))
            .child(
                svg()
                    .path(Icon::SlideProject.path())
                    .flex_none()
                    .size(theme::s_24())
                    .text_color(if gone {
                        theme::text_subtle()
                    } else {
                        theme::signal()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::fs_14())
                            .font_weight(theme::FW_STRONG)
                            .when(gone, |d| d.text_color(theme::text_muted()))
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_muted())
                            .child(below),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(remove),
            )
            .on_mouse_down(
                gpui::MouseButton::Middle,
                cx.listener(move |_, _: &gpui::MouseDownEvent, _, cx| {
                    cx.emit(ProjectsEvent::Open {
                        root: middle.clone(),
                        new_tab: true,
                    });
                }),
            )
            .on_click(cx.listener(move |_, e: &ClickEvent, _, cx| {
                cx.emit(ProjectsEvent::Open {
                    root: open.clone(),
                    new_tab: e.modifiers().control,
                });
            }));
        list_row(row, stops, at, RowFocus::Ring).into_any_element()
    }
}

impl Render for ProjectsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::redraw::drawing(cx.entity_id());
        let keys: Vec<PathBuf> = self.projects.iter().map(|(p, _)| p.path.clone()).collect();
        self.stops.resize_with(keys.len(), || cx.focus_handle());
        list_stop(&keys, &mut self.stops, &mut self.last, window, cx);
        let stops: Rc<[FocusHandle]> = self.stops.clone().into();
        let rows: Vec<AnyElement> = (0..keys.len())
            .map(|at| self.row(at, Rc::clone(&stops), cx))
            .collect();
        crate::keynav::set_view(Some(self.scroll.clone()));
        let heading = |id: &'static str, text: String| {
            div()
                .id(id)
                .a11y(gpui::Role::Heading, text.clone())
                .font_weight(theme::FW_STRONG)
                .child(text)
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(theme::s_8())
            .child(
                Button::new("projects-new", t!("cmd.new_slide_project").into_owned())
                    .selector("projects-new")
                    .variant(ButtonVariant::Primary)
                    .icon(Icon::Plus)
                    .track_focus(&self.new)
                    .key_stop()
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ProjectsEvent::New))),
            )
            .child(
                Button::new("projects-open", t!("cmd.open_slide_project").into_owned())
                    .selector("projects-open")
                    .icon(Icon::Open)
                    .key_stop()
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ProjectsEvent::Pick))),
            );
        let empty = rows.is_empty().then(|| {
            div()
                .debug_selector(|| "projects-none".to_owned())
                .text_color(theme::text_muted())
                .child(t!("projects.none").into_owned())
        });
        div()
            .id("projects-scroll")
            .key_context("ProjectsPage")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_key_down(cx.listener(|_, e: &gpui::KeyDownEvent, window, cx| {
                let m = &e.keystroke.modifiers;
                match e.keystroke.key.as_str() {
                    "escape" => cx.emit(ProjectsEvent::Close),
                    "tab" if !(m.control || m.alt || m.platform) => {
                        if m.shift {
                            crate::keynav::prev(window, cx);
                        } else {
                            crate::keynav::next(window, cx);
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .w_full()
                    .px(theme::s_32())
                    .pt(theme::s_24())
                    .pb(theme::s_32())
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(theme::scaled_px(760.))
                            .flex()
                            .flex_col()
                            .gap(theme::s_16())
                            .child(
                                heading("projects-title", t!("settings.page_projects").into())
                                    .text_size(theme::fs_24()),
                            )
                            .child(buttons)
                            .child(
                                heading("projects-recent", t!("projects.recent").into())
                                    .pt(theme::s_8())
                                    .text_size(theme::fs_14()),
                            )
                            .children(empty)
                            .child(div().flex().flex_col().gap(theme::s_2()).children(rows)),
                    ),
            )
    }
}

/// The page, with the tab that shows it.
pub(super) struct ProjectsView {
    view: Entity<ProjectsPage>,
    /// Tab that owns the page.
    pub(super) owner: Owner,
    _events: Subscription,
}

impl Workspace {
    /// Whether the active tab shows the projects' start page.
    pub(super) fn projects_open(&self) -> bool {
        let page = self.pages.projects.as_ref();
        page.is_some_and(|page| self.shows(&page.owner))
    }

    pub(super) fn projects_focus(&self, cx: &App) -> Option<FocusHandle> {
        let page = self.pages.projects.as_ref();
        page.filter(|page| self.shows(&page.owner))
            .map(|page| page.view.focus_handle(cx))
    }

    /// Opens the start page: the tab that has it, else this one, or one of its own if `new_tab` or
    /// if this one keeps what it shows.
    pub(super) fn open_projects(
        &mut self,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self.pages.projects.as_ref().map(|page| page.owner.clone());
        if self.go_to_page(existing.as_ref(), window, cx) {
            if let Some(page) = &self.pages.projects {
                page.view.clone().update(cx, ProjectsPage::read);
            }
            self.focus_active(window, cx);
            return;
        }
        let new_tab = self.needs_own_tab(new_tab, cx);
        if new_tab {
            self.open_page_tab(window, cx);
        } else {
            self.clear_pages_here();
        }
        let view = cx.new(ProjectsPage::new);
        let events = cx.subscribe_in(&view, window, Self::on_projects_event);
        let owner = self.owner_here(new_tab, cx);
        self.pages.projects = Some(ProjectsView {
            view,
            owner,
            _events: events,
        });
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Escape, or Back in the sidebar: what was there before the page shows again.
    pub(super) fn close_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.projects_open() {
            return;
        }
        if let Some(page) = self.pages.projects.take() {
            self.dismiss_page(&page.owner, window, cx);
        }
    }

    /// Called before paint: the page goes once its tab is gone or has gone to another folder.
    pub(super) fn projects_follow_navigation(&mut self, cx: &App) {
        let page = self.pages.projects.as_ref();
        if page.is_some_and(|page| !self.owner_alive(&page.owner, cx)) {
            self.pages.projects = None;
        }
    }

    fn on_projects_event(
        &mut self,
        _: &Entity<ProjectsPage>,
        event: &ProjectsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ProjectsEvent::New => self.ask_new_project(window, cx),
            ProjectsEvent::Pick => self.pick_project(window, cx),
            ProjectsEvent::Open { root, new_tab } => {
                Self::open_recent_project(root.clone(), *new_tab, window, cx);
            }
            ProjectsEvent::Close => self.close_projects(window, cx),
        }
    }

    /// Opens the project in the folder `root`: in the tab that has it, else here, or in a tab beside
    /// this one if `new_tab` or if this one shows a project or a PDF. If it is gone, the start page
    /// says so.
    pub(super) fn open_recent_project(
        root: PathBuf,
        new_tab: bool,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let find = cx.background_spawn(async move { project_file(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let file = find.await;
            let _ = this.update_in(cx, |this, window, cx| match file {
                Some(file) => this.open_project_file(file, new_tab, window, cx),
                None => this.open_projects(false, window, cx),
            });
        })
        .detach();
    }

    fn open_project_file(
        &mut self,
        file: PathBuf,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if new_tab || self.shows_document() || self.project_tab(&file, cx).is_some() {
            self.open_project_tab(self.active, file, window, cx);
        } else {
            self.open_project_here(self.active, file, window, cx);
        }
    }

    /// Asks for the `.slide` file of a project, and opens it.
    pub(super) fn pick_project(&self, window: &Window, cx: &Context<Self>) {
        let request = crate::shell::PickRequest {
            folders: false,
            title: t!("cmd.open_slide_project").into_owned(),
            filter_name: t!("settings.page_projects").into_owned(),
            patterns: "*.slide".into(),
            folder: None,
        };
        let shell = Arc::clone(&self.services.shell);
        let owner = crate::shell::window_ref(window);
        let chosen =
            crate::ask::on_thread("pick-project", move || shell.pick_file(&request, owner));
        cx.spawn_in(window, async move |this, cx| match chosen.await {
            Some(Ok(Some(file))) => {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.open_project_file(file, false, window, cx);
                });
            }
            Some(Err(err)) => log::warn!("the dialog to choose a project failed: {err}"),
            _ => {}
        })
        .detach();
    }

    /// The start page for the content area, or `None` when the active tab doesn't show it.
    pub(super) fn render_projects_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let page = self.pages.projects.as_ref();
        let page = page.filter(|page| self.shows(&page.owner))?;
        let top_bar = (!Self::tabs_in_title(cx)).then(|| {
            let title: SharedString = t!("settings.page_projects").into_owned().into();
            div()
                .h(theme::h_bar())
                .flex_none()
                .flex()
                .items_center()
                .gap(theme::s_2())
                .pr(theme::s_8())
                .children(Self::page_lead(cx))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(theme::s_8())
                        .px(theme::s_8())
                        .child(
                            svg()
                                .path(Icon::SlideProject.path())
                                .size(theme::icon())
                                .text_color(theme::text_muted()),
                        )
                        .child(div().font_weight(theme::FW_STRONG).child(title)),
                )
                .child(super::drag_area("projects-drag", cx).flex_1().h_full())
                .children(self.page_caption(window, cx))
        });
        Some(
            div()
                .id("projects-page")
                .debug_selector(|| "projects-page".to_owned())
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .children(top_bar)
                .children(self.tab_strip_under_bar(window, cx))
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .mr(theme::paper_gap())
                        .mb(theme::paper_gap())
                        .rounded(theme::r_paper())
                        .bg(theme::paper())
                        .shadow(theme::elev_2())
                        .overflow_hidden()
                        .child(page.view.clone()),
                )
                .into_any_element(),
        )
    }
}

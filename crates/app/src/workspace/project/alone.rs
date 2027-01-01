// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A checklist in a tab or a window of its own: the page of its project without the tree.
//!
//! The page reads and writes the checklist as the one with the tree does, so what is changed in
//! either shows in the other as soon as it is saved.

use std::path::{Path, PathBuf};

use gpui::{AnyElement, App, ClickEvent, Context, EntityId, KeyDownEvent, Window, div, prelude::*};

use super::{ProjectPane, TreeAct, Unsaved, error_text, item_name, shown_title};
use crate::assets::Icon;
use crate::components::MenuRow;
use crate::settings::{ChecklistOpen, SessionTab, SettingsStore};
use crate::theme;
use crate::workspace::{Tab, Workspace};

/// Where a double click opens a checklist of a project.
pub(super) fn double_click_opens(cx: &App) -> ChecklistOpen {
    SettingsStore::try_global(cx)
        .map_or_default(|store| store.read(cx).settings.project_checklist_open)
}

impl ProjectPane {
    /// Whether this page shows one checklist, without the tree of its project.
    pub(in crate::workspace) const fn is_alone(&self) -> bool {
        self.alone
    }

    /// The name of the checklist, for the tab it has to itself.
    pub(super) fn alone_title(&self) -> String {
        self.checklist.as_ref().map_or_else(
            || item_name(&self.path),
            |list| shown_title(&self.path, list),
        )
    }

    /// Opens the checklist at `path` where the settings say a double click does.
    pub(super) fn launch_checklist(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match double_click_opens(cx) {
            ChecklistOpen::Pane => self.open_checklist(path, window, cx),
            place => self.open_checklist_apart(path, place, window, cx),
        }
    }

    /// Opens the checklist at `path` in a tab or a window of its own. This page closes it, once
    /// what was typed here is saved: it is read again there.
    pub(super) fn open_checklist_apart(
        &mut self,
        path: &Path,
        place: ChecklistOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        if self.checklist_path.as_deref() == Some(path) && !self.cell_is_done(window, cx) {
            return;
        }
        let path = path.to_path_buf();
        // One that is still being read for this page isn't shown here any more.
        self.open_token = self.open_token.wrapping_add(1);
        cx.notify();
        let page = cx.entity_id();
        let workspace = self.workspace.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut saved = None;
            // Until there is nothing more to save: typing goes on meanwhile. The page is gone if
            // its tab was closed, which saved it.
            while let Ok(leaving) = this.update_in(cx, |pane, window, cx| {
                pane.leave_if_saved(&path, saved.as_ref(), window, cx)
            }) {
                let mut unsaved = match leaving {
                    Leaving::Done => break,
                    Leaving::Stays => return,
                    Leaving::Saves(unsaved) => *unsaved,
                };
                let (result, done) = cx
                    .background_spawn(async move { (unsaved.save(), unsaved) })
                    .await;
                if let Err(error) = result {
                    // It stays open here, with what was typed.
                    let _ = this.update_in(cx, |pane, window, cx| {
                        pane.error = Some(format!("{}: {}", item_name(&path), error_text(&error)));
                        pane.keep_refused(done.tables, cx);
                        pane.reload(window, cx);
                    });
                    return;
                }
                saved = Some(done);
            }
            let _ = workspace.update_in(cx, |ws, window, cx| {
                if place == ChecklistOpen::Window {
                    ws.open_checklist_window(path, cx);
                } else {
                    ws.open_checklist_tab(page, path, window, cx);
                }
            });
        })
        .detach();
    }

    /// Closes the checklist at `path` if it is the open one and nothing in it is left to save
    /// after `saved`.
    fn leave_if_saved(
        &mut self,
        path: &Path,
        saved: Option<&Unsaved>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Leaving {
        if self.checklist_path.as_deref() != Some(path) {
            return Leaving::Done;
        }
        if !self.cell_is_done(window, cx) {
            return Leaving::Stays;
        }
        let unsaved = self.unsaved(cx);
        if let Some(unsaved) = unsaved
            && !saved.is_some_and(|saved| unsaved.same_as(saved))
        {
            return Leaving::Saves(Box::new(unsaved));
        }
        self.leave_checklist(cx);
        Leaving::Done
    }

    /// A click on an item listed beside the tree, or found by a search. The list makes way for the
    /// item with the first click, so that one opens a checklist wherever it is to open.
    pub(super) fn on_listed_click(
        &mut self,
        path: &Path,
        is_dir: bool,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let apart = double_click_opens(cx) != ChecklistOpen::Pane;
        let clicks = if apart && arke_project::is_list_path(path) {
            2
        } else {
            clicks
        };
        self.on_tree_click(path, is_dir, clicks, window, cx);
    }

    /// A click on `path`, found by a search from the page of one checklist.
    pub(super) fn on_alone_hit(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.checklist_path.as_ref() == Some(&path) {
            return;
        }
        let place = double_click_opens(cx);
        if place == ChecklistOpen::Pane || !arke_project::is_list_path(&path) {
            self.show_in_project(path, true, window, cx);
        } else {
            self.open_checklist_apart(&path, place, window, cx);
        }
    }

    /// Over the look at a selected checklist: where a double click opens it, if not here.
    pub(super) fn opens_apart_line(&self, preview: bool, cx: &App) -> Option<AnyElement> {
        let path = self.selected.as_ref().filter(|_| preview)?;
        if !arke_project::is_list_path(path) {
            return None;
        }
        let line = match double_click_opens(cx) {
            ChecklistOpen::Pane => return None,
            ChecklistOpen::Tab => t!("project.checklist_in_tab"),
            ChecklistOpen::Window => t!("project.checklist_in_window"),
        };
        Some(
            div()
                .debug_selector(|| "project-opens-apart".to_owned())
                .flex_none()
                .px(theme::s_12())
                .py(theme::s_8())
                .text_color(theme::text_muted())
                .child(line.into_owned())
                .into_any_element(),
        )
    }

    /// Keys that a checklist on its own page has left once its steps didn't take them: those for
    /// the tree would change files nobody sees there.
    pub(super) fn alone_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let plain = !event.keystroke.modifiers.modified();
        if self.item_facts_key(event, window, cx) || !plain || self.checklist.is_none() {
            return;
        }
        match key {
            "delete" if self.acts_on_steps(window, cx) => self.delete_selected_steps(window, cx),
            "home" | "end" => self.select_end(key == "end", true, cx),
            _ => {}
        }
    }

    /// Up from a checklist on its own page: to the project, with the checklist selected.
    pub(in crate::workspace) fn up_from_alone(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_in_project(self.path.clone(), false, window, cx);
    }

    /// Up from a checklist on its own page, and what a search found elsewhere in the project:
    /// `path` is shown in the project's own tab.
    pub(super) fn show_in_project(
        &self,
        path: PathBuf,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity_id();
        let workspace = self.workspace.clone();
        // Not while this page is in use: the window reads it to find its tab.
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |ws, cx| {
                ws.show_in_project(page, path, open, window, cx);
            });
        });
    }

    /// Selects `path` in the tree as soon as it is listed, and with `open` opens it if it is a
    /// checklist. Without, an open checklist stays as it is.
    fn show_item(
        &mut self,
        path: PathBuf,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open && self.checklist.is_some() {
            return;
        }
        if self
            .checklist_path
            .as_ref()
            .is_some_and(|held| *held != path)
        {
            if !self.cell_is_done(window, cx) {
                return;
            }
            self.close_checklist(cx);
        }
        self.reveal_tree_path(&path);
        self.pending_scroll = Some(path.clone());
        self.presented = None;
        if open && arke_project::is_list_path(&path) {
            self.pending_open = Some(path.clone());
        }
        self.selected = Some(path);
        cx.notify();
    }
}

/// How far it is with leaving a checklist that opens elsewhere.
enum Leaving {
    /// It is not open here any more.
    Done,
    /// This is to be saved first.
    Saves(Box<Unsaved>),
    /// Something in it has to be put right.
    Stays,
}

/// The rows of the Open menu of the checklist at `path`. Enter is written beside the one that it
/// and a double click run.
pub(super) fn open_rows(path: &Path, cx: &mut Context<ProjectPane>) -> Vec<MenuRow> {
    let usual = double_click_opens(cx);
    let here = if usual == ChecklistOpen::Pane {
        t!("project.menu_open")
    } else {
        t!("project.open_in_pane")
    };
    let rows = [
        (
            "project-menu-open",
            here,
            Icon::Open,
            TreeAct::Open,
            ChecklistOpen::Pane,
        ),
        (
            "project-menu-open-tab",
            t!("menu.open_in_new_tab"),
            Icon::TabOpen,
            TreeAct::ListTab,
            ChecklistOpen::Tab,
        ),
        (
            "project-menu-open-window",
            t!("menu.open_new_window"),
            Icon::External,
            TreeAct::ListWindow,
            ChecklistOpen::Window,
        ),
    ];
    let rows = rows.into_iter().map(|(id, label, icon, act, place)| {
        let path = path.to_path_buf();
        MenuRow::new(id, label.into_owned())
            .icon(icon)
            .when(place == usual, |row| row.shortcut("Enter"))
            .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                pane.run_menu(act, Some(path.clone()), window, cx);
            }))
    });
    rows.collect()
}

impl Workspace {
    /// The tab that the checklist at `path` has to itself in this window.
    fn alone_tab(&self, path: &Path, cx: &App) -> Option<usize> {
        self.tabs.iter().position(|tab| {
            let pane = tab.project.as_ref().map(|pane| pane.read(cx));
            pane.is_some_and(|pane| pane.alone && arke_core::path::same(&pane.path, path))
        })
    }

    pub(super) fn tab_with_page(&self, page: EntityId) -> Option<usize> {
        self.tabs.iter().position(|tab| {
            let held = tab.project.as_ref();
            held.is_some_and(|pane| pane.entity_id() == page)
        })
    }

    /// Shows the checklist at `path` in a tab of its own, beside the tab of the project's `page`:
    /// the one that has it, in any window, or a new one.
    fn open_checklist_tab(
        &mut self,
        page: EntityId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.alone_tab(&path, cx) {
            self.activate(ix, window, cx);
            return;
        }
        let here = window.window_handle().downcast::<Self>();
        // Other windows come forward outside this window's event handling.
        cx.defer(move |cx| {
            if come_to_checklist(&path, cx) {
                return;
            }
            let Some(here) = here else {
                return;
            };
            let _ = here.update(cx, |ws, window, cx| {
                // The project was closed while the checklist was being saved.
                let opener = ws.tab_with_page(page).unwrap_or(ws.active);
                if ws.add_project_tab(opener, path, true, window, cx) {
                    ws.remember_project_opener(opener, cx);
                }
            });
        });
    }

    /// Shows the checklist at `path` in a window of its own: the one that has it, or a new one.
    fn open_checklist_window(&self, path: PathBuf, cx: &mut Context<Self>) {
        let services = self.services.clone();
        // Windows open and come forward outside this window's event handling.
        cx.defer(move |cx| {
            if come_to_checklist(&path, cx) {
                return;
            }
            let Some(folder) = path.parent().map(Path::to_path_buf) else {
                return;
            };
            let session = crate::settings::Session {
                tabs: vec![SessionTab {
                    project: Some(path),
                    project_alone: true,
                    ..SessionTab::on(folder)
                }],
                ..crate::settings::Session::default()
            };
            let opened = crate::app_windows::open_saved_window(cx, &services, session);
            if let Some(opened) = opened {
                let _ = opened.update(cx, |_, window, _| {
                    crate::app_windows::bring_to_front(window, None);
                });
            }
        });
    }

    /// Shows `path` in the project of `page`: in the tab that has it, or in a new one.
    fn show_in_project(
        &mut self,
        page: EntityId,
        path: PathBuf,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open && let Some(ix) = self.alone_tab(&path, cx) {
            self.activate(ix, window, cx);
            return;
        }
        let Some(from) = self.tab_with_page(page) else {
            return;
        };
        let Some(root) = project_of(&self.tabs[from], cx) else {
            return;
        };
        let has = |tab: &Tab| {
            let shown = tab.project.as_ref().map(|held| held.read(cx));
            shown.is_some_and(|held| !held.alone)
                && project_of(tab, cx).is_some_and(|its| arke_core::path::same(&its, &root))
        };
        if let Some(ix) = self.tabs.iter().position(has) {
            self.activate(ix, window, cx);
            self.point_active_at(path, open, window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let slide = cx
                .background_spawn(async move { arke_project::slide_file(&root) })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let opener = ws.tab_with_page(page).unwrap_or(ws.active);
                if let Some(slide) = slide {
                    ws.open_project_tab(opener, slide, window, cx);
                    ws.point_active_at(path, open, window, cx);
                }
            });
        })
        .detach();
    }

    fn point_active_at(
        &self,
        path: PathBuf,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.tabs.get(self.active);
        let pane = pane.and_then(|tab| tab.project.clone());
        if let Some(pane) = pane.filter(|pane| !pane.read(cx).alone) {
            pane.update(cx, |pane, cx| pane.show_item(path, open, window, cx));
        }
    }
}

/// Brings the tab that the checklist at `path` has to itself to the front, whichever window it is in.
/// Whether there is one.
fn come_to_checklist(path: &Path, cx: &mut App) -> bool {
    crate::app_windows::windows_last_used_first(cx)
        .into_iter()
        .any(|handle| {
            let shown = handle.update(cx, |ws, window, cx| {
                let Some(ix) = ws.alone_tab(path, cx) else {
                    return false;
                };
                ws.activate(ix, window, cx);
                crate::app_windows::bring_to_front(window, None);
                true
            });
            shown.unwrap_or(false)
        })
}

/// The folder of the project that `tab` shows.
fn project_of(tab: &Tab, cx: &App) -> Option<PathBuf> {
    tab.project.as_ref()?.read(cx).project_folder()
}

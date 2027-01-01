// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The same checklist can be open in the page of its project, in tabs and in windows of its own.
//! Before its file is copied they all save what was typed, and when it is deleted they all close.

use std::path::{Path, PathBuf};

use arke_project::Error;
use gpui::{App, Context, Entity, EntityId, Global, WeakEntity};

use super::{ProjectPane, Unsaved};

/// Every page of a project or a checklist in this Slide.
#[derive(Default)]
struct Pages(Vec<WeakEntity<ProjectPane>>);

impl Global for Pages {}

/// Takes the page being made in among the others.
pub(super) fn note_page(cx: &mut Context<ProjectPane>) {
    let page = cx.weak_entity();
    let pages = &mut cx.default_global::<Pages>().0;
    pages.retain(|page| page.upgrade().is_some());
    pages.push(page);
}

/// Every page but the one that asks, which is in use.
fn others(but: EntityId, cx: &App) -> Vec<Entity<ProjectPane>> {
    let pages = cx.try_global::<Pages>();
    let pages = pages.into_iter().flat_map(|pages| &pages.0);
    let pages = pages.filter_map(WeakEntity::upgrade);
    pages.filter(|page| page.entity_id() != but).collect()
}

/// What was typed in some checklists and is not saved yet, in any page.
pub(super) struct Typed(Vec<(EntityId, Unsaved)>);

impl Typed {
    /// Saves it. Nothing may be done with the files if that fails.
    pub(super) fn save(&mut self) -> Result<(), Error> {
        self.0.iter_mut().try_for_each(|(_, typed)| typed.save())
    }
}

impl ProjectPane {
    /// What is unsaved of the checklists at `paths`, or in these folders. [`Self::take_back`] is to
    /// have it again after it was saved.
    pub(super) fn typed_in(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) -> Typed {
        let mut out = Vec::new();
        let here = cx.entity_id();
        for page in others(here, cx) {
            let typed = page.update(cx, |page, cx| page.typed_here(paths, cx));
            out.extend(typed.map(|typed| (page.entity_id(), typed)));
        }
        out.extend(self.typed_here(paths, cx).map(|typed| (here, typed)));
        Typed(out)
    }

    fn typed_here(&mut self, paths: &[PathBuf], cx: &App) -> Option<Unsaved> {
        let is_there = paths.iter().any(|path| self.holds_open_list(path));
        is_there.then(|| self.unsaved(cx)).flatten()
    }

    /// Gives every page again what of it could not be saved.
    pub(super) fn take_back(&mut self, typed: Typed, cx: &mut Context<Self>) {
        let pages = others(cx.entity_id(), cx);
        for (from, typed) in typed.0 {
            if let Some(page) = pages.iter().find(|page| page.entity_id() == from) {
                page.update(cx, |page, cx| page.keep_refused(typed.tables, cx));
            } else {
                self.keep_refused(typed.tables, cx);
            }
        }
    }

    /// Closes the checklist at `path`, or those in that folder, wherever in this Slide they are
    /// open. What was typed is saved first, so that it is there if the item is brought back.
    pub(super) fn close_everywhere(&mut self, path: &Path, cx: &mut Context<Self>) {
        for page in others(cx.entity_id(), cx) {
            page.update(cx, |page, cx| page.close_here(path, cx));
        }
        self.close_here(path, cx);
    }

    fn close_here(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.holds_open_list(path) {
            return;
        }
        if let Some(left) = self.save_before_closing(cx) {
            left.save_later(cx);
        }
        self.leave_checklist(cx);
        if self.alone {
            close_tab_of(cx.entity_id(), cx);
        }
    }
}

/// Closes the tab, in whichever window, that shows the page and nothing else.
fn close_tab_of(page: EntityId, cx: &mut App) {
    // The page is in use until then.
    cx.defer(move |cx| {
        for window in crate::app_windows::windows_last_used_first(cx) {
            let _ = window.update(cx, |ws, window, cx| {
                if let Some(ix) = ws.tab_with_page(page) {
                    ws.close_tab(ix, window, cx);
                }
            });
        }
    });
}

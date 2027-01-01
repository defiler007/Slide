// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A PDF can own a new tab or cover the current tab until Back. Leaving the viewer calls
//! [`PdfView::release`] so the viewer's GPU textures are freed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use arke_core::pdf_annots::{PdfComment, PdfMark};
use gpui::{
    AnyElement, App, ClickEvent, Context, DispatchPhase, Entity, EventEmitter, FocusHandle,
    Focusable, HitboxBehavior, MouseButton, MouseDownEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, SharedString, Subscription, Window, actions, anchored, canvas, deferred, div,
    prelude::*,
};

actions!(
    pdf,
    [
        PdfRotateLeft,
        PdfRotateRight,
        PdfNextMatch,
        PdfPrevMatch,
        PdfFirstPage,
        PdfLastPage,
        PdfPrevPage,
        PdfNextPage,
        PdfZoomIn,
        PdfZoomOut,
        PdfResetZoom,
        PdfGoToPage,
        PdfFitWidth,
        PdfFitPage,
        PdfCopyText,
        PdfUndoMark,
        PdfHighlight,
        PdfOutline
    ]
);
use arke_core::Location;
use gpui_pdf::{Highlight, NormRect, OpenExternalFn, PdfEvent, PdfStyle, PdfView};

use super::{Renames, Tab, Workspace, home};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, Dialog, DialogButtons, MenuRow, error_line};
use crate::explorer::{
    MenuConfirm, MenuDismiss, MenuDown, MenuEnd, MenuHome, MenuLeft, MenuRight, MenuUp,
};
use crate::net_dialog::{field, label};
use crate::page_filter::{FilterPage, FilterTarget, SearchBox, SearchBoxEvent};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

mod ribbon;
mod save_ocr;

/// The viewer a PDF tab owns, and the file it shows.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent states of one tab"
)]
pub(super) struct PdfPane {
    pub(super) path: PathBuf,
    /// Where the PDF is, if `path` is a copy of it ([`note_copy`]).
    place: Option<PathBuf>,
    pub(super) view: Entity<PdfView>,
    /// Keyboard focus while this tab is shown, so workspace keys such as Ctrl+P still run.
    focus: FocusHandle,
    comments: Vec<PdfComment>,
    comments_open: bool,
    annots_loaded: bool,
    annots_serial: u64,
    /// Password that opened an encrypted file, kept only while the tab is open so annotations
    /// can be read. Never logged or saved.
    password: Option<String>,
    password_dialog: Option<Entity<PdfPasswordDialog>>,
    search: Entity<PdfSearch>,
    _events: Subscription,
    password_events: Option<Subscription>,
    _search_events: Subscription,
    _controls: Subscription,
    _search_focus: [Subscription; 2],
    /// This tab was opened for the PDF, not over a folder being browsed.
    own_tab: bool,
    /// Why the last print or save didn't work, shown above the pages.
    print_error: Option<String>,
    /// Where the recognized text was saved, shown above the pages.
    saved_note: Option<String>,
    /// The question whether to save the recognized text is open, with the keyboard here.
    save_ask: Option<FocusHandle>,
    /// Native-text probe and user-started OCR for this tab.
    ocr: PdfOcrState,
    ocr_cancel: Option<Arc<AtomicBool>>,
    ocr_job: Option<u64>,
    ocr_progress: Option<Arc<crate::shell::OpProgress>>,
    ocr_serial: u64,
    /// Right-click menu, in window coordinates.
    menu: Option<Point<Pixels>>,
    /// Keyboard focus while the right-click menu is open.
    menu_focus: FocusHandle,
    /// Whether the open menu has taken the keyboard this time.
    menu_keys: bool,
    /// The row the arrow keys are on, if any.
    menu_row: Option<usize>,
    /// Where the open menu is scrolled to, in a window too low for it.
    menu_scroll: gpui::ScrollHandle,
}

/// OCR availability for the open PDF. The ribbon button is shown only for [`Self::NoText`]
/// and [`Self::Failed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PdfOcrState {
    /// Probe still running, or the document is not ready.
    Unknown,
    /// At least one page has a native text layer.
    HasText,
    /// No native text; the user can start OCR.
    NoText,
    /// OCR is running.
    Running { done: usize, total: usize },
    /// OCR finished; search and copy use the new layer, which can be saved in the file.
    Done,
    /// The new layer is being saved.
    Saving,
    /// OCR finished and found no text.
    Empty,
    /// Models failed to load or a page failed; the button stays so the user can retry.
    Failed,
}

/// Title-row search for a PDF tab: typing finds text in the open document.
struct PdfSearch {
    search: Entity<SearchBox>,
}

impl FilterPage for PdfSearch {
    fn filter_target(&self) -> Option<FilterTarget> {
        Some(FilterTarget::Items)
    }

    fn search_scope(&self) -> (Icon, SharedString) {
        // The tab already names the document. Keep the entire box usable at its minimum width.
        (Icon::Preview, SharedString::default())
    }

    fn search_placeholder(&self, _: &App) -> SharedString {
        t!("pdf.search").into_owned().into()
    }

    fn search_box(&self) -> Option<Entity<SearchBox>> {
        Some(self.search.clone())
    }
}

enum PdfZoom {
    In,
    Out,
    Reset,
}

/// Last PDF path a test asked to print. Tests skip the Windows print dialog.
#[cfg(test)]
pub(crate) static PDF_PRINT_FOR_TEST: parking_lot::Mutex<Option<PathBuf>> =
    parking_lot::Mutex::new(None);

/// The PDFs in archives that a copy was made of to show them: that copy, by its key, and where the
/// PDF itself is. The copy keeps the name that it was made with.
#[derive(Default)]
struct Copies(HashMap<String, PathBuf>);

impl gpui::Global for Copies {}

/// The file at `copy` was made to show the PDF at `place`, which is in an archive.
pub(crate) fn note_copy(copy: &Path, place: PathBuf, cx: &mut gpui::App) {
    let copies = &mut cx.default_global::<Copies>().0;
    copies.insert(arke_core::path::key(copy), place);
}

/// What is shown as a copy goes along where `renames` says that it is now.
pub(super) fn copies_follow(renames: &Renames, cx: &mut gpui::App) {
    if cx.has_global::<Copies>() {
        for place in cx.global_mut::<Copies>().0.values_mut() {
            if let Some(now) = renames.rebased(place) {
                *place = now;
            }
        }
    }
}

fn place_of_copy(path: &Path, cx: &gpui::App) -> Option<PathBuf> {
    let copies = cx.try_global::<Copies>()?;
    copies.0.get(&arke_core::path::key(path)).cloned()
}

/// A `.pdf` on this PC's file system: not in an archive, not on a server or a phone.
pub(crate) fn disk_pdf(path: &Path) -> bool {
    !arke_core::site::off_disk(path)
        && !arke_core::archive_path::in_archive(path)
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

/// Whether activating this PDF opens it in the current tab instead of the default program.
pub(crate) fn opens_in_place(path: &Path, cx: &gpui::App) -> bool {
    disk_pdf(path)
        && crate::settings::SettingsStore::try_global(cx)
            .is_none_or(|store| store.read(cx).settings.pdf_in_app)
}

fn pdf_style() -> PdfStyle {
    PdfStyle {
        bg: theme::paper().into(),
        border: theme::line().into(),
        placeholder_bg: theme::surface().into(),
        placeholder_fg: theme::text_muted().into(),
        header_fg: theme::text().into(),
        header_muted: theme::text_muted().into(),
    }
}

impl PdfPane {
    /// A dialog over the pages waits for an answer.
    fn asks(&self) -> bool {
        self.password_dialog.is_some() || self.save_ask.is_some()
    }

    /// Text recognized in this tab is only here, or is on its way.
    fn has_unsaved_text(&self, cx: &App) -> bool {
        let view = self.view.read(cx);
        match self.ocr {
            PdfOcrState::Running { .. } | PdfOcrState::Done | PdfOcrState::Saving => true,
            // The pages before the one that failed.
            PdfOcrState::Failed => (0..view.reader_state().pages)
                .any(|page| view.page_text(page).is_some_and(|text| !text.is_empty())),
            PdfOcrState::Unknown
            | PdfOcrState::HasText
            | PdfOcrState::NoText
            | PdfOcrState::Empty => false,
        }
    }

    /// Where the PDF is, for showing: one in an archive is open as a copy.
    pub(super) fn shown_path(&self) -> &Path {
        self.place.as_ref().unwrap_or(&self.path)
    }

    pub(super) fn title(&self) -> String {
        let path = self.shown_path();
        path.file_name().map_or_else(
            || path.to_string_lossy().into_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    }
}

impl Workspace {
    /// Opens `path` in a PDF tab after tab `opener`, or brings the tab already showing it forward,
    /// with what the file has now.
    pub(crate) fn open_pdf_tab(
        &mut self,
        opener: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.tabs.iter().position(|tab| {
            tab.pdf
                .as_ref()
                .is_some_and(|pdf| arke_core::path::key(&pdf.path) == arke_core::path::key(&path))
        }) {
            self.activate(ix, window, cx);
            self.reread_pdf(ix, cx);
            return;
        }
        self.add_pdf_tab(opener, path, window, cx);
    }

    /// Shows the file of PDF tab `ix` as it is now, if it changed since it was read. Text that was
    /// recognized and not saved belongs to the pages as they were: those stay, and the tab says so.
    fn reread_pdf(&self, ix: usize, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get(ix).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        let view = pdf.view.clone();
        let shown = view.read(cx).source_bytes();
        if shown.is_none() && view.read(cx).load_error().is_none() {
            // It is being read right now.
            return;
        }
        let path = pdf.path.clone();
        cx.spawn(async move |this, cx| {
            let changed = cx
                .background_executor()
                .spawn(async move {
                    let now = std::fs::read(&path).ok()?;
                    shown.is_none_or(|shown| *shown != now).then_some(now)
                })
                .await;
            let Some(now) = changed else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let Some(pdf) = this
                    .tabs
                    .iter_mut()
                    .find_map(|tab| tab.pdf.as_mut().filter(|pdf| pdf.view == view))
                else {
                    return;
                };
                if pdf.has_unsaved_text(cx) {
                    pdf.print_error = Some(t!("pdf.changed_unsaved_text").into_owned());
                } else {
                    // Asked again once the new pages are there (`on_pdf_event`): no recognition
                    // can start on the old ones meanwhile.
                    pdf.ocr = PdfOcrState::Unknown;
                    pdf.ocr_serial = pdf.ocr_serial.wrapping_add(1);
                    pdf.print_error = None;
                    pdf.saved_note = None;
                    let password = pdf.password.clone().unwrap_or_default();
                    view.update(cx, |view, cx| view.replace_bytes(now, password, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens `path` in a PDF tab after tab `opener`, whether another shows it already or not.
    pub(super) fn add_pdf_tab(
        &mut self,
        opener: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = self.tabs.get(opener) else {
            return;
        };
        let at = self.child_slot(opener, parent.id);
        // The child has an independent Back step to its origin. In particular, the parent
        // of an extracted PDF is a cache directory, not the archive the user was browsing.
        let origin = parent.view().read(cx);
        let page = origin.page();
        let folder = origin
            .display_path()
            .or_else(|| {
                path.parent()
                    .filter(|p| !p.starts_with(self.services.remotes.cache_dir()))
            })
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or_else(home, Path::to_path_buf);
        let child = self.make_pane(folder, None, std::time::Instant::now(), window, cx);
        child.view.update(cx, |e, _| e.set_page(page));
        let at = self.put_tab(Tab::new(child), self.slot_at(at));
        self.attach_pdf(at, path.clone(), window, cx);
        if let Some(pdf) = self.tabs.get_mut(at).and_then(|tab| tab.pdf.as_mut()) {
            pdf.own_tab = true;
            self.remember_opened_pdf(&path, cx);
        }
        self.activate(at, window, cx);
        cx.notify();
    }

    /// Use the originating tab even if another tab already shows this file.
    pub(super) fn open_pdf_here(
        &mut self,
        ix: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .tabs
            .get(ix)
            .is_some_and(|tab| tab.view().read(cx).locked)
        {
            self.open_pdf_tab(ix, path, window, cx);
            return;
        }
        let stepped = self.attach_pdf(ix, path.clone(), window, cx);
        if self.tabs.get(ix).is_some_and(Tab::is_pdf) {
            self.remember_opened_pdf(&path, cx);
        }
        self.activate(ix, window, cx);
        if stepped {
            self.note_navigation(self.active_view().entity_id(), cx);
        }
    }

    /// The pane already stepped off the document. Drop only its viewer, not the history.
    pub(super) fn dismiss_pdf(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs[ix].is_pdf() {
            self.release_pdf_at(ix, window, cx);
            self.tabs[ix].pdf = None;
            if ix == self.active {
                self.focus_active(window, cx);
            }
            cx.notify();
        }
    }

    /// Puts a PDF viewer on tab `ix`. Returns whether this was a new history step. Also for one
    /// that only comes back (Back, a restored session), so it isn't added to the recent files.
    pub(super) fn attach_pdf(
        &mut self,
        ix: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !disk_pdf(&path) || ix >= self.tabs.len() {
            return false;
        }
        self.release_pdf_at(ix, window, cx);
        if let Some(tab) = self.tabs.get_mut(ix) {
            tab.project = None;
        }
        let pane = self.tabs[ix].view();
        self.pages.close_owned_by(pane.entity_id());
        let stepped = pane.update(cx, |e, _| e.enter_pdf(&path));
        let outside = self.opens_outside(path.clone(), window);
        let view = cx.new(|cx| PdfView::new(path.clone(), Rc::new(pdf_style), Rc::new(|| 1.0), cx));
        view.update(cx, |view, _| {
            view.use_host_controls();
            view.set_on_open_external(outside);
        });
        let events = cx.subscribe_in(&view, window, Self::on_pdf_event);
        // Only redraw the workspace when a control changes, not for every rasterized page.
        let mut previous = view.read(cx).reader_state();
        let controls = cx.observe(&view, move |_, view, cx| {
            let state = view.read(cx).reader_state();
            if previous != state {
                previous = state;
                cx.notify();
            }
        });
        let search = cx.new(|cx| {
            let pdf = cx.weak_entity();
            let box_ = cx.new(|cx| SearchBox::new(pdf, window, cx));
            PdfSearch { search: box_ }
        });
        let search_box = search.read(cx).search.clone();
        let search_events = cx.subscribe_in(&search_box, window, Self::on_pdf_search);
        let input = search_box.read(cx).focus_handle(cx);
        let search_focus = [
            cx.on_focus(&input, window, |_, _, cx| cx.notify()),
            cx.on_blur(&input, window, |_, _, cx| cx.notify()),
        ];
        let place = place_of_copy(&path, cx);
        if let Some(tab) = self.tabs.get_mut(ix) {
            tab.pdf = Some(PdfPane {
                path,
                place,
                view,
                focus: cx.focus_handle(),
                comments: Vec::new(),
                comments_open: false,
                annots_loaded: false,
                annots_serial: 0,
                password: None,
                password_dialog: None,
                search,
                _events: events,
                password_events: None,
                _search_events: search_events,
                _controls: controls,
                _search_focus: search_focus,
                own_tab: false,
                print_error: None,
                saved_note: None,
                save_ask: None,
                ocr: PdfOcrState::Unknown,
                ocr_cancel: None,
                ocr_job: None,
                ocr_progress: None,
                ocr_serial: 0,
                menu: None,
                menu_focus: cx.focus_handle(),
                menu_keys: false,
                menu_row: None,
                menu_scroll: gpui::ScrollHandle::new(),
            });
        }
        self.probe_pdf_text(ix, cx);
        self.load_pdf_annots(ix, cx);
        stepped
    }

    /// Opens the PDF at `path` in another program.
    fn opens_outside(&self, path: PathBuf, window: &Window) -> OpenExternalFn {
        let shell = Arc::clone(&self.services.shell);
        let owner = crate::explorer::Explorer::owner_from(window);
        Rc::new(move |_, _| {
            let path = path.clone();
            let shell = Arc::clone(&shell);
            crate::explorer::spawn_thread("pdf-open-external", move || {
                let opened = if shell.opens_with_arke(&path) {
                    shell.choose_app(&path, owner)
                } else {
                    shell.open(&path, None)
                };
                if let Err(error) = opened {
                    log::warn!("could not open {} outside: {error}", path.display());
                }
            });
        })
    }

    /// The PDFs open go along where `renames` says that their files are now. One moved off this
    /// PC's disks stays as it was opened: nothing here can read it there.
    pub(super) fn pdfs_follow(
        &mut self,
        renames: &Renames,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        for ix in 0..self.tabs.len() {
            let Some(pdf) = &mut self.tabs[ix].pdf else {
                continue;
            };
            if let Some(place) = &mut pdf.place {
                if let Some(now) = renames.rebased(place) {
                    *place = now;
                    cx.notify();
                }
                continue;
            }
            let now = renames.rebased(&pdf.path);
            let Some(now) = now.filter(|now| !arke_core::site::off_disk(now)) else {
                continue;
            };
            let outside = self.opens_outside(now.clone(), window);
            let tab = &mut self.tabs[ix];
            let Some(pdf) = tab.pdf.as_mut() else {
                continue;
            };
            pdf.view
                .update(cx, |view, _| view.set_on_open_external(outside));
            let was = Location::Pdf(std::mem::replace(&mut pdf.path, now.clone()));
            for pane in &tab.panes {
                pane.view.update(cx, |e, _| {
                    if e.display_location().as_ref() == Some(&was) {
                        e.set_document(Location::Pdf(now.clone()));
                    }
                });
            }
            cx.notify();
        }
    }

    /// Puts an opened PDF on the recent folders list (Ctrl+T, the path bar) and on Windows'
    /// recent files, as opening an archive as a folder already does.
    fn remember_opened_pdf(&self, path: &Path, cx: &mut Context<Self>) {
        crate::settings::SettingsStore::global(cx).update(cx, |s, _| {
            s.state.remember(path, s.settings.remember_folders);
        });
        let path = path.to_path_buf();
        let shell = Arc::clone(&self.services.shell);
        crate::explorer::spawn_thread("pdf-recent", move || {
            shell.record_recent(&path);
        });
    }

    fn on_pdf_event(
        &mut self,
        view: &Entity<PdfView>,
        event: &PdfEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self
            .tabs
            .iter()
            .position(|tab| tab.pdf.as_ref().is_some_and(|pdf| pdf.view == *view))
        else {
            return;
        };
        match event {
            PdfEvent::LockChanged => {
                let locked = view.read(cx).is_locked();
                let wrong = view.read(cx).unlock_failed();
                if locked {
                    self.show_pdf_password(ix, wrong, window, cx);
                } else if let Some(pdf) = self.tabs.get_mut(ix).and_then(|tab| tab.pdf.as_mut()) {
                    // The password field goes: its keyboard is the PDF's now.
                    if pdf.password_dialog.take().is_some() && ix == self.active {
                        window.focus(&pdf.focus, cx);
                    }
                    pdf.password_events = None;
                    pdf.annots_loaded = false;
                    pdf.ocr = PdfOcrState::Unknown;
                }
                if !view.read(cx).is_locked() {
                    self.probe_pdf_text(ix, cx);
                    self.load_pdf_annots(ix, cx);
                }
            }
            PdfEvent::LoadFailed => {
                if let Some(pdf) = self.tabs.get_mut(ix).and_then(|tab| tab.pdf.as_mut()) {
                    pdf.password_dialog = None;
                    pdf.password_events = None;
                }
            }
            PdfEvent::FieldClicked { .. } => {}
        }
        cx.notify();
    }

    fn show_pdf_password(
        &mut self,
        ix: usize,
        wrong: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self
            .tabs
            .get(ix)
            .and_then(|tab| tab.pdf.as_ref())
            .map(PdfPane::title)
        else {
            return;
        };
        let dialog = cx.new(|cx| PdfPasswordDialog::new(name, wrong, window, cx));
        // A tab in the background asks once it comes forward (see `pdf_focus`).
        if ix == self.active {
            window.focus(&dialog.read(cx).password.focus_handle(cx), cx);
        }
        let events = cx.subscribe_in(&dialog, window, Self::on_pdf_password);
        if let Some(pdf) = self.tabs.get_mut(ix).and_then(|tab| tab.pdf.as_mut()) {
            pdf.password_dialog = Some(dialog);
            pdf.password_events = Some(events);
        }
    }

    fn on_pdf_password(
        &mut self,
        dialog: &Entity<PdfPasswordDialog>,
        event: &PdfPasswordEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.tabs.iter().position(|tab| {
            tab.pdf
                .as_ref()
                .and_then(|pdf| pdf.password_dialog.as_ref())
                .is_some_and(|open| open == dialog)
        }) else {
            return;
        };
        match event {
            PdfPasswordEvent::Submit(password) => {
                if let Some(pdf) = self.tabs.get_mut(ix).and_then(|tab| tab.pdf.as_mut()) {
                    pdf.password = Some(password.clone());
                    pdf.view
                        .update(cx, |view, cx| view.unlock(password.clone(), cx));
                }
            }
            PdfPasswordEvent::Closed => {
                if let Some(pdf) = self.tabs.get_mut(ix).and_then(|tab| tab.pdf.as_mut()) {
                    pdf.password_dialog = None;
                    pdf.password_events = None;
                }
                self.leave_locked_pdf(ix, window, cx);
            }
        }
        cx.notify();
    }

    /// The password isn't given: back to what was there before the PDF. One that can't go
    /// anywhere stays, with its Unlock button, rather than closing the window.
    fn leave_locked_pdf(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else {
            return;
        };
        if tab.pdf.as_ref().is_some_and(|pdf| pdf.own_tab) && self.tabs.len() > 1 {
            self.close_tab(ix, window, cx);
            return;
        }
        let view = tab.view().clone();
        if ix == self.active {
            self.focus_active(window, cx);
        }
        if view.read(cx).can_go(true) {
            view.update(cx, |e, cx| e.go_back(&crate::explorer::GoBack, window, cx));
        }
    }

    fn load_pdf_annots(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get(ix).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        if pdf.annots_loaded {
            return;
        }
        let path = pdf.path.clone();
        let password = pdf.password.clone().unwrap_or_default();
        let view = pdf.view.clone();
        let Some(tab) = self.tabs.get_mut(ix) else {
            return;
        };
        let Some(pdf_tab) = tab.pdf.as_mut() else {
            return;
        };
        pdf_tab.annots_serial = pdf_tab.annots_serial.wrapping_add(1);
        let serial = pdf_tab.annots_serial;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(&path).unwrap_or_default();
                    arke_core::pdf_annots::read(&bytes, &password)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.apply_pdf_annots(&view, serial, loaded.0, loaded.1, cx);
            });
        })
        .detach();
    }

    fn apply_pdf_annots(
        &mut self,
        view: &Entity<PdfView>,
        serial: u64,
        marks: Vec<PdfMark>,
        comments: Vec<PdfComment>,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = self
            .tabs
            .iter_mut()
            .find_map(|tab| tab.pdf.as_mut().filter(|pdf| pdf.view == *view))
        else {
            return;
        };
        if pdf.annots_serial != serial || view.read(cx).is_locked() {
            return;
        }
        pdf.comments = comments;
        pdf.annots_loaded = true;
        let highlights: Vec<Highlight> = marks
            .into_iter()
            .enumerate()
            .map(|(i, mark)| Highlight {
                id: i as u64 + 1,
                page: mark.page,
                quote: String::new(),
                occurrence: 0,
                color: gpui::Rgba {
                    r: mark.r,
                    g: mark.g,
                    b: mark.b,
                    a: 1.,
                }
                .into(),
                region: Some(NormRect {
                    x: mark.x,
                    y: mark.y,
                    w: mark.w,
                    h: mark.h,
                }),
            })
            .collect();
        view.update(cx, |view, cx| view.set_highlights(highlights, cx));
        cx.notify();
    }

    /// The PDF the active tab shows, if it is a PDF tab.
    pub(super) fn pdf_open(&self) -> bool {
        self.tabs.get(self.active).is_some_and(Tab::is_pdf)
    }

    /// Ctrl+wheel over the PDF zooms instead of scrolling, as in the file list.
    fn pdf_zoom_capture(cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let target = this;
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture
                        || !e.modifiers.control
                        || e.modifiers.alt
                        || !hitbox.contains(&e.position)
                        || !hitbox.should_handle_scroll(window)
                    {
                        return;
                    }
                    let notches = match e.delta {
                        ScrollDelta::Lines(p) => p.y,
                        ScrollDelta::Pixels(p) => f32::from(p.y) / 48.,
                    };
                    if notches == 0. {
                        return;
                    }
                    target.update(cx, |ws, cx| {
                        let Some(pdf) = ws.tabs.get(ws.active).and_then(|tab| tab.pdf.as_ref())
                        else {
                            return;
                        };
                        if pdf.asks() || pdf.view.read(cx).is_locked() {
                            return;
                        }
                        let view = pdf.view.clone();
                        view.update(cx, |v, cx| {
                            if notches > 0. {
                                v.zoom_in(cx);
                            } else {
                                v.zoom_out(cx);
                            }
                        });
                    });
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// Title and icon of tab `ix` when it is a PDF tab.
    pub(super) fn pdf_title(&self, ix: usize) -> Option<(String, Icon)> {
        self.tabs
            .get(ix)
            .and_then(|tab| tab.pdf.as_ref())
            .map(|pdf| (pdf.title(), Icon::Preview))
    }

    /// The PDF the active tab shows can scroll further to that side.
    pub(super) fn pdf_scrolls_sideways(&self, toward_start: bool, cx: &App) -> bool {
        self.pdf_view_any(cx)
            .is_some_and(|view| view.read(cx).can_scroll_sideways(toward_start))
    }

    /// Focus handle of the PDF the active tab shows.
    pub(super) fn pdf_focus(&self, cx: &App) -> Option<FocusHandle> {
        let pdf = self.tabs.get(self.active)?.pdf.as_ref()?;
        Some(match (&pdf.password_dialog, &pdf.save_ask) {
            (Some(dialog), _) => dialog.read(cx).password.focus_handle(cx),
            (None, Some(ask)) => ask.clone(),
            (None, None) => pdf.focus.clone(),
        })
    }

    /// Draws the active tab's PDF viewer, with the same title row and tab strip as the other
    /// pages that replace the panes.
    #[expect(
        clippy::too_many_lines,
        reason = "PDF page, ribbon, password and reader keys"
    )]
    pub(super) fn render_pdf_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pdf = self.tabs.get(self.active)?.pdf.as_ref()?;
        let comments_open = pdf.comments_open;
        let comments = pdf.comments.clone();
        let view = pdf.view.clone();
        let focus = pdf.focus.clone();
        let title = pdf.title();
        let locked = view.read(cx).is_locked();
        let password = pdf.password_dialog.clone();
        // Tabs in the title bar: the window's title row already has the tabs and the window
        // buttons (`title_bar.rs`).
        let in_title = Self::tabs_in_title(cx);
        let top_bar = (!in_title).then(|| {
            let middle = Self::page_title_middle(
                title,
                Icon::Preview,
                self.pdf_search_box(window, cx),
                ["pdf-drag", "pdf-drag-end"],
                &cx.entity().downgrade(),
                window,
                cx,
            );
            div()
                .id("pdf-title-row")
                .debug_selector(|| "pdf-title-row".to_owned())
                .h(theme::h_bar())
                .flex_none()
                .flex()
                .items_center()
                .gap(theme::s_2())
                .pr(theme::s_8())
                .children(Self::page_lead(cx))
                .children(middle)
                .children(self.page_caption(window, cx).into_iter().map(|caption| {
                    div()
                        .debug_selector(|| "pdf-caption".to_owned())
                        .child(caption)
                }))
        });
        let toolbar = self.pdf_ribbon(pdf, window, cx);
        let mut body = div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(div().flex_1().min_w_0().min_h_0().child(view));
        if comments_open {
            body = body.child(Self::pdf_comments_panel(&comments, cx));
        }
        let mut page = div()
            .id("pdf-page")
            .debug_selector(|| "pdf-page".to_owned())
            .key_context("PdfPage")
            .a11y(gpui::Role::Group, pdf.title())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.open_pdf_menu(ev.position, cx);
                }),
            )
            .capture_key_down(cx.listener(Self::pdf_reader_key))
            .on_action(cx.listener(|this, _: &PdfRotateLeft, _, cx| this.pdf_rotate(false, cx)))
            .on_action(cx.listener(|this, _: &PdfRotateRight, _, cx| this.pdf_rotate(true, cx)))
            .on_action(cx.listener(|this, _: &PdfNextMatch, window, cx| {
                this.pdf_match(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfPrevMatch, window, cx| {
                this.pdf_match(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfFirstPage, window, cx| {
                this.pdf_go(0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfLastPage, window, cx| {
                this.pdf_go(usize::MAX, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfPrevPage, window, cx| {
                this.pdf_turn(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfNextPage, window, cx| {
                this.pdf_turn(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfZoomIn, window, cx| {
                this.pdf_zoom(PdfZoom::In, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfZoomOut, window, cx| {
                this.pdf_zoom(PdfZoom::Out, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfResetZoom, window, cx| {
                this.pdf_zoom(PdfZoom::Reset, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfGoToPage, window, cx| {
                this.pdf_edit_page(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfFitWidth, window, cx| {
                this.pdf_fit(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfFitPage, window, cx| {
                this.pdf_fit(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfCopyText, window, cx| {
                this.pdf_copy(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfUndoMark, window, cx| {
                this.pdf_undo_mark(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfHighlight, window, cx| {
                this.pdf_highlight(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PdfOutline, window, cx| {
                this.pdf_outline(window, cx);
            }))
            .child(Self::pdf_zoom_capture(cx))
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .children(top_bar)
            .children(self.tab_strip_under_bar(window, cx))
            .child(toolbar)
            .children(pdf.print_error.clone().map(|error| {
                div()
                    .debug_selector(|| "pdf-print-error".to_owned())
                    .flex_none()
                    .px(theme::s_8())
                    .py(theme::s_4())
                    .child(error_line(error))
            }))
            .children(pdf.saved_note.clone().map(|note| {
                div()
                    .debug_selector(|| "pdf-saved-note".to_owned())
                    .flex_none()
                    .px(theme::s_8())
                    .py(theme::s_4())
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(note)
            }))
            .child(body);
        if let Some(dialog) = password {
            page = page.child(dialog);
        } else if let Some(ask) = &pdf.save_ask {
            page = page.child(save_ocr::dialog(ask, self.is_temporary(&pdf.path), cx));
        } else if locked {
            page = page.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme::paper())
                    .child(
                        Button::new("pdf-unlock", t!("pdf.unlock").into_owned()).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.ask_pdf_password(window, cx);
                            }),
                        ),
                    ),
            );
        }
        Some(page.into_any_element())
    }

    fn pdf_comments_panel(comments: &[PdfComment], cx: &mut Context<Self>) -> AnyElement {
        let mut list = div()
            .id("pdf-comments")
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .p(theme::s_8())
            .w(theme::scaled_px(260.))
            .h_full()
            .border_l_1()
            .border_color(theme::line())
            .bg(theme::surface())
            .overflow_y_scroll();
        if comments.is_empty() {
            list = list.child(
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(t!("pdf.no_comments").into_owned()),
            );
        }
        for (i, comment) in comments.iter().enumerate() {
            let page = comment.page;
            let heading = if comment.author.is_empty() {
                t!("pdf.comment_on_page", page = page + 1).into_owned()
            } else {
                format!(
                    "{} · {}",
                    comment.author,
                    t!("pdf.comment_on_page", page = page + 1)
                )
            };
            let text = if comment.text.is_empty() {
                t!("pdf.comment_empty").into_owned()
            } else {
                comment.text.clone()
            };
            list = list.child(
                div()
                    .id(("pdf-comment", i))
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .p(theme::s_8())
                    .rounded(theme::r_8())
                    .bg(theme::paper())
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.go_pdf_page(page, cx);
                    }))
                    .child(
                        div()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_muted())
                            .child(heading),
                    )
                    .child(div().text_size(theme::fs_13()).child(text)),
            );
        }
        list.into_any_element()
    }

    fn toggle_pdf_comments(&mut self, cx: &mut Context<Self>) {
        if let Some(pdf) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.pdf.as_mut())
        {
            pdf.comments_open = !pdf.comments_open;
            cx.notify();
        }
    }

    fn go_pdf_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(pdf) = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref()) {
            pdf.view.update(cx, |view, cx| view.go_to_page(page, cx));
        }
    }

    /// Whether the PDF title search has the keyboard.
    pub(super) fn pdf_search_focused(&self, window: &Window, cx: &App) -> bool {
        self.tabs
            .get(self.active)
            .and_then(|tab| tab.pdf.as_ref())
            .is_some_and(|pdf| pdf.search.read(cx).search.read(cx).is_focused(window, cx))
    }

    /// Ctrl+F on a PDF: the title search box takes the keyboard.
    pub(super) fn focus_pdf_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(search) = self
            .tabs
            .get(self.active)
            .and_then(|tab| tab.pdf.as_ref())
            .map(|pdf| pdf.search.read(cx).search.clone())
        else {
            return false;
        };
        search.update(cx, |search, cx| search.focus(window, cx));
        true
    }

    fn on_pdf_search(
        &mut self,
        search: &Entity<SearchBox>,
        event: &SearchBoxEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = self.tabs.iter().find_map(|tab| {
            tab.pdf
                .as_ref()
                .filter(|pdf| pdf.search.read(cx).search == *search)
        }) else {
            return;
        };
        let view = pdf.view.clone();
        let focus = pdf.focus.clone();
        match event {
            SearchBoxEvent::Changed => {
                let query = search.read(cx).query(cx);
                view.update(cx, |view, cx| view.set_search_query(query, cx));
            }
            SearchBoxEvent::Confirm => {
                view.update(cx, gpui_pdf::PdfView::next_match);
            }
            SearchBoxEvent::ToList { select_first } => {
                if !select_first {
                    view.update(cx, gpui_pdf::PdfView::close_search);
                }
                window.focus(&focus, cx);
            }
            SearchBoxEvent::Entered | SearchBoxEvent::Options => {}
        }
        cx.notify();
    }

    fn ask_pdf_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ix = self.active;
        self.show_pdf_password(ix, false, window, cx);
        cx.notify();
    }

    /// Opens the password dialog on the active PDF tab, as a locked file does.
    #[cfg(test)]
    pub(crate) fn ask_pdf_password_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_pdf_password(window, cx);
    }

    pub(super) fn print_open_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        let path = pdf.path.clone();
        let password = pdf.password.clone().unwrap_or_default();
        let view = pdf.view.clone();
        #[cfg(test)]
        let print = {
            *PDF_PRINT_FOR_TEST.lock() = Some(path.clone());
            let _ = (window, password);
            move || std::fs::metadata(&path).map(drop)
        };
        #[cfg(not(test))]
        let print = {
            let owner = crate::explorer::Explorer::owner_from(window);
            move || {
                crate::platform::sys::print_pdf_file(&path, &password, owner)
                    .inspect_err(|error| log::warn!("could not print {}: {error}", path.display()))
            }
        };
        self.set_pdf_print_error(&view, None, cx);
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("pdf-print", move || {
            let _ = tx.send(print().map_err(|error| error.to_string()));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(error)) = rx.recv_async().await {
                let _ = this.update(cx, |this, cx| {
                    let text = t!("pdf.print_failed", error = error).into_owned();
                    this.set_pdf_print_error(&view, Some(text), cx);
                });
            }
        })
        .detach();
    }

    /// The line above the pages about a print that didn't work, or none.
    fn set_pdf_print_error(
        &mut self,
        view: &Entity<PdfView>,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(pdf) = self
            .tabs
            .iter_mut()
            .find_map(|tab| tab.pdf.as_mut().filter(|pdf| pdf.view == *view))
        {
            pdf.print_error = error;
            pdf.saved_note = None;
            cx.notify();
        }
    }

    fn pdf_view_any(&self, cx: &App) -> Option<Entity<PdfView>> {
        let pdf = self.tabs.get(self.active)?.pdf.as_ref()?;
        if pdf.asks() || pdf.view.read(cx).is_locked() {
            return None;
        }
        Some(pdf.view.clone())
    }

    fn pdf_view_typing(&self, window: &Window, cx: &App) -> Option<Entity<PdfView>> {
        let pdf = self.tabs.get(self.active)?.pdf.as_ref()?;
        if pdf.asks() || pdf.view.read(cx).is_locked() {
            return None;
        }
        if pdf.search.read(cx).search.read(cx).is_focused(window, cx) {
            return None;
        }
        Some(pdf.view.clone())
    }

    fn pdf_rotate(&mut self, right: bool, cx: &mut Context<Self>) {
        if let Some(view) = self.pdf_view_any(cx) {
            view.update(cx, |v, cx| v.rotate(right, cx));
        }
    }

    fn pdf_match(&mut self, previous: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_view_any(cx) else {
            return;
        };
        view.update(
            cx,
            if previous {
                PdfView::prev_match
            } else {
                PdfView::next_match
            },
        );
    }

    fn pdf_go(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.pdf_view_typing(window, cx) {
            view.update(cx, |v, cx| v.go_to_page(page, cx));
        }
    }

    fn pdf_turn(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_view_typing(window, cx) else {
            return;
        };
        view.update(
            cx,
            if next {
                PdfView::next_page
            } else {
                PdfView::prev_page
            },
        );
    }

    fn pdf_zoom(&mut self, zoom: PdfZoom, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_view_typing(window, cx) else {
            return;
        };
        view.update(
            cx,
            match zoom {
                PdfZoom::In => PdfView::zoom_in,
                PdfZoom::Out => PdfView::zoom_out,
                PdfZoom::Reset => PdfView::reset_zoom,
            },
        );
    }

    fn pdf_edit_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.pdf_view_typing(window, cx) {
            view.update(cx, |v, cx| v.edit_page(window, cx));
        }
    }

    fn pdf_fit(&mut self, width: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_view_typing(window, cx) else {
            return;
        };
        view.update(
            cx,
            if width {
                PdfView::fit_width
            } else {
                PdfView::fit_page
            },
        );
    }

    /// Native-text probe: cheap glyph walk, no raster, no model load.
    fn probe_pdf_text(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get_mut(ix).and_then(|tab| tab.pdf.as_mut()) else {
            return;
        };
        pdf.ocr_serial = pdf.ocr_serial.wrapping_add(1);
        let serial = pdf.ocr_serial;
        let view = pdf.view.clone();
        cx.spawn(async move |this, cx| {
            let ready = loop {
                let snapshot = this
                    .update(cx, |_, cx| {
                        let view = view.read(cx);
                        (
                            view.document(),
                            view.reader_state().pages,
                            view.is_locked(),
                            view.load_error().is_some(),
                        )
                    })
                    .ok();
                let Some((doc, pages, locked, failed)) = snapshot else {
                    return;
                };
                if failed || locked {
                    return;
                }
                if let Some(doc) = doc {
                    if pages == 0 {
                        return;
                    }
                    break doc;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
            };
            let has_text = cx
                .background_executor()
                .spawn(async move { crate::pdf_ocr::document_has_text(&ready) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(pdf) = this
                    .tabs
                    .iter_mut()
                    .find_map(|tab| tab.pdf.as_mut().filter(|pdf| pdf.view == view))
                else {
                    return;
                };
                if pdf.ocr_serial != serial {
                    return;
                }
                if matches!(pdf.ocr, PdfOcrState::Unknown) {
                    pdf.ocr = if has_text {
                        PdfOcrState::HasText
                    } else {
                        PdfOcrState::NoText
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn pdf_ocr_state(&self) -> Option<PdfOcrState> {
        self.tabs
            .get(self.active)
            .and_then(|tab| tab.pdf.as_ref())
            .map(|pdf| pdf.ocr)
    }

    fn pdf_ocr_click(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.start_pdf_ocr(cx);
    }

    pub(crate) fn start_pdf_ocr(&mut self, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        if !matches!(pdf.ocr, PdfOcrState::NoText | PdfOcrState::Failed) {
            return;
        }
        let view = pdf.view.clone();
        let Some(doc) = view.read(cx).document() else {
            return;
        };
        let pages = view.read(cx).reader_state().pages;
        if pages == 0 {
            return;
        }
        let current = view.read(cx).current_page();
        let cancel = Arc::new(AtomicBool::new(false));
        let name = pdf
            .path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        let (job, progress) = crate::op_center::OpCenter::begin(cx, "op.ocr", Some((name, 1)));
        progress.set_work_total(pages as u64, false);
        if let Some(pdf) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.pdf.as_mut())
        {
            if let Some(prev) = pdf.ocr_cancel.replace(Arc::clone(&cancel)) {
                prev.store(true, Ordering::Relaxed);
            }
            if let Some(prev) = pdf.ocr_progress.replace(Arc::clone(&progress)) {
                prev.request_cancel();
            }
            if let Some(prev) = pdf.ocr_job.replace(job) {
                crate::op_center::OpCenter::finish::<&str>(
                    cx,
                    prev,
                    "op.ocr",
                    &Ok(crate::shell::OpOutcome::Cancelled),
                );
            }
            pdf.ocr_serial = pdf.ocr_serial.wrapping_add(1);
            pdf.ocr = PdfOcrState::Running {
                done: 0,
                total: pages,
            };
        }
        let serial = self
            .tabs
            .get(self.active)
            .and_then(|tab| tab.pdf.as_ref())
            .map_or(0, |pdf| pdf.ocr_serial);
        cx.notify();
        cx.spawn(async move |this, cx| {
            run_pdf_ocr(
                this,
                cx,
                view,
                doc,
                pages,
                current,
                OcrRun {
                    cancel,
                    progress,
                    serial,
                },
            )
            .await;
        })
        .detach();
    }

    fn finish_pdf_ocr(
        &mut self,
        view: &Entity<PdfView>,
        serial: u64,
        state: PdfOcrState,
        cx: &mut Context<Self>,
    ) {
        if let Some(pdf) = self
            .tabs
            .iter_mut()
            .find_map(|tab| tab.pdf.as_mut().filter(|pdf| pdf.view == *view))
            && pdf.ocr_serial == serial
        {
            pdf.ocr = state;
            pdf.ocr_cancel = None;
            pdf.ocr_progress = None;
            if let Some(job) = pdf.ocr_job.take() {
                let result = match state {
                    PdfOcrState::Failed => Err("OCR failed"),
                    PdfOcrState::Done | PdfOcrState::Empty => Ok(crate::shell::OpOutcome::Done),
                    _ => Ok(crate::shell::OpOutcome::Cancelled),
                };
                crate::op_center::OpCenter::finish(cx, job, "op.ocr", &result);
            }
            cx.notify();
        }
    }

    fn open_pdf_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(pdf) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.pdf.as_mut())
        else {
            return;
        };
        if pdf.asks() || pdf.view.read(cx).is_locked() {
            return;
        }
        pdf.menu = Some(at);
        pdf.menu_row = None;
        pdf.menu_scroll = gpui::ScrollHandle::new();
        cx.notify();
    }

    pub(super) fn close_pdf_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(pdf) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.pdf.as_mut())
            && pdf.menu.take().is_some()
        {
            pdf.menu_row = None;
            cx.notify();
        }
    }

    /// The open menu takes the keyboard the first time it is drawn, and gives it back to the
    /// PDF once it closes (unless what it ran put the keyboard elsewhere).
    pub(super) fn sync_pdf_menu_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.pdf.as_mut())
        else {
            return;
        };
        if pdf.menu.is_some() {
            if !pdf.menu_keys {
                pdf.menu_keys = true;
                window.focus(&pdf.menu_focus, cx);
            }
        } else if std::mem::take(&mut pdf.menu_keys) {
            pdf.menu_row = None;
            let search = pdf.search.read(cx).search.read(cx).is_focused(window, cx);
            if let Some(ask) = &pdf.save_ask {
                window.focus(ask, cx);
            } else if !search {
                window.focus(&pdf.focus, cx);
            }
        }
    }

    pub(super) fn pdf_menu_open(&self) -> bool {
        self.tabs
            .get(self.active)
            .and_then(|tab| tab.pdf.as_ref())
            .is_some_and(|pdf| pdf.menu.is_some())
    }

    /// The PDF right-click menu, drawn over the window at the click.
    pub(super) fn render_pdf_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pdf = self.tabs.get(self.active)?.pdf.as_ref()?;
        let at = pdf.menu?;
        if pdf.asks() || pdf.view.read(cx).is_locked() {
            return None;
        }
        Some(Self::pdf_context_menu(
            at,
            pdf.ocr,
            pdf.view.read(cx).reader_state(),
            pdf.menu_row,
            pdf.menu_focus.clone(),
            &pdf.menu_scroll,
            window,
            cx,
        ))
    }

    #[expect(clippy::too_many_lines, reason = "PDF reader context menu rows")]
    fn pdf_menu_items(
        ocr: PdfOcrState,
        state: gpui_pdf::ReaderState,
        cx: &App,
    ) -> Vec<PdfMenuItem> {
        let shown = |id| crate::commands::key_now(id, cx);
        let first = state.page == 0;
        let last = state.pages == 0 || state.page + 1 >= state.pages;
        let mut items = vec![
            PdfMenuItem {
                id: "pdf-menu-copy",
                icon: Icon::Copy,
                label: t!("pdf.copy_text").into_owned(),
                disabled: !state.has_selection,
                shortcut: shown("pdf_copy_text").or_else(|| shown("copy")),
                pick: PdfMenuPick::Copy,
            },
            PdfMenuItem {
                id: "pdf-menu-find",
                icon: Icon::Search,
                label: t!("pdf.find").into_owned(),
                disabled: false,
                shortcut: shown("focus_filter"),
                pick: PdfMenuPick::Find,
            },
        ];
        if matches!(ocr, PdfOcrState::NoText | PdfOcrState::Failed) {
            items.push(PdfMenuItem {
                id: "pdf-menu-ocr",
                icon: Icon::Ocr,
                label: t!("pdf.ocr").into_owned(),
                disabled: false,
                shortcut: None,
                pick: PdfMenuPick::Ocr,
            });
        }
        if matches!(ocr, PdfOcrState::Done | PdfOcrState::Saving) {
            items.push(PdfMenuItem {
                id: "pdf-menu-ocr-save",
                icon: Icon::Ocr,
                label: t!("pdf.ocr_save").into_owned(),
                disabled: ocr == PdfOcrState::Saving,
                shortcut: None,
                pick: PdfMenuPick::SaveOcr,
            });
        }
        items.extend([
            PdfMenuItem {
                id: "pdf-menu-print",
                icon: Icon::Print,
                label: t!("pdf.print").into_owned(),
                disabled: false,
                shortcut: shown("print_pdf"),
                pick: PdfMenuPick::Print,
            },
            PdfMenuItem {
                id: "pdf-menu-external",
                icon: Icon::External,
                label: t!("pdf.open_external").into_owned(),
                disabled: false,
                shortcut: None,
                pick: PdfMenuPick::External,
            },
            PdfMenuItem {
                id: "pdf-menu-zoom-in",
                icon: Icon::ZoomIn,
                label: t!("pdf.zoom_in").into_owned(),
                disabled: false,
                shortcut: shown("pdf_zoom_in"),
                pick: PdfMenuPick::ZoomIn,
            },
            PdfMenuItem {
                id: "pdf-menu-zoom-out",
                icon: Icon::ZoomOut,
                label: t!("pdf.zoom_out").into_owned(),
                disabled: false,
                shortcut: shown("pdf_zoom_out"),
                pick: PdfMenuPick::ZoomOut,
            },
            PdfMenuItem {
                id: "pdf-menu-fit-page",
                icon: Icon::FitPage,
                label: t!("pdf.fit_page").into_owned(),
                disabled: false,
                shortcut: shown("pdf_fit_page"),
                pick: PdfMenuPick::FitPage,
            },
            PdfMenuItem {
                id: "pdf-menu-rotate-left",
                icon: Icon::RotateLeft,
                label: t!("pdf.rotate_left").into_owned(),
                disabled: false,
                shortcut: shown("pdf_rotate_left"),
                pick: PdfMenuPick::RotateLeft,
            },
            PdfMenuItem {
                id: "pdf-menu-rotate-right",
                icon: Icon::RotateRight,
                label: t!("pdf.rotate_right").into_owned(),
                disabled: false,
                shortcut: shown("pdf_rotate_right"),
                pick: PdfMenuPick::RotateRight,
            },
            PdfMenuItem {
                id: "pdf-menu-prev",
                icon: Icon::DoubleChevron,
                label: t!("preview.prev_page").into_owned(),
                disabled: first,
                shortcut: shown("pdf_prev_page"),
                pick: PdfMenuPick::Prev,
            },
            PdfMenuItem {
                id: "pdf-menu-next",
                icon: Icon::ChevronRight,
                label: t!("preview.next_page").into_owned(),
                disabled: last,
                shortcut: shown("pdf_next_page"),
                pick: PdfMenuPick::Next,
            },
        ]);
        items
    }

    fn pdf_menu_enabled(items: &[PdfMenuItem]) -> Vec<usize> {
        items
            .iter()
            .enumerate()
            .filter_map(|(ix, item)| (!item.disabled).then_some(ix))
            .collect()
    }

    fn pdf_menu_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        let items = Self::pdf_menu_items(pdf.ocr, pdf.view.read(cx).reader_state(), cx);
        let enabled = Self::pdf_menu_enabled(&items);
        if enabled.is_empty() {
            return;
        }
        let current = pdf
            .menu_row
            .and_then(|row| enabled.iter().position(|&ix| ix == row));
        let next = match (current, forward) {
            (None, true) => 0,
            (None, false) => enabled.len() - 1,
            (Some(at), true) => (at + 1) % enabled.len(),
            (Some(at), false) => (at + enabled.len() - 1) % enabled.len(),
        };
        if let Some(pdf) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.pdf.as_mut())
        {
            pdf.menu_row = Some(enabled[next]);
            pdf.menu_scroll.scroll_to_item(enabled[next]);
        }
        cx.notify();
    }

    fn pdf_menu_edge(&mut self, end: bool, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        let items = Self::pdf_menu_items(pdf.ocr, pdf.view.read(cx).reader_state(), cx);
        let enabled = Self::pdf_menu_enabled(&items);
        let row = if end {
            enabled.last().copied()
        } else {
            enabled.first().copied()
        };
        if let Some(pdf) = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.pdf.as_mut())
        {
            pdf.menu_row = row;
            if let Some(row) = row {
                pdf.menu_scroll.scroll_to_item(row);
            }
        }
        cx.notify();
    }

    fn pdf_menu_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf) = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref()) else {
            return;
        };
        let Some(row) = pdf.menu_row else {
            return;
        };
        let items = Self::pdf_menu_items(pdf.ocr, pdf.view.read(cx).reader_state(), cx);
        let Some(pick) = items
            .get(row)
            .filter(|item| !item.disabled)
            .map(|item| item.pick)
        else {
            return;
        };
        self.close_pdf_menu(cx);
        self.run_pdf_menu_pick(pick, window, cx);
    }

    fn run_pdf_menu_pick(
        &mut self,
        pick: PdfMenuPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            PdfMenuPick::Copy => self.pdf_copy(window, cx),
            PdfMenuPick::Find => {
                self.focus_pdf_search(window, cx);
            }
            PdfMenuPick::Ocr => self.start_pdf_ocr(cx),
            PdfMenuPick::SaveOcr => self.ask_save_ocr(window, cx),
            PdfMenuPick::Print => self.print_open_pdf(window, cx),
            PdfMenuPick::External => {
                if let Some(view) = self
                    .tabs
                    .get(self.active)
                    .and_then(|tab| tab.pdf.as_ref())
                    .map(|pdf| pdf.view.clone())
                {
                    view.update(cx, |v, cx| v.open_external(window, cx));
                }
            }
            PdfMenuPick::ZoomIn => self.pdf_zoom(PdfZoom::In, window, cx),
            PdfMenuPick::ZoomOut => self.pdf_zoom(PdfZoom::Out, window, cx),
            PdfMenuPick::FitPage => self.pdf_fit(false, window, cx),
            PdfMenuPick::RotateLeft => self.pdf_rotate(false, cx),
            PdfMenuPick::RotateRight => self.pdf_rotate(true, cx),
            PdfMenuPick::Prev => self.pdf_turn(false, window, cx),
            PdfMenuPick::Next => self.pdf_turn(true, window, cx),
        }
    }

    fn pdf_context_menu(
        at: Point<Pixels>,
        ocr: PdfOcrState,
        state: gpui_pdf::ReaderState,
        menu_row: Option<usize>,
        menu_focus: FocusHandle,
        menu_scroll: &gpui::ScrollHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = Self::pdf_menu_items(ocr, state, cx);
        let mut panel = div()
            .id("pdf-menu")
            .debug_selector(|| "pdf-menu".to_owned())
            .role(gpui::Role::Menu)
            .occlude()
            .w(theme::menu_min_w())
            .max_h(window.viewport_size().height - theme::s_8() * 2.)
            .overflow_y_scroll()
            .track_scroll(menu_scroll)
            .py(theme::menu_inset())
            .flex()
            .flex_col()
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_menu())
            .key_context("ContextMenu")
            .track_focus(&menu_focus)
            .on_action(cx.listener(|this, _: &MenuUp, _, cx| this.pdf_menu_step(false, cx)))
            .on_action(cx.listener(|this, _: &MenuDown, _, cx| this.pdf_menu_step(true, cx)))
            .on_action(cx.listener(|this, _: &MenuHome, _, cx| this.pdf_menu_edge(false, cx)))
            .on_action(cx.listener(|this, _: &MenuEnd, _, cx| this.pdf_menu_edge(true, cx)))
            .on_action(|_: &MenuLeft, _, _| {})
            .on_action(|_: &MenuRight, _, _| {})
            .on_action(cx.listener(|this, _: &MenuConfirm, window, cx| {
                this.pdf_menu_confirm(window, cx);
            }))
            .on_action(cx.listener(|this, _: &MenuDismiss, _, cx| {
                this.close_pdf_menu(cx);
            }));
        for (ix, item) in items.into_iter().enumerate() {
            let pick = item.pick;
            panel = panel.child(
                MenuRow::new(item.id, item.label)
                    .icon(item.icon)
                    .disabled(item.disabled)
                    .highlighted(menu_row == Some(ix))
                    .when_some(
                        item.shortcut.filter(|key| !key.is_empty()),
                        MenuRow::shortcut,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_pdf_menu(cx);
                        this.run_pdf_menu_pick(pick, window, cx);
                    })),
            );
        }
        div()
            .id("pdf-menu-layer")
            .absolute()
            .inset_0()
            .child(
                deferred(
                    anchored()
                        .position(gpui::point(gpui::px(0.), gpui::px(0.)))
                        .child(
                            div()
                                .id("pdf-menu-scrim")
                                .debug_selector(|| "pdf-menu-scrim".to_owned())
                                .w(window.viewport_size().width)
                                .h(window.viewport_size().height)
                                .occlude()
                                .on_any_mouse_down(cx.listener(
                                    |this, _: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.close_pdf_menu(cx);
                                    },
                                )),
                        ),
                )
                .with_priority(1),
            )
            .child(
                deferred(
                    anchored()
                        .position(at)
                        .snap_to_window_with_margin(theme::s_8())
                        .child(panel),
                )
                .with_priority(2),
            )
            .into_any_element()
    }

    fn pdf_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_view_typing(window, cx) else {
            return;
        };
        if let Some(text) = view.read(cx).selected_text() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    fn pdf_undo_mark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.pdf_view_typing(window, cx) {
            view.update(cx, PdfView::undo_mark);
        }
    }

    fn pdf_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.pdf_view_typing(window, cx) {
            view.update(cx, PdfView::toggle_select_mode);
        }
    }

    fn pdf_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.pdf_view_typing(window, cx) {
            view.update(cx, PdfView::toggle_toc);
        }
    }

    pub(super) fn pdf_find_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.pdf_open() {
            return false;
        }
        self.focus_pdf_search(window, cx)
    }

    /// Frees the GPU textures of the PDF tab at `ix`, if it is one. The tab itself stays.
    pub(super) fn release_pdf_at(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = self.tabs.get_mut(ix).and_then(|tab| tab.pdf.as_mut()) else {
            return;
        };
        if let Some(cancel) = pdf.ocr_cancel.clone() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(progress) = pdf.ocr_progress.take() {
            progress.request_cancel();
        }
        if let Some(job) = pdf.ocr_job.take() {
            crate::op_center::OpCenter::finish::<&str>(
                cx,
                job,
                "op.ocr",
                &Ok(crate::shell::OpOutcome::Cancelled),
            );
        }
        pdf.ocr_cancel = None;
        pdf.menu = None;
        pdf.menu_keys = false;
        pdf.menu_row = None;
        let view = pdf.view.clone();
        view.update(cx, |view, cx| view.release(window, cx));
    }

    /// Frees every PDF tab's GPU textures (the window is closing).
    pub(super) fn release_all_pdfs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for ix in 0..self.tabs.len() {
            self.release_pdf_at(ix, window, cx);
        }
    }
}

/// A command on the PDF right-click menu.
#[derive(Clone, Copy)]
enum PdfMenuPick {
    Copy,
    Find,
    Ocr,
    SaveOcr,
    Print,
    External,
    ZoomIn,
    ZoomOut,
    FitPage,
    RotateLeft,
    RotateRight,
    Prev,
    Next,
}

/// One row of the PDF right-click menu.
struct PdfMenuItem {
    id: &'static str,
    icon: Icon,
    label: String,
    disabled: bool,
    shortcut: Option<String>,
    pick: PdfMenuPick,
}

/// Cancel flag, operations progress, and the serial of one OCR pass.
struct OcrRun {
    cancel: Arc<AtomicBool>,
    progress: Arc<crate::shell::OpProgress>,
    serial: u64,
}

impl OcrRun {
    fn stopped(&self) -> bool {
        crate::pdf_ocr::cancelled(&self.cancel) || self.progress.cancel.load(Ordering::Relaxed)
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "OCR workers, page results, and the operations job"
)]
async fn run_pdf_ocr(
    this: gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    view: Entity<PdfView>,
    doc: Arc<gpui_pdf::Document>,
    pages: usize,
    current: usize,
    run: OcrRun,
) {
    let serial = run.serial;
    if cx
        .background_executor()
        .spawn(async { crate::pdf_ocr::engine().map(|_| ()) })
        .await
        .is_err()
    {
        let _ = this.update(cx, |this, cx| {
            this.finish_pdf_ocr(&view, serial, PdfOcrState::Failed, cx);
        });
        return;
    }
    if run.stopped() {
        let _ = this.update(cx, |this, cx| {
            this.finish_pdf_ocr(&view, serial, PdfOcrState::NoText, cx);
        });
        return;
    }
    let order = crate::pdf_ocr::page_order(pages, current);
    let workers = crate::pdf_ocr::worker_count();
    let (tx, rx) = flume::unbounded();
    let queue = Arc::new(parking_lot::Mutex::new(order.into_iter()));
    for _ in 0..workers {
        let doc = Arc::clone(&doc);
        let cancel = Arc::clone(&run.cancel);
        let progress = Arc::clone(&run.progress);
        let queue = Arc::clone(&queue);
        let tx = tx.clone();
        cx.background_executor()
            .spawn(async move {
                crate::pdf_ocr::worker_started();
                loop {
                    if crate::pdf_ocr::cancelled(&cancel) || progress.cancel.load(Ordering::Relaxed)
                    {
                        break;
                    }
                    let Some(page) = queue.lock().next() else {
                        break;
                    };
                    if crate::pdf_ocr::cancelled(&cancel) || progress.cancel.load(Ordering::Relaxed)
                    {
                        break;
                    }
                    let result = crate::pdf_ocr::ocr_page(&doc, page);
                    if crate::pdf_ocr::cancelled(&cancel) || progress.cancel.load(Ordering::Relaxed)
                    {
                        break;
                    }
                    if tx.send((page, result)).is_err() {
                        break;
                    }
                }
                crate::pdf_ocr::worker_finished();
            })
            .detach();
    }
    drop(tx);
    let mut done = 0usize;
    let mut failed = false;
    let mut found = false;
    while let Ok((page, result)) = rx.recv_async().await {
        if run.stopped() {
            break;
        }
        match result {
            Ok(text) => {
                found |= !text.is_empty();
                let _ = this.update(cx, |_, cx| {
                    view.update(cx, |view, cx| view.install_page_text(page, text, cx));
                });
            }
            Err(error) => {
                log::warn!("PDF OCR page {page}: {error}");
                failed = true;
            }
        }
        done += 1;
        run.progress.done.fetch_add(1, Ordering::Relaxed);
        run.progress.add_work_done(1);
        let _ = this.update(cx, |this, cx| {
            if let Some(pdf) = this
                .tabs
                .iter_mut()
                .find_map(|tab| tab.pdf.as_mut().filter(|pdf| pdf.view == view))
                && pdf.ocr_serial == serial
            {
                pdf.ocr = PdfOcrState::Running { done, total: pages };
                cx.notify();
            }
        });
    }
    if run.stopped() {
        let _ = this.update(cx, |this, cx| {
            this.finish_pdf_ocr(&view, serial, PdfOcrState::NoText, cx);
        });
        return;
    }
    let state = ocr_end(failed, found);
    let _ = this.update(cx, |this, cx| {
        this.finish_pdf_ocr(&view, serial, state, cx);
    });
}

/// How an OCR pass that wasn't stopped ends. A page that failed has no text, so the button stays
/// for another try; the pages that worked keep theirs.
const fn ocr_end(failed: bool, found: bool) -> PdfOcrState {
    if failed {
        PdfOcrState::Failed
    } else if found {
        PdfOcrState::Done
    } else {
        PdfOcrState::Empty
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PdfPasswordEvent {
    Submit(String),
    Closed,
}

struct PdfPasswordDialog {
    name: String,
    wrong: bool,
    focus: FocusHandle,
    password: Entity<TextInput>,
    _input: Subscription,
}

impl EventEmitter<PdfPasswordEvent> for PdfPasswordDialog {}

impl Focusable for PdfPasswordDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PdfPasswordDialog {
    fn new(name: String, wrong: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_masked(true, cx);
            input
        });
        let input = cx.subscribe_in(&password, window, Self::on_input);
        Self {
            name,
            wrong,
            focus: cx.focus_handle(),
            password,
            _input: input,
        }
    }

    fn on_input(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Confirm => self.submit(window, cx),
            InputEvent::Cancel => cx.emit(PdfPasswordEvent::Closed),
            InputEvent::Changed => {
                if std::mem::take(&mut self.wrong) {
                    cx.notify();
                }
            }
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let password = self.password.read(cx).text().to_owned();
        if password.is_empty() {
            window.focus(&self.password.focus_handle(cx), cx);
            return;
        }
        self.password.update(cx, |input, cx| input.set_text("", cx));
        cx.emit(PdfPasswordEvent::Submit(password));
    }
}

impl gpui::Render for PdfPasswordDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        Dialog::new("pdf-password", t!("pdf.password_title").into_owned())
            .scrolls()
            .appear(!self.wrong)
            .focus_scope(&self.focus)
            .on_dismiss(cx.listener(|_, _: &gpui::MouseDownEvent, _, cx| {
                cx.emit(PdfPasswordEvent::Closed);
            }))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .child(t!("pdf.password_intro", name = self.name.clone()).into_owned()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .child(label(t!("pdf.password").into_owned()))
                    .child(field(&self.password, window, cx)),
            )
            .when(self.wrong, |d| {
                d.child(error_line(t!("pdf.password_wrong").into_owned()))
            })
            .buttons(DialogButtons::new(
                Button::new("pdf-password-cancel", t!("confirm.cancel").into_owned()).on_click(
                    cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PdfPasswordEvent::Closed)),
                ),
                Button::new("pdf-password-ok", t!("pdf.unlock").into_owned()).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.submit(window, cx)),
                ),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{PdfOcrState, disk_pdf, ocr_end};
    use std::path::Path;

    #[test]
    fn ocr_with_a_failed_page_can_be_tried_again() {
        assert_eq!(ocr_end(true, true), PdfOcrState::Failed);
        assert_eq!(ocr_end(false, true), PdfOcrState::Done);
        assert_eq!(ocr_end(false, false), PdfOcrState::Empty);
    }

    #[test]
    fn only_pdfs_on_the_disk_open_in_a_tab() {
        assert!(disk_pdf(Path::new(r"C:\docs\report.pdf")));
        assert!(disk_pdf(Path::new(r"C:\docs\Report.PDF")));
        assert!(!disk_pdf(Path::new(r"C:\docs\report.txt")));
        assert!(!disk_pdf(Path::new(
            r"archive://C:/docs/pack.zip!/inner.pdf"
        )));
        assert!(!disk_pdf(Path::new("sftp://host/docs/report.pdf")));
    }
}

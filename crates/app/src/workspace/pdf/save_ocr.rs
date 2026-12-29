// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! "Save recognized text": asks whether to change the PDF itself or to make a copy, and saves.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::archive_path::{holding_file, in_archive};
use arke_core::path::{shown_name, shown_text};
use arke_core::pdf_text_layer::{PageLayer, TextRun};
use arke_core::site::off_disk;
use gpui::{AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Window, div, prelude::*};
use gpui_pdf::PdfView;

use super::{PdfOcrState, PdfPane, home};
use crate::components::{Button, Dialog, DialogButtons, error_line};
use crate::pdf_ocr_save::{SaveTo, save};
use crate::shell::{KnownFolder, PlaceKind, Shell};
use crate::workspace::Workspace;

/// The question, with a warning about what overwriting may do to the file. One that is
/// `temporary` can't be overwritten to any use, and says so.
pub(super) fn dialog(
    focus: &FocusHandle,
    temporary: bool,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let note = if temporary {
        div()
            .debug_selector(|| "pdf-ocr-save-temporary".to_owned())
            .child(t!("remote.opened_copy").into_owned())
    } else {
        div()
            .debug_selector(|| "pdf-ocr-save-warning".to_owned())
            .child(error_line(t!("pdf.ocr_save_warning").into_owned()))
    };
    let mut buttons = DialogButtons::new(
        Button::new("pdf-ocr-save-cancel", t!("confirm.cancel").into_owned()).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| this.close_save_ocr(window, cx)),
        ),
        Button::new("pdf-ocr-save-copy", t!("pdf.ocr_save_copy").into_owned()).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.save_ocr(SaveTo::Copy, window, cx);
            }),
        ),
    );
    if !temporary {
        buttons = buttons.between(
            Button::new(
                "pdf-ocr-save-overwrite",
                t!("pdf.ocr_save_overwrite").into_owned(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.save_ocr(SaveTo::Original, window, cx);
            })),
        );
    }
    Dialog::new("pdf-ocr-save-ask", t!("pdf.ocr_save_title").into_owned())
        .scrolls()
        .alert(true)
        .message(t!("pdf.ocr_save_intro").into_owned())
        .focus_scope(focus)
        .on_dismiss(cx.listener(|this, _: &gpui::MouseDownEvent, window, cx| {
            this.close_save_ocr(window, cx);
        }))
        .child(note)
        .buttons(buttons)
        .into_any_element()
}

/// Where a copy goes of a PDF that isn't on this PC's disks itself. Background thread.
fn downloads(shell: &dyn Shell) -> PathBuf {
    let places = shell.load_places();
    let downloads = places
        .into_iter()
        .find(|place| place.kind == PlaceKind::Folder(KnownFolder::Downloads));
    downloads.map_or_else(home, |place| place.path)
}

/// What the note calls the `copy` of the PDF at `opened`: beside that its name says where it is.
fn told_name(copy: &Path, opened: &Path) -> String {
    if copy.parent() == opened.parent() {
        shown_name(copy)
    } else {
        shown_text(copy)
    }
}

/// The text layer of every page that has one.
fn layers(view: &PdfView) -> Vec<PageLayer> {
    (0..view.reader_state().pages)
        .filter_map(|page| {
            let text = view.page_text(page).filter(|text| !text.is_empty())?;
            let runs = text
                .runs()
                .map(|(text, at)| TextRun {
                    text: text.to_owned(),
                    x: at.x,
                    y: at.y,
                    w: at.w,
                    h: at.h,
                })
                .collect();
            Some(PageLayer { page, runs })
        })
        .collect()
}

impl Workspace {
    /// Whether the PDF at `path` is the copy made to open one that is in an archive or on a
    /// server: what is saved to it, or beside it, is lost.
    pub(super) fn is_temporary(&self, path: &Path) -> bool {
        path.starts_with(self.services.remotes.cache_dir())
    }

    /// The folder with the archive that the active tab's folder is in, unless that archive is
    /// itself on a server.
    fn beside_archive(&self, cx: &App) -> Option<PathBuf> {
        let pane = self.tabs.get(self.active)?.view().read(cx);
        let folder = pane.display_path().filter(|folder| in_archive(folder))?;
        let archive = holding_file(folder);
        let on_disk = !off_disk(&archive) && !self.is_temporary(&archive);
        archive.parent().filter(|_| on_disk).map(Path::to_path_buf)
    }

    fn active_pdf(&mut self) -> Option<&mut PdfPane> {
        self.tabs.get_mut(self.active)?.pdf.as_mut()
    }

    pub(super) fn ask_save_ocr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        if let Some(pdf) = self.active_pdf()
            && pdf.ocr == PdfOcrState::Done
            && !pdf.asks()
        {
            pdf.save_ask = Some(focus.clone());
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn ask_save_ocr_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pdf) = self.active_pdf() {
            pdf.ocr = PdfOcrState::Done;
        }
        self.ask_save_ocr(window, cx);
    }

    pub(super) fn close_save_ocr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pdf) = self.active_pdf()
            && pdf.save_ask.take().is_some()
        {
            let focus = pdf.focus.clone();
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(super) fn save_ocr(&mut self, to: SaveTo, window: &mut Window, cx: &mut Context<Self>) {
        self.close_save_ocr(window, cx);
        let open = self.tabs.get(self.active).and_then(|tab| tab.pdf.as_ref());
        let temporary = open.is_some_and(|pdf| self.is_temporary(&pdf.path));
        let to = if temporary { SaveTo::Copy } else { to };
        let beside = self.beside_archive(cx);
        let shell = Arc::clone(&self.services.shell);
        let Some(pdf) = self.active_pdf().filter(|pdf| pdf.ocr == PdfOcrState::Done) else {
            return;
        };
        let view = pdf.view.clone();
        let Some(opened) = view.read(cx).source_bytes() else {
            return;
        };
        pdf.ocr = PdfOcrState::Saving;
        pdf.print_error = None;
        pdf.saved_note = None;
        let path = pdf.path.clone();
        let password = pdf.password.clone().unwrap_or_default();
        let pages = layers(view.read(cx));
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("pdf-ocr-save", move || {
            let path = if temporary {
                let folder = beside.unwrap_or_else(|| downloads(&*shell));
                folder.join(path.file_name().unwrap_or_default())
            } else {
                path
            };
            let _ = tx.send(save(&path, &opened, &password, &pages, to));
        });
        cx.spawn(async move |this, cx| {
            let saved = rx.recv_async().await;
            let _ = this.update(cx, |this, cx| {
                let saved = saved.unwrap_or_else(|error| Err(error.to_string()));
                this.ocr_saved(&view, to, saved, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn ocr_saved(
        &mut self,
        view: &Entity<PdfView>,
        to: SaveTo,
        saved: Result<PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = self
            .tabs
            .iter_mut()
            .find_map(|tab| tab.pdf.as_mut().filter(|pdf| pdf.view == *view))
        else {
            return;
        };
        pdf.ocr = PdfOcrState::Done;
        match saved {
            Ok(_) if to == SaveTo::Original => {
                // The file has it now: nothing is left to save.
                pdf.ocr = PdfOcrState::HasText;
                pdf.saved_note = Some(t!("pdf.ocr_saved").into_owned());
            }
            Ok(path) => {
                let name = told_name(&path, &pdf.path);
                pdf.saved_note = Some(t!("pdf.ocr_saved_copy", name = name).into_owned());
            }
            Err(error) => {
                pdf.print_error = Some(t!("pdf.ocr_save_failed", error = error).into_owned());
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg_attr(not(windows), ignore = "written with Windows paths")]
    fn a_copy_in_another_folder_is_told_with_that() {
        let copy = Path::new(r"C:\docs\scan (OCR).pdf");
        let beside = told_name(copy, Path::new(r"C:\docs\scan.pdf"));
        assert_eq!(beside, "scan (OCR).pdf");
        let elsewhere = told_name(copy, Path::new(r"C:\cache\abc\scan.pdf"));
        assert_eq!(elsewhere, r"C:\docs\scan (OCR).pdf");
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Saves the text OCR found into the PDF it was found in, or into a copy beside it.
//! Everything here reads and writes files: background threads only.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::pdf_text_layer::{self, PageLayer};
use rust_i18n::t;

/// Where the recognized text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveTo {
    /// The file itself.
    Original,
    /// A new file beside it.
    Copy,
}

/// Adds `pages` to the PDF at `path`, whose content was `opened` when it was read. Returns the
/// file written.
pub(crate) fn save(
    path: &Path,
    opened: &Arc<Vec<u8>>,
    password: &str,
    pages: &[PageLayer],
    to: SaveTo,
) -> Result<PathBuf, String> {
    let changed = || -> Result<bool, String> {
        let now = std::fs::read(path).map_err(|e| e.to_string())?;
        Ok(now != **opened)
    };
    // The text belongs to the pages that were recognized, not to what is there by now.
    if to == SaveTo::Original && changed()? {
        return Err(t!("pdf.ocr_save_changed").into_owned());
    }
    let bytes = with_text(opened, password, pages).map_err(|error| {
        log::warn!("text not added to {}: {error}", path.display());
        t!("pdf.ocr_save_unsupported").into_owned()
    })?;
    match to {
        SaveTo::Original => {
            if changed()? {
                return Err(t!("pdf.ocr_save_changed").into_owned());
            }
            overwrite(path, &bytes).map_err(|e| e.to_string())?;
            Ok(path.to_path_buf())
        }
        SaveTo::Copy => write_copy(path, &bytes).map_err(|e| e.to_string()),
    }
}

/// The PDF with the text, read back to be sure that it opens and has it.
pub(crate) fn with_text(
    opened: &Arc<Vec<u8>>,
    password: &str,
    pages: &[PageLayer],
) -> Result<Vec<u8>, String> {
    let parse = |bytes: Arc<Vec<u8>>| {
        gpui_pdf::parse_with_password(bytes, password).map_err(|e| format!("{e:?}"))
    };
    let count = parse(Arc::clone(opened))?.pages().len();
    let bytes = pdf_text_layer::add(opened.to_vec(), password, pages).map_err(|e| e.to_string())?;
    let bytes = Arc::new(bytes);
    let doc = parse(Arc::clone(&bytes))?;
    if doc.pages().len() != count {
        return Err("the pages changed".to_owned());
    }
    let has_text = |layer: &&PageLayer| layer.runs.iter().any(|run| !run.text.trim().is_empty());
    let page = pages.iter().find(has_text).ok_or("no text")?.page;
    if gpui_pdf::extract_page_text(&doc, page).is_none_or(|text| text.is_empty()) {
        return Err("the text can't be read back".to_owned());
    }
    drop(doc);
    Ok(Arc::try_unwrap(bytes).unwrap_or_else(|shared| shared.to_vec()))
}

/// Always either the old file or the whole new one.
fn overwrite(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // A name of its own: no file of the user's has it.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let tmp = path.with_file_name(format!(".slide-{}-{now}.tmp", std::process::id()));
    let done = arke_core::fs::replace_file(path, &tmp, bytes);
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// `scan (OCR).pdf` beside `scan.pdf`, numbered when there is one already.
fn write_copy(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write as _;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    let mut tried = std::collections::HashSet::new();
    loop {
        let name = arke_core::path::unique_file_name(&format!("{stem} (OCR)"), &ext, |name| {
            tried.contains(name) || path.with_file_name(name).exists()
        });
        let copy = path.with_file_name(&name);
        let mut file = match std::fs::File::create_new(&copy) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                tried.insert(name.to_lowercase());
                continue;
            }
            file => file?,
        };
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = written {
            // Half a file is no copy.
            let _ = std::fs::remove_file(&copy);
            return Err(error);
        }
        return Ok(copy);
    }
}

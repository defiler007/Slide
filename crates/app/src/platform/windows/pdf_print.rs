// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Print a PDF from Slide: the Windows print dialog, then each page rasterized here and sent
//! to the printer. The default PDF app is not opened.

use std::path::Path;
use std::sync::Arc;

use windows::Win32::Foundation::{GetLastError, GlobalFree, HWND};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE, HDC,
    HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Controls::Dialogs::{
    PD_ALLPAGES, PD_HIDEPRINTTOFILE, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC,
    PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
};
use windows::core::PCWSTR;

use crate::shell::{OsError, ShellError, WindowRef};

/// The finest a page is rasterized for a printer.
const MAX_DPI: i32 = 600;

/// Shows the print dialog and prints `path`. `password` opens an encrypted file. Background
/// thread: the dialog pumps its own messages.
pub(crate) fn print_pdf_file(
    path: &Path,
    password: &str,
    owner: Option<WindowRef>,
) -> Result<(), ShellError> {
    debug_assert!(
        !arke_core::fs::is_ui_thread(),
        "print must not run on the UI thread"
    );
    let bytes = std::fs::read(path).map_err(ShellError::from)?;
    let doc = gpui_pdf::parse_with_password(Arc::new(bytes), password)
        .map_err(|e| ShellError::Os(OsError::new(0, format!("could not read PDF: {e:?}"))))?;
    let dims = gpui_pdf::page_dims(&doc);
    if dims.is_empty() {
        return Err(ShellError::Os(OsError::new(0, "the PDF has no pages")));
    }

    // SAFETY: initializes STA on this dedicated background thread; PrintDlg needs COM.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let result = print_pages(path, &doc, &dims, owner);
    if com.is_ok() {
        // SAFETY: pairs with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    result
}

fn print_pages(
    path: &Path,
    doc: &gpui_pdf::Document,
    dims: &[(f32, f32)],
    owner: Option<WindowRef>,
) -> Result<(), ShellError> {
    let pages = u16::try_from(dims.len()).unwrap_or(u16::MAX);
    let mut dialog = PRINTDLGW {
        lStructSize: size_of::<PRINTDLGW>() as u32,
        hwndOwner: owner.map_or_else(HWND::default, |w| HWND(w.raw() as *mut _)),
        Flags: PD_RETURNDC
            | PD_NOSELECTION
            | PD_HIDEPRINTTOFILE
            | PD_USEDEVMODECOPIESANDCOLLATE
            | PD_ALLPAGES,
        nFromPage: 1,
        nToPage: pages,
        nMinPage: 1,
        nMaxPage: pages,
        nCopies: 1,
        ..Default::default()
    };
    // SAFETY: dialog is a valid PRINTDLGW; PrintDlg writes the chosen DC into it.
    let accepted = unsafe { PrintDlgW(&raw mut dialog) };
    if !accepted.as_bool() {
        free_dialog(&dialog);
        return Ok(());
    }
    let hdc = dialog.hDC;
    if hdc.is_invalid() {
        free_dialog(&dialog);
        return Err(ShellError::Os(OsError::new(0, "the printer did not open")));
    }

    let printed = send_pages(path, doc, dims, hdc, &dialog);
    // SAFETY: hdc came from PrintDlg with PD_RETURNDC.
    let _ = unsafe { DeleteDC(hdc) };
    free_dialog(&dialog);
    printed
}

fn send_pages(
    path: &Path,
    doc: &gpui_pdf::Document,
    dims: &[(f32, f32)],
    hdc: HDC,
    dialog: &PRINTDLGW,
) -> Result<(), ShellError> {
    let name = path
        .file_name()
        .map_or_else(|| "PDF".into(), |n| n.to_string_lossy().into_owned());
    let wide_name = arke_core::wide(&name);
    let info = DOCINFOW {
        cbSize: i32::try_from(size_of::<DOCINFOW>()).unwrap_or(i32::MAX),
        lpszDocName: PCWSTR(wide_name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: hdc is the printer DC from PrintDlg; info lives for this call.
    if unsafe { StartDocW(hdc, &raw const info) } <= 0 {
        // SAFETY: only reads this thread's last error, which StartDoc set just now.
        return super::print_not_started(unsafe { GetLastError() });
    }

    let (first, last) = page_range(dialog, dims.len());
    let result = (first..=last).try_for_each(|page| print_one(doc, dims, hdc, page));
    if result.is_err() {
        // SAFETY: StartDoc succeeded; abort the job that failed partway.
        let _ = unsafe { AbortDoc(hdc) };
        return result;
    }
    // SAFETY: every StartPage was matched with EndPage.
    if unsafe { EndDoc(hdc) } <= 0 {
        return Err(ShellError::Os(OsError::new(
            0,
            "the printer did not finish",
        )));
    }
    Ok(())
}

fn print_one(
    doc: &gpui_pdf::Document,
    dims: &[(f32, f32)],
    hdc: HDC,
    page: usize,
) -> Result<(), ShellError> {
    let (page_w, page_h) = dims[page];
    if page_w <= 0.0 || page_h <= 0.0 {
        return Err(ShellError::Os(OsError::new(0, "a PDF page has no size")));
    }
    let caps = |index| {
        // SAFETY: hdc is the live printer DC for the duration of this page.
        unsafe { GetDeviceCaps(Some(hdc), index) }
    };
    let dpi_x = caps(LOGPIXELSX).max(72);
    let dpi_y = caps(LOGPIXELSY).max(72);
    let horz = caps(HORZRES).max(1);
    let vert = caps(VERTRES).max(1);

    let full_w = (page_w * dpi_x as f32 / 72.0).max(1.0);
    let full_h = (page_h * dpi_y as f32 / 72.0).max(1.0);
    let fit = (horz as f32 / full_w).min(vert as f32 / full_h).min(1.0);
    let dest_w = (full_w * fit).round().max(1.0) as i32;
    let dest_h = (full_h * fit).round().max(1.0) as i32;
    let dest_x = (horz - dest_w) / 2;
    let dest_y = (vert - dest_h) / 2;
    // The printer stretches the picture to `dest`: past 600 dpi a page only takes more memory
    // (over a gigabyte at 2400).
    let scale = (dpi_x.min(MAX_DPI) as f32 / 72.0) * fit;

    let image = gpui_pdf::render_page(doc, page, scale.max(0.1))
        .map_err(|e| ShellError::Os(OsError::new(0, e)))?;
    let size = image.size(0);
    let width = i32::try_from(u32::from(size.width)).unwrap_or(0);
    let height = i32::try_from(u32::from(size.height)).unwrap_or(0);
    let Some(bits) = image.as_bytes(0) else {
        return Err(ShellError::Os(OsError::new(0, "the page did not render")));
    };
    if width <= 0 || height <= 0 || bits.len() < (width as usize) * (height as usize) * 4 {
        return Err(ShellError::Os(OsError::new(0, "the page did not render")));
    }

    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    // SAFETY: hdc is the printer DC; StartPage begins this page.
    if unsafe { StartPage(hdc) } <= 0 {
        return Err(ShellError::Os(OsError::new(
            0,
            "the printer did not start a page",
        )));
    }
    // SAFETY: hdc is the printer DC.
    unsafe { SetStretchBltMode(hdc, HALFTONE) };
    // SAFETY: bits is a BGRA buffer of width*height pixels; info describes it.
    let drawn = unsafe {
        StretchDIBits(
            hdc,
            dest_x,
            dest_y,
            dest_w,
            dest_h,
            0,
            0,
            width,
            height,
            Some(bits.as_ptr().cast()),
            &raw const info,
            DIB_RGB_COLORS,
            SRCCOPY,
        )
    };
    // SAFETY: StartPage succeeded.
    let ended = unsafe { EndPage(hdc) };
    if drawn == 0 || ended <= 0 {
        return Err(ShellError::Os(OsError::new(
            0,
            "the printer did not draw a page",
        )));
    }
    Ok(())
}

fn page_range(dialog: &PRINTDLGW, pages: usize) -> (usize, usize) {
    if dialog.Flags.contains(PD_PAGENUMS) {
        let first = usize::from(dialog.nFromPage.max(1)).saturating_sub(1);
        let last = usize::from(dialog.nToPage.max(dialog.nFromPage)).saturating_sub(1);
        (
            first.min(pages.saturating_sub(1)),
            last.min(pages.saturating_sub(1)),
        )
    } else {
        (0, pages.saturating_sub(1))
    }
}

fn free_dialog(dialog: &PRINTDLGW) {
    if !dialog.hDevMode.is_invalid() {
        // SAFETY: hDevMode came from PrintDlg.
        let _ = unsafe { GlobalFree(Some(dialog.hDevMode)) };
    }
    if !dialog.hDevNames.is_invalid() {
        // SAFETY: hDevNames came from PrintDlg.
        let _ = unsafe { GlobalFree(Some(dialog.hDevNames)) };
    }
}

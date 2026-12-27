// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! OCR for scanned PDF pages: load the bundled ocrs models on first use, then
//! recognize a hayro RGB raster. Work stays off the UI thread.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use gpui_pdf::{Document, NormRect, PageText, render_page_rgb};
use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};
use rten::Model;
use sha2::{Digest, Sha256};

/// OCR raster resolution. ocrs reads this scan more accurately near 144 DPI than
/// at 180–300 DPI, where `i`/`l` and `f`/`t` start to swap.
const OCR_DPI: f32 = 144.0;
/// Longest intermediate raster side, so a poster-size page cannot allocate a
/// huge bitmap. The OCR image itself is then reduced to [`OCR_DPI`].
const MAX_SIDE: u32 = 3600;
/// Pages searched / OCR'd, matching PDF content-search.
pub(crate) const MAX_PAGES: usize = 300;

const DETECTION: &[u8] = include_bytes!("../assets/ocr/text-detection.onnx");
const RECOGNITION: &[u8] = include_bytes!("../assets/ocr/text-recognition.onnx");
const DETECTION_SHA256: &str = "a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe";
const RECOGNITION_SHA256: &str = "86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5";

static ENGINE: OnceLock<Result<OcrEngine, String>> = OnceLock::new();
static OCR_PAGES: AtomicUsize = AtomicUsize::new(0);
static OCR_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Load the engine once. Later calls reuse it. Never called until the user asks for OCR.
pub(crate) fn engine() -> Result<&'static OcrEngine, String> {
    ENGINE
        .get_or_init(load_engine)
        .as_ref()
        .map_err(Clone::clone)
}

/// Whether the models have been loaded in this process.
#[cfg(test)]
pub(crate) fn engine_loaded() -> bool {
    ENGINE.get().is_some()
}

/// Pages recognized since process start. Opening a scan must not bump this.
#[cfg(test)]
pub(crate) fn pages_recognized() -> usize {
    OCR_PAGES.load(Ordering::Relaxed)
}

/// OCR worker threads still running.
#[cfg(test)]
pub(crate) fn workers_running() -> usize {
    OCR_WORKERS.load(Ordering::Relaxed)
}

fn load_engine() -> Result<OcrEngine, String> {
    check_hash("text-detection.onnx", DETECTION, DETECTION_SHA256)?;
    check_hash("text-recognition.onnx", RECOGNITION, RECOGNITION_SHA256)?;
    let detection = Model::load_static_slice(DETECTION).map_err(|e| e.to_string())?;
    let recognition = Model::load_static_slice(RECOGNITION).map_err(|e| e.to_string())?;
    OcrEngine::new(OcrEngineParams {
        detection_model: Some(detection),
        recognition_model: Some(recognition),
        ..Default::default()
    })
    .map_err(|e| e.to_string())
}

fn check_hash(name: &str, bytes: &[u8], expect: &str) -> Result<(), String> {
    let got = hex_sha256(bytes);
    if got == expect {
        Ok(())
    } else {
        Err(format!("{name} hash mismatch"))
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            use std::fmt::Write as _;
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// Whether any of the first [`MAX_PAGES`] pages has a native text layer.
pub(crate) fn document_has_text(doc: &Document) -> bool {
    let pages = doc.pages().len().min(MAX_PAGES);
    if pages == 0 {
        return false;
    }
    let found = AtomicBool::new(false);
    let next = AtomicUsize::new(0);
    let workers = worker_count().min(pages);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while !found.load(Ordering::Relaxed) {
                    let page = next.fetch_add(1, Ordering::Relaxed);
                    if page >= pages {
                        break;
                    }
                    if gpui_pdf::extract_page_text(doc, page).is_some_and(|text| !text.is_empty()) {
                        found.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            });
        }
    });
    found.load(Ordering::Relaxed)
}

/// Rasterize `page` and recognize it. Empty OCR still returns an empty [`PageText`].
pub(crate) fn ocr_page(doc: &Document, page: usize) -> Result<PageText, String> {
    let engine = engine()?;
    let (rgb, width, height) = ocr_raster(doc, page)?;
    let text = page_text_from_rgb(engine, &rgb, width, height)?;
    OCR_PAGES.fetch_add(1, Ordering::Relaxed);
    Ok(text)
}

fn ocr_scale(doc: &Document, page: usize) -> f32 {
    let Some(page) = doc.pages().get(page) else {
        return OCR_DPI / 72.0;
    };
    let (w, h) = page.render_dimensions();
    let longest = w.max(h).max(1.0);
    let scale = OCR_DPI / 72.0;
    let side = longest * scale;
    if side > MAX_SIDE as f32 {
        (MAX_SIDE as f32 / longest).max(0.5)
    } else {
        scale
    }
}

/// Rasterize `page` for OCR. A 300 DPI scan is rendered above the target size and
/// then reduced with Lanczos, which keeps glyph edges cleaner than asking hayro
/// to land on 150 DPI in one step.
fn ocr_raster(doc: &Document, page: usize) -> Result<(Vec<u8>, u32, u32), String> {
    let target = ocr_scale(doc, page);
    let (pw, ph) = match doc.pages().get(page) {
        Some(page) => page.render_dimensions(),
        None => (612.0, 792.0),
    };
    let longest = pw.max(ph).max(1.0);
    let render_scale = (target * 2.0)
        .min((MAX_SIDE as f32 / longest).max(target))
        .max(target);
    let (rgb, width, height) = render_page_rgb(doc, page, render_scale)?;
    let tw = (pw * target).round().max(1.0) as u32;
    let th = (ph * target).round().max(1.0) as u32;
    if width <= tw.saturating_add(2) && height <= th.saturating_add(2) {
        return Ok((rgb, width, height));
    }
    let image = image::RgbImage::from_raw(width, height, rgb)
        .ok_or_else(|| "OCR raster size mismatch".to_string())?;
    let resized = image::imageops::resize(&image, tw, th, image::imageops::FilterType::Lanczos3);
    Ok((resized.into_raw(), tw, th))
}

fn page_text_from_rgb(
    engine: &OcrEngine,
    rgb: &[u8],
    width: u32,
    height: u32,
) -> Result<PageText, String> {
    if width == 0 || height == 0 {
        return Ok(PageText::from_words([]));
    }
    let source = ImageSource::from_bytes(rgb, (width, height)).map_err(|e| e.to_string())?;
    let input = engine.prepare_input(source).map_err(|e| e.to_string())?;
    let words = engine.detect_words(&input).map_err(|e| e.to_string())?;
    let lines = engine.find_text_lines(&input, &words);
    let recognized = engine
        .recognize_text(&input, &lines)
        .map_err(|e| e.to_string())?;
    let mut runs = Vec::new();
    let wf = width as f32;
    let hf = height as f32;
    for line in recognized.into_iter().flatten() {
        for ch in line.chars() {
            let space = ch.char.is_whitespace();
            let [top, left, bottom, right] = ch.rect.tlbr();
            let x = (left as f32 / wf).clamp(0.0, 1.0);
            let y = (top as f32 / hf).clamp(0.0, 1.0);
            let mut w = ((right - left) as f32 / wf).clamp(0.0, 1.0 - x);
            let h = ((bottom - top) as f32 / hf).clamp(0.0, 1.0 - y);
            // ocrs already emits ASCII spaces. Keep them as runs so copy/search
            // follow the engine's word breaks instead of a geometric gap guess.
            if space && w <= 0.0 {
                w = (h * 0.25).clamp(f32::EPSILON, (1.0 - x).max(f32::EPSILON));
            }
            if h <= 0.0 || (!space && w <= 0.0) {
                continue;
            }
            let text = if space {
                " ".to_string()
            } else {
                ch.char.to_string()
            };
            runs.push((text, NormRect { x, y, w, h }));
        }
    }
    Ok(PageText::from_words(runs))
}

/// Worker count: leave a core for the UI, never more than 4 page jobs at once.
pub(crate) fn worker_count() -> usize {
    thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 4))
}

/// Page order: current page first, then the rest in document order.
pub(crate) fn page_order(pages: usize, current: usize) -> Vec<usize> {
    let pages = pages.min(MAX_PAGES);
    let mut order = Vec::with_capacity(pages);
    if current < pages {
        order.push(current);
    }
    order.extend((0..pages).filter(|&page| page != current));
    order
}

/// Shared cancel flag for one OCR job.
pub(crate) type Cancel = Arc<AtomicBool>;

pub(crate) fn cancelled(flag: &Cancel) -> bool {
    flag.load(Ordering::Relaxed)
}

/// Mark a worker as started. Pair with [`worker_finished`].
pub(crate) fn worker_started() {
    OCR_WORKERS.fetch_add(1, Ordering::Relaxed);
}

/// Mark a worker as finished.
pub(crate) fn worker_finished() {
    OCR_WORKERS.fetch_sub(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_models_match_their_hashes() {
        check_hash("text-detection.onnx", DETECTION, DETECTION_SHA256).unwrap();
        check_hash("text-recognition.onnx", RECOGNITION, RECOGNITION_SHA256).unwrap();
    }

    #[test]
    fn page_order_puts_the_current_page_first() {
        assert_eq!(page_order(4, 2), vec![2, 0, 1, 3]);
        assert_eq!(page_order(1, 0), vec![0]);
    }

    #[test]
    fn fixture_ocr_keeps_word_spaces() {
        let png = include_bytes!("tests/fixtures/scan-needle.png");
        let image = image::ImageReader::new(std::io::Cursor::new(png.as_slice()))
            .with_guessed_format()
            .unwrap()
            .decode()
            .unwrap()
            .into_rgb8();
        let (w, h) = image.dimensions();
        let text = page_text_from_rgb(engine().unwrap(), image.as_raw(), w, h)
            .unwrap()
            .text();
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.to_lowercase().contains("invoice needle"),
            "OCR should keep the spaces between words: {text:?}"
        );
    }
}

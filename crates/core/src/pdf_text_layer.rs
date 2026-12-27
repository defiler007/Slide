// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Writes recognized text (OCR) into a PDF as an invisible layer, so any program can search,
//! select and copy it.
//!
//! The file is only added to: its own bytes stay as they are and the changed page objects follow
//! them (an incremental update, ISO 32000-1, 7.5.6). What was signed can so still be told from
//! what was added, though a program checking a signature will say the file changed since.

use std::fmt::Write as _;

use lopdf::{
    Dictionary, Document, IncrementalDocument, LoadOptions, Object, ObjectId, Stream, dictionary,
};

use crate::pdf_annots::{inherited, page_box, page_turns};

/// Bytes any one stream may decompress to while the file is read.
const MAX_STREAM: usize = 64 * 1024 * 1024;
/// Helvetica's ascender and descender, in parts of its size: how tall a line's box is.
const ASCENT: f32 = 0.718;
const DESCENT: f32 = 0.207;

/// A recognized character (or a space) and its box on the page as it is shown: 0..1, origin
/// top-left.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    /// What it says.
    pub text: String,
    /// Left, as a fraction of the page width.
    pub x: f32,
    /// Top, as a fraction of the page height.
    pub y: f32,
    /// Width, as a fraction of the page width.
    pub w: f32,
    /// Height, as a fraction of the page height.
    pub h: f32,
}

/// The text of one page.
#[derive(Clone, Debug)]
pub struct PageLayer {
    /// 0-based page.
    pub page: usize,
    /// Its characters, in reading order.
    pub runs: Vec<TextRun>,
}

/// Why no text could be added.
#[derive(Debug, thiserror::Error)]
pub enum LayerError {
    /// The file is encrypted and the password doesn't open it.
    #[error("the PDF is locked")]
    Locked,
    /// The file is damaged or built in a way that can't be added to.
    #[error("the PDF can't be added to: {0}")]
    Unsupported(String),
}

fn unsupported(error: impl ToString) -> LayerError {
    LayerError::Unsupported(error.to_string())
}

/// `bytes` with the text of `pages` added. An encrypted file stays encrypted, with the same
/// password.
pub fn add(bytes: Vec<u8>, password: &str, pages: &[PageLayer]) -> Result<Vec<u8>, LayerError> {
    let mut options = LoadOptions {
        max_decompressed_size: Some(MAX_STREAM),
        ..LoadOptions::default()
    };
    if !password.is_empty() {
        options.password = Some(password.to_owned());
    }
    let mut doc = Document::load_mem_with_options(&bytes, options).map_err(unsupported)?;
    if doc.is_encrypted() && doc.decrypt(password).is_err() {
        return Err(LayerError::Locked);
    }
    // Its table of contents was lost and rebuilt by searching: there is nothing to add on to.
    if doc.xref_start == 0 {
        return Err(unsupported("its object table is damaged"));
    }
    let ids = doc.get_pages();
    let mut changed = IncrementalDocument::create_from(bytes, doc);
    let font = changed.new_document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    for layer in pages {
        let number = u32::try_from(layer.page + 1).map_err(unsupported)?;
        let &id = ids
            .get(&number)
            .ok_or_else(|| unsupported("a page is missing"))?;
        add_page(&mut changed, id, &layer.runs, font)?;
    }
    let mut out = Vec::new();
    changed.save_to(&mut out).map_err(unsupported)?;
    Ok(out)
}

fn add_page(
    changed: &mut IncrementalDocument,
    id: ObjectId,
    runs: &[TextRun],
    font: ObjectId,
) -> Result<(), LayerError> {
    let prev = changed.get_prev_documents();
    let mut page = prev.get_dictionary(id).map_err(unsupported)?.clone();
    let dict = |object: &Object| resolve(prev, object).as_dict().ok().cloned();
    let mut resources: Dictionary = inherited(prev, id, b"Resources", dict).unwrap_or_default();
    let mut fonts = resources
        .get(b"Font")
        .ok()
        .and_then(dict)
        .unwrap_or_default();
    let mut name = "SlideOCR".to_owned();
    while fonts.has(name.as_bytes()) {
        name.push('x');
    }
    let Some(text) = content(runs, page_box(prev, id), page_turns(prev, id), &name) else {
        return Ok(());
    };
    // Drawn before the page's own content, whose leftovers (a scale never undone) would move it.
    let mut contents = vec![];
    if let Ok(own) = page.get(b"Contents") {
        match resolve(prev, own) {
            Object::Array(items) => contents.extend(items.iter().cloned()),
            Object::Stream(_) => contents.push(own.clone()),
            _ => {}
        }
    }
    let mut stream = Stream::new(Dictionary::new(), text.into_bytes());
    stream.compress().map_err(unsupported)?;
    let layer = changed.new_document.add_object(stream);
    contents.insert(0, Object::Reference(layer));
    fonts.set(name, Object::Reference(font));
    resources.set("Font", fonts);
    page.set("Resources", resources);
    page.set("Contents", contents);
    changed.new_document.set_object(id, page);
    Ok(())
}

fn resolve<'a>(doc: &'a Document, object: &'a Object) -> &'a Object {
    match object {
        Object::Reference(id) => doc.get_object(*id).unwrap_or(&Object::Null),
        other => other,
    }
}

/// A word in the page's points, origin bottom-left, as the page is shown.
struct Word {
    text: Vec<u8>,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    /// A space follows it.
    space: bool,
}

/// The page content that writes `runs` invisibly. `None` when there is nothing to write.
fn content(
    runs: &[TextRun],
    (x0, y0, x1, y1): (f32, f32, f32, f32),
    turns: i64,
    font: &str,
) -> Option<String> {
    let (width, height) = (x1 - x0, y1 - y0);
    let (shown_w, shown_h) = if turns % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    };
    let words = words(runs, shown_w, shown_h);
    if words.is_empty() {
        return None;
    }
    // From the page as shown to the page as stored, before its `/Rotate`.
    let [a, b, c, d, e, f] = match turns {
        1 => [0., 1., -1., 0., width, 0.],
        2 => [-1., 0., 0., -1., width, height],
        3 => [0., -1., 1., 0., 0., height],
        _ => [1., 0., 0., 1., 0., 0.],
    };
    let mut out = format!("q {a} {b} {c} {d} {} {} cm BT 3 Tr\n", e + x0, f + y0);
    for word in words {
        let size = ((word.top - word.bottom) / (ASCENT + DESCENT)).max(0.1);
        let natural = word.text.iter().map(|&c| advance(c)).sum::<f32>() * size;
        let stretch = ((word.right - word.left) / natural * 100.).max(0.1);
        let base = word.bottom + DESCENT * size;
        let mut hex = String::new();
        for byte in word.text.iter().chain(word.space.then_some(&b' ')) {
            let _ = write!(hex, "{byte:02X}");
        }
        let _ = writeln!(
            out,
            "/{font} {size:.3} Tf {stretch:.3} Tz 1 0 0 1 {:.3} {base:.3} Tm <{hex}> Tj",
            word.left
        );
    }
    out.push_str("ET Q\n");
    Some(out)
}

/// The words of `runs`: what stands between spaces, on one line.
fn words(runs: &[TextRun], width: f32, height: f32) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut open = false;
    for run in runs {
        if run.text.trim().is_empty() {
            if open && let Some(word) = words.last_mut() {
                word.space = true;
            }
            open = false;
            continue;
        }
        let text: Vec<u8> = run.text.chars().filter_map(win_ansi).collect();
        let (left, right) = (run.x * width, (run.x + run.w) * width);
        let (top, bottom) = ((1. - run.y) * height, (1. - run.y - run.h) * height);
        if text.is_empty() || right <= left || top <= bottom {
            continue;
        }
        if open
            && let Some(word) = words.last_mut()
            && (word.top + word.bottom - top - bottom).abs() / 2. <= (top - bottom) * 0.6
            && left >= word.left
        {
            word.text.extend(text);
            word.right = word.right.max(right);
            word.top = word.top.max(top);
            word.bottom = word.bottom.min(bottom);
        } else {
            words.push(Word {
                text,
                left,
                right,
                top,
                bottom,
                space: false,
            });
            open = true;
        }
    }
    words
}

/// The character's code in `WinAnsiEncoding`, if it has one.
fn win_ansi(c: char) -> Option<u8> {
    match c {
        ' '..='~' | '\u{a1}'..='\u{ff}' => u8::try_from(u32::from(c)).ok(),
        '€' => Some(0x80),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '•' => Some(0x95),
        '–' => Some(0x96),
        '—' => Some(0x97),
        _ => None,
    }
}

/// How far Helvetica moves on after the character, in parts of its size.
fn advance(c: u8) -> f32 {
    /// Of the characters from the space to `~`, from the font's metrics.
    const WIDTHS: [u16; 95] = [
        278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556,
        556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722,
        722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722,
        667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556,
        556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500,
        500, 334, 260, 334, 584,
    ];
    let width = c
        .checked_sub(b' ')
        .and_then(|i| WIDTHS.get(usize::from(i)))
        .copied()
        .unwrap_or(556);
    f32::from(width) / 1000.
}

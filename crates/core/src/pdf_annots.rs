// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Highlights and comments already stored in a PDF, for the in-app viewer.
//!
//! hayro paints some annotation appearances; many highlights and sticky notes have none, so the
//! viewer asks for these and draws the highlights itself and lists the comments. Password-protected
//! files are opened with the password the user already typed for the viewer.

use lopdf::{Document, LoadOptions, Object, ObjectId};

/// Largest PDF whose annotations are read.
const MAX_FILE: u64 = 80 * 1024 * 1024;
/// Bytes any one stream may decompress to.
const MAX_STREAM: usize = 16 * 1024 * 1024;

/// A highlight (or underline / strike) as a rectangle on its page, 0..1, origin top-left.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfMark {
    /// 0-based page.
    pub page: usize,
    /// Left, as a fraction of the page width.
    pub x: f32,
    /// Top, as a fraction of the page height.
    pub y: f32,
    /// Width, as a fraction of the page width.
    pub w: f32,
    /// Height, as a fraction of the page height.
    pub h: f32,
    /// Red, 0..1.
    pub r: f32,
    /// Green, 0..1.
    pub g: f32,
    /// Blue, 0..1.
    pub b: f32,
}

/// A comment stored on the PDF: a sticky note, a typed note, or the text of a highlight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfComment {
    /// 0-based page.
    pub page: usize,
    /// The `/T` author, or empty.
    pub author: String,
    /// The `/Contents` text, or empty.
    pub text: String,
}

/// Marks and comments of `bytes`. Empty when the file can't be read or the password is wrong.
pub fn read(bytes: &[u8], password: &str) -> (Vec<PdfMark>, Vec<PdfComment>) {
    if bytes.len() as u64 > MAX_FILE || !is_pdf(bytes) {
        return (Vec::new(), Vec::new());
    }
    // Encrypted files often keep the page tree behind an encrypted xref stream, so the
    // password has to be supplied at load. Decrypting afterwards is only a fallback for
    // files whose objects were readable while still locked.
    let mut options = LoadOptions {
        max_decompressed_size: Some(MAX_STREAM),
        ..LoadOptions::default()
    };
    if !password.is_empty() {
        options.password = Some(password.to_owned());
    }
    let Ok(mut doc) = Document::load_mem_with_options(bytes, options) else {
        return (Vec::new(), Vec::new());
    };
    if doc.is_encrypted() && doc.decrypt(password).is_err() {
        return (Vec::new(), Vec::new());
    }
    let mut marks = Vec::new();
    let mut comments = Vec::new();
    for (page_no, page_id) in doc.get_pages() {
        let page = (page_no as usize).saturating_sub(1);
        let media = page_box(&doc, page_id);
        let turns = page_turns(&doc, page_id);
        let first = marks.len();
        for annot in page_annots(&doc, page_id) {
            if let Some(dict) = annot_dict(&doc, &annot) {
                read_annot(&doc, dict, page, media, &mut marks, &mut comments);
            }
        }
        // The viewer shows the page turned by its `/Rotate`.
        for mark in &mut marks[first..] {
            for _ in 0..turns {
                (mark.x, mark.y, mark.w, mark.h) =
                    ((1. - mark.y - mark.h).max(0.), mark.x, mark.h, mark.w);
            }
        }
    }
    (marks, comments)
}

fn is_pdf(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|w| w == b"%PDF-")
}

/// An annotation is an object of its own, or written straight into the page's list.
fn annot_dict<'a>(doc: &'a Document, item: &'a Object) -> Option<&'a lopdf::Dictionary> {
    match item {
        Object::Reference(id) => doc.get_dictionary(*id).ok(),
        other => other.as_dict().ok(),
    }
}

fn page_annots(doc: &Document, page_id: ObjectId) -> Vec<Object> {
    let Ok(page) = doc.get_dictionary(page_id) else {
        return Vec::new();
    };
    let Ok(annots) = page.get(b"Annots") else {
        return Vec::new();
    };
    match annots {
        Object::Array(items) => items.clone(),
        Object::Reference(id) => doc
            .get_object(*id)
            .ok()
            .and_then(|o| o.as_array().ok())
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The part of the page the viewer draws: the crop box within the media box, A4 when the file
/// names neither, as the renderer does.
pub(crate) fn page_box(doc: &Document, page_id: ObjectId) -> (f32, f32, f32, f32) {
    let read = |key: &[u8]| inherited(doc, page_id, key, |obj| as_rect(doc, obj)).map(ordered);
    let a4 = (0., 0., 595.276, 841.89);
    let media = read(b"MediaBox").unwrap_or(a4);
    let crop = read(b"CropBox").unwrap_or(media);
    let cut = (
        crop.0.max(media.0),
        crop.1.max(media.1),
        crop.2.min(media.2),
        crop.3.min(media.3),
    );
    if cut.2 > cut.0 && cut.3 > cut.1 {
        cut
    } else {
        a4
    }
}

/// The corners of a box may come in any order.
fn ordered((x0, y0, x1, y1): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1))
}

/// Clockwise quarter turns the page is shown with.
pub(crate) fn page_turns(doc: &Document, page_id: ObjectId) -> i64 {
    inherited(doc, page_id, b"Rotate", |obj| match obj {
        Object::Reference(id) => doc.get_object(*id).ok()?.as_i64().ok(),
        other => other.as_i64().ok(),
    })
    .map_or(0, |degrees| degrees.rem_euclid(360) / 90)
}

/// A page attribute, taken from the nearest parent when the page has none.
pub(crate) fn inherited<T>(
    doc: &Document,
    mut id: ObjectId,
    key: &[u8],
    read: impl Fn(&Object) -> Option<T>,
) -> Option<T> {
    for _ in 0..32 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Some(value) = dict.get(key).ok().and_then(&read) {
            return Some(value);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn read_annot(
    doc: &Document,
    dict: &lopdf::Dictionary,
    page: usize,
    media: (f32, f32, f32, f32),
    marks: &mut Vec<PdfMark>,
    comments: &mut Vec<PdfComment>,
) {
    let subtype = dict
        .get(b"Subtype")
        .ok()
        .and_then(|o| o.as_name().ok())
        .unwrap_or(b"");
    let (r, g, b) = annot_color(doc, dict);
    match subtype {
        b"Highlight" | b"Underline" | b"StrikeOut" | b"Squiggly" => {
            for (x, y, w, h) in mark_rects(doc, dict, media, subtype) {
                marks.push(PdfMark {
                    page,
                    x,
                    y,
                    w,
                    h,
                    r,
                    g,
                    b,
                });
            }
        }
        _ => {}
    }
    let text = pdf_string(doc, dict.get(b"Contents").ok());
    let author = pdf_string(doc, dict.get(b"T").ok());
    let note = matches!(
        subtype,
        b"Text"
            | b"FreeText"
            | b"Highlight"
            | b"Underline"
            | b"StrikeOut"
            | b"Squiggly"
            | b"Caret"
            | b"Stamp"
    );
    if note && (!text.is_empty() || matches!(subtype, b"Text" | b"FreeText")) {
        comments.push(PdfComment { page, author, text });
    }
}

fn mark_rects(
    doc: &Document,
    dict: &lopdf::Dictionary,
    media: (f32, f32, f32, f32),
    subtype: &[u8],
) -> Vec<(f32, f32, f32, f32)> {
    let mut rects = Vec::new();
    if let Ok(quads) = dict.get(b"QuadPoints")
        && let Some(nums) = as_numbers(doc, quads)
    {
        for quad in nums.as_chunks::<8>().0 {
            let xs = [quad[0], quad[2], quad[4], quad[6]];
            let ys = [quad[1], quad[3], quad[5], quad[7]];
            let x0 = xs.iter().copied().fold(f32::INFINITY, f32::min);
            let x1 = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let y0 = ys.iter().copied().fold(f32::INFINITY, f32::min);
            let y1 = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if let Some(rect) = normalize(media, x0, y0, x1, y1, subtype) {
                rects.push(rect);
            }
        }
    }
    if rects.is_empty()
        && let Ok(rect) = dict.get(b"Rect")
        && let Some((x0, y0, x1, y1)) = as_rect(doc, rect)
        && let Some(norm) = normalize(media, x0, y0, x1, y1, subtype)
    {
        rects.push(norm);
    }
    rects
}

fn normalize(
    media: (f32, f32, f32, f32),
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    subtype: &[u8],
) -> Option<(f32, f32, f32, f32)> {
    let (mx0, my0, mx1, my1) = media;
    let width = mx1 - mx0;
    let height = my1 - my0;
    if width <= 0. || height <= 0. {
        return None;
    }
    let mut left = ((x0.min(x1) - mx0) / width).clamp(0., 1.);
    let mut right = ((x0.max(x1) - mx0) / width).clamp(0., 1.);
    let top = (1. - (y0.max(y1) - my0) / height).clamp(0., 1.);
    let mut bottom = (1. - (y0.min(y1) - my0) / height).clamp(0., 1.);
    if matches!(subtype, b"Underline" | b"Squiggly") {
        let band = ((bottom - top) * 0.12).max(0.004);
        bottom = (top + (bottom - top)).min(1.);
        let underline_top = (bottom - band).max(top);
        return (right > left && bottom > underline_top).then_some((
            left,
            underline_top,
            right - left,
            bottom - underline_top,
        ));
    }
    if matches!(subtype, b"StrikeOut") {
        let mid = f32::midpoint(top, bottom);
        let band = ((bottom - top) * 0.12).max(0.004);
        let strike_top = (mid - band / 2.).max(0.);
        let strike_bot = (mid + band / 2.).min(1.);
        return (right > left && strike_bot > strike_top).then_some((
            left,
            strike_top,
            right - left,
            strike_bot - strike_top,
        ));
    }
    if right < left {
        std::mem::swap(&mut left, &mut right);
    }
    (right > left && bottom > top).then_some((left, top, right - left, bottom - top))
}

fn annot_color(doc: &Document, dict: &lopdf::Dictionary) -> (f32, f32, f32) {
    let Some(nums) = dict.get(b"C").ok().and_then(|o| as_numbers(doc, o)) else {
        return (1., 0.92, 0.23);
    };
    match nums.as_slice() {
        [g] => (*g, *g, *g),
        [c, m, y, k] => {
            let ink = |part: f32| (1. - part.clamp(0., 1.)) * (1. - k.clamp(0., 1.));
            (ink(*c), ink(*m), ink(*y))
        }
        [r, g, b, ..] => (*r, *g, *b),
        _ => (1., 0.92, 0.23),
    }
}

fn as_rect(doc: &Document, obj: &Object) -> Option<(f32, f32, f32, f32)> {
    let nums = as_numbers(doc, obj)?;
    match nums.as_slice() {
        [a, b, c, d] => Some((*a, *b, *c, *d)),
        _ => None,
    }
}

fn as_numbers(doc: &Document, obj: &Object) -> Option<Vec<f32>> {
    let obj = match obj {
        Object::Reference(id) => doc.get_object(*id).ok()?,
        other => other,
    };
    let array = obj.as_array().ok()?;
    let mut nums = Vec::with_capacity(array.len());
    for item in array {
        let item = match item {
            Object::Reference(id) => doc.get_object(*id).ok()?,
            other => other,
        };
        nums.push(item.as_float().ok()?);
    }
    Some(nums)
}

fn pdf_string(doc: &Document, obj: Option<&Object>) -> String {
    let Some(obj) = obj else {
        return String::new();
    };
    let obj = match obj {
        Object::Reference(id) => match doc.get_object(*id) {
            Ok(o) => o,
            Err(_) => return String::new(),
        },
        other => other,
    };
    match obj {
        Object::String(bytes, _) => decode_pdf_text(bytes),
        _ => String::new(),
    }
}

fn decode_pdf_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if let Some(text) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        String::from_utf8_lossy(text).into_owned()
    } else {
        bytes.iter().map(|&b| b as char).collect()
    }
    .trim()
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Dictionary, Stream, dictionary};

    fn sample() -> Vec<u8> {
        let mut doc = Document::with_version("1.7");
        let highlight = doc.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Highlight",
            "Rect" => vec![72.into(), 700.into(), 220.into(), 716.into()],
            "QuadPoints" => vec![
                72.into(), 716.into(), 220.into(), 716.into(),
                72.into(), 700.into(), 220.into(), 700.into(),
            ],
            "C" => vec![1.into(), 1.into(), 0.into()],
            "Contents" => Object::string_literal("Check this"),
            "T" => Object::string_literal("Ada"),
        });
        let note = doc.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Text",
            "Rect" => vec![240.into(), 700.into(), 260.into(), 720.into()],
            "Contents" => Object::string_literal("A sticky note"),
            "T" => Object::string_literal("Bo"),
        });
        let content = doc.add_object(Stream::new(Dictionary::new(), b"BT ET".to_vec()));
        let pages = doc.new_object_id();
        let page = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Contents" => content,
            "Annots" => vec![highlight.into(), note.into()],
        });
        doc.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn highlights_and_comments_are_read() {
        let (marks, comments) = read(&sample(), "");
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].page, 0);
        assert!(marks[0].w > 0.2 && marks[0].h > 0.01);
        assert_eq!(comments.len(), 2);
        assert!(
            comments
                .iter()
                .any(|c| c.text == "Check this" && c.author == "Ada")
        );
        assert!(
            comments
                .iter()
                .any(|c| c.text == "A sticky note" && c.author == "Bo")
        );
    }

    #[test]
    fn encrypted_highlights_and_comments_need_the_password() {
        use lopdf::{EncryptionState, EncryptionVersion, Permissions};

        let mut doc = Document::load_mem(&sample()).unwrap();
        if !doc.trailer.has(b"ID") {
            let id = Object::string_literal("annots-test-id");
            doc.trailer.set("ID", vec![id.clone(), id]);
        }
        let permissions = Permissions::PRINTABLE | Permissions::COPYABLE;
        let version = EncryptionVersion::V2 {
            document: &doc,
            owner_password: "secret",
            user_password: "secret",
            key_length: 128,
            permissions,
        };
        let state = EncryptionState::try_from(version).unwrap();
        doc.encrypt(&state).unwrap();
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();

        let (marks, comments) = read(&bytes, "");
        assert!(marks.is_empty() && comments.is_empty());
        let (marks, comments) = read(&bytes, "wrong");
        assert!(marks.is_empty() && comments.is_empty());
        let (marks, comments) = read(&bytes, "secret");
        assert_eq!(marks.len(), 1);
        assert_eq!(comments.len(), 2);
        assert!(
            comments
                .iter()
                .any(|c| c.text == "Check this" && c.author == "Ada")
        );
    }

    /// A one-page PDF whose page has `page_extra` keys and the annotations `annots`.
    fn one_page(page_extra: Dictionary, annots: Vec<Object>) -> Vec<u8> {
        let mut doc = Document::with_version("1.7");
        let content = doc.add_object(Stream::new(Dictionary::new(), b"BT ET".to_vec()));
        let pages = doc.new_object_id();
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => pages,
            "Contents" => content,
            "Annots" => annots,
        };
        for (key, value) in page_extra {
            page.set(key, value);
        }
        let page = doc.add_object(page);
        doc.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    /// Written straight into the page's list, as many programs do.
    fn highlight(color: Vec<Object>) -> Object {
        dictionary! {
            "Type" => "Annot",
            "Subtype" => "Highlight",
            "Rect" => box_of(0, 380, 20, 400),
            "C" => color,
            "Contents" => Object::string_literal("Check this"),
        }
        .into()
    }

    fn box_of(x0: i64, y0: i64, x1: i64, y1: i64) -> Object {
        Object::Array(vec![x0.into(), y0.into(), x1.into(), y1.into()])
    }

    #[track_caller]
    fn near(mark: &PdfMark, x: f32, y: f32, w: f32, h: f32) {
        let ok = [(mark.x, x), (mark.y, y), (mark.w, w), (mark.h, h)]
            .iter()
            .all(|(a, b)| (a - b).abs() < 0.001);
        assert!(ok, "{mark:?} should be at {x} {y} {w} {h}");
    }

    #[test]
    fn marks_follow_the_rotation_of_their_page() {
        // The mark is in the top left corner of an upright 200 x 400 page.
        for (turn, x, y, w, h) in [
            (0, 0., 0., 0.1, 0.05),
            (90, 0.95, 0., 0.05, 0.1),
            (180, 0.9, 0.95, 0.1, 0.05),
            (270, 0., 0.9, 0.05, 0.1),
            (-90, 0., 0.9, 0.05, 0.1),
        ] {
            let page = dictionary! { "MediaBox" => box_of(0, 0, 200, 400), "Rotate" => turn };
            let (marks, _) = read(&one_page(page, vec![highlight(vec![])]), "");
            assert_eq!(marks.len(), 1, "turned {turn}");
            near(&marks[0], x, y, w, h);
        }
    }

    #[test]
    fn a_page_box_with_swapped_corners_or_none_keeps_its_comments() {
        let swapped = dictionary! { "MediaBox" => box_of(200, 400, 0, 0) };
        let (marks, comments) = read(&one_page(swapped, vec![highlight(vec![])]), "");
        near(&marks[0], 0., 0., 0.1, 0.05);
        assert_eq!(comments.len(), 1);

        let (_, comments) = read(&one_page(Dictionary::new(), vec![highlight(vec![])]), "");
        assert_eq!(comments.len(), 1);
    }

    #[test]
    fn a_crop_box_larger_than_the_page_is_cut_to_the_page() {
        let page = dictionary! {
            "MediaBox" => box_of(0, 0, 200, 400),
            "CropBox" => box_of(-100, -100, 300, 500),
        };
        let (marks, _) = read(&one_page(page, vec![highlight(vec![])]), "");
        near(&marks[0], 0., 0., 0.1, 0.05);
    }

    #[test]
    fn four_part_colors_are_cmyk() {
        let page = dictionary! { "MediaBox" => box_of(0, 0, 200, 400) };
        // Plain yellow ink.
        let yellow = vec![0.into(), 0.into(), 1.into(), 0.into()];
        let (marks, _) = read(&one_page(page, vec![highlight(yellow)]), "");
        assert!(marks[0].r > 0.99 && marks[0].g > 0.99 && marks[0].b < 0.01);
    }

    #[test]
    fn utf8_comments_are_decoded() {
        assert_eq!(decode_pdf_text(b"\xEF\xBB\xBF\xCE\x91\xCE\xB2"), "Αβ");
    }
}

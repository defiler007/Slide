// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Document declarations for Properties. No page contents, attachments or actions are opened.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use arke_formats::library_mark::{LibraryMark, MarkError};
use lopdf::{Dictionary, Document, IncrementalDocument, LoadOptions, Object, ObjectId};
use quick_xml::events::Event;
use quick_xml::name::{LocalName, ResolveResult};
use quick_xml::{NsReader, XmlVersion};

mod signatures;

const MAX_FILE: u64 = 50 * 1024 * 1024;
const MAX_STREAM: usize = 4 * 1024 * 1024;
const MAX_XMP: usize = 1024 * 1024;
const MAX_TEXT: usize = 4096;

/// Metadata supplied by the PDF itself, independent of the file system.
#[derive(Debug, Default)]
pub struct PdfProperties {
    /// Effective version, or just the header version if locked, without the "PDF-" prefix.
    pub version: String,
    /// Identification metadata, **not** a conformance check.
    pub standards: Vec<String>,
    /// Page count declared at the root of the page tree.
    pub pages: Option<u32>,
    /// First page's media box after rotation and scaling, in millimetres.
    pub size_mm: Option<(f64, f64)>,
    /// Document title, independent of the file name.
    pub title: Option<String>,
    /// Author listed in Info, falling back to the first XMP creator.
    pub author: Option<String>,
    /// Document subject or XMP description.
    pub subject: Option<String>,
    /// Recorded creation date, preserving any stated offset.
    pub created: Option<String>,
    /// Recorded modification date, preserving any stated offset.
    pub modified: Option<String>,
    /// Application that created the source document.
    pub creator: Option<String>,
    /// Application or library that wrote the PDF.
    pub producer: Option<String>,
    /// Whether encryption was declared, including files that open without a password.
    pub encrypted: bool,
    /// Populated signature fields in the current form, without verification.
    pub signatures: Vec<arke_formats::signature::DocumentSignature>,
    /// The version of a Slide library's document it is.
    pub library: Option<arke_formats::library_mark::LibraryMark>,
}

/// Unreadable, oversized or invalid files contribute no rows. Password-locked PDFs
/// can still report the header version and the trailer's encryption declaration.
pub fn read(path: &Path) -> Option<PdfProperties> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE
        || !bytes[..bytes.len().min(1024)]
            .windows(5)
            .any(|w| w == b"%PDF-")
    {
        return None;
    }
    std::panic::catch_unwind(|| parse(&bytes)).ok()?
}

// lopdf keeps the original for direct objects, and the returned copy for objects
// inside object streams. Streams themselves are never inside object streams.
fn filter(id: ObjectId, obj: &mut Object) -> Option<(ObjectId, Object)> {
    match obj {
        Object::Stream(s) => (s.dict.has_type(b"ObjStm")
            || s.dict.has_type(b"Metadata")
            || s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"XML"))
        .then_some((id, Object::Null)),
        other => Some((id, other.clone())),
    }
}

fn version(s: &str) -> Option<&str> {
    matches!(s.as_bytes(), [b'1'..=b'9', b'.', b'0'..=b'9']).then_some(s)
}

fn parse(bytes: &[u8]) -> Option<PdfProperties> {
    let options = LoadOptions {
        filter: Some(filter),
        max_decompressed_size: Some(MAX_STREAM),
        ..LoadOptions::default()
    };
    let doc = Document::load_mem_with_options(bytes, options).ok()?;
    let header = version(&doc.version)?;
    // lopdf removes /Encrypt when it can open the file with an empty password.
    if doc.trailer.has(b"Encrypt") {
        return Some(PdfProperties {
            version: header.to_owned(),
            encrypted: true,
            ..PdfProperties::default()
        });
    }
    let catalog = doc.catalog().ok()?;
    // /Version may raise, but never lower, the header version (ISO 32000 §7.7.2).
    let effective = catalog
        .get_deref(b"Version", &doc)
        .ok()
        .and_then(|obj| std::str::from_utf8(obj.as_name().ok()?).ok())
        .and_then(version)
        .map_or(header, |v| v.max(header));
    let pages = catalog
        .get_deref(b"Pages", &doc)
        .and_then(Object::as_dict)
        .ok();
    let count =
        pages.and_then(|p| u32::try_from(p.get_deref(b"Count", &doc).ok()?.as_i64().ok()?).ok());
    let info = doc
        .trailer
        .get_deref(b"Info", &doc)
        .and_then(Object::as_dict)
        .ok();
    let xmp = metadata(&doc, catalog).unwrap_or_default();
    let field = |name: &str| {
        info.and_then(|d| text(&doc, d, name.as_bytes()))
            .or_else(|| xmp.get(name).cloned())
    };
    Some(PdfProperties {
        version: effective.to_owned(),
        standards: standards(&xmp, field("GTS_PDFXVersion")),
        pages: count,
        size_mm: pages.and_then(|p| first_page_size(&doc, p)),
        title: field("Title"),
        author: field("Author"),
        subject: field("Subject"),
        created: field("CreationDate").map(date),
        modified: field("ModDate").map(date),
        creator: field("Creator"),
        producer: field("Producer"),
        encrypted: doc.encryption_state.is_some(),
        signatures: signatures::read(&doc, catalog),
        library: LibraryMark::from_values(|key| text(&doc, info?, key.as_bytes())),
    })
}

/// The PDF in `bytes` with `mark` in its information, in place of the one it had. Its own bytes stay
/// as they are and the change follows them.
///
/// # Errors
///
/// Fails when the PDF is signed, encrypted, too large or damaged.
pub fn mark(bytes: Vec<u8>, mark: &LibraryMark) -> Result<Vec<u8>, MarkError> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(MarkError::Unsupported("it is too large".into()));
    }
    // With something before it, places in the file are counted from the header, not the start.
    if !bytes.starts_with(b"%PDF-") {
        return Err(MarkError::Unsupported("it does not start as a PDF".into()));
    }
    let options = LoadOptions {
        max_decompressed_size: Some(MAX_STREAM),
        ..LoadOptions::default()
    };
    let doc = Document::load_mem_with_options(&bytes, options).map_err(MarkError::unsupported)?;
    if doc.trailer.has(b"Encrypt") || doc.encryption_state.is_some() {
        return Err(MarkError::Unsupported("it is encrypted".into()));
    }
    // A signature says which bytes it covers, also one that is not in a form field.
    let covered = b"/ByteRange";
    let catalog = doc.catalog().map_err(MarkError::unsupported)?;
    if !signatures::read(&doc, catalog).is_empty()
        || bytes.windows(covered.len()).any(|at| at == covered)
    {
        return Err(MarkError::Signed);
    }
    // Its table of contents was lost and rebuilt by searching: there is nothing to add on to.
    if doc.xref_start == 0 {
        return Err(MarkError::Unsupported("its object table is damaged".into()));
    }
    let id = doc.trailer.get(b"Info").and_then(Object::as_reference).ok();
    let held = doc.trailer.get_deref(b"Info", &doc);
    let mut info = held.and_then(Object::as_dict).cloned().unwrap_or_default();
    for (key, value) in LibraryMark::KEYS.into_iter().zip(mark.values()) {
        info.set(key, lopdf::text_string(value));
    }
    let mut changed = IncrementalDocument::create_from(bytes, doc);
    if let Some(id) = id {
        changed.new_document.set_object(id, info);
    } else {
        let id = changed.new_document.add_object(info);
        changed.new_document.trailer.set("Info", id);
    }
    let mut out = Vec::new();
    changed.save_to(&mut out).map_err(MarkError::unsupported)?;
    Ok(out)
}

fn text(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<String> {
    let obj = dict.get_deref(key, doc).ok()?;
    if obj.as_str().ok()?.len() > MAX_TEXT * 2 {
        return None;
    }
    clean(&lopdf::decode_text_string(obj).ok()?)
}

fn clean(s: &str) -> Option<String> {
    let value = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!value.is_empty() && value.len() <= MAX_TEXT && !value.contains(char::is_control))
        .then_some(value)
}

// Preserve partial dates and the writer's time zone. Never infer local time.
fn date(raw: String) -> String {
    let s = raw.strip_prefix("D:").unwrap_or(&raw);
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if !matches!(digits, 4 | 6 | 8 | 10 | 12 | 14) {
        return raw;
    }
    let mut out = s[..4].to_owned();
    for (i, sep) in (4..digits).step_by(2).zip(['-', '-', ' ', ':', ':']) {
        out.push(sep);
        out.push_str(&s[i..i + 2]);
    }
    let zone = s[digits..].replace('\'', "");
    match zone.as_bytes() {
        [] => (),
        b"Z" => out.push_str(" UTC"),
        [
            b'+' | b'-',
            b'0'..=b'9',
            b'0'..=b'9',
            b'0'..=b'9',
            b'0'..=b'9',
        ] => {
            out.push(' ');
            out.push_str(&zone[..3]);
            out.push(':');
            out.push_str(&zone[3..]);
        }
        _ => return raw,
    }
    out
}

fn first_page_size<'a>(doc: &'a Document, mut node: &'a Dictionary) -> Option<(f64, f64)> {
    let mut media = None;
    let mut rotation = 0;
    // Follow only the left edge, inheriting values as we go. Bound cycles and depth.
    for _ in 0..64 {
        if let Ok(rect) = node.get_deref(b"MediaBox", doc) {
            media = Some(rect);
        }
        if let Ok(angle) = node.get_deref(b"Rotate", doc) {
            rotation = angle.as_i64().ok()?;
        }
        if node.has_type(b"Page") {
            let unit = match node.get_deref(b"UserUnit", doc) {
                Ok(obj) => f64::from(obj.as_float().ok()?),
                Err(_) => 1.0,
            };
            let [x0, y0, x1, y1] = media?.as_array().ok()?.as_slice() else {
                return None;
            };
            let number = |v| Some(f64::from(doc.dereference(v).ok()?.1.as_float().ok()?));
            let mm = unit * 25.4 / 72.0;
            let w = (number(x1)? - number(x0)?).abs() * mm;
            let h = (number(y1)? - number(y0)?).abs() * mm;
            if !(0.05..=10_000_000.0).contains(&w) || !(0.05..=10_000_000.0).contains(&h) {
                return None;
            }
            return match rotation.rem_euclid(180) {
                0 => Some((w, h)),
                90 => Some((h, w)),
                _ => None,
            };
        }
        let kid = node
            .get_deref(b"Kids", doc)
            .ok()?
            .as_array()
            .ok()?
            .first()?;
        node = doc.dereference(kid).ok()?.1.as_dict().ok()?;
    }
    None
}

type Xmp = HashMap<&'static str, String>;

fn standards(xmp: &Xmp, pdf_x: Option<String>) -> Vec<String> {
    let mut result = Vec::new();
    if let Some(part) = xmp
        .get("pdfa")
        .filter(|p| matches!(p.as_str(), "1" | "2" | "3" | "4"))
    {
        let mut id = format!("PDF/A-{part}");
        if let Some(level) = xmp.get("level") {
            let level = level.to_ascii_lowercase();
            if matches!(
                (part.as_str(), level.as_str()),
                ("1" | "2" | "3", "a" | "b") | ("2" | "3", "u") | ("4", "e" | "f")
            ) {
                id.push_str(&level);
            }
        }
        result.push(id);
    }
    if let Some(part) = xmp.get("pdfua").filter(|p| matches!(p.as_str(), "1" | "2")) {
        result.push(format!("PDF/UA-{part}"));
    }
    if let Some(x) = pdf_x.filter(|x| x.starts_with("PDF/X-") && x.len() <= 64) {
        result.push(x);
    }
    result
}

fn xmp_key((ns, local): (ResolveResult<'_>, LocalName<'_>)) -> Option<&'static str> {
    let ResolveResult::Bound(uri) = ns else {
        return None;
    };
    match (uri.as_ref(), local.as_ref()) {
        ("http://www.aiim.org/pdfa/ns/id/", "part") => Some("pdfa"),
        ("http://www.aiim.org/pdfa/ns/id/", "conformance") => Some("level"),
        ("http://www.aiim.org/pdfua/ns/id/", "part") => Some("pdfua"),
        ("http://www.npes.org/pdfx/ns/id/", "GTS_PDFXVersion") => Some("GTS_PDFXVersion"),
        ("http://purl.org/dc/elements/1.1/", "title") => Some("Title"),
        ("http://purl.org/dc/elements/1.1/", "creator") => Some("Author"),
        ("http://purl.org/dc/elements/1.1/", "description") => Some("Subject"),
        ("http://ns.adobe.com/xap/1.0/", "CreatorTool") => Some("Creator"),
        ("http://ns.adobe.com/xap/1.0/", "CreateDate") => Some("CreationDate"),
        ("http://ns.adobe.com/xap/1.0/", "ModifyDate") => Some("ModDate"),
        ("http://ns.adobe.com/pdf/1.3/", "Producer") => Some("Producer"),
        _ => None,
    }
}

// Read only the catalog's XMP packet. Accept both RDF attributes and elements;
// for a list or language alternatives take the first nonempty value.
fn metadata(doc: &Document, catalog: &Dictionary) -> Option<Xmp> {
    let stream = catalog.get_deref(b"Metadata", doc).ok()?.as_stream().ok()?;
    if stream.content.len() > MAX_XMP {
        return None;
    }
    let bytes = stream.get_plain_content_with_limit(MAX_XMP).ok()?;
    let mut reader = NsReader::from_str(std::str::from_utf8(&bytes).ok()?);
    reader.config_mut().expand_empty_elements = true;
    let mut values = Xmp::new();
    let mut depth = 0usize;
    let mut active = None;
    let mut text = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                depth += 1;
                if depth > 64 {
                    return None;
                }
                for attr in e.attributes().with_checks(false) {
                    let attr = attr.ok()?;
                    if let Some(key) = xmp_key(reader.resolver().resolve_attribute(attr.key))
                        && attr.value.len() <= MAX_TEXT
                        && let Some(value) =
                            clean(&attr.normalized_value(XmlVersion::Implicit1_0).ok()?)
                    {
                        values.entry(key).or_insert(value);
                    }
                }
                if let Some(key) = xmp_key(reader.resolver().resolve_element(e.name())) {
                    active = Some((depth, key));
                }
                text.clear();
            }
            Event::Text(t) if active.is_some() => text.push_str(&t),
            Event::CData(t) if active.is_some() => text.push_str(&t),
            Event::GeneralRef(r) if active.is_some() => {
                text.push(match &*r {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => r.resolve_char_ref().ok()??,
                });
            }
            Event::End(_) => {
                if let Some((start, key)) = active {
                    if let Some(value) = clean(&text) {
                        values.entry(key).or_insert(value);
                    }
                    if start == depth {
                        active = None;
                    }
                }
                text.clear();
                depth = depth.checked_sub(1)?;
            }
            Event::DocType(_) => return None,
            Event::Eof => return (depth == 0).then_some(values),
            _ => (),
        }
        if text.len() > MAX_TEXT {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{EncryptionState, EncryptionVersion, Permissions, Stream, dictionary, text_string};
    use tempfile::NamedTempFile;

    mod library;
    mod signatures;

    fn fixture() -> Document {
        let mut doc = Document::with_version("1.5");
        let tree = doc.new_object_id();
        let leaf = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => tree, "UserUnit" => 2
        });
        let media = doc.add_object(vec![0.into(), 10.into(), 306.into(), 406.into()]);
        doc.objects.insert(
            tree,
            dictionary! {
                "Type" => "Pages", "Kids" => vec![leaf.into()], "Count" => 1,
                "MediaBox" => media, "Rotate" => -90
            }
            .into(),
        );
        let root = doc.add_object(dictionary! {
            "Type" => "Catalog", "Pages" => tree, "Version" => "1.7"
        });
        doc.trailer.set("Root", root);
        doc
    }

    fn xmp(doc: &mut Document, data: &[u8]) {
        let mut xml = Stream::new(
            dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
            data.to_vec(),
        );
        xml.compress().unwrap();
        let id = doc.add_object(xml);
        doc.catalog_mut().unwrap().set("Metadata", id);
    }

    fn inspect(mut doc: Document) -> PdfProperties {
        let mut file = NamedTempFile::new().unwrap();
        doc.save_to(file.as_file_mut()).unwrap();
        read(file.path()).unwrap()
    }

    #[test]
    fn reads_document_info_and_inherited_rotated_paper_size() {
        let mut doc = fixture();
        let title = doc.add_object(text_string("Étude\n東京"));
        let info = doc.add_object(dictionary! {
            "Title" => title, "Author" => text_string("Ada"), "Subject" => text_string("Maps"),
            "Creator" => text_string("Drawing tool"), "Producer" => text_string("PDF writer"),
            "CreationDate" => text_string("D:20230102030405-07'30'"),
            "ModDate" => text_string("D:20240203"), "GTS_PDFXVersion" => text_string("PDF/X-4")
        });
        doc.trailer.set("Info", info);
        let p = inspect(doc);
        assert_eq!(p.version, "1.7");
        assert_eq!(p.standards, ["PDF/X-4"]);
        assert_eq!(p.pages, Some(1));
        let (w, h) = p.size_mm.unwrap();
        assert!((w - 279.4).abs() < 0.01 && (h - 215.9).abs() < 0.01);
        assert_eq!(p.title.as_deref(), Some("Étude 東京"));
        assert_eq!(p.author.as_deref(), Some("Ada"));
        assert_eq!(p.subject.as_deref(), Some("Maps"));
        assert_eq!(p.creator.as_deref(), Some("Drawing tool"));
        assert_eq!(p.producer.as_deref(), Some("PDF writer"));
        assert_eq!(p.created.as_deref(), Some("2023-01-02 03:04:05 -07:30"));
        assert_eq!(p.modified.as_deref(), Some("2024-02-03"));
        assert!(!p.encrypted);
    }

    #[test]
    fn reads_namespaced_xmp_attributes_elements_and_rdf_lists() {
        let mut doc = fixture();
        doc.version = "2.0".into();
        xmp(&mut doc, br#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
          <rdf:Description xmlns:a="http://www.aiim.org/pdfa/ns/id/"
             xmlns:ua="http://www.aiim.org/pdfua/ns/id/" xmlns:dc="http://purl.org/dc/elements/1.1/"
             a:part="2" ua:part="1">
            <a:conformance>B</a:conformance>
            <dc:title><rdf:Alt><rdf:li>Salt &amp; pepper</rdf:li><rdf:li>Sel</rdf:li></rdf:Alt></dc:title>
            <dc:creator><rdf:Seq><rdf:li>Ada</rdf:li></rdf:Seq></dc:creator>
          </rdf:Description></rdf:RDF>"#);
        let p = inspect(doc);
        assert_eq!(p.version, "2.0");
        assert_eq!(p.standards, ["PDF/A-2b", "PDF/UA-1"]);
        assert_eq!(p.title.as_deref(), Some("Salt & pepper"));
        assert_eq!(p.author.as_deref(), Some("Ada"));
    }

    #[test]
    fn ignores_unrelated_broken_or_oversized_xmp_without_losing_pdf_data() {
        let large = format!(
            r#"<m xmlns:a="http://www.aiim.org/pdfa/ns/id/" a:part="3">{}</m>"#,
            " ".repeat(MAX_XMP)
        );
        for xml in [
            r#"<m xmlns:pdfaid="urn:unrelated" pdfaid:part="3"/>"#,
            r#"<m xmlns:a="http://www.aiim.org/pdfa/ns/id/" a:part="3">"#,
            &large,
        ] {
            let mut doc = fixture();
            xmp(&mut doc, xml.as_bytes());
            let p = inspect(doc);
            assert!(p.standards.is_empty());
            assert_eq!(p.pages, Some(1));
        }
    }

    #[test]
    fn encrypted_flag_survives_empty_password_and_locked_text_is_not_shown() {
        for password in ["", "locked"] {
            let mut doc = fixture();
            let info = doc.add_object(dictionary! { "Title" => text_string("Report") });
            doc.trailer.set("Info", info);
            let id = Object::string_literal("metadata-test-id");
            doc.trailer.set("ID", vec![id.clone(), id]);
            let state = EncryptionState::try_from(EncryptionVersion::V2 {
                document: &doc,
                owner_password: "owner",
                user_password: password,
                key_length: 128,
                permissions: Permissions::PRINTABLE,
            })
            .unwrap();
            doc.encrypt(&state).unwrap();
            let p = inspect(doc);
            assert!(p.encrypted);
            assert_eq!(p.title.as_deref(), password.is_empty().then_some("Report"));
            if !password.is_empty() {
                assert_eq!(p.version, "1.5");
                assert_eq!(p.pages, None);
            }
        }
    }

    #[test]
    fn rejects_invalid_and_oversized_files() {
        let mut file = NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"%PDF-1.7\nbroken").unwrap();
        assert!(read(file.path()).is_none());
        fixture().save_to(file.as_file_mut()).unwrap();
        assert!(read(file.path()).is_some());
        file.as_file().set_len(MAX_FILE + 1).unwrap();
        assert!(read(file.path()).is_none());
    }
}

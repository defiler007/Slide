// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The library version a document is of, kept in the document itself so that it goes with it: as
//! custom properties in Word, Excel and PowerPoint files, and in the information of a PDF.

use std::fmt::Write as _;
use std::io::{Cursor, Read, Seek, Write as _};

use quick_xml::Reader;
use quick_xml::escape::escape;
use quick_xml::events::Event;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::office::attr;

/// Larger parts of a package are not looked into.
const MAX_PART: u64 = 4 * 1024 * 1024;
const TYPES: &str = "[Content_Types].xml";
const RELATIONS: &str = "_rels/.rels";
const CUSTOM: &str = "docProps/custom.xml";
const CUSTOM_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const VALUES_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
/// The set of properties a user can add to an Office file.
const USER_SET: &str = "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}";

/// Which version of what a document is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibraryMark {
    /// The library's name.
    pub name: String,
    /// The library's GUID.
    pub library: String,
    /// The document's GUID in the library.
    pub item: String,
    /// The library version it last changed in.
    pub version: String,
}

impl LibraryMark {
    /// The names it is kept under.
    pub const KEYS: [&'static str; 4] = [
        "SlideLibrary",
        "SlideLibraryID",
        "SlideItemID",
        "SlideVersion",
    ];

    /// What is kept under each of [`Self::KEYS`].
    #[must_use]
    pub fn values(&self) -> [&str; 4] {
        [&self.name, &self.library, &self.item, &self.version]
    }

    /// The mark in a document whose property of each name `get` knows.
    pub fn from_values(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let [name, library, item, version] = Self::KEYS.map(get);
        Some(Self {
            name: name.unwrap_or_default(),
            library: library?,
            item: item?,
            version: version?,
        })
    }
}

/// Why a document cannot carry its version.
#[derive(Debug, thiserror::Error)]
pub enum MarkError {
    /// Writing to it would break its digital signature.
    #[error("the document is signed")]
    Signed,
    /// It is locked, damaged or built in a way that can't be added to.
    #[error("the document can't be added to: {0}")]
    Unsupported(String),
}

impl MarkError {
    /// Anything that went wrong in reading or writing the document.
    pub fn unsupported(error: impl ToString) -> Self {
        Self::Unsupported(error.to_string())
    }
}

/// Whether a file with this extension, in lower case, is one that [`mark_office`] can write to.
#[must_use]
pub fn is_markable_office(extension: &str) -> bool {
    matches!(
        extension,
        "docx"
            | "docm"
            | "dotx"
            | "dotm"
            | "slidereport"
            | "xlsx"
            | "xlsm"
            | "xltx"
            | "xltm"
            | "pptx"
            | "pptm"
            | "potx"
            | "potm"
            | "ppsx"
            | "ppsm"
    )
}

/// The document in `bytes` with `mark` in place of the one it had. Everything else in it is copied
/// as it is.
///
/// # Errors
///
/// Fails when the document is signed, locked with a password or damaged.
pub fn mark_office(bytes: &[u8], mark: &LibraryMark) -> Result<Vec<u8>, MarkError> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(MarkError::unsupported)?;
    if zip.file_names().flatten().any(|name| is_signature(&name)) {
        return Err(MarkError::Signed);
    }
    let missing = |name: &str| MarkError::Unsupported(format!("{name} is missing"));
    let types = text_part(&mut zip, TYPES)?.ok_or_else(|| missing(TYPES))?;
    let relations = text_part(&mut zip, RELATIONS)?.ok_or_else(|| missing(RELATIONS))?;
    if relations.contains("http://purl.oclc.org/ooxml/") {
        // The strict kind has names of its own for all of this.
        return Err(MarkError::Unsupported("it is Strict Open XML".into()));
    }
    let held = custom_target(&relations);
    let target = held.clone().unwrap_or_else(|| CUSTOM.to_owned());
    let custom = text_part(&mut zip, &target)?;
    let mut parts = vec![(target.clone(), with_mark(custom.as_deref(), mark)?)];
    if held.is_none() {
        let relation = format!(
            "<Relationship xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\" \
             Id=\"rIdSlideLibrary\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/\
             relationships/custom-properties\" Target=\"{CUSTOM}\"/>"
        );
        parts.push((RELATIONS.into(), before_end(&relations, &relation)?));
    }
    if custom.is_none() {
        let part = format!(
            "<Override xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\" \
             PartName=\"/{target}\" ContentType=\"application/vnd.openxmlformats-officedocument.\
             custom-properties+xml\"/>"
        );
        parts.push((TYPES.into(), before_end(&types, &part)?));
    }
    let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(bytes.len() + 1024)));
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(MarkError::unsupported)?;
        let name = entry.name().map_err(MarkError::unsupported)?.to_string();
        if let Some(at) = parts.iter().position(|(part, _)| *part == name) {
            drop(entry);
            let (name, text) = parts.remove(at);
            write_part(&mut out, &name, &text)?;
        } else {
            out.raw_copy_file(entry).map_err(MarkError::unsupported)?;
        }
    }
    for (name, text) in parts {
        write_part(&mut out, &name, &text)?;
    }
    let out = out.finish().map_err(MarkError::unsupported)?;
    Ok(out.into_inner())
}

/// The mark in an Office document.
pub(crate) fn read_office(zip: &mut ZipArchive<impl Read + Seek>) -> Option<LibraryMark> {
    let relations = text_part(zip, RELATIONS).ok()??;
    let custom = text_part(zip, &custom_target(&relations)?).ok()??;
    let held = properties(&custom)?;
    LibraryMark::from_values(|key| {
        let found = held.iter().find(|property| property.name == key)?;
        Some(found.value.clone())
    })
}

fn is_signature(name: &str) -> bool {
    name.get(..15)
        .is_some_and(|start| start.eq_ignore_ascii_case("_xmlsignatures/"))
}

fn write_part(
    out: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    text: &str,
) -> Result<(), MarkError> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    out.start_file(name, options)
        .map_err(MarkError::unsupported)?;
    out.write_all(text.as_bytes())
        .map_err(MarkError::unsupported)
}

/// The text of a part, `None` if there is no such part.
fn text_part(
    zip: &mut ZipArchive<impl Read + Seek>,
    name: &str,
) -> Result<Option<String>, MarkError> {
    let Some(index) = zip.index_for_name(name) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    zip.by_index(index)
        .map_err(MarkError::unsupported)?
        .take(MAX_PART + 1)
        .read_to_end(&mut bytes)
        .map_err(MarkError::unsupported)?;
    if bytes.len() as u64 > MAX_PART {
        return Err(MarkError::Unsupported(format!("{name} is too large")));
    }
    let text = String::from_utf8(bytes).map_err(MarkError::unsupported)?;
    Ok(Some(text.trim_start_matches('\u{feff}').to_owned()))
}

/// The part with the custom properties, by its relationship.
fn custom_target(relations: &str) -> Option<String> {
    let mut reader = Reader::from_str(relations);
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "Relationship" => {
                if attr(&e, "Type").is_some_and(|kind| kind.ends_with("/custom-properties")) {
                    let target = attr(&e, "Target")?;
                    return Some(target.trim_start_matches('/').to_owned());
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// One custom property, and where it is in the part.
struct Property {
    name: String,
    value: String,
    number: u32,
    from: usize,
    to: usize,
}

fn properties(xml: &str) -> Option<Vec<Property>> {
    let mut reader = Reader::from_str(xml);
    let mut out: Vec<Property> = Vec::new();
    let mut open = false;
    loop {
        let from = usize::try_from(reader.buffer_position()).ok()?;
        match reader.read_event().ok()? {
            Event::Start(e) if e.local_name().as_ref() == "property" => {
                open = true;
                out.push(Property {
                    name: attr(&e, "name").unwrap_or_default(),
                    value: String::new(),
                    number: attr(&e, "pid").and_then(|n| n.parse().ok()).unwrap_or(0),
                    from,
                    to: from,
                });
            }
            Event::Text(text) if open => {
                if let Some(last) = out.last_mut() {
                    last.value.push_str(&text.xml10_content());
                }
            }
            Event::GeneralRef(r) if open => {
                let said = match r.resolve_char_ref().ok()? {
                    Some(c) => c.to_string(),
                    None => quick_xml::escape::resolve_xml_entity(&r)?.to_owned(),
                };
                if let Some(last) = out.last_mut() {
                    last.value.push_str(&said);
                }
            }
            Event::End(e) if e.local_name().as_ref() == "property" => {
                open = false;
                if let Some(last) = out.last_mut() {
                    last.to = usize::try_from(reader.buffer_position()).ok()?;
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => return (!open).then_some(out),
            _ => {}
        }
    }
}

/// The custom properties `xml`, or none, with `mark` among them.
fn with_mark(xml: Option<&str>, mark: &LibraryMark) -> Result<String, MarkError> {
    let mut text = xml.map_or_else(
        || {
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                 <Properties xmlns=\"{CUSTOM_NS}\" xmlns:vt=\"{VALUES_NS}\"></Properties>"
            )
        },
        str::to_owned,
    );
    let held = properties(&text)
        .ok_or_else(|| MarkError::Unsupported("its properties are damaged".into()))?;
    let own = |property: &&Property| LibraryMark::KEYS.contains(&property.name.as_str());
    // 0 and 1 are not for properties of the user's.
    let mut number = held.iter().map(|p| p.number).max().unwrap_or(0).max(1);
    for property in held.iter().rev().filter(own) {
        text.replace_range(property.from..property.to, "");
    }
    let mut added = String::new();
    for (key, value) in LibraryMark::KEYS.into_iter().zip(mark.values()) {
        number = number.saturating_add(1);
        let value: String = value.chars().filter(|c| !c.is_control()).collect();
        let _ = write!(
            added,
            "<property xmlns=\"{CUSTOM_NS}\" fmtid=\"{USER_SET}\" pid=\"{number}\" name=\"{key}\">\
             <vt:lpwstr xmlns:vt=\"{VALUES_NS}\">{}</vt:lpwstr></property>",
            escape(value.as_str())
        );
    }
    before_end(&text, &added)
}

/// `xml` with `added` as the last thing in its root.
fn before_end(xml: &str, added: &str) -> Result<String, MarkError> {
    let at = xml
        .rfind("</")
        .ok_or_else(|| MarkError::Unsupported("a part of it is empty".into()))?;
    Ok(format!("{}{added}{}", &xml[..at], &xml[at..]))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test may stop at the first error")]

    use super::*;
    use crate::office_properties;

    const TYPES_XML: &str = "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.\
        org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\
        \"/></Types>";
    const RELATIONS_XML: &str = "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/\
        2006/relationships\"><Relationship Id=\"rId1\" Type=\"x/officeDocument\" \
        Target=\"word/document.xml\"/></Relationships>";

    fn package(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in parts {
            write_part(&mut out, name, text).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn document() -> Vec<u8> {
        package(&[
            (TYPES, TYPES_XML),
            (RELATIONS, RELATIONS_XML),
            ("word/document.xml", "<document/>"),
        ])
    }

    fn part(bytes: &[u8], name: &str) -> String {
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        text_part(&mut zip, name).unwrap().unwrap()
    }

    fn read(bytes: &[u8]) -> Option<LibraryMark> {
        office_properties::read(Cursor::new(bytes))?.library
    }

    fn mark(version: &str) -> LibraryMark {
        LibraryMark {
            name: "Έλεγχος & <ISA>".into(),
            library: "lib".into(),
            item: "item".into(),
            version: version.into(),
        }
    }

    #[test]
    fn a_document_says_which_version_it_is() {
        let bytes = document();
        assert_eq!(read(&bytes), None);
        let one = mark_office(&bytes, &mark("1")).unwrap();
        assert_eq!(read(&one), Some(mark("1")));
        assert_eq!(part(&one, "word/document.xml"), "<document/>");
        assert_eq!(
            part(&one, TYPES).matches("custom-properties+xml").count(),
            1
        );
        // The next version takes the place of the last.
        let two = mark_office(&one, &mark("2")).unwrap();
        assert_eq!(read(&two), Some(mark("2")));
        assert_eq!(part(&two, CUSTOM).matches("SlideVersion").count(), 1);
        assert_eq!(part(&two, RELATIONS), part(&one, RELATIONS));
        assert_eq!(part(&two, TYPES), part(&one, TYPES));
    }

    #[test]
    fn properties_of_the_users_own_stay() {
        let relations = RELATIONS_XML.replace(
            "</Relationships>",
            "<Relationship Id=\"rId2\" Type=\"http://x/custom-properties\" Target=\"/own/p.xml\"/>\
             </Relationships>",
        );
        let own = format!(
            "<op:Properties xmlns:op=\"{CUSTOM_NS}\" xmlns:v=\"{VALUES_NS}\"><op:property \
             fmtid=\"{USER_SET}\" pid=\"7\" name=\"Client\"><v:lpwstr>Acme</v:lpwstr></op:property>\
             </op:Properties>"
        );
        let bytes = package(&[
            (TYPES, TYPES_XML),
            (RELATIONS, &relations),
            ("own/p.xml", &own),
        ]);
        let marked = mark_office(&bytes, &mark("1")).unwrap();
        assert_eq!(read(&marked), Some(mark("1")));
        let custom = part(&marked, "own/p.xml");
        assert!(
            custom.contains("Acme") && custom.contains("pid=\"8\""),
            "{custom}"
        );
        assert_eq!(part(&marked, TYPES), TYPES_XML);
    }

    #[test]
    fn a_signed_or_locked_document_is_left_alone() {
        let signed = package(&[
            (TYPES, TYPES_XML),
            (RELATIONS, RELATIONS_XML),
            ("_xmlsignatures/origin.sigs", ""),
        ]);
        assert!(matches!(
            mark_office(&signed, &mark("1")),
            Err(MarkError::Signed)
        ));
        let strict = RELATIONS_XML.replace("x/officeDocument", "http://purl.oclc.org/ooxml/x");
        let strict = package(&[(TYPES, TYPES_XML), (RELATIONS, &strict)]);
        assert!(mark_office(&strict, &mark("1")).is_err());
        // With a password it is no package at all.
        assert!(mark_office(b"\xd0\xcf\x11\xe0", &mark("1")).is_err());
        let bare = package(&[("word/document.xml", "<document/>")]);
        assert!(mark_office(&bare, &mark("1")).is_err());
    }
}

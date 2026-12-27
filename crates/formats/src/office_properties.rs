// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Saved Office Open XML properties, indexes and signature declarations. Never open the
//! document body, individual sheets, embedded files or VBA.

mod signatures;

use std::io::{Read, Seek, SeekFrom};

use quick_xml::Reader;
use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::{BytesStart, Event};
use zip::{CompressionMethod, ZipArchive};

use crate::office::MAX_FILE;

const MAX_PART: u64 = 1024 * 1024;
const MAX_VALUE: usize = 512;

/// Metadata embedded in the document, independent of its file system attributes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OfficeProperties {
    /// Document title, not its file name.
    pub title: Option<String>,
    /// Names from the document's creator field.
    pub authors: Option<String>,
    /// Topic recorded by the author.
    pub subject: Option<String>,
    /// Application that wrote the document.
    pub application: Option<String>,
    /// User recorded at the last save.
    pub last_saved_by: Option<String>,
    /// Creation date as stored, including any time zone.
    pub created: Option<String>,
    /// Modification date as stored, including any time zone.
    pub modified: Option<String>,
    /// Saved page count.
    pub pages: Option<u32>,
    /// Saved word count.
    pub words: Option<u32>,
    /// Sheets in the workbook, including hidden sheets.
    pub sheets: Option<u32>,
    /// Slides in the presentation, including hidden slides.
    pub slides: Option<u32>,
    /// Document signatures declared in the package, without verification.
    pub signatures: Vec<crate::signature::DocumentSignature>,
    /// The version of a Slide library's document it is.
    pub library: Option<crate::library_mark::LibraryMark>,
}

/// Read the conventional package parts independently. A malformed or oversized part does
/// not hide the others, and an unreadable or protected document has no properties.
pub fn read(mut reader: impl Read + Seek) -> Option<OfficeProperties> {
    if reader.seek(SeekFrom::End(0)).ok()? > MAX_FILE {
        return None;
    }
    reader.rewind().ok()?;
    let mut zip = ZipArchive::new(reader).ok()?;
    if zip.len() > 50_000 {
        return None;
    }
    let mut props = part(&mut zip, "docProps/core.xml")
        .and_then(|xml| core_properties(&xml))
        .unwrap_or_default();
    if let Some(app) = part(&mut zip, "docProps/app.xml").and_then(|xml| app_properties(&xml)) {
        props.application = app.application;
        props.pages = app.pages;
        props.words = app.words;
        props.slides = app.slides;
        props.sheets = app.sheets;
    }
    // Saved counts can be missing or stale. The index lists the current sheets/slides.
    if let Some(xml) = part(&mut zip, "xl/workbook.xml") {
        props.sheets = count(&xml, "workbook", "sheets", "sheet").or(props.sheets);
    }
    if let Some(xml) = part(&mut zip, "ppt/presentation.xml") {
        props.slides = count(&xml, "presentation", "sldIdLst", "sldId").or(props.slides);
    }
    props.signatures = signatures::read(&mut zip);
    props.library = crate::library_mark::read_office(&mut zip);
    (props != OfficeProperties::default()).then_some(props)
}

fn part(zip: &mut ZipArchive<impl Read + Seek>, name: &str) -> Option<Vec<u8>> {
    let index = zip.index_for_name(name).or_else(|| {
        zip.file_names()
            .position(|n| n.is_ok_and(|n| n.eq_ignore_ascii_case(name)))
    })?;
    part_at(zip, index)
}

fn part_at(zip: &mut ZipArchive<impl Read + Seek>, index: usize) -> Option<Vec<u8>> {
    let entry = zip.by_index_data(index).ok()?;
    if entry.size() > MAX_PART
        || entry.compressed_size() > 2 * MAX_PART
        || !matches!(
            entry.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        )
    {
        return None;
    }
    let mut bytes = Vec::new();
    // Do not trust the size claimed in the directory.
    zip.by_index(index)
        .ok()?
        .take(MAX_PART + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_PART).then_some(bytes)
}

fn core_properties(xml: &[u8]) -> Option<OfficeProperties> {
    let mut props = OfficeProperties::default();
    visit(xml, "coreProperties", |path, text| {
        let [field] = path else { return };
        if text.is_empty() {
            return;
        }
        let value = || text.chars().take(MAX_VALUE).collect::<String>();
        match field.as_str() {
            "title" => props.title = Some(value()),
            "subject" => props.subject = Some(value()),
            "creator" => {
                let authors = props.authors.get_or_insert_default();
                if authors.is_empty() {
                    *authors = value();
                } else if authors.len() + text.len() + 2 <= MAX_VALUE {
                    authors.push_str("; ");
                    authors.push_str(text);
                }
            }
            "lastModifiedBy" => props.last_saved_by = Some(value()),
            "created" => props.created = Some(value()),
            "modified" => props.modified = Some(value()),
            _ => {}
        }
    })?;
    Some(props)
}

fn app_properties(xml: &[u8]) -> Option<OfficeProperties> {
    let mut props = OfficeProperties::default();
    let mut worksheets = false;
    visit(xml, "Properties", |path, text| {
        match path {
            [field] => match field.as_str() {
                "Application" if !text.is_empty() => {
                    props.application = Some(text.chars().take(MAX_VALUE).collect());
                }
                "Pages" => props.pages = text.parse().ok(),
                "Words" => props.words = text.parse().ok(),
                "Slides" => props.slides = text.parse().ok(),
                "Sheets" | "Worksheets" => props.sheets = text.parse().ok(),
                _ => {}
            },
            // Excel's HeadingPairs alternates labels and counts. Other pairs may refer to
            // named ranges or charts, so the total number of part titles isn't a sheet count.
            [pairs, vector, variant, field]
                if pairs == "HeadingPairs" && vector == "vector" && variant == "variant" =>
            {
                if worksheets && field == "i4" {
                    props.sheets = text.parse().ok();
                }
                worksheets = text.eq_ignore_ascii_case("Worksheets");
            }
            _ => {}
        }
    })?;
    Some(props)
}

fn count(xml: &[u8], root: &str, list: &str, item: &str) -> Option<u32> {
    let mut total = 0;
    visit(xml, root, |path, _| {
        if path == [list, item] {
            total += 1;
        }
    })?;
    (total > 0).then_some(total)
}

/// Visit leaf text and empty elements by local name. Reject DTDs, partial documents and
/// excessive nesting; only predefined and numeric references are decoded.
fn visit(xml: &[u8], root: &str, leaf: impl FnMut(&[String], &str)) -> Option<()> {
    visit_with_start(xml, root, |_, _| {}, leaf)
}

fn visit_with_start(
    xml: &[u8],
    root: &str,
    mut start: impl FnMut(&[String], &BytesStart<'_>),
    mut leaf: impl FnMut(&[String], &str),
) -> Option<()> {
    let mut reader = Reader::from_reader(xml.strip_prefix(b"\xef\xbb\xbf").unwrap_or(xml));
    reader.config_mut().expand_empty_elements = true;
    let mut path = Vec::new();
    let mut text = String::new();
    let mut is_leaf = false;
    let mut seen_root = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                let name = e.local_name();
                if path.is_empty() {
                    if seen_root || name.as_ref() != root {
                        return None;
                    }
                    seen_root = true;
                }
                if path.len() >= 32 {
                    return None;
                }
                path.push(name.as_ref().to_owned());
                start(&path[1..], &e);
                text.clear();
                is_leaf = true;
            }
            Event::Text(t) if is_leaf => text.push_str(&t.xml10_content()),
            Event::CData(t) if is_leaf => text.push_str(&t),
            Event::GeneralRef(r) if is_leaf => {
                if let Some(c) = r.resolve_char_ref().ok()? {
                    text.push(c);
                } else {
                    text.push_str(resolve_xml_entity(&r)?);
                }
            }
            Event::End(_) => {
                if is_leaf && path.len() > 1 {
                    leaf(&path[1..], text.trim());
                }
                path.pop()?;
                is_leaf = false;
            }
            Event::DocType(_) => return None,
            Event::Eof => return (seen_root && path.is_empty()).then_some(()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::office::fixtures::package;

    #[test]
    fn reads_saved_fields_without_opening_the_body_or_macros() {
        let core = b"<cp:coreProperties>
            <dc:title> Plan &amp; <![CDATA[budget]]> &#x1F4C8; </dc:title>
            <dc:creator>Ada</dc:creator><dc:creator>Lin</dc:creator>
            <dc:subject>Q1</dc:subject><cp:lastModifiedBy>Sam</cp:lastModifiedBy>
            <dcterms:created>2023-01-02T10:00:00Z</dcterms:created>
            <dcterms:modified>2024-02-03T11:12:13+01:00</dcterms:modified>
        </cp:coreProperties>";
        let app = b"<Properties><Application>Word</Application>
            <Pages>7</Pages><Words>0</Words></Properties>";
        let bytes = package(&[
            ("docProps/Core.xml", core),
            ("docProps/app.xml", app),
            ("word/vbaProject.bin", b"ignored"),
            ("word/document.xml", b"not xml"),
        ]);
        let props = read(Cursor::new(bytes)).unwrap();
        assert_eq!(props.title.as_deref(), Some("Plan & budget 📈"));
        assert_eq!(props.authors.as_deref(), Some("Ada; Lin"));
        assert_eq!(props.subject.as_deref(), Some("Q1"));
        assert_eq!(props.application.as_deref(), Some("Word"));
        assert_eq!(props.last_saved_by.as_deref(), Some("Sam"));
        assert_eq!(props.created.as_deref(), Some("2023-01-02T10:00:00Z"));
        assert_eq!(props.modified.as_deref(), Some("2024-02-03T11:12:13+01:00"));
        assert_eq!((props.pages, props.words), (Some(7), Some(0)));
    }

    #[test]
    fn counts_sheets_not_named_ranges_and_prefers_the_workbook_index() {
        let app = b"<Properties><HeadingPairs><vt:vector>
            <vt:variant><vt:lpstr>Worksheets</vt:lpstr></vt:variant><vt:variant><vt:i4>3</vt:i4></vt:variant>
            <vt:variant><vt:lpstr>Named Ranges</vt:lpstr></vt:variant><vt:variant><vt:i4>5</vt:i4></vt:variant>
        </vt:vector></HeadingPairs></Properties>";
        assert_eq!(app_properties(app).unwrap().sheets, Some(3));
        let workbook =
            br#"<workbook><sheets><sheet/><sheet state="hidden"></sheet></sheets></workbook>"#;
        let bytes = package(&[("docProps/app.xml", app), ("xl/workbook.xml", workbook)]);
        assert_eq!(read(Cursor::new(bytes)).unwrap().sheets, Some(2));
    }

    #[test]
    fn counts_only_slides_in_the_slide_list_and_falls_back_to_saved_count() {
        let presentation = b"<p:presentation><p:sldIdLst><p:sldId/><p:sldId/></p:sldIdLst>
            <p:extLst><p:sldId/></p:extLst></p:presentation>";
        let bytes = package(&[("ppt/presentation.xml", presentation)]);
        assert_eq!(read(Cursor::new(bytes)).unwrap().slides, Some(2));
        let bytes = package(&[
            ("ppt/presentation.xml", b"<presentation><sldIdLst><sldId/>"),
            (
                "docProps/app.xml",
                b"<Properties><Slides>9</Slides></Properties>",
            ),
        ]);
        assert_eq!(read(Cursor::new(bytes)).unwrap().slides, Some(9));
    }

    #[test]
    fn rejects_bad_or_excessive_parts_independently() {
        assert_eq!(read(Cursor::new(b"not a zip")), None);
        let large = format!(
            "<coreProperties><title>{}</title></coreProperties>",
            "a".repeat(MAX_PART as usize)
        );
        let dtd =
            "<!DOCTYPE x [<!ENTITY a 'test'>]><coreProperties><title>&a;</title></coreProperties>";
        let deep = format!(
            "<coreProperties>{}{}</coreProperties>",
            "<a>".repeat(40),
            "</a>".repeat(40)
        );
        for core in [
            large.as_str(),
            dtd,
            &deep,
            "<coreProperties><title>bad</title>",
        ] {
            let bytes = package(&[
                ("docProps/core.xml", core.as_bytes()),
                (
                    "docProps/app.xml",
                    b"<Properties><Words>42</Words><Pages>-2</Pages></Properties>",
                ),
            ]);
            assert_eq!(
                read(Cursor::new(bytes)),
                Some(OfficeProperties {
                    words: Some(42),
                    ..OfficeProperties::default()
                })
            );
        }
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Small in-memory compound files for format and UI tests.

use std::io::{Cursor, Write as _};

use cfb::{CompoundFile, Version};

#[expect(
    clippy::expect_used,
    reason = "failure to construct a fixture should stop the test"
)]
pub(super) fn compound(streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(Vec::new()))
        .expect("create compound file");
    for (name, bytes) in streams {
        file.create_stream(*name)
            .expect("create stream")
            .write_all(bytes)
            .expect("write stream");
    }
    file.into_inner().into_inner()
}

/// Word document with a compressed prefix followed by a Unicode body.
pub fn doc(text: &str) -> Vec<u8> {
    let (word, table) = doc_parts(text);
    compound(&[("WordDocument", &word), ("1Table", &table)])
}

pub(super) fn doc_parts(text: &str) -> (Vec<u8>, Vec<u8>) {
    let mut word = vec![0; 1024];
    word[0..4].copy_from_slice(&[0xec, 0xa5, 0xc1, 0]);
    word[10..12].copy_from_slice(&0x0204u16.to_le_bytes());
    let count = 2 + text.encode_utf16().count() as u32;
    word[76..80].copy_from_slice(&count.to_le_bytes());
    // Physical order deliberately differs from logical order. Only ccpText is body text.
    word.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    word.extend("footnote".encode_utf16().flat_map(u16::to_le_bytes));
    let compressed = 0x4000_0000 | (word.len() as u32 * 2);
    word.extend([0x80, b' ']);
    let mut table = vec![1, 1, 0, 0, 2, 28, 0, 0, 0];
    for cp in [0, 2, count + 8] {
        table.extend(cp.to_le_bytes());
    }
    for offset in [compressed, 1024] {
        table.extend([0, 0]);
        table.extend(offset.to_le_bytes());
        table.extend([0, 0]);
    }
    word[422..426].copy_from_slice(&(table.len() as u32).to_le_bytes());
    (word, table)
}

pub(super) fn record(data: &mut Vec<u8>, kind: u16, body: &[u8]) {
    data.extend(kind.to_le_bytes());
    data.extend((body.len() as u16).to_le_bytes());
    data.extend(body);
}

pub(super) fn workbook(globals: &[u8], cells: &[u8]) -> Vec<u8> {
    let mut book = Vec::new();
    record(&mut book, 0x0809, &[0, 6, 5, 0]);
    let mut offsets = Vec::new();
    for (name, state, kind) in [
        ("Data", 0, 0),
        ("Hidden", 1, 0),
        ("Macro", 0, 1),
        ("More", 0, 0),
    ] {
        offsets.push(book.len() + 4);
        let mut bound = vec![0, 0, 0, 0, state, kind, name.len() as u8, 0];
        bound.extend(name.as_bytes());
        record(&mut book, 0x0085, &bound);
    }
    book.extend(globals);
    record(&mut book, 10, &[]);
    for (row, at) in offsets.into_iter().enumerate() {
        let pos = book.len() as u32;
        book[at..at + 4].copy_from_slice(&pos.to_le_bytes());
        record(&mut book, 0x0809, &[0, 6, 0x10, 0]);
        if row == 0 {
            book.extend(cells);
        } else {
            record(&mut book, 0x027e, &[1, 0, 1, 0, 0, 0, 10, 0, 0, 0]);
        }
        record(&mut book, 10, &[]);
    }
    compound(&[("Workbook", &book)])
}

/// BIFF8 workbook with two visible worksheets and a shared string spanning records.
pub fn xls() -> Vec<u8> {
    let mut globals = Vec::new();
    record(
        &mut globals,
        0x00fc,
        &[1, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, b'H', b'i'],
    );
    record(&mut globals, 0x003c, &[1, 0x16, 0x4e]);
    let mut cells = Vec::new();
    record(&mut cells, 0x00fd, &[0; 10]);
    workbook(&globals, &cells)
}

pub(super) const CONTAINER: u16 = 0xf;

/// One PowerPoint record: `head` is its version and instance.
pub(super) fn ppt_record(head: u16, kind: u16, body: &[u8]) -> Vec<u8> {
    let mut record = Vec::new();
    record.extend(head.to_le_bytes());
    record.extend(kind.to_le_bytes());
    record.extend((body.len() as u32).to_le_bytes());
    record.extend(body);
    record
}

/// A text atom in UTF-16.
pub(super) fn ppt_text(kind: u16, text: &str) -> Vec<u8> {
    let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    ppt_record(0, kind, &units)
}

/// A slide with a text box that has this text atom.
pub(super) fn ppt_slide(atom: &[u8]) -> Vec<u8> {
    let text_box = ppt_record(CONTAINER, 0xf00d, atom);
    let drawing = ppt_record(CONTAINER, 0x040c, &text_box);
    ppt_record(CONTAINER, 0x03ee, &drawing)
}

/// The document object: a slide list with these ids and outline texts, a master with the id 90,
/// a footer and the name of a font.
pub(super) fn ppt_document(slides: &[(u32, &str)]) -> Vec<u8> {
    let listed = |id: u32| {
        let mut body = id.to_le_bytes().to_vec();
        body.resize(20, 0);
        ppt_record(0, 0x03f3, &body)
    };
    let mut outline = Vec::new();
    for (id, text) in slides {
        outline.extend(listed(*id));
        outline.extend(ppt_text(0x0fa0, text));
    }
    let masters = [listed(90), ppt_text(0x0fa0, "master outline")].concat();
    let body = [
        ppt_record(CONTAINER, 0x03f2, &ppt_text(0x0fba, "Arial")),
        // Marked as a container, but what is in it is a zip: Office writes it like this.
        ppt_record(CONTAINER, 0x0428, b"PK\x03\x04\x14\0\x06\0\x08\0\0\0"),
        ppt_record(CONTAINER | 1 << 4, 0x0ff0, &masters),
        ppt_record(CONTAINER, 0x0ff0, &outline),
        ppt_record(CONTAINER | 3 << 4, 0x0fd9, &ppt_text(0x0fba, "the footer")),
    ]
    .concat();
    ppt_record(CONTAINER, 0x03e8, &body)
}

/// Adds a save with these objects, by id (1 is the document). Returns the offset of its edit.
pub(super) fn ppt_save(stream: &mut Vec<u8>, last: u32, objects: &[(u32, Vec<u8>)]) -> u32 {
    let mut directory = Vec::new();
    for (id, object) in objects {
        directory.extend((id | 1 << 20).to_le_bytes());
        directory.extend((stream.len() as u32).to_le_bytes());
        stream.extend(object);
    }
    let place = stream.len() as u32;
    stream.extend(ppt_record(0, 0x1772, &directory));
    let edit = stream.len() as u32;
    let body: Vec<u8> = [0, 0, last, place, 1, 100, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    stream.extend(ppt_record(0, 0x0ff5, &body));
    edit
}

pub(super) fn ppt_user(edit: u32, token: u32) -> Vec<u8> {
    let body: Vec<u8> = [20, token, edit]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    ppt_record(0, 0x0ff6, &body)
}

pub(super) fn ppt_file(stream: &[u8], edit: u32) -> Vec<u8> {
    compound(&[
        ("PowerPoint Document", stream),
        ("Current User", &ppt_user(edit, 0xe391_c05f)),
    ])
}

/// Presentation with these texts, each in a text box on a slide of its own.
pub fn ppt(slides: &[&str]) -> Vec<u8> {
    let ids: Vec<_> = (2..).zip(slides).map(|(id, _)| (id, "")).collect();
    let mut objects = vec![(1, ppt_document(&ids))];
    for ((id, _), text) in ids.iter().zip(slides) {
        objects.push((*id, ppt_slide(&ppt_text(0x0fa0, text))));
    }
    objects.push((90, ppt_slide(&ppt_text(0x0fa0, "Click to edit"))));
    let mut stream = Vec::new();
    let edit = ppt_save(&mut stream, 0, &objects);
    ppt_file(&stream, edit)
}

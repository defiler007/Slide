// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use std::io::Cursor;

use super::super::fixtures::{
    CONTAINER, compound, doc, doc_parts, ppt, ppt_document, ppt_file, ppt_record, ppt_save,
    ppt_slide, ppt_text, ppt_user, record, workbook, xls,
};
use super::super::search::{search_legacy, search_within};
use crate::office::OfficeKind::{Document, Presentation, Workbook};
use crate::office::{
    MAX_BLOCKS, MAX_TEXT, OfficeError, OfficeKind, SHEET_COLS, SHEET_ROWS, Searched,
};

/// Every line of a file, and how its search ended.
fn read(
    bytes: &[u8],
    kind: OfficeKind,
    budget: u64,
) -> (Vec<String>, Result<Searched<()>, OfficeError>) {
    let mut lines = Vec::new();
    let end = search_within(
        Cursor::new(bytes),
        kind,
        budget,
        &mut || false,
        &mut |line| {
            lines.push(line.to_owned());
            None
        },
    );
    (lines, end)
}

fn lines(bytes: &[u8], kind: OfficeKind) -> Vec<String> {
    let (lines, end) = read(bytes, kind, u64::MAX);
    assert!(matches!(end, Ok(Searched::Nothing)), "{end:?}: {lines:?}");
    lines
}

/// Whether `text` is in a file, as a search of the whole finds it.
fn finds(bytes: &[u8], kind: OfficeKind, text: &str) -> bool {
    let mut found = |line: &str| line.contains(text).then_some(());
    let end = search_legacy(Cursor::new(bytes), kind, true, &mut || false, &mut found);
    matches!(end, Ok(Searched::Found(())))
}

fn protected(bytes: &[u8], kind: OfficeKind) -> bool {
    matches!(read(bytes, kind, u64::MAX).1, Err(OfficeError::Protected))
}

fn label(row: u16, column: u16, text: &str) -> Vec<u8> {
    let mut body = Vec::new();
    for value in [row, column, 0, text.len() as u16] {
        body.extend(value.to_le_bytes());
    }
    body.push(0);
    body.extend(text.as_bytes());
    let mut cell = Vec::new();
    record(&mut cell, 0x0204, &body);
    cell
}

#[test]
fn doc_reads_every_story_without_field_codes() {
    let bytes = doc(
        "Résumé\t世界🌍\r\x13LINK \x13nested\x14value\x15 secret\x14cached\x15\x0cA\x0bB\r\x13open\rrest\r",
    );
    assert_eq!(
        lines(&bytes, Document),
        ["€ Résumé 世界🌍", "cached", "A B", "rest", "footnote"]
    );
}

#[test]
fn text_past_the_preview_limits_is_found() {
    let bytes = doc(&format!(
        "{}{}needle\r",
        "\r".repeat(MAX_BLOCKS),
        "a".repeat(MAX_TEXT)
    ));
    assert!(finds(&bytes, Document, "needle"));
    assert!(finds(&bytes, Document, "footnote"));

    let mut cells = label(SHEET_ROWS as u16 + 1, 0, "far down");
    cells.extend(label(0, SHEET_COLS as u16 + 1, "far right"));
    let long = format!("{}needle", "a".repeat(5000));
    cells.extend(label(0, 0, &long));
    let bytes = workbook(&[], &cells);
    for text in ["far down", "far right", "needle"] {
        assert!(finds(&bytes, Workbook, text), "{text}");
    }

    let slides = vec!["slide"; 400];
    let bytes = ppt(&[slides.as_slice(), &["needle"]].concat());
    assert!(finds(&bytes, Presentation, "needle"));
}

#[test]
fn a_match_across_the_pieces_of_a_huge_line_is_found() {
    for before in [65_530, 65_536, 70_000] {
        let bytes = doc(&format!("{}needle", "a".repeat(before)));
        assert!(finds(&bytes, Document, "needle"), "{before}");
    }
}

#[test]
fn xls_reads_every_sheet_and_shared_string() {
    // The value 2 in "Hidden" and "More", but not in the macro sheet.
    assert_eq!(lines(&xls(), Workbook), ["Hi世", "2", "2"]);
}

#[test]
fn xls_reads_numbers_as_shown_and_as_stored() {
    let mut globals = Vec::new();
    record(&mut globals, 0x00e0, &[0, 0, 0, 0]);
    record(&mut globals, 0x00e0, &[0, 0, 14, 0]);
    let mut cells = Vec::new();
    let mut number = vec![0, 0, 0, 0, 1, 0];
    number.extend(1.0f64.to_le_bytes());
    record(&mut cells, 0x0203, &number);
    let mut run = vec![0, 0, 1, 0];
    run.extend([0, 0, 0xfe, 255, 255, 255, 0, 0, 15, 0, 0, 0, 2, 0]);
    record(&mut cells, 0x00bd, &run);
    let mut formula = vec![0; 6];
    formula.extend(42.5f64.to_le_bytes());
    record(&mut cells, 6, &formula);
    record(&mut cells, 0x0205, &[0, 0, 4, 0, 0, 0, 1, 0]);
    record(
        &mut cells,
        6,
        &[0, 0, 5, 0, 0, 0, 2, 0, 7, 0, 0, 0, 255, 255],
    );
    // A shared formula with a text result, which goes on in another record
    record(
        &mut cells,
        6,
        &[0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255],
    );
    record(&mut cells, 0x04bc, &[0; 12]);
    record(&mut cells, 0x0207, &[4, 0, 0, b'o', b'k']);
    record(&mut cells, 0x003c, &[1, 0x16, 0x4e, b'!', 0]);
    assert_eq!(
        lines(&workbook(&globals, &cells), Workbook),
        [
            "1900-01-01",
            "1",
            "-1",
            "0.03",
            "42.5",
            "TRUE",
            "#DIV/0!",
            "ok世!",
            "2",
            "2"
        ]
    );
}

#[test]
fn xls_goes_on_after_what_it_cant_read() {
    let mut globals = Vec::new();
    // Claims more strings than there are.
    record(
        &mut globals,
        0x00fc,
        &[255, 255, 255, 255, 255, 255, 255, 255, 1, 0, 0, b'a'],
    );
    let mut cells = Vec::new();
    record(&mut cells, 0x0203, &[0; 3]);
    cells.extend(label(0, 0, "after"));
    let (lines, end) = read(&workbook(&globals, &cells), Workbook, u64::MAX);
    assert_eq!(lines, ["a", "after", "2", "2"]);
    assert!(matches!(end, Ok(Searched::Broken)));
}

#[test]
fn ppt_reads_slides_outline_and_footers_but_no_masters() {
    let mut stream = Vec::new();
    let objects = [
        (1, ppt_document(&[(2, "First\rtitle🌍"), (3, "")])),
        (2, ppt_slide(&ppt_record(0, 0x0fa8, b"menu\xe9\x0bbar"))),
        (3, ppt_slide(&ppt_text(0x0fa0, "世界"))),
        (90, ppt_slide(&ppt_text(0x0fa0, "Click to edit"))),
    ];
    let edit = ppt_save(&mut stream, 0, &objects);
    assert_eq!(
        lines(&ppt_file(&stream, edit), Presentation),
        ["First", "title🌍", "the footer", "menué", "bar", "世界"]
    );
}

#[test]
fn ppt_leaves_out_deleted_slides_and_earlier_versions() {
    let slide = |text: &str| ppt_slide(&ppt_text(0x0fa0, text));
    let mut stream = Vec::new();
    let first = [
        (1, ppt_document(&[(2, ""), (3, ""), (4, "")])),
        (2, slide("old")),
        (3, slide("deleted")),
        (4, slide("kept")),
    ];
    let edit = ppt_save(&mut stream, 0, &first);
    let second = [(1, ppt_document(&[(2, ""), (4, "")])), (2, slide("new"))];
    let edit = ppt_save(&mut stream, edit, &second);
    assert_eq!(
        lines(&ppt_file(&stream, edit), Presentation),
        ["the footer", "new", "kept"]
    );
}

#[test]
fn ppt_with_offsets_that_go_in_circles_ends() {
    let mut stream = Vec::new();
    // Every listed slide is the document itself, and the last save is its own predecessor.
    let document = ppt_document(&[(1, "again"); 500]);
    let edit = ppt_save(&mut stream, 0, &[(1, document)]);
    let at = edit as usize + 16;
    stream[at..at + 4].copy_from_slice(&edit.to_le_bytes());
    let (read, end) = read(&ppt_file(&stream, edit), Presentation, u64::MAX);
    assert!(read.len() < 5000, "{}", read.len());
    assert!(matches!(end, Ok(Searched::Broken)));
    // Containers in containers, deeper than any stack
    let mut nested = Vec::new();
    for depth in (0..100_000_u32).rev() {
        nested.extend(CONTAINER.to_le_bytes());
        nested.extend(0xf003_u16.to_le_bytes());
        nested.extend((depth * 8).to_le_bytes());
    }
    let mut stream = Vec::new();
    let edit = ppt_save(&mut stream, 0, &[(1, nested)]);
    assert!(lines(&ppt_file(&stream, edit), Presentation).is_empty());
}

#[test]
fn a_quick_search_is_cut_at_its_cap_and_a_whole_one_isnt() {
    let filler = "some text\r".repeat(5000);
    let text = format!("{filler}needle\r");
    let samples = [
        (doc(&text), Document),
        (workbook(&[], &label(0, 0, "needle").repeat(5000)), Workbook),
        (ppt(&[&text]), Presentation),
    ];
    for (bytes, kind) in samples {
        let (cut, end) = read(&bytes, kind, 40_000);
        assert!(matches!(end, Ok(Searched::Cut)), "{kind:?}: {end:?}");
        let (all, end) = read(&bytes, kind, u64::MAX);
        assert!(matches!(end, Ok(Searched::Nothing)), "{kind:?}: {end:?}");
        assert!(cut.len() < all.len(), "{kind:?}");
        assert!(finds(&bytes, kind, "needle"), "{kind:?}");
    }
}

#[test]
fn a_search_stops_when_told_to() {
    let text = "some text\r".repeat(50_000);
    let samples = [
        (doc(&text), Document),
        (workbook(&[], &label(0, 0, "text").repeat(50_000)), Workbook),
        (ppt(&[&text]), Presentation),
    ];
    for (bytes, kind) in samples {
        for polls in [0, 1, 3] {
            let mut left = polls;
            let mut stop = || {
                left -= 1;
                left < 0
            };
            let mut seen = 0;
            let end = search_legacy(Cursor::new(&bytes), kind, true, &mut stop, &mut |_| {
                seen += 1;
                None::<()>
            });
            assert!(matches!(end, Ok(Searched::Cut)), "{kind:?}: {end:?}");
            assert!(seen < 50_000, "{kind:?}");
            assert_eq!(polls == 0, seen == 0, "{kind:?}");
        }
    }
}

#[test]
fn encrypted_files_are_protected() {
    let (mut word, table) = doc_parts("private");
    word[11] |= 1;
    let streams: [(&str, &[u8]); 2] = [("WordDocument", &word), ("1Table", &table)];
    assert!(protected(&compound(&streams), Document));

    let mut globals = Vec::new();
    record(&mut globals, 0x002f, &[0; 6]);
    assert!(protected(&workbook(&globals, &[]), Workbook));

    let mut stream = Vec::new();
    let slide = ppt_slide(&ppt_text(0x0fa0, "private"));
    let edit = ppt_save(&mut stream, 0, &[(1, ppt_document(&[(2, "")])), (2, slide)]);
    let name = "PowerPoint Document";
    let user = ppt_user(edit, 0xf3d1_c4df);
    assert!(protected(
        &compound(&[(name, &stream), ("Current User", &user)]),
        Presentation
    ));
    let user = ppt_user(edit, 0xe391_c05f);
    let streams: [(&str, &[u8]); 3] = [
        (name, &stream),
        ("Current User", &user),
        ("EncryptedSummary", b""),
    ];
    assert!(protected(&compound(&streams), Presentation));
    // The save refers to an encryption session.
    stream[edit as usize + 4] = 32;
    stream.extend([5, 0, 0, 0]);
    assert!(protected(&ppt_file(&stream, edit), Presentation));

    let package = compound(&[("EncryptedPackage", b"")]);
    for kind in [Document, Workbook, Presentation] {
        assert!(protected(&package, kind));
    }
}

#[test]
fn files_of_older_versions_and_other_kinds_are_an_error() {
    let (mut word, table) = doc_parts("Word 95");
    word[2] = 0x68;
    let old = compound(&[("WordDocument", &word), ("1Table", &table)]);
    let samples = [
        (old, Document),
        (compound(&[("Book", b"")]), Workbook),
        (compound(&[("PP40", b"")]), Presentation),
        (doc("a document"), Workbook),
        (b"plain text".to_vec(), Document),
    ];
    for (bytes, kind) in samples {
        assert!(matches!(
            read(&bytes, kind, u64::MAX).1,
            Err(OfficeError::Malformed)
        ));
    }
}

/// Neither a cut nor a damaged stream makes a search panic or go on forever.
#[test]
fn damaged_files_end_the_search() {
    let (word, table) = doc_parts("Some text\rand \x13more\x14 of\x15 it");
    let streams = |bytes: &[u8], names: &[&str]| -> Vec<(String, Vec<u8>)> {
        let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
        let read = |name: &&str| {
            let mut data = Vec::new();
            let mut stream = file.open_stream(name).unwrap();
            std::io::Read::read_to_end(&mut stream, &mut data).unwrap();
            ((*name).to_owned(), data)
        };
        names.iter().map(read).collect()
    };
    let samples = [
        (
            vec![
                ("WordDocument".to_owned(), word),
                ("1Table".to_owned(), table),
            ],
            Document,
        ),
        (streams(&xls(), &["Workbook"]), Workbook),
        (
            streams(
                &ppt(&["one", "two"]),
                &["PowerPoint Document", "Current User"],
            ),
            Presentation,
        ),
    ];
    let check = |parts: &[(String, Vec<u8>)], kind| {
        let parts: Vec<_> = parts
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let (lines, _) = read(&compound(&parts), kind, u64::MAX);
        assert!(lines.len() < 1000);
    };
    for (parts, kind) in samples {
        for part in 0..parts.len() {
            for at in 0..parts[part].1.len() {
                let mut damaged = parts.clone();
                damaged[part].1.truncate(at);
                check(&damaged, kind);
                for value in [0, 0x7f, 0xff] {
                    let mut damaged = parts.clone();
                    damaged[part].1[at] = value;
                    check(&damaged, kind);
                }
            }
        }
    }
}

/// The same for the compound file around the streams.
#[test]
fn files_cut_short_end_the_search() {
    let samples = [
        (doc("Some text"), Document),
        (xls(), Workbook),
        (ppt(&["one", "two"]), Presentation),
    ];
    for (bytes, kind) in samples {
        for len in 0..bytes.len() {
            let (_, end) = read(&bytes[..len], kind, u64::MAX);
            assert!(!matches!(end, Ok(Searched::Cut)), "{kind:?} at {len}");
        }
    }
}

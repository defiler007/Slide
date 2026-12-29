// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

mod search;

use super::fixtures::{compound, doc, doc_parts, record, workbook, xls};
use super::{Cursor, MAX_BINARY, OfficeError, read_doc, read_xls};
use crate::office::{Block, MAX_BLOCKS, MAX_CELL, MAX_TEXT};

fn text(block: &Block) -> &str {
    let Block::Paragraph(spans) = block else {
        panic!("expected paragraph")
    };
    &spans[0].text
}

#[test]
fn doc_reads_only_the_main_story_in_piece_order() {
    let (mut word, table) = doc_parts(
        "Résumé\t世界🌍\r\x13LINK \x13nested\x14value\x15 secret\x14cached\x15\x0cDone\r",
    );
    word[11] = 0; // 0Table instead of 1Table
    let bytes = compound(&[
        ("WordDocument", &word),
        ("0Table", &table),
        ("VBA", b"ignored"),
    ]);
    let doc = read_doc(Cursor::new(bytes)).unwrap();
    assert!(!doc.truncated);
    assert_eq!(doc.blocks.len(), 4);
    assert_eq!(text(&doc.blocks[0]), "€ Résumé 世界🌍");
    assert_eq!(text(&doc.blocks[1]), "cached");
    assert_eq!(doc.blocks[2], Block::PageBreak);
    assert_eq!(text(&doc.blocks[3]), "Done");
}

#[test]
fn doc_bounds_text_and_blocks_and_rejects_bad_pieces() {
    let long = read_doc(Cursor::new(doc(&"a".repeat(MAX_TEXT)))).unwrap();
    assert!(long.truncated);
    assert_eq!(text(&long.blocks[0]).chars().count(), MAX_TEXT);
    let many = read_doc(Cursor::new(doc(&"\r".repeat(MAX_BLOCKS + 1)))).unwrap();
    assert!(many.truncated);
    assert_eq!(many.blocks.len(), MAX_BLOCKS);
    let (word, mut table) = doc_parts("Hi");
    table[23..27].fill(0xff); // invalid first piece offset
    let file = compound(&[("WordDocument", &word), ("1Table", &table)]);
    assert!(matches!(
        read_doc(Cursor::new(file)),
        Err(OfficeError::Malformed)
    ));
}

#[test]
fn xls_switches_visible_worksheets_and_follows_string_continuations() {
    let bytes = xls();
    let book = read_xls(Cursor::new(&bytes), 0).unwrap();
    assert_eq!(book.names, ["Data", "More"]);
    assert_eq!(book.sheet.rows[0][0].text, "Hi世");
    let book = read_xls(Cursor::new(&bytes), 1).unwrap();
    assert_eq!(book.index, 1);
    assert_eq!(book.sheet.rows[1][1].text, "2");
    assert!(book.sheet.rows[1][1].numeric);
}

#[test]
fn xls_formats_numbers_and_uses_only_cached_results() {
    let mut globals = Vec::new();
    record(&mut globals, 0x00e0, &[0, 0, 0, 0]);
    record(&mut globals, 0x00e0, &[0, 0, 14, 0]);
    let mut cells = Vec::new();
    let mut number = vec![0, 0, 0, 0, 1, 0];
    number.extend(1.0f64.to_le_bytes());
    record(&mut cells, 0x0203, &number);
    record(
        &mut cells,
        0x00bd,
        &[
            0, 0, 1, 0, 0, 0, 0xfe, 255, 255, 255, 0, 0, 15, 0, 0, 0, 2, 0,
        ],
    );
    let mut formula = vec![0, 0, 3, 0, 0, 0];
    formula.extend(42.5f64.to_le_bytes());
    formula.extend(b"ignored formula tokens");
    record(&mut cells, 6, &formula);
    record(&mut cells, 0x0205, &[0, 0, 4, 0, 0, 0, 1, 0]);
    record(
        &mut cells,
        6,
        &[0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255],
    );
    record(&mut cells, 0x0207, &[2, 0, 0, b'o', b'k']);
    let book = read_xls(Cursor::new(workbook(&globals, &cells)), 0).unwrap();
    let row: Vec<_> = book.sheet.rows[0]
        .iter()
        .map(|cell| cell.text.as_str())
        .collect();
    assert_eq!(row, ["1900-01-01", "-1", "0.03", "42.5", "TRUE", "ok"]);
}

#[test]
fn xls_text_results_of_shared_and_array_formulas_are_read() {
    // The first cell of a shared, array or table formula keeps that formula in a record of
    // its own, between the cell and its text.
    for kind in [0x04bc, 0x0221, 0x0236] {
        let mut cells = Vec::new();
        record(
            &mut cells,
            6,
            &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255],
        );
        record(&mut cells, kind, &[0; 12]);
        record(&mut cells, 0x0207, &[2, 0, 0, b'o', b'k']);
        let book = read_xls(Cursor::new(workbook(&[], &cells)), 0).unwrap();
        assert_eq!(book.sheet.rows[0][0].text, "ok", "record {kind:#x}");
    }
}

#[test]
fn xls_uses_the_number_formats_of_the_file() {
    let mut globals = Vec::new();
    let code = b"dd/mm/yyyy";
    let mut format = vec![164, 0, code.len() as u8, 0, 0];
    format.extend(code);
    record(&mut globals, 0x041e, &format);
    record(&mut globals, 0x00e0, &[0, 0, 164, 0]);
    let mut cells = Vec::new();
    let mut number = vec![0, 0, 0, 0, 0, 0];
    number.extend(45000.0f64.to_le_bytes());
    record(&mut cells, 0x0203, &number);
    let book = read_xls(Cursor::new(workbook(&globals, &cells)), 0).unwrap();
    assert_eq!(book.sheet.rows[0][0].text, "2023-03-15");
}

#[test]
fn xls_does_not_allocate_from_untrusted_counts_or_coordinates() {
    let mut cells = Vec::new();
    record(&mut cells, 0x0200, &[255; 14]);
    record(&mut cells, 0x027e, &[255; 10]);
    let mut label = vec![0; 6];
    label.extend((MAX_CELL as u16 + 1).to_le_bytes());
    label.push(0);
    label.extend(vec![b'x'; MAX_CELL + 1]);
    record(&mut cells, 0x0204, &label);
    let sheet = read_xls(Cursor::new(workbook(&[], &cells)), 0)
        .unwrap()
        .sheet;
    assert!(sheet.more_rows && sheet.more_cols);
    assert_eq!(sheet.rows.len(), 1);
    assert_eq!(sheet.columns(), 1);
    assert_eq!(sheet.rows[0][0].text.len(), MAX_CELL);
    let mut globals = Vec::new();
    record(&mut globals, 0x00fc, &[255; 8]);
    assert!(matches!(
        read_xls(Cursor::new(workbook(&globals, &[])), 0),
        Err(OfficeError::Malformed)
    ));
}

#[test]
fn encrypted_corrupt_and_oversized_files_are_refused() {
    let (mut word, _) = doc_parts("private");
    word[11] |= 1;
    let encrypted = compound(&[("WordDocument", &word)]);
    assert!(matches!(
        read_doc(Cursor::new(encrypted)),
        Err(OfficeError::Protected)
    ));
    let mut globals = Vec::new();
    record(&mut globals, 0x002f, &[0; 6]);
    assert!(matches!(
        read_xls(Cursor::new(workbook(&globals, &[])), 0),
        Err(OfficeError::Protected)
    ));
    assert!(matches!(
        read_doc(Cursor::new(b"not a document")),
        Err(OfficeError::Malformed)
    ));
    assert!(matches!(
        read_xls(Cursor::new(doc("not a workbook")), 0),
        Err(OfficeError::Malformed)
    ));
    let huge = Cursor::new(vec![0; MAX_BINARY as usize + 1]);
    assert!(matches!(read_doc(huge), Err(OfficeError::TooLarge)));
}

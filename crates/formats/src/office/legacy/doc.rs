// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! MS-DOC: FibRgLw97.ccpText limits the main story. Only the CLX piece table tells us which
//! bytes belong to it: a fast save can leave deleted text and earlier versions in the stream.

use super::{Compound, Document, Malformed, OfficeError, Result, dword, stream, take, word};
use crate::office::{Block, MAX_BLOCKS, MAX_META, MAX_TEXT, Span};

pub(super) fn read(file: &mut Compound) -> Result<Document> {
    let data = stream(file, "WordDocument")?;
    if word(&data, 0)? != 0xa5ec || word(&data, 2)? < 0xc1 {
        return Err(Malformed);
    }
    let flags = word(&data, 10)?;
    if flags & 0x8100 != 0 {
        // fEncrypted or fObfuscated
        return Err(OfficeError::Protected);
    }
    let count = dword(&data, 76)? as usize;
    if count == 0 {
        return Ok(Document::default());
    }
    let table = stream(
        file,
        if flags & 0x200 == 0 {
            "0Table"
        } else {
            "1Table"
        },
    )?;
    // FibRgFcLcb97.fcClx / lcbClx
    let offset = dword(&data, 418)? as usize;
    let len = dword(&data, 422)?;
    if u64::from(len) > MAX_META {
        return Err(OfficeError::TooLarge);
    }
    let clx = table
        .get(offset..)
        .and_then(|t| t.get(..len as usize))
        .ok_or(Malformed)?;
    let units = story(&data, clx, count.min(MAX_TEXT))?;
    Ok(paragraphs(units, count > MAX_TEXT))
}

fn story(data: &[u8], mut clx: &[u8], limit: usize) -> Result<Vec<u16>> {
    // Skip zero or more Prc formatting records, then read the Pcdt.
    while clx.first() == Some(&1) {
        let len = usize::from(word(clx, 1)?);
        take(&mut clx, 3 + len)?;
    }
    if take(&mut clx, 1)? != [2] {
        return Err(Malformed);
    }
    let size = dword(take(&mut clx, 4)?, 0)? as usize;
    let plc = take(&mut clx, size)?;
    // n+1 character offsets followed by n eight-byte piece descriptors.
    if size % 12 != 4 || dword(plc, 0)? != 0 {
        return Err(Malformed);
    }
    let n = size / 12;
    let mut text = Vec::new();
    for i in 0..n {
        let end = dword(plc, (i + 1) * 4)? as usize;
        if end <= text.len() {
            return Err(Malformed);
        }
        let count = end.min(limit) - text.len();
        let fc = dword(plc, (n + 1) * 4 + i * 8 + 2)?;
        let compressed = fc & 0x4000_0000 != 0;
        let offset = (fc & 0x3fff_ffff) as usize / if compressed { 2 } else { 1 };
        let mut piece = data.get(offset..).ok_or(Malformed)?;
        if compressed {
            let (s, _) =
                encoding_rs::WINDOWS_1252.decode_without_bom_handling(take(&mut piece, count)?);
            text.extend(s.encode_utf16());
        } else {
            text.extend(
                take(&mut piece, count * 2)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes(*b)),
            );
        }
        if text.len() == limit {
            return Ok(text);
        }
    }
    Err(Malformed)
}

fn paragraph(text: String) -> Block {
    Block::Paragraph(vec![Span {
        text,
        bold: false,
        italic: false,
    }])
}

fn paragraphs(units: Vec<u16>, truncated: bool) -> Document {
    let mut doc = Document {
        truncated,
        ..Document::default()
    };
    let mut text = String::new();
    // Fields contain instructions followed by a cached display value. Suppress instructions,
    // including nested fields inside them; never resolve a link or evaluate a field.
    let mut instructions = 0;
    for unit in char::decode_utf16(units) {
        if doc.blocks.len() == MAX_BLOCKS {
            doc.truncated = true;
            break;
        }
        match unit.unwrap_or(char::REPLACEMENT_CHARACTER) {
            '\x13' => instructions += 1,
            '\x14' if instructions == 1 => instructions = 0,
            '\x15' if instructions > 0 => instructions -= 1,
            _ if instructions > 0 => {}
            '\r' | '\x07' => doc.blocks.push(paragraph(std::mem::take(&mut text))),
            '\t' => text.push(' '),
            '\x0b' | '\n' => text.push('\n'),
            '\x0c' => {
                if !text.is_empty() {
                    doc.blocks.push(paragraph(std::mem::take(&mut text)));
                }
                if doc.blocks.len() < MAX_BLOCKS {
                    doc.blocks.push(Block::PageBreak);
                } else {
                    doc.truncated = true;
                }
            }
            '\x1e' => text.push('-'),
            c if !c.is_control() => text.push(c),
            _ => {}
        }
    }
    if !text.is_empty() {
        doc.blocks.push(paragraph(text));
    }
    doc
}

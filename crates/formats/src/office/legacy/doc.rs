// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! MS-DOC: FibRgLw97.ccpText limits the main story. Only the CLX piece table tells us which
//! bytes belong to it: a fast save can leave deleted text and earlier versions in the stream.

use std::io::{Read, Seek, SeekFrom};

use cfb::{CompoundFile, Stream};

use super::search::{CHUNK, Scan, Step, open, read_bytes};
use super::{Compound, Document, Malformed, OfficeError, Result, dword, stream, take, word};
use crate::office::{Block, MAX_BLOCKS, MAX_META, MAX_TEXT, Span};

/// Bytes of the FIB up to and including lcbClx.
const FIB: u64 = 426;

/// Checks the start of the FIB. Returns the name of the table stream.
fn table_name(data: &[u8]) -> Result<&'static str> {
    if word(data, 0)? != 0xa5ec || word(data, 2)? < 0xc1 {
        return Err(Malformed);
    }
    let flags = word(data, 10)?;
    if flags & 0x8100 != 0 {
        // fEncrypted or fObfuscated
        return Err(OfficeError::Protected);
    }
    Ok(if flags & 0x200 == 0 {
        "0Table"
    } else {
        "1Table"
    })
}

/// FibRgFcLcb97.fcClx and lcbClx: where the CLX is in the table stream.
fn clx_place(data: &[u8]) -> Result<(u32, u32)> {
    Ok((dword(data, 418)?, dword(data, 422)?))
}

pub(super) fn read(file: &mut Compound) -> Result<Document> {
    let data = stream(file, "WordDocument")?;
    let table = table_name(&data)?;
    let count = dword(&data, 76)? as usize;
    if count == 0 {
        return Ok(Document::default());
    }
    let table = stream(file, table)?;
    let (offset, len) = clx_place(&data)?;
    if u64::from(len) > MAX_META {
        return Err(OfficeError::TooLarge);
    }
    let clx = table
        .get(offset as usize..)
        .and_then(|t| t.get(..len as usize))
        .ok_or(Malformed)?;
    let units = story(&data, clx, count.min(MAX_TEXT))?;
    Ok(paragraphs(units, count > MAX_TEXT))
}

/// The piece table: n+1 character offsets followed by n eight-byte piece descriptors.
fn piece_table(mut clx: &[u8]) -> Result<&[u8]> {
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
    if size % 12 != 4 || dword(plc, 0)? != 0 {
        return Err(Malformed);
    }
    Ok(plc)
}

/// Offset of a piece in the stream, and whether it has one byte per character.
fn piece_place(plc: &[u8], piece: usize) -> Result<(u32, bool)> {
    let descriptors = (plc.len() / 12 + 1) * 4;
    let fc = dword(plc, descriptors + piece * 8 + 2)?;
    let compressed = fc & 0x4000_0000 != 0;
    let offset = (fc & 0x3fff_ffff) / if compressed { 2 } else { 1 };
    Ok((offset, compressed))
}

fn story(data: &[u8], clx: &[u8], limit: usize) -> Result<Vec<u16>> {
    let plc = piece_table(clx)?;
    let n = plc.len() / 12;
    let mut text = Vec::new();
    for i in 0..n {
        let end = dword(plc, (i + 1) * 4)? as usize;
        if end <= text.len() {
            return Err(Malformed);
        }
        let count = end.min(limit) - text.len();
        let (offset, compressed) = piece_place(plc, i)?;
        let mut piece = data.get(offset as usize..).ok_or(Malformed)?;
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

/// Depth in the instructions of fields, which aren't searched.
#[derive(Default)]
struct Fields(usize);

impl Fields {
    fn character<T>(&mut self, c: char, scan: &mut Scan<T>) -> Step<T> {
        match c {
            '\x13' => self.0 += 1,
            '\x14' if self.0 == 1 => self.0 = 0,
            '\x15' if self.0 > 0 => self.0 -= 1,
            '\r' | '\x07' | '\x0c' => {
                // A field left open must not hide the rest of the document.
                self.0 = 0;
                return scan.end_line();
            }
            _ if self.0 > 0 => {}
            '\t' | '\x0b' | '\n' => return scan.push(' '),
            '\x1e' => return scan.push('-'),
            c if !c.is_control() => return scan.push(c),
            _ => {}
        }
        Ok(())
    }
}

/// Searches `len` characters from `offset` on.
fn search_piece<F: Read + Seek, T>(
    data: &mut Stream<F>,
    (offset, compressed): (u32, bool),
    len: u32,
    fields: &mut Fields,
    scan: &mut Scan<T>,
) -> Step<T> {
    let mut left = u64::from(len) * if compressed { 1 } else { 2 };
    scan.part(left)?;
    data.seek(SeekFrom::Start(offset.into()))?;
    let mut buffer = [0; CHUNK];
    while left > 0 {
        let n = left.min(CHUNK as u64);
        left -= n;
        scan.read(n)?;
        let chunk = &mut buffer[..n as usize];
        data.read_exact(chunk)?;
        if compressed {
            let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(chunk);
            for c in text.chars() {
                fields.character(c, scan)?;
            }
        } else {
            for unit in chunk.as_chunks::<2>().0 {
                if let Some(c) = scan.char(u16::from_le_bytes(*unit)) {
                    fields.character(c, scan)?;
                }
            }
        }
    }
    Ok(())
}

/// Searches every story: the piece table has the footnotes, headers, comments, endnotes and text
/// boxes right after the main text.
pub(super) fn search<F: Read + Seek, T>(file: &mut CompoundFile<F>, scan: &mut Scan<T>) -> Step<T> {
    let mut data = open(file, "WordDocument")?;
    let fib = read_bytes(&mut data, FIB, scan)?;
    let mut table = open(file, table_name(&fib)?)?;
    let (offset, len) = clx_place(&fib)?;
    table.seek(SeekFrom::Start(offset.into()))?;
    let clx = read_bytes(&mut table, len.into(), scan)?;
    let plc = piece_table(&clx)?;
    let mut fields = Fields::default();
    for piece in 0..plc.len() / 12 {
        let start = dword(plc, piece * 4)?;
        let len = dword(plc, piece * 4 + 4)?.checked_sub(start);
        let len = len.filter(|len| *len > 0).ok_or(Malformed)?;
        let place = piece_place(plc, piece)?;
        let read = search_piece(&mut data, place, len, &mut fields, scan);
        // A paragraph goes on in the next piece.
        if read.is_err() {
            scan.finish_part(read)?;
        }
    }
    scan.end_line()
}

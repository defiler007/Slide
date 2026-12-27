// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! MS-XLS (BIFF8). Read the globals and seek directly to the selected worksheet. Neither the
//! sheet dimensions nor a string count determines an allocation. Formulas are cached values only.

use std::collections::HashMap;

use super::{Malformed, OfficeError, Result, Workbook, bytes, dword, take, word};
use crate::office::{
    Cell, MAX_CELL, MAX_PART, MAX_STYLE_ITEMS, SHEET_COLS, SHEET_ROWS, Sheet, builtin_format,
    classify_format, format_number,
};

const BOF: u16 = 0x0809;
const EOF: u16 = 0x000a;
const CONTINUE: u16 = 0x003c;
const LABEL_SST: u16 = 0x00fd;
const LABEL: u16 = 0x0204;
const RSTRING: u16 = 0x00d6;
const BOOL_ERR: u16 = 0x0205;
const RK: u16 = 0x027e;
const MUL_RK: u16 = 0x00bd;
const FORMULA: u16 = 0x0006;
const NUMBER: u16 = 0x0203;
const STRING: u16 = 0x0207;
const SHARED_FORMULA: u16 = 0x04bc;
const ARRAY: u16 = 0x0221;
const TABLE: u16 = 0x0236;
const MAX_SHEETS: usize = 256;
const MAX_STRINGS: usize = 65_536;

fn record<'a>(input: &mut &'a [u8]) -> Result<(u16, &'a [u8])> {
    let header = take(input, 4)?;
    let kind = word(header, 0)?;
    if kind == 0x002f {
        // FilePass, before any encrypted records
        return Err(OfficeError::Protected);
    }
    Ok((kind, take(input, usize::from(word(header, 2)?))?))
}

fn start(input: &mut &[u8], kind: u16) -> Result<()> {
    let (id, body) = record(input)?;
    if id != BOF || word(body, 0)? != 0x0600 || word(body, 2)? != kind {
        return Err(Malformed);
    }
    Ok(())
}

/// XLUnicodeRichExtendedString. A Continue inside the characters starts with a new encoding
/// byte, but one between strings or in formatting metadata does not.
struct Strings<'a> {
    part: &'a [u8],
    rest: &'a [u8],
}

impl Strings<'_> {
    fn advance(&mut self) -> Result<()> {
        let (id, part) = record(&mut self.rest)?;
        if id != CONTINUE || part.is_empty() {
            return Err(Malformed);
        }
        self.part = part;
        Ok(())
    }

    fn read(&mut self, short: bool) -> Result<String> {
        if self.part.is_empty() {
            self.advance()?;
        }
        let mut chars = if short {
            usize::from(take(&mut self.part, 1)?[0])
        } else {
            usize::from(word(take(&mut self.part, 2)?, 0)?)
        };
        let flags = take(&mut self.part, 1)?[0];
        let mut wide = flags & 1 != 0;
        let mut skip = 0;
        if flags & 8 != 0 {
            skip = usize::from(word(take(&mut self.part, 2)?, 0)?) * 4;
        }
        if flags & 4 != 0 {
            skip = skip
                .checked_add(dword(take(&mut self.part, 4)?, 0)? as usize)
                .ok_or(Malformed)?;
        }
        let mut units = Vec::new();
        while chars != 0 {
            if self.part.is_empty() {
                self.advance()?;
                wide = take(&mut self.part, 1)?[0] & 1 != 0;
            }
            let width = if wide { 2 } else { 1 };
            let n = chars.min(self.part.len() / width);
            if n == 0 {
                return Err(Malformed);
            }
            let part = take(&mut self.part, n * width)?;
            let keep = n.min(MAX_CELL - units.len());
            if wide {
                units.extend(
                    part.as_chunks::<2>()
                        .0
                        .iter()
                        .take(keep)
                        .map(|b| u16::from_le_bytes(*b)),
                );
            } else {
                units.extend(part[..keep].iter().copied().map(u16::from));
            }
            chars -= n;
        }
        while skip > 0 {
            if self.part.is_empty() {
                self.advance()?;
            }
            let n = skip.min(self.part.len());
            take(&mut self.part, n)?;
            skip -= n;
        }
        Ok(String::from_utf16_lossy(&units).replace(['\r', '\n', '\t'], " "))
    }
}

#[derive(Default)]
struct Globals {
    sheets: Vec<(String, usize)>,
    strings: Vec<String>,
    formats: Vec<u16>,
    /// The file's own number formats, by the id the cell formats use.
    custom: HashMap<u16, String>,
    date1904: bool,
    truncated: bool,
}

impl Globals {
    fn read(mut input: &[u8]) -> Result<Self> {
        start(&mut input, 0x0005)?;
        let mut globals = Self::default();
        loop {
            let (kind, body) = record(&mut input)?;
            match kind {
                EOF => return Ok(globals),
                0x0022 => globals.date1904 = word(body, 0)? != 0,
                0x00e0 if globals.formats.len() < MAX_STYLE_ITEMS => {
                    globals.formats.push(word(body, 2)?);
                }
                0x041e if globals.custom.len() < MAX_STYLE_ITEMS => {
                    let id = word(body, 0)?;
                    // One that can't be read costs its cells their format, not the workbook.
                    if let Ok(code) = (Strings {
                        part: &body[2..],
                        rest: &[],
                    })
                    .read(false)
                    {
                        globals.custom.insert(id, code);
                    }
                }
                // BoundSheet8: visible worksheets only (not charts, macros or VB modules).
                0x0085 if word(body, 4)? == 0 => {
                    if globals.sheets.len() == MAX_SHEETS {
                        globals.truncated = true;
                        continue;
                    }
                    let name = Strings {
                        part: &body[6..],
                        rest: &[],
                    }
                    .read(true)?;
                    globals.sheets.push((name, dword(body, 0)? as usize));
                }
                0x00fc => {
                    let count = dword(body, 4)? as usize;
                    let mut strings = Strings {
                        part: &body[8..],
                        rest: input,
                    };
                    for _ in 0..count {
                        if globals.strings.len() == MAX_STRINGS
                            || input.len() - strings.rest.len() >= MAX_PART as usize
                        {
                            globals.truncated = true;
                            break;
                        }
                        globals.strings.push(strings.read(false)?);
                    }
                }
                _ => {}
            }
        }
    }

    fn number(&self, xf: u16, value: f64) -> Result<Cell> {
        if !value.is_finite() {
            return Err(Malformed);
        }
        let id = self.formats.get(usize::from(xf)).copied().unwrap_or(0);
        let format = self
            .custom
            .get(&id)
            .map_or_else(|| builtin_format(u32::from(id)), |c| classify_format(c));
        let text = format_number(&value.to_string(), &format, self.date1904);
        Ok(Cell {
            text,
            numeric: true,
            look: 0,
        })
    }

    fn cell(&self, kind: u16, body: &[u8], rest: &[u8]) -> Result<Cell> {
        let xf = word(body, 4)?;
        let text = match kind {
            LABEL_SST => self
                .strings
                .get(dword(body, 6)? as usize)
                .cloned()
                .unwrap_or_default(),
            LABEL | RSTRING => Strings {
                part: &body[6..],
                rest,
            }
            .read(false)?,
            BOOL_ERR => boolean_or_error(body[6..].first_chunk().ok_or(Malformed)?),
            RK => return self.number(xf, rk(dword(body, 6)?)),
            FORMULA if word(body, 12)? == 0xffff => {
                // A non-numeric cached formula result. String results follow in a String record.
                match body[6] {
                    0 => {
                        let mut rest = rest;
                        let mut next = record(&mut rest)?;
                        // The first cell of a shared, array or table formula has that formula
                        // in between.
                        if matches!(next.0, SHARED_FORMULA | ARRAY | TABLE) {
                            next = record(&mut rest)?;
                        }
                        if next.0 == STRING {
                            Strings { part: next.1, rest }.read(false)?
                        } else {
                            String::new()
                        }
                    }
                    1 | 2 => boolean_or_error(&[body[8], body[6] - 1]),
                    _ => String::new(),
                }
            }
            NUMBER | FORMULA => return self.number(xf, f64::from_le_bytes(bytes(body, 6)?)),
            _ => return Err(Malformed),
        };
        Ok(Cell {
            text,
            ..Cell::default()
        })
    }
}

fn boolean_or_error([value, error]: &[u8; 2]) -> String {
    match (*error, *value) {
        (0, 0) => "FALSE",
        (0, _) => "TRUE",
        (_, 0) => "#NULL!",
        (_, 7) => "#DIV/0!",
        (_, 15) => "#VALUE!",
        (_, 23) => "#REF!",
        (_, 29) => "#NAME?",
        (_, 36) => "#NUM!",
        _ => "#N/A",
    }
    .to_owned()
}

/// RK numbers store either a signed 30-bit integer or the high bits of a double.
fn rk(raw: u32) -> f64 {
    let value = if raw & 2 != 0 {
        f64::from(i32::from_le_bytes(raw.to_le_bytes()) >> 2)
    } else {
        f64::from_bits(u64::from(raw & !3) << 32)
    };
    if raw & 1 == 0 { value } else { value / 100. }
}

fn worksheet(mut input: &[u8], globals: &Globals) -> Result<Sheet> {
    start(&mut input, 0x0010)?;
    let size = input.len();
    let mut sheet = Sheet {
        truncated: globals.truncated,
        ..Sheet::default()
    };
    let mut nested = 0;
    let mut width = 0;
    let mut remaining = SHEET_ROWS * SHEET_COLS;
    loop {
        if size - input.len() >= MAX_PART as usize {
            sheet.truncated = true;
            break;
        }
        let (kind, body) = record(&mut input)?;
        match kind {
            BOF => nested += 1,
            EOF if nested == 0 => break,
            EOF => nested -= 1,
            _ if nested != 0 => {}
            0x0200 => {
                let rows = dword(body, 4)?;
                sheet.total_rows = Some(rows);
                sheet.more_rows |= rows > SHEET_ROWS;
                sheet.more_cols |= u32::from(word(body, 10)?) > SHEET_COLS;
            }
            LABEL_SST | LABEL | RSTRING | BOOL_ERR | RK | FORMULA | NUMBER | MUL_RK => {
                let row = usize::from(word(body, 0)?);
                let first = usize::from(word(body, 2)?);
                let count = if kind == MUL_RK {
                    // MulRk stores a run of (XF, RK) pairs followed by the final column.
                    let n = body.len().checked_sub(6).ok_or(Malformed)? / 6;
                    if n == 0
                        || !body.len().is_multiple_of(6)
                        || first + n != usize::from(word(body, body.len() - 2)?) + 1
                    {
                        return Err(Malformed);
                    }
                    n
                } else {
                    1
                };
                sheet.more_rows |= row >= SHEET_ROWS as usize;
                sheet.more_cols |= first + count > SHEET_COLS as usize;
                if row >= SHEET_ROWS as usize || first >= SHEET_COLS as usize {
                    continue;
                }
                let end = (first + count).min(SHEET_COLS as usize);
                if end - first > remaining as usize {
                    sheet.truncated = true;
                    break;
                }
                remaining -= (end - first) as u32;
                width = width.max(end);
                if sheet.rows.len() <= row {
                    sheet.rows.resize_with(row + 1, Vec::new);
                }
                let cells = &mut sheet.rows[row];
                if cells.len() < end {
                    cells.resize(end, Cell::default());
                }
                for (i, slot) in cells[first..end].iter_mut().enumerate() {
                    *slot = if kind == MUL_RK {
                        globals.number(word(body, 4 + i * 6)?, rk(dword(body, 6 + i * 6)?))?
                    } else {
                        globals.cell(kind, body, input)?
                    };
                }
            }
            _ => {}
        }
    }
    for row in &mut sheet.rows {
        row.resize(width, Cell::default());
    }
    Ok(sheet)
}

pub(super) fn read(data: &[u8], index: usize) -> Result<Workbook> {
    let globals = Globals::read(data)?;
    let index = index.min(globals.sheets.len().saturating_sub(1));
    let offset = globals.sheets.get(index).ok_or(Malformed)?.1;
    let sheet = worksheet(data.get(offset..).ok_or(Malformed)?, &globals)?;
    Ok(Workbook {
        names: globals.sheets.into_iter().map(|(name, _)| name).collect(),
        index,
        sheet,
    })
}

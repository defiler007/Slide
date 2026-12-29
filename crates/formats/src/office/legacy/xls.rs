// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! MS-XLS (BIFF8). Read the globals and seek directly to the selected worksheet. Neither the
//! sheet dimensions nor a string count determines an allocation. Formulas are cached values only.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::{Read, Seek, SeekFrom};

use cfb::{CompoundFile, Stream};

use super::search::{Scan, Step, open};
use super::{Malformed, OfficeError, Result, Workbook, bytes, dword, take, word};
use crate::office::{
    Cell, Format, MAX_CELL, MAX_PART, MAX_STYLE_ITEMS, SHEET_COLS, SHEET_ROWS, Sheet,
    builtin_format, classify_format, format_number,
};

const BOF: u16 = 0x0809;
const EOF: u16 = 0x000a;
const FILE_PASS: u16 = 0x002f;
const BOUND_SHEET: u16 = 0x0085;
const SST: u16 = 0x00fc;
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
    if kind == FILE_PASS {
        // Before any encrypted records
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
                // BoundSheet8: visible worksheets only (not charts, macros or VB modules).
                BOUND_SHEET if word(body, 4)? == 0 => {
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
                SST => {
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
                _ => globals.style(kind, body)?,
            }
        }
    }

    /// Takes in a record that tells how numbers are shown.
    fn style(&mut self, kind: u16, body: &[u8]) -> Result<()> {
        match kind {
            0x0022 => self.date1904 = word(body, 0)? != 0,
            0x00e0 if self.formats.len() < MAX_STYLE_ITEMS => self.formats.push(word(body, 2)?),
            0x041e if self.custom.len() < MAX_STYLE_ITEMS => {
                let id = word(body, 0)?;
                // One that can't be read costs its cells their format, not the workbook.
                if let Ok(code) = (Strings {
                    part: &body[2..],
                    rest: &[],
                })
                .read(false)
                {
                    self.custom.insert(id, code);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn format(&self, xf: u16) -> Format {
        let id = self.formats.get(usize::from(xf)).copied().unwrap_or(0);
        self.custom
            .get(&id)
            .map_or_else(|| builtin_format(u32::from(id)), |c| classify_format(c))
    }

    fn number(&self, xf: u16, value: f64) -> Result<Cell> {
        if !value.is_finite() {
            return Err(Malformed);
        }
        let text = format_number(&value.to_string(), &self.format(xf), self.date1904);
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

/// The records of the workbook stream, read one at a time.
struct Records<F> {
    input: Stream<F>,
    kind: u16,
    body: Vec<u8>,
    /// How much of `body` the string being read has used.
    at: usize,
    /// The record is still to be handled: a string that should go on in it ended early.
    unused: bool,
}

impl<F: Read + Seek> Records<F> {
    fn next<T>(&mut self, scan: &mut Scan<T>) -> Step<T> {
        self.at = 0;
        if std::mem::take(&mut self.unused) {
            return Ok(());
        }
        scan.read(4)?;
        let mut header = [0; 4];
        self.input.read_exact(&mut header)?;
        self.kind = word(&header, 0)?;
        let len = word(&header, 2)?;
        if self.kind == FILE_PASS {
            return Err(OfficeError::Protected.into());
        }
        scan.read(len.into())?;
        scan.part(4 + u64::from(len))?;
        self.body.resize(len.into(), 0);
        self.input.read_exact(&mut self.body)?;
        Ok(())
    }

    /// Goes to the substream at `offset`, which must be of this kind.
    fn start<T>(&mut self, offset: u32, kind: u16, scan: &mut Scan<T>) -> Step<T> {
        self.input.seek(SeekFrom::Start(offset.into()))?;
        self.unused = false;
        self.next(scan)?;
        if self.kind != BOF || word(&self.body, 0)? != 0x0600 || word(&self.body, 2)? != kind {
            return Err(Malformed.into());
        }
        Ok(())
    }

    /// Goes on with a string in the next record.
    fn advance<T>(&mut self, scan: &mut Scan<T>) -> Step<T> {
        self.next(scan)?;
        if self.kind != CONTINUE || self.body.is_empty() {
            self.unused = true;
            return Err(Malformed.into());
        }
        Ok(())
    }

    /// Searches the string at `at`, laid out as [`Strings`] says.
    fn string<T>(&mut self, scan: &mut Scan<T>) -> Step<T> {
        if self.at == self.body.len() {
            self.advance(scan)?;
        }
        let mut chars = usize::from(word(&self.body, self.at)?);
        let [flags] = bytes(&self.body, self.at + 2)?;
        self.at += 3;
        let mut wide = flags & 1 != 0;
        let mut skip = 0;
        if flags & 8 != 0 {
            skip = u64::from(word(&self.body, self.at)?) * 4;
            self.at += 2;
        }
        if flags & 4 != 0 {
            skip += u64::from(dword(&self.body, self.at)?);
            self.at += 4;
        }
        while chars > 0 {
            if self.at == self.body.len() {
                self.advance(scan)?;
                wide = self.body[0] & 1 != 0;
                self.at = 1;
            }
            let width = if wide { 2 } else { 1 };
            let n = chars.min((self.body.len() - self.at) / width);
            if n == 0 {
                return Err(Malformed.into());
            }
            let part = &self.body[self.at..self.at + n * width];
            for unit in part.chunks_exact(width) {
                let unit = u16::from_le_bytes([unit[0], unit.get(1).copied().unwrap_or(0)]);
                if let Some(c) = scan.char(unit) {
                    scan.push(if c.is_control() { ' ' } else { c })?;
                }
            }
            self.at += n * width;
            chars -= n;
        }
        // Formatting runs and phonetic guides
        while skip > 0 {
            if self.at == self.body.len() {
                self.advance(scan)?;
            }
            let n = skip.min((self.body.len() - self.at) as u64);
            self.at += n as usize;
            skip -= n;
        }
        scan.end_line()
    }

    /// Searches the shared strings, and adds the offsets of the worksheets to `sheets`.
    fn globals<T>(
        &mut self,
        globals: &mut Globals,
        sheets: &mut Vec<u32>,
        scan: &mut Scan<T>,
    ) -> Step<T> {
        loop {
            self.next(scan)?;
            match self.kind {
                EOF => return Ok(()),
                // Worksheets, hidden ones too (not charts, macros or VB modules)
                BOUND_SHEET if bytes(&self.body, 5)? == [0] => sheets.push(dword(&self.body, 0)?),
                SST => {
                    let count = dword(&self.body, 4)?;
                    self.at = 8;
                    let read = (0..count).try_for_each(|_| self.string(scan));
                    scan.finish_part(read)?;
                }
                kind => globals.style(kind, &self.body)?,
            }
        }
    }

    /// Searches the values of a worksheet, but for the shared strings.
    fn worksheet<T>(&mut self, offset: u32, numbers: &mut Numbers, scan: &mut Scan<T>) -> Step<T> {
        self.start(offset, 0x0010, scan)?;
        // Charts in the sheet have substreams of their own.
        let mut nested = 0_usize;
        loop {
            self.next(scan)?;
            match self.kind {
                BOF => nested += 1,
                EOF if nested == 0 => return Ok(()),
                EOF => nested -= 1,
                _ if nested != 0 => {}
                LABEL | RSTRING => {
                    self.at = 6;
                    let read = if self.body.len() < 6 {
                        Err(Malformed.into())
                    } else {
                        self.string(scan)
                    };
                    scan.finish_part(read)?;
                }
                // Text that a formula resulted in
                STRING => {
                    let read = self.string(scan);
                    scan.finish_part(read)?;
                }
                BOOL_ERR | RK | MUL_RK | FORMULA | NUMBER => {
                    let read = numbers.search(self.kind, &self.body, scan);
                    scan.finish_part(read)?;
                }
                _ => {}
            }
        }
    }
}

/// Cells whose value is in the record itself.
struct Numbers {
    globals: Globals,
    /// By cell format: reading a format code for each cell would take longer than the rest.
    formats: HashMap<u16, Format>,
}

impl Numbers {
    fn search<T>(&mut self, kind: u16, body: &[u8], scan: &mut Scan<T>) -> Step<T> {
        match kind {
            MUL_RK => {
                // The row and first column, pairs of format and value, and the last column
                let pairs = body
                    .get(4..body.len().saturating_sub(2))
                    .ok_or(Malformed)?
                    .as_chunks::<6>()
                    .0;
                for pair in pairs {
                    self.number(word(pair, 0)?, rk(dword(pair, 2)?), scan)?;
                }
                Ok(())
            }
            RK => self.number(word(body, 4)?, rk(dword(body, 6)?), scan),
            BOOL_ERR => scan.line(&boolean_or_error(&bytes(body, 6)?)),
            // The result isn't a number. A text is in a String record after this one.
            FORMULA if word(body, 12)? == 0xffff => match body[6] {
                result @ (1 | 2) => scan.line(&boolean_or_error(&[body[8], result - 1])),
                _ => Ok(()),
            },
            _ => self.number(word(body, 4)?, f64::from_le_bytes(bytes(body, 6)?), scan),
        }
    }

    /// A number as shown, and as stored if that differs: both are what people look for.
    fn number<T>(&mut self, xf: u16, value: f64, scan: &mut Scan<T>) -> Step<T> {
        if !value.is_finite() {
            return Err(Malformed.into());
        }
        let format = match self.formats.entry(xf) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(self.globals.format(xf)),
        };
        let stored = value.to_string();
        let shown = format_number(&stored, format, self.globals.date1904);
        scan.line(&shown)?;
        if shown == stored {
            Ok(())
        } else {
            scan.line(&stored)
        }
    }
}

pub(super) fn search<F: Read + Seek, T>(file: &mut CompoundFile<F>, scan: &mut Scan<T>) -> Step<T> {
    let mut records = Records {
        input: open(file, "Workbook")?,
        kind: 0,
        body: Vec::new(),
        at: 0,
        unused: false,
    };
    records.start(0, 0x0005, scan)?;
    let mut globals = Globals::default();
    let mut sheets = Vec::new();
    let read = records.globals(&mut globals, &mut sheets, scan);
    scan.finish_part(read)?;
    let mut numbers = Numbers {
        globals,
        formats: HashMap::new(),
    };
    for offset in sheets {
        let read = records.worksheet(offset, &mut numbers, scan);
        scan.finish_part(read)?;
    }
    Ok(())
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Text search in binary Office files. Unlike the preview, it reads all of the text, and it
//! streams it: records without text are skipped, and no part is held whole.

use std::io::{self, Read, Seek, SeekFrom};

use cfb::{CompoundFile, Stream};

use super::{Malformed, doc, ppt, xls};
use crate::office::{
    OfficeError, OfficeKind, SEARCH_BUDGET, SEARCH_LINE, Searched, check_long, flush_line,
};

/// Bytes read between two polls of the stop check.
const POLL_EVERY: u64 = 64 * 1024;
/// Bytes of text read at once. Even, so that it never splits a UTF-16 unit.
pub(super) const CHUNK: usize = 8 * 1024;

/// Why a search ended before the text did.
pub(super) enum End<T> {
    Found(T),
    Cut,
    Failed(OfficeError),
}

impl<T> From<OfficeError> for End<T> {
    fn from(error: OfficeError) -> Self {
        Self::Failed(error)
    }
}

impl<T> From<io::Error> for End<T> {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.into())
    }
}

pub(super) type Step<T, V = ()> = Result<V, End<T>>;

/// The search as it goes through a file.
pub(super) struct Scan<'a, T> {
    stop: &'a mut dyn FnMut() -> bool,
    found: &'a mut dyn FnMut(&str) -> Option<T>,
    /// Bytes it may still read.
    budget: u64,
    /// Bytes read since `stop` was last polled.
    unpolled: u64,
    /// Bytes that damaged offsets can still make it read.
    disjoint: u64,
    line: String,
    /// First half of a surrogate pair.
    high: Option<u16>,
    /// Some of the text couldn't be read.
    broken: bool,
}

impl<T> Scan<'_, T> {
    /// To call before reading `len` bytes.
    pub(super) fn read(&mut self, len: u64) -> Step<T> {
        self.budget = self.budget.checked_sub(len).ok_or(End::Cut)?;
        // Many tiny records take time too, whatever they hold.
        self.unpolled += len + 16;
        if self.unpolled >= POLL_EVERY {
            self.unpolled = 0;
            if (self.stop)() {
                return Err(End::Cut);
            }
        }
        Ok(())
    }

    /// To call for each part that an offset leads to. Parts lie one after another in the file, so
    /// together they are no larger than it; offsets that all lead to the same bytes would make a
    /// small file take forever.
    pub(super) fn part(&mut self, len: u64) -> Step<T> {
        self.disjoint = self.disjoint.checked_sub(len).ok_or(Malformed)?;
        Ok(())
    }

    /// Goes on after a part that can't be read, but not after an encrypted one: the rest is
    /// encrypted too.
    pub(super) fn finish_part(&mut self, read: Step<T>) -> Step<T> {
        match read {
            Err(End::Failed(error)) if !matches!(error, OfficeError::Protected) => {
                log::debug!("office: part of a binary file is unreadable: {error}");
                self.broken = true;
                self.end_line()
            }
            Err(end) => Err(end),
            Ok(()) => self.end_line(),
        }
    }

    /// The character a UTF-16 unit completes. A half of a pair on its own is left out.
    pub(super) fn char(&mut self, unit: u16) -> Option<char> {
        match (self.high.take(), unit) {
            (_, 0xd800..=0xdbff) => {
                self.high = Some(unit);
                None
            }
            (Some(high), 0xdc00..=0xdfff) => {
                char::decode_utf16([high, unit]).next().and_then(Result::ok)
            }
            _ => char::from_u32(u32::from(unit)),
        }
    }

    pub(super) fn push(&mut self, c: char) -> Step<T> {
        self.line.push(c);
        if self.line.len() > SEARCH_LINE
            && let Some(hit) = check_long(&mut self.line, self.found)
        {
            return Err(End::Found(hit));
        }
        Ok(())
    }

    pub(super) fn end_line(&mut self) -> Step<T> {
        self.high = None;
        flush_line(&mut self.line, self.found).map_or(Ok(()), |hit| Err(End::Found(hit)))
    }

    /// Checks a line of its own.
    pub(super) fn line(&mut self, text: &str) -> Step<T> {
        self.line.push_str(text);
        self.end_line()
    }
}

/// Opens a stream that the file must have.
pub(super) fn open<F: Read + Seek>(
    file: &mut CompoundFile<F>,
    name: &str,
) -> super::Result<Stream<F>> {
    if !file.is_stream(name) {
        return Err(Malformed);
    }
    Ok(file.open_stream(name)?)
}

/// The `len` bytes at the position of `input`. A claimed length allocates nothing by itself.
pub(super) fn read_bytes<T>(
    input: &mut impl Read,
    len: u64,
    scan: &mut Scan<T>,
) -> Step<T, Vec<u8>> {
    scan.read(len)?;
    let mut bytes = Vec::new();
    input.take(len).read_to_end(&mut bytes)?;
    if bytes.len() as u64 == len {
        Ok(bytes)
    } else {
        Err(Malformed.into())
    }
}

/// Searches the text of a binary Word, Excel or PowerPoint 97–2003 file, as
/// [`search_text`](crate::office::search_text) does that of an Office Open XML one:
///
/// - a document's paragraphs and table cells, then its footnotes, headers, comments, endnotes and
///   text boxes, without field codes
/// - a workbook's shared strings, then the values of every sheet, hidden ones too: numbers as
///   shown and as stored, formulas by the result saved with them
/// - a presentation's slides, notes, headers and footers
///
/// Files of older versions (Word 95, Excel 95, PowerPoint 95 and before) are an error.
pub fn search_legacy<T>(
    reader: impl Read + Seek,
    kind: OfficeKind,
    whole: bool,
    stop: &mut dyn FnMut() -> bool,
    found: &mut dyn FnMut(&str) -> Option<T>,
) -> Result<Searched<T>, OfficeError> {
    let budget = if whole { u64::MAX } else { SEARCH_BUDGET };
    search_within(reader, kind, budget, stop, found)
}

pub(super) fn search_within<T>(
    mut reader: impl Read + Seek,
    kind: OfficeKind,
    budget: u64,
    stop: &mut dyn FnMut() -> bool,
    found: &mut dyn FnMut(&str) -> Option<T>,
) -> Result<Searched<T>, OfficeError> {
    let len = reader.seek(SeekFrom::End(0))?;
    reader.rewind()?;
    // Each jump in a stream fills its buffer again, and a file can ask for a jump per letter.
    let options = cfb::OpenOptions::new().max_buffer_size(CHUNK);
    let mut file = options.open_with(reader).map_err(|e| {
        log::debug!("office: unreadable compound file: {e}");
        Malformed
    })?;
    if file.is_stream("EncryptedPackage") {
        return Err(OfficeError::Protected);
    }
    if stop() {
        return Ok(Searched::Cut);
    }
    let mut scan = Scan {
        stop,
        found,
        budget,
        unpolled: 0,
        // Some room, in case a program does use a piece of text twice.
        disjoint: len.saturating_mul(4),
        line: String::new(),
        high: None,
        broken: false,
    };
    let end = match kind {
        OfficeKind::Document => doc::search(&mut file, &mut scan),
        OfficeKind::Workbook => xls::search(&mut file, &mut scan),
        OfficeKind::Presentation => ppt::search(&mut file, &mut scan),
    };
    match end {
        Ok(()) if scan.broken => Ok(Searched::Broken),
        Ok(()) => Ok(Searched::Nothing),
        Err(End::Found(hit)) => Ok(Searched::Found(hit)),
        Err(End::Cut) => Ok(Searched::Cut),
        Err(End::Failed(error)) => Err(error),
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Read the binary Office 97–2003 formats. The preview reads only the main story of a Word file
//! or one BIFF8 worksheet; the text search (`search`) reads all of them. The compound file
//! reader handles sector chains; no embedded object, macro or external reference is opened.

use std::io::{Cursor, Read, Seek, SeekFrom};

use cfb::CompoundFile;

use super::{Document, OfficeError, Workbook};
use OfficeError::Malformed;

mod doc;
mod ppt;
mod search;
mod xls;

pub use search::search_legacy;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod fixtures;
#[cfg(test)]
mod tests;

// Compound files need random access even for small previews. Bound both the snapshot (also
// bounds the allocation tables) and each stream; never allocate from a claimed stream size.
pub(super) const MAX_BINARY: u64 = 16 << 20;
type Compound = CompoundFile<Cursor<Vec<u8>>>;
type Result<T> = std::result::Result<T, OfficeError>;

fn open(mut reader: impl Read + Seek) -> Result<Compound> {
    let size = reader.seek(SeekFrom::End(0))?;
    if size > MAX_BINARY {
        return Err(OfficeError::TooLarge);
    }
    reader.rewind()?;
    let mut bytes = vec![0; size as usize];
    reader.read_exact(&mut bytes)?;
    let file = CompoundFile::open(Cursor::new(bytes)).map_err(|e| {
        log::debug!("office: unreadable compound file: {e}");
        Malformed
    })?;
    if file.is_stream("EncryptedPackage") {
        return Err(OfficeError::Protected);
    }
    Ok(file)
}

fn stream(file: &mut Compound, name: &str) -> Result<Vec<u8>> {
    if !file.is_stream(name) {
        return Err(Malformed);
    }
    let stream = file.open_stream(name)?;
    if stream.len() > MAX_BINARY {
        return Err(OfficeError::TooLarge);
    }
    let mut bytes = Vec::new();
    stream.take(MAX_BINARY).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    input.split_off(..len).ok_or(Malformed)
}

fn bytes<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N]> {
    data.get(at..)
        .and_then(|tail| tail.first_chunk())
        .copied()
        .ok_or(Malformed)
}

fn word(data: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(bytes(data, at)?))
}

fn dword(data: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(data, at)?))
}

/// Read the main text of a binary Word 97–2003 document, in logical piece order.
pub fn read_doc(reader: impl Read + Seek) -> Result<Document> {
    doc::read(&mut open(reader)?)
}

/// Read visible worksheet names and the selected sheet's stored values from an Excel 97–2003 file.
pub fn read_xls(reader: impl Read + Seek, index: usize) -> Result<Workbook> {
    let data = stream(&mut open(reader)?, "Workbook")?;
    xls::read(&data, index)
}

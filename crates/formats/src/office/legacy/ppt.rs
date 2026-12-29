// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! MS-PPT, for the text search. Each save can append only what changed, so the stream also holds
//! deleted slides and earlier versions. The persist directories tell where the current version of
//! each object is, and the document's slide lists which objects are in use.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};

use cfb::{CompoundFile, Stream};

use super::search::{CHUNK, Scan, Step, open, read_bytes};
use super::{Malformed, OfficeError, dword, take, word};

const CURRENT_USER: u16 = 0x0ff6;
const USER_EDIT: u16 = 0x0ff5;
const PERSIST_DIRECTORY: u16 = 0x1772;
/// Slides, masters or notes, by instance.
const SLIDE_LIST: u16 = 0x0ff0;
/// The slide list with the masters: their text is only "Click to edit the title" and the like.
const MASTERS: u16 = 1;
/// The containers on the way to text: the shapes of a slide, their groups and text boxes. The
/// others have settings, names and data for newer versions.
const DRAWINGS: [u16; 5] = [0x040c, 0xf002, 0xf003, 0xf004, 0xf00d];
const SLIDE_PERSIST: u16 = 0x03f3;
const HEADERS_FOOTERS: u16 = 0x0fd9;
const TEXT_CHARS: u16 = 0x0fa0;
const TEXT_BYTES: u16 = 0x0fa8;
const CSTRING: u16 = 0x0fba;
/// headerToken of an encrypted file
const ENCRYPTED: u32 = 0xf3d1_c4df;

struct Header {
    /// Holds records instead of data. A few with a zip in them say so too.
    container: bool,
    instance: u16,
    kind: u16,
    len: u64,
}

impl Header {
    fn read<T>(input: &mut impl Read, scan: &mut Scan<T>) -> Step<T, Self> {
        scan.read(8)?;
        let mut bytes = [0; 8];
        input.read_exact(&mut bytes)?;
        let version = word(&bytes, 0)?;
        Ok(Self {
            container: version & 0xf == 0xf,
            instance: version >> 4,
            kind: word(&bytes, 2)?,
            len: u64::from(dword(&bytes, 4)?),
        })
    }
}

/// The data of the record at `offset`, which must be of this kind.
fn atom<T>(
    input: &mut (impl Read + Seek),
    offset: u32,
    kind: u16,
    scan: &mut Scan<T>,
) -> Step<T, Vec<u8>> {
    input.seek(SeekFrom::Start(offset.into()))?;
    let header = Header::read(input, scan)?;
    if header.kind != kind {
        return Err(Malformed.into());
    }
    scan.part(header.len)?;
    read_bytes(input, header.len, scan)
}

/// Where the objects of the presentation are.
#[derive(Default)]
struct Objects {
    offsets: HashMap<u32, u32>,
    /// Id of the document object
    document: Option<u32>,
}

impl Objects {
    /// Follows the saves from the last one back: the newest version of an object counts.
    fn read<T>(
        &mut self,
        input: &mut (impl Read + Seek),
        mut edit: u32,
        scan: &mut Scan<T>,
    ) -> Step<T> {
        let mut seen = HashSet::new();
        while edit != 0 && seen.insert(edit) {
            let data = atom(input, edit, USER_EDIT, scan)?;
            // encryptSessionPersistIdRef, only there in some files
            if data.len() >= 32 && dword(&data, 28)? != 0 {
                return Err(OfficeError::Protected.into());
            }
            edit = dword(&data, 8)?;
            self.document.get_or_insert(dword(&data, 16)?);
            let directory = atom(input, dword(&data, 12)?, PERSIST_DIRECTORY, scan)?;
            let mut rest = directory.as_slice();
            while !rest.is_empty() {
                // Runs of consecutive ids: the first one and how many, then their offsets.
                let run = dword(take(&mut rest, 4)?, 0)?;
                let first = run & 0xf_ffff;
                for id in first..first + (run >> 20) {
                    let offset = dword(take(&mut rest, 4)?, 0)?;
                    self.offsets.entry(id).or_insert(offset);
                }
            }
        }
        Ok(())
    }
}

/// Searches the text of the object with this id. The slides it lists are added to `slides`.
fn object<T>(
    input: &mut (impl Read + Seek),
    offset: Option<&u32>,
    slides: &mut Vec<u32>,
    scan: &mut Scan<T>,
) -> Step<T> {
    let start = u64::from(*offset.ok_or(Malformed)?);
    input.seek(SeekFrom::Start(start))?;
    let top = Header::read(input, scan)?;
    if !top.container {
        return Err(Malformed.into());
    }
    scan.part(top.len)?;
    let mut at = start + 8;
    let end = at + top.len;
    let mut footers_end = 0;
    while at < end {
        let header = Header::read(input, scan)?;
        at += 8;
        if end.checked_sub(at).is_none_or(|left| header.len > left) {
            return Err(Malformed.into());
        }
        let text_inside = match header.kind {
            SLIDE_LIST => header.instance != MASTERS,
            HEADERS_FOOTERS => {
                footers_end = at + header.len;
                true
            }
            kind => DRAWINGS.contains(&kind),
        };
        if header.container && text_inside {
            // Just go on with the records in it: how deep they are doesn't matter.
            continue;
        }
        match header.kind {
            TEXT_CHARS => text(input, header.len, true, scan)?,
            TEXT_BYTES => text(input, header.len, false, scan)?,
            CSTRING if at < footers_end => text(input, header.len, true, scan)?,
            SLIDE_PERSIST => {
                scan.read(4)?;
                let mut id = [0; 4];
                input.read_exact(&mut id)?;
                slides.push(u32::from_le_bytes(id));
            }
            _ => {}
        }
        at += header.len;
        input.seek(SeekFrom::Start(at))?;
    }
    Ok(())
}

/// Text in UTF-16, or with only the low byte of each unit.
fn text<T>(input: &mut impl Read, len: u64, wide: bool, scan: &mut Scan<T>) -> Step<T> {
    let mut left = if wide { len & !1 } else { len };
    let mut buffer = [0; CHUNK];
    while left > 0 {
        let n = left.min(CHUNK as u64);
        left -= n;
        scan.read(n)?;
        let chunk = &mut buffer[..n as usize];
        input.read_exact(chunk)?;
        if wide {
            for unit in chunk.as_chunks::<2>().0 {
                character(u16::from_le_bytes(*unit), scan)?;
            }
        } else {
            for unit in chunk {
                character(u16::from(*unit), scan)?;
            }
        }
    }
    scan.end_line()
}

fn character<T>(unit: u16, scan: &mut Scan<T>) -> Step<T> {
    match scan.char(unit) {
        // End of a paragraph, line break
        Some('\r' | '\x0b') => scan.end_line(),
        Some(c) => scan.push(if c.is_control() { ' ' } else { c }),
        None => Ok(()),
    }
}

/// Offset of the last save, from the "Current User" stream.
fn last_edit<F: Read + Seek, T>(file: &mut CompoundFile<F>, scan: &mut Scan<T>) -> Step<T, u32> {
    let user = read_bytes(&mut open(file, "Current User")?, 20, scan)?;
    if word(&user, 2)? != CURRENT_USER {
        return Err(Malformed.into());
    }
    if dword(&user, 12)? == ENCRYPTED {
        return Err(OfficeError::Protected.into());
    }
    Ok(dword(&user, 16)?)
}

pub(super) fn search<F: Read + Seek, T>(file: &mut CompoundFile<F>, scan: &mut Scan<T>) -> Step<T> {
    if file.is_stream("EncryptedSummary") {
        return Err(OfficeError::Protected.into());
    }
    let mut input: Stream<F> = open(file, "PowerPoint Document")?;
    let edit = last_edit(file, scan)?;
    let mut objects = Objects::default();
    let read = objects.read(&mut input, edit, scan);
    scan.finish_part(read)?;

    let mut slides = Vec::new();
    let document = objects.document.ok_or(Malformed)?;
    let read = object(
        &mut input,
        objects.offsets.get(&document),
        &mut slides,
        scan,
    );
    scan.finish_part(read)?;
    for id in slides {
        let slide = objects.offsets.get(&id);
        let read = object(&mut input, slide, &mut Vec::new(), scan);
        scan.finish_part(read)?;
    }
    Ok(())
}

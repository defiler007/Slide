// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Renaming what is in a 7z. The names are in the archive's header, apart from the data: the blocks
//! are copied as they are, without decoding any, and a new header is written behind them. Nothing
//! else can be changed there: a file taken out of a solid block means packing the others in it
//! again.
//!
//! As safe as changing a zip (see the parent module): written beside the original, read back, and
//! only then put in its place. A header whose names are encrypted is encrypted again with the same
//! password.

use super::super::sevenz::{block_of, is_link, map_error, scan_header};
use super::{
    ArchiveError, ArchiveKind, ArchiveStamp, Builder, CHUNK, ChangeOptions, ChangeSummary, Each,
    ExtractProgress, Fate, Found, Out, Plan, Temp, Unchangeable, ZipChange, byte_split, disk_full,
    has_room, listed_name, open_listed, outcome, real_path,
};
use sevenz_rust2::encoder_options::AesEncoderOptions;
use sevenz_rust2::{Archive, ArchiveEntry, ArchiveWriter, EncoderMethod, Password};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::atomic::Ordering;

/// Renames items in the 7z `archive`, all of `changes` at once or nothing, as
/// [`super::change_zip`] does in a zip. Every change has to be a [`ZipChange::Move`] that leaves
/// the item in its folder and replaces nothing ([`Unchangeable::NamesOnly`]).
///
/// An archive whose names are encrypted needs [`ChangeOptions::password`]
/// ([`ArchiveError::Encrypted`]); one with only its files encrypted doesn't.
pub fn rename_in_seven_zip(
    archive: &Path,
    listed: ArchiveStamp,
    changes: &[ZipChange],
    opts: &ChangeOptions<'_>,
) -> Result<ChangeSummary, ArchiveError> {
    crate::fs::debug_assert_not_ui_thread("rename_in_seven_zip", archive);
    if !changes.iter().all(only_renames) {
        return Err(refused(Unchangeable::NamesOnly));
    }
    let path = real_path(archive)?;
    if path
        .file_name()
        .is_some_and(|name| byte_split(&name.to_string_lossy()).is_some())
    {
        return Err(refused(Unchangeable::Split));
    }
    let (file, meta) = open_listed(&path, listed)?;
    let mut reader = BufReader::with_capacity(CHUNK, file);
    let old = Original::read(&mut reader, meta.len(), opts.password)?;
    let cancelled = || ChangeSummary {
        cancelled: true,
        ..ChangeSummary::default()
    };

    let mut plan = old.plan(&path, listed, opts)?;
    for change in changes {
        plan.apply(change)?;
        if opts.cancel.load(Ordering::Relaxed) {
            return Ok(cancelled());
        }
    }
    let Plan {
        items,
        planned,
        mut summary,
        mut undo,
        changed,
        ..
    } = plan;
    undo.reverse();
    summary.undo = Some(undo);
    if !changed {
        summary.stamp = Some(listed);
        return Ok(summary);
    }
    let (fates, added) = outcome(items, &planned);
    // Something was replaced, or two folders were to become one.
    if !added.is_empty() || fates.contains(&Fate::Drop) {
        return Err(refused(Unchangeable::NamesOnly));
    }

    let (temp, file) = Temp::beside(&path, &meta, "7z")?;
    let write_error = |source| ArchiveError::Write {
        path: path.clone(),
        source,
    };
    let dir = temp.0.parent().unwrap_or(&temp.0);
    if !has_room(dir, meta.len()) {
        return Err(write_error(disk_full()));
    }
    let out = BufWriter::with_capacity(CHUNK, Out { file: &file, dir });
    let mut source = Source {
        inner: &mut reader,
        opts,
        progress: ExtractProgress {
            total: meta.len(),
            ..ExtractProgress::default()
        },
    };
    let written = old.write(&fates, &mut source, out);
    // Reading fails once the job is cancelled.
    if opts.cancel.load(Ordering::Relaxed) {
        return Ok(cancelled());
    }
    let (mut out, order) = written.map_err(|error| match error {
        sevenz_rust2::Error::Io(source, _) => write_error(source),
        // The archive has something the writer has no place for.
        _ => refused(Unchangeable::Unknown),
    })?;
    out.flush()
        .and_then(|()| file.sync_all())
        .map_err(write_error)?;
    drop(out);
    old.check(&fates, &order, &mut BufReader::new(&file))?;
    if opts.cancel.load(Ordering::Relaxed) {
        return Ok(cancelled());
    }
    // Our own handle would be in the way.
    drop(reader);
    summary.stamp = Some(temp.replace(path, &meta, listed, file)?);
    Ok(summary)
}

const fn refused(reason: Unchangeable) -> ArchiveError {
    ArchiveError::Unchangeable { reason }
}

/// Whether `change` gives an item another name in the folder it is in, and does nothing else.
fn only_renames(change: &ZipChange) -> bool {
    let folder = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
    matches!(change, ZipChange::Move { from, to, .. } if folder(from) == folder(to))
}

/// The 7z whose items are renamed, as far as its header.
pub(in super::super) struct Original {
    header: Archive,
    /// The password its names are encrypted with, when they are.
    hidden: Option<Password>,
}

impl Original {
    /// Reads the header of the 7z in `reader`, which is `len` bytes long.
    pub(in super::super) fn read(
        reader: &mut (impl Read + Seek),
        len: u64,
        password: Option<&str>,
    ) -> Result<Self, ArchiveError> {
        let given = password.is_some();
        // Without a password first: it is the header that tells whether its names are encrypted,
        // and they have to be so afterwards as well.
        let (header, hidden) = match Archive::read(reader, &Password::empty()) {
            Ok(header) => (header, None),
            Err(error) => {
                let error = map_error(error, false, false);
                let (ArchiveError::Encrypted, Some(password)) = (&error, password) else {
                    return Err(error);
                };
                let password = Password::from(password);
                rewind(reader)?;
                let header =
                    Archive::read(reader, &password).map_err(|e| map_error(e, false, given))?;
                (header, Some(password))
            }
        };
        rewind(reader)?;
        if ends_at(reader).ok().flatten() != Some(len) {
            // Something follows the archive (a signature, say), or its end was only guessed.
            return Err(refused(Unchangeable::Unknown));
        }
        Ok(Self { header, hidden })
    }

    fn plan<'a>(
        &self,
        path: &Path,
        stamp: ArchiveStamp,
        opts: &'a ChangeOptions<'a>,
    ) -> Result<Plan<'a>, ArchiveError> {
        // The same tree the paths of the changes come from.
        let mut builder = Builder::new();
        let each: Each<'_> = &mut |found: Found<'_>| {
            builder.add(&found, opts.decode_legacy);
            ControlFlow::Continue(())
        };
        scan_header(&self.header, each);
        let tree = builder.finish(ArchiveKind::SevenZip, stamp, true);
        let files = &self.header.files;
        Plan::of_tree(path, &tree, files.len(), opts, &|index| {
            let entry = &files[index];
            let path = listed_name(entry.name.as_bytes(), opts.decode_legacy);
            Ok(path.map(|path| (path, entry.is_directory && !is_link(entry))))
        })
    }

    /// The name entry `index` has afterwards.
    fn name<'a>(&'a self, fates: &'a [Fate], index: usize) -> &'a str {
        match &fates[index] {
            // A folder is one by its attributes here, not by its name.
            Fate::Rename(name) => name.trim_end_matches('/'),
            Fate::Keep | Fate::Drop => &self.header.files[index].name,
        }
    }

    /// Writes the archive to `out` with the names of `fates`. Returns the entries in the order
    /// they are in now: those of a block stay together, so an empty file that was listed among them
    /// comes after.
    pub(in super::super) fn write<W: Write + Seek>(
        &self,
        fates: &[Fate],
        source: &mut (impl Read + Seek),
        out: W,
    ) -> Result<(W, Vec<usize>), sevenz_rust2::Error> {
        let header = &self.header;
        let mut members = vec![Vec::new(); header.blocks.len()];
        for (index, entry) in header.files.iter().enumerate() {
            if entry.has_stream
                && let Some(block) = block_of(header, index)
            {
                members[block].push(index);
            }
        }
        let mut writer = ArchiveWriter::new(out)?;
        if let Some(password) = &self.hidden {
            let mut aes = AesEncoderOptions::new(password.clone());
            // As for a new archive (`create_seven.rs`).
            aes.num_cycles_power = 19;
            // For the header alone: the blocks keep the methods they have.
            writer.set_content_methods(vec![aes.into(), EncoderMethod::LZMA2.into()]);
        }
        let mut order = Vec::with_capacity(header.files.len());
        let mut next = 0;
        for (index, entry) in header.files.iter().enumerate() {
            let Some(block) = block_of(header, index).filter(|_| entry.has_stream) else {
                let entry = ArchiveEntry {
                    name: self.name(fates, index).to_owned(),
                    ..entry.clone()
                };
                writer.push_archive_entry(entry, None::<&[u8]>)?;
                order.push(index);
                continue;
            };
            while next <= block {
                self.copy_block(&mut writer, next, &members[next], fates, source)?;
                order.extend(&members[next]);
                next += 1;
            }
        }
        for (block, members) in members.iter().enumerate().skip(next) {
            self.copy_block(&mut writer, block, members, fates, source)?;
            order.extend(members);
        }
        let out = writer.finish()?;
        Ok((out, order))
    }

    fn copy_block<W: Write + Seek>(
        &self,
        writer: &mut ArchiveWriter<W>,
        block: usize,
        members: &[usize],
        fates: &[Fate],
        source: &mut (impl Read + Seek),
    ) -> Result<(), sevenz_rust2::Error> {
        // It asks for the names in the order of the entries.
        let mut members = members.iter();
        writer.push_raw_block(&self.header, block, source, |entry| {
            members.next().map_or_else(
                || entry.name.clone(),
                |index| self.name(fates, *index).to_owned(),
            )
        })?;
        Ok(())
    }

    /// Reads the new archive back and holds it against what it should be: the same entries but for
    /// their names, in the same blocks, with the names encrypted if they were.
    pub(in super::super) fn check(
        &self,
        fates: &[Fate],
        order: &[usize],
        written: &mut (impl Read + Seek),
    ) -> Result<(), ArchiveError> {
        let failed = |_| ArchiveError::CheckFailed;
        let open = Archive::read(written, &Password::empty());
        let new = match &self.hidden {
            None => open.map_err(failed)?,
            Some(_) if open.is_ok() => return Err(ArchiveError::CheckFailed),
            Some(password) => {
                rewind(written)?;
                Archive::read(written, password).map_err(failed)?
            }
        };
        let old = &self.header;
        let same_files = new.files.len() == old.files.len()
            && order.len() == old.files.len()
            && new.files.iter().zip(order).all(|(entry, index)| {
                entry.name == self.name(fates, *index) && same_but_name(entry, &old.files[*index])
            });
        let same_blocks = new.blocks.len() == old.blocks.len()
            && new.pack_sizes() == old.pack_sizes()
            && new.blocks.iter().zip(&old.blocks).all(|(a, b)| {
                a.get_unpack_size() == b.get_unpack_size()
                    && a.coders.len() == b.coders.len()
                    && a.coders.iter().zip(&b.coders).all(|(a, b)| {
                        a.encoder_method_id() == b.encoder_method_id()
                            && a.properties() == b.properties()
                    })
            });
        if same_files && same_blocks {
            Ok(())
        } else {
            Err(ArchiveError::CheckFailed)
        }
    }
}

/// Whether two entries are the same in everything a header says of one but its name.
fn same_but_name(a: &ArchiveEntry, b: &ArchiveEntry) -> bool {
    let kind = |e: &ArchiveEntry| (e.has_stream, e.is_directory, e.is_anti_item, e.size);
    let dates = |e: &ArchiveEntry| {
        [
            (e.has_creation_date, e.creation_date),
            (e.has_last_modified_date, e.last_modified_date),
            (e.has_access_date, e.access_date),
        ]
        .map(|(has, date)| has.then(|| u64::from(date)))
    };
    let attributes = |e: &ArchiveEntry| e.has_windows_attributes.then_some(e.windows_attributes);
    kind(a) == kind(b)
        && dates(a) == dates(b)
        && attributes(a) == attributes(b)
        && (!b.has_crc || (a.has_crc && a.crc == b.crc))
}

fn rewind(reader: &mut impl Seek) -> Result<(), ArchiveError> {
    reader.rewind().map_err(|source| ArchiveError::NotSevenZip {
        source: source.into(),
    })
}

/// Where the 7z in `reader` says that it ends: its header is the last thing in it. `None` when that
/// can't be.
fn ends_at(reader: &mut impl Read) -> io::Result<Option<u64>> {
    const START: usize = 32;
    let mut start = [0; START];
    reader.read_exact(&mut start)?;
    let number = |at: usize| {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&start[at..at + 8]);
        u64::from_le_bytes(bytes)
    };
    Ok(number(12)
        .checked_add(number(20))
        .and_then(|end| end.checked_add(START as u64)))
}

/// The original while its blocks are copied: reports how far that is, and fails once the job is
/// cancelled.
struct Source<'a, R> {
    inner: &'a mut R,
    opts: &'a ChangeOptions<'a>,
    progress: ExtractProgress,
}

impl<R: Read> Read for Source<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.opts.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let n = self.inner.read(buf)?;
        self.progress.done = self.progress.done.saturating_add(n as u64);
        (self.opts.progress)(self.progress);
        Ok(n)
    }
}

impl<R: Seek> Seek for Source<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

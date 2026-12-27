// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! File Properties reads archive metadata, never the contents of member files.

use super::{
    ArchiveError, ArchiveKind, FoundKind, Source, archive_kind, scan_tar, sniff_kind, zip_method,
    zip_method_name,
};
use sevenz_rust2::{Archive, EncoderMethod, Error as SevenError, Password};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::ops::ControlFlow;
use std::path::Path;
use zip::result::ZipError;

/// Header information available without a password or unpacking the archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveProperties {
    /// Short format label, e.g. `7z` or `tar.gz`.
    pub format: String,
    /// Distinct compression methods and filters in first-seen order, excluding encryption.
    pub methods: Vec<String>,
    /// Distinct dictionary sizes explicitly advertised by codec headers, in bytes.
    pub dictionary_sizes: Vec<u64>,
    /// Number of data blocks (7z folders), excluding the archive header.
    pub blocks: Option<u64>,
    /// Number of non-directory entries, if known.
    pub files: Option<u64>,
    /// Explicit directory entries, not folders inferred from paths.
    pub folders: Option<u64>,
    /// Total uncompressed file bytes, if known.
    pub unpacked_size: Option<u64>,
    /// For split archives, compare against all volumes rather than the selected file.
    pub split_size: Option<u64>,
    /// Whether the header or any entry is encrypted.
    pub encrypted: Option<bool>,
    /// Whether multiple files share a compression block, where applicable.
    pub solid: Option<bool>,
}

/// Inspects an archive on a background thread. Encrypted or unsupported headers leave
/// unavailable fields unset. Compressed tars are identified without streaming them.
pub fn archive_properties(path: &Path) -> Result<ArchiveProperties, ArchiveError> {
    crate::fs::debug_assert_not_ui_thread("archive_properties", path);
    let open_error = |source| ArchiveError::Open {
        path: path.to_path_buf(),
        source,
    };
    let mut file = File::open(path).map_err(open_error)?;
    let kind = sniff_kind(&mut file, path)?
        .or_else(|| archive_kind(&path.file_name()?.to_string_lossy()))
        .ok_or_else(|| open_error(io::ErrorKind::InvalidData.into()))?;
    let mut props = ArchiveProperties {
        format: kind.label().into(),
        ..ArchiveProperties::default()
    };
    match kind {
        ArchiveKind::Zip => props.zip(Source::open(file, path, kind)?)?,
        ArchiveKind::SevenZip => props.seven_zip(Source::open(file, path, kind)?)?,
        ArchiveKind::Tar => props.tar(file)?,
        ArchiveKind::TarGz => props.methods.push("gzip".into()),
        ArchiveKind::TarXz => props.methods.push("XZ".into()),
        ArchiveKind::TarBz2 => props.methods.push("BZip2".into()),
        ArchiveKind::TarZst => props.methods.push("zstd".into()),
        ArchiveKind::Rar => {
            #[cfg(windows)]
            super::rar_sums::properties(file, &mut props);
            #[cfg(not(windows))]
            {
                let _ = file;
            }
        }
    }
    Ok(props)
}

impl ArchiveProperties {
    fn zip(&mut self, source: Source) -> Result<(), ArchiveError> {
        self.split_size = source.split_size();
        let mut zip = match zip::ZipArchive::new(BufReader::new(source)) {
            Ok(zip) => zip,
            Err(ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)) => {
                self.encrypted = Some(true);
                return Ok(());
            }
            Err(ZipError::UnsupportedArchive(_)) => return Ok(()),
            Err(source) => return Err(ArchiveError::NotZip { source }),
        };
        let mut totals = Totals::default();
        let mut encrypted = false;
        let mut methods = HashSet::new();
        let entries = zip.metadata();
        // Only LZMA needs a seek per stream. Bound the extra work on large archives.
        let mut probes_left = 256;
        for index in 0..entries.len() {
            let entry = entries
                .entry(index)
                .map_err(|source| ArchiveError::CorruptZip { source })?;
            encrypted |= entry.encrypted();
            if entry.is_dir() {
                totals.folders += 1;
            } else {
                totals.file(entry.size());
                let method = zip_method(&entry);
                let dictionary = match method {
                    // APPNOTE 4.4.4: Implode's flag bit 1 selects a 4 or 8 KiB dictionary.
                    6 if entry.flags().as_u16() & 2 != 0 => Some(8192),
                    6 => Some(4096),
                    14 if !entry.encrypted() && probes_left > 0 => {
                        probes_left -= 1;
                        zip.by_index_raw(index).ok().and_then(zip_lzma_dictionary)
                    }
                    _ => None,
                };
                if let Some(size) = dictionary
                    && !self.dictionary_sizes.contains(&size)
                {
                    self.dictionary_sizes.push(size);
                }
                // Methods 2 through 5 are all displayed as Reduce.
                let method = if matches!(method, 2..=5) { 2 } else { method };
                if methods.insert(method) {
                    self.methods.push(zip_method_name(method));
                }
            }
        }
        self.encrypted = Some(encrypted);
        self.solid = Some(false);
        totals.apply(self);
        Ok(())
    }

    fn seven_zip(&mut self, source: Source) -> Result<(), ArchiveError> {
        self.split_size = source.split_size();
        let archive = match Archive::read(&mut BufReader::new(source), &Password::empty()) {
            Ok(archive) => archive,
            Err(SevenError::PasswordRequired | SevenError::MaybeBadPassword(_)) => {
                self.encrypted = Some(true);
                return Ok(());
            }
            Err(
                SevenError::UnsupportedCompressionMethod(_)
                | SevenError::UnsupportedVersion { .. }
                | SevenError::ExternalUnsupported
                | SevenError::Unsupported(_)
                | SevenError::MaxMemLimited { .. },
            ) => return Ok(()),
            Err(source) => return Err(ArchiveError::NotSevenZip { source }),
        };
        let mut totals = Totals::default();
        for entry in &archive.files {
            if !entry.is_anti_item {
                if entry.is_directory {
                    totals.folders += 1;
                } else {
                    totals.file(entry.size);
                }
            }
        }
        self.blocks = Some(archive.blocks.len() as u64);
        let mut dictionaries = HashSet::new();
        let mut encrypted = false;
        for coder in archive.blocks.iter().flat_map(|block| &block.coders) {
            let Some(method) = EncoderMethod::by_id(coder.encoder_method_id()) else {
                continue;
            };
            let dictionary = match method {
                EncoderMethod::LZMA => lzma_dictionary(coder.properties()),
                EncoderMethod::LZMA2 => lzma2_dictionary(coder.properties()),
                _ => None,
            };
            if let Some(size) = dictionary
                && dictionaries.insert(size)
            {
                self.dictionary_sizes.push(size);
            }
            let name = match method {
                EncoderMethod::AES256_SHA256 => {
                    encrypted = true;
                    continue;
                }
                EncoderMethod::COPY => "Store",
                EncoderMethod::DEFLATE => "Deflate",
                EncoderMethod::DEFLATE64 => "Deflate64",
                EncoderMethod::BZIP2 => "BZip2",
                EncoderMethod::ZSTD => "zstd",
                EncoderMethod::PPMD => "PPMd",
                _ => method.name(),
            };
            if !self.methods.iter().any(|seen| seen == name) {
                self.methods.push(name.into());
            }
        }
        self.encrypted = Some(encrypted);
        self.solid = Some(archive.is_solid);
        totals.apply(self);
        Ok(())
    }

    fn tar(&mut self, file: File) -> Result<(), ArchiveError> {
        // No directory: seek past file data and bound the number of individual header reads.
        const MAX_HEADERS: usize = 4096;
        let mut totals = Totals::default();
        let mut complete = true;
        let mut archive = tar::Archive::new(file);
        scan_tar(archive.entries_with_seek(), &mut |entry| {
            if entry.index >= MAX_HEADERS {
                complete = false;
                return ControlFlow::Break(());
            }
            match entry.kind {
                FoundKind::Folder => totals.folders += 1,
                FoundKind::File | FoundKind::Link => totals.file(entry.size),
                FoundKind::Other => {}
            }
            ControlFlow::Continue(())
        })?;
        if complete {
            totals.apply(self);
        }
        self.methods.push("Store".into());
        self.encrypted = Some(false);
        Ok(())
    }
}

/// APPNOTE 5.8: two SDK version bytes, a little-endian property length, then LZMA properties.
fn zip_lzma_dictionary(mut raw: impl Read) -> Option<u64> {
    let mut header = [0; 9];
    raw.read_exact(&mut header).ok()?;
    if header[2..4] != [5, 0] {
        return None;
    }
    lzma_dictionary(&header[4..])
}

fn lzma_dictionary(properties: &[u8]) -> Option<u64> {
    // The first byte encodes lc, lp and pb; the remaining four are the size in bytes.
    let [0..=224, a, b, c, d] = *properties else {
        return None;
    };
    let size = u32::from_le_bytes([a, b, c, d]);
    (size != 0).then_some(u64::from(size))
}

fn lzma2_dictionary(properties: &[u8]) -> Option<u64> {
    // Alternating powers of two and their 1.5× multiples, with a special maximum.
    match *properties {
        [p @ 0..=39] => Some((2 + u64::from(p & 1)) << (11 + p / 2)),
        [40] => Some(u64::from(u32::MAX)),
        _ => None,
    }
}

#[derive(Default)]
struct Totals {
    files: u64,
    folders: u64,
    bytes: u64,
}

impl Totals {
    fn file(&mut self, size: u64) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(size);
    }

    fn apply(self, props: &mut ArchiveProperties) {
        props.files = Some(self.files);
        props.folders = Some(self.folders);
        props.unpacked_size = Some(self.bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_properties_handle_limits_and_skip_malformed_values() {
        assert_eq!(lzma2_dictionary(&[0]), Some(4096));
        assert_eq!(lzma2_dictionary(&[39]), Some(3 << 30));
        assert_eq!(lzma2_dictionary(&[40]), Some(u64::from(u32::MAX)));
        for bytes in [&[][..], &[41], &[255], &[1, 2]] {
            assert_eq!(lzma2_dictionary(bytes), None);
        }
        assert_eq!(lzma_dictionary(&[93, 1, 2, 3]), None);
        assert_eq!(lzma_dictionary(&[225, 1, 2, 3, 4]), None);
        assert_eq!(lzma_dictionary(&[93, 0, 0, 0, 0]), None);
        assert_eq!(
            zip_lzma_dictionary(&[9, 20, 3, 0, 93, 0, 0, 48, 0][..]),
            None
        );
    }
}

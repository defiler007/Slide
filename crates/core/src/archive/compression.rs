// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The choices offered by the archive writers. Reading a format need not mean we can write it.

/// Containers Slide can create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// PKZIP.
    Zip,
    /// 7-Zip.
    SevenZip,
}

/// File compression inside an archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Deflate unless the source already looks compressed.
    Auto,
    /// Copy without compressing.
    Store,
    /// Deflate.
    Deflate,
    /// BZip2.
    Bzip2,
    /// XZ.
    Xz,
    /// PPMd.
    Ppmd,
    /// Zstandard.
    Zstd,
    /// LZ4 (fixed compression level).
    Lz4,
    /// LZMA.
    Lzma,
    /// LZMA2.
    Lzma2,
}

impl Container {
    /// File name extension without a dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
        }
    }

    /// Supported writers, default first.
    pub const fn methods(self) -> &'static [Method] {
        use Method::{Auto, Bzip2, Deflate, Lz4, Lzma, Lzma2, Ppmd, Store, Xz, Zstd};
        match self {
            Self::Zip => &[Auto, Deflate, Zstd, Bzip2, Xz, Ppmd, Store],
            Self::SevenZip => &[Lzma2, Lzma, Zstd, Lz4, Bzip2, Deflate, Ppmd, Store],
        }
    }
}

impl Method {
    /// Highest selectable level; zero for methods without a level setting.
    pub const fn max_level(self) -> u8 {
        match self {
            Self::Zstd => 22,
            Self::Store | Self::Lz4 => 0,
            _ => 9,
        }
    }
}

/// Settings for a single archive job. The password is not logged or persisted.
#[derive(Clone, PartialEq, Eq)]
pub struct Compression {
    /// Selected archive format.
    pub container: Container,
    /// Encoder for file data.
    pub method: Method,
    /// Compression level, starting at one.
    pub level: u8,
    /// Maximum workers, subject to the encoder's memory limits.
    pub threads: usize,
    /// Empty disables AES-256 encryption.
    pub password: String,
    /// Also encrypt the 7z file list when a password is set.
    pub encrypt_names: bool,
    /// Group files into solid 7z blocks.
    pub solid: bool,
    /// Override the LZMA/LZMA2 preset's dictionary.
    pub dictionary_mib: Option<u32>,
}

impl std::fmt::Debug for Compression {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Not the password: whoever prints this may write it to a log.
        f.debug_struct("Compression")
            .field("container", &self.container)
            .field("method", &self.method)
            .field("level", &self.level)
            .field("threads", &self.threads)
            .field("encrypted", &!self.password.is_empty())
            .field("encrypt_names", &self.encrypt_names)
            .field("solid", &self.solid)
            .field("dictionary_mib", &self.dictionary_mib)
            .finish()
    }
}

impl Compression {
    /// The one-click command for this container.
    pub fn new(container: Container) -> Self {
        Self {
            container,
            method: container.methods()[0],
            level: 6,
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            password: String::new(),
            encrypt_names: container == Container::SevenZip,
            solid: false,
            dictionary_mib: None,
        }
    }

    pub(super) fn valid(&self) -> bool {
        let max = self.method.max_level();
        self.container.methods().contains(&self.method)
            && (max == 0 || (1..=max).contains(&self.level))
            && self.threads > 0
            && self
                .dictionary_mib
                .is_none_or(|mib| (1..=64).contains(&mib))
    }
}

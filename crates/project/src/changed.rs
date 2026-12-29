// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! When a file's data or attributes last changed, as the file system keeps it.
//!
//! Programs can set a file's modification time back; they do not set this one, so an edit that
//! keeps the size and the modification time still shows.

use std::path::Path;
use std::time::UNIX_EPOCH;

/// What the file system says about a file's contents, to tell whether they may have changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileFacts {
    /// Size in bytes.
    pub(crate) size: u64,
    /// Modification time, seconds since the Unix epoch.
    pub(crate) mtime: u64,
    /// The change time in the file system's own units, or 0 when it keeps none.
    pub(crate) ctime: u64,
}

impl FileFacts {
    fn new(meta: &std::fs::Metadata, ctime: u64) -> Self {
        Self {
            size: meta.len(),
            mtime: meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs()),
            ctime,
        }
    }
}

/// The facts of the file at `path`, all 0 when it cannot be looked at. The file is opened once: a
/// project asks this of each of its documents after every change.
#[cfg(windows)]
pub(crate) fn file_facts(path: &Path) -> FileFacts {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FileBasicInfo, GetFileInformationByHandleEx,
    };

    let opened = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .open(path)
        .and_then(|file| Ok((file.metadata()?, file)));
    let Ok((meta, file)) = opened else {
        return std::fs::metadata(path).map_or_default(|meta| FileFacts::new(&meta, 0));
    };
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: `file` is an open handle; `info` is a FILE_BASIC_INFO of the size passed.
    let read = unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileBasicInfo,
            (&raw mut info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    let ctime = if read.is_ok() {
        info.ChangeTime.unsigned_abs()
    } else {
        0
    };
    FileFacts::new(&meta, ctime)
}

/// The facts of the file at `path`, all 0 when it cannot be looked at.
#[cfg(unix)]
pub(crate) fn file_facts(path: &Path) -> FileFacts {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map_or_default(|meta| {
        let ctime = meta
            .ctime()
            .unsigned_abs()
            .saturating_mul(1_000_000_000)
            .saturating_add(meta.ctime_nsec().unsigned_abs());
        FileFacts::new(&meta, ctime)
    })
}

/// The facts of the file at `path`, all 0 when it cannot be looked at. A browser keeps no change time.
#[cfg(not(any(windows, unix)))]
pub(crate) fn file_facts(path: &Path) -> FileFacts {
    std::fs::metadata(path).map_or_default(|meta| FileFacts::new(&meta, 0))
}

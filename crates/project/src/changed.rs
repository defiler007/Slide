//! When a file's data or attributes last changed, as the file system keeps it.
//!
//! Programs can set a file's modification time back; they do not set this one, so an edit that
//! keeps the size and the modification time still shows.

use std::path::Path;

/// The change time of `path` in the file system's own units, or 0 when it keeps none.
#[cfg(windows)]
pub(crate) fn change_time(path: &Path) -> u64 {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FileBasicInfo, GetFileInformationByHandleEx,
    };

    let Ok(file) = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .open(path)
    else {
        return 0;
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
    if read.is_ok() {
        info.ChangeTime.unsigned_abs()
    } else {
        0
    }
}

/// The change time of `path` in the file system's own units, or 0 when it keeps none.
#[cfg(unix)]
pub(crate) fn change_time(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map_or(0, |meta| {
        meta.ctime()
            .unsigned_abs()
            .saturating_mul(1_000_000_000)
            .saturating_add(meta.ctime_nsec().unsigned_abs())
    })
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Names for new files and folders. Two people can add one of the same name at the same moment: both
//! find it free, and the second would write over what the first made. So nothing here ever takes the
//! place of something else, and whoever comes second gets the next name.

use std::io::{Error as IoError, ErrorKind, Result as IoResult};

use super::{Error, Path, PathBuf, forget_former, fs, new_id, split_name, unique_child};

/// How often another name is tried. Each time someone else was faster.
const TRIES: usize = 100;

/// Makes something in `dir` called `stem` with the extension `ext`, or that with a number. `make`
/// fails with [`ErrorKind::AlreadyExists`] if there is something of that name by then.
pub(super) fn make_new(
    root: &Path,
    dir: &Path,
    (stem, ext): (&str, &str),
    mut make: impl FnMut(&Path) -> Result<(), Error>,
) -> Result<PathBuf, Error> {
    for _ in 0..TRIES {
        let path = unique_child(dir, stem, ext);
        forget_former(root, &path)?;
        match make(&path) {
            Err(Error::Io { source, .. }) if source.kind() == ErrorKind::AlreadyExists => {}
            done => return done.map(|()| path),
        }
    }
    Err(Error::Busy)
}

/// A copy of the file `from` in `dir`, by its own name or that with a number.
pub(super) fn copy_into(root: &Path, from: &Path, dir: &Path) -> Result<PathBuf, Error> {
    let name = super::key_name(from);
    make_new(root, dir, split_name(&name), |to| copy_new(from, to))
}

/// Copies the file `from` to `to`, where there must be none.
pub(super) fn copy_new(from: &Path, to: &Path) -> Result<(), Error> {
    put_new(to, |tmp| {
        let copied = fs::copy(from, tmp);
        copied.map(|_| ()).map_err(|e| Error::io(to, e))
    })
}

/// Gives the file that `write` makes the name `path`, where there must be none. Until all of it is
/// there, nobody sees any of it.
pub(super) fn put_new(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), Error>,
) -> Result<(), Error> {
    let tmp = path.with_file_name(format!(".{}.tmp", new_id()));
    let put = write(&tmp).and_then(|()| {
        let mut tries = 0;
        loop {
            match rename_new(&tmp, path) {
                // A virus scanner can hold it for a moment, as it is new.
                Err(error)
                    if cfg!(windows)
                        && matches!(error.raw_os_error(), Some(5 | 32 | 33))
                        && tries < 40 =>
                {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
                done => return done.map_err(|e| Error::io(path, e)),
            }
        }
    });
    if put.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    put
}

/// Moves what is at `from` to `to`, where there must be nothing. A name that differs only in its
/// capitals is the item itself on Windows.
pub(super) fn move_new(from: &Path, to: &Path) -> Result<(), Error> {
    rename_new(from, to).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => Error::Format {
            path: to.to_path_buf(),
            message: "that name is already used".into(),
        },
        _ => Error::io(from, error),
    })
}

/// Renames `from` to `to`, where there must be nothing.
#[cfg(windows)]
pub(super) fn rename_new(from: &Path, to: &Path) -> IoResult<()> {
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::core::HSTRING;

    // Windows takes a long path only if it says that it is one.
    let whole = |path: &Path| -> IoResult<HSTRING> {
        let path = std::path::absolute(path)?;
        let text = path.to_string_lossy();
        Ok(if text.len() < 240 || text.starts_with(r"\\?\") {
            HSTRING::from(path.as_path())
        } else if let Some(share) = text.strip_prefix(r"\\") {
            HSTRING::from(format!(r"\\?\UNC\{share}"))
        } else {
            HSTRING::from(format!(r"\\?\{text}"))
        })
    };
    let (from, to) = (whole(from)?, whole(to)?);
    // SAFETY: both are strings that end with a zero and outlive the call.
    let moved = unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) };
    // The code of Windows itself is in the lower half.
    moved.map_err(|error| IoError::from_raw_os_error(error.code().0 & 0xFFFF))
}

/// Renames `from` to `to`, where there must be nothing.
#[cfg(not(windows))]
pub(super) fn rename_new(from: &Path, to: &Path) -> IoResult<()> {
    if from.is_dir() {
        // One with something in it is not replaced in any case.
        if to.exists() {
            return Err(ErrorKind::AlreadyExists.into());
        }
        return fs::rename(from, to);
    }
    // An empty file takes the name first: a rename would replace whatever is there.
    let taken = fs::File::options().write(true).create_new(true).open(to);
    taken.map(drop)?;
    fs::rename(from, to).inspect_err(|_: &IoError| {
        let _ = fs::remove_file(to);
    })
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failing test should stop right there")]
mod tests {
    use super::*;

    #[test]
    fn nothing_takes_the_place_of_something_else() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        fs::write(at("one"), "one").unwrap();
        fs::write(at("two"), "two").unwrap();
        fs::create_dir(at("folder")).unwrap();
        fs::create_dir(at("other")).unwrap();
        for (from, to) in [("one", "two"), ("one", "folder"), ("folder", "other")] {
            let error = move_new(&at(from), &at(to)).unwrap_err();
            assert!(error.to_string().contains("already used"), "{error}");
            assert!(at(from).exists() && at(to).exists());
        }
        assert!(copy_new(&at("one"), &at("two")).is_err());
        assert_eq!(fs::read(at("two")).unwrap(), b"two");
        move_new(&at("one"), &at("ONE")).unwrap();
        copy_new(&at("ONE"), &at("three")).unwrap();
        assert_eq!(fs::read(at("three")).unwrap(), b"one");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
    }

    #[test]
    fn a_long_path_is_one_too() {
        let dir = tempfile::tempdir().unwrap();
        let deep = (0..6).fold(dir.path().to_path_buf(), |path, _| {
            path.join("n".repeat(60))
        });
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("one"), "one").unwrap();
        move_new(&deep.join("one"), &deep.join("two")).unwrap();
        assert_eq!(fs::read(deep.join("two")).unwrap(), b"one");
    }
}

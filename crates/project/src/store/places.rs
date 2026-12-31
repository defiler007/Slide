// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Where in a project something is that one of its files names. Anybody who can write to a shared
//! folder can have written these files, so that what they say is a place only if it is one in the
//! project: joined as it is, a path with a drive or a server in it would lead anywhere.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::Component;

use super::{DOCS_DIR, Path, PathBuf, fs, library};

/// Where the item with this `key` is, a path in `root`. `None` if it is no place in there: whoever
/// asks goes on as if the item did not exist. Asks no file system.
pub(super) fn place_in(root: &Path, key: &str) -> Option<PathBuf> {
    let mut place = root.to_path_buf();
    for name in key.split(['/', '\\']) {
        if !is_name(name) {
            return None;
        }
        place.push(name);
    }
    Some(place)
}

/// As [`place_in`], for something that has to be one of the project's documents or folders.
pub(super) fn document_in(root: &Path, key: &str) -> Option<PathBuf> {
    let (first, _) = key.split_once(['/', '\\'])?;
    place_in(root, key).filter(|_| first == DOCS_DIR)
}

/// Whether `name` is one name of a file or folder, and not a way to somewhere else.
fn is_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains('\0') {
        return false;
    }
    // With a `:` it is a drive or a hidden part of a file, and a dot or space at the end is dropped,
    // which makes another name of it.
    !cfg!(windows) || !(name.contains(':') || name.ends_with(['.', ' ']) || is_device(name))
}

/// Whether Windows takes `name` for a device, such as `NUL` or `com1.txt`.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        return true;
    }
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    port.is_some_and(|number| {
        let mut number = number.chars();
        let is_port = |c: char| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³');
        number.next().is_some_and(is_port) && number.next().is_none()
    })
}

/// Whether `id` can be the name of a file. All that Slide ever made can: they are letters and
/// digits with a `-` among them, which no device and none of Slide's own files has.
pub(super) fn is_id(id: &str) -> bool {
    id.len() <= 64 && id.contains('-') && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// What files about the thing with this `id` are called: the id itself, or for one that Slide did
/// not make a name that comes out the same each time.
pub(super) fn id_name(id: &str) -> Cow<'_, str> {
    if is_id(id) {
        return Cow::Borrowed(id);
    }
    Cow::Owned(format!("id-{}", &library::hash_of(&[id])[..32]))
}

/// Whether `path`, which need not be there yet, really is in the folder `root`: no link on the way
/// there leads out of it. How `root` itself is reached does not matter. What is in `seen` was found
/// to be, and is not asked about again.
pub(super) fn stays_in(root: &Path, path: &Path, seen: &mut HashSet<PathBuf>) -> bool {
    let Ok(rest) = path.strip_prefix(root) else {
        return false;
    };
    let mut at = root.to_path_buf();
    for name in rest.components() {
        let Component::Normal(name) = name else {
            return false;
        };
        at.push(name);
        if seen.contains(&at) {
            continue;
        }
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.is_symlink() => {
                let (root, real) = (fs::canonicalize(root), fs::canonicalize(&at));
                let is_in = root.is_ok_and(|root| real.is_ok_and(|real| real.starts_with(root)));
                if !is_in {
                    return false;
                }
            }
            Ok(_) => {}
            // All from here on is new.
            Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
        }
        seen.insert(at.clone());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_places_in_the_project_are_places() {
        let root = Path::new("project");
        let place = root.join(".slide-docs").join("Cash").join("Bank.list");
        assert_eq!(
            place_in(root, ".slide-docs/Cash/Bank.list"),
            Some(place.clone())
        );
        assert_eq!(place_in(root, r".slide-docs\Cash\Bank.list"), Some(place));
        for key in [
            "Κλειδιά/α β.txt",
            "a..b",
            ".hidden",
            "console.txt",
            "COM10",
            "LPT",
            "nul-1",
        ] {
            assert!(place_in(root, key).is_some(), "{key}");
        }
        for key in [
            "",
            "/",
            "/etc",
            "a//b",
            "a/",
            ".",
            "..",
            "a/../../b",
            r"a\..\..\b",
            "//server/share/x",
            r"\\server\share\x",
            r"\\?\C:\x",
            r"\\.\pipe\x",
            "a\0b",
        ] {
            assert_eq!(place_in(root, key), None, "{key}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn what_windows_takes_for_something_else_is_no_place() {
        let root = Path::new("project");
        for key in [
            "C:/x",
            r"C:\x",
            "C:",
            "C:x",
            "a/D:/x",
            "a.txt:more",
            "a.txt::$DATA",
            "NUL",
            "a/con",
            "aux.txt",
            "a/Com1",
            "lpt9.tar.gz",
            "COM²",
            "nul .txt",
            ".. /x",
            "a.",
            "a ",
            "...",
            "CONIN$",
        ] {
            assert_eq!(place_in(root, key), None, "{key}");
        }
    }

    #[test]
    fn a_document_is_in_the_folder_of_documents() {
        let root = Path::new("project");
        assert!(document_in(root, ".slide-docs/a.txt").is_some());
        for key in [
            ".slide-docs",
            ".slide-data/project.json",
            "a.txt",
            ".slide-docs/../a.txt",
        ] {
            assert_eq!(document_in(root, key), None, "{key}");
        }
    }

    #[test]
    fn ids_that_slide_made_are_the_names_of_their_files() {
        // As 0.15 made them, and as they are now.
        let old = "18a0b1c2d3e4f506-1f4c-1a".to_owned();
        for id in [
            old,
            crate::ids::new_id(),
            format!("new-{}", crate::ids::new_id()),
        ] {
            assert_eq!(id_name(&id), id);
        }
        let mut names = HashSet::new();
        let long = "a-".repeat(200);
        let odd = [
            "",
            "project",
            "signoff",
            "NUL",
            "com1",
            "C:/x-y",
            "../../x-y",
            "//server/x-y",
            "ό-1",
            &long,
        ];
        for id in odd {
            let name = id_name(id);
            assert!(is_id(&name), "{id}: {name}");
            assert_eq!(name, id_name(id));
            assert!(names.insert(name.into_owned()), "{id}");
        }
    }
}

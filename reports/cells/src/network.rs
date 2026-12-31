// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Whether the place that a report names for its project may be looked at.
//!
//! Windows signs in to a server with the person's account as soon as anything there is looked at,
//! even if only to see whether it exists. A report may come from anyone, so a server that only the
//! report names is left alone until the person wants it. All here goes by how the path is written.

use std::path::{Path, PathBuf};

/// What a path leads to, as it is written.
enum Leads {
    /// To a drive, or to a folder beside others. A drive that stands for a place on the network was
    /// set up by someone here.
    Here,
    /// To this share of a server, as `\\server\share`.
    Share(String),
    /// To a server or a device, but it does not say well which.
    Unclear,
}

const fn is_slash(letter: char) -> bool {
    matches!(letter, '\\' | '/')
}

/// Whether a part of a path is empty, `.` or `..`, also with what Windows leaves out behind it.
fn is_blank(part: &str) -> bool {
    part.trim_matches(['.', ' ']).is_empty()
}

/// Windows takes both slashes for one another, and has several ways to write a server:
/// `\\server\share`, `\\?\UNC\server\share`, `\\.\UNC\server\share` and `\??\UNC\server\share`.
fn leads(path: &Path) -> Leads {
    let text = path.to_string_lossy();
    let text = text.trim_start();
    let text = match text.get(..5) {
        Some(begin) if begin.eq_ignore_ascii_case("file:") => &text[5..],
        _ => text,
    };
    let mut letters = text.chars();
    let is_device = letters.next().is_some_and(is_slash)
        && letters
            .next()
            .is_some_and(|letter| is_slash(letter) || letter == '?');
    if !is_device {
        return Leads::Here;
    }
    let goes_up = text.split(is_slash).any(|part| part.trim_end() == "..");
    // Only with these slashes: any others are changed first, and may then lead elsewhere.
    let drive = text.strip_prefix(r"\\?\").map(str::as_bytes);
    if let Some([letter, b':', b'\\', ..] | [letter, b':']) = drive
        && letter.is_ascii_alphabetic()
        && !goes_up
    {
        return Leads::Here;
    }
    let mut parts = letters.as_str().split(is_slash);
    let mut server = parts.next();
    if matches!(server, Some("?" | ".")) {
        if !parts
            .next()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("UNC"))
        {
            return Leads::Unclear;
        }
        server = parts.next();
    }
    match (server, parts.next()) {
        (Some(server), Some(share))
            if !goes_up && !is_blank(server) && !is_blank(share) && !server.contains('?') =>
        {
            Leads::Share(format!(r"\\{server}\{share}"))
        }
        _ => Leads::Unclear,
    }
}

/// The share of a server that `path` is on, as `\\server\share`. `None` for any other path.
pub fn share_of(path: &Path) -> Option<String> {
    match leads(path) {
        Leads::Share(share) => Some(share),
        Leads::Here | Leads::Unclear => None,
    }
}

/// Whether the place `path`, which a report names, may be looked at: it is not on the network, or it
/// is on the same share as one of `places`, such as where the report is, or on one of `shares`,
/// which the person wants.
pub fn may_read(path: &Path, places: &[PathBuf], shares: &[String]) -> bool {
    let share = match leads(path) {
        Leads::Here => return true,
        Leads::Unclear => return false,
        Leads::Share(share) => share,
    };
    let is_it = |other: &String| other.eq_ignore_ascii_case(&share);
    shares.iter().any(is_it)
        || places
            .iter()
            .filter_map(|place| share_of(place))
            .any(|other| is_it(&other))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn may(path: &str, places: &[&str], shares: &[&str]) -> bool {
        let places: Vec<_> = places.iter().map(PathBuf::from).collect();
        let shares: Vec<_> = shares.iter().map(|share| (*share).to_owned()).collect();
        may_read(Path::new(path), &places, &shares)
    }

    #[test]
    fn drives_and_folders_are_looked_at() {
        for path in [
            r"C:\Work\Client",
            r"Z:\Client",
            "z:/Client",
            r"\\?\C:\Work\Client",
            r"\\?\C:",
            "/home/maria/Client",
            r"\Work\Client",
            "Client",
            "Πελάτης",
            "",
        ] {
            assert!(may(path, &[], &[]), "{path}");
            assert_eq!(share_of(Path::new(path)), None, "{path}");
        }
    }

    #[test]
    fn a_server_is_only_looked_at_once_it_is_wanted() {
        for path in [
            r"\\server\share\Client",
            r"\\server\share",
            "//server/share/Client",
            r"\/server/share\Client",
            r"/\server\share\Client",
            r"\\?\UNC\server\share\Client",
            r"\\?\unc\server\share\Client",
            "//?/UNC/server/share/Client",
            r"\\.\UNC\server\share\Client",
            r"\??\UNC\server\share\Client",
            r" \\server\share\Client",
            "file://server/share/Client",
            r"FILE:\\server\share\Client",
        ] {
            assert_eq!(
                share_of(Path::new(path)).as_deref(),
                Some(r"\\server\share"),
                "{path}"
            );
            assert!(!may(path, &[], &[]), "{path}");
            assert!(!may(path, &[r"C:\Letter.slidereport"], &[]), "{path}");
            for other in [
                r"\\server\other",
                r"\\other\share",
                r"\\server\share2",
                r"\\server.evil\share",
            ] {
                assert!(!may(path, &[other], &[other]), "{path} by {other}");
            }
            assert!(may(path, &[r"\\SERVER\Share\Letter.slidereport"], &[]));
            assert!(may(path, &["//?/UNC/server/share/a/b.docx"], &[]));
            assert!(may(path, &[], &[r"\\Server\share"]), "{path}");
        }
    }

    #[test]
    fn what_does_not_say_where_it_leads_is_never_looked_at() {
        for path in [
            r"\\.\C:\Work\Client",
            "//?/C:/Work/Client",
            r"\\?\C:\..\UNC\server\share",
            "//?/C:/../UNC/server/share/Client",
            r"\\?\GLOBALROOT\Device\Mup\server\share\Client",
            r"\\.\pipe\server",
            r"\\server",
            r"\\server\",
            r"\\",
            r"\\\server\share",
            r"\\server\\share",
            r"\\server\share\..\..\other\share",
            r"\\server\..\other\share",
            r"\\server\.\Client",
            r"\\.\UNC\server\share\..\..\other\share",
            r"\\?\UNC\..\share",
            "file:///C:/Work/Client",
        ] {
            assert_eq!(share_of(Path::new(path)), None, "{path}");
            let all = [r"\\server\share", r"\\other\share", path];
            assert!(!may(path, &all, &all), "{path}");
        }
    }
}

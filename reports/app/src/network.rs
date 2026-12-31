// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The shares of servers that the person wants to be looked at for projects: those where they chose
//! a folder, and those that they connected to.
//!
//! They are kept in `network.json` in the settings folder, as a list of texts such as
//! `\\server\share`. What else is in it counts for nothing. Without it, each report with a project
//! on the network asks once more.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use reports_cells::share_of;

const FILE: &str = "network.json";

/// Dialogs know nothing of the program around them, so this is for all of it.
static SHARES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn file() -> Option<PathBuf> {
    wordcraft_control_key::settings_dir().map(|dir| dir.join(FILE))
}

/// Takes what the last time left.
pub(crate) fn load() {
    let text = file().and_then(|file| std::fs::read(file).ok());
    let held = text.map_or_else(Vec::new, |text| read(&text));
    *SHARES.lock().unwrap_or_else(PoisonError::into_inner) = held;
}

fn read(text: &[u8]) -> Vec<String> {
    let all: Vec<serde_json::Value> = serde_json::from_slice(text).unwrap_or_default();
    let shares = all.iter().filter_map(|held| held.as_str());
    shares
        .filter(|held| share_of(Path::new(held)).as_deref() == Some(*held))
        .map(str::to_owned)
        .collect()
}

pub(crate) fn shares() -> Vec<String> {
    SHARES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Has the share that `path` is on looked at from now on, also the next time. Any other path needs
/// no leave.
pub(crate) fn allow(path: &Path) {
    let Some(share) = share_of(path) else {
        return;
    };
    let mut shares = SHARES.lock().unwrap_or_else(PoisonError::into_inner);
    if shares.iter().any(|held| held.eq_ignore_ascii_case(&share)) {
        return;
    }
    shares.push(share);
    let Some(file) = file() else {
        return;
    };
    // One that is only half written would lose the others.
    let part = file.with_extension("part");
    let text = serde_json::json!(*shares).to_string();
    let done = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &file));
    if let Err(why) = done {
        log::warn!("the share is only known until the program ends: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_damaged_counts_for_nothing() {
        let held =
            br#"["\\\\one\\share", 5, "C:\\Work", "\\\\one", "", null, "\\\\two\\share\\a"]"#;
        assert_eq!(read(held), [r"\\one\share"]);
        for text in ["", "[", "{}", "5", "null", r#"{"a": ["\\\\one\\share"]}"#] {
            assert!(read(text.as_bytes()).is_empty(), "{text}");
        }
        assert!(read(b"\xff\xfe[").is_empty());
    }
}

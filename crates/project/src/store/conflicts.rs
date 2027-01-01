// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Conflicted copies: where two people changed a file before OneDrive, Dropbox or the like could
//! bring them together, the service keeps both, one of them under another name. Such a checklist has
//! the same id as the first and work in it that is nowhere else. Slide changes nothing in it, leaves
//! it out of what formulas and rules go by, and says what differs; people decide.

use super::copies::reidentify_all;
use super::{
    Actor, Checklist, DATA_DIR, Error, Path, PathBuf, Step, fs, is_list_path, read_list, slide_file,
};
use crate::format::AnswerValue;
use crate::table::{Grid, column_name};

/// How sure it is that a name was given by a sync service.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sure {
    /// Nobody gives such a name.
    Yes,
    /// Somebody may have: it is one only if it is the same checklist.
    IfSame,
}

/// The file that the one at `path` is a conflicted copy of, if it is one and that is there.
#[must_use]
pub fn conflict_of(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    // The longest beginning is the file itself: its own name can have such a part, too.
    let ends = stem.char_indices().rev();
    let mut ends = ends.filter(|(at, sign)| *at > 0 && matches!(sign, ' ' | '-' | '.' | '_'));
    ends.find_map(|(at, _)| {
        let sure = made_by_sync(&stem[at..])?;
        let first = path.with_file_name(format!("{}.{ext}", &stem[..at]));
        let is_it = first.is_file() && (sure == Sure::Yes || is_same_list(&first, path));
        is_it.then_some(first)
    })
}

fn is_same_list(one: &Path, other: &Path) -> bool {
    let id = |path: &Path| read_list(path).ok().map(|list| list.id);
    is_list_path(one) && is_list_path(other) && id(one).is_some_and(|one| id(other) == Some(one))
}

/// Whether a sync service adds `end` to the name of a file.
fn made_by_sync(end: &str) -> Option<Sure> {
    let small = end.to_lowercase();
    // Dropbox, Nextcloud: "Plan (Maria's conflicted copy 2027-01-31)". Syncthing:
    // "Plan.sync-conflict-20270131-120000-ABCDEFG". ownCloud: "Plan_conflict-20270131-120000".
    let begins = [".sync-conflict-", "_conflict-"];
    let words = ["conflicted copy", "case conflict", "[conflict]"];
    if begins.iter().any(|begin| small.starts_with(begin))
        || (small.starts_with(' ') && words.iter().any(|word| small.contains(word)))
    {
        return Some(Sure::Yes);
    }
    // The same of Dropbox in other languages: it always has the date.
    if small.starts_with(" (") && small.ends_with(')') && has_date(&small) {
        return Some(Sure::IfSame);
    }
    // OneDrive adds the name of the PC: "Plan-DESKTOP-AB12CDE", and a number to a second one.
    let pc = end.strip_prefix('-')?;
    let plain = pc
        .chars()
        .all(|sign| sign.is_ascii_uppercase() || sign.is_ascii_digit() || sign == '-');
    if !plain {
        return None;
    }
    let given = ["DESKTOP-", "LAPTOP-"].iter().any(|begin| {
        pc.strip_prefix(begin).is_some_and(|rest| {
            let rest = rest.split('-').next().unwrap_or(rest);
            (7..=8).contains(&rest.len())
        })
    });
    // A name of a PC has at most 15 signs, and letters among them.
    let is_name = (4..=18).contains(&pc.len()) && pc.contains(|sign: char| sign.is_alphabetic());
    match (given, is_name) {
        (true, _) => Some(Sure::Yes),
        (false, true) => Some(Sure::IfSame),
        (false, false) => None,
    }
}

/// Whether a day like 2027-01-31 is in `text`.
fn has_date(text: &str) -> bool {
    text.as_bytes().windows(10).any(|part| {
        part.iter().enumerate().all(|(at, sign)| match at {
            4 | 7 => *sign == b'-',
            _ => sign.is_ascii_digit(),
        })
    })
}

/// Conflicted copies of the files that Slide keeps about the project at `root`, such as its
/// sign-offs: what was written on another PC can be in them, and nowhere else.
#[must_use]
pub fn conflicted_records(root: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(root.join(DATA_DIR)).into_iter().flatten();
    let mut names: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    if let Ok(entries) = fs::read_dir(root) {
        let slide = slide_file(root);
        let beside = entries.flatten().map(|entry| entry.path());
        names.extend(
            beside.filter(|path| Some(path) != slide.as_ref() && super::is_slide_path(path)),
        );
    }
    let is_copy = |path: &PathBuf| {
        let Some((stem, ext)) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once('.'))
        else {
            return false;
        };
        // Nobody else gives names here.
        stem.char_indices().any(|(at, _)| {
            at > 0
                && made_by_sync(&stem[at..]).is_some()
                && path
                    .with_file_name(format!("{}.{ext}", &stem[..at]))
                    .is_file()
        })
    };
    names.retain(is_copy);
    names.sort();
    names
}

/// What two versions of a step differ in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Differs {
    /// One of them does not have it.
    Missing,
    /// Its text.
    Text,
    /// Its answer.
    Answer,
    /// The comment on it.
    Comment,
    /// Who completed it, if anybody did.
    Complete,
    /// A cell of its table, by its name.
    Cell(String),
    /// Its code, type, tags, rules, or the setup of its table.
    Setup,
    /// The title of the checklist or of a group.
    Title,
}

/// A difference between two versions of a checklist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The code of the step; empty for a title.
    pub code: String,
    /// The text of the step.
    pub text: String,
    /// What differs.
    pub what: Differs,
    /// It in the first version. Empty if there is nothing.
    pub first: String,
    /// It in the second version.
    pub second: String,
}

/// What differs between two versions of a checklist, in the order of their steps.
#[must_use]
pub fn compare_versions(first: &Checklist, second: &Checklist) -> Vec<Difference> {
    let mut out = Vec::new();
    let mut title = |first: &str, second: &str| {
        if first != second {
            out.push(Difference {
                code: String::new(),
                text: String::new(),
                what: Differs::Title,
                first: first.to_owned(),
                second: second.to_owned(),
            });
        }
    };
    title(&first.title, &second.title);
    for group in &first.groups {
        if let Some(other) = second.groups.iter().find(|other| other.id == group.id) {
            title(&group.title, &other.title);
        }
    }
    let steps = |list: &'_ Checklist| -> Vec<Step> {
        let groups = list.groups.iter();
        groups.flat_map(|group| group.steps.clone()).collect()
    };
    let (ours, theirs) = (steps(first), steps(second));
    for step in &ours {
        match theirs.iter().find(|other| other.id == step.id) {
            Some(other) => compare_step(step, other, &mut out),
            None => out.push(missing(step, true)),
        }
    }
    let is_new = |step: &&Step| !ours.iter().any(|other| other.id == step.id);
    out.extend(
        theirs
            .iter()
            .filter(is_new)
            .map(|step| missing(step, false)),
    );
    out
}

fn missing(step: &Step, in_first: bool) -> Difference {
    let (text, none) = (step.text.clone(), String::new());
    let (first, second) = if in_first { (text, none) } else { (none, text) };
    Difference {
        code: step.code.clone(),
        text: step.text.clone(),
        what: Differs::Missing,
        first,
        second,
    }
}

fn compare_step(step: &Step, other: &Step, out: &mut Vec<Difference>) {
    let mut add = |what: Differs, first: String, second: String| {
        if first != second {
            out.push(Difference {
                code: step.code.clone(),
                text: step.text.clone(),
                what,
                first,
                second,
            });
        }
    };
    let said = |step: &Step| match &step.answer.value {
        Some(AnswerValue::Choice(text) | AnswerValue::Text(text)) => text.clone(),
        Some(AnswerValue::Table(_)) | None => String::new(),
    };
    let done = |step: &Step| {
        let who = step.answer.completed_by.clone().unwrap_or_default();
        let initials = step.answer.initials.clone().unwrap_or_default();
        if step.answer.complete {
            format!("{who} ({initials})")
        } else {
            String::new()
        }
    };
    add(Differs::Text, step.text.clone(), other.text.clone());
    add(Differs::Answer, said(step), said(other));
    let (ours, theirs) = (cells(step), cells(other));
    for (at, name, text) in &ours {
        let there = theirs.iter().find(|(held, ..)| held == at);
        let there = there.map_or_default(|(_, _, text)| text.clone());
        add(Differs::Cell(name.clone()), text.clone(), there);
    }
    for (at, name, text) in &theirs {
        if !ours.iter().any(|(held, ..)| held == at) {
            add(Differs::Cell(name.clone()), String::new(), text.clone());
        }
    }
    let comment = |step: &Step| step.answer.comment.clone();
    add(Differs::Comment, comment(step), comment(other));
    add(Differs::Complete, done(step), done(other));
    let setup = |step: &Step| {
        let mut bare = step.clone();
        bare.answer = crate::Answer::default();
        bare.text.clear();
        // Its cells were compared one by one.
        for row in bare.table.iter_mut().flat_map(|table| &mut table.rows) {
            row.cells.retain(|_, cell| {
                cell.text.clear();
                *cell != crate::TableCell::default()
            });
        }
        bare
    };
    if setup(step) != setup(other) {
        add(
            Differs::Setup,
            step.code.clone(),
            format!("{} *", other.code),
        );
    }
}

/// The cells of the table of `step` with something in them: which, its name, and its text.
fn cells(step: &Step) -> Vec<(crate::CellId, String, String)> {
    let Some(table) = &step.table else {
        return Vec::new();
    };
    let entries = match &step.answer.value {
        Some(AnswerValue::Table(entries)) => Some(entries),
        _ => None,
    };
    let Grid { rows, .. } = table.grid(entries);
    let mut out = Vec::new();
    for (at, row) in rows.into_iter().enumerate() {
        for (column, cell) in row.cells.into_iter().enumerate() {
            if !cell.text.is_empty() {
                let name = format!("{}{}", column_name(column), at + 1);
                out.push((cell.id, name, cell.text));
            }
        }
    }
    out
}

/// Whether the name of the file at `path` ends as a sync service would have it, be the first one
/// there or not.
pub(super) fn is_named_by_sync(path: &Path) -> bool {
    let stem = path.file_stem().and_then(|stem| stem.to_str());
    stem.is_some_and(|stem| {
        let mut ends = stem.char_indices();
        ends.any(|(at, _)| at > 0 && made_by_sync(&stem[at..]).is_some())
    })
}

/// A conflicted copy of the checklist at `path`, if there is one.
#[must_use]
pub fn conflicted_copy_of(path: &Path) -> Option<PathBuf> {
    if !is_list_path(path) {
        return None;
    }
    let entries = fs::read_dir(path.parent()?).ok()?;
    let mut beside = entries.flatten().map(|entry| entry.path());
    beside.find(|other| is_list_path(other) && conflict_of(other).as_deref() == Some(path))
}

/// What a checklist that goes to another name or folder is among its versions.
pub(super) enum Goes {
    /// The only one.
    Alone,
    /// A conflicted copy. It is a checklist of its own from then on.
    Copy,
}

impl Goes {
    /// # Errors
    ///
    /// Fails for one that has a conflicted copy: nobody could tell any more which was the first.
    pub(super) fn from(path: &Path) -> Result<Self, Error> {
        if is_list_path(path) && conflict_of(path).is_some() {
            return Ok(Self::Copy);
        }
        conflicted_copy_of(path).map_or(Ok(Self::Alone), |copy| Err(Error::HasConflictedCopy(copy)))
    }

    /// Gives what was a conflicted copy, and is at `dest` now, ids of its own.
    pub(super) fn arrived(&self, root: &Path, dest: &Path, actor: &Actor) -> Result<(), Error> {
        if matches!(self, Self::Alone) || conflict_of(dest).is_some() {
            return Ok(());
        }
        reidentify_all(root, vec![dest.to_path_buf()], Some(root), Some(actor))
    }
}

/// Keeps the checklist at `path` as it is until the answer is dropped, for it to be signed.
pub(super) fn hold_to_sign(root: &Path, path: &Path) -> Result<crate::lock::KeptLock, Error> {
    refuse(path)?;
    Ok(super::lock_list_id(root, &read_list(path)?.id)?.kept())
}

/// Refuses to change or sign the checklist at `path` if it is a conflicted copy.
pub(super) fn refuse(path: &Path) -> Result<(), Error> {
    match conflict_of(path) {
        Some(first) => Err(Error::ConflictedCopy(first)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_sync_services_give() {
        let sure = |end| matches!(made_by_sync(end), Some(Sure::Yes));
        for end in [
            "-DESKTOP-AB12CDE",
            "-LAPTOP-1A2B3C4D-2",
            " (Maria's conflicted copy 2027-01-31)",
            " (conflicted copy 2027-01-31 120000)",
            " (Case Conflict)",
            ".sync-conflict-20270131-120000-ABCDEFG",
            "_conflict-20270131-120000",
        ] {
            assert!(sure(end), "{end}");
        }
        let maybe = |end| matches!(made_by_sync(end), Some(Sure::IfSame));
        for end in [
            "-OFFICE-PC",
            "-ACC01",
            "-PC01-2",
            " (Kopie von Maria 2027-01-31)",
        ] {
            assert!(maybe(end), "{end}");
        }
        for end in [
            " (conflict of interest)",
            " (2)",
            " - Copy",
            "-2026",
            "-final",
            "-Desktop",
            " 2027-01-31",
            "-V2",
        ] {
            assert!(made_by_sync(end).is_none(), "{end}");
        }
    }
}

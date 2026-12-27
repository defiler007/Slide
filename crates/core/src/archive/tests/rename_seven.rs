// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Renaming what is in a 7z (`rename_in_seven_zip`): the names asked for change, every block of
//! data stays byte for byte, and the original is as it was whenever something goes wrong.
//!
//! Archives with a password are written in memory only (see `formats.rs`).

use super::super::edit::{Fate, ROOM_LEFT, SevenOriginal};
use super::formats::{body, fixture};
use super::tree::{noise, paths, tree_of};
use super::*;
use sevenz_rust2::encoder_options::AesEncoderOptions;
use sevenz_rust2::{
    Archive, ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderMethod, NtTime, Password,
    SourceReader,
};
use std::io::Cursor;

const HIDDEN: u32 = 0x2;

fn renames(items: &[(&str, &str)]) -> Vec<ZipChange> {
    items
        .iter()
        .map(|(from, to)| ZipChange::Move {
            from: (*from).to_owned(),
            to: (*to).to_owned(),
            clash: Clash::Fail,
        })
        .collect()
}

fn change_with(
    path: &Path,
    changes: &[ZipChange],
    cancel: &AtomicBool,
    progress: &(dyn Fn(ExtractProgress) + Sync),
) -> Result<ChangeSummary, ArchiveError> {
    let options = ChangeOptions {
        cancel,
        progress,
        decode_legacy: &fake_big5,
        local_time: &dates::east_of_utc,
        password: None,
    };
    rename_in_seven_zip(path, ArchiveStamp::of(path).unwrap(), changes, &options)
}

fn change(path: &Path, changes: &[ZipChange]) -> Result<ChangeSummary, ArchiveError> {
    change_with(path, changes, &AtomicBool::new(false), &|_| {})
}

fn dated(mut entry: ArchiveEntry, n: u64) -> ArchiveEntry {
    entry.has_last_modified_date = true;
    entry.last_modified_date = NtTime::from(133_000_000_000_000_000 + n * 10_000_000);
    entry
}

/// A 7z with a folder, an empty file between two of a solid block, a file in a block of its own,
/// and one whose folder has no entry.
fn write_mixed(path: &Path) {
    let mut writer = ArchiveWriter::create(path).unwrap();
    let folder = dated(ArchiveEntry::new_directory("docs"), 1);
    writer.push_archive_entry(folder, None::<&[u8]>).unwrap();
    let mut hidden = dated(ArchiveEntry::new_file("docs/a.txt"), 2);
    hidden.has_windows_attributes = true;
    hidden.windows_attributes = HIDDEN;
    let mut empty = dated(ArchiveEntry::new_file("docs/empty.txt"), 3);
    empty.has_stream = false;
    let last = dated(ArchiveEntry::new_file("docs/deep/b.txt"), 4);
    let data: Vec<SourceReader<&[u8]>> = [&b"first"[..], b"", b"second"]
        .map(SourceReader::new)
        .into();
    writer
        .push_archive_entries(vec![hidden, empty, last], data)
        .unwrap();
    writer
        .push_archive_entry(ArchiveEntry::new_file("big.bin"), Some(&*noise(300_000)))
        .unwrap();
    writer.finish().unwrap();
}

/// Every entry by its name, with its content, date and attributes.
fn held(bytes: &[u8], password: &str) -> std::collections::BTreeMap<String, (Vec<u8>, u64, u32)> {
    let mut reader = ArchiveReader::new(Cursor::new(bytes), Password::from(password)).unwrap();
    let mut held = std::collections::BTreeMap::new();
    reader
        .for_each_entries(&mut |entry: &ArchiveEntry, data: &mut dyn Read| {
            let mut content = Vec::new();
            data.read_to_end(&mut content)?;
            let facts = (
                content,
                u64::from(entry.last_modified_date),
                entry.windows_attributes,
            );
            let name = entry.name.clone() + if entry.is_directory { "/" } else { "" };
            assert!(held.insert(name, facts).is_none());
            Ok(true)
        })
        .unwrap();
    held
}

/// The packed data, without the header behind it.
fn packed(bytes: &[u8]) -> &[u8] {
    let archive = Archive::read(&mut Cursor::new(bytes), &Password::empty()).unwrap();
    let len: u64 = archive.pack_sizes().iter().sum();
    let start = 32 + archive.pack_pos() as usize;
    &bytes[start..start + len as usize]
}

fn assert_alone(folder: &Path) {
    let there: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().file_name())
        .collect();
    assert_eq!(there, ["x.7z"]);
}

#[test]
fn names_change_and_nothing_else() {
    let sb = Sandbox::new("seven-rename");
    let path = sb.0.join("x.7z");
    write_mixed(&path);
    let before = fs::read(&path).unwrap();
    let was = held(&before, "");

    // A folder goes with what is in it, and two files of a folder swap their names.
    let asked = renames(&[
        ("docs/a.txt", "docs/aside"),
        ("docs/empty.txt", "docs/a.txt"),
        ("docs/aside", "docs/empty.txt"),
        ("docs/deep", "docs/tief"),
        ("docs", "Документы"),
        ("big.bin", "BIG.bin"),
    ]);
    let summary = change(&path, &asked).unwrap();
    assert!(!summary.cancelled && summary.deleted == 0 && summary.files == 0);
    assert_eq!(summary.stamp, Some(ArchiveStamp::of(&path).unwrap()));
    let after = fs::read(&path).unwrap();
    assert_eq!(packed(&after), packed(&before), "nothing is packed again");
    let expected = [
        ("docs/", "Документы/"),
        ("docs/a.txt", "Документы/empty.txt"),
        ("docs/empty.txt", "Документы/a.txt"),
        ("docs/deep/b.txt", "Документы/tief/b.txt"),
        ("big.bin", "BIG.bin"),
    ]
    .map(|(from, to)| (to.to_owned(), was[from].clone()))
    .into();
    assert_eq!(held(&after, ""), expected);
    assert_alone(&sb.0);

    let undo = summary.undo.unwrap();
    change(&path, &undo).unwrap();
    assert_eq!(held(&fs::read(&path).unwrap(), ""), was);

    // Nothing to do leaves the file alone.
    let stamp = ArchiveStamp::of(&path).unwrap();
    let summary = change(&path, &renames(&[("docs", "docs")])).unwrap();
    assert_eq!((summary.stamp, summary.undo), (Some(stamp), Some(vec![])));
}

#[test]
fn what_is_no_rename_is_refused() {
    let sb = Sandbox::new("seven-refused");
    let path = sb.0.join("x.7z");
    write_mixed(&path);
    let before = fs::read(&path).unwrap();
    let tree = tree_of(&path);
    assert_eq!(tree.changeable(), Err(Unchangeable::NamesOnly));
    assert_eq!(Unchangeable::by_name("x.7z"), Some(Unchangeable::NamesOnly));

    let moved = |to: &str, clash| ZipChange::Move {
        from: "docs/a.txt".to_owned(),
        to: to.to_owned(),
        clash,
    };
    let to = |path: &str| path.to_owned();
    for refused in [
        ZipChange::Delete { path: to("docs") },
        ZipChange::NewFolder { path: to("new") },
        ZipChange::Add {
            from: path.clone(),
            to: to("new.7z"),
            clash: Clash::Fail,
        },
        moved("a.txt", Clash::Fail),
        moved("docs/empty.txt", Clash::Replace),
    ] {
        // The rename before it isn't done either.
        let mut changes = renames(&[("big.bin", "c.bin")]);
        changes.push(refused.clone());
        let error = change(&path, &changes).unwrap_err();
        let reason = matches!(
            error,
            ArchiveError::Unchangeable {
                reason: Unchangeable::NamesOnly
            }
        );
        assert!(reason, "{refused:?}: {error:?}");
    }
    let taken = change(&path, &[moved("docs/empty.txt", Clash::Fail)]).unwrap_err();
    assert!(
        matches!(taken, ArchiveError::ItemExists { .. }),
        "{taken:?}"
    );
    let bad = change(&path, &[moved("docs/a?b", Clash::Fail)]).unwrap_err();
    assert!(matches!(bad, ArchiveError::BadName { .. }), "{bad:?}");
    let gone = change(&path, &renames(&[("nothing", "x")])).unwrap_err();
    assert!(matches!(gone, ArchiveError::NotThere { .. }), "{gone:?}");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_alone(&sb.0);

    // What follows the archive would be lost.
    let more = [&before[..], b"signature"].concat();
    fs::write(&path, &more).unwrap();
    let error = change(&path, &renames(&[("docs", "d")])).unwrap_err();
    let unknown = matches!(
        error,
        ArchiveError::Unchangeable {
            reason: Unchangeable::Unknown
        }
    );
    assert!(unknown, "{error:?}");
    assert_eq!(fs::read(&path).unwrap(), more);
}

#[test]
fn a_cancel_a_full_drive_or_another_change_leaves_it_alone() {
    let sb = Sandbox::new("seven-stop");
    let path = sb.0.join("x.7z");
    write_mixed(&path);
    let before = fs::read(&path).unwrap();
    let asked = renames(&[("docs", "d")]);
    let same = |what: &str| {
        assert_eq!(fs::read(&path).unwrap(), before, "{what}");
        assert_alone(&sb.0);
    };
    for stop_at in [0, 1] {
        let cancel = AtomicBool::new(stop_at == 0);
        let progress = |p: ExtractProgress| {
            if p.done >= stop_at {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let summary = change_with(&path, &asked, &cancel, &progress).unwrap();
        assert!(summary.cancelled && summary.stamp.is_none());
        same("cancelled");
    }
    for room in [0, 1000, 300_100] {
        ROOM_LEFT.set(Some(room));
        let error = change(&path, &asked).unwrap_err();
        ROOM_LEFT.set(None);
        let ArchiveError::Write { source, .. } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(source.raw_os_error(), disk_full().raw_os_error(), "{room}");
        same("no room");
    }

    let listed = ArchiveStamp::of(&path).unwrap();
    let longer = [&before[..], b"!"].concat();
    fs::write(&path, &longer).unwrap();
    let cancel = AtomicBool::new(false);
    let options = ChangeOptions {
        cancel: &cancel,
        progress: &|_| {},
        decode_legacy: &fake_big5,
        local_time: &dates::east_of_utc,
        password: None,
    };
    let error = rename_in_seven_zip(&path, listed, &asked, &options).unwrap_err();
    assert!(matches!(error, ArchiveError::Changed { .. }), "{error:?}");
    assert_eq!(fs::read(&path).unwrap(), longer);
}

/// Writes `bytes` with its first entry called `name`, in memory.
fn renamed(bytes: &[u8], password: Option<&str>, name: &str) -> Result<Vec<u8>, ArchiveError> {
    let mut source = Cursor::new(bytes);
    let old = SevenOriginal::read(&mut source, bytes.len() as u64, password)?;
    let fates = [Fate::Rename(name.to_owned())];
    let (out, order) = old
        .write(&fates, &mut source, Cursor::new(Vec::new()))
        .unwrap();
    let mut out = out.into_inner();
    old.check(&fates, &order, &mut Cursor::new(&out)).unwrap();
    // The check tells another name.
    let other = [Fate::Rename("other".to_owned())];
    let error = old.check(&other, &order, &mut Cursor::new(&out));
    assert!(matches!(error, Err(ArchiveError::CheckFailed)));
    out.shrink_to_fit();
    Ok(out)
}

/// Names that were encrypted are so afterwards, with the same password, which is needed.
#[test]
fn hidden_names_stay_hidden() {
    let bytes = fs::read(fixture("aes.7z")).unwrap();
    let error = renamed(&bytes, None, "new.txt").unwrap_err();
    assert!(matches!(error, ArchiveError::Encrypted), "{error:?}");
    let error = renamed(&bytes, Some("wrong"), "new.txt").unwrap_err();
    assert!(matches!(error, ArchiveError::WrongPassword), "{error:?}");

    let new = renamed(&bytes, Some("secret"), "new.txt").unwrap();
    assert!(Archive::read(&mut Cursor::new(&new), &Password::empty()).is_err());
    let held = held(&new, "secret");
    assert_eq!(held.len(), 1);
    assert_eq!(held["new.txt"].0, body());
}

/// With only the files encrypted no password is needed, and the names stay open to all.
#[test]
fn open_names_need_no_password() {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    let aes = AesEncoderOptions::new(Password::from("secret"));
    writer.set_content_methods(vec![aes.into(), EncoderMethod::LZMA2.into()]);
    writer.set_encrypt_header(false);
    let entry = ArchiveEntry::new_file("a.txt");
    writer.push_archive_entry(entry, Some(&*body())).unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    for password in [None, Some("wrong")] {
        let new = renamed(&bytes, password, "new.txt").unwrap();
        assert!(Archive::read(&mut Cursor::new(&new), &Password::empty()).is_ok());
        assert_eq!(held(&new, "secret")["new.txt"].0, body());
    }
}

/// The names the listing makes up for what has the same one are no entries of their own: what is
/// renamed is the one asked for.
#[test]
fn of_two_of_a_name_the_one_asked_for_is_renamed() {
    let sb = Sandbox::new("seven-twins");
    let path = sb.0.join("x.7z");
    let mut writer = ArchiveWriter::create(&path).unwrap();
    for text in ["one", "two"] {
        let entry = ArchiveEntry::new_file("a.txt");
        writer
            .push_archive_entry(entry, Some(text.as_bytes()))
            .unwrap();
    }
    writer.finish().unwrap();
    let tree = tree_of(&path);
    let listed = paths(&tree);
    assert_eq!(listed.len(), 2, "{listed:?}");
    let made_up = listed.iter().find(|name| *name != "a.txt").unwrap();
    change(&path, &renames(&[(made_up, "b.txt")])).unwrap();
    let held = held(&fs::read(&path).unwrap(), "");
    assert_eq!(held.len(), 2);
    assert_eq!(held["a.txt"].0, b"one");
    assert_eq!(held["b.txt"].0, b"two");
}

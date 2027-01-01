// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Work already on disk survives copies, new projects, deletes and people saving at once.

#![expect(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use arke_project::{
    Actor, AnswerValue, DATA_DIR, Error, ImportInto, ItemIntegrity, Pick, ProjectPolicies, Role,
    StepPatch, add_file, adopt_dropped_lists, copy_item, create_checklist, create_file,
    create_library, create_project, docs_dir, import_items, late_history, load_checklist,
    load_history, load_project, load_signoffs, move_item, name_stem, note_deleted, rename_item,
    request_role, restore_deleted, save_answers, save_project_tag, save_setup, scan_integrity,
    set_file_tags, set_sign_mark, stamp_new_files, write_late_history,
};

struct Held {
    dir: tempfile::TempDir,
    root: PathBuf,
    docs: PathBuf,
    list: PathBuf,
    me: Actor,
}

fn held() -> Held {
    let dir = tempfile::tempdir().unwrap();
    let me = Actor {
        account: "OFFICE\\maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    };
    let root = create_project(dir.path(), "Client", &me).unwrap().root;
    save_setup(&root, &me, ProjectPolicies::default()).unwrap();
    let docs = docs_dir(&root);
    Held {
        list: docs.join("Planning").join("Planning.list"),
        dir,
        root,
        docs,
        me,
    }
}

#[test]
fn many_new_files_are_all_recorded_and_known_ones_keep_their_record() {
    let held = held();
    stamp_new_files(&held.root, &held.me);
    let altered = held.docs.join("altered.txt");
    fs::write(&altered, "as it was").unwrap();
    stamp_new_files(&held.root, &held.me);
    fs::write(&altered, "changed outside Slide").unwrap();

    // More than are written at once, from two people at the same time.
    let folder = held.docs.join("Received");
    fs::create_dir(&folder).unwrap();
    for ix in 0..450 {
        fs::write(folder.join(format!("{ix:03}.txt")), format!("file {ix}")).unwrap();
    }
    let other = Actor {
        account: "OFFICE\\nikos".into(),
        name: "Nikos".into(),
        initials: "NI".into(),
    };
    thread::scope(|scope| {
        for who in [&held.me, &other] {
            scope.spawn(|| stamp_new_files(&held.root, who));
        }
    });

    let marks = scan_integrity(&held.root);
    let received = marks.iter().filter(|(key, _)| key.contains("Received/"));
    let clean = received.filter(|(_, mark)| matches!(mark, ItemIntegrity::Clean));
    assert_eq!(clean.count(), 450);
    let mark = marks.iter().find(|(key, _)| key.ends_with("altered.txt"));
    assert!(
        matches!(mark, Some((_, ItemIntegrity::Altered { .. }))),
        "recording new files does not clear a changed one: {mark:?}"
    );
}

/// Comments on the first step, and completes it when asked.
fn comment(list: &Path, text: &str, complete: bool, me: &Actor) -> Result<(), Error> {
    let step = load_checklist(list)?.groups[0].steps[0].clone();
    let patch = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value: complete.then(|| AnswerValue::Choice("yes".into())),
        comment: text.into(),
        complete,
    };
    save_answers(list, &[patch], me).map(|_| ())
}

fn first_answer(list: &Path) -> arke_project::Answer {
    load_checklist(list).unwrap().groups[0].steps[0]
        .answer
        .clone()
}

fn altered(held: &Held, path: &Path) -> bool {
    let key = path
        .strip_prefix(&held.root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    matches!(
        scan_integrity(&held.root).get(&key),
        Some(ItemIntegrity::Altered { .. } | ItemIntegrity::AlteredAfterSignOff { .. })
    )
}

#[test]
fn a_copy_made_outside_slide_gets_the_new_id_and_the_original_keeps_its_answers() {
    // Both sort before the original: Windows' own copy name, and the same name in another folder.
    for copy in [
        "Planning/Planning - Copy.list",
        "Completion/Planning.list",
        "Zeta.list",
    ] {
        let held = held();
        comment(&held.list, "Checked", true, &held.me).unwrap();
        let before = load_checklist(&held.list).unwrap();
        let copy = held.docs.join(copy);
        fs::copy(&held.list, &copy).unwrap();
        adopt_dropped_lists(&held.root).unwrap();
        assert_eq!(load_checklist(&held.list).unwrap(), before);
        assert_ne!(load_checklist(&copy).unwrap().id, before.id);
        assert!(!first_answer(&copy).complete, "the copy starts unmarked");
    }
}

#[test]
fn a_new_project_never_replaces_one_that_is_there() {
    let held = held();
    comment(&held.list, "Keep", false, &held.me).unwrap();
    let state = load_project(&held.root).unwrap().state;
    let again = create_project(held.dir.path(), "Client", &held.me);
    assert!(matches!(again, Err(Error::ProjectExists(_))));
    assert_eq!(first_answer(&held.list).comment, "Keep");
    assert_eq!(load_project(&held.root).unwrap().state, state);

    // The entry file was renamed: the folder still holds a project.
    fs::rename(
        held.root.join("Client.slide"),
        held.root.join("Other.slide"),
    )
    .unwrap();
    let again = create_project(held.dir.path(), "Client", &held.me);
    assert!(matches!(again, Err(Error::ProjectExists(_))));

    // A plain folder of that name can still become a project.
    fs::create_dir(held.dir.path().join("Plain")).unwrap();
    create_project(held.dir.path(), "Plain", &held.me).unwrap();
}

#[test]
fn a_folder_is_not_copied_into_itself() {
    let held = held();
    let folder = held.docs.join("Planning");
    let inner = folder.join("Inner");
    fs::create_dir(&inner).unwrap();
    for dest in [&folder, &inner] {
        assert!(copy_item(&held.root, &folder, dest, &held.me).is_err());
    }
    assert!(!folder.join("Planning").exists());
    assert!(!inner.join("Planning").exists());
    let beside = copy_item(&held.root, &folder, &held.docs, &held.me).unwrap();
    assert!(beside.join("Planning.list").is_file());
}

#[test]
fn sign_offs_made_at_once_are_all_kept() {
    let held = held();
    let files: Vec<PathBuf> = (0..12)
        .map(|n| held.docs.join(format!("file {n}.txt")))
        .collect();
    for file in &files {
        fs::write(file, b"x").unwrap();
    }
    thread::scope(|scope| {
        for file in &files {
            let held = &held;
            scope.spawn(move || {
                set_sign_mark(&held.root, file, &held.me, "preparer", true).unwrap();
            });
        }
    });
    assert_eq!(load_signoffs(&held.root).len(), files.len());
}

#[test]
fn a_damaged_sign_off_file_is_reported_and_left_as_it_is() {
    let held = held();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    let stored = held.root.join(DATA_DIR).join("signoff.json");
    let mut bytes = fs::read(&stored).unwrap();
    bytes.truncate(bytes.len() - 3);
    fs::write(&stored, &bytes).unwrap();
    let file = held.docs.join("file.txt");
    fs::write(&file, b"x").unwrap();
    assert!(set_sign_mark(&held.root, &file, &held.me, "preparer", true).is_err());
    // Nobody can tell whether it is signed: under another name it would come loose from that.
    assert!(rename_item(&held.root, &file, "renamed", &held.me).is_err());
    assert!(file.exists());
    create_checklist(&held.root, &held.docs, "More", &held.me).unwrap();
    assert_eq!(fs::read(&stored).unwrap(), bytes);
}

#[test]
fn answers_survive_steps_added_from_the_library_at_the_same_time() {
    let held = held();
    let source = held.dir.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::copy(&held.list, source.join("source.list")).unwrap();
    let pick = Pick::all(&arke_project::read_library(&source).unwrap());
    thread::scope(|scope| {
        let added = scope.spawn(|| {
            for _ in 0..20 {
                let into = ImportInto::Checklist(&held.list);
                import_items(&held.root, &source, &pick, into, &held.me).unwrap();
            }
        });
        for n in 0..20 {
            let text = format!("note {n}");
            comment(&held.list, &text, false, &held.me).unwrap();
            assert_eq!(first_answer(&held.list).comment, text);
        }
        added.join().unwrap();
    });
    assert_eq!(load_checklist(&held.list).unwrap().groups.len(), 21);
}

#[test]
fn tags_survive_renames_at_the_same_time() {
    let held = held();
    let mut file = held.docs.join("file.txt");
    fs::write(&file, b"x").unwrap();
    let state = save_project_tag(&held.root, &held.me, None, "First", "", 1).unwrap();
    set_file_tags(&held.root, &file, &[state.tags[0].id], None, &held.me).unwrap();
    thread::scope(|scope| {
        let renames = scope.spawn(|| {
            for n in 0..20 {
                file = rename_item(&held.root, &file, &format!("file {n}"), &held.me).unwrap();
            }
        });
        for n in 0..20 {
            save_project_tag(&held.root, &held.me, None, &format!("Tag {n}"), "", 1).unwrap();
        }
        renames.join().unwrap();
    });
    let state = load_project(&held.root).unwrap().state;
    assert_eq!(state.tags.len(), 21);
    assert!(state.file_tags.contains_key(".slide-docs/file 19.txt"));
}

#[test]
fn checklists_saved_at_once_are_not_reported_as_altered() {
    let held = held();
    let lists: Vec<PathBuf> = (0..6)
        .map(|n| create_checklist(&held.root, &held.docs, &format!("List {n}"), &held.me).unwrap())
        .collect();
    thread::scope(|scope| {
        for list in &lists {
            let me = &held.me;
            scope.spawn(move || {
                for n in 0..8 {
                    comment(list, &format!("note {n}"), false, me).unwrap();
                }
            });
        }
    });
    for list in &lists {
        assert!(!altered(&held, list), "{}", list.display());
    }
}

#[test]
fn undoing_a_delete_brings_back_sign_offs_and_tags() {
    let held = held();
    let folder = held.docs.join("Planning");
    let state = save_project_tag(&held.root, &held.me, None, "First", "", 1).unwrap();
    set_file_tags(&held.root, &held.list, &[state.tags[0].id], None, &held.me).unwrap();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    let (signed, tagged) = (
        load_signoffs(&held.root),
        load_project(&held.root).unwrap().state.file_tags,
    );
    let away = held.dir.path().join("bin");
    fs::rename(&folder, &away).unwrap();
    let marks = note_deleted(&held.root, &folder, &held.me).unwrap();
    assert!(load_signoffs(&held.root).is_empty());

    fs::rename(&away, &folder).unwrap();
    // The project may notice the file before the undo has put its marks back.
    stamp_new_files(&held.root, &held.me);
    restore_deleted(&held.root, &marks, &held.me).unwrap();
    assert_eq!(load_signoffs(&held.root), signed);
    assert_eq!(load_project(&held.root).unwrap().state.file_tags, tagged);
    assert!(!altered(&held, &held.list));
}

#[test]
fn a_save_leaves_a_neighbour_named_tmp_alone() {
    let held = held();
    let mine = held.list.with_extension("tmp");
    fs::write(&mine, b"mine").unwrap();
    comment(&held.list, "Saved", false, &held.me).unwrap();
    assert_eq!(fs::read(&mine).unwrap(), b"mine");
    let left: Vec<_> = fs::read_dir(held.docs.join("Planning"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "nothing left behind: {left:?}");
}

#[test]
fn a_report_keeps_both_parts_of_its_extension() {
    let held = held();
    let (root, docs, me) = (&held.root, &held.docs, &held.me);
    let make = || create_file(root, docs, "Memo.report.docx", b"x", me).unwrap();
    let (first, second) = (make(), make());
    assert_eq!(fs::read(&first).unwrap(), b"x");
    assert_eq!(first, docs.join("Memo.report.docx"));
    assert_eq!(name_stem(&first), "Memo");
    let name = second.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("Memo") && name.ends_with(".report.docx"));
    let copy = arke_project::copy_item(root, &first, docs, me).unwrap();
    assert!(copy.to_string_lossy().ends_with(".report.docx"), "{copy:?}");
    let mut path = first;
    for (typed, wanted) in [
        ("Opinion", "Opinion.report.docx"),
        ("Letter.docx", "Letter.report.docx"),
        ("Final.Report.docx", "Final.report.docx"),
        ("v1.2", "v1.2.report.docx"),
    ] {
        path = rename_item(root, &path, typed, me).unwrap();
        assert_eq!(path, docs.join(wanted));
        assert!(path.exists());
    }
    // It is one of the project's files, with a record of its own.
    let marks = scan_integrity(root);
    let mark = marks.iter().find(|(key, _)| key.contains("v1.2")).unwrap();
    assert_eq!(*mark.1, ItemIntegrity::Clean);
}

/// Each of these does something of the same name as the other, at the same moment.
fn both<T: Send>(work: impl Fn(usize) -> T + Sync) -> [T; 2] {
    let begin = std::sync::Barrier::new(2);
    thread::scope(|scope| {
        let one = |nr| {
            let (begin, work) = (&begin, &work);
            scope.spawn(move || {
                begin.wait();
                work(nr)
            })
        };
        [one(0), one(1)].map(|one| one.join().unwrap())
    })
}

#[test]
fn what_two_add_by_the_same_name_at_once_is_all_there() {
    let held = held();
    let (root, docs, me) = (&held.root, &held.docs, &held.me);
    for n in 0..15 {
        let sources = [0, 1].map(|nr| {
            let from = held.dir.path().join(format!("from {nr}"));
            fs::create_dir_all(from.join("Folder")).unwrap();
            fs::write(from.join("Folder").join("in it.txt"), format!("{nr}")).unwrap();
            fs::write(from.join("Bank.txt"), format!("{nr}")).unwrap();
            from
        });
        let into = docs.join(format!("{n}"));
        fs::create_dir(&into).unwrap();
        let added = both(|nr| add_file(root, &into, &sources[nr].join("Bank.txt"), me).unwrap());
        let made = both(|nr| create_file(root, &into, "Memo.txt", &[48 + nr as u8], me).unwrap());
        let copied = both(|nr| copy_item(root, &sources[nr].join("Folder"), &into, me).unwrap());
        let copied = copied.map(|path| path.join("in it.txt"));
        for two in [added, made, copied] {
            for (nr, path) in two.iter().enumerate() {
                let text = fs::read_to_string(path).unwrap();
                assert_eq!(text, nr.to_string(), "{}", path.display());
            }
        }
        let lists = both(|_| create_checklist(root, &into, "New", me).unwrap());
        assert_ne!(lists[0], lists[1]);
        for list in &lists {
            let title = load_checklist(list).unwrap().title;
            assert_eq!(title, name_stem(list));
        }
    }
}

#[test]
fn what_two_move_to_the_same_place_at_once_is_all_there() {
    let held = held();
    let (root, docs, me) = (&held.root, &held.docs, &held.me);
    let to = docs.join("To");
    fs::create_dir(&to).unwrap();
    for n in 0..15 {
        let sources = [0, 1].map(|nr| {
            let from = docs.join(format!("From {nr}"));
            fs::create_dir_all(&from).unwrap();
            let from = from.join(format!("{n}.txt"));
            fs::write(&from, format!("{nr}")).unwrap();
            from
        });
        let moved = both(|nr| move_item(root, &sources[nr], &to, me));
        assert_eq!(moved.iter().filter(|moved| moved.is_ok()).count(), 1);
        for (from, moved) in sources.iter().zip(&moved) {
            assert_eq!(from.exists(), moved.is_err(), "the other one stays");
        }
    }
}

#[test]
fn a_project_that_is_away_is_not_begun_anew_in_its_old_place() {
    let held = held();
    let away = held.dir.path().join("Moved");
    fs::rename(&held.root, &away).unwrap();
    let (root, me) = (&held.root, &held.me);
    assert!(save_setup(root, me, ProjectPolicies::default()).is_err());
    assert!(request_role(root, me, Role::Author).is_err());
    assert!(create_checklist(root, &held.docs, "New", me).is_err());
    assert!(comment(&held.list, "Late", false, me).is_err());
    assert!(arke_project::mark_list_open(&held.list, me).is_err());
    stamp_new_files(root, me);
    assert!(!root.exists());
    fs::rename(&away, root).unwrap();
    comment(&held.list, "Back", false, me).unwrap();
}

#[test]
fn two_who_make_the_same_project_at_once_do_not_get_one_together() {
    let held = held();
    for n in 0..10 {
        let name = format!("New {n}");
        let made = both(|_| create_project(held.dir.path(), &name, &held.me).map(|_| ()));
        assert_eq!(
            made.iter().filter(|made| made.is_ok()).count(),
            1,
            "{made:?}"
        );
        let library = both(|_| create_library(&held.dir.path().join("Libraries"), &name, &held.me));
        assert_eq!(library.iter().filter(|made| made.is_ok()).count(), 1);
    }
}

/// As another program that lets nobody else at a file.
#[cfg(windows)]
fn hold(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt as _;
    let mut held = fs::OpenOptions::new();
    held.read(true).share_mode(0).open(path).unwrap()
}

#[cfg(windows)]
#[test]
fn what_is_saved_while_the_checks_are_held_is_not_altered_later() {
    let held = held();
    assert!(!altered(&held, &held.list));
    let checks = held.root.join(DATA_DIR).join("checksums.json");
    let other = hold(&checks);
    comment(&held.list, "Saved", false, &held.me).unwrap();
    drop(other);
    assert!(!altered(&held, &held.list));
    // What others do to it after that still shows.
    let other = hold(&checks);
    comment(&held.list, "Once more", false, &held.me).unwrap();
    let text = fs::read_to_string(&held.list).unwrap();
    fs::write(&held.list, text.replace("Once more", "Another")).unwrap();
    drop(other);
    assert!(altered(&held, &held.list));
}

#[cfg(windows)]
#[test]
fn a_file_that_is_held_for_a_moment_is_waited_for() {
    let held = held();
    for path in [
        held.list.clone(),
        held.root.join(DATA_DIR).join("project.json"),
    ] {
        let other = hold(&path);
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(std::time::Duration::from_millis(120));
                drop(other);
            });
            comment(&held.list, "Saved", false, &held.me).unwrap();
        });
    }
}

#[cfg(windows)]
#[test]
fn a_move_that_fails_signs_nothing_at_the_new_place() {
    let held = held();
    let (root, me) = (&held.root, &held.me);
    let signed = create_checklist(root, &held.docs, "Signed", me).unwrap();
    set_sign_mark(root, &signed, me, "preparer", true).unwrap();
    let before = load_signoffs(root);
    let to = held.docs.join("To");
    fs::create_dir(&to).unwrap();
    let other = hold(&signed);
    assert!(move_item(root, &signed, &to, me).is_err());
    drop(other);
    assert!(signed.exists());
    assert_eq!(load_signoffs(root), before);
    // Without Slide, so nothing is forgotten about that place first.
    fs::copy(&held.list, to.join("Signed.list")).unwrap();
    assert!(!arke_project::list_is_locked(root, &to.join("Signed.list")));
    move_item(root, &signed, &held.docs.join("Planning"), me).unwrap();
    assert_eq!(load_signoffs(root).len(), before.len());
}

#[test]
fn what_the_history_could_not_take_at_once_is_in_it_later_at_its_own_time() {
    let held = held();
    let waiting = || {
        let all = late_history().into_iter();
        let own = all.filter(|(root, _)| *root == held.root);
        own.map(|(_, events)| events.len()).sum::<usize>()
    };
    // A file is where the folder should be: no entry can be written.
    let (history, away) = (
        held.root.join(DATA_DIR).join("history"),
        held.root.join(DATA_DIR).join("history-away"),
    );
    fs::rename(&history, &away).unwrap();
    fs::write(&history, "").unwrap();
    comment(&held.list, "First", false, &held.me).unwrap();
    comment(&held.list, "Second", false, &held.me).unwrap();
    assert_eq!(first_answer(&held.list).comment, "Second");
    assert_eq!(waiting(), 2);
    assert_eq!(write_late_history(&held.root), 2);

    fs::remove_file(&history).unwrap();
    fs::rename(&away, &history).unwrap();
    let was = load_history(&held.root).unwrap().len();
    let done = unix_now();
    while unix_now() == done {
        thread::sleep(std::time::Duration::from_millis(20));
    }
    // Written after this one, though done before it.
    fs::write(held.docs.join("letter.txt"), "text").unwrap();
    rename_item(
        &held.root,
        &held.docs.join("letter.txt"),
        "note.txt",
        &held.me,
    )
    .unwrap();

    assert_eq!(waiting(), 0);
    let events = load_history(&held.root).unwrap();
    let last: Vec<&str> = events[was..]
        .iter()
        .map(|one| one.action.as_str())
        .collect();
    assert_eq!(last, ["save_answers", "save_answers", "found", "rename"]);
    assert!(events[was].at <= done && done < events[was + 3].at);
}

fn unix_now() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_secs()
}

/// Gives a file or a folder the time of two days ago, as made and as written last.
#[cfg(windows)]
fn age(path: &Path) {
    use std::os::windows::fs::{FileTimesExt as _, OpenOptionsExt as _};
    let old = std::time::SystemTime::now() - std::time::Duration::from_hours(48);
    // A folder opens only as for a backup.
    let mut open = fs::OpenOptions::new();
    let file = open.write(true).custom_flags(0x0200_0000).open(path);
    let times = fs::FileTimes::new().set_modified(old).set_created(old);
    file.unwrap().set_times(times).unwrap();
}

#[cfg(windows)]
#[test]
fn what_saves_left_behind_goes_after_a_day_and_nothing_else_does() {
    let held = held();
    let data = held.root.join(DATA_DIR);
    let id = |last: char| format!("0123abcd-4567-89ab-8cde-0123456789a{last}");
    let inner = held.docs.join("Planning");
    let other = held.docs.join("Other client");
    fs::create_dir_all(other.join(DATA_DIR)).unwrap();
    let update = data.join("update-x1y2z3");
    let mixed = data.join("update-mixed");
    fs::create_dir(&update).unwrap();
    fs::create_dir(&mixed).unwrap();
    let old = [
        inner.join(format!(".{}.tmp", id('1'))),
        held.root.join(format!(".{}.tmp", id('2'))),
        data.join(format!(".{}.tmp", id('3'))),
        data.join("history").join(format!(".{}.tmp", id('4'))),
        update.join("0"),
    ];
    let stays = [
        inner.join("~$letter.tmp"),
        inner.join(".letter.tmp"),
        inner.join(format!("{}.tmp", id('5'))),
        inner.join(format!(".{}.txt", id('6'))),
        other.join(format!(".{}.tmp", id('7'))),
        mixed.join("letter.txt"),
    ];
    for path in old.iter().chain(&stays) {
        fs::write(path, "text").unwrap();
        age(path);
    }
    let new = inner.join(format!(".{}.tmp", id('8')));
    fs::write(&new, "a save that goes on").unwrap();
    age(&mixed);
    // An update that goes on now has files of any age.
    let clear = |who: &Actor| arke_project::clear_leftovers(&held.root, who);
    assert_eq!(clear(&held.me).unwrap(), 4);
    assert!(update.join("0").exists());
    age(&update);
    assert_eq!(clear(&held.me).unwrap(), 1);
    assert!(!update.exists() && !old.iter().any(|path| path.exists()));
    assert!(stays.iter().all(|path| path.exists()) && new.exists());

    // Who may not write here deletes nothing either.
    age(&new);
    let guest = Actor {
        account: "OFFICE\\guest".into(),
        ..held.me.clone()
    };
    assert!(clear(&guest).is_err() && new.exists());
}

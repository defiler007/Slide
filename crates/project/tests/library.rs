// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Libraries: how they are made, versioned, renamed and copied.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerValue, ChangeKind, Checklist, Error, LibraryInfo, MarkFile, MarkRefused,
    Published, RuleWhen, StepPatch, StepRule, Version, add_file, check_password, create_checklist,
    create_folder, create_library, docs_dir, duplicate_library, item_version, join_library,
    libraries, library_changes, load_checklist, load_project, move_item, publish_library,
    rename_item, rename_library, save_answers, save_library_info, set_password, set_step_rules,
    set_up_library, update_step,
};

/// The version `number`.0.0.0.
const fn v(number: u32) -> Version {
    Version::new([number, 0, 0, 0])
}

/// Publishes `root` as the next whole version.
fn publish_next(root: &Path, note: &str, mark: MarkFile<'_>) -> Result<Published, Error> {
    let last = load_project(root)?.state.library.unwrap().version;
    let next = (1..99).map(v).find(|next| *next > last).unwrap();
    publish_library(root, next, note, &me(), mark)
}

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

struct Held {
    dir: tempfile::TempDir,
    root: PathBuf,
    docs: PathBuf,
    list: PathBuf,
}

/// A library with a folder, a checklist in it and a file beside it.
fn held() -> Held {
    let dir = tempfile::tempdir().unwrap();
    let root = create_library(dir.path(), "Audit", &me()).unwrap();
    let docs = docs_dir(&root);
    let folder = create_folder(&root, &docs, "Cash", &me()).unwrap();
    let list = create_checklist(&root, &folder, "Bank", &me()).unwrap();
    let from = dir.path().join("Letter.txt");
    fs::write(&from, "Dear bank").unwrap();
    add_file(&root, &docs, &from, &me()).unwrap();
    Held {
        dir,
        root,
        docs,
        list,
    }
}

fn publish(root: &Path) -> Published {
    publish_next(root, "", &|_, _| Ok(None)).unwrap()
}

fn changes(root: &Path) -> Vec<(String, ChangeKind)> {
    let found = library_changes(root).unwrap();
    found.into_iter().map(|c| (c.path, c.change)).collect()
}

fn version(path: &Path) -> Option<Version> {
    item_version(path).map(|is| is.version)
}

fn first_step(list: &Checklist) -> arke_project::Step {
    list.groups[0].steps[0].clone()
}

fn reword(path: &Path, text: &str) {
    let step = first_step(&load_checklist(path).unwrap());
    update_step(path, &step.id, &step.code, text, step.answer_type, &me()).unwrap();
}

#[test]
fn only_what_changed_gets_the_next_version() {
    let held = held();
    let letter = held.docs.join("Letter.txt");
    assert_eq!(changes(&held.root).len(), 3);
    assert_eq!(version(&held.list), None);
    assert_eq!(publish(&held.root).version, v(1));
    assert_eq!(changes(&held.root), []);
    let again = publish_next(&held.root, "", &|_, _| Ok(None));
    assert!(matches!(again, Err(Error::NothingToPublish)));

    arke_project::add_step(&held.list, None, &me()).unwrap();
    reword(&held.list, "Is there a confirmation?");
    assert_eq!(
        changes(&held.root),
        [("Cash/Bank.list".to_owned(), ChangeKind::Changed)]
    );
    assert_eq!(publish(&held.root).version, v(2));
    assert_eq!(
        (version(&held.list), version(&letter)),
        (Some(v(2)), Some(v(1)))
    );

    // A step has a version of its own.
    reword(&held.list, "Is there a bank confirmation?");
    publish(&held.root);
    let list = load_checklist(&held.list).unwrap();
    let mark = list.library.clone().unwrap();
    let steps: Vec<Version> = list.groups[0]
        .steps
        .iter()
        .map(|step| mark.parts[&step.id].version)
        .collect();
    assert_eq!((mark.version, steps), (v(3), vec![v(3), v(2)]));
    assert_eq!(mark.id, list.id);

    fs::remove_file(&letter).unwrap();
    assert_eq!(
        changes(&held.root),
        [("Letter.txt".to_owned(), ChangeKind::Removed)]
    );
    publish(&held.root);
    let info = load_project(&held.root).unwrap().state.library.unwrap();
    let counts: Vec<_> = info
        .releases
        .iter()
        .map(|release| {
            (
                release.version,
                release.added,
                release.changed,
                release.removed,
            )
        })
        .collect();
    assert_eq!(
        counts,
        [
            (v(1), 3, 0, 0),
            (v(2), 0, 1, 0),
            (v(3), 0, 1, 0),
            (v(4), 0, 0, 1)
        ]
    );
}

#[test]
fn an_item_keeps_its_id_when_it_is_moved_or_renamed() {
    let held = held();
    let letter = held.docs.join("Letter.txt");
    publish(&held.root);
    let id = item_version(&letter).unwrap().id;
    let list_id = item_version(&held.list).unwrap().id;
    let renamed = rename_item(&held.root, &letter, "Request.txt", &me()).unwrap();
    let folder = rename_item(&held.root, &held.docs.join("Cash"), "Bank", &me()).unwrap();
    let moved = move_item(&held.root, &renamed, &folder, &me()).unwrap();
    assert_eq!(item_version(&moved).unwrap().id, id);
    publish(&held.root);
    assert_eq!(item_version(&moved).unwrap().id, id);
    // The checklist only sits in a folder with another name.
    let list = folder.join("Bank.list");
    let now = item_version(&list).unwrap();
    assert_eq!((now.id, now.version), (list_id, v(1)));

    // Moved by another program: known again by what it holds.
    let outside = held.docs.join("Elsewhere.txt");
    fs::rename(&moved, &outside).unwrap();
    publish(&held.root);
    assert_eq!(item_version(&outside).unwrap().id, id);

    // Another file at its place is another item.
    fs::remove_file(&outside).unwrap();
    let from = held.dir.path().join("Elsewhere.txt");
    fs::write(&from, "Something else").unwrap();
    add_file(&held.root, &held.docs, &from, &me()).unwrap();
    publish(&held.root);
    assert_ne!(item_version(&outside).unwrap().id, id);
}

#[test]
fn a_file_with_its_version_written_into_it_is_not_changed_by_that() {
    let held = held();
    let letter = held.docs.join("Letter.txt");
    let from = held.dir.path().join("Signed.txt");
    fs::write(&from, "Signed").unwrap();
    let signed = add_file(&held.root, &held.docs, &from, &me()).unwrap();
    let done = publish_next(&held.root, "First", &|path, is| {
        if path == signed {
            return Err(MarkRefused::Never);
        }
        let text = fs::read_to_string(path).unwrap();
        Ok(Some(format!("{text} v{}", is.version).into_bytes()))
    })
    .unwrap();
    assert_eq!(done.unmarked, std::slice::from_ref(&signed));
    assert_eq!(fs::read_to_string(&letter).unwrap(), "Dear bank v1.0.0.0");
    assert_eq!(
        version(&signed),
        Some(v(1)),
        "the record knows it all the same"
    );
    assert_eq!(changes(&held.root), []);
}

#[test]
fn answers_tried_out_in_a_library_are_never_written() {
    let held = held();
    let before = fs::read(&held.list).unwrap();
    let step = first_step(&load_checklist(&held.list).unwrap());
    let patch = |expected_revision| StepPatch {
        step_id: step.id.clone(),
        expected_revision,
        value: Some(AnswerValue::Text("Yes".into())),
        comment: "Tried".into(),
        complete: true,
    };
    save_answers(&held.list, &[patch(0)], &me()).unwrap();
    assert_eq!(fs::read(&held.list).unwrap(), before);
    assert!(save_answers(&held.list, &[patch(0)], &me()).is_err());
    let mut list = load_checklist(&held.list).unwrap();
    assert_eq!(first_step(&list).answer.value, None);
    arke_project::show_trial(&held.list, &mut list);
    assert!(first_step(&list).answer.complete);
    publish(&held.root);
    assert_eq!(
        first_step(&load_checklist(&held.list).unwrap())
            .answer
            .value,
        None
    );
    assert!(arke_project::forget_trial(&held.root));
    let mut list = load_checklist(&held.list).unwrap();
    arke_project::show_trial(&held.list, &mut list);
    assert!(!first_step(&list).answer.complete);
}

#[test]
fn a_copy_is_a_library_of_its_own() {
    let held = held();
    let other = create_checklist(&held.root, &held.docs, "Other", &me()).unwrap();
    let target = first_step(&load_checklist(&other).unwrap()).id;
    let step = first_step(&load_checklist(&held.list).unwrap()).id;
    let rule = StepRule {
        id: "rule".into(),
        when: RuleWhen::No,
        targets: vec![target],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    set_step_rules(&held.list, &step, &[], vec![rule], &me()).unwrap();
    publish(&held.root);
    let copy = duplicate_library(&held.root, "Audit 2", &me()).unwrap();
    let states = [&held.root, &copy].map(|root| load_project(root).unwrap().state);
    assert_ne!(states[0].id, states[1].id);
    let info = states[1].library.clone().unwrap();
    assert_eq!((info.version, info.releases.len()), (v(0), 0));
    let docs = docs_dir(&copy);
    let list = load_checklist(&docs.join("Cash").join("Bank.list")).unwrap();
    assert_ne!(list.id, load_checklist(&held.list).unwrap().id);
    assert_eq!(list.library, None);
    let copied = first_step(&load_checklist(&docs.join("Other.list")).unwrap()).id;
    assert_eq!(first_step(&list).rules[0].targets, [copied]);
    assert_eq!(publish(&copy).version, v(1));
}

#[test]
fn a_library_is_renamed_with_its_folder_and_keeps_its_id() {
    let held = held();
    let info = LibraryInfo {
        framework: "ISA".into(),
        version: v(9),
        ..LibraryInfo::default()
    };
    publish(&held.root);
    save_library_info(&held.root, info, &me()).unwrap();
    let id = load_project(&held.root).unwrap().state.id;
    let next = rename_library(&held.root, "ISA audit", &me()).unwrap();
    let found = libraries(held.dir.path()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (&found[0].root, found[0].name.as_str()),
        (&next, "ISA audit")
    );
    assert_eq!((found[0].id.as_str(), found[0].lists), (id.as_str(), 1));
    assert_eq!(found[0].info.framework, "ISA");
    assert_eq!(
        found[0].info.version,
        v(1),
        "only publishing gives a version"
    );
    // Only the case of a letter.
    let next = rename_library(&next, "ISA Audit", &me()).unwrap();
    assert_eq!(libraries(held.dir.path()).unwrap()[0].root, next);
    create_library(held.dir.path(), "Tax", &me()).unwrap();
    // Where the file system tells them apart, "tax" is another name.
    let taken = if cfg!(target_os = "linux") {
        "Tax"
    } else {
        "tax"
    };
    assert!(rename_library(&next, taken, &me()).is_err());
}

#[test]
fn a_plain_folder_of_checklists_becomes_a_library() {
    let held = held();
    let plain = held.dir.path().join("Old");
    fs::create_dir_all(plain.join("Cash")).unwrap();
    fs::copy(&held.list, plain.join("Cash").join("Bank.list")).unwrap();
    arke_project::create_project(held.dir.path(), "Client", &me()).unwrap();
    let found = libraries(held.dir.path()).unwrap();
    let names: Vec<_> = found
        .iter()
        .map(|library| (library.name.as_str(), library.is_set_up(), library.lists))
        .collect();
    assert_eq!(names, [("Audit", true, 1), ("Old", false, 1)]);
    set_up_library(&plain, &me()).unwrap();
    assert!(docs_dir(&plain).join("Cash").join("Bank.list").exists());
    assert!(libraries(held.dir.path()).unwrap()[1].is_set_up());
    assert!(set_up_library(&plain, &me()).is_err());
    // A project can still take its checklists from it.
    let client = held.dir.path().join("Client");
    arke_project::import_library(&client, held.dir.path(), "Old", &me()).unwrap();
    assert!(docs_dir(&client).join("Cash").join("Bank.list").exists());
}

#[test]
fn whoever_edits_a_library_may_change_everything_in_it() {
    let held = held();
    let other = Actor {
        account: "eleni".into(),
        name: "Eleni".into(),
        initials: "EL".into(),
    };
    assert!(create_folder(&held.root, &held.docs, "Tax", &other).is_err());
    join_library(&held.root, &other).unwrap();
    join_library(&held.root, &other).unwrap();
    create_folder(&held.root, &held.docs, "Tax", &other).unwrap();
    let state = load_project(&held.root).unwrap().state;
    assert_eq!(state.members.len(), 2);
    assert!(!arke_project::may_archive(&state, &other));
    let project = arke_project::create_project(held.dir.path(), "Client", &me()).unwrap();
    assert!(join_library(&project.root, &other).is_err());
}

#[test]
fn whoever_never_opened_a_library_can_rename_it() {
    let held = held();
    let other = Actor {
        account: "eleni".into(),
        name: "Eleni".into(),
        initials: "EL".into(),
    };
    let next = rename_library(&held.root, "ISA audit", &other).unwrap();
    let state = load_project(&next).unwrap().state;
    assert_eq!((state.name.as_str(), state.members.len()), ("ISA audit", 2));
    let nobody = Actor {
        name: String::new(),
        ..other
    };
    assert!(rename_library(&next, "Audit", &nobody).is_err());
}

#[test]
fn a_folder_of_libraries_that_cannot_be_read_is_not_empty() {
    let held = held();
    let away = libraries(&held.dir.path().join("Away"));
    assert!(matches!(away, Err(Error::LibrariesAway { .. })));
    assert!(libraries(Path::new("")).unwrap().is_empty(), "none is set");
}

fn answered(list: &Path) -> bool {
    let text = fs::read_to_string(list).unwrap();
    text.contains("Tried")
}

#[test]
fn a_step_put_back_in_a_library_comes_without_its_answer() {
    let held = held();
    let step = first_step(&load_checklist(&held.list).unwrap());
    let patch = StepPatch {
        step_id: step.id.clone(),
        expected_revision: 0,
        value: Some(AnswerValue::Text("Yes".into())),
        comment: "Tried".into(),
        complete: true,
    };
    save_answers(&held.list, &[patch], &me()).unwrap();
    let mut shown = load_checklist(&held.list).unwrap();
    arke_project::show_trial(&held.list, &mut shown);
    let deleted = arke_project::DeletedStep {
        group_id: shown.groups[0].id.clone(),
        index: 0,
        step: first_step(&shown),
    };
    arke_project::delete_steps(&held.list, std::slice::from_ref(&step.id), &me()).unwrap();
    arke_project::restore_steps(&held.list, &[deleted], &me()).unwrap();
    assert!(!answered(&held.list));
    reword(&held.list, "Still open to changes");
}

#[test]
fn checklists_of_a_client_leave_their_answers_behind_in_a_library() {
    let held = held();
    let client = arke_project::create_project(held.dir.path(), "Client", &me()).unwrap();
    let docs = docs_dir(&client.root);
    let list = create_checklist(&client.root, &docs, "Done", &me()).unwrap();
    let patch = StepPatch {
        step_id: first_step(&load_checklist(&list).unwrap()).id,
        expected_revision: 0,
        value: Some(AnswerValue::Text("Yes".into())),
        comment: "Tried".into(),
        complete: true,
    };
    save_answers(&list, &[patch], &me()).unwrap();
    assert!(answered(&list));
    // In a folder that becomes a library.
    let plain = held.dir.path().join("Old");
    fs::create_dir(&plain).unwrap();
    fs::copy(&list, plain.join("Done.list")).unwrap();
    set_up_library(&plain, &me()).unwrap();
    let there = docs_dir(&plain).join("Done.list");
    assert!(!answered(&there));
    reword(&there, "Open");
    // And dropped into one with another program.
    let dropped = held.docs.join("Done.list");
    fs::copy(&list, &dropped).unwrap();
    arke_project::adopt_dropped_lists(&held.root).unwrap();
    assert!(!answered(&dropped));
    // Or put in the place of one that is there and was looked into.
    arke_project::stamp_new_files(&held.root, &me());
    arke_project::adopt_dropped_lists(&held.root).unwrap();
    let id = load_checklist(&dropped).unwrap().id;
    let text = fs::read_to_string(&list).unwrap();
    let own = load_checklist(&list).unwrap().id;
    fs::write(&dropped, text.replace(&own, &id)).unwrap();
    assert!(answered(&dropped));
    arke_project::adopt_dropped_lists(&held.root).unwrap();
    assert!(!answered(&dropped));
    // A client's project is no library to take anything from.
    let names = arke_project::list_libraries(held.dir.path()).unwrap();
    assert_eq!(names, ["Audit", "Old"]);
    fs::rename(&client.root, plain.join("Client")).unwrap();
    let stock = arke_project::read_library(&plain).unwrap();
    assert_eq!(stock.lists.len(), 1);
    assert!(arke_project::read_library(&plain.join("Client")).is_err());
}

#[test]
fn a_file_saved_while_it_gets_its_version_keeps_what_was_saved() {
    let held = held();
    let letter = held.docs.join("Letter.txt");
    let mark = |path: &Path, is: &arke_project::ItemVersion| {
        let text = fs::read_to_string(path).unwrap();
        Ok(Some(format!("{text} v{}", is.version).into_bytes()))
    };
    let done = publish_next(&held.root, "", &|path, is| {
        let bytes = mark(path, is);
        fs::write(path, "Saved in Word meanwhile").unwrap();
        bytes
    })
    .unwrap();
    assert_eq!(done.unmarked, std::slice::from_ref(&letter));
    assert_eq!(
        fs::read_to_string(&letter).unwrap(),
        "Saved in Word meanwhile"
    );
    assert_eq!(
        changes(&held.root),
        [("Letter.txt".to_owned(), ChangeKind::Changed)]
    );
    publish_next(&held.root, "", &mark).unwrap();
    assert_eq!(
        fs::read_to_string(&letter).unwrap(),
        "Saved in Word meanwhile v2.0.0.0"
    );
}

#[test]
fn a_file_that_was_in_use_gets_its_version_with_the_next_one() {
    let held = held();
    let letter = held.docs.join("Letter.txt");
    publish_next(&held.root, "", &|_, _| Err(MarkRefused::NotNow)).unwrap();
    assert_eq!(changes(&held.root), [], "no change of its own");
    reword(&held.list, "Another wording");
    let mark = |path: &Path, is: &arke_project::ItemVersion| {
        let text = fs::read_to_string(path).unwrap();
        Ok(Some(format!("{text} v{}", is.version).into_bytes()))
    };
    publish_next(&held.root, "", &mark).unwrap();
    assert_eq!(fs::read_to_string(&letter).unwrap(), "Dear bank v1.0.0.0");
    assert_eq!(
        (version(&letter), version(&held.list)),
        (Some(v(1)), Some(v(2)))
    );
    assert_eq!(changes(&held.root), []);
}

#[test]
fn a_checklist_that_cannot_be_written_stops_publishing_before_it_begins() {
    let held = held();
    let other = create_checklist(&held.root, &held.docs, "Other", &me()).unwrap();
    let set_fixed = |fixed| {
        let mut rights = fs::metadata(&other).unwrap().permissions();
        rights.set_readonly(fixed);
        fs::set_permissions(&other, rights).unwrap();
    };
    set_fixed(true);
    let tried = publish_next(&held.root, "", &|_, _| Ok(None));
    set_fixed(false);
    assert!(tried.is_err());
    assert_eq!(load_checklist(&held.list).unwrap().library, None);
    assert_eq!(publish(&held.root).version, v(1));
}

#[test]
fn an_edit_made_while_publishing_is_a_change_of_the_next_version() {
    let held = held();
    let letter = held.docs.join("Letter.txt");
    let from = held.dir.path().join("Annex.txt");
    fs::write(&from, "Annex").unwrap();
    let annex = add_file(&held.root, &held.docs, &from, &me()).unwrap();
    publish_next(&held.root, "", &|_, _| Err(MarkRefused::NotNow)).unwrap();
    fs::write(&annex, "Another annex").unwrap();
    // Whichever of the two comes first, the letter is edited after the library was gone through.
    publish_next(&held.root, "", &|path, is| {
        fs::write(&letter, "Dear auditor").unwrap();
        let text = fs::read_to_string(path).unwrap();
        Ok(Some(format!("{text} v{}", is.version).into_bytes()))
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&letter).unwrap(), "Dear auditor");
    let changed = ("Letter.txt".to_owned(), ChangeKind::Changed);
    assert!(changes(&held.root).contains(&changed));
}

#[test]
fn a_password_is_kept_as_a_hash_and_changed_only_by_who_knows_it() {
    let held = held();
    assert_eq!(check_password(&held.root, "").unwrap(), None);
    set_password(&held.root, &me(), "", "Ελπίδα 7").unwrap();
    let text = fs::read_to_string(held.root.join(".slide-data").join("project.json")).unwrap();
    assert!(!text.contains("Ελπίδα"));
    assert!(check_password(&held.root, "Ελπίδα 7").unwrap().is_some());
    for wrong in ["", "ελπίδα 7", "Ελπίδα 7 "] {
        let tried = check_password(&held.root, wrong);
        assert!(matches!(tried, Err(Error::WrongPassword)), "{wrong:?}");
        let tried = set_password(&held.root, &me(), wrong, "mine");
        assert!(matches!(tried, Err(Error::WrongPassword)), "{wrong:?}");
    }
    assert!(libraries(held.dir.path()).unwrap()[0].protected);
    // A copy is as well protected, and publishing goes on as before.
    let copy = duplicate_library(&held.root, "Audit 2", &me()).unwrap();
    assert!(check_password(&copy, "").is_err());
    assert_eq!(publish(&held.root).version, v(1));
    set_password(&held.root, &me(), "Ελπίδα 7", "").unwrap();
    assert_eq!(check_password(&held.root, "").unwrap(), None);
}

#[test]
fn only_an_administrator_gives_a_project_a_password() {
    let dir = tempfile::tempdir().unwrap();
    let project = arke_project::create_project(dir.path(), "Client", &me()).unwrap();
    let other = Actor {
        account: "nikos".into(),
        name: "Nikos".into(),
        initials: "NI".into(),
    };
    let tried = set_password(&project.root, &other, "", "mine");
    assert!(matches!(tried, Err(Error::AdminOnly)));
    let state = set_password(&project.root, &me(), "", "ours").unwrap();
    assert!(state.password.is_some());
    let kept = load_project(&project.root).unwrap().state;
    assert_eq!(kept.password, state.password);
}

#[test]
fn the_next_version_is_chosen_and_higher_than_the_last() {
    let held = held();
    let publish = |version: &str| {
        let version = version.parse().unwrap();
        publish_library(&held.root, version, "", &me(), &|_, _| Ok(None))
    };
    assert_eq!(publish("1.2").unwrap().version.to_string(), "1.2.0.0");
    fs::write(docs_dir(&held.root).join("New.txt"), "New").unwrap();
    for low in ["1.2.0.0", "1.1.9.9"] {
        assert!(matches!(publish(low), Err(Error::VersionTooLow)), "{low}");
    }
    assert_eq!(changes(&held.root).len(), 1, "nothing was published");
    publish("1.2.0.1").unwrap();
    // A library published by a build that counted 1, 2, 3.
    let state = held.root.join(".slide-data/project.json");
    let text = fs::read_to_string(&state).unwrap();
    fs::write(&state, text.replace("\"1.2.0.1\"", "2")).unwrap();
    let info = load_project(&held.root).unwrap().state.library.unwrap();
    assert_eq!(info.version, v(2));
}

/// Libraries used to have the file of a project. One gets the type of its own when it is opened.
#[test]
fn a_library_with_the_file_of_a_project_gets_its_own_type() {
    let held = held();
    let entry = held.root.join("Audit.slidelib");
    assert_eq!(arke_project::slide_file(&held.root), Some(entry.clone()));
    let old = held.root.join("Audit.slide");
    fs::rename(&entry, &old).unwrap();

    // Looking at it, or taking from it, changes nothing.
    assert_eq!(libraries(held.dir.path()).unwrap().len(), 1);
    let client = arke_project::create_project(held.dir.path(), "Client", &me()).unwrap();
    arke_project::import_library(&client.root, held.dir.path(), "Audit", &me()).unwrap();
    assert!(old.is_file());

    let id = load_project(&held.root).unwrap().state.id;
    join_library(&held.root, &me()).unwrap();
    assert!(entry.is_file() && !old.exists());
    assert_eq!(load_project(&held.root).unwrap().state.id, id);
    // A tab or a shortcut may still name the old file.
    assert_eq!(arke_project::open_project(&old).unwrap().state.id, id);

    // A project keeps its own.
    assert!(join_library(&client.root, &me()).is_err());
    assert!(client.root.join("Client.slide").is_file());
}

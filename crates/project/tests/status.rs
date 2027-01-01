// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a project says about its files is true: checks, sign-offs, copies, opening and history.

#![expect(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, DATA_DIR, Error, ItemIntegrity, ProjectPolicies, Role,
    RuleWhen, StepPatch, StepRule, add_group, add_step, adopt_dropped_lists, approve_member,
    archive_project, checks_lost, copy_item, create_checklist, create_project, docs_dir,
    forget_missing, import_library, list_is_locked, list_libraries, list_tree, load_checklist,
    load_history, load_project, load_signoffs, locked_lists, missing_files, move_item,
    note_deleted, note_project_open, open_project, place_item, place_step, project_summary,
    rebuild_checks, rename_item, request_role, reseal_project_opens, save_answers,
    save_project_tag, save_setup, scan_integrity, set_checklist_title, set_file_tags,
    set_group_rules, set_sign_mark, set_step_rules, set_step_tags, unlock_checklist, update_step,
};

struct Held {
    dir: tempfile::TempDir,
    root: PathBuf,
    docs: PathBuf,
    list: PathBuf,
    me: Actor,
    other: Actor,
}

fn person(account: &str, initials: &str) -> Actor {
    Actor {
        account: format!("OFFICE\\{account}"),
        name: account.into(),
        initials: initials.into(),
    }
}

fn held_with(change: impl FnOnce(&mut ProjectPolicies)) -> Held {
    let dir = tempfile::tempdir().unwrap();
    let me = person("maria", "MA");
    let other = person("eleni", "EL");
    let root = create_project(dir.path(), "Client", &me).unwrap().root;
    let mut policies = ProjectPolicies::default();
    change(&mut policies);
    save_setup(&root, &me, policies).unwrap();
    request_role(&root, &other, Role::Reviewer).unwrap();
    approve_member(&root, &me, &other.account).unwrap();
    let docs = docs_dir(&root);
    Held {
        list: docs.join("Planning").join("Planning.list"),
        dir,
        root,
        docs,
        me,
        other,
    }
}

fn shown(list: &arke_project::Checklist) -> arke_project::Shown {
    arke_project::Verdict::of(&[arke_project::Placed::untagged(list)]).shown(list)
}

fn held() -> Held {
    held_with(|_| {})
}

fn key(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

fn mark(held: &Held, path: &Path) -> Option<ItemIntegrity> {
    scan_integrity(&held.root).remove(&key(&held.root, path))
}

fn altered(held: &Held, path: &Path) -> bool {
    matches!(mark(held, path), Some(ItemIntegrity::Altered { .. }))
}

fn stale(held: &Held, path: &Path) -> bool {
    matches!(
        mark(held, path),
        Some(ItemIntegrity::AlteredAfterSignOff { .. })
    )
}

fn signed(held: &Held, path: &Path) -> bool {
    matches!(mark(held, path), Some(ItemIntegrity::Signed(_)))
}

fn file(held: &Held, name: &str, text: &str) -> PathBuf {
    let path = held.docs.join(name);
    fs::write(&path, text).unwrap();
    arke_project::stamp_new_files(&held.root, &held.me);
    path
}

fn comment(list: &Path, text: &str, who: &Actor) -> Result<(), Error> {
    let step = load_checklist(list)?.groups[0].steps[0].clone();
    let patch = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value: None,
        comment: text.into(),
        complete: false,
    };
    save_answers(list, &[patch], who).map(|_| ())
}

fn hide(target: &str) -> StepRule {
    StepRule {
        id: String::new(),
        when: RuleWhen::Yes,
        targets: vec![target.into()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    }
}

// Checks and sign-offs

#[test]
fn a_new_title_or_name_is_not_a_change_from_outside() {
    let held = held();
    set_checklist_title(&held.list, "Retitled", &held.me).unwrap();
    assert!(!altered(&held, &held.list));
    set_checklist_title(&held.list, "Planning", &held.me).unwrap();
    let renamed = rename_item(&held.root, &held.list, "Plan", &held.me).unwrap();
    assert_eq!(load_checklist(&renamed).unwrap().title, "Plan");
    assert!(!altered(&held, &renamed));
}

#[test]
fn a_signed_checklist_stays_signed_under_a_new_name() {
    let held = held();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    let renamed = rename_item(&held.root, &held.list, "Plan", &held.me).unwrap();
    assert!(signed(&held, &renamed));
    assert!(list_is_locked(&held.root, &renamed));
}

#[test]
fn moving_or_renaming_an_altered_file_does_not_clear_it() {
    let held = held();
    let path = file(&held, "a.txt", "before");
    fs::write(&path, "changed outside").unwrap();
    assert!(altered(&held, &path));
    let path = rename_item(&held.root, &path, "b", &held.me).unwrap();
    assert!(altered(&held, &path));
    let path = move_item(&held.root, &path, &held.docs.join("Planning"), &held.me).unwrap();
    assert!(altered(&held, &path));
}

#[test]
fn an_edit_that_keeps_the_size_and_time_is_noticed() {
    let held = held();
    let path = file(&held, "a.txt", "100");
    assert!(!altered(&held, &path));
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&path, "900").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert!(altered(&held, &path));
}

#[test]
fn a_lost_record_of_checks_is_said_and_can_be_made_again() {
    let held = held();
    let path = file(&held, "a.txt", "before");
    let _ = scan_integrity(&held.root);
    fs::write(&path, "changed outside").unwrap();
    let record = held.root.join(DATA_DIR).join("checksums.json");
    for damage in [None, Some("{"), Some("{}")] {
        match damage {
            None => fs::remove_file(&record).unwrap(),
            Some(text) => fs::write(&record, text).unwrap(),
        }
        assert!(altered(&held, &path), "{damage:?} hides the change");
        assert!(checks_lost(&held.root));
    }
    assert!(matches!(
        rebuild_checks(&held.root, &held.other),
        Err(Error::NotAdmin)
    ));
    rebuild_checks(&held.root, &held.me).unwrap();
    assert!(!checks_lost(&held.root));
    assert!(!altered(&held, &path));
}

#[test]
fn files_removed_outside_slide_are_reported_until_accepted() {
    let held = held();
    let path = file(&held, "a.txt", "here");
    let kept = file(&held, "b.txt", "here");
    assert!(missing_files(&held.root).is_empty());
    arke_project::delete_item(&held.root, &kept, &held.me).unwrap();
    assert!(missing_files(&held.root).is_empty(), "deleted in Slide");
    fs::remove_file(&path).unwrap();
    assert_eq!(missing_files(&held.root), std::slice::from_ref(&path));
    let scan = || arke_project::scan_documents(&held.root, &mut |_, _| {}).missing;
    assert_eq!(scan(), std::slice::from_ref(&path));
    fs::write(&path, "again").unwrap();
    assert!(scan().is_empty(), "it is there again");
    fs::remove_file(&path).unwrap();
    // On Windows it is the same file in capitals.
    let capitals = file(&held, "c.txt", "here");
    assert_eq!(scan(), std::slice::from_ref(&path));
    fs::rename(&capitals, capitals.with_file_name("C.txt")).unwrap();
    assert_eq!(scan(), missing_files(&held.root));
    fs::rename(capitals.with_file_name("C.txt"), &capitals).unwrap();
    forget_missing(&held.root, &[path], &held.me).unwrap();
    assert!(missing_files(&held.root).is_empty());
    let history = load_history(&held.root).unwrap();
    assert!(history.iter().any(|event| event.action == "missing"));
}

#[cfg(windows)]
#[test]
fn a_file_another_program_holds_is_not_altered() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let held = held();
    let path = file(&held, "a.txt", "here");
    let _alone = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(!altered(&held, &path));
}

#[test]
fn a_second_sign_off_does_not_cover_for_the_first() {
    let held = held();
    let path = file(&held, "a.txt", "before");
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    assert!(signed(&held, &path));
    fs::write(&path, "changed").unwrap();
    set_sign_mark(&held.root, &path, &held.other, "reviewer", true).unwrap();
    assert!(matches!(
        mark(&held, &path),
        Some(ItemIntegrity::AlteredAfterSignOff { sign, .. }) if sign.account == held.me.account
    ));
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    assert!(signed(&held, &path));
}

#[test]
fn a_signed_folder_shows_when_what_is_in_it_changes() {
    let held = held();
    let folder = held.docs.join("Fieldwork");
    let path = file(&held, "Fieldwork/a.txt", "before");
    set_sign_mark(&held.root, &folder, &held.me, "preparer", true).unwrap();
    assert!(signed(&held, &folder));
    fs::write(&path, "changed").unwrap();
    assert!(stale(&held, &folder));
    fs::write(&path, "before").unwrap();
    assert!(signed(&held, &folder));
    fs::write(folder.join("new.txt"), "new").unwrap();
    assert!(stale(&held, &folder));
}

#[test]
fn a_colleague_opening_the_project_leaves_my_open_file_mine() {
    let held = held();
    let path = file(&held, "a.txt", "before");
    note_project_open(&held.root, &path, &held.me);
    note_project_open(&held.root, &path, &held.other);
    reseal_project_opens(&held.root, &held.other);
    fs::write(&path, "my edit").unwrap();
    assert!(!altered(&held, &path));
    reseal_project_opens(&held.root, &held.me);
    assert!(!altered(&held, &path));
    fs::write(&path, "someone else's edit").unwrap();
    assert!(altered(&held, &path));
}

// The project's sign-off settings

#[test]
fn a_signed_checklist_is_locked_until_it_is_unlocked() {
    let held = held();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    assert!(matches!(
        comment(&held.list, "late", &held.other),
        Err(Error::SignedLocked)
    ));
    assert!(matches!(
        add_step(&held.list, None, &held.me),
        Err(Error::SignedLocked)
    ));
    assert!(signed(&held, &held.list));
    unlock_checklist(&held.list, "", &held.other).unwrap();
    comment(&held.list, "late", &held.other).unwrap();
    assert!(stale(&held, &held.list), "the earlier sign-off still shows");
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    assert!(comment(&held.list, "later", &held.other).is_err());
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", false).unwrap();
    comment(&held.list, "later", &held.other).unwrap();
}

#[test]
fn unlocking_can_be_kept_to_signers_and_need_a_reason() {
    let held = held_with(|policies| {
        policies.unlock_anyone = false;
        policies.unlock_needs_reason = true;
    });
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    assert!(matches!(
        unlock_checklist(&held.list, "why", &held.other),
        Err(Error::UnlockRefused)
    ));
    assert!(matches!(
        unlock_checklist(&held.list, "  ", &held.me),
        Err(Error::ReasonRequired)
    ));
    unlock_checklist(&held.list, "wrong year", &held.me).unwrap();
    assert!(!list_is_locked(&held.root, &held.list));
    let history = load_history(&held.root).unwrap();
    assert!(
        history
            .iter()
            .any(|event| event.detail.ends_with("wrong year"))
    );
    // Someone who signed it may, whatever their role.
    set_sign_mark(&held.root, &held.list, &held.other, "reviewer", true).unwrap();
    unlock_checklist(&held.list, "mine", &held.other).unwrap();
}

#[test]
fn one_person_can_be_kept_from_preparing_and_reviewing() {
    let held = held_with(|policies| policies.same_person_prepare_review = false);
    let path = file(&held, "a.txt", "text");
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    assert!(matches!(
        set_sign_mark(&held.root, &path, &held.me, "reviewer", true),
        Err(Error::SamePerson)
    ));
    set_sign_mark(&held.root, &path, &held.other, "reviewer", true).unwrap();
    assert_eq!(load_signoffs(&held.root)[&key(&held.root, &path)].len(), 2);
}

#[test]
fn the_reviewer_can_be_made_to_wait_for_the_preparer() {
    let held = held_with(|policies| policies.sign_off_order_matters = true);
    let path = file(&held, "a.txt", "text");
    let review = |on| set_sign_mark(&held.root, &path, &held.other, "reviewer", on);
    assert!(matches!(review(true), Err(Error::PreparerFirst)));
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    fs::write(&path, "changed since").unwrap();
    assert!(
        matches!(review(true), Err(Error::PreparerFirst)),
        "prepared something else"
    );
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    review(true).unwrap();
}

#[test]
fn without_the_warning_a_change_in_slide_just_ends_the_sign_off() {
    let held = held_with(|policies| policies.warn_after_sign_off = false);
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    assert!(signed(&held, &held.list));
    unlock_checklist(&held.list, "", &held.me).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    comment(&held.list, "late", &held.me).unwrap();
    assert_eq!(mark(&held, &held.list), Some(ItemIntegrity::Clean));
    let path = file(&held, "a.txt", "text");
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    fs::write(&path, "changed outside").unwrap();
    assert!(altered(&held, &path), "outside Slide it is still reported");
}

#[test]
fn an_archived_project_takes_no_changes() {
    let held = held_with(|policies| policies.archive_anyone = false);
    assert!(matches!(
        archive_project(&held.root, &held.other),
        Err(Error::ArchiveRefused)
    ));
    archive_project(&held.root, &held.me).unwrap();
    let archived = |result: Result<(), Error>| assert!(matches!(result, Err(Error::Archived)));
    archived(comment(&held.list, "late", &held.me));
    archived(add_step(&held.list, None, &held.me).map(|_| ()));
    archived(rename_item(&held.root, &held.list, "Plan", &held.me).map(|_| ()));
    archived(set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).map(|_| ()));
    archived(save_setup(&held.root, &held.me, ProjectPolicies::default()).map(|_| ()));
    archived(unlock_checklist(&held.list, "", &held.me));
    archived(archive_project(&held.root, &held.me).map(|_| ()));
    fs::write(held.root.join("loose.txt"), "loose").unwrap();
    open_project(&held.root).unwrap();
    assert!(held.root.join("loose.txt").is_file());
}

// Opening

#[cfg(windows)]
#[test]
fn a_loose_file_in_use_does_not_keep_the_project_closed() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let held = held();
    let loose = held.root.join("loose.txt");
    fs::write(&loose, "loose").unwrap();
    let open = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&loose)
        .unwrap();
    open_project(&held.root).unwrap();
    assert!(loose.is_file());
    drop(open);
    open_project(&held.root).unwrap();
    assert!(held.docs.join("loose.txt").is_file());
}

#[test]
fn a_summary_of_the_project_moves_nothing() {
    let held = held();
    let loose = held.root.join("loose.txt");
    fs::write(&loose, "loose").unwrap();
    let _ = project_summary(&held.root);
    list_tree(&held.root).unwrap();
    assert!(loose.is_file());
}

#[test]
fn exported_sign_off_rules_stay_where_they_were_saved() {
    let held = held();
    let rules = held.root.join(arke_project::SIGN_RULES_FILE);
    fs::write(&rules, "{}").unwrap();
    open_project(&held.root).unwrap();
    assert!(rules.is_file());
}

#[test]
fn a_project_name_cannot_lead_out_of_its_folder() {
    let held = held();
    let inner = held.dir.path().join("inner");
    fs::create_dir(&inner).unwrap();
    for name in ["..\\Out", "../Out", "..", "a:b", "Out."] {
        assert!(create_project(&inner, name, &held.me).is_err(), "{name}");
    }
    assert!(!held.dir.path().join("Out").exists());
}

// Checklists

#[test]
fn rules_in_a_copy_act_on_the_copy() {
    let held = held();
    let steps = load_checklist(&held.list).unwrap().groups[0].steps.clone();
    let outside = create_checklist(&held.root, &held.docs, "Other", &held.me).unwrap();
    let outside = load_checklist(&outside).unwrap().groups[0].steps[0]
        .id
        .clone();
    set_step_rules(
        &held.list,
        &steps[0].id,
        &[],
        vec![hide(&steps[1].id), hide(&outside)],
        &held.me,
    )
    .unwrap();
    let copy = copy_item(&held.root, &held.list, &held.docs, &held.me).unwrap();
    let dropped = held.docs.join("Dropped.list");
    fs::copy(&held.list, &dropped).unwrap();
    adopt_dropped_lists(&held.root).unwrap();
    for path in [copy, dropped] {
        let list = load_checklist(&path).unwrap();
        let steps = &list.groups[0].steps;
        assert_eq!(steps[0].rules[0].targets, [steps[1].id.clone()]);
        assert_eq!(steps[0].rules[1].targets, std::slice::from_ref(&outside));
    }
    let first = load_checklist(&held.list).unwrap();
    assert_eq!(
        first.groups[0].steps[0].rules[0].targets,
        [steps[1].id.clone()]
    );
}

/// Each time only what is new is looked into, and still every checklist gets ids of its own.
#[test]
fn a_checklist_dropped_in_later_gets_an_id_of_its_own() {
    let held = held();
    let id = |list: &Path| load_checklist(list).unwrap().id;
    let look = || {
        adopt_dropped_lists(&held.root).unwrap();
        arke_project::stamp_new_files(&held.root, &held.me);
    };
    look();
    let first = id(&held.list);
    let mut ids = vec![first.clone()];
    // The last one sorts before the first. One of them is a copy of a copy.
    let names = ["Copy.list", "Folder/Copy.list", "A.list"];
    let mut from = held.list.clone();
    for name in names {
        look();
        let dropped = held.docs.join(name);
        fs::create_dir_all(dropped.parent().unwrap()).unwrap();
        fs::copy(&from, &dropped).unwrap();
        assert_eq!(id(&dropped), id(&from));
        look();
        ids.push(id(&dropped));
        from = dropped;
    }
    // One that is known already and is written over with another.
    let known = held.docs.join("Copy.list");
    fs::copy(&held.list, &known).unwrap();
    look();
    ids[1] = id(&known);
    // Renamed with another program, it stays the one it is.
    let renamed = held.docs.join("Renamed.list");
    fs::rename(held.docs.join("A.list"), &renamed).unwrap();
    look();
    assert_eq!(id(&renamed), ids[3]);
    assert_eq!(id(&held.list), first, "the first one stays what it is");
    let count = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), count, "{ids:?}");
}

/// "One.list", whose first step hides the first of "Two.list" in the same folder.
fn pair(held: &Held, folder: &Path) -> [PathBuf; 2] {
    let new = |name: &str| create_checklist(&held.root, folder, name, &held.me).unwrap();
    let pair = [new("One"), new("Two")];
    let rules = vec![hide(&first_step(&pair[1]).id)];
    set_step_rules(&pair[0], &first_step(&pair[0]).id, &[], rules, &held.me).unwrap();
    pair
}

fn first_step(list: &Path) -> arke_project::Step {
    load_checklist(list).unwrap().groups[0].steps[0].clone()
}

#[test]
fn checklists_copied_together_keep_their_rules_about_each_other() {
    let held = held();
    let folder = arke_project::create_folder(&held.root, &held.docs, "Work", &held.me).unwrap();
    let pair = pair(&held, &folder);
    let mut copies = vec![held.docs.join("Again"), held.docs.join("Later")];
    for copy in &copies {
        fs::create_dir(copy).unwrap();
        for list in &pair {
            fs::copy(list, copy.join(list.file_name().unwrap())).unwrap();
        }
    }
    adopt_dropped_lists(&held.root).unwrap();
    let other = create_project(held.dir.path(), "Other", &held.me).unwrap();
    let docs = arke_project::docs_dir(&other.root);
    let items = pair.each_ref().map(|list| (list.as_path(), docs.as_path()));
    let mut told = 0;
    let gone = held.docs.join("Gone.list");
    let items = [items[0], items[1], (&gone, &docs)];
    let (made, failed) =
        arke_project::copy_items(&other.root, &items, &held.me, || told += 1).unwrap();
    assert_eq!((made.len(), told), (2, 2), "one that fails keeps the rest");
    assert!(failed.is_some());
    copies.extend([docs, folder]);
    let mut seen = std::collections::HashSet::new();
    for folder in copies {
        let two = first_step(&folder.join("Two.list")).id;
        let rules = first_step(&folder.join("One.list")).rules;
        assert_eq!(rules[0].targets, std::slice::from_ref(&two), "{folder:?}");
        assert!(seen.insert(two), "each has ids of its own");
    }
}

#[test]
fn tags_are_told_by_name_in_another_project() {
    let held = held();
    let tag = |root: &Path, name: &str| {
        let state = arke_project::save_project_tag(root, &held.me, None, name, "", 1).unwrap();
        state.tags.last().unwrap().id
    };
    let (cash, stock) = (tag(&held.root, "Cash"), tag(&held.root, "Stock"));
    let folder = arke_project::create_folder(&held.root, &held.docs, "Work", &held.me).unwrap();
    let inner = arke_project::create_folder(&held.root, &folder, "Papers", &held.me).unwrap();
    let list = create_checklist(&held.root, &folder, "One", &held.me).unwrap();
    let step = first_step(&list).id;
    arke_project::set_file_tags(&held.root, &inner, &[cash, stock], None, &held.me).unwrap();
    set_step_tags(&list, &[(step.clone(), vec![cash])], None, &held.me).unwrap();
    let rule = StepRule {
        targets: Vec::new(),
        tags: vec![stock],
        ..hide("")
    };
    set_step_rules(&list, &step, &[], vec![rule], &held.me).unwrap();

    let other = create_project(held.dir.path(), "Other", &held.me).unwrap();
    let docs = arke_project::docs_dir(&other.root);
    let payroll = tag(&other.root, "Payroll");
    let there = tag(&other.root, "stock");
    assert_eq!((payroll, there), (cash, stock), "the ids say nothing");
    let there = {
        // Tags of the same name with another id.
        let third = tag(&other.root, "cash");
        assert_ne!(third, cash);
        (third, there)
    };
    let copy = copy_item(&other.root, &folder, &docs, &held.me).unwrap();
    // Dropped in with another program, and pasted from a place outside any project.
    let dropped = docs.join("Dropped.list");
    fs::copy(&list, &dropped).unwrap();
    let mailed = held.dir.path().join("Mailed.list");
    fs::copy(&list, &mailed).unwrap();
    let mailed = copy_item(&other.root, &mailed, &docs, &held.me).unwrap();
    for _ in 0..2 {
        adopt_dropped_lists(&other.root).unwrap();
        for list in [&dropped, &mailed, &copy.join("One.list")] {
            let step = first_step(list);
            assert_eq!(step.tags, [there.0], "{list:?}");
            assert_eq!(step.rules[0].tags, [there.1], "{list:?}");
        }
    }
    let state = load_project(&other.root).unwrap().state;
    let tags = &state.file_tags[&key(&other.root, &copy.join("Papers"))];
    let mut both = vec![there.0, there.1];
    both.sort_unstable();
    assert_eq!(*tags, both);
    // At home nothing changes.
    adopt_dropped_lists(&held.root).unwrap();
    assert_eq!(first_step(&list).tags, [cash]);
}

/// A project folder that was copied keeps its id, and its tags part from the first one's.
#[test]
fn tags_are_told_by_name_in_a_copied_project() {
    let held = held();
    let twin = held.dir.path().join("Twin");
    copy_folder(&held.root, &twin);
    let tag = |root: &Path, id: Option<u64>, name: &str| {
        let state = arke_project::save_project_tag(root, &held.me, id, name, "", 1).unwrap();
        state.tags.iter().find(|tag| tag.name == name).unwrap().id
    };
    let stock = tag(&held.root, None, "Stock");
    assert_eq!(tag(&twin, None, "Payroll"), stock);
    let there = tag(&twin, None, "Stock");
    let step = first_step(&held.list).id;
    set_step_tags(&held.list, &[(step, vec![stock])], None, &held.me).unwrap();
    let dropped = arke_project::docs_dir(&twin).join("Dropped.list");
    fs::copy(&held.list, &dropped).unwrap();
    adopt_dropped_lists(&twin).unwrap();
    assert_eq!(first_step(&dropped).tags, [there]);
    // At home a new name for the tag, and a new tag with the old one, change nothing.
    tag(&held.root, Some(stock), "Goods");
    tag(&held.root, None, "Stock");
    adopt_dropped_lists(&held.root).unwrap();
    assert_eq!(first_step(&held.list).tags, [stock]);
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let next = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &next);
        } else {
            fs::copy(entry.path(), next).unwrap();
        }
    }
}

/// A read-only checklist from another project does not keep the others from being taken up.
#[test]
fn a_read_only_checklist_keeps_nothing_else_back() {
    let held = held();
    let state = arke_project::save_project_tag(&held.root, &held.me, None, "Tax", "", 1).unwrap();
    let tags = vec![state.tags[0].id];
    let step = first_step(&held.list).id;
    set_step_tags(&held.list, &[(step, tags)], None, &held.me).unwrap();
    let other = create_project(held.dir.path(), "Other", &held.me).unwrap();
    let docs = arke_project::docs_dir(&other.root);
    let fixed = docs.join("A fixed.list");
    fs::copy(&held.list, &fixed).unwrap();
    let read_only = |on: bool| {
        let mut rights = fs::metadata(&fixed).unwrap().permissions();
        rights.set_readonly(on);
        fs::set_permissions(&fixed, rights).unwrap();
    };
    read_only(true);
    let own = docs.join("Planning").join("Planning.list");
    let twin = docs.join("Z twin.list");
    fs::copy(&own, &twin).unwrap();
    // Only Windows refuses to replace such a file.
    let _ = adopt_dropped_lists(&other.root);
    let id = |list: &Path| load_checklist(list).unwrap().id;
    let ids = (id(&own), id(&twin));
    read_only(false);
    assert_ne!(ids.0, ids.1);
}

/// The copy of a read-only checklist is one of its own, and the ones copied with it are too.
#[test]
fn a_read_only_checklist_can_be_copied() {
    let held = held();
    let read_only = |on: bool| {
        let mut rights = fs::metadata(&held.list).unwrap().permissions();
        rights.set_readonly(on);
        fs::set_permissions(&held.list, rights).unwrap();
    };
    read_only(true);
    let folder = held.list.parent().unwrap();
    let copy = copy_item(&held.root, folder, &held.docs, &held.me);
    read_only(false);
    let copy = copy.unwrap().join("Planning.list");
    let id = |list: &Path| load_checklist(list).unwrap().id;
    assert_ne!(id(&copy), id(&held.list));
    add_group(&copy, "More", &held.me).unwrap();
}

/// What is hidden in a folder goes along, or moving it to another project would lose it.
#[test]
fn a_copied_folder_has_its_hidden_files_too() {
    let held = held();
    let folder = held.list.parent().unwrap();
    fs::create_dir(folder.join(".notes")).unwrap();
    fs::write(folder.join(".notes").join("a.txt"), "x").unwrap();
    fs::write(folder.join(".half-written.tmp"), "x").unwrap();
    let copy = copy_item(&held.root, folder, &held.docs, &held.me).unwrap();
    assert!(copy.join(".notes").join("a.txt").exists());
    assert!(!copy.join(".half-written.tmp").exists());
}

#[test]
fn a_signed_checklist_does_not_leave_its_project() {
    let held = held();
    let folder = held.list.parent().unwrap();
    let may = |path: &Path| arke_project::check_leaving(&held.root, path, &held.me);
    may(folder).unwrap();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    for path in [folder, &held.list] {
        assert!(matches!(may(path), Err(Error::SignedLocked)));
    }
    // One beside it, with a name that begins the same.
    let beside = held.docs.join("Planning 2");
    fs::create_dir(&beside).unwrap();
    may(&beside).unwrap();
}

#[test]
fn tags_put_on_meanwhile_stay() {
    let held = held();
    let tag = |name: &str| {
        let state =
            arke_project::save_project_tag(&held.root, &held.me, None, name, "", 1).unwrap();
        state.tags.last().unwrap().id
    };
    let (mine, theirs) = (tag("Mine"), tag("Theirs"));
    let group = load_checklist(&held.list).unwrap().groups[0].clone();
    let step = group.steps[0].id.clone();
    // Each opened the dialog before the other saved.
    for (tags, touched) in [([theirs], [theirs]), ([mine], [mine])] {
        let steps = [(step.clone(), tags.to_vec())];
        set_step_tags(&held.list, &steps, Some(&touched), &held.me).unwrap();
        arke_project::set_group_tags(&held.list, &group.id, &tags, Some(&touched), &held.me)
            .unwrap();
        let file = &held.list;
        arke_project::set_file_tags(&held.root, file, &tags, Some(&touched), &held.me).unwrap();
    }
    let both = [mine, theirs];
    let group = load_checklist(&held.list).unwrap().groups[0].clone();
    let state = load_project(&held.root).unwrap().state;
    assert_eq!(group.tags, both);
    assert_eq!(group.steps[0].tags, both);
    assert_eq!(state.file_tags[&key(&held.root, &held.list)], both);
    set_step_tags(&held.list, &[(step, Vec::new())], Some(&[mine]), &held.me).unwrap();
    assert_eq!(first_step(&held.list).tags, [theirs]);
}

#[test]
fn a_plain_checklist_brings_its_rules_and_not_its_tags() {
    let held = held();
    let steps = load_checklist(&held.list).unwrap().groups[0].steps.clone();
    set_step_rules(
        &held.list,
        &steps[0].id,
        &[],
        vec![hide(&steps[1].id)],
        &held.me,
    )
    .unwrap();
    let state = arke_project::save_project_tag(&held.root, &held.me, None, "Tax", "", 1).unwrap();
    set_step_tags(
        &held.list,
        &[(steps[0].id.clone(), vec![state.tags[0].id])],
        None,
        &held.me,
    )
    .unwrap();
    let library = held.dir.path().join("Plain");
    fs::create_dir(&library).unwrap();
    fs::copy(&held.list, library.join("Library.list")).unwrap();
    let pick = arke_project::Pick::all(&arke_project::read_library(&library).unwrap());
    let into = arke_project::ImportInto::Checklist(&held.list);
    let done = arke_project::import_items(&held.root, &library, &pick, into, &held.me).unwrap();
    let list = done.list.unwrap();
    let added = &list.groups[1].steps;
    assert_eq!(added[0].rules[0].targets, [added[1].id.clone()]);
    assert!(added[0].tags.is_empty());
}

#[test]
fn a_step_goes_where_it_is_dropped() {
    let held = held();
    add_group(&held.list, "Second", &held.me).unwrap();
    let list = load_checklist(&held.list).unwrap();
    let first = &list.groups[0];
    let (a, b) = (first.steps[0].id.clone(), first.steps[1].id.clone());
    let list = place_step(&held.list, &a, None, Some(&first.id), &held.me).unwrap();
    let order = |list: &arke_project::Checklist| -> Vec<String> {
        list.groups[0].steps.iter().map(|s| s.id.clone()).collect()
    };
    assert_eq!(order(&list), [b.clone(), a.clone()]);
    let list = place_step(&held.list, &b, Some(&b), None, &held.me).unwrap();
    assert_eq!(order(&list), [b, a]);
}

#[test]
fn a_heading_goes_with_its_last_visible_step() {
    let held = held();
    let group = load_checklist(&held.list).unwrap().groups[0].clone();
    let list = add_group(&held.list, "Second", &held.me).unwrap();
    let second = list.groups[1].clone();
    let rule = |target: &str| StepRule {
        when: RuleWhen::Incomplete,
        ..hide(target)
    };
    let list = set_group_rules(
        &held.list,
        &group.id,
        &[],
        vec![rule(&second.steps[0].id)],
        &held.me,
    )
    .unwrap();
    assert!(!shown(&list).groups.contains(&second.id));
    assert!(shown(&list).groups.contains(&group.id));
}

// Names, order, library, history

#[test]
fn a_rename_keeps_the_manual_order_and_may_change_only_capitals() {
    let held = held();
    for name in ["a.txt", "b.txt", "c.txt"] {
        file(&held, name, name);
    }
    let names = || -> Vec<String> {
        list_tree(&held.root)
            .unwrap()
            .children
            .into_iter()
            .filter(|item| !item.is_dir)
            .map(|item| item.name)
            .collect()
    };
    let c = held.docs.join("c.txt");
    place_item(
        &held.root,
        &c,
        &held.docs,
        Some(&held.docs.join("a.txt")),
        &held.me,
    )
    .unwrap();
    assert_eq!(names(), ["c.txt", "a.txt", "b.txt"]);
    let z = rename_item(&held.root, &c, "z", &held.me).unwrap();
    assert_eq!(names(), ["z.txt", "a.txt", "b.txt"]);
    rename_item(&held.root, &z, "Z", &held.me).unwrap();
    assert_eq!(names(), ["Z.txt", "a.txt", "b.txt"]);
    let taken = rename_item(&held.root, &held.docs.join("Z.txt"), "a", &held.me);
    assert!(taken.is_err());
}

#[test]
fn a_file_placed_above_the_checklists_is_the_first_file() {
    let held = held();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        file(&held, name, name);
    }
    fs::copy(&held.list, held.docs.join("Top.list")).unwrap();
    let names = || -> Vec<String> {
        list_tree(&held.root)
            .unwrap()
            .children
            .into_iter()
            .filter(|item| !item.is_dir)
            .map(|item| item.name)
            .collect()
    };
    let place = |name: &str, before: Option<&str>| {
        place_item(
            &held.root,
            &held.docs.join(name),
            &held.docs,
            before.map(|name| held.docs.join(name)).as_deref(),
            &held.me,
        )
        .unwrap();
    };
    place("b.txt", Some("Top.list"));
    assert_eq!(names(), ["Top.list", "b.txt", "a.txt", "c.txt", "d.txt"]);
    place("Top.list", Some("c.txt"));
    assert_eq!(names(), ["Top.list", "b.txt", "a.txt", "c.txt", "d.txt"]);
    let arrived = [
        "d.txt".to_owned(),
        "gone.txt".to_owned(),
        "b.txt".to_owned(),
    ];
    let placed = arke_project::place_arrived(
        &held.root,
        &held.docs,
        &arrived,
        Some(&held.docs.join("c.txt")),
        &held.me,
    )
    .unwrap();
    assert_eq!(placed, ["d.txt", "b.txt"]);
    assert_eq!(names(), ["Top.list", "a.txt", "d.txt", "b.txt", "c.txt"]);
}

#[test]
fn a_library_with_nothing_in_it_says_so() {
    let held = held();
    let libraries = held.dir.path().join("Libraries");
    fs::create_dir_all(libraries.join("Empty")).unwrap();
    fs::write(libraries.join("Pack.slidelib"), "?").unwrap();
    assert_eq!(list_libraries(&libraries).unwrap(), ["Empty"]);
    for name in ["Empty", "Pack.slidelib"] {
        assert!(matches!(
            import_library(&held.root, &libraries, name, &held.me),
            Err(Error::EmptyLibrary(_))
        ));
    }
}

#[test]
fn a_damaged_history_file_hides_only_itself() {
    let held = held();
    let before = load_history(&held.root).unwrap();
    let dir = held.root.join(DATA_DIR).join("history");
    fs::write(dir.join("0-bad.json"), "{").unwrap();
    assert_eq!(load_history(&held.root).unwrap(), before);
    assert!(!before.is_empty());
}

#[test]
fn an_older_project_opens_with_nothing_archived_or_lost() {
    let held = held();
    let state = held.root.join(DATA_DIR).join("project.json");
    let mut json: BTreeMap<String, serde_json::Value> =
        serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
    json.remove("checks_kept");
    json.remove("archived");
    fs::write(&state, serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(load_project(&held.root).unwrap().state.archived.is_none());
    assert!(!altered(&held, &held.list));
    assert!(load_project(&held.root).unwrap().state.checks_kept);
}

// Files other programs leave, and records in a bad state

fn tree_names(held: &Held) -> Vec<String> {
    list_tree(&held.root)
        .unwrap()
        .children
        .into_iter()
        .map(|item| item.name)
        .collect()
}

#[test]
fn files_that_come_and_go_with_other_programs_are_not_documents() {
    let held = held();
    let folder = held.docs.join("Fieldwork");
    file(&held, "Fieldwork/a.docx", "text");
    set_sign_mark(&held.root, &folder, &held.me, "preparer", true).unwrap();
    // Word keeps this beside a document for as long as it is open.
    for name in ["Fieldwork/~$a.docx", "desktop.ini", "Thumbs.db"] {
        file(&held, name, "passing");
    }
    assert!(signed(&held, &folder), "opening a document changes nothing");
    let names = tree_names(&held);
    assert!(
        !names
            .iter()
            .any(|name| name == "desktop.ini" || name == "Thumbs.db")
    );
    for name in ["Fieldwork/~$a.docx", "desktop.ini", "Thumbs.db"] {
        fs::remove_file(held.docs.join(name)).unwrap();
    }
    assert!(missing_files(&held.root).is_empty());
}

#[test]
fn the_project_folder_keeps_its_own_icon() {
    let held = held();
    let ini = held.root.join("desktop.ini");
    fs::write(&ini, "[.ShellClassInfo]").unwrap();
    open_project(&held.root).unwrap();
    assert!(ini.is_file());
}

fn edit_signoffs(held: &Held, change: impl FnOnce(&str) -> String) {
    let path = held.root.join(DATA_DIR).join("signoff.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, change(&text)).unwrap();
}

#[test]
fn signing_again_replaces_an_older_sign_off_without_a_role() {
    let held = held();
    let path = file(&held, "a.txt", "before");
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    edit_signoffs(&held, |text| {
        text.replace("\"sign_role\": \"preparer\"", "\"sign_role\": \"\"")
            .replace("\"role\": \"admin\"", "\"role\": \"preparer\"")
    });
    fs::write(&path, "changed").unwrap();
    assert!(stale(&held, &path));
    // The same account, as another computer may write it.
    let me = Actor {
        account: held.me.account.to_uppercase(),
        ..held.me.clone()
    };
    set_sign_mark(&held.root, &path, &me, "preparer", true).unwrap();
    assert_eq!(load_signoffs(&held.root)[&key(&held.root, &path)].len(), 1);
    assert!(signed(&held, &path));
}

#[test]
fn sign_offs_that_cannot_be_read_do_not_unlock_a_checklist() {
    let held = held();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    edit_signoffs(&held, |_| "{".into());
    assert!(comment(&held.list, "late", &held.me).is_err());
}

#[test]
fn a_damaged_record_of_checks_never_stops_the_project() {
    let held = held();
    let record = held.root.join(DATA_DIR).join("checksums.json");
    fs::write(
        &record,
        r#"{"v":2,"nonce":"aéb","mac":"é","blob":"日本日本"}"#,
    )
    .unwrap();
    assert!(checks_lost(&held.root));
}

#[test]
fn a_new_checklist_is_not_signed_by_who_signed_the_one_before() {
    let held = held();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    fs::remove_file(&held.list).unwrap();
    let folder = held.docs.join("Planning");
    let list = create_checklist(&held.root, &folder, "Planning", &held.me).unwrap();
    assert_eq!(list, held.list);
    assert!(!list_is_locked(&held.root, &list));
    assert!(!signed(&held, &list) && !stale(&held, &list));
}

#[test]
fn an_own_edit_of_a_signed_file_says_who_made_it() {
    let held = held();
    let path = file(&held, "a.txt", "before");
    set_sign_mark(&held.root, &path, &held.other, "reviewer", true).unwrap();
    note_project_open(&held.root, &path, &held.me);
    fs::write(&path, "my edit").unwrap();
    reseal_project_opens(&held.root, &held.me);
    assert!(matches!(
        mark(&held, &path),
        Some(ItemIntegrity::AlteredAfterSignOff { account, .. }) if account == held.me.account
    ));
}

#[cfg(windows)]
#[test]
fn a_folder_is_not_signed_while_a_file_in_it_cannot_be_read() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let held = held();
    let path = file(&held, "Fieldwork/a.txt", "here");
    let alone = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let folder = held.docs.join("Fieldwork");
    assert!(set_sign_mark(&held.root, &folder, &held.me, "preparer", true).is_err());
    drop(alone);
    set_sign_mark(&held.root, &folder, &held.me, "preparer", true).unwrap();
    assert!(signed(&held, &folder));
}

#[cfg(windows)]
#[test]
fn a_save_waits_for_a_program_reading_the_file() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let held = held();
    // As a backup or virus scanner opens it: others may read it, not replace it.
    let reading = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&held.list)
        .unwrap();
    let done = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(250));
        drop(reading);
    });
    comment(&held.list, "kept", &held.me).unwrap();
    done.join().unwrap();
}

#[cfg(windows)]
#[test]
fn a_folder_without_access_does_not_empty_the_tree() {
    let held = held();
    let folder = held.docs.join("Fieldwork");
    let user = std::env::var("USERNAME").unwrap();
    let access = |args: &[&str]| {
        let run = std::process::Command::new("icacls")
            .arg(&folder)
            .args(args)
            .output()
            .unwrap();
        assert!(run.status.success());
    };
    access(&["/deny", &format!("{user}:(RD)")]);
    let refused = fs::read_dir(&folder).is_err();
    let tree = list_tree(&held.root);
    access(&["/remove:d", &user]);
    assert!(refused);
    assert_eq!(tree.unwrap().children.len(), 3);
}

// Names, answers and libraries

#[test]
fn a_group_heading_may_hold_any_text() {
    let held = held();
    let list = add_group(&held.list, "Income / expenses: complete?", &held.me).unwrap();
    assert_eq!(list.groups[1].title, "Income / expenses: complete?");
    assert!(add_group(&held.list, "  ", &held.me).is_err());
}

#[test]
fn a_name_cannot_hide_an_item_or_double_its_ending() {
    let held = held();
    let path = file(&held, "a.txt", "text");
    assert!(rename_item(&held.root, &path, ".a", &held.me).is_err());
    let path = rename_item(&held.root, &path, "Report.TXT", &held.me).unwrap();
    assert_eq!(path.file_name().unwrap(), "Report.txt");
}

#[test]
fn a_written_answer_survives_a_change_to_yes_or_no() {
    let held = held();
    let step = load_checklist(&held.list).unwrap().groups[0].steps[1].clone();
    let patch = StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: Some(arke_project::AnswerValue::Text("Large sales".into())),
        comment: "Ask Maria".into(),
        complete: false,
    };
    save_answers(&held.list, &[patch], &held.me).unwrap();
    let kind = arke_project::AnswerType::YesNo;
    let list =
        arke_project::update_step(&held.list, &step.id, "PLN-002", "Any?", kind, &held.me).unwrap();
    let comment = &list.step(&step.id).unwrap().answer.comment;
    assert!(comment.contains("Ask Maria") && comment.contains("Large sales"));
}

#[test]
fn an_imported_library_checklist_starts_unanswered() {
    let held = held();
    let library = held.dir.path().join("Libraries").join("Audit");
    fs::create_dir_all(&library).unwrap();
    let step = load_checklist(&held.list).unwrap().groups[0].steps[0].clone();
    let patch = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value: Some(arke_project::AnswerValue::Choice("yes".into())),
        comment: "Last year".into(),
        complete: true,
    };
    save_answers(&held.list, &[patch], &held.me).unwrap();
    fs::copy(&held.list, library.join("Cash.list")).unwrap();
    import_library(
        &held.root,
        &held.dir.path().join("Libraries"),
        "Audit",
        &held.me,
    )
    .unwrap();
    let list = load_checklist(&held.docs.join("Cash.list")).unwrap();
    assert_ne!(list.id, load_checklist(&held.list).unwrap().id);
    assert_eq!(
        list.groups[0].steps[0].answer,
        arke_project::Answer::default()
    );
}

#[test]
fn a_rule_that_showed_its_targets_is_read_away() {
    let held = held();
    let steps = load_checklist(&held.list).unwrap().groups[0].steps.clone();
    let rules = vec![hide(&steps[1].id)];
    set_step_rules(&held.list, &steps[0].id, &[], rules, &held.me).unwrap();
    let text = fs::read_to_string(&held.list).unwrap();
    let old = text.replacen("\"hide\"", "\"show\"", 1);
    assert_ne!(
        old, text,
        "the file still says what a rule does, for older versions"
    );
    fs::write(&held.list, old).unwrap();
    let list = load_checklist(&held.list).unwrap();
    assert!(list.groups[0].steps[0].rules.is_empty());
    assert!(shown(&list).steps.contains(&steps[1].id));
}

#[test]
fn rules_others_wrote_meanwhile_stay() {
    let held = held();
    let steps = load_checklist(&held.list).unwrap().groups[0].steps.clone();
    let (id, to) = (steps[0].id.as_str(), steps[1].id.as_str());
    let on = |when| StepRule { when, ..hide(to) };
    let save = |was: &[StepRule], rules| {
        let list = set_step_rules(&held.list, id, was, rules, &held.me).unwrap();
        list.step(id).unwrap().rules.clone()
    };
    let conditions = |rules: &[StepRule]| -> Vec<RuleWhen> {
        rules.iter().map(|rule| rule.when.clone()).collect()
    };
    let first = save(&[], vec![on(RuleWhen::Yes), on(RuleWhen::No)]);
    // Someone else changes the first, removes the second and adds a third.
    let mut theirs = vec![first[0].clone(), on(RuleWhen::Na)];
    theirs[0].when = RuleWhen::Complete;
    save(&first, theirs);
    let mut mine = first.clone();
    mine.push(on(RuleWhen::Filled));
    let both = save(&first, mine);
    assert_eq!(
        conditions(&both),
        [RuleWhen::Complete, RuleWhen::Filled, RuleWhen::Na]
    );
    // What was removed here goes.
    assert!(save(&both, Vec::new()).is_empty());
}

// A last look

#[test]
fn a_stray_slide_file_among_the_documents_is_no_project_of_its_own() {
    let held = held();
    fs::write(held.docs.join("Planning").join("Old.slide"), "{}").unwrap();
    comment(&held.list, "still saved", &held.me).unwrap();
    assert_eq!(open_project(&held.list).unwrap().root, held.root);
}

#[test]
fn a_loose_file_with_a_taken_name_is_kept_beside_the_other() {
    let held = held();
    fs::write(held.docs.join("memo.txt"), "first").unwrap();
    fs::write(held.root.join("memo.txt"), "second").unwrap();
    open_project(&held.root).unwrap();
    assert_eq!(fs::read(held.docs.join("memo.txt")).unwrap(), b"first");
    assert_eq!(fs::read(held.docs.join("memo 2.txt")).unwrap(), b"second");
}

#[test]
fn keeping_a_name_is_no_rename_in_the_history() {
    let held = held();
    let before = load_history(&held.root).unwrap().len();
    rename_item(&held.root, &held.list, "Planning", &held.me).unwrap();
    assert_eq!(load_history(&held.root).unwrap().len(), before);
}

#[cfg(windows)]
#[test]
fn library_lists_that_differ_in_capitals_are_both_imported() {
    let held = held();
    let library = held.dir.path().join("Libraries").join("Audit");
    for (folder, name) in [("a", "Cash.list"), ("b", "cash.list")] {
        fs::create_dir_all(library.join(folder)).unwrap();
        fs::copy(&held.list, library.join(folder).join(name)).unwrap();
    }
    import_library(
        &held.root,
        &held.dir.path().join("Libraries"),
        "Audit",
        &held.me,
    )
    .unwrap();
    assert!(held.docs.join("a").join("Cash.list").is_file());
    assert!(held.docs.join("b").join("cash.list").is_file());
}

/// Runs `work` while someone else holds the lock file `name` of the project at `root`.
fn while_held<T>(root: &Path, name: &str, work: impl FnOnce() -> T) -> T {
    let lock = root.join(DATA_DIR).join("locks").join(name);
    fs::write(&lock, "someone else").unwrap();
    let done = work();
    fs::remove_file(&lock).unwrap();
    done
}

#[test]
fn a_checklist_whose_signoffs_cannot_follow_stays_where_it_is() {
    let held = held();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    let renamed = while_held(&held.root, "signoff.lock", || {
        rename_item(&held.root, &held.list, "Plan", &held.me)
    });
    assert!(matches!(renamed, Err(Error::Busy)), "{renamed:?}");
    let moved = while_held(&held.root, "signoff.lock", || {
        move_item(&held.root, &held.list, &held.docs, &held.me)
    });
    assert!(matches!(moved, Err(Error::Busy)), "{moved:?}");
    assert!(held.list.exists());
    assert!(signed(&held, &held.list));
    assert!(list_is_locked(&held.root, &held.list));
    let moved = move_item(&held.root, &held.list, &held.docs, &held.me).unwrap();
    assert!(list_is_locked(&held.root, &moved));
}

#[test]
fn an_item_whose_tags_cannot_follow_stays_where_it_is() {
    let held = held();
    let tag = save_project_tag(&held.root, &held.me, None, "Bank", "", 0).unwrap();
    let ids = [tag.tags[0].id];
    set_file_tags(&held.root, &held.list, &ids, None, &held.me).unwrap();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    let renamed = while_held(&held.root, "project.lock", || {
        rename_item(&held.root, &held.list, "Plan", &held.me)
    });
    assert!(matches!(renamed, Err(Error::Busy)), "{renamed:?}");
    assert!(held.list.exists() && signed(&held, &held.list));
    let tagged = |path: &Path| {
        let tags = load_project(&held.root).unwrap().state.file_tags;
        tags.get(&key(&held.root, path)).cloned()
    };
    assert_eq!(tagged(&held.list), Some(ids.to_vec()));
    let renamed = rename_item(&held.root, &held.list, "Plan", &held.me).unwrap();
    assert_eq!(tagged(&renamed), Some(ids.to_vec()));
}

#[test]
fn a_deleted_checklists_signoffs_are_not_lost_or_passed_on() {
    let held = held();
    let list = create_checklist(&held.root, &held.docs, "Extra", &held.me).unwrap();
    set_sign_mark(&held.root, &list, &held.me, "preparer", true).unwrap();
    let bytes = fs::read(&list).unwrap();
    fs::remove_file(&list).unwrap();
    let noted = while_held(&held.root, "signoff.lock", || {
        note_deleted(&held.root, &list, &held.me).map(|_| ())
    });
    assert!(matches!(noted, Err(Error::Busy)), "{noted:?}");
    // Undoing the delete finds it signed as it was.
    fs::write(&list, bytes).unwrap();
    assert!(list_is_locked(&held.root, &list));
    fs::remove_file(&list).unwrap();
    // Nothing new comes under its name while the old sign-off cannot be taken off.
    let made = while_held(&held.root, "signoff.lock", || {
        create_checklist(&held.root, &held.docs, "Extra", &held.me)
    });
    assert!(matches!(made, Err(Error::Busy)), "{made:?}");
    let made = create_checklist(&held.root, &held.docs, "Extra", &held.me).unwrap();
    assert_eq!(made, list);
    assert!(!list_is_locked(&held.root, &made));
}

#[test]
fn signoffs_that_cannot_be_read_lock_every_checklist() {
    let held = held();
    fs::write(held.root.join(DATA_DIR).join("signoff.json"), "{ broken").unwrap();
    assert!(locked_lists(&held.root).is_err());
    assert!(list_is_locked(&held.root, &held.list));
}

#[test]
fn only_the_one_who_may_not_archive_is_told_so() {
    let held = held_with(|policies| policies.archive_anyone = false);
    let refused = archive_project(&held.root, &held.other);
    assert!(matches!(refused, Err(Error::ArchiveRefused)), "{refused:?}");
    let stranger = archive_project(&held.root, &person("nikos", "NI"));
    assert!(matches!(stranger, Err(Error::NotMember)), "{stranger:?}");
}

#[test]
fn a_step_is_complete_only_with_an_answer() {
    let held = held();
    add_step(&held.list, None, &held.me).unwrap();
    let step = load_checklist(&held.list).unwrap().groups[0].steps[0].clone();
    let save = |value: Option<AnswerValue>, complete| {
        let now = load_checklist(&held.list).unwrap();
        let patch = StepPatch {
            step_id: step.id.clone(),
            expected_revision: now.step(&step.id).unwrap().answer.revision,
            value,
            comment: String::new(),
            complete,
        };
        save_answers(&held.list, &[patch], &held.me).map(|_| ())
    };
    let kind = |kind| {
        update_step(&held.list, &step.id, "S", "Say", kind, &held.me).unwrap();
    };
    kind(AnswerType::YesNo);
    assert!(matches!(save(None, true), Err(Error::AnswerMissing)));
    kind(AnswerType::Text);
    let blank = Some(AnswerValue::Text(" \n".into()));
    assert!(matches!(save(blank, true), Err(Error::AnswerMissing)));
    save(Some(AnswerValue::Text("Done".into())), true).unwrap();
}

// Capitals that change outside of Slide

/// Gives `path` another name with no more than other capitals, as the Explorer does.
#[cfg(windows)]
fn recase(path: &Path, name: &str) -> PathBuf {
    let now = path.with_file_name(name);
    fs::rename(path, &now).unwrap();
    now
}

#[cfg(windows)]
#[test]
fn what_is_signed_stays_signed_when_its_capitals_change_outside_slide() {
    let held = held();
    let path = file(&held, "a.txt", "here");
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    assert!(signed(&held, &path) && signed(&held, &held.list));
    // Back and forth: each time counts.
    for (file_name, list_name) in [
        ("A.TXT", "PLANNING.list"),
        ("a.txt", "Planning.list"),
        ("A.TXT", "planning.list"),
    ] {
        let path = recase(&path, file_name);
        let list = recase(&held.list, list_name);
        adopt_dropped_lists(&held.root).unwrap();
        arke_project::stamp_new_files(&held.root, &held.other);
        assert!(signed(&held, &path), "{file_name}");
        assert!(signed(&held, &list), "{list_name}");
        let signs = load_signoffs(&held.root);
        assert_eq!(signs.len(), 2);
        assert!(signs.contains_key(&key(&held.root, &path)));
        assert!(
            locked_lists(&held.root)
                .unwrap()
                .contains(&key(&held.root, &list))
        );
    }
    assert!(missing_files(&held.root).is_empty());
    let history = load_history(&held.root).unwrap();
    let told = |action: &str, target: &str| {
        let is_it = |event: &&arke_project::HistoryEvent| {
            event.action == action && event.target == key(&held.root, &held.docs.join(target))
        };
        history.iter().filter(is_it).count()
    };
    assert_eq!(told("rename", "A.TXT"), 2);
    assert_eq!(told("found", "A.TXT"), 0, "it is no new file");
}

#[cfg(windows)]
#[test]
fn a_scan_follows_other_capitals_of_a_folder_with_all_that_is_known_of_it() {
    let held = held();
    save_project_tag(&held.root, &held.me, None, "Late", "", 0).unwrap();
    let tag = load_project(&held.root).unwrap().state.tags[0].id;
    let folder = held.docs.join("Planning");
    let (b, a) = (folder.join("b.txt"), folder.join("a.txt"));
    fs::write(&a, "a").unwrap();
    fs::write(&b, "b").unwrap();
    arke_project::stamp_new_files(&held.root, &held.me);
    place_item(&held.root, &b, &folder, Some(&a), &held.me).unwrap();
    set_file_tags(&held.root, &b, &[tag], None, &held.me).unwrap();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    set_sign_mark(&held.root, &folder, &held.me, "preparer", true).unwrap();
    unlock_checklist(&held.list, "again", &held.me).unwrap();

    let folder = recase(&folder, "PLANNING");
    let list = folder.join("Planning.list");
    let now = scan_integrity(&held.root);
    assert!(now.contains_key(&key(&held.root, &list)));
    let signs = load_signoffs(&held.root);
    assert!(signs.contains_key(&key(&held.root, &list)));
    assert!(signs.contains_key(&key(&held.root, &folder)));
    assert!(!list_is_locked(&held.root, &list), "it was unlocked");
    let state = load_project(&held.root).unwrap().state;
    let tags = state.file_tags.get(&key(&held.root, &folder.join("b.txt")));
    assert_eq!(tags, Some(&vec![tag]));
    let tree = list_tree(&held.root).unwrap();
    let planning = tree.children.iter().find(|item| item.name == "PLANNING");
    let names: Vec<String> = planning
        .unwrap()
        .children
        .iter()
        .map(|item| item.name.clone())
        .collect();
    assert_eq!(names, ["Planning.list", "b.txt", "a.txt"]);
    let history = load_history(&held.root).unwrap();
    let renamed: Vec<_> = history
        .iter()
        .filter(|event| event.action == "rename")
        .collect();
    assert_eq!(renamed.len(), 1, "the folder once: {renamed:?}");
    assert_eq!(renamed[0].target, key(&held.root, &folder));
}

#[cfg(windows)]
#[test]
fn signs_under_both_names_are_all_kept() {
    let held = held();
    let path = file(&held, "a.txt", "here");
    set_sign_mark(&held.root, &path, &held.me, "preparer", true).unwrap();
    let file = held.root.join(DATA_DIR).join("signoff.json");
    let text = fs::read_to_string(&file).unwrap();
    let mut signs: serde_json::Value = serde_json::from_str(&text).unwrap();
    let was = key(&held.root, &path);
    let path = recase(&path, "A.txt");
    let mut mine = signs["items"][&was].clone();
    let mark = if mine.is_array() {
        &mut mine[0]
    } else {
        &mut mine
    };
    mark["account"] = held.other.account.clone().into();
    signs["items"][key(&held.root, &path)] = mine;
    fs::write(&file, signs.to_string()).unwrap();
    adopt_dropped_lists(&held.root).unwrap();
    let signs = load_signoffs(&held.root);
    assert_eq!(signs.len(), 1);
    let accounts: Vec<_> = signs[&key(&held.root, &path)]
        .iter()
        .map(|mark| mark.account.clone())
        .collect();
    assert_eq!(accounts, [held.other.account, held.me.account]);
}

// Second versions that a sync service kept

#[test]
fn a_conflicted_copy_is_left_as_it_is_and_counts_for_nothing() {
    let held = held();
    add_step(&held.list, None, &held.me).unwrap();
    comment(&held.list, "ours", &held.me).unwrap();
    let copy = held.list.with_file_name("Planning-DESKTOP-AB12CDE.list");
    fs::copy(&held.list, &copy).unwrap();
    // Somebody else went on in it on another PC.
    let text = fs::read_to_string(&copy).unwrap();
    fs::write(&copy, text.replace("ours", "theirs")).unwrap();
    let before = fs::read(&copy).unwrap();

    adopt_dropped_lists(&held.root).unwrap();
    arke_project::stamp_new_files(&held.root, &held.me);
    assert_eq!(fs::read(&copy).unwrap(), before, "nothing is changed in it");
    assert_eq!(
        arke_project::conflict_of(&copy).as_deref(),
        Some(held.list.as_path())
    );
    let lists = arke_project::list_checklists(&held.root);
    assert!(lists.iter().all(|(path, _)| *path != copy));
    assert!(lists.iter().any(|(path, _)| *path == held.list));

    let refused = |done: Result<(), Error>| matches!(done, Err(Error::ConflictedCopy(_)));
    assert!(refused(comment(&copy, "more", &held.me)));
    let sign = set_sign_mark(&held.root, &copy, &held.me, "preparer", true);
    assert!(refused(sign.map(|_| ())));
    comment(&held.list, "ours", &held.me).unwrap();

    let (first, second) = (
        load_checklist(&held.list).unwrap(),
        load_checklist(&copy).unwrap(),
    );
    let found = arke_project::compare_versions(&first, &second);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].what, arke_project::Differs::Comment);
    assert_eq!(
        (found[0].first.as_str(), found[0].second.as_str()),
        ("ours", "theirs")
    );

    // Nobody could tell them apart if the first one went away.
    let moved = rename_item(&held.root, &held.list, "Plan", &held.me);
    assert!(matches!(moved, Err(Error::HasConflictedCopy(_))));
    let moved = move_item(&held.root, &held.list, &held.docs, &held.me);
    assert!(matches!(moved, Err(Error::HasConflictedCopy(_))));

    // Under a name of its own it is a checklist like any other.
    let own = rename_item(&held.root, &copy, "From the other PC", &held.me).unwrap();
    adopt_dropped_lists(&held.root).unwrap();
    let lists = arke_project::list_checklists(&held.root);
    assert!(lists.iter().any(|(path, _)| *path == own));
    assert_ne!(load_checklist(&own).unwrap().id, first.id);
    assert_eq!(load_checklist(&held.list).unwrap(), first);
}

#[test]
fn only_the_same_checklist_is_a_copy_by_a_name_that_people_give_too() {
    let held = held();
    let other = create_checklist(
        &held.root,
        &held.docs.join("Planning"),
        "Planning-PART-B",
        &held.me,
    )
    .unwrap();
    assert!(arke_project::conflict_of(&other).is_none());
    let copy = held.list.with_file_name("Planning-ACC01.list");
    fs::copy(&held.list, &copy).unwrap();
    assert!(arke_project::conflict_of(&copy).is_some());
    fs::remove_file(&held.list).unwrap();
    assert!(
        arke_project::conflict_of(&copy).is_none(),
        "without the first one it is the checklist"
    );
}

#[test]
fn second_versions_of_the_projects_own_files_are_named() {
    let held = held();
    set_sign_mark(&held.root, &held.list, &held.me, "preparer", true).unwrap();
    assert!(arke_project::conflicted_records(&held.root).is_empty());
    let data = held.root.join(DATA_DIR);
    let copy = data.join("signoff-ACC01.json");
    fs::copy(data.join("signoff.json"), &copy).unwrap();
    assert_eq!(arke_project::conflicted_records(&held.root), [copy]);
}

#[test]
fn the_comparison_tells_steps_answers_and_cells() {
    use arke_project::Differs;
    let held = held();
    add_step(&held.list, None, &held.me).unwrap();
    arke_project::add_table_step(&held.list, None, 2, 2, &held.me).unwrap();
    let first = load_checklist(&held.list).unwrap();
    let mut second = first.clone();
    let steps = &mut second.groups[0].steps;
    let gone = steps.remove(0);
    steps.sort_by_key(|step| step.table.is_some());
    steps[0].answer.value = Some(AnswerValue::Choice("yes".into()));
    steps[0].answer.complete = true;
    steps[0].answer.completed_by = Some("eleni".into());
    steps[0].answer.initials = Some("EL".into());
    let table = steps.last_mut().unwrap().table.as_mut().unwrap();
    let column = table.columns[1].id.clone();
    table.rows[1].cells.entry(column).or_default().text = "12".into();
    let mut more = gone;
    more.id = "new".into();
    steps.push(more);
    let found = arke_project::compare_versions(&first, &second);
    let what: Vec<_> = found.iter().map(|one| one.what.clone()).collect();
    assert_eq!(
        what,
        [
            Differs::Missing,
            Differs::Answer,
            Differs::Complete,
            Differs::Cell("B2".into()),
            Differs::Missing
        ]
    );
    assert_eq!(found[1].second, "yes");
    assert_eq!(found[2].second, "eleni (EL)");
    assert!(found[0].second.is_empty() && found[4].first.is_empty());
    assert!(arke_project::compare_versions(&first, &first).is_empty());
}

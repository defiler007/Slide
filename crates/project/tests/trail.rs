// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a reviewer may expect of sign-offs, locks, roles and history: that they say who did what, and
//! that nothing changes without a word of it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, CellId, Checklist, DATA_DIR, Error, HISTORY_DIR, Hidden,
    HistoryEvent, HowChanged, ItemIntegrity, NumberStyle, ProjectPolicies, Role, Step, StepPatch,
    TableEdit, add_step, add_table_step, adopt_dropped_lists, approve_member, archive_project,
    check_leaving, copy_checklist, create_checklist, create_file, create_folder, create_project,
    delete_item, docs_dir, edit_table, list_checklists, list_is_locked, load_checklist,
    load_project, move_item, note_deleted, note_project_open, read_list, rename_item, request_role,
    reseal_project_opens, save_answers, save_setup, save_sign_rules, scan_integrity,
    set_member_role, set_sign_mark, stamp_new_files, unlock_checklist, update_step,
};

fn person(account: &str, initials: &str) -> Actor {
    Actor {
        account: format!("OFFICE\\{account}"),
        name: account.into(),
        initials: initials.into(),
    }
}

/// A project of Maria, an administrator, with Eleni, a reviewer.
struct Held {
    _dir: tempfile::TempDir,
    root: PathBuf,
    docs: PathBuf,
    list: PathBuf,
    maria: Actor,
    eleni: Actor,
}

fn held_with(role: Role, change: impl FnOnce(&mut ProjectPolicies)) -> Held {
    let dir = tempfile::tempdir().unwrap();
    let (maria, eleni) = (person("maria", "MA"), person("eleni", "EL"));
    let root = create_project(dir.path(), "Client", &maria).unwrap().root;
    let mut policies = ProjectPolicies::default();
    change(&mut policies);
    save_setup(&root, &maria, policies).unwrap();
    request_role(&root, &eleni, role).unwrap();
    approve_member(&root, &maria, &eleni.account).unwrap();
    let docs = docs_dir(&root);
    Held {
        list: docs.join("Planning").join("Planning.list"),
        _dir: dir,
        root,
        docs,
        maria,
        eleni,
    }
}

fn held() -> Held {
    held_with(Role::Reviewer, |_| {})
}

impl Held {
    fn sign(&self, path: &Path, who: &Actor, role: &str) -> Result<(), Error> {
        set_sign_mark(&self.root, path, who, role, true).map(|_| ())
    }

    fn mark(&self, path: &Path) -> Option<ItemIntegrity> {
        scan_integrity(&self.root).remove(&self.key(path))
    }

    fn is_signed(&self, path: &Path) -> bool {
        matches!(self.mark(path), Some(ItemIntegrity::Signed(_)))
    }

    fn is_altered(&self, path: &Path) -> bool {
        matches!(self.mark(path), Some(ItemIntegrity::Altered { .. }))
    }

    fn key(&self, path: &Path) -> String {
        let key = path.strip_prefix(&self.root).unwrap();
        key.to_string_lossy().replace('\\', "/")
    }

    /// The files of the history.
    fn lines(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(self.data(HISTORY_DIR)).unwrap().flatten();
        files.map(|file| file.path()).collect()
    }

    /// What was written in the history since it had the files `before`.
    fn since(&self, before: &[PathBuf]) -> String {
        let new = self
            .lines()
            .into_iter()
            .filter(|file| !before.contains(file));
        let read = |file: PathBuf| -> HistoryEvent {
            serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
        };
        new.map(read)
            .map(|event| [event.action, event.target, event.detail].join(" "))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn data(&self, name: &str) -> PathBuf {
        self.root.join(DATA_DIR).join(name)
    }
}

fn comment(list: &Path, at: usize, text: &str, who: &Actor) -> Result<(), Error> {
    let held = load_checklist(list)?;
    let steps: Vec<&Step> = held.groups.iter().flat_map(|group| &group.steps).collect();
    let patch = StepPatch {
        step_id: steps[at].id.clone(),
        expected_revision: steps[at].answer.revision,
        value: steps[at].answer.value.clone(),
        comment: text.into(),
        complete: steps[at].answer.complete,
    };
    save_answers(list, &[patch], who).map(|_| ())
}

fn answer(list: &Path, step: &str, yes: bool, complete: bool, who: &Actor) {
    let held = load_checklist(list).unwrap();
    let patch = StepPatch {
        step_id: step.into(),
        expected_revision: held.step(step).unwrap().answer.revision,
        value: Some(AnswerValue::Choice(if yes { "yes" } else { "no" }.into())),
        comment: String::new(),
        complete,
    };
    save_answers(list, &[patch], who).unwrap();
}

/// As with Notepad.
fn write_outside(path: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains(from), "{from} is in {}", path.display());
    fs::write(path, text.replace(from, to)).unwrap();
}

// Sign-offs and what they are about

/// A checklist `Sums` with a formula about the checklist `Loans`.
fn sums(held: &Held) -> (PathBuf, PathBuf) {
    let table = |title: &str, code: &str| {
        let path = create_checklist(&held.root, &held.docs, title, &held.maria).unwrap();
        let made = add_table_step(&path, None, 2, 2, &held.maria).unwrap();
        let step = made.groups.last().unwrap().steps.last().unwrap();
        update_step(&path, &step.id, code, "Work", step.answer_type, &held.maria).unwrap();
        path
    };
    let (loans, sums) = (table("Loans", "LOA"), table("Sums", "SUM"));
    write_cell(held, &loans, "10");
    write_cell(held, &sums, "=LOA!A1*2");
    (loans, sums)
}

fn table_of(path: &Path) -> (Step, CellId) {
    let list = load_checklist(path).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    let step = steps.find(|step| step.answer_type == AnswerType::Table);
    let step = step.unwrap().clone();
    let grid = step.grid(step.answer.value.as_ref()).unwrap();
    let cell = grid.rows[0].cells[0].id.clone();
    (step, cell)
}

fn all(held: &Held) -> Vec<Checklist> {
    let lists = list_checklists(&held.root).into_iter();
    lists.map(|(_, list)| list).collect()
}

fn write_cell(held: &Held, path: &Path, typed: &str) {
    let (step, cell) = table_of(path);
    let style = NumberStyle::default();
    let text = if typed.starts_with('=') {
        let lists = all(held);
        let book = Book::of_lists(&lists);
        book.read(&step.id, &cell, typed, &style).unwrap()
    } else {
        style.stored(typed, None)
    };
    let edit = TableEdit::Write(vec![(cell, text)]);
    edit_table(path, &step.id, &[edit], &held.maria).unwrap();
}

fn shown(held: &Held, path: &Path) -> String {
    let (step, cell) = table_of(path);
    let results = Book::of_lists(&all(held)).work_out(&[&step.id], &Hidden::default());
    let figure = results.figure(&step.id, &cell).unwrap();
    figure.shown(None, &NumberStyle::default())
}

#[test]
fn a_reviewer_does_not_stand_for_results_that_came_after_the_sign_off() {
    let held = held();
    let (loans, sums) = sums(&held);
    held.sign(&sums, &held.maria, "preparer").unwrap();
    held.sign(&sums, &held.eleni, "reviewer").unwrap();
    assert_eq!(shown(&held, &sums), "20", "what Eleni reviewed");
    unlock_checklist(&sums, "", &held.maria).unwrap();
    write_cell(&held, &loans, "500");
    held.sign(&sums, &held.maria, "preparer").unwrap();
    assert_eq!(shown(&held, &sums), "1000");
    assert!(
        matches!(
            held.mark(&sums),
            Some(ItemIntegrity::AlteredAfterSignOff { sign, .. }) if sign.name == "eleni"
        ),
        "Eleni reviewed 20, and is shown to have signed 1000"
    );
}

#[test]
fn an_unlocked_checklist_with_other_results_is_not_shown_as_signed() {
    let held = held();
    let (loans, sums) = sums(&held);
    held.sign(&sums, &held.maria, "preparer").unwrap();
    unlock_checklist(&sums, "", &held.maria).unwrap();
    write_cell(&held, &loans, "500");
    assert_eq!(shown(&held, &sums), "1000");
    assert!(!held.is_signed(&sums), "signed with 20, shown with 1000");
}

#[test]
fn a_new_file_name_changes_nothing_in_a_signed_checklist() {
    // A preparer may move and rename, but not edit checklists.
    let held = held_with(Role::Preparer, |_| {});
    held.sign(&held.list, &held.maria, "preparer").unwrap();
    let was = read_list(&held.list).unwrap();
    let path = rename_item(&held.root, &held.list, "No work needed", &held.eleni).unwrap();
    let now = read_list(&path).unwrap();
    assert!(held.is_signed(&path));
    assert_eq!(was.title, now.title, "the signed title");
    let titles = |list: &Checklist| -> Vec<String> {
        list.groups
            .iter()
            .map(|group| group.title.clone())
            .collect()
    };
    assert_eq!(titles(&was), titles(&now), "the signed headings");
}

#[test]
fn who_signed_the_results_of_now_still_does() {
    let held = held();
    let (loans, sums) = sums(&held);
    held.sign(&sums, &held.eleni, "reviewer").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    // Once the same results are back they are signed again, without anyone doing it.
    unlock_checklist(&sums, "", &held.maria).unwrap();
    write_cell(&held, &loans, "500");
    assert!(!held.is_signed(&sums));
    write_cell(&held, &loans, "10");
    assert!(held.is_signed(&sums));

    write_cell(&held, &loans, "500");
    held.sign(&sums, &held.maria, "preparer").unwrap();
    held.sign(&sums, &held.maria, "partner").unwrap();
    assert!(!held.is_signed(&sums));
    let mut policies = load_project(&held.root).unwrap().state.policies;
    policies.warn_after_sign_off = false;
    save_setup(&held.root, &held.maria, policies.clone()).unwrap();
    assert!(
        matches!(held.mark(&sums), Some(ItemIntegrity::Signed(sign)) if sign.name == "maria"),
        "without the warning, only the sign-off of other results ends"
    );
    set_sign_mark(&held.root, &sums, &held.maria, "partner", false).unwrap();
    set_sign_mark(&held.root, &sums, &held.maria, "preparer", false).unwrap();
    assert_eq!(held.mark(&sums), Some(ItemIntegrity::Clean));

    // Nor is it reviewed after that until Eleni looks at it again.
    policies.warn_after_sign_off = true;
    save_setup(&held.root, &held.maria, policies).unwrap();
    assert!(!held.is_signed(&sums));
    held.sign(&sums, &held.eleni, "reviewer").unwrap();
    assert!(held.is_signed(&sums));
}

#[test]
fn nobody_reviews_what_was_prepared_with_other_results() {
    let held = held_with(Role::Reviewer, |policies| {
        policies.sign_off_order_matters = true;
    });
    let (loans, sums) = sums(&held);
    held.sign(&sums, &held.maria, "preparer").unwrap();
    unlock_checklist(&sums, "", &held.maria).unwrap();
    write_cell(&held, &loans, "500");
    let refused = held.sign(&sums, &held.eleni, "reviewer");
    assert!(matches!(refused, Err(Error::PreparerFirst)));
    held.sign(&sums, &held.maria, "preparer").unwrap();
    held.sign(&sums, &held.eleni, "reviewer").unwrap();
}

// Changes nobody is told of

#[test]
fn a_save_does_not_cover_a_change_from_outside() {
    let held = held();
    add_step(&held.list, None, &held.maria).unwrap();
    comment(&held.list, 0, "two invoices are missing", &held.maria).unwrap();
    let before = held.lines();
    write_outside(&held.list, "two invoices are missing", "all is well");
    assert!(held.is_altered(&held.list));
    comment(&held.list, 1, "another step", &held.eleni).unwrap();
    let told = held.since(&before);
    assert!(
        held.is_altered(&held.list) || told.contains("outside"),
        "the save of another step took the warning away: {told}"
    );
}

#[test]
fn a_sign_off_does_not_cover_a_change_from_outside() {
    let held = held();
    comment(&held.list, 0, "two invoices are missing", &held.maria).unwrap();
    let before = held.lines();
    write_outside(&held.list, "two invoices are missing", "all is well");
    assert!(held.is_altered(&held.list));
    let signed = held.sign(&held.list, &held.eleni, "reviewer");
    let told = held.since(&before);
    assert!(
        signed.is_err() || !held.is_signed(&held.list) || told.contains("outside"),
        "signing took the warning away: {told}"
    );
}

#[test]
fn a_change_is_not_put_on_who_only_looked() {
    let held = held();
    let path = held.docs.join("bank.txt");
    fs::write(&path, "1,000").unwrap();
    stamp_new_files(&held.root, &held.maria);
    held.sign(&path, &held.maria, "preparer").unwrap();
    // Eleni opens it from the project to read it. Somebody changes it from Explorer.
    note_project_open(&held.root, &path, &held.eleni);
    fs::write(&path, "9,000").unwrap();
    reseal_project_opens(&held.root, &held.eleni);
    let Some(ItemIntegrity::AlteredAfterSignOff { how, .. }) = held.mark(&path) else {
        panic!("the change shows");
    };
    assert_eq!(how, HowChanged::WhileOpen, "nobody knows that it was her");
}

#[test]
fn a_change_of_a_file_that_someone_has_open_is_in_the_history() {
    let held = held();
    let path = held.docs.join("bank.txt");
    fs::write(&path, "1,000").unwrap();
    stamp_new_files(&held.root, &held.maria);
    let before = held.lines();
    note_project_open(&held.root, &path, &held.eleni);
    fs::write(&path, "9,000").unwrap();
    let noticed = held.is_altered(&path);
    reseal_project_opens(&held.root, &held.eleni);
    assert!(
        noticed || held.is_altered(&path) || held.since(&before).contains("bank"),
        "nothing says that it changed"
    );
}

#[test]
fn a_file_put_in_with_explorer_is_in_the_history() {
    let held = held();
    let before = held.lines();
    fs::write(held.docs.join("evidence.txt"), "made up").unwrap();
    adopt_dropped_lists(&held.root).unwrap();
    stamp_new_files(&held.root, &held.eleni);
    assert!(held.since(&before).contains("evidence.txt"));
}

#[test]
fn a_checklist_put_in_from_another_project_brings_no_completion_marks() {
    let (held, other) = (held(), held());
    let _ = scan_integrity(&held.root);
    let step = load_checklist(&other.list).unwrap().groups[0].steps[0]
        .id
        .clone();
    answer(&other.list, &step, true, true, &other.maria);
    let here = held.docs.join("Dropped.list");
    fs::copy(&other.list, &here).unwrap();
    // The two are not the same project, so this id is not in here yet.
    write_outside(&here, &load_checklist(&other.list).unwrap().id, "elsewhere");
    let before = held.lines();
    adopt_dropped_lists(&held.root).unwrap();
    stamp_new_files(&held.root, &held.eleni);
    let list = load_checklist(&here).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    assert!(
        steps.all(|step| !step.answer.complete) && held.since(&before).contains("Dropped"),
        "it says that Maria completed steps in this project"
    );
}

#[test]
fn a_checklist_moved_or_copied_in_explorer_is_told_from_one_of_another_project() {
    let held = held();
    let _ = scan_integrity(&held.root);
    let first = |path: &Path| load_checklist(path).unwrap().groups[0].steps[0].clone();
    answer(&held.list, &first(&held.list).id, true, true, &held.maria);
    let moved = held.docs.join("Moved.list");
    fs::rename(&held.list, &moved).unwrap();
    let before = held.lines();
    let notice = || {
        adopt_dropped_lists(&held.root).unwrap();
        stamp_new_files(&held.root, &held.eleni);
    };
    notice();
    let by = first(&moved).answer.completed_account;
    assert_eq!(by.as_deref(), Some("OFFICE\\maria"));
    assert!(held.since(&before).contains("Moved.list"));

    let copy = held.docs.join("Copy.list");
    fs::copy(&moved, &copy).unwrap();
    let before = held.lines();
    notice();
    assert!(first(&moved).answer.complete && !first(&copy).answer.complete);
    let told = held.since(&before);
    assert!(told.contains("Copy.list"), "{told}");
    let before = held.lines();
    notice();
    assert_eq!(held.since(&before), "", "nothing is new");
}

#[test]
fn many_new_files_in_a_folder_have_one_line_together() {
    let held = held();
    let _ = scan_integrity(&held.root);
    let folder = held.docs.join("Bank");
    fs::create_dir(&folder).unwrap();
    for n in 0..30 {
        fs::write(folder.join(format!("{n}.txt")), "text").unwrap();
    }
    let before = held.lines();
    stamp_new_files(&held.root, &held.eleni);
    let told = held.since(&before);
    assert!(
        told.lines().count() == 1 && told.contains("Bank") && told.contains("30"),
        "{told}"
    );
}

#[test]
fn a_change_from_outside_is_told_once() {
    let held = held();
    let path = create_file(&held.root, &held.docs, "bank.txt", b"1,000", &held.maria).unwrap();
    fs::write(&path, "9,000").unwrap();
    let before = held.lines();
    held.sign(&path, &held.maria, "preparer").unwrap();
    held.sign(&path, &held.eleni, "reviewer").unwrap();
    let told = held.since(&before);
    assert_eq!(
        told.matches("outside").count(),
        2,
        "its action and detail: {told}"
    );
    // In a folder that is signed too.
    let other = held.docs.join("Fieldwork");
    let path = create_file(&held.root, &other, "cash.txt", b"1", &held.maria).unwrap();
    fs::write(&path, "22").unwrap();
    let before = held.lines();
    held.sign(&other, &held.maria, "preparer").unwrap();
    assert!(held.since(&before).contains("cash.txt"));
}

#[test]
fn a_sign_off_does_not_go_without_a_word() {
    let held = held();
    let path = create_file(&held.root, &held.docs, "bank.txt", b"1,000", &held.maria).unwrap();
    held.sign(&path, &held.maria, "preparer").unwrap();
    let before = held.lines();
    fs::remove_file(&path).unwrap();
    create_file(&held.root, &held.docs, "bank.txt", b"9,000", &held.eleni).unwrap();
    let told = held.since(&before);
    assert!(
        held.mark(&path) != Some(ItemIntegrity::Clean) || told.contains("sign"),
        "the signed file was replaced, and only this is told: {told}"
    );
}

// Who it was

#[test]
fn a_sign_off_has_the_name_that_the_project_knows() {
    let held = held();
    // Eleni types another name in her settings.
    let posing = Actor {
        name: held.maria.name.clone(),
        initials: held.maria.initials.clone(),
        ..held.eleni.clone()
    };
    let signed = held.sign(&held.list, &posing, "reviewer");
    let marks = arke_project::load_signoffs(&held.root);
    let names: Vec<_> = marks.values().flatten().map(|mark| &mark.name).collect();
    assert!(
        signed.is_err() || names == ["eleni"],
        "it says that {names:?} reviewed it"
    );
}

#[test]
fn a_step_is_completed_in_the_name_that_the_project_knows() {
    let held = held();
    let posing = Actor {
        name: held.maria.name.clone(),
        initials: held.maria.initials.clone(),
        ..held.eleni.clone()
    };
    let step = load_checklist(&held.list).unwrap().groups[0].steps[0]
        .id
        .clone();
    answer(&held.list, &step, true, true, &posing);
    let list = load_checklist(&held.list).unwrap();
    let by = list.step(&step).unwrap().answer.completed_by.clone();
    assert_eq!(by.as_deref(), Some("eleni"));
}

/// What the test below starts once more, as someone else.
#[test]
fn says_who_it_runs_as() {
    if let Some(to) = std::env::var_os("SLIDE_TEST_SAY_WHO") {
        fs::write(to, arke_project::account_name()).unwrap();
    }
}

#[cfg(windows)]
#[test]
fn who_someone_is_cannot_be_typed() {
    let dir = tempfile::tempdir().unwrap();
    let told = dir.path().join("who.txt");
    // In a command window: set USERNAME=partner, and then slide.exe.
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "says_who_it_runs_as"])
        .env("SLIDE_TEST_SAY_WHO", &told)
        .env("USERDOMAIN", "OFFICE")
        .env("USERNAME", "partner")
        .output()
        .unwrap();
    assert!(run.status.success());
    assert_ne!(fs::read_to_string(&told).unwrap(), "OFFICE\\partner");
}

#[cfg(windows)]
#[test]
fn the_account_is_written_as_windows_has_it() {
    let asked = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32\\whoami.exe");
    let asked = std::process::Command::new(asked).output().unwrap();
    let asked = String::from_utf8_lossy(&asked.stdout).trim().to_lowercase();
    assert_eq!(arke_project::account_name().to_lowercase(), asked);
}

// Ways round the rules of a project

#[test]
fn a_signed_checklist_is_not_opened_without_the_reason_that_is_asked_for() {
    let held = held_with(Role::Reviewer, |policies| {
        policies.unlock_needs_reason = true;
    });
    held.sign(&held.list, &held.maria, "preparer").unwrap();
    assert!(matches!(
        unlock_checklist(&held.list, "", &held.maria),
        Err(Error::ReasonRequired)
    ));
    let cleared = set_sign_mark(&held.root, &held.list, &held.maria, "preparer", false);
    assert!(
        cleared.is_err() || list_is_locked(&held.root, &held.list),
        "clearing the sign-off opened it, and nobody was asked why"
    );
    unlock_checklist(&held.list, "a sum was wrong", &held.maria).unwrap();
    set_sign_mark(&held.root, &held.list, &held.maria, "preparer", false).unwrap();
    comment(&held.list, 0, "now it can be changed", &held.maria).unwrap();
}

#[test]
fn a_viewer_opens_no_signed_checklist() {
    let held = held();
    held.sign(&held.list, &held.eleni, "reviewer").unwrap();
    set_member_role(
        &held.root,
        &held.maria,
        &held.eleni.account,
        Some(Role::Viewer),
    )
    .unwrap();
    assert!(unlock_checklist(&held.list, "", &held.eleni).is_err());
    let _ = set_sign_mark(&held.root, &held.list, &held.eleni, "reviewer", false);
    assert!(list_is_locked(&held.root, &held.list));
}

#[test]
fn a_signed_checklist_is_not_deleted_as_if_it_were_not() {
    let held = held_with(Role::Preparer, |_| {});
    held.sign(&held.list, &held.maria, "partner").unwrap();
    let before = held.lines();
    let deleted = delete_item(&held.root, &held.list, &held.eleni);
    let told = held.since(&before);
    assert!(
        deleted.is_err() || told.contains("sign"),
        "a preparer deleted what the partner signed, and only this is told: {told}"
    );
}

#[test]
fn a_signed_document_does_not_leave_its_project() {
    let held = held();
    let path = create_file(&held.root, &held.docs, "bank.txt", b"1,000", &held.maria).unwrap();
    held.sign(&path, &held.maria, "preparer").unwrap();
    assert!(
        matches!(
            check_leaving(&held.root, &path, &held.eleni),
            Err(Error::SignedStays(_))
        ),
        "its sign-off stays behind and is lost"
    );
    let folder = create_folder(&held.root, &held.docs, "Bank", &held.maria).unwrap();
    let path = move_item(&held.root, &path, &folder, &held.maria).unwrap();
    let leaves = |path: &Path| check_leaving(&held.root, path, &held.eleni);
    assert!(leaves(&folder).is_err());
    set_sign_mark(&held.root, &path, &held.maria, "preparer", false).unwrap();
    leaves(&folder).unwrap();
    held.sign(&folder, &held.maria, "preparer").unwrap();
    assert!(leaves(&folder).is_err());
    leaves(&path).unwrap();
}

#[test]
fn a_copy_replaces_no_signed_checklist() {
    let held = held_with(Role::Viewer, |_| {});
    let other = create_checklist(&held.root, &held.docs, "Other", &held.maria).unwrap();
    held.sign(&held.list, &held.maria, "preparer").unwrap();
    let was = fs::read(&held.list).unwrap();
    let copied = copy_checklist(&other, &held.list, &held.eleni);
    assert!(
        copied.is_err() && fs::read(&held.list).unwrap() == was,
        "a viewer wrote over a signed checklist"
    );
}

#[test]
fn a_viewer_takes_no_sign_offs_away() {
    let held = held_with(Role::Viewer, |_| {});
    held.sign(&held.list, &held.maria, "preparer").unwrap();
    let noted = note_deleted(&held.root, &held.list, &held.eleni);
    assert!(
        noted.is_err() && list_is_locked(&held.root, &held.list),
        "it is still there, and its sign-offs are not"
    );
}

#[test]
fn an_archived_project_keeps_the_names_of_its_members() {
    let held = held();
    archive_project(&held.root, &held.maria).unwrap();
    let other = Actor {
        name: "Someone Else".into(),
        initials: "SE".into(),
        ..held.eleni.clone()
    };
    let _ = request_role(&held.root, &other, Role::Reviewer);
    let state = load_project(&held.root).unwrap().state;
    assert_eq!(state.member(&held.eleni.account).unwrap().name, "eleni");
}

// What the history says

#[test]
fn the_history_says_which_rules_of_the_project_changed() {
    let held = held();
    let state = load_project(&held.root).unwrap().state;
    let before = held.lines();
    let mut policies = state.policies;
    policies.warn_after_sign_off = false;
    policies.same_person_prepare_review = true;
    save_setup(&held.root, &held.maria, policies).unwrap();
    let told = held.since(&before);
    assert!(
        told.contains("warn") || told.contains("after sign-off"),
        "only this is told: {told}"
    );
}

#[test]
fn the_history_says_what_a_sign_off_role_was_called() {
    let held = held();
    held.sign(&held.list, &held.maria, "preparer").unwrap();
    let before = held.lines();
    let mut rules = load_project(&held.root).unwrap().state.sign_rules;
    // Every sign-off of a preparer is called that from now on.
    "Engagement partner".clone_into(&mut rules.roles[0].name);
    save_sign_rules(&held.root, &held.maria, rules).unwrap();
    let told = held.since(&before);
    assert!(
        told.contains("Preparer") && told.contains("Engagement partner"),
        "only this is told: {told}"
    );
}

#[test]
fn the_history_says_from_where_an_item_went() {
    let held = held();
    let before = held.lines();
    let path = rename_item(&held.root, &held.list, "Plan", &held.maria).unwrap();
    move_item(
        &held.root,
        &path,
        &held.docs.join("Completion"),
        &held.maria,
    )
    .unwrap();
    let told = held.since(&before);
    assert!(
        told.contains("Planning") && told.contains("Completion"),
        "only this is told: {told}"
    );
}

#[test]
fn nothing_is_signed_unlocked_or_allowed_that_the_history_cannot_tell() {
    let held = held();
    held.sign(&held.list, &held.maria, "preparer").unwrap();
    let folder = held.data(HISTORY_DIR);
    fs::rename(&folder, held.data("put aside")).unwrap();
    fs::write(&folder, "no folder").unwrap();
    let was = [held.data("signoff.json"), held.data("project.json")].map(|file| {
        let bytes = fs::read(&file).unwrap();
        (file, bytes)
    });
    let root = &held.root;
    let rules = load_project(root).unwrap().state.sign_rules;
    let eleni = &held.eleni.account;
    let refused = [
        unlock_checklist(&held.list, "", &held.eleni),
        held.sign(&held.list, &held.eleni, "reviewer"),
        set_sign_mark(root, &held.list, &held.maria, "preparer", false).map(|_| ()),
        save_sign_rules(root, &held.maria, rules).map(|_| ()),
        set_member_role(root, &held.maria, eleni, Some(Role::Admin)).map(|_| ()),
        set_member_role(root, &held.maria, eleni, None).map(|_| ()),
        archive_project(root, &held.maria).map(|_| ()),
    ];
    assert!(refused.iter().all(Result::is_err), "{refused:?}");
    for (file, bytes) in was {
        let same = fs::read(&file).unwrap() == bytes;
        assert!(same, "{} changed all the same", file.display());
    }
    assert!(list_is_locked(root, &held.list));
    let first = held.docs.join("Planning").join("Other.list");
    fs::copy(&held.list, &first).unwrap();
    assert!(held.sign(&first, &held.maria, "preparer").is_err());
    assert!(!list_is_locked(root, &first));
}

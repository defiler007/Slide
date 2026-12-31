// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A tag that is deleted leaves nothing behind but what is signed, and one that a project lacks
//! comes with what has it.

#![allow(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, Book, CellId, Checklist, Fault, Figure, Hidden, NumberStyle, ProjectState, RuleWhen,
    Step, StepRule, TableEdit, TagUses, add_table_step, adopt_dropped_lists, copy_item,
    create_checklist, create_project, delete_project_tag, docs_dir, edit_table, list_checklists,
    load_checklist, load_project, note_deleted, replace_table, restore_deleted, save_project_tag,
    set_cell_tags, set_file_tags, set_group_tags, set_sign_mark, set_step_rules, set_step_tags,
    stamp_new_files, tag_uses, unlock_checklist,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

fn state(root: &Path) -> ProjectState {
    load_project(root).unwrap().state
}

fn tag(root: &Path, name: &str, emoji: &str, color: u32) -> u64 {
    let state = save_project_tag(root, &me(), None, name, emoji, color).unwrap();
    state.tags.last().unwrap().id
}

fn step(list: &Path, ix: usize) -> Step {
    let list = load_checklist(list).unwrap();
    let mut steps = list.groups.into_iter().flat_map(|group| group.steps);
    steps.nth(ix).unwrap()
}

fn cell(list: &Path, row: usize, column: usize) -> CellId {
    let table = step(list, 1).table.unwrap();
    CellId::new(&table.rows[row].id, &table.columns[column].id)
}

fn write(list: &Path, row: usize, text: &str) {
    let write = TableEdit::Write(vec![(cell(list, row, 1), text.to_owned())]);
    edit_table(list, &step(list, 1).id, &[write], &me()).unwrap();
}

/// What the formula in the second column of the table comes to.
fn figure(root: &Path, list: &Path, row: usize) -> Figure {
    let all: Vec<Checklist> = list_checklists(root).into_iter().map(|it| it.1).collect();
    let id = step(list, 1).id;
    let results = Book::of_lists(&all).work_out(&[&id], &Hidden::default());
    results.figure(&id, &cell(list, row, 1)).unwrap().clone()
}

fn shown(root: &Path, list: &Path, row: usize) -> String {
    figure(root, list, row).shown(None, &NumberStyle::default())
}

/// A checklist with a step, and a table that has 5 with the tag `id` and adds up what has it.
fn list(root: &Path, title: &str, id: u64) -> PathBuf {
    let path = create_checklist(root, &docs_dir(root), title, &me()).unwrap();
    add_table_step(&path, None, 3, 3, &me()).unwrap();
    write(&path, 0, "5");
    let table = step(&path, 1).id;
    set_cell_tags(&path, &table, &[cell(&path, 0, 1)], &[id], None, &me()).unwrap();
    write(&path, 1, &format!("=SUMTAG(⟦#{id}⟧)"));
    path
}

#[test]
fn a_deleted_tag_goes_from_all_that_is_not_signed() {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let (keep, gone) = (tag(&root, "Keep", "", 1), tag(&root, "Gone", "", 1));
    let (open, signed) = (list(&root, "Open", gone), list(&root, "Signed", gone));
    let first = step(&open, 0).id;
    set_step_tags(&open, &[(first.clone(), vec![keep, gone])], None, &me()).unwrap();
    let group = load_checklist(&open).unwrap().groups[0].id.clone();
    set_group_tags(&open, &group, &[gone], None, &me()).unwrap();
    set_file_tags(&root, &open, &[gone], None, &me()).unwrap();
    set_file_tags(&root, &signed, &[keep, gone], None, &me()).unwrap();
    let rule = |tags: Vec<u64>, targets: Vec<String>| StepRule {
        id: String::new(),
        when: RuleWhen::Yes,
        targets,
        tags,
        cell: None,
        spots: Vec::new(),
    };
    let other = step(&open, 1).id;
    let rules = vec![
        rule(vec![gone], Vec::new()),
        rule(vec![keep, gone], Vec::new()),
        rule(vec![gone], vec![other]),
    ];
    // Hidden things have no tag, but nothing is answered here.
    set_step_rules(&open, &first, &[], rules, &me()).unwrap();
    set_sign_mark(&root, &signed, &me(), "preparer", true).unwrap();
    let bytes = fs::read(&signed).unwrap();
    assert_eq!(shown(&root, &open, 1), "10");
    assert_eq!(shown(&root, &signed, 1), "10");

    let all: Vec<Checklist> = list_checklists(&root).into_iter().map(|it| it.1).collect();
    let uses = tag_uses(&state(&root), &all.iter().collect::<Vec<_>>(), gone);
    let wanted = TagUses {
        items: 6,
        rules: 3,
        formulas: 2,
    };
    assert_eq!(uses, wanted);

    let after = delete_project_tag(&root, gone, &me()).unwrap();
    assert_eq!(after, state(&root));
    assert_eq!(
        after.tags.iter().map(|tag| tag.id).collect::<Vec<_>>(),
        [keep]
    );
    let tags: Vec<_> = after.file_tags.values().cloned().collect();
    assert_eq!(tags, [vec![keep]]);
    let now = step(&open, 0);
    assert_eq!(now.tags, [keep]);
    let rules: Vec<_> = now
        .rules
        .iter()
        .map(|it| (it.tags.len(), it.targets.len()))
        .collect();
    assert_eq!(rules, [(1, 0), (0, 1)], "one that hides nothing goes");
    assert!(load_checklist(&open).unwrap().groups[0].tags.is_empty());
    assert_eq!(figure(&root, &open, 1), Figure::Fault(Fault::TagGone));
    // The signed one is as it was, and says what went.
    assert_eq!(fs::read(&signed).unwrap(), bytes);
    assert_eq!(shown(&root, &signed, 1), "10");
    let all: Vec<Checklist> = list_checklists(&root).into_iter().map(|it| it.1).collect();
    let book = Book::of_lists(&all);
    let held = book
        .frozen(&step(&signed, 1).id, &cell(&signed, 1, 1))
        .unwrap();
    assert_eq!(held.lost[0].tag_name, "Gone");

    // Another tag does not get its number, or the signed cell would have that one.
    let next = tag(&root, "Next", "", 1);
    assert!(next > gone);
    delete_project_tag(&root, next, &me()).unwrap();
    assert!(tag(&root, "Next", "", 1) > next);
    // Twice is once.
    delete_project_tag(&root, gone, &me()).unwrap();
    // It is rid of it once it may be changed.
    unlock_checklist(&signed, "again", &me()).unwrap();
    assert_eq!(figure(&root, &signed, 1), Figure::Fault(Fault::TagGone));
    let table = step(&signed, 1).table.unwrap();
    assert!(
        table
            .rows
            .iter()
            .flat_map(|row| row.cells.values())
            .all(|cell| cell.tags.is_empty())
    );
}

#[test]
fn what_comes_from_another_project_brings_its_tags() {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let (cash, lost) = (
        tag(&root, "Cash", "💼", 0x11),
        tag(&root, "Lost", "🔥", 0x22),
    );
    let from = list(&root, "Work", lost);
    let first = step(&from, 0).id;
    set_step_tags(&from, &[(first, vec![cash])], None, &me()).unwrap();
    let on_file = tag(&root, "File", "📌", 0x33);
    tag(&root, "Unused", "", 1);
    set_file_tags(&root, &from, &[on_file], None, &me()).unwrap();
    let names = |root: &Path| -> Vec<(String, String, u32)> {
        let tags = state(root).tags.into_iter();
        tags.map(|tag| (tag.name, tag.emoji, tag.color)).collect()
    };
    let look = |name: &str, emoji: &str, color| (name.to_owned(), emoji.to_owned(), color);
    let own = look("cash", "", 1);
    let new = look("Lost", "🔥", 0x22);
    let filed = look("File", "📌", 0x33);

    let copied = create_project(dir.path(), "Copied", &me()).unwrap().root;
    tag(&copied, "cash", "", 1);
    let copy = copy_item(&copied, &from, &docs_dir(&copied), &me()).unwrap();
    assert_eq!(names(&copied), [own.clone(), new.clone(), filed]);
    assert_eq!(shown(&copied, &copy, 1), "5");
    assert_eq!(step(&copy, 0).tags, [state(&copied).tags[0].id]);

    // Put there with another program: the file says what its tags are.
    let dropped = create_project(dir.path(), "Dropped", &me()).unwrap().root;
    tag(&dropped, "cash", "", 1);
    let copy = docs_dir(&dropped).join("Work.list");
    fs::copy(&from, &copy).unwrap();
    for _ in 0..2 {
        adopt_dropped_lists(&dropped).unwrap();
        assert_eq!(names(&dropped), [own.clone(), new.clone()]);
        assert_eq!(shown(&dropped, &copy, 1), "5");
    }
    // One that is deleted here is not from elsewhere.
    let gone = state(&dropped).tags[1].id;
    delete_project_tag(&dropped, gone, &me()).unwrap();
    adopt_dropped_lists(&dropped).unwrap();
    assert_eq!(names(&dropped), [own]);

    // Sent by mail, from no project.
    let mailed = dir.path().join("Mailed.list");
    fs::copy(&from, &mailed).unwrap();
    let third = create_project(dir.path(), "Third", &me()).unwrap().root;
    let copy = copy_item(&third, &mailed, &docs_dir(&third), &me()).unwrap();
    assert_eq!(names(&third).len(), 2);
    assert_eq!(shown(&third, &copy, 1), "5");
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// The project and a copy of its folder have the same id, and then each gives the same number to
/// another tag.
#[test]
fn a_copied_project_folder_does_not_mix_up_tags() {
    let dir = tempfile::tempdir().unwrap();
    let old = create_project(dir.path(), "2025", &me()).unwrap().root;
    let both = tag(&old, "Both", "", 1);
    let new = dir.path().join("2026");
    copy_folder(&old, &new);
    let (loans, cash) = (tag(&old, "Loans", "💼", 2), tag(&new, "Cash", "", 1));
    assert_eq!(loans, cash);
    // Renamed since in one of them: it is still that one.
    save_project_tag(&new, &me(), Some(both), "Each", "", 1).unwrap();
    let names = |root: &Path| -> Vec<String> {
        let tags = state(root).tags.into_iter();
        tags.map(|tag| tag.name).collect()
    };
    let bring = |title: &str| {
        let from = list(&old, title, loans);
        let first = step(&from, 0).id;
        set_step_tags(&from, &[(first, vec![both])], None, &me()).unwrap();
        let to = docs_dir(&new).join(format!("{title}.list"));
        fs::copy(&from, &to).unwrap();
        adopt_dropped_lists(&new).unwrap();
        to
    };
    let first = bring("First");
    assert_eq!(names(&new), ["Each", "Cash", "Loans"]);
    let brought = state(&new).tags[2].id;
    assert_eq!(step(&first, 0).tags, [both]);
    assert_eq!(
        step(&first, 1).table.unwrap().rows[0]
            .cells
            .values()
            .next()
            .unwrap()
            .tags,
        [brought]
    );
    assert_eq!(shown(&new, &first, 1), "5");

    // The other project's tag is not the one that was deleted here.
    delete_project_tag(&new, cash, &me()).unwrap();
    let second = bring("Second");
    assert_eq!(names(&new), ["Each", "Loans"]);
    assert_eq!(shown(&new, &second, 1), "10");
    // One that both had and that was deleted here does not come back.
    delete_project_tag(&new, both, &me()).unwrap();
    let third = bring("Third");
    assert_eq!(names(&new), ["Loans"]);
    assert!(step(&third, 0).tags.is_empty());
    assert_eq!(shown(&new, &third, 1), "15");
}

/// An older Slide, or a colleague with another program, writes over a checklist that this one knows.
#[test]
fn a_known_checklist_that_is_written_over_is_looked_into_again() {
    let dir = tempfile::tempdir().unwrap();
    let from = create_project(dir.path(), "From", &me()).unwrap().root;
    let to = create_project(dir.path(), "To", &me()).unwrap().root;
    let (other, cash) = (tag(&to, "Other", "", 1), tag(&from, "Cash", "", 1));
    assert_eq!(other, cash, "the ids say nothing");
    let (theirs, ours) = (list(&from, "Work", cash), list(&to, "Work", other));
    for _ in 0..2 {
        adopt_dropped_lists(&to).unwrap();
        stamp_new_files(&to, &me());
    }
    let was = fs::metadata(&ours).unwrap().modified().unwrap();
    // As many bytes and the same time as before, so that only its last change tells.
    let mut bytes = fs::read(&theirs).unwrap();
    let size = usize::try_from(fs::metadata(&ours).unwrap().len()).unwrap();
    assert!(bytes.len() <= size, "Other is the longer name");
    bytes.resize(size, b' ');
    fs::write(&ours, bytes).unwrap();
    let file = fs::File::options().write(true).open(&ours).unwrap();
    file.set_modified(was).unwrap();
    drop(file);
    adopt_dropped_lists(&to).unwrap();
    let tags: Vec<String> = state(&to).tags.into_iter().map(|tag| tag.name).collect();
    assert_eq!(tags, ["Other", "Cash"]);
    let brought = state(&to).tags[1].id;
    let cell = cell(&ours, 0, 1);
    let table = step(&ours, 1).table.unwrap();
    let row = table.rows.iter().find(|row| row.id == cell.row).unwrap();
    assert_eq!(row.cells[&cell.column].tags, [brought]);
    assert_eq!(shown(&to, &ours, 1), "5");
}

#[test]
fn a_busy_project_leaves_what_comes_as_it_is_until_the_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let from = create_project(dir.path(), "From", &me()).unwrap().root;
    let to = create_project(dir.path(), "To", &me()).unwrap().root;
    let lost = tag(&from, "Lost", "", 1);
    let moved = docs_dir(&to).join("Work.list");
    fs::rename(list(&from, "Work", lost), &moved).unwrap();
    let bytes = fs::read(&moved).unwrap();
    let lock = to.join(".slide-data/locks/project.lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    fs::write(&lock, "someone").unwrap();
    adopt_dropped_lists(&to).unwrap();
    assert_eq!(fs::read(&moved).unwrap(), bytes);
    fs::remove_file(&lock).unwrap();
    adopt_dropped_lists(&to).unwrap();
    assert_eq!(state(&to).tags[0].name, "Lost");
    assert_eq!(shown(&to, &moved, 1), "5");
}

#[test]
fn an_undo_does_not_bring_a_deleted_tag_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let (keep, gone) = (tag(&root, "Keep", "", 1), tag(&root, "Gone", "", 1));
    let (one, two) = (list(&root, "One", gone), list(&root, "Two", gone));
    set_file_tags(&root, &one, &[gone], None, &me()).unwrap();
    set_file_tags(&root, &two, &[keep, gone], None, &me()).unwrap();
    // An edit of the table whose formula goes by the tag.
    let three = list(&root, "Three", gone);
    let id = step(&three, 1).id;
    let write = TableEdit::Write(vec![(cell(&three, 2, 1), "9".to_owned())]);
    let edited = edit_table(&three, &id, &[write], &me()).unwrap();
    let now = step(&three, 1).table.unwrap();

    let bytes = [fs::read(&one).unwrap(), fs::read(&two).unwrap()];
    let marks = [&one, &two].map(|path| {
        fs::remove_file(path).unwrap();
        note_deleted(&root, path, &me()).unwrap()
    });
    delete_project_tag(&root, gone, &me()).unwrap();
    for ((path, bytes), marks) in [&one, &two].into_iter().zip(bytes).zip(&marks) {
        fs::write(path, bytes).unwrap();
        restore_deleted(&root, marks, &me()).unwrap();
    }
    let tags: Vec<_> = state(&root).file_tags.values().cloned().collect();
    assert_eq!(tags, [vec![keep]]);

    replace_table(&three, &id, [&now, &edited.was], &edited.moved, &me()).unwrap();
    let table = step(&three, 1).table.unwrap();
    assert!(table.rows[2].cells.is_empty());
    assert_eq!(figure(&root, &three, 1), Figure::Fault(Fault::TagGone));
}

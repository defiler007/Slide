// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Every function that changes a project, in one table: who it refuses, whether it refuses in a
//! signed checklist and in an archived project, and whether it writes a line in the history.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::PathBuf;

use arke_project::{
    Actor, AnswerType, AnswerValue, ChecklistRight, DATA_DIR, Error, HISTORY_DIR, NumberStyle,
    ProjectDetails, ProjectPolicies, Renumber, Role, RuleWhen, SignRules, Step, StepPatch,
    StepRule, Table, TableEdit, add_file, add_group, add_step, add_table_step, approve_member,
    archive_project, copy_item, create_checklist, create_file, create_folder, create_project,
    delete_group, delete_item, delete_project_tag, delete_steps, docs_dir, edit_table,
    forget_missing, load_checklist, load_project, move_group, move_item, move_step, place_arrived,
    place_group, place_item, place_step, recorded, rename_group, rename_item, renumber_steps,
    replace_table, request_role, restore_steps, save_answers, save_details, save_numbers,
    save_project_tag, save_setup, save_sign_rules, scan_integrity, set_cell_tags,
    set_checklist_title, set_file_tags, set_group_rules, set_group_tags, set_member_role,
    set_password, set_sign_mark, set_step_rules, set_step_tags, set_table, stamp_new_files,
    take_back, update_step,
};

fn person(account: &str, initials: &str) -> Actor {
    Actor {
        account: format!("OFFICE\\{account}"),
        name: account.into(),
        initials: initials.into(),
    }
}

/// The checklist `list` has two groups: the first one with two steps, the second one with a step
/// and a table.
struct Stage {
    dir: tempfile::TempDir,
    root: PathBuf,
    docs: PathBuf,
    list: PathBuf,
    admin: Actor,
    viewer: Actor,
}

fn stage() -> Stage {
    let dir = tempfile::tempdir().unwrap();
    let (admin, viewer) = (person("maria", "MA"), person("eleni", "EL"));
    let root = create_project(dir.path(), "Client", &admin).unwrap().root;
    request_role(&root, &viewer, Role::Viewer).unwrap();
    approve_member(&root, &admin, &viewer.account).unwrap();
    let docs = docs_dir(&root);
    let list = docs.join("Planning").join("Planning.list");
    add_group(&list, "More", &admin).unwrap();
    add_table_step(&list, None, 2, 2, &admin).unwrap();
    save_project_tag(&root, &admin, None, "Tag", "", 1).unwrap();
    fs::write(docs.join("loose.txt"), "text").unwrap();
    fs::write(docs.join("gone.txt"), "text").unwrap();
    fs::write(dir.path().join("new.txt"), "text").unwrap();
    stamp_new_files(&root, &admin);
    let _ = scan_integrity(&root);
    fs::remove_file(docs.join("gone.txt")).unwrap();
    Stage {
        dir,
        root,
        docs,
        list,
        admin,
        viewer,
    }
}

impl Stage {
    fn groups(&self) -> Vec<arke_project::Group> {
        load_checklist(&self.list).unwrap().groups
    }

    fn step(&self, group: usize, at: usize) -> Step {
        self.groups()[group].steps[at].clone()
    }

    fn table(&self) -> Step {
        self.step(1, 1)
    }

    fn files(&self) -> Vec<PathBuf> {
        let folder = self.root.join(DATA_DIR).join(HISTORY_DIR);
        let files = fs::read_dir(folder).unwrap().flatten();
        files.map(|file| file.path()).collect()
    }

    fn lines(&self) -> usize {
        self.files().len()
    }

    fn rule(&self) -> Vec<StepRule> {
        vec![StepRule {
            id: String::new(),
            when: RuleWhen::Yes,
            targets: vec![self.step(0, 1).id],
            tags: Vec::new(),
            cell: None,
            spots: Vec::new(),
        }]
    }
}

type Work = (&'static str, fn(&Stage, &Actor) -> Result<(), Error>);

/// What changes a checklist.
const IN_LISTS: &[Work] = &[
    ("save_answers", |on, who| {
        let step = on.step(0, 0);
        let patch = StepPatch {
            step_id: step.id,
            expected_revision: step.answer.revision,
            value: Some(AnswerValue::Choice("yes".into())),
            comment: "why".into(),
            complete: true,
        };
        save_answers(&on.list, &[patch], who).map(|_| ())
    }),
    ("set_checklist_title", |on, who| {
        set_checklist_title(&on.list, "Title", who)
    }),
    ("add_step", |on, who| {
        add_step(&on.list, None, who).map(|_| ())
    }),
    ("add_table_step", |on, who| {
        add_table_step(&on.list, None, 2, 2, who).map(|_| ())
    }),
    ("add_group", |on, who| {
        add_group(&on.list, "New", who).map(|_| ())
    }),
    ("rename_group", |on, who| {
        rename_group(&on.list, &on.groups()[0].id, "Other", who).map(|_| ())
    }),
    ("delete_group", |on, who| {
        delete_group(&on.list, &on.groups()[0].id, &[], who).map(|_| ())
    }),
    ("delete_steps", |on, who| {
        delete_steps(&on.list, &[on.step(0, 0).id], who).map(|_| ())
    }),
    ("restore_steps", |on, who| {
        restore_steps(&on.list, &[], who).map(|_| ())
    }),
    ("update_step", |on, who| {
        let step = on.step(0, 0);
        update_step(&on.list, &step.id, "C", "Text", AnswerType::Text, who).map(|_| ())
    }),
    ("move_step", |on, who| {
        move_step(&on.list, &on.step(0, 0).id, 1, who).map(|_| ())
    }),
    ("place_step", |on, who| {
        place_step(&on.list, &on.step(0, 0).id, None, None, who).map(|_| ())
    }),
    ("move_group", |on, who| {
        move_group(&on.list, &on.groups()[0].id, 1, who).map(|_| ())
    }),
    ("place_group", |on, who| {
        place_group(&on.list, &on.groups()[0].id, None, who).map(|_| ())
    }),
    ("set_step_rules", |on, who| {
        set_step_rules(&on.list, &on.step(0, 0).id, &[], on.rule(), who).map(|_| ())
    }),
    ("set_group_rules", |on, who| {
        set_group_rules(&on.list, &on.groups()[1].id, &[], on.rule(), who).map(|_| ())
    }),
    ("set_group_tags", |on, who| {
        set_group_tags(&on.list, &on.groups()[0].id, &[1], None, who).map(|_| ())
    }),
    ("set_step_tags", |on, who| {
        set_step_tags(&on.list, &[(on.step(0, 0).id, vec![1])], None, who).map(|_| ())
    }),
    ("set_cell_tags", |on, who| {
        let step = on.table();
        let grid = step.grid(None).unwrap();
        let cells = [grid.rows[0].cells[0].id.clone()];
        set_cell_tags(&on.list, &step.id, &cells, &[1], None, who).map(|_| ())
    }),
    ("set_table", |on, who| {
        set_table(&on.list, &on.step(0, 0).id, 2, 2, who).map(|_| ())
    }),
    ("edit_table", |on, who| {
        edit_table(&on.list, &on.table().id, &[TableEdit::FixRows(true)], who).map(|_| ())
    }),
    ("replace_table", |on, who| {
        let (was, next) = (on.table().table.unwrap(), Table::new(1, 1));
        replace_table(&on.list, &on.table().id, [&was, &next], &[], who).map(|_| ())
    }),
    ("renumber_steps", |on, who| {
        renumber_steps(&on.list, "NEW", Renumber::All, who).map(|_| ())
    }),
];

/// What changes the project around them. An administrator may do all of it.
const IN_PROJECT: &[Work] = &[
    ("create_folder", |on, who| {
        create_folder(&on.root, &on.docs, "New", who).map(|_| ())
    }),
    ("create_checklist", |on, who| {
        create_checklist(&on.root, &on.docs, "New", who).map(|_| ())
    }),
    ("create_file", |on, who| {
        create_file(&on.root, &on.docs, "a.txt", b"a", who).map(|_| ())
    }),
    ("add_file", |on, who| {
        add_file(&on.root, &on.docs, &on.dir.path().join("new.txt"), who).map(|_| ())
    }),
    ("rename_item", |on, who| {
        rename_item(&on.root, &on.docs.join("loose.txt"), "other", who).map(|_| ())
    }),
    ("move_item", |on, who| {
        let (from, to) = (on.docs.join("loose.txt"), on.docs.join("Planning"));
        move_item(&on.root, &from, &to, who).map(|_| ())
    }),
    ("copy_item", |on, who| {
        let (from, to) = (on.docs.join("loose.txt"), on.docs.join("Planning"));
        copy_item(&on.root, &from, &to, who).map(|_| ())
    }),
    ("delete_item", |on, who| {
        delete_item(&on.root, &on.docs.join("loose.txt"), who)
    }),
    ("forget_missing", |on, who| {
        forget_missing(&on.root, &[on.docs.join("gone.txt")], who)
    }),
    ("save_project_tag", |on, who| {
        save_project_tag(&on.root, who, None, "Other", "", 1).map(|_| ())
    }),
    ("delete_project_tag", |on, who| {
        delete_project_tag(&on.root, 1, who).map(|_| ())
    }),
    ("set_file_tags", |on, who| {
        set_file_tags(&on.root, &on.list, &[1], None, who).map(|_| ())
    }),
    ("save_setup", |on, who| {
        save_setup(&on.root, who, ProjectPolicies::default()).map(|_| ())
    }),
    ("save_details", |on, who| {
        save_details(&on.root, who, ProjectDetails::default()).map(|_| ())
    }),
    ("save_sign_rules", |on, who| {
        save_sign_rules(&on.root, who, SignRules::default()).map(|_| ())
    }),
    ("save_numbers", |on, who| {
        save_numbers(&on.root, who, Some(NumberStyle::default())).map(|_| ())
    }),
    ("set_password", |on, who| {
        set_password(&on.root, who, "", "word").map(|_| ())
    }),
    ("set_member_role", |on, who| {
        let about = if who.account == on.admin.account {
            &on.viewer
        } else {
            &on.admin
        };
        set_member_role(&on.root, who, &about.account, Some(Role::Preparer)).map(|_| ())
    }),
    ("set_sign_mark", |on, who| {
        set_sign_mark(&on.root, &on.docs.join("loose.txt"), who, "preparer", true).map(|_| ())
    }),
    ("archive_project", |on, who| {
        archive_project(&on.root, who).map(|_| ())
    }),
];

/// Changes only the order that the tree shows.
const ORDER: &[Work] = &[
    ("place_item", |on, who| {
        place_item(&on.root, &on.list, &on.list.with_file_name(""), None, who).map(|_| ())
    }),
    ("place_arrived", |on, who| {
        let names = ["loose.txt".to_owned()];
        place_arrived(&on.root, &on.docs, &names, None, who).map(|_| ())
    }),
];

fn everything() -> impl Iterator<Item = &'static Work> {
    IN_LISTS.iter().chain(IN_PROJECT).chain(ORDER)
}

/// The names of those that are not refused, and of those refused that wrote a line all the same.
fn let_through(on: &Stage, who: &Actor, works: impl Iterator<Item = &'static Work>) -> Vec<String> {
    let mut out = Vec::new();
    for (name, work) in works {
        let (lines, list) = (on.lines(), fs::read(&on.list).unwrap());
        if work(on, who).is_ok() {
            out.push((*name).to_owned());
        }
        assert_eq!(on.lines(), lines, "{name} wrote a line");
        assert_eq!(
            fs::read(&on.list).unwrap(),
            list,
            "{name} wrote the checklist"
        );
    }
    out
}

#[test]
fn a_viewer_changes_nothing() {
    let on = stage();
    assert!(let_through(&on, &on.viewer, everything()).is_empty());
}

#[test]
fn someone_who_is_no_member_or_waits_changes_nothing() {
    let on = stage();
    let stranger = person("nikos", "NI");
    assert!(let_through(&on, &stranger, everything()).is_empty());
    request_role(&on.root, &stranger, Role::Admin).unwrap();
    assert!(let_through(&on, &stranger, everything()).is_empty());
}

#[test]
fn nothing_in_a_signed_checklist_is_changed() {
    let on = stage();
    set_sign_mark(&on.root, &on.list, &on.admin, "preparer", true).unwrap();
    for (name, work) in IN_LISTS {
        let was = fs::read(&on.list).unwrap();
        let done = work(&on, &on.admin);
        assert!(matches!(done, Err(Error::SignedLocked)), "{name}: {done:?}");
        assert_eq!(fs::read(&on.list).unwrap(), was, "{name}");
    }
}

#[test]
fn undo_and_redo_stop_at_a_sign_off_and_at_the_archive() {
    let on = stage();
    let add = || add_step(&on.list, None, &on.admin).unwrap();
    let change = recorded(&on.list, add).1.unwrap();
    let both = [change.clone(), change.reversed()];
    let refused = |why: &str| {
        for change in &both {
            let back = take_back(&on.list, change, ChecklistRight::EditSteps, &on.admin);
            assert!(back.is_err(), "{why}");
        }
    };
    set_sign_mark(&on.root, &on.list, &on.admin, "preparer", true).unwrap();
    refused("signed");
    set_sign_mark(&on.root, &on.list, &on.admin, "preparer", false).unwrap();
    let back = take_back(&on.list, &both[0], ChecklistRight::EditSteps, &on.viewer);
    assert!(matches!(back, Err(Error::ChecklistLocked)));
    archive_project(&on.root, &on.admin).unwrap();
    refused("archived");
}

#[test]
fn nothing_in_an_archived_project_is_changed() {
    let on = stage();
    archive_project(&on.root, &on.admin).unwrap();
    let state = fs::read(on.root.join(DATA_DIR).join("project.json")).unwrap();
    assert!(let_through(&on, &on.admin, everything()).is_empty());
    assert_eq!(
        fs::read(on.root.join(DATA_DIR).join("project.json")).unwrap(),
        state
    );
    assert!(load_project(&on.root).unwrap().state.archived.is_some());
}

#[test]
fn each_change_is_a_line_in_the_history_with_who_did_it() {
    let told = |(name, work): &Work| {
        let on = stage();
        let before = on.files();
        work(&on, &on.admin).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let mut new = on.files();
        new.retain(|file| !before.contains(file));
        assert!(!new.is_empty(), "{name} wrote no line");
        for file in new {
            let event: arke_project::HistoryEvent =
                serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
            assert_eq!(event.account, on.admin.account, "{name}");
            assert_eq!(event.name, on.admin.name, "{name}");
            assert!(event.at > 0, "{name}");
        }
    };
    // Each makes a project of its own: one after another they take long.
    let works: Vec<&Work> = IN_LISTS.iter().chain(IN_PROJECT).collect();
    std::thread::scope(|scope| {
        for some in works.chunks(works.len().div_ceil(6)) {
            scope.spawn(move || some.iter().for_each(|work| told(work)));
        }
    });
    // That these are refused above is not for what they are asked to do.
    for (name, work) in ORDER {
        let on = stage();
        work(&on, &on.admin).unwrap_or_else(|error| panic!("{name}: {error:?}"));
    }
}

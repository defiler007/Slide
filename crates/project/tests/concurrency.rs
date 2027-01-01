// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Two users saving the same checklist.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a failing test should stop right there"
)]

use std::fs;

use arke_project::{
    Actor, AnswerType, AnswerValue, ItemIntegrity, ProjectDetails, ProjectPolicies, Role, RuleWhen,
    StepPatch, StepRule, add_group, add_step, approve_member, clear_list_open, copy_checklist,
    copy_item, create_checklist, create_folder, create_project, delete_steps, item_is_busy,
    list_is_open, list_tree, load_checklist, load_history, load_project, load_signoffs,
    mark_list_open, move_group, move_item, move_step, note_project_open, open_project, place_group,
    place_item, place_step, project_summary, rename_item, request_role, reseal_project_opens,
    restore_steps, save_answers, save_details, save_setup, scan_integrity, scan_integrity_counted,
    set_checklist_title, set_sign_mark, set_signoff, set_step_rules, stamp_new_files,
    unlock_checklist, update_step,
};

fn actor(account: &str, name: &str, initials: &str) -> Actor {
    Actor {
        account: account.into(),
        name: name.into(),
        initials: initials.into(),
    }
}

fn docs(project: &arke_project::OpenProject) -> std::path::PathBuf {
    arke_project::docs_dir(&project.root)
}

#[test]
fn two_users_can_save_different_steps() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client A", &admin).unwrap();
    let nikos = actor("OFFICE\\nikos", "Nikos", "NI");
    request_role(&project.root, &nikos, Role::Preparer).unwrap();
    approve_member(&project.root, &admin, &nikos.account).unwrap();

    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap();
    let step_a = start.groups[0].steps[0].id.clone();
    let step_b = start.groups[0].steps[1].id.clone();

    save_answers(
        &list,
        &[StepPatch {
            step_id: step_a.clone(),
            expected_revision: 0,
            value: Some(AnswerValue::Choice("yes".into())),
            comment: String::new(),
            complete: true,
        }],
        &admin,
    )
    .unwrap();
    save_answers(
        &list,
        &[StepPatch {
            step_id: step_b.clone(),
            expected_revision: 0,
            value: Some(AnswerValue::Text("none".into())),
            comment: "ok".into(),
            complete: true,
        }],
        &nikos,
    )
    .unwrap();

    let saved = load_checklist(&list).unwrap();
    let a = saved.step(&step_a).unwrap();
    let b = saved.step(&step_b).unwrap();
    assert!(a.answer.complete);
    assert_eq!(a.answer.initials.as_deref(), Some("MA"));
    assert!(b.answer.complete);
    assert_eq!(b.answer.initials.as_deref(), Some("NI"));
    assert_eq!(b.answer.value, Some(AnswerValue::Text("none".into())));
}

#[test]
fn same_step_conflict_keeps_the_first_save() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client B", &admin).unwrap();
    let nikos = actor("OFFICE\\nikos", "Nikos", "NI");
    request_role(&project.root, &nikos, Role::Preparer).unwrap();
    approve_member(&project.root, &admin, &nikos.account).unwrap();

    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap();
    let step = start.groups[0].steps[0].id.clone();

    save_answers(
        &list,
        &[StepPatch {
            step_id: step.clone(),
            expected_revision: 0,
            value: Some(AnswerValue::Choice("yes".into())),
            comment: String::new(),
            complete: true,
        }],
        &admin,
    )
    .unwrap();

    let err = save_answers(
        &list,
        &[StepPatch {
            step_id: step.clone(),
            expected_revision: 0,
            value: Some(AnswerValue::Choice("no".into())),
            comment: "mine".into(),
            complete: true,
        }],
        &nikos,
    )
    .unwrap_err();
    match err {
        arke_project::Error::Conflict { step_id, latest } => {
            assert_eq!(step_id, step);
            let held = latest.step(&step).unwrap();
            assert_eq!(held.answer.value, Some(AnswerValue::Choice("yes".into())));
            assert_eq!(held.answer.initials.as_deref(), Some("MA"));
        }
        other => panic!("expected conflict, got {other}"),
    }
    let saved = load_checklist(&list).unwrap();
    assert_eq!(
        saved.step(&step).unwrap().answer.value,
        Some(AnswerValue::Choice("yes".into()))
    );
}

#[test]
fn rename_keeps_answers_because_they_live_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client C", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap();
    let step = start.groups[0].steps[0].id.clone();
    let id = start.id;
    save_answers(
        &list,
        &[StepPatch {
            step_id: step.clone(),
            expected_revision: 0,
            value: Some(AnswerValue::Choice("yes".into())),
            comment: String::new(),
            complete: true,
        }],
        &admin,
    )
    .unwrap();

    let renamed = docs(&project).join("Planning").join("Planning FY2026.list");
    fs::rename(&list, &renamed).unwrap();
    let loaded = load_checklist(&renamed).unwrap();
    assert_eq!(loaded.id, id);
    assert!(loaded.step(&step).unwrap().answer.complete);
}

#[test]
fn copy_gets_a_new_id_and_clears_completion() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client D", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap();
    let step = start.groups[0].steps[0].id.clone();
    save_answers(
        &list,
        &[StepPatch {
            step_id: step,
            expected_revision: 0,
            value: Some(AnswerValue::Choice("yes".into())),
            comment: "keep me".into(),
            complete: true,
        }],
        &admin,
    )
    .unwrap();
    let copy_path = docs(&project).join("Planning").join("Planning copy.list");
    let copied = copy_checklist(&list, &copy_path, &admin).unwrap();
    assert_ne!(copied.id, start.id);
    let copied_step = &copied.groups[0].steps[0];
    assert!(!copied_step.answer.complete);
    assert!(copied_step.answer.initials.is_none());
    assert_eq!(copied_step.answer.comment, "keep me");
    assert_eq!(
        copied_step.answer.value,
        Some(AnswerValue::Choice("yes".into()))
    );
}

#[test]
fn history_records_each_save() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client E", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap();
    save_answers(
        &list,
        &[StepPatch {
            step_id: start.groups[0].steps[0].id.clone(),
            expected_revision: 0,
            value: Some(AnswerValue::Choice("no".into())),
            comment: String::new(),
            complete: false,
        }],
        &admin,
    )
    .unwrap();
    let history = load_history(&project.root).unwrap();
    assert!(
        history
            .iter()
            .any(|line| line.action.contains("create_project"))
    );
    assert!(
        history
            .iter()
            .any(|line| line.action.contains("save_answers"))
    );
}

#[test]
fn project_folder_lists_as_ordinary_files() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client G", &admin).unwrap();
    let mut names: Vec<String> = fs::read_dir(&project.root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert!(names.iter().any(|name| name == ".slide-docs"));
    assert!(names.iter().any(|name| name == "Client G.slide"));
    assert!(!names.iter().any(|name| name == "Planning"));
    assert!(docs(&project).join("Fieldwork").is_dir());
    assert!(
        docs(&project)
            .join("Planning")
            .join("Planning.list")
            .is_file()
    );
}

#[test]
fn checklists_sort_above_ordinary_files() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client J", &admin).unwrap();
    fs::write(docs(&project).join("Planning").join("notes.txt"), b"notes").unwrap();
    fs::write(docs(&project).join("Planning").join("alpha.list"), b"{}").unwrap();
    let tree = list_tree(&project.root).unwrap();
    let planning = tree
        .children
        .iter()
        .find(|item| item.name == "Planning")
        .unwrap();
    let notes = planning
        .children
        .iter()
        .find(|item| item.name == "notes.txt")
        .unwrap();
    assert_eq!(notes.size, 5);
    assert!(notes.modified.is_some());
    assert_eq!(planning.size, 0);
    assert!(planning.modified.is_some());
    let names: Vec<&str> = planning
        .children
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    let alpha = names.iter().position(|name| *name == "alpha.list").unwrap();
    let planning = names
        .iter()
        .position(|name| *name == "Planning.list")
        .unwrap();
    let notes = names.iter().position(|name| *name == "notes.txt").unwrap();
    assert!(alpha < notes && planning < notes, "{names:?}");
}

#[test]
fn dragged_checklists_stay_above_files() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Order", &admin).unwrap();
    let planning = docs(&project).join("Planning");
    fs::write(planning.join("notes.txt"), b"notes").unwrap();
    fs::write(planning.join("alpha.list"), b"{}").unwrap();
    let notes = planning.join("notes.txt");
    let alpha = planning.join("alpha.list");
    place_item(&project.root, &notes, &planning, Some(&alpha), &admin).unwrap();
    let tree = list_tree(&project.root).unwrap();
    let folder = tree
        .children
        .iter()
        .find(|item| item.name == "Planning")
        .unwrap();
    let names: Vec<&str> = folder
        .children
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    let notes_at = names.iter().position(|name| *name == "notes.txt").unwrap();
    let lists: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            std::path::Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("list"))
        })
        .map(|(ix, _)| ix)
        .collect();
    assert!(lists.iter().all(|ix| *ix < notes_at), "{names:?}");
}

#[test]
fn a_viewer_cannot_move_items_and_a_lock_limits_roles() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client L", &admin).unwrap();
    let viewer = actor("OFFICE\\eleni", "Eleni", "EL");
    request_role(&project.root, &viewer, Role::Viewer).unwrap();
    approve_member(&project.root, &admin, &viewer.account).unwrap();
    let from = docs(&project).join("Planning").join("Planning.list");
    let err = move_item(
        &project.root,
        &from,
        &docs(&project).join("Fieldwork"),
        &viewer,
    )
    .unwrap_err();
    assert!(matches!(err, arke_project::Error::StructureLocked));
    let moved = move_item(
        &project.root,
        &from,
        &docs(&project).join("Fieldwork"),
        &admin,
    )
    .unwrap();
    assert!(moved.is_file());
    let policies = ProjectPolicies {
        lock_structure: true,
        ..ProjectPolicies::default()
    };
    save_setup(&project.root, &admin, policies).unwrap();
    let author = actor("OFFICE\\nikos", "Nikos", "NI");
    request_role(&project.root, &author, Role::Author).unwrap();
    approve_member(&project.root, &admin, &author.account).unwrap();
    let err = create_folder(&project.root, &project.root, "Extra", &author).unwrap_err();
    assert!(matches!(err, arke_project::Error::StructureLocked));
    create_folder(&project.root, &project.root, "Extra", &admin).unwrap();
}

#[test]
fn duplicate_initials_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client F", &admin).unwrap();
    let other = actor("OFFICE\\nikos", "Nikos", "ma");
    let err = request_role(&project.root, &other, Role::Preparer).unwrap_err();
    assert!(matches!(err, arke_project::Error::InitialsTaken));
}

#[test]
fn a_new_project_waits_for_setup_with_the_agreed_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client H", &admin).unwrap();
    assert!(!project.state.setup_done);
    assert_eq!(project.state.policies, ProjectPolicies::default());
    assert!(project.state.policies.same_person_prepare_review);
    assert!(!project.state.policies.sign_off_order_matters);
    assert!(project.state.policies.warn_after_sign_off);
    assert!(project.state.policies.unlock_anyone);
    assert!(!project.state.policies.unlock_needs_reason);
    assert!(project.state.policies.archive_anyone);
    assert!(project.state.policies.hide_skipped);

    let saved = save_setup(&project.root, &admin, ProjectPolicies::default()).unwrap();
    assert!(saved.setup_done);
    assert!(load_project(&project.root).unwrap().state.setup_done);
}

#[test]
fn an_older_project_file_without_setup_still_opens() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client I", &admin).unwrap();
    let state = project.root.join(".slide-data").join("project.json");
    fs::write(
        &state,
        r#"{
  "format": 1,
  "id": "old",
  "name": "Client I",
  "members": [{
    "account": "OFFICE\\maria",
    "name": "Maria",
    "initials": "MA",
    "role": "admin",
    "status": "approved"
  }],
  "reserved_initials": []
}"#,
    )
    .unwrap();
    let loaded = load_project(&project.root).unwrap();
    assert!(!loaded.state.setup_done);
    assert_eq!(loaded.state.policies, ProjectPolicies::default());
}

#[test]
fn items_can_be_copied_into_another_project() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let from = create_project(dir.path(), "Client M", &admin).unwrap();
    let to = create_project(dir.path(), "Client N", &admin).unwrap();
    let source = docs(&from).join("Planning").join("Planning.list");
    let copied = copy_item(&to.root, &source, &docs(&to).join("Fieldwork"), &admin).unwrap();
    assert!(copied.is_file());
    let original = load_checklist(&source).unwrap();
    let clone = load_checklist(&copied).unwrap();
    assert_ne!(original.id, clone.id);
    let folder = copy_item(
        &to.root,
        &docs(&from).join("Planning"),
        &docs(&to).join("Completion"),
        &admin,
    )
    .unwrap();
    assert!(folder.join("Planning.list").is_file());
}

#[test]
fn authors_can_add_and_delete_steps() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client O", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let before = load_checklist(&list).unwrap();
    let added = add_step(&list, None, &admin).unwrap();
    assert_eq!(
        added.groups[0].steps.len(),
        before.groups[0].steps.len() + 1
    );
    let grouped = add_group(&list, "Review", &admin).unwrap();
    assert!(grouped.groups.iter().any(|group| group.title == "Review"));
    let codes: Vec<_> = grouped
        .groups
        .iter()
        .flat_map(|group| group.steps.iter().map(|step| step.code.clone()))
        .collect();
    let unique: std::collections::HashSet<_> = codes.iter().cloned().collect();
    assert_eq!(unique.len(), codes.len());
    let id = added.groups[0].steps.last().unwrap().id.clone();
    let (trimmed, deleted) = delete_steps(&list, std::slice::from_ref(&id), &admin).unwrap();
    assert_eq!(trimmed.groups[0].steps.len(), before.groups[0].steps.len());
    let restored = restore_steps(&list, &deleted, &admin).unwrap();
    assert_eq!(restored.groups[0].steps, added.groups[0].steps);
    let (trimmed, _) = delete_steps(&list, &[id], &admin).unwrap();
    assert_eq!(trimmed.groups[0].steps.len(), before.groups[0].steps.len());
    let viewer = actor("OFFICE\\eleni", "Eleni", "EL");
    request_role(&project.root, &viewer, Role::Viewer).unwrap();
    approve_member(&project.root, &admin, &viewer.account).unwrap();
    let err = add_step(&list, None, &viewer).unwrap_err();
    assert!(matches!(err, arke_project::Error::ChecklistLocked));
}

#[test]
fn authors_can_edit_and_reorder_steps() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client P", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let added = add_step(&list, None, &admin).unwrap();
    let id = added.groups[0].steps.last().unwrap().id.clone();
    let edited = update_step(
        &list,
        &id,
        "REV-001",
        "Confirm the balance.",
        AnswerType::YesNo,
        &admin,
    )
    .unwrap();
    let step = edited.step(&id).unwrap();
    assert_eq!(step.code, "REV-001");
    assert_eq!(step.text, "Confirm the balance.");
    assert_eq!(step.answer_type, AnswerType::YesNo);
    let answered = save_answers(
        &list,
        &[StepPatch {
            step_id: id.clone(),
            expected_revision: step.answer.revision,
            value: Some(AnswerValue::Choice("no".into())),
            comment: String::new(),
            complete: false,
        }],
        &admin,
    )
    .unwrap();
    let arke_project::SaveOutcome::Saved(answered) = answered;
    assert_eq!(
        answered.step(&id).unwrap().answer.value,
        Some(AnswerValue::Choice("no".into()))
    );
    let typed = update_step(
        &list,
        &id,
        "REV-001",
        "Confirm the balance.",
        AnswerType::Text,
        &admin,
    )
    .unwrap();
    assert_eq!(
        typed.step(&id).unwrap().answer.value,
        Some(AnswerValue::Text(String::new()))
    );
    let first = edited.groups[0].steps[0].id.clone();
    let moved = move_step(&list, &id, -1, &admin).unwrap();
    assert_eq!(
        moved.groups[0].steps[moved.groups[0].steps.len() - 2].id,
        id
    );
    let placed = place_step(&list, &id, Some(&first), None, &admin).unwrap();
    assert_eq!(placed.groups[0].steps[0].id, id);
}

#[test]
fn changing_answer_type_drops_a_stale_text_save() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Type", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let added = add_step(&list, None, &admin).unwrap();
    let id = added.groups[0].steps.last().unwrap().id.clone();
    let typed = update_step(
        &list,
        &id,
        "NEW-001",
        "Describe the step.",
        AnswerType::Text,
        &admin,
    )
    .unwrap();
    let saved = save_answers(
        &list,
        &[StepPatch {
            step_id: id.clone(),
            expected_revision: typed.step(&id).unwrap().answer.revision,
            value: Some(AnswerValue::Text("kept".into())),
            comment: "Note".into(),
            complete: false,
        }],
        &admin,
    )
    .unwrap();
    let arke_project::SaveOutcome::Saved(saved) = saved;
    let stale_revision = saved.step(&id).unwrap().answer.revision;
    let switched = update_step(
        &list,
        &id,
        "NEW-001",
        "Describe the step.",
        AnswerType::YesNo,
        &admin,
    )
    .unwrap();
    assert_eq!(switched.step(&id).unwrap().answer.value, None);
    let stale = save_answers(
        &list,
        &[StepPatch {
            step_id: id.clone(),
            expected_revision: stale_revision,
            value: Some(AnswerValue::Text("kept".into())),
            comment: "Note".into(),
            complete: false,
        }],
        &admin,
    );
    assert!(matches!(stale, Err(arke_project::Error::Conflict { .. })));
    let current = load_checklist(&list).unwrap();
    assert_eq!(current.step(&id).unwrap().answer.value, None);
    let ignored = save_answers(
        &list,
        &[StepPatch {
            step_id: id.clone(),
            expected_revision: current.step(&id).unwrap().answer.revision,
            value: Some(AnswerValue::Text("kept".into())),
            comment: "Note".into(),
            complete: false,
        }],
        &admin,
    )
    .unwrap();
    let arke_project::SaveOutcome::Saved(ignored) = ignored;
    assert_eq!(ignored.step(&id).unwrap().answer.value, None);
    assert_eq!(ignored.step(&id).unwrap().answer.comment, "Note");
    let later = save_answers(
        &list,
        &[StepPatch {
            step_id: id.clone(),
            expected_revision: load_checklist(&list)
                .unwrap()
                .step(&id)
                .unwrap()
                .answer
                .revision,
            value: Some(AnswerValue::Text("kept".into())),
            comment: "Later".into(),
            complete: false,
        }],
        &admin,
    )
    .unwrap();
    let arke_project::SaveOutcome::Saved(later) = later;
    assert_eq!(later.step(&id).unwrap().answer.value, None);
    assert_eq!(later.step(&id).unwrap().answer.comment, "Later");
}

#[test]
fn two_structure_saves_keep_both_new_steps() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Lock", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap().groups[0].steps.len();
    std::thread::scope(|scope| {
        let list = list.clone();
        let admin = admin.clone();
        scope.spawn({
            let list = list.clone();
            let admin = admin.clone();
            move || add_step(&list, None, &admin).unwrap()
        });
        scope.spawn(move || add_step(&list, None, &admin).unwrap());
    });
    let loaded = load_checklist(&list).unwrap();
    assert_eq!(loaded.groups[0].steps.len(), start + 2);
}

#[test]
fn moving_a_group_takes_its_steps() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client G", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let grouped = add_group(&list, "Review", &admin).unwrap();
    let first = grouped.groups[0].id.clone();
    let second = grouped.groups[1].id.clone();
    let steps = grouped.groups[1].steps.len();
    let moved = move_group(&list, &second, -1, &admin).unwrap();
    assert_eq!(moved.groups[0].id, second);
    assert_eq!(moved.groups[0].steps.len(), steps);
    assert_eq!(moved.groups[1].id, first);
    let placed = place_group(&list, &first, None, &admin).unwrap();
    assert_eq!(placed.groups.last().unwrap().id, first);
    let back = place_group(&list, &first, Some(&second), &admin).unwrap();
    assert_eq!(back.groups[0].id, first);
    assert_eq!(back.groups[1].id, second);
    let stayed = place_group(&list, &first, Some(&first), &admin).unwrap();
    assert_eq!(stayed.groups[0].id, first);
    assert_eq!(stayed.groups[1].id, second);
    let at_end = place_group(&list, &first, None, &admin).unwrap();
    assert_eq!(at_end.groups.last().unwrap().id, first);
}

#[test]
fn a_checklist_that_someone_else_has_open_cannot_be_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Q", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let other = actor("OFFICE\\nikos", "Nikos", "NI");
    mark_list_open(&list, &admin).unwrap();
    mark_list_open(&list, &other).unwrap();
    let err = rename_item(&project.root, &list, "Renamed", &admin).unwrap_err();
    assert!(matches!(err, arke_project::Error::ChecklistOpen));
    let folder = list.parent().unwrap();
    let err = rename_item(&project.root, folder, "Plans", &admin).unwrap_err();
    assert!(matches!(err, arke_project::Error::ChecklistOpen));
    clear_list_open(&list, &other);
    let renamed = rename_item(&project.root, &list, "Renamed", &admin).unwrap();
    assert!(renamed.is_file());
}

#[test]
fn renaming_a_checklist_fills_an_empty_title() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client T", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let renamed = rename_item(&project.root, &list, "Checklist", &admin).unwrap();
    let loaded = load_checklist(&renamed).unwrap();
    assert_eq!(loaded.title, "Checklist");
    assert_eq!(loaded.groups[0].title, "Checklist");
    set_checklist_title(&renamed, "  ", &admin).unwrap();
    let renamed = rename_item(&project.root, &renamed, "Fieldwork", &admin).unwrap();
    let loaded = load_checklist(&renamed).unwrap();
    assert_eq!(loaded.title, "Fieldwork");
    set_checklist_title(&renamed, "Year-end", &admin).unwrap();
    let renamed = rename_item(&project.root, &renamed, "YearEnd", &admin).unwrap();
    assert_eq!(load_checklist(&renamed).unwrap().title, "Year-end");
}

#[test]
fn outside_edits_and_changes_after_sign_off_are_detected() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client R", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let notes = docs(&project).join("Fieldwork").join("memo.txt");
    fs::write(&notes, b"original").unwrap();
    let key = ".slide-docs/Fieldwork/memo.txt";
    let clean = scan_integrity(&project.root);
    assert!(matches!(
        clean.get(key),
        Some(ItemIntegrity::Altered { .. })
    ));

    fs::write(&notes, b"changed outside").unwrap();
    let altered = scan_integrity(&project.root);
    assert!(matches!(
        altered.get(key),
        Some(ItemIntegrity::Altered { .. })
    ));

    set_signoff(&project.root, &list, &admin, Role::Admin, true).unwrap();
    let signed = scan_integrity(&project.root);
    let list_key = ".slide-docs/Planning/Planning.list";
    assert!(matches!(
        signed.get(list_key),
        Some(ItemIntegrity::Signed(_))
    ));
    let mut text = fs::read_to_string(&list).unwrap();
    text.push('\n');
    fs::write(&list, text).unwrap();
    let after = scan_integrity(&project.root);
    assert!(matches!(
        after.get(list_key),
        Some(ItemIntegrity::AlteredAfterSignOff { .. })
    ));
}

/// A file changed after its sign-off is read again by every scan, since the sign-off is not of
/// what is there. What the scan finds then is on record already.
#[test]
fn a_scan_that_finds_nothing_new_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Scan", &admin).unwrap();
    let file = docs(&project).join("Planning").join("memo.txt");
    fs::write(&file, b"as signed").unwrap();
    stamp_new_files(&project.root, &admin);
    set_sign_mark(&project.root, &file, &admin, "preparer", true).unwrap();
    note_project_open(&project.root, &file, &admin);
    fs::write(&file, b"saved from the project since").unwrap();
    reseal_project_opens(&project.root, &admin);
    let _ = scan_integrity(&project.root);
    let record = project.root.join(".slide-data").join("checksums.json");
    let before = fs::read(&record).unwrap();
    let written = fs::metadata(&record).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let marks = scan_integrity(&project.root);
    assert!(matches!(
        marks.get(".slide-docs/Planning/memo.txt"),
        Some(ItemIntegrity::AlteredAfterSignOff { .. })
    ));
    assert_eq!(
        fs::metadata(&record).unwrap().modified().unwrap(),
        written,
        "not written again"
    );
    assert_eq!(fs::read(&record).unwrap(), before);
}

#[test]
fn one_person_can_sign_as_preparer_and_reviewer() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Sign", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    set_sign_mark(&project.root, &list, &admin, "preparer", true).unwrap();
    set_sign_mark(&project.root, &list, &admin, "reviewer", true).unwrap();
    let marks = load_signoffs(&project.root);
    let held = marks.get(".slide-docs/Planning/Planning.list").unwrap();
    assert_eq!(held.len(), 2);
    assert!(held.iter().any(|mark| mark.sign_role == "preparer"));
    assert!(held.iter().any(|mark| mark.sign_role == "reviewer"));
}

#[test]
fn slide_saves_after_sign_off_are_detected() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client S", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    set_signoff(&project.root, &list, &admin, Role::Admin, true).unwrap();
    unlock_checklist(&list, "", &admin).unwrap();
    add_step(&list, None, &admin).unwrap();
    let after = scan_integrity(&project.root);
    assert!(matches!(
        after.get(".slide-docs/Planning/Planning.list"),
        Some(ItemIntegrity::AlteredAfterSignOff { name, .. }) if name == "Maria"
    ));
}

#[test]
fn loose_root_items_move_into_slide_docs() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client T", &admin).unwrap();
    let loose = project.root.join("Notes");
    fs::create_dir(&loose).unwrap();
    fs::write(loose.join("memo.txt"), b"memo").unwrap();
    open_project(&project.root).unwrap();
    let tree = list_tree(&project.root).unwrap();
    assert!(tree.children.iter().any(|item| item.name == "Notes"));
    assert!(docs(&project).join("Notes").join("memo.txt").is_file());
    assert!(!loose.exists());
}

#[test]
fn checksums_are_sealed_and_still_detect_outside_edits() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client U", &admin).unwrap();
    let notes = docs(&project).join("Fieldwork").join("memo.txt");
    fs::write(&notes, b"original").unwrap();
    stamp_new_files(&project.root, &admin);
    let raw = fs::read_to_string(project.root.join(".slide-data").join("checksums.json")).unwrap();
    assert!(raw.contains("\"v\": 2") || raw.contains("\"v\":2"));
    assert!(!raw.contains("memo.txt"));
    let key = ".slide-docs/Fieldwork/memo.txt";
    let clean = scan_integrity(&project.root);
    assert!(matches!(clean.get(key), Some(ItemIntegrity::Clean)));
    fs::write(&notes, b"changed outside").unwrap();
    let altered = scan_integrity(&project.root);
    assert!(matches!(
        altered.get(key),
        Some(ItemIntegrity::Altered { .. })
    ));
}

#[test]
fn a_checklist_that_someone_else_has_open_is_not_copied_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client V", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let other = actor("OFFICE\\nikos", "Nikos", "NI");
    mark_list_open(&list, &other).unwrap();
    assert!(item_is_busy(&list, &admin));
    let dest = docs(&project).join("Fieldwork");
    let err = copy_item(&project.root, &list, &dest, &admin).unwrap_err();
    assert!(matches!(err, arke_project::Error::ChecklistOpen));
    for path in [list.as_path(), list.parent().unwrap()] {
        let err = arke_project::check_delete(&project.root, path, &admin).unwrap_err();
        assert!(matches!(err, arke_project::Error::ChecklistOpen));
    }

    // One's own is no reason.
    clear_list_open(&list, &other);
    mark_list_open(&list, &admin).unwrap();
    assert!(!item_is_busy(&list, &admin));
    assert!(copy_item(&project.root, &list, &dest, &admin).is_ok());
    arke_project::check_delete(&project.root, &list, &admin).unwrap();
}

#[test]
fn an_open_checklist_can_be_moved() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Move", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    mark_list_open(&list, &admin).unwrap();
    let dest = docs(&project).join("Fieldwork");
    let moved = move_item(&project.root, &list, &dest, &admin).unwrap();
    assert!(moved.exists());
    assert!(!list.exists());
    assert!(list_is_open(&project.root, &moved));
}

#[test]
fn copy_and_move_into_the_project_show_in_the_tree() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Drop", &admin).unwrap();
    let incoming = dir.path().join("notes.txt");
    fs::write(&incoming, b"field notes").unwrap();
    let copied = copy_item(
        &project.root,
        &incoming,
        &docs(&project).join("Fieldwork"),
        &admin,
    )
    .unwrap();
    assert!(copied.exists());
    assert!(incoming.exists(), "copy leaves the source in place");
    let tree = list_tree(&project.root).unwrap();
    assert!(
        tree_has(&tree, &copied),
        "copied file is in the project tree"
    );

    let source = dir.path().join("workpaper.txt");
    fs::write(&source, b"workpaper").unwrap();
    let staged = copy_item(&project.root, &source, &docs(&project), &admin).unwrap();
    let moved = move_item(
        &project.root,
        &staged,
        &docs(&project).join("Completion"),
        &admin,
    )
    .unwrap();
    assert!(moved.exists());
    assert!(!staged.exists());
    let tree = list_tree(&project.root).unwrap();
    assert!(tree_has(&tree, &moved), "moved file is in the project tree");
    stamp_new_files(&project.root, &admin);
}

fn tree_has(item: &arke_project::TreeItem, path: &std::path::Path) -> bool {
    item.path == path || item.children.iter().any(|child| tree_has(child, path))
}

#[test]
fn a_completed_step_keeps_its_answer_until_unmarked() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client W", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap();
    let step_id = start.groups[0].steps[0].id.clone();
    save_answers(
        &list,
        &[StepPatch {
            step_id: step_id.clone(),
            expected_revision: 0,
            value: Some(AnswerValue::Choice("yes".into())),
            comment: String::new(),
            complete: true,
        }],
        &admin,
    )
    .unwrap();
    let err = save_answers(
        &list,
        &[StepPatch {
            step_id: step_id.clone(),
            expected_revision: 1,
            value: Some(AnswerValue::Choice("no".into())),
            comment: String::new(),
            complete: true,
        }],
        &admin,
    )
    .unwrap_err();
    assert!(matches!(err, arke_project::Error::StepComplete));
    let err = update_step(&list, &step_id, "A1", "changed", AnswerType::YesNo, &admin).unwrap_err();
    assert!(matches!(err, arke_project::Error::StepComplete));
    save_answers(
        &list,
        &[StepPatch {
            step_id: step_id.clone(),
            expected_revision: 1,
            value: Some(AnswerValue::Choice("yes".into())),
            comment: String::new(),
            complete: false,
        }],
        &admin,
    )
    .unwrap();
    let saved = load_checklist(&list).unwrap();
    assert!(!saved.step(&step_id).unwrap().answer.complete);
}

#[test]
fn project_details_summary_and_step_rules_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client D", &admin).unwrap();
    save_details(
        &project.root,
        &admin,
        ProjectDetails {
            client: "Northwind".into(),
            period: "2026".into(),
            address: "1 Harbour".into(),
            contacts: "Ada".into(),
            purpose: "Year end".into(),
        },
    )
    .unwrap();
    let loaded = load_project(&project.root).unwrap();
    assert_eq!(loaded.state.details.client, "Northwind");
    assert_eq!(loaded.state.details.purpose, "Year end");
    let summary = project_summary(&project.root);
    assert!(summary.members >= 1);
    assert!(summary.checklists >= 1);
    assert!(summary.folders >= 1);

    let list = docs(&project).join("Planning").join("Planning.list");
    let start = load_checklist(&list).unwrap();
    let source = start.groups[0].steps[0].id.clone();
    let target = start.groups[0].steps[1].id.clone();
    set_step_rules(
        &list,
        &source,
        &[],
        vec![StepRule {
            id: "r1".into(),
            when: RuleWhen::Incomplete,
            targets: vec![target.clone()],
            tags: Vec::new(),
            cell: None,
            spots: Vec::new(),
        }],
        &admin,
    )
    .unwrap();
    let saved = load_checklist(&list).unwrap();
    assert_eq!(saved.step(&source).unwrap().rules.len(), 1);
    assert!(
        !arke_project::Verdict::of(&[arke_project::Placed::untagged(&saved)]).shows_step(&target)
    );
}

#[test]
fn files_opened_from_the_project_are_resealed_on_close() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client O", &admin).unwrap();
    let notes = docs(&project).join("Fieldwork").join("memo.txt");
    fs::write(&notes, b"original").unwrap();
    stamp_new_files(&project.root, &admin);
    let key = ".slide-docs/Fieldwork/memo.txt";
    note_project_open(&project.root, &notes, &admin);
    fs::write(&notes, b"edited in the open project").unwrap();
    let opened = scan_integrity(&project.root);
    assert!(matches!(opened.get(key), Some(ItemIntegrity::Clean)));
    reseal_project_opens(&project.root, &admin);
    let resealed = scan_integrity(&project.root);
    assert!(matches!(resealed.get(key), Some(ItemIntegrity::Clean)));
    fs::write(&notes, b"changed after the project closed").unwrap();
    let later = scan_integrity(&project.root);
    assert!(matches!(
        later.get(key),
        Some(ItemIntegrity::Altered { .. })
    ));
}

#[test]
fn unchanged_files_are_not_hashed_again() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client V", &admin).unwrap();
    let notes = docs(&project).join("Fieldwork").join("memo.txt");
    fs::write(&notes, b"original").unwrap();
    stamp_new_files(&project.root, &admin);
    let _ = scan_integrity(&project.root);
    let (_, hashed) = scan_integrity_counted(&project.root, &mut |_, _| {});
    assert_eq!(hashed, 0);
    fs::write(&notes, b"changed outside").unwrap();
    let (altered, hashed) = scan_integrity_counted(&project.root, &mut |_, _| {});
    assert!(hashed > 0);
    assert!(matches!(
        altered.get(".slide-docs/Fieldwork/memo.txt"),
        Some(ItemIntegrity::Altered { .. })
    ));
}

#[test]
fn old_sha256_stamps_still_detect_outside_edits() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client W", &admin).unwrap();
    let notes = docs(&project).join("Fieldwork").join("memo.txt");
    fs::write(&notes, b"original").unwrap();
    let key = ".slide-docs/Fieldwork/memo.txt";
    let stamp = format!(
        "{{\"inventoried\":true,\"sealed\":false,\"items\":{{\"{key}\":{{\"hash\":\"0682c5f2076f099c34cfdd15a9e063849ed437a49677e6fcc5b4198c76575be5\",\"at\":1,\"account\":\"\",\"name\":\"\"}}}}}}"
    );
    fs::write(
        project.root.join(".slide-data").join("checksums.json"),
        stamp,
    )
    .unwrap();
    let clean = scan_integrity(&project.root);
    assert!(matches!(clean.get(key), Some(ItemIntegrity::Clean)));
    fs::write(&notes, b"changed outside").unwrap();
    let altered = scan_integrity(&project.root);
    assert!(matches!(
        altered.get(key),
        Some(ItemIntegrity::Altered { .. })
    ));
}

#[test]
fn the_codes_of_new_steps_begin_as_the_checklist_is_called() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client C", &admin).unwrap();
    let folder = docs(&project).join("Planning");
    let make = || create_checklist(&project.root, &folder, "Checklist", &admin).unwrap();
    let codes = |path: &std::path::Path| -> Vec<String> {
        let list = load_checklist(path).unwrap();
        let steps = list.groups.iter().flat_map(|group| &group.steps);
        steps.map(|step| step.code.clone()).collect()
    };
    let rename = |path: &std::path::Path, name| rename_item(&project.root, path, name, &admin);
    let first = make();
    assert_eq!(codes(&first), ["CHECK-001"]);
    let named = rename(&first, "Substantive test.list").unwrap();
    assert_eq!(codes(&named), ["SUBST-001"]);
    // The next one is there beside another, and is named as well.
    let (_kept, second) = (make(), make());
    let second = rename(&second, "01 IT controls").unwrap();
    assert_eq!(codes(&second), ["IT-001"]);
    assert_eq!(load_checklist(&second).unwrap().title, "01 IT controls");
    add_step(&named, None, &admin).unwrap();
    add_group(&named, "More", &admin).unwrap();
    assert_eq!(codes(&named), ["SUBST-001", "SUBST-002", "SUBST-003"]);
    // Codes in use stay with a later name, and new steps go by it.
    let later = rename(&named, "Έλεγχος").unwrap();
    add_step(&later, None, &admin).unwrap();
    assert_eq!(
        codes(&later),
        ["SUBST-001", "SUBST-002", "SUBST-003", "ΈΛΕΓΧ-001"]
    );
    let digits = rename(&make(), "2026").unwrap();
    assert_eq!(codes(&digits), ["NEW-001"]);
}

/// The only mark of an open checklist in a project.
fn open_mark(root: &std::path::Path) -> std::path::PathBuf {
    let dir = root.join(".slide-data").join("open");
    let mut marks = fs::read_dir(dir).unwrap().flatten();
    marks.next().unwrap().path()
}

#[test]
fn how_old_a_mark_is_goes_by_the_disk_and_not_by_what_it_says() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Clock", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    mark_list_open(&list, &admin).unwrap();
    let mark = open_mark(&project.root);
    // The computer that wrote it is an hour behind.
    let text = fs::read_to_string(&mark).unwrap();
    let mut held: serde_json::Value = serde_json::from_str(&text).unwrap();
    held["at"] = (held["at"].as_u64().unwrap() - 3600).into();
    fs::write(&mark, held.to_string()).unwrap();
    assert!(list_is_open(&project.root, &list));
    // One that nobody has written for a while is a leftover.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    let file = fs::OpenOptions::new().write(true).open(&mark).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    assert!(!list_is_open(&project.root, &list));
}

#[test]
fn a_checklist_is_moved_only_after_a_save_of_it_ended() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Wait", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    let id = load_checklist(&list).unwrap().id;
    let locks = project.root.join(".slide-data").join("locks");
    fs::create_dir_all(&locks).unwrap();
    let lock = locks.join(format!("{id}.lock"));
    fs::write(&lock, "a save").unwrap();
    std::thread::scope(|scope| {
        let moving = scope.spawn(|| {
            let planning = docs(&project).join("Planning");
            rename_item(&project.root, &planning, "Plan", &admin).unwrap()
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(list.exists() && !moving.is_finished());
        fs::remove_file(&lock).unwrap();
        assert!(moving.join().unwrap().join("Planning.list").exists());
    });
}

#[test]
#[cfg(windows)]
fn a_signed_checklist_stays_locked_under_its_name_in_other_capitals() {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("OFFICE\\maria", "Maria", "MA");
    let project = create_project(dir.path(), "Client Case", &admin).unwrap();
    let list = docs(&project).join("Planning").join("Planning.list");
    set_sign_mark(&project.root, &list, &admin, "preparer", true).unwrap();
    let planning = docs(&project).join("Planning");
    rename_item(&project.root, &planning, "PLANNING", &admin).unwrap();
    // A page that has it open still has the old name.
    let start = load_checklist(&list).unwrap();
    let patch = StepPatch {
        step_id: start.groups[0].steps[0].id.clone(),
        expected_revision: 0,
        value: Some(AnswerValue::Choice("yes".into())),
        comment: String::new(),
        complete: true,
    };
    let refused = save_answers(&list, &[patch], &admin);
    assert!(matches!(refused, Err(arke_project::Error::SignedLocked)));
    assert!(arke_project::list_is_locked(&project.root, &list));
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Checklist rights: who may edit, answer and complete steps, enforced when saving.

#![expect(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, ChecklistRight, Error, ProjectPolicies, Role, RuleWhen,
    SaveOutcome, StepPatch, StepRule, add_step, approve_member, create_project, delete_steps,
    docs_dir, load_checklist, load_project, move_step, request_role, save_answers, save_setup,
    set_step_rules, update_step,
};

fn actor(account: &str, initials: &str) -> Actor {
    Actor {
        account: format!("OFFICE\\{account}"),
        name: account.into(),
        initials: initials.into(),
    }
}

struct Team {
    _dir: tempfile::TempDir,
    root: PathBuf,
    list: PathBuf,
    admin: Actor,
    member: Actor,
}

fn team(role: Role, change: impl FnOnce(&mut ProjectPolicies)) -> Team {
    let dir = tempfile::tempdir().unwrap();
    let admin = actor("maria", "MA");
    let project = create_project(dir.path(), "Rights", &admin).unwrap();
    let mut policies = ProjectPolicies::default();
    change(&mut policies);
    save_setup(&project.root, &admin, policies).unwrap();
    let member = actor("eleni", "EL");
    request_role(&project.root, &member, role).unwrap();
    approve_member(&project.root, &admin, &member.account).unwrap();
    Team {
        list: docs_dir(&project.root)
            .join("Planning")
            .join("Planning.list"),
        root: project.root,
        _dir: dir,
        admin,
        member,
    }
}

fn patch(list: &Path, step: &str, comment: Option<&str>, complete: bool) -> StepPatch {
    let list = load_checklist(list).unwrap();
    let answer = &list.step(step).unwrap().answer;
    StepPatch {
        step_id: step.into(),
        expected_revision: answer.revision,
        value: answer.value.clone(),
        comment: comment.map_or_else(|| answer.comment.clone(), Into::into),
        complete,
    }
}

fn first_step(list: &Path) -> String {
    load_checklist(list).unwrap().groups[0].steps[0].id.clone()
}

#[test]
fn the_default_rights_match_the_agreed_table() {
    let rights = ProjectPolicies::default().rights();
    for right in ChecklistRight::ALL {
        let edits = right == ChecklistRight::AuthorMode || right.needs_author_mode();
        assert!(rights.allows(right, Role::Admin), "{right:?}");
        assert!(rights.allows(right, Role::Author), "{right:?}");
        assert_eq!(rights.allows(right, Role::Preparer), !edits, "{right:?}");
        assert_eq!(rights.allows(right, Role::Reviewer), !edits, "{right:?}");
        assert!(!rights.allows(right, Role::Viewer), "{right:?}");
    }
}

#[test]
fn an_older_project_keeps_the_edit_rights_it_gave() {
    let mut old = serde_json::to_value(ProjectPolicies::default()).unwrap();
    assert!(old.get("checklist_rights").is_none());
    old["edit_author"] = false.into();
    old["edit_preparer"] = true.into();
    let rights = serde_json::from_value::<ProjectPolicies>(old)
        .unwrap()
        .rights();
    for right in ChecklistRight::ALL {
        assert!(rights.allows(right, Role::Preparer), "{right:?}");
    }
    assert!(!rights.allows(ChecklistRight::AuthorMode, Role::Author));
    assert!(!rights.allows(ChecklistRight::EditSteps, Role::Author));
}

#[test]
fn an_older_slide_never_gets_more_than_the_new_rights_give() {
    let mut policies = ProjectPolicies::default();
    policies.set_right(ChecklistRight::AuthorMode, Role::Preparer, true);
    policies.set_right(ChecklistRight::EditSteps, Role::Preparer, true);
    policies.set_right(ChecklistRight::RemoveSteps, Role::Author, false);
    assert!(!policies.edit_preparer, "may edit but not remove");
    assert!(!policies.edit_author, "may no longer remove");
    policies.set_right(ChecklistRight::RemoveSteps, Role::Author, true);
    assert!(policies.edit_author);
}

#[test]
fn each_editing_right_is_enforced_on_its_own() {
    let held = [
        ChecklistRight::EditSteps,
        ChecklistRight::RemoveSteps,
        ChecklistRight::Reorder,
        ChecklistRight::RulesTags,
    ];
    for right in held {
        let team = team(Role::Preparer, |policies| {
            policies.set_right(ChecklistRight::AuthorMode, Role::Preparer, true);
            policies.set_right(right, Role::Preparer, true);
        });
        let (list, who) = (&team.list, &team.member);
        add_step(list, None, &team.admin).unwrap();
        let step = first_step(list);
        let rule = StepRule {
            id: "rule".into(),
            when: RuleWhen::Yes,
            targets: vec![],
            tags: vec![],
            cell: None,
            spots: Vec::new(),
        };
        let results = [
            (
                ChecklistRight::EditSteps,
                update_step(list, &step, "A", "B", AnswerType::YesNo, who),
            ),
            (ChecklistRight::EditSteps, add_step(list, None, who)),
            (ChecklistRight::Reorder, move_step(list, &step, 1, who)),
            (
                ChecklistRight::RulesTags,
                set_step_rules(list, &step, &[], vec![rule], who),
            ),
            (
                ChecklistRight::RemoveSteps,
                delete_steps(list, &[step], who).map(|(list, _)| list),
            ),
        ];
        for (needed, result) in results {
            if needed == right {
                assert!(result.is_ok(), "{right:?} allows its own change");
            } else {
                assert!(
                    matches!(result, Err(Error::ChecklistLocked)),
                    "{right:?} does not allow {needed:?}"
                );
            }
        }
    }
}

#[test]
fn an_editing_right_without_author_mode_does_nothing() {
    let team = team(Role::Preparer, |policies| {
        policies.set_right(ChecklistRight::EditSteps, Role::Preparer, true);
    });
    assert!(matches!(
        add_step(&team.list, None, &team.member),
        Err(Error::ChecklistLocked)
    ));
}

#[test]
fn a_viewer_cannot_answer_or_complete() {
    let team = team(Role::Viewer, |_| {});
    let step = first_step(&team.list);
    let before = load_checklist(&team.list).unwrap();
    for change in [
        patch(&team.list, &step, Some("note"), false),
        patch(&team.list, &step, None, true),
        patch(&team.list, &step, None, false),
    ] {
        assert!(matches!(
            save_answers(&team.list, &[change], &team.member),
            Err(Error::AnswerLocked)
        ));
    }
    assert_eq!(load_checklist(&team.list).unwrap(), before);
}

#[test]
fn answering_and_completing_are_separate_rights() {
    let answers = team(Role::Preparer, |policies| {
        policies.set_right(ChecklistRight::Complete, Role::Preparer, false);
    });
    let step = first_step(&answers.list);
    let note = patch(&answers.list, &step, Some("note"), false);
    save_answers(&answers.list, &[note], &answers.member).unwrap();
    let done = patch(&answers.list, &step, None, true);
    assert!(matches!(
        save_answers(&answers.list, &[done], &answers.member),
        Err(Error::CompleteLocked)
    ));

    let completes = team(Role::Reviewer, |policies| {
        policies.set_right(ChecklistRight::Answer, Role::Reviewer, false);
    });
    let step = first_step(&completes.list);
    let mut answered = patch(&completes.list, &step, None, false);
    answered.value = Some(AnswerValue::Text("changed".into()));
    answered.comment = "changed".into();
    assert!(matches!(
        save_answers(&completes.list, &[answered], &completes.member),
        Err(Error::AnswerLocked)
    ));
    let done = patch(&completes.list, &step, None, true);
    assert!(matches!(
        save_answers(&completes.list, &[done], &completes.member),
        Err(Error::AnswerMissing)
    ));
    let mut answered = patch(&completes.list, &step, None, false);
    answered.value = Some(AnswerValue::Choice("yes".into()));
    save_answers(&completes.list, &[answered], &completes.admin).unwrap();
    let done = patch(&completes.list, &step, None, true);
    save_answers(&completes.list, &[done], &completes.member).unwrap();
}

#[test]
fn saving_a_completed_step_unchanged_keeps_who_completed_it() {
    let team = team(Role::Preparer, |_| {});
    let step = first_step(&team.list);
    let mut done = patch(&team.list, &step, None, true);
    done.value = Some(AnswerValue::Choice("yes".into()));
    save_answers(&team.list, &[done], &team.admin).unwrap();
    let again = patch(&team.list, &step, None, true);
    let SaveOutcome::Saved(list) = save_answers(&team.list, &[again], &team.member).unwrap();
    assert_eq!(
        list.step(&step).unwrap().answer.initials.as_deref(),
        Some("MA")
    );
}

#[test]
fn a_pending_member_holds_no_rights() {
    let team = team(Role::Preparer, |_| {});
    let waiting = actor("nikos", "NI");
    request_role(&team.root, &waiting, Role::Author).unwrap();
    let project = load_project(&team.root).unwrap();
    for right in ChecklistRight::ALL {
        assert!(!project.state.may(&waiting.account, right));
    }
}

#[test]
fn who_may_update_from_a_library_is_a_right_of_its_own() {
    let mut policies = ProjectPolicies::default();
    // Until it is set, whoever may add from a library.
    assert!(policies.may_update(Role::Author) && !policies.may_update(Role::Reviewer));
    policies.set_may_update(Role::Reviewer, true);
    policies.library_author = false;
    assert!(policies.may_update(Role::Author) && policies.may_update(Role::Reviewer));
    policies.set_may_update(Role::Author, false);
    assert!(!policies.may_update(Role::Author));
    assert!(policies.may_update(Role::Admin) && !policies.may_update(Role::Viewer));

    let allowed = |held: &Team| {
        let picks = arke_project::Picks::new();
        let folder = held.root.parent().unwrap();
        let done = arke_project::apply_update(&held.root, folder, "none", &picks, "", &held.member);
        !matches!(done, Err(Error::UpdateLocked))
    };
    let only_update = |p: &mut ProjectPolicies| p.set_may_update(Role::Reviewer, true);
    assert!(allowed(&team(Role::Reviewer, only_update)));
    let only_add = |p: &mut ProjectPolicies| p.set_may_update(Role::Author, false);
    assert!(!allowed(&team(Role::Author, only_add)));
}

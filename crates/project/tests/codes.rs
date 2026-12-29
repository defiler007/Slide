// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Giving the steps of a checklist other codes.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, CellId, Checklist, Error, NumberStyle, Placed, Renumber,
    Role, RuleWhen, Step, StepPatch, StepRule, TableEdit, Verdict, add_step, add_table_step,
    clean_code_begin, code_begin, create_checklist, create_project, docs_dir, edit_table,
    load_checklist, load_history, new_codes, recommended_code, renumber_steps, save_answers,
    set_checklist_title, set_signoff, set_step_rules, update_step,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    World { _dir: dir, root }
}

impl World {
    /// A checklist whose steps have these codes. Those with a `#` are tables.
    fn list(&self, title: &str, codes: &[&str]) -> PathBuf {
        let path = create_checklist(&self.root, &docs_dir(&self.root), title, &me()).unwrap();
        for code in &codes[1..] {
            if code.contains('#') {
                add_table_step(&path, None, 3, 3, &me()).unwrap();
            } else {
                add_step(&path, None, &me()).unwrap();
            }
        }
        for (step, code) in steps(&load_checklist(&path).unwrap()).iter().zip(codes) {
            recode(&path, step, &code.replace('#', ""));
        }
        path
    }
}

fn recode(path: &Path, step: &Step, code: &str) {
    update_step(path, &step.id, code, &step.text, step.answer_type, &me()).unwrap();
}

fn steps(list: &Checklist) -> Vec<Step> {
    let steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.cloned().collect()
}

fn codes(path: &Path) -> Vec<String> {
    let steps = steps(&load_checklist(path).unwrap());
    steps.into_iter().map(|step| step.code).collect()
}

fn cell(step: &Step, column: usize, row: usize) -> CellId {
    step.grid(None).unwrap().rows[row].cells[column].id.clone()
}

#[test]
fn only_blank_and_repeated_codes_change() {
    let world = world();
    let held = ["SUBST-001", "subst-001", "", "SUBST-003", "Cash", "CASH"];
    let list = world.list("Substantive test", &held);
    let before = load_checklist(&list).unwrap();
    let foreseen = new_codes(&before, "SUBST", Renumber::Gaps);
    let after = renumber_steps(&list, "SUBST", Renumber::Gaps, &me()).unwrap();
    let now = [
        "SUBST-001",
        "SUBST-002",
        "SUBST-004",
        "SUBST-003",
        "Cash",
        "SUBST-005",
    ];
    assert_eq!(codes(&list), now);
    assert_eq!(after.revision, before.revision + 1);
    for new in &foreseen {
        assert_eq!(after.step(&new.step_id).unwrap().code, new.code);
    }
    assert_eq!(foreseen.len(), 3);
    // Nothing is left to do, so nothing is written.
    let again = renumber_steps(&list, "SUBST", Renumber::Gaps, &me()).unwrap();
    assert_eq!(again.revision, after.revision);
}

#[test]
fn all_steps_get_codes_in_their_order() {
    let world = world();
    let list = world.list("Substantive test", &["9", "SUBST-001", "", "SUBST-004"]);
    let held = load_checklist(&list).unwrap();
    assert_eq!(code_begin(&held), "SUBST");
    renumber_steps(&list, &code_begin(&held), Renumber::All, &me()).unwrap();
    let now = ["SUBST-001", "SUBST-002", "SUBST-003", "SUBST-004"];
    assert_eq!(codes(&list), now);
    let events = load_history(&world.root).unwrap();
    let mut events = events.iter();
    let event = events
        .find(|event| event.action == "renumber_steps")
        .unwrap();
    let told = "9 > SUBST-001, SUBST-001 > SUBST-002, (none) > SUBST-003";
    assert_eq!(
        event.detail,
        format!("renumbered steps in Substantive test: {told}")
    );
}

#[test]
fn new_steps_go_on_with_the_chosen_code() {
    let world = world();
    let list = world.list("Substantive test", &["1", "2"]);
    renumber_steps(&list, " AR-", Renumber::All, &me()).unwrap();
    add_step(&list, None, &me()).unwrap();
    assert_eq!(codes(&list), ["AR-001", "AR-002", "AR-003"]);
    set_checklist_title(&list, "Receivables", &me()).unwrap();
    assert_eq!(code_begin(&load_checklist(&list).unwrap()), "AR");
    // The recommended one follows the title again.
    renumber_steps(&list, "RECEI", Renumber::All, &me()).unwrap();
    set_checklist_title(&list, "Payables", &me()).unwrap();
    assert_eq!(code_begin(&load_checklist(&list).unwrap()), "PAYAB");
}

#[test]
fn what_codes_can_begin_with() {
    let clean = |typed| clean_code_begin(typed);
    // In capitals this letter is three signs.
    assert_eq!(recommended_code("Μαΐου 2026"), "ΜΑΙΟΥ");
    assert_eq!(clean(" SUBST- ").as_deref(), Some("SUBST"));
    assert_eq!(clean("Α.1/β").as_deref(), Some("Α.1/β"));
    for wrong in ["", " - ", "A!B", "A'B", "[A]", "A,B", &"A".repeat(21)] {
        assert_eq!(clean(wrong), None, "{wrong}");
    }
    let world = world();
    let list = world.list("Cash", &["1"]);
    assert!(renumber_steps(&list, "'", Renumber::All, &me()).is_err());
    assert_eq!(codes(&list), ["1"]);
}

#[test]
fn a_completed_step_keeps_its_answer_and_a_signed_checklist_its_codes() {
    let world = world();
    let list = world.list("Cash", &["1", "2"]);
    let step = steps(&load_checklist(&list).unwrap()).remove(0);
    let patch = StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: Some(AnswerValue::Text("Done".into())),
        comment: "Seen".into(),
        complete: true,
    };
    save_answers(&list, &[patch], &me()).unwrap();
    let answer = load_checklist(&list)
        .unwrap()
        .step(&step.id)
        .unwrap()
        .answer
        .clone();
    renumber_steps(&list, "CASH", Renumber::All, &me()).unwrap();
    let held = load_checklist(&list).unwrap();
    assert_eq!(held.step(&step.id).unwrap().code, "CASH-001");
    assert_eq!(held.step(&step.id).unwrap().answer, answer);

    set_signoff(&world.root, &list, &me(), Role::Admin, true).unwrap();
    let refused = renumber_steps(&list, "A", Renumber::All, &me());
    assert!(matches!(refused, Err(Error::SignedLocked)));
    assert_eq!(codes(&list), ["CASH-001", "CASH-002"]);
}

/// Two tables that take each other's code, with a formula and rules that mean them, also from
/// another checklist.
#[test]
fn formulas_and_rules_follow_also_from_other_checklists() {
    let world = world();
    // The codes the tables get are each other's.
    let tests = world.list("Substantive test", &["Q", "SUBST-003#", "SUBST-002#"]);
    let plan = world.list("Planning", &["Q2", "T#"]);
    let style = NumberStyle::default();
    let read = || [&tests, &plan].map(|path| load_checklist(path).unwrap());
    let (first, second) = {
        let steps = steps(&read()[0]);
        (steps[1].clone(), steps[2].clone())
    };
    let sheet = steps(&read()[1])[1].clone();
    let write = |path: &Path, step: &Step, at: CellId, typed: &str| {
        let lists = read();
        let book = Book::of_lists(&lists);
        let text = if typed.starts_with('=') {
            book.read(&step.id, &at, typed, &style).unwrap()
        } else {
            typed.to_owned()
        };
        edit_table(path, &step.id, &[TableEdit::Write(vec![(at, text)])], &me()).unwrap();
    };
    write(&tests, &first, cell(&first, 0, 0), "7");
    write(&tests, &second, cell(&second, 0, 0), "100");
    write(&tests, &second, cell(&second, 1, 1), "='SUBST-003'!A1*2");
    let taken = "='SUBST-003'!A1*3";
    write(&plan, &sheet, cell(&sheet, 1, 1), taken);
    let question = steps(&read()[1])[0].clone();
    let question_type = AnswerType::YesNo;
    update_step(&plan, &question.id, "Q2", "?", question_type, &me()).unwrap();
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::No,
        targets: vec![first.id.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    set_step_rules(&plan, &question.id, &[], vec![rule], &me()).unwrap();

    renumber_steps(&tests, "SUBST", Renumber::All, &me()).unwrap();

    assert_eq!(codes(&tests), ["SUBST-001", "SUBST-002", "SUBST-003"]);
    let lists = read();
    assert_eq!(lists[0].step(&first.id).unwrap().code, "SUBST-002");
    let book = Book::of_lists(&lists);
    let typed = |step: &Step| {
        let at = cell(step, 1, 1);
        let held = lists.iter().find_map(|list| list.step(&step.id)).unwrap();
        let text = held.grid(None).unwrap().cell(&at).unwrap().text.clone();
        book.typed(&step.id, &at, &text, &style)
    };
    assert_eq!(typed(&second), "='SUBST-002'!A1*2");
    assert_eq!(typed(&sheet), "='SUBST-002'!A1*3");
    let placed = || [Placed::untagged(&lists[0]), Placed::untagged(&lists[1])];
    let verdict = Verdict::of(&placed());
    let results = book.work_out(&[&second.id, &sheet.id], verdict.cells());
    for (step, worth) in [(&second, "14"), (&sheet, "21")] {
        let held = lists.iter().find_map(|list| list.step(&step.id)).unwrap();
        let mut grid = held.grid(None).unwrap();
        results.put_in(&step.id, &mut grid);
        let figure = &grid.cell(&cell(step, 1, 1)).unwrap().figure;
        assert_eq!(figure.shown(None, &style), worth);
    }

    // The rule still hides the same table.
    let patch = StepPatch {
        step_id: question.id.clone(),
        expected_revision: lists[1].step(&question.id).unwrap().answer.revision,
        value: Some(AnswerValue::Choice("no".into())),
        comment: String::new(),
        complete: true,
    };
    save_answers(&plan, &[patch], &me()).unwrap();
    let lists = read();
    let verdict = Verdict::of(&[Placed::untagged(&lists[0]), Placed::untagged(&lists[1])]);
    assert!(!verdict.shows_step(&first.id) && verdict.shows_step(&second.id));
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking changes of a checklist back, and making them once more.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, CellId, Checklist, ChecklistRight, Error, ListChange, Renumber,
    Role, RuleWhen, StepPatch, StepRule, TableEdit, TableEntries, add_group, add_step,
    add_table_step, approve_member, create_checklist, create_project, delete_group,
    delete_project_tag, delete_steps, docs_dir, edit_table, load_checklist, place_group,
    place_step, recorded, rename_group, renumber_steps, request_role, save_answers,
    save_project_tag, set_cell_tags, set_checklist_title, set_group_tags, set_step_rules,
    set_step_tags, take_back, update_step,
};

fn person(name: &str) -> Actor {
    Actor {
        account: name.to_lowercase(),
        name: name.into(),
        initials: name[..2].to_uppercase(),
    }
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    path: PathBuf,
    me: Actor,
    other: Actor,
    tags: Vec<u64>,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let (me, other) = (person("Maria"), person("Nikos"));
    let root = create_project(dir.path(), "Client", &me).unwrap().root;
    request_role(&root, &other, Role::Author).unwrap();
    approve_member(&root, &me, &other.account).unwrap();
    let path = create_checklist(&root, &docs_dir(&root), "Loans", &me).unwrap();
    for _ in 0..2 {
        add_step(&path, None, &me).unwrap();
    }
    add_group(&path, "More", &me).unwrap();
    add_table_step(&path, None, 3, 3, &me).unwrap();
    let tags = ["Cash", "Tax"].map(|name| {
        let state = save_project_tag(&root, &me, None, name, "", 0).unwrap();
        state.tags.last().unwrap().id
    });
    World {
        _dir: dir,
        root,
        path,
        me,
        other,
        tags: tags.to_vec(),
    }
}

/// All that Undo is about: not how often something was saved.
fn plain(mut list: Checklist) -> Checklist {
    list.revision = 0;
    list.tag_source = None;
    list.format = 0;
    for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
        step.answer.revision = 0;
        // An empty text is no answer.
        step.answer.value = step.answer.value.take().and_then(AnswerValue::unless_blank);
        // Rules have no order that means something.
        step.rules.sort_by(|a, b| a.id.cmp(&b.id));
    }
    list
}

impl World {
    fn now(&self) -> Checklist {
        plain(load_checklist(&self.path).unwrap())
    }

    fn steps(&self) -> Vec<String> {
        let list = self.now();
        let steps = list.groups.iter().flat_map(|group| &group.steps);
        steps.map(|step| step.id.clone()).collect()
    }

    fn edit<T>(&self, edit: impl FnOnce(&Path, &Actor) -> Result<T, Error>) -> ListChange {
        let (done, change) = recorded(&self.path, || edit(&self.path, &self.me));
        done.unwrap();
        change.unwrap()
    }

    fn back(&self, change: &ListChange) -> Result<Checklist, Error> {
        take_back(&self.path, change, ChecklistRight::EditSteps, &self.me)
    }

    fn answer(&self, who: &Actor, step: &str, text: &str, complete: bool) -> ListChange {
        let list = load_checklist(&self.path).unwrap();
        let patch = StepPatch {
            step_id: step.into(),
            expected_revision: list.step(step).unwrap().answer.revision,
            value: Some(AnswerValue::Text(text.into())),
            comment: format!("about {text}"),
            complete,
        };
        let (done, change) = recorded(&self.path, || save_answers(&self.path, &[patch], who));
        done.unwrap();
        change.unwrap()
    }
}

#[test]
fn an_edit_that_changes_nothing_is_nothing_to_take_back() {
    let world = world();
    let steps = world.steps();
    let (_, change) = recorded(&world.path, || {
        let list = load_checklist(&world.path).unwrap();
        let step = list.step(&steps[0]).unwrap();
        update_step(
            &world.path,
            &steps[0],
            &step.code,
            &step.text,
            step.answer_type,
            &world.me,
        )
    });
    assert_eq!(change, None);
    // What happens in another checklist is not this one's.
    let (_, change) = recorded(&world.root, || add_step(&world.path, None, &world.me));
    assert_eq!(change, None);
}

#[test]
fn a_completed_step_gets_the_mark_back_that_it_had() {
    let world = world();
    let step = &world.steps()[0];
    world.answer(&world.other, step, "Yes", true);
    let done = world.now();
    let list = load_checklist(&world.path).unwrap();
    let answer = list.step(step).unwrap().answer.clone();
    let open = StepPatch {
        step_id: step.clone(),
        expected_revision: answer.revision,
        value: answer.value,
        comment: answer.comment,
        complete: false,
    };
    let opened = world.edit(|path, me| save_answers(path, std::slice::from_ref(&open), me));
    assert_eq!(opened.answers(), Some((false, true)));
    // Who completed it, and when, is as before.
    world.back(&opened).unwrap();
    assert_eq!(world.now(), done);
    let list = load_checklist(&world.path).unwrap();
    assert_eq!(
        list.step(step).unwrap().answer.initials.as_deref(),
        Some("NI")
    );

    // It is not said to be complete with another answer than it was.
    let again = opened.reversed();
    world.back(&again).unwrap();
    world.answer(&world.me, step, "No", false);
    let refused = world.back(&again.reversed());
    assert!(matches!(refused, Err(Error::ChangedSince)), "{refused:?}");
}

#[test]
fn what_others_did_meanwhile_stays() {
    let world = world();
    let steps = world.steps();
    let update = |who: &Actor, step: &str, text: &str| {
        let list = load_checklist(&world.path).unwrap();
        let held = list.step(step).unwrap();
        update_step(&world.path, step, &held.code, text, held.answer_type, who).unwrap();
    };
    let mine = world.edit(|path, me| {
        let list = load_checklist(path)?;
        let held = list.step(&steps[0]).unwrap();
        update_step(path, &steps[0], &held.code, "Mine", held.answer_type, me)
    });
    let deleted = world.edit(|path, me| delete_steps(path, &steps[1..2], me));
    let moved = world.edit(|path, me| place_step(path, &steps[2], Some(&steps[0]), None, me));
    // Another step is written and one is added.
    update(&world.other, &steps[2], "Theirs");
    add_step(&world.path, None, &world.other).unwrap();
    for change in [&moved, &deleted, &mine] {
        world.back(change).unwrap();
    }
    let now = world.steps();
    assert_eq!(now[..steps.len()], steps[..]);
    assert_eq!(now.len(), steps.len() + 1);
    let list = world.now();
    assert_eq!(list.step(&steps[2]).unwrap().text, "Theirs");
    assert_ne!(list.step(&steps[0]).unwrap().text, "Mine");

    // The same text was written by someone else: nothing is done at all.
    world.back(&mine.clone().reversed()).unwrap();
    update(&world.other, &steps[0], "Theirs");
    let was = world.now();
    let refused = world.back(&mine);
    assert!(matches!(refused, Err(Error::ChangedSince)), "{refused:?}");
    assert_eq!(world.now(), was);
}

#[test]
fn a_deleted_group_comes_back_with_its_steps() {
    let world = world();
    let was = world.now();
    let group = |ix: usize| {
        let group = &was.groups[ix];
        let steps: Vec<_> = group.steps.iter().map(|step| step.id.clone()).collect();
        (group.id.clone(), steps)
    };
    let (first, steps) = group(0);
    let deleted = world.edit(|path, me| delete_group(path, &first, &steps, me));
    assert_eq!(world.now().groups, was.groups[1..]);
    world.back(&deleted).unwrap();
    assert_eq!(world.now(), was);

    // What someone else added meanwhile stays.
    add_step(&world.path, Some(&first), &world.other).unwrap();
    delete_group(&world.path, &first, &steps, &world.me).unwrap();
    let left = &world.now().groups[0];
    assert_eq!((&left.id, left.steps.len()), (&first, 1));

    // No step that is complete goes with its group.
    let (last, steps) = group(1);
    world.answer(&world.other, &steps[0], "Yes", true);
    let refused = delete_group(&world.path, &last, &steps, &world.me);
    assert!(matches!(refused, Err(Error::StepComplete)), "{refused:?}");
}

#[test]
fn an_added_step_that_was_used_does_not_go() {
    let world = world();
    let added = world.edit(|path, me| add_step(path, None, me));
    let step = world.steps().pop().unwrap();
    world.answer(&world.other, &step, "Yes", false);
    let refused = world.back(&added);
    assert!(matches!(refused, Err(Error::ChangedSince)), "{refused:?}");
    world.answer(&world.other, &step, "Yes", true);
    let refused = world.back(&added);
    assert!(matches!(refused, Err(Error::StepComplete)), "{refused:?}");
}

#[test]
fn it_takes_the_right_that_the_change_took() {
    let world = world();
    let reader = person("Petra");
    request_role(&world.root, &reader, Role::Viewer).unwrap();
    approve_member(&world.root, &world.me, &reader.account).unwrap();
    let steps = world.steps();
    let answered = world.answer(&world.me, &steps[0], "Yes", false);
    let deleted = world.edit(|path, me| delete_steps(path, &steps[1..2], me));
    let back = |change| take_back(&world.path, change, ChecklistRight::RemoveSteps, &reader);
    assert!(matches!(back(&answered), Err(Error::AnswerLocked)));
    assert!(matches!(back(&deleted), Err(Error::ChecklistLocked)));
}

#[test]
fn a_tag_that_is_deleted_meanwhile_does_not_come_back() {
    let world = world();
    let step = &world.steps()[0];
    let tagged = [(step.clone(), world.tags.clone())];
    set_step_tags(&world.path, &tagged, None, &world.me).unwrap();
    let deleted = world.edit(|path, me| delete_steps(path, std::slice::from_ref(step), me));
    delete_project_tag(&world.root, world.tags[0], &world.me).unwrap();
    world.back(&deleted).unwrap();
    assert_eq!(world.now().step(step).unwrap().tags, world.tags[1..]);
}

/// Numbers that look like chance and are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % limit
    }

    fn of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())].clone()
    }
}

/// Does one thing that may be refused. The change, if there was one.
fn anything(world: &World, dice: &mut Dice, n: usize) -> Option<ListChange> {
    let list = load_checklist(&world.path).unwrap();
    let groups: Vec<String> = list.groups.iter().map(|group| group.id.clone()).collect();
    let steps = world.steps();
    let (path, me, tags) = (&world.path, &world.me, &world.tags);
    let some = (dice.below(3) > 0).then(|| dice.of(&steps));
    let group = dice.of(&groups);
    let what = dice.below(14);
    // One group stays, for the changes after this one.
    if steps.is_empty() && what > 3 || groups.len() < 2 && what == 12 {
        return None;
    }
    let step = (!steps.is_empty()).then(|| dice.of(&steps));
    let step = step.unwrap_or_default();
    let held = list.step(&step);
    let picked: Vec<u64> = tags.iter().copied().filter(|_| dice.below(2) > 0).collect();
    let kinds = [AnswerType::Text, AnswerType::YesNo, AnswerType::Table];
    let kind = dice.of(&kinds);
    let ends = dice.below(2) > 0;
    let (done, change) = recorded(path, || match what {
        0 => add_step(path, Some(&group), me).map(drop),
        1 => add_group(path, &format!("Group {n}"), me).map(drop),
        2 => rename_group(path, &group, &format!("Renamed {n}"), me).map(drop),
        3 => place_group(path, &group, groups.first().map(String::as_str), me).map(drop),
        4 => delete_steps(path, std::slice::from_ref(&step), me).map(drop),
        5 => place_step(path, &step, some.as_deref(), Some(&group), me).map(drop),
        6 => update_step(
            path,
            &step,
            &format!("C-{n}"),
            &format!("Text {n}"),
            kind,
            me,
        )
        .map(drop),
        7 => set_step_tags(path, &[(step.clone(), picked)], None, me).map(drop),
        8 => {
            let rule = StepRule {
                id: format!("rule-{n}"),
                when: RuleWhen::Complete,
                targets: some.clone().into_iter().collect(),
                tags: picked,
                cell: None,
                spots: Vec::new(),
            };
            let was = held.unwrap().rules.clone();
            let rules = [was.clone(), vec![rule]].concat();
            set_step_rules(path, &step, &was, rules, me).map(drop)
        }
        9 => renumber_steps(path, &format!("N{n}"), Renumber::All, me).map(drop),
        10 => set_checklist_title(path, &format!("Title {n}"), me),
        11 => {
            let answer = &held.unwrap().answer;
            let kind = held.unwrap().answer_type;
            let value = match kind {
                AnswerType::Text => Some(AnswerValue::Text(format!("Answer {n}"))),
                AnswerType::Table => {
                    let table = held.unwrap().table.clone().unwrap();
                    let cell = CellId::new(&table.rows[0].id, &table.columns[1].id);
                    let mut entries = TableEntries::default();
                    entries.write(&table, &cell, &n.to_string());
                    Some(AnswerValue::Table(entries))
                }
                _ => kind
                    .choices()
                    .first()
                    .map(|one| AnswerValue::Choice((*one).to_owned())),
            };
            let answer_now = StepPatch {
                step_id: step.clone(),
                expected_revision: answer.revision,
                value: if answer.complete {
                    answer.value.clone()
                } else {
                    value
                },
                comment: answer.comment.clone(),
                complete: ends,
            };
            save_answers(path, &[answer_now], me).map(drop)
        }
        12 => delete_group(path, &group, &steps, me).map(drop),
        _ => {
            let table = held.unwrap().table.clone();
            let Some(table) = table else {
                return set_group_tags(path, &group, &picked, None, me).map(drop);
            };
            let cell = CellId::new(&table.rows[0].id, &table.columns[0].id);
            if ends {
                set_cell_tags(path, &step, &[cell], &picked, None, me).map(drop)
            } else {
                let write = TableEdit::Write(vec![(cell, format!("Cell {n}"))]);
                edit_table(path, &step, &[write], me).map(drop)
            }
        }
    });
    if done.is_err() {
        assert_eq!(change, None, "{what} was refused");
    }
    change
}

#[test]
fn any_changes_are_taken_back_and_made_again() {
    let asked = std::env::var("SLIDE_RANDOM_RUNS").ok();
    let runs = asked.and_then(|asked| asked.parse().ok()).unwrap_or(3);
    for run in 1..=runs {
        let world = world();
        let mut dice = Dice(run);
        let mut states = vec![world.now()];
        let mut changes = Vec::new();
        for n in 0..30 {
            if let Some(change) = anything(&world, &mut dice, n) {
                changes.push(change);
                states.push(world.now());
            }
        }
        assert!(changes.len() > 10, "run {run}: {}", changes.len());
        for round in 0..2 {
            for (n, change) in changes.iter().enumerate().rev() {
                let done = world.back(change);
                assert!(
                    done.is_ok(),
                    "run {run}, {round}: {n} back: {done:?}\n{change:#?}"
                );
                assert_eq!(world.now(), states[n], "run {run}, {round}: {n} back");
            }
            for (n, change) in changes.iter().enumerate() {
                let done = world.back(&change.clone().reversed());
                assert!(
                    done.is_ok(),
                    "run {run}, {round}: {n} again: {done:?}\n{change:#?}"
                );
                assert_eq!(world.now(), states[n + 1], "run {run}, {round}: {n} again");
            }
        }
    }
}

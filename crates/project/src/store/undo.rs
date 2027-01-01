// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking changes of a checklist back. While [`recorded`] runs an edit, what it changes in the file
//! is noted, part by part. [`take_back`] makes only that undone in the checklist as it is by then:
//! what others did meanwhile stays, and where they changed the same, nothing is done.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::{
    Actor, Checklist, ChecklistRight, Error, Group, Path, PathBuf, Step, StepRule, append_history,
    find_project_root, frozen, load_checklist, load_project, load_writable, lock_checklist,
    merge::merged_set, merge_rules, read_list, require_identity, require_right, stamp_path, trial,
    write_list,
};
use crate::format::{Answer, AnswerType, AnswerValue, ListVersion, MemberStatus};
use crate::table::{TableEntries, retag_table};

/// Something as it was, and as it became.
type Both<T> = (T, T);

/// The groups with the ids of their steps, in order.
type Order = Vec<(String, Vec<String>)>;

/// What one edit changed in a checklist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListChange {
    title: Option<Both<String>>,
    code_begin: Option<Both<String>>,
    taken: Option<Both<Vec<ListVersion>>>,
    order: Option<Both<Order>>,
    /// Those that changed, without their steps. `None` where there is none.
    groups: BTreeMap<String, Both<Option<Group>>>,
    steps: BTreeMap<String, Both<Option<Step>>>,
}

fn order(list: &Checklist) -> Order {
    let steps = |group: &Group| group.steps.iter().map(|step| step.id.clone()).collect();
    let groups = list.groups.iter();
    groups
        .map(|group| (group.id.clone(), steps(group)))
        .collect()
}

fn differ<T: Clone + PartialEq>(was: &T, now: &T) -> Option<Both<T>> {
    (was != now).then(|| (was.clone(), now.clone()))
}

/// The parts that are not the same in both, by id.
fn apart<T: PartialEq>(
    was: Vec<(String, T)>,
    now: Vec<(String, T)>,
) -> BTreeMap<String, Both<Option<T>>> {
    let mut out: BTreeMap<_, _> = was
        .into_iter()
        .map(|(id, part)| (id, (Some(part), None)))
        .collect();
    for (id, part) in now {
        out.entry(id).or_insert((None, None)).1 = Some(part);
    }
    out.retain(|_, (was, now)| was != now);
    out
}

impl ListChange {
    /// What is different in `now`.
    fn between(was: &Checklist, now: &Checklist) -> Self {
        let groups = |list: &Checklist| {
            let bare = |group: &Group| Group {
                id: group.id.clone(),
                title: group.title.clone(),
                rules: group.rules.clone(),
                tags: group.tags.clone(),
                steps: Vec::new(),
            };
            let groups = list.groups.iter();
            groups
                .map(|group| (group.id.clone(), bare(group)))
                .collect()
        };
        let steps = |list: &Checklist| {
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            steps.map(|step| (step.id.clone(), step.clone())).collect()
        };
        Self {
            title: differ(&was.title, &now.title),
            code_begin: differ(&was.code_begin, &now.code_begin),
            taken: differ(&was.taken, &now.taken),
            order: differ(&order(was), &order(now)),
            groups: apart(groups(was), groups(now)),
            steps: apart(steps(was), steps(now)),
        }
    }

    /// What takes it back.
    #[must_use]
    pub fn reversed(self) -> Self {
        fn turn<T>((was, now): Both<T>) -> Both<T> {
            (now, was)
        }
        let groups = self.groups.into_iter();
        let steps = self.steps.into_iter();
        Self {
            title: self.title.map(turn),
            code_begin: self.code_begin.map(turn),
            taken: self.taken.map(turn),
            order: self.order.map(turn),
            groups: groups.map(|(id, both)| (id, turn(both))).collect(),
            steps: steps.map(|(id, both)| (id, turn(both))).collect(),
        }
    }

    /// Whether nothing is different.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.is_about_steps() && self.steps.is_empty()
    }

    /// Whether nothing but steps is different.
    fn is_about_steps(&self) -> bool {
        self.title.is_none()
            && self.code_begin.is_none()
            && self.taken.is_none()
            && self.order.is_none()
            && self.groups.is_empty()
    }

    /// Leaves out what was entered in tables, for who takes that back cell by cell.
    #[must_use]
    pub fn without_entries(mut self) -> Self {
        for both in self.steps.values_mut() {
            if let (Some(was), Some(now)) = both
                && was.answer_type == AnswerType::Table
                && was.table == now.table
            {
                now.answer.value.clone_from(&was.answer.value);
                if same_answer(&was.answer, &now.answer) {
                    now.answer.revision = was.answer.revision;
                }
            }
        }
        self.steps.retain(|_, (was, now)| was != now);
        self
    }

    /// Whether only answers changed, or what is said of them. If so, whether what was answered did,
    /// and whether steps were completed or opened again.
    #[must_use]
    pub fn answers(&self) -> Option<(bool, bool)> {
        if !self.is_about_steps() {
            return None;
        }
        let (mut answered, mut marked) = (false, false);
        for both in self.steps.values() {
            let (Some(was), Some(now)) = both else {
                return None;
            };
            let asked = Step {
                answer: now.answer.clone(),
                ..was.clone()
            };
            if asked != *now {
                return None;
            }
            answered |=
                was.answer.value != now.answer.value || was.answer.comment != now.answer.comment;
            marked |= was.answer.complete != now.answer.complete;
        }
        Some((answered, marked))
    }

    /// Whether it changed what a step asks or how, or took it away: not for one that is complete.
    fn redefines(was: Option<&Step>, now: Option<&Step>) -> bool {
        match (was, now) {
            (Some(was), Some(now)) => {
                was.text != now.text
                    || was.answer_type != now.answer_type
                    || was.required != now.required
            }
            (was, _) => was.is_some(),
        }
    }
}

fn same_answer(one: &Answer, other: &Answer) -> bool {
    one.value == other.value && one.comment == other.comment && one.complete == other.complete
}

/// What is being recorded, by the file it is about.
struct Recording {
    path: PathBuf,
    /// As it was before the first write.
    was: Option<Checklist>,
    now: Option<Checklist>,
}

thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

/// Runs `edit`, and tells what it changed in the checklist at `path`, if it did.
pub fn recorded<T>(path: &Path, edit: impl FnOnce() -> T) -> (T, Option<ListChange>) {
    let begun = Recording {
        path: path.to_path_buf(),
        was: None,
        now: None,
    };
    let outer = RECORDING.replace(Some(begun));
    let done = edit();
    let held = RECORDING.replace(outer);
    let both = held.and_then(|held| held.was.zip(held.now));
    let change = both.map(|(was, now)| ListChange::between(&was, &now));
    (done, change.filter(|change| !change.is_empty()))
}

/// The checklist at `path` is about to be replaced by `now`. `was` reads it as it is.
pub(super) fn note(path: &Path, was: impl FnOnce() -> Option<Checklist>, now: &Checklist) {
    RECORDING.with_borrow_mut(|held| {
        if let Some(held) = held.as_mut().filter(|held| held.path == path) {
            if held.was.is_none() {
                held.was = was();
            }
            held.now = Some(now.clone());
        }
    });
}

/// Puts `next` in place of `was`. Refused if it is neither of them by now.
fn put<T: Clone + PartialEq>(held: &mut T, was: &T, next: &T) -> Result<(), Error> {
    if was == next || held == next {
        return Ok(());
    }
    if held != was {
        return Err(Error::ChangedSince);
    }
    held.clone_from(next);
    Ok(())
}

fn put_tags(held: &mut Vec<u64>, was: &[u64], next: &[u64], gone: &HashSet<u64>) {
    if was == next {
        return;
    }
    let set = |tags: &[u64]| tags.iter().copied().collect::<BTreeSet<_>>();
    let tags = merged_set(&set(was), &set(held), &set(next));
    *held = tags.into_iter().filter(|tag| !gone.contains(tag)).collect();
}

/// The rules without tags that are gone, and without those that then do nothing.
fn known_rules(rules: &[StepRule], gone: &HashSet<u64>) -> Vec<StepRule> {
    let mut rules = rules.to_vec();
    rules.retain_mut(|rule| {
        let was_idle = rule.is_idle();
        rule.tags.retain(|tag| !gone.contains(tag));
        was_idle || !rule.is_idle()
    });
    rules
}

fn put_rules(held: &mut Vec<StepRule>, was: &[StepRule], next: &[StepRule], gone: &HashSet<u64>) {
    if was != next {
        *held = merge_rules(held, &known_rules(was, gone), known_rules(next, gone));
    }
}

/// A step as it was, without the tags that are gone since.
fn known_step(step: &Step, gone: &HashSet<u64>) -> Step {
    let mut step = step.clone();
    step.tags.retain(|tag| !gone.contains(tag));
    step.rules = known_rules(&step.rules, gone);
    retag_table(&mut step, &|tag| (!gone.contains(&tag)).then_some(tag));
    step
}

fn put_answer(held: &mut Answer, was: &Answer, next: &Answer) -> Result<(), Error> {
    if same_answer(was, next) {
        return Ok(());
    }
    let before = held.clone();
    let answers = was.value != next.value || was.comment != next.comment;
    if answers && held.complete && !was.complete {
        return Err(Error::StepComplete);
    }
    let entries = |value: &Option<AnswerValue>| match value {
        Some(AnswerValue::Table(entries)) => Some(entries.clone()),
        _ => None,
    };
    let tables = [&was.value, &held.value, &next.value].map(entries);
    if was.value == next.value {
    } else if tables.iter().any(Option::is_some) {
        // Only this change goes, and not what was entered in other cells.
        let [was, mine, next] = tables.map(Option::unwrap_or_default);
        let (both, _) = TableEntries::merged(&was, &mine, &next);
        held.value = AnswerValue::Table(both).unless_blank();
    } else {
        put(&mut held.value, &was.value, &next.value)?;
    }
    put(&mut held.comment, &was.comment, &next.comment)?;
    if was.complete != next.complete && held.complete != next.complete {
        // Who completed it did so with that answer, and with no other.
        if next.complete && (held.value != next.value || held.comment != next.comment) {
            return Err(Error::ChangedSince);
        }
        held.complete = next.complete;
        held.initials.clone_from(&next.initials);
        held.completed_by.clone_from(&next.completed_by);
        held.completed_account.clone_from(&next.completed_account);
        held.completed_at = next.completed_at;
    }
    if !same_answer(&before, held) {
        held.revision = held.revision.saturating_add(1);
    }
    Ok(())
}

fn put_step(held: &mut Step, was: &Step, next: &Step, gone: &HashSet<u64>) -> Result<(), Error> {
    if held.answer.complete && ListChange::redefines(Some(was), Some(next)) {
        return Err(Error::StepComplete);
    }
    let (was, next) = (known_step(was, gone), known_step(next, gone));
    put(&mut held.code, &was.code, &next.code)?;
    put(&mut held.text, &was.text, &next.text)?;
    put(&mut held.required, &was.required, &next.required)?;
    put_tags(&mut held.tags, &was.tags, &next.tags, gone);
    put_rules(&mut held.rules, &was.rules, &next.rules, gone);
    if was.answer_type != next.answer_type {
        // The way to answer goes with what was answered that way.
        if held.answer_type == next.answer_type {
            return Ok(());
        }
        if held.table != was.table || !same_answer(&held.answer, &was.answer) {
            return Err(Error::ChangedSince);
        }
        held.answer_type = next.answer_type;
        held.table = next.table;
        let revision = held.answer.revision.saturating_add(1);
        held.answer = Answer {
            revision,
            ..next.answer
        };
        return Ok(());
    }
    if was.table != next.table {
        put_table(held, &was, &next)?;
    }
    put_answer(&mut held.answer, &was.answer, &next.answer)
}

/// Tags on cells go one by one, as those of a step do. A table that is another one for more than
/// its tags has to be as it was left.
fn put_table(held: &mut Step, was: &Step, next: &Step) -> Result<(), Error> {
    let bare = |step: &Step| {
        let mut table = step.table.clone();
        let tags = table.as_mut().map(crate::Table::take_cell_tags);
        (table, tags.unwrap_or_default())
    };
    let ((was_bare, was_tags), (next_bare, next_tags)) = (bare(was), bare(next));
    if was_bare != next_bare {
        if held.answer.complete {
            return Err(Error::StepComplete);
        }
        return put(&mut held.table, &was.table, &next.table);
    }
    let (_, tags) = bare(held);
    let Some(table) = &mut held.table else {
        return Err(Error::ChangedSince);
    };
    let cells: BTreeSet<_> = was_tags.keys().chain(next_tags.keys()).collect();
    let none = BTreeSet::new();
    let merged = cells.into_iter().map(|cell| {
        let [was, held, next] =
            [&was_tags, &tags, &next_tags].map(|tags| tags.get(cell).unwrap_or(&none));
        (cell.clone(), merged_set(was, held, next))
    });
    table.put_cell_tags(merged.collect());
    Ok(())
}

/// `held` in the order of `wanted`. What that does not have stays after what it came after.
fn arranged(held: &[String], wanted: &[String], is_there: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = wanted.iter().filter(|id| is_there(id)).cloned().collect();
    let known: HashSet<&String> = wanted.iter().collect();
    for (ix, id) in held.iter().enumerate() {
        if known.contains(id) {
            continue;
        }
        let before = held[..ix].iter().rev();
        let after = before.filter_map(|held| out.iter().position(|id| id == held));
        let at = after.map(|at| at + 1).next().unwrap_or(0);
        out.insert(at, id.clone());
    }
    out
}

/// Only what both have, with the steps of a group that is not in both left out.
fn common(order: &Order, ids: &HashSet<&str>) -> Order {
    let groups = order.iter().filter(|(id, _)| ids.contains(id.as_str()));
    let steps = |steps: &[String]| {
        let steps = steps.iter().filter(|id| ids.contains(id.as_str()));
        steps.cloned().collect()
    };
    groups.map(|(id, held)| (id.clone(), steps(held))).collect()
}

fn ids(order: &Order) -> HashSet<&str> {
    let ids = order
        .iter()
        .flat_map(|(id, steps)| std::iter::once(id).chain(steps));
    ids.map(String::as_str).collect()
}

/// Takes out what `change` says was not there, and puts back what was.
fn put_parts(list: &mut Checklist, change: &ListChange, gone: &HashSet<u64>) -> Result<(), Error> {
    for (id, both) in &change.steps {
        let (Some(was), None) = both else {
            continue;
        };
        let Some(held) = list.step(id) else {
            continue;
        };
        if held.answer.complete {
            return Err(Error::StepComplete);
        }
        let mut asked = held.clone();
        asked.answer.revision = was.answer.revision;
        if asked != known_step(was, gone) {
            return Err(Error::ChangedSince);
        }
        for group in &mut list.groups {
            group.steps.retain(|step| step.id != *id);
        }
    }
    for (id, both) in &change.groups {
        let (Some(was), None) = both else {
            continue;
        };
        let Some(at) = list.groups.iter().position(|group| group.id == *id) else {
            continue;
        };
        if list.groups[at].title != was.title || !list.groups[at].steps.is_empty() {
            return Err(Error::ChangedSince);
        }
        list.groups.remove(at);
    }
    let Some((_, wanted)) = &change.order else {
        return Ok(());
    };
    for (at, (id, _)) in wanted.iter().enumerate() {
        let Some((None, Some(group))) = change.groups.get(id) else {
            continue;
        };
        if list.groups.iter().any(|held| held.id == *id) {
            continue;
        }
        let mut group = group.clone();
        group.tags.retain(|tag| !gone.contains(tag));
        group.rules = known_rules(&group.rules, gone);
        let before = wanted[..at].iter().rev();
        let mut after =
            before.filter_map(|(id, _)| list.groups.iter().position(|group| group.id == *id));
        let place = after.next().map_or(0, |at| at + 1);
        list.groups.insert(place, group);
    }
    for (group, steps) in wanted {
        for (at, id) in steps.iter().enumerate() {
            let Some((None, Some(step))) = change.steps.get(id) else {
                continue;
            };
            if list.step(id).is_some() {
                continue;
            }
            let held = list.groups.iter_mut().find(|held| held.id == *group);
            let held = held.ok_or(Error::ChangedSince)?;
            let before = steps[..at].iter().rev();
            let mut after =
                before.filter_map(|id| held.steps.iter().position(|step| step.id == *id));
            let place = after.next().map_or(0, |at| at + 1);
            held.steps.insert(place, known_step(step, gone));
        }
    }
    Ok(())
}

/// Puts groups and steps in the order that `change` leads to, if it moved any.
fn put_order(list: &mut Checklist, (was, next): &Both<Order>) -> Result<(), Error> {
    let now = order(list);
    let (there, wanted) = (ids(was), ids(next));
    let mut both: HashSet<&str> = there.intersection(&wanted).copied().collect();
    if common(was, &both) == common(next, &both) {
        return Ok(());
    }
    let held = ids(&now);
    both.retain(|id| held.contains(id));
    if common(&now, &both) == common(next, &both) {
        return Ok(());
    }
    if common(&now, &both) != common(was, &both) {
        return Err(Error::ChangedSince);
    }
    let names = |order: &Order| order.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let is_there = |id: &str| held.contains(id);
    let groups = arranged(&names(&now), &names(next), is_there);
    let mut steps = BTreeMap::new();
    let mut bare = BTreeMap::new();
    for mut group in std::mem::take(&mut list.groups) {
        for step in std::mem::take(&mut group.steps) {
            steps.insert(step.id.clone(), step);
        }
        bare.insert(group.id.clone(), group);
    }
    let of = |order: &Order, id: &str| {
        let found = order.iter().find(|(held, _)| held == id);
        found.map_or_default(|(_, steps)| steps.clone())
    };
    let placed: HashSet<&String> = next.iter().flat_map(|(_, steps)| steps).collect();
    for id in groups {
        let Some(mut group) = bare.remove(&id) else {
            continue;
        };
        // One that moved here from another group is not an extra one there.
        let mut here = of(&now, &id);
        let mine = of(next, &id);
        here.retain(|step| mine.contains(step) || !placed.contains(step));
        let order = arranged(&here, &mine, is_there);
        group.steps = order.iter().filter_map(|id| steps.remove(id)).collect();
        list.groups.push(group);
    }
    Ok(())
}

/// Makes `change` in `list`.
fn apply(list: &mut Checklist, change: &ListChange, gone: &HashSet<u64>) -> Result<(), Error> {
    if let Some((was, next)) = &change.title {
        put(&mut list.title, was, next)?;
    }
    if let Some((was, next)) = &change.code_begin {
        put(&mut list.code_begin, was, next)?;
    }
    if let Some((was, next)) = &change.taken {
        put(&mut list.taken, was, next)?;
    }
    put_parts(list, change, gone)?;
    if let Some(both) = &change.order {
        put_order(list, both)?;
    }
    for (id, both) in &change.groups {
        let (Some(was), Some(next)) = both else {
            continue;
        };
        let group = list.groups.iter_mut().find(|group| group.id == *id);
        let group = group.ok_or(Error::ChangedSince)?;
        put(&mut group.title, &was.title, &next.title)?;
        put_tags(&mut group.tags, &was.tags, &next.tags, gone);
        put_rules(&mut group.rules, &was.rules, &next.rules, gone);
    }
    for (id, both) in &change.steps {
        let (Some(was), Some(next)) = both else {
            continue;
        };
        let step = list.step_mut(id);
        let step = step.ok_or_else(|| Error::StepGone(id.clone()))?;
        put_step(step, was, next, gone)?;
    }
    Ok(())
}

/// Whether this person may answer and complete steps as `change` does.
fn may_answer(root: &Path, change: (bool, bool), actor: &Actor) -> Result<(), Error> {
    require_identity(actor)?;
    let project = load_writable(root)?;
    match project.state.member(&actor.account) {
        Some(member) if member.status == MemberStatus::Approved => {}
        Some(_) => return Err(Error::RolePending),
        None => return Err(Error::NotMember),
    }
    let (answered, marked) = change;
    if answered && !project.state.may(&actor.account, ChecklistRight::Answer) {
        return Err(Error::AnswerLocked);
    }
    if marked && !project.state.may(&actor.account, ChecklistRight::Complete) {
        return Err(Error::CompleteLocked);
    }
    Ok(())
}

/// Takes `change` back in the checklist at `path`. For what is more than answers it takes `right`,
/// the one that the change took. [`ListChange::reversed`] of it, taken back, makes it once more.
///
/// # Errors
///
/// Fails when the role cannot do that, a step is complete by now, the file cannot be written, or
/// with [`Error::ChangedSince`] when someone else changed the same.
pub fn take_back(
    path: &Path,
    change: &ListChange,
    right: ChecklistRight,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let answers = change.answers();
    let root = if let Some(answers) = answers {
        let root = find_project_root(path).ok_or_else(|| Error::NotProject(path.to_path_buf()))?;
        may_answer(&root, answers, actor)?;
        root
    } else {
        require_right(path, actor, right)?
    };
    let state = load_project(&root)?.state;
    let is_library = state.library.is_some();
    let gone = state.retired_tags.iter().copied().collect();
    let back = change.clone().reversed();
    let _lock = lock_checklist(path, &root)?.kept();
    let mut list = load_checklist(path)?;
    if answers.is_some() && is_library {
        trial::show(&root, &mut list);
        apply(&mut list, &back, &gone)?;
        trial::keep(&root, &list);
        return Ok(list);
    }
    let was = list.clone();
    apply(&mut list, &back, &gone)?;
    if list == was {
        return Ok(list);
    }
    list.revision = list.revision.saturating_add(1);
    frozen::before_write(&root, path, &was, &list, actor)?;
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "take_back", &list.id, "took a change back")?;
    Ok(list)
}

/// As it is in the file, for [`note`].
pub(super) fn in_file(path: &Path) -> Option<Checklist> {
    read_list(path).ok()
}

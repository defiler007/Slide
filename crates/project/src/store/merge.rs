// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Compares a checklist with the library's three ways: as it was taken (`base`), as it is here
//! (`mine`) and as the library has it now (`theirs`). What only the library changed can be taken
//! over; what only the project changed stays; what both changed is asked about.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};

use super::Checklist;
use super::import::ListBase;
use crate::format::{AnswerType, AnswerValue, Group, RuleWhen, Step, StepRule};
use crate::table::{CellId, Spot, Table, retag_table};

/// The groups of a checklist with their steps, by id and in order.
pub(super) type Skeleton = Vec<(String, Vec<String>)>;

/// The mark before the id of something that is the project's own.
const OWN: &str = "own:";

pub(super) fn own(id: &str) -> String {
    format!("{OWN}{id}")
}

/// A rule with the library's ids for what it is about.
#[derive(Clone, Debug)]
pub(super) struct Rule {
    pub(super) raw: StepRule,
    pub(super) targets: BTreeSet<String>,
    pub(super) tags: BTreeSet<String>,
    pub(super) spots: BTreeSet<Spot>,
}

impl Rule {
    /// `target` says the id that a step or group is told by.
    pub(super) fn of(
        rule: &StepRule,
        target: &dyn Fn(&str) -> String,
        tags: BTreeSet<String>,
    ) -> Self {
        let spot = |spot: &Spot| Spot {
            step: target(&spot.step),
            ..spot.clone()
        };
        Self {
            raw: rule.clone(),
            targets: rule.targets.iter().map(|id| target(id)).collect(),
            tags,
            spots: rule.spots.iter().map(spot).collect(),
        }
    }

    fn says(&self, other: &Self) -> bool {
        self.raw.when == other.raw.when
            && self.raw.cell == other.raw.cell
            && self.targets == other.targets
            && self.tags == other.tags
            && self.spots == other.spots
    }

    fn is_in(&self, rules: &[Self]) -> bool {
        rules.iter().any(|rule| rule.says(self))
    }

    fn shares(&self, other: &Self) -> bool {
        !self.targets.is_disjoint(&other.targets)
            || !self.tags.is_disjoint(&other.tags)
            || !self.spots.is_disjoint(&other.spots)
    }

    /// Without what `there` does not have. `None` if nothing is left.
    pub(super) fn within(&self, there: &There<'_>) -> Option<Self> {
        let mut out = self.clone();
        out.targets.retain(|id| there.parts.contains(id));
        out.tags.retain(|tag| there.tags.contains(tag));
        out.spots.retain(|spot| there.parts.contains(&spot.step));
        let idle = out.targets.is_empty() && out.tags.is_empty() && out.spots.is_empty();
        (!idle).then_some(out)
    }
}

/// What of a library a project has: parts and tags.
#[derive(Clone, Copy)]
pub(super) struct There<'a> {
    pub(super) parts: &'a BTreeSet<String>,
    pub(super) tags: &'a BTreeSet<String>,
}

/// How a step is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asks {
    pub(super) kind: AnswerType,
    /// With tags by numbers that are the same on all sides: see [`Self::tags`].
    pub(super) table: Option<Table>,
    /// The ids that the tags in the table are told by, by the numbers they have there.
    pub(super) tags: BTreeMap<u64, String>,
}

/// The number that stands for a tag with this id in the tables that are compared.
fn tag_number(id: &str) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(id)
}

impl Asks {
    /// `source` says the id that a step whose table is used in formulas is told by, and `tag` that
    /// of a tag.
    pub(super) fn of(
        step: &Step,
        source: &dyn Fn(&str) -> String,
        tag: &dyn Fn(u64) -> Option<String>,
    ) -> Self {
        let mut table = step.table.clone();
        let mut tags = BTreeMap::new();
        if let Some(table) = &mut table {
            table.aim(source);
            let held = table.tags().into_iter();
            let ids: HashMap<u64, String> =
                held.filter_map(|held| Some((held, tag(held)?))).collect();
            table.retag(&|held| ids.get(&held).map(|id| tag_number(id)));
            tags = ids.into_values().map(|id| (tag_number(&id), id)).collect();
        }
        Self {
            kind: step.answer_type,
            table,
            tags,
        }
    }

    /// Without the tags on its cells, and those.
    fn bare(&self) -> (Self, BTreeMap<CellId, BTreeSet<u64>>) {
        let mut out = self.clone();
        out.tags.clear();
        let tags = out.table.as_mut().map(Table::take_cell_tags);
        (out, tags.unwrap_or_default())
    }

    /// What it comes to here once `theirs` is taken. Tags on cells are added and taken off one by
    /// one as those of steps are, so those that the project gave stay whoever wins.
    pub(super) fn merged(&self, base: Option<&Self>, theirs: &Self, library_wins: bool) -> Self {
        let (mine, my_tags) = self.bare();
        let (there, their_tags) = theirs.bare();
        let (was, had) = base.map(Self::bare).unzip();
        let had = had.unwrap_or_default();
        let takes = was.as_ref() != Some(&there) && (library_wins || was.as_ref() == Some(&mine));
        let mut out = if takes { there } else { mine };
        let Some(table) = &mut out.table else {
            return out;
        };
        let cells: BTreeSet<&CellId> = my_tags.keys().chain(their_tags.keys()).collect();
        let none = BTreeSet::new();
        let tags = cells.into_iter().map(|cell| {
            let of =
                |held: &'_ BTreeMap<CellId, BTreeSet<u64>>| held.get(cell).unwrap_or(&none).clone();
            let tags = merged_set(&of(&had), &of(&my_tags), &of(&their_tags));
            (cell.clone(), tags)
        });
        table.put_cell_tags(tags.collect());
        let used = table.tags();
        let names = self.tags.iter().chain(&theirs.tags);
        let names = names.filter(|(tag, _)| used.contains(tag));
        out.tags = names.map(|(tag, id)| (*tag, id.clone())).collect();
        out
    }

    /// Whether what was answered fits this way to answer. An empty text is no answer.
    pub(super) fn fits(&self, value: Option<&AnswerValue>) -> bool {
        let Some(value) = value.cloned().and_then(AnswerValue::unless_blank) else {
            return true;
        };
        match (&value, &self.table) {
            (AnswerValue::Table(entries), Some(table)) => entries.fits(table),
            _ => self.kind.takes(Some(&value)),
        }
    }
}

/// What a group or step says.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) is_group: bool,
    pub(super) code: String,
    /// A group's title.
    pub(super) text: String,
    pub(super) answer: Option<Asks>,
    pub(super) required: bool,
    pub(super) rules: Vec<Rule>,
    pub(super) tags: BTreeSet<String>,
}

/// A checklist in ids that both sides know.
#[derive(Clone, Debug, Default)]
pub(super) struct Form {
    pub(super) skeleton: Skeleton,
    pub(super) parts: BTreeMap<String, Part>,
}

/// How the ids in a checklist are told in the library's.
pub(super) struct Names<'a> {
    pub(super) part: &'a dyn Fn(&str) -> String,
    pub(super) target: &'a dyn Fn(&str) -> String,
    /// For the steps in formulas.
    pub(super) source: &'a dyn Fn(&str) -> String,
    pub(super) tag: &'a dyn Fn(u64) -> Option<String>,
}

pub(super) fn form(list: &Checklist, names: &Names<'_>) -> Form {
    let tags = |tags: &[u64]| tags.iter().filter_map(|&tag| (names.tag)(tag)).collect();
    let rules = |rules: &[StepRule]| {
        let rule = |rule: &StepRule| Rule::of(rule, names.target, tags(&rule.tags));
        rules.iter().map(rule).collect()
    };
    let mut out = Form::default();
    for group in &list.groups {
        let id = (names.part)(&group.id);
        let mut steps = Vec::new();
        for step in &group.steps {
            let id = (names.part)(&step.id);
            steps.push(id.clone());
            let part = Part {
                is_group: false,
                code: step.code.clone(),
                text: step.text.clone(),
                answer: Some(Asks::of(step, names.source, names.tag)),
                required: step.required,
                rules: rules(&step.rules),
                tags: tags(&step.tags),
            };
            out.parts.insert(id, part);
        }
        let part = Part {
            is_group: true,
            code: String::new(),
            text: group.title.clone(),
            answer: None,
            required: false,
            rules: rules(&group.rules),
            tags: tags(&group.tags),
        };
        out.parts.insert(id.clone(), part);
        out.skeleton.push((id, steps));
    }
    out
}

/// What can differ in an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    /// The title of a checklist or group.
    Title,
    /// The order of groups and steps, and which group a step is in.
    Order,
    /// A step's code.
    Code,
    /// A step's text.
    Text,
    /// How a step is answered.
    Answer,
    /// The table a step is answered in.
    Table,
    /// Whether a step is required.
    Required,
    /// The rules of a step or group.
    Rules,
    /// Tags.
    Tags,
    /// What a file holds.
    Content,
}

/// What one side says of a [`Field`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// Nothing that can be shown in a line.
    Other,
    /// Text.
    Text(String),
    /// A way of answering.
    Answer(AnswerType),
    /// A table, and the names of the tags in it by the ids they have there.
    Table(Box<Table>, BTreeMap<u64, String>),
    /// Yes or no.
    Flag(bool),
    /// Rules, with the ids of the side they are from.
    Rules(Vec<StepRule>),
    /// The names of tags.
    Tags(Vec<String>),
}

/// One thing in an item that the library says differently now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldNews {
    /// What.
    pub field: Field,
    /// What it was when it was taken. `None` if that is not known.
    pub was: Option<Value>,
    /// What it is here.
    pub mine: Value,
    /// What it is in the library.
    pub theirs: Value,
    /// Whether both sides changed it.
    pub conflict: bool,
    /// Whether it has to stay as it is: the answer given here does not fit the new way to answer.
    pub held: bool,
}

/// Whether the library changed something, and the project too.
fn differs<T: PartialEq>(base: Option<&T>, mine: &T, theirs: &T) -> Option<bool> {
    if mine == theirs || base == Some(theirs) {
        return None;
    }
    Some(base != Some(mine))
}

/// `mine` with what the library added to the set and without what it took out.
pub(super) fn merged_set<T: Ord + Clone>(
    base: &BTreeSet<T>,
    mine: &BTreeSet<T>,
    theirs: &BTreeSet<T>,
) -> BTreeSet<T> {
    let kept = mine
        .iter()
        .filter(|x| !base.contains(x) || theirs.contains(x));
    let new = theirs.iter().filter(|x| !base.contains(x));
    kept.chain(new).cloned().collect()
}

/// The rules of a step or group after the library's changes.
#[derive(Default)]
pub(super) struct MergedRules {
    /// The project's that stay.
    pub(super) keep: Vec<Rule>,
    /// The library's that come.
    pub(super) add: Vec<Rule>,
    /// The library's changes of rules that the project changed too, or deleted.
    pub(super) both: Vec<(Option<Rule>, Rule)>,
    /// Those of `keep` that are the project's own.
    pub(super) own: Vec<Rule>,
}

pub(super) fn merge_rules(
    base: &[Rule],
    mine: &[Rule],
    theirs: &[Rule],
    library_wins: bool,
) -> MergedRules {
    let mut out = MergedRules::default();
    let mut lost: Vec<Rule> = Vec::new();
    for rule in theirs {
        if rule.is_in(base) || rule.is_in(mine) {
            continue;
        }
        let was = base.iter().find(|was| was.raw.id == rule.raw.id);
        if let Some(was) = was.filter(|was| !was.is_in(mine) && !was.is_in(theirs)) {
            let mut own = mine.iter().filter(|rule| !rule.is_in(base));
            let rival = own.find(|own| own.raw.when == was.raw.when || own.shares(was));
            out.both.push((rival.cloned(), rule.clone()));
            if !library_wins {
                continue;
            }
            lost.extend(rival.cloned());
        }
        out.add.push(rule.clone());
    }
    for rule in mine {
        let dropped = rule.is_in(base) && !rule.is_in(theirs);
        if dropped || rule.is_in(&lost) {
            continue;
        }
        if !rule.is_in(base) && !rule.is_in(theirs) {
            out.own.push(rule.clone());
        }
        out.keep.push(rule.clone());
    }
    out
}

fn within(rules: &[Rule], there: &There<'_>) -> Vec<Rule> {
    let rules = rules.iter();
    rules.filter_map(|rule| rule.within(there)).collect()
}

/// What the rules of a part come to. What the project did not have `before` was left out when they
/// were taken, and is no change of its own.
pub(super) fn part_rules(
    base: Option<&Part>,
    mine: &Part,
    theirs: &Part,
    before: &There<'_>,
    after: &There<'_>,
    library_wins: bool,
) -> MergedRules {
    let base = base.map_or_else(Vec::new, |base| within(&base.rules, before));
    let theirs = within(&theirs.rules, after);
    merge_rules(&base, &mine.rules, &theirs, library_wins)
}

/// What the library changed in a part, for the step's `value` here.
pub(super) fn part_news(
    base: Option<&Part>,
    mine: &Part,
    theirs: &Part,
    before: &There<'_>,
    after: &There<'_>,
    value: Option<&AnswerValue>,
    tag_name: &dyn Fn(&str) -> String,
) -> Vec<FieldNews> {
    let mut out = Vec::new();
    let mut held = false;
    let mut add = |field, was: Option<Value>, mine, theirs, conflict| {
        out.push(FieldNews {
            field,
            was,
            mine,
            theirs,
            conflict,
            held: false,
        });
    };
    let text = |text: &String| Value::Text(text.clone());
    if let Some(conflict) = differs(base.map(|part| &part.code), &mine.code, &theirs.code) {
        let was = base.map(|part| text(&part.code));
        add(
            Field::Code,
            was,
            text(&mine.code),
            text(&theirs.code),
            conflict,
        );
    }
    if let Some(conflict) = differs(base.map(|part| &part.text), &mine.text, &theirs.text) {
        let field = if mine.is_group {
            Field::Title
        } else {
            Field::Text
        };
        let was = base.map(|part| text(&part.text));
        add(field, was, text(&mine.text), text(&theirs.text), conflict);
    }
    if let (Some(here), Some(there)) = (&mine.answer, &theirs.answer)
        && let was = base.and_then(|part| part.answer.as_ref())
        && let there = &here.merged(was, there, true)
        && here != there
    {
        let conflict = here.merged(was, there, false) != *there;
        held = !there.fits(value);
        // The table alone, if both are answered in one.
        let tables = here.kind == there.kind && here.table.is_some() && there.table.is_some();
        let names = |asks: &Asks| {
            let tags = asks.tags.iter();
            tags.map(|(number, id)| (*number, tag_name(id))).collect()
        };
        let value = |asks: &Asks| match &asks.table {
            Some(table) if tables => Value::Table(Box::new(table.clone()), names(asks)),
            _ => Value::Answer(asks.kind),
        };
        let field = if tables { Field::Table } else { Field::Answer };
        add(field, was.map(value), value(here), value(there), conflict);
    }
    let required = base.map(|part| &part.required);
    if let Some(conflict) = differs(required, &mine.required, &theirs.required) {
        add(
            Field::Required,
            required.map(|&on| Value::Flag(on)),
            Value::Flag(mine.required),
            Value::Flag(theirs.required),
            conflict,
        );
    }
    let raw = |rules: &[Rule]| Value::Rules(rules.iter().map(|rule| rule.raw.clone()).collect());
    let rules = part_rules(base, mine, theirs, before, after, true);
    if !rules.add.is_empty() || rules.keep.len() != mine.rules.len() {
        add(
            Field::Rules,
            base.map(|part| raw(&within(&part.rules, before))),
            raw(&mine.rules),
            raw(&within(&theirs.rules, after)),
            !rules.both.is_empty(),
        );
    }
    let none = BTreeSet::new();
    let had = base.map_or(&none, |part| &part.tags);
    if merged_set(had, &mine.tags, &theirs.tags) != mine.tags {
        let names =
            |tags: &BTreeSet<String>| Value::Tags(tags.iter().map(|tag| tag_name(tag)).collect());
        add(
            Field::Tags,
            base.map(|part| names(&part.tags)),
            names(&mine.tags),
            names(&theirs.tags),
            false,
        );
    }
    for news in &mut out {
        let asks = matches!(news.field, Field::Answer | Field::Table);
        news.held = asks && held;
    }
    out
}

/// Whether the project changed what a part says since it was taken.
pub(super) fn is_changed(base: Option<&Part>, mine: &Part, before: &There<'_>) -> bool {
    let Some(base) = base else {
        return true;
    };
    let rules = within(&base.rules, before);
    mine.code != base.code
        || mine.text != base.text
        || mine.answer.as_ref().map(Asks::bare).unzip().0
            != base.answer.as_ref().map(Asks::bare).unzip().0
        || mine.required != base.required
        || mine.rules.iter().any(|rule| !rule.is_in(&rules))
}

/// The order of those in `which`. Without `groups`, the order of the groups does not count.
pub(super) fn order_of(skeleton: &Skeleton, which: &BTreeSet<String>, groups: bool) -> Skeleton {
    let held = |id: &&String| which.contains(*id);
    let mut out: Skeleton = skeleton
        .iter()
        .filter(|(id, _)| which.contains(id))
        .map(|(id, steps)| (id.clone(), steps.iter().filter(held).cloned().collect()))
        .collect();
    if !groups {
        out.sort();
    }
    out
}

/// Whether the library changed the order, and the project too.
pub(super) fn order_news(
    base: Option<&Skeleton>,
    mine: &Skeleton,
    theirs: &Skeleton,
    groups: bool,
) -> Option<bool> {
    let ids = |skeleton: &Skeleton| -> BTreeSet<String> {
        let all = skeleton.iter();
        all.flat_map(|(id, steps)| std::iter::once(id).chain(steps))
            .cloned()
            .collect()
    };
    let (here, there) = (ids(mine), ids(theirs));
    let mut all: BTreeSet<String> = here.intersection(&there).cloned().collect();
    if let Some(base) = base {
        let had = ids(base);
        all.retain(|id| had.contains(id));
    }
    let base = base.map(|base| order_of(base, &all, groups));
    let (mine, theirs) = (order_of(mine, &all, groups), order_of(theirs, &all, groups));
    differs(base.as_ref(), &mine, &theirs)
}

/// Puts `mine` in the order of `theirs`. What `theirs` does not have stays after what it followed.
fn reordered(mine: &[String], theirs: &[String]) -> Vec<String> {
    let mut after: HashMap<Option<&String>, Vec<&String>> = HashMap::new();
    let mut last = None;
    for id in mine {
        if theirs.contains(id) {
            last = Some(id);
        } else {
            after.entry(last).or_default().push(id);
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(mine.len());
    let known = theirs.iter().filter(|id| mine.contains(id));
    for at in std::iter::once(None).chain(known.map(Some)) {
        out.extend(at.cloned());
        out.extend(after.get(&at).into_iter().flatten().copied().cloned());
    }
    out
}

/// Where `id`, which is new, goes in `held`: after the nearest one before it in `theirs`.
fn place_for<'a>(held: &[String], theirs: impl Iterator<Item = &'a String>, id: &str) -> usize {
    let mut at = 0;
    for before in theirs.take_while(|before| *before != id) {
        if let Some(ix) = held.iter().position(|held| held == before) {
            at = ix + 1;
        }
    }
    at
}

/// `held` with the parts in `fresh` where `theirs` has them, and in its order if that is taken.
/// Without `groups`, groups stay where they are.
pub(super) fn arranged(
    mut held: Skeleton,
    theirs: &Skeleton,
    fresh: &BTreeSet<String>,
    order: bool,
    groups: bool,
) -> Skeleton {
    let names = |skeleton: &Skeleton| -> Vec<String> {
        skeleton.iter().map(|(id, _)| id.clone()).collect()
    };
    for (id, _) in theirs.iter().filter(|(id, _)| fresh.contains(id)) {
        let at = place_for(&names(&held), theirs.iter().map(|(id, _)| id), id);
        held.insert(at, (id.clone(), Vec::new()));
    }
    if order {
        if groups {
            let next = reordered(&names(&held), &names(theirs));
            held.sort_by_key(|(id, _)| next.iter().position(|next| next == id));
        }
        let all: BTreeSet<String> = held.iter().flat_map(|(_, steps)| steps).cloned().collect();
        let here: BTreeSet<String> = names(&held).into_iter().collect();
        // Which of its groups a step is in now, where the project has that group.
        let homes: HashMap<&String, &String> = theirs
            .iter()
            .filter(|(id, _)| here.contains(id))
            .flat_map(|(id, steps)| steps.iter().map(move |step| (step, id)))
            .collect();
        for (id, steps) in &mut held {
            let new = theirs.iter().find(|(group, _)| group == id);
            let new: Vec<String> = new
                .into_iter()
                .flat_map(|(_, steps)| steps)
                .filter(|step| all.contains(*step))
                .cloned()
                .collect();
            steps.retain(|step| homes.get(step).is_none_or(|home| *home == id));
            for step in &new {
                if !steps.contains(step) {
                    let at = place_for(steps, new.iter(), step);
                    steps.insert(at, step.clone());
                }
            }
            *steps = reordered(steps, &new);
        }
    }
    for (group, new) in theirs {
        for step in new.iter().filter(|step| fresh.contains(*step)) {
            if let Some((_, steps)) = held.iter_mut().find(|(id, _)| id == group) {
                let at = place_for(steps, new.iter(), step);
                steps.insert(at, step.clone());
            }
        }
    }
    held
}

/// The groups in the order of `skeleton`, from their contents by id.
pub(super) fn build(
    skeleton: &Skeleton,
    groups: &mut HashMap<String, Group>,
    steps: &mut HashMap<String, Step>,
) -> Vec<Group> {
    let mut out = Vec::with_capacity(skeleton.len());
    for (id, inner) in skeleton {
        if let Some(group) = groups.remove(id) {
            let steps = inner.iter().filter_map(|id| steps.remove(id)).collect();
            out.push(Group { steps, ..group });
        }
    }
    out
}

/// Takes `list` apart, for [`build`].
pub(super) fn apart(
    list: &mut Checklist,
    name: &dyn Fn(&str) -> String,
) -> (HashMap<String, Group>, HashMap<String, Step>) {
    let (mut groups, mut steps) = (HashMap::new(), HashMap::new());
    for mut group in std::mem::take(&mut list.groups) {
        for step in std::mem::take(&mut group.steps) {
            steps.insert(name(&step.id), step);
        }
        groups.insert(name(&group.id), group);
    }
    (groups, steps)
}

/// Whether two conditions between them always match, so that rules with them hide for good what
/// both hide.
pub(super) fn are_opposed(a: &StepRule, b: &StepRule, answer: Option<AnswerType>) -> bool {
    if a.cell != b.cell {
        return false;
    }
    let (a, b) = (&a.when, &b.when);
    let compared = |x: &RuleWhen, y: &RuleWhen| match (x, y) {
        (RuleWhen::Equals(x), RuleWhen::Differs(y))
        | (RuleWhen::Less(x), RuleWhen::AtLeast(y))
        | (RuleWhen::AtMost(x), RuleWhen::More(y)) => x == y,
        _ => false,
    };
    if compared(a, b) || compared(b, a) {
        return true;
    }
    let pair = |x: &RuleWhen, y: &RuleWhen| (a == x && b == y) || (a == y && b == x);
    pair(&RuleWhen::Complete, &RuleWhen::Incomplete)
        || pair(&RuleWhen::Empty, &RuleWhen::Filled)
        || (answer == Some(AnswerType::YesNo) && pair(&RuleWhen::Yes, &RuleWhen::No))
}

/// Whether two rules hide the same thing.
pub(super) fn meet(a: &StepRule, b: &StepRule) -> bool {
    a.targets.iter().any(|id| b.targets.contains(id))
        || a.tags.iter().any(|tag| b.tags.contains(tag))
        || a.spots.iter().any(|spot| b.spots.contains(spot))
}

/// What of `theirs` is decided on now goes into the base: the parts in `decided`, new ones among
/// them, and the title, order and tags of the checklist itself with `whole`. Those in `gone` leave.
pub(super) fn rebase(
    base: &mut ListBase,
    theirs: &ListBase,
    decided: &BTreeSet<String>,
    held_types: &BTreeSet<String>,
    gone: &BTreeSet<String>,
    whole: bool,
) {
    // A library can give the number of a tag that is gone to another one.
    let mut ids: HashMap<u64, u64> = HashMap::new();
    for (id, guid) in &theirs.tags {
        let held = base.tags.iter().find(|(_, held)| *held == guid);
        let to = held.map_or_else(
            || {
                if base.tags.contains_key(id) {
                    base.tags.keys().max().unwrap_or(&0) + 1
                } else {
                    *id
                }
            },
            |(id, _)| *id,
        );
        base.tags.insert(to, guid.clone());
        ids.insert(*id, to);
    }
    let retag = |tags: &mut Vec<u64>| {
        *tags = tags
            .iter()
            .filter_map(|tag| ids.get(tag).copied())
            .collect();
    };
    let same = |id: &str| id.to_owned();
    let skeleton = |list: &Checklist| -> Skeleton {
        let groups = list.groups.iter();
        groups
            .map(|group| {
                let steps = group.steps.iter().map(|step| step.id.clone());
                (group.id.clone(), steps.collect())
            })
            .collect()
    };
    let (old, new) = (skeleton(&base.list), skeleton(&theirs.list));
    let (mut groups, mut steps) = apart(&mut base.list, &same);
    let (their_groups, their_steps) = apart(&mut theirs.list.clone(), &same);
    let mut fresh = BTreeSet::new();
    for id in decided {
        base.undecided.remove(id);
        if let Some(group) = their_groups.get(id) {
            let mut group = group.clone();
            retag(&mut group.tags);
            group
                .rules
                .iter_mut()
                .for_each(|rule| retag(&mut rule.tags));
            if groups.insert(id.clone(), group).is_none() {
                fresh.insert(id.clone());
            }
        } else if let Some(step) = their_steps.get(id) {
            let mut step = step.clone();
            retag(&mut step.tags);
            step.rules.iter_mut().for_each(|rule| retag(&mut rule.tags));
            retag_table(&mut step, &|tag| ids.get(&tag).copied());
            if let Some(was) = steps.get(id) {
                if held_types.contains(id) {
                    step.answer_type = was.answer_type;
                    step.table.clone_from(&was.table);
                }
            } else {
                fresh.insert(id.clone());
            }
            steps.insert(id.clone(), step);
        }
    }
    let mut order = arranged(old, &new, &fresh, whole, true);
    order.retain(|(id, _)| !gone.contains(id));
    for (_, steps) in &mut order {
        steps.retain(|id| !gone.contains(id));
    }
    base.list.groups = build(&order, &mut groups, &mut steps);
    if whole {
        base.undecided.remove("");
        base.list.title.clone_from(&theirs.list.title);
        base.own.clone_from(&theirs.own);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    fn skeleton(text: &str) -> Skeleton {
        let group = |part: &str| {
            let mut ids = ids(part);
            let id = ids.remove(0);
            (id, ids)
        };
        text.split('/').map(group).collect()
    }

    fn text(skeleton: &Skeleton) -> String {
        let group = |(id, steps): &(String, Vec<String>)| format!("{id} {}", steps.join(" "));
        let groups: Vec<_> = skeleton
            .iter()
            .map(|g| group(g).trim().to_owned())
            .collect();
        groups.join("/")
    }

    #[test]
    fn own_steps_stay_after_what_they_followed() {
        let next = |mine: &str, theirs: &str| reordered(&ids(mine), &ids(theirs)).join(" ");
        assert_eq!(next("x a y b", "b a"), "x b a y");
        assert_eq!(next("a b c", "c b a d"), "c b a");
    }

    #[test]
    fn new_parts_go_where_the_library_has_them() {
        let put = |mine: &str, theirs: &str, fresh: &str, order: bool| {
            let fresh = ids(fresh).into_iter().collect();
            text(&arranged(
                skeleton(mine),
                &skeleton(theirs),
                &fresh,
                order,
                true,
            ))
        };
        assert_eq!(put("g a b", "g n a m b", "n m", false), "g n a m b");
        assert_eq!(put("g b a own", "g a n b", "n", false), "g b a n own");
        assert_eq!(put("g a/h b", "g a/n c/h b", "n c", false), "g a/n c/h b");
        // A step that the library moved to another group, even a new one.
        assert_eq!(put("g a b own/h c", "g a/h b c", "", true), "g a own/h b c");
        assert_eq!(put("g a b", "g a/n b", "n", true), "g a/n b");
        assert_eq!(put("g a/h b", "h b/g a", "", true), "h b/g a");
        // The project does not have the group it went to.
        assert_eq!(put("g a b", "g a/n b", "", true), "g a b");
    }

    #[test]
    fn a_change_of_order_counts_only_for_what_all_sides_have() {
        let news = |base: &str, mine: &str, theirs: &str| {
            order_news(
                Some(&skeleton(base)),
                &skeleton(mine),
                &skeleton(theirs),
                true,
            )
        };
        assert_eq!(news("g a b", "g a own b", "g a n b"), None);
        assert_eq!(news("g a b", "g a b", "g b a"), Some(false));
        assert_eq!(news("g a b c", "g b a c", "g c a b"), Some(true));
        assert_eq!(news("g a b", "g b a", "g a b"), None);
    }

    fn rule(id: &str, when: RuleWhen, targets: &str) -> Rule {
        Rule {
            raw: StepRule {
                id: id.into(),
                when,
                targets: Vec::new(),
                tags: Vec::new(),
                cell: None,
                spots: Vec::new(),
            },
            targets: ids(targets).into_iter().collect(),
            tags: BTreeSet::new(),
            spots: BTreeSet::new(),
        }
    }

    #[test]
    fn rules_of_both_sides_come_together() {
        use RuleWhen::{Na, No, Yes};
        let base = [rule("1", Yes, "a"), rule("2", No, "b")];
        let mine = [
            rule("m1", Yes, "a"),
            rule("m2", No, "b"),
            rule("m3", Na, "c"),
        ];
        let theirs = [rule("1", Yes, "a"), rule("3", Na, "d")];
        let done = merge_rules(&base, &mine, &theirs, false);
        let names = |rules: &[Rule]| -> Vec<String> {
            rules.iter().map(|rule| rule.raw.id.clone()).collect()
        };
        assert_eq!(names(&done.keep), ["m1", "m3"]);
        assert_eq!((names(&done.add), names(&done.own)), (ids("3"), ids("m3")));
        assert!(done.both.is_empty());

        // Both changed what the second one hides.
        let mine = [rule("m1", Yes, "a"), rule("m2", No, "c")];
        let theirs = [rule("1", Yes, "a"), rule("2", No, "b d")];
        let done = merge_rules(&base, &mine, &theirs, false);
        assert_eq!((names(&done.keep), done.add.len()), (ids("m1 m2"), 0));
        assert_eq!(done.both.len(), 1);
        let done = merge_rules(&base, &mine, &theirs, true);
        assert_eq!((names(&done.keep), names(&done.add)), (ids("m1"), ids("2")));
    }
}

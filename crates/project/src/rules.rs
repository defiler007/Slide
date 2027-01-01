// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Visibility rules on checklist steps and groups.
//!
//! - A rule hides its targets while its condition matches; without a rule all shows.
//! - Answer conditions match only on a completed step.
//! - A target is a step, a group (with every step in it) or a tag. A tag stands for every file,
//!   folder, checklist, group and step that has it, in the whole project; a folder stands for all
//!   that is in it.
//! - What is hidden decides nothing: the rules of a hidden step or group, and of the steps in a
//!   hidden checklist, don't match. So hiding a question hides what follows from it as well.
//! - A group is complete once the steps in it that show are. One without steps decides nothing.
//! - Nothing hides itself: a rule leaves its own step, that step's group heading and its own
//!   checklist, or the answer that hid them could not be taken back.
//! - Rules that hide each other in a circle hide none of those that make up the circle. [`circles`]
//!   finds them, so that whoever writes the rules can be told.
//! - A rule can also hide parts of tables: what is in them counts as empty until they show again.
//! - What is hidden is not found by its tag: see [`crate::Book`]. If a rule goes by a cell that is
//!   worked out from a tagged step, and hiding the step would undo the rule, the step stays.
//! - A rule of a step with a table can go by a cell in it. In that table it acts at once, on
//!   anything else once the step is complete, as other answers do. An empty cell meets only the
//!   condition that it is empty; a formula without a result meets none. The rule leaves the cell,
//!   and those that it is worked out from: it could not be changed back without them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::format::{AnswerType, AnswerValue, Checklist, Group, RuleWhen, Step, StepRule};
use crate::table::{Book, CellId, Figure, Hidden, Look, NumberStyle, Shape, Spot};

/// A checklist with the tags that stand for all of it: its own and those of the folders it is in.
#[derive(Clone, Copy, Debug)]
pub struct Placed<'a> {
    /// The checklist.
    pub list: &'a Checklist,
    /// Tag ids of its file and of each folder above it.
    pub tags: &'a [u64],
}

impl<'a> Placed<'a> {
    /// `list` with no tag on its file or folders.
    #[must_use]
    pub const fn untagged(list: &'a Checklist) -> Self {
        Self { list, tags: &[] }
    }
}

/// Ids of what a checklist shows for the current answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Groups. One whose steps are all hidden is hidden too: its heading would say nothing.
    pub groups: HashSet<String>,
    /// Steps. A hidden group hides every step in it.
    pub steps: HashSet<String>,
}

/// What the rules of a project hide for the current answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    steps: HashSet<String>,
    groups: HashSet<String>,
    lists: HashSet<String>,
    tags: HashSet<u64>,
    cells: Hidden,
}

impl Verdict {
    /// Works out what the rules in `lists`, all the checklists of a project, hide.
    #[must_use]
    pub fn of(lists: &[Placed<'_>]) -> Self {
        let (sources, book) = sources(lists);
        Self::judge(lists, &sources, &book)
    }

    /// As [`Self::of`], and whether it can be another one later, with nothing changed but the time.
    #[must_use]
    pub fn of_now(lists: &[Placed<'_>]) -> (Self, bool) {
        let (sources, book) = sources(lists);
        let cells = sources.iter().filter_map(Source::cell);
        let steps: Vec<&str> = cells.map(|(step, _)| step).collect();
        let by_time = book.goes_by_time(&steps);
        (Self::judge(lists, &sources, &book), by_time)
    }

    fn judge(lists: &[Placed<'_>], sources: &[Source<'_>], book: &Book) -> Self {
        if sources.is_empty() {
            return Self::default();
        }
        let mut free = Free::default();
        let mut seen = vec![Self::default()];
        // Each round takes the rules of what the last one hid out, until that changes nothing. A
        // chain of rules needs a round for each of its links.
        loop {
            let last = &seen[seen.len() - 1];
            let next = pass(lists, sources, last, &figures(sources, book, last), &free);
            if seen.last() == Some(&next) {
                return next;
            }
            let circle = seen.iter().position(|held| *held == next);
            // A group whose rule hides steps of its own needs a second round.
            let limit = 2 * sources.len() + 2;
            let Some(from) = circle.or_else(|| (seen.len() > limit).then_some(1)) else {
                seen.push(next);
                continue;
            };
            // Those that hide each other stay, and the rest is judged again with them.
            if free.add_circle(lists, sources, book, &seen[from..]) {
                seen = vec![Self::default()];
                continue;
            }
            let mut both = next;
            for held in &seen[from..] {
                both.keep_common(held);
            }
            return both;
        }
    }

    fn keep_common(&mut self, other: &Self) {
        self.steps.retain(|id| other.steps.contains(id));
        self.groups.retain(|id| other.groups.contains(id));
        self.lists.retain(|id| other.lists.contains(id));
        self.tags.retain(|tag| other.tags.contains(tag));
        self.cells.keep_common(&other.cells);
    }

    /// What is hidden in tables.
    #[must_use]
    pub const fn cells(&self) -> &Hidden {
        &self.cells
    }

    /// What `list` shows. A hidden checklist that is open all the same shows its steps as any other.
    #[must_use]
    pub fn shown(&self, list: &Checklist) -> Shown {
        let groups = list.groups.iter();
        let steps = groups.clone().flat_map(|group| &group.steps);
        Shown {
            groups: groups
                .filter(|group| !self.groups.contains(&group.id))
                .map(|group| group.id.clone())
                .collect(),
            steps: steps
                .filter(|step| self.shows_step(&step.id))
                .map(|step| step.id.clone())
                .collect(),
        }
    }

    /// Whether the step with this id shows.
    #[must_use]
    pub fn shows_step(&self, step_id: &str) -> bool {
        !self.steps.contains(step_id)
    }

    /// Whether the checklist with this id is hidden, by its own tags or those of a folder above.
    #[must_use]
    pub fn hides_list(&self, list_id: &str) -> bool {
        self.lists.contains(list_id)
    }

    /// Whether a file or folder with these tags is hidden.
    #[must_use]
    pub fn hides_tagged(&self, tags: &[u64]) -> bool {
        tags.iter().any(|tag| self.tags.contains(tag))
    }

    /// Whether any file, folder or checklist can be hidden.
    #[must_use]
    pub fn hides_items(&self) -> bool {
        !self.tags.is_empty()
    }
}

/// The most circles that [`circles`] tells of.
pub(crate) const MAX_CIRCLES: usize = 20;

/// Rules of a step or group. Each one that goes by a cell is a source of its own.
struct Source<'a> {
    /// Which checklist it is in.
    list: usize,
    group: &'a Group,
    /// The step, unless the rules are the group's.
    step: Option<&'a Step>,
    rules: &'a [StepRule],
    /// The cell its rule goes by, and those that it is worked out from.
    looks: Vec<Look>,
    /// How the project writes numbers.
    numbers: Option<NumberStyle>,
}

/// What a rule does now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Acts {
    Not,
    /// It hides only what is in its own table.
    AtHome,
    Everywhere,
}

impl Source<'_> {
    /// The step or group whose rules these are.
    fn id(&self) -> &str {
        self.step.map_or(&self.group.id, |step| &step.id)
    }

    /// A step of its group, without rules, to ask what reaches it.
    fn beside<'a>(&'a self, step: &'a Step) -> Source<'a> {
        Source {
            list: self.list,
            group: self.group,
            step: Some(step),
            rules: &[],
            looks: Vec::new(),
            numbers: self.numbers,
        }
    }

    fn is_step(&self, step_id: &str) -> bool {
        self.step.is_some_and(|step| step.id == step_id)
    }

    /// Whether its own answers count: not while `hidden` hides it.
    fn counts(&self, lists: &[Placed<'_>], hidden: &Verdict) -> bool {
        !hidden.hides_list(&lists[self.list].list.id)
            && match self.step {
                Some(step) => hidden.shows_step(&step.id),
                None => !hidden.groups.contains(&self.group.id),
            }
    }

    /// What `rule` does while its own step or group counts. `figure` is what its cell comes to.
    fn acts(&self, rule: &StepRule, hidden: &Verdict, figure: &Figure) -> Acts {
        let matches = match (self.step, &rule.cell) {
            (None, None) => group_matches(self.group, &rule.when, hidden),
            (None, Some(_)) => false,
            (Some(step), None) => rule_matches(step, &rule.when),
            (Some(step), Some(cell)) => {
                let matches = has_cell(step, cell)
                    && !hidden.cells.hides(&step.id, cell, None)
                    && cell_matches(figure, &rule.when, self.numbers.as_ref());
                if matches && !step.answer.complete {
                    return Acts::AtHome;
                }
                matches
            }
        };
        if matches { Acts::Everywhere } else { Acts::Not }
    }

    /// The parts of tables that `rule` hides when it `acts`. A table is not hidden by whether its
    /// own step is complete: filling it in would come and go with that.
    fn spots<'r>(&self, rule: &'r StepRule, acts: Acts) -> impl Iterator<Item = &'r Spot> {
        let (home, by_cell) = (self.step.map(|step| step.id.as_str()), rule.cell.is_some());
        rule.spots.iter().filter(move |spot| match acts {
            Acts::Not => false,
            _ if home == Some(spot.step.as_str()) => by_cell,
            Acts::AtHome => false,
            Acts::Everywhere => true,
        })
    }

    /// The cells of the table of `step` that its rule goes by.
    fn stays(&self, step: &str) -> BTreeSet<CellId> {
        let looks = self.looks.iter().filter(|look| look.step == step);
        looks.map(|look| look.cell.clone()).collect()
    }
}

/// Whether the table of `step` has this cell, one of its author's.
fn has_cell(step: &Step, cell: &CellId) -> bool {
    let table = step.table.as_ref();
    let table = table.filter(|_| step.answer_type == AnswerType::Table);
    table
        .is_some_and(|table| table.row(&cell.row).is_some() && table.column(&cell.column).is_some())
}

/// The rules of all steps and groups, and the tables if there are rules that go by cells.
fn sources<'a>(lists: &[Placed<'a>]) -> (Vec<Source<'a>>, Book) {
    let mut out: Vec<Source<'a>> = Vec::new();
    for (list, placed) in lists.iter().enumerate() {
        for group in placed.list.groups.iter().filter(|g| !g.steps.is_empty()) {
            let own = (None, group.rules.as_slice());
            let steps = group.steps.iter().map(|s| (Some(s), s.rules.as_slice()));
            for (step, rules) in std::iter::once(own).chain(steps) {
                for rules in rules.chunk_by(|a, b| a.cell.is_none() && b.cell.is_none()) {
                    out.push(Source {
                        list,
                        group,
                        step,
                        rules,
                        looks: Vec::new(),
                        numbers: placed.list.numbers,
                    });
                }
            }
        }
    }
    if out.iter().all(|source| source.cell().is_none()) {
        return (out, Book::default());
    }
    let book = Book::of_lists(lists.iter().map(|placed| placed.list));
    for source in &mut out {
        if let Some((step, cell)) = source.cell() {
            source.looks = book.needs(step, cell);
        }
    }
    (out, book)
}

impl<'a> Source<'a> {
    /// The cell its rule goes by, with its step.
    fn cell(&self) -> Option<(&'a str, &'a CellId)> {
        let cell = self.rules.first()?.cell.as_ref()?;
        Some((&self.step?.id, cell))
    }
}

/// What the cell of each source comes to while `hidden` is hidden.
fn figures(sources: &[Source<'_>], book: &Book, hidden: &Verdict) -> Vec<Figure> {
    let cells: Vec<(&str, &CellId)> = sources.iter().filter_map(Source::cell).collect();
    let mut found = if cells.is_empty() {
        Vec::new().into_iter()
    } else {
        book.figures(&cells, &hidden.cells).into_iter()
    };
    let figure = |source: &Source<'_>| {
        let figure = source.cell().and_then(|_| found.next());
        figure.unwrap_or_default()
    };
    sources.iter().map(figure).collect()
}

/// For each target the sources that hide it, by their place among all sources.
#[derive(Default)]
struct Causes<'a> {
    ids: HashMap<&'a str, Vec<usize>>,
    tags: HashMap<u64, Vec<usize>>,
    cells: Hidden,
}

impl<'a> Causes<'a> {
    fn of(
        lists: &[Placed<'_>],
        sources: &[Source<'a>],
        hidden: &Verdict,
        figures: &[Figure],
    ) -> Self {
        let mut out = Self::default();
        for (ix, (source, figure)) in sources.iter().zip(figures).enumerate() {
            if !source.counts(lists, hidden) {
                continue;
            }
            for rule in source.rules {
                let acts = source.acts(rule, hidden, figure);
                if acts == Acts::Everywhere {
                    out.add(rule, ix);
                }
                for spot in source.spots(rule, acts) {
                    out.cells.add(spot.clone(), source.stays(&spot.step));
                }
            }
        }
        out
    }

    fn add(&mut self, rule: &'a StepRule, source: usize) {
        for target in &rule.targets {
            self.ids.entry(target).or_default().push(source);
        }
        for tag in &rule.tags {
            self.tags.entry(*tag).or_default().push(source);
        }
    }

    /// What can hide all of `group`: not a rule of its own.
    fn of_group(&self, group: &Group, sources: &[Source<'_>]) -> Vec<usize> {
        self.of_id(&group.id)
            .chain(self.of_tags(&group.tags))
            .filter(|&cause| {
                let source = &sources[cause];
                source.step.is_some() || source.group.id != group.id
            })
            .collect()
    }

    /// Whether anything hides `step`, with `whole` for its group. Nothing hides itself.
    fn hide_step(&self, step: &Step, whole: &[usize], sources: &[Source<'_>]) -> bool {
        self.of_id(&step.id)
            .chain(self.of_tags(&step.tags))
            .chain(whole.iter().copied())
            .any(|cause| !sources[cause].is_step(&step.id))
    }

    fn of_id(&self, id: &str) -> impl Iterator<Item = usize> {
        self.ids.get(id).into_iter().flatten().copied()
    }

    fn of_tags(&self, tags: &[u64]) -> impl Iterator<Item = usize> {
        tags.iter()
            .filter_map(|tag| self.tags.get(tag))
            .flatten()
            .copied()
    }
}

/// What stays although rules hide it: it is part of a circle of rules that hide each other.
#[derive(Default)]
struct Free<'a> {
    /// Steps and groups.
    ids: HashSet<&'a str>,
    /// Checklists, by their place.
    lists: HashSet<usize>,
}

impl<'a> Free<'a> {
    /// Adds those that hide each other among the ones that come and go in `rounds`. `false` if that
    /// is nothing new.
    fn add_circle(
        &mut self,
        lists: &[Placed<'_>],
        sources: &[Source<'a>],
        book: &Book,
        rounds: &[Verdict],
    ) -> bool {
        let figures: Vec<Vec<Figure>> = rounds
            .iter()
            .map(|round| figures(sources, book, round))
            .collect();
        let acts = |ix: usize, rule: &StepRule, round: usize| {
            let (source, hidden) = (&sources[ix], &rounds[round]);
            source.counts(lists, hidden)
                && source.acts(rule, hidden, &figures[round][ix]) != Acts::Not
        };
        let turning: HashSet<usize> = (0..sources.len())
            .filter(|&ix| {
                sources[ix].rules.iter().any(|rule| {
                    let first = acts(ix, rule, 0);
                    (0..rounds.len()).any(|round| acts(ix, rule, round) != first)
                })
            })
            .collect();
        let mut links = links(lists, sources, &|ix, rule| {
            (0..rounds.len()).any(|round| acts(ix, rule, round))
        });
        links.retain(|from, _| turning.contains(from));
        for to in links.values_mut() {
            to.retain(|(ix, _)| turning.contains(ix));
        }
        let circle: Vec<usize> = turning
            .iter()
            .copied()
            .filter(|&ix| way(&links, ix, ix).is_some())
            .collect();
        let before = self.len();
        self.add(&circle, lists, sources, rounds);
        if self.len() == before {
            // Groups that turn because their steps come and go by the rules of the circle.
            let hides = |id: &str| rounds.iter().any(|round| !round.shows_step(id));
            let groups = circle.iter().map(|&ix| &sources[ix]);
            for source in groups.filter(|source| source.step.is_none()) {
                let turns = source.group.steps.iter().filter(|step| {
                    let own = source.beside(step);
                    hides(&step.id)
                        && rounds.iter().any(|round| round.shows_step(&step.id))
                        && circle.iter().map(|&ix| &sources[ix]).any(|from| {
                            let mut rules = from.rules.iter();
                            rules.any(|rule| reaches(rule, from, &own, lists))
                        })
                });
                self.ids.extend(turns.map(|step| step.id.as_str()));
            }
        }
        if self.len() == before {
            let turning: Vec<usize> = turning.into_iter().collect();
            self.add(&turning, lists, sources, rounds);
        }
        self.len() > before
    }

    fn len(&self) -> usize {
        self.ids.len() + self.lists.len()
    }

    fn add(
        &mut self,
        which: &[usize],
        lists: &[Placed<'_>],
        sources: &[Source<'a>],
        rounds: &[Verdict],
    ) {
        for source in which.iter().map(|&ix| &sources[ix]) {
            let id = source.step.map_or(&source.group.id, |step| &step.id);
            self.ids.insert(id);
            let list = &lists[source.list].list.id;
            if rounds.iter().any(|round| round.hides_list(list)) {
                self.lists.insert(source.list);
            }
        }
    }
}

/// For each source the others whose rules it can switch off, or on, with the rules that do it.
type Links<'a> = HashMap<usize, Vec<(usize, Vec<&'a StepRule>)>>;

/// The links that the rules which `takes` make.
fn links<'a>(
    lists: &[Placed<'_>],
    sources: &[Source<'a>],
    takes: &impl Fn(usize, &StepRule) -> bool,
) -> Links<'a> {
    let mut by_id: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut by_tag: HashMap<u64, Vec<usize>> = HashMap::new();
    // By the tables with the cells they go by.
    let mut by_table: HashMap<&str, BTreeSet<usize>> = HashMap::new();
    for (ix, source) in sources.iter().enumerate() {
        for look in &source.looks {
            by_table.entry(&look.step).or_default().insert(ix);
        }
        by_id.entry(&source.group.id).or_default().push(ix);
        // Whether a group is complete depends on which of its steps show.
        let steps = source.step.map_or(source.group.steps.as_slice(), |step| {
            std::slice::from_ref(step)
        });
        let placed = lists[source.list].tags.iter().chain(&source.group.tags);
        let tags = placed.chain(steps.iter().flat_map(|step| &step.tags));
        for tag in tags.copied().collect::<BTreeSet<u64>>() {
            by_tag.entry(tag).or_default().push(ix);
        }
        for step in steps {
            by_id.entry(&step.id).or_default().push(ix);
        }
    }
    let mut out = Links::new();
    for (ix, source) in sources.iter().enumerate() {
        let mut to: BTreeMap<usize, Vec<&StepRule>> = BTreeMap::new();
        for rule in source.rules.iter().filter(|rule| takes(ix, rule)) {
            let named = rule.targets.iter().filter_map(|id| by_id.get(id.as_str()));
            let tagged = rule.tags.iter().filter_map(|tag| by_tag.get(tag));
            let mut reached: BTreeSet<usize> = named.chain(tagged).flatten().copied().collect();
            let tables = rule.spots.iter().map(|spot| spot.step.as_str());
            reached.extend(tables.filter_map(|step| by_table.get(step)).flatten());
            for at in reached {
                if reaches(rule, source, &sources[at], lists) || blanks(rule, source, &sources[at])
                {
                    to.entry(at).or_default().push(rule);
                }
            }
        }
        // A complete group stays so without some of its steps: only one left with none turns.
        if let Some(own) = to.get_mut(&ix)
            && !can_go(source, sources, lists)
        {
            own.retain(|rule| rule.when == RuleWhen::Incomplete);
            if own.is_empty() {
                to.remove(&ix);
            }
        }
        if !to.is_empty() {
            out.insert(ix, to.into_iter().collect());
        }
    }
    out
}

/// Whether `rule` of `from` can hide `to`, or a step that the group `to` counts. As in [`pass`],
/// nothing hides itself.
fn reaches(rule: &StepRule, from: &Source<'_>, to: &Source<'_>, lists: &[Placed<'_>]) -> bool {
    let tagged = |tags: &[u64]| rule.tags.iter().any(|tag| tags.contains(tag));
    let named = |id: &String| rule.targets.contains(id);
    let same_group = from.list == to.list && from.group.id == to.group.id;
    let own_group = same_group && from.step.is_none();
    let group = !own_group && (named(&to.group.id) || tagged(&to.group.tags));
    let list = from.list != to.list && tagged(lists[to.list].tags);
    let step =
        |step: &Step| !from.is_step(&step.id) && (group || named(&step.id) || tagged(&step.tags));
    list || match to.step {
        Some(to) => step(to),
        // Its own step stays, and with it the heading.
        None => (group && !same_group) || to.group.steps.iter().any(step),
    }
}

/// Whether `rule` of `from` can hide a cell that `to` goes by.
fn blanks(rule: &StepRule, from: &Source<'_>, to: &Source<'_>) -> bool {
    from.spots(rule, Acts::Everywhere).any(|spot| {
        to.looks.iter().any(|look| {
            let row = |row: &str| spot.covers(&CellId::new(row, &look.cell.column));
            look.step == spot.step
                && (spot.covers(&look.cell) || look.like.as_deref().is_some_and(row))
                && !from.looks.contains(look)
        })
    })
}

/// The shortest way from `start` along `links` to `end`, of one link at least: the place of each
/// source on it but the last, with the rules that lead on.
fn way<'a>(links: &Links<'a>, start: usize, end: usize) -> Option<Vec<(usize, Vec<&'a StepRule>)>> {
    let mut from: HashMap<usize, (usize, &Vec<&'a StepRule>)> = HashMap::new();
    let mut next = VecDeque::from([start]);
    while let Some(at) = next.pop_front() {
        for (to, rules) in links.get(&at).into_iter().flatten() {
            if from.contains_key(to) {
                continue;
            }
            from.insert(*to, (at, rules));
            if *to == end {
                let mut way = Vec::new();
                let mut here = end;
                loop {
                    let (before, rules) = from[&here];
                    way.push((before, rules.clone()));
                    here = before;
                    if here == start {
                        way.reverse();
                        return Some(way);
                    }
                }
            }
            next.push_back(*to);
        }
    }
    None
}

/// For each source which others it is in a circle with, as a number they share: the strongly
/// connected components of `links`.
fn components(links: &Links<'_>) -> HashMap<usize, usize> {
    let to = |at: usize| links.get(&at).map_or(&[][..], Vec::as_slice);
    // All sources, each after those it leads to.
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    for &start in links.keys() {
        if !seen.insert(start) {
            continue;
        }
        let mut open = vec![(start, 0)];
        while let Some((at, next)) = open.last_mut() {
            if let Some((child, _)) = to(*at).get(*next) {
                *next += 1;
                if seen.insert(*child) {
                    open.push((*child, 0));
                }
            } else {
                order.push(*at);
                open.pop();
            }
        }
    }
    let mut back: HashMap<usize, Vec<usize>> = HashMap::new();
    for (from, to) in links {
        for (to, _) in to {
            back.entry(*to).or_default().push(*from);
        }
    }
    let mut out = HashMap::new();
    for &start in order.iter().rev() {
        if out.contains_key(&start) {
            continue;
        }
        out.insert(start, start);
        let mut open = vec![start];
        while let Some(at) = open.pop() {
            for &from in back.get(&at).into_iter().flatten() {
                if let std::collections::hash_map::Entry::Vacant(place) = out.entry(from) {
                    place.insert(start);
                    open.push(from);
                }
            }
        }
    }
    out
}

/// A step or group in a circle of rules.
#[derive(Clone, Debug)]
pub struct CircleLink<'a> {
    /// The checklist it is in.
    pub list: &'a Checklist,
    /// The group, or the one that holds the step.
    pub group: &'a Group,
    /// The step; `None` if the rules are the group's.
    pub step: Option<&'a Step>,
    /// Those of its rules that can hide the next one in the circle.
    pub rules: Vec<&'a StepRule>,
}

/// Rules in `lists` that hide each other in a circle: each entry is one circle, and the rules of
/// each step or group in it hide the next one, or its whole checklist; those of the last hide the
/// first. It counts what the rules can do, whatever the answers are now. With `about`, only those
/// that the rules of this step or group are part of. At most 20.
#[must_use]
pub fn circles<'a>(lists: &[Placed<'a>], about: Option<&str>) -> Vec<Vec<CircleLink<'a>>> {
    let (sources, _) = sources(lists);
    let mut links = links(lists, &sources, &|_, _| true);
    let shared = components(&links);
    for (from, to) in &mut links {
        to.retain(|(ix, _)| shared[ix] == shared[from]);
    }
    let asked = |ix: usize| about.is_none_or(|id| sources[ix].id() == id);
    let mut order: Vec<(usize, usize)> = links
        .iter()
        .filter(|(from, _)| asked(**from))
        .flat_map(|(from, to)| to.iter().map(|(to, _)| (*from, *to)))
        .collect();
    order.sort_unstable();
    let mut told: HashSet<(usize, usize)> = HashSet::new();
    let mut out = Vec::new();
    for (from, to) in order {
        if out.len() == MAX_CIRCLES {
            break;
        }
        if told.contains(&(from, to)) {
            continue;
        }
        let back = if from == to {
            Vec::new()
        } else {
            way(&links, to, from).unwrap_or_default()
        };
        let rules = links[&from].iter().find(|(ix, _)| *ix == to);
        let mut way = vec![(from, rules.map_or_default(|(_, rules)| rules.clone()))];
        way.extend(back);
        let next = way.iter().skip(1).chain(&way[..1]);
        told.extend(way.iter().zip(next).map(|(one, next)| (one.0, next.0)));
        let circle = way.into_iter().map(|(ix, rules)| {
            let source = &sources[ix];
            CircleLink {
                list: lists[source.list].list,
                group: source.group,
                step: source.step,
                rules,
            }
        });
        out.push(circle.collect());
    }
    out
}

/// Whether rules can hide every step of the group `of`.
fn can_go(of: &Source<'_>, sources: &[Source<'_>], lists: &[Placed<'_>]) -> bool {
    of.group.steps.iter().all(|step| {
        let step = of.beside(step);
        sources.iter().any(|source| {
            let mut rules = source.rules.iter();
            rules.any(|rule| reaches(rule, source, &step, lists))
        })
    })
}

/// What the rules hide when those of what `hidden` hides don't count.
fn pass(
    lists: &[Placed<'_>],
    sources: &[Source<'_>],
    hidden: &Verdict,
    figures: &[Figure],
    free: &Free<'_>,
) -> Verdict {
    let mut causes = Causes::of(lists, sources, hidden, figures);
    let mut out = Verdict {
        tags: causes.tags.keys().copied().collect(),
        cells: std::mem::take(&mut causes.cells),
        ..Verdict::default()
    };
    for (at, placed) in lists.iter().enumerate() {
        if !free.lists.contains(&at)
            && causes
                .of_tags(placed.tags)
                .any(|cause| sources[cause].list != at)
        {
            out.lists.insert(placed.list.id.clone());
        }
        for group in &placed.list.groups {
            let stays = free.ids.contains(group.id.as_str());
            let whole = if stays {
                Vec::new()
            } else {
                causes.of_group(group, sources)
            };
            let mut shows = stays || (group.steps.is_empty() && whole.is_empty());
            for step in &group.steps {
                if !free.ids.contains(step.id.as_str()) && causes.hide_step(step, &whole, sources) {
                    out.steps.insert(step.id.clone());
                } else {
                    shows = true;
                }
            }
            if !shows {
                out.groups.insert(group.id.clone());
            }
        }
        if out.lists.contains(&placed.list.id) {
            let steps = placed.list.groups.iter().flat_map(|group| &group.steps);
            out.cells.add_steps(steps.map(|step| step.id.clone()));
        }
    }
    out.cells.add_steps(out.steps.iter().cloned());
    out
}

/// A rule that acts on a step or group, and where it stands.
#[derive(Clone, Copy, Debug)]
pub struct Reason<'a> {
    /// The checklist the rule is in.
    pub list: &'a Checklist,
    /// The group whose rule it is, or which holds the step whose rule it is.
    pub group: &'a Group,
    /// The step whose rule it is; `None` for a rule of the group.
    pub step: Option<&'a Step>,
    /// The rule.
    pub rule: &'a StepRule,
    /// It hides the step or group now. A rule that only hides something in its table does not.
    pub hides: bool,
}

/// The rules in `lists` that act on the step or group with this id: by naming it or, for a step,
/// its group, or by a tag of either.
#[must_use]
pub fn reasons<'a>(lists: &[Placed<'a>], verdict: &Verdict, id: &str) -> Vec<Reason<'a>> {
    let Some((group, step)) = lists.iter().find_map(|placed| {
        placed.list.groups.iter().find_map(|group| {
            if group.id == id {
                return Some((group, None));
            }
            let step = group.steps.iter().find(|step| step.id == id)?;
            Some((group, Some(step)))
        })
    }) else {
        return Vec::new();
    };
    let tags: Vec<u64> = group
        .tags
        .iter()
        .chain(step.into_iter().flat_map(|step| &step.tags))
        .copied()
        .collect();
    let mut out = Vec::new();
    let (sources, book) = sources(lists);
    let figures = figures(&sources, &book, verdict);
    for (source, figure) in sources.iter().zip(&figures) {
        // Nothing hides itself; a group's rule can still hide a step in it.
        let own_group = source.step.is_none() && source.group.id == group.id;
        if source.is_step(id) || (own_group && step.is_none()) {
            continue;
        }
        let own_tags = step.map_or(&[][..], |step| step.tags.as_slice());
        let tags = if own_group { own_tags } else { &tags };
        let counts = source.counts(lists, verdict);
        for rule in source.rules {
            let named = |to: &String| to == id || (!own_group && *to == group.id);
            let named = rule.targets.iter().any(named);
            let whole = named || rule.tags.iter().any(|tag| tags.contains(tag));
            if !whole && !rule.spots.iter().any(|spot| spot.step == id) {
                continue;
            }
            let acts = || source.acts(rule, verdict, figure) == Acts::Everywhere;
            out.push(Reason {
                list: lists[source.list].list,
                group: source.group,
                step: source.step,
                rule,
                hides: whole && counts && acts(),
            });
        }
    }
    out
}

/// The rules in `lists` that hide a cell in the table of `step` now. `like` is the row that its
/// row, which a user added, is one more of.
#[must_use]
pub fn reasons_for_cell<'a>(
    lists: &[Placed<'a>],
    verdict: &Verdict,
    step: &str,
    cell: &CellId,
    like: Option<&str>,
) -> Vec<Reason<'a>> {
    let mut out = Vec::new();
    let (sources, book) = sources(lists);
    let figures = figures(&sources, &book, verdict);
    for (source, figure) in sources.iter().zip(&figures) {
        if !source.counts(lists, verdict) || source.stays(step).contains(cell) {
            continue;
        }
        for rule in source.rules {
            let as_like = like.map(|like| CellId::new(like, &cell.column));
            let covers = |spot: &Spot| {
                spot.step == step
                    && (spot.covers(cell) || as_like.as_ref().is_some_and(|like| spot.covers(like)))
            };
            let acts = source.acts(rule, verdict, figure);
            if source.spots(rule, acts).any(covers) {
                out.push(Reason {
                    list: lists[source.list].list,
                    group: source.group,
                    step: source.step,
                    rule,
                    hides: true,
                });
            }
        }
    }
    out
}

/// The rules in `lists` that hide what has one of these tags: those of its own and of the folders
/// above it. A checklist is not hidden by a rule in it: `own` is its id.
#[must_use]
pub fn reasons_for_tags<'a>(
    lists: &[Placed<'a>],
    verdict: &Verdict,
    tags: &[u64],
    own: Option<&str>,
) -> Vec<Reason<'a>> {
    let mut out = Vec::new();
    let (sources, book) = sources(lists);
    let figures = figures(&sources, &book, verdict);
    for (source, figure) in sources.iter().zip(&figures) {
        let list = lists[source.list].list;
        if own == Some(list.id.as_str()) || !source.counts(lists, verdict) {
            continue;
        }
        for rule in source.rules {
            let named = rule.tags.iter().any(|tag| tags.contains(tag));
            if named && source.acts(rule, verdict, figure) == Acts::Everywhere {
                out.push(Reason {
                    list,
                    group: source.group,
                    step: source.step,
                    rule,
                    hides: true,
                });
            }
        }
    }
    out
}

/// Ids of the steps and groups in `list` that rules in `lists` act on.
#[must_use]
pub fn ruled(lists: &[Placed<'_>], list: &Checklist) -> HashSet<String> {
    let (sources, _) = sources(lists);
    let mut all = Causes::default();
    let mut out = HashSet::new();
    for (ix, source) in sources.iter().enumerate() {
        for rule in source.rules {
            all.add(rule, ix);
            // A table's own rules are told with its step's.
            let others = rule.spots.iter().filter(|spot| !source.is_step(&spot.step));
            let here = others.filter(|spot| list.step(&spot.step).is_some());
            out.extend(here.map(|spot| spot.step.clone()));
        }
    }
    for group in &list.groups {
        let whole = all.of_group(group, &sources);
        if !whole.is_empty() {
            out.insert(group.id.clone());
        }
        let steps = group.steps.iter();
        let ruled = steps.filter(|step| all.hide_step(step, &whole, &sources));
        out.extend(ruled.map(|step| step.id.clone()));
    }
    out
}

/// Whether a group can ever meet this condition: it has no answer of its own. A step is complete
/// only with an answer, so none is complete and empty.
#[must_use]
pub const fn for_groups(when: &RuleWhen) -> bool {
    matches!(
        when,
        RuleWhen::Complete | RuleWhen::Incomplete | RuleWhen::Filled
    )
}

/// A group is complete when every step in it that shows is, and incomplete otherwise.
fn group_matches(group: &Group, when: &RuleWhen, hidden: &Verdict) -> bool {
    let steps = || {
        group
            .steps
            .iter()
            .filter(|step| hidden.shows_step(&step.id))
    };
    let complete = steps().next().is_some() && steps().all(|step| step.answer.complete);
    match when {
        RuleWhen::Complete => complete,
        RuleWhen::Incomplete => !complete,
        _ if !complete => false,
        RuleWhen::Empty => steps().all(|step| !is_filled(step)),
        RuleWhen::Filled => steps().all(is_filled),
        _ => false,
    }
}

/// Whether `when` matches `step`. Answer conditions match only after the step is complete.
#[must_use]
pub fn rule_matches(step: &Step, when: &RuleWhen) -> bool {
    match when {
        RuleWhen::Complete => step.answer.complete,
        RuleWhen::Incomplete => !step.answer.complete,
        _ if !step.answer.complete => false,
        RuleWhen::Yes => answer_text(step).eq_ignore_ascii_case("yes"),
        RuleWhen::No => answer_text(step).eq_ignore_ascii_case("no"),
        RuleWhen::Na => answer_text(step).eq_ignore_ascii_case("na"),
        RuleWhen::Empty => !is_filled(step),
        RuleWhen::Filled => is_filled(step),
        RuleWhen::Equals(want) => fold(answer_text(step)) == fold(want),
        RuleWhen::Contains(want) => {
            let want = fold(want);
            !want.is_empty() && fold(answer_text(step)).contains(&want)
        }
        RuleWhen::Differs(_)
        | RuleWhen::Less(_)
        | RuleWhen::AtMost(_)
        | RuleWhen::More(_)
        | RuleWhen::AtLeast(_) => false,
    }
}

/// Whether what a cell comes to meets a condition.
fn cell_matches(figure: &Figure, when: &RuleWhen, numbers: Option<&NumberStyle>) -> bool {
    let blank = match figure {
        Figure::Empty => true,
        Figure::Text(text) => text.trim().is_empty(),
        Figure::Number(..) => false,
        Figure::Fault(_) => return false,
    };
    if blank {
        return *when == RuleWhen::Empty;
    }
    // Sums of cents are seldom exact.
    let same = |a: f64, b: f64| (a - b).abs() <= 1e-9_f64.max(1e-14 * a.abs().max(b.abs()));
    let equals = |want: &str| match (figure, Figure::read(want)) {
        (Figure::Number(number, _), Figure::Number(want, _)) => same(*number, want),
        (Figure::Text(text), _) => fold(text) == fold(want.strip_prefix('\'').unwrap_or(want)),
        _ => false,
    };
    let compared = |want: &str, holds: fn(std::cmp::Ordering) -> bool| {
        let (Figure::Number(number, _), Figure::Number(want, _)) = (figure, Figure::read(want))
        else {
            return false;
        };
        let order = if same(*number, want) {
            Some(std::cmp::Ordering::Equal)
        } else {
            number.partial_cmp(&want)
        };
        order.is_some_and(holds)
    };
    match when {
        RuleWhen::Filled => true,
        RuleWhen::Equals(want) => equals(want),
        RuleWhen::Differs(want) => !equals(want),
        RuleWhen::Contains(want) => {
            let whole = equals(want);
            let want = fold(want.strip_prefix('\'').unwrap_or(want));
            let text = figure.shown(None, &NumberStyle::default());
            // Part of a date can be written with any sign between day and month, and in the order
            // that the project writes them in.
            let any_sign = |text: &str| text.replace(['.', '-'], "/");
            let holds = match figure {
                Figure::Number(_, Shape::Date) => {
                    let want = any_sign(&want);
                    let own = numbers.map(|style| any_sign(&figure.shown(None, style)));
                    text.contains(&want) || own.is_some_and(|own| own.contains(&want))
                }
                Figure::Number(number, _) => {
                    text.contains(&want) || number.to_string().contains(&want)
                }
                _ => fold(&text).contains(&want),
            };
            !want.is_empty() && (whole || holds)
        }
        RuleWhen::Less(want) => compared(want, std::cmp::Ordering::is_lt),
        RuleWhen::AtMost(want) => compared(want, std::cmp::Ordering::is_le),
        RuleWhen::More(want) => compared(want, std::cmp::Ordering::is_gt),
        RuleWhen::AtLeast(want) => compared(want, std::cmp::Ordering::is_ge),
        _ => false,
    }
}

/// `text` without the difference between capitals and small letters, letter by letter: a Greek
/// sigma is the same at the end of a word and inside it.
fn fold(text: &str) -> String {
    let small = text.trim().chars().flat_map(char::to_lowercase);
    small.map(|c| if c == 'ς' { 'σ' } else { c }).collect()
}

/// Whether a step answered with `answer` can ever meet the condition of this rule.
#[must_use]
pub fn can_match(answer: AnswerType, rule: &StepRule) -> bool {
    if rule.cell.is_none() {
        return for_answer(answer, &rule.when);
    }
    let for_cells =
        rule.when.value().is_some() || matches!(rule.when, RuleWhen::Empty | RuleWhen::Filled);
    answer == AnswerType::Table && for_cells
}

fn for_answer(answer: AnswerType, when: &RuleWhen) -> bool {
    let has = |choice: &str| answer.choices().contains(&choice);
    match when {
        RuleWhen::Complete | RuleWhen::Incomplete | RuleWhen::Filled => true,
        // What someone writes is in their own words, and these are not.
        RuleWhen::Yes => has("yes"),
        RuleWhen::No => has("no"),
        RuleWhen::Na => has("na"),
        RuleWhen::Equals(want) => answer == AnswerType::Text || has(&fold(want)),
        RuleWhen::Contains(want) => {
            let want = fold(want);
            let mut choices = answer.choices().iter();
            answer == AnswerType::Text || choices.any(|choice| choice.contains(&want))
        }
        // A step is complete only with an answer, and the others are for cells.
        RuleWhen::Empty
        | RuleWhen::Differs(_)
        | RuleWhen::Less(_)
        | RuleWhen::AtMost(_)
        | RuleWhen::More(_)
        | RuleWhen::AtLeast(_) => false,
    }
}

/// Whether a completed step has an answer. A table is complete only with what it asks for.
fn is_filled(step: &Step) -> bool {
    step.answer_type == AnswerType::Table || !answer_text(step).trim().is_empty()
}

fn answer_text(step: &Step) -> &str {
    match &step.answer.value {
        Some(AnswerValue::Choice(value) | AnswerValue::Text(value)) => value,
        Some(AnswerValue::Table(_)) | None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{Answer, FORMAT_VERSION};

    fn step(id: &str, rules: Vec<StepRule>) -> Step {
        Step {
            id: id.into(),
            code: id.into(),
            text: id.into(),
            answer_type: AnswerType::YesNoNa,
            table: None,
            required: false,
            answer: Answer::default(),
            rules,
            tags: Vec::new(),
        }
    }

    /// `step` completed with `value`.
    fn said(mut step: Step, value: &str) -> Step {
        step.answer.value = Some(AnswerValue::Choice(value.into()));
        step.answer.complete = true;
        step
    }

    fn tagged(mut step: Step, tag: u64) -> Step {
        step.tags = vec![tag];
        step
    }

    fn rule(when: RuleWhen, targets: &[&str], tags: &[u64]) -> StepRule {
        StepRule {
            id: "r".into(),
            when,
            targets: targets.iter().map(|&id| id.to_owned()).collect(),
            tags: tags.to_vec(),
            cell: None,
            spots: Vec::new(),
        }
    }

    fn hide(when: RuleWhen, targets: &[&str]) -> Vec<StepRule> {
        vec![rule(when, targets, &[])]
    }

    fn group(id: &str, steps: Vec<Step>) -> Group {
        Group {
            id: id.into(),
            title: id.into(),
            rules: Vec::new(),
            tags: Vec::new(),
            steps,
        }
    }

    fn list(id: &str, groups: Vec<Group>) -> Checklist {
        Checklist {
            format: FORMAT_VERSION,
            id: id.into(),
            title: id.into(),
            revision: 1,
            groups,
            sign_off: None,
            tag_source: None,
            library: None,
            taken: Vec::new(),
            code_begin: String::new(),
            frozen: Vec::new(),
            numbers: None,
        }
    }

    /// The hidden steps, then the hidden groups, of a project of just these checklists.
    fn hidden(lists: &[&Checklist]) -> (Vec<String>, Vec<String>) {
        let placed: Vec<_> = lists.iter().map(|list| Placed::untagged(list)).collect();
        let verdict = Verdict::of(&placed);
        let mut out = (Vec::new(), Vec::new());
        for group in lists.iter().flat_map(|list| &list.groups) {
            if verdict.groups.contains(&group.id) {
                out.1.push(group.id.clone());
            }
            let steps = group.steps.iter().map(|step| step.id.clone());
            out.0.extend(steps.filter(|id| !verdict.shows_step(id)));
        }
        out
    }

    fn hidden_steps(steps: Vec<Step>) -> Vec<String> {
        hidden(&[&list("l", vec![group("g", steps)])]).0
    }

    #[test]
    fn every_condition_hides_a_step() {
        let text = |value: &str, complete| {
            let mut step = step("a", Vec::new());
            step.answer.value = (!value.is_empty()).then(|| AnswerValue::Text(value.into()));
            step.answer.complete = complete;
            step
        };
        let cases = [
            (RuleWhen::Yes, said(step("a", Vec::new()), "yes"), "no"),
            (RuleWhen::No, said(step("a", Vec::new()), "no"), "yes"),
            (RuleWhen::Na, said(step("a", Vec::new()), "na"), "yes"),
            (RuleWhen::Complete, text("x", true), ""),
            (RuleWhen::Filled, text("x", true), ""),
            (RuleWhen::Equals(" ολή".into()), text("Ολή ", true), "x"),
            (RuleWhen::Contains("LOAN".into()), text("a loan", true), "x"),
        ];
        for (when, matching, other) in cases {
            let with = |mut source: Step| {
                source.rules = hide(when.clone(), &["b"]);
                hidden_steps(vec![source, step("b", Vec::new())]) == ["b"]
            };
            assert!(with(matching.clone()), "{when:?}");
            let mut open = matching;
            open.answer.complete = false;
            assert!(!with(open), "{when:?} not complete");
            if !other.is_empty() {
                assert!(!with(said(step("a", Vec::new()), other)), "{when:?}");
            }
        }
        for (when, matching) in [
            (RuleWhen::Incomplete, text("x", false)),
            (RuleWhen::Empty, text("", true)),
        ] {
            let mut source = matching;
            source.rules = hide(when, &["b"]);
            assert_eq!(hidden_steps(vec![source, step("b", Vec::new())]), ["b"]);
        }
    }

    #[test]
    fn a_tag_stands_for_steps_groups_checklists_and_files() {
        let mut source = step("a", Vec::new());
        source.rules = vec![rule(RuleWhen::No, &[], &[7])];
        let optimizer = |source: Step| {
            list(
                "optimizer",
                vec![group("g", vec![source, step("z", vec![])])],
            )
        };
        let mut held = group("held", vec![step("c", Vec::new())]);
        held.tags = vec![7];
        let work = list(
            "work",
            vec![
                group(
                    "mixed",
                    vec![tagged(step("b", Vec::new()), 7), step("d", vec![])],
                ),
                held,
            ],
        );
        let loans = list("loans", vec![group("l", vec![step("e", Vec::new())])]);
        let judge = |first: &Checklist| {
            Verdict::of(&[
                Placed::untagged(first),
                Placed::untagged(&work),
                Placed {
                    list: &loans,
                    tags: &[3, 7],
                },
            ])
        };
        let open = judge(&optimizer(source.clone()));
        assert_eq!(open, Verdict::default());
        let no = judge(&optimizer(said(source, "no")));
        assert!(!no.shows_step("b") && !no.shows_step("c"));
        assert!(no.shows_step("d") && no.shows_step("z") && no.shows_step("a"));
        assert!(no.groups.contains("held") && !no.groups.contains("mixed"));
        assert!(no.hides_list("loans") && !no.hides_list("work"));
        assert!(no.hides_tagged(&[1, 7]) && !no.hides_tagged(&[1, 3]));
        // An open checklist that is hidden itself still lists its steps.
        assert!(no.shown(&loans).steps.contains("e"));
    }

    #[test]
    fn a_hidden_question_decides_nothing() {
        // A hides B, and B hides C.
        let second = step("b", hide(RuleWhen::No, &["c"]));
        let steps = |first: Step| {
            hidden_steps(vec![
                first,
                said(second.clone(), "no"),
                step("c", Vec::new()),
            ])
        };
        let first = step("a", hide(RuleWhen::No, &["b"]));
        assert_eq!(steps(first.clone()), ["c"]);
        assert_eq!(steps(said(first.clone(), "no")), ["b"]);
        assert_eq!(steps(said(first, "yes")), ["c"], "taken back");
    }

    #[test]
    fn a_long_chain_of_rules_is_followed_to_its_end() {
        // Each hides the next, which then hides nothing: every other one is hidden.
        let steps = |first: &str| {
            let steps = (0..200).map(|ix| {
                let next = format!("s{}", ix + 1);
                let step = step(&format!("s{ix}"), hide(RuleWhen::Yes, &[&next]));
                said(step, if ix == 0 { first } else { "yes" })
            });
            hidden_steps(steps.collect())
        };
        assert_eq!(steps("yes").len(), 100);
        assert_eq!(steps("yes")[0], "s1");
        assert_eq!(steps("no")[0], "s2");
    }

    #[test]
    fn rules_in_a_hidden_checklist_decide_nothing() {
        let mut first = step("a", Vec::new());
        first.rules = vec![rule(RuleWhen::No, &[], &[1])];
        let optimizer = list("o", vec![group("g", vec![said(first, "no")])]);
        let mut second = step("b", Vec::new());
        second.rules = vec![rule(RuleWhen::Incomplete, &[], &[2])];
        let hidden_list = list("h", vec![group("k", vec![second])]);
        let judge = |tags| {
            Verdict::of(&[
                Placed::untagged(&optimizer),
                Placed {
                    list: &hidden_list,
                    tags,
                },
            ])
        };
        assert!(judge(&[1]).hides_list("h"));
        assert!(!judge(&[1]).hides_tagged(&[2]));
        assert!(judge(&[]).hides_tagged(&[2]));
    }

    #[test]
    fn a_group_is_complete_once_its_shown_steps_are() {
        let optimizer = |answer: &str| {
            let first = said(step("a", hide(RuleWhen::No, &["n"])), answer);
            let mut work = group(
                "work",
                vec![said(step("m", Vec::new()), "yes"), step("n", Vec::new())],
            );
            work.rules = hide(RuleWhen::Complete, &["report"]);
            let report = group("report", vec![step("r", Vec::new())]);
            hidden(&[&list("l", vec![group("g", vec![first]), work, report])])
        };
        assert!(optimizer("yes").1.is_empty());
        assert_eq!(optimizer("no").1, ["report"]);
    }

    #[test]
    fn a_rule_never_hides_what_it_is_asked_in() {
        // By the step's own group, by a tag of the step, and by a tag of its checklist.
        let mut source = step("a", hide(RuleWhen::No, &["g"]));
        source.rules[0].tags = vec![5];
        let source = tagged(said(source, "no"), 5);
        let mut own = group("g", vec![source, step("b", Vec::new())]);
        own.tags = vec![5];
        let own = list("l", vec![own]);
        let verdict = Verdict::of(&[Placed {
            list: &own,
            tags: &[5],
        }]);
        assert!(verdict.shows_step("a") && !verdict.shows_step("b"));
        assert!(!verdict.groups.contains("g") && !verdict.hides_list("l"));
        // A rule of the group itself.
        let mut group = group("g", vec![said(step("a", Vec::new()), "yes")]);
        group.rules = hide(RuleWhen::Complete, &["g"]);
        assert_eq!(hidden(&[&list("l", vec![group])]), (vec![], vec![]));
    }

    #[test]
    fn rules_in_a_circle_hide_none_of_themselves() {
        let steps = vec![
            said(step("a", hide(RuleWhen::No, &["b"])), "no"),
            said(step("b", hide(RuleWhen::No, &["c"])), "no"),
            said(step("c", hide(RuleWhen::No, &["a"])), "no"),
            said(step("x", hide(RuleWhen::No, &["y"])), "no"),
            step("y", Vec::new()),
        ];
        assert_eq!(hidden_steps(steps), ["y"]);
    }

    #[test]
    fn what_a_circle_hides_besides_itself_is_hidden() {
        let steps = vec![
            said(step("a", hide(RuleWhen::No, &["b"])), "no"),
            said(step("b", hide(RuleWhen::No, &["a", "y"])), "no"),
            said(step("y", hide(RuleWhen::No, &["z"])), "no"),
            step("z", Vec::new()),
        ];
        assert_eq!(hidden_steps(steps), ["y"]);
    }

    /// The circles in `lists`, each as the ids of the steps and groups whose rules make it up.
    fn circles_in(lists: &[Placed<'_>]) -> Vec<Vec<String>> {
        let id = |link: &CircleLink<'_>| {
            let id = link.step.map_or(&link.group.id, |step| &step.id);
            id.clone()
        };
        let ids = circles(lists, None).into_iter();
        ids.map(|circle| circle.iter().map(id).collect()).collect()
    }

    #[test]
    fn circles_are_found_whatever_the_answers_are() {
        let steps = vec![
            step("a", hide(RuleWhen::No, &["b"])),
            step("b", hide(RuleWhen::Yes, &["c", "x"])),
            step("c", hide(RuleWhen::Complete, &["a"])),
            step("x", hide(RuleWhen::No, &["y"])),
            step("y", Vec::new()),
            step("p", hide(RuleWhen::No, &["q"])),
            step("q", hide(RuleWhen::No, &["p"])),
        ];
        let one = list("l", vec![group("g", steps)]);
        let found = circles_in(&[Placed::untagged(&one)]);
        assert_eq!(found, [vec!["a", "b", "c"], vec!["p", "q"]]);
        let about = |id| circles(&[Placed::untagged(&one)], Some(id)).len();
        assert_eq!((about("b"), about("x"), about("y")), (1, 0, 0));
    }

    #[test]
    fn a_second_circle_of_a_step_is_told_of_as_well() {
        let steps = vec![
            step("a", hide(RuleWhen::No, &["b", "c"])),
            step("b", hide(RuleWhen::No, &["a"])),
            step("c", hide(RuleWhen::No, &["a"])),
        ];
        let one = list("l", vec![group("g", steps)]);
        let found = circles_in(&[Placed::untagged(&one)]);
        assert_eq!(found, [["a", "b"], ["a", "c"]]);
    }

    #[test]
    fn a_circle_can_lead_through_groups_tags_and_checklists() {
        // "a" hides the group of "b"; "b" hides by a tag the checklist that "a" is in.
        let mut back = step("b", Vec::new());
        back.rules = vec![rule(RuleWhen::Yes, &[], &[7])];
        let first = list(
            "one",
            vec![group("g", vec![step("a", hide(RuleWhen::No, &["h"]))])],
        );
        let second = list("two", vec![group("h", vec![back])]);
        let placed = |tags| [Placed { list: &first, tags }, Placed::untagged(&second)];
        assert_eq!(circles_in(&placed(&[7])), [["a", "b"]]);
        assert!(circles_in(&placed(&[])).is_empty());
        // A group that is incomplete because of a step it hides.
        let mut own = group("g", vec![step("a", Vec::new()), step("b", Vec::new())]);
        own.rules = hide(RuleWhen::Incomplete, &["b"]);
        assert_eq!(
            circles_in(&[Placed::untagged(&list("l", vec![own]))]),
            [["g"]]
        );
    }

    #[test]
    fn a_finished_group_that_hides_a_step_of_its_own_is_no_circle() {
        let judged = |targets: &[&str]| {
            let mut own = group("w", vec![step("m", Vec::new()), step("n", Vec::new())]);
            own.rules = hide(RuleWhen::Complete, targets);
            circles_in(&[Placed::untagged(&list("l", vec![own]))])
        };
        assert!(judged(&["n"]).is_empty());
        assert_eq!(judged(&["m", "n"]), [["w"]], "nothing would be left of it");
    }

    #[test]
    fn every_rule_that_closes_a_circle_is_told_of() {
        let mut first = step("a", hide(RuleWhen::Yes, &["b"]));
        first.rules.extend(hide(RuleWhen::No, &["b"]));
        let steps = vec![first, step("b", hide(RuleWhen::No, &["a"]))];
        let one = list("l", vec![group("g", steps)]);
        let found = circles(&[Placed::untagged(&one)], None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0][0].rules.len(), 2);
    }

    #[test]
    fn a_group_in_a_circle_keeps_only_the_circle() {
        // "a" hides an open step of "w", which is then complete and hides "a" and "y".
        let judged = |y: Step| {
            let mut w = group(
                "w",
                vec![said(step("m", Vec::new()), "yes"), step("n", Vec::new())],
            );
            w.rules = hide(RuleWhen::Complete, &["a", "y"]);
            let a = said(step("a", hide(RuleWhen::No, &["n"])), "no");
            hidden(&[&list("l", vec![group("g", vec![a, y]), w])]).0
        };
        assert_eq!(judged(step("y", Vec::new())), ["y", "n"]);
        assert_eq!(judged(step("y", hide(RuleWhen::No, &["z"]))), ["y", "n"]);
        // A group that turns on its own step alone.
        let mut w = group(
            "w",
            vec![said(step("m", Vec::new()), "yes"), step("n", Vec::new())],
        );
        w.rules = hide(RuleWhen::Incomplete, &["n", "y"]);
        let other = group("g", vec![step("y", Vec::new())]);
        assert_eq!(hidden(&[&list("l", vec![w, other])]).0, ["y"]);
    }

    #[test]
    fn groups_that_hide_steps_of_their_own_are_no_circle() {
        let pair = |id: &str, next: &str| {
            let mut open = step(&format!("{id}1"), Vec::new());
            open.answer.complete = true;
            let answered = said(step(&format!("{id}2"), Vec::new()), "yes");
            let mut held = group(id, vec![open, answered]);
            held.rules = hide(RuleWhen::Complete, &[&format!("{id}1")]);
            held.rules.extend(hide(RuleWhen::Filled, &[next]));
            held
        };
        let mut second = pair("w", "z");
        second.steps.push(step("x", Vec::new()));
        let last = group("k", vec![step("z", Vec::new())]);
        let steps = hidden(&[&list("l", vec![pair("v", "x"), second, last])]).0;
        assert_eq!(steps, ["v1", "w1", "x", "z"]);
    }

    #[test]
    fn a_group_without_steps_decides_nothing() {
        let mut empty = group("w", Vec::new());
        empty.rules = hide(RuleWhen::Incomplete, &["f"]);
        let list = list("l", vec![empty, group("f", vec![step("a", Vec::new())])]);
        assert!(hidden(&[&list]).0.is_empty());
        assert!(ruled(&[Placed::untagged(&list)], &list).is_empty());
    }

    #[test]
    fn a_group_is_not_marked_for_its_own_rule() {
        let mut own = group("w", vec![step("a", Vec::new())]);
        own.tags = vec![7];
        own.rules = vec![rule(RuleWhen::Complete, &["w"], &[7])];
        let mut other = step("b", Vec::new());
        other.tags = vec![7];
        let list = list("l", vec![own, group("g", vec![other])]);
        let marked = ruled(&[Placed::untagged(&list)], &list);
        assert_eq!(marked, HashSet::from(["b".to_owned()]));
    }

    #[test]
    fn a_greek_sigma_is_the_same_anywhere_in_a_word() {
        let mut held = step("a", Vec::new());
        held.answer.value = Some(AnswerValue::Text("ΕΡΓΑΣΙΑ ΤΕΛΟΣ".into()));
        held.answer.complete = true;
        for want in ["ΕΡΓΑΣ", "εργασ", "τέλος".replace('έ', "ε").as_str()] {
            assert!(
                rule_matches(&held, &RuleWhen::Contains(want.into())),
                "{want}"
            );
        }
        assert!(rule_matches(
            &held,
            &RuleWhen::Equals("εργασια τελος".into())
        ));
    }

    #[test]
    fn a_condition_fits_the_answers_there_are() {
        let equals = |text: &str| RuleWhen::Equals(text.into());
        assert!(for_answer(AnswerType::YesNo, &RuleWhen::No));
        assert!(!for_answer(AnswerType::YesNo, &RuleWhen::Na));
        assert!(!for_answer(AnswerType::Completion, &RuleWhen::Yes));
        assert!(for_answer(AnswerType::Completion, &equals("see_comment")));
        assert!(!for_answer(AnswerType::YesNoNa, &equals("see_comment")));
        assert!(for_answer(AnswerType::Text, &equals("anything")));
        assert!(!for_answer(AnswerType::Text, &RuleWhen::Yes));
        assert!(for_answer(AnswerType::Completion, &RuleWhen::Filled));
        assert!(!for_answer(AnswerType::Text, &RuleWhen::Empty));
    }

    #[test]
    fn a_circle_elsewhere_shows_nothing_that_a_rule_hides() {
        // "w" hides its only step and is then not complete; that step hides "n" all the same.
        let mut w = group(
            "w",
            vec![said(step("a", hide(RuleWhen::Complete, &["n"])), "no")],
        );
        w.rules = hide(RuleWhen::Complete, &["a"]);
        let mut other = group(
            "g",
            vec![step("n", Vec::new()), said(step("m", Vec::new()), "yes")],
        );
        other.rules = hide(RuleWhen::Complete, &["y"]);
        let last = group("k", vec![step("y", Vec::new())]);
        let steps = hidden(&[&list("l", vec![w, other, last])]).0;
        assert_eq!(steps, ["n", "y"]);
    }

    /// Many rules that share tags, above a circle, are looked through once.
    #[test]
    fn circles_in_a_large_project_are_found_quickly() {
        let mut steps = Vec::new();
        for layer in 0..3 {
            for ix in 0..100 {
                let mut step = tagged(step(&format!("{layer}-{ix}"), Vec::new()), layer);
                step.rules = vec![rule(RuleWhen::No, &["p"], &[layer + 1])];
                steps.push(step);
            }
        }
        steps.push(step("p", hide(RuleWhen::No, &["q"])));
        steps.push(step("q", hide(RuleWhen::No, &["p"])));
        let one = list("l", vec![group("g", steps)]);
        let start = std::time::Instant::now();
        assert_eq!(circles_in(&[Placed::untagged(&one)]), [["p", "q"]]);
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn what_cannot_hide_itself_is_no_circle() {
        let mut source = tagged(step("a", hide(RuleWhen::No, &["g"])), 5);
        source.rules[0].tags = vec![5];
        let mut own = group("g", vec![source, step("b", Vec::new())]);
        own.tags = vec![5];
        let own = list("l", vec![own]);
        let placed = Placed {
            list: &own,
            tags: &[5],
        };
        assert!(circles_in(&[placed]).is_empty());
    }

    #[test]
    fn a_rule_in_another_checklist_acts_here() {
        let asks = said(step("a", hide(RuleWhen::Yes, &["k"])), "yes");
        let other = list("o", vec![group("g", vec![asks])]);
        let here = list("h", vec![group("k", vec![step("b", Vec::new())])]);
        assert_eq!(hidden(&[&other, &here]).1, ["k"]);
        assert!(hidden(&[&here]).0.is_empty());
    }

    #[test]
    fn the_reasons_name_every_rule_that_acts() {
        let mut named = group("g", vec![said(step("a", hide(RuleWhen::No, &["t"])), "no")]);
        named.rules = hide(RuleWhen::Complete, &["t"]);
        let mut held = group("t", vec![step("b", Vec::new())]);
        held.tags = vec![4];
        let mut by_tag = step("c", Vec::new());
        by_tag.rules = vec![rule(RuleWhen::Yes, &[], &[4])];
        let list = list("l", vec![named, held, group("k", vec![by_tag])]);
        let placed = [Placed::untagged(&list)];
        let verdict = Verdict::of(&placed);
        let said: Vec<_> = reasons(&placed, &verdict, "b")
            .into_iter()
            .map(|reason| (reason.step.map(|step| step.id.as_str()), reason.hides))
            .collect();
        assert_eq!(said, [(None, true), (Some("a"), true), (Some("c"), false)]);
        assert_eq!(reasons(&placed, &verdict, "t").len(), 3);
        assert!(reasons(&placed, &verdict, "a").is_empty());
        let ruled = ruled(&placed, &list);
        assert!(ruled.contains("t") && ruled.contains("b") && !ruled.contains("c"));
    }

    /// An audit file's worth of rules is judged well within a frame.
    #[test]
    fn a_large_project_is_judged_quickly() {
        let lists: Vec<Checklist> = (0..60)
            .map(|at| {
                let steps = (0..50)
                    .map(|ix| {
                        let mut step = tagged(step(&format!("{at}-{ix}"), Vec::new()), ix % 20);
                        if at == 0 {
                            step = said(step, "no");
                            step.tags.clear();
                            step.rules = vec![rule(RuleWhen::No, &["9-9"], &[ix % 7])];
                        }
                        step
                    })
                    .collect();
                list(&format!("l{at}"), vec![group(&format!("g{at}"), steps)])
            })
            .collect();
        let placed: Vec<_> = lists.iter().map(Placed::untagged).collect();
        let start = std::time::Instant::now();
        let verdict = Verdict::of(&placed);
        assert!(start.elapsed() < std::time::Duration::from_millis(500));
        assert!(!verdict.shows_step("5-6") && verdict.shows_step("5-7"));
    }

    /// Small numbers that look random, the same on every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % sides
        }

        fn tags(&mut self) -> Vec<u64> {
            (0..3).filter(|_| self.roll(6) == 0).collect()
        }

        fn rules(&mut self, of_group: bool) -> Vec<StepRule> {
            let count = self.roll(5) / 2;
            let mut out = Vec::new();
            for _ in 0..count {
                let when = match self.roll(4) {
                    0 => RuleWhen::Complete,
                    1 => RuleWhen::Incomplete,
                    _ if of_group => RuleWhen::Filled,
                    2 => RuleWhen::Yes,
                    _ => RuleWhen::No,
                };
                let target = match self.roll(4) {
                    0 => format!("g{}", self.roll(5)),
                    1 => String::new(),
                    _ => format!("s{}", self.roll(10)),
                };
                let mut held = rule(when, &[&target], &self.tags());
                held.targets.retain(|id| !id.is_empty());
                out.push(held);
            }
            out
        }

        /// A project of two or three checklists, with the tags on each.
        fn project(&mut self) -> Vec<(Checklist, Vec<u64>)> {
            let (mut at_group, mut at_step) = (0, 0);
            let mut out = Vec::new();
            for ix in 0..2 + self.roll(2) {
                let mut groups = Vec::new();
                for _ in 0..=self.roll(2) {
                    let mut steps = Vec::new();
                    for _ in 0..self.roll(4) {
                        let mut step = step(&format!("s{at_step}"), self.rules(false));
                        step.tags = self.tags();
                        step.answer.complete = self.roll(3) > 0;
                        let value = if self.roll(2) == 0 { "yes" } else { "no" };
                        if self.roll(4) > 0 {
                            step.answer.value = Some(AnswerValue::Choice(value.into()));
                        }
                        steps.push(step);
                        at_step += 1;
                    }
                    let mut group = group(&format!("g{at_group}"), steps);
                    group.rules = self.rules(true);
                    group.tags = self.tags();
                    groups.push(group);
                    at_group += 1;
                }
                out.push((list(&format!("l{ix}"), groups), self.tags()));
            }
            out
        }
    }

    /// Whether a rule that acts now, going by `verdict`, hides the step. Written out plainly, to
    /// hold the engine against.
    fn hidden_by_a_rule(lists: &[Placed<'_>], verdict: &Verdict, at: &Step, of: &Group) -> bool {
        lists.iter().any(|placed| {
            !verdict.hides_list(&placed.list.id)
                && placed.list.groups.iter().any(|group| {
                    let shown = || group.steps.iter().filter(|s| verdict.shows_step(&s.id));
                    let done = shown().count() > 0 && shown().all(|step| step.answer.complete);
                    let of_group = !verdict.groups.contains(&group.id)
                        && group.rules.iter().any(|rule| {
                            let holds = !group.steps.is_empty()
                                && match rule.when {
                                    RuleWhen::Complete => done,
                                    RuleWhen::Incomplete => !done,
                                    _ => done && shown().all(|step| !answer_text(step).is_empty()),
                                };
                            let own = rule.targets.contains(&at.id)
                                || rule.tags.iter().any(|tag| at.tags.contains(tag));
                            let whole = group.id != of.id
                                && (rule.targets.contains(&of.id)
                                    || rule.tags.iter().any(|tag| of.tags.contains(tag)));
                            holds && (own || whole)
                        });
                    let of_step = shown().any(|step| {
                        step.id != at.id
                            && step.rules.iter().any(|rule| {
                                let answer = answer_text(step);
                                let holds = match rule.when {
                                    RuleWhen::Complete => step.answer.complete,
                                    RuleWhen::Incomplete => !step.answer.complete,
                                    RuleWhen::Yes => step.answer.complete && answer == "yes",
                                    _ => step.answer.complete && answer == "no",
                                };
                                let mut tags = at.tags.iter().chain(&of.tags);
                                holds
                                    && (rule.targets.contains(&at.id)
                                        || rule.targets.contains(&of.id)
                                        || tags.any(|tag| rule.tags.contains(tag)))
                            })
                    });
                    of_group || of_step
                })
        })
    }

    /// The project in a few lines, for a failure.
    fn brief(project: &[(Checklist, Vec<u64>)]) -> String {
        use std::fmt::Write as _;
        let rules = |rules: &[StepRule]| {
            let line =
                |rule: &StepRule| format!("{:?}->{:?}{:?}", rule.when, rule.targets, rule.tags);
            rules.iter().map(line).collect::<Vec<_>>().join(" ")
        };
        let mut out = String::new();
        for (list, tags) in project {
            let _ = writeln!(out, "\n{} {tags:?}", list.id);
            for group in &list.groups {
                let _ = writeln!(
                    out,
                    "  {} {:?} {}",
                    group.id,
                    group.tags,
                    rules(&group.rules)
                );
                for step in &group.steps {
                    let (done, said) = (step.answer.complete, answer_text(step));
                    let own = rules(&step.rules);
                    let _ = writeln!(out, "    {} {:?} {said} {done} {own}", step.id, step.tags);
                }
            }
        }
        out
    }

    fn list_hidden_by_a_rule(lists: &[Placed<'_>], verdict: &Verdict, at: &Placed<'_>) -> bool {
        // A step with the checklist's tags, in no group of the project.
        let mut probe = step("probe", Vec::new());
        probe.tags = at.tags.to_vec();
        let nowhere = group("nowhere", Vec::new());
        let others: Vec<_> = lists
            .iter()
            .filter(|placed| placed.list.id != at.list.id)
            .copied()
            .collect();
        hidden_by_a_rule(&others, verdict, &probe, &nowhere)
    }

    #[test]
    fn random_projects_come_out_as_the_rules_say() {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let mut with_circle = 0;
        for case in 0..5_000 {
            let project = dice.project();
            let lists: Vec<_> = project
                .iter()
                .map(|(list, tags)| Placed { list, tags })
                .collect();
            let verdict = Verdict::of(&lists);
            let circles = circles(&lists, None);
            with_circle += usize::from(!circles.is_empty());
            let in_circle = |id: &str| !super::circles(&lists, Some(id)).is_empty();
            for placed in &lists {
                let acting = ruled(&lists, placed.list);
                let gone = list_hidden_by_a_rule(&lists, &verdict, placed);
                let hidden = verdict.hides_list(&placed.list.id);
                assert!(
                    gone || !hidden,
                    "case {case}: list hidden by nothing: {}",
                    brief(&project)
                );
                let mut inside = placed.list.groups.iter().flat_map(|group| {
                    std::iter::once(&group.id).chain(group.steps.iter().map(|step| &step.id))
                });
                assert!(
                    hidden || !gone || inside.any(|id| in_circle(id)),
                    "case {case}: list shown against a rule: {}",
                    brief(&project)
                );
                for group in &placed.list.groups {
                    for step in &group.steps {
                        let hides = hidden_by_a_rule(&lists, &verdict, step, group);
                        let shows = verdict.shows_step(&step.id);
                        let say = || format!("case {case}, {}: {}", step.id, brief(&project));
                        assert!(shows || hides, "hidden by nothing, {}", say());
                        assert!(shows || acting.contains(&step.id), "not ruled, {}", say());
                        let circle = || in_circle(&step.id) || in_circle(&group.id);
                        assert!(
                            !shows || !hides || circle(),
                            "shown against a rule, {}",
                            say()
                        );
                        let reasons = reasons(&lists, &verdict, &step.id);
                        let said = reasons.iter().any(|reason| reason.hides);
                        assert_eq!(said, hides, "wrong reasons, {}", say());
                    }
                    let left = group.steps.iter().any(|step| verdict.shows_step(&step.id));
                    let gone = verdict.groups.contains(&group.id);
                    assert!(!(gone && left), "a heading is missing in case {case}");
                }
            }
        }
        assert!(
            with_circle > 5_000 / 20 && with_circle < 5_000,
            "{with_circle}"
        );
    }
}

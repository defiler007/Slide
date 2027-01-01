// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Visibility rules in a project: what they hide now, why, and the dialog they are written in.

mod cells;
pub(super) mod look;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

use arke_project::{
    Answer, AnswerType, CellId, Checklist, ChecklistRight, CircleLink, Group, Hidden, NumberStyle,
    Placed, ProjectTag, Reason, RuleWhen, Shown, Spot, Step, StepRef, StepRule, TreeItem, Verdict,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable as _, KeyDownEvent, MouseButton,
    MouseDownEvent, SharedString, Window, anchored, div, prelude::*,
};
use parking_lot::Mutex;

pub(super) use self::cells::Offer;
use self::cells::Tables;
use super::choices::Choices;
use super::frame::FrameOf;
use super::menu_keys::MenuButton;
use super::spoken;
use super::{
    ProjectPane, actor, choice_label, error_text, grown_project_field, item_key, list_label,
    project_tag,
};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, Checkbox, MenuRow};
use crate::keynav::KeyStop as _;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

/// The most steps and groups the rule dialog lists at once. Its search finds the others.
const TARGET_ROWS: usize = 200;
/// How much of a step's name the alert about a circle of rules says.
const NAME_CHARS: usize = 60;
/// How many of those who signed are named before the deletion of what they signed.
const NAMES_TOLD: usize = 6;

/// The rule dialog: the rules of one step or group, and the one being written.
pub(super) struct RuleEdit {
    /// The step or group the rules belong to.
    source: String,
    /// What the step is answered with; `None` for a group.
    answer: Option<AnswerType>,
    /// The rules as they were when the dialog opened.
    was: Vec<StepRule>,
    rules: Vec<StepRule>,
    /// The place in `rules` of the one being changed; a new one goes at their end.
    editing: Option<usize>,
    when: RuleWhen,
    /// A condition was chosen for the rule being written.
    chosen: bool,
    pub(super) value: Entity<TextInput>,
    /// Which steps and groups are listed as targets.
    pub(super) find: Entity<TextInput>,
    targets: HashSet<String>,
    tags: HashSet<u64>,
    /// The parts of tables it hides.
    spots: BTreeSet<Spot>,
    /// The cell it goes by and the parts of tables, as they are written.
    tables: Tables,
    /// Why the rule being written cannot be added, or the rules not saved.
    problem: Option<String>,
    /// The circles of rules that `rules` are part of, each as the lines that tell of it.
    circles: Vec<Vec<String>>,
    saving: bool,
}

impl RuleEdit {
    fn wants_text(&self) -> bool {
        (self.tables.by_cell || self.answer == Some(AnswerType::Text))
            && self.when.value().is_some()
    }

    /// The conditions this step or group can meet, with their names.
    fn conditions(&self) -> Vec<(SharedString, String, RuleWhen)> {
        if self.tables.by_cell {
            return cells::conditions();
        }
        let choices = self.answer.map_or(&[][..], AnswerType::choices);
        let mut out: Vec<_> = choices
            .iter()
            .map(|&choice| (choice.into(), choice_label(choice), choice_when(choice)))
            .collect();
        for (id, label, when) in [
            ("complete", t!("project.complete"), RuleWhen::Complete),
            (
                "incomplete",
                t!("project.rule_incomplete"),
                RuleWhen::Incomplete,
            ),
            ("empty", t!("project.rule_empty"), RuleWhen::Empty),
            ("filled", t!("project.rule_filled"), RuleWhen::Filled),
        ] {
            // A step is complete only with an answer: only a rule of before can say "empty".
            if when == RuleWhen::Empty && self.when != when {
                continue;
            }
            out.push((id.into(), label.into_owned(), when));
        }
        if self.answer == Some(AnswerType::Text) {
            for (id, label, when) in [
                (
                    "equals",
                    t!("project.rule_equals"),
                    RuleWhen::Equals(String::new()),
                ),
                (
                    "contains",
                    t!("project.rule_contains"),
                    RuleWhen::Contains(String::new()),
                ),
            ] {
                out.push((id.into(), label.into_owned(), when));
            }
        }
        out
    }

    fn is_when(&self, when: &RuleWhen) -> bool {
        if self.tables.by_cell || self.answer == Some(AnswerType::Text) {
            return std::mem::discriminant(&self.when) == std::mem::discriminant(when);
        }
        self.when == *when
    }

    /// Puts `rule` in the fields, or clears them for a new one.
    fn fill(&mut self, rule: Option<&StepRule>, cx: &mut App) {
        self.problem = None;
        self.chosen = false;
        let known = self.fill_tables(rule, cx);
        let when = rule.map(|rule| match &rule.when {
            when if rule.cell.is_some() => when.clone(),
            RuleWhen::Equals(choice) if self.answer != Some(AnswerType::Text) => {
                choice_when(&choice.trim().to_lowercase())
            }
            // From when the step was answered with a choice.
            when if self.answer == Some(AnswerType::Text) => match when {
                RuleWhen::Yes => RuleWhen::Equals("yes".into()),
                RuleWhen::No => RuleWhen::Equals("no".into()),
                RuleWhen::Na => RuleWhen::Equals("na".into()),
                when => when.clone(),
            },
            when => when.clone(),
        });
        let text = when.as_ref().and_then(RuleWhen::value);
        let text = text.map_or_default(|text| {
            if self.tables.by_cell {
                self.tables.style.typed(text)
            } else {
                text.clone()
            }
        });
        self.value.update(cx, |input, cx| input.set_text(text, cx));
        self.targets = rule.map_or_default(|rule| rule.targets.iter().cloned().collect());
        self.tags = rule.map_or_default(|rule| rule.tags.iter().copied().collect());
        if let Some(when) = when {
            self.when = when;
        }
        // An old rule can have a condition that is not to be met any more.
        if (self.settle_when() || !known) && rule.is_some() {
            self.problem = Some(t!("project.rule_never").into_owned());
        }
    }

    /// Takes the first condition if the one it has is not among them. Whether it was not.
    fn settle_when(&mut self) -> bool {
        let conditions = self.conditions();
        if conditions.iter().any(|(_, _, when)| self.is_when(when)) {
            return false;
        }
        if let Some((_, _, first)) = conditions.into_iter().next() {
            self.when = first;
        }
        true
    }

    /// Whether the condition of `rule` can no longer be met: the step has other answers now.
    fn never(&self, rule: &StepRule) -> bool {
        self.answer
            .is_some_and(|answer| !arke_project::can_match(answer, rule))
            || self.lost_cell(rule)
    }

    /// Whether a rule is being written that is not among the others yet.
    fn begun(&self, cx: &App) -> bool {
        self.editing.is_some()
            || !self.targets.is_empty()
            || !self.tags.is_empty()
            || self.begun_tables(cx)
            || (self.wants_text() && !self.value.read(cx).text().trim().is_empty())
    }

    /// Whether saving has to take the rule being written along, or tell what it lacks: also one
    /// that only got its condition, for the parts it was opened with or as all that was done.
    fn begun_to_save(&self, cx: &App) -> bool {
        self.begun(cx) || (self.chosen && (!self.spots.is_empty() || self.rules == self.was))
    }

    /// Takes up a rule to change it, after the one being written has its place.
    fn change(&mut self, ix: usize, cx: &mut App) {
        if self.editing == Some(ix) || (self.begun(cx) && !self.add(cx)) {
            return;
        }
        if let Some(rule) = self.rules.get(ix).cloned() {
            self.editing = Some(ix);
            self.fill(Some(&rule), cx);
        }
    }

    /// Puts the rule being written among the others. `false` if something is missing in it.
    fn add(&mut self, cx: &mut App) -> bool {
        match self.written(cx) {
            Ok((when, cell)) => {
                self.put(when, cell, cx);
                true
            }
            Err(problem) => {
                self.problem = Some(problem);
                false
            }
        }
    }

    /// The condition of the rule being written, and the cell it goes by. What is missing in the
    /// rule, if something is.
    fn written(&mut self, cx: &mut App) -> Result<(RuleWhen, Option<CellId>), String> {
        self.take_spot(cx)?;
        let cell = self.written_cell(cx)?;
        if self.targets.is_empty() && self.tags.is_empty() && self.spots.is_empty() {
            return Err(t!("project.rule_need_target").into_owned());
        }
        if cell.is_none() && self.spots.iter().any(|spot| spot.step == self.source) {
            return Err(t!("table.rule_needs_cell").into_owned());
        }
        if !self.wants_text() {
            return Ok((self.when.clone(), cell));
        }
        let text = self.value.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return Err(t!("project.rule_need_value").into_owned());
        }
        let when = if cell.is_some() {
            cells::when_cell(&self.when, &text, &self.tables.style)?
        } else if matches!(self.when, RuleWhen::Contains(_)) {
            RuleWhen::Contains(text)
        } else {
            RuleWhen::Equals(text)
        };
        Ok((when, cell))
    }

    /// Puts the rule being written among the others.
    fn put(&mut self, when: RuleWhen, cell: Option<CellId>, cx: &mut App) {
        let held = self.editing.take().filter(|ix| *ix < self.rules.len());
        let mut targets: Vec<String> = self.targets.iter().cloned().collect();
        targets.sort_unstable();
        let mut tags: Vec<u64> = self.tags.iter().copied().collect();
        tags.sort_unstable();
        let rule = StepRule {
            // A new one gets its id when it is saved.
            id: held.map_or_default(|ix| self.rules[ix].id.clone()),
            when,
            targets,
            tags,
            cell,
            spots: self.spots.iter().cloned().collect(),
        };
        match held {
            Some(ix) => self.rules[ix] = rule,
            None => self.rules.push(rule),
        }
        self.fill(None, cx);
    }

    fn remove(&mut self, ix: usize, cx: &mut App) {
        if ix >= self.rules.len() {
            return;
        }
        self.rules.remove(ix);
        match self.editing {
            Some(held) if held == ix => {
                self.editing = None;
                self.fill(None, cx);
            }
            Some(held) if held > ix => self.editing = Some(held - 1),
            _ => {}
        }
    }
}

/// The condition that a step was answered with this choice.
fn choice_when(choice: &str) -> RuleWhen {
    match choice {
        "yes" => RuleWhen::Yes,
        "no" => RuleWhen::No,
        "na" => RuleWhen::Na,
        other => RuleWhen::Equals(other.to_owned()),
    }
}

/// A verdict on the project, kept because each frame asks for it.
struct Found {
    /// The checklists by their numbers, and their tags.
    made_of: (Vec<Option<u64>>, Vec<Vec<u64>>),
    /// The open one, with what is typed there.
    open: Option<Checklist>,
    /// Whether circles were asked for.
    authoring: bool,
    /// When it was made, if a rule goes by a formula that asks for the time.
    minute: Option<u64>,
    verdict: Verdict,
    ruled: HashSet<String>,
    circles: usize,
}

impl Found {
    /// Whether it was made of the same.
    fn is_of(&self, wanted: &Wanted<'_>) -> bool {
        self.authoring == wanted.authoring
            && self.minute.is_none_or(|minute| minute == this_minute())
            && self.made_of == wanted.made_of
            && self.open.as_ref() == wanted.open
    }
}

/// What a verdict is asked for: see [`Found`].
struct Wanted<'a> {
    made_of: (Vec<Option<u64>>, Vec<Vec<u64>>),
    open: Option<&'a Checklist>,
    authoring: bool,
}

/// The minute it is now, counted from 1970.
pub(super) fn this_minute() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs() / 60)
}

/// The last two verdicts, the newest first: while something is typed, the one on what is saved is
/// asked for as well.
#[derive(Default)]
pub(super) struct LastFound {
    held: RefCell<Vec<Rc<Found>>>,
    /// How many were made so far.
    #[cfg(test)]
    made: std::cell::Cell<usize>,
}

#[cfg(test)]
impl LastFound {
    pub(super) const fn made(&self) -> usize {
        self.made.get()
    }
}

/// Takes out of the open checklist what no rule goes by: a comment is typed without the project
/// being judged again for each of its letters.
fn for_rules(mut list: Checklist) -> Checklist {
    list.revision = 0;
    for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
        step.answer = Answer {
            value: step.answer.value.take(),
            complete: step.answer.complete,
            ..Answer::default()
        };
    }
    list
}

/// What the answers as typed so far come to in the whole project.
pub(super) struct Judged {
    /// Has the steps and groups of the open checklist that rules act on, and how many circles of
    /// rules that hide each other there are. The latter in author mode only.
    found: Rc<Found>,
    /// What the open checklist shows.
    shown: Shown,

    /// Hidden files, folders and checklists, with all that is in a hidden folder.
    items: HashSet<PathBuf>,
    pub(super) any_complete: bool,
}

impl Judged {
    pub(super) fn shows_step(&self, id: &str) -> bool {
        self.shown.steps.contains(id)
    }

    pub(super) fn shows_group(&self, id: &str) -> bool {
        self.shown.groups.contains(id)
    }

    pub(super) fn hides_item(&self, path: &Path) -> bool {
        self.items.contains(path)
    }

    pub(super) const fn hidden_items(&self) -> &HashSet<PathBuf> {
        &self.items
    }

    /// Whether the rules hide this step, of any checklist.
    pub(super) fn hides_step(&self, id: &str) -> bool {
        !self.found.verdict.shows_step(id)
    }

    pub(super) fn circles(&self) -> usize {
        self.found.circles
    }

    /// What the rules hide in tables.
    pub(super) fn cells(&self) -> &Hidden {
        self.found.verdict.cells()
    }
}

/// The words of a mark, put together when they are asked for.
pub(super) type MarkTip = Box<dyn Fn(&App) -> SharedString>;

/// The projects open now, with whether hidden items are listed all the same. The preview, which
/// knows only its file, asks here.
fn shows_all() -> &'static Mutex<HashMap<PathBuf, bool>> {
    static SHOWS: OnceLock<Mutex<HashMap<PathBuf, bool>>> = OnceLock::new();
    SHOWS.get_or_init(Mutex::default)
}

/// The project at `root` was left: its setting counts again.
pub(super) fn forget_shows_all(root: &Path) {
    shows_all().lock().remove(root);
}

/// What the checklist at `path` shows, judged with the others in its project as they are on disk.
/// `None` if nothing is to be left out. Disk I/O: call off the UI thread.
pub(super) fn shown_on_disk(path: &Path, list: &Checklist) -> Option<Shown> {
    let root = arke_project::find_project_root(path)?;
    let state = arke_project::load_project(&root).ok()?.state;
    // What was chosen on the project's page goes before the setting it starts from.
    let chosen = shows_all().lock().get(&root).copied();
    if chosen.unwrap_or(!state.policies.hide_skipped) {
        return None;
    }
    let lists = super::library::with_trials(arke_project::list_checklists(&root));
    Some(verdict_of(&root, &state, &lists).shown(list))
}

/// What the rules in `lists`, all the checklists of the project at `root`, hide.
pub(super) fn verdict_of(
    root: &Path,
    state: &arke_project::ProjectState,
    lists: &[(PathBuf, Checklist)],
) -> Verdict {
    let tags: Vec<Vec<u64>> = lists
        .iter()
        .map(|(path, _)| arke_project::tags_over(root, &state.file_tags, path))
        .collect();
    let placed: Vec<Placed<'_>> = lists
        .iter()
        .zip(&tags)
        .map(|((_, list), tags)| Placed { list, tags })
        .collect();
    Verdict::of(&placed)
}

/// Takes the hidden items out of `item`.
fn drop_items(item: &mut TreeItem, hidden: &HashSet<PathBuf>) {
    item.children.retain(|child| !hidden.contains(&child.path));
    for child in &mut item.children {
        drop_items(child, hidden);
    }
}

fn all_paths(item: &TreeItem, out: &mut HashSet<PathBuf>) {
    out.insert(item.path.clone());
    for child in &item.children {
        all_paths(child, out);
    }
}

impl ProjectPane {
    /// The open checklist with its answers as typed so far.
    pub(super) fn checklist_with_drafts(&self) -> Option<Checklist> {
        let mut list = self.checklist.clone()?;
        for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
            if let Some(draft) = self.drafts.get(&step.id) {
                step.answer.value.clone_from(&draft.value);
                step.answer.comment.clone_from(&draft.comment);
                step.answer.complete = draft.complete;
            }
        }
        Some(list)
    }

    /// Gives `run` every checklist of the project with its tags, and `open` for the open one.
    fn with_placed<R>(&self, open: Option<&Checklist>, run: impl FnOnce(&[Placed<'_>]) -> R) -> R {
        let open_path = self.checklist_path.as_deref();
        let is_open = |path: &Path| open_path == Some(path);
        let mut lists: Vec<(&Path, &Checklist)> = self
            .lists
            .iter()
            .map(|(path, held)| {
                let open = open.filter(|_| is_open(path));
                (path.as_path(), open.unwrap_or(held))
            })
            .collect();
        if let (Some(path), Some(list)) = (open_path, open)
            && !self.lists.iter().any(|(held, _)| held == path)
        {
            // A second version counts in the place of the first one.
            lists.retain(|(_, held)| held.id != list.id);
            lists.push((path, list));
        }
        let tags: Vec<Vec<u64>> = lists
            .iter()
            .map(|(path, _)| {
                self.project.as_ref().map_or_default(|project| {
                    arke_project::tags_over(&project.root, &project.state.file_tags, path)
                })
            })
            .collect();
        let placed: Vec<Placed<'_>> = lists
            .iter()
            .zip(&tags)
            .map(|((_, list), tags)| Placed { list, tags })
            .collect();
        run(&placed)
    }

    pub(super) fn verdict_with(&self, open: Option<&Checklist>) -> Verdict {
        self.with_placed(open, Verdict::of)
    }

    /// Whether the answers not saved yet hide or show something.
    pub(super) fn drafts_change_what_shows(&self) -> bool {
        let saved = self.found(self.checklist.clone().map(for_rules).as_ref());
        let now = self.found(self.checklist_with_drafts().map(for_rules).as_ref());
        now.verdict != saved.verdict
    }

    pub(super) fn judge(&self) -> Judged {
        let open = self.checklist_with_drafts().map(for_rules);
        let found = self.found(open.as_ref());
        let steps = open.iter().flat_map(|list| &list.groups);
        Judged {
            shown: open
                .as_ref()
                .map_or_default(|list| found.verdict.shown(list)),
            any_complete: steps
                .flat_map(|group| &group.steps)
                .any(|step| step.answer.complete),
            items: self.hidden_items(&found.verdict),
            found,
        }
    }

    /// What the rules come to with `open`, which is as [`for_rules`] leaves it. Only worked out anew
    /// if something is different.
    fn found(&self, open: Option<&Checklist>) -> Rc<Found> {
        let numbers = self.lists.numbers(open.and(self.checklist_path.as_deref()));
        self.with_placed(open, |lists| {
            let tags = lists.iter().map(|placed| placed.tags.to_vec()).collect();
            let wanted = Wanted {
                made_of: (numbers, tags),
                open,
                authoring: self.in_author_mode(),
            };
            let mut last = self.last_found.held.borrow_mut();
            if let Some(at) = last.iter().position(|held| held.is_of(&wanted)) {
                last[..=at].rotate_right(1);
                return Rc::clone(&last[0]);
            }
            #[cfg(test)]
            self.last_found.made.update(|made| made + 1);
            // Not that of the minute it ends in.
            let minute = this_minute();
            let (verdict, by_time) = Verdict::of_now(lists);
            let authoring = wanted.authoring;
            let found = Rc::new(Found {
                made_of: wanted.made_of,
                open: open.cloned(),
                authoring,
                minute: by_time.then_some(minute),
                verdict,
                ruled: open.map_or_default(|open| arke_project::ruled(lists, open)),
                circles: if authoring {
                    arke_project::circles(lists, None).len()
                } else {
                    0
                },
            });
            last.insert(0, Rc::clone(&found));
            last.truncate(2);
            found
        })
    }

    /// What was judged for the frame being drawn, or is judged now.
    pub(super) fn judged(&self) -> Rc<Judged> {
        self.judged.clone().unwrap_or_else(|| Rc::new(self.judge()))
    }

    fn hidden_items(&self, verdict: &Verdict) -> HashSet<PathBuf> {
        let mut out = HashSet::new();
        if let (Some(tree), Some(project)) = (&self.tree, &self.project)
            && verdict.hides_items()
        {
            let lists: HashMap<&Path, &str> = self
                .lists
                .iter()
                .map(|(path, list)| (path.as_path(), list.id.as_str()))
                .collect();
            let tagged = |path: &Path| {
                let tags = project.state.file_tags.get(&item_key(&project.root, path));
                tags.is_some_and(|tags| verdict.hides_tagged(tags))
            };
            let hides_list = |path: &Path| Some(verdict.hides_list(lists.get(path)?));
            for child in &tree.children {
                gather_hidden(child, false, &tagged, &hides_list, &mut out);
            }
        }
        out
    }

    /// Leaves out of `tree` what the rules hide, unless all is to be seen.
    pub(super) fn drop_hidden(&self, tree: &mut TreeItem) {
        if self.show_all_steps {
            return;
        }
        let judged = self.judged();
        if !judged.items.is_empty() {
            drop_items(tree, &judged.items);
        }
    }

    /// Lists what the rules hide too, or leaves it out.
    pub(super) fn show_all(&mut self, all: bool) {
        self.show_all_steps = all;
        self.preview_again = true;
    }

    /// Says what this page leaves out, before the preview reads a file for it: another
    /// tab of the project may list more, or less.
    pub(super) fn tell_preview(&self) {
        if let Some(root) = self.project_folder() {
            shows_all().lock().insert(root, self.show_all_steps);
        }
    }

    /// How many items in the folder at `path` the rules keep out of sight now.
    pub(super) fn hidden_inside(&self, paths: &[PathBuf]) -> usize {
        if self.show_all_steps {
            return 0;
        }
        let judged = self.judged();
        let inside = |item: &&PathBuf| {
            let mut paths = paths.iter();
            paths.any(|path| *item != path && item.starts_with(path))
        };
        judged.items.iter().filter(inside).count()
    }

    /// The same in words, if there are any.
    pub(super) fn hidden_inside_line(&self, paths: &[PathBuf]) -> Option<AnyElement> {
        let count = self.hidden_inside(paths);
        (count > 0).then(|| {
            div()
                .debug_selector(|| "hidden-inside".to_owned())
                .child(small_line(
                    t!("project.hidden_inside", count = count).into_owned(),
                ))
                .into_any_element()
        })
    }

    /// Who signed the items at `paths` or anything in them.
    pub(super) fn signed_by(&self, paths: &[PathBuf]) -> Vec<String> {
        let Some(project) = self.project.as_ref() else {
            return Vec::new();
        };
        let keys = paths.iter().map(|path| item_key(&project.root, path));
        let keys: Vec<String> = keys.collect();
        let here = |held: &&String| {
            keys.iter().any(|key| {
                let inside = held.strip_prefix(key);
                inside.is_some_and(|inside| inside.is_empty() || inside.starts_with('/'))
            })
        };
        let mut names: Vec<String> = Vec::new();
        for held in self.signoffs.keys().filter(here) {
            for mark in &self.signoffs[held] {
                let name = format!("{} ({})", mark.name, mark.initials);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }

    /// The same in words, if anybody did: these sign-offs are deleted with it.
    pub(super) fn signed_by_line(&self, paths: &[PathBuf]) -> Option<AnyElement> {
        let mut names = self.signed_by(paths);
        if names.len() > NAMES_TOLD {
            names.truncate(NAMES_TOLD);
            names.push("…".to_owned());
        }
        (!names.is_empty()).then(|| {
            div()
                .debug_selector(|| "signed-inside".to_owned())
                .child(small_line(
                    t!("project.delete_signed", who = names.join(", ")).into_owned(),
                ))
                .into_any_element()
        })
    }

    /// Whether the rules keep `path` out of sight now.
    pub(super) fn out_of_sight(&self, path: &Path) -> bool {
        !self.show_all_steps && self.judged().hides_item(path)
    }

    /// Lets go of a selected item that was hidden meanwhile: a command must not reach what nobody
    /// can see. The open checklist stays, even if one of its own answers hid it.
    pub(super) fn leave_hidden_item(&mut self) {
        let hidden = self.selected.as_ref().is_some_and(|path| {
            self.checklist_path.as_ref() != Some(path) && self.out_of_sight(path)
        });
        if hidden {
            self.selected = None;
            self.presented = None;
        }
    }

    /// The selected steps that are listed, in order.
    pub(super) fn picked_steps(&self) -> Vec<String> {
        let mut order = self.step_order();
        order.retain(|id| self.selected_steps.contains(id));
        order
    }

    fn mark_tip(cx: &Context<Self>, id: &str, say: fn(&Self, &str) -> String) -> MarkTip {
        let (pane, id) = (cx.entity().downgrade(), id.to_owned());
        Box::new(move |cx| {
            pane.upgrade()
                .map_or_default(|pane| say(pane.read(cx), &id))
                .into()
        })
    }

    /// The mark of a step or group that has rules, or that rules act on.
    pub(super) fn rule_mark(
        &self,
        id: &str,
        has_rules: bool,
        cx: &Context<Self>,
    ) -> Option<(Icon, gpui::Rgba, MarkTip)> {
        if has_rules {
            let tip = Self::mark_tip(cx, id, Self::own_rules_text);
            return Some((Icon::Rule, theme::signal(), tip));
        }
        self.judged().found.ruled.contains(id).then(|| {
            let tip = Self::mark_tip(cx, id, Self::acting_rules_text);
            (Icon::RuleTarget, theme::text_muted(), tip)
        })
    }

    /// The mark of a step or group that is hidden and listed all the same.
    pub(super) fn hidden_mark(
        id: &str,
        shown: bool,
        cx: &Context<Self>,
    ) -> Option<(Icon, gpui::Rgba, MarkTip)> {
        (!shown).then(|| {
            let tip = Self::mark_tip(cx, id, Self::hidden_text);
            (Icon::EyeOff, theme::text_muted(), tip)
        })
    }

    fn own_rules_text(&self, id: &str) -> String {
        let rules = self.checklist.as_ref().and_then(|list| {
            list.groups.iter().find_map(|group| {
                if group.id == id {
                    return Some(&group.rules);
                }
                let step = group.steps.iter().find(|step| step.id == id)?;
                Some(&step.rules)
            })
        });
        let step = self.checklist.as_ref().and_then(|list| list.step(id));
        let mut lines = Vec::new();
        for rule in rules.into_iter().flatten() {
            lines.push(self.rule_line(rule, None));
            if step.is_some_and(|step| !arke_project::can_match(step.answer_type, rule)) {
                lines.push(t!("project.rule_never").into_owned());
            }
        }
        lines.join("\n")
    }

    fn acting_rules_text(&self, id: &str) -> String {
        self.reason_lines(id, |reason| {
            let (list, step) = self.names(reason.list, reason.group, reason.step);
            let rule = self.rule_line(reason.rule, Some(reason.list));
            Some(format!("{list} / {step}: {rule}"))
        })
        .unwrap_or_else(|| t!("project.rule_affected").into_owned())
    }

    fn hidden_text(&self, id: &str) -> String {
        self.reason_lines(id, |reason| reason.hides.then(|| self.hidden_line(reason)))
            .unwrap_or_else(|| t!("project.step_hidden").into_owned())
    }

    /// Where the rule that hides something is, and what it says.
    fn hidden_line(&self, reason: &Reason<'_>) -> String {
        let (list, step) = self.names(reason.list, reason.group, reason.step);
        let from = t!("project.step_hidden_by", list = list, step = step);
        let rule = self.rule_line(reason.rule, Some(reason.list));
        format!("{from}\n{rule}")
    }

    /// The mark of a file, folder or checklist that is hidden, and why it is.
    pub(super) fn hidden_item_mark(path: &Path, cx: &Context<Self>) -> (Icon, gpui::Rgba, MarkTip) {
        let (pane, path) = (cx.entity().downgrade(), path.to_path_buf());
        let tip = Box::new(move |cx: &App| {
            pane.upgrade()
                .map_or_default(|pane| pane.read(cx).hidden_item_text(&path))
                .into()
        });
        (Icon::EyeOff, theme::text_muted(), tip)
    }

    fn hidden_item_text(&self, path: &Path) -> String {
        let Some(project) = &self.project else {
            return String::new();
        };
        let tags = arke_project::tags_over(&project.root, &project.state.file_tags, path);
        let own = self.lists.iter().find(|(held, _)| held == path);
        let own = own.map(|(_, list)| list.id.as_str());
        let open = self.checklist_with_drafts();
        let mut lines: Vec<String> = self.with_placed(open.as_ref(), |lists| {
            let verdict = Verdict::of(lists);
            let reasons = arke_project::reasons_for_tags(lists, &verdict, &tags, own);
            let lines = reasons.iter().map(|reason| self.hidden_line(reason));
            lines.collect()
        });
        let mut said = HashSet::new();
        lines.retain(|line| said.insert(line.clone()));
        if lines.is_empty() {
            return t!("project.step_hidden").into_owned();
        }
        lines.join("\n")
    }

    /// What `say` makes of each rule that acts on the step or group, a line each.
    fn reason_lines(
        &self,
        id: &str,
        say: impl Fn(&Reason<'_>) -> Option<String>,
    ) -> Option<String> {
        let open = self.checklist_with_drafts();
        let mut lines: Vec<String> = self.with_placed(open.as_ref(), |lists| {
            let verdict = Verdict::of(lists);
            let reasons = arke_project::reasons(lists, &verdict, id);
            reasons.iter().filter_map(say).collect()
        });
        let mut said = HashSet::new();
        lines.retain(|line| said.insert(line.clone()));
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// The checklist a rule is in, and the step or group whose rule it is.
    fn names(&self, list: &Checklist, group: &Group, step: Option<&Step>) -> (String, String) {
        let step = match step {
            Some(step) if step.code.trim().is_empty() => step.text.clone(),
            Some(step) => step.code.clone(),
            None => group.title.clone(),
        };
        let path = self
            .lists
            .iter()
            .find(|(_, held)| held.id == list.id)
            .map(|(path, _)| path)
            .or(self.checklist_path.as_ref());
        let list = path.map_or_else(|| list.title.clone(), |path| list_label(path, &list.title));
        (list, step)
    }

    /// The circles of rules that hide each other, with `open` for the open checklist: each as a line
    /// for every rule in it. With `about`, only those with rules of this step or group.
    fn circle_lines(&self, open: Option<&Checklist>, about: Option<&str>) -> Vec<Vec<String>> {
        self.with_placed(open, |lists| {
            let circles = arke_project::circles(lists, about).into_iter();
            circles
                .map(|circle| {
                    let next = circle.iter().skip(1).chain(&circle[..1]);
                    let lines = circle.iter().zip(next).enumerate();
                    lines
                        .map(|(ix, (link, next))| {
                            let from = self.full_name(link);
                            let to = self.full_name(next);
                            let rules: Vec<String> = link
                                .rules
                                .iter()
                                .map(|rule| self.rule_line(rule, Some(link.list)))
                                .collect();
                            let rule = rules.join("; ");
                            let line = t!(
                                "project.rule_circle_line",
                                from = from,
                                to = to,
                                rule = rule
                            );
                            format!("{}. {line}", ix + 1)
                        })
                        .collect()
                })
                .collect()
        })
    }

    /// The checklist, code and text of the step whose rule it is, or the title of the group.
    fn full_name(&self, link: &CircleLink<'_>) -> String {
        let (list, _) = self.names(link.list, link.group, link.step);
        quoted_name(&list, link.group, link.step)
    }

    /// Looks for circles again after the rules in the dialog changed.
    fn check_rule_circles(&mut self) {
        let (Some(edit), Some(mut list)) = (&self.rule_edit, self.checklist.clone()) else {
            return;
        };
        for group in &mut list.groups {
            if group.id == edit.source {
                group.rules.clone_from(&edit.rules);
            }
            for step in &mut group.steps {
                if step.id == edit.source {
                    step.rules.clone_from(&edit.rules);
                }
            }
        }
        let circles = self.circle_lines(Some(&list), Some(&edit.source));
        if let Some(edit) = &mut self.rule_edit {
            edit.circles = circles;
        }
    }

    /// The alert in the bar that rules hide each other in a circle.
    pub(super) fn circle_alert(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let count = if self.authoring(cx) {
            self.judged().circles()
        } else {
            0
        };
        (count > 0).then(|| {
            let pane = cx.entity().downgrade();
            let label = t!("project.rule_circles", count = count).into_owned();
            div()
                .debug_selector(|| "bar-rule-circles".to_owned())
                .child(
                    Button::new("bar-rule-circles", label)
                        .key_stop()
                        .variant(ButtonVariant::Danger)
                        .size(ButtonSize::Small)
                        .on_click(move |_, _, cx| {
                            let _ = pane.update(cx, |pane, cx| {
                                pane.circles_open = !pane.circles_open;
                                cx.notify();
                            });
                        }),
                )
                .into_any_element()
        })
    }

    /// Every circle of rules in the project, rule by rule.
    pub(super) fn render_circles(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.circles_open || !self.authoring(cx) {
            return None;
        }
        let circles = self.circle_lines(self.checklist.as_ref(), None);
        if circles.is_empty() {
            return None;
        }
        let pane = cx.entity().downgrade();
        let close = Button::new("rule-circles-close", t!("props.close").into_owned())
            .key_stop()
            .on_click(move |_, _, cx| {
                let _ = pane.update(cx, |pane, cx| {
                    pane.circles_open = false;
                    cx.notify();
                });
            });
        let card = spoken::dialog(div().id("rule-circles"), t!("project.step_rules"))
            .debug_selector(|| "rule-circles".to_owned())
            .occlude()
            .w(theme::scaled_px(620.))
            .max_w_full()
            .max_h_full()
            .p(theme::s_16())
            .rounded(theme::r_8())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("rule-circles-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(circle_text(&circles)),
            )
            .child(div().flex().child(close));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }

    /// A rule in words. `of` is the checklist it is in if that may not be the open one: a copy has
    /// tables with the same cells, which can be called something else by now.
    fn rule_line(&self, rule: &StepRule, of: Option<&Checklist>) -> String {
        let Some(list) = of.or(self.checklist.as_ref()) else {
            return String::new();
        };
        let tags = self
            .project
            .as_ref()
            .map_or(&[][..], |project| project.state.tags.as_slice());
        let mut lists = self.lists.iter();
        let path = lists.find(|(_, held)| of.is_some_and(|of| of.id == held.id));
        let path = path.map(|(path, _)| path.as_path());
        let path = path.or(self.checklist_path.as_deref());
        let style = self.tables.numbers();
        rule_line_with(
            rule,
            list,
            path,
            &self.project_steps,
            &self.lists,
            tags,
            &style,
        )
    }

    /// The control in the bar that says whether hidden items are left out, and changes it.
    pub(super) fn visibility_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let label = format!(
            "{}: {}",
            t!("project.step_visibility"),
            if self.show_all_steps {
                t!("project.steps_all")
            } else {
                t!("project.steps_rules")
            }
        );
        let open = self.visibility_menu.is_some();
        div()
            .id("bar-step-visibility")
            .debug_selector(|| "bar-step-visibility".into())
            .a11y_button(label.clone())
            .a11y_open_close(open, cx.entity().downgrade(), move |pane, _, cx| {
                if open {
                    pane.close_menus(cx);
                } else {
                    pane.press_menu_button(MenuButton::Visibility, true, cx);
                }
            })
            .key_stop()
            .relative()
            .child(self.measure_opener(&MenuButton::Visibility))
            .px(theme::s_8())
            .py(theme::s_4())
            .rounded(theme::r_8())
            .cursor_pointer()
            .hover(|s| s.bg(theme::wash()))
            .flex()
            .items_center()
            .gap(theme::s_4())
            .child(
                gpui::svg()
                    .path(Icon::EyeOff.path())
                    .size(theme::scaled_px(14.))
                    .text_color(theme::text_muted()),
            )
            .child(label)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|pane, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    pane.press_menu_button(MenuButton::Visibility, false, cx);
                }),
            )
            .on_click(cx.listener(|pane, event: &ClickEvent, _, cx| {
                // The mouse opened it when it was pressed.
                if matches!(event, ClickEvent::Keyboard(_)) {
                    pane.press_menu_button(MenuButton::Visibility, true, cx);
                }
            }))
    }

    /// Whether the rules hide a file, folder or checklist now.
    pub(super) fn hides_items(&self) -> bool {
        !self.judged().items.is_empty()
    }

    pub(super) fn render_visibility_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.visibility_menu?;
        let row = |id: &'static str, label: String, icon: Icon, all: bool| {
            MenuRow::new(id, label)
                .icon(icon)
                .bold(self.show_all_steps == all)
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.show_all(all);
                    pane.run_search(cx);
                    pane.visibility_menu = None;
                    cx.notify();
                }))
        };
        let menu = div()
            .id("project-visibility-menu")
            .occlude()
            .min_w(theme::scaled_px(220.))
            .py(theme::s_4())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_menu())
            .child(row(
                "steps-all",
                t!("project.steps_all").to_string(),
                Icon::ViewList,
                true,
            ))
            .child(row(
                "steps-rules",
                t!("project.steps_rules").to_string(),
                Icon::Rule,
                false,
            ));
        Some(self.menu_panel(anchored().position(at), spoken::menu(menu), 0))
    }

    /// Opens the dialog on the rules of this step or group.
    pub(super) fn open_rule_edit(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_rule_edit_for(source, Offer::default(), window, cx);
    }

    /// The same, with parts of the step's table picked for a new rule.
    pub(super) fn open_rule_edit_for(
        &mut self,
        source: String,
        offer: Offer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.group_menu = None;
        if self.author_refused(ChecklistRight::RulesTags, cx) {
            return;
        }
        let Some(list) = &self.checklist else {
            return;
        };
        let (answer, rules) = if let Some(step) = list.step(&source) {
            (Some(step.answer_type), step.rules.clone())
        } else if let Some(group) = list.groups.iter().find(|group| group.id == source) {
            (None, group.rules.clone())
        } else {
            return;
        };
        let field = |hint: String, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| TextInput::new(hint, cx).key_stop());
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(&input, window, |pane, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Cancel) {
                    pane.close_rule_edit(window, cx);
                }
            })
            .detach();
            input
        };
        let value = field(t!("project.rule_value").into_owned(), window, cx);
        let find = field(t!("project.rule_find").into_owned(), window, cx);
        let cell = field("B3".to_owned(), window, cx);
        let spot = field(t!("table.rule_part_hint").into_owned(), window, cx);
        cx.observe(&cell, |pane, _, cx| pane.rule_cell_written(cx))
            .detach();
        cx.subscribe(&spot, |pane, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Confirm) {
                pane.add_rule_spot(cx);
            }
        })
        .detach();
        let first = if offer.spots.is_empty() { &find } else { &cell };
        window.focus(&first.read(cx).focus_handle(cx), cx);
        let tables = Tables::new(self.author_book(), self.tables.numbers(), cell, spot, offer);
        let mut edit = RuleEdit {
            source,
            answer,
            was: rules.clone(),
            rules,
            editing: None,
            when: RuleWhen::Complete,
            chosen: false,
            value,
            find,
            targets: HashSet::new(),
            tags: HashSet::new(),
            spots: tables.offer.spots.iter().cloned().collect(),
            tables,
            problem: None,
            circles: Vec::new(),
            saving: false,
        };
        if let Some((_, _, first)) = edit.conditions().into_iter().next() {
            edit.when = first;
        }
        let width = self.rule_width(&edit, window);
        self.open_frame(FrameOf::Rules, width, cx);
        self.rule_edit = Some(edit);
        self.check_rule_circles();
        cx.notify();
    }

    fn close_rule_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rule_edit = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn change_rule(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut RuleEdit, &mut App),
    ) {
        if let Some(edit) = self.rule_edit.as_mut().filter(|edit| !edit.saving) {
            let before = edit.rules.clone();
            change(edit, cx);
            if edit.rules != before {
                self.check_rule_circles();
            }
            cx.notify();
        }
    }

    pub(super) fn render_rule_edit(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let edit = self.rule_edit.as_ref()?;
        let list = self.checklist.as_ref()?;
        let field = |input: &Entity<TextInput>, cx: &mut Context<Self>| {
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            grown_project_field(input, focused, 240., 420., window, cx).w_full()
        };
        let fields = div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .children(self.saved_rule_rows(edit, window, cx))
            .child(look::heading(t!("project.rule_when").to_string()))
            .children(Self::rule_cell_rows(edit, window, cx))
            .child(Self::rule_when_chips(edit, cx))
            .children(edit.wants_text().then(|| {
                div()
                    .debug_selector(|| "rule-value".to_owned())
                    .child(field(&edit.value, cx))
            }))
            .child(look::heading(format!(
                "{}: {}",
                t!("project.rule_action"),
                t!("project.rule_hide")
            )))
            .children(self.rule_spot_rows(edit, window, cx))
            .children(self.rule_tag_rows(edit, cx))
            .child(look::heading(t!("project.rule_targets").to_string()))
            .child(
                div()
                    .debug_selector(|| "rule-find".to_owned())
                    .child(field(&edit.find, cx)),
            )
            .children(self.rule_target_rows(edit, list, window, cx));
        let parts = [
            Self::rule_head(edit, list).into_any_element(),
            fields.into_any_element(),
            Self::rule_foot(edit, cx).into_any_element(),
        ];
        let name = "project-rule-edit";
        let dialog = Self::framed(FrameOf::Rules, &self.rule_frame, name, parts, cx);
        let dialog = spoken::dialog(dialog, t!("project.step_rules"));
        let dialog = dialog.on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                pane.close_rule_edit(window, cx);
            }
        }));
        Some(dialog.into_any_element())
    }

    /// Whose rules these are.
    fn rule_head(edit: &RuleEdit, list: &Checklist) -> gpui::Div {
        let group = list.groups.iter().find(|group| group.id == edit.source);
        let whose = match (list.step(&edit.source), group) {
            (Some(step), _) => Some(look::step_look(&step.code, &step.text, step.answer_type)),
            (None, Some(group)) => Some(look::group_look(&group.title)),
            (None, None) => None,
        };
        div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(look::sign(Icon::Rule))
            .child(
                div()
                    .flex_none()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(t!("project.step_rules").to_string()),
            )
            .children(whose.map(|whose| {
                whose
                    .flex_1()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_color(theme::text_muted())
            }))
    }

    /// What is wrong with the rules, and the buttons.
    fn rule_foot(edit: &RuleEdit, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .children(edit.problem.clone().map(|problem| {
                let line = div()
                    .debug_selector(|| "rule-problem".to_owned())
                    .text_color(theme::danger())
                    .child(problem.clone());
                spoken::said("rule-problem", line, true, problem)
            }))
            .children((!edit.circles.is_empty()).then(|| {
                div()
                    .id("rule-circle")
                    .a11y_live(gpui::Role::Alert, edit.circles.concat().join("\n"))
                    .debug_selector(|| "rule-circle".to_owned())
                    .max_h(theme::scaled_px(180.))
                    .overflow_y_scroll()
                    .child(circle_text(&edit.circles))
            }))
            .child(Self::rule_buttons(!edit.circles.is_empty(), cx))
    }

    fn rule_buttons(circle: bool, cx: &mut Context<Self>) -> gpui::Div {
        let save_label = if circle {
            t!("project.rule_save_anyway")
        } else {
            t!("project.rule_save")
        };
        let pane = cx.entity().downgrade();
        let (add, save, close) = (pane.clone(), pane.clone(), pane);
        let place = |id: &'static str, button: Button| {
            div().debug_selector(move || id.to_owned()).child(button)
        };
        div()
            .flex()
            .flex_wrap()
            .gap(theme::s_8())
            .child(place(
                "rule-add",
                Button::new("rule-add", t!("project.rule_add").to_string())
                    .key_stop()
                    .on_click(move |_, _, cx| {
                        let _ = add.update(cx, |pane, cx| {
                            pane.change_rule(cx, |edit, cx| {
                                edit.add(cx);
                            });
                        });
                    }),
            ))
            .child(place(
                "rule-save",
                Button::new("rule-save", save_label.into_owned())
                    .key_stop()
                    .variant(ButtonVariant::Primary)
                    .on_click(move |_, window, cx| {
                        let _ = save.update(cx, |pane, cx| pane.save_rule_edit(window, cx));
                    }),
            ))
            .child(place(
                "rule-close",
                Button::new("rule-close", t!("project.cancel").to_string())
                    .key_stop()
                    .on_click(move |_, window, cx| {
                        let _ = close.update(cx, |pane, cx| pane.close_rule_edit(window, cx));
                    }),
            ))
    }

    /// The rules so far, each with what changes it and what takes it away.
    fn saved_rule_rows(
        &self,
        edit: &RuleEdit,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let button = |ix: usize,
                      id: &'static str,
                      label: String,
                      run: fn(&mut RuleEdit, usize, &mut App),
                      cx: &mut Context<Self>| {
            let pane = cx.entity().downgrade();
            let id = format!("{id}-{ix}");
            let which = || self.rule_line(&edit.rules[ix], None);
            let button = Button::new(SharedString::from(id.clone()), label.clone())
                .read_as(|| format!("{label}: {}", which()))
                .key_stop()
                .size(ButtonSize::Small)
                .on_click(move |_, _, cx| {
                    let _ = pane.update(cx, |pane, cx| {
                        pane.change_rule(cx, |edit, cx| run(edit, ix, cx));
                    });
                });
            div().debug_selector(move || id).child(button)
        };
        let rows = edit.rules.iter().enumerate().map(|(ix, rule)| {
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .p(theme::s_8())
                .rounded(theme::r_8())
                .border_1()
                .border_color(theme::line())
                .when(edit.editing == Some(ix), |d| {
                    d.bg(theme::signal_wash()).border_color(theme::signal())
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.rule_look(rule, window, cx))
                        .children(edit.never(rule).then(|| {
                            div()
                                .debug_selector(move || format!("rule-never-{ix}"))
                                .text_size(theme::fs_12())
                                .text_color(theme::danger())
                                .child(t!("project.rule_never").into_owned())
                        })),
                )
                .child(button(
                    ix,
                    "rule-change",
                    t!("project.rule_change").into_owned(),
                    RuleEdit::change,
                    cx,
                ))
                .child(button(
                    ix,
                    "rule-remove",
                    t!("project.rule_remove").into_owned(),
                    RuleEdit::remove,
                    cx,
                ))
                .into_any_element()
        });
        rows.collect()
    }

    /// A choice in the dialog, marked if it is `on`.
    fn rule_choice(
        id: String,
        label: String,
        on: bool,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut RuleEdit) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        Self::chip(id, label, on, cx, move |pane, cx| {
            pane.change_rule(cx, |edit, _| pick(edit));
        })
    }

    /// One of a few choices beside each other, marked if it is `on`.
    pub(super) fn chip(
        id: String,
        label: String,
        on: bool,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(SharedString::from(id.clone()))
            .map(|chip| spoken::choice(chip, on, || label.clone()))
            .debug_selector(move || id)
            .px(theme::s_8())
            .py(theme::s_4())
            .rounded(theme::r_8())
            .border_1()
            .border_color(theme::line_strong())
            .cursor_pointer()
            .hover(|d| d.bg(theme::wash()))
            .when(on, |d| {
                d.bg(theme::signal_wash()).border_color(theme::signal())
            })
            .child(label)
            .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| pick(pane, cx)))
    }

    fn rule_when_chips(edit: &RuleEdit, cx: &mut Context<Self>) -> Choices {
        let row = div().flex().flex_wrap().gap(theme::s_4());
        let row = spoken::one_of("rule-when", row, t!("project.rule_when"));
        let mut row = Choices::new(row);
        for (id, label, when) in edit.conditions() {
            let on = edit.is_when(&when);
            let chip = Self::rule_choice(format!("rule-when-{id}"), label, on, cx, move |edit| {
                edit.when = when.clone();
                edit.chosen = true;
            });
            row = row.choice(chip, on);
        }
        row
    }

    fn rule_checkbox(
        id: String,
        label: String,
        look: gpui::Div,
        on: bool,
        cx: &mut Context<Self>,
        set: impl Fn(&mut RuleEdit, bool) + 'static,
    ) -> gpui::Div {
        let pane = cx.entity().downgrade();
        let set = Rc::new(set);
        let boxed = Checkbox::new(SharedString::from(id.clone()), label, on)
            .key_stop()
            .child(look)
            .on_toggle(move |checked, _, cx| {
                let set = Rc::clone(&set);
                let _ = pane.update(cx, |pane, cx| {
                    pane.change_rule(cx, |edit, _| set(edit, checked));
                });
            });
        div().min_w_0().debug_selector(move || id).child(boxed)
    }

    fn rule_tag_rows(&self, edit: &RuleEdit, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tags = self
            .project
            .as_ref()
            .map_or(&[][..], |project| project.state.tags.as_slice());
        let gone = edit
            .tags
            .iter()
            .filter(|id| tags.iter().all(|tag| tag.id != **id))
            .map(|id| {
                let label = t!("project.rule_gone").into_owned();
                (*id, label.clone(), div().child(label))
            });
        let tags: Vec<_> = tags
            .iter()
            .map(|tag| (tag.id, tag.name.clone(), project_tag(tag)))
            .chain(gone)
            .collect();
        if tags.is_empty() {
            return Vec::new();
        }
        let mut row = div()
            .flex()
            .flex_wrap()
            .gap_x(theme::s_16())
            .gap_y(theme::s_8());
        for (id, label, look) in tags {
            let on = edit.tags.contains(&id);
            let set = move |edit: &mut RuleEdit, on| {
                if on {
                    edit.tags.insert(id);
                } else {
                    edit.tags.remove(&id);
                }
            };
            let tag = Self::rule_checkbox(format!("rule-tag-{id}"), label, look, on, cx, set);
            row = row.child(tag);
        }
        let title = look::heading(t!("project.rule_tags").into_owned());
        vec![title.into_any_element(), row.into_any_element()]
    }

    /// The groups and steps a rule can act on, those of the open checklist first. The search
    /// narrows them to those it finds, by their own words or those of the group or checklist they
    /// are in; what is ticked is always listed.
    fn rule_target_rows(
        &self,
        edit: &RuleEdit,
        list: &Checklist,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let needle = edit.find.read(cx).text().trim().to_lowercase();
        let lists = self.placed_lists(list);
        let lists = lists.filter_map(|(path, held)| Some((path?, held)));
        let (mut rows, mut listed, mut left) = (Vec::new(), 0_usize, 0_usize);
        let mut gone = edit.targets.clone();
        for (path, held) in lists {
            let title = list_label(path, &held.title);
            let whole = title.to_lowercase().contains(&needle);
            let mut heading = Some(title);
            for group in &held.groups {
                let all = whole || group.title.to_lowercase().contains(&needle);
                let own = std::iter::once((&group.id, group.title.clone(), None));
                let steps = group
                    .steps
                    .iter()
                    .map(|step| (&step.id, format!("{} {}", step.code, step.text), Some(step)));
                for (id, label, step) in own.chain(steps) {
                    let on = gone.remove(id);
                    let found = all || label.to_lowercase().contains(&needle);
                    if *id == edit.source || !(on || found) {
                        continue;
                    }
                    if !on && listed >= TARGET_ROWS {
                        left += 1;
                        continue;
                    }
                    listed += 1;
                    if let Some(title) = heading.take() {
                        let title = look::list_look(path, title, window, cx);
                        rows.push(title.pt(theme::s_4()).into_any_element());
                    }
                    let target = id.clone();
                    let look = step.map_or_else(
                        || look::group_look(&group.title),
                        |step| look::step_look(&step.code, &step.text, step.answer_type),
                    );
                    let row = Self::rule_checkbox(
                        format!("rule-target-{id}"),
                        label,
                        look,
                        on,
                        cx,
                        move |edit, on| {
                            if on {
                                edit.targets.insert(target.clone());
                            } else {
                                edit.targets.remove(&target);
                            }
                        },
                    );
                    let inner = if step.is_some() { 2. } else { 1. };
                    rows.push(row.pl(theme::s_16() * inner).into_any_element());
                }
            }
        }
        // What was deleted can only be taken out of the rule.
        let mut gone: Vec<String> = gone.into_iter().collect();
        gone.sort_unstable();
        for id in gone {
            let label = t!("project.rule_gone").into_owned();
            let look = div().child(label.clone());
            let row = Self::rule_checkbox(
                format!("rule-target-{id}"),
                label,
                look,
                true,
                cx,
                move |edit, on| {
                    if !on {
                        edit.targets.remove(&id);
                    }
                },
            );
            rows.push(row.into_any_element());
        }
        if left > 0 {
            rows.push(small_line(
                t!("project.rule_more", count = left).into_owned(),
            ));
        }
        rows
    }

    fn save_rule_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.rule_edit.as_mut().filter(|edit| !edit.saving) else {
            return;
        };
        let told = edit.circles.clone();
        cx.notify();
        // A rule that is filled in but was not added to the list yet is meant to be saved too.
        if edit.begun_to_save(cx) && !edit.add(cx) {
            return;
        }
        self.check_rule_circles();
        // A circle is told of before anything is saved; the next press saves it all the same.
        let circles = self.rule_edit.as_ref().map(|edit| &edit.circles);
        if circles.is_some_and(|now| !now.is_empty() && *now != told) {
            return;
        }
        let refused = self.author_refused(ChecklistRight::RulesTags, cx);
        let (Some(edit), Some(path)) = (&mut self.rule_edit, self.checklist_path.clone()) else {
            return;
        };
        if refused {
            edit.problem.clone_from(&self.error);
            return;
        }
        edit.saving = true;
        edit.problem = None;
        let (source, was, rules) = (edit.source.clone(), edit.was.clone(), edit.rules.clone());
        let (group, who) = (edit.answer.is_none(), actor(cx));
        let saving = self.begin_change();
        cx.spawn_in(window, async move |this, cx| {
            let (saved, change) = cx
                .background_spawn({
                    let (path, source) = (path.clone(), source.clone());
                    async move {
                        arke_project::recorded(&path, || {
                            if group {
                                arke_project::set_group_rules(&path, &source, &was, rules, &who)
                            } else {
                                arke_project::set_step_rules(&path, &source, &was, rules, &who)
                            }
                        })
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.end_change(saving.as_ref(), change, ChecklistRight::RulesTags);
                pane.rules_saved(path, &source, saved, window, cx);
            });
        })
        .detach();
    }

    /// Closes the dialog once its rules are saved. What was written stays if they are not.
    fn rules_saved(
        &mut self,
        path: PathBuf,
        source: &str,
        saved: Result<Checklist, arke_project::Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = self.rule_edit.as_mut();
        let edit = edit.filter(|edit| edit.saving && edit.source == source);
        match (saved, edit) {
            (Ok(list), edit) => {
                if edit.is_some() {
                    self.close_rule_edit(window, cx);
                }
                self.show_edited(path, list, window, cx);
            }
            (Err(error), Some(edit)) => {
                edit.saving = false;
                edit.problem = Some(error_text(&error));
            }
            (Err(error), None) => self.error = Some(error_text(&error)),
        }
        cx.notify();
    }
}

fn small_line(text: String) -> AnyElement {
    div()
        .pt(theme::s_8())
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(text)
        .into_any_element()
}

/// Collects what is hidden in `item`. A folder goes with all that is in it, except a checklist that
/// `hides_list` leaves: its own rule hid it.
fn gather_hidden(
    item: &TreeItem,
    above: bool,
    tagged: &impl Fn(&Path) -> bool,
    hides_list: &impl Fn(&Path) -> Option<bool>,
    out: &mut HashSet<PathBuf>,
) -> bool {
    let hidden = above || tagged(&item.path);
    if !item.is_dir {
        let hidden = hides_list(&item.path).unwrap_or(hidden);
        if hidden {
            all_paths(item, out);
        }
        return hidden;
    }
    let mut all = true;
    for child in &item.children {
        all &= gather_hidden(child, hidden, tagged, hides_list, out);
    }
    if hidden && all {
        out.insert(item.path.clone());
    }
    hidden && all
}

/// The checklist, code and text of a step, or the title of the group without one.
fn quoted_name(list: &str, group: &Group, step: Option<&Step>) -> String {
    let mut name = step.map_or_else(
        || group.title.clone(),
        |step| format!("{} {}", step.code, step.text),
    );
    if name.chars().count() > NAME_CHARS {
        name = name.chars().take(NAME_CHARS).chain(['…']).collect();
    }
    format!("“{list} / {}”", name.trim())
}

/// What the step or group `source` of the checklist at `path` is called.
pub(super) fn source_name(lists: &[(PathBuf, Checklist)], path: &Path, source: &str) -> String {
    let list = lists.iter().find(|(held, _)| held == path);
    let found = list.and_then(|(_, list)| {
        let name = list_label(path, &list.title);
        list.groups.iter().find_map(|group| {
            let step = group.steps.iter().find(|step| step.id == source);
            (group.id == source || step.is_some()).then(|| quoted_name(&name, group, step))
        })
    });
    found.unwrap_or_else(|| list_label(path, ""))
}

/// The circles of rules, with what comes of them and what to do.
pub(super) fn circle_text(circles: &[Vec<String>]) -> gpui::Div {
    let mut out = div().flex().flex_col().gap(theme::s_8()).child(
        div()
            .text_color(theme::danger())
            .child(t!("project.rule_circle").into_owned()),
    );
    for circle in circles {
        let lines = circle.iter().map(|line| div().child(line.clone()));
        out = out.child(div().flex().flex_col().gap(theme::s_4()).children(lines));
    }
    out.child(small_line(t!("project.rule_circle_effect").into_owned()))
}

/// The condition of a rule in words, with the cell it goes by.
fn rule_when_line<'a>(
    rule: &StepRule,
    lists: impl Iterator<Item = &'a Checklist>,
    style: &NumberStyle,
) -> String {
    let when = match &rule.when {
        when if rule.cell.is_some() => cells::when_text(when, Some(style)),
        RuleWhen::Equals(value) => {
            // Text that was typed stays as it is, even "no".
            let choice = [arke_project::NO_EXCEPTIONS, arke_project::SEE_COMMENT];
            let value = if choice.contains(&value.as_str()) {
                choice_label(value)
            } else {
                value.clone()
            };
            format!("{} {value}", t!("project.rule_equals"))
        }
        when => cells::when_text(when, None),
    };
    let Some(cell) = &rule.cell else {
        return when;
    };
    let name = cells::cell_name(lists, cell);
    let name = name.unwrap_or_else(|| t!("project.rule_gone").into_owned());
    format!("{name}: {when}")
}

/// What a rule says, in one line.
pub(crate) fn rule_line_with(
    rule: &StepRule,
    list: &Checklist,
    list_path: Option<&Path>,
    steps: &[StepRef],
    lists: &[(PathBuf, Checklist)],
    tags: &[ProjectTag],
    style: &NumberStyle,
) -> String {
    let all = || std::iter::once(list).chain(lists.iter().map(|(_, list)| list));
    let when = rule_when_line(rule, all(), style);
    let action = t!("project.rule_hide");
    let named = |path: Option<&Path>, title: &str| {
        path.map_or_else(|| title.to_owned(), |path| list_label(path, title))
    };
    let group_name = |id: &str| {
        let held = lists
            .iter()
            .map(|(path, list)| (Some(path.as_path()), list));
        std::iter::once((list_path, list))
            .chain(held)
            .find_map(|(path, list)| {
                let group = list.groups.iter().find(|group| group.id == id)?;
                Some(format!("{} · {}", named(path, &list.title), group.title))
            })
    };
    let step_name = |id: &str| {
        let line = |list: String, code: &str, text: &str| format!("{list} · {code} {text}");
        list.step(id)
            .map(|step| line(named(list_path, &list.title), &step.code, &step.text))
            .or_else(|| {
                let step = steps.iter().find(|step| step.step_id == id)?;
                let list = list_label(&step.list_path, &step.list_title);
                Some(line(list, &step.code, &step.text))
            })
    };
    let mut parts: Vec<String> = rule
        .targets
        .iter()
        .map(|id| {
            step_name(id)
                .or_else(|| group_name(id))
                .unwrap_or_else(|| t!("project.rule_gone").into_owned())
        })
        .collect();
    parts.extend(rule.spots.iter().map(|spot| {
        let name = cells::spot_label(all(), &list.id, spot);
        name.unwrap_or_else(|| t!("project.rule_gone").into_owned())
    }));
    for tag in &rule.tags {
        let held = tags.iter().find(|held| held.id == *tag);
        parts.push(held.map_or_else(|| t!("project.rule_gone").into_owned(), super::tag_name));
    }
    format!("{when} → {action}: {}", parts.join(", "))
}

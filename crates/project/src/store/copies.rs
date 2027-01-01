// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! New ids for copied checklists, with their rules following the copies.

use super::tags::next_tag;
use super::{
    Actor, Checklist, Error, Path, PathBuf, ProjectState, ProjectTag, StepRule, load_project,
    new_id, project_target_ids, read_list, stamp_path, write_list,
};
use super::{PROJECT_LOCK, load_writable, lock_shared, write_project_state};
use crate::format::{AnswerValue, RuleWhen, TagLook, TagSource};
use crate::table::{Figure, NumberStyle, Spot, aim_list, by_mother, retag_table, table_tags};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The ids of a set of copied checklists, old to new.
#[derive(Default)]
pub(super) struct NewIds {
    all: HashMap<String, String>,
}

impl NewIds {
    /// Gives `list`'s groups and steps new ids. Its own rules are pointed at them by [`Self::aim`].
    pub(super) fn renew(&mut self, list: &mut Checklist) -> HashMap<String, String> {
        let mut own = HashMap::new();
        let mut renew = |id: &mut String| {
            let next = new_id();
            own.insert(std::mem::replace(id, next.clone()), next);
        };
        for group in &mut list.groups {
            renew(&mut group.id);
            for step in &mut group.steps {
                renew(&mut step.id);
            }
        }
        self.all.extend(own.clone());
        own
    }

    /// Points the rules and formulas of a copy at the copies of what they were about. A target of a
    /// rule that was not copied stays only if it is `known` in the project the copy is in; a
    /// formula says that it is missing.
    pub(super) fn aim(
        &self,
        list: &mut Checklist,
        own: &HashMap<String, String>,
        known: &HashSet<String>,
    ) {
        aim_list(list, &|id| {
            let next = own.get(id).or_else(|| self.all.get(id));
            next.map_or(id, String::as_str).to_owned()
        });
        let aim = |rules: &mut Vec<StepRule>| {
            for rule in rules.iter_mut() {
                rule.id = new_id();
                let here = |target: String| {
                    own.get(&target)
                        .or_else(|| self.all.get(&target))
                        .cloned()
                        .or_else(|| known.contains(&target).then_some(target))
                };
                rule.targets = rule.targets.drain(..).filter_map(here).collect();
                let spots = rule.spots.drain(..);
                rule.spots = spots
                    .filter_map(|spot| {
                        let step = here(spot.step)?;
                        Some(Spot { step, ..spot })
                    })
                    .collect();
            }
            rules.retain(|rule| !rule.is_idle());
        };
        for group in &mut list.groups {
            aim(&mut group.rules);
            for step in &mut group.steps {
                aim(&mut step.rules);
            }
        }
    }
}

/// Gives one checklist new ids, on its own.
pub(super) fn renew_alone(list: &mut Checklist, known: &HashSet<String>) {
    let mut ids = NewIds::default();
    let own = ids.renew(list);
    ids.aim(list, &own, known);
}

/// Has the formulas in `lists`, which are about to be their own, name the project's steps and not
/// the library's that those came from.
pub(super) fn settle_formulas<'a>(lists: impl Iterator<Item = &'a mut Checklist>) {
    let mut lists: Vec<&mut Checklist> = lists.collect();
    let all = by_mother(lists.iter().map(|list| &**list));
    for list in &mut lists {
        let own = by_mother(std::iter::once(&**list));
        aim_list(list, &|id| {
            let here = own.get(id).or_else(|| all.get(id));
            here.map_or(id, String::as_str).to_owned()
        });
    }
}

/// Keeps the tags `keep` has a new id for, and drops the rest. Tag ids mean something only in the
/// project they were made in.
pub(super) fn retag(list: &mut Checklist, keep: &HashMap<u64, u64>) {
    list.tag_source = None;
    let retag = |tags: &mut Vec<u64>| {
        *tags = tags
            .iter()
            .filter_map(|tag| keep.get(tag).copied())
            .collect();
    };
    for group in &mut list.groups {
        retag(&mut group.tags);
        group
            .rules
            .iter_mut()
            .for_each(|rule| retag(&mut rule.tags));
        for step in &mut group.steps {
            retag(&mut step.tags);
            step.rules.iter_mut().for_each(|rule| retag(&mut rule.tags));
            retag_table(step, &|tag| keep.get(&tag).copied());
        }
    }
}

/// Takes these tags out of `list`, with the rules that hide nothing without them. Returns whether
/// it had any.
pub(super) fn drop_tags(list: &mut Checklist, gone: &[u64]) -> bool {
    let used = used_tags(list);
    if !gone.iter().any(|tag| used.contains(tag)) {
        return false;
    }
    let by_these = |rules: &mut Vec<StepRule>| {
        rules.retain(|rule| {
            let had = rule.tags.iter().any(|tag| gone.contains(tag));
            let more = rule.tags.iter().any(|tag| !gone.contains(tag));
            !had || more || !rule.targets.is_empty() || !rule.spots.is_empty()
        });
    };
    for group in &mut list.groups {
        by_these(&mut group.rules);
        for step in &mut group.steps {
            by_these(&mut step.rules);
        }
    }
    let kept = used.into_iter().filter(|tag| !gone.contains(tag));
    let source = list.tag_source.take();
    retag(list, &kept.map(|tag| (tag, tag)).collect());
    list.tag_source = source;
    true
}

/// Whether a table in `list` has tags on its cells, or formulas that go by them.
pub(super) fn has_table_tags(list: &Checklist) -> bool {
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.any(|step| {
        let entries = match &step.answer.value {
            Some(AnswerValue::Table(entries)) => entries.has_tags(),
            _ => false,
        };
        let table = step.table.as_ref();
        table.is_some_and(|table| entries || table.has_tags())
    })
}

/// The tags of one project by the ids that tags of the same name have in another.
pub(super) fn matching_tags(from: &[ProjectTag], to: &[ProjectTag]) -> HashMap<u64, u64> {
    from.iter()
        .filter_map(|tag| {
            to.iter()
                .find(|held| held.name.to_lowercase() == tag.name.to_lowercase())
                .map(|held| (tag.id, held.id))
        })
        .collect()
}

/// The ids of the tags on `list`, in its rules and in its tables.
pub(super) fn used_tags(list: &Checklist) -> BTreeSet<u64> {
    let of_rules = |rules: &[StepRule]| -> Vec<u64> {
        rules.iter().flat_map(|rule| &rule.tags).copied().collect()
    };
    let mut out = BTreeSet::new();
    for group in &list.groups {
        out.extend(&group.tags);
        out.extend(of_rules(&group.rules));
        for step in &group.steps {
            out.extend(&step.tags);
            out.extend(of_rules(&step.rules));
            out.extend(table_tags(step));
        }
    }
    out
}

/// Writes into `list` what its tags are called in the project at `root`, for the day its file is
/// put into another one. Those that were deleted while it was signed or in the bin go.
pub(super) fn name_tags(root: &Path, list: &mut Checklist) {
    if used_tags(list).is_empty() {
        list.tag_source = None;
    } else if let Ok(project) = load_project(root) {
        let source = list.tag_source.as_ref();
        if source.is_none_or(|source| source.project == project.state.id) {
            drop_tags(list, &project.state.retired_tags);
        }
        let used = used_tags(list);
        if used.is_empty() {
            list.tag_source = None;
            return;
        }
        let mut tags = project.state.tags;
        tags.retain(|tag| used.contains(&tag.id));
        let look = |tag: &ProjectTag| TagLook {
            guid: tag.guid.clone(),
            emoji: tag.emoji.clone(),
            color: tag.color,
        };
        list.tag_source = Some(TagSource {
            project: project.state.id,
            looks: tags.iter().map(|tag| (tag.id, look(tag))).collect(),
            names: tags.into_iter().map(|tag| (tag.id, tag.name)).collect(),
        });
    }
}

/// What a tag of a checklist that says it is of the project with this `state` is there.
enum Here {
    /// It has this id now.
    Is(u64),
    /// It was deleted.
    Gone,
    /// It is of a copy of the project folder, which had it later than this one.
    Not,
    /// The checklist says nothing that would tell.
    Unsaid,
}

fn tag_here(source: &TagSource, id: u64, state: &ProjectState) -> Here {
    let guid = source.looks.get(&id).map(|look| &look.guid);
    let Some(guid) = guid.filter(|guid| !guid.is_empty()) else {
        return Here::Unsaid;
    };
    if let Some(tag) = state.tags.iter().find(|tag| tag.guid == *guid) {
        Here::Is(tag.id)
    } else if state.retired_guids.contains(guid) {
        Here::Gone
    } else {
        Here::Not
    }
}

/// The tags of `list` that the project with this `state` lacks, as far as it says what they were
/// where it came from. One that was deleted here is not among them. As for [`take_tags`], those of
/// a file of this project count only if it is `new_here`.
pub(super) fn foreign_tags(
    list: &Checklist,
    state: &ProjectState,
    new_here: bool,
) -> Vec<ProjectTag> {
    let Some(source) = &list.tag_source else {
        return Vec::new();
    };
    let ours = source.project == state.id;
    if ours && !new_here {
        return Vec::new();
    }
    let is_known = |id: u64| match tag_here(source, id, state) {
        Here::Is(_) | Here::Gone => true,
        Here::Not => false,
        Here::Unsaid => {
            state.tags.iter().any(|tag| tag.id == id) || state.retired_tags.contains(&id)
        }
    };
    let used = used_tags(list).into_iter();
    used.filter(|id| !(ours && is_known(*id)))
        .filter_map(|id| {
            let look = source.looks.get(&id).cloned().unwrap_or_default();
            Some(ProjectTag {
                id,
                guid: String::new(),
                name: source.names.get(&id)?.clone(),
                emoji: look.emoji,
                color: look.color,
            })
        })
        .filter(|tag| !has_name(state, tag))
        .collect()
}

fn has_name(state: &ProjectState, tag: &ProjectTag) -> bool {
    let name = tag.name.to_lowercase();
    state
        .tags
        .iter()
        .any(|held| held.name.to_lowercase() == name)
}

/// Adds those of `tags`, from another project, whose names the project with this `state` does not
/// have. Returns whether there were any.
pub(super) fn add_missing(state: &mut ProjectState, tags: &[ProjectTag]) -> bool {
    let before = state.tags.len();
    for tag in tags {
        if !tag.name.trim().is_empty() && !has_name(state, tag) {
            state.tags.push(ProjectTag {
                id: next_tag(state),
                guid: new_id(),
                ..tag.clone()
            });
        }
    }
    state.tags.len() > before
}

/// As [`add_missing`], in the project at `root`. Returns what it has then, if that is something
/// new.
///
/// # Errors
///
/// Fails when the project cannot be written. What came would lose its tags for good now.
pub(super) fn bring_tags(root: &Path, tags: &[ProjectTag]) -> Result<Option<ProjectState>, Error> {
    if tags.is_empty() {
        return Ok(None);
    }
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut state = load_writable(root)?.state;
    if add_missing(&mut state, tags) {
        write_project_state(root, &state)?;
    }
    Ok(Some(state))
}

/// Gives `list` the tags of the project with this `state` in place of those of another project that
/// it came from. `false` if nothing is to change, or it does not say. A project folder that was
/// copied has the same id and can have other tags by now: so the guids count for a file that is
/// `new_here`, or else the names, but not for the project's own, whose tags may have been renamed
/// since.
pub(super) fn take_tags(list: &mut Checklist, state: &ProjectState, new_here: bool) -> bool {
    let used = used_tags(list);
    let Some(source) = &list.tag_source else {
        return false;
    };
    let ours = source.project == state.id;
    if ours && !new_here {
        return false;
    }
    let ids: HashMap<u64, u64> = used
        .iter()
        .filter_map(|&id| {
            let name = source.names.get(&id).map(|name| name.to_lowercase());
            let same = |tag: &&ProjectTag| Some(tag.name.to_lowercase()) == name;
            let named = state.tags.iter().find(same).map(|tag| tag.id);
            let here = if ours {
                tag_here(source, id, state)
            } else {
                Here::Not
            };
            let held = match here {
                Here::Is(id) => Some(id),
                Here::Gone | Here::Not => named,
                Here::Unsaid => named.or(Some(id)),
            };
            Some((id, held?))
        })
        .collect();
    if ours && ids.len() == used.len() && ids.iter().all(|(from, to)| from == to) {
        return false;
    }
    retag(list, &ids);
    for group in &mut list.groups {
        group.rules.retain(|rule| !rule.is_idle());
        for step in &mut group.steps {
            step.rules.retain(|rule| !rule.is_idle());
        }
    }
    true
}

/// Makes these checklists, which may have rules about each other, their own: new ids, no completion
/// marks, and rules that act on the copies. `source_root` is the project they came from, if any.
pub(super) fn reidentify_all(
    root: &Path,
    paths: Vec<PathBuf>,
    source_root: Option<&Path>,
    actor: Option<&Actor>,
) -> Result<(), Error> {
    // One that cannot be read is copied as it is: it has no ids Slide could mix up.
    let mut lists: Vec<(PathBuf, Checklist)> = paths
        .into_iter()
        .filter_map(|path| read_list(&path).ok().map(|list| (path, list)))
        .collect();
    if lists.is_empty() {
        return Ok(());
    }
    let known = project_target_ids(root);
    let mut here = load_project(root).map(|project| project.state).ok();
    let there = source_root
        .filter(|source| *source != root)
        .and_then(|source| load_project(source).ok())
        .map(|project| project.state);
    if source_root != Some(root)
        && let Some(state) = &here
    {
        let all = lists.iter().map(|(_, list)| list);
        let tags: Vec<ProjectTag> = match &there {
            Some(there) => {
                let used: BTreeSet<u64> = all
                    .filter(|list| !is_taken(list, state, there))
                    .flat_map(used_tags)
                    .collect();
                let tags = there.tags.iter();
                tags.filter(|tag| used.contains(&tag.id)).cloned().collect()
            }
            None => all
                .flat_map(|list| foreign_tags(list, state, true))
                .collect(),
        };
        if let Some(state) = bring_tags(root, &tags)? {
            here = Some(state);
        }
    }
    settle_formulas(lists.iter_mut().map(|(_, list)| list));
    let mut ids = NewIds::default();
    let owns: Vec<_> = lists.iter_mut().map(|(_, list)| ids.renew(list)).collect();
    for ((path, list), own) in lists.iter_mut().zip(&owns) {
        list.id = new_id();
        list.revision = 1;
        list.sign_off = None;
        list.library = None;
        list.taken.clear();
        for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
            step.answer.complete = false;
            step.answer.initials = None;
            step.answer.completed_by = None;
            step.answer.completed_at = None;
            step.answer.revision = 0;
        }
        if source_root != Some(root) {
            translate_tags(list, here.as_ref(), there.as_ref());
        }
        if let (Some(here), Some(there)) = (&here, &there) {
            translate_numbers(list, there.numbers.as_ref(), here.numbers.as_ref());
        }
        ids.aim(list, own, &known);
        write_list(root, path, list)?;
        stamp_path(root, path, actor.unwrap_or(&Actor::nobody()));
    }
    Ok(())
}

/// Writes the answers that are numbers as the project does that the copy is in, `here`, and not as
/// the one it is from, `there`: to formulas they are the same numbers then.
fn translate_numbers(
    list: &mut Checklist,
    there: Option<&NumberStyle>,
    here: Option<&NumberStyle>,
) {
    for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
        if let Some(AnswerValue::Text(text)) = &mut step.answer.value {
            translate(text, there, here);
        }
        // What is asked of the answer is written like it.
        for rule in step.rules.iter_mut().filter(|rule| rule.cell.is_none()) {
            if let RuleWhen::Equals(text) = &mut rule.when {
                translate(text, there, here);
            }
        }
    }
}

fn translate(text: &mut String, there: Option<&NumberStyle>, here: Option<&NumberStyle>) {
    if let Some(other) = Figure::answer_rewritten(text, there, here) {
        *text = other;
    }
}

/// Gives a copy the tags of the project `here` that are called as its own are in the project
/// `there`, or as it says itself if that one cannot be asked.
fn translate_tags(list: &mut Checklist, here: Option<&ProjectState>, there: Option<&ProjectState>) {
    let Some(here) = here else {
        return retag(list, &HashMap::new());
    };
    let Some(there) = there else {
        let says = list.tag_source.is_some();
        take_tags(list, here, true);
        if !says {
            retag(list, &HashMap::new());
        }
        return;
    };
    if !is_taken(list, here, there) {
        retag(list, &matching_tags(&there.tags, &here.tags));
    }
}

/// Whether a copy from the project `there` was taken up by someone who watches the folder before
/// it was finished: it has the tags of `here` by now.
fn is_taken(list: &Checklist, here: &ProjectState, there: &ProjectState) -> bool {
    let from = list.tag_source.as_ref().map(|source| &source.project);
    here.id != there.id && from == Some(&here.id)
}

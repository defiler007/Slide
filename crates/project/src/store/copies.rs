// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! New ids for copied checklists, with their rules following the copies.

use super::{
    Actor, BTreeMap, Checklist, Error, Path, PathBuf, ProjectState, ProjectTag, StepRule,
    load_checklist, load_project, new_id, project_target_ids, stamp_path, write_list,
};
use crate::format::TagSource;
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

    /// Points the rules of a copy at the copies of what they were about. A target that was not
    /// copied stays only if it is `known` in the project the copy is in.
    pub(super) fn aim(
        &self,
        list: &mut Checklist,
        own: &HashMap<String, String>,
        known: &HashSet<String>,
    ) {
        let aim = |rules: &mut Vec<StepRule>| {
            for rule in rules.iter_mut() {
                rule.id = new_id();
                rule.targets = rule
                    .targets
                    .drain(..)
                    .filter_map(|target| {
                        own.get(&target)
                            .or_else(|| self.all.get(&target))
                            .cloned()
                            .or_else(|| known.contains(&target).then_some(target))
                    })
                    .collect();
            }
            rules.retain(|rule| !rule.targets.is_empty() || !rule.tags.is_empty());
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
        }
    }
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

/// The ids of the tags on `list` and in its rules.
fn used_tags(list: &Checklist) -> BTreeSet<u64> {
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
        }
    }
    out
}

/// Writes into `list` what its tags are called in the project at `root`, for the day its file is
/// put into another one.
pub(super) fn name_tags(root: &Path, list: &mut Checklist) {
    let used = used_tags(list);
    if used.is_empty() {
        list.tag_source = None;
    } else if let Ok(project) = load_project(root) {
        let tags = project.state.tags.into_iter();
        list.tag_source = Some(TagSource {
            project: project.state.id,
            names: tags
                .filter(|tag| used.contains(&tag.id))
                .map(|tag| (tag.id, tag.name))
                .collect(),
        });
    }
}

/// Gives `list` the tags of the project with this `state` in place of those of another project that
/// it came from. `false` if nothing is to change, or it does not say. A project folder that was
/// copied has the same id and can have other tags by now: so the names count for a file that is
/// `new_here`, but not for the project's own, whose tags may have been renamed since.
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
            let held = state.tags.iter().find(same).map(|tag| tag.id);
            Some((id, held.or_else(|| ours.then_some(id))?))
        })
        .collect();
    if ours && ids.iter().all(|(from, to)| from == to) {
        return false;
    }
    retag(list, &ids);
    let empty = |rule: &StepRule| rule.targets.is_empty() && rule.tags.is_empty();
    for group in &mut list.groups {
        group.rules.retain(|rule| !empty(rule));
        for step in &mut group.steps {
            step.rules.retain(|rule| !empty(rule));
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
        .filter_map(|path| load_checklist(&path).ok().map(|list| (path, list)))
        .collect();
    if lists.is_empty() {
        return Ok(());
    }
    let known = project_target_ids(root);
    let here = load_project(root).map(|project| project.state).ok();
    let there = source_root
        .filter(|source| *source != root)
        .and_then(|source| load_project(source).ok())
        .map(|project| project.state);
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
        ids.aim(list, own, &known);
        write_list(root, path, list)?;
        stamp_path(root, path, actor.unwrap_or(&Actor::nobody()));
    }
    Ok(())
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
    let from = list.tag_source.as_ref().map(|source| &source.project);
    // Taken up by someone who watches the folder before the copy was finished.
    let taken = here.id != there.id && from == Some(&here.id);
    if !taken {
        retag(list, &matching_tags(&there.tags, &here.tags));
    }
}

/// What a checklist asks, without ids, answers or tags: two copies of one library checklist are
/// the same however much of either has been filled in. A rule about nothing in the checklist itself
/// is left out, as an import does.
pub(super) fn outline(list: &Checklist) -> String {
    let places: BTreeMap<&str, String> = list
        .groups
        .iter()
        .enumerate()
        .flat_map(|(g, group)| {
            std::iter::once((group.id.as_str(), format!("{g}"))).chain(
                group
                    .steps
                    .iter()
                    .enumerate()
                    .map(move |(s, step)| (step.id.as_str(), format!("{g}.{s}"))),
            )
        })
        .collect();
    let rules = |rules: &[StepRule]| {
        rules
            .iter()
            .filter_map(|rule| {
                let targets: Vec<&str> = rule
                    .targets
                    .iter()
                    .filter_map(|target| places.get(target.as_str()).map(String::as_str))
                    .collect();
                (!targets.is_empty()).then(|| format!("{:?} {targets:?}", rule.when))
            })
            .collect::<Vec<_>>()
    };
    let groups: Vec<_> = list
        .groups
        .iter()
        .map(|group| {
            let steps: Vec<_> = group
                .steps
                .iter()
                .map(|step| {
                    (
                        &step.code,
                        &step.text,
                        step.answer_type,
                        step.required,
                        rules(&step.rules),
                    )
                })
                .collect();
            (&group.title, rules(&group.rules), steps)
        })
        .collect();
    format!("{:?} {groups:?}", list.title.trim())
}

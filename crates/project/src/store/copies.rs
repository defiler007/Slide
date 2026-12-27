// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! New ids for copied checklists, with their rules following the copies.

use super::{
    Actor, BTreeMap, Checklist, Error, Path, PathBuf, ProjectTag, StepRule, collect_list_paths,
    load_checklist, load_project, new_id, project_target_ids, stamp_path, write_json,
};
use std::collections::{HashMap, HashSet};

/// The ids of a set of copied checklists, old to new.
#[derive(Default)]
pub(super) struct NewIds {
    all: HashMap<String, String>,
}

impl NewIds {
    /// Gives `list`'s groups and steps new ids. Its own rules are pointed at them by [`Self::aim`].
    fn renew(&mut self, list: &mut Checklist) -> HashMap<String, String> {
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
    fn aim(&self, list: &mut Checklist, own: &HashMap<String, String>, known: &HashSet<String>) {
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
                .find(|held| held.name.eq_ignore_ascii_case(&tag.name))
                .map(|held| (tag.id, held.id))
        })
        .collect()
}

/// Makes the checklists in `path` (one, or a folder of them) their own: new ids, no completion
/// marks, and rules that act on the copies. `source_root` is the project they came from, if any.
pub(super) fn reidentify_lists(
    root: &Path,
    path: &Path,
    source_root: Option<&Path>,
    actor: Option<&Actor>,
) -> Result<(), Error> {
    let mut paths = Vec::new();
    collect_list_paths(path, &mut paths);
    reidentify_all(root, paths, source_root, actor)
}

/// [`reidentify_lists`] for these checklists, which may have rules about each other.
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
    let tags = match source_root {
        Some(source) if source == root => None,
        source => {
            let here = load_project(root).map_or_default(|project| project.state.tags);
            let there = source
                .and_then(|source| load_project(source).ok())
                .map_or_default(|project| project.state.tags);
            Some(matching_tags(&there, &here))
        }
    };
    let mut ids = NewIds::default();
    let owns: Vec<_> = lists.iter_mut().map(|(_, list)| ids.renew(list)).collect();
    for ((path, list), own) in lists.iter_mut().zip(&owns) {
        list.id = new_id();
        list.revision = 1;
        list.sign_off = None;
        for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
            step.answer.complete = false;
            step.answer.initials = None;
            step.answer.completed_by = None;
            step.answer.completed_at = None;
            step.answer.revision = 0;
        }
        if let Some(tags) = &tags {
            retag(list, tags);
        }
        ids.aim(list, own, &known);
        write_json(path, list)?;
        stamp_path(root, path, actor.unwrap_or(&Actor::nobody()));
    }
    Ok(())
}

/// What a checklist asks, without ids, answers or tags: two copies of one library checklist are
/// the same however much of either has been filled in.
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
            .map(|rule| {
                let targets: Vec<&str> = rule
                    .targets
                    .iter()
                    .filter_map(|target| places.get(target.as_str()).map(String::as_str))
                    .collect();
                format!("{:?} {:?} {targets:?}", rule.when, rule.action)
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

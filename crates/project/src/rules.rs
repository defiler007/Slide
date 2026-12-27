// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Visibility rules on checklist steps.
//!
//! A step with no Show rule pointing at it starts visible. A Show rule hides its targets until
//! the source step is marked complete and the condition matches. A matching Hide rule hides its
//! targets even if a Show rule also matches. Answer conditions match only on a completed step.
//! The same Show/Hide logic applies to tag ids: a tagged file, checklist or step follows the tags
//! named by rules in any checklist of the project.

use std::collections::HashSet;

use crate::format::{AnswerValue, Checklist, Group, RuleAction, RuleWhen, Step, StepRule};

/// Step ids that the current answers say should be shown.
#[must_use]
pub fn visible_step_ids(list: &Checklist) -> HashSet<String> {
    visible_step_ids_across(list, &[])
}

/// Step ids of `list` that should be shown, including rules from other checklists.
#[must_use]
pub fn visible_step_ids_across(list: &Checklist, others: &[Checklist]) -> HashSet<String> {
    shown_across(list, others).steps
}

/// Ids of what a checklist shows for the current answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Groups. One whose steps are all hidden is hidden too: its heading would say nothing.
    pub groups: HashSet<String>,
    /// Steps. A hidden group hides every step in it.
    pub steps: HashSet<String>,
}

/// What `list` shows, including rules from other checklists.
#[must_use]
pub fn shown_across(list: &Checklist, others: &[Checklist]) -> Shown {
    let mut hidden = HashSet::new();
    for rules in project_rules(list, others) {
        for rule in rules {
            if rule.action == RuleAction::Show {
                hidden.extend(rule.targets.iter().cloned());
            }
        }
    }
    for (rules, matched) in project_rule_matches(list, others) {
        for rule in rules {
            if rule.action != RuleAction::Show || !matched(rule) {
                continue;
            }
            for target in &rule.targets {
                hidden.remove(target);
            }
        }
    }
    for (rules, matched) in project_rule_matches(list, others) {
        for rule in rules {
            if rule.action != RuleAction::Hide || !matched(rule) {
                continue;
            }
            hidden.extend(rule.targets.iter().cloned());
        }
    }
    let hidden_tags = hidden_tag_ids_across(list, others);
    let mut shown = Shown::default();
    for group in &list.groups {
        let group_hidden =
            hidden.contains(&group.id) || group.tags.iter().any(|tag| hidden_tags.contains(tag));
        if group_hidden {
            continue;
        }
        let mut any = group.steps.is_empty();
        for step in &group.steps {
            if !hidden.contains(&step.id) && !step_hidden_by_tags(step, &hidden_tags) {
                any = true;
                shown.steps.insert(step.id.clone());
            }
        }
        if any {
            shown.groups.insert(group.id.clone());
        }
    }
    shown
}

/// Ids of the steps and groups that rules in `list` or `others` name as targets.
#[must_use]
pub fn rule_targets_across(list: &Checklist, others: &[Checklist]) -> HashSet<String> {
    project_rules(list, others)
        .flatten()
        .flat_map(|rule| rule.targets.iter().cloned())
        .collect()
}

/// Whether `step_id` should be shown for the current answers.
#[must_use]
pub fn step_is_visible(list: &Checklist, step_id: &str) -> bool {
    visible_step_ids(list).contains(step_id)
}

/// Whether this step has rules of its own.
#[must_use]
pub fn step_has_rules(step: &Step) -> bool {
    !step.rules.is_empty()
}

/// Whether another step's rules name this step as a target.
#[must_use]
pub fn step_is_affected(list: &Checklist, step_id: &str) -> bool {
    step_is_affected_across(list, &[], step_id)
}

/// Whether rules in `list` or `others` name this step as a target.
#[must_use]
pub fn step_is_affected_across(list: &Checklist, others: &[Checklist], step_id: &str) -> bool {
    project_rules(list, others).any(|rules| {
        rules
            .iter()
            .any(|rule| rule.targets.iter().any(|target| target == step_id))
    })
}

/// Whether changing this step can change which steps are shown.
#[must_use]
pub fn change_affects_visibility(list: &Checklist, step_id: &str) -> bool {
    change_affects_visibility_across(list, &[], step_id)
}

/// Whether changing this step can change visibility in this checklist or another.
#[must_use]
pub fn change_affects_visibility_across(
    list: &Checklist,
    others: &[Checklist],
    step_id: &str,
) -> bool {
    list.step(step_id).is_some_and(step_has_rules) || step_is_affected_across(list, others, step_id)
}

/// Rules that name `step_id` as a target, with the source step.
#[must_use]
pub fn rules_affecting<'a>(list: &'a Checklist, step_id: &str) -> Vec<(&'a Step, &'a StepRule)> {
    rules_affecting_across(list, &[], step_id)
}

/// Rules in `list` or `others` that name `step_id` as a target.
#[must_use]
pub fn rules_affecting_across<'a>(
    list: &'a Checklist,
    others: &'a [Checklist],
    step_id: &str,
) -> Vec<(&'a Step, &'a StepRule)> {
    let mut out = Vec::new();
    for step in project_steps(list, others) {
        for rule in &step.rules {
            if rule.targets.iter().any(|target| target == step_id) {
                out.push((step, rule));
            }
        }
    }
    out
}

/// Whether a group should be shown. A hidden group hides every step in it, and a group whose
/// steps are all hidden is hidden too.
#[must_use]
pub fn group_is_visible_across(list: &Checklist, others: &[Checklist], group_id: &str) -> bool {
    shown_across(list, others).groups.contains(group_id)
}

/// Tag ids that the current answers say should be hidden.
#[must_use]
pub fn hidden_tag_ids(lists: &[Checklist]) -> HashSet<u64> {
    let mut hidden = HashSet::new();
    if let Some((first, rest)) = lists.split_first() {
        hidden = hidden_tag_ids_across(first, rest);
    }
    hidden
}

fn hidden_tag_ids_across(list: &Checklist, others: &[Checklist]) -> HashSet<u64> {
    let mut hidden = HashSet::new();
    for (rules, _) in project_rule_matches(list, others) {
        for rule in rules {
            if rule.action == RuleAction::Show {
                hidden.extend(rule.tags.iter().copied());
            }
        }
    }
    for (rules, matched) in project_rule_matches(list, others) {
        for rule in rules {
            if rule.action != RuleAction::Show || !matched(rule) {
                continue;
            }
            for tag in &rule.tags {
                hidden.remove(tag);
            }
        }
    }
    for (rules, matched) in project_rule_matches(list, others) {
        for rule in rules {
            if rule.action != RuleAction::Hide || !matched(rule) {
                continue;
            }
            hidden.extend(rule.tags.iter().copied());
        }
    }
    hidden
}

fn step_hidden_by_tags(step: &Step, hidden: &HashSet<u64>) -> bool {
    step.tags.iter().any(|tag| hidden.contains(tag))
}

fn all_steps(list: &Checklist) -> impl Iterator<Item = &Step> {
    list.groups.iter().flat_map(|group| group.steps.iter())
}

fn project_steps<'a>(
    list: &'a Checklist,
    others: &'a [Checklist],
) -> impl Iterator<Item = &'a Step> {
    all_steps(list).chain(others.iter().flat_map(all_steps))
}

fn project_groups<'a>(
    list: &'a Checklist,
    others: &'a [Checklist],
) -> impl Iterator<Item = &'a Group> {
    list.groups
        .iter()
        .chain(others.iter().flat_map(|list| list.groups.iter()))
}

fn project_rules<'a>(
    list: &'a Checklist,
    others: &'a [Checklist],
) -> impl Iterator<Item = &'a [StepRule]> {
    project_steps(list, others)
        .map(|step| step.rules.as_slice())
        .chain(project_groups(list, others).map(|group| group.rules.as_slice()))
}

type RuleMatch<'a> = (&'a [StepRule], Box<dyn Fn(&StepRule) -> bool + 'a>);

fn project_rule_matches<'a>(list: &'a Checklist, others: &'a [Checklist]) -> Vec<RuleMatch<'a>> {
    let mut out: Vec<RuleMatch<'a>> = Vec::new();
    for step in project_steps(list, others) {
        out.push((
            step.rules.as_slice(),
            Box::new(move |rule| when_matches(step, &rule.when)),
        ));
    }
    for group in project_groups(list, others) {
        out.push((
            group.rules.as_slice(),
            Box::new(move |rule| group_when_matches(group, &rule.when)),
        ));
    }
    out
}

/// A group matches Complete when every step is complete, and Incomplete otherwise.
#[must_use]
pub fn group_when_matches(group: &Group, when: &RuleWhen) -> bool {
    let complete = !group.steps.is_empty() && group.steps.iter().all(|step| step.answer.complete);
    match when {
        RuleWhen::Complete => complete,
        RuleWhen::Incomplete => !complete,
        _ if !complete => false,
        RuleWhen::Empty => group
            .steps
            .iter()
            .all(|step| answer_text(step).trim().is_empty()),
        RuleWhen::Filled => group
            .steps
            .iter()
            .all(|step| !answer_text(step).trim().is_empty()),
        RuleWhen::Yes
        | RuleWhen::No
        | RuleWhen::Na
        | RuleWhen::Equals(_)
        | RuleWhen::Contains(_) => false,
    }
}

/// Whether `when` matches `step`. Answer conditions match only after the step is complete.
#[must_use]
pub fn rule_matches(step: &Step, when: &RuleWhen) -> bool {
    when_matches(step, when)
}

fn when_matches(step: &Step, when: &RuleWhen) -> bool {
    match when {
        RuleWhen::Complete => step.answer.complete,
        RuleWhen::Incomplete => !step.answer.complete,
        _ if !step.answer.complete => false,
        RuleWhen::Yes => answer_text(step).eq_ignore_ascii_case("yes"),
        RuleWhen::No => answer_text(step).eq_ignore_ascii_case("no"),
        RuleWhen::Na => answer_text(step).eq_ignore_ascii_case("na"),
        RuleWhen::Empty => answer_text(step).trim().is_empty(),
        RuleWhen::Filled => !answer_text(step).trim().is_empty(),
        RuleWhen::Equals(want) => {
            answer_text(step).trim().to_lowercase() == want.trim().to_lowercase()
        }
        RuleWhen::Contains(want) => {
            let want = want.trim().to_lowercase();
            let text = answer_text(step);
            !want.is_empty() && text.to_lowercase().contains(&want)
        }
    }
}

fn answer_text(step: &Step) -> String {
    match &step.answer.value {
        Some(AnswerValue::Choice(value) | AnswerValue::Text(value)) => value.clone(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{Answer, AnswerType, FORMAT_VERSION, Group};

    fn step(id: &str, rules: Vec<StepRule>) -> Step {
        Step {
            id: id.into(),
            code: id.into(),
            text: id.into(),
            answer_type: AnswerType::YesNo,
            required: false,
            answer: Answer::default(),
            rules,
            tags: Vec::new(),
        }
    }

    fn list(steps: Vec<Step>) -> Checklist {
        Checklist {
            format: FORMAT_VERSION,
            id: "c".into(),
            title: "T".into(),
            revision: 1,
            groups: vec![Group {
                id: "g".into(),
                title: "G".into(),
                rules: Vec::new(),
                tags: Vec::new(),
                steps,
            }],
            sign_off: None,
        }
    }

    #[test]
    fn a_show_rule_hides_until_the_answer_matches() {
        let mut source = step(
            "a",
            vec![StepRule {
                id: "r1".into(),
                when: RuleWhen::Yes,
                action: RuleAction::Show,
                targets: vec!["b".into()],
                tags: Vec::new(),
            }],
        );
        let target = step("b", Vec::new());
        let mut checklist = list(vec![source.clone(), target]);
        assert!(!step_is_visible(&checklist, "b"));
        source.answer.value = Some(AnswerValue::Choice("yes".into()));
        checklist.groups[0].steps[0] = source.clone();
        assert!(!step_is_visible(&checklist, "b"));
        source.answer.complete = true;
        checklist.groups[0].steps[0] = source;
        assert!(step_is_visible(&checklist, "b"));
        assert!(step_is_affected(&checklist, "b"));
        assert!(change_affects_visibility(&checklist, "a"));
    }

    #[test]
    fn a_written_answer_matches_in_any_case_of_any_alphabet() {
        let mut source = step("a", Vec::new());
        source.answer.value = Some(AnswerValue::Text("Ολή ".into()));
        source.answer.complete = true;
        let want = "ολή".to_owned();
        assert!(rule_matches(&source, &RuleWhen::Equals(want)));
    }

    #[test]
    fn a_hide_rule_hides_when_the_answer_matches() {
        let mut source = step(
            "a",
            vec![StepRule {
                id: "r1".into(),
                when: RuleWhen::No,
                action: RuleAction::Hide,
                targets: vec!["b".into()],
                tags: Vec::new(),
            }],
        );
        source.answer.value = Some(AnswerValue::Choice("no".into()));
        let unanswered = list(vec![source.clone(), step("b", Vec::new())]);
        assert!(step_is_visible(&unanswered, "b"));
        source.answer.complete = true;
        let checklist = list(vec![source, step("b", Vec::new())]);
        assert!(!step_is_visible(&checklist, "b"));
        assert!(step_is_visible(&checklist, "a"));
    }

    #[test]
    fn a_rule_in_another_checklist_can_hide_a_step() {
        let source = step(
            "a",
            vec![StepRule {
                id: "r1".into(),
                when: RuleWhen::Yes,
                action: RuleAction::Show,
                targets: vec!["b".into()],
                tags: Vec::new(),
            }],
        );
        let other = list(vec![source]);
        let here = list(vec![step("b", Vec::new())]);
        assert!(!visible_step_ids_across(&here, std::slice::from_ref(&other)).contains("b"));
        assert!(!step_is_affected(&here, "b"));
        assert!(step_is_affected_across(&here, &[other], "b"));
    }

    #[test]
    fn a_show_tag_rule_hides_tagged_steps_until_it_matches() {
        let mut source = step(
            "a",
            vec![StepRule {
                id: "r1".into(),
                when: RuleWhen::Yes,
                action: RuleAction::Show,
                targets: Vec::new(),
                tags: vec![7],
            }],
        );
        let mut tagged = step("b", Vec::new());
        tagged.tags = vec![7];
        let mut checklist = list(vec![source.clone(), tagged]);
        assert!(!step_is_visible(&checklist, "b"));
        assert!(hidden_tag_ids(std::slice::from_ref(&checklist)).contains(&7));
        source.answer.value = Some(AnswerValue::Choice("yes".into()));
        checklist.groups[0].steps[0] = source.clone();
        assert!(!step_is_visible(&checklist, "b"));
        source.answer.complete = true;
        checklist.groups[0].steps[0] = source;
        assert!(step_is_visible(&checklist, "b"));
        assert!(!hidden_tag_ids(&[checklist]).contains(&7));
    }

    #[test]
    fn a_group_hide_rule_hides_every_step_in_the_target_group() {
        let mut source = list(vec![step("a", Vec::new())]);
        source.groups[0].steps[0].answer.complete = true;
        source.groups.push(Group {
            id: "held".into(),
            title: "Held".into(),
            rules: Vec::new(),
            tags: Vec::new(),
            steps: vec![step("b", Vec::new())],
        });
        source.groups[0].rules = vec![StepRule {
            id: "r".into(),
            when: RuleWhen::Complete,
            action: RuleAction::Hide,
            targets: vec!["held".into()],
            tags: Vec::new(),
        }];
        assert!(!group_is_visible_across(&source, &[], "held"));
        assert!(!step_is_visible(&source, "b"));
        source.groups[0].steps[0].answer.complete = false;
        assert!(group_is_visible_across(&source, &[], "held"));
        assert!(step_is_visible(&source, "b"));
    }
}

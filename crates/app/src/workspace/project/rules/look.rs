// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How checklists, groups, steps, tags and tables look in the rule dialog, and how wide it is for
//! them.

use std::path::Path;

use arke_project::{AnswerType, Checklist, StepRule};
use gpui::{AnyElement, App, Window, div, prelude::*, svg};

use super::super::{ProjectPane, field_text_width, list_label, look_of, project_tag};
use super::{RuleEdit, cells, rule_when_line};
use crate::assets::Icon;
use crate::theme;

/// How many of the longest names are measured for the width of the dialog.
const MEASURED: usize = 6;
/// The width that its buttons need, before scaling.
const LEAST_WIDTH: f32 = 540.;
/// The width that it opens with at most, before scaling. Longer names go on the next line.
const MOST_WIDTH: f32 = 720.;
/// What is beside a name: the box, the icon, the code's frame and the margins, before scaling.
const BESIDE: f32 = 130.;

/// A sign before a name.
pub(in crate::workspace::project) fn sign(icon: Icon) -> gpui::Svg {
    svg()
        .path(icon.path())
        .size(theme::icon_sm())
        .flex_none()
        .text_color(theme::text_muted())
}

/// The heading of a part of the dialog.
pub(in crate::workspace::project) fn heading(text: String) -> gpui::Div {
    div()
        .pt(theme::s_8())
        .text_size(theme::fs_12())
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme::text_muted())
        .child(text)
}

/// A frame around a name in a rule.
fn framed_name() -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(theme::s_4())
        .min_w_0()
        .max_w_full()
        .px(theme::s_6())
        .py(theme::s_2())
        .rounded(theme::r_4())
        .border_1()
        .border_color(theme::line_strong())
}

/// A name that goes on the next line where it does not fit.
fn name(text: String) -> gpui::Div {
    div().min_w_0().child(text)
}

/// A checklist with its icon, as in the tree.
pub(in crate::workspace::project) fn list_look(
    path: &Path,
    title: String,
    window: &Window,
    cx: &App,
) -> gpui::Div {
    let icon = ProjectPane::tree_icon(path, false, Some(look_of(path)), window.scale_factor(), cx);
    div()
        .flex()
        .items_center()
        .gap(theme::s_6())
        .min_w_0()
        .child(icon)
        .child(name(title))
}

/// A step: its code in a frame, and its words. One with a table has the sign of a table.
pub(in crate::workspace::project) fn step_look(
    code: &str,
    text: &str,
    answer: AnswerType,
) -> gpui::Div {
    let code = code.trim();
    div()
        .flex()
        .items_center()
        .gap(theme::s_6())
        .min_w_0()
        .children((answer == AnswerType::Table).then(|| sign(Icon::ViewGrid)))
        .children((!code.is_empty()).then(|| {
            div()
                .flex_none()
                .px(theme::s_4())
                .rounded(theme::r_4())
                .bg(theme::wash())
                .text_size(theme::fs_12())
                .child(code.to_owned())
        }))
        .child(name(text.to_owned()))
}

/// A group of steps.
pub(in crate::workspace::project) fn group_look(title: &str) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(theme::s_6())
        .min_w_0()
        .child(sign(Icon::ViewList))
        .child(name(title.to_owned()).font_weight(gpui::FontWeight::SEMIBOLD))
}

/// A part of a table.
pub(super) fn spot_look(label: String) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(theme::s_6())
        .min_w_0()
        .child(sign(Icon::ViewGrid))
        .child(name(label))
}

fn gone_look() -> gpui::Div {
    name(t!("project.rule_gone").into_owned()).text_color(theme::danger())
}

impl ProjectPane {
    /// All checklists of the project with their files, the open one first.
    pub(in crate::workspace::project) fn placed_lists<'a>(
        &'a self,
        open: &'a Checklist,
    ) -> impl Iterator<Item = (Option<&'a Path>, &'a Checklist)> {
        let path = self.checklist_path.as_deref();
        let others = self.lists.iter();
        let others = others.map(|(path, list)| (Some(path.as_path()), list));
        std::iter::once((path, open)).chain(others.filter(move |(held, _)| *held != path))
    }

    /// The step or group with this id, after its checklist if that is not the open one.
    fn target_look(&self, open: &Checklist, id: &str, window: &Window, cx: &App) -> AnyElement {
        let found = self.placed_lists(open).find_map(|(path, list)| {
            let look = list.groups.iter().find_map(|group| {
                if group.id == id {
                    return Some(group_look(&group.title));
                }
                let step = group.steps.iter().find(|step| step.id == id)?;
                Some(step_look(&step.code, &step.text, step.answer_type))
            })?;
            Some((path.filter(|_| list.id != open.id), list, look))
        });
        let Some((path, list, look)) = found else {
            return framed_name().child(gone_look()).into_any_element();
        };
        let list = path.map(|path| list_look(path, list_label(path, &list.title), window, cx));
        framed_name().children(list).child(look).into_any_element()
    }

    /// A rule of the dialog: when it hides, and what, each as it looks in the project.
    pub(super) fn rule_look(&self, rule: &StepRule, window: &Window, cx: &App) -> gpui::Div {
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s_6())
            .min_w_0();
        let Some(open) = &self.checklist else {
            return row;
        };
        let lists = || self.placed_lists(open).map(|(_, list)| list);
        let when = rule_when_line(rule, lists(), &self.tables.numbers());
        let targets = rule.targets.iter();
        let targets = targets.map(|id| self.target_look(open, id, window, cx));
        let spots = rule.spots.iter().map(|spot| {
            let label = cells::spot_label(lists(), &open.id, spot);
            let look = label.map_or_else(gone_look, spot_look);
            framed_name().child(look).into_any_element()
        });
        let tags = self.tags_named(&rule.tags);
        let lost = rule.tags.len() - tags.len();
        let tags = tags
            .into_iter()
            .map(|tag| framed_name().child(project_tag(&tag)).into_any_element())
            .chain((0..lost).map(|_| framed_name().child(gone_look()).into_any_element()));
        let when = name(when).font_weight(gpui::FontWeight::SEMIBOLD);
        row.child(when)
            .child(format!("→ {}:", t!("project.rule_hide")))
            .children(targets)
            .children(spots)
            .children(tags)
    }

    /// How wide the dialog has to be so that each step's name is on one line, before scaling,
    /// unless that is too wide.
    pub(super) fn rule_width(&self, edit: &RuleEdit, window: &Window) -> f32 {
        let Some(open) = &self.checklist else {
            return LEAST_WIDTH;
        };
        let mut names: Vec<(usize, &str, &str)> = self
            .placed_lists(open)
            .flat_map(|(_, list)| &list.groups)
            .flat_map(|group| {
                let steps = group.steps.iter().map(|step| (&*step.code, &*step.text));
                std::iter::once(("", &*group.title)).chain(steps)
            })
            .map(|(code, text)| (code.len() + text.chars().count(), code, text))
            .collect();
        let longest = names.len().min(MEASURED);
        if longest > 0 && longest < names.len() {
            names.select_nth_unstable_by_key(longest - 1, |(long, ..)| std::cmp::Reverse(*long));
        }
        let rules = edit.rules.iter().map(|rule| self.rule_line(rule, None));
        let widest = names[..longest]
            .iter()
            .map(|(_, code, text)| format!("{code} {text}"))
            .chain(rules)
            .map(|text| f32::from(field_text_width(&text.replace('\n', " "), window)))
            .fold(0., f32::max);
        let scale = f32::from(theme::scaled_px(1.)).max(0.1);
        (widest / scale + BESIDE).clamp(LEAST_WIDTH, MOST_WIDTH)
    }
}

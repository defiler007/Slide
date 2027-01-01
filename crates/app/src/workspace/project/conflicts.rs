// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Second versions of checklists that OneDrive, Dropbox or the like kept because two people had
//! changed them: both pages say so, and what differs can be looked at. People decide.

use std::path::{Path, PathBuf};

use arke_project::{Difference, Differs, TreeItem};
use gpui::{AnyElement, ClickEvent, Context, div, prelude::*};

use super::{ProjectPane, choice_label, error_text, item_name};
use crate::a11y::readable;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize};
use crate::theme;

/// The most differences that are listed.
const MOST: usize = 200;

/// A checklist and the second version of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Versions {
    first: PathBuf,
    second: PathBuf,
}

/// What differs between two versions, as it was when it was asked for.
pub(super) struct Compared {
    of: Versions,
    found: Vec<Difference>,
}

fn gather(item: &TreeItem, out: &mut Vec<Versions>) {
    out.extend(item.conflict_of.as_ref().map(|first| Versions {
        first: first.clone(),
        second: item.path.clone(),
    }));
    item.children.iter().for_each(|child| gather(child, out));
}

fn names<'a>(paths: impl Iterator<Item = &'a PathBuf>) -> String {
    paths
        .map(|path| item_name(path))
        .collect::<Vec<_>>()
        .join(", ")
}

impl ProjectPane {
    /// Notes the second versions in the project, and names them for as long as they are there.
    /// `records` are those of the files in which Slide keeps sign-offs and settings.
    pub(super) fn say_second_versions(&mut self, records: &[PathBuf]) {
        let mut found = Vec::new();
        if let Some(tree) = &self.tree {
            gather(tree, &mut found);
        }
        if !found.is_empty() {
            let names = names(found.iter().map(|one| &one.second));
            self.add_load_error(&t!("project.versions_found", names = names));
        }
        if !records.is_empty() {
            let names = names(records.iter());
            self.add_load_error(&t!("project.versions_records", names = names));
        }
        if self
            .compared
            .as_ref()
            .is_some_and(|compared| !found.contains(&compared.of))
        {
            self.compared = None;
        }
        self.versions = found;
    }

    /// The checklist that the open one is a second version of.
    pub(super) fn is_second_version(&self) -> bool {
        let open = self.checklist_path.as_ref();
        self.versions.iter().any(|one| Some(&one.second) == open)
    }

    /// What `path` is a second version of, in words.
    pub(super) fn second_version_text(&self, path: &Path) -> Option<String> {
        let one = self.versions.iter().find(|one| one.second == path)?;
        Some(t!("project.version_second", name = item_name(&one.first)).into_owned())
    }

    /// Above the steps of a checklist that there are two versions of.
    pub(super) fn versions_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.checklist_path.as_ref()?;
        let one = self
            .versions
            .iter()
            .find(|one| one.first == *open || one.second == *open)?
            .clone();
        let is_second = one.second == *open;
        let (said, other) = if is_second {
            let name = item_name(&one.first);
            let said = t!("project.version_this_second", name = name);
            (said, one.first.clone())
        } else {
            let name = item_name(&one.second);
            (
                t!("project.version_this_first", name = name),
                one.second.clone(),
            )
        };
        let compared = self.compared.as_ref().filter(|held| held.of == one);
        let label = if compared.is_some() {
            t!("project.versions_hide")
        } else {
            t!("project.versions_compare")
        };
        let bar = div()
            .debug_selector(|| "project-versions".to_owned())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .p(theme::s_12())
            .rounded(theme::r_8())
            .bg(theme::danger_surface())
            .child(readable("project-versions", said))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s_8())
                    .child(
                        Button::new("project-versions-compare", label.into_owned())
                            .key_stop()
                            .icon(Icon::Compare)
                            .size(ButtonSize::Small)
                            .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                                pane.compare_versions(one.clone(), cx);
                            })),
                    )
                    .child(
                        Button::new(
                            "project-versions-other",
                            t!("project.versions_open_other").into_owned(),
                        )
                        .key_stop()
                        .size(ButtonSize::Small)
                        .on_click(cx.listener(
                            move |pane, _: &ClickEvent, window, cx| {
                                if pane.cell_is_done(window, cx) {
                                    pane.launch_checklist(&other, window, cx);
                                }
                            },
                        )),
                    ),
            )
            .children(compared.map(differences));
        Some(bar.into_any_element())
    }

    /// Lists what differs, or puts the list away.
    fn compare_versions(&mut self, of: Versions, cx: &mut Context<Self>) {
        if self.compared.take_if(|held| held.of == of).is_some() {
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let (of, found) = cx
                .background_spawn(async move {
                    let read = |path: &Path| arke_project::load_checklist(path);
                    let found = read(&of.first).and_then(|first| {
                        let second = read(&of.second)?;
                        Ok(arke_project::compare_versions(&first, &second))
                    });
                    (of, found)
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                match found {
                    Ok(found) => pane.compared = Some(Compared { of, found }),
                    Err(error) => pane.error = Some(error_text(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The name of what differs.
fn what_text(what: &Differs) -> String {
    match what {
        Differs::Missing => t!("project.differs_step").into_owned(),
        Differs::Text => t!("project.step_text").into_owned(),
        Differs::Answer => t!("project.differs_answer").into_owned(),
        Differs::Comment => t!("project.comment").into_owned(),
        Differs::Complete => t!("project.differs_complete").into_owned(),
        Differs::Cell(name) => t!("project.differs_cell", name = name).into_owned(),
        Differs::Setup => t!("project.differs_setup").into_owned(),
        Differs::Title => t!("project.title").into_owned(),
    }
}

fn differences(compared: &Compared) -> AnyElement {
    let cell = |text: String| {
        div()
            .flex_1()
            .min_w_0()
            .child(text)
            .text_size(theme::fs_12())
    };
    let row = |id: String, cells: [String; 3]| {
        let said = cells.join(": ");
        let line = div()
            .w_full()
            .flex()
            .gap(theme::s_12())
            .py(theme::s_4())
            .border_b_1()
            .border_color(theme::line())
            .children(cells.map(cell));
        super::spoken::text_line(id, line, said)
    };
    let none = || t!("project.differs_nothing").into_owned();
    let side = |what: &Differs, text: &str| match what {
        Differs::Setup => String::new(),
        _ if text.is_empty() => none(),
        Differs::Answer => choice_label(text),
        _ => text.to_owned(),
    };
    let mut rows = vec![row(
        "version-names".to_owned(),
        [
            String::new(),
            item_name(&compared.of.first),
            item_name(&compared.of.second),
        ],
    )];
    for (ix, one) in compared.found.iter().take(MOST).enumerate() {
        let what = what_text(&one.what);
        let begin = match (one.code.is_empty(), &one.what) {
            (true, _) => what,
            // Its text is beside it already.
            (_, Differs::Missing | Differs::Text) => format!("{} · {what}", one.code),
            _ => format!("{} {} · {what}", one.code, one.text),
        };
        let sides = [side(&one.what, &one.first), side(&one.what, &one.second)];
        let [first, second] = sides;
        rows.push(row(format!("version-row-{ix}"), [begin, first, second]));
    }
    let more = compared.found.len().saturating_sub(MOST);
    let after = if compared.found.is_empty() {
        Some(t!("project.versions_same"))
    } else if more > 0 {
        Some(t!("project.versions_more", count = more))
    } else {
        None
    };
    div()
        .debug_selector(|| "project-differences".to_owned())
        .flex()
        .flex_col()
        .px(theme::s_12())
        .pb(theme::s_8())
        .rounded(theme::r_8())
        .bg(theme::card())
        .children(rows)
        .children(after.map(|said| readable("version-after", said)))
        .into_any_element()
}

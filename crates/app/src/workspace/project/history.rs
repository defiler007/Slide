// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What was done in a project, in words. The files keep it in English, whoever's Slide wrote it:
//! what kind of change it was is kept too, and that is said in the language of who reads it.

use std::borrow::Cow;
use std::sync::Arc;

use arke_project::{HistoryEvent, Role, StepRef};
use gpui::{AppContext as _, Context};

use super::tables::RETRY;
use super::{ProjectPane, closing, error_text, role_label};

/// How many of the codes that changed are listed with a change.
const CODES_TOLD: usize = 4;

/// Whether the history is being read now.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Read {
    #[default]
    Not,
    Now,
    /// And once more after that: something was done since it began.
    Again,
}

impl ProjectPane {
    /// Reads the history again. It has a file for each change, so the page does not wait for it.
    pub(super) fn read_history(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        if self.history_read != Read::Not {
            self.history_read = Read::Again;
            return;
        }
        self.history_read = Read::Now;
        let cache = Arc::clone(&self.history_cache);
        let read = cx.background_spawn(async move {
            let late = arke_project::write_late_history(&root);
            let mut cache = cache.lock();
            let history = cache.load(&root);
            (history, cache.unread(), late)
        });
        cx.spawn(async move |this, cx| {
            let (history, unread, late) = read.await;
            let _ = this.update(cx, |pane, cx| {
                // Nothing to read and nothing that was done must not look the same.
                let lack = match &history {
                    Err(error) => {
                        let why = error_text(error);
                        Some(t!("project.history_failed", why = why).into_owned())
                    }
                    Ok(_) if unread > 0 => {
                        Some(t!("project.history_unread", count = unread).into_owned())
                    }
                    Ok(_) => None,
                };
                let waits =
                    (late > 0).then(|| t!("project.history_late", count = late).into_owned());
                let lacks: Vec<String> = lack.into_iter().chain(waits).collect();
                pane.history_lack = (!lacks.is_empty()).then(|| lacks.join("\n"));
                pane.history_again = (late > 0).then(|| {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(RETRY).await;
                        let _ = this.update(cx, Self::read_history);
                    })
                });
                closing::keep_history(cx);
                if let Ok(history) = history {
                    pane.history = history;
                }
                if std::mem::take(&mut pane.history_read) == Read::Again {
                    pane.read_history(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// One change in words: when, who, what, and what it was done to where that has a name.
pub(crate) fn history_line(event: &HistoryEvent, when: &str, steps: &[StepRef]) -> String {
    let done = done(&event.action).unwrap_or(Cow::Borrowed(&event.detail));
    let to = done_to(event, steps);
    let separator = if to.is_empty() { "" } else { ": " };
    format!("{when}  {}  {done}{separator}{to}", event.initials)
}

/// What a change was done to: the code of a step, the name of anything else.
fn done_to(event: &HistoryEvent, steps: &[StepRef]) -> String {
    let code = |id: &str| {
        let step = steps.iter().find(|step| step.step_id == id);
        step.map(|step| step.code.as_str())
    };
    let named = || {
        let docs = format!("{}/", arke_project::DOCS_DIR);
        let target = event.target.strip_prefix(&docs).unwrap_or(&event.target);
        target.to_owned()
    };
    // What was written after the first colon.
    let told = || event.detail.split_once(": ").map(|(_, told)| told);
    match event.action.as_str() {
        "save_answers" => {
            let codes: Vec<&str> = event.detail.split(", ").filter_map(code).collect();
            codes.join(", ")
        }
        "edit_table" | "set_cell_tags" | "set_step_rules" | "set_step_tags" | "update_step"
        | "move_step" => code(&event.target).unwrap_or_default().to_owned(),
        // All of them are in the file: here the first few show what was done.
        "renumber_steps" => {
            let codes: Vec<&str> = told().unwrap_or_default().split(", ").collect();
            let more = if codes.len() > CODES_TOLD {
                ", …"
            } else {
                ""
            };
            format!("{}{more}", codes[..codes.len().min(CODES_TOLD)].join(", "))
        }
        "request_role" => {
            let role = event.detail.strip_prefix("asked to join as ");
            role.map_or_else(named, role_said)
        }
        "approve_member" | "member_role" | "decline_member" | "remove_member" => {
            member_said(&event.detail).unwrap_or_else(named)
        }
        // The reason that was given.
        "unlock" => told().map_or_else(named, |reason| format!("{} ({reason})", named())),
        // What is new in the version.
        "publish_library" if !event.detail.is_empty() => {
            format!("{} ({})", event.target, event.detail)
        }
        "library_update" => {
            let version = event.detail.strip_prefix("version ").unwrap_or_default();
            format!("{} {version}", event.target).trim_end().to_owned()
        }
        // These have an id that says nothing to anyone.
        "add_step" | "copy_checklist" | "delete_steps" | "follow_table" | "move_group"
        | "restore_steps" | "set_group_rules" | "set_group_tags" | "take_back" => String::new(),
        _ => named(),
    }
}

/// A role that the file names in English.
fn role_said(name: &str) -> String {
    let roles = [
        ("Administrator", Role::Admin),
        ("Author", Role::Author),
        ("Preparer", Role::Preparer),
        ("Reviewer", Role::Reviewer),
        ("Viewer", Role::Viewer),
    ];
    let role = roles.into_iter().find(|(known, _)| *known == name);
    role.map_or_else(|| name.to_owned(), |(_, role)| role_label(role))
}

/// Who a decision was about, and what they are since: `Eleni P. (EP), Reviewer`.
fn member_said(detail: &str) -> Option<String> {
    if let Some(rest) = detail.strip_prefix("changed the role of ") {
        let (rest, now) = rest.rsplit_once(" to ")?;
        let (who, before) = rest.rsplit_once(" from ")?;
        return Some(format!("{who}, {} → {}", role_said(before), role_said(now)));
    }
    let gone = ["declined ", "removed "];
    if let Some(who) = gone.iter().find_map(|start| detail.strip_prefix(start)) {
        return Some(who.to_owned());
    }
    let (who, role) = detail.strip_prefix("approved ")?.rsplit_once(" as ")?;
    Some(format!("{who}, {}", role_said(role)))
}

/// What kind of change `action` is; `None` for one that a newer Slide made.
fn done(action: &str) -> Option<Cow<'static, str>> {
    Some(match action {
        "create_project" => t!("history.create_project"),
        "setup" => t!("history.setup"),
        "details" => t!("history.details"),
        "numbers" => t!("history.numbers"),
        "request_role" => t!("history.request_role"),
        "approve_member" => t!("history.approve_member"),
        "decline_member" => t!("history.decline_member"),
        "member_role" => t!("history.member_role"),
        "remove_member" => t!("history.remove_member"),
        "save_answers" => t!("history.save_answers"),
        "copy_checklist" => t!("history.copy_checklist"),
        "create_folder" => t!("history.create_folder"),
        "create_checklist" => t!("history.create_checklist"),
        "add_file" => t!("history.add_file"),
        "rename" => t!("history.rename"),
        "title" => t!("history.title"),
        "delete" => t!("history.delete"),
        "undo_delete" => t!("history.undo_delete"),
        "move" => t!("history.move"),
        "copy" => t!("history.copy"),
        "add_step" => t!("history.add_step"),
        "add_group" => t!("history.add_group"),
        "rename_group" => t!("history.rename_group"),
        "delete_group" => t!("history.delete_group"),
        "sign_rules" => t!("history.sign_rules"),
        "sign_off" => t!("history.sign_off"),
        "unsign" => t!("history.unsign"),
        "unlock" => t!("history.unlock"),
        "archive" => t!("history.archive"),
        "delete_steps" => t!("history.delete_steps"),
        "restore_steps" => t!("history.restore_steps"),
        "update_step" => t!("history.update_step"),
        "move_step" => t!("history.move_step"),
        "move_group" => t!("history.move_group"),
        "set_step_rules" => t!("history.set_step_rules"),
        "set_group_rules" => t!("history.set_group_rules"),
        "set_group_tags" => t!("history.set_group_tags"),
        "save_tag" => t!("history.save_tag"),
        "delete_tag" => t!("history.delete_tag"),
        "set_file_tags" => t!("history.set_file_tags"),
        "set_step_tags" => t!("history.set_step_tags"),
        "set_cell_tags" => t!("history.set_cell_tags"),
        "edit_table" => t!("history.edit_table"),
        "missing" => t!("history.missing"),
        "checks" => t!("history.checks"),
        "renumber_steps" => t!("history.renumber_steps"),
        "freeze_results" => t!("history.freeze_results"),
        "follow_table" => t!("history.follow_table"),
        "add_from_library" => t!("history.add_from_library"),
        "library_update" => t!("history.library_update"),
        "link_library" => t!("history.link_library"),
        "create_library" => t!("history.create_library"),
        "library_info" => t!("history.library_info"),
        "rename_library" => t!("history.rename_library"),
        "publish_library" => t!("history.publish_library"),
        "take_back" => t!("history.take_back"),
        _ => return None,
    })
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What was done in a project, in words. The files keep it in English, whoever's Slide wrote it:
//! what kind of change it was is kept too, and that is said in the language of who reads it.

use std::borrow::Cow;
use std::sync::Arc;

use arke_project::{ChecklistRight, HistoryEvent, Role, StepRef};
use gpui::{AppContext as _, Context};

use super::tables::RETRY;
use super::{ProjectPane, closing, error_text, right_label, role_label};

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
    // Nobody knows who did it.
    let who = if event.initials.is_empty() {
        "–"
    } else {
        &event.initials
    };
    format!("{when}  {who}  {done}{separator}{to}")
}

/// What a change was done to: the code of a step, the name of anything else.
fn done_to(event: &HistoryEvent, steps: &[StepRef]) -> String {
    let code = |id: &str| {
        let step = steps.iter().find(|step| step.step_id == id);
        step.map(|step| step.code.as_str())
    };
    let named = || shown(&event.target);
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
        "approve_member" | "member_role" | "member_name" | "decline_member" | "remove_member" => {
            member_said(&event.detail).unwrap_or_else(named)
        }
        // Who it was.
        // Where it was, and where it is.
        "rename" | "move" => match told() {
            Some(before) => format!("{} → {}", shown(before), named()),
            None => named(),
        },
        // From what to what. Of a project this is, and its name says nothing more.
        "policies" | "setup" | "details" => told().map_or_else(named, |changed| {
            let parts = changed.split("; ").map(change_said);
            parts.collect::<Vec<_>>().join("; ")
        }),
        "sign_rules" => told().map_or_else(named, |changed| {
            let parts = changed.split("; ").map(sign_role_said);
            parts.collect::<Vec<_>>().join("; ")
        }),
        // As what.
        "sign_off" | "unsign" => match event.detail.split_once(" as ") {
            Some((_, role)) => format!("{} ({role})", named()),
            None => named(),
        },
        // Whose sign-offs went with it.
        "delete" | "missing" => match event.detail.split_once(", signed off by ") {
            Some((_, who)) => format!("{} ({})", named(), t!("history.signed_by", who = who)),
            None => named(),
        },
        "signs_gone" => told().map_or_else(named, |who| format!("{} ({who})", named())),
        "changed_open" => {
            let who = event.detail.strip_prefix("changed while ");
            let who = who.and_then(|who| who.strip_suffix(" had it open"));
            who.map_or_else(named, |who| format!("{}, {who}", named()))
        }
        // How many, if there is one line for all in a folder.
        "found" => match told() {
            Some(count) if event.target == arke_project::DOCS_DIR => count.to_owned(),
            Some(count) => format!("{} ({count})", named()),
            None => named(),
        },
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

/// A place in the project as its page shows it.
fn shown(place: &str) -> String {
    let inside = place.strip_prefix(arke_project::DOCS_DIR);
    let inside = inside.and_then(|place| place.strip_prefix('/'));
    inside.unwrap_or(place).to_owned()
}

/// One setting or detail of the project from what to what: `unlock_anyone: on → off` with the words
/// that the settings have for it. What nobody knows is as it was written.
fn change_said(change: &str) -> String {
    let said = || {
        let (name, values) = change.split_once(": ")?;
        let label = setting_label(name)?;
        if name_is_of_details(name) {
            return Some(format!("{label}: {values}"));
        }
        let values: Vec<String> = values.split(" → ").map(value_said).collect();
        Some(format!("{label}: {}", values.join(" → ")))
    };
    said().unwrap_or_else(|| change.to_owned())
}

/// Whether `name` is of what people write themselves, which is never put in other words.
fn name_is_of_details(name: &str) -> bool {
    matches!(
        name,
        "client" | "period" | "address" | "contacts" | "purpose"
    )
}

fn value_said(value: &str) -> String {
    match value {
        "on" => t!("onboarding.on").into_owned(),
        "off" => t!("onboarding.off").into_owned(),
        roles => roles_said(roles),
    }
}

fn roles_said(roles: &str) -> String {
    let roles: Vec<String> = roles.split(", ").map(role_said).collect();
    roles.join(", ")
}

/// What the page calls a field of the project's file.
fn setting_label(name: &str) -> Option<String> {
    let of_role = |title: Cow<'static, str>, role: &str| {
        let role = match role {
            "admin" => Role::Admin,
            "author" => Role::Author,
            "preparer" => Role::Preparer,
            "reviewer" => Role::Reviewer,
            _ => return None,
        };
        Some(format!("{title} ({})", role_label(role)))
    };
    if let Some(role) = name.strip_prefix("structure_") {
        return of_role(t!("project.setup_roles"), role);
    }
    if let Some(role) = name.strip_prefix("library_") {
        return of_role(t!("project.setup_library_roles"), role);
    }
    let text = match name {
        "client" => t!("project.detail_client"),
        "period" => t!("project.detail_period"),
        "address" => t!("project.detail_address"),
        "contacts" => t!("project.detail_contacts"),
        "purpose" => t!("project.detail_purpose"),
        "same_person_prepare_review" => t!("project.setup_same_person"),
        "sign_off_order_matters" => t!("project.setup_order"),
        "warn_after_sign_off" => t!("project.setup_warn"),
        "unlock_anyone" => t!("project.setup_unlock"),
        "unlock_needs_reason" => t!("project.setup_reason"),
        "archive_anyone" => t!("project.setup_archive"),
        "hide_skipped" => t!("project.setup_skipped"),
        "lock_structure" => t!("project.setup_lock"),
        "update_roles" => t!("library.setup_update_roles"),
        "author_mode" => right_label(ChecklistRight::AuthorMode).into(),
        "edit_steps" => right_label(ChecklistRight::EditSteps).into(),
        "remove_steps" => right_label(ChecklistRight::RemoveSteps).into(),
        "reorder" => right_label(ChecklistRight::Reorder).into(),
        "rules_tags" => right_label(ChecklistRight::RulesTags).into(),
        "answer" => right_label(ChecklistRight::Answer).into(),
        "complete" => right_label(ChecklistRight::Complete).into(),
        _ => return None,
    };
    Some(text.into_owned())
}

/// What changed in a sign-off role. Its name is the project's own; who may use it is in brackets.
fn sign_role_said(change: &str) -> String {
    let inside = change.strip_suffix(')');
    let Some((name, who)) = inside.and_then(|change| change.rsplit_once(" (")) else {
        return change.to_owned();
    };
    let who: Vec<String> = who.split(" → ").map(roles_said).collect();
    format!("{name} ({})", who.join(" → "))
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
    if let Some(names) = detail.strip_prefix("changed the name of ") {
        // A name can have this word too.
        let (before, now) = names.split_once(") to ")?;
        return Some(format!("{before}) → {now}"));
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
        "policies" => t!("history.policies"),
        "details" => t!("history.details"),
        "numbers" => t!("history.numbers"),
        "request_role" => t!("history.request_role"),
        "approve_member" => t!("history.approve_member"),
        "decline_member" => t!("history.decline_member"),
        "member_role" => t!("history.member_role"),
        "member_name" => t!("history.member_name"),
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
        "signs_gone" => t!("history.signs_gone"),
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
        "outside" => t!("history.outside"),
        "changed_open" => t!("history.changed_open"),
        "found" => t!("history.found"),
        "unmark" => t!("history.unmark"),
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

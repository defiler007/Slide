// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What was done in a project, in words. The files keep it in English, whoever's Slide wrote it:
//! what kind of change it was is kept too, and that is said in the language of who reads it.

use std::borrow::Cow;

use arke_project::{HistoryEvent, StepRef};

/// How many of the codes that changed are listed with a change.
const CODES_TOLD: usize = 4;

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

/// What kind of change `action` is; `None` for one that a newer Slide made.
fn done(action: &str) -> Option<Cow<'static, str>> {
    Some(match action {
        "create_project" => t!("history.create_project"),
        "setup" => t!("history.setup"),
        "details" => t!("history.details"),
        "request_role" => t!("history.request_role"),
        "approve_member" => t!("history.approve_member"),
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

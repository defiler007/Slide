// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a change was from and to, for its line in the history. What an arrow says needs no
//! language: the app shows these parts as they are, with its own names for the settings.

use super::{BTreeMap, Path, StoredMarks, signoff_key};
use crate::{DOCS_DIR, ProjectPolicies, Role, SignRole, SignRules};
use serde::Serialize;
use serde_json::{Map, Value};

/// Of how many signed items in a folder it is told who signed them.
const ITEMS_TOLD: usize = 20;

/// The fields of `was` that are others in `now`: `client: Ionian Ltd → Ionian SA; period: …`.
pub(super) fn changes(was: &impl Serialize, now: &impl Serialize) -> String {
    parts(&fields(was), &fields(now))
}

/// [`changes`] of the rules of a project, with who may do what as it follows from them.
pub(super) fn rule_changes(was: &ProjectPolicies, now: &ProjectPolicies) -> String {
    let told = |policies: &ProjectPolicies| {
        let mut told = fields(policies);
        for name in [
            "checklist_rights",
            "edit_author",
            "edit_preparer",
            "edit_reviewer",
        ] {
            told.remove(name);
        }
        let roles = [Role::Author, Role::Preparer, Role::Reviewer].into_iter();
        let update: Vec<Role> = roles.filter(|role| policies.may_update(*role)).collect();
        told.extend(fields(&policies.rights()));
        told.extend(fields(&BTreeMap::from([("update_roles", update)])));
        told
    };
    parts(&told(was), &told(now))
}

fn fields(held: &impl Serialize) -> Map<String, Value> {
    match serde_json::to_value(held) {
        Ok(Value::Object(fields)) => fields,
        _ => Map::new(),
    }
}

fn parts(was: &Map<String, Value>, now: &Map<String, Value>) -> String {
    let names = now
        .iter()
        .filter(|(name, value)| was.get(*name) != Some(value));
    let parts = names.map(|(name, value)| {
        let before = was.get(name).map_or_else(|| "–".into(), said);
        format!("{name}: {before} → {}", said(value))
    });
    parts.collect::<Vec<_>>().join("; ")
}

fn said(value: &Value) -> String {
    let text = match value {
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::String(text) => text.split_whitespace().collect::<Vec<_>>().join(" "),
        Value::Array(held) => {
            let role = |one: &Value| serde_json::from_value::<Role>(one.clone()).ok();
            let held = held.iter().filter_map(role);
            held.map(super::members::role_name)
                .collect::<Vec<_>>()
                .join(", ")
        }
        Value::Null => String::new(),
        other => other.to_string(),
    };
    if text.is_empty() { "–".into() } else { text }
}

/// What is another way in the sign-off roles: `Preparer → In charge; + Partner (Administrator)`.
pub(super) fn role_changes(was: &SignRules, now: &SignRules) -> String {
    let who = |role: &SignRole| {
        let allowed = role.allowed.iter().copied();
        let allowed: Vec<_> = allowed.map(super::members::role_name).collect();
        if allowed.is_empty() {
            "–".to_owned()
        } else {
            allowed.join(", ")
        }
    };
    let mut parts = Vec::new();
    for role in &now.roles {
        let Some(before) = was.role(&role.id) else {
            parts.push(format!("+ {} ({})", role.name, who(role)));
            continue;
        };
        if before.name != role.name {
            parts.push(format!("{} → {}", before.name, role.name));
        }
        if before.allowed != role.allowed {
            parts.push(format!("{} ({} → {})", role.name, who(before), who(role)));
        }
        if before.color != role.color {
            let (before, color) = (before.color, role.color);
            parts.push(format!("{} (#{before:06X} → #{color:06X})", role.name));
        }
    }
    let gone = was.roles.iter().filter(|role| now.role(&role.id).is_none());
    parts.extend(gone.map(|role| format!("− {}", role.name)));
    parts.join("; ")
}

/// Who signed what went with the item `target`: `maria (MA), eleni (EL)` if it is the item itself,
/// and with its name before that for each item in a folder. `None` if nobody did.
pub(super) fn signed_by(signoffs: &BTreeMap<String, StoredMarks>, target: &str) -> Option<String> {
    let mut parts = Vec::new();
    for (key, marks) in signoffs.iter().take(ITEMS_TOLD) {
        let mut names: Vec<String> = Vec::new();
        for mark in marks.clone().into_vec() {
            let name = format!("{} ({})", mark.name, mark.initials);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let names = names.join(", ");
        let inside = key
            .strip_prefix(target)
            .and_then(|key| key.strip_prefix('/'));
        parts.push(inside.map_or_else(|| names.clone(), |inside| format!("{inside}: {names}")));
    }
    if signoffs.len() > ITEMS_TOLD {
        parts.push(format!("+ {}", signoffs.len() - ITEMS_TOLD));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Where an item is, as the project shows it: without the folder that all documents are in.
pub(super) fn place(root: &Path, path: &Path) -> String {
    let key = signoff_key(root, path);
    let docs = format!("{DOCS_DIR}/");
    key.strip_prefix(&docs).unwrap_or(&key).to_owned()
}

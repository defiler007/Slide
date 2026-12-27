// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Only the current form declares active fields. Old revisions may leave
//! unrelated signature dictionaries in the document's object table.

use std::collections::HashSet;

use arke_formats::signature::DocumentSignature;
use lopdf::{Dictionary, Document, Object};

use super::{MAX_TEXT, clean, date, text};

const MAX_FIELDS: usize = 4096;
const MAX_DEPTH: usize = 64;
const MAX_SIGNATURES: usize = 64;

pub(super) fn read(doc: &Document, catalog: &Dictionary) -> Vec<DocumentSignature> {
    let mut result = Vec::new();
    let Ok(fields) = catalog
        .get_deref(b"AcroForm", doc)
        .and_then(Object::as_dict)
        .and_then(|form| form.get_deref(b"Fields", doc))
        .and_then(Object::as_array)
    else {
        return result;
    };

    // Walk in form order without copying wide arrays. Count even broken and
    // repeated references against the budget. /FT is inherited; read /V once
    // where it is declared, not again for each child widget.
    let mut stack = vec![(fields.iter(), false)];
    let mut seen_fields = HashSet::new();
    let mut seen_values = HashSet::new();
    let mut remaining = MAX_FIELDS;
    while let Some((siblings, inherited)) = stack.last_mut() {
        if remaining == 0 || result.len() == MAX_SIGNATURES {
            break;
        }
        let Some(entry) = siblings.next() else {
            stack.pop();
            continue;
        };
        remaining -= 1;
        let Ok((id, Object::Dictionary(field))) = doc.dereference(entry) else {
            continue;
        };
        if id.is_some_and(|id| !seen_fields.insert(id)) {
            continue;
        }
        let is_signature = match field.get_deref(b"FT", doc) {
            Ok(kind) => kind.as_name().ok() == Some(b"Sig"),
            Err(_) => *inherited,
        };
        if is_signature
            && let Ok((id, Object::Dictionary(value))) =
                field.get(b"V").and_then(|obj| doc.dereference(obj))
            && id.is_none_or(|id| seen_values.insert(id))
            && let Some(signature) = declaration(doc, value)
        {
            result.push(signature);
        }
        if stack.len() < MAX_DEPTH
            && let Ok(kids) = field.get_deref(b"Kids", doc).and_then(Object::as_array)
        {
            stack.push((kids.iter(), is_signature));
        }
    }
    result
}

fn declaration(doc: &Document, value: &Dictionary) -> Option<DocumentSignature> {
    if value.has(b"Type")
        && !matches!(
            value.get_deref(b"Type", doc).ok()?.as_name().ok()?,
            b"Sig" | b"DocTimeStamp"
        )
    {
        return None;
    }
    // Ignore empty and zero-filled reservations. Inspect just a prefix;
    // never decode the payload or infer validity from it.
    let contents = value.get_deref(b"Contents", doc).ok()?.as_str().ok()?;
    if contents.iter().take(64).all(|&byte| byte == 0) {
        return None;
    }
    let method = value
        .get_deref(b"SubFilter", doc)
        .and_then(Object::as_name)
        .ok()
        .filter(|name| name.len() <= MAX_TEXT)
        .and_then(|name| clean(std::str::from_utf8(name).ok()?));
    Some(DocumentSignature {
        // The form field's /T (e.g. "Approver") is a label, not a signer's name.
        signer: text(doc, value, b"Name"),
        signed_at: text(doc, value, b"M").map(date),
        reason: text(doc, value, b"Reason"),
        method,
    })
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What is done to a document right after it was opened. None of it is a change to save or to undo.

use wordcraft_doc::StoryRef;
use wordcraft_engine::Session;

use crate::{doc_cells, numbers};

/// Drops what is left of deleted cells, and gives an empty report from Slide the paper used here.
pub(crate) fn prepare(session: &mut Session) {
    numbers::opened(session);
    doc_cells::drop_deleted(session);
    if is_blank_from_slide(session) {
        let (_, width, height) = session.region().paper();
        let section = &mut session.doc.last_section;
        if (section.page_w, section.page_h) != (width, height) {
            (section.page_w, section.page_h) = (width, height);
            let unsaved = session.dirty;
            session.touch();
            session.dirty = unsaved;
        }
    }
}

/// Whether it is the empty report that Slide puts in a folder. That is the same one everywhere, and
/// so on American paper. A report that was ever saved here says when.
fn is_blank_from_slide(session: &Session) -> bool {
    let is_report = session.path.as_ref().is_some_and(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("slidereport"))
    });
    let core = &session.doc.core;
    is_report
        && core.created.is_empty()
        && core.modified.is_empty()
        && !session.can_undo()
        && session.doc.parts.is_empty()
        && session.doc.body.len() == 1
        && session.doc.shown_text(StoryRef::Body).is_empty()
}

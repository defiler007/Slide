// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The cells in a document.
//!
//! Each is one field in the text, `DOCPROPERTY "Slide.<id>"`, which is a single character: nobody
//! can type inside it, and a new value never moves the caret. What the cells are is kept as one text
//! in the document's own properties, so any other program shows the last values and keeps the rest.

use std::collections::HashMap;

use reports_cells::{Cell, ProjectRef, Report, Shown};
use serde_json::{Value, json};
use wordcraft_doc::{Document, InlineObject, Pos, StoryRef};
use wordcraft_engine::{CmdError, CmdResult, Session};

/// The property with all cells.
const RECORD: &str = "Slide.Cells";
/// What the names of the properties with their texts begin with.
const BEGIN: &str = "Slide.";

/// The cell that a field shows.
pub(crate) fn cell_of(object: &InlineObject) -> Option<&str> {
    let InlineObject::Field { instr, .. } = object else {
        return None;
    };
    let name = instr.trim().strip_prefix("DOCPROPERTY")?.trim();
    // Word adds switches after the name, such as `\* MERGEFORMAT`.
    let name = name.strip_prefix('"')?.split('"').next()?;
    name.strip_prefix(BEGIN).filter(|id| !id.is_empty())
}

/// The cells of a document.
///
/// # Errors
///
/// Fails if there is a record that cannot be read. It must not be written over.
pub(crate) fn report(doc: &Document) -> Result<Report, String> {
    match doc.custom_prop(RECORD) {
        Some(text) => serde_json::from_str(text)
            .map_err(|why| format!("The Slide cells of this report cannot be read: {why}")),
        None => Ok(Report::default()),
    }
}

fn keep(doc: &mut Document, report: &Report) -> Result<(), String> {
    let text = serde_json::to_string(report).map_err(|why| why.to_string())?;
    doc.set_custom_prop(RECORD, &text);
    Ok(())
}

/// Shows the values of cells as they are now. That is no change of the document: it adds no step to
/// undo, and none to save. Whether anything else showed before.
pub(crate) fn show(session: &mut Session, cells: &[Shown]) -> bool {
    let Ok(mut report) = report(&session.doc) else {
        return false;
    };
    let by_id: HashMap<&str, &Shown> = cells.iter().map(|cell| (cell.id.as_str(), cell)).collect();
    let mut news = false;
    for cell in &mut report.cells {
        if let Some(shown) = by_id.get(cell.id.as_str())
            && (cell.last != shown.held || cell.label != shown.label)
        {
            cell.last.clone_from(&shown.held);
            cell.label.clone_from(&shown.label);
            news = true;
        }
    }
    if news && keep(&mut session.doc, &report).is_err() {
        return false;
    }
    for cell in cells {
        let name = format!("{BEGIN}{}", cell.id);
        if report.cell(&cell.id).is_some() && session.doc.custom_prop(&name) != Some(&cell.text) {
            session.doc.set_custom_prop(&name, &cell.text);
        }
    }
    let text_of = |object: &InlineObject| {
        let shown = by_id.get(cell_of(object)?)?;
        Some(shown.text.as_str())
    };
    let is_old = |object: &InlineObject| match object {
        InlineObject::Field { result, .. } => text_of(object).is_some_and(|text| text != result),
        _ => false,
    };
    let mut changed = false;
    session.doc.fill_objects(&is_old, &mut |object| {
        let text = text_of(object).map(str::to_owned);
        if let (InlineObject::Field { result, dirty, .. }, Some(text)) = (object, text) {
            *result = text;
            *dirty = false;
            changed = true;
        }
    });
    if changed {
        let unsaved = session.dirty;
        session.touch();
        session.dirty = unsaved;
    }
    changed
}

/// Where cells are in the text, tables included.
pub(crate) fn places(doc: &Document) -> Vec<(String, Pos)> {
    let mut out = Vec::new();
    for path in doc.para_paths(StoryRef::Body) {
        let Some(para) = doc.para(StoryRef::Body, &path) else {
            continue;
        };
        for (off, object) in para.objects_with_offsets() {
            if let Some(id) = cell_of(object) {
                let at = Pos::new(StoryRef::Body, path.clone(), off);
                out.push((id.to_owned(), at));
            }
        }
    }
    out
}

/// The cell that is selected, or that the caret is right beside.
pub(crate) fn at_caret(session: &Session) -> Option<String> {
    let (a, b) = (&session.sel.anchor, &session.sel.focus);
    let (from, to) = if a <= b { (a, b) } else { (b, a) };
    let para = session.doc.para_at(from)?;
    let same = from.path == to.path && from.story == to.story;
    let end = if same { to.off } else { para.len() };
    let mark = '\u{FFFC}'.len_utf8();
    para.objects_with_offsets()
        .filter(|(off, _)| *off <= end && off + mark >= from.off)
        .find_map(|(_, object)| cell_of(object))
        .map(str::to_owned)
}

/// The parameters for [`put`].
pub(crate) fn to_put(cell: &Cell, project: Option<&ProjectRef>, text: &str, place: bool) -> Value {
    json!({"cell": cell, "project": project, "text": text, "place": place})
}

/// The command that adds a cell, or changes the one with its id, and may put it in the text.
pub(crate) fn put(session: &mut Session, value: &Value) -> CmdResult {
    let bad = |why: serde_json::Error| CmdError::Params(why.to_string());
    let cell: Cell = serde_json::from_value(value["cell"].clone()).map_err(bad)?;
    let project: Option<ProjectRef> =
        serde_json::from_value(value["project"].clone()).map_err(bad)?;
    let text = value["text"].as_str().unwrap_or_default().to_owned();
    let mut report = report(&session.doc).map_err(CmdError::Failed)?;
    if let Some(project) = project {
        let other = report.project.as_ref().filter(|held| held.id != project.id);
        if let Some(other) = other {
            let why = format!("This report is linked to the project “{}”.", other.name);
            return Err(CmdError::Failed(why));
        }
        report.project = Some(project);
    }
    let id = cell.id.clone();
    match report.cells.iter_mut().find(|held| held.id == id) {
        Some(held) => *held = cell,
        None => report.cells.push(cell),
    }
    keep(&mut session.doc, &report).map_err(CmdError::Failed)?;
    let name = format!("{BEGIN}{id}");
    session.doc.set_custom_prop(&name, &text);
    if value["place"].as_bool().unwrap_or_default() {
        let at = session.sel.anchor.clone().max(session.sel.focus.clone());
        let field = InlineObject::Field {
            instr: format!("DOCPROPERTY \"{name}\""),
            result: text,
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        };
        let look = session.typing_props();
        let after = session.doc.insert_object(&at, field, &look)?;
        session.sel = wordcraft_engine::Selection::caret(after);
    }
    Ok(json!({"cell": id}))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use reports_cells::{Gone, Held, Kind, NumberStyle, Shape, Value as Figure, work_out};

    use super::*;
    use crate::commands;

    fn session() -> Session {
        let mut session = Session::new(Document::from_text("Materiality is "));
        commands::add_to(&mut session);
        session.sel = wordcraft_engine::Selection::caret(session.doc.end_of(StoryRef::Body));
        session
    }

    fn cell(id: &str, number: f64) -> Cell {
        Cell {
            id: id.into(),
            label: "Planning · MAT-004 · B5".into(),
            kind: Kind::Link {
                list: "list".into(),
                step: "step".into(),
                cell: None,
            },
            shape: None,
            last: Held {
                value: Figure::Number(number, Shape::Number(0)),
                words: None,
            },
        }
    }

    fn add(session: &mut Session, cell: &Cell, text: &str) {
        session
            .run(commands::PUT, &to_put(cell, None, text, true))
            .unwrap();
    }

    fn shown(session: &Session, number: f64) -> Vec<Shown> {
        let mut report = report(&session.doc).unwrap();
        for cell in &mut report.cells {
            if matches!(cell.kind, Kind::Link { .. }) {
                cell.last.value = Figure::Number(number, Shape::Number(0));
            }
        }
        work_out(&report, Err(Gone::Project), &NumberStyle::default())
    }

    fn text(session: &Session) -> String {
        session.doc.shown_text(StoryRef::Body).trim().to_owned()
    }

    #[test]
    fn a_cell_shows_its_value_without_a_step_to_undo_or_save() {
        let mut session = session();
        add(&mut session, &cell("a", 90000.), "90,000");
        assert_eq!(text(&session), "Materiality is 90,000");
        session.dirty = false;
        let (depth, caret, rev) = (session.undo_depth(), session.sel.clone(), session.rev());
        let now = shown(&session, 120_000.);
        assert!(show(&mut session, &now));
        assert_eq!(text(&session), "Materiality is 120,000");
        assert!(session.rev() != rev, "it is laid out again");
        assert!(!session.dirty);
        assert_eq!((session.undo_depth(), &session.sel), (depth, &caret));
        let rev = session.rev();
        assert!(!show(&mut session, &now), "nothing is new");
        assert_eq!(session.rev(), rev);
    }

    #[test]
    fn values_stay_new_after_undo() {
        let mut session = session();
        add(&mut session, &cell("a", 1.), "1");
        session
            .run("text.insert", &json!({"text": " euro"}))
            .unwrap();
        let now = shown(&session, 2.);
        show(&mut session, &now);
        assert_eq!(text(&session), "Materiality is 2 euro");
        session.run("edit.undo", &json!({})).unwrap();
        assert_eq!(
            text(&session),
            "Materiality is 1",
            "a step holds the whole document"
        );
        assert!(show(&mut session, &now));
        assert_eq!(text(&session), "Materiality is 2");
        session.run("edit.undo", &json!({})).unwrap();
        assert_eq!(text(&session), "Materiality is");
        assert!(report(&session.doc).unwrap().cells.is_empty());
        assert!(!show(&mut session, &now));
        assert!(report(&session.doc).unwrap().cells.is_empty());
    }

    #[test]
    fn cells_come_back_from_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.report.docx");
        let mut session = session();
        add(&mut session, &cell("a", 1. / 3.), "0");
        let before = report(&session.doc).unwrap();
        session.run("file.saveAs", &json!({"path": path})).unwrap();
        let mut again = Session::new(Document::new());
        commands::add_to(&mut again);
        again.run("file.open", &json!({"path": path})).unwrap();
        assert_eq!(report(&again.doc).unwrap(), before);
        assert_eq!(text(&again), "Materiality is 0");
        assert_eq!(places(&again.doc).len(), 1);
        let now = shown(&again, 7.);
        show(&mut again, &now);
        assert_eq!(text(&again), "Materiality is 7");
        assert!(!again.dirty);
        // Update Fields goes by the same value.
        again.run("references.updateFields", &json!({})).ok();
        assert_eq!(text(&again), "Materiality is 7");
    }

    #[test]
    fn the_cell_beside_the_caret_is_found() {
        let mut session = session();
        assert_eq!(at_caret(&session), None);
        add(&mut session, &cell("a", 1.), "1");
        assert_eq!(at_caret(&session).as_deref(), Some("a"));
        session
            .run("text.insert", &json!({"text": " euro"}))
            .unwrap();
        assert_eq!(at_caret(&session), None);
        let word = |instr: &str| {
            cell_of(&InlineObject::Field {
                instr: instr.into(),
                result: String::new(),
                locked: false,
                dirty: false,
                code: false,
                form: String::new(),
            })
            .map(str::to_owned)
        };
        let switched = " DOCPROPERTY  \"Slide.a\"  \\* MERGEFORMAT ";
        assert_eq!(word(switched).as_deref(), Some("a"));
        assert_eq!(word("DOCPROPERTY \"Title\""), None);
    }

    #[test]
    fn a_record_that_cannot_be_read_is_left_alone() {
        let mut session = session();
        session.doc.set_custom_prop(RECORD, "{\"cells\": 5}");
        let params = to_put(&cell("a", 1.), None, "1", true);
        assert!(session.run(commands::PUT, &params).is_err());
        assert_eq!(session.doc.custom_prop(RECORD), Some("{\"cells\": 5}"));
    }
}

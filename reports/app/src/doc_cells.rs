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
use wordcraft_doc::{
    CharProps, ContentControl, ControlLock, Document, InlineObject, Paragraph, Pos, RevisionKind,
    Rgb, StoryRef, TextColor,
};
use wordcraft_engine::cmd::{controls, delete_selection, new_revision};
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
    let was_clean = !clean(&mut session.doc, &report);
    let places = places(&session.doc);
    let mut news = false;
    let mut painted = Vec::new();
    for cell in &mut report.cells {
        let shown = by_id.get(cell.id.as_str());
        if let Some(shown) = shown.filter(|shown| shown.color.is_some() || !cell.plain.is_empty()) {
            let here: Vec<&Pos> = places
                .iter()
                .filter_map(|(id, at)| (*id == cell.id).then_some(at))
                .collect();
            news |= paint(&mut session.doc, cell, shown.color, &here, &mut painted);
        }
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
    let mut changed = !painted.is_empty() || !was_clean;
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

/// The colors that a condition can give, with their names. They are a shade off the usual ones, so
/// that nobody has chosen one: where a text has one of these, it is from here.
pub(crate) const COLORS: [(&str, [u8; 3]); 5] = [
    ("Red", [193, 1, 3]),
    ("Amber", [185, 103, 1]),
    ("Green", [1, 119, 54]),
    ("Blue", [1, 83, 166]),
    ("Gray", [119, 118, 117]),
];

fn is_ours(color: Option<TextColor>) -> bool {
    let Some(TextColor::Rgb(Rgb(r, g, b))) = color else {
        return false;
    };
    COLORS.iter().any(|(_, ours)| *ours == [r, g, b])
}

/// Takes the colors of conditions from all but the cells. New rows and paragraphs, and those that a
/// cell was the last in, take the look of what was there. Whether there were any.
fn clean(doc: &mut Document, report: &Report) -> bool {
    let is_painted = |object: Option<&InlineObject>| {
        let cell = object
            .and_then(cell_of)
            .and_then(|id| report.cell(id))
            .filter(|cell| !cell.plain.is_empty());
        cell.is_some()
    };
    // What the color was before is only known if there is one that it can have been.
    let mut own = report.cells.iter().flat_map(|cell| &cell.plain);
    let first = own.next();
    let own = first.filter(|first| own.all(|other| other == *first));
    let own = own.and_then(|name| TextColor::parse(name));
    let mut any = false;
    let parts = doc.parts.keys().map(|part| StoryRef::Part(*part));
    let stories: Vec<_> = std::iter::once(StoryRef::Body).chain(parts).collect();
    for story in stories {
        for path in doc.para_paths(story) {
            let Some(para) = doc.para(story, &path) else {
                continue;
            };
            let is_mark = is_ours(para.mark.color);
            let ours = para.run_ranges().filter(|(_, look)| is_ours(look.color));
            let mut stray: Vec<(usize, usize)> = Vec::new();
            for (range, _) in ours {
                let mut from = range.start;
                for off in para.object_offsets() {
                    if range.contains(&off) && is_painted(para.object_at(off)) {
                        stray.push((from, off));
                        from = off + MARK;
                    }
                }
                stray.push((from, range.end));
            }
            stray.retain(|(from, to)| from < to);
            if !is_mark && stray.is_empty() {
                continue;
            }
            let Ok(para) = doc.para_mut(story, &path) else {
                continue;
            };
            for (from, to) in stray {
                any |= para.format(from, to, &|look| look.color = own).is_ok();
            }
            if is_mark {
                para.mark.color = own;
                para.touch();
                any = true;
            }
        }
    }
    any
}

/// The own color of a cell with that of a condition, at place `number` of `count`.
fn plain_at(cell: &Cell, number: usize, count: usize) -> Option<&String> {
    static NONE: String = String::new();
    if cell.plain.len() == count {
        return cell.plain.get(number);
    }
    // With a place more or less nobody knows which is which. White on a dark table must not get on
    // the white page.
    let first = cell.plain.first()?;
    let is_same = cell.plain.iter().all(|other| other == first);
    Some(if is_same { first } else { &NONE })
}

/// Gives the text of a cell at `places` the color of a condition, or the one it had before. Where
/// that changed is added to `painted`. Whether there is something new to keep about the cell.
fn paint(
    doc: &mut Document,
    cell: &mut Cell,
    color: Option<[u8; 3]>,
    places: &[&Pos],
    painted: &mut Vec<Pos>,
) -> bool {
    let color = color.map(|[r, g, b]| Some(TextColor::Rgb(Rgb(r, g, b))));
    // A cell that is cut may be pasted again.
    if places.is_empty() || color.is_some_and(|color| !is_ours(color)) {
        return false;
    }
    let mut plain = Vec::new();
    for (number, at) in places.iter().enumerate() {
        let Some(para) = doc.para(at.story, &at.path) else {
            continue;
        };
        let now = para.props_of_char(at.off).color;
        let held = plain_at(cell, number, places.len());
        // A color that is of no condition was chosen by someone, even while there was one of those.
        let own = held.filter(|_| is_ours(now)).cloned();
        let own = own.unwrap_or_else(|| match now {
            Some(TextColor::Rgb(color)) => color.hex(),
            Some(TextColor::Auto) => "auto".into(),
            // It has that of the paragraph.
            None => String::new(),
        });
        let wanted = color.unwrap_or_else(|| TextColor::parse(&own));
        plain.push(own);
        let end = at.off + MARK;
        let done = now != wanted
            && doc.para_mut(at.story, &at.path).is_ok_and(|para| {
                para.format(at.off, end, &|look| look.color = wanted)
                    .is_ok()
            });
        if done {
            painted.push((*at).clone());
        }
    }
    if color.is_none() {
        plain.clear();
    }
    let news = cell.plain != plain;
    cell.plain = plain;
    news
}

/// The own color of the cell at `at`, where a text of `color` has that from a condition of the cell.
/// Without a color of its own that is `Some(None)`.
#[expect(
    clippy::option_option,
    reason = "to have no color of its own is an answer"
)]
fn plain_of(doc: &Document, at: &Pos, color: Option<TextColor>) -> Option<Option<TextColor>> {
    if !is_ours(color) {
        return None;
    }
    let id = cell_of(doc.para_at(at)?.object_at(at.off)?)?;
    let report = report(doc).ok()?;
    let cell = report.cell(id)?;
    if let [only] = cell.plain.as_slice() {
        return Some(TextColor::parse(only));
    }
    let places: Vec<_> = places(doc)
        .into_iter()
        .filter(|(held, _)| held == id)
        .collect();
    let number = places.iter().position(|(_, held)| held == at)?;
    let plain = plain_at(cell, number, places.len())?;
    Some(TextColor::parse(plain))
}

/// The look of what is typed next, where it would have the color of the condition of a cell.
fn plain_look(session: &Session) -> Option<CharProps> {
    if session.waiting().is_some() {
        return None;
    }
    let (mut from, _) = session.sel.ordered();
    // It takes the look of the first that is selected, or else of what is before the caret.
    let look = if session.sel.is_collapsed() {
        from.off = from.off.saturating_sub(MARK);
        session.caret_props()
    } else {
        session.typing_props()
    };
    let color = plain_of(&session.doc, &from, look.color)?;
    Some(CharProps { color, ..look })
}

/// What is typed beside a cell, or in its place, must not take the color of its condition. `held` is
/// what this did to the document last.
pub(crate) fn keep_plain(session: &mut Session, held: &mut Option<CharProps>) {
    // The caret may be elsewhere now. What someone chose meanwhile stays.
    if held
        .take()
        .is_some_and(|held| session.pending.as_ref() == Some(&held))
    {
        session.pending = None;
    }
    if let Some(look) = plain_look(session) {
        session.pending = Some(look.clone());
        *held = Some(look);
    }
}

/// The length of a cell in the text, which is that of any object.
pub(crate) const MARK: usize = '\u{FFFC}'.len_utf8();

/// Where cells are in the text, with tables, headers, footers, notes and text boxes.
pub(crate) fn places(doc: &Document) -> Vec<(String, Pos)> {
    let parts = doc.parts.keys().map(|part| StoryRef::Part(*part));
    let mut out = Vec::new();
    for story in std::iter::once(StoryRef::Body).chain(parts) {
        for path in doc.para_paths(story) {
            let Some(para) = doc.para(story, &path) else {
                continue;
            };
            for (off, object) in para.objects_with_offsets() {
                if let Some(id) = cell_of(object) {
                    let at = Pos::new(story, path.clone(), off);
                    out.push((id.to_owned(), at));
                }
            }
        }
    }
    out
}

/// Whether the cell at `off` has a lock around it: a content control of its own that can be neither
/// changed nor deleted. Word keeps to it too.
fn is_locked(para: &Paragraph, id: &str, off: usize) -> bool {
    let before = off.checked_sub(MARK).and_then(|at| para.object_at(at));
    let after = para.object_at(off + MARK);
    let is_ours = |control: &ContentControl| control.tag.strip_prefix(BEGIN) == Some(id);
    matches!(before, Some(InlineObject::ControlStart { control }) if is_ours(control))
        && matches!(after, Some(InlineObject::ControlEnd))
}

/// Puts a lock around a cell wherever it is, or takes it off.
fn lock(session: &mut Session, cell: &Cell) -> Result<(), CmdError> {
    let places = places(&session.doc);
    let mut controls = 0;
    // From the last, so that the places before stay right.
    for (_, at) in places.iter().rev().filter(|(id, _)| *id == cell.id) {
        let para = session.doc.para_mut(at.story, &at.path)?;
        if is_locked(para, &cell.id, at.off) == cell.locked {
            continue;
        }
        if cell.locked {
            let mut look = para.props_of_char(at.off).clone();
            if is_ours(look.color) {
                // Only the cell itself has the color of its condition.
                let plain = cell.plain.first();
                look.color = plain.and_then(|name| TextColor::parse(name));
            }
            controls += 1;
            let control = ContentControl {
                id: Some(control_id(&cell.id, controls)),
                tag: format!("{BEGIN}{}", cell.id),
                title: cell.label.chars().take(60).collect(),
                lock: ControlLock::SdtContentLocked,
                ..ContentControl::default()
            };
            let start = InlineObject::ControlStart {
                control: Box::new(control),
            };
            para.insert_object(at.off + MARK, InlineObject::ControlEnd, &look)?;
            para.insert_object(at.off, start, &look)?;
        } else {
            para.delete(at.off + MARK, at.off + 2 * MARK)?;
            para.delete(at.off - MARK, at.off)?;
        }
        // The caret stays where it is in the text.
        for end in [&mut session.sel.anchor, &mut session.sel.focus] {
            if end.story != at.story || end.path != at.path {
                continue;
            }
            if cell.locked {
                if end.off > at.off {
                    end.off += 2 * MARK;
                }
            } else {
                let gone = [at.off - MARK, at.off + MARK];
                end.off -= gone.into_iter().filter(|from| *from < end.off).count() * MARK;
            }
        }
    }
    Ok(())
}

/// The number of a lock. Word wants each to have another one.
fn control_id(cell: &str, number: i64) -> i64 {
    let sum = cell.bytes().fold(17_i64, |sum, byte| {
        (sum * 31 + i64::from(byte)) % 1_000_000_007
    });
    (sum + number) % i64::from(i32::MAX) + 1
}

/// The cell that is selected, or that the caret is right beside.
pub(crate) fn at_caret(session: &Session) -> Option<String> {
    let (a, b) = (&session.sel.anchor, &session.sel.focus);
    let (from, to) = if a <= b { (a, b) } else { (b, a) };
    let para = session.doc.para_at(from)?;
    let same = from.path == to.path && from.story == to.story;
    let last = if same { to.off } else { para.len() };
    para.objects_with_offsets()
        .filter_map(|(off, object)| Some((off, cell_of(object)?)))
        .find(|(off, id)| {
            // Beside its lock is beside the cell.
            let lock = if is_locked(para, id, *off) { MARK } else { 0 };
            off - lock <= last && off + MARK + lock >= from.off
        })
        .map(|(_, id)| id.to_owned())
}

/// Where cells are in what the document shows. A note whose number was deleted, or the header of a
/// first page that is like the others, is still in it.
pub(crate) fn shown_places(doc: &Document) -> Vec<(String, Pos)> {
    let shown = doc.shown_stories();
    let mut places = places(doc);
    places.retain(|(_, at)| shown.contains(&at.story));
    places
}

/// The parameters of the command that puts the caret behind the first place of a cell, if it is in
/// the text.
pub(crate) fn to_go(doc: &Document, id: &str) -> Option<Value> {
    let mut places = shown_places(doc).into_iter();
    let (_, mut at) = places.find(|(held, _)| held == id)?;
    at.off += MARK;
    Some(json!({"pos": at}))
}

/// Whether a cell is still as `before`, but for what changes by itself.
pub(crate) fn is_unchanged(doc: &Document, before: &Cell) -> bool {
    let Ok(report) = report(doc) else {
        return false;
    };
    report.cell(&before.id).is_some_and(|now| {
        let set = Cell {
            label: now.label.clone(),
            plain: now.plain.clone(),
            last: now.last.clone(),
            ..before.clone()
        };
        set == *now
    })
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
    let is_shown = value["place"].as_bool().unwrap_or_default();
    let mut look = None;
    if is_shown {
        let at = session.sel.ordered().1;
        look = plain_look(session).or_else(|| Some(session.typing_props()));
        session.sel = wordcraft_engine::Selection::caret(at);
        // Out of the lock of a cell that the caret is beside, as for typed text.
        if let Some(own) = controls::prepare_edit(session)? {
            delete_selection(session)?;
            look = Some(own);
        }
    }
    match report.cells.iter_mut().find(|held| held.id == id) {
        Some(held) => {
            // The document has the color of a condition as before.
            let plain = std::mem::take(&mut held.plain);
            *held = Cell {
                plain,
                ..cell.clone()
            };
        }
        None => report.cells.push(cell.clone()),
    }
    keep(&mut session.doc, &report).map_err(CmdError::Failed)?;
    let name = format!("{BEGIN}{id}");
    session.doc.set_custom_prop(&name, &text);
    if let Some(look) = look {
        let at = session.sel.focus.clone();
        let field = InlineObject::Field {
            instr: format!("DOCPROPERTY \"{name}\""),
            result: text,
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        };
        // It is no part of a change that was tracked beside it.
        let is_tracked = session.doc.settings.track_changes;
        let look = CharProps {
            ins: is_tracked.then(|| new_revision(session, RevisionKind::Insert)),
            del: None,
            fmt_change: None,
            ..look
        };
        let after = session.doc.insert_object(&at, field, &look)?;
        session.sel = wordcraft_engine::Selection::caret(after);
    }
    let held = report.cells.into_iter().find(|held| held.id == id);
    lock(session, &held.unwrap_or(cell))?;
    Ok(json!({"cell": id}))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use reports_cells::{
        ColorRule, Gone, Kind, NumberStyle, Shape, Value as Figure, When, work_out,
    };

    use super::*;
    use crate::commands;

    fn session() -> Session {
        let mut session = Session::new(Document::from_text("Materiality is "));
        commands::add_to(&mut session);
        session.sel = wordcraft_engine::Selection::caret(session.doc.end_of(StoryRef::Body));
        session
    }

    fn cell(id: &str, number: f64) -> Cell {
        let kind = Kind::Link {
            list: "list".into(),
            step: "step".into(),
            cell: None,
        };
        let mut cell = Cell::new(id.into(), "Planning · MAT-004 · B5".into(), kind);
        cell.last.value = Figure::Number(number, Shape::Number(0));
        cell
    }

    #[test]
    fn no_color_of_a_condition_stays_where_it_is_not() {
        // The cell is alone in its paragraph, and is deleted.
        let mut session = red();
        session.run("caret.docStart", &json!({})).unwrap();
        for _ in "Materiality is ".chars() {
            assert!(run(&mut session, "text.delete"));
        }
        let low = shown(&session, -5.);
        show(&mut session, &low);
        assert_eq!(color(&session, 0), RED);
        assert!(run(&mut session, "text.delete"));
        let mark = |session: &Session| session.doc.para_at(&session.sel.focus).unwrap().mark.color;
        assert_eq!(mark(&session), RED, "the engine does so");
        session.dirty = false;
        assert!(show(&mut session, &low));
        assert_eq!(mark(&session), None);
        assert!(!session.dirty && !show(&mut session, &low));

        // A row that is added below the cell.
        let mut session = red();
        let params = json!({"rows": 1, "cols": 2});
        session.run("insert.table", &params).unwrap();
        let cell = report(&session.doc).unwrap().cells[0].clone();
        add(&mut session, &cell, "-5");
        show(&mut session, &low);
        assert_eq!(places(&session.doc).len(), 2);
        assert!(run(&mut session, "table.insertRowBelow"));
        show(&mut session, &low);
        let marks = |session: &Session| {
            let paths = session.doc.para_paths(StoryRef::Body);
            let mark = |path| session.doc.para(StoryRef::Body, path).unwrap().mark.color;
            paths.iter().map(mark).collect::<Vec<_>>()
        };
        assert!(marks(&session).len() > 4);
        assert!(marks(&session).iter().all(Option::is_none));
        assert_eq!(color(&session, 0), RED);
    }

    #[test]
    fn a_tracked_change_beside_a_cell_is_not_its_own() {
        let mut session = session();
        write(&mut session, "5000");
        session.doc.settings.track_changes = true;
        session.author = "Someone".into();
        for _ in 0..4 {
            assert!(run(&mut session, "text.backspace"));
        }
        let at = session.doc.end_of(StoryRef::Body);
        session.set_selection(wordcraft_engine::Selection::caret(at));
        add(&mut session, &cell("a", -5.), "-5");
        let look = |session: &Session| {
            let at = places(&session.doc)[0].1.clone();
            let para = session.doc.para_at(&at).unwrap();
            para.props_of_char(at.off).clone()
        };
        assert!(look(&session).del.is_none() && look(&session).ins.is_some());

        // Nor is there a change of its color.
        let mut session = red();
        session.doc.settings.track_changes = true;
        let mut cell = report(&session.doc).unwrap().cells[0].clone();
        cell.required = true;
        change(&mut session, &cell);
        assert!(look(&session).fmt_change.is_none());
    }

    #[test]
    fn a_cell_in_a_deleted_note_is_not_shown() {
        let mut session = session();
        assert!(run(&mut session, "references.footnote"));
        add(&mut session, &cell("a", 1.), "1");
        assert!(to_go(&session.doc, "a").is_some());
        let end = session.doc.end_of(StoryRef::Body);
        session.set_selection(wordcraft_engine::Selection::caret(end));
        for _ in 0..2 {
            run(&mut session, "text.backspace");
        }
        assert_eq!(text(&session), "Materiality is");
        assert!(shown_places(&session.doc).is_empty());
        assert!(to_go(&session.doc, "a").is_none());
    }

    fn go_to(session: &mut Session, id: &str) -> bool {
        let Some(at) = to_go(&session.doc, id) else {
            return false;
        };
        session.run("caret.set", &at).is_ok()
    }

    fn change(session: &mut Session, cell: &Cell) {
        session
            .run(commands::PUT, &to_put(cell, None, "1", false))
            .unwrap();
    }

    fn run(session: &mut Session, id: &str) -> bool {
        session.run(id, &json!({})).is_ok()
    }

    fn write(session: &mut Session, text: &str) {
        session.run("text.insert", &json!({"text": text})).unwrap();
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
    fn text_is_typed_and_deleted_around_a_cell() {
        let mut session = session();
        add(&mut session, &cell("a", 1.), "1");
        write(&mut session, " euro");
        session.run("caret.docStart", &json!({})).unwrap();
        write(&mut session, "The ");
        assert_eq!(text(&session), "The Materiality is 1 euro");
        let at = places(&session.doc)[0].1.clone();
        session.sel = wordcraft_engine::Selection::caret(at);
        write(&mut session, "€");
        assert_eq!(text(&session), "The Materiality is €1 euro");
        assert!(run(&mut session, "text.delete"));
        assert_eq!(text(&session), "The Materiality is € euro");
        assert!(places(&session.doc).is_empty());
        assert!(run(&mut session, "edit.undo"));
        assert_eq!(places(&session.doc).len(), 1);
    }

    #[test]
    fn cells_are_found_in_headers_boxes_and_notes() {
        for command in ["insert.editHeader", "insert.textBox", "references.footnote"] {
            let mut session = session();
            assert!(run(&mut session, command));
            assert_ne!(session.sel.focus.story, StoryRef::Body, "{command}");
            add(&mut session, &cell("a", 1.), "1");
            let found = places(&session.doc);
            assert_eq!(found.len(), 1, "{command}");
            assert_eq!(found[0].1.story, session.sel.focus.story);
            assert_eq!(at_caret(&session).as_deref(), Some("a"));
        }
    }

    #[test]
    fn a_locked_cell_is_neither_deleted_nor_changed() {
        let mut session = session();
        let mut cell = cell("a", 1.);
        add(&mut session, &cell, "1");
        write(&mut session, " euro");
        cell.locked = true;
        change(&mut session, &cell);
        assert_eq!(text(&session), "Materiality is 1 euro");
        assert_eq!(at_caret(&session), None, "the caret stays at the end");
        write(&mut session, "s");
        assert_eq!(text(&session), "Materiality is 1 euros");

        assert!(go_to(&mut session, "a"));
        assert_eq!(at_caret(&session).as_deref(), Some("a"));
        run(&mut session, "text.backspace");
        run(&mut session, "text.delete");
        run(&mut session, "text.deleteWordBack");
        assert!(run(&mut session, "select.all"));
        run(&mut session, "text.backspace");
        run(&mut session, "edit.cut");
        assert_eq!(places(&session.doc).len(), 1);
        assert!(go_to(&mut session, "a"));
        write(&mut session, "!");
        assert!(text(&session).contains("1!"), "{}", text(&session));
        // It still shows what is new.
        let now = shown(&session, 2.);
        show(&mut session, &now);
        assert!(text(&session).contains("2!"), "{}", text(&session));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.report.docx");
        session.run("file.saveAs", &json!({"path": path})).unwrap();
        session.run("file.open", &json!({"path": path})).unwrap();
        assert!(go_to(&mut session, "a"));
        run(&mut session, "text.backspace");
        assert_eq!(places(&session.doc).len(), 1, "also after it was saved");

        cell.locked = false;
        change(&mut session, &cell);
        assert!(session.doc.control_ranges(StoryRef::Body).is_empty());
        assert_eq!(at_caret(&session).as_deref(), Some("a"));
        assert!(run(&mut session, "text.backspace"));
        assert!(places(&session.doc).is_empty(), "{}", text(&session));
    }

    /// A document with a cell that is red below 0, and is.
    fn red() -> Session {
        let mut session = session();
        let mut cell = cell("a", -5.);
        cell.colors.push(ColorRule {
            when: When::Below,
            limit: "0".into(),
            color: COLORS[0].1,
        });
        add(&mut session, &cell, "-5");
        let low = shown(&session, -5.);
        assert!(show(&mut session, &low));
        assert_eq!(color(&session, 0), RED);
        session
    }

    const RED: Option<TextColor> = Some(TextColor::Rgb(Rgb(193, 1, 3)));

    fn paint_place(session: &mut Session, number: usize, own: Option<TextColor>) {
        let at = places(&session.doc)[number].1.clone();
        let para = session.doc.para_mut(at.story, &at.path).unwrap();
        para.format(at.off, at.off + MARK, &|look| look.color = own)
            .unwrap();
    }

    #[test]
    fn a_cell_beside_a_locked_one_is_not_in_its_lock() {
        let mut session = session();
        let mut locked = cell("a", 1.);
        locked.locked = true;
        add(&mut session, &locked, "1");
        assert!(go_to(&mut session, "a"));
        add(&mut session, &cell("b", 2.), "2");
        locked.locked = false;
        change(&mut session, &locked);
        assert!(session.doc.control_ranges(StoryRef::Body).is_empty());
        locked.locked = true;
        change(&mut session, &locked);
        assert!(go_to(&mut session, "b"));
        assert!(run(&mut session, "text.backspace"));
        let left = places(&session.doc);
        assert_eq!(left.len(), 1, "only the locked one stays");
        assert_eq!(left[0].0, "a");
    }

    #[test]
    fn the_look_beside_a_cell_does_not_go_elsewhere() {
        let mut session = red();
        let mut held = None;
        keep_plain(&mut session, &mut held);
        assert!(held.is_some() && session.pending == held);
        session.set_selection(wordcraft_engine::Selection::caret(Pos::body(0, 3)));
        keep_plain(&mut session, &mut held);
        assert!(held.is_none() && session.pending.is_none());
        // What someone chose is left alone.
        assert!(go_to(&mut session, "a"));
        keep_plain(&mut session, &mut held);
        assert!(run(&mut session, "format.bold"));
        let chosen = session.pending.clone();
        assert!(chosen.is_some() && chosen != held);
        keep_plain(&mut session, &mut held);
        assert_eq!(session.pending, chosen);
    }

    #[test]
    fn each_place_of_a_cell_gets_its_own_color_back() {
        let white = Some(TextColor::Rgb(Rgb(255, 255, 255)));
        let blue = Some(TextColor::Rgb(Rgb(0, 0, 255)));
        let mut session = red();
        let high = shown(&session, 5.);
        let low = shown(&session, -5.);
        show(&mut session, &high);
        let instr = InlineObject::Field {
            instr: "DOCPROPERTY \"Slide.a\"".into(),
            result: "5".into(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        };
        let end = session.doc.end_of(StoryRef::Body);
        let look = CharProps::default();
        session.doc.insert_object(&end, instr, &look).unwrap();
        paint_place(&mut session, 1, white);
        let colors = |session: &Session| {
            let places = places(&session.doc);
            let color = |(_, at): &(String, Pos)| {
                let para = session.doc.para(at.story, &at.path).unwrap();
                para.props_of_char(at.off).color
            };
            places.iter().map(color).collect::<Vec<_>>()
        };
        show(&mut session, &low);
        assert_eq!(colors(&session), [RED, RED]);
        show(&mut session, &high);
        assert_eq!(colors(&session), [None, white]);
        // A color that is chosen meanwhile is its own.
        show(&mut session, &low);
        paint_place(&mut session, 0, blue);
        show(&mut session, &low);
        assert_eq!(colors(&session), [RED, RED]);
        show(&mut session, &high);
        assert_eq!(colors(&session), [blue, white]);
    }

    #[test]
    fn a_new_paragraph_behind_a_cell_is_not_in_its_color() {
        let mut session = red();
        assert!(run(&mut session, "text.newParagraph"));
        let mark = |session: &Session| session.doc.para_at(&session.sel.focus).unwrap().mark.color;
        assert_eq!(mark(&session), RED, "the engine does so");
        let low = shown(&session, -5.);
        show(&mut session, &low);
        assert_eq!(mark(&session), None);
        assert_eq!(color(&session, 0), RED);
    }

    #[test]
    fn what_replaces_a_cell_is_not_in_its_color() {
        let mut session = red();
        let at = places(&session.doc)[0].1.clone();
        let mut end = at.clone();
        end.off += MARK;
        session.set_selection(wordcraft_engine::Selection {
            anchor: at.clone(),
            focus: end,
        });
        keep_plain(&mut session, &mut None);
        write(&mut session, "none");
        assert_eq!(text(&session), "Materiality is none");
        let para = session.doc.para_at(&at).unwrap();
        assert_eq!(para.props_of_char(at.off).color, None);
    }

    #[test]
    fn other_conditions_do_not_take_the_old_color_for_its_own() {
        let mut session = red();
        let [_, _, (_, green), ..] = COLORS;
        let mut cell = report(&session.doc).unwrap().cells[0].clone();
        cell.colors[0].color = green;
        change(&mut session, &cell);
        let now = shown(&session, -5.);
        show(&mut session, &now);
        let [r, g, b] = green;
        assert_eq!(color(&session, 0), Some(TextColor::Rgb(Rgb(r, g, b))));
        let high = shown(&session, 5.);
        show(&mut session, &high);
        assert_eq!(color(&session, 0), None);
    }

    #[test]
    fn a_cell_that_is_cut_gets_its_own_color_back() {
        let mut session = red();
        let low = shown(&session, -5.);
        let at = places(&session.doc)[0].1.clone();
        let mut end = at.clone();
        end.off += MARK;
        session.set_selection(wordcraft_engine::Selection {
            anchor: at,
            focus: end,
        });
        assert!(run(&mut session, "edit.cut"));
        show(&mut session, &low);
        assert!(run(&mut session, "edit.paste"));
        assert_eq!(places(&session.doc).len(), 1);
        show(&mut session, &low);
        let high = shown(&session, 5.);
        show(&mut session, &high);
        assert_eq!(color(&session, 0), None);
    }

    fn color(session: &Session, back: usize) -> Option<TextColor> {
        let at = &places(&session.doc)[0].1;
        let para = session.doc.para(at.story, &at.path).unwrap();
        para.props_of_char(at.off + back).color
    }

    #[test]
    fn a_color_comes_and_goes_with_its_condition() {
        let blue = Some(TextColor::Rgb(Rgb(0, 0, 255)));
        for own in [None, blue, Some(TextColor::Auto)] {
            let mut session = session();
            let mut cell = cell("a", 1.);
            add(&mut session, &cell, "1");
            paint_place(&mut session, 0, own);
            cell.colors.push(ColorRule {
                when: When::Below,
                limit: "0".into(),
                color: COLORS[0].1,
            });
            change(&mut session, &cell);
            session.dirty = false;
            let low = shown(&session, -5.);
            assert!(show(&mut session, &low));
            assert_eq!(color(&session, 0), RED);
            assert!(!show(&mut session, &low), "nothing is new");
            assert!(!session.dirty);
            // Changing the cell meanwhile does not take red for its own color.
            cell.required = true;
            change(&mut session, &cell);
            show(&mut session, &low);
            assert_eq!(color(&session, 0), RED);
            // What is typed beside it is not red.
            assert!(go_to(&mut session, "a"));
            keep_plain(&mut session, &mut None);
            write(&mut session, "x");
            assert_eq!(color(&session, MARK), own);
            let high = shown(&session, 5.);
            assert!(show(&mut session, &high));
            assert_eq!(color(&session, 0), own);
            assert!(report(&session.doc).unwrap().cells[0].plain.is_empty());
        }
    }

    #[test]
    fn a_change_from_elsewhere_is_seen_and_a_new_value_is_none() {
        let mut session = red();
        let before = report(&session.doc).unwrap().cells[0].clone();
        let high = shown(&session, 5.);
        show(&mut session, &high);
        assert!(is_unchanged(&session.doc, &before));
        let mut other = before.clone();
        other.locked = true;
        change(&mut session, &other);
        assert!(!is_unchanged(&session.doc, &before));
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

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The cells in a document.
//!
//! Each is one field in the text, `DOCPROPERTY "Slide.<id>"`, which is a single character: nobody
//! can type inside it, and a new value never moves the caret. What the cells are is kept as one text
//! in the document's own properties, so any other program shows the last values and keeps the rest.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use reports_cells::{Cell, Held, NumberStyle, Place, ProjectRef, Report, Shown, Tag};
use serde_json::{Value, json};
use wordcraft_doc::{
    Block, Blocks, CharProps, ContentControl, ControlLock, Document, InlineObject, Paragraph, Pos,
    RevisionKind, Rgb, StoryRef, TextColor,
};
use wordcraft_engine::cmd::{controls, delete_selection, new_revision};
use wordcraft_engine::{CmdError, CmdResult, Session};

use crate::numbers;

/// The property with all cells.
pub(crate) const RECORD: &str = "Slide.Cells";
/// How long a piece of that text is at most. In an OpenDocument file 4096 characters are read.
const PIECE: usize = 4000;
/// What the names of the properties with their texts begin with.
const BEGIN: &str = "Slide.";

/// The cell that a field shows.
pub(crate) fn cell_of(object: &InlineObject) -> Option<&str> {
    match object {
        InlineObject::Field { instr, .. } => cell_in(instr),
        _ => None,
    }
}

/// The cell that the code of a field names.
fn cell_in(instr: &str) -> Option<&str> {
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
    let Some(first) = doc.custom_prop(RECORD) else {
        return Ok(Report::default());
    };
    let mut text = first.to_owned();
    for number in 2.. {
        match doc.custom_prop(&piece_name(number)) {
            Some(piece) => text.push_str(piece),
            None => break,
        }
    }
    serde_json::from_str(&text)
        .map_err(|why| format!("The Slide cells of this report cannot be read: {why}"))
}

fn piece_name(number: usize) -> String {
    format!("{RECORD}.{number}")
}

/// Cuts a text in pieces that no format shortens. None begins or ends with a space, which may get
/// lost.
fn pieces(mut text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    while let Some((end, _)) = text.char_indices().nth(PIECE) {
        let is_good = |at: &usize| {
            text.is_char_boundary(*at)
                && !text[..*at].ends_with(char::is_whitespace)
                && !text[*at..].starts_with(char::is_whitespace)
        };
        let end = (1..=end).rev().find(is_good).unwrap_or(end);
        let (piece, rest) = text.split_at(end);
        out.push(piece);
        text = rest;
    }
    out.push(text);
    out
}

fn keep(doc: &mut Document, report: &Report) -> Result<(), String> {
    let text = serde_json::to_string(report).map_err(|why| why.to_string())?;
    let pieces = pieces(&text);
    for (ix, piece) in pieces.iter().enumerate() {
        let name = if ix == 0 {
            RECORD.to_owned()
        } else {
            piece_name(ix + 1)
        };
        doc.set_custom_prop(&name, piece);
    }
    let surplus =
        (pieces.len() + 1..).take_while(|number| doc.custom_prop(&piece_name(*number)).is_some());
    let surplus: Vec<usize> = surplus.collect();
    for number in surplus {
        doc.remove_custom_prop(&piece_name(number));
    }
    Ok(())
}

/// Keeps how numbers are written in the report.
pub(crate) fn keep_numbers(doc: &mut Document, style: NumberStyle) -> Result<(), String> {
    let mut report = report(doc)?;
    report.numbers = Some(style);
    keep(doc, &report)
}

/// Keeps where the project of the report is, which is no change to save.
pub(crate) fn keep_place(session: &mut Session, root: &Path) {
    if let Ok(mut report) = report(&session.doc)
        && let Some(project) = &mut report.project
    {
        project.path = root.to_path_buf();
        // It was read from there, so it can be written.
        let _ = keep(&mut session.doc, &report);
    }
}

/// The command that ties the report to its project in another place, or to another project. The
/// document shows the same until that was read.
pub(crate) fn tie(session: &mut Session, value: &Value) -> CmdResult {
    let report: Report = serde_json::from_value(value["report"].clone())
        .map_err(|why| CmdError::Params(why.to_string()))?;
    keep(&mut session.doc, &report).map_err(CmdError::Failed)?;
    Ok(Value::Null)
}

/// Forgets the cells that are no longer in the text, unless a formula works with them: nobody who
/// gets the file should find their values. For a document that was just opened, as undo could bring
/// them back.
pub(crate) fn drop_deleted(session: &mut Session) {
    let Ok(mut report) = report(&session.doc) else {
        return;
    };
    // Properties with such names are of someone else where there never were cells.
    if session.can_undo() || session.doc.custom_prop(RECORD).is_none() {
        return;
    }
    let wanted = needed(&session.doc, &report, None);
    let count = report.cells.len();
    report.cells.retain(|cell| wanted.contains(&cell.id));
    let tags = std::mem::take(&mut report.tags);
    report.set_tags(&tags);
    let places = std::mem::take(&mut report.places);
    report.set_places(&places);
    if report.cells.len() < count && keep(&mut session.doc, &report).is_err() {
        return;
    }
    session.doc.custom_props.retain(|prop| {
        let id = prop.name.strip_prefix(BEGIN);
        id.is_none_or(|id| prop.name.starts_with(RECORD) || wanted.contains(id))
    });
}

/// The cells in the text, without the one `except`, and all that their formulas work with.
fn needed(doc: &Document, report: &Report, except: Option<&str>) -> HashSet<String> {
    let mut out = HashSet::new();
    for story in stories(doc) {
        for path in doc.para_paths(story) {
            let objects = doc.para(story, &path).into_iter();
            let ids = objects.flat_map(|para| &para.objects).filter_map(|object| {
                match object {
                    // Word leaves one like this while a change in it is tracked. It is a cell
                    // again once that is accepted.
                    InlineObject::FieldStart { instr, .. } => cell_in(instr),
                    _ => cell_of(object),
                }
            });
            let ids = ids.filter(|id| Some(*id) != except);
            out.extend(ids.map(str::to_owned));
        }
    }
    loop {
        let cells = report.cells.iter();
        let used: Vec<String> = cells
            .filter(|cell| out.contains(&cell.id))
            .flat_map(|cell| report.used_by(cell))
            .filter(|id| Some(*id) != except)
            .map(str::to_owned)
            .collect();
        let count = out.len();
        out.extend(used);
        if out.len() == count {
            return out;
        }
    }
}

/// Shows the values of cells as they are now. That is no change of the document: it adds no step to
/// undo, and none to save. Whether anything else showed before.
/// `tags` are those of the project and `named` the cells of its checklists that formulas name, once
/// it was looked at.
pub(crate) fn show(
    session: &mut Session,
    cells: &[Shown],
    tags: Option<&[Tag]>,
    named: Option<&[Place]>,
) -> bool {
    let Ok(mut report) = report(&session.doc) else {
        return false;
    };
    let by_id: HashMap<&str, &Shown> = cells.iter().map(|cell| (cell.id.as_str(), cell)).collect();
    let was_clean = !clean(&mut session.doc, &report);
    // It only fails where there is no paragraph, and all of these were just found.
    let was_right = !fix_locks(session, &report).unwrap_or(true);
    let places = places(&session.doc);
    let mut news = false;
    // One that was deleted can be pasted again, but nobody who gets the file should find its value.
    // An undo brings back its own.
    let wanted = needed(&session.doc, &report, None);
    let mut painted = Vec::new();
    for cell in &mut report.cells {
        if !wanted.contains(&cell.id) {
            news |= std::mem::take(&mut cell.last) != Held::default();
            session
                .doc
                .remove_custom_prop(&format!("{BEGIN}{}", cell.id));
            continue;
        }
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
    let before = (report.tags.clone(), report.places.clone());
    if let Some(tags) = tags {
        report.set_tags(tags);
    }
    if let Some(named) = named {
        add_places(&mut report, named);
    }
    if report.cells.iter().any(|cell| !wanted.contains(&cell.id)) {
        let mut left = report.clone();
        left.cells.retain(|cell| wanted.contains(&cell.id));
        left.set_tags(&report.tags);
        left.set_places(&report.places);
        (report.tags, report.places) = (left.tags, left.places);
    }
    news |= before != (report.tags.clone(), report.places.clone());
    if news && keep(&mut session.doc, &report).is_err() {
        return false;
    }
    for cell in cells {
        let name = format!("{BEGIN}{}", cell.id);
        if wanted.contains(&cell.id) && session.doc.custom_prop(&name) != Some(&cell.text) {
            session.doc.set_custom_prop(&name, &cell.text);
        }
    }
    let mut changed = !painted.is_empty() || !was_clean || !was_right;
    for (id, at) in &places {
        let Some(shown) = by_id.get(id.as_str()) else {
            continue;
        };
        let is_old = session.doc.para_at(at).is_some_and(|para| {
            // One that is struck out says what was there, as in a comparison of two reports.
            let is_struck = para.props_of_char(at.off).del.is_some();
            let object = para.object_at(at.off);
            !is_struck
                && matches!(object, Some(InlineObject::Field { result, .. }) if *result != shown.text)
        });
        if is_old
            && let Ok(para) = session.doc.para_mut(at.story, &at.path)
            && let Some(InlineObject::Field { result, dirty, .. }) = para.object_at_mut(at.off)
        {
            result.clone_from(&shown.text);
            *dirty = false;
            para.touch();
            changed = true;
        }
    }
    if changed {
        let unsaved = session.dirty;
        session.touch();
        session.dirty = unsaved;
    }
    changed
}

/// Takes what is in cells of checklists now. What is not said of others stays, as long as a formula
/// names them. Whether anything is new.
pub(crate) fn add_places(report: &mut Report, now: &[Place]) -> bool {
    let before = std::mem::take(&mut report.places);
    let is_other = |held: &&Place| now.iter().all(|place| place.link != held.link);
    let mut all = now.to_vec();
    all.extend(before.iter().filter(is_other).cloned());
    // In one order, or the same ones would seem new.
    all.sort_by(|a, b| a.link.cmp(&b.link));
    report.set_places(&all);
    report.places != before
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
    for story in stories(doc) {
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
    let mut out = Vec::new();
    for story in stories(doc) {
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

/// The stories of a document, with those that it does not show now.
pub(crate) fn stories(doc: &Document) -> Vec<StoryRef> {
    let parts = doc.parts.keys().map(|part| StoryRef::Part(*part));
    std::iter::once(StoryRef::Body).chain(parts).collect()
}

/// What is left of locks that are no longer right: around another thing than their cell, or without
/// their other end. What is put into the text beside a cell may be put into its lock.
fn broken_locks(doc: &Document, report: &Report) -> Vec<Pos> {
    let mut out = Vec::new();
    for story in stories(doc) {
        // The controls that are open, with the cell of those that are locks.
        let mut open: Vec<(Pos, Option<String>)> = Vec::new();
        let mut ends = Vec::new();
        for path in doc.para_paths(story) {
            let Some(para) = doc.para(story, &path) else {
                continue;
            };
            for (off, object) in para.objects_with_offsets() {
                let at = || Pos::new(story, path.clone(), off);
                match object {
                    InlineObject::ControlStart { control } => {
                        let id = control.tag.strip_prefix(BEGIN).map(str::to_owned);
                        open.push((at(), id));
                    }
                    InlineObject::ControlEnd => match open.pop() {
                        Some((from, Some(id))) => {
                            let is_right = from.path == path
                                && from.off + 2 * MARK == off
                                && para.object_at(from.off + MARK).and_then(cell_of) == Some(&id)
                                && report.cell(&id).is_some_and(|cell| cell.locked);
                            if !is_right {
                                out.extend([from, at()]);
                            }
                        }
                        Some((_, None)) => {}
                        None => ends.push(at()),
                    },
                    _ => {}
                }
            }
        }
        // One around a table begins or ends at the table, so the other end is alone in the text.
        let is_other =
            open.iter().any(|(_, id)| id.is_none()) || doc.story(story).is_some_and(has_wraps);
        out.extend(
            open.into_iter()
                .filter(|(_, id)| id.is_some())
                .map(|(at, _)| at),
        );
        if !is_other {
            out.extend(ends);
        }
    }
    out
}

/// Whether there is a content control around a table, or around a part of one.
fn has_wraps(blocks: &Blocks) -> bool {
    blocks.iter().any(|block| match &**block {
        Block::Para(_) => false,
        Block::Table(table) => {
            !table.controls.is_empty()
                || table.rows.iter().any(|row| {
                    let mut cells = row.cells.iter();
                    !row.controls.is_empty()
                        || cells.any(|cell| !cell.controls.is_empty() || has_wraps(&cell.blocks))
                })
        }
    })
}

/// Gives each cell that is locked its lock, wherever it is, and takes away all others. Whether that
/// changed anything.
fn fix_locks(session: &mut Session, report: &Report) -> Result<bool, CmdError> {
    let mut broken = broken_locks(&session.doc, report);
    // From the last, so that the places before stay right.
    broken.sort();
    for at in broken.iter().rev() {
        let para = session.doc.para_mut(at.story, &at.path)?;
        para.delete(at.off, at.off + MARK)?;
        move_caret(
            session,
            at,
            |off| if off > at.off { off - MARK } else { off },
        );
    }
    let mut changed = !broken.is_empty();
    // This is done after each key that is pressed, and seldom is there anything to do.
    let mut used = None;
    for (id, at) in places(&session.doc).iter().rev() {
        let Some(cell) = report.cell(id).filter(|cell| cell.locked) else {
            continue;
        };
        let para = session.doc.para_at(at);
        if para.is_some_and(|para| is_locked(para, id, at.off)) {
            continue;
        }
        let used = used.get_or_insert_with(|| used_ids(&session.doc));
        let number = (1..=i64::from(i32::MAX))
            .map(|number| control_id(id, number))
            .find(|id| !used.contains(id));
        used.extend(number);
        let para = session.doc.para_mut(at.story, &at.path)?;
        let mut look = para.props_of_char(at.off).clone();
        if is_ours(look.color) {
            // Only the cell itself has the color of its condition.
            let plain = cell.plain.first();
            look.color = plain.and_then(|name| TextColor::parse(name));
        }
        let control = ContentControl {
            id: number,
            tag: format!("{BEGIN}{id}"),
            title: cell.label.chars().take(60).collect(),
            lock: ControlLock::SdtContentLocked,
            ..ContentControl::default()
        };
        let start = InlineObject::ControlStart {
            control: Box::new(control),
        };
        para.insert_object(at.off + MARK, InlineObject::ControlEnd, &look)?;
        para.insert_object(at.off, start, &look)?;
        // The caret stays where it is in the text.
        move_caret(
            session,
            at,
            |off| if off > at.off { off + 2 * MARK } else { off },
        );
        changed = true;
    }
    Ok(changed)
}

fn move_caret(session: &mut Session, at: &Pos, to: impl Fn(usize) -> usize) {
    for end in [&mut session.sel.anchor, &mut session.sel.focus] {
        if end.story == at.story && end.path == at.path {
            end.off = to(end.off);
        }
    }
}

/// The numbers of the content controls that there are.
fn used_ids(doc: &Document) -> HashSet<i64> {
    let ranges = stories(doc)
        .into_iter()
        .flat_map(|story| doc.control_ranges(story));
    ranges.filter_map(|range| range.control.id).collect()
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

/// The ids of the cells as they are numbered: first those in the text, in its order, and then those
/// that are only there because a formula still works with them.
pub(crate) fn order(doc: &Document, report: &Report) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (id, _) in shown_places(doc) {
        if report.cell(&id).is_some() && !out.contains(&id) {
            out.push(id);
        }
    }
    let needed = needed(doc, report, None);
    let rest = report.cells.iter().map(|cell| &cell.id);
    let rest: Vec<String> = rest
        .filter(|id| needed.contains(*id) && !out.contains(id))
        .cloned()
        .collect();
    out.extend(rest);
    out
}

/// The parameters of the command that puts the caret behind the first place of a cell, if it is in
/// the text.
pub(crate) fn to_go(doc: &Document, id: &str) -> Option<Value> {
    let mut places = shown_places(doc).into_iter();
    let (_, mut at) = places.find(|(held, _)| held == id)?;
    at.off += MARK;
    Some(json!({"pos": at}))
}

/// What the document shows for a cell.
pub(crate) fn text_of<'a>(doc: &'a Document, id: &str) -> &'a str {
    doc.custom_prop(&format!("{BEGIN}{id}")).unwrap_or_default()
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

/// The project that the cells in the text are linked to, or go by the tags of, or those that their
/// formulas work with.
/// The cell `except` does not count.
pub(crate) fn tied<'a>(
    doc: &Document,
    report: &'a Report,
    except: Option<&str>,
) -> Option<&'a ProjectRef> {
    let needed = needed(doc, report, except);
    let mut of_it = report.cells.iter().filter(|cell| cell.is_of_project());
    let is_tied = of_it.any(|cell| needed.contains(&cell.id));
    report.project.as_ref().filter(|_| is_tied)
}

/// The parameters for [`put`].
pub(crate) fn to_put(cell: &Cell, project: Option<&ProjectRef>, text: &str, place: bool) -> Value {
    json!({"cell": cell, "project": project, "text": text, "place": place})
}

/// Adds the tags and the cells of checklists that may be new to the report.
pub(crate) fn with_named(mut params: Value, tags: &[Tag], places: &[Place]) -> Value {
    params["tags"] = json!(tags);
    params["places"] = json!(places);
    params
}

/// Takes away what is selected, as for typed text, and leaves the lock of a cell that the caret is
/// beside. Returns the look for what comes there, if it has one of its own.
fn make_room(session: &mut Session) -> Result<Option<CharProps>, CmdError> {
    let own = controls::prepare_edit(session)?;
    if session.sel.is_collapsed() {
        return Ok(own);
    }
    delete_selection(session)?;
    // The caret may be beside a lock now.
    Ok(own.or(make_room(session)?))
}

/// The command that adds a cell, or changes the one with its id, and may put it in the text.
pub(crate) fn put(session: &mut Session, value: &Value) -> CmdResult {
    let bad = |why: serde_json::Error| CmdError::Params(why.to_string());
    let cell: Cell = serde_json::from_value(value["cell"].clone()).map_err(bad)?;
    let project: Option<ProjectRef> =
        serde_json::from_value(value["project"].clone()).map_err(bad)?;
    let tags: Option<Vec<Tag>> = serde_json::from_value(value["tags"].clone()).map_err(bad)?;
    let named: Option<Vec<Place>> = serde_json::from_value(value["places"].clone()).map_err(bad)?;
    let text = value["text"].as_str().unwrap_or_default().to_owned();
    numbers::settle(session);
    let mut report = report(&session.doc).map_err(CmdError::Failed)?;
    if let Some(project) = project {
        // One that no cell in the text is linked to is no longer the project of this report.
        let other = tied(&session.doc, &report, Some(&cell.id));
        if let Some(other) = other.filter(|held| held.id != project.id) {
            let why = format!("This report is linked to the project “{}”.", other.name);
            return Err(CmdError::Failed(why));
        }
        report.project = Some(project);
    }
    let id = cell.id.clone();
    let is_shown = value["place"].as_bool().unwrap_or_default();
    let mut look = None;
    if is_shown {
        // It looks like what it replaces.
        look = plain_look(session).or_else(|| Some(session.typing_props()));
        look = make_room(session)?.or(look);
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
    if let Some(mut tags) = tags {
        let held = std::mem::take(&mut report.tags).into_iter();
        let others: Vec<Tag> = held
            .filter(|held| !tags.iter().any(|tag| tag.id == held.id))
            .collect();
        tags.extend(others);
        report.set_tags(&tags);
    }
    add_places(&mut report, &named.unwrap_or_default());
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
    fix_locks(session, &report)?;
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
        show(&mut session, &low, None, None);
        assert_eq!(color(&session, 0), RED);
        assert!(run(&mut session, "text.delete"));
        let mark = |session: &Session| session.doc.para_at(&session.sel.focus).unwrap().mark.color;
        assert_eq!(mark(&session), RED, "the engine does so");
        session.dirty = false;
        assert!(show(&mut session, &low, None, None));
        assert_eq!(mark(&session), None);
        assert!(!session.dirty && !show(&mut session, &low, None, None));

        // A row that is added below the cell.
        let mut session = red();
        let params = json!({"rows": 1, "cols": 2});
        session.run("insert.table", &params).unwrap();
        let cell = report(&session.doc).unwrap().cells[0].clone();
        add(&mut session, &cell, "-5");
        show(&mut session, &low, None, None);
        assert_eq!(places(&session.doc).len(), 2);
        assert!(run(&mut session, "table.insertRowBelow"));
        show(&mut session, &low, None, None);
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
        assert!(show(&mut session, &now, None, None));
        assert_eq!(text(&session), "Materiality is 120,000");
        assert!(session.rev() != rev, "it is laid out again");
        assert!(!session.dirty);
        assert_eq!((session.undo_depth(), &session.sel), (depth, &caret));
        let rev = session.rev();
        assert!(!show(&mut session, &now, None, None), "nothing is new");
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
        show(&mut session, &now, None, None);
        assert_eq!(text(&session), "Materiality is 2 euro");
        session.run("edit.undo", &json!({})).unwrap();
        assert_eq!(
            text(&session),
            "Materiality is 1",
            "a step holds the whole document"
        );
        assert!(show(&mut session, &now, None, None));
        assert_eq!(text(&session), "Materiality is 2");
        session.run("edit.undo", &json!({})).unwrap();
        assert_eq!(text(&session), "Materiality is");
        assert!(report(&session.doc).unwrap().cells.is_empty());
        assert!(!show(&mut session, &now, None, None));
        assert!(report(&session.doc).unwrap().cells.is_empty());
    }

    #[test]
    fn cells_come_back_from_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.slidereport");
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
        show(&mut again, &now, None, None);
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

    /// Selects the text from one character of the first paragraph to another.
    fn select(session: &mut Session, from: usize, to: usize) {
        let end = session.doc.end_of(StoryRef::Body);
        let [anchor, focus] = [from, to].map(|off| Pos { off, ..end.clone() });
        session.set_selection(wordcraft_engine::Selection { anchor, focus });
    }

    #[test]
    fn a_new_cell_takes_the_place_of_what_is_selected() {
        let mut session = session();
        write(&mut session, "90,000 euro");
        let at = "Materiality is ".len();
        select(&mut session, at, at + "90,000".len());
        session.run("format.bold", &json!({})).unwrap();
        add(&mut session, &cell("a", 5000.), "5000");
        assert_eq!(text(&session), "Materiality is 5000 euro");
        let place = places(&session.doc)[0].1.clone();
        let look = |off| {
            let para = session.doc.para_at(&place).unwrap();
            para.props_of_char(off).clone()
        };
        assert_eq!(look(at).bold, Some(true), "it looks as that did");
        assert_ne!(look(at + MARK).bold, Some(true));
        // One step back brings it all back.
        assert!(run(&mut session, "edit.undo"));
        assert_eq!(text(&session), "Materiality is 90,000 euro");

        // Not over a locked cell.
        let mut locked = cell("b", 1.);
        locked.locked = true;
        select(&mut session, at, at + "90,000".len());
        add(&mut session, &locked, "1");
        write(&mut session, "!");
        let before = text(&session);
        assert!(run(&mut session, "select.all"));
        let new = to_put(&cell("c", 2.), None, "2", true);
        assert!(session.run(commands::PUT, &new).is_err());
        assert_eq!(text(&session), before);
        assert_eq!(report(&session.doc).unwrap().cells.len(), 1);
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
        show(&mut session, &now, None, None);
        assert!(text(&session).contains("2!"), "{}", text(&session));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.slidereport");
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
        assert!(show(&mut session, &low, None, None));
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
        show(&mut session, &high, None, None);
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
        show(&mut session, &low, None, None);
        assert_eq!(colors(&session), [RED, RED]);
        show(&mut session, &high, None, None);
        assert_eq!(colors(&session), [None, white]);
        // A color that is chosen meanwhile is its own.
        show(&mut session, &low, None, None);
        paint_place(&mut session, 0, blue);
        show(&mut session, &low, None, None);
        assert_eq!(colors(&session), [RED, RED]);
        show(&mut session, &high, None, None);
        assert_eq!(colors(&session), [blue, white]);
    }

    #[test]
    fn a_new_paragraph_behind_a_cell_is_not_in_its_color() {
        let mut session = red();
        assert!(run(&mut session, "text.newParagraph"));
        let mark = |session: &Session| session.doc.para_at(&session.sel.focus).unwrap().mark.color;
        assert_eq!(mark(&session), RED, "the engine does so");
        let low = shown(&session, -5.);
        show(&mut session, &low, None, None);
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
        show(&mut session, &now, None, None);
        let [r, g, b] = green;
        assert_eq!(color(&session, 0), Some(TextColor::Rgb(Rgb(r, g, b))));
        let high = shown(&session, 5.);
        show(&mut session, &high, None, None);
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
        show(&mut session, &low, None, None);
        assert!(run(&mut session, "edit.paste"));
        assert_eq!(places(&session.doc).len(), 1);
        show(&mut session, &low, None, None);
        let high = shown(&session, 5.);
        show(&mut session, &high, None, None);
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
            assert!(show(&mut session, &low, None, None));
            assert_eq!(color(&session, 0), RED);
            assert!(!show(&mut session, &low, None, None), "nothing is new");
            assert!(!session.dirty);
            // Changing the cell meanwhile does not take red for its own color.
            cell.required = true;
            change(&mut session, &cell);
            show(&mut session, &low, None, None);
            assert_eq!(color(&session, 0), RED);
            // What is typed beside it is not red.
            assert!(go_to(&mut session, "a"));
            keep_plain(&mut session, &mut None);
            write(&mut session, "x");
            assert_eq!(color(&session, MARK), own);
            let high = shown(&session, 5.);
            assert!(show(&mut session, &high, None, None));
            assert_eq!(color(&session, 0), own);
            assert!(report(&session.doc).unwrap().cells[0].plain.is_empty());
        }
    }

    #[test]
    fn a_change_from_elsewhere_is_seen_and_a_new_value_is_none() {
        let mut session = red();
        let before = report(&session.doc).unwrap().cells[0].clone();
        let high = shown(&session, 5.);
        show(&mut session, &high, None, None);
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

    fn save_and_open(held: &mut Session, name: &str) {
        let dir = tempfile::tempdir().unwrap();
        let path = json!({"path": dir.path().join(name)});
        held.run("file.saveAs", &path).unwrap();
        // Else it would only go to the one that is open.
        *held = session();
        held.run("file.open", &path).unwrap();
    }

    #[test]
    fn a_long_record_is_whole_in_each_format() {
        for name in ["a.slidereport", "a.report.odt"] {
            let mut session = session();
            for ix in 0..60 {
                let mut cell = cell(&format!("{ix:032x}"), f64::from(ix));
                cell.label = format!("Μια ετικέτα με κενά  {ix}");
                add(&mut session, &cell, "1");
            }
            let before = report(&session.doc).unwrap();
            save_and_open(&mut session, name);
            assert_eq!(report(&session.doc).unwrap().cells.len(), 60, "{name}");
            assert!(session.doc.custom_prop(&piece_name(3)).is_some());
            assert_eq!(places(&session.doc).len(), 60, "{name}");
            // A shorter one leaves no piece behind.
            let few = Report {
                cells: before.cells[..2].to_vec(),
                ..before
            };
            keep(&mut session.doc, &few).unwrap();
            assert_eq!(report(&session.doc).unwrap(), few);
            assert_eq!(session.doc.custom_prop(&piece_name(2)), None);
        }
    }

    #[test]
    fn a_long_cell_takes_all_its_lines_in_each_format() {
        let long = "The entity recognises revenue when control passes to the customer. ".repeat(8);
        let text = format!("First line\nSecond line\n\n{}", long.trim_end());
        for name in ["a.slidereport", "a.report.odt"] {
            let mut session = session();
            add(&mut session, &cell("long", 1.), &text);
            let lines = |session: &mut Session| {
                let (_, from) = places(&session.doc).remove(0);
                let mut to = from.clone();
                to.off += MARK;
                let doc = session.doc.clone();
                let layout = session.layout();
                let lines = layout.selection_rects(&doc, &from, &to, 0);
                // Its end is the last of them.
                let end = layout.caret(&to).unwrap();
                assert!((end.top - lines.last().unwrap().1.y).abs() < 10., "{name}");
                lines.len()
            };
            let before = lines(&mut session);
            assert!(before > 6, "{name}: {before}");
            save_and_open(&mut session, name);
            let after = lines(&mut session);
            let (_, at) = places(&session.doc).remove(0);
            let object = session.doc.para_at(&at).unwrap().object_at(at.off);
            let Some(InlineObject::Field { result, .. }) = object else {
                panic!("{object:?}");
            };
            // An OpenDocument file has no line breaks in a field: the project brings them back.
            let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(words(result), words(&text), "{name}");
            if name.ends_with("odt") {
                let mut news = shown(&session, 1.);
                news[0].text.clone_from(&text);
                show(&mut session, &news, None, None);
                assert_eq!(lines(&mut session), before);
                continue;
            }
            assert_eq!(after, before, "{name}");
        }
    }

    #[test]
    fn a_deleted_cell_is_not_in_the_file_for_ever() {
        let mut session = session();
        add(&mut session, &cell("secret", 1.), "SECRET");
        add(&mut session, &cell("used", 2.), "2");
        let mut sum = cell("sum", 3.);
        sum.kind = Kind::Formula {
            formula: "=⟦used.value⟧*2".into(),
        };
        add(&mut session, &sum, "4");
        session.run("caret.docStart", &json!({})).unwrap();
        for _ in "Materiality is ".chars() {
            assert!(run(&mut session, "text.delete"));
        }
        assert!(run(&mut session, "text.delete") && run(&mut session, "text.delete"));
        assert_eq!(places(&session.doc).len(), 1);
        drop_deleted(&mut session);
        let ids = |session: &Session| {
            let report = report(&session.doc).unwrap();
            let ids = report.cells.iter().map(|cell| cell.id.clone());
            ids.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(ids(&session), "secret used sum", "undo may want them");
        save_and_open(&mut session, "a.slidereport");
        drop_deleted(&mut session);
        assert_eq!(ids(&session), "used sum");
        assert!(!session.dirty);
        assert_eq!(session.doc.custom_prop("Slide.secret"), None);
        assert_eq!(session.doc.custom_prop("Slide.used"), Some("2"));
    }

    /// The one that "New" in Slide makes.
    #[test]
    fn a_report_that_slide_made_is_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("New.slidereport");
        let blank = include_bytes!("../../../crates/app/assets/blank.report.docx");
        std::fs::write(&path, blank).unwrap();
        let mut held = session();
        held.run("file.open", &json!({ "path": path })).unwrap();
        assert_eq!(held.doc.end_of(StoryRef::Body).off, 0);
        assert_eq!(report(&held.doc).unwrap(), Report::default());
        add(&mut held, &cell("a", 1.), "1");
        save_and_open(&mut held, "a.slidereport");
        assert_eq!(places(&held.doc).len(), 1);
    }

    #[test]
    fn a_report_leaves_a_project_with_its_last_link() {
        let project = |id: &str| ProjectRef {
            id: id.into(),
            name: id.into(),
            path: "somewhere".into(),
        };
        let mut session = session();
        let first = cell("a", 1.);
        let link = |session: &mut Session, cell: &Cell, to: &str, is_new: bool| {
            let params = to_put(cell, Some(&project(to)), "1", is_new);
            session.run(commands::PUT, &params).is_ok()
        };
        assert!(link(&mut session, &first, "one", true));
        assert!(!link(&mut session, &cell("b", 1.), "two", true));
        assert!(link(&mut session, &first, "two", false), "it is alone");
        assert_eq!(report(&session.doc).unwrap().project.unwrap().id, "two");
        assert!(run(&mut session, "text.backspace"));
        assert!(places(&session.doc).is_empty());
        assert!(link(&mut session, &cell("b", 1.), "three", true));
        // One that is not in the text any more still counts for a formula that is.
        let mut sum = cell("sum", 1.);
        sum.kind = Kind::Formula {
            formula: "=⟦b.value⟧*2".into(),
        };
        add(&mut session, &sum, "2");
        session.run("caret.left", &json!({})).unwrap();
        assert!(run(&mut session, "text.backspace"));
        assert_eq!(places(&session.doc).len(), 1);
        assert!(!link(&mut session, &cell("c", 1.), "four", true));
        assert!(link(&mut session, &cell("c", 1.), "three", true));
    }

    /// A formula that goes by a tag of the project ties the report to it, as a link does.
    #[test]
    fn the_report_keeps_the_tags_that_it_goes_by() {
        let mut session = session();
        let tag = |id: u64, sum: f64| Tag {
            id,
            name: format!("Tag {id}"),
            value: Figure::Empty,
            sum: Figure::Number(sum, Shape::Number(0)),
            count: Figure::Number(1., Shape::General),
        };
        let project = ProjectRef {
            id: "one".into(),
            name: "One".into(),
            path: "somewhere".into(),
        };
        let mut sum = cell("sum", 1.);
        sum.kind = Kind::Formula {
            formula: "=SUMTAG(⟦#7⟧)".into(),
        };
        let params = to_put(&sum, Some(&project), "5", true);
        let params = with_named(params, &[tag(3, 1.), tag(7, 5.)], &[]);
        session.run(commands::PUT, &params).unwrap();
        let held = report(&session.doc).unwrap();
        assert_eq!(held.tags, [tag(7, 5.)]);
        assert_eq!(tied(&session.doc, &held, None), Some(&project));
        // Nothing is known of them before the project was looked at.
        let now = work_out(&held, Err(Gone::Project), &NumberStyle::default());
        assert_eq!(now[0].text, "5");
        show(&mut session, &now, None, None);
        assert_eq!(report(&session.doc).unwrap().tags, [tag(7, 5.)]);
        session.dirty = false;
        show(&mut session, &now, Some(&[tag(3, 2.), tag(7, 6.)]), None);
        assert_eq!(report(&session.doc).unwrap().tags, [tag(7, 6.)]);
        assert!(!session.dirty);
        // Another formula brings its own, and the first keeps the one it has.
        let mut other = cell("other", 1.);
        other.kind = Kind::Formula {
            formula: "=COUNTTAG(⟦#3⟧)".into(),
        };
        let params = with_named(to_put(&other, None, "1", true), &[tag(3, 2.)], &[]);
        session.run(commands::PUT, &params).unwrap();
        assert_eq!(report(&session.doc).unwrap().tags.len(), 2);
    }

    #[test]
    fn controls_around_tables_are_left_alone() {
        let mut session = session();
        add(&mut session, &cell("a", 1.), "1");
        session.run("caret.docStart", &json!({})).unwrap();
        let table = json!({"rows": 1, "cols": 1});
        session.run("insert.table", &table).unwrap();
        // As a file has it: it begins at the table and ends in the text after it.
        let mut blocks = session.doc.story(StoryRef::Body).unwrap().clone();
        let mut tables =
            blocks
                .iter_mut()
                .filter_map(|block| match std::sync::Arc::make_mut(block) {
                    Block::Table(table) => Some(table),
                    Block::Para(_) => None,
                });
        let table = tables.next().unwrap();
        table.controls.open.push(ContentControl::default());
        session.doc.set_story(StoryRef::Body, blocks).unwrap();
        let (_, at) = places(&session.doc).remove(0);
        let para = session.doc.para_mut(at.story, &at.path).unwrap();
        let look = CharProps::default();
        para.insert_object(para.len(), InlineObject::ControlEnd, &look)
            .unwrap();
        let ends = |session: &Session| {
            let para = session.doc.para(at.story, &at.path).unwrap();
            let objects = para.objects.iter();
            objects
                .filter(|object| matches!(object, InlineObject::ControlEnd))
                .count()
        };
        let now = shown(&session, 1.);
        show(&mut session, &now, None, None);
        assert_eq!(ends(&session), 1);
    }

    #[test]
    fn a_cell_with_a_tracked_change_in_it_is_not_forgotten() {
        let mut session = session();
        add(&mut session, &cell("a", 1.), "1");
        let (_, at) = places(&session.doc).remove(0);
        let para = session.doc.para_mut(at.story, &at.path).unwrap();
        para.delete(at.off, at.off + MARK).unwrap();
        let start = InlineObject::FieldStart {
            instr: "DOCPROPERTY \"Slide.a\"".into(),
            locked: false,
            dirty: false,
        };
        let look = CharProps::default();
        para.insert_object(at.off, start, &look).unwrap();
        para.insert_object(at.off + MARK, InlineObject::FieldEnd, &look)
            .unwrap();
        save_and_open(&mut session, "a.slidereport");
        drop_deleted(&mut session);
        assert!(report(&session.doc).unwrap().cell("a").is_some());
        assert_eq!(session.doc.custom_prop("Slide.a"), Some("1"));
    }

    #[test]
    fn the_value_of_a_deleted_cell_is_not_in_the_file() {
        let mut session = session();
        add(&mut session, &cell("a", 512.), "512");
        let now = shown(&session, 512.);
        show(&mut session, &now, None, None);
        let has_value = |session: &Session| {
            let mut props = session.doc.custom_props.iter();
            props.any(|prop| prop.value.contains("512"))
        };
        assert!(has_value(&session));
        run(&mut session, "select.all");
        assert!(run(&mut session, "edit.cut"));
        show(&mut session, &now, None, None);
        assert!(!has_value(&session), "{:?}", session.doc.custom_props);

        // It is there again once the cell is.
        assert!(run(&mut session, "edit.paste"));
        show(&mut session, &now, None, None);
        assert_eq!(text(&session), "Materiality is 512");
        assert_eq!(report(&session.doc).unwrap().cells[0].last, now[0].held);
        assert!(run(&mut session, "edit.undo") && run(&mut session, "edit.undo"));
        assert_eq!(text(&session), "Materiality is 512");
        assert_eq!(report(&session.doc).unwrap().cells[0].last, now[0].held);

        // Nor is what only its formula names in a table.
        let mut session = self::session();
        let mut sum = cell("sum", 1.);
        sum.kind = Kind::Formula {
            formula: "=⟦step!r.c⟧*0+1".into(),
        };
        let named = [Place {
            link: "step!r.c".into(),
            list: "list".into(),
            code: "PLA-001".into(),
            called: "PLA-001".into(),
            at: "B1".into(),
            rows: vec![vec![Figure::Text("5123".into())]],
        }];
        let params = with_named(to_put(&sum, None, "1", true), &[], &named);
        session.run(commands::PUT, &params).unwrap();
        show(&mut session, &[], None, Some(&named));
        assert!(has_value(&session));
        assert!(run(&mut session, "text.backspace"));
        show(&mut session, &[], None, Some(&named));
        assert!(!has_value(&session));
    }

    #[test]
    fn properties_of_others_stay() {
        let mut session = session();
        session.doc.set_custom_prop("Slide.Master", "Blue");
        save_and_open(&mut session, "plain.docx");
        drop_deleted(&mut session);
        assert_eq!(session.doc.custom_prop("Slide.Master"), Some("Blue"));
    }

    #[test]
    fn a_struck_out_value_stays_what_it_was() {
        let mut session = session();
        add(&mut session, &cell("a", 100.), "100");
        session.doc.settings.track_changes = true;
        assert!(run(&mut session, "text.backspace"));
        let now = shown(&session, 120.);
        show(&mut session, &now, None, None);
        let result = |session: &Session| {
            let at = places(&session.doc)[0].1.clone();
            let para = session.doc.para_at(&at).unwrap();
            match para.object_at(at.off) {
                Some(InlineObject::Field { result, .. }) => result.clone(),
                _ => String::new(),
            }
        };
        assert_eq!(result(&session), "100");
        assert!(run(&mut session, "review.rejectAll"));
        show(&mut session, &now, None, None);
        assert_eq!(result(&session), "120");
    }

    #[test]
    fn a_lock_stays_whole_whatever_is_put_beside_it() {
        let locks = |session: &Session| {
            let report = report(&session.doc).unwrap();
            let places = places(&session.doc);
            let is_right = places.iter().all(|(id, at)| {
                let is_locked = is_locked(session.doc.para_at(at).unwrap(), id, at.off);
                is_locked == report.cell(id).is_some_and(|cell| cell.locked)
            });
            (
                places.len(),
                is_right && broken_locks(&session.doc, &report).is_empty(),
            )
        };
        let table = json!({"rows": 1, "cols": 2});
        for (id, params) in [
            ("insert.table", table),
            ("review.newComment", json!({"text": "x"})),
            ("references.footnote", json!({})),
            ("text.backspace", json!({})),
            ("text.delete", json!({})),
        ] {
            for step in 0..4 {
                let mut session = session();
                let mut locked = cell("a", 1.);
                locked.locked = true;
                add(&mut session, &locked, "1");
                add(&mut session, &cell("b", 1.), "1");
                session.run("caret.docStart", &json!({})).unwrap();
                for _ in 0.."Materiality is ".len() + step {
                    session.run("caret.right", &json!({})).unwrap();
                }
                let _ = session.run(id, &params);
                let now = shown(&session, 1.);
                show(&mut session, &now, None, None);
                assert!(locks(&session).0 > 0 && locks(&session).1, "{id} {step}");
                assert!(!show(&mut session, &now, None, None), "{id} {step}");
            }
        }
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The looks that cells have while a condition holds, and their own ones that come back then.

use reports_cells::{Cell, Look, Report};
use serde_json::Value;
use wordcraft_doc::props::{Highlight, Underline};
use wordcraft_doc::{CharProps, Document, InlineObject, Pos, Rgb, TextColor};
use wordcraft_engine::Session;

use crate::doc_cells::{MARK, cell_of, places, report, stories};

/// The colors that a condition can give, with their names. They are a shade off the usual ones, so
/// that nobody has chosen one: where a text has one of these, it is from here.
pub(crate) const COLORS: [(&str, [u8; 3]); 5] = [
    ("Red", [193, 1, 3]),
    ("Amber", [185, 103, 1]),
    ("Green", [1, 119, 54]),
    ("Blue", [1, 83, 166]),
    ("Gray", [119, 118, 117]),
];

/// The color that the text gets for one of a condition. One that somebody chose is put a shade off,
/// which nobody sees, so that it is told from the same color in the rest of the text.
fn shade(color: [u8; 3]) -> TextColor {
    let [r, g, b] = color;
    TextColor::Rgb(if COLORS.iter().any(|(_, ours)| *ours == color) {
        Rgb(r, g, b)
    } else {
        Rgb(r & !3 | 1, g & !3 | 2, b & !3 | 3)
    })
}

/// What a look sets. The rest is as it was.
fn worn(look: &Look) -> CharProps {
    CharProps {
        color: Some(shade(look.color)),
        shading: look.fill.map(|[r, g, b]| Rgb(r, g, b)),
        bold: look.bold.then_some(true),
        italic: look.italic.then_some(true),
        underline: look.underline.then_some(Underline::Single),
        strike: look.strike.then_some(true),
        ..CharProps::default()
    }
}

/// The part of `look` that conditions change.
fn part(look: &CharProps) -> CharProps {
    CharProps {
        color: look.color,
        shading: look.shading,
        highlight: look.highlight,
        bold: look.bold,
        italic: look.italic,
        underline: look.underline,
        strike: look.strike,
        ..CharProps::default()
    }
}

/// Gives `look` the part that conditions change.
fn give(look: &mut CharProps, part: &CharProps) {
    look.color = part.color;
    look.shading = part.shading;
    look.highlight = part.highlight;
    look.bold = part.bold;
    look.italic = part.italic;
    look.underline = part.underline;
    look.strike = part.strike;
}

/// What a text that looks like `now` has by itself, if one of `looks` is there and it was `held`
/// before. What is other than that look was chosen by someone, even while it was there.
fn own(now: &CharProps, looks: &[Look], held: &CharProps) -> CharProps {
    fn of<T: Copy + PartialEq>(
        now: Option<T>,
        mut worn: impl Iterator<Item = Option<T>>,
        held: Option<T>,
    ) -> Option<T> {
        if now.is_some() && worn.any(|worn| worn == now) {
            held
        } else {
            now
        }
    }
    let looks: Vec<CharProps> = looks.iter().map(worn).collect();
    // A marker would hide what is behind the text, so it is off while that has a color.
    let is_off = now.highlight.is_none_or(|now| now == Highlight::None)
        && looks.iter().any(|look| look.shading.is_some());
    CharProps {
        color: of(now.color, looks.iter().map(|look| look.color), held.color),
        shading: of(
            now.shading,
            looks.iter().map(|look| look.shading),
            held.shading,
        ),
        highlight: if is_off {
            held.highlight
        } else {
            now.highlight
        },
        bold: of(now.bold, looks.iter().map(|look| look.bold), held.bold),
        italic: of(
            now.italic,
            looks.iter().map(|look| look.italic),
            held.italic,
        ),
        underline: of(
            now.underline,
            looks.iter().map(|look| look.underline),
            held.underline,
        ),
        strike: of(
            now.strike,
            looks.iter().map(|look| look.strike),
            held.strike,
        ),
        ..CharProps::default()
    }
}

/// `own` with what a condition sets.
fn with(own: &CharProps, look: &Look) -> CharProps {
    let worn = worn(look);
    let is_marked = worn.shading.is_some() && own.highlight.is_some();
    CharProps {
        color: worn.color,
        shading: worn.shading.or(own.shading),
        highlight: if is_marked {
            Some(Highlight::None)
        } else {
            own.highlight
        },
        bold: worn.bold.or(own.bold),
        italic: worn.italic.or(own.italic),
        underline: worn.underline.or(own.underline),
        strike: worn.strike.or(own.strike),
        ..CharProps::default()
    }
}

/// The looks of `all` whose color `color` is. There are none for one that is of no condition.
fn of_color(color: Option<TextColor>, all: &[Look]) -> Vec<Look> {
    let is_it = |look: &&Look| color == Some(shade(look.color));
    all.iter().filter(is_it).copied().collect()
}

/// The looks that a cell can have from its conditions, or had before those were changed.
fn of_cell(cell: &Cell) -> impl Iterator<Item = Look> {
    let rules = cell.looks.iter().map(|rule| rule.look);
    cell.worn.into_iter().chain(rules)
}

/// The looks that can be from the condition of any cell.
fn of_all<'a>(cells: impl IntoIterator<Item = &'a Cell>) -> Vec<Look> {
    let named = COLORS.iter().map(|(_, color)| Look::of(*color));
    named.chain(cells.into_iter().flat_map(of_cell)).collect()
}

/// A look that is kept with a cell.
fn read(held: &Value) -> CharProps {
    serde_json::from_value(held.clone()).unwrap_or_default()
}

/// Takes the looks of conditions from all but the cells. New rows and paragraphs, and those that a
/// cell was the last in, take the look of what was there. Whether there were any.
pub(crate) fn clean(doc: &mut Document, report: &Report) -> bool {
    let looks = of_all(&report.cells);
    let is_ours = |look: &CharProps| !of_color(look.color, &looks).is_empty();
    let is_painted = |object: Option<&InlineObject>| {
        let cell = object
            .and_then(cell_of)
            .and_then(|id| report.cell(id))
            .filter(|cell| !cell.plain.is_empty());
        cell.is_some()
    };
    // What the look was before is only known if there is one that it can have been.
    let mut all = report.cells.iter().flat_map(|cell| &cell.plain);
    let first = all.next();
    let held = first.filter(|first| all.all(|other| other == *first));
    let held = held.map_or_default(read);
    let strip = |look: &mut CharProps| {
        let worn = of_color(look.color, &looks);
        let bare = own(look, &worn, &held);
        give(look, &bare);
    };
    let mut any = false;
    for story in stories(doc) {
        for path in doc.para_paths(story) {
            let Some(para) = doc.para(story, &path) else {
                continue;
            };
            let is_mark = is_ours(&para.mark);
            let ours = para.run_ranges().filter(|(_, look)| is_ours(look));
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
                any |= para.format(from, to, &strip).is_ok();
            }
            if is_mark {
                strip(&mut para.mark);
                para.touch();
                any = true;
            }
        }
    }
    any
}

/// The own look of a cell with that of a condition, at place `number` of `count`.
fn plain_at(cell: &Cell, number: usize, count: usize) -> CharProps {
    if cell.plain.len() == count {
        return cell.plain.get(number).map_or_default(read);
    }
    // With a place more or less nobody knows which is which. White on a dark table must not get on
    // the white page.
    let first = cell.plain.first();
    let first = first.filter(|first| cell.plain.iter().all(|other| other == *first));
    first.map_or_default(read)
}

/// Gives the text of a cell at `places` the look of a condition, or the one it had before. Where
/// that changed is added to `painted`. Whether there is something new to keep about the cell.
pub(crate) fn paint(
    doc: &mut Document,
    cell: &mut Cell,
    look: Option<Look>,
    places: &[&Pos],
    painted: &mut Vec<Pos>,
) -> bool {
    // A cell that is cut may be pasted again.
    if places.is_empty() {
        return false;
    }
    let looks = of_all([&*cell]);
    let mut plain = Vec::new();
    for (number, at) in places.iter().enumerate() {
        let Some(para) = doc.para(at.story, &at.path) else {
            continue;
        };
        let now = part(para.props_of_char(at.off));
        let held = plain_at(cell, number, places.len());
        // Of its conditions only the one that held has set more than the color.
        let mut there = of_color(now.color, &looks);
        there.truncate(1);
        there.extend(cell.worn);
        let own = own(&now, &there, &held);
        let wanted = look.map_or_else(|| own.clone(), |look| with(&own, &look));
        plain.push(serde_json::json!(own));
        let end = at.off + MARK;
        let done = now != wanted
            && doc.para_mut(at.story, &at.path).is_ok_and(|para| {
                para.format(at.off, end, &|look| give(look, &wanted))
                    .is_ok()
            });
        if done {
            painted.push((*at).clone());
        }
    }
    if look.is_none() {
        plain.clear();
    }
    let news = cell.plain != plain || cell.worn != look;
    (cell.plain, cell.worn) = (plain, look);
    news
}

/// Takes the look of a condition of `cell` from one that is beside it.
pub(crate) fn bare(look: &mut CharProps, cell: &Cell) {
    take(look, cell, &cell.plain.first().map_or_default(read));
}

/// The same for a cell that was `held` before. Whether there was anything to take.
fn take(look: &mut CharProps, cell: &Cell, held: &CharProps) -> bool {
    let worn = of_color(look.color, &of_all([cell]));
    let bare = own(look, &worn, held);
    give(look, &bare);
    !worn.is_empty()
}

/// The look of what is typed next, where it would have that of the condition of a cell.
fn plain_look(session: &Session) -> Option<CharProps> {
    if session.waiting().is_some() {
        return None;
    }
    let (mut from, _) = session.sel.ordered();
    // It takes the look of the first that is selected, or else of what is before the caret.
    let mut look = if session.sel.is_collapsed() {
        from.off = from.off.checked_sub(MARK)?;
        session.caret_props()
    } else {
        session.typing_props()
    };
    // All of a condition have a color.
    if !matches!(look.color, Some(TextColor::Rgb(_))) {
        return None;
    }
    let doc = &session.doc;
    let id = cell_of(doc.para_at(&from)?.object_at(from.off)?)?;
    let report = report(doc).ok()?;
    let cell = report.cell(id)?;
    let held = if let [only] = cell.plain.as_slice() {
        read(only)
    } else {
        let places = places(doc).into_iter();
        let places: Vec<_> = places.filter(|(held, _)| held == id).collect();
        let number = places.iter().position(|(_, held)| *held == from)?;
        plain_at(cell, number, places.len())
    };
    take(&mut look, cell, &held).then_some(look)
}

/// The look of what is put where the caret is, or in the place of what is selected.
pub(crate) fn look_here(session: &Session) -> CharProps {
    plain_look(session).unwrap_or_else(|| session.typing_props())
}

/// What is typed beside a cell, or in its place, must not take the look of its condition. `held` is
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

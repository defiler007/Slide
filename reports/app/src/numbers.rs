// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How numbers and dates are written in a report.
//!
//! A report says so itself, so that it is the same on each computer. It goes by its project, but
//! only once someone agreed: a report that is done must not look different because it was opened.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::Path;

use reports_cells::{Figure, NumberStyle};
use serde_json::{Value, json};
use wordcraft_doc::locale_number::decimal_separator;
use wordcraft_doc::para::OBJ;
use wordcraft_doc::{Document, InlineObject, Paragraph, Pos};
use wordcraft_engine::{CmdError, CmdResult, Session};

use crate::totals::number_in;
use crate::{doc_cells, totals};

/// How much is shown around a number in the text, on each side.
const AROUND: usize = 30;
/// What is written over a column of codes, as its letters alone.
#[rustfmt::skip]
const HEADINGS: [&str; 20] = [
    "aa", "code", "item", "no", "note", "notes", "nr", "number", "paragraph", "ref", "reference",
    "section", "step", "αα", "αρ", "αριθμός", "κωδ", "κωδικός", "παράγραφος", "σημ",
];

/// A number that only its author can judge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Check {
    pub(crate) at: Pos,
    /// The number.
    pub(crate) text: String,
    /// The same with what is around it.
    pub(crate) line: String,
}

/// What is typed in a document, seen by who wants another style.
#[derive(Debug, Default)]
pub(crate) struct Typed {
    /// Cells of tables that are a number, with the same number in the new style.
    cells: Vec<(Pos, String)>,
    /// The same of what formulas show.
    results: Vec<(Pos, String)>,
    /// The numbers in the text that mean another one, or nothing, in the new style. They are left,
    /// as each may be the number of a paragraph.
    pub(crate) checks: Vec<Check>,
    /// Those of `cells` that may be a code all the same, such as 3.10 before the name of a section.
    pub(crate) codes: Vec<Check>,
}

impl Typed {
    pub(crate) fn new(doc: &Document, from: &NumberStyle, to: &NumberStyle) -> Self {
        let mut out = Self::default();
        for story in doc_cells::stories(doc) {
            for path in doc.para_paths(story) {
                let Some(para) = doc.para(story, &path) else {
                    continue;
                };
                let at = Pos::new(story, path, 0);
                let live = Live::new(para);
                let in_table = at.path.cell().is_some();
                let same = in_table.then(|| rewritten(&live.text, from, to)).flatten();
                out.add_results(para, &at, from, to);
                match same {
                    Some(same) if same == live.text => {}
                    Some(same) => {
                        if is_code(&live.text) && is_place_of_codes(doc, &at) {
                            out.codes.push(code(doc, &at, &live.text, &same));
                        }
                        out.cells.push((at, same));
                    }
                    None => out.checks.extend(live.checks(&at, from, to)),
                }
            }
        }
        out
    }

    /// The results of fields in `para`, but for those of cells. The totals among them are worked out
    /// again where that is possible.
    fn add_results(&mut self, para: &Paragraph, at: &Pos, from: &NumberStyle, to: &NumberStyle) {
        for (off, object) in para.objects_with_offsets() {
            let InlineObject::Field { instr, result, .. } = object else {
                continue;
            };
            // What is struck out tells what was there.
            let is_struck = para.props_of_char(off).del.is_some();
            if is_struck || result.is_empty() || doc_cells::cell_of(object).is_some() {
                continue;
            }
            let at = Pos::new(at.story, at.path.clone(), off);
            let same = || rewritten(result, from, to);
            match instr.trim_start().starts_with('=').then(same).flatten() {
                Some(same) if same == *result => {}
                Some(same) => self.results.push((at, same)),
                None => {
                    let live = Live {
                        text: result.clone(),
                        places: vec![off; result.chars().count()],
                    };
                    self.checks.extend(live.checks(&at, from, to));
                }
            }
        }
    }

    /// What may be a code in the tables of `doc`, which was switched from `from` to `to`: as it was
    /// and as it is now.
    pub(crate) fn switched_codes(
        doc: &Document,
        from: &NumberStyle,
        to: &NumberStyle,
    ) -> Vec<Check> {
        let codes = Self::new(doc, to, from).codes.into_iter();
        let codes = codes.filter_map(|held| {
            let now = Live::new(doc.para(held.at.story, &held.at.path)?).text;
            Some(code(doc, &held.at, &held.text, &now))
        });
        codes.collect()
    }

    /// Whether nothing is written in one way or the other.
    pub(crate) const fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.results.is_empty() && self.checks.is_empty()
    }
}

/// `text`, the whole of a cell, with the same number or date in `to`. There may be a currency around
/// it. None if it is neither, or cannot be written there.
fn rewritten(text: &str, from: &NumberStyle, to: &NumberStyle) -> Option<String> {
    let number = number_in(text, from);
    // A total has to count the same.
    if let Some(same) = from.rewritten(text, to)
        && number_in(&same, to) == number
    {
        return Some(same);
    }
    let number = number?;
    if number_in(text, to) == Some(number) {
        return Some(text.to_owned());
    }
    let is_digit = |c: char| c.is_ascii_digit();
    let (begin, end) = (text.find(is_digit)?, text.rfind(is_digit)? + 1);
    let before = text[..begin].chars().next_back();
    let begin = begin
        - before
            .filter(|c| *c == from.decimal)
            .map_or(0, char::len_utf8);
    let inner = &text[begin..end];
    // One with the point of another country is before the decimals all the same.
    let decimals = inner.rfind(from.decimal).or_else(|| {
        let has_decimals = number.fract() != 0.;
        has_decimals.then(|| inner.rfind(['.', ','])).flatten()
    });
    let signs = inner.char_indices().map(|(at, c)| match c {
        _ if Some(at) == decimals => to.decimal,
        '.' | ',' => to.group,
        _ if c == from.group => to.group,
        _ => c,
    });
    let inner: String = signs.collect();
    let out = format!("{}{inner}{}", &text[..begin], &text[end..]);
    (number_in(&out, to) == Some(number)).then_some(out)
}

/// A paragraph as it reads once all changes in it are accepted. What only marks a place in it, such
/// as a bookmark or a comment, is not there, and other objects are one sign.
struct Live {
    text: String,
    /// Where each letter is in the paragraph.
    places: Vec<usize>,
}

impl Live {
    fn new(para: &Paragraph) -> Self {
        let struck = para.deleted_ranges();
        let (mut text, mut places) = (String::new(), Vec::new());
        for (at, c) in para.text.char_indices() {
            let is_mark = || {
                let object = para.object_at(at);
                object.is_none_or(|object| object.plain_text().is_empty())
            };
            if struck.iter().any(|range| range.contains(&at)) || c == OBJ && is_mark() {
                continue;
            }
            text.push(c);
            places.push(at);
        }
        Self { text, places }
    }

    /// The numbers in it that mean something else in `to`.
    fn checks(&self, at: &Pos, from: &NumberStyle, to: &NumberStyle) -> Vec<Check> {
        let mut out = Vec::new();
        for (begin, number) in numbers(&self.text, from) {
            if from.stored(number, None) == to.stored(number, None) {
                continue;
            }
            let place = self.places.get(self.text[..begin].chars().count());
            let off = place.copied().unwrap_or(at.off);
            out.push(Check {
                at: Pos::new(at.story, at.path.clone(), off),
                text: number.to_owned(),
                line: self.line(begin, begin + number.len()),
            });
        }
        out
    }

    /// What is from `begin` to `end`, with what is around it.
    fn line(&self, begin: usize, end: usize) -> String {
        let text = self.text.as_str();
        let first = text[..begin].char_indices().rev().take(AROUND).last();
        let last = text[end..].char_indices().nth(AROUND);
        let first = first.map_or(begin, |(at, _)| at);
        let last = last.map_or(text.len(), |(at, _)| end + at);
        let mut line = text[first..last].replace([OBJ, '\n', '\t'], " ");
        if first > 0 {
            line.insert(0, '…');
        }
        if last < text.len() {
            line.push('…');
        }
        line.trim().to_owned()
    }
}

/// The numbers and dates in a text, with where they begin. What follows a letter is the code of
/// something, as in A1.200, unless that is a currency.
fn numbers<'a>(text: &'a str, style: &NumberStyle) -> Vec<(usize, &'a str)> {
    let is_digit = |c: char| c.is_ascii_digit();
    let is_part = |c: char| is_digit(c) || matches!(c, '.' | ',' | '\'' | '’' | '/' | '-');
    let follows_code = |begin: usize| {
        let word = text[..begin].trim_end_matches(char::is_alphabetic);
        let letters = &text[word.len()..begin];
        let is_currency = letters.len() == 3
            && letters.bytes().all(|b| b.is_ascii_uppercase())
            && !word.ends_with(char::is_alphanumeric);
        !letters.is_empty() && !is_currency
    };
    let mut out = Vec::new();
    // Whether the piece that begins at `from` is a number, or has none in it.
    let mut take = |from: usize, piece: &'a str| {
        let (Some(begin), Some(end)) = (piece.find(is_digit), piece.rfind(is_digit)) else {
            return true;
        };
        let number = &piece[begin..=end];
        let stored = style.stored(number, None);
        let is_number = matches!(Figure::read(&stored), Figure::Number(..));
        if is_number && !follows_code(from + begin) {
            out.push((from + begin, number));
        }
        is_number
    };
    let mut from = 0;
    for piece in text.split(|c| !is_part(c)) {
        if !take(from, piece) {
            // It goes from one number to another.
            let mut from = from;
            for piece in piece.split(['-', '/']) {
                take(from, piece);
                from += piece.len() + 1;
            }
        }
        from += piece.len();
        from += text[from..].chars().next().map_or(0, char::len_utf8);
    }
    out
}

/// Whether a number looks like that of a section: two numbers with one sign between them.
fn is_code(text: &str) -> bool {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let parts = text.trim().split_once(['.', ',']);
    parts.is_some_and(|(before, after)| is_number(before) && is_number(after))
}

/// Whether codes are often in this paragraph of a table: it is in the first column, beside another
/// text in its cell, or in a column that has a heading for codes.
fn is_place_of_codes(doc: &Document, at: &Pos) -> bool {
    let Some((path, row, cell)) = at.path.cell() else {
        return false;
    };
    let Some(table) = doc.table(at.story, &path) else {
        return false;
    };
    let text = |row: usize, cell: usize| {
        let cell = table.rows.get(row).and_then(|row| row.cells.get(cell));
        let blocks = cell.into_iter().flat_map(|cell| &cell.blocks);
        let paras = blocks.filter_map(|block| block.as_para());
        paras.map(Paragraph::final_text).collect::<String>()
    };
    let column = table.grid_col(row, cell);
    let is_headed = || {
        let heading = table.cell_at_grid(0, column).map(|cell| text(0, cell));
        let mut heading = heading.unwrap_or_default().to_lowercase();
        heading.retain(char::is_alphabetic);
        HEADINGS.contains(&heading.as_str())
    };
    // In a table with one column there is nothing that a code could be of.
    (column == 0 && table.cols() > 1)
        || text(row, cell).contains(char::is_alphabetic)
        || is_headed()
}

/// What may be a code in a table, which was `text` and is now `same`, with the rest of its row.
fn code(doc: &Document, at: &Pos, text: &str, same: &str) -> Check {
    let row = at.path.cell().and_then(|(path, row, cell)| {
        let cells = &doc.table(at.story, &path)?.rows.get(row)?.cells;
        let others = cells.iter().enumerate().filter(|(ix, _)| *ix != cell);
        let paras = others.flat_map(|(_, cell)| &cell.blocks);
        let texts = paras.filter_map(|block| Some(block.as_para()?.final_text()));
        let texts: Vec<String> = texts.filter(|text| !text.trim().is_empty()).collect();
        Some(texts.join("  "))
    });
    let row: String = row.unwrap_or_default().chars().take(2 * AROUND).collect();
    let line = format!("{} → {}  {row}", text.trim(), same.trim());
    Check {
        at: at.clone(),
        text: same.to_owned(),
        line: line.trim().to_owned(),
    }
}

/// Signs of a paragraph that others take the place of.
struct Change {
    /// The old ones, with where each is.
    was: Vec<(usize, char)>,
    /// Where the new ones go if there were none.
    at: usize,
    now: String,
}

impl Change {
    fn make(self, para: &mut Paragraph) -> Result<(), CmdError> {
        let Self { was, at, now } = self;
        let look_at = |para: &Paragraph, at: usize| para.props_of_char(at).clone();
        if was.len() == now.chars().count() {
            for ((at, was), now) in was.into_iter().rev().zip(now.chars().rev()) {
                if was != now {
                    let look = look_at(para, at);
                    para.delete(at, at + was.len_utf8())?;
                    para.insert_text(at, now.encode_utf8(&mut [0; 4]), &look)?;
                }
            }
            return Ok(());
        }
        // One that is new looks like what is before it.
        let before = para.text[..at].char_indices().next_back();
        let like = was.first().or(before.as_ref()).map_or(at, |(at, _)| *at);
        let look = look_at(para, like);
        for (at, was) in was.into_iter().rev() {
            para.delete(at, at + was.len_utf8())?;
        }
        para.insert_text(at, &now, &look)?;
        Ok(())
    }
}

/// Writes `text`, the same number, in the place of a paragraph's own. Each digit and each sign keeps
/// its look. What is struck out stays, and so does what marks a place.
fn rewrite(para: &mut Paragraph, text: &str) -> Result<(), CmdError> {
    let live = Live::new(para);
    let old: Vec<(usize, char)> = live.places.into_iter().zip(live.text.chars()).collect();
    let is_digit = |c: &char| c.is_ascii_digit();
    let digits = |text: &str| text.chars().filter(is_digit).collect::<String>();
    let end = old.last().map_or(0, |(at, c)| at + c.len_utf8());
    let mut changes = Vec::new();
    if digits(&live.text) == digits(text) {
        // What is before each digit, and after the last.
        let mut now = text.split(|c: char| c.is_ascii_digit());
        let mut was = Vec::new();
        for (at, c) in old {
            if is_digit(&c) {
                let now = now.next().unwrap_or_default().to_owned();
                let was: Vec<(usize, char)> = std::mem::take(&mut was);
                let at = was.first().map_or(at, |(at, _)| *at);
                changes.push(Change { was, at, now });
            } else {
                was.push((at, c));
            }
        }
        let now = now.next().unwrap_or_default().to_owned();
        let at = was.first().map_or(end, |(at, _)| *at);
        changes.push(Change { was, at, now });
    } else {
        // A date in another order.
        let at = old.first().map_or(0, |(at, _)| *at);
        let now = text.to_owned();
        changes.push(Change { was: old, at, now });
    }
    for change in changes.into_iter().rev() {
        change.make(para)?;
    }
    para.touch();
    Ok(())
}

/// The command that has the report write numbers in another way. Its cells show the same numbers in
/// it until they are worked out again. It fails, and changes nothing, if a total would come to
/// another number.
pub(crate) fn switch(session: &mut Session, params: &Value) -> CmdResult {
    let to: NumberStyle = serde_json::from_value(params["numbers"].clone())
        .map_err(|why| CmdError::Params(why.to_string()))?;
    let from = totals::style_of(&session.doc);
    let from =
        from.ok_or_else(|| CmdError::Failed("nobody knows how numbers are written".into()))?;
    let before = totals::Sums::new(&session.doc, from);
    let typed = Typed::new(&session.doc, &from, &to);
    for (at, text) in &typed.cells {
        rewrite(session.doc.para_mut(at.story, &at.path)?, text)?;
    }
    for (at, text) in &typed.results {
        totals::set(&mut session.doc, at, text);
    }
    for (_, at) in doc_cells::places(&session.doc) {
        // One that is struck out tells what was there, and nobody works it out again.
        let para = session.doc.para_at(&at);
        let is_struck = para.is_some_and(|para| para.props_of_char(at.off).del.is_some());
        if !is_struck && let Some(text) = rewritten(totals::shown(&session.doc, &at), &from, &to) {
            totals::set(&mut session.doc, &at, &text);
        }
    }
    doc_cells::keep_numbers(&mut session.doc, to).map_err(CmdError::Failed)?;
    if let Some(why) = before.other_than(&totals::Sums::new(&session.doc, to)) {
        return Err(CmdError::Failed(why));
    }
    let sel = &mut session.sel;
    for at in [&mut sel.anchor, &mut sel.focus] {
        if let Some(para) = session.doc.para(at.story, &at.path) {
            at.off = para.clamp(at.off);
        }
    }
    totals::show(session);
    Ok(json!({"cells": typed.cells.len(), "toCheck": typed.checks.len()}))
}

/// The same style but for the decimals: after a comma instead of a point, or the other way.
fn other_than(style: &NumberStyle) -> NumberStyle {
    let (decimal, group) = if style.decimal == ',' {
        ('.', ',')
    } else {
        (',', '.')
    };
    NumberStyle {
        decimal,
        group,
        ..*style
    }
}

/// Which of two styles `doc`, which comes from elsewhere, is written in: the one in which its totals
/// come to what they show. If that is both or none, the one in which all its numbers can be read,
/// and then that of the language that they are in. None if nothing tells.
fn found_in(doc: &Document, one: NumberStyle, other: NumberStyle) -> Option<NumberStyle> {
    let more = |votes: [usize; 2]| match votes[0].cmp(&votes[1]) {
        Ordering::Greater => Some(one),
        Ordering::Less => Some(other),
        Ordering::Equal => None,
    };
    let right = [one, other].map(|style| totals::Sums::new(doc, style).as_shown());
    if let Some(style) = more(right) {
        return Some(style);
    }
    let (mut read, mut spoken) = ([0; 2], [0; 2]);
    for story in doc_cells::stories(doc) {
        for path in doc.para_paths(story) {
            let Some(para) = doc.para(story, &path) else {
                continue;
            };
            let live = Live::new(para);
            let at = Pos::new(story, path, 0);
            let is_number = |number: &str, style: &NumberStyle| {
                let stored = style.stored(number, None);
                matches!(Figure::read(&stored), Figure::Number(..))
            };
            for (ix, (from, to)) in [(one, other), (other, one)].iter().enumerate() {
                let found = live.checks(&at, from, to).into_iter();
                let count = found.filter(|check| !is_number(&check.text, to)).count();
                read[ix] += count;
            }
            for check in live.checks(&at, &one, &other) {
                let look = para.props_of_char(check.at.off);
                let style = para.props.style.as_deref();
                let lang = doc.styles.resolve_char(style, look).lang;
                let is_one = decimal_separator(lang.as_deref()) == one.decimal;
                spoken[usize::from(!is_one)] += 1;
            }
        }
    }
    more(read).or_else(|| more(spoken))
}

thread_local! {
    /// The documents that came from a file, by their ids. Commands are plain functions, so they wait
    /// here.
    static FROM_FILES: RefCell<HashSet<u64>> = RefCell::default();
}

/// Notes that a document was just opened, if it is from a file.
pub(crate) fn opened(session: &Session) {
    if session.path.is_some() {
        FROM_FILES.with_borrow_mut(|held| held.insert(session.document_id()));
    }
}

/// Before a document becomes a report: one from a file may be written in another way than this
/// computer writes numbers. Then it says so from now on.
pub(crate) fn settle(session: &mut Session) {
    let doc = &session.doc;
    // What was typed here is as this computer writes, whatever its language is called.
    let is_from_file = FROM_FILES.with_borrow(|held| held.contains(&session.document_id()));
    if !is_from_file || totals::is_report(session) {
        return;
    }
    if let Some(here) = totals::style_of(doc)
        && let Some(style) = found_in(doc, here, other_than(&here))
        && style != here
    {
        // There is no record yet that could not be read.
        let _ = doc_cells::keep_numbers(&mut session.doc, style);
    }
}

/// Before a report is saved, as what `to` names if anything: it says how its numbers are written,
/// so that another computer reads them in the same way. That is no step to undo.
pub(crate) fn note(session: &mut Session, to: Option<&Path>) {
    let becomes_one = to.is_some_and(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("slidereport"))
    });
    if !becomes_one && !totals::is_report(session) {
        return;
    }
    settle(session);
    let doc = &session.doc;
    let has_digits = || {
        doc_cells::stories(doc).into_iter().any(|story| {
            let mut paras = doc.para_paths(story).into_iter();
            paras.any(|path| {
                let para = doc.para(story, &path);
                para.is_some_and(|para| para.text.contains(|c: char| c.is_ascii_digit()))
            })
        })
    };
    // One without anything to write in one way or the other can still go by any project.
    let is_open = doc_cells::report(doc)
        .is_ok_and(|report| report.numbers.is_none() && (!report.cells.is_empty() || has_digits()));
    if is_open
        && let Some(style) = totals::style_of(&session.doc)
        && style.is_sound()
    {
        // The record was just read, so it can be written.
        let _ = doc_cells::keep_numbers(&mut session.doc, style);
    }
}

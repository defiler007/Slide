// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How numbers and dates are written in a report.
//!
//! A report says so itself, so that it is the same on each computer. It goes by its project, but
//! only once someone agreed: a report that is done must not look different because it was opened.

use std::path::Path;

use reports_cells::{Figure, NumberStyle};
use serde_json::{Value, json};
use wordcraft_doc::{Document, Paragraph, Pos};
use wordcraft_engine::{CmdError, CmdResult, Session};

use crate::{doc_cells, totals};

/// How much is shown around a number in the text, on each side.
const AROUND: usize = 30;

/// A number in the text that means another one, or nothing, in the new style. Nobody but its author
/// knows whether it is the number of a paragraph.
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
    pub(crate) checks: Vec<Check>,
}

impl Typed {
    pub(crate) fn new(doc: &Document, from: &NumberStyle, to: &NumberStyle) -> Self {
        let mut out = Self::default();
        for story in doc_cells::stories(doc) {
            for path in doc.para_paths(story) {
                let Some(para) = doc.para(story, &path) else {
                    continue;
                };
                let in_table = path.cell().is_some();
                let at = Pos::new(story, path, 0);
                let is_whole = in_table && para.deleted_ranges().is_empty();
                let same = is_whole.then(|| from.rewritten(&para.text, to)).flatten();
                match same {
                    Some(same) if same == para.text => {}
                    Some(same) => out.cells.push((at, same)),
                    None => out.checks.extend(checks(para, &at, from, to)),
                }
            }
        }
        out
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.checks.is_empty()
    }
}

/// The numbers in a paragraph that mean something else in `to`.
fn checks<'a>(
    para: &'a Paragraph,
    at: &'a Pos,
    from: &'a NumberStyle,
    to: &'a NumberStyle,
) -> impl Iterator<Item = Check> + 'a {
    let text = para.text.as_str();
    let is_part = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '\'' | '’' | '/' | '-');
    let parts = text.split(move |c| !is_part(c));
    parts.filter_map(move |part| {
        let begin = part.find(|c: char| c.is_ascii_digit())?;
        let end = part.rfind(|c: char| c.is_ascii_digit())? + 1;
        // It is a piece of `text`, so this is where it begins there.
        let begin = part.as_ptr().addr() - text.as_ptr().addr() + begin;
        let number = &part[part.find(|c: char| c.is_ascii_digit())?..end];
        let end = begin + number.len();
        let before = text[..begin].chars().next_back();
        let after = text[end..].chars().next();
        // As in the code A1.200.
        let is_code = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let stored = from.stored(number, None);
        let is_number = matches!(Figure::read(&stored), Figure::Number(..));
        if !is_number
            || is_code(before)
            || is_code(after)
            || to.stored(number, None) == stored
            || para.props_of_char(begin).del.is_some()
        {
            return None;
        }
        let first = text[..begin].char_indices().rev().take(AROUND).last();
        let last = text[end..].char_indices().nth(AROUND);
        let first = first.map_or(begin, |(at, _)| at);
        let last = last.map_or(text.len(), |(at, _)| end + at);
        let mut line = text[first..last].replace(['\u{FFFC}', '\n', '\t'], " ");
        if first > 0 {
            line.insert(0, '…');
        }
        if last < text.len() {
            line.push('…');
        }
        let mut at = at.clone();
        at.off = begin;
        Some(Check {
            at,
            text: number.to_owned(),
            line: line.trim().to_owned(),
        })
    })
}

/// Writes `text`, the same number, in the place of a paragraph's own. Each sign keeps its look.
fn rewrite(para: &mut Paragraph, text: &str) -> Result<(), CmdError> {
    let old: Vec<(usize, char)> = para.text.char_indices().collect();
    if old.len() == text.chars().count() {
        let signs: Vec<_> = old.into_iter().zip(text.chars()).collect();
        for ((at, was), now) in signs.into_iter().rev() {
            if was != now {
                let look = para.props_of_char(at).clone();
                para.delete(at, at + was.len_utf8())?;
                para.insert_text(at, now.encode_utf8(&mut [0; 4]), &look)?;
            }
        }
    } else {
        let look = para.props_of_char(0).clone();
        para.delete(0, para.len())?;
        para.insert_text(0, text, &look)?;
    }
    para.touch();
    Ok(())
}

/// The command that has the report write numbers in another way. Its cells show the same numbers in
/// it until they are worked out again.
pub(crate) fn switch(session: &mut Session, params: &Value) -> CmdResult {
    let to: NumberStyle = serde_json::from_value(params["numbers"].clone())
        .map_err(|why| CmdError::Params(why.to_string()))?;
    let from = totals::style_of(&session.doc);
    let from =
        from.ok_or_else(|| CmdError::Failed("nobody knows how numbers are written".into()))?;
    let typed = Typed::new(&session.doc, &from, &to);
    for (at, text) in &typed.cells {
        rewrite(session.doc.para_mut(at.story, &at.path)?, text)?;
    }
    for (_, at) in doc_cells::places(&session.doc) {
        if let Some(text) = from.rewritten(totals::shown(&session.doc, &at), &to) {
            totals::set(&mut session.doc, &at, &text);
        }
    }
    doc_cells::keep_numbers(&mut session.doc, to).map_err(CmdError::Failed)?;
    let sel = &mut session.sel;
    for at in [&mut sel.anchor, &mut sel.focus] {
        if let Some(para) = session.doc.para(at.story, &at.path) {
            at.off = para.clamp(at.off);
        }
    }
    totals::show(session);
    Ok(json!({"cells": typed.cells.len(), "toCheck": typed.checks.len()}))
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

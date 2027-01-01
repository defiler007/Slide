// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The totals that `WordCraft` makes in tables of the text, such as `=SUM(ABOVE)`.
//!
//! `WordCraft` works them out when someone asks for it, and reads numbers by the language of the
//! text. Here they follow the cells above them at once, and read numbers as the cells write them.
//! One that cannot be worked out with certainty keeps what it showed, and is listed.

use std::cell::Cell as Waiting;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use reports_cells::{NumberStyle, Value as Figure};
use serde_json::{Value, json};
use wordcraft_doc::{Cell, Document, InlineObject, Paragraph, Path, Pos, StoryRef, Table};
use wordcraft_engine::cmd::table_formula::{evaluate_field_with, parse_number, split_switch};
use wordcraft_engine::{CmdError, CmdResult, Session};

use crate::{commands, doc_cells};

mod formula;

pub(crate) const INSERT: &str = "table.formula";
pub(crate) const UPDATE: &str = "references.updateFields";

/// What stands for a cell without a result, to see whether a total goes by it.
const TRIALS: [&str; 2] = ["987654321987", "-987654321987"];
const CIRCLE: &str = "#CIRC!";
/// Of a formula with a number such as 1,240 where that can be two things.
const TWO_WAYS: &str = "its formula can mean two things, as a point and a comma change places \
                        between countries";

thread_local! {
    /// How numbers are written here. Commands are plain functions, so it waits here.
    static STYLE: Waiting<Option<NumberStyle>> = const { Waiting::new(None) };
}

/// From now on numbers are read and written like this where a report does not say how.
pub(crate) fn write_in(style: NumberStyle) {
    STYLE.set(Some(style));
}

/// How numbers are written in `doc`.
pub(crate) fn style_of(doc: &Document) -> Option<NumberStyle> {
    let here = STYLE.get()?;
    // One that cannot be read says nothing.
    let report = doc_cells::report(doc).unwrap_or_default();
    Some(report.style(&here))
}

/// The number that `WordCraft` reads in a text, where numbers are written in `style`.
pub(crate) fn number_in(text: &str, style: &NumberStyle) -> Option<f64> {
    parse_number(text, Some(language(style)))
}

/// Any language that writes numbers as `style`.
const fn language(style: &NumberStyle) -> &'static str {
    if style.decimal == ',' { "el" } else { "en" }
}

/// A cell of a table.
type Place = (StoryRef, Path, usize, usize);

/// A formula in a cell of a table.
struct Total {
    at: Pos,
    instr: String,
    /// The same as `WordCraft` reads it, if it can mean only one thing.
    code: Option<String>,
    table: Path,
    row: usize,
    cell: usize,
    /// Whether large numbers are written in groups of three digits around it.
    groups: bool,
}

/// What a total shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Shows {
    Result(String),
    /// What stands for a result, as there is none.
    Error(String),
    /// What it showed before, as nobody can tell here what it comes to. This says why.
    Old(String),
}

/// Why there is no result.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Wrong {
    /// There is none. This is shown.
    Error(String),
    /// It is not known here.
    Unclear(String),
}

/// A total that was left as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Left {
    pub(crate) at: Pos,
    pub(crate) formula: String,
    pub(crate) why: String,
}

impl Total {
    /// Of the formula `instr` at `at`, if that is in a table.
    fn new(at: Pos, instr: &str) -> Option<Self> {
        let (table, row, cell) = at.path.cell()?;
        let instr = instr.to_owned();
        Some(Self {
            at,
            instr,
            code: None,
            table,
            row,
            cell,
            groups: true,
        })
    }

    fn place(&self) -> Place {
        (self.at.story, self.table.clone(), self.row, self.cell)
    }

    /// Writes a result as the other numbers in the table are written.
    fn written(&self, text: &str, style: &NumberStyle) -> String {
        let switch = split_switch(&self.instr).1;
        if switch.is_some_and(|switch| switch.contains("\\#")) {
            return with_signs(text, style);
        }
        let is_number = |c: char| c.is_ascii_digit() || matches!(c, '-' | '.' | ',');
        if !text.chars().all(is_number) || !self.groups {
            return text.to_owned();
        }
        let (sign, digits) = text
            .strip_prefix('-')
            .map_or(("", text), |rest| ("-", rest));
        let end = digits.find(['.', ',']).unwrap_or(digits.len());
        let (whole, rest) = digits.split_at(end);
        let mut out = sign.to_owned();
        for (ix, digit) in whole.chars().enumerate() {
            if ix > 0 && (whole.len() - ix).is_multiple_of(3) {
                out.push(style.group);
            }
            out.push(digit);
        }
        out + rest
    }
}

/// `text` with the signs of `style` in its numbers. A picture such as `#,##0.00` always gives those
/// of English.
fn with_signs(text: &str, style: &NumberStyle) -> String {
    let all: Vec<char> = text.chars().collect();
    let is_digit = |ix: Option<usize>| {
        let c = ix.and_then(|ix| all.get(ix));
        c.is_some_and(char::is_ascii_digit)
    };
    let signs = all.iter().enumerate().map(|(ix, c)| {
        let is_between = is_digit(ix.checked_sub(1)) && is_digit(Some(ix + 1));
        match c {
            ',' if is_between => style.group,
            '.' if is_between => style.decimal,
            _ => *c,
        }
    });
    signs.collect()
}

fn text_of(cell: &Cell) -> String {
    let paras = cell.blocks.iter().filter_map(|block| block.as_para());
    let texts: Vec<String> = paras.map(Paragraph::plain_text).collect();
    texts.join("\n")
}

/// Whether the numbers in a table are written in groups of three digits. They are if none tells.
fn has_groups(table: &Table, group: char) -> bool {
    let digits = |part: &str| part.chars().take_while(char::is_ascii_digit).count();
    let is_grouped = |text: &str| {
        let mut parts = text.split(group);
        let begins = parts.next().is_some_and(|part| {
            let last = part.chars().next_back();
            last.is_some_and(|c| c.is_ascii_digit())
        });
        begins && parts.next().is_some_and(|part| digits(part) == 3)
    };
    let is_plain = |text: &str| {
        let begin = text.find(|c: char| c.is_ascii_digit());
        begin.is_some_and(|at| digits(&text[at..]) > 3)
    };
    let cells = table.rows.iter().flat_map(|row| &row.cells);
    let texts: Vec<String> = cells.map(text_of).collect();
    texts.iter().any(|text| is_grouped(text)) || !texts.iter().any(|text| is_plain(text))
}

/// The totals in a document. What is locked or struck out stays as it is.
fn totals(doc: &Document) -> Vec<Total> {
    let mut out = Vec::new();
    for story in doc_cells::stories(doc) {
        for path in doc.para_paths(story) {
            if path.cell().is_none() {
                continue;
            }
            let Some(para) = doc.para(story, &path) else {
                continue;
            };
            for (off, object) in para.objects_with_offsets() {
                if let InlineObject::Field {
                    instr,
                    locked: false,
                    ..
                } = object
                    && instr.trim_start().starts_with('=')
                    && para.props_of_char(off).del.is_none()
                {
                    out.extend(Total::new(Pos::new(story, path.clone(), off), instr));
                }
            }
        }
    }
    out
}

/// What the field at `at` shows.
pub(crate) fn shown<'a>(doc: &'a Document, at: &Pos) -> &'a str {
    match doc.para_at(at).and_then(|para| para.object_at(at.off)) {
        Some(InlineObject::Field { result, .. }) => result,
        _ => "",
    }
}

pub(crate) fn set(doc: &mut Document, at: &Pos, text: &str) {
    if let Ok(para) = doc.para_mut(at.story, &at.path)
        && let Some(InlineObject::Field { result, dirty, .. }) = para.object_at_mut(at.off)
    {
        text.clone_into(result);
        *dirty = false;
        para.touch();
    }
}

/// Takes what is struck out from a paragraph. What only marks a place stays, such as the end of a
/// bookmark.
fn drop_struck_out(para: &mut Paragraph) {
    let struck = para.deleted_ranges();
    let letters = para.text.char_indices();
    let gone: Vec<(usize, usize)> = letters
        .filter(|(at, _)| struck.iter().any(|range| range.contains(at)))
        .filter(|(at, _)| {
            let object = para.object_at(*at);
            object.is_none_or(|object| !object.plain_text().is_empty())
        })
        .map(|(at, letter)| (at, at + letter.len_utf8()))
        .collect();
    for (from, to) in gone.into_iter().rev() {
        // It was just found there.
        let _ = para.delete(from, to);
    }
}

/// A copy of a document in which totals are worked out.
struct Work<'a> {
    doc: Document,
    style: &'a NumberStyle,
    totals: Vec<Total>,
    /// What each of them showed.
    before: Vec<String>,
    /// The cells with a total, and those that show a cell of a checklist. They are part of a row of
    /// numbers also while there is none in them: in Word a sum would end there, and leave out all
    /// that is behind.
    own: HashSet<Place>,
    linked: HashSet<Place>,
    /// The cells without a result, with what is wrong.
    faults: HashMap<Place, (Pos, Wrong)>,
}

impl<'a> Work<'a> {
    fn new(doc: &Document, style: &'a NumberStyle) -> Self {
        let mut doc = doc.clone();
        // What is struck out is no longer there, but for who looks at the changes.
        for story in doc_cells::stories(&doc) {
            for path in doc.para_paths(story) {
                let has_struck = || {
                    let para = doc.para(story, &path);
                    para.is_some_and(|para| !para.deleted_ranges().is_empty())
                };
                if path.cell().is_some()
                    && has_struck()
                    && let Ok(para) = doc.para_mut(story, &path)
                {
                    drop_struck_out(para);
                }
            }
        }
        let mut totals = totals(&doc);
        let before = totals
            .iter()
            .map(|total| shown(&doc, &total.at).to_owned())
            .collect();
        let mut tables: HashMap<(StoryRef, Path), bool> = HashMap::new();
        for total in &mut totals {
            // What it showed must not count, or one that needs itself would grow each time.
            set(&mut doc, &total.at, "");
            total.code = formula::read(&total.instr, style);
            tables
                .entry((total.at.story, total.table.clone()))
                .or_default();
        }
        for ((story, path), groups) in &mut tables {
            let table = doc.table(*story, path);
            *groups = table.is_none_or(|table| has_groups(table, style.group));
        }
        for total in &mut totals {
            let table = (total.at.story, total.table.clone());
            total.groups = tables.get(&table).is_none_or(|groups| *groups);
        }
        let own = totals.iter().map(Total::place).collect();
        let (mut linked, mut faults) = (HashSet::new(), HashMap::new());
        // One that cannot be read has no cells to tell of.
        let report = doc_cells::report(&doc).unwrap_or_default();
        for (id, at) in doc_cells::places(&doc) {
            let Some((table, row, cell)) = at.path.cell() else {
                continue;
            };
            let place = (at.story, table, row, cell);
            if let Some(Figure::Fault(sign)) = report.cell(&id).map(|cell| &cell.last.value) {
                let wrong = Wrong::Error(sign.clone());
                faults.insert(place.clone(), (at, wrong));
            }
            linked.insert(place);
        }
        let mut out = Self {
            doc,
            style,
            totals,
            before,
            own,
            linked,
            faults,
        };
        let codes = out.totals.iter().filter_map(|total| total.code.as_deref());
        let is_named = |code| !formula::names(code).bookmarks.is_empty();
        if codes.into_iter().any(is_named) {
            out.speak();
        }
        out
    }

    /// Has the tables be in a language that writes numbers as the report does. What is at a bookmark
    /// is only read with the document, and then by the language of the text.
    fn speak(&mut self) {
        let lang = language(self.style);
        for story in doc_cells::stories(&self.doc) {
            for path in self.doc.para_paths(story) {
                if path.cell().is_some()
                    && let Ok(para) = self.doc.para_mut(story, &path)
                {
                    let end = para.len();
                    // From its begin to its end.
                    let _ = para.format(0, end, &|look| look.lang = Some(lang.to_owned()));
                    para.mark.lang = Some(lang.to_owned());
                }
            }
        }
    }

    fn table(&self, total: &Total) -> Option<&Table> {
        self.doc.table(total.at.story, &total.table)
    }

    /// The cells in one direction that a total adds up, as a range. None if there are no numbers.
    fn run_of(&self, table: &Table, total: &Total, name: &str) -> Option<String> {
        let column = table.grid_col(total.row, total.cell);
        let above = |row: usize| Some((row, table.cell_at_grid(row, column)?));
        let beside = |cell: usize| Some((total.row, cell));
        let cells: Vec<Option<(usize, usize)>> = match name.to_ascii_uppercase().as_str() {
            "ABOVE" => (0..total.row).rev().map(above).collect(),
            "BELOW" => (total.row + 1..table.rows.len()).map(above).collect(),
            "LEFT" => (0..total.cell).rev().map(beside).collect(),
            "RIGHT" => {
                let count = table.rows.get(total.row)?.cells.len();
                (total.cell + 1..count).map(beside).collect()
            }
            _ => return None,
        };
        let is_upright = ["ABOVE", "BELOW"]
            .iter()
            .any(|side| name.eq_ignore_ascii_case(side));
        let mut ends = None;
        for at in cells {
            let held = at.and_then(|(row, cell)| {
                let text = text_of(table.rows.get(row)?.cells.get(cell)?);
                let place = (total.at.story, total.table.clone(), row, cell);
                let has_one = number_in(&text, self.style).is_some();
                Some(((row, cell), has_one, place))
            });
            let Some((at, has_one, place)) = held else {
                if ends.is_some() {
                    break;
                }
                continue;
            };
            if has_one || self.faults.contains_key(&place) {
                let (from, _) = ends.unwrap_or((at, at));
                ends = Some((from, at));
            } else if ends.is_some() && !self.own.contains(&place) && !self.linked.contains(&place)
            {
                break;
            }
        }
        let (from, to) = ends?;
        let named = |(row, cell): (usize, usize)| {
            let column = if is_upright {
                column
            } else {
                table.grid_col(row, cell)
            };
            format!("R{}C{}", row + 1, column + 1)
        };
        Some(format!("{}:{}", named(from), named(to)))
    }

    /// The text in the cell of `table` in this row and column, if there is one.
    fn text_at(table: &Table, (row, column): (usize, usize)) -> Option<(usize, String)> {
        let cell = table.cell_at_grid(row, column)?;
        Some((cell, text_of(table.rows.get(row)?.cells.get(cell)?)))
    }

    /// What a total comes to now.
    fn work_out(&self, total: &Total) -> Result<String, Wrong> {
        let unclear = |why: &str| Wrong::Unclear(why.to_owned());
        let code = total.code.as_ref().ok_or_else(|| unclear(TWO_WAYS))?;
        let table = self.table(total);
        let table = table.ok_or_else(|| unclear("it is in no table"))?;
        let place = |cell: usize, row: usize| (total.at.story, total.table.clone(), row, cell);
        let listed = formula::names(code).cells;
        // In a spreadsheet and in Word nothing is a 0, but WordCraft has no result then.
        let is_nothing = |name: &str| {
            let mut all = listed.iter().filter(|(held, ..)| *held == name).peekable();
            all.peek().is_some()
                && all.all(|(_, at, as_zero)| {
                    let text = Self::text_at(table, *at);
                    *as_zero
                        && text.is_some_and(|(cell, text)| {
                            text.trim().is_empty() && !self.own.contains(&place(cell, at.0))
                        })
                })
        };
        let code = formula::replaced(code, |name| {
            let run = self.run_of(table, total, name);
            run.or_else(|| is_nothing(name).then(|| "0".to_owned()))
        });
        let names = formula::names(&code);
        let out = self.evaluate(&self.doc, total, &code, &names);
        let read: Vec<&(Pos, Wrong)> = self.faults_in(total, table, &names);
        if !read.is_empty() {
            // It would be something else if one of them had a result, so there is none for it.
            let is_other = TRIALS.iter().any(|text| {
                let mut doc = self.doc.clone();
                for (at, _) in &read {
                    set(&mut doc, at, text);
                }
                self.evaluate(&doc, total, &code, &names) != out
            });
            if is_other {
                return Err(match &read[0].1 {
                    Wrong::Error(sign) => Wrong::Error(sign.clone()),
                    Wrong::Unclear(_) => unclear("it works with a total that is not worked out"),
                });
            }
        }
        out.map_err(|why| {
            let why = why.to_string();
            let is_strange = |(_, at, _): &(&str, (usize, usize), bool)| {
                let text = Self::text_at(table, *at);
                text.is_some_and(|(_, text)| {
                    text.contains(|c: char| c.is_ascii_digit())
                        && number_in(&text, self.style).is_none()
                })
            };
            let is_cell = why.contains("doesn't hold a number") && !why.starts_with("Bookmark");
            if is_cell && let Some((name, ..)) = names.cells.iter().find(|cell| is_strange(cell)) {
                return Wrong::Unclear(format!("the number in {name} cannot be read"));
            }
            let is_known = is_cell
                || ["division by zero", "the result is not a number"].contains(&why.as_str())
                || why.contains("has no numbers");
            if is_known {
                Wrong::Error(format!("!{why}"))
            } else {
                Wrong::Unclear(format!("its formula cannot be read: {why}"))
            }
        })
    }

    fn evaluate(
        &self,
        doc: &Document,
        total: &Total,
        code: &str,
        names: &formula::Names<'_>,
    ) -> Result<String, CmdError> {
        let table = doc.table(total.at.story, &total.table);
        let table = table.ok_or_else(|| CmdError::Failed("no table".into()))?;
        let lang = Some(language(self.style));
        // Only the document knows its bookmarks.
        let doc = (!names.bookmarks.is_empty()).then_some(doc);
        let text = evaluate_field_with(table, doc, lang, total.row, total.cell, code)?;
        Ok(total.written(&text, self.style))
    }

    /// The cells without a result that a formula reads, but for its own.
    fn faults_in(
        &self,
        total: &Total,
        table: &Table,
        names: &formula::Names<'_>,
    ) -> Vec<&(Pos, Wrong)> {
        if self.faults.is_empty() {
            return Vec::new();
        }
        let marked: Vec<Place> = if names.bookmarks.is_empty() {
            Vec::new()
        } else {
            let all = self.doc.bookmarks().into_iter();
            let wanted = all.filter(|(name, _)| {
                let mut wanted = names.bookmarks.iter();
                wanted.any(|held| held.eq_ignore_ascii_case(name))
            });
            let places = wanted.filter_map(|(_, at)| {
                let (table, row, cell) = at.path.cell()?;
                Some((at.story, table, row, cell))
            });
            places.collect()
        };
        let own = total.place();
        let mut out: Vec<(&Place, &(Pos, Wrong))> = self.faults.iter().collect();
        out.retain(|(place, _)| {
            let (story, path, row, cell) = place;
            let is_here = (*story, path) == (total.at.story, &total.table);
            let from = table.grid_col(*row, *cell);
            let held = table.rows.get(*row).and_then(|row| row.cells.get(*cell));
            let to = from + held.map_or(1, Cell::span);
            let is_in = |rows: [usize; 2], columns: [usize; 2]| {
                (rows[0]..=rows[1]).contains(row) && columns[0] < to && from <= columns[1]
            };
            let mut cells = names.cells.iter().map(|(_, at, _)| at);
            let mut ranges = names.ranges.iter();
            **place != own
                && (marked.contains(place)
                    || is_here
                        && (cells.any(|at| is_in([at.0; 2], [at.1; 2]))
                            || ranges.any(|[a, b]| is_in([a.0, b.0], [a.1, b.1]))))
        });
        out.sort_by_key(|(place, _)| (place.2, place.3));
        out.into_iter().map(|(_, fault)| fault).collect()
    }

    /// Has the total `ix` show this.
    fn take(&mut self, ix: usize, now: &Shows) {
        let (place, at) = (self.totals[ix].place(), self.totals[ix].at.clone());
        let (text, wrong) = match now {
            Shows::Result(text) => (text.clone(), None),
            Shows::Error(sign) => (String::new(), Some(Wrong::Error(sign.clone()))),
            Shows::Old(why) => {
                let before = &self.before[ix];
                let is_number = number_in(before, self.style).is_some();
                (
                    before.clone(),
                    (!is_number).then(|| Wrong::Unclear(why.clone())),
                )
            }
        };
        set(&mut self.doc, &at, &text);
        match wrong {
            Some(wrong) => self.faults.insert(place, (at, wrong)),
            None => self.faults.remove(&place),
        };
    }

    /// Works them all out. One can go by another, so that is done until nothing changes.
    fn run(&mut self) -> Vec<Shows> {
        let count = self.totals.len();
        let mut out = vec![Shows::Result(String::new()); count];
        let mut stuck = HashSet::new();
        loop {
            let mut moving = Vec::new();
            for _ in 0..=count {
                moving.clear();
                for ix in (0..count).filter(|ix| !stuck.contains(ix)) {
                    let before = &self.before[ix];
                    let has_old = !before.is_empty() && !before.starts_with(['!', '#']);
                    let now = match self.work_out(&self.totals[ix]) {
                        Ok(text) => Shows::Result(text),
                        Err(Wrong::Unclear(why)) if has_old => Shows::Old(why),
                        Err(Wrong::Unclear(why)) => Shows::Error(format!("!{why}")),
                        Err(Wrong::Error(sign)) => Shows::Error(sign),
                    };
                    if out[ix] != now {
                        self.take(ix, &now);
                        out[ix] = now;
                        moving.push(ix);
                    }
                }
                if moving.is_empty() {
                    return out;
                }
            }
            for ix in moving {
                let now = Shows::Error(CIRCLE.to_owned());
                self.take(ix, &now);
                out[ix] = now;
                stuck.insert(ix);
            }
        }
    }
}

/// What all totals of a document come to, to see whether they stay the same.
pub(crate) struct Sums {
    style: NumberStyle,
    /// The formula of each, the row that it is in, what it showed and what it shows now.
    all: Vec<(String, usize, String, Shows)>,
}

impl Sums {
    pub(crate) fn new(doc: &Document, style: NumberStyle) -> Self {
        let mut work = Work::new(doc, &style);
        let now = work.run();
        let Work { totals, before, .. } = work;
        let all = totals.into_iter().zip(before).zip(now);
        let all = all.map(|((total, before), now)| (total.instr, total.row + 1, before, now));
        Self {
            all: all.collect(),
            style,
        }
    }

    /// How many of them show what they come to.
    pub(crate) fn as_shown(&self) -> usize {
        let number = |text: &str| number_in(text, &self.style);
        let is_shown = |(.., before, now): &&(String, usize, String, Shows)| match now {
            Shows::Result(now) => {
                now == before || number(now).is_some() && number(now) == number(before)
            }
            _ => false,
        };
        self.all.iter().filter(is_shown).count()
    }

    /// What is wrong if one is another number in `next`, the same document with its numbers written
    /// in another way.
    pub(crate) fn other_than(&self, next: &Self) -> Option<String> {
        let digits = |text: &str| {
            text.chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
        };
        let is_same = |was: &str, now: &str| {
            let read = (number_in(was, &self.style), number_in(now, &next.style));
            match read {
                (Some(was), Some(now)) => was == now,
                // In words, or with others around it.
                (None, None) => digits(was) == digits(now),
                _ => false,
            }
        };
        let told = |total: &(String, usize, String, Shows)| match &total.3 {
            Shows::Result(text) | Shows::Error(text) => text.clone(),
            Shows::Old(_) => total.2.clone(),
        };
        let mut all = self.all.iter().zip(&next.all);
        let changed = all.find(|(was, now)| match (&was.3, &now.3) {
            // There was no number that could be lost.
            (Shows::Error(_), _) => false,
            (_, Shows::Error(_)) => true,
            (Shows::Result(_), Shows::Old(_)) => true,
            _ => !is_same(&told(was), &told(now)),
        });
        let (was, now) = changed?;
        Some(format!(
            "the report was not switched, as the total {} in row {} of a table ({}) would become \
             {}. A number that it works with is not written like the others",
            told(was),
            was.1,
            was.0.trim(),
            told(now),
        ))
    }
}

/// Whether totals follow in this document: one with cells, or that is a report by its name. In
/// others they are what their author left.
pub(crate) fn is_report(session: &Session) -> bool {
    let path = session.path.as_ref();
    session.doc.custom_prop(doc_cells::RECORD).is_some()
        || path.is_some_and(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("slidereport"))
        })
}

/// Shows what the totals in tables come to now. As with the cells, that is no change of the
/// document. Whether anything else showed before.
pub(crate) fn show(session: &mut Session) -> bool {
    show_all(session).0
}

/// As [`show`], with those that were left as they were.
pub(crate) fn show_all(session: &mut Session) -> (bool, Vec<Left>) {
    let none = (false, Vec::new());
    if !is_report(session) {
        return none;
    }
    let totals = totals(&session.doc);
    if totals.is_empty() {
        return none;
    }
    let Some(style) = style_of(&session.doc) else {
        return none;
    };
    let now = Work::new(&session.doc, &style).run();
    let (mut changed, mut left) = none;
    for (total, now) in totals.iter().zip(now) {
        let text = match now {
            Shows::Result(text) | Shows::Error(text) => text,
            Shows::Old(why) => {
                left.push(Left {
                    at: total.at.clone(),
                    formula: total.instr.clone(),
                    why,
                });
                continue;
            }
        };
        if shown(&session.doc, &total.at) != text {
            set(&mut session.doc, &total.at, &text);
            changed = true;
        }
    }
    if changed {
        let unsaved = session.dirty;
        session.touch();
        session.dirty = unsaved;
    }
    (changed, left)
}

/// Updates the fields with `WordCraft`'s own command, and then the totals: printing does both at
/// once.
pub(crate) fn update(session: &mut Session, params: &Value) -> CmdResult {
    static OWN: LazyLock<Option<commands::Run>> = LazyLock::new(|| commands::own(UPDATE));
    let own = OWN.ok_or_else(|| CmdError::Failed("this program cannot update fields".into()))?;
    let held = |session: &Session| {
        let all = totals(&session.doc).into_iter();
        let all = all.map(|total| {
            let text = shown(&session.doc, &total.at).to_owned();
            (total.at, total.instr, text)
        });
        all.collect::<Vec<_>>()
    };
    let before = held(session);
    let done = own(session, params)?;
    if is_report(session) {
        // It reads numbers by the language of the text. What one showed is not lost to that.
        let now = held(session);
        let is_same = now.len() == before.len();
        for ((at, instr, _), (_, was, text)) in now.iter().zip(&before).filter(|_| is_same) {
            if instr == was {
                set(&mut session.doc, at, text);
            }
        }
    }
    show(session);
    Ok(done)
}

/// Inserts a total with `WordCraft`'s own command. That refuses one that goes by a number which is
/// not written as in the language of the text.
pub(crate) fn insert(session: &mut Session, params: &Value) -> CmdResult {
    static OWN: LazyLock<Option<commands::Run>> = LazyLock::new(|| commands::own(INSERT));
    let own = OWN.ok_or_else(|| CmdError::Failed("this program cannot add totals".into()))?;
    let style = style_of(&session.doc);
    let typed = params["formula"].as_str().map(str::trim);
    let code = style.zip(typed).map(|(style, typed)| {
        let code = formula::read(typed, &style);
        code.map(|code| (code == typed, code))
    });
    if code == Some(None) && is_report(session) {
        return Err(CmdError::Failed(
            "a number in this formula can be read in two ways. Write ; between two values, and \
             leave out the signs between groups of digits"
                .into(),
        ));
    }
    let is_usual = code.is_none_or(|code| code.is_none_or(|(is_same, _)| is_same));
    let why = if is_usual || !is_report(session) {
        match own(session, params) {
            Ok(done) => {
                show(session);
                return Ok(done);
            }
            Err(why) => why,
        }
    } else {
        CmdError::Failed("this formula cannot be worked out".into())
    };
    let (Some(style), Some(typed)) = (style, typed) else {
        return Err(why);
    };
    let (formula, switch) = split_switch(typed);
    let mut instr = formula.to_uppercase();
    if let Some(switch) = switch {
        instr = format!("{instr} {switch}");
    }
    let Some(mut total) = Total::new(session.sel.focus.clone(), &instr) else {
        return Err(why);
    };
    total.code = formula::read(&instr, &style);
    let mut work = Work::new(&session.doc, &style);
    work.run();
    let text = work.work_out(&total).map_err(|wrong| match wrong {
        Wrong::Error(_) | Wrong::Unclear(_) if is_usual => why,
        Wrong::Error(why) | Wrong::Unclear(why) => {
            CmdError::Failed(why.trim_start_matches('!').to_owned())
        }
    })?;
    own(session, &json!({"formula": "=0"}))?;
    let end = &session.sel.focus;
    let at = Pos::new(
        end.story,
        end.path.clone(),
        end.off.saturating_sub(doc_cells::MARK),
    );
    if let Ok(para) = session.doc.para_mut(at.story, &at.path)
        && let Some(InlineObject::Field { instr: held, .. }) = para.object_at_mut(at.off)
    {
        held.clone_from(&instr);
    }
    set(&mut session.doc, &at, &text);
    show(session);
    Ok(json!({"result": text, "formula": instr}))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;
    use crate::testing::{Client, Window};
    use reports_cells::DateOrder;
    use wordcraft_engine::Selection;

    const fn style(decimal: char, group: char) -> NumberStyle {
        NumberStyle {
            decimal,
            group,
            order: DateOrder::DayMonthYear,
            date: '/',
        }
    }

    const GREEK: NumberStyle = style(',', '.');
    const ENGLISH: NumberStyle = style('.', ',');

    fn at(row: usize, cell: usize) -> Pos {
        let path = Path([0, row, cell, 0].map(|ix| ix.try_into().unwrap()).to_vec());
        Pos::new(StoryRef::Body, path, 0)
    }

    /// A report with a table. What begins with `=` is entered as a total.
    fn report(style: NumberStyle, rows: &[&[&str]]) -> Session {
        write_in(style);
        let mut session = Session::new(Document::new());
        commands::add_to(&mut session);
        session.path = Some("Letter.slidereport".into());
        let size = json!({"rows": rows.len(), "cols": rows[0].len()});
        session.run("insert.table", &size).unwrap();
        let all = || {
            let rows = rows.iter().enumerate();
            rows.flat_map(|(row, line)| line.iter().enumerate().map(move |(ix, t)| (row, ix, *t)))
        };
        let path = Path(vec![0]);
        let table = session.doc.table_mut(StoryRef::Body, &path).unwrap();
        for (row, ix, text) in all().filter(|(.., text)| !text.starts_with('=')) {
            table.rows[row].cells[ix] = Cell::with_text(text);
        }
        for (row, ix, text) in all().filter(|(.., text)| text.starts_with('=')) {
            session.set_selection(Selection::caret(at(row, ix)));
            session.run(INSERT, &json!({"formula": text})).unwrap();
        }
        session
    }

    fn text(session: &Session, row: usize, cell: usize) -> String {
        let table = session.doc.table(StoryRef::Body, &Path(vec![0])).unwrap();
        text_of(&table.rows[row].cells[cell])
    }

    fn write(session: &mut Session, row: usize, cell: usize, text: &str) {
        let table = session.doc.table_mut(StoryRef::Body, &Path(vec![0]));
        table.unwrap().rows[row].cells[cell] = Cell::with_text(text);
    }

    #[test]
    fn numbers_are_read_and_written_as_they_are_here() {
        let swiss = style('.', '’');
        let french = style(',', '\u{202f}');
        for (style, numbers, sum) in [
            (GREEK, ["1.234,50", "2,5"], "1.237"),
            (GREEK, ["1.234,50", "0,25"], "1.234,75"),
            (GREEK, ["2.400", "€ 1.000"], "3.400"),
            (GREEK, ["(1.500,10)", "-20"], "-1.520,10"),
            (GREEK, ["1234567,5", "0"], "1234567,50"),
            (GREEK, ["600", "700"], "1.300"),
            (ENGLISH, ["1,234.50", "2.5"], "1,237"),
            (ENGLISH, ["2,400", "0.25"], "2,400.25"),
            (swiss, ["1’234.50", "2"], "1’236.50"),
            (french, ["1\u{202f}234,50", "2"], "1\u{202f}236,50"),
        ] {
            let session = report(style, &[&[numbers[0]], &[numbers[1]], &["=SUM(ABOVE)"]]);
            assert_eq!(text(&session, 2, 0), sum, "{numbers:?}");
        }
    }

    #[test]
    fn a_picture_has_the_signs_of_here() {
        let picture = "=SUM(ABOVE) \\# \"#,##0.00\"";
        let session = report(GREEK, &[&["1.234,5"], &["1"], &[picture]]);
        assert_eq!(text(&session, 2, 0), "1.235,50");
        let session = report(GREEK, &[&["12"], &["3"], &["=SUM(ABOVE) \\* CardText"]]);
        assert_eq!(text(&session, 2, 0), "fifteen");
    }

    /// `WordCraft` refuses the first, as that is no number in English.
    #[test]
    fn a_total_can_name_a_cell_that_is_written_as_here() {
        let mut session = report(GREEK, &[&["1.234,50", "3"], &["=a1*b1", "=A2+1"]]);
        assert_eq!(text(&session, 1, 0), "3.703,50");
        assert_eq!(text(&session, 1, 1), "3.704,50");
        session.run("edit.undo", &json!({})).unwrap();
        assert_eq!(text(&session, 1, 1), "", "it is one step");

        // What is wrong everywhere still is.
        session.set_selection(Selection::caret(at(1, 1)));
        for bad in ["=A1*", "=NONE(A1)", "=C9+1"] {
            assert!(session.run(INSERT, &json!({"formula": bad})).is_err());
            assert_eq!(text(&session, 1, 1), "", "{bad}");
        }
    }

    #[test]
    fn totals_follow_each_other_in_any_order() {
        // The first goes by the last, and that by the one in between.
        let rows: [&[&str]; 4] = [
            &["1", "=SUM(A1:A1)"],
            &["2", ""],
            &["3", "=SUM(A1:A3)"],
            &["4", "=B3*2"],
        ];
        let mut session = report(GREEK, &rows);
        session.set_selection(Selection::caret(at(1, 1)));
        session.run(INSERT, &json!({"formula": "=B4+1"})).unwrap();
        assert_eq!(text(&session, 1, 1), "13");
        write(&mut session, 0, 0, "1.001");
        session.dirty = false;
        let depth = session.undo_depth();
        assert!(show(&mut session));
        let now = [0, 1, 2, 3].map(|row| text(&session, row, 1));
        assert_eq!(now, ["1.001", "2.013", "1.006", "2.012"]);
        assert!(!session.dirty && session.undo_depth() == depth);
        let rev = session.rev();
        assert!(!show(&mut session), "nothing is new");
        assert_eq!(session.rev(), rev);
    }

    #[test]
    fn a_total_that_needs_itself_does_not_grow() {
        let mut session = report(GREEK, &[&["1"], &["2"], &["=SUM(A1:A3)"]]);
        assert_eq!(text(&session, 2, 0), CIRCLE);
        assert!(!show(&mut session));
    }

    #[test]
    fn an_update_of_all_fields_leaves_them_right() {
        let mut session = report(GREEK, &[&["1.234,50"], &["2,5"], &["=SUM(ABOVE)"]]);
        session.run(UPDATE, &json!({"all": true})).unwrap();
        assert_eq!(text(&session, 2, 0), "1.237");
    }

    #[test]
    fn totals_of_other_documents_and_locked_ones_stay() {
        let mut session = report(GREEK, &[&["1"], &["2"], &["=SUM(ABOVE)"]]);
        session.path = Some("Letter.docx".into());
        write(&mut session, 0, 0, "5");
        assert!(!show(&mut session));
        session.path = Some("Letter.slidereport".into());
        let para = session
            .doc
            .para_mut(StoryRef::Body, &at(2, 0).path)
            .unwrap();
        let Some(InlineObject::Field { locked, .. }) = para.object_at_mut(0) else {
            panic!("there is no total");
        };
        *locked = true;
        assert!(!show(&mut session));
        assert_eq!(text(&session, 2, 0), "3");
    }

    #[test]
    fn a_total_follows_the_cells_of_the_project() {
        let client = Client::new();
        client.write("B1", "1234.5");
        client.write("B2", "100");
        client.write("B3", "50");
        let mut window = Window::new();
        window.save_as(&client.report());
        window.run("insert.table", json!({"rows": 4, "cols": 1}));
        for (row, value) in [(0, "1234,5"), (1, "100"), (2, "50")] {
            let caret = Selection::caret(at(row, 0));
            window.app.word.session.set_selection(caret);
            window.link(value);
        }
        let caret = Selection::caret(at(3, 0));
        window.app.word.session.set_selection(caret);
        window.run(INSERT, json!({"formula": "=SUM(ABOVE)"}));
        window.settle();
        let total = |window: &Window| text(&window.app.word.session, 3, 0).trim().to_owned();
        assert_eq!(total(&window), "1384,50", "as the numbers above it");

        for (place, written, sum) in [
            ("B1", "2000", "2150"),
            // In Word a sum from below would end there and give 50.
            ("B2", "", "2050"),
            // There is no sum without it.
            ("B2", "=1/0", "#DIV/0!"),
            ("B2", "1", "2051"),
        ] {
            client.write(place, written);
            window.wait(sum, |window| total(window) == sum);
        }

        // An undo brings back the document of then, with its total.
        window.write(" ");
        client.write("B1", "3000");
        window.wait("the sum", |window| total(window) == "3051");
        window.ask("edit.undo");
        window.step(Vec::new());
        assert_eq!(total(&window), "3051");
    }

    /// Its window suggests the sum, and takes it.
    #[test]
    fn the_window_for_a_total_reads_numbers_as_written_here() {
        let client = Client::new();
        let mut window = Window::new();
        window.save_as(&client.report());
        window.run("insert.table", json!({"rows": 2, "cols": 1}));
        write(&mut window.app.word.session, 0, 0, "1.234,50");
        let caret = Selection::caret(at(1, 0));
        window.app.word.session.set_selection(caret);
        window.ask(INSERT);
        window.click("OK");
        assert_eq!(text(&window.app.word.session, 1, 0), "1.234,50");
    }
}

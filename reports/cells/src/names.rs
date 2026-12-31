// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Formulas as people read and type them.
//!
//! - The cells of the report are R1, R2 and so on, as they stand in the text.
//! - A cell of a checklist has the code of its step before it: `LOA!B1`. If more than one step has
//!   that code, it is called what Slide calls it in another checklist.
//! - One that is gone keeps its name, marked as gone, so that it is not taken for the one that may
//!   stand there now.

use std::collections::BTreeSet;
use std::ops::Range;

use arke_project::{
    ANSWER, BadFormula, Book, CellId, Figure, NumberStyle, Shape, Step, TableCell, column_name,
    in_latin, is_formula, outline,
};

use crate::links::{COLUMN, Piece, link_to, only, own_id, pieces};
use crate::places::{area, listed, look_up, place_of_link, words_of};
use crate::record::{Kind, Place, Report, Value, own_name};
use crate::source::{Gone, Snapshot};
use crate::tables::{list, step, table};
use crate::work_out::{HOST, Shown, with_tags};

/// The columns of the table that stands for the report: its cells are in the one called R.
const COLUMNS: usize = 18;

/// The functions that go by where a cell stands, or by the formula in it. Cells of a report stand
/// nowhere, and it has only values of checklists and none of what is around them: these would come
/// to 0 or something else that is wrong.
const BY_PLACE: [&str; 9] = [
    "CELL",
    "COLUMN",
    "FORMULATEXT",
    "INDIRECT",
    "ISFORMULA",
    "OFFSET",
    "ROW",
    "SHEET",
    "SHEETS",
];

/// Why something cannot be entered as it was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BadEntry {
    /// The formula cannot be read, as in Slide.
    Formula(BadFormula),
    /// A name such as `A1` without a step before it. Cells of the report are not called that.
    Bare(String),
    /// The report has no such cell: `R9`.
    NoCell(String),
    /// A step or cell that is gone has nothing but what the report took from it.
    Lost(String),
    /// A function that goes by where a cell stands, which has no sense in a report: `ROW`.
    ByPlace(String),
}

/// Something that a formula names, as it is typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// Where it is in the text, in bytes.
    pub at: Range<usize>,
    /// What it is.
    pub names: Named,
}

/// What a part of a formula stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    /// Cells of a checklist, or an answer, as formulas keep them.
    Checklist(String),
    /// Cells of the report, by their ids.
    Report(Vec<String>),
    /// A tag, and the function it is for.
    Tag(u64, String),
}

/// A step that stands for one of which the report only knows what it took from it.
struct Kept {
    /// The id it has here, and in the project.
    id: String,
    step: String,
    called: String,
    has_answer: bool,
    /// What the report took from it.
    places: Vec<Place>,
}

/// Reads and writes the formulas of a report.
pub struct Names {
    report: Report,
    style: NumberStyle,
    book: Book,
    /// The ids of the cells, as they are numbered.
    rows: Vec<String>,
    /// How many of them are in the text.
    in_text: usize,
    kept: Vec<Kept>,
}

impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(&self.rows).finish()
    }
}

impl Names {
    /// For the formulas of `report`. Without a `source` only those cells of checklists have names
    /// that are in it already.
    pub fn new(report: &Report, source: Option<&Snapshot>, style: &NumberStyle) -> Self {
        let kept = kept(report, source);
        let rows: Vec<String> = report.numbered().into_iter().map(str::to_owned).collect();
        let columns: Vec<String> = (1..COLUMNS)
            .map(|ix| format!("no{ix}"))
            .chain([COLUMN.to_owned()])
            .collect();
        let empty = |id: &String| (id.clone(), Vec::new());
        let host = table(HOST, &columns, rows.iter().map(empty).collect());
        let own = [
            list(HOST, vec![host]),
            list("kept", kept.iter().map(Kept::as_step).collect()),
        ];
        let lists = source.into_iter().flat_map(Snapshot::lists);
        let tags = source.map_or(&*report.tags, Snapshot::tags);
        let book = with_tags(Book::of_lists(lists.chain(&own)), tags);
        let in_text = report.order.as_ref().map_or(rows.len(), |order| {
            order.iter().filter(|id| rows.contains(id)).count()
        });
        Self {
            report: report.clone(),
            style: *style,
            book,
            in_text,
            rows,
            kept,
        }
    }

    /// A formula as it is typed.
    pub fn typed(&self, formula: &str) -> String {
        written(formula, &self.style, |piece| match piece {
            Piece::Direct(link) => self.direct(link),
            Piece::Tag(tag) => self.by_book(&format!("#{tag}")),
            piece => own(&self.report, piece, &self.style),
        })
    }

    /// What a cell shows, as it is typed: a cell of a checklist is a formula with nothing else.
    pub fn typed_kind(&self, kind: &Kind) -> String {
        match kind {
            Kind::Link { step, cell, .. } => {
                self.typed(&format!("=⟦{}⟧", link_to(step, cell.as_ref())))
            }
            Kind::Formula { formula } => self.typed(formula),
        }
    }

    fn by_book(&self, link: &str) -> String {
        let own = CellId::new("", COLUMN);
        let typed = self
            .book
            .typed(HOST, &own, &format!("=⟦{link}⟧"), &self.style);
        typed.trim_start_matches('=').to_owned()
    }

    fn direct(&self, link: &str) -> String {
        let kept = self.kept.iter().find_map(|kept| {
            let place = kept.places.iter().find(|place| place.link == link)?;
            Some(format!("{}!{}", quoted(&kept.called), place.at))
        });
        kept.unwrap_or_else(|| {
            let mut typed = self.by_book(link);
            // The name of the step can have a `$` of its own.
            if let Some((step, at)) = typed.rsplit_once('!') {
                typed = format!("{step}!{}", at.replace('$', ""));
            }
            // Slide always puts its code between quotation marks, needed or not.
            let bare = typed.strip_prefix('\'').and_then(|rest| {
                let (code, at) = rest.rsplit_once("'!")?;
                is_plain(code).then(|| format!("{code}!{at}"))
            });
            bare.unwrap_or(typed)
        })
    }

    /// A formula that was typed, as it is kept.
    ///
    /// # Errors
    ///
    /// Says what cannot be read.
    pub fn read(&self, typed: &str) -> Result<String, BadEntry> {
        self.check(typed)?;
        let own = CellId::new("", COLUMN);
        let read = self.book.read(HOST, &own, typed, &self.style);
        let read = read.map_err(BadEntry::Formula)?;
        let mut out = String::new();
        for piece in pieces(&read) {
            let link = match piece {
                Piece::Text(text) => {
                    out.push_str(text);
                    continue;
                }
                Piece::Tag(tag) => format!("#{tag}"),
                Piece::One(id) => end(own_id(id).unwrap_or(id)),
                Piece::Range(from, to) => self.range(from, to),
                Piece::Direct(link) => self.original(&link.replace('$', ""))?,
                Piece::List(_) | Piece::Unknown => {
                    return Err(BadEntry::Formula(BadFormula::Unreadable));
                }
            };
            out.push('⟦');
            out.push_str(&link);
            out.push('⟧');
        }
        Ok(out)
    }

    /// Finds names that mean nothing here, or not what they seem to.
    fn check(&self, typed: &str) -> Result<(), BadEntry> {
        for token in outline(typed, &self.style) {
            let word = &typed[token.at.clone()];
            let is_function = typed[token.at.end..].trim_start().starts_with('(');
            let called = word.to_uppercase();
            if is_function && BY_PLACE.contains(&called.as_str()) {
                return Err(BadEntry::ByPlace(called));
            }
            let is_other = word.starts_with(['"', '\'']) || word.contains('!');
            if is_function || is_other || arke_project::is_before_tag(&typed[..token.at.start]) {
                continue;
            }
            for name in word.split(':') {
                let Some((column, row)) = like_cell(name) else {
                    continue;
                };
                if column + 1 != COLUMNS {
                    return Err(BadEntry::Bare(name.to_uppercase()));
                }
                if row >= self.in_text {
                    return Err(BadEntry::NoCell(own_name(row)));
                }
            }
        }
        Ok(())
    }

    /// All cells from one to another in the text. If they are not so in the record, by name: that
    /// keeps its order.
    fn range(&self, from: &str, to: &str) -> String {
        let at = |id: &str| self.rows.iter().position(|row| row == id);
        let (Some(a), Some(b)) = (at(from), at(to)) else {
            return format!("{}:{}", end(from), end(to));
        };
        let rows = &self.rows[a.min(b)..=a.max(b)];
        let kept = format!("{}:{}", end(from), end(to));
        if self.report.used(&format!("⟦{kept}⟧")) == *rows {
            return kept;
        }
        let ends: Vec<String> = rows.iter().map(|id| end(id)).collect();
        ends.join(";")
    }

    /// The link in the project, for one that may be to a step that only stands for one.
    fn original(&self, link: &str) -> Result<String, BadEntry> {
        let (id, cells) = link.split_once('!').unwrap_or_default();
        let Some(kept) = self.kept.iter().find(|kept| kept.id == id) else {
            return Ok(link.to_owned());
        };
        let at = if kept.has_answer {
            ANSWER.to_owned()
        } else {
            let names = cells.split(':').filter_map(|end| end.split_once('.'));
            let names: Vec<String> = names
                .map(|(row, column)| format!("{column}{row}"))
                .collect();
            names.join(":")
        };
        let place = kept.places.iter().find(|place| place.at == at);
        let lost = || BadEntry::Lost(format!("{}!{at}", quoted(&kept.called)));
        place.map(|place| place.link.clone()).ok_or_else(lost)
    }

    /// What a cell with this formula is: one that names a single cell of a checklist, and does
    /// nothing with it, is linked to it.
    pub fn kind(&self, formula: String, source: Option<&Snapshot>) -> Kind {
        let link = only(&formula).and_then(|link| {
            let (step, cell) = link.split_once('!')?;
            let list = source
                .and_then(|source| Some(source.step(step)?.0.id.clone()))
                .or_else(|| {
                    let mut kept = self.kept.iter().flat_map(|kept| &kept.places);
                    Some(kept.find(|place| place.link == link)?.list.clone())
                })?;
            let cell = (link != link_to(step, None))
                .then(|| cell.split_once('.'))
                .flatten();
            Some(Kind::Link {
                list,
                step: step.to_owned(),
                cell: cell.map(|(row, column)| CellId::new(row, column)),
            })
        });
        link.unwrap_or(Kind::Formula { formula })
    }

    /// What the parts of a formula stand for, also of one that is not finished. What means nothing
    /// is left out.
    pub fn parts(&self, typed: &str) -> Vec<Part> {
        let tokens = outline(typed, &self.style).into_iter();
        let parts = tokens.filter_map(|token| {
            let names = self.named(typed, &token.at)?;
            Some(Part {
                at: token.at,
                names,
            })
        });
        parts.collect()
    }

    /// What was typed while the names were still `old` ones, so that it means the same with these.
    /// What the names mean may have changed: in `LOA!B1` another cell can stand now.
    pub fn renamed(&self, typed: &str, old: &Self) -> String {
        let mut out = typed.to_owned();
        // From the back, so that the places of the others stay right.
        for part in old.parts(typed).into_iter().rev() {
            let link = match &part.names {
                Named::Checklist(link) => link.clone(),
                Named::Tag(tag, _) => format!("#{tag}"),
                Named::Report(_) => continue,
            };
            let formula = format!("=⟦{link}⟧");
            let (was, now) = (old.typed(&formula), self.typed(&formula));
            let name = now.trim_start_matches('=');
            // A tag that is gone has no name any more. The one that it had says best what is wrong.
            let is_gone = matches!(part.names, Named::Tag(..)) && !name.starts_with('"');
            if was != now && !is_gone {
                out.replace_range(part.at, name);
            }
        }
        out
    }

    fn named(&self, typed: &str, at: &Range<usize>) -> Option<Named> {
        let (before, word) = (&typed[..at.start], &typed[at.clone()]);
        if arke_project::is_before_tag(before) {
            let name = word.strip_prefix('"').unwrap_or(word);
            let name = name.strip_suffix('"').unwrap_or(name).replace("\"\"", "\"");
            let function = before.trim_end().trim_end_matches('(').trim_end();
            let from = function.rfind(|c: char| !c.is_ascii_alphanumeric());
            let function = function[from.map_or(0, |at| at + 1)..].to_uppercase();
            return Some(Named::Tag(self.book.tag_id(&name)?, function));
        }
        if word.starts_with('"') || typed[at.end..].trim_start().starts_with('(') {
            return None;
        }
        if !word.contains('!') && !word.split(':').all(|name| like_cell(name).is_some()) {
            return None;
        }
        // A function that takes any cells, one or more.
        let read = self.read(&format!("=COUNTA({word})")).ok()?;
        pieces(&read).into_iter().find_map(|piece| match piece {
            Piece::Direct(link) => Some(Named::Checklist(link.to_owned())),
            Piece::One(_) | Piece::Range(..) | Piece::List(_) => {
                let used = self.report.used(&read).into_iter();
                Some(Named::Report(used.map(str::to_owned).collect()))
            }
            Piece::Text(_) | Piece::Tag(_) | Piece::Unknown => None,
        })
    }

    /// What a part of a formula has now, in words. `shown` is what the cells of the report show.
    pub fn worth(&self, names: &Named, source: Option<&Snapshot>, shown: &[Shown]) -> String {
        match names {
            Named::Checklist(link) => {
                let last = self.report.place(link);
                let of_kept = || {
                    let mut kept = self.kept.iter().flat_map(|kept| &kept.places);
                    kept.find(|place| place.link == *link)
                };
                let read = source.and_then(|source| source.place(link, None).ok());
                let place = read.as_ref().or(last).or_else(of_kept);
                place.map_or_else(String::new, |place| {
                    words_of(place.rows.iter().flatten(), &self.style)
                })
            }
            Named::Report(ids) => {
                let of = |id: &String| shown.iter().find(|cell| cell.id == *id);
                listed(ids.iter().filter_map(of).map(|cell| cell.text.clone()))
            }
            Named::Tag(id, function) => {
                let tags = source.map_or(&*self.report.tags, Snapshot::tags);
                let Some(tag) = tags.iter().find(|tag| tag.id == *id) else {
                    return String::new();
                };
                let value = match function.as_str() {
                    "SUMTAG" => &tag.sum,
                    "COUNTTAG" => &tag.count,
                    _ => &tag.value,
                };
                words_of(std::iter::once(value), &self.style)
            }
        }
    }

    /// The limit of a color that was typed for the cell `id`, as it is kept: a number, a date, a
    /// text or a formula. A cell of the report needs no `=` in front. A text that looks like one
    /// needs a `'`.
    ///
    /// # Errors
    ///
    /// Says what cannot be read of a formula.
    pub fn read_limit(&self, id: &str, typed: &str) -> Result<String, BadEntry> {
        let typed = typed.trim();
        if is_like_own(typed) {
            return self.read(&format!("={typed}"));
        }
        if typed.starts_with('=') {
            return self.read(typed);
        }
        // As in a table, 5 is 5% for a cell in hundredths.
        let shape = self.is_percent(id).then_some(Shape::Percent(0));
        Ok(self.style.stored(typed, shape))
    }

    /// Whether the cell `id` is shown in hundredths.
    fn is_percent(&self, id: &str) -> bool {
        self.report.cell(id).is_some_and(|cell| {
            let own = match cell.last.value {
                Value::Number(_, shape) => Some(shape),
                _ => None,
            };
            matches!(cell.shape.or(own), Some(Shape::Percent(_)))
        })
    }

    /// The limit of a color of the cell `id` as it is typed.
    pub fn typed_limit(&self, id: &str, limit: &str) -> String {
        if is_formula(limit) {
            return self.typed(limit);
        }
        // A limit of 0.1 is 10% there: typed as 0.1 it would be read as 0.1%.
        if self.is_percent(id)
            && let Figure::Number(number, Shape::General) = Figure::read(limit)
        {
            let hundredths = self.style.number(number * 100., Shape::General);
            return format!("{hundredths}%");
        }
        let typed = self.style.typed(limit);
        if is_like_own(&typed) {
            format!("'{typed}")
        } else {
            typed
        }
    }
}

impl Kept {
    fn as_step(&self) -> Step {
        let mut out = if self.has_answer {
            step(&self.id)
        } else {
            let ends = self.places.iter().filter_map(|place| area(&place.at));
            let ends: Vec<(usize, usize)> = ends.flatten().collect();
            let columns = ends.iter().map(|(column, _)| *column).max().unwrap_or(0);
            let rows = ends.iter().map(|(_, row)| *row).max().unwrap_or(0);
            let columns: Vec<String> = (0..=columns).map(column_name).collect();
            let rows = (1..=rows + 1).map(|row| (row.to_string(), Vec::<TableCell>::new()));
            table(&self.id, &columns, rows.collect())
        };
        out.code.clone_from(&self.called);
        out
    }
}

/// What the report names in checklists but cannot find, by step.
fn kept(report: &Report, source: Option<&Snapshot>) -> Vec<Kept> {
    let found = look_up(report, source.ok_or(Gone::Project)).into_iter();
    let found = found.filter_map(|found| Some((found.place, found.gone?)));
    let linked = report.cells.iter().filter_map(|cell| {
        let gone = match source {
            Some(source) => source.value(&cell.kind)?.err()?,
            None => Gone::Project,
        };
        Some((place_of_link(cell)?, gone))
    });
    let mut out: Vec<Kept> = Vec::new();
    let mut taken = BTreeSet::new();
    for (place, gone) in found.chain(linked) {
        let step = place.link.split('!').next().unwrap_or_default().to_owned();
        let has_answer = place.at == ANSWER;
        if !has_answer && area(&place.at).is_none() {
            continue;
        }
        let mut held = out.iter().flat_map(|kept| &kept.places);
        if held.any(|held| held.link == place.link) {
            continue;
        }
        // After a row was deleted, the one below it can have had the same name later.
        let same = |kept: &&mut Kept| {
            kept.step == step
                && kept.has_answer == has_answer
                && kept.places.iter().all(|held| held.at != place.at)
        };
        if let Some(kept) = out.iter_mut().find(same) {
            kept.places.push(place);
            continue;
        }
        let why = match (source, gone) {
            // Nothing else is called that then.
            (None, _) => "",
            (_, Gone::Project | Gone::Remote | Gone::Unreadable) => "not read",
            _ => "gone",
        };
        let mut number = 1;
        let called = loop {
            let mark = match (why, number) {
                ("", 1) => String::new(),
                ("", _) => format!(" ({number})"),
                (_, 1) => format!(" ({why})"),
                _ => format!(" ({why} {number})"),
            };
            let called = format!("{}{mark}", place.called);
            if taken.insert(called.to_lowercase()) {
                break called;
            }
            number += 1;
        };
        out.push(Kept {
            id: format!("kept-{}", out.len()),
            step,
            called,
            has_answer,
            places: vec![place],
        });
    }
    out
}

/// How formulas keep a cell of the report.
fn end(id: &str) -> String {
    format!("{id}.{COLUMN}")
}

/// A formula as it is typed, with the names that `name` has for what is in it.
fn written(formula: &str, style: &NumberStyle, name: impl Fn(&Piece<'_>) -> String) -> String {
    // It only knows how signs and numbers are typed here.
    let (book, nowhere) = (Book::default(), CellId::new("", ""));
    let pieces = pieces(formula).into_iter();
    let words = pieces.map(|piece| match piece {
        Piece::Text(text) => book.typed("", &nowhere, text, style),
        piece => name(&piece),
    });
    words.collect()
}

/// What cells of the report are called.
fn own(report: &Report, piece: &Piece<'_>, style: &NumberStyle) -> String {
    let gone = || "#REF!".to_owned();
    let numbered = report.numbered();
    let place = |id: &str| numbered.iter().position(|held| *held == id);
    let many = |ids: Vec<&str>| {
        let places: Vec<usize> = ids.into_iter().filter_map(place).collect();
        let mut sorted = places.clone();
        sorted.sort_unstable();
        let (Some(first), Some(last)) = (sorted.first(), sorted.last()) else {
            return gone();
        };
        if sorted.windows(2).all(|two| two[1] == two[0] + 1) {
            return format!("{}:{}", own_name(*first), own_name(*last));
        }
        let names: Vec<String> = places.into_iter().map(own_name).collect();
        names.join(if style.decimal == ',' { ";" } else { "," })
    };
    match piece {
        Piece::One(id) => own_id(id).and_then(place).map_or_else(gone, own_name),
        Piece::List(ids) => many(ids.clone()),
        Piece::Range(from, to) if place(from).is_some() && place(to).is_some() => {
            many(report.used(&format!("⟦{}:{}⟧", end(from), end(to))))
        }
        _ => gone(),
    }
}

/// A formula as people read it, by what the report has of the project.
pub(crate) fn told(report: &Report, formula: &str, style: &NumberStyle) -> String {
    written(formula, style, |piece| match piece {
        Piece::Direct(link) => report
            .place(link)
            .map_or_else(|| "#REF!".to_owned(), name_of),
        Piece::Tag(id) => {
            let tag = report.tags.iter().find(|tag| tag.id == *id);
            tag.map_or_else(
                || "#REF!".to_owned(),
                |tag| format!("\"{}\"", tag.name.trim().replace('"', "\"\"")),
            )
        }
        piece => own(report, piece, style),
    })
}

/// What formulas call cells of a checklist, such as `LOA!B1`.
pub(crate) fn name_of(place: &Place) -> String {
    if place.at.is_empty() {
        return "#REF!".to_owned();
    }
    format!("{}!{}", quoted(&place.called), place.at)
}

/// Whether the name of a step needs no quotation marks before a cell.
fn is_plain(name: &str) -> bool {
    name.starts_with(char::is_alphabetic)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
}

fn quoted(name: &str) -> String {
    if is_plain(name) {
        name.to_owned()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// The column and the row of `B3` or `$B$3`. A Greek alpha looks like an A, so it counts as one.
fn like_cell(typed: &str) -> Option<(usize, usize)> {
    crate::places::corner(&in_latin(&typed.replace('$', "")))
}

/// Whether `typed` is the name of a cell of the report. A is what they were called once: who types
/// that hears of it.
fn is_like_own(typed: &str) -> bool {
    like_cell(typed).is_some_and(|(column, _)| column == 0 || column + 1 == COLUMNS)
}

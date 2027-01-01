// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What the cells of a report show.
//!
//! The formulas are those of Slide's tables, which only stand in tables. So the cells of the report
//! become the rows of one: what is linked is put in as it was read, and what is worked out beside it.

use arke_project::{
    Book, CellId, Figure, Hidden, NumberStyle, Setup, Shape, Step, TableCell, TagFigures,
    is_formula,
};

use crate::links::{COLUMN, Piece, is_range, link_to, pieces, relinked, tags};
use crate::names::{name_of, told};
use crate::places::{Found, Standing, look_up, place_of_link};
use crate::record::{Cell, ColorRule, Held, Kind, Report, Tag, Value, truth};
use crate::source::{Gone, Snapshot};
use crate::tables::{list, literal, table};

/// The id of the table that stands for the report.
pub(crate) const HOST: &str = "report";

/// What a cell shows, and why if that may be old.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The cell's id.
    pub id: String,
    /// The text in the report.
    pub text: String,
    /// What it comes to, to keep for later.
    pub held: Held,
    /// What it is made of now: where the link goes, or the formula as it is typed.
    pub label: String,
    /// Why this is the last value that was known. For a formula: that of a cell it works with.
    pub gone: Option<Gone>,
    /// The cells of checklists that it names itself and that are gone for good, and what stands
    /// there now.
    pub lost: Vec<Lost>,
    /// The cell that `gone` is about: this one, or one that its formula works with.
    pub gone_at: Option<String>,
    /// A rule of the project hides it.
    pub hidden: bool,
    /// It must be filled in, and is not. What is hidden need not be.
    pub missing: bool,
    /// The color of its text, if a condition for one holds.
    pub color: Option<[u8; 3]>,
}

/// A cell of a checklist, or a few together, that is not there any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lost {
    /// The cells as formulas keep them: see [`link_to`].
    pub link: String,
    /// What they were called, such as `LOA!B1`.
    pub name: String,
    /// Whether the checklist, the step or the cell is gone.
    pub why: Gone,
    /// What stands there now.
    pub now: Option<Standing>,
}

/// Works out all cells of `report`. Without a `source` links keep their last values, for the reason
/// that is given in its place.
pub fn work_out(
    report: &Report,
    source: Result<&Snapshot, Gone>,
    style: &NumberStyle,
) -> Vec<Shown> {
    work_out_at(report, source, style, false)
}

/// As [`work_out`], for the cell `id` alone. What it is made of is only told for that one, which is
/// quicker while somebody types in it.
pub fn work_out_one(
    report: &Report,
    source: Result<&Snapshot, Gone>,
    style: &NumberStyle,
    id: &str,
) -> Option<Shown> {
    let shown = work_out_those(report, source, style, false, Some(id));
    shown.into_iter().find(|shown| shown.id == id)
}

/// As [`work_out`]. If the report `is_elsewhere`, in another project than `source`, all that comes
/// from there says so.
pub(crate) fn work_out_at(
    report: &Report,
    source: Result<&Snapshot, Gone>,
    style: &NumberStyle,
    is_elsewhere: bool,
) -> Vec<Shown> {
    work_out_those(report, source, style, is_elsewhere, None)
}

/// Works out all cells. If it is `only` for one, that one is right and the others lack something.
fn work_out_those(
    report: &Report,
    source: Result<&Snapshot, Gone>,
    style: &NumberStyle,
    is_elsewhere: bool,
    only: Option<&str>,
) -> Vec<Shown> {
    let is_wanted = |id: &str| only.is_none_or(|only| only == id);
    let found = look_up(report, source);
    let mut now = report.clone();
    now.places = found.iter().map(|found| found.place.clone()).collect();
    if let Ok(source) = source {
        now.tags = source.tags_after(&report.tags);
    }
    let mut out = Vec::new();
    for cell in &mut now.cells {
        let read = match source {
            Ok(source) => source.value(&cell.kind),
            Err(why) => matches!(cell.kind, Kind::Link { .. }).then_some(Err(why)),
        };
        let (mut gone, mut hidden) = (None, false);
        match read {
            Some(Ok(read)) => (cell.last, hidden) = (read.held, read.hidden),
            Some(Err(why)) => gone = Some(why),
            None => {}
        }
        let gone = gone.or_else(|| out_of_date(cell, &found, source));
        let gone = if is_elsewhere && cell.is_of_project() {
            Some(Gone::Elsewhere)
        } else {
            gone
        };
        let told = source.ok().filter(|_| is_wanted(&cell.id));
        let label = told.and_then(|source| source.label(&cell.kind));
        let lost = told.map_or_else(Vec::new, |source| lost(cell, &found, source, style));
        out.push(Shown {
            id: cell.id.clone(),
            text: String::new(),
            held: cell.last.clone(),
            label: label.unwrap_or_else(|| cell.label.clone()),
            lost,
            gone_at: gone.map(|_| cell.id.clone()),
            gone,
            hidden,
            missing: false,
            color: None,
        });
    }
    let book = with_tags(
        Book::of_lists([&list(HOST, steps(&now, &found))]),
        &now.tags,
    );
    let results = book.work_out(&[HOST], &Hidden::default());
    let both = now.cells.iter().zip(&mut out);
    for (cell, shown) in both.filter(|(cell, _)| is_wanted(&cell.id)) {
        if let Kind::Formula { formula } = &cell.kind {
            shown.label = told(&now, formula, style);
            let figure = results.figure(HOST, &place(&cell.id));
            shown.held = Held {
                value: figure.map_or_else(Value::default, Into::into),
                words: None,
            };
        }
        shown.text = text(&shown.held, cell.shape, style);
        let is_filled =
            !shown.held.value.is_blank() && !matches!(shown.held.value, Value::Fault(_));
        shown.missing = cell.required && !shown.hidden && !is_filled;
        let holds = |(number, rule): &(usize, &ColorRule)| {
            // Only formulas have results.
            let limit = if is_formula(&rule.limit) {
                let limit = results.figure(HOST, &place(&limit_id(&cell.id, *number)));
                limit.map_or_else(Value::default, Into::into)
            } else {
                (&Figure::read(&rule.limit)).into()
            };
            rule.when.holds(&shown.held.value, &limit)
        };
        let rule = cell.colors.iter().enumerate().find(holds);
        shown.color = rule.map(|(_, rule)| rule.color);
    }
    let old: Vec<_> = now
        .cells
        .iter()
        .map(|cell| {
            let is_wanted = is_wanted(&cell.id);
            is_wanted.then(|| reason(&now, &out, &cell.id)).flatten()
        })
        .collect();
    for (shown, old) in out.iter_mut().zip(old) {
        (shown.gone, shown.gone_at) = old.unzip();
    }
    out
}

/// Why what the formulas of a cell take from the project themselves may be old.
fn out_of_date(cell: &Cell, found: &[Found], source: Result<&Snapshot, Gone>) -> Option<Gone> {
    let mut links = cell.direct();
    let direct = links.find_map(|link| found.iter().find(|held| held.place.link == link)?.gone);
    direct.or_else(|| {
        let Kind::Formula { formula } = &cell.kind else {
            return None;
        };
        let why = match source {
            Ok(source) if source.is_whole() => return None,
            Ok(_) => Gone::Unreadable,
            Err(why) => why,
        };
        tags(formula).next().map(|_| why)
    })
}

/// What a cell names in checklists that is not there any more. While the project cannot be read,
/// nobody knows that.
fn lost(cell: &Cell, found: &[Found], source: &Snapshot, style: &NumberStyle) -> Vec<Lost> {
    let is_sure = |why: &Gone| matches!(why, Gone::List | Gone::Step | Gone::Cell);
    let own = source.value(&cell.kind).and_then(Result::err);
    let own = own.and_then(|why| Some((place_of_link(cell)?, why)));
    let mut out: Vec<Lost> = Vec::new();
    let named = cell.direct().filter_map(|link| {
        let held = found.iter().find(|held| held.place.link == link)?;
        Some((held.place.clone(), held.gone?))
    });
    for (place, why) in own.into_iter().chain(named) {
        if !is_sure(&why) || out.iter().any(|lost| lost.link == place.link) {
            continue;
        }
        out.push(Lost {
            name: name_of(&place),
            now: source.standing(&place, style),
            link: place.link,
            why,
        });
    }
    out
}

/// Lets formulas go by these tags of the project.
pub(crate) fn with_tags(book: Book, tags: &[Tag]) -> Book {
    let figures = tags.iter().map(|tag| {
        let figures = TagFigures {
            value: (&tag.value).into(),
            sum: (&tag.sum).into(),
            count: (&tag.count).into(),
        };
        (tag.id, figures)
    });
    book.with_tag_names(tags.iter().map(|tag| (tag.id, tag.name.as_str())))
        .with_tag_figures(figures)
}

/// Why a cell may be old: for its own sake, or for one that its formula works with. With the id of
/// that cell.
fn reason(report: &Report, shown: &[Shown], id: &str) -> Option<(Gone, String)> {
    let mut seen = vec![id];
    let mut next = 0;
    while let Some(id) = seen.get(next).copied() {
        next += 1;
        if let Some(why) = shown
            .iter()
            .find(|cell| cell.id == id)
            .and_then(|cell| cell.gone)
        {
            return Some((why, id.to_owned()));
        }
        let Some(Kind::Formula { formula }) = report.cell(id).map(|cell| &cell.kind) else {
            continue;
        };
        for used in report.used(formula) {
            if !seen.contains(&used) {
                seen.push(used);
            }
        }
    }
    None
}

/// The words of a value in the report.
pub(crate) fn text(held: &Held, shape: Option<Shape>, style: &NumberStyle) -> String {
    match (&held.value, &held.words) {
        (Value::Number(number, own), Some(words)) if shape.is_none() => {
            answer_text(words, &Figure::Number(*number, *own), style)
        }
        (Value::Number(number, own), _) => Figure::Number(*number, *own).shown(shape, style),
        (Value::Text(text) | Value::Fault(text), _) => text.clone(),
        (Value::Truth(is), _) => truth(*is).to_owned(),
        (Value::Empty, _) => String::new(),
    }
}

/// An answer that is the number `figure`, as it is written in `style`: with its words, if it can be
/// written so, or else the number alone.
fn answer_text(words: &str, figure: &Figure, style: &NumberStyle) -> String {
    let (decimal, group) = if style.decimal == ',' {
        ('.', ',')
    } else {
        (',', '.')
    };
    let other = NumberStyle {
        decimal,
        group,
        ..*style
    };
    let is_it = |words: &str, style| Figure::answered_in(words, style) == *figure;
    // Its value tells in which of them it was typed.
    for was in [Some(&other), None] {
        if is_it(words, was)
            && let Some(text) = Figure::answer_rewritten(words, was, Some(style))
        {
            return text;
        }
    }
    if is_it(words, Some(style)) {
        words.to_owned()
    } else {
        figure.shown(None, style)
    }
}

/// The id of the row that works out the limit of a color.
fn limit_id(id: &str, number: usize) -> String {
    format!("{id}-limit-{number}")
}

fn place(id: &str) -> CellId {
    CellId::new(id, COLUMN)
}

/// The report as tables: one with a row for each cell, and below those the limits of their colors,
/// one for each place in a checklist that a formula names, with what is there, and those of
/// [`Tables::beside`].
fn steps(report: &Report, found: &[Found]) -> Vec<Step> {
    let mut tables = Tables {
        report,
        found,
        beside: Vec::new(),
    };
    let mut rows: Vec<(String, Vec<TableCell>)> = Vec::new();
    for cell in &report.cells {
        let held = match &cell.kind {
            Kind::Formula { formula } => TableCell {
                text: tables.formula(formula),
                setup: Setup {
                    shape: cell.shape,
                    ..Setup::default()
                },
                ..TableCell::default()
            },
            Kind::Link { .. } => linked(cell),
        };
        rows.push((cell.id.clone(), vec![held]));
    }
    for cell in &report.cells {
        for (number, rule) in cell.colors.iter().enumerate() {
            let text = if is_formula(&rule.limit) {
                tables.formula(&rule.limit)
            } else {
                rule.limit.clone()
            };
            let limit = TableCell {
                text,
                ..TableCell::default()
            };
            rows.push((limit_id(&cell.id, number), vec![limit]));
        }
    }
    let mut out = tables.beside;
    out.push(table(HOST, &[COLUMN.to_owned()], rows));
    for (ix, found) in found.iter().enumerate() {
        let wide = found.place.rows.iter().map(Vec::len).max().unwrap_or(0);
        let columns: Vec<String> = (0..wide).map(|ix| ix.to_string()).collect();
        let rows = found.place.rows.iter().enumerate();
        let rows = rows.map(|(ix, row)| (ix.to_string(), row.iter().map(literal).collect()));
        out.push(table(&format!("place-{ix}"), &columns, rows.collect()));
    }
    out
}

/// What a cell has that is linked to a checklist.
fn linked(cell: &Cell) -> TableCell {
    let mut out = literal(&cell.last.value);
    out.setup.shape = cell.shape.or(out.setup.shape);
    out
}

struct Tables<'a> {
    report: &'a Report,
    found: &'a [Found],
    /// Those with cells of the report below each other that are not so in the record.
    beside: Vec<Step>,
}

impl Tables<'_> {
    /// A stored formula as it stands in the table of the report.
    fn formula(&mut self, formula: &str) -> String {
        let mut out = String::new();
        for piece in pieces(formula) {
            let link = match piece {
                Piece::Text(text) => {
                    out.push_str(text);
                    continue;
                }
                Piece::Tag(tag) => Some(format!("#{tag}")),
                Piece::One(id) => Some(id.to_owned()),
                Piece::Range(from, to) => {
                    let range = format!("{from}.{COLUMN}:{to}.{COLUMN}");
                    let ids = self.report.used(&format!("⟦{range}⟧"));
                    match self.report.as_in_text(&ids) {
                        Some(ids) => self.stack(&ids),
                        None => Some(range),
                    }
                }
                Piece::List(ids) => {
                    let ids = self.report.as_in_text(&ids).unwrap_or(ids);
                    self.stack(&ids)
                }
                Piece::Direct(link) => self.place(link),
                Piece::Unknown => None,
            };
            match link {
                Some(link) => {
                    out.push('⟦');
                    out.push_str(&link);
                    out.push('⟧');
                }
                None => out.push_str("#REF!"),
            }
        }
        out
    }

    fn place(&self, link: &str) -> Option<String> {
        let ix = self.found.iter().position(|held| held.place.link == link)?;
        let rows = &self.found[ix].place.rows;
        let (row, column) = (
            rows.len().checked_sub(1)?,
            rows.last()?.len().checked_sub(1)?,
        );
        Some(if is_range(link) {
            format!("place-{ix}!0.0:{row}.{column}")
        } else {
            format!("place-{ix}!0.0")
        })
    }

    /// Puts cells of the report below each other. An empty one has to stay empty, which it would
    /// not as a formula.
    fn stack(&mut self, ids: &[&str]) -> Option<String> {
        let cells: Option<Vec<&Cell>> = ids.iter().map(|id| self.report.cell(id)).collect();
        let rows = cells?.into_iter().enumerate().map(|(ix, cell)| {
            let held = match &cell.kind {
                Kind::Link { .. } => linked(cell),
                Kind::Formula { .. } => TableCell {
                    text: format!("=⟦{HOST}!{}.{COLUMN}⟧", cell.id),
                    ..TableCell::default()
                },
            };
            (ix.to_string(), vec![held])
        });
        let rows: Vec<_> = rows.collect();
        let last = rows.len().checked_sub(1)?;
        let id = format!("list-{}", self.beside.len());
        self.beside.push(table(&id, &[COLUMN.to_owned()], rows));
        Some(format!("{id}!0.{COLUMN}:{last}.{COLUMN}"))
    }
}

impl Report {
    /// Links the cell `id` to what stands now where something was that is gone: see
    /// [`Shown::lost`]. Its formula and the limits of its colors follow, and all else stays.
    pub fn relink(&mut self, id: &str, lost: &str, to: &Standing) {
        let Some(cell) = self.cells.iter_mut().find(|cell| cell.id == id) else {
            return;
        };
        match &mut cell.kind {
            Kind::Formula { formula } => *formula = relinked(formula, lost, &to.link),
            Kind::Link { list, step, cell } if link_to(step, cell.as_ref()) == lost => {
                let Some((new, at)) = to.link.split_once('!') else {
                    return;
                };
                list.clone_from(&to.list);
                new.clone_into(step);
                if cell.is_some() {
                    *cell = at
                        .split_once('.')
                        .map(|(row, column)| CellId::new(row, column));
                }
            }
            Kind::Link { .. } => {}
        }
        for rule in &mut cell.colors {
            if is_formula(&rule.limit) {
                rule.limit = relinked(&rule.limit, lost, &to.link);
            }
        }
    }
}

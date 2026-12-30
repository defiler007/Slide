// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What the cells of a report show.
//!
//! The formulas are those of Slide's tables, which only stand in tables. So the cells of the report
//! become the rows of one: what is linked is put in as it was read, and what is worked out beside it.

use std::collections::BTreeMap;

use arke_project::{
    Answer, AnswerType, BadFormula, Book, CellId, Checklist, Figure, Hidden, NumberStyle, Setup,
    Shape, Step, Table, TableCell, TableColumn, TableRow, TagFigures, is_formula, tags_in,
};

use crate::record::{ColorRule, Held, Kind, Report, Tag, Value};
use crate::source::{Gone, Snapshot};

/// The ids of the table that stands for the report.
const HOST: &str = "report";
const COLUMN: &str = "value";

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
    /// The cell that `gone` is about: this one, or one that its formula works with.
    pub gone_at: Option<String>,
    /// A rule of the project hides it.
    pub hidden: bool,
    /// It must be filled in, and is not. What is hidden need not be.
    pub missing: bool,
    /// The color of its text, if a condition for one holds.
    pub color: Option<[u8; 3]>,
}

/// Works out all cells of `report`. Without a `source` links keep their last values, for the reason
/// that is given in its place.
pub fn work_out(
    report: &Report,
    source: Result<&Snapshot, Gone>,
    style: &NumberStyle,
) -> Vec<Shown> {
    let mut now = report.clone();
    let mut out: Vec<Shown> = now
        .cells
        .iter_mut()
        .map(|cell| {
            let (mut gone, mut hidden) = (None, false);
            let read = match source {
                Ok(source) => source.value(&cell.kind),
                Err(why) => matches!(cell.kind, Kind::Link { .. }).then_some(Err(why)),
            };
            let read = read.or_else(|| {
                let Kind::Formula { formula } = &cell.kind else {
                    return None;
                };
                let why = match source {
                    Ok(source) if source.knows_tags() => return None,
                    Ok(_) => Gone::Unreadable,
                    Err(why) => why,
                };
                tags_in(formula).next().map(|_| Err(why))
            });
            match read {
                Some(Ok(read)) => (cell.last, hidden) = (read.held, read.hidden),
                Some(Err(why)) => gone = Some(why),
                None => {}
            }
            let label = source.ok().and_then(|source| source.label(&cell.kind));
            Shown {
                id: cell.id.clone(),
                text: String::new(),
                held: cell.last.clone(),
                label: label.unwrap_or_else(|| cell.label.clone()),
                gone_at: gone.map(|_| cell.id.clone()),
                gone,
                hidden,
                missing: false,
                color: None,
            }
        })
        .collect();
    let mut host = host(&now);
    add_limits(&mut host, &now);
    let tags = source.map_or_else(
        |_| report.tags.clone(),
        |source| source.tags_after(&report.tags),
    );
    let book = with_tags(Book::of_lists([&host]), &tags);
    let results = book.work_out(&[HOST], &Hidden::default());
    for (cell, shown) in now.cells.iter().zip(&mut out) {
        if let Kind::Formula { formula } = &cell.kind {
            shown.label = book.typed(HOST, &place(&cell.id), formula, style);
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
        .map(|cell| reason(&now, &out, &cell.id))
        .collect();
    for (shown, old) in out.iter_mut().zip(old) {
        (shown.gone, shown.gone_at) = old.unzip();
    }
    out
}

/// Lets formulas go by these tags of the project.
fn with_tags(book: Book, tags: &[Tag]) -> Book {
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
        for used in used(report, formula) {
            if !seen.contains(&used) {
                seen.push(used);
            }
        }
    }
    None
}

/// The cells that a formula works with. An area such as `A1:A3` has all between its ends.
pub(crate) fn used<'a>(report: &'a Report, formula: &str) -> Vec<&'a str> {
    let at = |end: &str| {
        let row = end.trim_start_matches('$').split('.').next()?;
        report.cells.iter().position(|cell| cell.id == row)
    };
    let links = formula
        .split('⟦')
        .skip(1)
        .filter_map(|rest| rest.split('⟧').next());
    links
        .filter_map(|link| {
            let (from, to) = link.split_once(':').unwrap_or((link, link));
            let (from, to) = (at(from)?, at(to)?);
            Some(&report.cells[from.min(to)..=from.max(to)])
        })
        .flatten()
        .map(|cell| cell.id.as_str())
        .collect()
}

/// The words of a value in the report.
pub(crate) fn text(held: &Held, shape: Option<Shape>, style: &NumberStyle) -> String {
    match (&held.value, &held.words) {
        (Value::Number(..), Some(words)) if shape.is_none() => words.clone(),
        (Value::Number(number, own), _) => Figure::Number(*number, *own).shown(shape, style),
        (Value::Text(text) | Value::Fault(text), _) => text.clone(),
        (Value::Empty, _) => String::new(),
    }
}

/// A formula that was typed in the cell `id`, as it is kept. The cells of the report are A1, A2 and
/// so on.
///
/// # Errors
///
/// Says what cannot be read.
pub fn read_formula(
    report: &Report,
    id: &str,
    typed: &str,
    style: &NumberStyle,
) -> Result<String, BadFormula> {
    let book = with_tags(Book::of_lists([&host(report)]), &report.tags);
    book.read(HOST, &place(id), typed, style)
}

/// A formula of the cell `id` as it is typed.
pub fn typed_formula(report: &Report, id: &str, formula: &str, style: &NumberStyle) -> String {
    let book = with_tags(Book::of_lists([&host(report)]), &report.tags);
    book.typed(HOST, &place(id), formula, style)
}

/// The name of a cell such as `A2` or `$A$2`, if `typed` has that form. A Greek alpha looks the same,
/// so it counts too.
fn cell_name(typed: &str) -> Option<String> {
    let rest = typed.strip_prefix('$').unwrap_or(typed);
    let row = rest.strip_prefix(['A', 'a', 'Α', 'α'])?;
    let row = row.strip_prefix('$').unwrap_or(row);
    let is_row = !row.is_empty() && row.bytes().all(|byte| byte.is_ascii_digit());
    is_row.then(|| format!("A{row}"))
}

/// The limit of a color that was typed for the cell `id`, as it is kept: a number, a date, a text or
/// a formula. A cell of the report needs no `=` in front. A text that looks like one needs a `'`.
///
/// # Errors
///
/// Says what cannot be read of a formula.
pub fn read_limit(
    report: &Report,
    id: &str,
    typed: &str,
    style: &NumberStyle,
) -> Result<String, BadFormula> {
    let typed = typed.trim();
    if let Some(name) = cell_name(typed) {
        read_formula(report, id, &format!("={name}"), style)
    } else if typed.starts_with('=') {
        read_formula(report, id, typed, style)
    } else {
        // As in a table, 5 is 5% for a cell in hundredths.
        let is_percent = report.cell(id).is_some_and(|cell| {
            let own = match cell.last.value {
                Value::Number(_, shape) => Some(shape),
                _ => None,
            };
            matches!(cell.shape.or(own), Some(Shape::Percent(_)))
        });
        Ok(style.stored(typed, is_percent.then_some(Shape::Percent(0))))
    }
}

/// The limit of a color of the cell `id` as it is typed.
pub fn typed_limit(report: &Report, id: &str, limit: &str, style: &NumberStyle) -> String {
    if is_formula(limit) {
        typed_formula(report, id, limit, style)
    } else {
        let typed = style.typed(limit);
        if cell_name(&typed).is_some() {
            format!("'{typed}")
        } else {
            typed
        }
    }
}

/// The id of the row that works out the limit of a color.
fn limit_id(id: &str, number: usize) -> String {
    format!("{id}-limit-{number}")
}

/// Adds the limits of the colors below the cells. A formula that is typed must not find them there,
/// so this is only for working out.
fn add_limits(host: &mut Checklist, report: &Report) {
    let mut steps = host.groups.iter_mut().flat_map(|group| &mut group.steps);
    let Some(table) = steps.find_map(|step| step.table.as_mut()) else {
        return;
    };
    for cell in &report.cells {
        for (number, rule) in cell.colors.iter().enumerate() {
            let limit = TableCell {
                text: rule.limit.clone(),
                ..TableCell::default()
            };
            table.rows.push(TableRow {
                id: limit_id(&cell.id, number),
                cells: BTreeMap::from([(COLUMN.to_owned(), limit)]),
                ..TableRow::default()
            });
        }
    }
}

fn place(id: &str) -> CellId {
    CellId::new(id, COLUMN)
}

/// The report as a checklist with one table, of one column and a row for each cell.
fn host(report: &Report) -> Checklist {
    let rows = report.cells.iter().map(|cell| {
        let text = match &cell.kind {
            Kind::Formula { formula } => formula.clone(),
            Kind::Link { .. } => match &cell.last.value {
                Value::Empty => String::new(),
                Value::Text(text) => format!("'{text}"),
                // As a formula it keeps all its digits: a number that is typed has fifteen.
                Value::Number(number, _) => format!("={number}"),
                // What goes on with it has the same fault.
                Value::Fault(sign) if sign.starts_with('#') => format!("={sign}"),
                Value::Fault(_) => "=NA()".to_owned(),
            },
        };
        let own = match cell.last.value {
            Value::Number(_, shape) if matches!(cell.kind, Kind::Link { .. }) => Some(shape),
            _ => None,
        };
        let setup = Setup {
            shape: cell.shape.or(own),
            ..Setup::default()
        };
        let held = TableCell {
            text,
            setup,
            ..TableCell::default()
        };
        TableRow {
            id: cell.id.clone(),
            cells: BTreeMap::from([(COLUMN.to_owned(), held)]),
            ..TableRow::default()
        }
    });
    let table = Table {
        columns: vec![TableColumn {
            id: COLUMN.to_owned(),
            ..TableColumn::default()
        }],
        rows: rows.collect(),
        ..Table::default()
    };
    let step = Step {
        id: HOST.to_owned(),
        code: HOST.to_owned(),
        text: String::new(),
        answer_type: AnswerType::Table,
        table: Some(table),
        required: false,
        answer: Answer::default(),
        rules: Vec::new(),
        tags: Vec::new(),
    };
    Checklist {
        format: arke_project::FORMAT_VERSION,
        id: HOST.to_owned(),
        title: String::new(),
        revision: 0,
        groups: vec![arke_project::Group {
            id: "cells".to_owned(),
            title: String::new(),
            steps: vec![step],
            rules: Vec::new(),
            tags: Vec::new(),
        }],
        sign_off: None,
        tag_source: None,
        library: None,
        taken: Vec::new(),
        code_begin: String::new(),
        frozen: Vec::new(),
    }
}

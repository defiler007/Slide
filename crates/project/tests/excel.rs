// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The formulas of tables come to what Excel makes of them.
//!
//! `fixtures/excel/cases.txt` has what was asked, and `answers.txt` what Excel said. Neither needs
//! Excel here: `renew.ps1` beside them asks it again.
//!
//! `known.txt` has where Slide says something else, with the reason. A difference that is not in it
//! fails, and so does one that is gone: take its line out. An error is an error, whichever it is.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::collections::BTreeSet;
use std::fmt::Write as _;

use arke_project::{
    Actor, BadFormula, Book, CellId, DateOrder, Figure, Grid, Hidden, NumberStyle, Shape,
    TableEdit, add_table_step, create_checklist, create_project, docs_dir, edit_table, is_truth,
    load_checklist, update_step,
};

const CASES: &str = include_str!("fixtures/excel/cases.txt");
const ANSWERS: &str = include_str!("fixtures/excel/answers.txt");
const KNOWN: &str = include_str!("fixtures/excel/known.txt");

/// In the order of the tables: the first column with formulas, and how many are in one.
const FIRST: usize = 9;
const COLUMN: usize = 500;

const GREEK: NumberStyle = NumberStyle {
    decimal: ',',
    group: '.',
    order: DateOrder::DayMonthYear,
    date: '/',
};
const AMERICAN: NumberStyle = NumberStyle {
    decimal: '.',
    group: ',',
    order: DateOrder::MonthDayYear,
    date: '/',
};

/// The lines of a part of a file.
fn part(text: &'static str, name: &str) -> Vec<&'static str> {
    let mut lines = text
        .lines()
        .skip_while(|line| *line != format!("## {name}"));
    lines.next().unwrap();
    lines
        .take_while(|line| !line.starts_with("## "))
        .filter(|line| !line.is_empty())
        .collect()
}

/// What was asked, with what Excel said.
fn asked(name: &str) -> Vec<(&'static str, &'static str)> {
    let cases = part(CASES, name).into_iter();
    let cases = cases.filter(|line| !name.starts_with("calc ") || line.starts_with('='));
    let answers = part(ANSWERS, name);
    let out: Vec<_> = answers
        .iter()
        .map(|line| line.rsplit_once('\t').unwrap())
        .collect();
    let same = cases.eq(out.iter().map(|(asked, _)| *asked));
    assert!(same, "{name}: cases.txt was changed, run renew.ps1");
    out
}

fn place(grid: &Grid, name: &str) -> CellId {
    let column = usize::from(name.as_bytes()[0] - b'A');
    let row: usize = name[1..].parse().unwrap();
    grid.rows[row - 1].cells[column].id.clone()
}

/// What a figure is, as `answers.txt` says it.
fn told(figure: &Figure) -> String {
    match figure {
        Figure::Empty => "t ".to_owned(),
        Figure::Text(text) if text == "TRUE" || text == "FALSE" => format!("b {text}"),
        Figure::Text(text) => format!("t {}", text.replace('\t', "\\t")),
        Figure::Number(number, _) => format!("n {number:?}"),
        Figure::Fault(fault) => format!("e {}", fault.sign()),
    }
}

/// Whether both say the same. Excel has more digits than a cell of Slide, and finds rates with other
/// steps.
fn is_same(slide: &str, excel: &str, exact: f64) -> bool {
    let number = |text: &str| text.strip_prefix("n ")?.parse::<f64>().ok();
    match (number(slide), number(excel)) {
        (Some(a), Some(b)) => (a - b).abs() <= exact * b.abs(),
        // A cell shows both alike.
        _ if slide[1..] == excel[1..] => !slide.starts_with('n'),
        _ => ["e ", "x"]
            .iter()
            .any(|kind| slide.starts_with(kind) && excel.starts_with(kind)),
    }
}

/// A formula that comes to what is typed in a cell.
fn formula_for(typed: &str) -> Option<String> {
    match Figure::read(typed) {
        Figure::Number(number, _) => Some(format!("={number}")),
        Figure::Text(text) if !is_truth(typed) && !typed.starts_with('=') => {
            Some(format!("=\"{}\"", text.replace('"', "\"\"")))
        }
        _ => None,
    }
}

fn compare(name: &str, worked_out: bool) {
    let asked = asked(&format!("calc {name}"));
    let me = Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    };
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me).unwrap().root;
    let path = create_checklist(&root, &docs_dir(&root), "Sums", &me).unwrap();
    let columns = FIRST + asked.len().div_ceil(COLUMN);
    let list = add_table_step(&path, None, columns, COLUMN.min(asked.len().max(60)), &me).unwrap();
    let step = list.groups.last().unwrap().steps.last().unwrap().clone();
    update_step(&path, &step.id, name, "Work it out", step.answer_type, &me).unwrap();
    let style = if name == "GREEK" {
        GREEK
    } else {
        NumberStyle::default()
    };
    let list = load_checklist(&path).unwrap();
    let book = Book::of_lists([&list]);
    let grid = step.grid(None).unwrap();
    let read = |cell: &CellId, formula: &str| book.read(&step.id, cell, formula, &style);
    let mut puts = Vec::new();
    let cells = part(CASES, &format!("calc {name}"));
    for line in cells.iter().filter(|line| !line.starts_with('=')) {
        let (at, text) = line.split_once(": ").unwrap();
        let cell = place(&grid, at);
        let as_formula = worked_out.then(|| formula_for(text)).flatten();
        let text = if let Some(text) = as_formula {
            text
        } else if text.starts_with('=') {
            read(&cell, text).unwrap()
        } else {
            (*text).to_owned()
        };
        puts.push((cell, text));
    }
    let mut refused = Vec::new();
    for (ix, (formula, _)) in asked.iter().enumerate() {
        let cell = &grid.rows[ix % COLUMN].cells[FIRST + ix / COLUMN].id;
        match read(cell, formula) {
            Ok(text) => {
                puts.push((cell.clone(), text));
                refused.push(None);
            }
            Err(why) => refused.push(Some(why)),
        }
    }
    edit_table(&path, &step.id, &[TableEdit::Write(puts)], &me).unwrap();
    let list = load_checklist(&path).unwrap();
    let results = Book::of_lists([&list]).work_out(&[&step.id], &Hidden::default());
    let exact = if name == "MONEY" || name == "LISTS" {
        1e-9
    } else {
        1e-12
    };
    let mut out = Vec::new();
    for ((ix, (formula, excel)), why) in asked.iter().enumerate().zip(refused) {
        let cell = &grid.rows[ix % COLUMN].cells[FIRST + ix / COLUMN].id;
        let slide = match why {
            Some(BadFormula::ManyValues) => "e #SPILL!".to_owned(),
            Some(why) => format!("x {why:?}"),
            None => told(results.figure(&step.id, cell).unwrap()),
        };
        if !is_same(&slide, excel, exact) {
            out.push([(*formula).to_owned(), slide, (*excel).to_owned()]);
        }
    }
    check(name, &out);
}

/// Fails if the differences are not those that are known: what was asked, what Slide said and what
/// Excel.
fn check(name: &str, found: &[[String; 3]]) {
    let known = KNOWN.lines().filter(|line| !line.starts_with('#'));
    let known = known.filter_map(|line| line.strip_prefix(name)?.strip_prefix('\t'));
    let known: BTreeSet<&str> = known.collect();
    let mut seen = BTreeSet::new();
    let mut wrong = String::new();
    for [asked, slide, excel] in found {
        let line = format!("{asked}\t{slide}");
        if known.contains(&*line) {
            seen.insert(line);
        } else {
            let _ = writeln!(wrong, "{name}\t{line}\tExcel: {excel}");
        }
    }
    for line in known.iter().filter(|line| !seen.contains(**line)) {
        let _ = writeln!(wrong, "not so any more: {name}\t{line}");
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

macro_rules! compares {
    ($($test:ident: $name:literal;)*) => {
        $(#[test]
        fn $test() {
            compare($name, false);
            // The same where formulas give what is in the cells.
            compare($name, true);
        })*
    };
}

compares! {
    operators: "OPS";
    functions_of_one_cell: "SCALAR";
    functions_of_ranges: "RANGES";
    rounding: "ROUNDING";
    sums: "SUMS";
    order: "ORDER";
    dates: "DATES";
    logic: "LOGIC";
    criteria: "CRITERIA";
    finding: "FIND";
    money: "MONEY";
    texts: "TEXT";
    decimals: "DECIMALS";
    lists: "LISTS";
    nearest: "NEAREST";
    agreeing: "AGREE";
    lists_of_all_kinds: "KINDS";
    last_digits: "LAST";
    greek: "GREEK";
}

fn compare_typed(name: &str, style: &NumberStyle) {
    let mut out = Vec::new();
    for (typed, excel) in asked(&format!("typed {name}")) {
        if typed.starts_with('=') {
            continue;
        }
        // What a cell shows is not in the number.
        let plain = excel.trim_end_matches(" date").trim_end_matches(" percent");
        let figure = Figure::read(&style.stored(typed, None));
        let slide = told(&figure);
        let shape = match figure {
            Figure::Number(_, Shape::Date) => " date",
            Figure::Number(_, Shape::Percent(_)) => " percent",
            _ => "",
        };
        if !is_same(&slide, plain, 1e-14) || excel[plain.len()..] != *shape {
            out.push([typed.to_owned(), slide + shape, excel.to_owned()]);
        }
    }
    check(name, &out);
}

#[test]
fn typed_in_greece() {
    compare_typed("GR", &GREEK);
}

#[test]
fn typed_in_america() {
    compare_typed("US", &AMERICAN);
}

#[test]
fn shown() {
    let mut out = Vec::new();
    for (case, excel) in asked("shown") {
        let (number, shape) = case.split_once('\t').unwrap();
        let (kind, decimals) = shape.split_once(' ').unwrap_or((shape, "0"));
        let decimals = decimals.parse().unwrap();
        let shape = match kind {
            "general" => Shape::General,
            "number" => Shape::Number(decimals),
            "percent" => Shape::Percent(decimals),
            _ => Shape::Date,
        };
        let slide = NumberStyle::default().number(number.parse().unwrap(), shape);
        let excel = excel.strip_prefix("t ").unwrap();
        if slide != excel {
            out.push([case.to_owned(), slide, excel.to_owned()]);
        }
    }
    check("shown", &out);
}

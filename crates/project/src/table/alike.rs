// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What Excel makes of a formula where the engine makes something else of it.
//!
//! The engine has faults that say nothing: `COUNTIF(A1:A9,"<>Yes")` left out all cells with numbers,
//! and `VLOOKUP` by the nearest value took an empty row below the list. Once it has read a formula,
//! such a part is replaced by one that it works out as Excel does, or gets a copy of its list: see
//! `held`. The formula in the table stays as it was written.
//!
//! `tests/excel.rs` compares with what Excel says. After an update of the engine it also shows what
//! is not needed here any more.

use std::collections::HashMap;
use std::sync::LazyLock;

use ironcalc_base::expressions::parser::Node;
use ironcalc_base::expressions::token::{Error, OpProduct, OpSum, OpUnary};
use parking_lot::Mutex;

use super::criteria::by_criteria;
use super::finding::{found, one_place};
use super::guarded::{filled, function, let_be, parts, parts_mut, read, variable};
use super::held::{Cells, Copied, Held, KINDS, OTHER, can_copy};

/// Functions that work on one value. Where they get many, each is done by itself: with the place of
/// that value.
const ONE_BY_ONE: &[(&str, usize)] = &[
    ("COUNTIF", 1),
    ("DATEVALUE", 0),
    ("HLOOKUP", 0),
    ("HOUR", 0),
    ("INT", 0),
    ("ISBLANK", 0),
    ("ISERR", 0),
    ("ISERROR", 0),
    ("ISLOGICAL", 0),
    ("ISNA", 0),
    ("ISNONTEXT", 0),
    ("ISNUMBER", 0),
    ("ISTEXT", 0),
    ("LARGE", 1),
    ("MATCH", 0),
    ("MINUTE", 0),
    ("MOD", 0),
    ("NOT", 0),
    ("RANK", 0),
    ("RANK.EQ", 0),
    ("ROUND", 0),
    ("ROUNDDOWN", 0),
    ("ROUNDUP", 0),
    ("SMALL", 1),
    ("SUMIF", 1),
    ("TRUNC", 0),
    ("VALUE", 0),
    ("VLOOKUP", 0),
    ("XLOOKUP", 0),
];

/// Functions that give as many values as they get.
const AS_MANY: &[&str] = &[
    "ABS",
    "CHOOSE",
    "DATE",
    "DAY",
    "EDATE",
    "EOMONTH",
    "EVEN",
    "EXACT",
    "EXP",
    "FIND",
    "IF",
    "IFERROR",
    "IFNA",
    "ISEVEN",
    "ISODD",
    "LEFT",
    "LEN",
    "LOWER",
    "MID",
    "MONTH",
    "ODD",
    "POWER",
    "RIGHT",
    "SEARCH",
    "SIGN",
    "SQRT",
    "SUBSTITUTE",
    "TEXT",
    "TRIM",
    "UPPER",
    "WEEKDAY",
    "YEAR",
];

/// Functions that give many values whatever they get.
const MANY: &[&str] = &[
    "FILTER",
    "FREQUENCY",
    "MAKEARRAY",
    "MAP",
    "ROW",
    "SCAN",
    "SEQUENCE",
    "SORT",
    "SORTBY",
    "TOCOL",
    "TOROW",
    "TRANSPOSE",
    "UNIQUE",
];

/// Where functions need a range, which one cell is as well.
const RANGES: &[(&str, &[usize])] = &[
    ("AVERAGEIF", &[0, 2]),
    ("COUNTIF", &[0]),
    ("HLOOKUP", &[1]),
    ("INDEX", &[0]),
    ("LARGE", &[0]),
    ("MATCH", &[1]),
    ("RANK", &[1]),
    ("RANK.EQ", &[1]),
    ("SMALL", &[0]),
    ("SUMIF", &[0, 2]),
    ("VLOOKUP", &[1]),
    ("XLOOKUP", &[1, 2]),
];

/// Functions that leave out TRUE and FALSE among many values, as `IF(A1:A9="Yes",B1:B9)` gives.
const NUMBERS_ONLY: &[&str] = &[
    "AVERAGE", "MEDIAN", "STDEV", "STDEV.P", "STDEV.S", "STDEVP", "VAR", "VAR.P", "VAR.S", "VARP",
];

/// Functions that put the text of a number in another, and where they get it. The engine writes
/// more digits than a number has: 4.35 times 100 was "434.99999999999994".
const AS_TEXT: &[(&str, usize)] = &[
    ("LEFT", 0),
    ("LEN", 0),
    ("MID", 0),
    ("RIGHT", 0),
    ("SUBSTITUTE", 0),
    ("TRIM", 0),
];

/// Functions that give texts.
const TEXTS: &[&str] = &[
    "CONCAT",
    "CONCATENATE",
    "DOLLAR",
    "FIXED",
    "LEFT",
    "LOWER",
    "MID",
    "PROPER",
    "REPT",
    "RIGHT",
    "SUBSTITUTE",
    "TEXT",
    "TEXTJOIN",
    "TRIM",
    "UPPER",
];

/// Functions that get a place or a length, and where. Excel takes one that is nearly the next whole
/// number for that: the 8th letter, asked for as (0.1+0.7)*10, was the 7th. MID, SMALL and EDATE cut
/// off their places in Excel too.
const PLACES: &[(&str, &[usize])] = &[
    ("DATE", &[0, 1, 2]),
    ("LEFT", &[1]),
    ("REPLACE", &[1, 2]),
    ("RIGHT", &[1]),
    ("ROUND", &[1]),
];

/// Functions that take a date, and take a text for one.
const DATES: &[&str] = &[
    "DATEDIF",
    "DATEVALUE",
    "DAY",
    "DAYS",
    "EDATE",
    "EOMONTH",
    "MONTH",
    "NETWORKDAYS",
    "VALUE",
    "WEEKDAY",
    "WEEKNUM",
    "WORKDAY",
    "YEAR",
    "YEARFRAC",
];

/// Functions that give whole numbers.
const WHOLE_NUMBERS: &[&str] = &[
    "COLUMN",
    "COLUMNS",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "COUNTIF",
    "COUNTIFS",
    "DATE",
    "DAY",
    "EDATE",
    "EOMONTH",
    "FIND",
    "INT",
    "LEN",
    "MATCH",
    "MONTH",
    "ROW",
    "ROWS",
    "SEARCH",
    "TODAY",
    "WEEKDAY",
    "WEEKNUM",
    "WORKDAY",
    "XMATCH",
    "YEAR",
];

/// Functions that come to no error, whatever they get.
const NEVER_WRONG: &[&str] = &[
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "ISBLANK",
    "ISERR",
    "ISERROR",
    "ISLOGICAL",
    "ISNA",
    "ISNONTEXT",
    "ISNUMBER",
    "ISTEXT",
    "TODAY",
];

/// A number with the digits that spreadsheets keep.
pub(super) const KEPT: &str = "LET(_xl_v,\"{0}\",IF(ISNUMBER(_xl_v),IF(SIGN(_xl_v)=0,0,\
     ROUND(_xl_v,14-INT(LOG10(ABS(_xl_v))))),_xl_v))";
/// A place as Excel reads it.
const PLACE: &str = "LET(_xl_v,\"{0}\",IF(ISNUMBER(_xl_v),LET(_xl_b,ROUND(_xl_v,0),\
     IF(AND(SIGN(_xl_b-_xl_v)=1,_xl_b-_xl_v<2E-7),_xl_b,_xl_v)),_xl_v))";
/// 434.99999999999994 is 435, and no less. The engine compares by 15 digits.
const WHOLE: &str = "LET(_xl_v,\"{0}\"+0,_xl_b,ROUND(_xl_v,0),\
     IF(AND(_xl_b=_xl_v,SIGN(_xl_b)<>0),_xl_b,INT(_xl_v)))";
/// What is left of two numbers that are the same but for the last bits is nothing, as in a list of
/// differences where COUNTIF looks for those that are not 0. A formula that adds or takes away last
/// comes to this: a result that begins 50 bits behind its last number is 0.
const ADDED: &str = "LET(_xl_a,\"{0}\",_xl_b,\"{1}\",_xl_s,_xl_a+_xl_b,IF(ISNUMBER(_xl_s),\
     IF(SIGN(_xl_s)*SIGN(_xl_b)=0,_xl_s+0,IF(INT(ROUND(LOG(ABS(_xl_s),2),9))<\
     INT(ROUND(LOG(ABS(_xl_b),2),9))-49,0,_xl_s)),_xl_s))";
const TAKEN: &str = "LET(_xl_a,\"{0}\",_xl_b,\"{1}\",_xl_s,_xl_a-_xl_b,IF(ISNUMBER(_xl_s),\
     IF(SIGN(_xl_s)*SIGN(_xl_b)=0,_xl_s+0,IF(INT(ROUND(LOG(ABS(_xl_s),2),9))<\
     INT(ROUND(LOG(ABS(_xl_b),2),9))-49,0,_xl_s)),_xl_s))";
/// `text` as the engine reads it. Each is read once.
pub(super) fn pattern(text: &'static str) -> Node {
    static READ: LazyLock<Mutex<HashMap<&'static str, Node>>> = LazyLock::new(Mutex::default);
    READ.lock()
        .entry(text)
        .or_insert_with(|| read(text))
        .clone()
}

/// A function with these values.
pub(super) fn call(name: &'static str, values: Vec<Node>) -> Node {
    static READ: LazyLock<Mutex<HashMap<&'static str, Node>>> = LazyLock::new(Mutex::default);
    let mut out = READ
        .lock()
        .entry(name)
        .or_insert_with(|| read(&format!("{name}(1,1,1)")))
        .clone();
    if let Node::FunctionKind { args, .. } = &mut out {
        *args = values;
    }
    out
}

pub(super) fn text(text: &str) -> Node {
    Node::StringKind(text.to_owned())
}

pub(super) const WRONG: Node = Node::ErrorKind(Error::VALUE);

/// Replaces in a formula what the engine makes something else of than Excel.
pub(super) fn as_excel(formula: &mut Node, cells: &Cells<'_>) {
    replace(formula, true, cells);
    let next = match &*formula {
        Node::OpSumKind { kind, left, right }
            if !is_many(left) && !is_many(right) && !is_whole(formula, cells) =>
        {
            let pattern = match kind {
                OpSum::Add => pattern(ADDED),
                OpSum::Minus => pattern(TAKEN),
            };
            filled(&pattern, &[(**left).clone(), (**right).clone()])
        }
        _ => return,
    };
    *formula = next;
}

/// Goes through a part of a formula, the smallest first. `single` says that it has to come to one
/// value.
fn replace(node: &mut Node, single: bool, cells: &Cells<'_>) {
    let name = function(node);
    let passes = match node {
        Node::FunctionKind { .. } => {
            AS_MANY.contains(&&*name) || ONE_BY_ONE.iter().any(|(held, _)| *held == name)
        }
        Node::LambdaDefKind { .. } | Node::LambdaCallKind { .. } => false,
        _ => true,
    };
    for part in parts_mut(node) {
        replace(part, single && passes, cells);
    }
    match node {
        Node::OpConcatenateKind { left, right } => {
            keep_digits(left, cells);
            keep_digits(right, cells);
        }
        Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right } => {
            no_date(left, cells);
            no_date(right, cells);
        }
        Node::UnaryKind { right, .. } => no_date(right, cells),
        Node::FunctionKind { .. } => {
            if let Some(next) = replaced(node, &name, single, cells) {
                *node = next;
            }
        }
        _ => {}
    }
}

/// What a function becomes, once its values are done.
fn replaced(node: &mut Node, name: &str, single: bool, cells: &Cells<'_>) -> Option<Node> {
    let Node::FunctionKind { args, .. } = node else {
        return None;
    };
    if let Some((_, places)) = RANGES.iter().find(|(held, _)| *held == name) {
        for place in *places {
            if let Some(arg) = args.get_mut(*place) {
                as_range(arg);
            }
        }
    }
    if name.starts_with("IS")
        && let Some(arg) = args.first_mut()
    {
        as_cell(arg);
    }
    if let Some((_, place)) = ONE_BY_ONE.iter().find(|(held, _)| *held == name)
        && args.get(*place).is_some_and(is_many)
    {
        if let [list @ Node::RangeKind { .. }] = &args[..]
            && let Some(kind) = KINDS.iter().position(|kind| *kind == name)
            && let copy = cells.copy(Copied::Kind(kind), list)
            && copy != *list
        {
            return Some(copy);
        }
        return one_by_one(node, name, *place, single, cells);
    }
    if let Some((_, place)) = AS_TEXT.iter().find(|(held, _)| *held == name)
        && let Some(arg) = args.get_mut(*place)
    {
        keep_digits(arg, cells);
    }
    if let Some((_, places)) = PLACES.iter().find(|(held, _)| *held == name) {
        for place in *places {
            if let Some(arg) = args.get_mut(*place).filter(|arg| !is_many(arg)) {
                as_place(arg, cells);
            }
        }
    }
    if DATES.contains(&name) {
        for arg in &mut *args {
            no_date(arg, cells);
        }
    }
    if NUMBERS_ONLY.contains(&name) {
        for arg in args.iter_mut().filter(|arg| is_many(arg) && !is_range(arg)) {
            let only = "MAP(\"{0}\",LAMBDA(_xl_v,IF(ISNUMBER(_xl_v),_xl_v,IF(ISERROR(_xl_v),_xl_v,\"\"))))";
            *arg = filled(&pattern(only), std::slice::from_ref(arg));
        }
        return None;
    }
    match name {
        "INT" if args.len() == 1 => {
            (!is_whole(&args[0], cells)).then(|| filled(&pattern(WHOLE), args))
        }
        "CONCAT" | "CONCATENATE" | "TEXTJOIN" => joined(args, name, cells),
        "TEXT" if args.len() == 2 => {
            round_for_text(args);
            None
        }
        "FIXED" | "DOLLAR" if !args.is_empty() && !is_many(&args[0]) => {
            let digits = args.get(1).cloned().unwrap_or(Node::NumberKind(2.));
            args[0] = call("ROUND", vec![args[0].clone(), digits]);
            None
        }
        "AND" | "OR" => decided(args, name, cells),
        "LARGE" => {
            // The second for 1.5.
            if let Some(place) = args.get_mut(1).filter(|place| !is_whole(place, cells)) {
                keep(place, cells);
                *place = call("ROUNDUP", vec![place.clone(), Node::NumberKind(0.)]);
            }
            None
        }
        "COUNT" if args.iter().any(|arg| is_many(arg) && !is_range(arg)) => {
            Some(if let [arg] = &args[..] {
                let count = "SUM(MAP(\"{0}\",LAMBDA(_xl_v,IF(ISNUMBER(_xl_v),1,0))))";
                filled(&pattern(count), std::slice::from_ref(arg))
            } else {
                WRONG
            })
        }
        "NPV" => year_by_year(args),
        "INDEX" if single => {
            one_place(args, cells);
            None
        }
        _ => found(args, name, cells).or_else(|| by_criteria(args, name, cells)),
    }
}

/// The values of NPV. The engine left out those that are written in the formula and are no numbers.
fn year_by_year(args: &mut [Node]) -> Option<Node> {
    for arg in args.iter_mut().skip(1) {
        match arg {
            Node::BooleanKind(on) => *arg = Node::NumberKind(f64::from(u8::from(*on))),
            Node::StringKind(text) => {
                let bare = text.trim();
                let number = bare.strip_suffix('%').map_or_else(
                    || bare.parse::<f64>(),
                    |digits| format!("{}e-2", digits.trim_end()).parse(),
                );
                *arg = number
                    .ok()
                    .filter(|number| number.is_finite())
                    .map_or(WRONG, Node::NumberKind);
            }
            // It was nothing. No formula gives that year by year for values that are worked out.
            arg if is_many(arg) && !is_range(arg) => return Some(WRONG),
            _ => {}
        }
    }
    None
}

/// AND or OR, with an error that is behind the value that decides.
fn decided(args: &mut [Node], name: &str, cells: &Cells<'_>) -> Option<Node> {
    let fails: Vec<bool> = args.iter().map(|arg| may_fail(arg, cells)).collect();
    let is_hidden = match &args[..] {
        [] => false,
        [first, ..] => fails.iter().skip(1).any(|fails| *fails) || fails[0] && is_range(first),
    };
    if !is_hidden {
        return None;
    }
    // Each value is worked out once.
    let mut names = Vec::new();
    for ((arg, fails), ix) in args.iter_mut().zip(fails).zip(0..) {
        let is_simple = matches!(arg, Node::RangeKind { .. } | Node::ReferenceKind { .. });
        if fails && !is_simple && !is_many(arg) {
            let name = format!("_xl_o{ix}");
            let value = std::mem::replace(arg, variable(&name));
            names.push((name, value));
        }
    }
    // The engine goes through all values for XOR.
    let all = call("XOR", args.to_vec());
    let name = if name == "AND" { "AND" } else { "OR" };
    let mut out = filled(
        &pattern("LET(_xl_e,\"{0}\",IF(ISERROR(_xl_e),_xl_e,\"{1}\"))"),
        &[all, call(name, args.to_vec())],
    );
    for (name, value) in names.into_iter().rev() {
        let_be(&mut out, name, value);
    }
    Some(out)
}

/// Whether a part of a formula can come to an error.
fn may_fail(node: &Node, cells: &Cells<'_>) -> bool {
    match node {
        Node::RangeKind { .. } => cells.kinds(node).formulas,
        Node::CompareKind { left, right, .. } | Node::OpConcatenateKind { left, right } => {
            may_fail(left, cells) || may_fail(right, cells)
        }
        Node::FunctionKind { args, .. } => {
            let name = function(node);
            let name = name.as_str();
            let passes = ["AND", "IF", "LEN", "LOWER", "NOT", "OR", "TRIM", "UPPER"];
            if passes.contains(&name) {
                args.iter().any(|arg| may_fail(arg, cells))
            } else {
                !NEVER_WRONG.contains(&name)
            }
        }
        Node::EmptyArgKind => false,
        _ => cells.known(node) == Held::Formula,
    }
}

/// Texts that are put together. Numbers have no more digits than they have, and TEXTJOIN leaves out
/// what is an empty text as well.
fn joined(args: &mut Vec<Node>, name: &str, cells: &Cells<'_>) -> Option<Node> {
    let from = if name == "TEXTJOIN" { 2 } else { 0 };
    let leaves_out = name == "TEXTJOIN" && args.get(1).is_some_and(is_on);
    if leaves_out {
        let mut place = 0;
        args.retain(|arg| {
            place += 1;
            place < 3 || !matches!(arg, Node::StringKind(text) if text.is_empty())
        });
        if args.len() == 2 {
            args.push(text(""));
        }
        let is_empty = |arg: &Node| {
            is_range(arg) && {
                let kinds = cells.kinds(arg);
                kinds.formulas || kinds.empty_texts
            }
        };
        let can_copy = |arg: &Node| !is_range(arg) || can_copy(arg);
        let mut values = args.iter().skip(2);
        if values.clone().any(is_empty) && values.all(can_copy) && !is_many(&args[0]) {
            return Some(joined_by_sign(args, cells));
        }
    }
    for arg in args.iter_mut().skip(from) {
        if is_range(arg) {
            *arg = cells.copy(Copied::Kept, arg);
            continue;
        }
        keep_digits(arg, cells);
        let may_be_empty = !is_many(arg) && matches!(cells.known(arg), Held::Formula);
        if leaves_out && may_be_empty && !is_whole(arg, cells) {
            let left_out =
                "LET(_xl_v,\"{0}\",IF(ISTEXT(_xl_v),IF(_xl_v=\"\",$AZ$2000,_xl_v),_xl_v))";
            *arg = filled(&pattern(left_out), std::slice::from_ref(arg));
        }
    }
    None
}

/// TEXTJOIN without what is empty: each text comes with a sign before it, which then becomes what
/// is between them.
fn joined_by_sign(args: &[Node], cells: &Cells<'_>) -> Node {
    let values = args.iter().skip(2).map(|arg| {
        if is_range(arg) {
            return cells.copy(Copied::Joined, arg);
        }
        let mut arg = arg.clone();
        keep_digits(&mut arg, cells);
        let signed = "LET(_xl_v,\"{0}\",IF(_xl_v=\"\",\"\",\"{1}\"&_xl_v))";
        filled(&pattern(signed), &[arg, text(OTHER)])
    });
    let all = call("CONCAT", values.collect());
    let out = "LET(_xl_s,\"{0}\",SUBSTITUTE(MID(_xl_s,2,LEN(_xl_s)),\"{1}\",\"{2}\"))";
    filled(&pattern(out), &[all, text(OTHER), args[0].clone()])
}

/// One of many values.
pub(super) fn each() -> Node {
    Node::NamedVariableKind {
        name: "_xl_v".to_owned(),
        id: None,
    }
}

/// `inside` for [`each`] of the values of `many`.
pub(super) fn for_each(many: Node, inside: Node) -> Node {
    let mut out = pattern("MAP(1,LAMBDA(_xl_v,1))");
    if let Node::FunctionKind { args, .. } = &mut out
        && let [list, Node::LambdaDefKind { body, .. }] = &mut args[..]
    {
        *list = many;
        **body = inside;
    }
    out
}

/// Does a function for each of the many values in one of its places.
fn one_by_one(
    node: &mut Node,
    name: &str,
    place: usize,
    single: bool,
    cells: &Cells<'_>,
) -> Option<Node> {
    let Node::FunctionKind { args, .. } = node else {
        return None;
    };
    let many = std::mem::replace(args.get_mut(place)?, each());
    let inside = replaced(node, name, single, cells).unwrap_or_else(|| node.clone());
    Some(for_each(many, inside))
}

pub(super) fn is_range(node: &Node) -> bool {
    matches!(node, Node::RangeKind { .. })
}

/// How many rows and columns a range has. That is only known where both its ends are counted from
/// the same place, as in all formulas that `Book` spells out.
pub(super) fn size(node: &Node) -> Option<(i32, i32)> {
    match node {
        Node::RangeKind {
            absolute_row1,
            absolute_column1,
            row1,
            column1,
            absolute_row2,
            absolute_column2,
            row2,
            column2,
            ..
        } if absolute_row1 == absolute_row2 && absolute_column1 == absolute_column2 => {
            Some((row2 - row1 + 1, column2 - column1 + 1))
        }
        _ => None,
    }
}

/// Whether a part of a formula comes to more than one value. Of names that is not known.
pub(super) fn is_many(node: &Node) -> bool {
    match node {
        Node::RangeKind { .. } => size(node) != Some((1, 1)),
        Node::ArrayKind(rows) => rows.iter().map(Vec::len).sum::<usize>() > 1,
        Node::FunctionKind { args, .. } => {
            let name = function(node);
            let name = name.as_str();
            MANY.contains(&name)
                || AS_MANY.contains(&name) && args.iter().any(is_many)
                || name == "LET" && args.last().is_some_and(is_many)
        }
        Node::LambdaDefKind { .. }
        | Node::LambdaCallKind { .. }
        | Node::NamedFunctionKind { .. } => false,
        _ => parts(node).into_iter().any(is_many),
    }
}

/// A cell as the range that it is.
pub(super) fn as_range(node: &mut Node) {
    if let Node::ReferenceKind {
        sheet_name,
        sheet_index,
        absolute_row,
        absolute_column,
        row,
        column,
    } = node
    {
        *node = Node::RangeKind {
            sheet_name: sheet_name.take(),
            sheet_index: *sheet_index,
            absolute_row1: *absolute_row,
            absolute_column1: *absolute_column,
            row1: *row,
            column1: *column,
            absolute_row2: *absolute_row,
            absolute_column2: *absolute_column,
            row2: *row,
            column2: *column,
        };
    }
}

/// A range of one cell as that cell.
pub(super) fn as_cell(node: &mut Node) {
    if size(node) != Some((1, 1)) {
        return;
    }
    if let Node::RangeKind {
        sheet_name,
        sheet_index,
        absolute_row1,
        absolute_column1,
        row1,
        column1,
        ..
    } = node
    {
        *node = Node::ReferenceKind {
            sheet_name: sheet_name.take(),
            sheet_index: *sheet_index,
            absolute_row: *absolute_row1,
            absolute_column: *absolute_column1,
            row: *row1,
            column: *column1,
        };
    }
}

/// Has a number that becomes a text be written with no more digits than it has.
fn keep_digits(node: &mut Node, cells: &Cells<'_>) {
    let is_computed = match node {
        Node::ReferenceKind { .. }
        | Node::OpSumKind { .. }
        | Node::OpProductKind { .. }
        | Node::OpPowerKind { .. }
        | Node::UnaryKind { .. }
        | Node::NamedVariableKind { .. } => true,
        Node::FunctionKind { .. } => !TEXTS.contains(&function(node).as_str()),
        _ => false,
    };
    if is_computed && !is_many(node) {
        keep(node, cells);
    }
}

/// Rounds off the last bits of a number, if it may have some.
pub(super) fn keep(node: &mut Node, cells: &Cells<'_>) {
    if !is_whole(node, cells) && cells.known(node) == Held::Formula {
        *node = filled(&pattern(KEPT), std::slice::from_ref(node));
    }
}

/// Has a place that is worked out be read as Excel does.
pub(super) fn as_place(node: &mut Node, cells: &Cells<'_>) {
    if !is_whole(node, cells) && cells.known(node) == Held::Formula {
        *node = filled(&pattern(PLACE), std::slice::from_ref(node));
    }
}

/// Whether a number is a whole one for sure.
pub(super) fn is_whole(node: &Node, cells: &Cells<'_>) -> bool {
    match node {
        Node::FunctionKind { args, .. } => {
            let name = function(node);
            WHOLE_NUMBERS.contains(&&*name)
                || name == "IF"
                    && args.len() == 3
                    && args.iter().skip(1).all(|arg| is_whole(arg, cells))
        }
        Node::OpSumKind { left, right, .. }
        | Node::OpProductKind {
            kind: OpProduct::Times,
            left,
            right,
        } => is_whole(left, cells) && is_whole(right, cells),
        Node::UnaryKind {
            kind: OpUnary::Minus,
            right,
        } => is_whole(right, cells),
        _ => matches!(cells.known(node), Held::Number(number) if number.fract() == 0.),
    }
}

/// Has a text like 1/2/2026 in a cell come to an error where a number is needed: the engine takes
/// the month first, and nobody knows what was meant.
fn no_date(node: &mut Node, cells: &Cells<'_>) {
    let is_date = |text: &str| {
        let parts: Vec<&str> = text.trim().split(['/', '-', '.']).collect();
        let digits = |part: &&str| {
            (1..=4).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
        };
        parts.len() == 3 && parts.iter().all(digits) && parts[0].len() < 3
    };
    if matches!(node, Node::ReferenceKind { .. })
        && matches!(cells.known(node), Held::Text(text) if is_date(text))
    {
        *node = WRONG;
    }
}

/// Whether a value that is written in a formula is TRUE.
pub(super) fn is_on(node: &Node) -> bool {
    match node {
        Node::BooleanKind(on) => *on,
        Node::NumberKind(number) => *number != 0.,
        _ => false,
    }
}

/// Rounds a number before it is written by a format. The engine takes half of a digit to the even
/// one, and not as the cell beside it: 2.675 was "2.67".
fn round_for_text(args: &mut [Node]) {
    let [value, Node::StringKind(format)] = args else {
        return;
    };
    let plain = |c: char| "0#,.% €$£-()".contains(c);
    if is_many(value) || !format.contains(['0', '#']) || !format.chars().all(plain) {
        return;
    }
    let after = format.split_once('.').map_or("", |(_, after)| after);
    // A comma at the end is for thousands.
    let digits = format.trim_end_matches(|c: char| !"0#,".contains(c));
    if digits.ends_with(',') {
        return;
    }
    let decimals = after.chars().filter(|c| matches!(c, '0' | '#')).count();
    let decimals = decimals + if format.contains('%') { 2 } else { 0 };
    let decimals = Node::NumberKind(f64::from(u32::try_from(decimals).unwrap_or(0)));
    let rounded = "LET(_xl_v,\"{0}\",IF(ISNUMBER(_xl_v),ROUND(_xl_v,\"{1}\"),_xl_v))";
    *value = filled(&pattern(rounded), &[value.clone(), decimals]);
}

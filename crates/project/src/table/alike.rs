// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What Excel makes of a formula where the engine makes something else of it.
//!
//! The engine has faults that say nothing: `COUNTIF(A1:A9,"<>Yes")` left out all cells with numbers,
//! and `VLOOKUP` by the nearest value took an empty row below the list. Once it has read a formula,
//! such a part is replaced by one that it works out as Excel does. The formula in the table stays
//! as it was written.
//!
//! `tests/excel.rs` compares with what Excel says. After an update of the engine it also shows what
//! is not needed here any more.

use std::collections::HashMap;
use std::sync::LazyLock;

use ironcalc_base::expressions::parser::Node;
use ironcalc_base::expressions::token::{Error, OpSum};
use parking_lot::Mutex;

use super::criteria::by_criteria;
use super::guarded::{filled, function, parts, parts_mut, read};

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

/// A number with the digits that spreadsheets keep.
const KEPT: &str = "LET(_xl_v,\"{0}\",IF(ISNUMBER(_xl_v),IF(SIGN(_xl_v)=0,0,\
     ROUND(_xl_v,14-INT(LOG10(ABS(_xl_v))))),_xl_v))";
/// 434.99999999999994 is 435, and no less.
const WHOLE: &str =
    "LET(_xl_v,\"{0}\"+0,IF(SIGN(_xl_v)=0,0,INT(ROUND(_xl_v,14-INT(LOG10(ABS(_xl_v)))))))";
/// What is left of two numbers that are the same but for the last bits is nothing, as in a list of
/// differences where COUNTIF looks for those that are not 0. A formula that adds or takes away last
/// comes to this: a result that begins 50 bits behind its last number is 0.
const ADDED: &str = "LET(_xl_a,\"{0}\",_xl_b,\"{1}\",_xl_s,_xl_a+_xl_b,IF(ISNUMBER(_xl_s),\
     IF(SIGN(_xl_s)*SIGN(_xl_b)=0,_xl_s+0,IF(INT(ROUND(LOG(ABS(_xl_s),2),9))<\
     INT(ROUND(LOG(ABS(_xl_b),2),9))-49,0,_xl_s)),_xl_s))";
const TAKEN: &str = "LET(_xl_a,\"{0}\",_xl_b,\"{1}\",_xl_s,_xl_a-_xl_b,IF(ISNUMBER(_xl_s),\
     IF(SIGN(_xl_s)*SIGN(_xl_b)=0,_xl_s+0,IF(INT(ROUND(LOG(ABS(_xl_s),2),9))<\
     INT(ROUND(LOG(ABS(_xl_b),2),9))-49,0,_xl_s)),_xl_s))";
/// Where the last value is that is not more (or not less) than `{0}`, among those of its kind:
/// empty cells are none, nor is a title over numbers.
const NOT_MORE: &str = "LET(_xl_x,\"{0}\",XMATCH(1,(\"{1}\"<=_xl_x)*(\"{1}\"<>\"\")\
     *IF(ISNUMBER(_xl_x),\"{1}\"&\"\"<>\"{1}\",\"{1}\"&\"\"=\"{1}\"),0,-1))";
const NOT_LESS: &str = "LET(_xl_x,\"{0}\",XMATCH(1,(\"{1}\">=_xl_x)*(\"{1}\"<>\"\")\
     *IF(ISNUMBER(_xl_x),\"{1}\"&\"\"<>\"{1}\",\"{1}\"&\"\"=\"{1}\"),0,-1))";
/// A place of 0 is a whole row or column, which one cell has no room for.
const ONE_PLACE: &str = "LET(_xl_p,\"{0}\",IF(_xl_p<1,#VALUE!,_xl_p))";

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
pub(super) fn as_excel(formula: &mut Node) {
    replace(formula, true);
    let next = match &*formula {
        Node::OpSumKind { kind, left, right } if !is_many(left) && !is_many(right) => {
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
fn replace(node: &mut Node, single: bool) {
    let name = function(node);
    let passes = match node {
        Node::FunctionKind { .. } => {
            AS_MANY.contains(&&*name) || ONE_BY_ONE.iter().any(|(held, _)| *held == name)
        }
        Node::LambdaDefKind { .. } | Node::LambdaCallKind { .. } => false,
        _ => true,
    };
    for part in parts_mut(node) {
        replace(part, single && passes);
    }
    match node {
        Node::OpConcatenateKind { left, right } => {
            keep_digits(left);
            keep_digits(right);
        }
        Node::FunctionKind { .. } => {
            if let Some(next) = replaced(node, &name, single) {
                *node = next;
            }
        }
        _ => {}
    }
}

/// What a function becomes, once its values are done.
fn replaced(node: &mut Node, name: &str, single: bool) -> Option<Node> {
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
        return one_by_one(node, name, *place, single);
    }
    if let Some((_, place)) = AS_TEXT.iter().find(|(held, _)| *held == name)
        && let Some(arg) = args.get_mut(*place)
    {
        keep_digits(arg);
    }
    match name {
        "INT" if args.len() == 1 && !matches!(args[0], Node::NumberKind(_)) => {
            Some(filled(&pattern(WHOLE), args))
        }
        "CONCAT" | "CONCATENATE" => {
            args.iter_mut().for_each(keep_digits);
            None
        }
        "TEXTJOIN" => {
            // An empty text that is written in the formula is left out as well.
            if args.get(1).is_some_and(is_on) {
                let mut place = 0;
                args.retain(|arg| {
                    place += 1;
                    place < 3 || !matches!(arg, Node::StringKind(text) if text.is_empty())
                });
                if args.len() == 2 {
                    args.push(text(""));
                }
            }
            args.iter_mut().skip(2).for_each(keep_digits);
            None
        }
        "TEXT" if args.len() == 2 => {
            round_for_text(args);
            None
        }
        "FIXED" | "DOLLAR" if !args.is_empty() && !is_many(&args[0]) => {
            let digits = args.get(1).cloned().unwrap_or(Node::NumberKind(2.));
            args[0] = call("ROUND", vec![args[0].clone(), digits]);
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
        // It was nothing. No formula gives that year by year for values that are worked out.
        "NPV"
            if args
                .iter()
                .skip(1)
                .any(|arg| is_many(arg) && !is_range(arg)) =>
        {
            Some(WRONG)
        }
        _ if NUMBERS_ONLY.contains(&name) => {
            for arg in args.iter_mut().filter(|arg| is_many(arg) && !is_range(arg)) {
                let only = "MAP(\"{0}\",LAMBDA(_xl_v,IF(ISNUMBER(_xl_v),_xl_v,IF(ISERROR(_xl_v),_xl_v,\"\"))))";
                *arg = filled(&pattern(only), std::slice::from_ref(arg));
            }
            None
        }
        "MATCH" | "VLOOKUP" | "HLOOKUP" | "LOOKUP" => found(args, name),
        "INDEX" if single => {
            one_place(args);
            None
        }
        _ => by_criteria(args, name),
    }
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
fn one_by_one(node: &mut Node, name: &str, place: usize, single: bool) -> Option<Node> {
    let Node::FunctionKind { args, .. } = node else {
        return None;
    };
    let many = std::mem::replace(args.get_mut(place)?, each());
    let inside = replaced(node, name, single).unwrap_or_else(|| node.clone());
    Some(for_each(many, inside))
}

fn is_range(node: &Node) -> bool {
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
fn keep_digits(node: &mut Node) {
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
        *node = filled(&pattern(KEPT), std::slice::from_ref(node));
    }
}

/// Whether a value that is written in a formula is TRUE.
fn is_on(node: &Node) -> bool {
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

/// How a list is searched: for the last value that is not more or not less, or for the same one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    NotMore,
    NotLess,
    Same,
}

/// A search in a list. The engine took empty cells for 0, and stopped at any of those that are
/// alike where Excel gives the last.
fn found(args: &mut [Node], name: &str) -> Option<Node> {
    let way = match (name, args.get(if name == "MATCH" { 2 } else { 3 })) {
        ("LOOKUP", _) | (_, None) => Way::NotMore,
        ("MATCH", Some(Node::UnaryKind { .. })) => Way::NotLess,
        ("MATCH", Some(Node::NumberKind(number))) if *number < 0. => Way::NotLess,
        (_, Some(node)) if is_on(node) => Way::NotMore,
        (_, Some(Node::BooleanKind(_) | Node::NumberKind(_) | Node::EmptyArgKind)) => Way::Same,
        // Only the cell that says how has the answer.
        _ => return None,
    };
    let (value, list) = (args.first()?.clone(), args.get(1)?.clone());
    match name {
        "MATCH" => (way != Way::Same).then(|| place_of(&value, list, way)),
        "LOOKUP" => {
            let mut list = list;
            as_range(&mut list);
            let mut results = args.get(2).unwrap_or(&list).clone();
            as_range(&mut results);
            if args.len() == 2
                && let Some((rows, columns)) = size(&list)
            {
                // The longer side is searched, and the other end has the results.
                list = edge(&list, columns <= rows, false)?;
                results = edge(&results, columns <= rows, true)?;
            }
            let is_line = size(&results).is_some_and(|(rows, columns)| rows == 1 || columns == 1);
            is_line.then(|| call("INDEX", vec![results, place_of(&value, list, way)]))
        }
        _ => {
            let other = args.get(2).filter(|other| !is_many(other))?;
            let other = filled(&pattern(ONE_PLACE), std::slice::from_ref(other));
            let upright = name == "VLOOKUP";
            let at = place_of(&value, edge(&list, upright, false)?, way);
            let [row, column] = if upright { [at, other] } else { [other, at] };
            Some(call("INDEX", vec![list, row, column]))
        }
    }
}

/// Where a value is in a list.
fn place_of(value: &Node, list: Node, way: Way) -> Node {
    // Nothing is looked for as 0.
    let value = if matches!(value, Node::ReferenceKind { .. }) {
        filled(
            &pattern("IF(ISBLANK(\"{0}\"),0,\"{0}\")"),
            std::slice::from_ref(value),
        )
    } else {
        value.clone()
    };
    match way {
        Way::NotMore => filled(&pattern(NOT_MORE), &[value, list]),
        Way::NotLess => filled(&pattern(NOT_LESS), &[value, list]),
        Way::Same => call("MATCH", vec![value, list, Node::NumberKind(0.)]),
    }
}

/// The first or the `last` column of a range, or row if it is not `upright`.
fn edge(range: &Node, upright: bool, last: bool) -> Option<Node> {
    size(range)?;
    let mut out = range.clone();
    let Node::RangeKind {
        row1,
        column1,
        row2,
        column2,
        ..
    } = &mut out
    else {
        return None;
    };
    match (upright, last) {
        (true, false) => *column2 = *column1,
        (true, true) => *column1 = *column2,
        (false, false) => *row2 = *row1,
        (false, true) => *row1 = *row2,
    }
    Some(out)
}

/// Has INDEX come to an error, and not to a whole row or column, where the place it gets from a
/// cell is 0 or nothing.
fn one_place(args: &mut [Node]) {
    let Some((rows, columns)) = args.first().and_then(size) else {
        return;
    };
    let many = if args.len() == 2 {
        [rows.max(columns), 1]
    } else {
        [rows, columns]
    };
    for (arg, many) in args.iter_mut().skip(1).zip(many) {
        let is_written = matches!(arg, Node::NumberKind(_) | Node::EmptyArgKind);
        if many > 1 && !is_written && !is_many(arg) {
            *arg = filled(&pattern(ONE_PLACE), std::slice::from_ref(arg));
        }
    }
}

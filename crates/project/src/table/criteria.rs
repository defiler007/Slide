// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! COUNTIF, SUMIFS and the others that go by criteria, as Excel has them: see `alike`.
//!
//! The engine leaves out all that is no text for `<>Yes`, takes an empty text for an empty cell, and
//! goes by the last bits of a number. Which of these a criterion is about says which copy of the
//! range it gets: see `held`.

use std::slice::from_ref;

use ironcalc_base::expressions::parser::Node;

use super::alike::{
    WRONG, as_cell, as_range, call, each, for_each, is_many, is_whole, keep, pattern, size, text,
};
use super::figures::criterion_parts;
use super::formula::is_truth;
use super::guarded::filled;
use super::held::{Cells, Copied, Held};

/// Whether a criterion that begins with `<>` is about a text. A cell that is always empty tells:
/// for the engine no such criterion fits it.
const NOT_A_TEXT: &str = "AND(LEN(\"{0}\")>2,COUNTIF($AZ$2000:$AZ$2000,\"{0}\")=0)";
/// The same where it may begin with anything.
const IS_NOT_A_TEXT: &str = "AND(LEFT(\"{0}\",2)=\"<>\",LEN(\"{0}\")>2,\
     COUNTIF($AZ$2000:$AZ$2000,\"{0}\")=0)";
/// A criterion that is a text as a whole, such as `>=m` in a cell: the engine takes `>=` and `<=`
/// the wrong way around for texts.
const TURNED: &str = "IF(ISTEXT(\"{0}\"),IF(ISERROR(VALUE(MID(\"{0}\",3,LEN(\"{0}\")))),\
     IF(LEFT(\"{0}\",2)=\">=\",\"<=\"&MID(\"{0}\",3,LEN(\"{0}\")),IF(LEFT(\"{0}\",2)=\"<=\",\
     \">=\"&MID(\"{0}\",3,LEN(\"{0}\")),\"{0}\")),\"{0}\"),\"{1}\")";
const IS_EMPTY: &str = "\"{0}\"=\"\"";
const IS_TEXT: &str = "ISERROR(VALUE(\"{0}\"))";

/// A range with the criterion for it.
type Pair = [Node; 2];

pub(super) fn by_criteria(args: &[Node], name: &str, cells: &Cells<'_>) -> Option<Node> {
    let (name, alone) = match name {
        "COUNTIF" => ("COUNTIFS", true),
        "COUNTIFS" => ("COUNTIFS", false),
        "SUMIF" => ("SUMIFS", true),
        "SUMIFS" => ("SUMIFS", false),
        "AVERAGEIF" => ("AVERAGEIFS", true),
        "AVERAGEIFS" => ("AVERAGEIFS", false),
        "MAXIFS" => ("MAXIFS", false),
        "MINIFS" => ("MINIFS", false),
        _ => return None,
    };
    let (mut of, pairs) = match (name, alone) {
        ("COUNTIFS", _) => (None, args.to_vec()),
        (_, true) => {
            let of = args.get(2).or_else(|| args.first())?.clone();
            (Some(of), args.iter().take(2).cloned().collect())
        }
        (_, false) => (args.first().cloned(), args.get(1..)?.to_vec()),
    };
    if pairs.is_empty() || pairs.len() % 2 != 0 {
        return None;
    }
    let mut pairs: Vec<Pair> = pairs
        .chunks(2)
        .map(|pair| [pair[0].clone(), pair[1].clone()])
        .collect();
    for [range, criterion] in &mut pairs {
        as_range(range);
        as_cell(criterion);
    }
    if let Some(of) = &mut of {
        as_range(of);
        if alone {
            as_large_as(of, &pairs[0][0]);
        }
    }
    // Excel takes no ranges that are not alike. The engine went on beside the smaller one.
    let sizes = of.iter().chain(pairs.iter().map(|[range, _]| range));
    let mut sizes = sizes.filter_map(size);
    if let Some(first) = sizes.next()
        && sizes.any(|other| other != first)
    {
        return Some(WRONG);
    }
    let many: Vec<usize> = (0..pairs.len())
        .filter(|ix| is_many(&pairs[*ix][1]))
        .collect();
    let criteria = match many[..] {
        [] => None,
        [at] => Some(std::mem::replace(&mut pairs[at][1], each())),
        _ => return Some(WRONG),
    };
    let pairs = pairs.iter().flat_map(|pair| fitting(pair, cells));
    let one = call(name, of.into_iter().chain(pairs).collect());
    Some(match criteria {
        Some(criteria) => for_each(criteria, one),
        None => one,
    })
}

/// A range and its criterion as the engine has to get them, so that it finds the cells that Excel
/// does.
fn fitting([range, criterion]: &Pair, cells: &Cells<'_>) -> Pair {
    match written(criterion, cells) {
        Some(Node::StringKind(text)) => by_text(&text, range, cells),
        Some(criterion) => [cells.copy(Copied::Kept, range), criterion],
        None => by_result(range, criterion, cells),
    }
}

/// One pair or the other, by what the formula at `what` says of a value.
fn either(what: &'static str, value: &Node, first: &Pair, second: &Pair) -> Pair {
    [0, 1].map(|ix| {
        let (first, second) = (&first[ix], &second[ix]);
        if first == second {
            return first.clone();
        }
        let what = filled(&pattern(what), from_ref(value));
        // A criterion can be an error, which finds that.
        let what = call("IFERROR", vec![what, Node::BooleanKind(false)]);
        call("IF", vec![what, first.clone(), second.clone()])
    })
}

/// [`fitting`] for a criterion that is not known before it is worked out.
fn by_result(range: &Node, criterion: &Node, cells: &Cells<'_>) -> Pair {
    let kept = |criterion: Node| [cells.copy(Copied::Kept, range), criterion];
    let other_text = || [cells.copy(Copied::Texts, range), criterion.clone()];
    let rounded = |value: &Node| {
        let mut value = value.clone();
        keep(&mut value, cells);
        value
    };
    let with = |sign: &str, value: Node| filled(&pattern("\"{0}\"&\"{1}\""), &[text(sign), value]);
    if let Node::OpConcatenateKind { left, right: value } = criterion
        && let Node::StringKind(sign) = &**left
        && !sign.is_empty()
        && criterion_parts(sign).1.is_empty()
    {
        let next = kept(with(sign, rounded(value)));
        return match sign.as_str() {
            _ if is_whole(value, cells) => next,
            "=" => {
                let nothing = [cells.copy(Copied::Nothing, range), text("=")];
                either(IS_EMPTY, value, &nothing, &next)
            }
            "<>" => either(NOT_A_TEXT, criterion, &other_text(), &next),
            // The engine takes them the wrong way around for texts.
            ">=" | "<=" => {
                let turned = if sign == ">=" { "<=" } else { ">=" };
                let turned = kept(with(turned, (**value).clone()));
                either(IS_TEXT, value, &turned, &next)
            }
            _ => next,
        };
    }
    match begins_with(criterion) {
        Some(text) if text.starts_with("<>") && !text.contains(['*', '?']) => either(
            NOT_A_TEXT,
            criterion,
            &other_text(),
            &kept(criterion.clone()),
        ),
        Some(_) => kept(criterion.clone()),
        None if is_whole(criterion, cells) => kept(criterion.clone()),
        None => {
            let values = [criterion.clone(), rounded(criterion)];
            let next = kept(filled(&pattern(TURNED), &values));
            let [list, next] = either(IS_NOT_A_TEXT, criterion, &other_text(), &next);
            // A criterion that only says `=`.
            let what = filled(
                &pattern("IFERROR(\"{0}\"=\"=\",FALSE)"),
                from_ref(criterion),
            );
            let nothing = cells.copy(Copied::Nothing, range);
            let list = if nothing == list {
                list
            } else {
                call("IF", vec![what, nothing, list])
            };
            [list, next]
        }
    }
}

/// What is written at the begin of a text that is put together.
fn begins_with(node: &Node) -> Option<&str> {
    match node {
        Node::OpConcatenateKind { left, .. } => match &**left {
            Node::StringKind(text) if !text.is_empty() => Some(text),
            left => begins_with(left),
        },
        _ => None,
    }
}

/// A criterion that is all written, in the formula and in cells.
fn written(criterion: &Node, cells: &Cells<'_>) -> Option<Node> {
    if let Node::OpConcatenateKind { left, right } = criterion {
        let mut out = String::new();
        for part in [left, right] {
            match written(part, cells)? {
                Node::StringKind(text) => out.push_str(&text),
                Node::NumberKind(number) => out.push_str(&number.to_string()),
                Node::BooleanKind(on) => out.push_str(if on { "TRUE" } else { "FALSE" }),
                // A cell with nothing.
                _ => {}
            }
        }
        return Some(text(&out));
    }
    match cells.known(criterion) {
        Held::Number(number) => Some(Node::NumberKind(number)),
        Held::Text(held) => Some(text(held)),
        Held::Truth(on) => Some(Node::BooleanKind(on)),
        Held::Nothing => Some(criterion.clone()),
        Held::Formula => None,
    }
}

/// [`fitting`] for a text that is known.
fn by_text(criterion: &str, range: &Node, cells: &Cells<'_>) -> Pair {
    let criterion = criterion_read(criterion);
    let (sign, rest) = criterion_parts(&criterion);
    let pair = |what: Copied| [cells.copy(what, range), text(&criterion)];
    let is_number = rest.parse::<f64>().is_ok_and(f64::is_finite);
    if sign == "=" && rest.is_empty() {
        return pair(Copied::Nothing);
    }
    if sign != "<>"
        || rest.is_empty()
        || is_number
        || is_truth(&rest.to_uppercase())
        || rest.contains(['*', '?'])
    {
        return pair(Copied::Kept);
    }
    if !rest.starts_with('#') && !rest.contains(|c: char| c.is_ascii_digit()) {
        return pair(Copied::Texts);
    }
    // It may be a date for the engine, or an error.
    let (other, kept) = (pair(Copied::Texts), pair(Copied::Kept));
    either(NOT_A_TEXT, &text(&criterion), &other, &kept)
}

/// Has the range that is added up go as far as the one with the criterion.
fn as_large_as(of: &mut Node, range: &Node) {
    let (Some((rows, columns)), Some(_)) = (size(range), size(of)) else {
        return;
    };
    if let Node::RangeKind {
        row1,
        column1,
        row2,
        column2,
        ..
    } = of
    {
        *row2 = *row1 + rows - 1;
        *column2 = *column1 + columns - 1;
    }
}

/// A criterion as the engine reads it: it knows no `5%` and no spaces, and takes `>=` and `<=` with
/// a text the wrong way around.
fn criterion_read(written: &str) -> String {
    let (sign, rest) = criterion_parts(written);
    let bare = rest.trim();
    let number = |text: &str| text.parse::<f64>().ok().filter(|number| number.is_finite());
    if number(bare).is_some() {
        return format!("{sign}{bare}");
    }
    let hundredth = bare.strip_suffix('%').map(str::trim_end);
    if let Some(number) = hundredth.and_then(|digits| number(&format!("{digits}e-2"))) {
        return format!("{sign}{number}");
    }
    let is_date = bare.len() == 10 && bare.split('-').count() == 3;
    let other = match sign {
        ">=" => "<=",
        "<=" => ">=",
        sign => sign,
    };
    if rest.is_empty() || is_date {
        written.to_owned()
    } else {
        format!("{other}{rest}")
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! MATCH, VLOOKUP, XLOOKUP and the others that find a value in a list, as Excel has them: see
//! `alike`.

use ironcalc_base::expressions::parser::Node;

use super::alike::{as_place, as_range, call, is_many, is_on, is_range, is_whole, pattern, size};
use super::guarded::{filled, let_be, variable};
use super::held::{Cells, Copied, Held, KINDS};

/// A place of 0 is a whole row or column, which one cell has no room for.
const ONE_PLACE: &str = "LET(_xl_p,\"{0}\",IF(_xl_p<1,#VALUE!,_xl_p))";

/// How a list is searched: for the last value that is not more or not less, or for the same one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    NotMore,
    NotLess,
    Same,
}

/// A search in a list. The engine took empty cells for 0, and stopped at any of those that are
/// alike where Excel gives the last.
pub(super) fn found(args: &mut [Node], name: &str, cells: &Cells<'_>) -> Option<Node> {
    if matches!(name, "XLOOKUP" | "XMATCH") {
        return found_by_way(args, name, cells);
    }
    if !matches!(name, "HLOOKUP" | "LOOKUP" | "MATCH" | "VLOOKUP") {
        return None;
    }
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
        "MATCH" => Some(place_of(&value, &list, way, cells)),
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
            let place = || place_of(&value, &list, way, cells);
            is_line.then(|| call("INDEX", vec![results, place()]))
        }
        _ => {
            let mut other = args.get(2).filter(|other| !is_many(other))?.clone();
            only_place(&mut other, cells);
            let upright = name == "VLOOKUP";
            let at = place_of(&value, &edge(&list, upright, false)?, way, cells);
            let [row, column] = if upright { [at, other] } else { [other, at] };
            Some(call("INDEX", vec![list, row, column]))
        }
    }
}

/// Where a value is in a list.
fn place_of(value: &Node, list: &Node, way: Way, cells: &Cells<'_>) -> Node {
    // Nothing is looked for as 0.
    let value =
        if matches!(value, Node::ReferenceKind { .. }) && cells.known(value) == Held::Nothing {
            Node::NumberKind(0.)
        } else {
            value.clone()
        };
    if way != Way::Same && is_computed(&value, cells) {
        let mut out = place_of(&variable("_xl_x"), list, way, cells);
        let_be(&mut out, "_xl_x".to_owned(), value);
        return out;
    }
    let one = Node::NumberKind(1.);
    match way {
        Way::Same => call("MATCH", vec![value, list.clone(), Node::NumberKind(0.)]),
        Way::NotMore => {
            let nearest = nearest(&value, list, Way::NotMore, cells);
            let Some((numbers, before)) = cells.rising(list) else {
                return nearest;
            };
            // In a list that is in order the engine is fast.
            let quick = call("MATCH", vec![value.clone(), numbers, one]);
            let quick = filled(
                &pattern("\"{0}\"+\"{1}\""),
                &[quick, Node::NumberKind(f64::from(before))],
            );
            match cells.known(&value) {
                Held::Number(_) => quick,
                Held::Formula => filled(
                    &pattern("IF(ISNUMBER(\"{0}\"),\"{1}\",\"{2}\")"),
                    &[value, quick, nearest],
                ),
                _ => nearest,
            }
        }
        Way::NotLess => nearest(&value, list, way, cells),
    }
}

/// Whether a value has to be worked out, which is done once then.
fn is_computed(value: &Node, cells: &Cells<'_>) -> bool {
    let is_simple = matches!(
        value,
        Node::ReferenceKind { .. } | Node::NamedVariableKind { .. }
    );
    !is_simple && cells.known(value) == Held::Formula
}

/// Where the last one is that is not more, or not less, than a value, among those of the same kind:
/// empty cells are none, nor is a title over numbers.
fn nearest(value: &Node, list: &Node, way: Way, cells: &Cells<'_>) -> Node {
    let below = way != Way::NotLess;
    let (numbers, texts) = if below {
        (Copied::NumbersBelow, Copied::TextsBelow)
    } else {
        (Copied::NumbersAbove, Copied::TextsAbove)
    };
    let place = |what: Copied| {
        let found = if below {
            "XMATCH(TRUE,\"{1}\"<=\"{0}\",0,-1)"
        } else {
            "XMATCH(TRUE,\"{1}\">=\"{0}\",0,-1)"
        };
        filled(&pattern(found), &[value.clone(), cells.copy(what, list)])
    };
    match cells.known(value) {
        Held::Number(_) => place(numbers),
        Held::Text(_) => place(texts),
        Held::Formula if is_whole(value, cells) => place(numbers),
        Held::Formula | Held::Truth(_) | Held::Nothing => {
            // TRUE and FALSE.
            let kind = KINDS.iter().position(|kind| *kind == "ISLOGICAL");
            let truths = cells.copy(Copied::Kind(kind.unwrap_or_default()), list);
            let found = if below {
                "XMATCH(1,(\"{1}\"=TRUE)*(\"{2}\"<=\"{0}\"),0,-1)"
            } else {
                "XMATCH(1,(\"{1}\"=TRUE)*(\"{2}\">=\"{0}\"),0,-1)"
            };
            let other = filled(&pattern(found), &[value.clone(), truths, list.clone()]);
            filled(
                &pattern("IF(ISNUMBER(\"{0}\"),\"{1}\",IF(ISTEXT(\"{0}\"),\"{2}\",\"{3}\"))"),
                &[value.clone(), place(numbers), place(texts), other],
            )
        }
    }
}

/// XLOOKUP and XMATCH. The engine took an empty cell of the list for 0, for an empty text and for
/// FALSE.
fn found_by_way(args: &mut [Node], name: &str, cells: &Cells<'_>) -> Option<Node> {
    let ways = if name == "XMATCH" { 2 } else { 4 };
    let way = |place: usize| match args.get(place) {
        None | Some(Node::EmptyArgKind) => Some(0.),
        Some(node) => match cells.known(node) {
            Held::Number(number) => Some(number),
            _ => None,
        },
    };
    let (mode, direction) = (way(ways)?, way(ways + 1)?);
    let [value, list, ..] = args else {
        return None;
    };
    if !matches!(mode, -1. | 0. | 1.) || direction.abs() > 1. || !is_range(list) || is_many(value) {
        return None;
    }
    if matches!(value, Node::ReferenceKind { .. }) && cells.known(value) == Held::Nothing {
        // It finds the first cell with nothing, which comes after all others.
        if mode < 0. && !cells.kinds(list).nothing {
            *value = Node::BooleanKind(true);
        } else {
            *list = cells.copy(Copied::Nothing, list);
            if let Some(mode) = args.get_mut(ways) {
                *mode = Node::NumberKind(0.);
            }
        }
        return None;
    }
    let list_for = |value: &Node| {
        if mode != 0. {
            return cells.copy(Copied::Last, list);
        }
        let is_sure = match cells.known(value) {
            Held::Number(number) => number != 0.,
            Held::Text(text) => !text.is_empty(),
            Held::Truth(on) => on,
            Held::Nothing | Held::Formula => false,
        };
        if is_sure {
            list.clone()
        } else {
            cells.copy(Copied::Filled, list)
        }
    };
    if !is_computed(value, cells) {
        *list = list_for(value);
        return None;
    }
    let bound = variable("_xl_x");
    let next = list_for(&bound);
    let given = std::mem::replace(value, bound);
    *list = next;
    let name = if name == "XMATCH" {
        "XMATCH"
    } else {
        "XLOOKUP"
    };
    let mut out = call(name, args.to_vec());
    let_be(&mut out, "_xl_x".to_owned(), given);
    Some(out)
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

/// Has a place come to an error where it is none.
fn only_place(node: &mut Node, cells: &Cells<'_>) {
    if matches!(cells.known(node), Held::Number(number) if number >= 1.) {
        return;
    }
    as_place(node, cells);
    *node = filled(&pattern(ONE_PLACE), std::slice::from_ref(node));
}

/// Has INDEX come to an error, and not to a whole row or column, where the place it gets from a
/// cell is 0 or nothing.
pub(super) fn one_place(args: &mut [Node], cells: &Cells<'_>) {
    let size = args.first().and_then(size);
    let many = match size {
        Some((rows, columns)) if args.len() == 2 => [rows.max(columns), 1],
        Some((rows, columns)) => [rows, columns],
        None => [1, 1],
    };
    for (arg, many) in args.iter_mut().skip(1).zip(many) {
        let is_written = matches!(arg, Node::NumberKind(_) | Node::EmptyArgKind);
        if is_written || is_many(arg) {
            continue;
        }
        if many > 1 {
            only_place(arg, cells);
        } else {
            as_place(arg, cells);
        }
    }
}

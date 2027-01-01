// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! COUNTIF, SUMIFS and the others that go by criteria, as Excel has them: see `alike`.

use ironcalc_base::expressions::parser::Node;

use super::alike::{WRONG, as_cell, as_range, call, each, for_each, is_many, pattern, size, text};
use super::figures::criterion_parts;
use super::guarded::filled;

/// Whether a criterion that begins with `<>` is about a text. A cell that is always empty tells:
/// for the engine no such criterion fits it.
const NOT_A_TEXT: &str = "AND(LEN(\"{0}\")>2,COUNTIF($AZ$2000:$AZ$2000,\"{0}\")=0)";

/// How the functions that go by criteria are done with pairs of a range and a criterion.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Count,
    Sum,
    Average,
    Most(&'static str),
}

/// More criteria with `<>` than this nobody writes, and each makes the formula three times as long.
const MOST_NOTS: usize = 3;

pub(super) fn by_criteria(args: &[Node], name: &str) -> Option<Node> {
    let (sort, alone) = match name {
        "COUNTIF" => (Sort::Count, true),
        "COUNTIFS" => (Sort::Count, false),
        "SUMIF" => (Sort::Sum, true),
        "SUMIFS" => (Sort::Sum, false),
        "AVERAGEIF" => (Sort::Average, true),
        "AVERAGEIFS" => (Sort::Average, false),
        "MAXIFS" => (Sort::Most("MAXIFS"), false),
        "MINIFS" => (Sort::Most("MINIFS"), false),
        _ => return None,
    };
    let (mut of, pairs) = match (sort, alone) {
        (Sort::Count, _) => (None, args.to_vec()),
        (_, true) => {
            let of = args.get(2).or_else(|| args.first())?.clone();
            (Some(of), args.iter().take(2).cloned().collect())
        }
        (_, false) => (args.first().cloned(), args.get(1..)?.to_vec()),
    };
    if pairs.is_empty() || pairs.len() % 2 != 0 {
        return None;
    }
    let mut pairs: Vec<[Node; 2]> = pairs
        .chunks(2)
        .map(|pair| [pair[0].clone(), pair[1].clone()])
        .collect();
    for [range, criterion] in &mut pairs {
        as_range(range);
        as_cell(criterion);
        if let Node::StringKind(written) = criterion {
            *written = criterion_read(written);
        }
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
    match many[..] {
        [] => {}
        [at] => {
            let criteria = std::mem::replace(&mut pairs[at][1], each());
            let inside = with_criteria(sort, of.as_ref(), &pairs);
            return Some(for_each(criteria, inside));
        }
        _ => return Some(WRONG),
    }
    Some(with_criteria(sort, of.as_ref(), &pairs))
}

fn with_criteria(sort: Sort, of: Option<&Node>, pairs: &[[Node; 2]]) -> Node {
    let nots = pairs.iter().filter(|[_, criterion]| may_be_not(criterion));
    let nots = nots.count();
    let simple = |name: &'static str| {
        let all = pairs.iter().flatten();
        call(name, of.into_iter().chain(all).cloned().collect())
    };
    if nots == 0 || nots > MOST_NOTS {
        return match sort {
            Sort::Count => simple("COUNTIFS"),
            Sort::Sum => simple("SUMIFS"),
            Sort::Average => simple("AVERAGEIFS"),
            Sort::Most(name) => simple(name),
        };
    }
    match (sort, of) {
        (Sort::Count, _) | (_, None) => apart("COUNTIFS", None, pairs),
        (Sort::Sum, Some(of)) => apart("SUMIFS", Some(of), pairs),
        (Sort::Average, Some(of)) => {
            let sum = apart("SUMIFS", Some(of), pairs);
            // Only numbers count.
            let number = [of.clone(), text(">=-1E300")];
            let pairs: Vec<_> = pairs.iter().cloned().chain([number]).collect();
            let count = apart("COUNTIFS", None, &pairs);
            filled(&pattern("\"{0}\"/\"{1}\""), &[sum, count])
        }
        (Sort::Most(name), Some(of)) => most(name, of, pairs),
    }
}

/// Whether a criterion may say that a text is not to be there.
fn may_be_not(criterion: &Node) -> bool {
    match criterion {
        Node::StringKind(text) => text.strip_prefix("<>").is_some_and(|rest| {
            !rest.is_empty()
                && !rest.parse::<f64>().is_ok_and(f64::is_finite)
                && !rest.contains(['*', '?'])
        }),
        Node::OpConcatenateKind { left, .. } => match &**left {
            Node::StringKind(text) => text.starts_with("<>"),
            left => may_be_not(left),
        },
        _ => false,
    }
}

/// A criterion that is not taken apart again.
fn done(criterion: &Node) -> Node {
    filled(
        &pattern("IF(TRUE,\"{0}\")"),
        std::slice::from_ref(criterion),
    )
}

/// Takes the first criterion that says so apart: the engine leaves out all that is no text for
/// `<>Yes`. To those with another text it adds what is no text. What is both is a text of more
/// lines, and counts once.
fn apart(name: &'static str, of: Option<&Node>, pairs: &[[Node; 2]]) -> Node {
    let Some(at) = pairs
        .iter()
        .position(|[_, criterion]| may_be_not(criterion))
    else {
        let all = pairs.iter().flatten();
        return call(name, of.into_iter().chain(all).cloned().collect());
    };
    let [range, criterion] = &pairs[at];
    let no_text = || [range.clone(), text("<>*")];
    let with = |here: Vec<[Node; 2]>| {
        let mut next = pairs[..at].to_vec();
        next.extend(here);
        next.extend_from_slice(&pairs[at + 1..]);
        apart(name, of, &next)
    };
    let other = [range.clone(), done(criterion)];
    let pattern = pattern("\"{0}\"+IF(\"{1}\",\"{2}\"-\"{3}\",0)");
    let is_text = filled(
        &super::alike::pattern(NOT_A_TEXT),
        std::slice::from_ref(criterion),
    );
    filled(
        &pattern,
        &[
            with(vec![other.clone()]),
            is_text,
            with(vec![no_text()]),
            with(vec![other, no_text()]),
        ],
    )
}

/// The largest or the smallest number: of those with another text, and of those beside what is no
/// text. Where there is none it is 0.
fn most(name: &'static str, of: &Node, pairs: &[[Node; 2]]) -> Node {
    let Some(at) = pairs
        .iter()
        .position(|[_, criterion]| may_be_not(criterion))
    else {
        let all = pairs.iter().flatten();
        return call(name, std::iter::once(of).chain(all).cloned().collect());
    };
    let criterion = pairs[at][1].clone();
    let with = |criterion: Node| {
        let mut next = pairs.to_vec();
        next[at][1] = criterion;
        let counted = [of.clone(), text(">=-1E300")];
        let all: Vec<_> = next.iter().cloned().chain([counted]).collect();
        (most(name, of, &next), most_count(&all))
    };
    let (texts, many_texts) = with(done(&criterion));
    let (others, many_others) = with(text("<>*"));
    let is_text = filled(&pattern(NOT_A_TEXT), &[criterion]);
    let both = call(
        if name == "MAXIFS" { "MAX" } else { "MIN" },
        vec![texts.clone(), others.clone()],
    );
    filled(
        &pattern("IF(\"{0}\",IF(\"{1}\"*\"{2}\">0,\"{3}\",\"{4}\"+\"{5}\"),\"{4}\")"),
        &[is_text, many_texts, many_others, both, texts, others],
    )
}

fn most_count(pairs: &[[Node; 2]]) -> Node {
    apart("COUNTIFS", None, pairs)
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

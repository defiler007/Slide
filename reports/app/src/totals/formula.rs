// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The text of a total such as `=SUM(ABOVE)`, as `WordCraft` has to get it.
//!
//! `WordCraft` knows formulas as an English Word writes them. Word itself writes them as the
//! computer writes numbers: in Greece it is `=SUM(A1;B1)`, `=A1*1,24` and `\# "#.##0,00"`.

use reports_cells::NumberStyle;
use wordcraft_engine::cmd::table_formula::split_switch;

/// The functions that count all numbers they get.
const LISTS: [&str; 6] = ["AVERAGE", "COUNT", "MAX", "MIN", "PRODUCT", "SUM"];
/// The words that are no name of a bookmark.
const WORDS: [&str; 6] = ["ABOVE", "BELOW", "LEFT", "RIGHT", "TRUE", "FALSE"];

/// A piece of a formula.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Piece<'a> {
    /// A function, a cell, a direction or a bookmark.
    Name(&'a str),
    /// A number with all its signs. A comma between two digits is in it, whatever it means.
    Number(&'a str),
    Other(char),
}

pub(super) fn pieces(formula: &str) -> Vec<Piece<'_>> {
    let is_digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let mut out = Vec::new();
    let mut rest = formula;
    while let Some(c) = rest.chars().next() {
        let is_name = |c: char| c.is_alphanumeric() || c == '_';
        let length = if c.is_ascii_digit() || c == '.' && is_digit(rest.chars().nth(1)) {
            let mut before = None;
            let end = rest.char_indices().find(|(at, c)| {
                let after = rest[at + c.len_utf8()..].chars().next();
                let is_in = c.is_ascii_digit()
                    || matches!(c, '.' | ',') && is_digit(after) && (is_digit(before) || *c == '.')
                    || *c == '.' && is_digit(before);
                before = Some(*c);
                !is_in
            });
            let end = end.map_or(rest.len(), |(at, _)| at);
            out.push(Piece::Number(&rest[..end]));
            end
        } else if is_name(c) {
            let end = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
            out.push(Piece::Name(&rest[..end]));
            end
        } else {
            out.push(Piece::Other(c));
            c.len_utf8()
        };
        rest = &rest[length..];
    }
    out
}

/// The name of the function whose values each piece is among, if it is in one. What is in other
/// brackets is in none.
fn functions<'a>(pieces: &[Piece<'a>]) -> Vec<Option<&'a str>> {
    let mut open: Vec<Option<&str>> = Vec::new();
    let mut before = None;
    let mut out = Vec::new();
    for piece in pieces {
        if *piece == Piece::Other(')') {
            open.pop();
        }
        out.push(open.last().copied().flatten());
        match piece {
            Piece::Other('(') => open.push(before.take()),
            Piece::Other(c) if c.is_whitespace() => {}
            Piece::Name(name) => before = Some(name),
            _ => before = None,
        }
    }
    out
}

/// Whether `groups` are the digits of one number in groups of three.
fn are_groups(groups: &[&str]) -> bool {
    let (Some(first), true) = (groups.first(), groups.len() > 1) else {
        return false;
    };
    (1..=3).contains(&first.len())
        && !first.starts_with('0')
        && groups[1..].iter().all(|group| group.len() == 3)
}

/// The number `text` with a point and no groups, if it can mean only one. `is_apart` tells that a
/// comma may be between two numbers, and `is_comma` that decimals come after one here.
fn number(text: &str, is_apart: bool, is_comma: bool, has_semicolon: bool) -> Option<String> {
    let points: Vec<&str> = text.split('.').collect();
    if !text.contains(',') {
        if points.len() > 2 {
            return are_groups(&points).then(|| points.concat());
        }
        // 1.240 is as many thousands or as few decimals.
        return match (are_groups(&points), has_semicolon, is_comma) {
            (true, true, _) => Some(points.concat()),
            (true, false, true) => None,
            _ => Some(text.to_owned()),
        };
    }
    if is_apart {
        let is_point = |part: &str| {
            let parts: Vec<&str> = part.split('.').collect();
            parts.len() == 2 && !are_groups(&parts)
        };
        let is_english = !is_comma || text.split(',').any(is_point);
        return is_english.then(|| text.to_owned());
    }
    let commas: Vec<&str> = text.split(',').collect();
    if text.contains('.') {
        // The last of them is before the decimals.
        let is_last_comma = text.rfind(',') > text.rfind('.');
        let (whole, after) = text.rsplit_once(if is_last_comma { ',' } else { '.' })?;
        let groups: Vec<&str> = whole.split(if is_last_comma { '.' } else { ',' }).collect();
        return are_groups(&groups).then(|| format!("{}.{after}", groups.concat()));
    }
    if commas.len() > 2 {
        return are_groups(&commas).then(|| commas.concat());
    }
    let is_clear = is_comma || has_semicolon || !are_groups(&commas);
    is_clear.then(|| commas.join("."))
}

/// The parts of a picture such as `#,##0.00` in which a sign is between two digits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Signs {
    /// Decimals come after a point, or there are none.
    English,
    /// Decimals come after a comma.
    Comma,
}

/// What the signs in one part of a picture mean. `None` if it can be both.
fn signs(part: &str, is_comma: bool) -> Option<Signs> {
    let is_digit = |c: char| matches!(c, '0' | '#' | 'x');
    let runs: Vec<&str> = part.split(|c| !is_digit(c)).collect();
    let found: Vec<char> = part.chars().filter(|c| matches!(c, '.' | ',')).collect();
    let (Some(first), Some(last)) = (found.first(), found.last()) else {
        return Some(Signs::English);
    };
    let of = |is_decimal: bool| {
        if (*last == ',') == is_decimal {
            Signs::Comma
        } else {
            Signs::English
        }
    };
    if first != last {
        return Some(of(true));
    }
    if found.len() > 1 {
        return Some(of(false));
    }
    if part.contains(char::is_whitespace) {
        return Some(of(true));
    }
    match *runs.last()? {
        "##0" | "#00" => Some(of(false)),
        end if end.len() != 3 => Some(of(true)),
        // 0,000 is a number with three decimals, or one of four digits.
        _ if is_comma => None,
        _ => Some(Signs::English),
    }
}

/// The picture of a number as an English Word has it.
fn picture(text: &str, is_comma: bool) -> Option<String> {
    let all: Vec<char> = text.chars().collect();
    let mut is_text = false;
    // Without what is in quotation marks.
    let bare: Vec<char> = all
        .iter()
        .map(|c| {
            is_text ^= *c == '\'';
            if is_text { '\'' } else { *c }
        })
        .collect();
    let is_digit = |ix: Option<usize>| {
        let c = ix.and_then(|ix| bare.get(ix));
        c.is_some_and(|c| matches!(c, '0' | '#' | 'x'))
    };
    let is_sign = |ix: usize| {
        let is_known = matches!(bare[ix], '.' | ',') || bare[ix].is_whitespace();
        is_known && is_digit(ix.checked_sub(1)) && is_digit(Some(ix + 1))
    };
    let mut out = String::new();
    let mut begin = 0;
    while begin < all.len() {
        // A number, with the signs in it.
        let is_part = |ix: usize| is_digit(Some(ix)) || is_sign(ix);
        let mut end = begin;
        while end < all.len() && is_part(end) {
            end += 1;
        }
        if end == begin {
            out.push(all[begin]);
            begin += 1;
            continue;
        }
        let part: String = bare[begin..end].iter().collect();
        let signs = signs(&part, is_comma)?;
        out.extend(part.chars().map(|c| match (c, signs) {
            (c, _) if c.is_whitespace() => ',',
            ('.', Signs::Comma) => ',',
            (',', Signs::Comma) => '.',
            (c, _) => c,
        }));
        begin = end;
    }
    Some(out)
}

/// The formula `instr` as `WordCraft` reads it, if it can mean only one thing where numbers are
/// written in `style`.
pub(super) fn read(instr: &str, style: &NumberStyle) -> Option<String> {
    let is_comma = style.decimal == ',';
    let (formula, switch) = split_switch(instr);
    let has_semicolon = formula.contains(';');
    let pieces = pieces(formula);
    let mut out = String::new();
    for (piece, function) in pieces.iter().zip(functions(&pieces)) {
        match piece {
            Piece::Name(name) => out.push_str(name),
            Piece::Other(';') => out.push(','),
            Piece::Other(c) => out.push(*c),
            Piece::Number(text) => {
                let is_apart = function.is_some() && !has_semicolon;
                out.push_str(&number(text, is_apart, is_comma, has_semicolon)?);
            }
        }
    }
    let Some(switch) = switch else {
        return Some(out);
    };
    out.push(' ');
    let Some((before, after)) = switch.split_once("\\#") else {
        return Some(out + switch);
    };
    let gap = after.len() - after.trim_start().len();
    let (gap, after) = after.split_at(gap);
    let (begin, end) = if let Some(quoted) = after.strip_prefix('"') {
        (1, 1 + quoted.find('"').unwrap_or(quoted.len()))
    } else {
        (0, after.find(char::is_whitespace).unwrap_or(after.len()))
    };
    let shown = picture(&after[begin..end], is_comma)?;
    let (mark, rest) = (&after[..begin], &after[end..]);
    Some(format!("{out}{before}\\#{gap}{mark}{shown}{rest}"))
}

/// The cells that a formula names one by one, and all others that it may read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Names<'a> {
    /// A cell by its row and column, and whether nothing in it is as good as a 0 there.
    pub(super) cells: Vec<(&'a str, (usize, usize), bool)>,
    /// From and to where a range goes.
    pub(super) ranges: Vec<[(usize, usize); 2]>,
    pub(super) bookmarks: Vec<&'a str>,
}

/// What the formula `code` names.
pub(super) fn names(code: &str) -> Names<'_> {
    let pieces = pieces(split_switch(code).0);
    let functions = functions(&pieces);
    let solid: Vec<(Piece<'_>, Option<&str>)> = pieces
        .iter()
        .copied()
        .zip(functions)
        .filter(|(piece, _)| !matches!(piece, Piece::Other(c) if c.is_whitespace()))
        .collect();
    let at = |ix: Option<usize>| ix.and_then(|ix| solid.get(ix)).map(|(piece, _)| *piece);
    let mut out = Names::default();
    for (ix, (piece, function)) in solid.iter().enumerate() {
        let Piece::Name(name) = piece else {
            continue;
        };
        let (before, after) = (at(ix.checked_sub(1)), at(Some(ix + 1)));
        let is_word = WORDS.iter().any(|word| name.eq_ignore_ascii_case(word));
        if is_word || after == Some(Piece::Other('(')) {
            continue;
        }
        let Some(cell) = cell(name) else {
            out.bookmarks.push(name);
            continue;
        };
        if before == Some(Piece::Other(':')) {
            continue;
        }
        if after == Some(Piece::Other(':'))
            && let Some(Piece::Name(other)) = at(Some(ix + 2))
            && let Some(other) = self::cell(other)
        {
            let from = (cell.0.min(other.0), cell.1.min(other.1));
            let to = (cell.0.max(other.0), cell.1.max(other.1));
            out.ranges.push([from, to]);
            continue;
        }
        let is_list = function.is_some_and(|function| {
            let mut lists = LISTS.iter().filter(|list| **list != "SUM");
            lists.any(|list| function.eq_ignore_ascii_case(list))
        });
        let is_asked = function.is_some_and(|name| name.eq_ignore_ascii_case("DEFINED"));
        out.cells.push((name, cell, !is_list && !is_asked));
    }
    out
}

/// The row and the column that `B4` or `R4C2` names, from 0.
fn cell(name: &str) -> Option<(usize, usize)> {
    let name = name.to_ascii_uppercase();
    let number = |text: &str| -> Option<usize> {
        let is_number = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| text.parse::<usize>().ok()?.checked_sub(1))?
    };
    if let Some((row, column)) = name.strip_prefix('R').and_then(|rest| rest.split_once('C'))
        && let (Some(row), Some(column)) = (number(row), number(column))
    {
        return Some((row, column));
    }
    let digits = name.find(|c: char| !c.is_ascii_uppercase())?;
    let (letters, digits) = name.split_at(digits);
    if letters.is_empty() || letters.len() > 2 {
        return None;
    }
    let column = letters
        .bytes()
        .fold(0, |sum, b| sum * 26 + usize::from(b - b'A') + 1);
    Some((number(digits)?, column - 1))
}

/// `code` with each name that `other` knows better written as it says.
pub(super) fn replaced(code: &str, other: impl Fn(&str) -> Option<String>) -> String {
    let (formula, switch) = split_switch(code);
    let pieces = pieces(formula);
    let mut out = String::new();
    for (ix, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Name(name) => {
                // The ends of a range belong together.
                let is_beside = |ix: Option<usize>| {
                    ix.and_then(|ix| pieces.get(ix)) == Some(&Piece::Other(':'))
                };
                let is_free = !is_beside(ix.checked_sub(1)) && !is_beside(Some(ix + 1));
                let new = is_free.then(|| other(name)).flatten();
                out.push_str(new.as_deref().unwrap_or(name));
            }
            Piece::Number(text) => out.push_str(text),
            Piece::Other(c) => out.push(*c),
        }
    }
    if let Some(switch) = switch {
        out.push(' ');
        out.push_str(switch);
    }
    out
}

#[cfg(test)]
mod tests {
    use reports_cells::DateOrder;

    use super::*;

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

    #[test]
    fn a_formula_is_read_by_what_it_can_only_mean() {
        // What is written, and what it is where decimals come after a comma and after a point.
        for (written, greek, english) in [
            ("=SUM(ABOVE)", Some("=SUM(ABOVE)"), Some("=SUM(ABOVE)")),
            ("=SUM(A1;A2)", Some("=SUM(A1,A2)"), Some("=SUM(A1,A2)")),
            ("=SUM(A1,A2)", Some("=SUM(A1,A2)"), Some("=SUM(A1,A2)")),
            ("=ROUND(A1,2)", Some("=ROUND(A1,2)"), Some("=ROUND(A1,2)")),
            (
                "=ROUND(A1*1,24;2)",
                Some("=ROUND(A1*1.24,2)"),
                Some("=ROUND(A1*1.24,2)"),
            ),
            ("=A1*1,24", Some("=A1*1.24"), Some("=A1*1.24")),
            ("=A1*1.24", Some("=A1*1.24"), Some("=A1*1.24")),
            ("=A1*0.125", Some("=A1*0.125"), Some("=A1*0.125")),
            ("=(A1+1,5)*2", Some("=(A1+1.5)*2"), Some("=(A1+1.5)*2")),
            ("=A1*1,240", Some("=A1*1.240"), None),
            ("=A1*1.240", None, Some("=A1*1.240")),
            ("=A1+1.234,5", Some("=A1+1234.5"), Some("=A1+1234.5")),
            ("=A1+1,234.5", Some("=A1+1234.5"), Some("=A1+1234.5")),
            ("=A1+1.234.567", Some("=A1+1234567"), Some("=A1+1234567")),
            ("=SUM(A1*1,24)", None, Some("=SUM(A1*1,24)")),
            ("=SUM(1,5)", None, Some("=SUM(1,5)")),
            ("=SUM(1, 5)", Some("=SUM(1, 5)"), Some("=SUM(1, 5)")),
            ("=SUM(1.5,2)", Some("=SUM(1.5,2)"), Some("=SUM(1.5,2)")),
            (
                "=SUM(A1;1.240)",
                Some("=SUM(A1,1240)"),
                Some("=SUM(A1,1240)"),
            ),
            (
                "=MAX((1,5);A1)",
                Some("=MAX((1.5),A1)"),
                Some("=MAX((1.5),A1)"),
            ),
        ] {
            assert_eq!(read(written, &GREEK).as_deref(), greek, "{written}");
            assert_eq!(read(written, &ENGLISH).as_deref(), english, "{written}");
        }
    }

    #[test]
    fn a_picture_is_read_by_what_it_can_only_mean() {
        for (written, greek, english) in [
            ("0,00", Some("0.00"), Some("0.00")),
            ("0.00", Some("0.00"), Some("0.00")),
            ("#.##0,00", Some("#,##0.00"), Some("#,##0.00")),
            ("#,##0.00", Some("#,##0.00"), Some("#,##0.00")),
            ("# ##0,00", Some("#,##0.00"), Some("#,##0.00")),
            ("#,##0", Some("#,##0"), Some("#,##0")),
            ("#.##0", Some("#,##0"), Some("#,##0")),
            ("0.000", None, Some("0.000")),
            ("0,000", None, Some("0,000")),
            (
                "#.##0,00 €;(#.##0,00 €)",
                Some("#,##0.00 €;(#,##0.00 €)"),
                Some("#,##0.00 €;(#,##0.00 €)"),
            ),
            ("'a. 0,0' 0", Some("'a. 0,0' 0"), Some("'a. 0,0' 0")),
        ] {
            let whole = |text: &str| format!("=SUM(ABOVE) \\# \"{text}\" \\* MERGEFORMAT");
            let now = read(&whole(written), &GREEK);
            assert_eq!(now, greek.map(whole), "{written}");
            let now = read(&whole(written), &ENGLISH);
            assert_eq!(now, english.map(whole), "{written}");
        }
        let bare = "=A1 \\# #.##0,00 \\* Upper";
        let now = read(bare, &GREEK);
        assert_eq!(now.as_deref(), Some("=A1 \\# #,##0.00 \\* Upper"));
    }

    #[test]
    fn the_names_in_a_formula_are_told_apart() {
        let names = names("=ROUND(a1 * Fee, 2) + SUM(B2 : R3C1, LEFT, C1) + MAX(A2,1) \\* Upper");
        let cells = [
            ("a1", (0, 0), true),
            ("C1", (0, 2), true),
            ("A2", (1, 0), false),
        ];
        assert_eq!(names.cells, cells);
        assert_eq!(names.ranges, [[(1, 0), (2, 1)]]);
        assert_eq!(names.bookmarks, ["Fee"]);
        let new = replaced("=SUM(ABOVE)+A1+SUM(A1:A1) \\# 0", |name| {
            (name == "A1" || name == "ABOVE").then(|| "7".to_owned())
        });
        assert_eq!(new, "=SUM(7)+7+SUM(A1:A1) \\# 0");
    }
}

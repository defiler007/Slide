// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The parts of a formula as it is typed, whether it is finished or not, to tell what each of them
//! comes to.

use std::ops::Range;

use super::NumberStyle;

/// How deep parts are looked for within each other. What is deeper stands for itself.
const DEEPEST: usize = 64;
/// How tight a sign before a value holds it.
const SIGN: u8 = 6;

/// A word, number or sign of a formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// Where it is in the text, in bytes.
    pub at: Range<usize>,
    /// The smallest part of the formula that it makes sense in: a function with all it is given for
    /// the function's name, both sides for a `+`, and itself for a number or a cell.
    pub part: Range<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Value,
    /// A word before a bracket.
    Function,
    Open,
    Close,
    Between,
    Percent,
    /// Between two values, or before one.
    Sign(u8),
    Other,
}

/// The parts of the formula `typed`, in order. Spaces are left out.
#[must_use]
pub fn outline(typed: &str, style: &NumberStyle) -> Vec<Token> {
    let start = typed.len() - typed.trim_start().len();
    let whole = start..typed.trim_end().len();
    let mut out = Vec::new();
    let mut from = 0;
    if typed[start..].starts_with('=') {
        from = start + 1;
        out.push(Token {
            at: start..from,
            part: whole,
        });
    }
    let words = words(typed, from, style);
    let mut reader = Reader {
        parts: words.iter().map(|(at, _)| at.clone()).collect(),
        words: &words,
        ix: 0,
    };
    while reader.ix < words.len() {
        // What is left over, such as a bracket that was never opened, stands for itself.
        if reader.value(0, 0).is_none() {
            reader.ix += 1;
        }
    }
    let parts = reader.parts;
    let tokens = words.iter().zip(parts);
    out.extend(tokens.map(|((at, _), part)| Token {
        at: at.clone(),
        part,
    }));
    out
}

struct Reader<'a> {
    words: &'a [(Range<usize>, Kind)],
    parts: Vec<Range<usize>>,
    ix: usize,
}

impl Reader<'_> {
    fn kind(&self) -> Option<Kind> {
        self.words.get(self.ix).map(|(_, kind)| *kind)
    }

    /// Reads a value with all that is tied to it at least as `tight`, and says where it is.
    fn value(&mut self, tight: u8, depth: usize) -> Option<Range<usize>> {
        if depth > DEEPEST {
            return None;
        }
        let at = self.ix;
        let mut part = self.words.get(at)?.0.clone();
        match self.kind()? {
            Kind::Value => self.ix += 1,
            Kind::Sign(_) => {
                self.ix += 1;
                if let Some(value) = self.value(SIGN, depth + 1) {
                    part.end = value.end;
                }
                self.parts[at] = part.clone();
            }
            Kind::Function => {
                self.ix += 1;
                part.end = self.brackets(depth);
                self.parts[at] = part.clone();
                for (word, held) in self.words[at..self.ix].iter().zip(&mut self.parts[at..]) {
                    // Its brackets and what is between its values are the function too.
                    let own = matches!(word.1, Kind::Open | Kind::Close | Kind::Between);
                    if own && *held == word.0 {
                        *held = part.clone();
                    }
                }
            }
            Kind::Open => {
                part.end = self.brackets(depth);
                for (word, held) in self.words[at..self.ix].iter().zip(&mut self.parts[at..]) {
                    let own = matches!(word.1, Kind::Open | Kind::Close | Kind::Between);
                    if own && *held == word.0 {
                        *held = part.clone();
                    }
                }
            }
            Kind::Close | Kind::Between | Kind::Percent | Kind::Other => return None,
        }
        loop {
            let at = self.ix;
            match self.kind() {
                Some(Kind::Percent) => {
                    part.end = self.words[at].0.end;
                    self.ix += 1;
                }
                Some(Kind::Sign(ties)) if ties > tight => {
                    self.ix += 1;
                    part.end = match self.value(ties, depth + 1) {
                        Some(value) => value.end,
                        None => self.words[at].0.end,
                    };
                }
                _ => return Some(part),
            }
            self.parts[at] = part.clone();
        }
    }

    /// Reads from an opening bracket to the one that closes it, and says where that ends.
    fn brackets(&mut self, depth: usize) -> usize {
        let mut end = self.words[self.ix].0.end;
        self.ix += 1;
        while let Some(kind) = self.kind() {
            if kind == Kind::Close {
                end = self.words[self.ix].0.end;
                self.ix += 1;
                break;
            }
            if self.value(0, depth + 1).is_none() {
                self.ix += 1;
            }
            end = self.words[self.ix - 1].0.end;
        }
        end
    }
}

/// The words, numbers and signs of `typed`, from the byte `from` on.
fn words(typed: &str, from: usize, style: &NumberStyle) -> Vec<(Range<usize>, Kind)> {
    let mut out = Vec::new();
    let mut at = from;
    while let Some(c) = typed[at..].chars().next() {
        let rest = &typed[at..];
        let digit = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
        let point = c == '.' || c == style.decimal;
        let (long, kind) = match c {
            c if c.is_whitespace() => {
                at += c.len_utf8();
                continue;
            }
            '"' => (quoted(rest, '"'), Kind::Value),
            '\'' | '[' => (reference(rest), Kind::Value),
            c if c.is_ascii_digit() || (point && digit(&rest[c.len_utf8()..])) => {
                if reference(rest) > number(rest, style) && rest[..reference(rest)].contains('!') {
                    // A step's code can begin with a digit.
                    (reference(rest), Kind::Value)
                } else {
                    (number(rest, style), Kind::Value)
                }
            }
            c if is_word(c) => {
                let long = reference(rest);
                let opens = rest[long..].trim_start().starts_with('(');
                (long, if opens { Kind::Function } else { Kind::Value })
            }
            '(' | '{' => (1, Kind::Open),
            ')' | '}' => (1, Kind::Close),
            ';' | ',' => (1, Kind::Between),
            '%' => (1, Kind::Percent),
            '<' | '>' => {
                let two = ["<=", ">=", "<>"].iter().any(|sign| rest.starts_with(sign));
                (if two { 2 } else { 1 }, Kind::Sign(1))
            }
            '=' => (1, Kind::Sign(1)),
            '&' => (1, Kind::Sign(2)),
            '+' | '-' => (1, Kind::Sign(3)),
            '*' | '/' => (1, Kind::Sign(4)),
            '^' => (1, Kind::Sign(5)),
            c => (c.len_utf8(), Kind::Other),
        };
        out.push((at..at + long, kind));
        at += long;
    }
    out
}

const fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$') || !c.is_ascii()
}

/// How long the text between two of `mark` is, with them. Two of them together are one of the text.
fn quoted(text: &str, mark: char) -> usize {
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((at, c)) = chars.next() {
        if c != mark {
            continue;
        }
        if chars.peek().is_some_and(|(_, next)| *next == mark) {
            chars.next();
        } else {
            return at + mark.len_utf8();
        }
    }
    text.len()
}

/// How long a number is.
fn number(text: &str, style: &NumberStyle) -> usize {
    let digits = |from: usize| {
        let rest = text[from..].find(|c: char| !c.is_ascii_digit());
        rest.map_or(text.len(), |long| from + long)
    };
    let mut end = digits(0);
    if let Some(after) = text[end..].strip_prefix(['.', style.decimal])
        && after.starts_with(|c: char| c.is_ascii_digit())
    {
        end = digits(text.len() - after.len());
    }
    if let Some(after) = text[end..].strip_prefix(['e', 'E']) {
        let sign = usize::from(after.starts_with(['+', '-']));
        if after[sign..].starts_with(|c: char| c.is_ascii_digit()) {
            end = digits(end + 1 + sign);
        }
    }
    end
}

/// How long the name of a cell, or of cells up to another one, is, with that of its table. For any
/// other word it is the word.
fn reference(text: &str) -> usize {
    let word = |from: usize| {
        let rest = text[from..].find(|c: char| !is_word(c));
        rest.map_or(text.len(), |long| from + long)
    };
    let mut end = 0;
    if text.starts_with('\'') {
        end = quoted(text, '\'');
    } else if let Some(sign) = text.find('!') {
        // A code without quotation marks can have signs such as `-` in it only if a table is
        // called that; `A1-B!C1` is more likely two cells.
        let name = &text[..sign];
        let plain = name.strip_prefix('[').map_or(name, |name| {
            name.split_once(']').map_or(name, |(_, code)| code)
        });
        if plain.chars().all(is_word) {
            end = sign;
        }
    }
    if text[end..].starts_with('!') {
        end += 1;
    }
    end = word(end);
    if let Some(next) = text[end..].strip_prefix(':')
        && next.starts_with(is_word)
    {
        end = word(end + 1);
    }
    // At least the sign it begins with, or nothing would be read.
    end.max(1)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test may stop at the first thing")]

    use super::*;

    /// The part that each word and sign stands for.
    fn parts(typed: &str, decimal: char) -> Vec<(&str, &str)> {
        let style = NumberStyle {
            decimal,
            ..NumberStyle::default()
        };
        let tokens = outline(typed, &style).into_iter();
        tokens
            .map(|token| (&typed[token.at], &typed[token.part]))
            .collect()
    }

    #[test]
    fn each_word_stands_for_the_part_it_is_in() {
        assert_eq!(
            parts("=SUM(A1:A3, 2)*'T-1'!B1 + 5%", '.'),
            [
                ("=", "=SUM(A1:A3, 2)*'T-1'!B1 + 5%"),
                ("SUM", "SUM(A1:A3, 2)"),
                ("(", "SUM(A1:A3, 2)"),
                ("A1:A3", "A1:A3"),
                (",", "SUM(A1:A3, 2)"),
                ("2", "2"),
                (")", "SUM(A1:A3, 2)"),
                ("*", "SUM(A1:A3, 2)*'T-1'!B1"),
                ("'T-1'!B1", "'T-1'!B1"),
                ("+", "SUM(A1:A3, 2)*'T-1'!B1 + 5%"),
                ("5", "5"),
                ("%", "5%"),
            ]
        );
        assert_eq!(
            parts("=1,5+(2-3-x!ANSWER)", ',')[1..],
            [
                ("1,5", "1,5"),
                ("+", "1,5+(2-3-x!ANSWER)"),
                ("(", "(2-3-x!ANSWER)"),
                ("2", "2"),
                ("-", "2-3"),
                ("3", "3"),
                ("-", "2-3-x!ANSWER"),
                ("x!ANSWER", "x!ANSWER"),
                (")", "(2-3-x!ANSWER)"),
            ]
        );
        assert_eq!(
            parts("=IF(A1>=2;\"a;b\";-1)", ',')[1],
            ("IF", "IF(A1>=2;\"a;b\";-1)")
        );
        assert_eq!(parts("=[Plan 1]A!B2*2", '.')[1].0, "[Plan 1]A!B2");
    }

    #[test]
    fn a_decimal_mark_may_be_a_long_letter() {
        let found = parts("=1\u{66B}5+2", '\u{66B}');
        assert_eq!(found[1], ("1\u{66B}5", "1\u{66B}5"));
    }

    #[test]
    fn any_text_is_read_to_its_end() {
        let ends = [
            "", "=", "=SUM(", "=A1+", "=)", "=\"a", "='x", "=(((", "=[", "=é%%", "=;;", "=!",
        ];
        for text in ends {
            for token in outline(text, &NumberStyle::default()) {
                assert!(!token.at.is_empty(), "{text}");
                assert!(token.part.start <= token.at.start, "{text}");
                assert!(token.part.end >= token.at.end, "{text}");
            }
        }
        let deep = format!("={}1{}", "(".repeat(5000), ")".repeat(5000));
        assert_eq!(outline(&deep, &NumberStyle::default()).len(), 10_002);
        // Whatever it is, no word is lost and each lies in its part.
        let signs: Vec<char> = "=A1b(){};,.:!'\"[]%+-*/^&<> é€$_#3".chars().collect();
        let mut seed = 7_usize;
        for _ in 0..5000 {
            let mut text = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                text.push(signs[(seed >> 33) % signs.len()]);
            }
            let mut at = 0;
            for token in outline(&text, &NumberStyle::default()) {
                assert!(text[at..token.at.start].trim().is_empty(), "{text}");
                at = token.at.end;
                assert!(token.part.contains(&token.at.start), "{text}");
                assert!(text.get(token.part).is_some(), "{text}");
            }
            assert!(text[at..].trim().is_empty(), "{text}");
        }
    }
}

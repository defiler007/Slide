// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Numbers, dates and texts in cells.
//!
//! The people of a project may write numbers in different ways, so a file has them in one:
//! `1234.5`, `5%`, `2026-12-31`. What looks like one of these and is a text starts with `'`.

use super::{Fault, is_truth};
use serde::{Deserialize, Serialize};

/// How numbers and dates are written: by the people of a project, or by the one at this computer.
#[cfg_attr(
    windows,
    expect(
        clippy::unsafe_derive_deserialize,
        reason = "asking Windows needs no sound fields"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NumberStyle {
    /// Before the decimals.
    pub decimal: char,
    /// Between groups of three digits.
    pub group: char,
    /// What comes first in a date.
    pub order: DateOrder,
    /// Between day, month and year.
    pub date: char,
}

/// The order of day, month and year.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateOrder {
    /// 31/12/2026.
    DayMonthYear,
    /// 12/31/2026.
    MonthDayYear,
    /// 2026/12/31.
    YearMonthDay,
}

impl Default for NumberStyle {
    fn default() -> Self {
        Self {
            decimal: '.',
            group: ',',
            order: DateOrder::DayMonthYear,
            date: '/',
        }
    }
}

/// A style from a file, if numbers and dates can be told by it.
pub(crate) fn sound_style<'de, D>(from: D) -> Result<Option<NumberStyle>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let style = Option::<NumberStyle>::deserialize(from)?;
    Ok(style.filter(NumberStyle::is_sound))
}

impl NumberStyle {
    /// Whether everyone can write like this. The regional settings of Windows take any signs.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        matches!(self.decimal, '.' | ',')
            && self.group != self.decimal
            && (matches!(self.group, '.' | ',' | '\'' | '’') || self.group.is_whitespace())
            && matches!(self.date, '/' | '.' | '-')
    }

    /// A number and a date, to show what it is like.
    #[must_use]
    pub fn sample(&self) -> String {
        format!("{}  {}", self.sample_number(), self.sample_date())
    }

    /// A number, as in [`Self::sample`].
    #[must_use]
    pub fn sample_number(&self) -> String {
        self.number(1234.5, Shape::Number(2))
    }

    /// A date, as in [`Self::sample`].
    #[must_use]
    pub fn sample_date(&self) -> String {
        self.date_text(2026, 12, 31)
    }

    /// As the regional settings of Windows have it. Elsewhere it is as by default.
    #[must_use]
    pub fn of_system() -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::Globalization::{
                GetLocaleInfoEx, LOCALE_SDATE, LOCALE_SDECIMAL, LOCALE_SSHORTDATE, LOCALE_STHOUSAND,
            };
            let read = |what| {
                let mut buf = [0u16; 80];
                // SAFETY: a null locale name is the user's locale; `buf` is a valid out buffer.
                let n =
                    unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), what, Some(&mut buf)) };
                let n = usize::try_from(n).ok().filter(|&n| n > 1)?;
                Some(String::from_utf16_lossy(&buf[..n - 1]))
            };
            let first = |what| read(what)?.chars().next();
            Self::of_marks(
                first(LOCALE_SDECIMAL),
                first(LOCALE_STHOUSAND),
                first(LOCALE_SDATE),
                read(LOCALE_SSHORTDATE).as_deref(),
            )
        }
        #[cfg(not(windows))]
        Self::default()
    }

    /// From the marks of the regional settings and their short date pattern. What isn't known is as
    /// by default.
    #[cfg(any(windows, test))]
    pub(super) fn of_marks(
        decimal: Option<char>,
        group: Option<char>,
        date: Option<char>,
        pattern: Option<&str>,
    ) -> Self {
        let default = Self::default();
        let decimal = decimal.unwrap_or(default.decimal);
        // The two have to be told apart.
        let other = if decimal == ',' { '.' } else { ',' };
        let first =
            pattern.and_then(|pattern| pattern.chars().find(|c| matches!(c, 'd' | 'M' | 'y')));
        Self {
            decimal,
            group: group.filter(|group| *group != decimal).unwrap_or(other),
            order: match first {
                Some('M') => DateOrder::MonthDayYear,
                Some('y') => DateOrder::YearMonthDay,
                _ => DateOrder::DayMonthYear,
            },
            date: date.unwrap_or(default.date),
        }
    }
}

/// How the numbers of a cell are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// As they are.
    General,
    /// With this many decimals, in groups of three digits.
    Number(u8),
    /// In hundredths, with this many decimals.
    Percent(u8),
    /// As a date.
    Date,
    /// Not as numbers: every entry is a text.
    Text,
}

impl Shape {
    /// Whether only a number or date fits.
    #[must_use]
    pub const fn is_number(self) -> bool {
        matches!(self, Self::Number(_) | Self::Percent(_) | Self::Date)
    }
}

/// What a cell comes to.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Figure {
    /// Nothing.
    #[default]
    Empty,
    /// A text.
    Text(String),
    /// A number. Dates are the days since 30 December 1899, as spreadsheets have them.
    Number(f64, Shape),
    /// A formula without a result.
    Fault(Fault),
}

fn answered_number(text: &str) -> Option<Figure> {
    let is_money = |c: char| c.is_whitespace() || "€$£¥".contains(c);
    let text = text.trim_matches(is_money);
    // Books write what is less than nothing in brackets.
    let inner = text
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'));
    let (text, less) = match (inner, text.strip_prefix(['-', '\u{2212}'])) {
        (Some(inner), _) => (inner, "-"),
        (None, Some(rest)) => (rest, "-"),
        (None, None) => (text.strip_prefix('+').unwrap_or(text), ""),
    };
    let (text, percent) = match text.trim_matches(is_money).strip_suffix('%') {
        Some(rest) => (rest, "%"),
        None => (text, ""),
    };
    let text = text.trim_matches(is_money);
    let marks: Vec<(usize, char)> = text
        .char_indices()
        .filter(|(_, c)| matches!(c, '.' | ','))
        .collect();
    let last = marks.last().copied();
    let whole = |at: usize| (1..=3).contains(&at) && !text.starts_with('0');
    let decimals = last.filter(|(at, last)| {
        let mixed = marks.iter().any(|(_, mark)| mark != last);
        let many = marks.iter().filter(|(_, mark)| mark == last).count() > 1;
        // Nobody writes thousands of percent: 4.125% has decimals.
        let thousands = text.len() - at == 4 && whole(*at) && percent.is_empty();
        !many && (mixed || !thousands)
    });
    let (before, after) =
        decimals.map_or((text, None), |(at, _)| (&text[..at], Some(&text[at + 1..])));
    let is_group = |c: char| matches!(c, '.' | ',' | '\'' | '’') || c.is_whitespace();
    let mut groups = before.split(is_group);
    let first = groups.next()?;
    let mut digits = first.to_owned();
    let mut grouped = false;
    for group in groups {
        if group.len() != 3 {
            return None;
        }
        grouped = true;
        digits.push_str(group);
    }
    let all_digits = |text: &str| text.bytes().all(|c| c.is_ascii_digit());
    let after = after.unwrap_or_default();
    if (grouped && !(1..=3).contains(&first.len()))
        || digits.len() + after.len() == 0
        || !all_digits(&digits)
        || !all_digits(after)
    {
        return None;
    }
    let digits = if digits.is_empty() { "0" } else { &digits };
    let point = if after.is_empty() { "" } else { "." };
    let read = Figure::read(&format!("{less}{digits}{point}{after}{percent}"));
    matches!(read, Figure::Number(..)).then_some(read)
}

/// The most digits that a number keeps.
const DIGITS: usize = 15;

impl Figure {
    /// What was written as the answer of a step without a table: a number if it reads as one, else
    /// a text. Nobody knows how the one who wrote it writes numbers, and it has to be the same for
    /// all: with both signs in it the last is before the decimals, and one alone is that too unless
    /// three digits follow, as in `1,500`, and it is no percentage.
    #[must_use]
    pub fn answered(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self::Empty;
        }
        if iso_date(text).is_some() {
            return Self::read(text);
        }
        answered_number(text).unwrap_or_else(|| Self::Text(text.to_owned()))
    }

    /// As [`Self::answered`], where everyone writes like `style`. Only what makes no sense like that
    /// is read as well as it can be.
    #[must_use]
    pub fn answered_in(text: &str, style: Option<&NumberStyle>) -> Self {
        let own = text.trim();
        let Some(style) = style.filter(|_| !own.starts_with(['=', '\''])) else {
            return Self::answered(text);
        };
        match Self::read(&style.stored(&own.replace('¥', ""), None)) {
            Self::Text(_) | Self::Empty | Self::Fault(_) => Self::answered(text),
            number @ Self::Number(..) => number,
        }
    }

    /// The answer `text` of a project that writes numbers as in `was`, as it is to be written where
    /// they are as in `next`, for it to stay the same number. `None` if it stays as it is, is no
    /// number, or cannot be written there.
    #[must_use]
    pub fn answer_rewritten(
        text: &str,
        was: Option<&NumberStyle>,
        next: Option<&NumberStyle>,
    ) -> Option<String> {
        let figure = Self::answered_in(text, was);
        let Self::Number(number, shape) = figure else {
            return None;
        };
        let is_same = |text: &str| Self::answered_in(text, next) == figure;
        let styled = was
            .zip(next)
            .and_then(|(was, next)| was.rewritten(text, next));
        if let Some(styled) = styled.filter(|text| is_same(text)) {
            return (styled != text).then_some(styled);
        }
        if is_same(text) {
            None
        } else {
            // Without what parts thousands everyone reads the same.
            let is_digit = |c: char| c.is_ascii_digit();
            let (first, last) = (text.find(is_digit)?, text.rfind(is_digit)?);
            let hundredths = if matches!(shape, Shape::Percent(_)) {
                100.
            } else {
                1.
            };
            let point = next.map_or('.', |next| next.decimal).to_string();
            let digits = plain(number.abs() * hundredths).replace('.', &point);
            let out = format!("{}{digits}{}", &text[..first], &text[last + 1..]);
            is_same(&out).then_some(out)
        }
    }

    /// What is stored in a cell.
    #[must_use]
    pub fn read(stored: &str) -> Self {
        if stored.trim().is_empty() {
            return Self::Empty;
        }
        if let Some(text) = stored.strip_prefix('\'') {
            return Self::Text(text.to_owned());
        }
        if let Some((year, month, day)) = iso_date(stored) {
            return Self::Number(days(year, month, day), Shape::Date);
        }
        let (digits, percent) = match stored.strip_suffix('%') {
            Some(digits) => (digits, true),
            None => (stored, false),
        };
        match digits.parse::<f64>() {
            Ok(number) if is_plain_number(digits) => {
                if percent {
                    let decimals = digits.split_once('.').map_or(0, |(_, after)| after.len());
                    let decimals = u8::try_from(decimals).unwrap_or(u8::MAX);
                    // Divided as written, so that 5% is as exact as 0.05.
                    let number = format!("{digits}e-2").parse().unwrap_or(number / 100.);
                    Self::Number(number, Shape::Percent(decimals))
                } else {
                    Self::Number(number, Shape::General)
                }
            }
            _ => Self::Text(stored.to_owned()),
        }
    }

    /// How it is shown in a cell that asks for `shape`.
    #[must_use]
    pub fn shown(&self, shape: Option<Shape>, style: &NumberStyle) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Text(text) => text.clone(),
            Self::Fault(fault) => fault.sign().to_owned(),
            Self::Number(number, own) => {
                let shape = match shape {
                    None | Some(Shape::General | Shape::Text) => *own,
                    Some(shape) => shape,
                };
                style.number(*number, shape)
            }
        }
    }
}

/// Whether `text` is a number as it is stored: without needless zeros in front, which a code such
/// as 007 has, and with no more digits than are kept.
fn is_plain_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, after) = digits.split_once('.').unwrap_or((digits, "0"));
    let all = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    all(whole)
        && all(after)
        && (whole == "0" || !whole.starts_with('0'))
        && kept_digits(whole, if digits.contains('.') { after } else { "" }) <= DIGITS
}

/// How many digits of a number count: zeros in front of it say only how small it is.
fn kept_digits(whole: &str, after: &str) -> usize {
    let mut digits = whole.bytes().chain(after.bytes()).peekable();
    while digits.next_if_eq(&b'0').is_some() {}
    digits.count()
}

/// Days from 30 December 1899 to a date.
fn days(year: i32, month: u32, day: u32) -> f64 {
    // Days from 1 March 0000, by a year that starts in March.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let whole = 365 * year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let within = (153 * month + 2) / 5 + day;
    f64::from(whole) + f64::from(within) - 693_900.
}

/// The date that is `number` days after 30 December 1899, if there is one.
fn date_of(number: f64) -> Option<(i32, u32, u32)> {
    // The years 1900 to 9999.
    if !(1. ..2_958_466.).contains(&number) {
        return None;
    }
    let mut left = number.floor() + 693_899.;
    let mut year = 0_i32;
    for (span, years) in [(146_097., 400), (36_524., 100), (1_461., 4), (365., 1)] {
        // The last day of a leap year belongs to it.
        let most: f64 = if years == 100 || years == 1 {
            3.
        } else {
            f64::MAX
        };
        let count = (left / span).floor().min(most);
        left -= count * span;
        year += years * whole(count);
    }
    let day = u32::try_from(whole(left)).ok()?;
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (year, month) = if month < 10 {
        (year, month + 3)
    } else {
        (year + 1, month - 9)
    };
    Some((year, month, date))
}

/// A number without decimals that is known to be small.
fn whole(number: f64) -> i32 {
    format!("{number:.0}").parse().unwrap_or_default()
}

fn is_date(year: i32, month: u32, day: u32) -> bool {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let most = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1900..=9999).contains(&year) && (1..=12).contains(&month) && (1..=most).contains(&day)
}

fn iso_date(text: &str) -> Option<(i32, u32, u32)> {
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || (year.len(), month.len(), day.len()) != (4, 2, 2) {
        return None;
    }
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    if !(digits(year) && digits(month) && digits(day)) {
        return None;
    }
    let (year, month, day) = (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    is_date(year, month, day).then_some((year, month, day))
}

/// `number` with this many decimals. Half of the last one goes up, by the digits that a
/// spreadsheet keeps: 1.005 is 1.01.
fn rounded(number: f64, decimals: usize) -> String {
    let kept = format!("{:.*e}", DIGITS - 1, number.abs());
    let (digits, power) = kept.split_once('e').unwrap_or((&kept, "0"));
    let power: i32 = power.parse().unwrap_or_default();
    let mut digits: Vec<u8> = digits.bytes().filter(|b| *b != b'.').collect();
    // How many of the digits are before the point.
    let mut point = power + 1;
    while point < 1 {
        digits.insert(0, b'0');
        point += 1;
    }
    let point = usize::try_from(point).unwrap_or(1);
    let wanted = point + decimals;
    let up = digits.get(wanted).is_some_and(|digit| *digit >= b'5');
    digits.resize(wanted, b'0');
    let mut carry = up;
    for digit in digits.iter_mut().rev() {
        if !carry {
            break;
        }
        carry = *digit == b'9';
        *digit = if carry { b'0' } else { *digit + 1 };
    }
    let mut text: String = digits.iter().map(|digit| char::from(*digit)).collect();
    let point = if carry {
        text.insert(0, '1');
        point + 1
    } else {
        point
    };
    let is_zero = digits.iter().all(|digit| *digit == b'0') && !carry;
    if decimals > 0 {
        text.insert(point, '.');
    }
    if number < 0. && !is_zero {
        text.insert(0, '-');
    }
    text
}

/// `number` with as many digits as it needs.
pub(super) fn plain(number: f64) -> String {
    let text = rounded(number, 10);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

impl NumberStyle {
    /// `number` as it is written here.
    #[must_use]
    pub fn number(&self, number: f64, shape: Shape) -> String {
        match shape {
            Shape::General | Shape::Text => plain(number).replace('.', &self.decimal.to_string()),
            Shape::Number(decimals) => self.grouped(&rounded(number, decimals.into())),
            Shape::Percent(decimals) => {
                let mut text = self.grouped(&rounded(number * 100., decimals.into()));
                text.push('%');
                text
            }
            Shape::Date => date_of(number).map_or_else(
                || self.number(number, Shape::General),
                |(year, month, day)| self.date_text(year, month, day),
            ),
        }
    }

    fn date_text(&self, year: i32, month: u32, day: u32) -> String {
        let at = self.date;
        match self.order {
            DateOrder::DayMonthYear => format!("{day:02}{at}{month:02}{at}{year:04}"),
            DateOrder::MonthDayYear => format!("{month:02}{at}{day:02}{at}{year:04}"),
            DateOrder::YearMonthDay => format!("{year:04}{at}{month:02}{at}{day:02}"),
        }
    }

    fn grouped(&self, text: &str) -> String {
        let (whole, after) = text.split_once('.').unwrap_or((text, ""));
        let digits = whole.trim_start_matches('-').len();
        let mut out = String::new();
        for (ix, c) in whole.trim_start_matches('-').chars().enumerate() {
            if ix > 0 && (digits - ix).is_multiple_of(3) {
                out.push(self.group);
            }
            out.push(c);
        }
        if whole.starts_with('-') {
            out.insert(0, '-');
        }
        if !after.is_empty() {
            out.push(self.decimal);
            out.push_str(after);
        }
        out
    }

    /// What was typed in a cell that asks for `shape`, as it is stored.
    #[must_use]
    pub fn stored(&self, typed: &str, shape: Option<Shape>) -> String {
        let text = typed.trim();
        if text.is_empty() || text.starts_with('=') {
            return text.to_owned();
        }
        if let Some(rest) = text.strip_prefix('\'') {
            return as_text(rest);
        }
        if shape == Some(Shape::Text) {
            return as_text(text);
        }
        if let Some(number) = self.typed_number(text) {
            // In a cell for hundredths, 5 is 5%.
            let bare = matches!(shape, Some(Shape::Percent(_))) && !number.ends_with('%');
            return if bare { format!("{number}%") } else { number };
        }
        let truth = ["TRUE", "FALSE"];
        if let Some(truth) = truth.iter().find(|truth| truth.eq_ignore_ascii_case(text)) {
            return (*truth).to_owned();
        }
        self.typed_date(text).unwrap_or_else(|| as_text(text))
    }

    /// What is stored in a cell, to change it.
    #[must_use]
    pub fn typed(&self, stored: &str) -> String {
        match Figure::read(stored) {
            Figure::Empty | Figure::Fault(_) => String::new(),
            Figure::Number(number, Shape::Date) => self.number(number, Shape::Date),
            Figure::Number(..) => stored.replace('.', &self.decimal.to_string()),
            Figure::Text(text) => {
                // The mark only shows where the text would be taken for something else.
                let same = Figure::read(&self.stored(&text, None)) == Figure::Text(text.clone());
                if same && !(is_truth(&text) && stored.starts_with('\'')) {
                    text
                } else {
                    format!("'{text}")
                }
            }
        }
    }

    /// A number or date that was typed like this, as it is typed in `next`: the same one, with all
    /// that is around its digits. `None` if it is neither, or cannot be written there.
    #[must_use]
    pub fn rewritten(&self, typed: &str, next: &Self) -> Option<String> {
        let text = typed.trim();
        if text.starts_with(['=', '\'']) {
            return None;
        }
        let stored = self.stored(text, None);
        let out = match Figure::read(&stored) {
            Figure::Number(number, Shape::Date) if iso_date(text).is_none() => {
                next.number(number, Shape::Date)
            }
            Figure::Number(_, Shape::Date) => text.to_owned(),
            Figure::Number(..) => {
                // One with the point of another country is before the decimals all the same.
                let decimals = text.rfind(self.decimal).or_else(|| {
                    let marks = || text.rfind(['.', ',']);
                    stored.contains('.').then(marks).flatten()
                });
                // A space that was typed is a usual one, whatever is between groups here.
                let is_digit = |c: char| c.is_ascii_digit();
                let is_space = |at: usize, c: char| {
                    self.group.is_whitespace()
                        && c.is_whitespace()
                        && text[..at].ends_with(is_digit)
                        && text[at + c.len_utf8()..].starts_with(is_digit)
                };
                let signs = text.char_indices().map(|(at, c)| match c {
                    _ if Some(at) == decimals => next.decimal,
                    _ if self.is_group(c) || is_space(at, c) => next.group,
                    _ => c,
                });
                signs.collect()
            }
            _ => return None,
        };
        (next.stored(&out, None) == stored).then(|| typed.replacen(text, &out, 1))
    }

    /// Whether `sign` parts thousands. Keyboards have only one of the two that look alike.
    fn is_group(&self, sign: char) -> bool {
        sign == self.group
            || [sign, self.group]
                .iter()
                .all(|sign| matches!(sign, '\'' | '’'))
    }

    /// A number or date with a comparison before it, such as `>0,5`, as it is stored: `>0.5`.
    pub(super) fn stored_criterion(&self, typed: &str) -> Option<String> {
        let (sign, rest) = criterion_parts(typed);
        let rest = rest.trim();
        let value = self.typed_number(rest).or_else(|| self.typed_date(rest))?;
        Some(format!("{sign}{value}"))
    }

    /// [`Self::stored_criterion`] as it is typed.
    pub(super) fn typed_criterion(&self, stored: &str) -> Option<String> {
        let (sign, rest) = criterion_parts(stored);
        matches!(Figure::read(rest), Figure::Number(..))
            .then(|| format!("{sign}{}", self.typed(rest)))
    }

    fn typed_number(&self, text: &str) -> Option<String> {
        let text = text.replace('\u{2212}', "-").replace(['€', '$', '£'], "");
        // A space behind the sign says nothing.
        let text = match text.strip_prefix(['-', '+']) {
            Some(rest) => format!("{}{}", &text[..1], rest.trim_start()),
            None => text,
        };
        // As many countries write it: 5 %.
        let text = text.split_once('%').map_or_else(
            || text.clone(),
            |(number, after)| format!("{}%{after}", number.trim_end()),
        );
        // Spaces between groups of three digits, and nowhere else.
        let spaced: Vec<&str> = text.split_whitespace().collect();
        let apart = |part: &&str| {
            let digits = part.bytes().take_while(u8::is_ascii_digit).count();
            digits == 3
        };
        let ends = |part: &&str| part.bytes().last().is_some_and(|b| b.is_ascii_digit());
        let last = spaced.len().saturating_sub(1);
        if !spaced.iter().skip(1).all(apart) || !spaced[..last].iter().all(ends) {
            return None;
        }
        let mut text = spaced.concat();
        let mut minus = false;
        if let Some(inner) = text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
            minus = true;
            text = inner.to_owned();
        }
        let percent = text.ends_with('%');
        let body = text.trim_end_matches('%');
        let body = match body.strip_prefix(['-', '+']) {
            Some(rest) if !minus => {
                minus = body.starts_with('-');
                rest
            }
            _ => body,
        };
        let plain = self.without_groups(body)?;
        let (whole, after) = plain.split_once('.').unwrap_or((&plain, ""));
        let none = whole.is_empty() && after.is_empty();
        let is_code = whole.len() > 1 && whole.starts_with('0');
        if none || kept_digits(whole, after) > DIGITS || is_code {
            return None;
        }
        let whole = if whole.is_empty() { "0" } else { whole };
        let mut out = whole.to_owned();
        if !after.is_empty() {
            out = format!("{out}.{after}");
        }
        if minus && out.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
            out.insert(0, '-');
        }
        if percent {
            out.push('%');
        }
        Some(out)
    }

    /// `text` with a point before its decimals and nothing between its groups.
    fn without_groups(&self, text: &str) -> Option<String> {
        let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
        let mut parts = text.split(self.decimal);
        let (whole, after) = (parts.next()?, parts.next());
        if parts.next().is_none() && after.is_none_or(digits) {
            let groups: Vec<&str> = whole.split(|c| self.is_group(c)).collect();
            let fits = |(ix, group): (usize, &&str)| {
                digits(group) && (ix == 0 && (1..=3).contains(&group.len()) || group.len() == 3)
            };
            if digits(whole) || groups.iter().enumerate().all(fits) {
                let after = after.map_or_default(|after| format!(".{after}"));
                return Some(groups.concat() + after.trim_end_matches('.'));
            }
        }
        // Written with the point of another country, and it can mean nothing else.
        let (whole, after) = text.split_once(['.', ','])?;
        (digits(whole) && digits(after) && !after.is_empty()).then(|| format!("{whole}.{after}"))
    }

    fn typed_date(&self, text: &str) -> Option<String> {
        if iso_date(text).is_some() {
            return Some(text.to_owned());
        }
        let parts: Vec<&str> = text.split(['/', '-', '.', self.date]).collect();
        let [a, b, c] = parts[..] else {
            return None;
        };
        let (year, month, day) = match self.order {
            _ if a.len() == 4 => (a, b, c),
            DateOrder::DayMonthYear => (c, b, a),
            DateOrder::MonthDayYear => (c, a, b),
            DateOrder::YearMonthDay => (a, b, c),
        };
        let number = |text: &str, most: usize| -> Option<u32> {
            let fits = (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
            fits.then(|| text.parse().ok())?
        };
        let (month, day) = (number(month, 2)?, number(day, 2)?);
        let wide = year.len();
        let year = i32::try_from(number(year, 4)?).ok()?;
        let year = match wide {
            4 => year,
            // As in a spreadsheet: 29 is 2029 and 30 is 1930. With another mark between it may as
            // well be the number of a paragraph.
            2 if !text.contains(self.date) => return None,
            2 if year < 30 => 2000 + year,
            2 => 1900 + year,
            _ => return None,
        };
        is_date(year, month, day).then(|| format!("{year:04}-{month:02}-{day:02}"))
    }
}

/// The comparison that a criterion begins with, if any, and what is behind it.
pub(super) fn criterion_parts(text: &str) -> (&str, &str) {
    let signs = ["<=", ">=", "<>", "<", ">", "="];
    let sign = signs.into_iter().find(|sign| text.starts_with(sign));
    text.split_at(sign.map_or(0, str::len))
}

/// `text` as it is stored when it is a text, whatever it looks like.
fn as_text(text: &str) -> String {
    let same = Figure::read(text) == Figure::Text(text.to_owned());
    if same && !text.starts_with('=') && !is_truth(text) {
        text.to_owned()
    } else {
        format!("'{text}")
    }
}

/// The cells that a spreadsheet put on the clipboard as text. One that holds a tab, a line break or
/// a quotation mark is in quotation marks.
#[must_use]
pub fn clipboard_cells(text: &str) -> Vec<Vec<String>> {
    let text = text.replace("\r\n", "\n");
    let text = text.strip_suffix('\n').unwrap_or(&text);
    let mut rows = vec![Vec::new()];
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut start = true;
    while let Some(c) = chars.next() {
        if start && c == '"' && closes(chars.clone()) {
            quoted = true;
            start = false;
            continue;
        }
        start = false;
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '\t' | '\n' if !quoted => {
                if let Some(row) = rows.last_mut() {
                    row.push(std::mem::take(&mut cell));
                }
                if c == '\n' {
                    rows.push(Vec::new());
                }
                start = true;
            }
            c => cell.push(c),
        }
    }
    if let Some(row) = rows.last_mut() {
        row.push(cell);
    }
    rows
}

/// Whether a cell that began with a quotation mark ends with one: otherwise it is just text.
fn closes(mut rest: impl Iterator<Item = char>) -> bool {
    let mut next = rest.next();
    while let Some(c) = next {
        next = rest.next();
        if c != '"' {
            continue;
        }
        match next {
            Some('"') => next = rest.next(),
            None | Some('\t' | '\n') => return true,
            Some(_) => return false,
        }
    }
    false
}

/// Cells as text for a spreadsheet to paste.
#[must_use]
pub fn clipboard_text(rows: &[Vec<String>]) -> String {
    let cell = |text: &String| {
        if text.contains(['\t', '\n', '\r']) || text.starts_with('"') {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text.clone()
        }
    };
    let rows = rows.iter();
    let rows = rows.map(|row| row.iter().map(cell).collect::<Vec<_>>().join("\t"));
    rows.collect::<Vec<_>>().join("\r\n")
}

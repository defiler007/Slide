// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Cells copied in Excel, with their formulas and all digits of their numbers.
//!
//! As text a spreadsheet gives what its cells show. Excel offers them as "SYLK" too, a format from
//! the eighties: one line for each cell, with its result (`K`) and its formula (`E`). That has
//! English names and `,` whatever the language is, and calls cells by row and column: `RC[-1]` is
//! the one to the left. (What it offers as "XML Spreadsheet" has had no formulas for a while.)
//!
//! A formula is only taken over if everything it uses was copied with it and it comes to the same
//! here as in Excel. Of any other its result stays, as before.

use std::collections::HashMap;
use std::fmt::Write as _;

use ironcalc_base::Model;
use ironcalc_base::cell::CellValue;

use super::figures::plain;
use super::formula::{CLOSE, DEEPEST, Fault, LONGEST_PLAIN, OPEN, copied_link, result, whole};
use super::guarded::guard;
use super::stoppable::{Failed, try_apart};
use super::tagged::ByTag;
use super::{CellId, Figure, MAX_COLUMNS, MAX_ROWS, Shape, column_name};

/// Stands for a character that cannot be told.
const UNKNOWN: char = '\u{FFFD}';
/// More decimals than this nobody asked for: the column was just that wide.
const MOST_DECIMALS: u8 = 8;

/// A cell of what was copied.
#[derive(Clone, Debug, Default)]
struct Copied {
    value: Figure,
    /// As it is written there, without `=`.
    formula: Option<String>,
    /// It is one of many that a single formula fills.
    listed: bool,
}

/// What was copied in a spreadsheet.
#[derive(Clone, Debug)]
pub struct CopiedSheet {
    /// The first and the last row and column of it, as the sheet counts them, from 0.
    area: Option<[usize; 4]>,
    /// By the row and column in the sheet, from 0.
    cells: HashMap<(usize, usize), Copied>,
}

/// A cell of a block, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) row: usize,
    pub(super) column: usize,
    pub(super) stays_row: bool,
    pub(super) stays_column: bool,
}

impl Place {
    /// Its name, which means the same wherever the formula is.
    fn fixed_name(self) -> String {
        format!("${}${}", column_name(self.column), self.row + 1)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Cells(Place, Option<Place>),
}

/// A formula that was copied together with all that it uses.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Formula(Vec<Piece>);

impl Formula {
    /// It as the engine reads it, with the block on the sheet `T0`.
    fn for_engine(&self) -> String {
        let mut out = "=".to_owned();
        for piece in &self.0 {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Cells(from, to) => {
                    let _ = write!(out, "T0!{}", from.fixed_name());
                    if let Some(to) = to {
                        let _ = write!(out, ":{}", to.fixed_name());
                    }
                }
            }
        }
        out
    }
}

/// What comes with the text of a pasted block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brought {
    formulas: HashMap<(usize, usize), Formula>,
    shapes: HashMap<(usize, usize), Shape>,
    /// How many formulas were copied of which only the result comes.
    pub left_out: usize,
}

impl Brought {
    /// The formula of the cell so many rows down and columns to the right in the block, as it is
    /// stored. `ids` gives the row and column of a cell of the block.
    pub(super) fn formula(
        &self,
        at: (usize, usize),
        ids: &dyn Fn(usize, usize) -> CellId,
    ) -> Option<String> {
        let mut out = "=".to_owned();
        for piece in &self.formulas.get(&at)?.0 {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Cells(from, to) => copied_link(*from, *to, ids, &mut out),
            }
        }
        Some(out)
    }

    /// How the number in a cell of the block was written, if that is not how it would be here.
    pub(super) fn shape(&self, at: (usize, usize)) -> Option<Shape> {
        self.shapes.get(&at).copied()
    }

    /// The formula of the only cell that was copied, as it is stored: it uses no others.
    #[must_use]
    pub fn alone(&self) -> Option<String> {
        self.formula((0, 0), &|_, _| CellId::new("", ""))
    }
}

/// The parts of a line. A `;` within one is written twice.
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ';' && chars.next_if_eq(&';').is_none() {
            out.push(String::new());
        } else if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out
}

fn value(text: &str) -> Figure {
    if let Some(text) = text.strip_prefix('"') {
        let text = text.strip_suffix('"').unwrap_or(text);
        return Figure::Text(text.to_owned());
    }
    if text.starts_with('#') {
        return Figure::Fault(Fault::of(text));
    }
    match text.parse::<f64>() {
        Ok(number) if number.is_finite() => Figure::Number(number, Shape::General),
        _ => Figure::Text(text.to_owned()),
    }
}

impl CopiedSheet {
    /// Reads what Excel offers as SYLK. `None` if it is something else.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        if !text.starts_with("ID;") {
            return None;
        }
        let mut out = Self {
            area: None,
            cells: HashMap::new(),
        };
        // A line says where it is only as far as that is not where the last one was.
        let (mut row, mut column) = (0_usize, 0_usize);
        for line in text.lines() {
            let fields = fields(line);
            let (kind, fields) = fields.split_first()?;
            let field = |name: char| fields.iter().find_map(|field| field.strip_prefix(name));
            let read = |text: &str| usize::try_from(text.parse::<u32>().ok()?).ok();
            let number = |name| field(name).and_then(read);
            match kind.as_str() {
                "B" => {
                    let area = field('D').map(|area| area.split(' ').map(read));
                    let area = area.and_then(Iterator::collect::<Option<Vec<usize>>>);
                    out.area = area.and_then(|area| area.try_into().ok());
                }
                "C" | "F" => {
                    row = number('Y').unwrap_or(row);
                    column = number('X').unwrap_or(column);
                    let at = row.checked_sub(1).zip(column.checked_sub(1));
                    let Some(at) = at.filter(|_| kind == "C") else {
                        continue;
                    };
                    // One filled down may just say which cell has the same.
                    let same = field('S').and_then(|_| number('R').zip(number('C')));
                    let same = same.and_then(|(row, column)| {
                        out.cells
                            .get(&(row.checked_sub(1)?, column.checked_sub(1)?))
                    });
                    let formula = field('E').map(str::to_owned);
                    let cell = Copied {
                        value: field('K').map_or_default(value),
                        formula: formula.or_else(|| same?.formula.clone()),
                        listed: field('M').or_else(|| field('I')).is_some(),
                    };
                    out.cells.insert(at, cell);
                }
                _ => {}
            }
        }
        Some(out)
    }

    /// What comes with the block `cells`, which was read from the text of the same cells and is
    /// about to be pasted. Its numbers get all their digits. Nothing comes with one that no table has
    /// room for: it is not pasted, and working out a long column of sums would take a while.
    pub fn bring(&self, cells: &mut [Vec<String>]) -> Brought {
        if cells.len() > MAX_ROWS || cells.iter().any(|row| row.len() > MAX_COLUMNS) {
            return Brought::default();
        }
        let formulas = || self.cells.iter().filter(|(_, cell)| cell.formula.is_some());
        let lists = self.cells.values().filter(|cell| cell.listed);
        let mut out = Brought {
            left_out: formulas().count() + lists.filter(|cell| cell.formula.is_none()).count(),
            ..Brought::default()
        };
        // The text has no rows that are hidden: then nobody knows which is which.
        let Some([top, left, bottom, right]) = self.area.filter(|area| {
            let [top, left, bottom, right] = *area;
            let wide = (right + 1).checked_sub(left);
            Some(cells.len()) == (bottom + 1).checked_sub(top)
                && cells.iter().all(|row| Some(row.len()) == wide)
        }) else {
            return out;
        };
        for (down, row) in cells.iter_mut().enumerate() {
            for (over, text) in row.iter_mut().enumerate() {
                let at = (down, over);
                if let Some(cell) = self.cells.get(&(top + down, left + over))
                    && let Some(shape) = make_exact(text, cell)
                {
                    out.shapes.insert(at, shape);
                }
            }
        }
        let area = [top, left, bottom, right];
        let read = formulas().filter(|(_, cell)| !cell.listed);
        let read = read.filter_map(|(at, cell)| {
            let formula = read_formula(cell.formula.as_ref()?, *at, area)?;
            let at = (at.0.checked_sub(top)?, at.1.checked_sub(left)?);
            let shown = cells.get(at.0)?.get(at.1)?;
            // What looks like a formula in the text is read as one already.
            (!shown.starts_with('=')).then_some((at, formula, &cell.value, shown))
        });
        let read: Vec<_> = read.collect();
        if read.is_empty() {
            return out;
        }
        let plain: Vec<String> = read.iter().map(|one| one.1.for_engine()).collect();
        let own = cells.to_vec();
        let results = try_apart(move || try_out(&own, &plain)).unwrap_or_default();
        let kept = read.into_iter().zip(results);
        out.formulas = kept
            .filter(|((_, _, wanted, shown), result)| {
                let result = result.as_ref();
                result.is_some_and(|result| is_same(result, wanted, &Figure::read(shown)))
            })
            .map(|((at, formula, ..), _)| (at, formula))
            .collect();
        out.left_out -= out.formulas.len();
        out
    }
}

/// Gives a number all the digits it has in the spreadsheet. Returns how it is to be written, if it
/// looked different there.
fn make_exact(text: &mut String, cell: &Copied) -> Option<Shape> {
    let Figure::Number(exact, _) = cell.value else {
        return None;
    };
    let has_formula = cell.formula.is_some();
    let after = |text: &str| {
        let after = text.split_once('.').map_or(0, |(_, after)| after.len());
        u8::try_from(after).unwrap_or(u8::MAX)
    };
    let (wanted, shape) = match Figure::read(text) {
        Figure::Number(_, Shape::Percent(decimals)) => {
            let wanted = plain(round(exact * 100.)) + "%";
            (wanted, Shape::Percent(decimals))
        }
        // It may have a time as well, which is not shown here.
        Figure::Number(_, Shape::Date) => return has_formula.then_some(Shape::Date),
        Figure::Number(..) => (plain(exact), Shape::Number(after(text))),
        // Books write nothing as a dash.
        Figure::Text(shown) if exact == 0. && !shown.contains(char::is_alphanumeric) => {
            "0".clone_into(text);
            return None;
        }
        _ => return None,
    };
    let is_percent = matches!(shape, Shape::Percent(_));
    let number = |text: &str| match Figure::read(text) {
        Figure::Number(number, _) => Some(number),
        _ => None,
    };
    let differs = number(text) != number(&wanted);
    let shows = differs || has_formula && (is_percent || *text != wanted);
    if differs {
        *text = wanted;
    }
    let (Shape::Number(decimals) | Shape::Percent(decimals)) = shape else {
        return None;
    };
    (shows && decimals <= MOST_DECIMALS).then_some(shape)
}

/// With the digits that a spreadsheet keeps.
fn round(number: f64) -> f64 {
    format!("{number:.14e}").parse().unwrap_or(number)
}

/// Whether a formula comes to what it does in the spreadsheet, where it is `wanted` and looks like
/// `shown`.
fn is_same(result: &Figure, wanted: &Figure, shown: &Figure) -> bool {
    match (result, wanted) {
        (Figure::Number(a, _), Figure::Number(b, _)) => {
            (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.)
        }
        // Not all letters can be told in `wanted`.
        (Figure::Text(is), Figure::Text(wanted)) => match shown {
            Figure::Text(shown) if !matches!(wanted.as_str(), "TRUE" | "FALSE") => is == shown,
            _ => is == wanted,
        },
        (Figure::Empty, Figure::Empty) => true,
        (Figure::Empty, Figure::Text(wanted)) => wanted.is_empty(),
        (Figure::Fault(is), Figure::Fault(wanted)) => is == wanted && *is != Fault::Unreadable,
        _ => false,
    }
}

/// What each of the formulas comes to with the `cells` as they will be. `None` for one that cannot
/// be read, or fills more cells than its own.
fn try_out(cells: &[Vec<String>], formulas: &[String]) -> Result<Vec<Option<Figure>>, Failed> {
    let mut model = Model::new_empty("try", "en", "UTC", "en")?;
    model.add_sheet("T0")?;
    for (row, line) in (1..).zip(cells) {
        for (column, text) in (1..).zip(line) {
            match Figure::read(text) {
                Figure::Number(number, _) => {
                    model.update_cell_with_number(1, row, column, number)?;
                }
                Figure::Text(text) => model.update_cell_with_text(1, row, column, &text)?,
                Figure::Empty | Figure::Fault(_) => {}
            }
        }
    }
    // One of two rows and columns stays free, where it shows if a formula fills more.
    let mut put = Vec::new();
    for (row, formula) in (1..).step_by(2).zip(formulas) {
        put.push(model.set_user_input(0, row, 1, whole(formula)).is_ok());
    }
    guard(&mut model, false)?;
    model.evaluate();
    let results = (1..).step_by(2).zip(put).map(|(row, put)| {
        let more = [(row, 2), (row + 1, 1)].into_iter().any(|(row, column)| {
            let value = model.get_cell_value_by_index(0, row, column);
            !matches!(value, Ok(CellValue::None))
        });
        (put && !more).then(|| result(&model, 0, row, 1).ok())?
    });
    Ok(results.collect())
}

/// Reads a formula in the cell `at` of the sheet. `None` if something in it is not in the `area`
/// that was copied, or has no place in a table.
fn read_formula(text: &str, at: (usize, usize), area: [usize; 4]) -> Option<Formula> {
    let chars: Vec<char> = text.chars().collect();
    let is_word = |c: &char| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\');
    let mut pieces = Vec::new();
    let mut out = String::new();
    let (mut ix, mut depth) = (0, 0_usize);
    while let Some(&c) = chars.get(ix) {
        let rest = &chars[ix..];
        match c {
            '"' => {
                let end = rest[1..].iter().position(|c| *c == '"')? + 2;
                let inside = &rest[..end];
                // A letter that the format does not have came as another, or as `?`.
                if inside
                    .iter()
                    .any(|c| matches!(*c, '?' | UNKNOWN | OPEN | CLOSE))
                {
                    return None;
                }
                out.extend(inside);
                ix += end;
            }
            '0'..='9' | '.' => {
                let long = number_length(rest);
                if rest.get(long).is_some_and(|c| is_word(c) || *c == ':') {
                    return None;
                }
                out.extend(&rest[..long]);
                ix += long;
            }
            c if is_word(&c) => {
                if let Found::Cell(from, long) = place(rest, at, area)? {
                    ix += long;
                    let mut to = None;
                    if chars.get(ix) == Some(&':') {
                        let Found::Cell(end, long) = place(&chars[ix + 1..], at, area)? else {
                            return None;
                        };
                        to = Some(end);
                        ix += 1 + long;
                    }
                    pieces.push(Piece::Text(std::mem::take(&mut out)));
                    pieces.push(Piece::Cells(from, to));
                    continue;
                }
                let long = rest.iter().take_while(|c| is_word(c)).count();
                let word: String = rest[..long].iter().collect();
                let word = word.trim_start_matches("_xlfn.");
                let word = word.trim_start_matches("_xlws.").to_uppercase();
                let calls = rest[long..].iter().find(|c| **c != ' ') == Some(&'(');
                // The functions about tags are Slide's own.
                if calls && ByTag::called(&word).is_some()
                    || !calls && !matches!(word.as_str(), "TRUE" | "FALSE")
                {
                    return None;
                }
                out.push_str(&word);
                ix += long;
            }
            '\'' | '[' | ']' | '@' | '!' | '#' | ':' | UNKNOWN | OPEN | CLOSE => return None,
            c => {
                match c {
                    '(' => depth += 1,
                    ')' => depth = depth.checked_sub(1)?,
                    _ => {}
                }
                if depth > DEEPEST {
                    return None;
                }
                out.push(if c.is_whitespace() { ' ' } else { c });
                ix += 1;
            }
        }
    }
    pieces.push(Piece::Text(out));
    let formula = Formula(pieces);
    (depth == 0 && formula.for_engine().len() <= LONGEST_PLAIN).then_some(formula)
}

fn number_length(text: &[char]) -> usize {
    let digits = |from: usize| {
        let rest = text.iter().skip(from);
        rest.take_while(|c| c.is_ascii_digit()).count()
    };
    let mut long = digits(0);
    if text.get(long) == Some(&'.') {
        long += 1 + digits(long + 1);
    }
    if matches!(text.get(long), Some('E' | 'e')) {
        let sign = usize::from(matches!(text.get(long + 1), Some('+' | '-')));
        let more = digits(long + 1 + sign);
        if more > 0 {
            long += 1 + sign + more;
        }
    }
    long
}

/// What a piece of a formula begins with.
enum Found {
    /// A cell, and how long its name is.
    Cell(Place, usize),
    Other,
}

/// The cell that `text` starts with, such as `RC[-1]` or `R5C3`, in a formula of the cell `at`.
/// `None` if it was not copied.
fn place(
    text: &[char],
    at: (usize, usize),
    [top, left, bottom, right]: [usize; 4],
) -> Option<Found> {
    // What is after `R` or `C`: which it is, if it stays, and how long that is.
    let part = |text: &[char], own: usize| -> Option<(Option<usize>, bool, usize)> {
        let digits = |text: &[char]| {
            let digits = text.iter().take_while(|c| c.is_ascii_digit());
            digits.collect::<String>()
        };
        if text.first() != Some(&'[') {
            let number = digits(text);
            return Some(if number.is_empty() {
                (Some(own), false, 0)
            } else {
                let to = number.parse::<usize>().ok()?.checked_sub(1);
                (to, true, number.len())
            });
        }
        let sign = *text.get(1)?;
        let skip = 1 + usize::from(matches!(sign, '+' | '-'));
        let number = digits(&text[skip..]);
        let end = skip + number.len();
        if number.is_empty() || text.get(end) != Some(&']') {
            return None;
        }
        let by = number.parse::<usize>().ok()?;
        let to = if sign == '-' {
            own.checked_sub(by)
        } else {
            own.checked_add(by)
        };
        Some((to, false, end + 1))
    };
    let after = |text: &[char], name: char| text.first() == Some(&name);
    if !after(text, 'R') {
        return Some(Found::Other);
    }
    let Some((row, stays_row, long)) = part(&text[1..], at.0) else {
        return Some(Found::Other);
    };
    let rest = &text[1 + long..];
    if !after(rest, 'C') {
        return Some(Found::Other);
    }
    let Some((column, stays_column, more)) = part(&rest[1..], at.1) else {
        return Some(Found::Other);
    };
    let next = rest.get(1 + more);
    if next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '(')) {
        return Some(Found::Other);
    }
    let (row, column) = (row?, column?);
    let inside = (top..=bottom).contains(&row) && (left..=right).contains(&column);
    let place = inside.then(|| Place {
        row: row - top,
        column: column - left,
        stays_row,
        stays_column,
    });
    Some(Found::Cell(place?, 2 + long + more))
}

#[cfg(test)]
#[expect(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::super::figures::clipboard_cells;
    use super::super::{DateOrder, NumberStyle, Table, TableEdit};
    use super::*;

    /// What Excel 16 offers for C4:F10 of a sheet, with a Greek number style.
    const SALES: &str = "ID;PWXL;N;E\nP;PGeneral\nF;P0;DG0G8;M290\nB;Y10;X6;D3 2 9 5\n\
        O;L;D;V0;K47;G100 0.001\nC;Y4;X3;K\"n\"\nC;Y5;K5\nF;P36;FI0G;X4\nC;K6.17\n\
        C;X5;K30.85;ERC[-2]*RC[-1]\nC;X6;K30.85;ERC[-1]\nC;Y6;X3;K6\nF;P36;FI0G;X4\nC;K7.404\n\
        C;X5;K44.424;ERC[-2]*RC[-1]\nC;X6;K75.274;ER[-1]C+RC[-1]\nC;Y7;X3;K0\nF;X4\nC;K8.638\n\
        C;X5;K0;ERC[-2]*RC[-1]\nC;X6;K75.274;ER[-1]C+RC[-1]\nC;Y8;X3;K8\nC;X4;K0.25371\n\
        C;X5;K2.02968;S;R7;C5\nC;X6;K1;ERC[-1]+Z9\n\
        C;Y10;X3;K19;ESUM(R5C3:R9C3)\nC;X5;K77.30368;ESUM(R5C:R[-1]C)\n\
        C;X6;K\"Ναι;; α \"x\"\";EIF(R[-5]C[-3]>1,\"Ναι;; α \"\"x\"\"\",\"no\")\nE\n";
    const SHOWN: &str = "n\t\t\t\r\n5\t6,2\t30,85\t30,9\r\n6\t7,4\t44,42\t75,274\r\n\
        -\t8,6\t0\t75,274\r\n8\t25%\t2,02968\t1\r\n\t\t\t\r\n19\t\t77,30368\tΝαι; α \"x\"\r\n";

    fn style() -> NumberStyle {
        NumberStyle {
            decimal: ',',
            group: '.',
            order: DateOrder::DayMonthYear,
            date: '/',
        }
    }

    fn stored(shown: &str) -> Vec<Vec<String>> {
        let rows = clipboard_cells(shown).into_iter();
        let rows = rows.map(|row| row.iter().map(|text| style().stored(text, None)).collect());
        rows.collect()
    }

    fn formula(brought: &Brought, name: &str) -> Option<String> {
        let at = (
            name[1..].parse::<usize>().unwrap() - 1,
            usize::from(name.as_bytes()[0] - b'A'),
        );
        let ids = |row: usize, column| CellId::new(&(row + 1).to_string(), &column_name(column));
        brought.formula(at, &ids)
    }

    #[test]
    fn formulas_come_with_all_they_use() {
        let sheet = CopiedSheet::read(SALES).unwrap();
        let mut cells = stored(SHOWN);
        let brought = sheet.bring(&mut cells);
        let is = |name: &str, wanted: &str| {
            assert_eq!(formula(&brought, name).as_deref(), Some(wanted), "{name}");
        };
        is("C2", "=⟦2.A⟧*⟦2.B⟧");
        is("D3", "=⟦2.D⟧+⟦3.C⟧");
        is("C5", "=⟦5.A⟧*⟦5.B⟧");
        is("A7", "=SUM(⟦$2.$A:$6.$A⟧)");
        is("C7", "=SUM(⟦$2.C:6.C⟧)");
        is("D7", "=IF(⟦2.A⟧>1,\"Ναι; α \"\"x\"\"\",\"no\")");
        // It uses a cell that was not copied.
        assert_eq!(formula(&brought, "D5"), None);
        assert_eq!(brought.left_out, 1);
        // The numbers are those that the formulas worked with, written as they were.
        assert_eq!((&*cells[1][1], &*cells[4][1]), ("6.17", "25.371%"));
        assert_eq!(cells[3][0], "0");
        assert_eq!(brought.shape((1, 1)), Some(Shape::Number(1)));
        assert_eq!(brought.shape((4, 1)), Some(Shape::Percent(0)));
        assert_eq!(brought.shape((2, 2)), Some(Shape::Number(2)));
        assert_eq!(brought.shape((1, 0)), None);

        // The table grows, and the formulas are about the new rows.
        let mut table = Table::new(3, 3);
        let at = CellId::new(&table.rows[1].id, &table.columns[1].id);
        let edit = TableEdit::Paste { at, cells, brought };
        table.edit(&edit).unwrap();
        let (first, last) = (table.rows[2].id.clone(), table.rows[6].id.clone());
        let column = table.columns[1].id.clone();
        let total = &table.rows[7].cells[&column];
        let wanted = format!("=SUM(⟦${first}.${column}:${last}.${column}⟧)");
        assert_eq!(total.text, wanted);
        assert_eq!(total.setup.locked, Some(true));
    }

    #[test]
    fn a_result_stays_where_a_formula_would_not_do_the_same() {
        let bring = |result: &str, formula: &str| {
            let sheet = format!(
                "ID;PWXL;N;E\nB;Y2;X3;D0 0 1 2\nC;Y1;X1;K2\nC;X2;K\"a\"\nC;X3;K{result};E{formula}\n\
                 C;Y2;X1;K3\nE\n"
            );
            let shown = result.trim_matches('"').replace('.', ",");
            let mut cells = stored(&format!("2\ta\t{shown}\n3\t\t\n"));
            let brought = CopiedSheet::read(&sheet).unwrap().bring(&mut cells);
            self::formula(&brought, "C1")
        };
        let comes = |result: &str, formula: &str, wanted: &str| {
            assert_eq!(bring(result, formula).as_deref(), Some(wanted), "{formula}");
        };
        comes("5", "SUM(RC[-2]:R[+1]C[-2])", "=SUM(⟦1.A:2.A⟧)");
        comes("0.02", "RC[-2]%", "=⟦1.A⟧%");
        comes("20", "RC1*1E+1", "=⟦1.$A⟧*1E+1");
        comes("TRUE", "RC[-2]<R[+1]C[-2]", "=⟦1.A⟧<⟦2.A⟧");
        comes("#DIV/0!", "RC[-2]/0", "=⟦1.A⟧/0");
        comes("6", "SUM({1,2;;3,0})", "=SUM({1,2;3,0})");
        comes(
            "3",
            "_xlfn.XLOOKUP(3,RC[-2]:R[+1]C[-2],RC[-2]:R[+1]C[-2])",
            "=XLOOKUP(3,⟦1.A:2.A⟧,⟦1.A:2.A⟧)",
        );
        for (result, formula) in [
            ("7", "SUM(RC[-2]:R[+1]C[-2])"),
            ("5", "SUM(C[-2])"),
            ("5", "SUM(R)"),
            ("5", "SUM(R1)+3"),
            ("4", "rate*2"),
            ("2", "'Other sheet'!RC[-2]"),
            ("2", "Other!RC[-2]"),
            ("2", "[Book2.xlsx]Other!RC[-2]"),
            ("2", "R[-1]C[-2]"),
            ("2", "RC[+1]+2"),
            ("4", "LET(q,RC[-2],q*2)"),
            ("0", "SUMTAG(RC[-2])"),
            ("#NAME?", "NOSUCH(RC[-2])"),
            ("#REF!", "#REF!+1"),
            ("\"b?\"", "\"b?\""),
            ("2", "SUM(RC[-2]"),
            ("2", "RC[-2]:"),
            ("2", ""),
        ] {
            assert_eq!(bring(result, formula), None, "{formula}");
        }
    }

    #[test]
    fn rows_that_are_not_in_the_text_leave_only_results() {
        let sheet = CopiedSheet::read(SALES).unwrap();
        let mut cells = stored(SHOWN);
        cells.remove(2);
        let before = cells.clone();
        let brought = sheet.bring(&mut cells);
        assert_eq!((cells, brought.left_out), (before, 11));
        assert!(brought.formulas.is_empty() && brought.shapes.is_empty());
        assert!(CopiedSheet::read("Name\tAmount").is_none());
        // Whatever is in it.
        for text in [
            "ID;\nB;D9 9 1 1\nC;K1;E",
            "ID;\nC;Y0;X0;K;E\nB;D0 0 0",
            "ID;\n\n;;;",
        ] {
            if let Some(sheet) = CopiedSheet::read(text) {
                sheet.bring(&mut [vec![String::new()]]);
            }
        }
    }

    #[test]
    fn nothing_comes_with_more_rows_than_a_table_can_have() {
        let sums = |rows: usize| {
            let mut text = format!("ID;P\nB;Y{rows};X2;D0 0 {} 1\n", rows - 1);
            for row in 1..=rows {
                let _ = writeln!(text, "C;Y{row};X1;K1");
                let _ = writeln!(text, "C;X2;K{row};ESUM(R1C1:RC[-1])");
            }
            text.push_str("E\n");
            let mut cells: Vec<_> = (1..=rows)
                .map(|row| vec!["1".to_owned(), row.to_string()])
                .collect();
            CopiedSheet::read(&text).unwrap().bring(&mut cells)
        };
        assert_eq!(sums(MAX_ROWS).formulas.len(), MAX_ROWS);
        let brought = sums(MAX_ROWS + 1);
        assert_eq!((brought.formulas.len(), brought.left_out), (0, 0));
    }

    #[test]
    fn a_formula_alone_needs_no_other_cell() {
        let alone = |formula: &str, result: &str| {
            let text = format!("ID;P\nB;Y5;X4;D1 1 1 1\nC;Y2;X2;K{result};E{formula}\nE\n");
            let mut cells = vec![vec![result.to_owned()]];
            CopiedSheet::read(&text).unwrap().bring(&mut cells)
        };
        assert_eq!(alone("3*4", "12").alone().as_deref(), Some("=3*4"));
        let other = alone("RC[-1]*4", "12");
        assert_eq!((other.alone(), other.left_out), (None, 1));
    }
}

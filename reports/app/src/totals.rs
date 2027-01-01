// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The totals that `WordCraft` makes in tables of the text, such as `=SUM(ABOVE)`.
//!
//! `WordCraft` works them out when someone asks for it, and reads numbers by the language of the
//! text. Here they follow the cells above them at once, and read numbers as the cells write them.

use std::cell::Cell as Waiting;
use std::collections::HashSet;
use std::sync::LazyLock;

use reports_cells::{NumberStyle, Value as Figure};
use serde_json::{Value, json};
use wordcraft_doc::{Cell, Document, InlineObject, Paragraph, Path, Pos, StoryRef, Table};
use wordcraft_engine::cmd::table_formula::{evaluate_field_with, split_switch};
use wordcraft_engine::{CmdError, CmdResult, Session};

use crate::{commands, doc_cells};

pub(crate) const INSERT: &str = "table.formula";
pub(crate) const UPDATE: &str = "references.updateFields";

/// What stands for a cell without a result, to see which totals go by it.
const TRIALS: [&str; 2] = ["987654321987", "-987654321987"];
/// The functions that an empty cell makes no difference to if it counts as 0.
const OTHERS: [&str; 5] = ["AVERAGE", "COUNT", "MAX", "MIN", "PRODUCT"];
const CIRCLE: &str = "#CIRC!";

thread_local! {
    /// How numbers are written here. Commands are plain functions, so it waits here.
    static STYLE: Waiting<Option<NumberStyle>> = const { Waiting::new(None) };
}

/// From now on numbers are read and written like this where a report does not say how.
pub(crate) fn write_in(style: NumberStyle) {
    STYLE.set(Some(style));
}

/// How numbers are written in `doc`.
pub(crate) fn style_of(doc: &Document) -> Option<NumberStyle> {
    let here = STYLE.get()?;
    // One that cannot be read says nothing.
    let report = doc_cells::report(doc).unwrap_or_default();
    Some(report.style(&here))
}

/// A formula in a cell of a table.
struct Total {
    at: Pos,
    instr: String,
    table: Path,
    row: usize,
    cell: usize,
    /// Whether large numbers are written in groups of three digits around it.
    groups: bool,
}

impl Total {
    /// Of the formula `instr` at `at`, if that is in a table.
    fn new(at: Pos, instr: &str) -> Option<Self> {
        let (table, row, cell) = at.path.cell()?;
        let instr = instr.to_owned();
        Some(Self {
            at,
            instr,
            table,
            row,
            cell,
            groups: true,
        })
    }

    fn place(&self) -> (StoryRef, Path, usize, usize) {
        (self.at.story, self.table.clone(), self.row, self.cell)
    }

    /// Whether it is nothing but sums.
    fn adds(&self) -> bool {
        let formula = split_switch(&self.instr).0.to_ascii_uppercase();
        formula.contains("SUM") && !OTHERS.iter().any(|other| formula.contains(other))
    }

    /// What it comes to in `doc`, or why it comes to nothing.
    fn work_out(&self, doc: &Document, style: &NumberStyle) -> Result<String, CmdError> {
        let table = doc.table(self.at.story, &self.table);
        let table = table.ok_or_else(|| CmdError::Failed("no table".into()))?;
        // Any language that writes them like this.
        let lang = Some(if style.decimal == ',' { "el" } else { "en" });
        let run = |doc| evaluate_field_with(table, doc, lang, self.row, self.cell, &self.instr);
        // With the document the languages of the text count, but only it knows its bookmarks.
        let text = run(None).or_else(|why| run(Some(doc)).map_err(|_| why))?;
        Ok(self.written(&text, style))
    }

    /// Writes a result as the other numbers in the table are written.
    fn written(&self, text: &str, style: &NumberStyle) -> String {
        let switch = split_switch(&self.instr).1;
        if switch.is_some_and(|switch| switch.contains("\\#")) {
            return with_signs(text, style);
        }
        let is_number = |c: char| c.is_ascii_digit() || matches!(c, '-' | '.' | ',');
        if !text.chars().all(is_number) || !self.groups {
            return text.to_owned();
        }
        let (sign, digits) = text
            .strip_prefix('-')
            .map_or(("", text), |rest| ("-", rest));
        let end = digits.find(['.', ',']).unwrap_or(digits.len());
        let (whole, rest) = digits.split_at(end);
        let mut out = sign.to_owned();
        for (ix, digit) in whole.chars().enumerate() {
            if ix > 0 && (whole.len() - ix).is_multiple_of(3) {
                out.push(style.group);
            }
            out.push(digit);
        }
        out + rest
    }
}

/// `text` with the signs of `style` in its numbers. A picture such as `#,##0.00` always gives those
/// of English.
fn with_signs(text: &str, style: &NumberStyle) -> String {
    let all: Vec<char> = text.chars().collect();
    let is_digit = |ix: Option<usize>| {
        let c = ix.and_then(|ix| all.get(ix));
        c.is_some_and(char::is_ascii_digit)
    };
    let signs = all.iter().enumerate().map(|(ix, c)| {
        let is_between = is_digit(ix.checked_sub(1)) && is_digit(Some(ix + 1));
        match c {
            ',' if is_between => style.group,
            '.' if is_between => style.decimal,
            _ => *c,
        }
    });
    signs.collect()
}

fn text_of(cell: &Cell) -> String {
    let paras = cell.blocks.iter().filter_map(|block| block.as_para());
    let texts: Vec<String> = paras.map(Paragraph::plain_text).collect();
    texts.join("\n")
}

/// Whether the numbers in a table are written in groups of three digits. They are if none tells.
fn has_groups(table: &Table, group: char) -> bool {
    let digits = |part: &str| part.chars().take_while(char::is_ascii_digit).count();
    let is_grouped = |text: &str| {
        let mut parts = text.split(group);
        let begins = parts.next().is_some_and(|part| {
            let last = part.chars().next_back();
            last.is_some_and(|c| c.is_ascii_digit())
        });
        begins && parts.next().is_some_and(|part| digits(part) == 3)
    };
    let is_plain = |text: &str| {
        let begin = text.find(|c: char| c.is_ascii_digit());
        begin.is_some_and(|at| digits(&text[at..]) > 3)
    };
    let cells = table.rows.iter().flat_map(|row| &row.cells);
    let texts: Vec<String> = cells.map(text_of).collect();
    texts.iter().any(|text| is_grouped(text)) || !texts.iter().any(|text| is_plain(text))
}

/// The totals in a document. What is locked or struck out stays as it is.
fn totals(doc: &Document) -> Vec<Total> {
    let mut out = Vec::new();
    for story in doc_cells::stories(doc) {
        for path in doc.para_paths(story) {
            if path.cell().is_none() {
                continue;
            }
            let Some(para) = doc.para(story, &path) else {
                continue;
            };
            for (off, object) in para.objects_with_offsets() {
                if let InlineObject::Field {
                    instr,
                    locked: false,
                    ..
                } = object
                    && instr.trim_start().starts_with('=')
                    && para.props_of_char(off).del.is_none()
                {
                    out.extend(Total::new(Pos::new(story, path.clone(), off), instr));
                }
            }
        }
    }
    out
}

/// What the field at `at` shows.
pub(crate) fn shown<'a>(doc: &'a Document, at: &Pos) -> &'a str {
    match doc.para_at(at).and_then(|para| para.object_at(at.off)) {
        Some(InlineObject::Field { result, .. }) => result,
        _ => "",
    }
}

pub(crate) fn set(doc: &mut Document, at: &Pos, text: &str) {
    if let Ok(para) = doc.para_mut(at.story, &at.path)
        && let Some(InlineObject::Field { result, dirty, .. }) = para.object_at_mut(at.off)
    {
        text.clone_into(result);
        *dirty = false;
        para.touch();
    }
}

/// `WordCraft` does not know this sign between groups of digits, which is the one of Switzerland.
fn readable(text: &str) -> String {
    text.replace('’', "'")
}

/// A document in which totals are worked out.
#[derive(Clone)]
struct Work {
    doc: Document,
    /// The same with a 0 in each cell that is empty now. Sums with a direction end at a cell without
    /// a number, and would leave out all that is behind it.
    filled: Document,
}

impl Work {
    fn new(doc: &Document, totals: &mut [Total], style: &NumberStyle) -> Self {
        let mut doc = doc.clone();
        // What they showed before must not count, or one that needs itself would grow each time.
        for total in &*totals {
            set(&mut doc, &total.at, "");
        }
        let own: HashSet<(StoryRef, Path, usize, usize)> =
            totals.iter().map(Total::place).collect();
        for total in totals {
            let story = total.at.story;
            let Ok(table) = doc.table_mut(story, &total.table) else {
                continue;
            };
            total.groups = has_groups(table, style.group);
            for (row, line) in table.rows.iter_mut().enumerate() {
                for (ix, cell) in line.cells.iter_mut().enumerate() {
                    let text = text_of(cell);
                    let is_own = || own.contains(&(story, total.table.clone(), row, ix));
                    if text.contains('’') && !is_own() {
                        *cell = Cell::with_text(&readable(&text));
                    }
                }
            }
        }
        let mut filled = doc.clone();
        for (_, at) in doc_cells::places(&doc) {
            if let Some((table, row, cell)) = at.path.cell()
                && let Some(table) = doc.table(at.story, &table)
                && let Some(cell) = table.rows.get(row).and_then(|row| row.cells.get(cell))
                && text_of(cell).trim().is_empty()
            {
                set(&mut filled, &at, "0");
            }
        }
        Self { doc, filled }
    }

    fn set(&mut self, at: &Pos, text: &str) {
        let text = readable(text);
        set(&mut self.doc, at, &text);
        set(&mut self.filled, at, &text);
    }

    /// Works them all out. One can go by another, so that is done until nothing changes.
    fn run(&mut self, totals: &[Total], style: &NumberStyle) -> Vec<String> {
        let mut out = vec![String::new(); totals.len()];
        let mut moving = Vec::new();
        for _ in 0..=totals.len() {
            moving.clear();
            for (ix, total) in totals.iter().enumerate() {
                let doc = if total.adds() {
                    &self.filled
                } else {
                    &self.doc
                };
                let text = total.work_out(doc, style);
                let text = text.unwrap_or_else(|why| format!("!{why}"));
                if out[ix] != text {
                    self.set(&total.at, &text);
                    out[ix] = text;
                    moving.push(ix);
                }
            }
            if moving.is_empty() {
                return out;
            }
        }
        for ix in moving {
            CIRCLE.clone_into(&mut out[ix]);
        }
        out
    }
}

/// The cells in tables that have no result, with the sign that they show.
fn faults(doc: &Document) -> Vec<(Pos, String)> {
    let Ok(report) = doc_cells::report(doc) else {
        return Vec::new();
    };
    let places = doc_cells::places(doc).into_iter();
    let places = places.filter(|(_, at)| at.path.cell().is_some());
    let faults = places.filter_map(|(id, at)| match &report.cell(&id)?.last.value {
        Figure::Fault(sign) => Some((at, sign.clone())),
        _ => None,
    });
    faults.collect()
}

/// What all totals of `doc` show now.
fn worked_out(doc: &Document, totals: &mut [Total], style: &NumberStyle) -> Vec<String> {
    let work = Work::new(doc, totals, style);
    let faults = faults(doc);
    let mut out = work.clone().run(totals, style);
    if faults.is_empty() {
        return out;
    }
    let trials = TRIALS.map(|text| {
        let mut work = work.clone();
        for (at, _) in &faults {
            work.set(at, text);
        }
        work.run(totals, style)
    });
    for (ix, total) in totals.iter().enumerate() {
        // It would be something else if one of them had a result, so there is none for it either.
        if trials.iter().any(|trial| trial[ix] != out[ix]) {
            let is_near = |(at, _): &&(Pos, String)| {
                let table = at.path.cell().map(|(table, ..)| table);
                at.story == total.at.story && table.as_ref() == Some(&total.table)
            };
            let sign = faults.iter().find(is_near).map(|(_, sign)| sign.as_str());
            sign.unwrap_or("#VALUE!").clone_into(&mut out[ix]);
        }
    }
    out
}

/// Whether totals follow in this document: one with cells, or that is a report by its name. In
/// others they are what their author left.
pub(crate) fn is_report(session: &Session) -> bool {
    let path = session.path.as_ref();
    session.doc.custom_prop(doc_cells::RECORD).is_some()
        || path.is_some_and(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("slidereport"))
        })
}

/// Shows what the totals in tables come to now. As with the cells, that is no change of the
/// document. Whether anything else showed before.
pub(crate) fn show(session: &mut Session) -> bool {
    if !is_report(session) {
        return false;
    }
    let mut totals = totals(&session.doc);
    if totals.is_empty() {
        return false;
    }
    let Some(style) = style_of(&session.doc) else {
        return false;
    };
    let texts = worked_out(&session.doc, &mut totals, &style);
    let mut changed = false;
    for (total, text) in totals.iter().zip(&texts) {
        if shown(&session.doc, &total.at) != text {
            set(&mut session.doc, &total.at, text);
            changed = true;
        }
    }
    if changed {
        let unsaved = session.dirty;
        session.touch();
        session.dirty = unsaved;
    }
    changed
}

/// Updates the fields with `WordCraft`'s own command, and then the totals: printing does both at
/// once.
pub(crate) fn update(session: &mut Session, params: &Value) -> CmdResult {
    static OWN: LazyLock<Option<commands::Run>> = LazyLock::new(|| commands::own(UPDATE));
    let own = OWN.ok_or_else(|| CmdError::Failed("this program cannot update fields".into()))?;
    let done = own(session, params)?;
    show(session);
    Ok(done)
}

/// Inserts a total with `WordCraft`'s own command. That refuses one that goes by a number which is
/// not written as in the language of the text.
pub(crate) fn insert(session: &mut Session, params: &Value) -> CmdResult {
    static OWN: LazyLock<Option<commands::Run>> = LazyLock::new(|| commands::own(INSERT));
    let own = OWN.ok_or_else(|| CmdError::Failed("this program cannot add totals".into()))?;
    let why = match own(session, params) {
        Ok(done) => {
            show(session);
            return Ok(done);
        }
        Err(why) => why,
    };
    let (Some(style), Some(typed)) = (style_of(&session.doc), params["formula"].as_str()) else {
        return Err(why);
    };
    let (formula, switch) = split_switch(typed.trim());
    let mut instr = formula.to_uppercase();
    if let Some(switch) = switch {
        instr = format!("{instr} {switch}");
    }
    let Some(total) = Total::new(session.sel.focus.clone(), &instr) else {
        return Err(why);
    };
    let mut all = totals(&session.doc);
    let mut work = Work::new(&session.doc, &mut all, &style);
    work.run(&all, &style);
    let text = total.work_out(&work.doc, &style).map_err(|_| why)?;
    own(session, &json!({"formula": "=0"}))?;
    let end = &session.sel.focus;
    let at = Pos::new(
        end.story,
        end.path.clone(),
        end.off.saturating_sub(doc_cells::MARK),
    );
    if let Ok(para) = session.doc.para_mut(at.story, &at.path)
        && let Some(InlineObject::Field { instr: held, .. }) = para.object_at_mut(at.off)
    {
        held.clone_from(&instr);
    }
    set(&mut session.doc, &at, &text);
    show(session);
    Ok(json!({"result": text, "formula": instr}))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;
    use crate::testing::{Client, Window};
    use reports_cells::DateOrder;
    use wordcraft_engine::Selection;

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

    fn at(row: usize, cell: usize) -> Pos {
        let path = Path([0, row, cell, 0].map(|ix| ix.try_into().unwrap()).to_vec());
        Pos::new(StoryRef::Body, path, 0)
    }

    /// A report with a table. What begins with `=` is entered as a total.
    fn report(style: NumberStyle, rows: &[&[&str]]) -> Session {
        write_in(style);
        let mut session = Session::new(Document::new());
        commands::add_to(&mut session);
        session.path = Some("Letter.slidereport".into());
        let size = json!({"rows": rows.len(), "cols": rows[0].len()});
        session.run("insert.table", &size).unwrap();
        let all = || {
            let rows = rows.iter().enumerate();
            rows.flat_map(|(row, line)| line.iter().enumerate().map(move |(ix, t)| (row, ix, *t)))
        };
        let path = Path(vec![0]);
        let table = session.doc.table_mut(StoryRef::Body, &path).unwrap();
        for (row, ix, text) in all().filter(|(.., text)| !text.starts_with('=')) {
            table.rows[row].cells[ix] = Cell::with_text(text);
        }
        for (row, ix, text) in all().filter(|(.., text)| text.starts_with('=')) {
            session.set_selection(Selection::caret(at(row, ix)));
            session.run(INSERT, &json!({"formula": text})).unwrap();
        }
        session
    }

    fn text(session: &Session, row: usize, cell: usize) -> String {
        let table = session.doc.table(StoryRef::Body, &Path(vec![0])).unwrap();
        text_of(&table.rows[row].cells[cell])
    }

    fn write(session: &mut Session, row: usize, cell: usize, text: &str) {
        let table = session.doc.table_mut(StoryRef::Body, &Path(vec![0]));
        table.unwrap().rows[row].cells[cell] = Cell::with_text(text);
    }

    #[test]
    fn numbers_are_read_and_written_as_they_are_here() {
        let swiss = style('.', '’');
        let french = style(',', '\u{202f}');
        for (style, numbers, sum) in [
            (GREEK, ["1.234,50", "2,5"], "1.237"),
            (GREEK, ["1.234,50", "0,25"], "1.234,75"),
            (GREEK, ["2.400", "€ 1.000"], "3.400"),
            (GREEK, ["(1.500,10)", "-20"], "-1.520,10"),
            (GREEK, ["1234567,5", "0"], "1234567,50"),
            (GREEK, ["600", "700"], "1.300"),
            (ENGLISH, ["1,234.50", "2.5"], "1,237"),
            (ENGLISH, ["2,400", "0.25"], "2,400.25"),
            (swiss, ["1’234.50", "2"], "1’236.50"),
            (french, ["1\u{202f}234,50", "2"], "1\u{202f}236,50"),
        ] {
            let session = report(style, &[&[numbers[0]], &[numbers[1]], &["=SUM(ABOVE)"]]);
            assert_eq!(text(&session, 2, 0), sum, "{numbers:?}");
        }
    }

    #[test]
    fn a_picture_has_the_signs_of_here() {
        let picture = "=SUM(ABOVE) \\# \"#,##0.00\"";
        let session = report(GREEK, &[&["1.234,5"], &["1"], &[picture]]);
        assert_eq!(text(&session, 2, 0), "1.235,50");
        let session = report(GREEK, &[&["12"], &["3"], &["=SUM(ABOVE) \\* CardText"]]);
        assert_eq!(text(&session, 2, 0), "fifteen");
    }

    /// `WordCraft` refuses the first, as that is no number in English.
    #[test]
    fn a_total_can_name_a_cell_that_is_written_as_here() {
        let mut session = report(GREEK, &[&["1.234,50", "3"], &["=a1*b1", "=A2+1"]]);
        assert_eq!(text(&session, 1, 0), "3.703,50");
        assert_eq!(text(&session, 1, 1), "3.704,50");
        session.run("edit.undo", &json!({})).unwrap();
        assert_eq!(text(&session, 1, 1), "", "it is one step");

        // What is wrong everywhere still is.
        session.set_selection(Selection::caret(at(1, 1)));
        for bad in ["=A1*", "=NONE(A1)", "=C9+1"] {
            assert!(session.run(INSERT, &json!({"formula": bad})).is_err());
            assert_eq!(text(&session, 1, 1), "", "{bad}");
        }
    }

    #[test]
    fn totals_follow_each_other_in_any_order() {
        // The first goes by the last, and that by the one in between.
        let rows: [&[&str]; 4] = [
            &["1", "=SUM(A1:A1)"],
            &["2", ""],
            &["3", "=SUM(A1:A3)"],
            &["4", "=B3*2"],
        ];
        let mut session = report(GREEK, &rows);
        session.set_selection(Selection::caret(at(1, 1)));
        session.run(INSERT, &json!({"formula": "=B4+1"})).unwrap();
        assert_eq!(text(&session, 1, 1), "13");
        write(&mut session, 0, 0, "1.001");
        session.dirty = false;
        let depth = session.undo_depth();
        assert!(show(&mut session));
        let now = [0, 1, 2, 3].map(|row| text(&session, row, 1));
        assert_eq!(now, ["1.001", "2.013", "1.006", "2.012"]);
        assert!(!session.dirty && session.undo_depth() == depth);
        let rev = session.rev();
        assert!(!show(&mut session), "nothing is new");
        assert_eq!(session.rev(), rev);
    }

    #[test]
    fn a_total_that_needs_itself_does_not_grow() {
        let mut session = report(GREEK, &[&["1"], &["2"], &["=SUM(A1:A3)"]]);
        assert_eq!(text(&session, 2, 0), CIRCLE);
        assert!(!show(&mut session));
    }

    #[test]
    fn an_update_of_all_fields_leaves_them_right() {
        let mut session = report(GREEK, &[&["1.234,50"], &["2,5"], &["=SUM(ABOVE)"]]);
        session.run(UPDATE, &json!({"all": true})).unwrap();
        assert_eq!(text(&session, 2, 0), "1.237");
    }

    #[test]
    fn totals_of_other_documents_and_locked_ones_stay() {
        let mut session = report(GREEK, &[&["1"], &["2"], &["=SUM(ABOVE)"]]);
        session.path = Some("Letter.docx".into());
        write(&mut session, 0, 0, "5");
        assert!(!show(&mut session));
        session.path = Some("Letter.slidereport".into());
        let para = session
            .doc
            .para_mut(StoryRef::Body, &at(2, 0).path)
            .unwrap();
        let Some(InlineObject::Field { locked, .. }) = para.object_at_mut(0) else {
            panic!("there is no total");
        };
        *locked = true;
        assert!(!show(&mut session));
        assert_eq!(text(&session, 2, 0), "3");
    }

    #[test]
    fn a_total_follows_the_cells_of_the_project() {
        let client = Client::new();
        client.write("B1", "1234.5");
        client.write("B2", "100");
        client.write("B3", "50");
        let mut window = Window::new();
        window.save_as(&client.report());
        window.run("insert.table", json!({"rows": 4, "cols": 1}));
        for (row, value) in [(0, "1234,5"), (1, "100"), (2, "50")] {
            let caret = Selection::caret(at(row, 0));
            window.app.word.session.set_selection(caret);
            window.link(value);
        }
        let caret = Selection::caret(at(3, 0));
        window.app.word.session.set_selection(caret);
        window.run(INSERT, json!({"formula": "=SUM(ABOVE)"}));
        window.settle();
        let total = |window: &Window| text(&window.app.word.session, 3, 0).trim().to_owned();
        assert_eq!(total(&window), "1384,50", "as the numbers above it");

        for (place, written, sum) in [
            ("B1", "2000", "2150"),
            // In Word a sum from below would end there and give 50.
            ("B2", "", "2050"),
            // There is no sum without it.
            ("B2", "=1/0", "#DIV/0!"),
            ("B2", "1", "2051"),
        ] {
            client.write(place, written);
            window.wait(sum, |window| total(window) == sum);
        }

        // An undo brings back the document of then, with its total.
        window.write(" ");
        client.write("B1", "3000");
        window.wait("the sum", |window| total(window) == "3051");
        window.ask("edit.undo");
        window.step(Vec::new());
        assert_eq!(total(&window), "3051");
    }

    /// Its window suggests the sum, and takes it.
    #[test]
    fn the_window_for_a_total_reads_numbers_as_written_here() {
        let client = Client::new();
        let mut window = Window::new();
        window.save_as(&client.report());
        window.run("insert.table", json!({"rows": 2, "cols": 1}));
        write(&mut window.app.word.session, 0, 0, "1.234,50");
        let caret = Selection::caret(at(1, 0));
        window.app.word.session.set_selection(caret);
        window.ask(INSERT);
        window.click("OK");
        assert_eq!(text(&window.app.word.session, 1, 0), "1.234,50");
    }
}

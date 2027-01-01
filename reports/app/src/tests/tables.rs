// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reports with a table, for the tests of totals and of a switch of their number format.

use reports_cells::{DateOrder, NumberStyle};
use serde_json::json;
use wordcraft_doc::{
    Cell, CharProps, Document, InlineObject, Paragraph, Path, Pos, StoryRef, Table,
};
use wordcraft_engine::Session;

use crate::testing::Window;
use crate::{commands, totals};

pub(super) const ENGLISH: NumberStyle = NumberStyle {
    decimal: '.',
    group: ',',
    order: DateOrder::DayMonthYear,
    date: '/',
};

pub(super) fn at(row: usize, cell: usize) -> Pos {
    let path = Path([0, row, cell, 0].map(|ix| ix.try_into().unwrap()).to_vec());
    Pos::new(StoryRef::Body, path, 0)
}

pub(super) fn table(session: &mut Session) -> &mut Table {
    let table = session.doc.table_mut(StoryRef::Body, &Path(vec![0]));
    table.unwrap()
}

pub(super) fn field(instr: &str, result: &str) -> InlineObject {
    InlineObject::Field {
        instr: instr.into(),
        result: result.into(),
        locked: false,
        dirty: false,
        code: false,
        form: String::new(),
    }
}

/// A report with a table, as it comes from a file: what begins with `=` is a total that shows
/// what follows a `|`.
pub(super) fn report(style: NumberStyle, rows: &[&[&str]]) -> Session {
    totals::write_in(style);
    let mut session = Session::new(Document::new());
    commands::add_to(&mut session);
    session.path = Some("Letter.slidereport".into());
    let size = json!({"rows": rows.len(), "cols": rows[0].len()});
    session.run("insert.table", &size).unwrap();
    for (row, line) in rows.iter().enumerate() {
        for (ix, text) in line.iter().enumerate() {
            if text.starts_with('=') {
                let (instr, result) = text.split_once('|').unwrap_or((text, ""));
                let para = session.doc.para_mut(StoryRef::Body, &at(row, ix).path);
                let object = field(instr, result);
                let look = CharProps::default();
                para.unwrap().insert_object(0, object, &look).unwrap();
            } else {
                table(&mut session).rows[row].cells[ix] = Cell::with_text(text);
            }
        }
    }
    session
}

pub(super) fn cell_text(session: &Session, row: usize, cell: usize) -> String {
    let table = session.doc.table(StoryRef::Body, &Path(vec![0])).unwrap();
    let blocks = table.rows[row].cells[cell].blocks.iter();
    let texts = blocks.filter_map(|block| block.as_para().map(Paragraph::plain_text));
    texts.collect::<Vec<_>>().join("\n")
}

pub(super) fn switch(session: &mut Session, to: NumberStyle) {
    let params = json!({"numbers": to});
    session.run(commands::NUMBERS, &params).unwrap();
}

pub(super) fn lines(window: &Window) -> Vec<String> {
    window.text().lines().map(str::to_owned).collect()
}

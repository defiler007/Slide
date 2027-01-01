// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

#![allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use super::*;
use crate::Error;

const GREEK: NumberStyle = NumberStyle {
    decimal: ',',
    group: '.',
    order: DateOrder::DayMonthYear,
    date: '/',
};

#[test]
fn numbers_are_written_as_the_region_does() {
    let of = NumberStyle::of_marks;
    let greek = of(Some(','), Some('.'), Some('/'), Some("d/M/yyyy"));
    assert_eq!(greek.number(1234.5, Shape::Number(2)), "1.234,50");
    assert_eq!(greek.number(46387., Shape::Date), "31/12/2026");
    let american = of(Some('.'), Some(','), Some('/'), Some("M/d/yyyy"));
    assert_eq!(american.number(46387., Shape::Date), "12/31/2026");
    let swedish = of(Some(','), Some('\u{a0}'), Some('-'), Some("yyyy-MM-dd"));
    assert_eq!(swedish.number(46387., Shape::Date), "2026-12-31");
    // Marks that can't be told apart, or none at all.
    let odd = of(Some('.'), Some('.'), None, None);
    assert_eq!(odd, NumberStyle::default());
}

/// A header, two rows to fill in and a sum.
fn sheet() -> Table {
    let mut table = Table::new(3, 4);
    for (name, text) in [("A1", "Item"), ("B1", "Amount"), ("A4", "Total")] {
        write(&mut table, name, text);
        set(&mut table, name, Change::Locked(true));
    }
    set(&mut table, "C1", Change::Locked(true));
    write(&mut table, "B4", "=x");
    table
}

fn id(table: &Table, name: &str) -> CellId {
    let column = usize::from(name.as_bytes()[0] - b'A');
    let row: usize = name[1..].parse().unwrap();
    CellId::new(&table.rows[row - 1].id, &table.columns[column].id)
}

fn write(table: &mut Table, name: &str, text: &str) {
    let edit = TableEdit::Write(vec![(id(table, name), text.to_owned())]);
    table.edit(&edit).unwrap();
}

fn set(table: &mut Table, name: &str, change: Change) {
    let part = Part::Cells(vec![id(table, name)]);
    table.edit(&TableEdit::Set(part, change)).unwrap();
}

fn setup(table: &Table, name: &str) -> Setup {
    let grid = table.grid(None);
    grid.cell(&id(table, name)).unwrap().setup
}

/// The texts of a table, row by row.
fn texts(table: &Table, entries: &TableEntries) -> Vec<String> {
    let grid = table.grid(Some(entries));
    let row = |row: &GridRow| {
        let cells = row.cells.iter().map(|cell| cell.text.as_str());
        cells.collect::<Vec<_>>().join("|")
    };
    grid.rows.iter().map(row).collect()
}

fn block(text: &str) -> Vec<Vec<String>> {
    clipboard_cells(text)
}

#[test]
fn what_is_typed_is_stored_the_same_for_everyone() {
    let cases = [
        // Typed, stored from English and from Greek figures.
        ("1,234.5", "1234.5", "1,234.5"),
        ("1.234,5", "1.234,5", "1234.5"),
        ("1.234", "1.234", "1234"),
        ("1234.56", "1234.56", "1234.56"),
        ("(1 234)", "-1234", "-1234"),
        ("-0", "0", "0"),
        ("€ 25", "25", "25"),
        ("5%", "5%", "5%"),
        ("5 %", "5%", "5%"),
        ("12,50 %", "12.50%", "12.50%"),
        ("1 234 %", "1234%", "1234%"),
        ("(5 %)", "-5%", "-5%"),
        ("5 % %", "5 % %", "5 % %"),
        ("%", "%", "%"),
        ("007", "007", "007"),
        ("210 1234567", "210 1234567", "210 1234567"),
        ("1234567890123456", "1234567890123456", "1234567890123456"),
        ("123456789012345", "123456789012345", "123456789012345"),
        ("- 5", "-5", "-5"),
        ("- 1000", "-1000", "-1000"),
        ("- item", "- item", "- item"),
        ("true", "TRUE", "TRUE"),
        ("'FALSE", "'FALSE", "'FALSE"),
        ("'true", "true", "true"),
        ("31/12/2026", "2026-12-31", "2026-12-31"),
        ("1/2/26", "2026-02-01", "2026-02-01"),
        ("5.1.26", "5.1.26", "5.1.26"),
        ("31/02/2026", "31/02/2026", "31/02/2026"),
        ("'12", "'12", "'12"),
        ("  text ", "text", "text"),
        ("-", "-", "-"),
        ("", "", ""),
    ];
    for (typed, english, greek) in cases {
        assert_eq!(
            NumberStyle::default().stored(typed, None),
            english,
            "{typed}"
        );
        assert_eq!(GREEK.stored(typed, None), greek, "{typed} in Greek");
    }
    assert_eq!(GREEK.stored("5", Some(Shape::Percent(0))), "5%");
    assert_eq!(GREEK.stored("0,5", Some(Shape::Text)), "0,5");
    assert_eq!(GREEK.stored("12", Some(Shape::Text)), "'12");
}

#[test]
fn what_is_stored_can_be_changed_and_stays_the_same() {
    for style in [NumberStyle::default(), GREEK] {
        for stored in [
            "1234.5",
            "-3",
            "5.25%",
            "2026-12-31",
            "'12",
            "TRUE",
            "'TRUE",
            "true",
            "a text",
            "007",
            "=x",
            "",
        ] {
            let typed = style.typed(stored);
            assert_eq!(style.stored(&typed, None), stored, "{typed}");
        }
    }
    assert_eq!(GREEK.typed("1234.5"), "1234,5");
    assert_eq!(GREEK.typed("2026-12-31"), "31/12/2026");
    // A text that is a number for one person and not for another keeps its mark.
    assert_eq!(GREEK.typed("1.234,5"), "'1.234,5");
    assert_eq!(GREEK.stored("'1.234,5", None), "1.234,5");
}

#[test]
fn numbers_are_shown_as_asked() {
    let show = |stored: &str, shape| Figure::read(stored).shown(Some(shape), &GREEK);
    assert_eq!(show("1234567.891", Shape::Number(2)), "1.234.567,89");
    assert_eq!(show("-1234", Shape::Number(0)), "-1.234");
    assert_eq!(show("-0.001", Shape::Number(2)), "0,00");
    assert_eq!(show("1.005", Shape::Number(2)), "1,01");
    assert_eq!(show("2.675", Shape::Number(2)), "2,68");
    assert_eq!(show("999.999", Shape::Number(2)), "1.000,00");
    assert_eq!(show("0.0725", Shape::Percent(1)), "7,3%");
    assert_eq!(show("5.5%", Shape::General), "5,5%");
    assert_eq!(show("0.1", Shape::General), "0,1");
    assert_eq!(show("1e5", Shape::Number(2)), "1e5");
    assert_eq!(show("2026-12-31", Shape::Number(0)), "46.387");
    assert_eq!(show("46387", Shape::Date), "31/12/2026");
    assert_eq!(show("text", Shape::Number(2)), "text");
    assert_eq!(
        NumberStyle::default().number(0.1 + 0.2, Shape::General),
        "0.3"
    );
    assert_eq!(NumberStyle::default().number(1e-12, Shape::General), "0");
}

#[test]
fn dates_are_counted_like_in_a_spreadsheet() {
    for (date, number) in [
        ("1900-03-01", 61.),
        ("2000-02-29", 36_585.),
        ("2024-12-31", 45_657.),
        ("2100-03-01", 73_110.),
        ("9999-12-31", 2_958_465.),
    ] {
        assert_eq!(Figure::read(date), Figure::Number(number, Shape::Date));
        let iso = NumberStyle {
            order: DateOrder::YearMonthDay,
            date: '-',
            ..GREEK
        };
        assert_eq!(iso.number(number, Shape::Date), date);
    }
}

#[test]
fn a_block_from_a_spreadsheet_is_read() {
    let cells = block("a\t\"two\nlines\"\t\"say \"\"hi\"\"\"\r\n12\"\t\"open\tx\r\n");
    assert_eq!(
        cells,
        [
            vec!["a", "two\nlines", "say \"hi\""],
            vec!["12\"", "\"open", "x"]
        ]
    );
    let first = cells[..1].to_vec();
    assert_eq!(block(&clipboard_text(&first)), first);
    assert_eq!(block("one"), [["one"]]);
    assert_eq!(block("a\n\nb"), [["a"], [""], ["b"]]);
}

#[test]
fn the_most_exact_setting_counts() {
    let mut table = Table::new(3, 3);
    let (row, column) = (table.rows[0].id.clone(), table.columns[1].id.clone());
    let mut edit = |part: Part, change| table.edit(&TableEdit::Set(part, change)).unwrap();
    edit(Part::Table, Change::Bold(true));
    edit(Part::Row(row.clone()), Change::Locked(true));
    edit(Part::Column(column.clone()), Change::Bold(false));
    assert_eq!(setup(&table, "A1").bold, Some(true));
    assert_eq!(setup(&table, "B1").bold, Some(false));
    assert_eq!(setup(&table, "B1").locked, Some(true));
    assert_eq!(setup(&table, "B2").locked, None);

    // Setting a whole column reaches the cell in a row that says otherwise.
    let part = Part::Column(column);
    table
        .edit(&TableEdit::Set(part, Change::Locked(false)))
        .unwrap();
    assert_eq!(setup(&table, "B1").locked, Some(false));
    assert_eq!(setup(&table, "A1").locked, Some(true));
    // And setting the row again reaches that cell.
    let part = Part::Row(row);
    table
        .edit(&TableEdit::Set(part, Change::Locked(true)))
        .unwrap();
    assert_eq!(setup(&table, "B1").locked, Some(true));

    // A look takes the place of what was set for looks, not of the rest.
    set(&mut table, "B1", Change::Shape(Shape::Number(2)));
    set(&mut table, "B1", Change::Fill(Paint::Rgb(0xff0000)));
    set(&mut table, "B1", Change::Preset(Preset::Total));
    let now = setup(&table, "B1");
    assert_eq!(now.fill, None);
    assert_eq!((now.preset, now.bold), (Some(Preset::Total), Some(false)));
    assert_eq!(
        (now.shape, now.locked),
        (Some(Shape::Number(2)), Some(true))
    );
    table
        .edit(&TableEdit::Set(Part::Table, Change::Locked(false)))
        .unwrap();
    assert_eq!(setup(&table, "B1").locked, Some(false));
}

#[test]
fn authors_add_and_take_out_rows_and_columns() {
    let mut table = sheet();
    let row = |table: &Table, ix: usize| table.rows[ix].id.clone();
    let insert = |table: &mut Table, ix: usize| {
        let beside = row(table, ix);
        let edit = TableEdit::InsertRow {
            beside,
            after: true,
        };
        table.edit(&edit).unwrap();
    };
    insert(&mut table, 0);
    let none = TableEntries::default();
    assert_eq!(
        texts(&table, &none),
        ["Item|Amount|", "||", "||", "||", "Total|=x|"]
    );
    assert_eq!(setup(&table, "A2").locked, None);
    let beside = table.columns[1].id.clone();
    let edit = TableEdit::InsertColumn {
        beside,
        after: false,
    };
    table.edit(&edit).unwrap();
    assert_eq!(texts(&table, &none)[0], "Item||Amount|");
    // The formula's lock is not for the new cell.
    assert_eq!(setup(&table, "B5").locked, None);

    let all = table.rows.iter().map(|row| row.id.clone()).collect();
    let refused = table.edit(&TableEdit::DeleteRows(all));
    assert!(matches!(refused, Err(Error::LastOfTable)));
    let gone = row(&table, 1);
    table
        .edit(&TableEdit::DeleteRows(vec![gone.clone()]))
        .unwrap();
    let late = table.edit(&TableEdit::Set(Part::Row(gone), Change::Bold(true)));
    assert!(matches!(late, Err(Error::CellGone)));

    let at = id(&table, "C4");
    let cells = block("1\t2\t3\n4\t5\t6");
    table
        .edit(&TableEdit::Paste {
            at: at.clone(),
            cells,
            brought: Brought::default(),
        })
        .unwrap();
    assert_eq!((table.rows.len(), table.columns.len()), (5, 5));
    assert_eq!(texts(&table, &none)[4], "||4|5|6");
    let cells = vec![vec![String::new(); MAX_COLUMNS]];
    let full = table.edit(&TableEdit::Paste {
        at,
        cells,
        brought: Brought::default(),
    });
    assert!(matches!(full, Err(Error::TableFull)));
}

#[test]
fn users_write_only_in_open_cells() {
    let mut table = sheet();
    write(&mut table, "C2", "5%");
    let mut entries = TableEntries::default();
    assert!(!entries.write(&table, &id(&table, "A1"), "x"));
    assert!(!entries.write(&table, &id(&table, "B4"), "x"));
    assert!(entries.write(&table, &id(&table, "B2"), "10"));
    assert!(entries.write(&table, &id(&table, "C2"), ""));
    assert_eq!(texts(&table, &entries)[1], "|10|");
    assert!(entries.write(&table, &id(&table, "C2"), "5%"));
    assert!(entries.write(&table, &id(&table, "B2"), ""));
    assert!(entries.is_empty(), "as the author has it");

    // What was entered before a cell was locked does not count, and is not lost.
    entries.write(&table, &id(&table, "B2"), "10");
    set(&mut table, "B2", Change::Locked(true));
    assert_eq!(texts(&table, &entries)[1], "||5%");
    assert!(!entries.fits(&table));
    set(&mut table, "B2", Change::Locked(false));
    assert_eq!(texts(&table, &entries)[1], "|10|5%");
}

#[test]
fn users_add_rows_that_are_like_the_one_beside() {
    let mut table = sheet();
    write(&mut table, "C2", "=y");
    let mut entries = TableEntries::default();
    let second = table.rows[1].id.clone();
    let below = entries.add_row(&table, &second, true).unwrap();
    entries.write(&table, &CellId::new(&below, &table.columns[1].id), "7");
    let next = entries.add_row(&table, &below, true).unwrap();
    entries.write(&table, &CellId::new(&next, &table.columns[1].id), "8");
    assert_eq!(
        texts(&table, &entries),
        ["Item|Amount|", "||=y", "|7|=y", "|8|=y", "||", "Total|=x|"]
    );
    // Beside a title it is a row of its own.
    let last = table.rows[3].id.clone();
    let own = entries.add_row(&table, &last, false).unwrap();
    assert!(entries.write(&table, &CellId::new(&own, &table.columns[0].id), "Other"));
    assert_eq!(texts(&table, &entries)[5], "Other||");

    // The one after a deleted row stays where it is. Titles and sums cannot go.
    let first = table.rows[0].id.clone();
    let gone = entries.delete_rows(&table, &[below, second, last, first.clone()]);
    assert_eq!(gone, 2);
    assert_eq!(
        texts(&table, &entries),
        ["Item|Amount|", "|8|=y", "||", "Other||", "Total|=x|"]
    );
    let top = entries.add_row(&table, &first, false).unwrap();
    assert_eq!(table.grid(Some(&entries)).rows[0].id, top);
    table.fixed_rows = true;
    assert_eq!(entries.add_row(&table, &first, false), None);
    assert_eq!(entries.delete_rows(&table, &[top]), 0);
}

#[test]
fn a_pasted_block_makes_room_among_rows_that_are_alike() {
    let table = sheet();
    let at = id(&table, "A2");
    let mut entries = TableEntries::default();
    let done = entries.paste(
        &table,
        &at,
        &block("a\t1\nb\t2\nc\t3\nd\t4"),
        ("", &Hidden::default()),
    );
    assert_eq!((done.filled, done.left_out), (8, 0));
    assert_eq!(
        texts(&table, &entries),
        ["Item|Amount|", "a|1|", "b|2|", "c|3|", "d|4|", "Total|=x|"]
    );
    let mut fixed = table.clone();
    fixed.fixed_rows = true;
    let mut entries = TableEntries::default();
    let done = entries.paste(
        &fixed,
        &at,
        &block("a\t1\nb\t2\nc\t3\nd\t4"),
        ("", &Hidden::default()),
    );
    assert_eq!((done.filled, done.left_out), (4, 4));
    // A form is filled in place, past what is locked.
    let mut form = Table::new(2, 3);
    for (name, text) in [
        ("A1", "Profit"),
        ("A2", "Share"),
        ("A3", "Sum"),
        ("B2", "=x"),
    ] {
        write(&mut form, name, text);
        set(&mut form, name, Change::Locked(true));
    }
    let mut entries = TableEntries::default();
    entries.paste(
        &form,
        &id(&form, "B1"),
        &block("1\n2\n3\n4"),
        ("", &Hidden::default()),
    );
    assert_eq!(texts(&form, &entries), ["Profit|1", "Share|=x", "Sum|3"]);
}

#[test]
fn only_what_users_may_change_is_saved() {
    let mut table = sheet();
    let mut held = TableEntries::default();
    held.write(&table, &id(&table, "B2"), "10");
    let mut sent = held.clone();
    sent.cells.insert(id(&table, "A1"), "mine".into());
    sent.cells.insert(CellId::new("no", "where"), "x".into());
    sent.cells.insert(id(&table, "B3"), "20".into());
    sent.removed.insert(table.rows[0].id.clone());
    let new = sent.add_row(&table, &table.rows[2].id, true).unwrap();
    let saved = sent.allowed(&table, &held);
    assert_eq!(saved.cells.len(), 2);
    assert_eq!(saved.cells[&id(&table, "B3")], "20");
    assert!(saved.removed.is_empty());
    assert_eq!(saved.added[0].id, new);

    // Locked since: what is there stays, whatever is sent.
    set(&mut table, "B2", Change::Locked(true));
    table.fixed_rows = true;
    sent.cells.remove(&id(&table, "B2"));
    sent.cells.insert(id(&table, "B2"), "11".into());
    let saved = sent.allowed(&table, &held);
    assert_eq!(saved.cells[&id(&table, "B2")], "10");
    assert!(saved.added.is_empty());
}

#[test]
fn two_people_in_one_table_keep_each_others_figures() {
    let table = sheet();
    let (second, third) = (table.rows[1].id.clone(), table.rows[2].id.clone());
    let mut base = TableEntries::default();
    base.write(&table, &id(&table, "B2"), "1");
    let added = base.add_row(&table, &third, true).unwrap();
    let (mut mine, mut theirs) = (base.clone(), base.clone());
    mine.write(&table, &id(&table, "B2"), "2");
    theirs.write(&table, &id(&table, "B3"), "3");
    let my_row = mine.add_row(&table, &second, true).unwrap();
    let their_row = theirs.add_row(&table, &second, true).unwrap();
    theirs.delete_rows(&table, std::slice::from_ref(&added));
    let (out, clash) = TableEntries::merged(&base, &mine, &theirs);
    assert!(!clash);
    assert_eq!(out.cells[&id(&table, "B2")], "2");
    assert_eq!(out.cells[&id(&table, "B3")], "3");
    let grid = table.grid(Some(&out));
    let rows: Vec<&str> = grid.rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(rows[1..4], [&second, &my_row, &their_row]);
    assert!(!rows.contains(&added.as_str()));
    let same = TableEntries::merged(&base, &mine, &base);
    assert_eq!(same, (mine.clone(), false));

    // The same cell, and a row that one deleted while the other wrote in it.
    theirs.write(&table, &id(&table, "B2"), "4");
    let cell = CellId::new(&added, &table.columns[1].id);
    mine.write(&table, &cell, "5");
    let (out, clash) = TableEntries::merged(&base, &mine, &theirs);
    assert!(clash);
    assert_eq!(out.cells[&id(&table, "B2")], "2");
    assert_eq!(out.cells[&cell], "5");
    assert!(out.added.iter().any(|row| row.id == added));

    // One of the author's rows.
    let (mut mine, mut theirs) = (base.clone(), base.clone());
    mine.delete_rows(&table, std::slice::from_ref(&third));
    assert!(
        TableEntries::merged(&base, &mine, &theirs)
            .0
            .removed
            .contains(&third)
    );
    assert!(
        TableEntries::merged(&base, &theirs, &mine)
            .0
            .removed
            .contains(&third)
    );
    theirs.write(&table, &id(&table, "B3"), "3");
    for (one, other) in [(&mine, &theirs), (&theirs, &mine)] {
        let (out, clash) = TableEntries::merged(&base, one, other);
        assert!(clash && out.removed.is_empty());
        assert_eq!(out.cells[&id(&table, "B3")], "3");
    }
}

#[test]
fn a_table_is_done_once_what_is_required_is_filled() {
    let mut table = sheet();
    let open = |table: &Table, entries: &TableEntries| -> Vec<(String, bool)> {
        let grid = table.grid(Some(entries));
        let cells = grid.open_cells().into_iter();
        cells.map(|cell| (cell.name, cell.misfit)).collect()
    };
    let mut entries = TableEntries::default();
    assert_eq!(open(&table, &entries), [("A2".into(), false)]);
    entries.write(&table, &id(&table, "C3"), "x");
    assert!(open(&table, &entries).is_empty());

    set(&mut table, "B2", Change::Required(true));
    set(&mut table, "B3", Change::Shape(Shape::Number(2)));
    entries.write(&table, &id(&table, "B3"), "about 20");
    assert_eq!(
        open(&table, &entries),
        [("B2".into(), false), ("B3".into(), true)]
    );
    entries.write(&table, &id(&table, "B2"), "0");
    entries.write(&table, &id(&table, "B3"), "20");
    assert!(open(&table, &entries).is_empty());

    // Nothing to fill in: nothing to wait for.
    let mut titles = Table::new(1, 1);
    write(&mut titles, "A1", "Read this");
    set(&mut titles, "A1", Change::Locked(true));
    assert!(open(&titles, &TableEntries::default()).is_empty());
}

#[test]
fn a_table_in_a_file_says_no_more_than_it_has_to() {
    let mut table = Table::new(1, 1);
    let bare = serde_json::to_value(&table).unwrap();
    assert_eq!(bare["rows"][0].as_object().unwrap().len(), 1);
    write(&mut table, "A1", "x");
    set(&mut table, "A1", Change::Shape(Shape::Number(2)));
    let json = serde_json::to_string(&table).unwrap();
    assert_eq!(serde_json::from_str::<Table>(&json).unwrap(), table);
    let mut entries = TableEntries::default();
    entries.write(&table, &id(&table, "A1"), "1");
    let json = serde_json::to_string(&entries).unwrap();
    let key = String::from(id(&table, "A1"));
    assert_eq!(json, format!("{{\"cells\":{{\"{key}\":\"1\"}}}}"));
    assert_eq!(
        serde_json::from_str::<TableEntries>(&json).unwrap(),
        entries
    );
    assert_eq!((column_name(0), column_name(25)), ("A".into(), "Z".into()));
    assert_eq!(column_name(26), "AA");
}

#[test]
fn a_title_in_a_column_of_numbers_is_left_alone() {
    let mut table = sheet();
    let column = Part::Column(table.columns[1].id.clone());
    let set = TableEdit::Set(column, Change::Shape(Shape::Percent(0)));
    table.edit(&set).unwrap();
    let mut entries = TableEntries::default();
    entries.write(&table, &id(&table, "B2"), "5%");
    assert_eq!(table.grid(Some(&entries)).open_cells(), []);
    entries.write(&table, &id(&table, "B3"), "much");
    let open = table.grid(Some(&entries)).open_cells();
    let open: Vec<_> = open.iter().map(|cell| cell.name.as_str()).collect();
    assert_eq!(open, ["B3"]);
}

#[test]
fn small_numbers_are_numbers_however_many_zeros_they_start_with() {
    for text in ["0.333333333333333", "0.000012345678901234", "0", "-0.5"] {
        assert!(matches!(Figure::read(text), Figure::Number(..)), "{text}");
        let greek = text.replace('.', ",");
        assert_eq!(GREEK.stored(&greek, None), text);
    }
    for text in ["1234567890123456", "0.1234567890123456", "007", "00.5"] {
        assert!(matches!(Figure::read(text), Figure::Text(_)), "{text}");
    }
}

#[test]
fn the_lock_of_a_formula_goes_with_it() {
    let mut table = sheet();
    write(&mut table, "C2", "=x");
    assert_eq!(setup(&table, "C2").locked, Some(true));
    write(&mut table, "C2", "");
    assert_ne!(setup(&table, "C2").locked, Some(true));
    // One that the author locked with a text in it stays locked.
    write(&mut table, "A1", "");
    assert_eq!(setup(&table, "A1").locked, Some(true));
}

#[test]
fn rows_stay_in_order_when_one_of_them_goes() {
    let table = sheet();
    let third = table.rows[2].id.clone();
    let mut entries = TableEntries::default();
    let x = entries.add_row(&table, &third, true).unwrap();
    let y = entries.add_row(&table, &third, true).unwrap();
    let z = entries.add_row(&table, &x, true).unwrap();
    let w = entries.add_row(&table, &x, true).unwrap();
    let order = |entries: &TableEntries| -> Vec<String> {
        let rows = table.grid(Some(entries)).rows.into_iter();
        rows.filter(|row| row.added).map(|row| row.id).collect()
    };
    assert_eq!(order(&entries), [&y, &x, &w, &z].map(String::clone));
    let was = entries.clone();
    entries.delete_rows(&table, std::slice::from_ref(&x));
    assert_eq!(order(&entries), [&y, &w, &z].map(String::clone));
    // Taken back, it is where it was.
    let (back, _) = TableEntries::merged(&entries, &entries, &was);
    assert_eq!(order(&back), order(&was));
}

#[test]
fn taking_a_change_back_leaves_what_came_since() {
    let table = sheet();
    let (two, three) = (id(&table, "B2"), id(&table, "B3"));
    let was = TableEntries::default();
    let mut next = was.clone();
    next.write(&table, &two, "10");
    next.write(&table, &three, "11");
    let mut now = next.clone();
    now.write(&table, &two, "20");
    let (back, _) = TableEntries::merged(&next, &now, &was);
    assert_eq!(back.cells.get(&two).map(String::as_str), Some("20"));
    assert_eq!(back.cells.get(&three), None);
}

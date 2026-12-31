// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A report never has another number than Slide for the same thing without saying so.

use super::direct::{client, direct, seen};
use super::*;

/// What `formula` comes to in A3 of the table in Slide, and in a report, where the cells between
/// `{` and `}` are those of the checklist.
fn both(client: &Client, formula: &str) -> [Value; 2] {
    client.write("A3", &formula.replace(['{', '}'], ""));
    let report = client.report(vec![
        client.link("slide", &client.table, Some(client.at("A3"))),
        cell_of(
            "own",
            Kind::Formula {
                formula: String::new(),
            },
        ),
    ]);
    let source = Snapshot::read(&client.root).unwrap();
    let names = Names::new(&report, Some(&source), &NumberStyle::default());
    let typed = formula.replace('{', "LOA!").replace('}', "");
    let formula = names.read(&typed).unwrap();
    let mut report = report;
    report.cells[1].kind = Kind::Formula { formula };
    let shown = work_out(&report, Ok(&source), &NumberStyle::default());
    // How a TRUE that is shown and one for formulas are told apart is nothing to see.
    [0, 1].map(|ix| match &shown[ix].held.value {
        Value::Truth(_) => Value::Text(shown[ix].text.clone()),
        value => value.clone(),
    })
}

#[test]
fn formulas_come_to_the_same_as_in_slide() {
    let client = client();
    client.write("A2", "4");
    let formulas = [
        "={A1}",
        "={A1}=TRUE",
        "=IF({A1}=FALSE,1,0)",
        "=AND({A1},TRUE)",
        "=OR({A1})",
        "=NOT({A1})",
        "={A1}*1",
        "=SUM({A1:A2})",
        "=COUNT({A1:A2})",
        "=COUNTA({A1:A2})",
        "=COUNTIF({A1:B2},\">0\")",
        "=ISTEXT({A1})",
        "=ISBLANK({A1})",
        "=IFERROR({A1},7)",
        "=INDEX({A1:B2},2,1)",
        "=LEN({A1})",
    ];
    let values = [
        "",
        "5",
        "5%",
        "-3.5",
        "2026-12-31",
        "'007",
        "TRUE",
        "Ναι",
        "=5>3",
        "=5<3",
        "=\"\"",
        "=1/0",
        "=NA()",
        "=A1",
        "=\"5\"",
        "=1E300*1E5",
        "=-1E-9",
    ];
    for value in values {
        client.write("A1", value);
        for formula in formulas {
            let [slide, own] = both(&client, formula);
            let is_same = match (&slide, &own) {
                (Value::Number(a, _), Value::Number(b, _)) => a.to_bits() == b.to_bits(),
                // Only a text without letters has a cell of its own.
                (Value::Text(text), Value::Empty) | (Value::Empty, Value::Text(text)) => {
                    text.is_empty()
                }
                _ => slide == own,
            };
            assert!(is_same, "{formula} over {value}: {slide:?} is not {own:?}");
        }
    }
}

/// They would come to 0 or 1 without a word.
#[test]
fn functions_that_go_by_the_place_of_a_cell_are_not_taken() {
    let client = client();
    let source = Snapshot::read(&client.root).unwrap();
    let names = Names::new(&client.report(Vec::new()), Some(&source), &GREEK);
    for (typed, called) in [
        ("=SUM(OFFSET(LOA!B1;0;0;3;1))", "OFFSET"),
        ("=1+ row (LOA!B3)", "ROW"),
        ("=COLUMN(LOA!B3)", "COLUMN"),
        ("=INDIRECT(\"LOA!B1\")", "INDIRECT"),
    ] {
        let bad = BadEntry::ByPlace(called.into());
        assert_eq!(names.read(typed), Err(bad), "{typed}");
    }
    assert!(names.read("=ROWS(LOA!B1:B3)&\"OFFSET(\"").is_ok());
}

/// Another checklist with a table of one column with these formulas. Returns links to its cells.
fn other(client: &Client, formulas: &[&str], tags: &[(u64, &str)]) -> Vec<Cell> {
    let docs = docs_dir(&client.root);
    let path = create_checklist(&client.root, &docs, "Sums", &me()).unwrap();
    let made = add_table_step(&path, None, 1, formulas.len(), &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap();
    update_step(&path, &step.id, "SUM", "Say", AnswerType::Table, &me()).unwrap();
    let lists = [client.list(), load_checklist(&path).unwrap()];
    let book = Book::of_lists(&lists).with_tag_names(tags.iter().copied());
    let style = NumberStyle::default();
    let rows = step.grid(None).unwrap().rows;
    let ids: Vec<CellId> = rows.iter().map(|row| row.cells[0].id.clone()).collect();
    let writes = ids.iter().zip(formulas);
    let writes = writes.map(|(id, typed)| {
        let text = book.read(&step.id, id, typed, &style).unwrap();
        (id.clone(), text)
    });
    edit_table(
        &path,
        &step.id,
        &[TableEdit::Write(writes.collect())],
        &me(),
    )
    .unwrap();
    let links = ids.into_iter().zip(formulas);
    let links = links.map(|(id, typed)| {
        let kind = Kind::Link {
            list: made.id.clone(),
            step: step.id.clone(),
            cell: Some(id),
        };
        cell_of(&typed.replace(|c: char| !c.is_alphanumeric(), ""), kind)
    });
    links.collect()
}

fn why(shown: &[Shown]) -> Vec<Option<Gone>> {
    shown.iter().map(|cell| cell.gone).collect()
}

/// What such a formula comes to shows nothing of what it lacks.
#[test]
fn a_number_that_lacks_something_of_a_damaged_checklist_is_the_last_one() {
    let client = client();
    let state = save_project_tag(&client.root, &me(), None, "Cash", "", 0).unwrap();
    let tag = state.tags.last().unwrap().id;
    let tagged = [client.at("B1")];
    set_cell_tags(&client.path, &client.table, &tagged, &[tag], None, &me()).unwrap();
    let formulas = [
        "=IFERROR(LOA!B1,0)",
        "=SUMTAG(\"Cash\")",
        "=COUNTTAG(\"Cash\")",
        "=IFERROR(A2+1,1)",
        "=5+5",
    ];
    let mut report = client.report(other(&client, &formulas, &[(tag, "Cash")]));
    direct(&client, &mut report, "own", "=SUM(SUM!A1:A2)");
    let report = seen(&client, &report);
    let want = ["2400000", "2400000", "1", "2400001", "10", "4800000"];
    assert_eq!(texts(&client.shown(&report)), want);
    std::fs::write(&client.path, "{").unwrap();
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), want);
    let old = Some(Gone::Unreadable);
    assert_eq!(why(&shown), [old, old, old, old, None, old]);
}

/// The folder of a team, or one on a drive that is away.
#[test]
fn what_is_in_a_folder_that_cannot_be_reached_is_not_called_gone() {
    let mut client = client();
    let shared = client.dir.path().join("Κοινά");
    std::fs::create_dir(&shared).unwrap();
    let at = docs_dir(&client.root).join("Κοινά");
    link(&at, &shared);
    let path = at.join("Planning.list");
    std::fs::rename(&client.path, &path).unwrap();
    client.path = path;
    let mut cells = other(&client, &["=LOA!B1+1"], &[]);
    cells.push(client.link("a", &client.table, Some(client.at("B1"))));
    let report = seen(&client, &client.report(cells));
    let away = client.dir.path().join("Away");
    std::fs::rename(&shared, &away).unwrap();
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["2400001", "2400000"]);
    assert_eq!(why(&shown), [Some(Gone::Unreadable); 2]);
    std::fs::rename(&away, &shared).unwrap();
    assert_eq!(why(&client.shown(&report)), [None; 2]);
}

/// A link at `at` to the folder `to`: on Windows a junction, which anybody may make.
fn link(at: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let mut made = std::process::Command::new("cmd");
        let made = made.args(["/c", "mklink", "/J"]).arg(at).arg(to);
        let made = made.output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
}

#[test]
fn an_open_report_follows_what_is_in_a_linked_folder() {
    let mut client = client();
    let shared = client.dir.path().join("Shared");
    std::fs::create_dir(&shared).unwrap();
    // It may also lead back to where it is.
    link(&shared.join("Back"), &docs_dir(&client.root));
    let at = docs_dir(&client.root).join("Linked");
    link(&at, &shared);
    let path = at.join("Planning.list");
    std::fs::rename(&client.path, &path).unwrap();
    client.path = path;
    let cell = client.link("a", &client.table, Some(client.at("B1")));
    let (mut live, heard) = live();
    live.follow(client.report(vec![cell]), Vec::new());
    next(&heard, |update| update.cells[0].text == "2400000");
    client.write("B1", "77");
    next(&heard, |update| update.cells[0].text == "77");
}

/// Until Slide gives the copy ids of its own. It may come before the other one by its name.
#[test]
fn a_checklist_that_was_copied_outside_of_slide_does_not_stand_in_for_the_first() {
    let client = client();
    let mut report = client.report(vec![
        client.link("a", &client.table, Some(client.at("B1"))),
        client.link("b", &client.table, Some(client.at("B3"))),
    ]);
    direct(&client, &mut report, "c", "=LOA!B3+LOA!B1");
    for name in ["Aaa", "Planning - Copy", "Zzz"] {
        let copy = docs_dir(&client.root).join(format!("{name}.list"));
        std::fs::copy(&client.path, copy).unwrap();
    }
    client.write("B1", "100");
    assert_eq!(texts(&client.shown(&report)), ["100", "5", "105"]);
}

#[test]
fn a_table_that_takes_too_much_leaves_the_others_their_results() {
    let client = client();
    client.write("A1", "=PMT(0.05/12,60,-1000)");
    let heavy = "=SUM(SEQUENCE(1000000)+TRANSPOSE(SEQUENCE(1000000)))";
    let mut cells = other(&client, &[heavy], &[]);
    cells.push(client.link("a", &client.table, Some(client.at("A1"))));
    let shown = client.shown(&client.report(cells));
    assert_eq!(texts(&shown), ["#NUM!", "18,871233644"]);
}

/// A formula says R1:R3 then, and that has to be what it works with.
#[test]
fn cells_that_changed_places_in_the_text_are_taken_in_that_order() {
    let cells = [("a", 1.), ("b", 2.), ("c", 3.)];
    let mut report = Report {
        cells: cells.map(|(id, is)| number(id, is, Shape::General)).into(),
        ..Report::default()
    };
    formula(&mut report, "d", "=INDEX(R1:R3;1)");
    for (order, first) in [("abcd", "1"), ("cbad", "3"), ("bacd", "2")] {
        report.order = Some(order.chars().map(String::from).collect());
        let mut again = report.clone();
        for _ in 0..2 {
            let shown = work_out(&again, Err(Gone::Project), &GREEK);
            assert_eq!(shown[3].label, "=INDEX(R1:R3;1)");
            assert_eq!(shown[3].text, first, "{order}");
            let formula = names(&again).read(&shown[3].label).unwrap();
            again.cells[3].kind = Kind::Formula { formula };
        }
    }
}

/// The row above was deleted, so that the second cell got the name that the first one had last.
/// Whoever opens such a formula and takes it as it is must not get the other cell.
#[test]
fn two_lost_cells_that_had_the_same_name_are_told_apart() {
    let client = client();
    let mut report = client.report(Vec::new());
    for (id, typed) in [
        ("a", "=LOA!B1+1"),
        ("b", "=LOA!B2+1"),
        ("c", "=LOA!B1"),
        ("d", "=LOA!B2"),
    ] {
        direct(&client, &mut report, id, typed);
    }
    report = seen(&client, &report);
    let edit = TableEdit::DeleteRows(vec![client.at("B1").row]);
    edit_table(&client.path, &client.table, &[edit], &me()).unwrap();
    report = seen(&client, &report);
    let mean_the_same = |report: &Report, source: Option<&Snapshot>| {
        let names = Names::new(report, source, &GREEK);
        for cell in &report.cells {
            let typed = names.typed_kind(&cell.kind);
            let kind = names.kind(names.read(&typed).unwrap(), source);
            assert_eq!(kind, cell.kind, "{typed}");
        }
    };
    let read = || Snapshot::read(&client.root).unwrap();
    mean_the_same(&report, Some(&read()));
    mean_the_same(&report, None);
    delete_steps(&client.path, std::slice::from_ref(&client.table), &me()).unwrap();
    mean_the_same(&seen(&client, &report), Some(&read()));
}

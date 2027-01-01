// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Formulas that name cells of checklists, and what becomes of cells whose source is gone.

use arke_project::{Actor, create_folder, move_item};
use reports_cells::{Named, Standing};

use super::*;

/// The table as in Slide: `LOA`, with 2400000, 5% and what they come to in B.
pub(super) fn client() -> Client {
    let client = Client::new();
    let kind = AnswerType::Table;
    update_step(&client.path, &client.table, "LOA", "Loans", kind, &me()).unwrap();
    client
}

fn source(client: &Client) -> Snapshot {
    Snapshot::read(&client.root).unwrap()
}

/// Adds a cell with a formula that may name checklists.
pub(super) fn direct(client: &Client, report: &mut Report, id: &str, typed: &str) {
    let source = source(client);
    let names = Names::new(report, Some(&source), &GREEK);
    let formula = names.read(typed).unwrap();
    assert_eq!(names.typed(&formula), typed);
    let kind = names.kind(formula, Some(&source));
    report.cells.push(cell_of(id, kind));
}

/// The report after it showed what is in the project, as the program keeps it.
pub(super) fn seen(client: &Client, report: &Report) -> Report {
    let (source, mut out) = (source(client), report.clone());
    for (cell, shown) in out
        .cells
        .iter_mut()
        .zip(work_out(report, Ok(&source), &GREEK))
    {
        (cell.last, cell.label) = (shown.held, shown.label);
    }
    out.set_tags(source.tags());
    out.set_places(&places_now(report, &source));
    out
}

fn delete_row(client: &Client, place: &str) {
    let edit = TableEdit::DeleteRows(vec![client.at(place).row]);
    edit_table(&client.path, &client.table, &[edit], &me()).unwrap();
}

fn insert_row(client: &Client, place: &str, after: bool) {
    let beside = client.at(place).row;
    let edit = TableEdit::InsertRow { beside, after };
    edit_table(&client.path, &client.table, &[edit], &me()).unwrap();
}

fn labels(shown: &[Shown]) -> Vec<&str> {
    shown.iter().map(|cell| cell.label.as_str()).collect()
}

#[test]
fn a_formula_names_cells_of_checklists() {
    let client = client();
    client.say("€ 1.500");
    client.write("A1", "1");
    client.write("A3", "x");
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B1");
    direct(&client, &mut report, "b", "=LOA!B1+R1*2");
    direct(&client, &mut report, "c", "=SUM(LOA!B1:B3)");
    direct(&client, &mut report, "d", "='PLA-101'!ANSWER/2");
    direct(&client, &mut report, "e", "=COUNTA(LOA!A1:B3)&\"; LOA!B1\"");
    direct(&client, &mut report, "f", "='PLA-101'!ANSWER");
    // One cell and nothing else is linked, as it always was.
    let link = client.link("a", &client.table, Some(client.at("B1")));
    assert_eq!(report.cells[0], link);
    assert_eq!(report.cells[5], client.link("f", &client.text, None));
    let shown = client.shown(&report);
    let want = [
        "2400000",
        "7200000",
        "2520000,05",
        "750",
        "5; LOA!B1",
        "€ 1.500",
    ];
    assert_eq!(texts(&shown), want);
    assert!(shown.iter().all(|cell| cell.gone.is_none()));
    assert_eq!(shown[2].label, "=SUM(LOA!B1:B3)");
    assert_eq!(shown[4].label, "=COUNTA(LOA!A1:B3)&\"; LOA!B1\"");
    let own = Names::new(&report, Some(&source(&client)), &GREEK);
    assert_eq!(own.typed_kind(&report.cells[0].kind), "=LOA!B1");
    // As it is typed, with or without quotation marks and `$`.
    let same = own.read("=loa!b1+1").unwrap();
    assert_eq!(own.read("='LOA'!$B$1+1").unwrap(), same);
    assert_eq!(own.typed(&same), "=LOA!B1+1");
}

#[test]
fn what_formulas_name_is_followed_wherever_it_goes() {
    let client = client();
    client.say("7");
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B2*2");
    direct(&client, &mut report, "b", "=SUM(LOA!B1:B2)");
    direct(&client, &mut report, "c", "='PLA-101'!ANSWER+1");
    let kept = report.cells.clone();
    let want = ["0,1", "2400000,05", "8"];
    assert_eq!(texts(&client.shown(&report)), want);
    // A row above, other codes, another name and another folder.
    insert_row(&client, "B1", false);
    update_step(
        &client.path,
        &client.text,
        "TXT",
        "Say",
        AnswerType::Text,
        &me(),
    )
    .unwrap();
    update_step(
        &client.path,
        &client.table,
        "MAT-1",
        "Loans",
        AnswerType::Table,
        &me(),
    )
    .unwrap();
    let path = rename_item(&client.root, &client.path, "Other", &me()).unwrap();
    let folder = create_folder(&client.root, &docs_dir(&client.root), "Loans", &me()).unwrap();
    let path = move_item(&client.root, &path, &folder, &me()).unwrap();
    let client = Client { path, ..client };
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), want);
    let names = ["='MAT-1'!B3*2", "=SUM('MAT-1'!B2:B3)", "=TXT!ANSWER+1"];
    assert_eq!(labels(&shown), names);
    let choices = source(&client).choices(&GREEK);
    assert_eq!(
        (&*choices[0].folder, &*choices[0].title),
        ("Loans", "Other")
    );
    // A row within belongs to the sum, one at the end does not.
    insert_row(&client, "B2", true);
    client.write("B3", "1000");
    client.write("B5", "=5000");
    let shown = client.shown(&report);
    assert_eq!(shown[1].text, "2401000,05");
    assert_eq!(shown[1].label, "=SUM('MAT-1'!B2:B4)");
    // The end of it goes.
    delete_row(&client, "B4");
    let shown = client.shown(&report);
    assert_eq!(shown[1].text, "2401000");
    assert!(shown[1].gone.is_none());
    assert_eq!(report.cells, kept, "nothing was written anew");
}

#[test]
fn a_formula_whose_cell_is_gone_says_so_and_goes_on_with_what_it_had() {
    let client = client();
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B2*100+LOA!B1");
    direct(&client, &mut report, "b", "=R1+1");
    direct(&client, &mut report, "c", "=LOA!B1");
    let report = seen(&client, &report);
    delete_row(&client, "B2");
    client.write("B1", "10");
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["15", "16", "10"], "the other cell is live");
    let gone: Vec<_> = shown.iter().map(|cell| cell.gone).collect();
    assert_eq!(gone, [Some(Gone::Cell), Some(Gone::Cell), None]);
    assert_eq!(shown[1].gone_at.as_deref(), Some("a"));
    assert_eq!(shown[0].lost.len(), 1);
    assert!(shown[1].lost.is_empty() && shown[2].lost.is_empty());
    let lost = &shown[0].lost[0];
    assert_eq!((&*lost.name, lost.why), ("LOA!B2", Gone::Cell));
    // The row below moved up: its cell is called B2 now.
    let now = lost.now.as_ref().unwrap();
    assert_eq!(now.text, "#REF!");
    client.write("B2", "7");
    let shown = client.shown(&report);
    assert_eq!(shown[0].text, "15", "never by itself");
    assert_eq!(shown[0].lost[0].now.as_ref().unwrap().text, "7");

    // Without the project all is as it was last.
    let report = seen(&client, &report);
    let away = work_out(&report, Err(Gone::Project), &GREEK);
    assert_eq!(texts(&away), ["15", "16", "10"]);
    assert_eq!(labels(&away)[0], "=LOA!B2*100+LOA!B1");
    assert!(away.iter().all(|cell| cell.gone == Some(Gone::Project)));
    assert!(away.iter().all(|cell| cell.lost.is_empty()), "who knows");
}

fn relinked(client: &Client, report: &Report, id: &str) -> Report {
    let mut out = report.clone();
    let shown = client.shown(report);
    let cell = shown.iter().find(|cell| cell.id == id).unwrap();
    for lost in &cell.lost {
        out.relink(id, &lost.link, lost.now.as_ref().unwrap());
    }
    out
}

#[test]
fn what_is_gone_is_linked_to_what_stands_there_now() {
    let client = client();
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B2");
    direct(&client, &mut report, "b", "=LOA!B2*2+SUM(LOA!B2:B2)");
    report.cells[0].shape = Some(Shape::Percent(1));
    let names = Names::new(&report, Some(&source(&client)), &GREEK);
    let limit = names.read_limit("a", "=LOA!B2").unwrap();
    report.cells[0].looks.push(LookRule {
        when: When::Equal,
        limit,
        look: Look::of(RED),
    });
    let report = seen(&client, &report);
    delete_row(&client, "B2");
    insert_row(&client, "B1", true);
    client.write("B2", "8%");
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["5,0%", "0,15"]);
    assert_eq!(shown[0].lost.len(), 1, "the limit has lost the same cell");
    assert_eq!(shown[1].lost.len(), 2);
    let first = relinked(&client, &report, "a");
    let shown = client.shown(&first);
    assert_eq!(
        texts(&shown),
        ["8,0%", "0,15"],
        "only the one that was asked"
    );
    assert_eq!((shown[0].gone, shown[0].look), (None, Some(Look::of(RED))));
    assert_eq!(
        first.cells[0].kind,
        client.link("a", &client.table, Some(client.at("B2"))).kind
    );
    let both = relinked(&client, &first, "b");
    let shown = client.shown(&both);
    assert_eq!(texts(&shown), ["8,0%", "0,24"]);
    assert!(shown.iter().all(|cell| cell.gone.is_none()));
    assert_eq!(shown[1].label, "=LOA!B2*2+SUM(LOA!B2:B2)");
}

#[test]
fn nothing_is_offered_where_nothing_stands() {
    let client = client();
    client.say("1");
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B3");
    direct(&client, &mut report, "b", "='PLA-101'!ANSWER");
    direct(&client, &mut report, "c", "=SUM(LOA!A2:B3)");
    let report = seen(&client, &report);
    let now = |report: &Report| -> Vec<Option<String>> {
        let shown = client.shown(report).into_iter().flat_map(|cell| cell.lost);
        shown.map(|lost| lost.now.map(|now| now.text)).collect()
    };
    assert!(now(&report).is_empty());
    // The table is one row shorter: no cell is called B3 now.
    delete_row(&client, "B3");
    assert_eq!(now(&report), [None]);
    // Another step has the code of the one that went.
    delete_steps(&client.path, std::slice::from_ref(&client.text), &me()).unwrap();
    assert_eq!(now(&report), [None, None]);
    let list = client.list();
    let made = add_step(&client.path, Some(&list.groups[0].id), &me()).unwrap();
    let new = made.groups[0].steps.last().unwrap().id.clone();
    update_step(
        &client.path,
        &new,
        "PLA-101",
        "Say",
        AnswerType::Text,
        &me(),
    )
    .unwrap();
    let client = Client {
        text: new,
        ..client
    };
    client.say("€ 2.000");
    let shown = client.shown(&report);
    let text = |shown: &Shown| shown.lost[0].now.as_ref().map(|now| now.text.clone());
    assert_eq!(text(&shown[1]).as_deref(), Some("€ 2.000"));
    let report = relinked(&client, &report, "b");
    assert_eq!(client.shown(&report)[1].text, "€ 2.000");
    // Two steps with the code: which one is meant?
    let report = seen(&client, &report);
    delete_steps(&client.path, std::slice::from_ref(&client.text), &me()).unwrap();
    for _ in 0..2 {
        let made = add_step(&client.path, Some(&list.groups[0].id), &me()).unwrap();
        let new = made.groups[0].steps.last().unwrap().id.clone();
        update_step(
            &client.path,
            &new,
            "PLA-101",
            "Say",
            AnswerType::Text,
            &me(),
        )
        .unwrap();
    }
    assert_eq!(text(&client.shown(&report)[1]), None);
}

/// Before formulas could name checklists, a report had no word of where its links went but their
/// labels. That is enough.
#[test]
fn a_report_from_before_opens_as_it_was_and_can_be_linked_anew() {
    let client = client();
    let (list, table) = (client.list().id, client.table.clone());
    let cell = String::from(client.at("B1"));
    let project = load_project(&client.root).unwrap().file.id;
    let root = client.root.to_str().unwrap().replace('\\', "\\\\");
    let old = format!(
        r#"{{"project":{{"id":"{project}","name":"Client","path":"{root}"}},"cells":[
        {{"id":"a","label":"Planning · LOA · B1",
          "kind":{{"kind":"link","list":"{list}","step":"{table}","cell":"{cell}"}},
          "last":{{"value":{{"number":[2400000.0,"general"]}}}}}},
        {{"id":"b","label":"=A1*2","kind":{{"kind":"formula","formula":"=⟦a.value⟧*2"}},
          "colors":[{{"when":"above","limit":"=⟦$a.$value⟧","color":[192,0,0]}}],
          "last":{{"value":{{"number":[4800000.0,"general"]}}}}}},
        {{"id":"c","kind":{{"kind":"formula","formula":"=SUM(⟦a.value:b.value⟧)"}}}}]}}"#
    );
    let report: Report = serde_json::from_str(&old).unwrap();
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["2400000", "4800000", "7200000"]);
    assert_eq!(
        labels(&shown),
        ["Planning · LOA · B1", "=R1*2", "=SUM(R1:R2)"]
    );
    assert_eq!(shown[1].look, Some(Look::of(RED)));
    let names = Names::new(&report, Some(&source(&client)), &GREEK);
    assert_eq!(
        names.typed_limit("b", &report.cells[1].looks[0].limit),
        "=R1"
    );
    // Seeing it changes none of its formulas.
    let after = seen(&client, &report);
    for (cell, was) in after.cells.iter().zip(&report.cells) {
        assert_eq!((&cell.kind, &cell.looks), (&was.kind, &was.looks));
    }
    let text = serde_json::to_string(&after).unwrap();
    assert!(!text.contains("places") && !text.contains("order"));
    // The label says where the cell was.
    delete_row(&client, "B1");
    let shown = client.shown(&report);
    let gone = &shown[0].lost[0];
    assert_eq!(gone.name, "LOA!B1");
    assert_eq!(gone.now.as_ref().unwrap().text, "5%");
    assert_eq!(shown[1].gone_at.as_deref(), Some("a"));
    let report = relinked(&client, &report, "a");
    assert_eq!(texts(&client.shown(&report)), ["5%", "0,1", "0,15"]);
    // Without a label nobody knows it.
    let mut bare = after;
    bare.cells[0].label.clear();
    assert!(client.shown(&bare)[0].lost.is_empty());
    assert_eq!(client.shown(&bare)[0].gone, Some(Gone::Cell));
}

#[test]
fn cells_are_numbered_as_they_stand_in_the_text() {
    let mut report = Report::default();
    for (id, value) in [("a", 1.), ("b", 10.), ("c", 100.), ("d", 1000.)] {
        report.cells.push(number(id, value, Shape::General));
    }
    // It was typed when the text had them as the record has.
    formula(&mut report, "old", "=SUM(R1:R2)");
    let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
    report.order = Some(ids(&["c", "a", "b", "old"]));
    assert_eq!(report.name("c").as_deref(), Some("R1"));
    let show = |report: &Report| work_out(report, Err(Gone::Project), &GREEK);
    let old = &show(&report)[4];
    assert_eq!((&*old.text, &*old.label), ("11", "=SUM(R2:R3)"));
    // From the first to the second in the text, which the record has not one after the other.
    let names = names(&report);
    let stored = names.read("=SUM(R1:R3)").unwrap();
    assert_eq!(names.typed(&stored), "=SUM(R1:R3)");
    let mut more = report.clone();
    let kind = Kind::Formula {
        formula: stored.clone(),
    };
    more.cells.push(cell_of("new", kind));
    assert_eq!(show(&more)[5].text, "111");
    // The first goes to the end: what is meant stays the same.
    more.order = Some(ids(&["a", "old", "b", "c"]));
    let new = &show(&more)[5];
    assert_eq!((&*new.text, &*new.label), ("111", "=SUM(R4;R1;R3)"));
    // What is not in the text has no name that can be typed.
    assert_eq!(names.read("=R5"), Err(BadEntry::NoCell("R5".into())));
    assert!(names.read("=R4").is_ok());
    // Nor has any while no cell is in the text.
    report.order = Some(Vec::new());
    let names = Names::new(&report, None, &GREEK);
    assert_eq!(names.read("=R1"), Err(BadEntry::NoCell("R1".into())));
}

/// People write amounts in the names of checklists and the codes of steps.
#[test]
fn a_step_with_a_dollar_in_its_name_has_that_in_formulas() {
    let client = client();
    let rename = |path: &Path, step: &str| {
        update_step(path, step, "FX-US$", "Rates", AnswerType::Table, &me()).unwrap();
    };
    rename(&client.path, &client.table);
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "='FX-US$'!B2");
    direct(&client, &mut report, "b", "=SUM('FX-US$'!B1:B2)*2");
    assert_eq!(texts(&client.shown(&report)), ["5%", "4800000,1"]);
    // The checklist is in the name of a step with the code of another.
    let docs = docs_dir(&client.root);
    let other = create_checklist(&client.root, &docs, "Loans US$", &me()).unwrap();
    let made = add_table_step(&other, None, 2, 2, &me()).unwrap();
    rename(&other, &made.groups.last().unwrap().steps[0].id);
    direct(
        &client,
        &mut report,
        "c",
        "=COUNTA('[Loans US$]FX-US$'!A1:B2)",
    );
    assert_eq!(client.shown(&report)[2].text, "0");
}

#[test]
fn a_range_over_cells_out_of_order_works_as_one() {
    let client = client();
    client.say("");
    let mut report = client.report(vec![
        client.link("empty", &client.text, None),
        number("a", 3., Shape::General),
        number("b", 4., Shape::General),
    ]);
    formula(&mut report, "sum", "=R2+R3");
    report.order = Some(["b", "sum", "empty", "a"].map(str::to_owned).to_vec());
    for (id, typed, want) in [
        ("1", "=COUNT(R1:R4)", "3"),
        ("2", "=COUNTBLANK(R1:R4)", "1"),
        ("3", "=INDEX(R1:R4;2)", "7"),
        ("4", "=SUMIF(R1:R4;\">3\")", "11"),
        ("5", "=AVERAGE(R1:R4)", "4,6666666667"),
    ] {
        let mut report = report.clone();
        let formula = names(&report).read(typed).unwrap();
        assert!(formula.contains(';'), "{formula}");
        report.cells.push(cell_of(id, Kind::Formula { formula }));
        let shown = work_out(&report, Err(Gone::Project), &GREEK);
        assert_eq!(shown[4].text, want, "{typed}");
        let text = serde_json::to_string(&report).unwrap();
        let read: Report = serde_json::from_str(&text).unwrap();
        assert_eq!(read.cells, report.cells);
    }
}

#[test]
fn what_cannot_be_read_says_why() {
    let client = client();
    let mut report = client.report(vec![number("a", 1., Shape::General)]);
    direct(&client, &mut report, "b", "=LOA!B2+1");
    let report = seen(&client, &report);
    let held = source(&client);
    let names = Names::new(&report, Some(&held), &GREEK);
    let bare = |name: &str| Err(BadEntry::Bare(name.into()));
    // What the cells of a report were called once.
    assert_eq!(names.read("=A1"), bare("A1"));
    assert_eq!(names.read("=SUM(R1:b7)"), bare("B7"));
    assert_eq!(names.read_limit("a", "a2"), bare("A2"));
    assert_eq!(names.read("=R3"), Err(BadEntry::NoCell("R3".into())));
    assert!(names.read("=R1+R0").is_err());
    // Those are no names of cells of the report.
    for typed in ["=LOA!A1&\"A1\"", "=LOG10(R1)", "=SUM(LOA!A1:B2)"] {
        assert!(names.read(typed).is_ok(), "{typed}");
    }
    let formula = |why| Err(BadEntry::Formula(why));
    let no_cell = BadFormula::NoCell("C9".into());
    assert_eq!(names.read("=LOA!C9"), formula(no_cell));
    let no_table = BadFormula::NoTable("LOAN".into());
    assert_eq!(names.read("=LOAN!A1"), formula(no_table));
    let table = BadFormula::ManyValues;
    assert_eq!(names.read("=LOA!A1:A2"), formula(table));
    assert_eq!(names.read("=SUM(LOA!B1"), formula(BadFormula::Unreadable));
    let answer = BadFormula::NoAnswer("A1".into());
    assert_eq!(names.read("='PLA-101'!A1"), formula(answer));
    for typed in ["=", "=⟦a.value⟧", "=LOA!", "=!A1", "='LOA!A1"] {
        assert!(names.read(typed).is_err(), "{typed}");
    }

    // A cell that is gone is not taken for the one that has its name now.
    delete_row(&client, "B2");
    let held = source(&client);
    let names = Names::new(&report, Some(&held), &GREEK);
    let Kind::Formula { formula: stored } = &report.cells[1].kind else {
        panic!("it is a formula");
    };
    let typed = names.typed(stored);
    assert_eq!(typed, "='LOA (gone)'!B2+1");
    assert_eq!(names.read(&typed).as_ref(), Ok(stored));
    assert_ne!(names.read("=LOA!B2+1").as_ref(), Ok(stored));
    let lost = names.read("='LOA (gone)'!B1");
    assert_eq!(lost, Err(BadEntry::Lost("'LOA (gone)'!B1".into())));

    // Without the project what was taken from it can still be typed, and nothing else.
    let names = Names::new(&report, None, &GREEK);
    assert_eq!(names.typed(stored), "=LOA!B2+1");
    let more = names.read("=LOA!B2+2").unwrap();
    assert_eq!(more.replace("+2", "+1"), *stored);
    assert!(matches!(names.read("=LOA!B1"), Err(BadEntry::Lost(_))));
}

/// As Slide tells steps apart that have the same code.
#[test]
fn two_steps_with_the_same_code_are_told_apart() {
    let client = client();
    client.write("A1", "1");
    let other = create_checklist(&client.root, &docs_dir(&client.root), "More", &me()).unwrap();
    let made = add_table_step(&other, None, 1, 1, &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap().clone();
    update_step(&other, &step.id, "LOA", "Loans", AnswerType::Table, &me()).unwrap();
    let cell = step.grid(None).unwrap().rows[0].cells[0].id.clone();
    let write = TableEdit::Write(vec![(cell, "20".into())]);
    edit_table(&other, &step.id, &[write], &me()).unwrap();
    let mut report = client.report(Vec::new());
    let sum = "='[Planning]LOA'!A1+'[More]LOA'!A1";
    direct(&client, &mut report, "a", sum);
    direct(&client, &mut report, "b", "='[More]LOA'!A1");
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["21", "20"]);
    assert_eq!(shown[0].label, sum);
    let names = Names::new(&report, Some(&source(&client)), &GREEK);
    assert!(names.read("=LOA!A1+1").is_err(), "which one is meant?");
    // Alone it is called what it always is, and the other one what it was.
    let report = seen(&client, &report);
    delete_steps(&other, std::slice::from_ref(&step.id), &me()).unwrap();
    let shown = client.shown(&report);
    assert_eq!(shown[0].gone, Some(Gone::Step));
    assert_eq!(shown[0].label, "=LOA!A1+'[More]LOA'!A1");
    let names = Names::new(&report, Some(&source(&client)), &GREEK);
    let typed = names.typed_kind(&report.cells[0].kind);
    assert_eq!(typed, "=LOA!A1+'[More]LOA (gone)'!A1");
    assert!(names.read(&typed).is_ok());
}

#[test]
fn the_parts_of_a_formula_say_what_they_stand_for() {
    let client = client();
    let me: Actor = me();
    let state = save_project_tag(&client.root, &me, None, "Cash", "", 0).unwrap();
    let cash = state.tags.last().unwrap().id;
    let cells = [client.at("B1"), client.at("B2")];
    set_cell_tags(&client.path, &client.table, &cells, &[cash], None, &me).unwrap();
    let mut report = client.report(vec![number("a", 50., Shape::Number(2))]);
    direct(&client, &mut report, "b", "=R1*2");
    let held = source(&client);
    let names = Names::new(&report, Some(&held), &GREEK);
    let shown = work_out(&report, Ok(&held), &GREEK);
    let parts = |typed: &str| -> Vec<(String, String)> {
        let parts = names.parts(typed).into_iter();
        let worth = |part: reports_cells::Part| {
            let name = typed[part.at.clone()].to_owned();
            (name, names.worth(&part.names, Some(&held), &shown))
        };
        parts.map(worth).collect()
    };
    let own = |parts: &[(&str, &str)]| -> Vec<(String, String)> {
        let own = |(a, b): &(&str, &str)| (String::from(*a), String::from(*b));
        parts.iter().map(own).collect()
    };
    let typed = "=LOA!B1+SUMTAG(\"Cash\")-R2*COUNTTAG(cash)";
    let want = [
        ("LOA!B1", "2400000"),
        ("\"Cash\"", "2400000,05"),
        ("R2", "100"),
        ("cash", "2"),
    ];
    assert_eq!(parts(typed), own(&want));
    // Also while it is being typed.
    let want = [
        ("LOA!B1:B3", "2400000 · 5% · 120000"),
        ("R1:R2", "50,00 · 100"),
    ];
    assert_eq!(parts("=SUM(LOA!B1:B3;R1:R2;"), own(&want));
    assert_eq!(parts("=A1+LOA!Z9+\"R1\"+LOG10(2)+SUMTAG(None"), own(&[]));
    let found = names.parts("=R1");
    assert_eq!(found[0].names, Named::Report(vec!["a".into()]));
    let link = link_to(&client.table, Some(&client.at("B1")));
    assert_eq!(names.parts("=LOA!B1")[0].names, Named::Checklist(link));
}

#[test]
fn what_was_typed_with_the_last_known_names_means_the_same_with_those_of_now() {
    let client = client();
    let tag = |id, name: &str| save_project_tag(&client.root, &me(), id, name, "", 0).unwrap();
    let cash = tag(None, "Cash").tags.last().unwrap().id;
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B1+LOA!B2+SUMTAG(\"Cash\")");
    let report = seen(&client, &report);
    let old = Names::new(&report, None, &GREEK);
    let gone = TableEdit::DeleteRows(vec![client.at("B1").row]);
    edit_table(&client.path, &client.table, &[gone], &me()).unwrap();
    tag(Some(cash), "Money");
    let now = Names::new(&report, Some(&source(&client)), &GREEK);
    for (typed, wanted) in [
        ("=LOA!B1*2", "='LOA (gone)'!B1*2"),
        ("=R1+loa!b2+", "=R1+LOA!B1+"),
        ("=SUMTAG(\"Cash\")", "=SUMTAG(\"Money\")"),
        ("=\"LOA!B1\"&", "=\"LOA!B1\"&"),
        ("=LOA!B9", "=LOA!B9"),
    ] {
        assert_eq!(now.renamed(typed, &old), wanted);
    }
    // Nothing is written anew that is called the same.
    assert_eq!(now.renamed("=loa!b1", &now), "=loa!b1");
}

#[test]
fn what_a_rule_hides_is_empty_in_formulas_too() {
    let client = client();
    client.say("12");
    client.answer(&client.choice, AnswerValue::Choice("no".into()));
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "='PLA-101'!ANSWER+1");
    let before = seen(&client, &report);
    assert_eq!(client.shown(&before)[0].text, "13");
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::No,
        targets: vec![client.text.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    set_step_rules(&client.path, &client.choice, &[], vec![rule], &me()).unwrap();
    let shown = client.shown(&before);
    assert_eq!((&*shown[0].text, shown[0].gone), ("1", None));
}

/// A report that is open shows at once what is typed in a cell that a formula names, and has that
/// when the project goes.
#[test]
fn an_open_report_follows_the_cells_in_its_formulas() {
    let client = client();
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B2*2");
    let (mut live, heard) = live();
    live.follow(report, Vec::new());
    next(&heard, |update| update.cells[0].text == "0,1");
    client.write("B2", "300");
    let update = next(&heard, |update| update.cells[0].text == "600");
    assert_eq!(update.places.len(), 1);
    let place: &Place = &update.places[0];
    assert_eq!((&*place.code, &*place.at), ("LOA", "B2"));
    delete_row(&client, "B2");
    let update = next(&heard, |update| update.cells[0].gone.is_some());
    assert_eq!(update.cells[0].text, "600");
    assert!(update.cells[0].lost[0].now.is_some());
    let away = client.dir.path().join("Away");
    std::fs::rename(&client.root, &away).unwrap();
    let update = next(&heard, |update| update.cells[0].gone == Some(Gone::Project));
    assert_eq!(update.cells[0].text, "600");
    assert_eq!(update.places.len(), 1);
}

/// A checklist that cannot be read may be where the cell is.
#[test]
fn what_is_in_a_damaged_checklist_is_not_called_gone() {
    let client = client();
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "=LOA!B2*2");
    direct(&client, &mut report, "b", "=LOA!B2");
    let report = seen(&client, &report);
    let text = std::fs::read_to_string(&client.path).unwrap();
    std::fs::write(&client.path, &text[..text.len() / 2]).unwrap();
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["0,1", "5%"]);
    assert!(shown.iter().all(|cell| cell.gone == Some(Gone::Unreadable)));
    assert!(shown.iter().all(|cell| cell.lost.is_empty()));
}

#[test]
fn a_standing_cell_of_another_kind_is_not_offered() {
    let client = client();
    client.say("1");
    let mut report = client.report(Vec::new());
    direct(&client, &mut report, "a", "='PLA-101'!ANSWER+1");
    let report = seen(&client, &report);
    let kind = AnswerType::Table;
    update_step(&client.path, &client.text, "PLA-101", "Say", kind, &me()).unwrap();
    let shown = client.shown(&report);
    let lost = &shown[0].lost[0];
    assert_eq!((lost.why, lost.now.clone()), (Gone::Cell, None::<Standing>));
    assert_eq!(shown[0].text, "2");
}

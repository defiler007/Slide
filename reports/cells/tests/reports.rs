// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reports over real projects in temporary folders.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    missing_docs,
    reason = "a test may stop at the first thing that is not as it should be"
)]

#[path = "reports/direct.rs"]
mod direct;
#[path = "reports/elsewhere.rs"]
mod elsewhere;
#[path = "reports/network.rs"]
mod network;
#[path = "reports/same.rs"]
mod same;
#[path = "reports/together.rs"]
mod together;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, Checklist, DateOrder, Renumber, RuleWhen, SaveOutcome,
    Step, StepPatch, StepRule, TableEdit, add_step, add_table_step, create_checklist,
    create_project, delete_steps, docs_dir, edit_table, load_checklist, load_project, rename_item,
    renumber_steps, save_answers, save_numbers, save_project_tag, set_cell_tags, set_step_rules,
    update_step,
};
use reports_cells::{
    BadEntry, BadFormula, Cell, CellId, Figure, Gone, Kind, Live, Look, LookRule, Names,
    NumberStyle, Place, ProjectRef, Report, Shape, Shown, Snapshot, Update, Value, When,
    find_project, link_to, places_now, work_out,
};

const GREEK: NumberStyle = NumberStyle {
    decimal: ',',
    group: '.',
    order: DateOrder::DayMonthYear,
    date: '/',
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

/// A project with one checklist: a text step, a yes or no, and a table with `=B1*B2` in B3.
struct Client {
    dir: tempfile::TempDir,
    root: PathBuf,
    path: PathBuf,
    text: String,
    choice: String,
    table: String,
}

impl Client {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = create_project(dir.path(), "Client", &me()).unwrap().root;
        Self::of(dir, root)
    }

    /// Of the project or library that is at `root`.
    fn of(dir: tempfile::TempDir, root: PathBuf) -> Self {
        let path = create_checklist(&root, &docs_dir(&root), "Planning", &me()).unwrap();
        let first = load_checklist(&path).unwrap();
        let group = first.groups[0].id.clone();
        let add = |code: &str, kind| {
            let list = add_step(&path, Some(&group), &me()).unwrap();
            let id = list.groups[0].steps.last().unwrap().id.clone();
            update_step(&path, &id, code, "Say", kind, &me()).unwrap();
            id
        };
        let text = add("PLA-101", AnswerType::Text);
        let choice = add("PLA-102", AnswerType::YesNo);
        let made = add_table_step(&path, None, 2, 3, &me()).unwrap();
        let table = made.groups.last().unwrap().steps.last().unwrap().id.clone();
        let client = Self {
            dir,
            root,
            path,
            text,
            choice,
            table,
        };
        client.write("B1", "2400000");
        client.write("B2", "5%");
        client.write("B3", "=B1*B2");
        client
    }

    fn list(&self) -> Checklist {
        load_checklist(&self.path).unwrap()
    }

    fn step(&self, id: &str) -> Step {
        self.list().step(id).unwrap().clone()
    }

    fn at(&self, place: &str) -> CellId {
        let grid = self.step(&self.table).grid(None).unwrap();
        let column = usize::from(place.as_bytes()[0] - b'A');
        let row: usize = place[1..].parse().unwrap();
        grid.rows[row - 1].cells[column].id.clone()
    }

    fn write(&self, place: &str, typed: &str) {
        let (list, cell) = (self.list(), self.at(place));
        let text = if typed.starts_with('=') {
            let book = Book::of_lists([&list]);
            book.read(&self.table, &cell, typed, &NumberStyle::default())
                .unwrap()
        } else {
            typed.to_owned()
        };
        let edit = TableEdit::Write(vec![(cell, text)]);
        edit_table(&self.path, &self.table, &[edit], &me()).unwrap();
    }

    fn answer(&self, step: &str, value: AnswerValue) {
        let patch = StepPatch {
            step_id: step.to_owned(),
            expected_revision: self.step(step).answer.revision,
            comment: String::new(),
            // Rules go by a choice once its step is complete.
            complete: matches!(value, AnswerValue::Choice(_)),
            value: Some(value),
        };
        let done = save_answers(&self.path, &[patch], &me()).unwrap();
        assert!(matches!(done, SaveOutcome::Saved(..)), "{done:?}");
    }

    fn say(&self, text: &str) {
        self.answer(&self.text, AnswerValue::Text(text.into()));
    }

    fn link(&self, id: &str, step: &str, cell: Option<CellId>) -> Cell {
        let kind = Kind::Link {
            list: self.list().id,
            step: step.to_owned(),
            cell,
        };
        cell_of(id, kind)
    }

    fn report(&self, cells: Vec<Cell>) -> Report {
        let project = load_project(&self.root).unwrap();
        Report {
            project: Some(ProjectRef {
                id: project.file.id,
                name: project.file.name,
                path: self.root.clone(),
            }),
            cells,
            ..Report::default()
        }
    }

    fn shown(&self, report: &Report) -> Vec<Shown> {
        let source = Snapshot::read(&self.root).unwrap();
        work_out(report, Ok(&source), &GREEK)
    }
}

fn cell_of(id: &str, kind: Kind) -> Cell {
    Cell::new(id.into(), String::new(), kind)
}

/// For formulas over the cells of the report alone.
fn names(report: &Report) -> Names {
    Names::new(report, None, &GREEK)
}

/// Adds a cell with a formula, typed as in Greece.
fn formula(report: &mut Report, id: &str, typed: &str) {
    let empty = Kind::Formula {
        formula: String::new(),
    };
    report.cells.push(cell_of(id, empty));
    let formula = names(report).read(typed).unwrap();
    assert_eq!(names(report).typed(&formula), typed);
    report.cells.last_mut().unwrap().kind = Kind::Formula { formula };
}

/// A cell with a value that no project has.
fn number(id: &str, number: f64, shape: Shape) -> Cell {
    let kind = Kind::Link {
        list: "none".into(),
        step: "none".into(),
        cell: None,
    };
    let mut cell = cell_of(id, kind);
    cell.last.value = Value::Number(number, shape);
    cell
}

fn texts(shown: &[Shown]) -> Vec<&str> {
    shown.iter().map(|cell| cell.text.as_str()).collect()
}

#[test]
fn links_show_answers_and_cells_of_tables() {
    let client = Client::new();
    client.say("€ 1.500,50");
    client.answer(&client.choice, AnswerValue::Choice("yes".into()));
    let mut report = client.report(vec![
        client.link("a", &client.text, None),
        client.link("b", &client.choice, None),
        client.link("c", &client.table, Some(client.at("B2"))),
        client.link("d", &client.table, Some(client.at("B3"))),
        client.link("e", &client.table, Some(client.at("A1"))),
    ]);
    formula(&mut report, "f", "=R1*2");
    formula(&mut report, "g", "=R4*0,05");
    formula(&mut report, "h", "=IF(R2=\"Yes\";R6;0)");
    let shown = client.shown(&report);
    let want = [
        "€ 1.500,50",
        "Yes",
        "5%",
        "120000",
        "",
        "3001",
        "6000",
        "3001",
    ];
    assert_eq!(texts(&shown), want);
    assert!(shown.iter().all(|cell| cell.gone.is_none() && !cell.hidden));
}

#[test]
fn answers_are_the_same_numbers_as_in_slide() {
    let english = NumberStyle {
        decimal: '.',
        group: ',',
        ..GREEK
    };
    // The report writes them in its own way, with the words around them.
    for (numbers, typed, text, double) in [
        (Some(GREEK), "1,500", "1,500", "3"),
        (Some(GREEK), "1.500", "1.500", "3000"),
        (Some(english), "1.500", "1,500", "3"),
        (Some(english), "1,500", "1.500", "3000"),
        (Some(english), "€ 1,500.25 ", "€ 1.500,25", "3000,5"),
        (Some(english), "(2,400)", "(2.400)", "-4800"),
        (Some(english), "12.5 %", "12,5 %", "0,25"),
        (Some(english), "12", "12", "24"),
        (Some(english), "1,500 people", "1,500 people", "#VALUE!"),
        // Nobody knows who wrote it.
        (None, "1,500", "1.500", "3000"),
    ] {
        let client = Client::new();
        save_numbers(&client.root, &me(), numbers).unwrap();
        client.say(typed);
        let mut report = client.report(vec![client.link("a", &client.text, None)]);
        formula(&mut report, "b", "=R1*2");
        let shown = client.shown(&report);
        assert_eq!(texts(&shown), [text, double], "{typed} in {numbers:?}");
    }
}

#[test]
fn links_stay_when_steps_get_other_codes_and_the_file_another_name() {
    let client = Client::new();
    client.say("Alpha");
    let report = client.report(vec![
        client.link("a", &client.text, None),
        client.link("b", &client.table, Some(client.at("B3"))),
    ]);
    let before = client.shown(&report);
    let code = client.step(&client.text).code;
    renumber_steps(&client.path, "NEW", Renumber::All, &me()).unwrap();
    assert_ne!(client.step(&client.text).code, code);
    let path = rename_item(&client.root, &client.path, "Other", &me()).unwrap();
    assert!(!client.path.exists());
    let after = client.shown(&report);
    assert_eq!(texts(&before), ["Alpha", "120000"]);
    assert_eq!(texts(&after), texts(&before));
    assert!(after.iter().all(|cell| cell.gone.is_none()));
    // Only the names are other ones.
    let steps = [&client.text, &client.table];
    let ends = ["", " · B3"];
    let list = load_checklist(&path).unwrap();
    let names = steps.map(|step| format!("{} · {}", list.title, list.step(step).unwrap().code));
    for ((shown, name), end) in after.iter().zip(names).zip(ends) {
        assert_eq!(shown.label, name + end);
    }
    assert_eq!(before[0].label, "Planning · PLA-101");
}

#[test]
fn what_is_gone_keeps_its_last_value_and_says_why() {
    let client = Client::new();
    client.say("12");
    let mut report = client.report(vec![
        client.link("a", &client.text, None),
        client.link("b", &client.table, Some(client.at("B2"))),
    ]);
    formula(&mut report, "c", "=R1*2");
    formula(&mut report, "d", "=SUM(R2:R3)");
    formula(&mut report, "e", "=R2*2");
    for (cell, shown) in report.cells.clone().iter().zip(client.shown(&report)) {
        let ix = report
            .cells
            .iter()
            .position(|held| held.id == cell.id)
            .unwrap();
        report.cells[ix].last = shown.held;
    }
    delete_steps(&client.path, std::slice::from_ref(&client.text), &me()).unwrap();
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["12", "5%", "24", "24,05", "0,1"]);
    let gone: Vec<_> = shown.iter().map(|cell| cell.gone).collect();
    let step = Some(Gone::Step);
    assert_eq!(
        gone,
        [step, None, step, step, None],
        "also what works with it"
    );
    let at: Vec<_> = shown.iter().map(|cell| cell.gone_at.as_deref()).collect();
    assert_eq!(at, [Some("a"), None, Some("a"), Some("a"), None]);
    assert_eq!(shown[2].label, "=R1*2");
    let shown = work_out(&report, Err(Gone::Project), &GREEK);
    assert_eq!(texts(&shown), ["12", "5%", "24", "24,05", "0,1"]);
    assert!(shown.iter().all(|cell| cell.gone == Some(Gone::Project)));
}

#[test]
fn what_a_rule_hides_counts_as_empty() {
    let client = Client::new();
    client.say("12");
    client.answer(&client.choice, AnswerValue::Choice("no".into()));
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::No,
        targets: vec![client.text.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    set_step_rules(&client.path, &client.choice, &[], vec![rule], &me()).unwrap();
    let report = client.report(vec![client.link("a", &client.text, None)]);
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), [""]);
    assert!(shown[0].hidden && shown[0].gone.is_none());
}

#[test]
fn formulas_keep_all_digits_and_the_look_of_their_numbers() {
    let mut report = Report {
        project: None,
        cells: vec![
            number("a", 1. / 3., Shape::General),
            number("b", 0.05, Shape::Percent(0)),
            number("c", 46387., Shape::Date),
            number("d", -1234.5, Shape::Number(2)),
        ],
        ..Report::default()
    };
    formula(&mut report, "e", "=R1*3");
    formula(&mut report, "f", "=R2");
    formula(&mut report, "g", "=R3+1");
    formula(&mut report, "h", "=R4*2");
    formula(&mut report, "i", "=R1/0");
    formula(&mut report, "j", "=SUM(R1;R2)*0");
    let shown = work_out(&report, Err(Gone::Project), &GREEK);
    assert_eq!(shown[4].held.value, Value::Number(1., Shape::General));
    let want = ["5%", "31/12/2026", "-1.234,50", "1", "5%"];
    assert_eq!(texts(&shown)[1..6], want);
    assert_eq!(shown[8].text, "#DIV/0!");
    assert_eq!(shown[9].text, "0");
}

#[test]
fn texts_that_look_like_formulas_and_circles_do_no_harm() {
    let client = Client::new();
    client.say("=1+1");
    let mut report = client.report(vec![client.link("a", &client.text, None)]);
    formula(&mut report, "b", "=R1");
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), ["=1+1", "=1+1"]);
    let own = Kind::Formula {
        formula: "=⟦c.value⟧+1".into(),
    };
    report.cells.push(cell_of("c", own));
    assert_eq!(client.shown(&report)[2].text, "#CIRC!");
    assert!(names(&report).read("=R9").is_err());
    assert!(names(&report).read("=SUM(R1").is_err());
}

#[test]
fn a_report_comes_back_from_its_text() {
    let client = Client::new();
    let mut report = client.report(vec![
        number("a", 1. / 3., Shape::Number(2)),
        client.link("b", &client.table, Some(client.at("B3"))),
    ]);
    formula(&mut report, "c", "=R1*0,1");
    let text = serde_json::to_string(&report).unwrap();
    assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), report);
}

fn files(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.insert(path.clone(), Vec::new());
            files(&path, out);
        } else {
            out.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
}

#[test]
fn reading_leaves_the_project_as_it_is() {
    let client = Client::new();
    // Opening a project in Slide would take this file in.
    std::fs::write(client.root.join("loose.txt"), "x").unwrap();
    let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
    files(client.dir.path(), &mut before);
    let report = client.report(vec![client.link("a", &client.table, Some(client.at("B3")))]);
    let (mut live, heard) = live();
    live.follow(report, Vec::new());
    next(&heard, |update| update.cells[0].text == "120000");
    files(client.dir.path(), &mut after);
    assert_eq!(before, after);
}

fn live() -> (Live, Receiver<Update>) {
    let (tell, heard) = channel();
    let live = Live::start(GREEK, move |update| {
        let _ = tell.send(update);
    });
    (live.unwrap(), heard)
}

/// Waits for an update that is as `wanted`.
fn next(heard: &Receiver<Update>, wanted: impl Fn(&Update) -> bool) -> Update {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let update = heard.recv_timeout(left).unwrap();
        if wanted(&update) {
            return update;
        }
    }
}

#[test]
fn what_is_saved_shows_at_once() {
    let client = Client::new();
    client.say("100");
    let mut report = client.report(vec![client.link("a", &client.text, None)]);
    formula(&mut report, "b", "=R1*0,05");
    let (mut live, heard) = live();
    let number = live.follow(report, Vec::new());
    let first = next(&heard, |_| true);
    assert_eq!(
        (first.report, texts(&first.cells)),
        (number, vec!["100", "5"])
    );
    let mut slowest = Duration::ZERO;
    for value in 1..=20 {
        client.say(&format!("{}", value * 200));
        let saved = Instant::now();
        let want = format!("{}", value * 10);
        next(&heard, |update| update.cells[1].text == want);
        slowest = slowest.max(saved.elapsed());
    }
    println!("slowest after a save: {slowest:?}");
    assert!(slowest < Duration::from_secs(3), "{slowest:?}");
}

#[test]
fn a_project_that_goes_and_comes_back_is_found_again() {
    let client = Client::new();
    client.say("100");
    let report = client.report(vec![client.link("a", &client.text, None)]);
    let (mut live, heard) = live();
    let elsewhere = client.dir.path().join("Elsewhere");
    live.follow(report, vec![elsewhere.join("report.docx")]);
    next(&heard, |update| update.cells[0].text == "100");
    client.say("200");
    next(&heard, |update| update.cells[0].text == "200");
    // Under another name, which the report does not know. A watcher must not keep that from Slide.
    let away = client.dir.path().join("Away");
    std::fs::rename(&client.root, &away).unwrap();
    let update = next(&heard, |update| update.cells[0].gone.is_some());
    assert_eq!(update.cells[0].text, "200", "the last value");
    assert_eq!(update.cells[0].gone, Some(Gone::Project));
    std::fs::rename(&away, &elsewhere).unwrap();
    let update = next(&heard, |update| update.cells[0].gone.is_none());
    assert_eq!(update.cells[0].text, "200");
}

#[test]
fn another_project_in_the_same_place_is_not_taken_for_it() {
    let client = Client::new();
    let places = [client.root.clone(), client.path.clone()];
    let id = load_project(&client.root).unwrap().file.id;
    assert_eq!(find_project(&id, &places[1..]).unwrap().root, client.root);
    assert!(find_project("another", &places).is_none());
}

/// Slide replaces its files. Whoever reads them all the time must not make a save fail.
#[test]
fn reading_all_the_time_keeps_no_save_back() {
    let client = Client::new();
    let root = client.root.clone();
    let (stop, stopped) = channel::<()>();
    let reader = std::thread::spawn(move || {
        let (mut read, mut failed) = (0, 0);
        while stopped.try_recv().is_err() {
            match Snapshot::read(&root) {
                Ok(_) => read += 1,
                Err(_) => failed += 1,
            }
        }
        (read, failed)
    });
    let mut slowest = Duration::ZERO;
    for value in 0..60 {
        let start = Instant::now();
        client.say(&value.to_string());
        slowest = slowest.max(start.elapsed());
    }
    stop.send(()).unwrap();
    let (read, failed) = reader.join().unwrap();
    println!("read {read} times, {failed} failed; slowest save {slowest:?}");
    assert!(read > 0);
    assert_eq!(failed, 0);
}

#[test]
fn choices_show_what_links_would() {
    let client = Client::new();
    client.say("1500");
    let choices = Snapshot::read(&client.root).unwrap().choices(&GREEK);
    let find = |id: &str| {
        let mut steps = choices.iter().flat_map(|list| &list.steps);
        steps.find(|step| step.id == id).unwrap()
    };
    let said = find(&client.text);
    assert_eq!(said.code, "PLA-101");
    assert_eq!(said.answer, "1500");
    let table = find(&client.table);
    assert_eq!(table.rows[2][1], (client.at("B3"), "120000".to_owned()));
    let cells = vec![
        client.link("a", &said.id, None),
        client.link("b", &table.id, Some(table.rows[2][1].0.clone())),
    ];
    let shown = client.shown(&client.report(cells));
    assert_eq!(texts(&shown), ["1500", "120000"]);
}

#[test]
fn what_goes_after_it_got_another_code_keeps_the_new_one() {
    let client = Client::new();
    client.say("100");
    let (mut live, heard) = live();
    live.follow(
        client.report(vec![client.link("a", &client.text, None)]),
        Vec::new(),
    );
    next(&heard, |update| {
        update.cells[0].label == "Planning · PLA-101"
    });
    renumber_steps(&client.path, "NEW", Renumber::All, &me()).unwrap();
    let label = format!("Planning · {}", client.step(&client.text).code);
    next(&heard, |update| update.cells[0].label == label);
    delete_steps(&client.path, std::slice::from_ref(&client.text), &me()).unwrap();
    let last = next(&heard, |update| update.cells[0].gone.is_some());
    assert_eq!(last.cells[0].label, label);
}

const RED: [u8; 3] = [192, 0, 0];
const GREEN: [u8; 3] = [0, 128, 0];

fn color(report: &mut Report, ix: usize, when: When, limit: &str, color: [u8; 3]) {
    let id = report.cells[ix].id.clone();
    let limit = names(report).read_limit(&id, limit).unwrap();
    let look = Look::of(color);
    let rule = LookRule { when, limit, look };
    report.cells[ix].looks.push(rule);
}

#[test]
fn a_look_is_kept_with_its_condition() {
    let look = Look {
        fill: Some([255, 230, 0]),
        bold: true,
        ..Look::of(RED)
    };
    let rule = LookRule {
        when: When::Below,
        limit: "0".into(),
        look,
    };
    let text = serde_json::to_string(&rule).unwrap();
    assert_eq!(serde_json::from_str::<LookRule>(&text).unwrap(), rule);
    // One that is only a color is short.
    let rule = LookRule {
        look: Look::of(RED),
        ..rule
    };
    let text = r#"{"when":"below","limit":"0","color":[192,0,0]}"#;
    assert_eq!(serde_json::to_string(&rule).unwrap(), text);
    assert_eq!(serde_json::from_str::<LookRule>(text).unwrap(), rule);
}

#[test]
fn a_color_goes_by_its_limit() {
    let general = Shape::General;
    let mut report = Report {
        project: None,
        cells: vec![
            number("a", -5., general),
            number("b", 6000., general),
            number("c", 9000.5, general),
        ],
        ..Report::default()
    };
    formula(&mut report, "d", "=R3*2");
    color(&mut report, 0, When::Below, "0", RED);
    color(&mut report, 1, When::Above, "R3", RED);
    color(&mut report, 1, When::Below, "9.000,5", GREEN);
    color(&mut report, 2, When::Above, "=R2*1,5", RED);
    color(&mut report, 3, When::Equal, "18001", GREEN);
    let typed: Vec<_> = report
        .cells
        .iter()
        .flat_map(|cell| cell.looks.iter().map(move |rule| (&cell.id, rule)))
        .map(|(id, rule)| names(&report).typed_limit(id, &rule.limit))
        .collect();
    assert_eq!(typed, ["0", "=R3", "9000,5", "=R2*1,5", "18001"]);
    let colors = |report: &Report| {
        let shown = work_out(report, Err(Gone::Project), &GREEK);
        shown
            .iter()
            .map(|cell| cell.look.map(|look| look.color))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        colors(&report),
        [Some(RED), Some(GREEN), Some(RED), Some(GREEN)]
    );
    report.cells[1].last.value = Value::Number(10000., general);
    report.cells[0].last.value = Value::Text("none".into());
    assert_eq!(colors(&report), [None, Some(RED), None, Some(GREEN)]);
    // The limits are no cells: a formula does not find them.
    assert!(names(&report).read("=R5").is_err());
    let text = serde_json::to_string(&report).unwrap();
    assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), report);
}

#[test]
fn a_condition_holds_for_what_it_can_be_compared_with() {
    let number = |number| Value::Number(number, Shape::General);
    let text = |text: &str| Value::Text(text.into());
    let sum = number(0.1 + 0.2);
    assert!(When::Equal.holds(&sum, &number(0.3)));
    assert!(!When::Above.holds(&sum, &number(0.3)));
    // Shown as 0, so it is 0.
    let rest = number(1000.3 - 1000. - 0.3);
    assert_ne!(rest, number(0.));
    assert!(When::Equal.holds(&rest, &number(0.)));
    assert!(!When::Below.holds(&rest, &number(0.)));
    assert!(!When::Other.holds(&rest, &number(0.)));
    assert!(When::Above.holds(&number(1e-10), &number(0.)));
    assert!(When::Equal.holds(&text("Yes "), &text("yes")));
    assert!(When::Other.holds(&text("No"), &text("yes")));
    assert!(When::Other.holds(&text("No"), &number(1.)));
    assert!(!When::Below.holds(&text("No"), &number(1.)));
    assert!(!When::Below.holds(&Value::Empty, &number(1.)));
    assert!(!When::Other.holds(&Value::Fault("#REF!".into()), &number(1.)));
    assert!(When::Empty.holds(&text(" "), &Value::Empty));
    assert!(!When::Empty.holds(&number(0.), &Value::Empty));
}

#[test]
fn a_limit_is_typed_again_as_it_was_meant() {
    let cells = vec![
        number("a", 1., Shape::General),
        number("b", 2., Shape::General),
    ];
    let report = Report {
        project: None,
        cells,
        ..Report::default()
    };
    let read = |typed: &str| names(&report).read_limit("a", typed);
    let cell = read("R2").unwrap();
    for same in ["r2", "$R$2", "=R2"] {
        assert_eq!(read(same).as_ref(), Ok(&cell), "{same}");
    }
    // So they were called once. The second has a Greek alpha.
    for once in ["a2", "Α2", "$A$2", "=A2"] {
        assert!(matches!(read(once), Err(BadEntry::Bare(_))), "{once}");
    }
    assert!(read("R9").is_err(), "there is no such cell");
    for typed in ["'R2", "'R9", "'Α2", "High", "'5", "A", "AB2", "9000,5"] {
        let kept = read(typed).unwrap();
        assert_eq!(names(&report).typed_limit("a", &kept), typed);
        assert_eq!(read(typed).unwrap(), kept);
    }
}

#[test]
fn what_must_be_filled_in_is_missing_while_it_is_empty() {
    let client = Client::new();
    let mut report = client.report(vec![client.link("a", &client.text, None)]);
    let missing = |report: &Report| client.shown(report)[0].missing;
    assert!(!missing(&report));
    report.cells[0].required = true;
    assert!(missing(&report));
    client.say("12");
    assert!(!missing(&report));
}

/// Formulas go by the project's tags, follow them, and keep what they came to when it goes.
#[test]
fn formulas_go_by_the_tags_of_the_project() {
    let client = Client::new();
    let me = me();
    let tag = |name| {
        let state = save_project_tag(&client.root, &me, None, name, "", 0).unwrap();
        state.tags.last().unwrap().id
    };
    let (cash, single) = (tag("Cash"), tag("Materiality"));
    let give = |places: &[&str], tag: u64| {
        let cells: Vec<CellId> = places.iter().map(|place| client.at(place)).collect();
        set_cell_tags(&client.path, &client.table, &cells, &[tag], None, &me).unwrap();
    };
    client.write("A1", "100");
    client.write("A2", "20.5");
    give(&["A1", "A2"], cash);
    give(&["B3"], single);
    let source = Snapshot::read(&client.root).unwrap();
    let mut report = Report {
        project: client.report(Vec::new()).project,
        ..Report::default()
    };
    let without = names(&report).read("=SUMTAG(\"Cash\")");
    assert!(matches!(without, Err(BadEntry::Formula(BadFormula::NoTag(name))) if name == "Cash"));
    report.tags = source.tags().to_vec();
    let read = |typed: &str| names(&report).read(typed).unwrap();
    assert_eq!(read("=sumtag( cash )"), read("=SUMTAG(\"Cash\")"));
    formula(&mut report, "sum", "=SUMTAG(\"Cash\")");
    formula(
        &mut report,
        "both",
        "=R1+COUNTTAG(\"Cash\")+TAGVALUE(\"Materiality\")",
    );
    formula(&mut report, "many", "=TAGVALUE(\"Cash\")");
    color(
        &mut report,
        0,
        When::Above,
        "=COUNTTAG(\"Cash\")",
        [1, 2, 3],
    );
    let wanted = ["120,5", "120122,5", "#VALUE!"];
    let shown = client.shown(&report);
    assert_eq!(texts(&shown), wanted);
    assert_eq!(shown[0].label, "=SUMTAG(\"Cash\")");
    assert_eq!(shown[0].look, Some(Look::of([1, 2, 3])));
    assert!(shown.iter().all(|cell| cell.gone.is_none()));

    // Without the project they stay as they were, and say why.
    let other = tag("Other");
    report.set_tags(Snapshot::read(&client.root).unwrap().tags());
    assert_eq!(report.tags.len(), 2, "{other} is not in a formula");
    let kept: Report = serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();
    assert_eq!(kept, report);
    let old = work_out(&kept, Err(Gone::Project), &GREEK);
    assert_eq!(texts(&old), wanted);
    assert!(old.iter().all(|cell| cell.gone == Some(Gone::Project)));
    assert_eq!(old[1].gone_at.as_deref(), Some("both"));

    // A copy of the project from before the tag was made does not know it.
    let mut unknown = report.clone();
    let Kind::Formula { formula } = &mut unknown.cells[0].kind else {
        panic!("it is a formula");
    };
    *formula = "=SUMTAG(⟦#999⟧)".into();
    assert_eq!(client.shown(&unknown)[0].text, "#REF!");

    // A new name is in the formula, and a new value in its result.
    save_project_tag(&client.root, &me, Some(cash), "Bank", "", 0).unwrap();
    client.write("A1", "200");
    let shown = client.shown(&report);
    assert_eq!(shown[0].label, "=SUMTAG(\"Bank\")");
    assert_eq!(shown[0].text, "220,5");
}

/// Whoever types a formula finds the tags there, and a saved tag shows at once.
#[test]
fn updates_have_the_tags_of_the_project() {
    let client = Client::new();
    let me = me();
    let state = save_project_tag(&client.root, &me, None, "Cash", "", 0).unwrap();
    let cash = state.tags.last().unwrap().id;
    let mut report = Report {
        project: client.report(Vec::new()).project,
        tags: Snapshot::read(&client.root).unwrap().tags().to_vec(),
        ..Report::default()
    };
    formula(&mut report, "sum", "=SUMTAG(\"Cash\")");
    let (mut live, heard) = live();
    live.follow(report, Vec::new());
    let update = next(&heard, |update| update.cells[0].text == "0");
    assert!(update.tags.iter().any(|tag| tag.name == "Cash"));
    let cells = [client.at("B1")];
    set_cell_tags(&client.path, &client.table, &cells, &[cash], None, &me).unwrap();
    next(&heard, |update| update.cells[0].text == "2400000");
    let away = client.dir.path().join("Away");
    std::fs::rename(&client.root, &away).unwrap();
    let update = next(&heard, |update| update.cells[0].gone.is_some());
    assert_eq!(update.cells[0].text, "2400000");
    assert_eq!(update.tags.len(), 1);
}

#[test]
fn a_record_without_properties_is_read_as_before() {
    let text = r#"{"cells":[{"id":"a","kind":{"kind":"formula","formula":"=1"}}]}"#;
    let report: Report = serde_json::from_str(text).unwrap();
    let kind = Kind::Formula {
        formula: "=1".into(),
    };
    assert_eq!(report.cells, [cell_of("a", kind)]);
    let again = serde_json::to_string(&report).unwrap();
    assert!(!again.contains("locked") && !again.contains("colors"));
}

/// Copies a project for the next year. It keeps its id.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

#[test]
fn a_report_shows_its_own_copy_of_a_project_and_no_other() {
    let client = Client::new();
    client.say("2026");
    let report = client.report(vec![client.link("a", &client.text, None)]);
    let next_year = client.dir.path().join("Next year");
    copy(&client.root, &next_year);
    let old = client.root.clone();
    let path = next_year.join(client.path.strip_prefix(&old).unwrap());
    let client = Client {
        root: next_year.clone(),
        path,
        ..client
    };
    client.say("2027");
    let (mut live, heard) = live();
    live.follow(report.clone(), vec![old.join("a.slidereport")]);
    let update = next(&heard, |_| true);
    assert_eq!(update.cells[0].text, "2026");
    assert_eq!(update.root.as_ref(), Some(&old));
    let second = live.follow(report.clone(), vec![next_year.join("a.slidereport")]);
    let update = next(&heard, |update| update.report == second);
    assert_eq!(update.cells[0].text, "2027");
    assert_eq!(update.root.as_ref(), Some(&next_year));
    // The other year's project is where the report was last, but it does not stand in for this one.
    let away = client.dir.path().join("Away");
    std::fs::rename(&next_year, &away).unwrap();
    let update = next(&heard, |update| update.cells[0].gone.is_some());
    assert_eq!(update.cells[0].gone, Some(Gone::Project));
    assert_eq!(update.cells[0].text, "2027");
    std::fs::rename(&away, &next_year).unwrap();
    let update = next(&heard, |update| update.cells[0].gone.is_none());
    assert_eq!(update.cells[0].text, "2027");
}

#[test]
fn a_file_that_is_no_checklist_stops_nothing() {
    let client = Client::new();
    client.say("100");
    let docs = docs_dir(&client.root);
    std::fs::write(docs.join("Broken.list"), "").unwrap();
    std::fs::write(docs.join("Newer.list"), "{\"format\": 99}").unwrap();
    let report = client.report(vec![client.link("a", &client.text, None)]);
    assert_eq!(texts(&client.shown(&report)), ["100"]);
}

#[test]
fn a_step_that_got_a_table_no_longer_has_the_answer() {
    let client = Client::new();
    let report = client.report(vec![client.link("a", &client.table, None)]);
    let shown = client.shown(&report);
    assert_eq!(shown[0].gone, Some(Gone::Cell));
    let source = Snapshot::read(&client.root).unwrap();
    let choices = source.choices(&GREEK);
    let steps = choices.iter().flat_map(|list| &list.steps);
    assert_eq!(steps.filter(|step| !step.rows.is_empty()).count(), 1);
}

#[test]
fn a_limit_for_a_percent_is_one_too() {
    let mut report = Report {
        project: None,
        cells: vec![number("a", 0.07, Shape::Percent(0))],
        ..Report::default()
    };
    let limit = names(&report).read_limit("a", "5").unwrap();
    assert_eq!(limit, "5%");
    assert_eq!(names(&report).typed_limit("a", &limit), "5%");
    assert_eq!(names(&report).read_limit("a", "5%").unwrap(), "5%");
    // One from before it was in hundredths is typed so that it is read as the same.
    for (kept, typed) in [
        ("0.1", "10%"),
        ("0.07", "7%"),
        ("0.125", "12,5%"),
        ("-3000", "-300000%"),
    ] {
        assert_eq!(names(&report).typed_limit("a", kept), typed);
        let again = names(&report).read_limit("a", typed).unwrap();
        let number = |stored: &str| match Figure::read(stored) {
            Figure::Number(number, _) => number,
            other => panic!("{other:?}"),
        };
        assert!((number(&again) - number(kept)).abs() < 1e-12, "{again}");
    }
    report.cells[0].looks = vec![LookRule {
        when: When::Above,
        limit,
        look: Look::of([1, 2, 3]),
    }];
    let shown = work_out(&report, Err(Gone::Project), &GREEK);
    assert_eq!(shown[0].look, Some(Look::of([1, 2, 3])));
    report.cells[0].shape = Some(Shape::Number(0));
    assert_eq!(names(&report).read_limit("a", "5").unwrap(), "5");
}

/// A signed checklist keeps a result when what it takes from is deleted. A report has that too,
/// and follows as soon as the checklist is unlocked, which writes no checklist.
#[test]
fn a_kept_result_is_let_go_with_the_unlocking() {
    let client = Client::new();
    let sums = create_checklist(&client.root, &docs_dir(&client.root), "Sums", &me()).unwrap();
    let made = add_table_step(&sums, None, 1, 1, &me()).unwrap();
    let step = made.groups.last().unwrap().steps.last().unwrap().clone();
    let cell = step.grid(None).unwrap().rows[0].cells[0].id.clone();
    client.write("A1", "1");
    client.write("A2", "2");
    client.write("A3", "4");
    update_step(
        &client.path,
        &client.table,
        "LOA",
        "Loans",
        AnswerType::Table,
        &me(),
    )
    .unwrap();
    let lists = [client.list(), made.clone()];
    let book = Book::of_lists(&lists);
    let style = NumberStyle::default();
    let text = book
        .read(&step.id, &cell, "=SUM(LOA!A1:A3)", &style)
        .unwrap();
    let write = TableEdit::Write(vec![(cell.clone(), text)]);
    edit_table(&sums, &step.id, &[write], &me()).unwrap();
    arke_project::set_sign_mark(&client.root, &sums, &me(), "preparer", true).unwrap();
    let link = Kind::Link {
        list: made.id,
        step: step.id,
        cell: Some(cell),
    };
    let report = client.report(vec![cell_of("a", link)]);
    let (mut live, heard) = live();
    live.follow(report, Vec::new());
    next(&heard, |update| update.cells[0].text == "7");
    let delete = TableEdit::DeleteRows(vec![client.at("A3").row]);
    edit_table(&client.path, &client.table, &[delete], &me()).unwrap();
    arke_project::unlock_checklist(&sums, "again", &me()).unwrap();
    next(&heard, |update| update.cells[0].text == "3");
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Rules that hide parts of tables, and rules that go by what is in a cell.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::path::PathBuf;

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, CellId, Change, Checklist, Error, Grid, NumberStyle,
    Part, Placed, RuleWhen, Spot, Step, StepPatch, StepRule, TableEdit, TableEntries, Verdict,
    add_table_step, circles, copy_checklist, create_checklist, create_project, docs_dir,
    edit_table, load_checklist, reasons, reasons_for_cell, ruled, save_answers, set_step_rules,
    update_step,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

struct Sheet {
    _dir: tempfile::TempDir,
    root: PathBuf,
    list: PathBuf,
}

/// A checklist with a Yes/No question `Q` and the tables `A` and `B` of three columns and six rows.
fn sheet() -> Sheet {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let list = create_checklist(&root, &docs_dir(&root), "Planning", &me()).unwrap();
    add_table_step(&list, None, 3, 6, &me()).unwrap();
    add_table_step(&list, None, 3, 6, &me()).unwrap();
    let held = load_checklist(&list).unwrap();
    let steps = held.groups.iter().flat_map(|group| &group.steps);
    for (step, code) in steps.zip(["Q", "A", "B"]) {
        let answer = if code == "Q" {
            AnswerType::YesNo
        } else {
            step.answer_type
        };
        update_step(&list, &step.id, code, "Do it", answer, &me()).unwrap();
    }
    Sheet {
        _dir: dir,
        root,
        list,
    }
}

fn step_in(list: &Checklist, code: &str) -> Step {
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.find(|step| step.code == code).unwrap().clone()
}

fn whole(step: &Step) -> Grid {
    step.grid(step.answer.value.as_ref()).unwrap()
}

impl Sheet {
    fn now(&self) -> Checklist {
        load_checklist(&self.list).unwrap()
    }

    fn step(&self, code: &str) -> Step {
        step_in(&self.now(), code)
    }

    fn cell(&self, code: &str, place: &str) -> CellId {
        let column = usize::from(place.as_bytes()[0] - b'A');
        let row: usize = place[1..].parse().unwrap();
        whole(&self.step(code)).rows[row - 1].cells[column]
            .id
            .clone()
    }

    /// Writes in a table as its author.
    fn write(&self, code: &str, cells: &[(&str, &str)]) {
        for (place, typed) in cells {
            let (held, step, cell) = (self.now(), self.step(code), self.cell(code, place));
            let text = if typed.starts_with('=') {
                let style = NumberStyle::default();
                Book::of_lists([&held])
                    .read(&step.id, &cell, typed, &style)
                    .unwrap()
            } else {
                (*typed).to_owned()
            };
            let edit = TableEdit::Write(vec![(cell, text)]);
            edit_table(&self.list, &step.id, &[edit], &me()).unwrap();
        }
    }

    fn enter(&self, code: &str, cells: &[(&str, &str)], complete: bool) -> Result<(), Error> {
        let step = self.step(code);
        let mut entries = match step.answer.value.clone() {
            Some(AnswerValue::Table(entries)) => entries,
            _ => TableEntries::default(),
        };
        for (place, text) in cells {
            assert!(entries.write(step.table.as_ref().unwrap(), &self.cell(code, place), text));
        }
        let value = (entries != TableEntries::default()).then_some(AnswerValue::Table(entries));
        self.answer(code, value, complete)
    }

    fn answer(&self, code: &str, value: Option<AnswerValue>, complete: bool) -> Result<(), Error> {
        let step = self.step(code);
        let patch = StepPatch {
            step_id: step.id,
            expected_revision: step.answer.revision,
            value,
            comment: String::new(),
            complete,
        };
        save_answers(&self.list, &[patch], &me()).map(|_| ())
    }

    fn say(&self, choice: &str, complete: bool) {
        let value = Some(AnswerValue::Choice(choice.into()));
        self.answer("Q", value, complete).unwrap();
    }

    fn spot(&self, from: &str, name: &str) -> Spot {
        let held = self.now();
        let book = Book::of_lists([&held]);
        book.spot(&step_in(&held, from).id, name).unwrap()
    }

    /// Adds a rule to the step `code`, about its `cell` if there is one.
    fn hide(&self, code: &str, cell: Option<&str>, when: RuleWhen, spots: &[&str], to: &[&str]) {
        let step = self.step(code);
        let mut rules = step.rules.clone();
        rules.push(StepRule {
            id: String::new(),
            when,
            targets: to.iter().map(|code| self.step(code).id).collect(),
            tags: Vec::new(),
            cell: cell.map(|cell| self.cell(code, cell)),
            spots: spots.iter().map(|name| self.spot(code, name)).collect(),
        });
        let held = set_step_rules(&self.list, &step.id, &step.rules, rules, &me()).unwrap();
        let count = step_in(&held, code).rules.len();
        assert_eq!(count, step.rules.len() + 1);
    }

    /// The names of the hidden cells of a table.
    fn hidden(&self, code: &str) -> String {
        let held = self.now();
        let verdict = Verdict::of(&[Placed::untagged(&held)]);
        let step = step_in(&held, code);
        let results = Book::of_lists([&held]).work_out(&[&step.id], verdict.cells());
        let mut grid = whole(&step);
        results.put_in(&step.id, &mut grid);
        let cells = grid.rows.iter().flat_map(|row| &row.cells);
        let hidden = cells.filter(|cell| cell.hidden);
        let names: Vec<String> = hidden.map(|cell| grid.name(&cell.id).unwrap()).collect();
        names.join(" ")
    }

    fn shown(&self, code: &str, place: &str) -> String {
        let held = self.now();
        let verdict = Verdict::of(&[Placed::untagged(&held)]);
        let step = step_in(&held, code);
        let results = Book::of_lists([&held]).work_out(&[&step.id], verdict.cells());
        let mut grid = whole(&step);
        results.put_in(&step.id, &mut grid);
        let cell = grid.cell(&self.cell(code, place)).unwrap();
        cell.figure.shown(None, &NumberStyle::default())
    }

    fn shows(&self, code: &str) -> bool {
        let held = self.now();
        Verdict::of(&[Placed::untagged(&held)]).shows_step(&step_in(&held, code).id)
    }

    fn circles(&self) -> usize {
        circles(&[Placed::untagged(&self.now())], None).len()
    }
}

#[test]
fn a_cell_hides_a_row_of_its_own_table_at_once() {
    let sheet = sheet();
    sheet.hide("A", Some("B3"), RuleWhen::AtMost("5%".into()), &["6"], &[]);
    assert_eq!(sheet.hidden("A"), "", "an empty cell is no number");
    for (value, hidden) in [
        ("6%", ""),
        ("0.05", "A6 B6 C6"),
        ("5%", "A6 B6 C6"),
        ("4.9%", "A6 B6 C6"),
        ("small", ""),
    ] {
        sheet.enter("A", &[("B3", value)], false).unwrap();
        assert_eq!(sheet.hidden("A"), hidden, "{value}");
    }
}

/// Rules and formulas go by the steps, not by their codes: new codes change nothing, not even
/// one that another step had, and formulas say the new ones.
#[test]
fn steps_can_be_given_other_codes() {
    let sheet = sheet();
    sheet.write("A", &[("A1", "7")]);
    sheet.write("B", &[("B2", "='A'!A1*2")]);
    sheet.hide("Q", None, RuleWhen::No, &["'A'!6"], &["B"]);
    let ids: Vec<String> = ["Q", "A", "B"].map(|code| sheet.step(code).id).to_vec();
    let rename = |id: &String, code: &str| {
        let held = sheet.now();
        let step = held.step(id).unwrap();
        let answer = step.answer_type;
        update_step(&sheet.list, id, code, &step.text, answer, &me()).unwrap();
    };
    // The two tables change places, so for a while both have the same code.
    rename(&ids[1], "B");
    rename(&ids[2], "PLN-003");
    rename(&ids[0], "PLN-001");
    let say = |choice: &str| {
        let value = Some(AnswerValue::Choice(choice.into()));
        sheet.answer("PLN-001", value, choice == "no").unwrap();
    };
    say("yes");
    assert_eq!(sheet.step("PLN-003").id, ids[2]);
    assert_eq!(sheet.shown("PLN-003", "B2"), "14");
    assert!(sheet.shows("PLN-003"));
    assert_eq!(sheet.hidden("B"), "");
    say("no");
    assert!(!sheet.shows("PLN-003"), "the rule still means this step");
    assert_eq!(sheet.hidden("B"), "A6 B6 C6");
    let held = sheet.now();
    let table = step_in(&held, "PLN-003");
    let text = whole(&table)
        .cell(&sheet.cell("PLN-003", "B2"))
        .unwrap()
        .text
        .clone();
    let (book, style) = (Book::of_lists([&held]), NumberStyle::default());
    let typed = book.typed(&table.id, &sheet.cell("PLN-003", "B2"), &text, &style);
    assert_eq!(typed, "='B'!A1*2");
}

#[test]
fn conditions_on_a_cell() {
    let sheet = sheet();
    let cell = sheet.cell("A", "B3");
    let id = sheet.step("A").id;
    let spots = vec![sheet.spot("A", "C")];
    let met = |when: &RuleWhen, text: &str| {
        let mut held = sheet.now();
        let step = held.step_mut(&id).unwrap();
        let mut entries = TableEntries::default();
        entries.write(step.table.as_ref().unwrap(), &cell, text);
        step.answer.value = Some(AnswerValue::Table(entries));
        step.rules = vec![StepRule {
            id: "r".into(),
            when: when.clone(),
            targets: Vec::new(),
            tags: Vec::new(),
            cell: Some(cell.clone()),
            spots: spots.clone(),
        }];
        !Verdict::of(&[Placed::untagged(&held)]).cells().is_empty()
    };
    let is = |text: &str| RuleWhen::Equals(text.into());
    let not = |text: &str| RuleWhen::Differs(text.into());
    assert!(met(&RuleWhen::Empty, "") && !met(&RuleWhen::Empty, "0"));
    assert!(met(&RuleWhen::Filled, "0") && !met(&RuleWhen::Filled, ""));
    assert!(met(&is("0"), "0") && met(&is("0"), "0%") && !met(&is("0"), ""));
    assert!(met(&not("0"), "-3") && !met(&not("0"), "0") && !met(&not("0"), ""));
    assert!(met(&is("low"), " LOW") && met(&not("low"), "high"));
    assert!(met(&RuleWhen::Contains("isk".into()), "High Risk"));
    let holds = |text: &str| RuleWhen::Contains(text.into());
    assert!(met(&holds("1500"), "1500.5") && met(&holds("5%"), "5%"));
    let date = "2026-12-31";
    assert!(met(&holds(date), date) && !met(&holds("2026-12-30"), date));
    assert!(met(&holds("12.2026"), date) && met(&holds("31/12"), date));
    assert!(met(&RuleWhen::Less(date.into()), "2026-12-30"));
    assert!(!met(&RuleWhen::Less(date.into()), date));
    assert!(met(&RuleWhen::AtLeast(date.into()), date));
    assert!(met(&RuleWhen::More("10".into()), "10.01"));
    assert!(!met(&RuleWhen::More("10".into()), "10"));
    // What only a whole step can be.
    assert!(!met(&RuleWhen::Yes, "yes") && !met(&RuleWhen::Complete, "1"));
}

#[test]
fn a_formula_decides_with_the_digits_that_are_shown() {
    let sheet = sheet();
    sheet.write("A", &[("C1", "=A1+B1-0.3")]);
    sheet.hide("A", Some("C1"), RuleWhen::Differs("0".into()), &["B3"], &[]);
    sheet.hide("A", Some("C1"), RuleWhen::Equals("0".into()), &["B4"], &[]);
    sheet
        .enter("A", &[("A1", "0.1"), ("B1", "0.2")], false)
        .unwrap();
    assert_eq!(sheet.hidden("A"), "B4");
    sheet.enter("A", &[("B1", "0.21")], false).unwrap();
    assert_eq!(sheet.hidden("A"), "B3");
    // One without a result decides nothing.
    sheet.enter("A", &[("B1", "x")], false).unwrap();
    assert_eq!(sheet.hidden("A"), "");
}

#[test]
fn what_is_hidden_counts_as_empty() {
    let sheet = sheet();
    sheet.write("A", &[("C1", "=SUM(B1:B6)")]);
    sheet.write("B", &[("A1", "='A'!B2")]);
    sheet.hide("A", Some("A1"), RuleWhen::Equals("no".into()), &["2"], &[]);
    let values = [("B1", "10"), ("B2", "5")];
    sheet.enter("A", &values, false).unwrap();
    assert_eq!(
        (sheet.shown("A", "C1"), sheet.shown("B", "A1")),
        ("15".into(), "5".into())
    );
    sheet.enter("A", &[("A1", "no")], false).unwrap();
    assert_eq!(
        (sheet.shown("A", "C1"), sheet.shown("A", "B2")),
        ("10".into(), String::new())
    );
    assert_ne!(sheet.shown("B", "A1"), "5");
    // It was only out of sight.
    sheet.enter("A", &[("A1", "yes")], false).unwrap();
    assert_eq!(sheet.shown("A", "B2"), "5");
}

#[test]
fn a_hidden_cell_need_not_be_filled_in() {
    let sheet = sheet();
    let id = sheet.step("A").id;
    let must = |place: &str| {
        let part = Part::Cells(vec![sheet.cell("A", place)]);
        let edit = TableEdit::Set(part, Change::Required(true));
        edit_table(&sheet.list, &id, &[edit], &me()).unwrap();
    };
    must("A1");
    must("B6");
    sheet.hide("A", Some("A1"), RuleWhen::Equals("no".into()), &["6"], &[]);
    let done = sheet.enter("A", &[("A1", "yes")], true);
    assert!(matches!(done, Err(Error::AnswerMissing)));
    sheet.enter("A", &[("A1", "no")], true).unwrap();
    assert!(sheet.step("A").answer.complete);
}

/// The author asked for one cell only, so with that one hidden nothing else is asked for.
#[test]
fn nothing_else_is_asked_for_when_the_required_cell_is_hidden() {
    let sheet = sheet();
    let id = sheet.step("A").id;
    let edit = TableEdit::Set(
        Part::Cells(vec![sheet.cell("A", "B6")]),
        Change::Required(true),
    );
    edit_table(&sheet.list, &id, &[edit], &me()).unwrap();
    assert!(matches!(
        sheet.enter("A", &[], true),
        Err(Error::AnswerMissing)
    ));
    sheet.hide("Q", None, RuleWhen::Yes, &["'A'!6"], &[]);
    sheet.say("yes", true);
    sheet.enter("A", &[], true).unwrap();
    assert!(sheet.step("A").answer.complete);
}

#[test]
fn a_question_hides_parts_of_tables_once_it_is_complete() {
    let sheet = sheet();
    sheet.hide("Q", None, RuleWhen::No, &["'A'!B", "B"], &[]);
    sheet.say("no", false);
    assert_eq!(sheet.hidden("A"), "");
    sheet.say("no", true);
    assert_eq!(sheet.hidden("A"), "B1 B2 B3 B4 B5 B6");
    assert_eq!(sheet.hidden("B").split(' ').count(), 18, "all of it");
    let held = sheet.now();
    let lists = [Placed::untagged(&held)];
    let verdict = Verdict::of(&lists);
    let (id, cell) = (sheet.step("A").id, sheet.cell("A", "B2"));
    assert!(verdict.shows_step(&id), "only its cells are hidden");
    assert!(ruled(&lists, &held).contains(&id));
    let why = reasons_for_cell(&lists, &verdict, &id, &cell, None);
    assert_eq!(why.len(), 1);
    assert_eq!(why[0].step.unwrap().code, "Q");
    let other = sheet.cell("A", "C2");
    assert!(reasons_for_cell(&lists, &verdict, &id, &other, None).is_empty());
    let acting = reasons(&lists, &verdict, &id);
    assert_eq!((acting.len(), acting[0].hides), (1, false));
}

#[test]
fn a_cell_hides_elsewhere_once_its_step_is_complete() {
    let sheet = sheet();
    let when = RuleWhen::Less("100".into());
    sheet.hide("A", Some("A1"), when, &["C", "'B'!2"], &["Q"]);
    sheet.enter("A", &[("A1", "50")], false).unwrap();
    assert_eq!(sheet.hidden("A").split(' ').count(), 6);
    assert_eq!((sheet.shows("Q"), sheet.hidden("B")), (true, String::new()));
    sheet.enter("A", &[], true).unwrap();
    assert_eq!(
        (sheet.shows("Q"), sheet.hidden("B")),
        (false, "A2 B2 C2".into())
    );
}

/// Or the entry that hid it could not be taken back.
#[test]
fn a_rule_leaves_the_cells_it_goes_by() {
    let sheet = sheet();
    sheet.write("A", &[("C6", "=A1-A2")]);
    let id = sheet.step("A").id;
    let rules = vec![StepRule {
        id: String::new(),
        when: RuleWhen::Equals("0".into()),
        targets: vec![id.clone()],
        tags: Vec::new(),
        cell: Some(sheet.cell("A", "C6")),
        spots: vec![Spot {
            step: id.clone(),
            row: None,
            column: None,
        }],
    }];
    set_step_rules(&sheet.list, &id, &[], rules, &me()).unwrap();
    sheet
        .enter("A", &[("A1", "7"), ("A2", "7")], false)
        .unwrap();
    let hidden = sheet.hidden("A");
    let hidden: Vec<&str> = hidden.split(' ').collect();
    assert_eq!(hidden.len(), 15);
    assert!(
        ["A1", "A2", "C6"]
            .iter()
            .all(|place| !hidden.contains(place))
    );
    assert!(sheet.shows("A"));
    assert_eq!(sheet.circles(), 0);
}

#[test]
fn cells_that_hide_each_other_stay_and_are_told_of() {
    let sheet = sheet();
    sheet.write("A", &[("C1", "=B1+0")]);
    sheet.hide("A", Some("A1"), RuleWhen::Filled, &["B1"], &[]);
    assert_eq!(sheet.circles(), 0);
    // By way of the formula, which is empty without B1.
    sheet.hide("A", Some("C1"), RuleWhen::Equals("5".into()), &["A1"], &[]);
    assert_eq!(sheet.circles(), 1);
    sheet.hide("A", Some("A3"), RuleWhen::Filled, &["B3"], &[]);
    let all = [("A1", "1"), ("B1", "5"), ("A3", "1")];
    sheet.enter("A", &all, false).unwrap();
    assert_eq!(sheet.hidden("A"), "B3");
    assert!(sheet.shows("A"));
    assert_eq!(sheet.circles(), 1);
}

#[test]
fn a_hidden_cell_decides_nothing() {
    let sheet = sheet();
    sheet.hide("A", Some("A1"), RuleWhen::Filled, &["2"], &[]);
    sheet.hide("A", Some("A2"), RuleWhen::Filled, &["3"], &[]);
    sheet.hide("A", Some("A2"), RuleWhen::Empty, &["4"], &[]);
    sheet.enter("A", &[("A2", "x")], false).unwrap();
    assert_eq!(sheet.hidden("A"), "A3 B3 C3");
    sheet.enter("A", &[("A1", "x")], false).unwrap();
    assert_eq!(sheet.hidden("A"), "A2 B2 C2");
}

#[test]
fn a_rule_goes_with_a_copy() {
    let sheet = sheet();
    sheet.hide("A", Some("A1"), RuleWhen::Filled, &["2", "'B'!C1"], &[]);
    let copy = docs_dir(&sheet.root).join("Copy.list");
    let copied = copy_checklist(&sheet.list, &copy, &me()).unwrap();
    let rule = &step_in(&copied, "A").rules[0];
    let steps: Vec<&str> = rule.spots.iter().map(|spot| spot.step.as_str()).collect();
    assert_eq!(steps, [step_in(&copied, "A").id, step_in(&copied, "B").id]);
    assert_eq!(rule.cell, Some(sheet.cell("A", "A1")));
}

#[test]
fn rules_that_can_do_nothing_are_not_kept() {
    let sheet = sheet();
    let id = sheet.step("A").id;
    let rule = |cell: Option<CellId>, when: RuleWhen, spot: Spot| StepRule {
        id: String::new(),
        when,
        targets: Vec::new(),
        tags: Vec::new(),
        cell,
        spots: vec![spot],
    };
    let own = sheet.spot("A", "2");
    let cell = Some(sheet.cell("A", "A1"));
    let gone = Spot {
        step: "gone".into(),
        row: None,
        column: None,
    };
    let rules = vec![
        rule(None, RuleWhen::Complete, own.clone()),
        rule(cell.clone(), RuleWhen::Less(" ".into()), own.clone()),
        rule(cell.clone(), RuleWhen::Filled, gone),
        rule(cell, RuleWhen::Filled, own),
    ];
    let held = set_step_rules(&sheet.list, &id, &[], rules, &me()).unwrap();
    assert_eq!(step_in(&held, "A").rules.len(), 1);
    // A step that has no table any more has no cell to go by.
    update_step(&sheet.list, &id, "A", "Do it", AnswerType::Text, &me()).unwrap();
    let step = sheet.step("A");
    assert!(!arke_project::can_match(step.answer_type, &step.rules[0]));
    assert!(
        Verdict::of(&[Placed::untagged(&sheet.now())])
            .cells()
            .is_empty()
    );
}

#[test]
fn parts_of_tables_have_names() {
    let sheet = sheet();
    let held = sheet.now();
    let book = Book::of_lists([&held]);
    let (question, table) = (sheet.step("Q").id, sheet.step("A").id);
    for (from, typed, name) in [
        (&table, "b3", (None, "B3")),
        (&table, " 3", (None, "3")),
        (&table, "C", (None, "C")),
        (&table, "'B'!3", (Some("B"), "3")),
        (&table, "'B'", (Some("B"), "")),
        (&question, "B", (Some("B"), "")),
        (&question, "'A'!A1", (Some("A"), "A1")),
        (&question, "a!A", (Some("A"), "A")),
    ] {
        let spot = book.spot(from, typed).unwrap();
        let name = (name.0.map(str::to_owned), name.1.to_owned());
        assert_eq!(book.spot_name(from, &spot), Some(name), "{typed}");
    }
    for bad in ["", "D1", "7", "0", "A0", "B3x", "'C'!1", "!3"] {
        assert_eq!(book.spot(&table, bad), None, "{bad}");
    }
    assert_eq!(book.spot(&question, "3"), None);
}

#[test]
fn rows_that_users_add_are_hidden_with_the_one_they_are_like() {
    let sheet = sheet();
    sheet.hide("A", Some("A1"), RuleWhen::Filled, &["6"], &[]);
    let step = sheet.step("A");
    let table = step.table.as_ref().unwrap();
    let mut entries = TableEntries::default();
    assert!(entries.write(table, &sheet.cell("A", "A1"), "x"));
    let last = table.rows[5].id.clone();
    entries.add_row(table, &last, true).unwrap();
    sheet
        .answer("A", Some(AnswerValue::Table(entries)), false)
        .unwrap();
    assert_eq!(sheet.hidden("A"), "A6 B6 C6 A7 B7 C7");
}

/// What an older Slide doesn't know in a rule it would leave out when it saves, so it must not be
/// able to open the checklist.
#[test]
fn an_older_slide_cannot_open_rules_for_tables() {
    let sheet = sheet();
    let (ask, table) = (sheet.step("Q"), sheet.step("A"));
    let rule = |spots, targets| StepRule {
        id: "rule".into(),
        when: RuleWhen::No,
        targets,
        tags: Vec::new(),
        cell: None,
        spots,
    };
    let text = |rule: StepRule| {
        let was = sheet.step("Q").rules;
        set_step_rules(&sheet.list, &ask.id, &was, vec![rule], &me()).unwrap();
        std::fs::read_to_string(&sheet.list).unwrap()
    };
    let plain = text(rule(Vec::new(), vec![table.id.clone()]));
    assert!(plain.contains("\"hide\""), "{plain}");
    let column = Spot {
        step: table.id.clone(),
        row: None,
        column: Some(table.table.as_ref().unwrap().columns[0].id.clone()),
    };
    let parts = text(rule(vec![column.clone()], Vec::new()));
    assert!(
        parts.contains("\"hide_parts\"") && !parts.contains("\"hide\""),
        "{parts}"
    );
    assert_eq!(sheet.step("Q").rules[0].spots, [column]);
}

/// Numbers that look picked at random and are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % limit
    }
}

/// Whatever rules there are, also in circles, an answer is found, it is always the same one, and
/// no rule hides the cell that it goes by.
#[test]
fn any_rules_come_to_an_end() {
    let sheet = sheet();
    let held = sheet.now();
    let mut dice = Dice(7);
    let mut hid = 0;
    for turn in 0..400 {
        let mut list = held.clone();
        let whole = held.clone();
        let steps: Vec<&Step> = whole.groups.iter().flat_map(|group| &group.steps).collect();
        let tables: Vec<&Step> = steps
            .iter()
            .filter(|s| s.table.is_some())
            .copied()
            .collect();
        for group in &mut list.groups {
            for step in &mut group.steps {
                step.answer.complete = dice.below(3) > 0;
                let Some(table) = &mut step.table else {
                    step.answer.value = Some(AnswerValue::Choice("no".into()));
                    continue;
                };
                let (rows, columns) = (table.rows.clone(), table.columns.clone());
                let cell = |dice: &mut Dice| {
                    let row = &rows[dice.below(rows.len())].id;
                    CellId::new(row, &columns[dice.below(columns.len())].id)
                };
                let writes = (0..6)
                    .map(|_| {
                        let to = cell(&mut dice);
                        (to, dice.below(4).to_string())
                    })
                    .collect();
                table.edit(&TableEdit::Write(writes)).unwrap();
                for id in 0..dice.below(5) {
                    let from = cell(&mut dice);
                    let spots = (0..=dice.below(2)).map(|_| {
                        let to = tables[dice.below(tables.len())];
                        let there = to.table.as_ref().unwrap();
                        let row = &there.rows[dice.below(there.rows.len())].id;
                        let column = &there.columns[dice.below(there.columns.len())].id;
                        let shape = dice.below(3);
                        Spot {
                            step: to.id.clone(),
                            row: (shape != 1).then(|| row.clone()),
                            column: (shape != 0).then(|| column.clone()),
                        }
                    });
                    let spots = spots.collect();
                    let than = dice.below(4).to_string();
                    step.rules.push(StepRule {
                        id: id.to_string(),
                        when: match dice.below(5) {
                            0 => RuleWhen::Empty,
                            1 => RuleWhen::Filled,
                            2 => RuleWhen::Less(than),
                            3 => RuleWhen::Differs(than),
                            _ => RuleWhen::Equals(than),
                        },
                        targets: if dice.below(4) == 0 {
                            vec![steps[dice.below(steps.len())].id.clone()]
                        } else {
                            Vec::new()
                        },
                        tags: Vec::new(),
                        cell: Some(from),
                        spots,
                    });
                }
            }
        }
        let placed = [Placed::untagged(&list)];
        let verdict = Verdict::of(&placed);
        assert_eq!(verdict, Verdict::of(&placed), "turn {turn}");
        for step in list.groups.iter().flat_map(|group| &group.steps) {
            let Some(table) = &step.table else { continue };
            for (row, column) in table
                .rows
                .iter()
                .flat_map(|row| table.columns.iter().map(move |column| (row, column)))
            {
                let cell = CellId::new(&row.id, &column.id);
                if !verdict.cells().hides(&step.id, &cell, None) {
                    continue;
                }
                hid += 1;
                let why = reasons_for_cell(&placed, &verdict, &step.id, &cell, None);
                assert!(!why.is_empty(), "turn {turn}: hidden without a reason");
                let own = why.iter().all(|why| {
                    why.step.is_some_and(|s| s.id == step.id)
                        && why.rule.cell.as_ref() == Some(&cell)
                });
                assert!(!own, "turn {turn}: a rule hides the cell it goes by");
            }
        }
    }
    assert!(hid > 1000, "{hid}");
}

/// Only what goes by the time is worked out anew when a minute is over, through however many
/// formulas it does.
#[test]
fn what_depends_on_the_time_is_known() {
    let sheet = sheet();
    sheet.write("B", &[("A1", "=1+2"), ("B1", "=A1*2")]);
    sheet.write("A", &[("C1", "='B'!B1"), ("C3", "=C1+1")]);
    sheet.hide("A", Some("C3"), RuleWhen::More("1".into()), &["B3"], &[]);
    let by_time = || {
        let held = sheet.now();
        let [a, b] = ["A", "B"].map(|code| step_in(&held, code).id);
        let book = Book::of_lists([&held]);
        let (verdict, rules) = Verdict::of_now(&[Placed::untagged(&held)]);
        assert_eq!(verdict, Verdict::of(&[Placed::untagged(&held)]));
        [
            rules,
            book.goes_by_time(&[a.as_str()]),
            book.goes_by_time(&[b.as_str()]),
        ]
    };
    assert_eq!(by_time(), [false; 3]);
    // Nothing takes from there, but it is in the same table.
    sheet.write("A", &[("A6", "=TODAY()")]);
    assert_eq!(by_time(), [true, true, false]);
    sheet.write("A", &[("A6", "")]);
    for formula in ["=YEAR(NOW())", "=RANDBETWEEN(1,9)", "=IF(1>2,TODAY(),3)"] {
        sheet.write("B", &[("A1", formula)]);
        assert_eq!(by_time(), [true; 3], "{formula}");
    }
    // A reference that is only put together when it is worked out.
    sheet.write("B", &[("A1", "3"), ("C6", "=TODAY()")]);
    sheet.write("A", &[("C1", "=INDIRECT(ADDRESS(1,1))+'B'!A1")]);
    assert_eq!(by_time(), [true; 3]);
}

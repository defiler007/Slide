// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A report beside a project in which people work: after anything that they do in Slide, each cell
//! has to show what a plain reckoning comes to, or what it showed last if that is gone.
//!
//! With `SLIDE_RANDOM_RUNS=500`, `cargo test --test sequences` tries many more of them.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    missing_docs,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, DateOrder, DeletedStep, Edited, Renumber, RuleWhen, Step,
    StepPatch, StepRule, TableEdit, add_step, add_table_step, create_checklist, create_folder,
    create_project, delete_project_tag, delete_steps, docs_dir, edit_table, list_checklists,
    load_checklist, load_project, move_item, rename_item, renumber_steps, replace_table,
    restore_steps, save_answers, save_project_tag, set_cell_tags, set_sign_mark, set_step_rules,
    unlock_checklist, update_step,
};
use reports_cells::{
    Cell, CellId, Gone, Kind, Live, Names, NumberStyle, ProjectRef, Report, Shown, Snapshot, Value,
    places_now, work_out,
};

const STYLE: NumberStyle = NumberStyle {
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

/// Numbers that look like chance and are the same each time.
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

/// A number, or `None` for `#REF!`.
type Sum = Option<i64>;

/// What was found in the project, as this test reckons it.
#[derive(Clone, Default)]
struct Plain {
    /// The rows of the table `Loans` that are there, with the number in each.
    rows: Vec<(String, i64)>,
    /// The first and the last row that the total in `Sums` is about.
    total: Option<(String, String)>,
    tagged: Vec<String>,
    /// The step with the table is there.
    has_table: bool,
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    loans: PathBuf,
    sums: PathBuf,
    /// Steps of `Loans`: one with a text, one that hides it, and the table.
    text: String,
    choice: String,
    table: String,
    total: (String, CellId),
    column: String,
    tag: u64,
    has_tag: bool,
    said: String,
    hides: bool,
    plain: Plain,
    /// What the total was signed with.
    signed: Option<Sum>,
    deleted: Option<(DeletedStep, Plain)>,
    report: Report,
    /// The report as it may be if it is open: that depends on what it was in time to see.
    open: Option<Vec<Report>>,
    /// The rows that were there when the report was made.
    first: Vec<String>,
    /// What each cell showed last.
    last: BTreeMap<String, String>,
    done: String,
}

fn step(path: &Path, id: &str) -> Step {
    load_checklist(path).unwrap().step(id).unwrap().clone()
}

/// The report after it showed what is in the project.
fn after(report: &Report, source: &Snapshot) -> Report {
    let mut report = report.clone();
    let shown = work_out(&report, Ok(source), &STYLE);
    for (cell, shown) in report.cells.iter_mut().zip(shown) {
        cell.last = shown.held;
        cell.label = shown.label;
    }
    report.set_tags(source.tags());
    report.set_places(&places_now(&report, source));
    report
}

fn shown(sum: Sum) -> String {
    sum.map_or_else(|| "#REF!".into(), |sum| sum.to_string())
}

impl World {
    fn new(dice: &mut Dice) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = create_project(dir.path(), "Client", &me()).unwrap().root;
        let docs = docs_dir(&root);
        let loans = create_checklist(&root, &docs, "Loans", &me()).unwrap();
        let sums = create_checklist(&root, &docs, "Sums", &me()).unwrap();
        let group = load_checklist(&loans).unwrap().groups[0].id.clone();
        let add = |code: &str, kind| {
            let list = add_step(&loans, Some(&group), &me()).unwrap();
            let id = list.groups[0].steps.last().unwrap().id.clone();
            update_step(&loans, &id, code, "Say", kind, &me()).unwrap();
            id
        };
        let text = add("LO-1", AnswerType::Text);
        let choice = add("LO-2", AnswerType::YesNo);
        let table_in = |path: &Path, code: &str, rows| {
            let made = add_table_step(path, None, 2, rows, &me()).unwrap();
            let id = made.groups.last().unwrap().steps.last().unwrap().id.clone();
            update_step(path, &id, code, "Work", AnswerType::Table, &me()).unwrap();
            id
        };
        let (table, total) = (table_in(&loans, "LOA", 5), table_in(&sums, "SUM", 1));
        let rule = StepRule {
            id: String::new(),
            when: RuleWhen::No,
            targets: vec![text.clone()],
            tags: Vec::new(),
            cell: None,
            spots: Vec::new(),
        };
        set_step_rules(&loans, &choice, &[], vec![rule], &me()).unwrap();
        let grid = step(&loans, &table).grid(None).unwrap();
        let rows: Vec<(String, i64)> = grid
            .rows
            .iter()
            .map(|row| (row.id.clone(), i64::try_from(dice.below(500)).unwrap()))
            .collect();
        let column = grid.columns[0].id.clone();
        let cell = step(&sums, &total).grid(None).unwrap().rows[0].cells[0]
            .id
            .clone();
        let tag = save_project_tag(&root, &me(), None, "Cash", "", 0).unwrap();
        let project = load_project(&root).unwrap().file;
        let mut world = Self {
            _dir: dir,
            report: Report {
                project: Some(ProjectRef {
                    id: project.id,
                    name: project.name,
                    path: root.clone(),
                }),
                cells: Vec::new(),
                ..Report::default()
            },
            root,
            loans,
            sums,
            text,
            choice,
            table,
            total: (total, cell),
            column,
            tag: tag.tags.last().unwrap().id,
            has_tag: true,
            said: String::new(),
            hides: false,
            first: rows.iter().map(|(row, _)| row.clone()).collect(),
            plain: Plain {
                total: Some((rows[0].0.clone(), rows[4].0.clone())),
                rows,
                tagged: Vec::new(),
                has_table: true,
            },
            signed: None,
            deleted: None,
            open: None,
            last: BTreeMap::new(),
            done: String::new(),
        };
        for (row, number) in world.plain.rows.clone() {
            world.write_number(&row, number);
        }
        world.write_total();
        world.make_report();
        world
    }

    /// Cells for the first rows, the total, the text and the choice, and formulas over them.
    fn make_report(&mut self) {
        let list = |path: &Path| load_checklist(path).unwrap().id;
        let (loans, sums) = (list(&self.loans), list(&self.sums));
        let mut links: Vec<(String, String, String, Option<CellId>)> = Vec::new();
        for (ix, row) in self.first.iter().enumerate() {
            let cell = CellId::new(row, &self.column);
            let id = format!("row{ix}");
            links.push((id, loans.clone(), self.table.clone(), Some(cell)));
        }
        let (step, cell) = self.total.clone();
        links.push(("total".into(), sums, step, Some(cell)));
        links.push(("text".into(), loans.clone(), self.text.clone(), None));
        links.push(("choice".into(), loans, self.choice.clone(), None));
        for (id, list, step, cell) in links {
            let kind = Kind::Link { list, step, cell };
            self.report.cells.push(Cell::new(id, String::new(), kind));
        }
        let source = Snapshot::read(&self.root).unwrap();
        self.report.tags = source.tags().to_vec();
        for (id, typed) in [
            ("first two", "=R1+R2"),
            ("all rows", "=SUM(R1:R5)"),
            ("twice", "=R6*2"),
            ("tagged", "=SUMTAG(\"Cash\")"),
            ("text and one", "=R7+1"),
            ("direct two", "=LOA!A1+LOA!A2"),
            ("direct all", "=SUM(LOA!A1:A5)"),
            ("direct mixed", "=LOA!A1+SUMTAG(\"Cash\")-R2"),
        ] {
            let kind = Kind::Formula {
                formula: String::new(),
            };
            let cell = Cell::new(id.into(), String::new(), kind);
            self.report.cells.push(cell);
            let formula = Names::new(&self.report, Some(&source), &STYLE)
                .read(typed)
                .unwrap();
            self.report.cells.last_mut().unwrap().kind = Kind::Formula { formula };
        }
    }

    fn edit(&mut self, edit: TableEdit) -> Edited {
        let edited = edit_table(&self.loans, &self.table, &[edit], &me()).unwrap();
        self.may_be_seen();
        edited
    }

    /// An open report may show what is in the project now, or be too late for it.
    fn may_be_seen(&mut self) {
        let Some(open) = &mut self.open else { return };
        let source = Snapshot::read(&self.root).unwrap();
        for report in open.clone() {
            let seen = after(&report, &source);
            if !open.contains(&seen) {
                open.push(seen);
            }
        }
    }

    fn write_number(&mut self, row: &str, number: i64) {
        let cell = CellId::new(row, &self.column);
        self.edit(TableEdit::Write(vec![(cell, number.to_string())]));
        let mut rows = self.plain.rows.iter_mut();
        rows.find(|(held, _)| held == row).unwrap().1 = number;
    }

    fn write_total(&mut self) {
        let lists: Vec<_> = list_checklists(&self.root)
            .into_iter()
            .map(|(_, list)| list)
            .collect();
        let (step, cell) = &self.total;
        let typed = format!("=SUM(LOA!A1:A{})", self.plain.rows.len());
        let book = Book::of_lists(&lists);
        let text = book
            .read(step, cell, &typed, &NumberStyle::default())
            .unwrap();
        let write = TableEdit::Write(vec![(cell.clone(), text)]);
        edit_table(&self.sums, step, &[write], &me()).unwrap();
        let (first, last) = (self.plain.rows.first(), self.plain.rows.last());
        self.plain.total = Some((first.unwrap().0.clone(), last.unwrap().0.clone()));
    }

    fn answer(&self, id: &str, value: AnswerValue, complete: bool) {
        let mut held = step(&self.loans, id).answer;
        if held.complete {
            let open = StepPatch {
                step_id: id.to_owned(),
                expected_revision: held.revision,
                comment: String::new(),
                complete: false,
                value: held.value,
            };
            save_answers(&self.loans, &[open], &me()).unwrap();
            held = step(&self.loans, id).answer;
        }
        let patch = StepPatch {
            step_id: id.to_owned(),
            expected_revision: held.revision,
            comment: String::new(),
            complete,
            value: Some(value),
        };
        save_answers(&self.loans, &[patch], &me()).unwrap();
    }

    fn total(&self) -> Sum {
        if let Some(signed) = self.signed {
            return signed;
        }
        self.sum_now()
    }

    /// What the rows add up to from the first to the last that the total is about.
    fn sum_now(&self) -> Sum {
        let (first, last) = self.plain.total.as_ref()?;
        let rows = self.plain.rows.iter().filter(|_| self.plain.has_table);
        let mut rows = rows.skip_while(|(row, _)| row != first).peekable();
        rows.peek()?;
        let mut sum = 0;
        for (row, number) in rows {
            sum += number;
            if row == last {
                break;
            }
        }
        Some(sum)
    }

    /// What the cells of the report have to show, and which of them only have their last value.
    fn wanted(&self) -> (BTreeMap<String, String>, Vec<String>) {
        let mut out = BTreeMap::new();
        let mut old = Vec::new();
        for (ix, row) in self.first.iter().enumerate() {
            let id = format!("row{ix}");
            let mut rows = self.plain.rows.iter().filter(|_| self.plain.has_table);
            let text = if let Some((_, number)) = rows.find(|(held, _)| held == row) {
                number.to_string()
            } else {
                old.push(id.clone());
                self.last[&id].clone()
            };
            out.insert(id, text);
        }
        let number = |id: &str| out[id].parse::<i64>().unwrap();
        let two = number("row0") + number("row1");
        let all = (0..5).map(|ix| number(&format!("row{ix}"))).sum::<i64>();
        let tagged = self.has_tag.then(|| {
            let rows = self.plain.rows.iter().filter(|_| self.plain.has_table);
            let rows = rows.filter(|(row, _)| self.plain.tagged.contains(row));
            rows.map(|(_, number)| number).sum()
        });
        let said = if self.hides { "" } else { &self.said };
        let mixed = tagged.map(|sum: i64| number("row0") + sum - number("row1"));
        out.insert("direct two".into(), two.to_string());
        // A cell of the report keeps what it had last, where one in Slide has no result.
        let direct = self.sum_now();
        if direct.is_none() {
            old.push("direct all".into());
        }
        let direct = direct.map_or_else(|| self.last["direct all"].clone(), |sum| sum.to_string());
        out.insert("direct all".into(), direct);
        out.insert("direct mixed".into(), shown(mixed));
        for (id, rows) in [
            ("direct two", &["row0", "row1"][..]),
            ("direct mixed", &["row0", "row1"]),
        ] {
            if rows.iter().any(|row| old.iter().any(|held| held == row)) {
                old.push(id.into());
            }
        }
        out.insert("first two".into(), two.to_string());
        out.insert("all rows".into(), all.to_string());
        out.insert("tagged".into(), shown(tagged));
        out.insert("total".into(), shown(self.total()));
        out.insert("twice".into(), shown(self.total().map(|sum| sum * 2)));
        out.insert("text".into(), said.to_owned());
        let one = said.parse::<i64>().unwrap_or_default() + 1;
        out.insert("text and one".into(), one.to_string());
        let choice = match (&self.hides, self.said.is_empty()) {
            (true, _) => "No",
            _ => self.last.get("choice").map_or("", String::as_str),
        };
        out.insert("choice".into(), choice.to_owned());
        (out, old)
    }

    /// Opens the report, compares it, and saves it with what it shows, as the program does.
    fn compare(&mut self) {
        let source = Snapshot::read(&self.root).unwrap();
        let shown = work_out(&self.report, Ok(&source), &STYLE);
        self.compare_with(&shown);
        self.report = after(&self.report, &source);
        let text = serde_json::to_string(&self.report).unwrap();
        let read: Report = serde_json::from_str(&text).unwrap();
        assert_eq!(read, self.report, "after:\n{}", self.done);
        // Without its project it shows the same.
        let alone = work_out(&read, Err(Gone::Project), &STYLE);
        let texts = |shown: &[Shown]| -> Vec<String> {
            shown.iter().map(|cell| cell.text.clone()).collect()
        };
        assert_eq!(texts(&alone), texts(&shown), "after:\n{}", self.done);
        self.last = shown.into_iter().map(|cell| (cell.id, cell.text)).collect();
    }

    fn compare_with(&self, shown: &[Shown]) {
        let (mut want, old) = self.wanted();
        let is: BTreeMap<String, String> = shown
            .iter()
            .map(|cell| (cell.id.clone(), cell.text.clone()))
            .collect();
        // Only that it follows is of interest there.
        want.insert("choice".into(), is["choice"].clone());
        assert_eq!(is, want, "after:\n{}", self.done);
        let own = |cell: &&Shown| cell.id.starts_with("row") || cell.id.starts_with("direct");
        for cell in shown.iter().filter(own) {
            let is_old = old.contains(&cell.id);
            assert_eq!(cell.gone.is_some(), is_old, "after:\n{}", self.done);
        }
        let text = shown.iter().find(|cell| cell.id == "text").unwrap();
        assert_eq!(text.hidden, self.hides, "after:\n{}", self.done);
    }

    fn change(&mut self, dice: &mut Dice, turn: usize) {
        let has_table = self.plain.has_table;
        let rows: Vec<String> = self.plain.rows.iter().map(|(row, _)| row.clone()).collect();
        let row = rows[dice.below(rows.len())].clone();
        match dice.below(16) {
            0..=3 if has_table => {
                let number = i64::try_from(dice.below(900)).unwrap();
                let _ = writeln!(self.done, "a row gets {number}");
                self.write_number(&row, number);
            }
            4 | 5 if has_table && rows.len() > 1 => {
                let _ = writeln!(self.done, "one of {} rows goes", rows.len());
                let was = self.plain.clone();
                let edited = self.edit(TableEdit::DeleteRows(vec![row.clone()]));
                self.delete_row(&row);
                if dice.below(3) == 0 {
                    self.compare();
                    let _ = writeln!(self.done, "and comes back");
                    let now = edited
                        .list
                        .step(&self.table)
                        .unwrap()
                        .table
                        .clone()
                        .unwrap();
                    let both = [&now, &edited.was];
                    replace_table(&self.loans, &self.table, both, &edited.moved, &me()).unwrap();
                    self.plain = was;
                }
            }
            6 if has_table => {
                let _ = writeln!(self.done, "a new row");
                let after = dice.below(2) == 0;
                let beside = row.clone();
                self.edit(TableEdit::InsertRow { beside, after });
                let table = step(&self.loans, &self.table).table.unwrap();
                let at = rows.iter().position(|held| *held == row).unwrap() + usize::from(after);
                self.plain.rows.insert(at, (table.rows[at].id.clone(), 0));
                self.write_number(&table.rows[at].id, 7);
            }
            7 => {
                let said = ["", "12", "340"][dice.below(3)];
                let _ = writeln!(self.done, "the text is {said:?}");
                self.answer(&self.text, AnswerValue::Text(said.into()), false);
                self.said = said.into();
            }
            8 => {
                self.hides = !self.hides;
                let _ = writeln!(self.done, "a rule hides the text: {}", self.hides);
                let choice = if self.hides { "no" } else { "yes" };
                self.answer(&self.choice, AnswerValue::Choice(choice.into()), true);
            }
            9 => {
                if self.signed.take().is_some() {
                    let _ = writeln!(self.done, "Sums is unlocked");
                    unlock_checklist(&self.sums, "", &me()).unwrap();
                } else {
                    let _ = writeln!(self.done, "Sums is signed");
                    for on in [false, true] {
                        set_sign_mark(&self.root, &self.sums, &me(), "preparer", on).unwrap();
                    }
                    self.signed = Some(self.total());
                }
            }
            10 | 11 if has_table && self.has_tag => {
                let has = self.plain.tagged.contains(&row);
                let _ = writeln!(self.done, "a row has the tag: {}", !has);
                let tags = if has { vec![] } else { vec![self.tag] };
                let cell = CellId::new(&row, &self.column);
                set_cell_tags(&self.loans, &self.table, &[cell], &tags, None, &me()).unwrap();
                self.plain.tagged.retain(|held| *held != row);
                if !has {
                    self.plain.tagged.push(row);
                }
            }
            12 if dice.below(4) == 0 && self.has_tag => {
                let _ = writeln!(self.done, "the tag goes");
                delete_project_tag(&self.root, self.tag, &me()).unwrap();
                self.has_tag = false;
            }
            13 => {
                let _ = writeln!(self.done, "Loans gets another name, place and codes");
                let docs = docs_dir(&self.root);
                let folder = create_folder(&self.root, &docs, &format!("In {turn}"), &me());
                let name = format!("Loans {turn}");
                self.loans = rename_item(&self.root, &self.loans, &name, &me()).unwrap();
                self.loans = move_item(&self.root, &self.loans, &folder.unwrap(), &me()).unwrap();
                renumber_steps(&self.loans, "NEW", Renumber::All, &me()).unwrap();
            }
            14 => self.delete_or_restore_step(),
            _ => {}
        }
    }

    fn delete_row(&mut self, row: &str) {
        let rows: Vec<String> = self.plain.rows.iter().map(|(row, _)| row.clone()).collect();
        let at = |id: &str| rows.iter().position(|held| held == id).unwrap();
        self.plain.total = self.plain.total.take().and_then(|(first, last)| {
            let left: Vec<&String> = rows[at(&first)..=at(&last)]
                .iter()
                .filter(|held| *held != row)
                .collect();
            Some(((*left.first()?).clone(), (*left.last()?).clone()))
        });
        self.plain.rows.retain(|(held, _)| held != row);
        self.plain.tagged.retain(|held| held != row);
    }

    fn delete_or_restore_step(&mut self) {
        if let Some((deleted, was)) = self.deleted.take() {
            let _ = writeln!(self.done, "the step with the table comes back");
            restore_steps(&self.loans, &[deleted], &me()).unwrap();
            self.plain = was;
            return;
        }
        let _ = writeln!(self.done, "the step with the table goes");
        let list = load_checklist(&self.loans).unwrap();
        let mut groups = list.groups.iter();
        let (group, index) = groups
            .find_map(|group| {
                let mut steps = group.steps.iter();
                Some((group, steps.position(|step| step.id == self.table)?))
            })
            .unwrap();
        let deleted = DeletedStep {
            group_id: group.id.clone(),
            index,
            step: group.steps[index].clone(),
        };
        self.deleted = Some((deleted, self.plain.clone()));
        let table = std::slice::from_ref(&self.table);
        delete_steps(&self.loans, table, &me()).unwrap();
        self.plain.has_table = false;
    }
}

#[test]
fn a_report_shows_what_people_do_in_its_project_in_any_order() {
    let more = std::env::var("SLIDE_RANDOM_RUNS").unwrap_or_default();
    let (from, to) = more.split_once('-').unwrap_or(("1", &more));
    for seed in from.parse().unwrap_or(1)..=to.parse().unwrap_or(3) {
        let mut dice = Dice(seed);
        let mut world = World::new(&mut dice);
        let _ = writeln!(world.done, "seed {seed}");
        world.compare();
        for turn in 0..40 {
            world.change(&mut dice, turn);
            // Sometimes the report is closed for a while.
            if dice.below(3) > 0 {
                let _ = writeln!(world.done, "the report is opened");
                world.compare();
            }
        }
    }
}

/// The same for a report that stays open: it follows by itself.
#[test]
fn an_open_report_follows_what_people_do_in_its_project() {
    let mut dice = Dice(5);
    let mut world = World::new(&mut dice);
    world.compare();
    let (tell, heard) = channel();
    let mut live = Live::start(STYLE, move |update| {
        let _ = tell.send(update);
    })
    .unwrap();
    live.follow(world.report.clone(), Vec::new());
    for turn in 0..12 {
        world.open = Some(vec![world.report.clone()]);
        for _ in 0..3 {
            world.change(&mut dice, turn);
            world.may_be_seen();
            // Sometimes the report has the time to show what comes in between. If that goes then,
            // it is what was there last.
            if turn % 3 == 1 {
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        let source = Snapshot::read(&world.root).unwrap();
        let mut want: Vec<Vec<Shown>> = Vec::new();
        for report in world.open.take().unwrap() {
            let shown = work_out(&report, Ok(&source), &STYLE);
            if !want.contains(&shown) {
                want.push(shown);
            }
        }
        let until = Instant::now() + Duration::from_secs(20);
        // What it shows already may be right.
        let mut last = Vec::new();
        while !want.contains(&last) {
            let left = until.saturating_duration_since(Instant::now());
            let Ok(update) = heard.recv_timeout(left) else {
                panic!("{last:#?} is none of {want:#?}, after:\n{}", world.done);
            };
            last = update.cells;
        }
        // The program saves what it shows, and goes on with that.
        world.compare();
        live.follow(world.report.clone(), Vec::new());
    }
}

/// Whoever goes on with a cell that has no result has the same reason for having none.
#[test]
fn a_formula_over_a_cell_without_a_result_says_the_same() {
    for sign in [
        "#REF!", "#DIV/0!", "#VALUE!", "#NUM!", "#N/A", "#NAME?", "#CIRC!",
    ] {
        let kind = Kind::Link {
            list: "none".into(),
            step: "none".into(),
            cell: None,
        };
        let mut cell = Cell::new("a".into(), String::new(), kind);
        cell.last.value = Value::Fault(sign.into());
        let mut report = Report {
            cells: vec![cell],
            ..Report::default()
        };
        for (id, typed) in [("b", "=R1*2"), ("c", "=SUM(R1:R1)"), ("d", "=R1")] {
            let formula = Names::new(&report, None, &STYLE).read(typed).unwrap();
            let kind = Kind::Formula { formula };
            report.cells.push(Cell::new(id.into(), String::new(), kind));
        }
        let shown = work_out(&report, Err(Gone::Project), &STYLE);
        let texts: Vec<&str> = shown.iter().map(|cell| cell.text.as_str()).collect();
        assert_eq!(texts, [sign; 4]);
    }
}

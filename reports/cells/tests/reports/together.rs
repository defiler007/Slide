// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The tables that a report takes from are worked out together, as that is much faster. Each has to
//! come to what it comes to alone, to the last digit.

use arke_project::{list_checklists, set_sign_mark};
use reports_cells::work_out_one;

use super::*;

const TABLES: usize = 6;
const ROWS: usize = 5;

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

    /// The name of a cell in any table, as one of `own` calls it.
    fn cell(&mut self, own: usize) -> String {
        let (table, column) = (self.below(TABLES), ["A", "B"][self.below(2)]);
        let name = format!("{column}{}", self.below(ROWS) + 1);
        if table == own {
            name
        } else {
            format!("T{table}!{name}")
        }
    }

    /// What is typed in a cell: numbers, texts, and formulas that go all over the project, also in
    /// circles and to nowhere.
    fn typed(&mut self, own: usize) -> String {
        let (a, b) = (self.cell(own), self.cell(own));
        let number = self.below(9000);
        match self.below(16) {
            0..=4 => format!("{number}.{}", self.below(100)),
            5 => "Agreed".into(),
            6 => format!("={a}/3+0.1"),
            7 => format!("={a}*{b}"),
            8 => format!("=IFERROR({a}/{b},{number})"),
            9 => format!("=IF({a}>100,{b},{number})"),
            10 => format!("={a}/0"),
            11 => "=SUMTAG(\"Cash\")/7".into(),
            12 => format!("=COUNTTAG(\"Cash\")+{a}"),
            13 => format!(
                "=SUM(T{}!A1:B{ROWS})",
                (own + 1 + number % (TABLES - 1)) % TABLES
            ),
            _ => format!("={number}/7"),
        }
    }
}

/// A project whose tables take from each other, some of them signed, hidden or gone, and a report
/// that takes from all of them.
struct Many {
    _dir: tempfile::TempDir,
    root: PathBuf,
    report: Report,
}

impl Many {
    fn new(seed: u64, more: Option<&str>) -> Self {
        let mut dice = Dice(seed);
        let dir = tempfile::tempdir().unwrap();
        let root = create_project(dir.path(), "Client", &me()).unwrap().root;
        let docs = docs_dir(&root);
        let paths = ["Planning", "Loans", "Sums"]
            .map(|name| create_checklist(&root, &docs, name, &me()).unwrap());
        let mut tables = Vec::new();
        for ix in 0..TABLES {
            let path = &paths[ix % paths.len()];
            let made = add_table_step(path, None, 2, ROWS, &me()).unwrap();
            let step = made.groups.last().unwrap().steps.last().unwrap().clone();
            let kind = AnswerType::Table;
            update_step(path, &step.id, &format!("T{ix}"), "Work", kind, &me()).unwrap();
            tables.push((path.clone(), made.id, step));
        }
        let tag = save_project_tag(&root, &me(), None, "Cash", "", 0).unwrap();
        let tag = tag.tags.last().unwrap().id;
        let style = NumberStyle::default();
        let lists = list_checklists(&root).into_iter().map(|(_, list)| list);
        let lists: Vec<Checklist> = lists.collect();
        let book = Book::of_lists(&lists).with_tag_names([(tag, "Cash")]);
        let mut cells = Vec::new();
        for (ix, (path, list, step)) in tables.iter().enumerate() {
            let grid = step.grid(None).unwrap();
            let ids = grid.rows.iter().flat_map(|row| &row.cells);
            let ids: Vec<CellId> = ids.map(|cell| cell.id.clone()).collect();
            let mut writes = Vec::new();
            for id in &ids {
                let mut typed = dice.typed(ix);
                if let Some(more) = more.filter(|_| dice.below(4) == 0) {
                    more.clone_into(&mut typed);
                }
                if typed.starts_with('=') {
                    typed = book.read(&step.id, id, &typed, &style).unwrap();
                }
                writes.push((id.clone(), typed));
                let kind = Kind::Link {
                    list: list.clone(),
                    step: step.id.clone(),
                    cell: Some(id.clone()),
                };
                cells.push(cell_of(&format!("a{}", cells.len()), kind));
            }
            edit_table(path, &step.id, &[TableEdit::Write(writes)], &me()).unwrap();
            let tagged = [ids[dice.below(ids.len())].clone()];
            set_cell_tags(path, &step.id, &tagged, &[tag], None, &me()).unwrap();
            let first = link_to(&step.id, Some(&ids[0]));
            let last = &ids[ids.len() - 1];
            for formula in [
                format!("=⟦{first}⟧/3+⟦a{}.value⟧", cells.len() - 1),
                format!("=SUM(⟦{first}:{}.{}⟧)", last.row, last.column),
                format!("=SUM(⟦a0.value:a{}.value⟧)", cells.len() - 1),
                format!("=SUMTAG(⟦#{tag}⟧)*⟦{first}⟧"),
            ] {
                cells.push(cell_of(
                    &format!("a{}", cells.len()),
                    Kind::Formula { formula },
                ));
            }
        }
        let project = load_project(&root).unwrap().file;
        let mut report = Report {
            project: Some(ProjectRef {
                id: project.id,
                name: project.name,
                path: root.clone(),
            }),
            cells,
            ..Report::default()
        };
        // It showed all of this once, and has that of what goes now.
        let source = Snapshot::read(&root).unwrap();
        report.tags = source.tags().to_vec();
        for (cell, shown) in report
            .cells
            .clone()
            .iter()
            .zip(work_out(&report, Ok(&source), &GREEK))
        {
            let held = report.cells.iter_mut().find(|held| held.id == cell.id);
            let held = held.unwrap();
            (held.last, held.label) = (shown.held, shown.label);
        }
        report.places = places_now(&report, &source);
        set_sign_mark(&root, &paths[2], &me(), "preparer", true).unwrap();
        change(&tables);
        Self {
            _dir: dir,
            root,
            report,
        }
    }

    fn read(&self) -> Snapshot {
        Snapshot::read(&self.root).unwrap()
    }
}

/// Writes another number, takes a row and a table away, and has a rule hide a table.
fn change(tables: &[(PathBuf, String, Step)]) {
    let (path, _, step) = &tables[0];
    let grid = step.grid(None).unwrap();
    let write = vec![(grid.rows[1].cells[1].id.clone(), "0.3".to_owned())];
    let row = grid.rows[3].id.clone();
    let edits = [TableEdit::Write(write), TableEdit::DeleteRows(vec![row])];
    edit_table(path, &step.id, &edits, &me()).unwrap();
    let (path, _, step) = &tables[3];
    delete_steps(path, std::slice::from_ref(&step.id), &me()).unwrap();

    let (path, _, hidden) = &tables[4];
    let list = load_checklist(path).unwrap();
    let group = list.groups[0].id.clone();
    let made = add_step(path, Some(&group), &me()).unwrap();
    let choice = made.groups[0].steps.last().unwrap().id.clone();
    update_step(path, &choice, "Q", "Say", AnswerType::YesNo, &me()).unwrap();
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::No,
        targets: vec![hidden.id.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    let ruled = set_step_rules(path, &choice, &[], vec![rule], &me()).unwrap();
    let no = StepPatch {
        expected_revision: ruled.step(&choice).unwrap().answer.revision,
        step_id: choice,
        comment: String::new(),
        complete: true,
        value: Some(AnswerValue::Choice("no".into())),
    };
    let done = save_answers(path, &[no], &me()).unwrap();
    assert!(matches!(done, SaveOutcome::Saved(..)), "{done:?}");
}

/// With all digits of its numbers.
fn exact(value: &impl std::fmt::Debug) -> String {
    format!("{value:?}")
}

#[test]
fn tables_come_to_the_same_together_as_alone() {
    let mut seen = String::new();
    for seed in 1..=4 {
        // The number of the tables that are worked out together is a result too.
        let more = (seed == 4).then_some("=SHEETS()+SHEET()");
        let many = Many::new(seed, more);
        let source = many.read();
        let shown = work_out(&many.report, Ok(&source), &GREEK);
        // Each of these was asked for one table only.
        let mut each: BTreeMap<String, Snapshot> = BTreeMap::new();
        for (cell, shown) in many.report.cells.iter().zip(&shown) {
            let at = format!("{seed}: {} {:?}", cell.id, cell.kind);
            seen += &exact(shown);
            if let Kind::Link { step, .. } = &cell.kind {
                let alone = each.entry(step.clone()).or_insert_with(|| many.read());
                let read = alone.value(&cell.kind).unwrap();
                let (held, hidden, gone) = match read {
                    Ok(read) => (read.held, read.hidden, None),
                    Err(why) => (cell.last.clone(), false, Some(why)),
                };
                assert_eq!(exact(&shown.held), exact(&held), "{at}");
                assert_eq!((shown.hidden, shown.gone), (hidden, gone), "{at}");
                let label = alone.label(&cell.kind);
                assert_eq!(
                    shown.label,
                    label.unwrap_or_else(|| cell.label.clone()),
                    "{at}"
                );
            }
            let one = work_out_one(&many.report, Ok(&source), &GREEK, &cell.id);
            assert_eq!(exact(&one), exact(&Some(shown)), "{at}");
        }
        let together = places_now(&many.report, &source);
        assert!(together.len() > TABLES);
        for place in together {
            let formula = format!("=⟦{}⟧", place.link);
            let one = Report {
                cells: vec![cell_of("one", Kind::Formula { formula })],
                places: many.report.places.clone(),
                ..Report::default()
            };
            assert_eq!(exact(&places_now(&one, &many.read())), exact(&[place]));
        }
    }
    // All of this was among them.
    for sign in ["#CIRC!", "#DIV/0!", "#REF!", "Step", "Cell", "hidden: true"] {
        assert!(seen.contains(sign), "{sign}");
    }
}

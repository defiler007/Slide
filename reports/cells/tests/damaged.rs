// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A report whose project has a damaged file: what it showed last stays, it says why, and it goes on
//! once the file is back. Nothing is written to the project.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    missing_docs,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use arke_project::{
    Actor, AnswerType, Book, Checklist, DATA_DIR, Step, TableEdit, add_table_step,
    create_checklist, create_project, docs_dir, edit_table, load_checklist, load_project,
    save_project_tag, set_cell_tags, set_sign_mark,
};
use reports_cells::{
    Cell, CellId, Gone, Kind, Live, Names, NumberStyle, ProjectRef, Report, Shown, Snapshot,
    Update, work_out,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

fn step(path: &Path) -> Step {
    let list = load_checklist(path).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    let table = steps.find(|step| step.answer_type == AnswerType::Table);
    table.unwrap().clone()
}

/// The cell in this row of the first column.
fn at(path: &Path, row: usize) -> CellId {
    let grid = step(path).grid(None).unwrap();
    grid.rows[row].cells[0].id.clone()
}

/// `Loans` has 100 and 20, and `Sums`, which is signed, adds them up. The second has a tag.
struct Client {
    _dir: tempfile::TempDir,
    root: PathBuf,
    loans: PathBuf,
    sums: PathBuf,
}

impl Client {
    fn new(signed: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = create_project(dir.path(), "Client", &me()).unwrap().root;
        let list = |title: &str| {
            let path = create_checklist(&root, &docs_dir(&root), title, &me()).unwrap();
            add_table_step(&path, None, 1, 2, &me()).unwrap();
            path
        };
        let (loans, sums) = (list("Loans"), list("Sums"));
        let write = |path: &Path, row, text: String| {
            let edit = TableEdit::Write(vec![(at(path, row), text)]);
            edit_table(path, &step(path).id, &[edit], &me()).unwrap();
        };
        write(&loans, 0, "100".into());
        write(&loans, 1, "20".into());
        let lists: Vec<Checklist> = [&loans, &sums]
            .map(|path| load_checklist(path).unwrap())
            .into();
        let typed = format!("=SUM('{}'!A1:A2)", step(&loans).code);
        let book = Book::of_lists(&lists);
        let formula = book.read(
            &step(&sums).id,
            &at(&sums, 0),
            &typed,
            &NumberStyle::default(),
        );
        write(&sums, 0, formula.unwrap());
        let state = save_project_tag(&root, &me(), None, "Cash", "", 0).unwrap();
        let tag = state.tags.last().unwrap().id;
        let cells = [at(&loans, 1)];
        set_cell_tags(&loans, &step(&loans).id, &cells, &[tag], None, &me()).unwrap();
        if signed {
            set_sign_mark(&root, &sums, &me(), "preparer", true).unwrap();
        }
        Self {
            _dir: dir,
            root,
            loans,
            sums,
        }
    }

    fn data(&self, name: &str) -> PathBuf {
        self.root.join(DATA_DIR).join(name)
    }

    /// The first loan, their sum, and what has the tag, which are 100, 120 and 20.
    fn report(&self) -> Report {
        let link = |id: &str, path: &Path| {
            let kind = Kind::Link {
                list: load_checklist(path).unwrap().id,
                step: step(path).id,
                cell: Some(at(path, 0)),
            };
            Cell::new(id.into(), String::new(), kind)
        };
        let project = load_project(&self.root).unwrap();
        let mut report = Report {
            project: Some(ProjectRef {
                id: project.file.id,
                name: project.file.name,
                path: self.root.clone(),
            }),
            cells: vec![link("loan", &self.loans), link("sum", &self.sums)],
            tags: Snapshot::read(&self.root).unwrap().tags().to_vec(),
            ..Report::default()
        };
        let empty = Kind::Formula {
            formula: String::new(),
        };
        let cash = Cell::new("cash".into(), String::new(), empty);
        report.cells.push(cash);
        let style = NumberStyle::default();
        let formula = Names::new(&report, None, &style)
            .read("=SUMTAG(\"Cash\")")
            .unwrap();
        report.cells[2].kind = Kind::Formula { formula };
        report
    }
}

fn texts(shown: &[Shown]) -> Vec<&str> {
    shown.iter().map(|cell| cell.text.as_str()).collect()
}

fn why(shown: &[Shown]) -> Vec<Option<Gone>> {
    shown.iter().map(|cell| cell.gone).collect()
}

/// Waits for an update that is as `wanted`.
fn next(heard: &Receiver<Update>, wanted: impl Fn(&Update) -> bool) -> Update {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let update = heard.recv_timeout(left).unwrap();
        if wanted(&update) {
            return update;
        }
    }
}

/// What may be left of a file after a power cut, a full disk or an editor.
fn damages(whole: &[u8]) -> Vec<Vec<u8>> {
    let wide = String::from_utf8_lossy(whole).into_owned();
    let wide = wide.encode_utf16().flat_map(u16::to_le_bytes);
    let mut flipped = whole.to_vec();
    let middle = flipped.len() / 2;
    for byte in flipped.iter_mut().skip(middle).step_by(3).take(9) {
        *byte ^= 0x91;
    }
    vec![
        Vec::new(),
        whole[..whole.len() / 2].to_vec(),
        whole[..whole.trim_ascii_end().len() - 1].to_vec(),
        vec![0; whole.len()],
        flipped,
        [0xFF, 0xFE].into_iter().chain(wide).collect(),
        [b"\xEF\xBB\xBF", whole].concat(),
    ]
}

/// Follows a report while `path` is damaged in each way, and tells what it shows then.
fn follow(client: &Client, path: &Path, shows: impl Fn(&Update) -> bool) {
    let (tell, heard) = channel();
    let live = Live::start(NumberStyle::default(), move |update| {
        let _ = tell.send(update);
    });
    let mut live = live.unwrap();
    live.follow(client.report(), Vec::new());
    let is_well = |update: &Update| {
        texts(&update.cells) == ["100", "120", "20"] && why(&update.cells) == [None; 3]
    };
    next(&heard, is_well);
    let whole = fs::read(path).unwrap();
    for damage in damages(&whole) {
        fs::write(path, &damage).unwrap();
        let update = next(&heard, &shows);
        assert_eq!(texts(&update.cells), ["100", "120", "20"]);
        assert_eq!(fs::read(path).unwrap(), damage, "a report writes nothing");
        fs::write(path, &whole).unwrap();
        next(&heard, is_well);
    }
}

const UNREADABLE: Option<Gone> = Some(Gone::Unreadable);

#[test]
fn a_damaged_project_leaves_the_last_values_and_says_why() {
    let client = Client::new(true);
    follow(&client, &client.data("project.json"), |update| {
        update.cells.iter().all(|cell| cell.gone.is_some())
    });
}

#[test]
fn damaged_results_of_signed_checklists_leave_the_last_values() {
    let client = Client::new(true);
    follow(&client, &client.data("frozen.json"), |update| {
        why(&update.cells) == [UNREADABLE; 3]
    });
}

/// Also what is only worked out with it: the sum in another checklist, and what goes by a tag.
#[test]
fn a_damaged_checklist_leaves_the_last_values_of_all_that_works_with_it() {
    let client = Client::new(false);
    follow(&client, &client.loans, |update| {
        why(&update.cells) == [UNREADABLE; 3] && update.damaged == ["Loans"]
    });
}

#[test]
fn a_signed_sum_does_not_need_the_damaged_checklist() {
    let client = Client::new(true);
    follow(&client, &client.loans, |update| {
        why(&update.cells) == [UNREADABLE, None, UNREADABLE]
    });
}

/// Which of them are signed is not known then, so that what was kept for any counts.
#[test]
fn damaged_sign_offs_change_no_value() {
    let client = Client::new(true);
    let report = client.report();
    let path = client.data("signoff.json");
    let whole = fs::read(&path).unwrap();
    for damage in damages(&whole) {
        fs::write(&path, &damage).unwrap();
        let source = Snapshot::read(&client.root).unwrap();
        let shown = work_out(&report, Ok(&source), &NumberStyle::default());
        assert_eq!(texts(&shown), ["100", "120", "20"]);
        assert_eq!(fs::read(&path).unwrap(), damage);
    }
}

/// A file of another program that only has the same ending is no damaged checklist.
#[test]
fn a_file_of_another_program_makes_nothing_old() {
    let client = Client::new(false);
    let report = client.report();
    let path = docs_dir(&client.root).join("Sources.list");
    fs::write(path, "deb http://example.org stable main\n").unwrap();
    fs::remove_file(&client.loans).unwrap();
    let source = Snapshot::read(&client.root).unwrap();
    let shown = work_out(&report, Ok(&source), &NumberStyle::default());
    assert_eq!(why(&shown), [Some(Gone::List), None, None]);
    assert_eq!(texts(&shown)[1..], ["#REF!", "0"]);
}

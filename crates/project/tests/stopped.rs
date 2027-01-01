// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Several programs work in one project at the same time, each a process of its own, and some are
//! ended in the middle of it. What was said to be saved is there, no file is half written, and the
//! next one can go on.
//!
//! With `SLIDE_STOPS=200`, `cargo test -p arke-project --test stopped` ends that many of them.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::unwrap_in_result,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use arke_project::{
    Actor, AnswerType, AnswerValue, CellId, Checklist, DATA_DIR, Error, ItemIntegrity, LOCKS_DIR,
    Role, Step, StepPatch, TableEdit, add_file, add_step, add_table_step, approve_member,
    create_checklist, create_file, create_project, docs_dir, edit_table, list_checklists,
    list_is_locked, list_tree, load_checklist, load_history, load_project, move_item, rename_item,
    request_role, save_answers, save_project_tag, save_setup, scan_integrity, set_sign_mark,
    update_step,
};

/// What tells a process that it is to work in a project: where, who it is, and where it writes down
/// what it has done.
const WORK: &str = "SLIDE_TEST_WORKER";
/// How many people there are.
const PEOPLE: usize = 4;

fn person(nr: usize) -> Actor {
    Actor {
        account: format!("OFFICE\\user{nr}"),
        name: format!("User {nr}"),
        initials: format!("U{nr}"),
    }
}

/// Numbers that look like chance and are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }
}

struct Place {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Place {
    /// A project in which each of the people has a step, a cell, a signed checklist and a file.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let admin = person(0);
        let root = create_project(dir.path(), "Client", &admin).unwrap().root;
        save_setup(&root, &admin, arke_project::ProjectPolicies::default()).unwrap();
        for nr in 1..PEOPLE {
            request_role(&root, &person(nr), Role::Admin).unwrap();
            approve_member(&root, &admin, &person(nr).account).unwrap();
        }
        let docs = docs_dir(&root);
        let work = create_checklist(&root, &docs, "Work", &admin).unwrap();
        for nr in 0..PEOPLE {
            add_step(&work, None, &admin).unwrap();
            let list = add_step(&work, None, &admin).unwrap();
            let steps = &list.groups[0].steps;
            let code = format!("MINE-{nr}");
            let id = &steps[steps.len() - 1].id;
            update_step(&work, id, &code, "Mine", AnswerType::Text, &admin).unwrap();
            let signed = format!("Signed {nr}");
            let signed = create_checklist(&root, &docs, &signed, &admin).unwrap();
            set_sign_mark(&root, &signed, &person(nr), "preparer", true).unwrap();
            fs::write(docs.join(format!("Letter {nr}.txt")), format!("{nr}")).unwrap();
        }
        let list = add_table_step(&work, None, 2, PEOPLE, &admin).unwrap();
        let steps = &list.groups[0].steps;
        let id = &steps[steps.len() - 1].id;
        update_step(&work, id, "TABLE", "All", AnswerType::Table, &admin).unwrap();
        for name in ["Shared", "Inbox"] {
            fs::create_dir(docs.join(name)).unwrap();
        }
        let _ = scan_integrity(&root);
        Self { dir, root }
    }

    fn log(&self, nr: usize) -> PathBuf {
        self.dir.path().join(format!("{nr}.log"))
    }

    fn start(&self, nr: usize, seed: u64, times: u64) -> Child {
        let asked = format!(
            "{}|{nr}|{}|{seed}|{times}",
            self.root.display(),
            self.log(nr).display()
        );
        Command::new(std::env::current_exe().unwrap())
            .args(["a_process_that_works", "--exact", "--nocapture"])
            .env(WORK, asked)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap()
    }
}

fn step(list: &Checklist, code: &str) -> Step {
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.find(|step| step.code == code).unwrap().clone()
}

fn answer(path: &Path, code: &str, text: &str, who: &Actor) -> Result<(), Error> {
    let step = step(&load_checklist(path)?, code);
    let saved = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value: Some(AnswerValue::Text(text.into())),
        comment: String::new(),
        complete: false,
    };
    save_answers(path, &[saved], who).map(|_| ())
}

/// One who works in the project. `said` is called once something is saved, as Slide shows it then.
struct Worker {
    root: PathBuf,
    nr: usize,
    me: Actor,
    dice: Dice,
}

impl Worker {
    fn work(&mut self, n: u64) -> (&'static str, String, Result<bool, Error>) {
        let (nr, me) = (self.nr, self.me.clone());
        let docs = docs_dir(&self.root);
        let token = format!("{nr}-{n}");
        let work = docs.join("Work.list");
        let (what, done) = match self.dice.below(11) {
            0 | 1 => (
                "answer",
                answer(&work, &format!("MINE-{nr}"), &n.to_string(), &me),
            ),
            2 => ("note", self.note(&work, &token)),
            3 => ("cell", self.cell(&work, n)),
            4 => (
                "tag",
                save_project_tag(&self.root, &me, None, &token, "", 1).map(|_| ()),
            ),
            5 => ("signed", self.move_signed()),
            6 => ("new", self.new_list(&token)),
            7 => {
                let (shared, text) = (docs.join("Shared"), token.as_bytes());
                let made = create_file(&self.root, &shared, "Memo.txt", text, &me);
                ("file", made.map(|_| ()))
            }
            8 => ("file", self.add(&token)),
            9 => ("step", self.new_step(&work, &token)),
            _ => return ("file", token.clone(), self.same_name(n, &token)),
        };
        (what, token, done.map(|()| true))
    }

    /// Adds to a comment that all of them write in.
    fn note(&self, path: &Path, token: &str) -> Result<(), Error> {
        loop {
            let list = load_checklist(path)?;
            let step = &list.groups[0].steps[0];
            let saved = StepPatch {
                step_id: step.id.clone(),
                expected_revision: step.answer.revision,
                value: None,
                comment: format!("{}{token};", step.answer.comment),
                complete: false,
            };
            match save_answers(path, &[saved], &self.me) {
                Err(Error::Conflict { .. }) => {}
                done => return done.map(|_| ()),
            }
        }
    }

    /// A step of its own, which the others add theirs beside.
    fn new_step(&self, path: &Path, token: &str) -> Result<(), Error> {
        let list = add_step(path, None, &self.me)?;
        let mine = list.groups.iter().flat_map(|group| &group.steps).last();
        let id = &mine.unwrap().id;
        update_step(path, id, "", token, AnswerType::Text, &self.me).map(|_| ())
    }

    fn cell(&self, path: &Path, n: u64) -> Result<(), Error> {
        let step = step(&load_checklist(path)?, "TABLE");
        let table = step.table.unwrap();
        let cell = CellId::new(&table.rows[self.nr].id, &table.columns[0].id);
        let edit = TableEdit::Write(vec![(cell, n.to_string())]);
        edit_table(path, &step.id, &[edit], &self.me).map(|_| ())
    }

    /// Where the signed checklist of this person is now: under either name, in either folder.
    fn signed(root: &Path, nr: usize) -> PathBuf {
        let docs = docs_dir(root);
        let names = [format!("Signed {nr}.list"), format!("Sealed {nr}.list")];
        let places = ["", "Shared", "Fieldwork"].map(|folder| docs.join(folder));
        let mut places = places
            .iter()
            .flat_map(|place| names.iter().map(|name| place.join(name)));
        places.find(|path| path.is_file()).unwrap()
    }

    fn move_signed(&mut self) -> Result<(), Error> {
        let held = Self::signed(&self.root, self.nr);
        if self.dice.below(2) == 0 {
            let is_signed = held.to_string_lossy().contains("Signed");
            let name = if is_signed { "Sealed" } else { "Signed" };
            let name = format!("{name} {}", self.nr);
            return rename_item(&self.root, &held, &name, &self.me).map(|_| ());
        }
        let docs = docs_dir(&self.root);
        let to = ["Shared", "Fieldwork"].map(|name| docs.join(name));
        let to = to.iter().find(|to| !held.starts_with(to)).unwrap();
        move_item(&self.root, &held, to, &self.me).map(|_| ())
    }

    /// A checklist of the same name as those the others make, with something written in it.
    fn new_list(&self, token: &str) -> Result<(), Error> {
        let completion = docs_dir(&self.root).join("Completion");
        let path = create_checklist(&self.root, &completion, "New", &self.me)?;
        let code = load_checklist(&path)?.groups[0].steps[0].code.clone();
        answer(&path, &code, token, &self.me)
    }

    /// A file from elsewhere with the same name as those that the others add.
    fn add(&self, token: &str) -> Result<(), Error> {
        let from = self.root.with_file_name(format!("from {}", self.nr));
        fs::create_dir_all(&from).unwrap();
        let from = from.join("Bank.txt");
        fs::write(&from, token).unwrap();
        let shared = docs_dir(&self.root).join("Shared");
        add_file(&self.root, &shared, &from, &self.me).map(|_| ())
    }

    /// Moves a file to where the others move one that is called the same.
    fn same_name(&self, n: u64, token: &str) -> Result<bool, Error> {
        let docs = docs_dir(&self.root);
        let mine = docs.join("Inbox").join(format!("{}", self.nr));
        fs::create_dir_all(&mine).unwrap();
        let mine = mine.join(format!("Same {}.txt", n % 1000 / 8));
        fs::write(&mine, token).unwrap();
        match move_item(&self.root, &mine, &docs.join("Shared"), &self.me) {
            // Another one is there.
            Err(Error::Format { .. }) => Ok(false),
            done => done.map(|_| true),
        }
    }
}

/// Not a test of its own: what the processes do that the others here start.
#[test]
fn a_process_that_works() {
    let Ok(asked) = std::env::var(WORK) else {
        return;
    };
    let parts: Vec<&str> = asked.split('|').collect();
    let nr: usize = parts[1].parse().unwrap();
    let mut worker = Worker {
        root: parts[0].into(),
        nr,
        me: person(nr),
        dice: Dice(parts[3].parse().unwrap()),
    };
    let mut log = fs::OpenOptions::new();
    let mut log = log.append(true).create(true).open(parts[2]).unwrap();
    // Each goes on counting where it was, should it be started again.
    let begun: u64 = parts[3].parse::<u64>().unwrap() * 1000;
    for n in begun..begun + parts[4].parse::<u64>().unwrap() {
        let (what, token, done) = worker.work(n);
        let line = match done {
            Ok(true) => format!("{what} {token}\n"),
            Ok(false) => String::new(),
            Err(error) => format!("error {what} {token}: {error:?}\n"),
        };
        log.write_all(line.as_bytes()).unwrap();
    }
}

/// What the processes said that they have done.
struct Said {
    /// The last number each of them wrote somewhere, by what and who.
    last: BTreeMap<(String, usize), u64>,
    /// What has to be there for good, by what it is.
    kept: BTreeMap<String, Vec<String>>,
    errors: Vec<String>,
}

impl Said {
    fn of(place: &Place) -> Self {
        let mut said = Self {
            last: BTreeMap::new(),
            kept: BTreeMap::new(),
            errors: Vec::new(),
        };
        for nr in 0..PEOPLE {
            let log = fs::read_to_string(place.log(nr)).unwrap_or_default();
            for line in log.lines() {
                let (what, token) = line.split_once(' ').unwrap();
                match what {
                    "error" => said.errors.push(line.to_owned()),
                    "answer" | "cell" => {
                        let n = token.split_once('-').unwrap().1.parse().unwrap();
                        said.last.insert((what.to_owned(), nr), n);
                    }
                    _ => {
                        let kept = said.kept.entry(what.to_owned()).or_default();
                        kept.push(token.to_owned());
                    }
                }
            }
        }
        said
    }

    fn kept(&self, what: &str) -> &[String] {
        self.kept.get(what).map_or(&[], Vec::as_slice)
    }
}

/// The checklists that seem to have been changed by another program.
fn altered(root: &Path) -> Vec<String> {
    let marks = scan_integrity(root).into_iter().filter(|(key, mark)| {
        let is_list = Path::new(key).extension().is_some_and(|ext| ext == "list");
        let is_altered = matches!(
            mark,
            ItemIntegrity::Altered { .. } | ItemIntegrity::AlteredAfterSignOff { .. }
        );
        is_list && is_altered
    });
    marks
        .map(|(key, mark)| format!("{key}: {mark:?}"))
        .collect()
}

fn files(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// All that is wrong in the project, a line each.
fn wrong(place: &Place, said: &Said) -> String {
    let root = &place.root;
    let docs = docs_dir(root);
    let mut wrong = String::new();
    let mut all = Vec::new();
    files(root, &mut all);
    let mut texts = Vec::new();
    for path in &all {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let of_slide = ["json", "list", "slide"].map(|ext| name.ends_with(&format!(".{ext}")));
        let bytes = fs::read(path).unwrap();
        if of_slide.contains(&true) && serde_json::from_slice::<serde_json::Value>(&bytes).is_err()
        {
            writeln!(wrong, "half written: {} {}", path.display(), bytes.len()).unwrap();
        }
        if path.extension().is_some_and(|ext| ext == "txt") {
            texts.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    let state = load_project(root).unwrap().state;
    list_tree(root).unwrap();
    load_history(root).unwrap();
    let lists = list_checklists(root);
    let work = load_checklist(&docs.join("Work.list")).unwrap();
    for ((what, nr), n) in &said.last {
        let now = if what == "answer" {
            match step(&work, &format!("MINE-{nr}")).answer.value {
                Some(AnswerValue::Text(text)) => text,
                _ => String::new(),
            }
        } else {
            let table = step(&work, "TABLE").table.unwrap();
            let cell = table.rows[*nr].cells.get(&table.columns[0].id);
            cell.map_or_default(|cell| cell.text.clone())
        };
        // One more can have been written as the process ended.
        if now.parse::<u64>().unwrap_or_default() < *n {
            writeln!(wrong, "{what} of {nr} is {now:?} and was {n}").unwrap();
        }
    }
    let notes = &work.groups[0].steps[0].answer.comment;
    let mut missing = |what: &str, is_there: &dyn Fn(&String) -> bool| {
        for token in said.kept(what).iter().filter(|token| !is_there(token)) {
            writeln!(wrong, "{what} {token} is gone").unwrap();
        }
    };
    missing("note", &|token| notes.contains(&format!("{token};")));
    missing("tag", &|token| {
        state.tags.iter().any(|tag| tag.name == *token)
    });
    missing("file", &|token| texts.contains(token));
    missing("step", &|token| {
        let mut steps = work.groups.iter().flat_map(|group| &group.steps);
        steps.any(|step| step.text == *token)
    });
    missing("new", &|token| {
        let wanted = Some(AnswerValue::Text(token.clone()));
        let mut lists = lists.iter().flat_map(|(_, list)| &list.groups);
        lists.any(|group| group.steps.iter().any(|step| step.answer.value == wanted))
    });
    for nr in 0..PEOPLE {
        let signed = Worker::signed(root, nr);
        if !list_is_locked(root, &signed) {
            writeln!(wrong, "{} is not signed any more", signed.display()).unwrap();
        }
    }
    wrong
}

/// Gives the locks that are left the age at which they count for nothing.
fn age_locks(root: &Path) {
    let mut locks = Vec::new();
    files(&root.join(DATA_DIR).join(LOCKS_DIR), &mut locks);
    let time = SystemTime::now() - Duration::from_secs(60);
    for lock in &locks {
        let file = fs::OpenOptions::new().write(true).open(lock).unwrap();
        file.set_modified(time).unwrap();
    }
}

/// Waits until the others can work again after someone was ended while holding every lock.
fn goes_on_by_itself(place: &Place) {
    let (root, me) = (&place.root, person(0));
    let work = docs_dir(root).join("Work.list");
    let id = load_checklist(&work).unwrap().id;
    for lock in ["project", &id] {
        let lock = root
            .join(DATA_DIR)
            .join(LOCKS_DIR)
            .join(format!("{lock}.lock"));
        fs::write(lock, "ended").unwrap();
    }
    let begun = Instant::now();
    while answer(&work, "MINE-0", "1", &me).is_err()
        || save_project_tag(root, &me, None, "After", "", 1).is_err()
    {
        assert!(begun.elapsed() < Duration::from_secs(30), "still locked");
    }
}

fn stops(usual: u64) -> u64 {
    let asked = std::env::var("SLIDE_STOPS").ok();
    asked.and_then(|asked| asked.parse().ok()).unwrap_or(usual)
}

#[test]
fn processes_that_work_at_once_lose_nothing() {
    let place = Place::new();
    let times = stops(25);
    let all: Vec<Child> = (0..PEOPLE)
        .map(|nr| place.start(nr, nr as u64 + 1, times))
        .collect();
    for mut one in all {
        assert!(one.wait().unwrap().success());
    }
    let said = Said::of(&place);
    let wrong = wrong(&place, &said);
    assert!(wrong.is_empty(), "{wrong}");
    let altered = altered(&place.root);
    assert!(altered.is_empty(), "{}", altered.join("\n"));
    // On a slow disk one can wait for too long. That is said, and Slide tries it again.
    let mut errors = said.errors.iter();
    assert!(
        errors.all(|error| error.ends_with(": Busy")),
        "{}",
        said.errors.join("\n")
    );
}

#[test]
fn a_process_that_is_ended_leaves_everything_whole() {
    let mut dice = Dice(7);
    let mut told = String::new();
    let mut seen = BTreeSet::new();
    let usual = 12;
    let times = stops(usual);
    let place = Place::new();
    for n in 1..=times {
        let nr = (n % PEOPLE as u64) as usize;
        let before = fs::metadata(place.log(nr)).map_or(0, |meta| meta.len());
        let mut one = place.start(nr, n, 900);
        while fs::metadata(place.log(nr)).map_or(0, |meta| meta.len()) == before {
            std::thread::sleep(Duration::from_millis(2));
            assert!(one.try_wait().unwrap().is_none(), "it ended by itself");
        }
        std::thread::sleep(Duration::from_millis(dice.below(300)));
        one.kill().unwrap();
        one.wait().unwrap();
        if n == 1 && times > usual {
            goes_on_by_itself(&place);
        }
        age_locks(&place.root);
        let wrong = wrong(&place, &Said::of(&place));
        for line in wrong.lines().filter(|line| !seen.contains(*line)) {
            writeln!(told, "stop {n}: {line}").unwrap();
        }
        seen = wrong.lines().map(ToOwned::to_owned).collect();
    }
    assert!(told.is_empty(), "{told}");
}

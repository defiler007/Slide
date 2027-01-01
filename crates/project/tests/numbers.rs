// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project writes numbers in one way, whatever the computers of its people do.

#![allow(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, CellId, Checklist, DATA_DIR, DateOrder, Hidden,
    NumberStyle, PROJECT_STATE, Placed, Role, RuleWhen, StepPatch, StepRule, TableEdit, Verdict,
    add_step, add_table_step, copy_items, create_checklist, create_library, create_project_with,
    docs_dir, edit_table, list_checklists, load_checklist, load_history, load_project,
    other_numbers, request_role, save_answers, save_numbers, set_sign_mark, set_step_rules,
    update_step,
};

const fn style(decimal: char, group: char) -> NumberStyle {
    NumberStyle {
        decimal,
        group,
        order: DateOrder::DayMonthYear,
        date: '/',
    }
}

const GREEK: NumberStyle = style(',', '.');
const ENGLISH: NumberStyle = style('.', ',');

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

struct Place {
    _dir: tempfile::TempDir,
    root: PathBuf,
    list: PathBuf,
    step: String,
}

impl Place {
    fn new(numbers: Option<NumberStyle>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = create_project_with(dir.path(), "Client", &me(), numbers).unwrap();
        let root = project.root;
        let list = create_checklist(&root, &docs_dir(&root), "Loans", &me()).unwrap();
        let group = load_checklist(&list).unwrap().groups[0].id.clone();
        let made = add_step(&list, Some(&group), &me()).unwrap();
        let step = made.groups[0].steps.last().unwrap().id.clone();
        update_step(&list, &step, "LOA-9", "How much?", AnswerType::Text, &me()).unwrap();
        Self {
            _dir: dir,
            root,
            list,
            step,
        }
    }

    fn say(&self, text: &str) {
        let list = load_checklist(&self.list).unwrap();
        let patch = StepPatch {
            step_id: self.step.clone(),
            expected_revision: list.step(&self.step).unwrap().answer.revision,
            comment: String::new(),
            complete: false,
            value: Some(AnswerValue::Text(text.into())),
        };
        save_answers(&self.list, &[patch], &me()).unwrap();
    }

    /// The table step that is twice the answer, in a checklist of its own.
    fn double(&self) -> PathBuf {
        let path = create_checklist(&self.root, &docs_dir(&self.root), "Sums", &me()).unwrap();
        let made = add_table_step(&path, None, 1, 1, &me()).unwrap();
        let step = made.groups.last().unwrap().steps.last().unwrap();
        let cell = step.grid(None).unwrap().rows[0].cells[0].id.clone();
        let book = Book::of_lists(&self.lists());
        let formula = book.read(&step.id, &cell, "='LOA-9'!ANSWER*2", &ENGLISH);
        let edit = TableEdit::Write(vec![(cell, formula.unwrap())]);
        edit_table(&path, &step.id, &[edit], &me()).unwrap();
        path
    }

    fn lists(&self) -> Vec<Checklist> {
        let lists = list_checklists(&self.root).into_iter();
        lists.map(|(_, list)| list).collect()
    }

    /// What the one cell in the checklist at `path` shows.
    fn shown(&self, path: &Path) -> String {
        let list = load_checklist(path).unwrap();
        let step = list.groups.last().unwrap().steps.last().unwrap();
        let results = Book::of_lists(&self.lists()).work_out(&[&step.id], &Hidden::default());
        let mut grid = step.grid(step.answer.value.as_ref()).unwrap();
        results.put_in(&step.id, &mut grid);
        let cell: &CellId = &grid.rows[0].cells[0].id.clone();
        grid.cell(cell).unwrap().figure.shown(None, &ENGLISH)
    }
}

#[test]
fn answers_are_read_as_the_project_writes_them() {
    for (numbers, text, double) in [
        // Nobody knows who wrote these, and it is the same guess for all.
        (None, "1,500", "3000"),
        (None, "1.500", "3000"),
        (None, "2,5", "5"),
        (Some(GREEK), "1,500", "3"),
        (Some(GREEK), "1.500", "3000"),
        (Some(GREEK), "€ 1.234,50", "2469"),
        (Some(GREEK), "¥ 1.500", "3000"),
        (Some(GREEK), "(1.500)", "-3000"),
        (Some(GREEK), "2,5", "5"),
        (Some(GREEK), "50%", "1"),
        (Some(ENGLISH), "1,500", "3000"),
        (Some(ENGLISH), "1.500", "3"),
        // These can mean nothing else, whoever wrote them.
        (Some(GREEK), "1,234.50", "2469"),
        (Some(ENGLISH), "1.234,50", "2469"),
        (Some(GREEK), "2.5", "5"),
        // No numbers.
        (Some(GREEK), "None", "#VALUE!"),
        (Some(GREEK), "=5", "#VALUE!"),
        (Some(GREEK), "'5", "#VALUE!"),
        (Some(GREEK), "", "0"),
    ] {
        let place = Place::new(numbers);
        place.say(text);
        let sums = place.double();
        assert_eq!(place.shown(&sums), double, "{text:?} in {numbers:?}");
    }
}

#[test]
fn a_change_says_which_answers_it_is_about() {
    let place = Place::new(Some(GREEK));
    let sums = place.double();
    let others = |next| {
        let found = other_numbers(&list_checklists(&place.root), next);
        found.into_iter().map(|one| one.text).collect::<Vec<_>>()
    };
    for (text, is_other) in [
        ("2400", false),
        ("None", false),
        ("1.234,50", false),
        ("2.400", true),
    ] {
        place.say(text);
        assert_eq!(!others(Some(&ENGLISH)).is_empty(), is_other, "{text}");
        assert!(others(Some(&GREEK)).is_empty());
    }
    let found = other_numbers(&list_checklists(&place.root), Some(&ENGLISH)).remove(0);
    assert_eq!(
        (found.code.as_str(), found.text.as_str()),
        ("LOA-9", "2.400")
    );
    assert_eq!(
        (found.step, found.path),
        (place.step.clone(), place.list.clone())
    );

    assert_eq!(place.shown(&sums), "4800");
    let state = save_numbers(&place.root, &me(), Some(ENGLISH)).unwrap();
    assert_eq!(state.numbers, Some(ENGLISH));
    assert_eq!(place.shown(&sums), "4.8");
    let told = |root: &Path| {
        let events = load_history(root).unwrap().into_iter();
        events.filter(|event| event.action == "numbers").count()
    };
    assert_eq!(told(&place.root), 1);
    save_numbers(&place.root, &me(), Some(ENGLISH)).unwrap();
    assert_eq!(told(&place.root), 1, "nothing was changed");
    assert_eq!(
        save_numbers(&place.root, &me(), None).unwrap().numbers,
        None
    );
}

#[test]
fn what_was_signed_stays_as_it_was() {
    let place = Place::new(Some(GREEK));
    place.say("2.400");
    let sums = place.double();
    set_sign_mark(&place.root, &sums, &me(), "preparer", true).unwrap();
    save_numbers(&place.root, &me(), Some(ENGLISH)).unwrap();
    assert_eq!(place.shown(&sums), "4800");
    set_sign_mark(&place.root, &sums, &me(), "preparer", false).unwrap();
    assert_eq!(place.shown(&sums), "4.8");
}

#[test]
fn only_administrators_choose_it_and_only_what_everyone_can_write() {
    let place = Place::new(None);
    let nikos = Actor {
        account: "nikos".into(),
        name: "Nikos".into(),
        initials: "NI".into(),
    };
    assert!(save_numbers(&place.root, &nikos, Some(GREEK)).is_err());
    request_role(&place.root, &nikos, Role::Admin).unwrap();
    assert!(save_numbers(&place.root, &nikos, Some(GREEK)).is_err());
    for bad in [
        style(',', ','),
        style('1', '.'),
        style('.', '3'),
        style('-', '.'),
    ] {
        assert!(
            save_numbers(&place.root, &me(), Some(bad)).is_err(),
            "{bad:?}"
        );
        assert_eq!(Place::new(Some(bad)).state(), None);
    }
    assert_eq!(place.state(), None);

    // Someone wrote that in the file by hand.
    save_numbers(&place.root, &me(), Some(GREEK)).unwrap();
    let file = place.root.join(arke_project::DATA_DIR).join("project.json");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"day_month_year\""), "{text}");
    let bad = text.replacen("\"group\": \".\"", "\"group\": \",\"", 1);
    assert_ne!(text, bad);
    std::fs::write(&file, bad).unwrap();
    assert_eq!(place.state(), None);
}

impl Place {
    fn state(&self) -> Option<NumberStyle> {
        load_project(&self.root).unwrap().state.numbers
    }
}

#[test]
fn a_typed_number_is_the_same_one_in_another_style() {
    let american = NumberStyle {
        order: DateOrder::MonthDayYear,
        ..ENGLISH
    };
    for (typed, next, wanted) in [
        ("2.400", ENGLISH, Some("2,400")),
        ("1.234.567,891", ENGLISH, Some("1,234,567.891")),
        (" € 1.234,50 ", ENGLISH, Some(" € 1,234.50 ")),
        ("(1.500,10)", ENGLISH, Some("(1,500.10)")),
        ("-2,5%", ENGLISH, Some("-2.5%")),
        ("2.5", ENGLISH, Some("2.5")),
        ("2400", ENGLISH, Some("2400")),
        ("2026", ENGLISH, Some("2026")),
        ("1.500", style(',', ' '), Some("1 500")),
        ("1.500,5", style('.', '’'), Some("1’500.5")),
        ("31/12/2026", ENGLISH, Some("31/12/2026")),
        ("31/12/2026", american, Some("12/31/2026")),
        ("5.1.2026", american, Some("01/05/2026")),
        ("2026-12-31", american, Some("2026-12-31")),
        ("Total 2.400", ENGLISH, None),
        ("3.1.2", ENGLISH, None),
        ("007", ENGLISH, None),
        ("1,234.50", ENGLISH, None),
        ("=2,5", ENGLISH, None),
        ("", ENGLISH, None),
    ] {
        let now = GREEK.rewritten(typed, &next);
        assert_eq!(now.as_deref(), wanted, "{typed:?}");
        if let Some(now) = now {
            assert_eq!(
                next.stored(&now, None),
                GREEK.stored(typed, None),
                "{typed}"
            );
            assert_eq!(next.rewritten(&now, &next), Some(now));
        }
    }
}

#[test]
fn kept_results_that_cannot_be_read_do_not_change_how_numbers_are_read() {
    let place = Place::new(Some(GREEK));
    place.say("1,500");
    let sums = place.double();
    assert_eq!(place.shown(&sums), "3");
    let data = place.root.join(arke_project::DATA_DIR);
    std::fs::write(data.join(arke_project::FROZEN_FILE), "{").unwrap();
    assert_eq!(place.shown(&sums), "3");
}

/// A virus scanner or a sync program has the file for itself.
#[cfg(windows)]
#[test]
fn a_held_project_file_does_not_change_figures() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let place = Place::new(Some(GREEK));
    place.say("1,500");
    let sums = place.double();
    let file = place.root.join(DATA_DIR).join(PROJECT_STATE);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file)
        .unwrap();
    let free = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        drop(held);
    });
    let list = load_checklist(&sums).unwrap();
    free.join().unwrap();
    assert_eq!(list.numbers, Some(GREEK), "and nobody is told");
}

/// An answer that is 2400 in one project is that in another too, which writes it `2,400`.
#[test]
fn a_checklist_copied_to_a_project_with_another_format_keeps_its_figures() {
    let from = Place::new(Some(GREEK));
    from.say("2.400");
    let sums = from.double();
    assert_eq!(from.shown(&sums), "4800");
    let to = Place::new(Some(ENGLISH));
    let docs = docs_dir(&to.root);
    let items = [
        (from.list.as_path(), docs.as_path()),
        (sums.as_path(), docs.as_path()),
    ];
    let (made, failed) = copy_items(&to.root, &items, &me(), || {}).unwrap();
    assert!(failed.is_none());
    assert_eq!(to.shown(&made[1]), "4800");
}

/// A project that groups thousands with ’ gets ' from the keyboard, as no keyboard has the other.
#[test]
fn the_apostrophe_of_the_keyboard_groups_thousands_too() {
    let swiss = style('.', '’');
    assert!(swiss.is_sound());
    assert_eq!(swiss.stored("1’234.50", None), "1234.50");
    assert_eq!(swiss.stored("1'234.50", None), "1234.50");
}

/// What a rule looks for in a date is what the project shows.
#[test]
fn a_rule_finds_part_of_a_date_as_the_project_writes_it() {
    for (order, sign, part) in [
        (DateOrder::DayMonthYear, '/', "12/2026"),
        (DateOrder::YearMonthDay, '-', "2026-12"),
        (DateOrder::MonthDayYear, '/', "12/31"),
    ] {
        let numbers = NumberStyle {
            order,
            date: sign,
            ..ENGLISH
        };
        let place = Place::new(Some(numbers));
        let made = add_table_step(&place.list, None, 2, 1, &me()).unwrap();
        let step = made.groups.last().unwrap().steps.last().unwrap().clone();
        let cell = step.grid(None).unwrap().rows[0].cells[0].id.clone();
        let spot = Book::of_lists([&made]).spot(&step.id, "B1").unwrap();
        let edit = TableEdit::Write(vec![(cell.clone(), "2026-12-31".into())]);
        edit_table(&place.list, &step.id, &[edit], &me()).unwrap();
        let shown = numbers.number(46387., arke_project::Shape::Date);
        assert!(shown.contains(part), "{shown} is on the screen");
        let rule = StepRule {
            id: String::new(),
            when: RuleWhen::Contains(numbers.stored(part, None)),
            targets: Vec::new(),
            tags: Vec::new(),
            cell: Some(cell),
            spots: vec![spot],
        };
        set_step_rules(&place.list, &step.id, &[], vec![rule], &me()).unwrap();
        let held = load_checklist(&place.list).unwrap();
        let verdict = Verdict::of(&[Placed::untagged(&held)]);
        assert!(!verdict.cells().is_empty(), "{part} is in {shown}");
    }
}

/// Libraries leave it to the projects.
#[test]
fn a_library_takes_no_format() {
    let dir = tempfile::tempdir().unwrap();
    let root = create_library(dir.path(), "Audit", &me()).unwrap();
    assert!(save_numbers(&root, &me(), Some(GREEK)).is_err());
}

#[test]
fn a_copied_answer_is_the_same_number_however_both_projects_write() {
    for (from, to, was, is) in [
        (Some(GREEK), Some(ENGLISH), "€ 1.234,50", "€ 1,234.50"),
        (Some(GREEK), Some(ENGLISH), "(2.400)", "(2,400)"),
        (Some(GREEK), Some(ENGLISH), "1,500%", "1.500%"),
        (Some(GREEK), Some(ENGLISH), "03.100", "03.100"),
        (Some(GREEK), Some(ENGLISH), "see 2.400", "see 2.400"),
        (Some(GREEK), None, "1,500", "1.5"),
        (None, Some(ENGLISH), "1.500", "1500"),
        (None, Some(GREEK), "€ 1,500", "€ 1500"),
        (None, Some(GREEK), "1.500", "1.500"),
        (Some(ENGLISH), Some(ENGLISH), "1,500", "1,500"),
    ] {
        let (place, other) = (Place::new(from), Place::new(to));
        place.say(was);
        let docs = docs_dir(&other.root);
        let items = [(place.list.as_path(), docs.as_path())];
        let (made, _) = copy_items(&other.root, &items, &me(), || {}).unwrap();
        let list = load_checklist(&made[0]).unwrap();
        let mut steps = list.groups.iter().flat_map(|group| &group.steps);
        let step = steps.find(|step| step.code == "LOA-9").unwrap();
        let text = AnswerValue::Text(is.into());
        assert_eq!(step.answer.value, Some(text), "{from:?} {to:?} {was}");
    }
}

/// A Slide of before 0.21 would lose how numbers are written as it saves.
#[test]
fn a_project_says_that_no_slide_of_before_is_to_open_it() {
    let place = Place::new(None);
    let slide = place.root.join("Client.slide");
    let format = || {
        let text = std::fs::read_to_string(&slide).unwrap();
        text.contains("\"format\": 2")
    };
    assert!(format(), "a new one");
    let text = std::fs::read_to_string(&slide).unwrap();
    std::fs::write(&slide, text.replace("\"format\": 2", "\"format\": 1")).unwrap();
    load_project(&place.root).unwrap();
    assert!(!format(), "looking changes nothing");
    save_numbers(&place.root, &me(), Some(GREEK)).unwrap();
    assert!(format());
    std::fs::write(&slide, text.replace("\"format\": 2", "\"format\": 1")).unwrap();
    place.say("2");
    assert!(format());
}

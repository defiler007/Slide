// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Projects that Slide 0.15 and 0.20 wrote: all that these said is in them is still there, and they
//! can be worked in. See `fixtures/old/README.md`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, Book, CellId, Checklist, DATA_DIR, Error, HistoryEvent,
    ItemIntegrity, ItemSignOff, NumberStyle, OpenProject, PROJECT_STATE, Picks, Placed,
    ProjectState, Step, StepPatch, StepRule, TableEdit, Take, TreeItem, Verdict,
    adopt_dropped_lists, apply_update, check_password, delete_project_tag, docs_dir, edit_table,
    import_library, library_news, list_checklists, list_tree, load_checklist, load_history,
    load_project, load_signoffs, locked_lists, open_project, preview_update, save_answers,
    scan_integrity, set_sign_mark, stamp_new_files, tags_over, unlock_checklist,
};
use serde_json::{Value, json};

fn iris() -> Actor {
    Actor {
        account: "HARBOR\\iris".into(),
        name: "Iris Vale".into(),
        initials: "IV".into(),
    }
}

/// A project of an older version, in a folder of its own.
struct Old {
    _dir: tempfile::TempDir,
    root: PathBuf,
    libraries: PathBuf,
    /// What that version said is in it.
    expected: Vec<String>,
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let to = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &to);
        } else {
            fs::copy(&path, &to).unwrap();
        }
    }
}

fn old(version: &str) -> Old {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/old");
    let dir = tempfile::tempdir().unwrap();
    copy(&from.join(version), dir.path());
    let expected = fs::read_to_string(dir.path().join("expected.txt")).unwrap();
    Old {
        root: dir.path().join("Harbor"),
        libraries: dir.path().join("Libraries"),
        // Up to 0.15 rules could also show steps, and hid them until then. They are read away.
        expected: expected
            .lines()
            .filter(|line| !(line.starts_with("    rule ") && line.contains(" Show ")))
            .map(ToOwned::to_owned)
            .collect(),
        _dir: dir,
    }
}

impl Old {
    fn list(&self, name: &str) -> PathBuf {
        docs_dir(&self.root).join(name)
    }

    fn told(&self) -> Vec<String> {
        tell(&self.root).lines().map(ToOwned::to_owned).collect()
    }

    /// The files that people have in the project, and what the project says of itself.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        read_all(&docs_dir(&self.root), &mut out);
        for path in [
            self.root.join("Harbor.slide"),
            self.root.join(DATA_DIR).join(PROJECT_STATE),
            self.root.join(DATA_DIR).join("signoff.json"),
        ] {
            out.insert(path.clone(), fs::read(path).unwrap());
        }
        out
    }
}

fn read_all(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            read_all(&path, out);
        } else {
            out.insert(path.clone(), fs::read(path).unwrap());
        }
    }
}

fn key(root: &Path, path: &Path) -> String {
    let path = path.strip_prefix(root).unwrap();
    path.to_string_lossy().replace('\\', "/")
}

fn signer(mark: &ItemSignOff) -> String {
    let ItemSignOff {
        initials,
        account,
        sign_role,
        at,
        ..
    } = mark;
    format!("{initials} {account} as {sign_role} at {at}")
}

fn verdict(root: &Path, state: &ProjectState, lists: &[(PathBuf, Checklist)]) -> Verdict {
    let tags = lists
        .iter()
        .map(|(path, _)| tags_over(root, &state.file_tags, path));
    let tags: Vec<Vec<u64>> = tags.collect();
    let placed = lists.iter().zip(&tags);
    let placed: Vec<Placed<'_>> = placed
        .map(|((_, list), tags)| Placed { list, tags })
        .collect();
    Verdict::of(&placed)
}

fn value(value: Option<&AnswerValue>) -> String {
    match value {
        None => "none".into(),
        Some(AnswerValue::Choice(choice)) => format!("choice {choice}"),
        Some(AnswerValue::Text(text)) => format!("text {text:?}"),
        Some(AnswerValue::Table(table)) => {
            let added = table.added.iter();
            let added: Vec<_> = added.map(|row| (&row.id, &row.after, &row.like)).collect();
            format!(
                "table {:?} added {added:?} removed {:?}",
                table.cells, table.removed
            )
        }
    }
}

fn tell_rules(out: &mut String, rules: &[StepRule]) -> std::fmt::Result {
    for rule in rules {
        writeln!(
            out,
            "    rule {} Hide {:?} | {:?} | {:?}",
            rule.id, rule.when, rule.targets, rule.tags
        )?;
        if rule.cell.is_some() || !rule.spots.is_empty() {
            writeln!(out, "      by {:?} hides {:?}", rule.cell, rule.spots)?;
        }
    }
    Ok(())
}

fn tell_tree(out: &mut String, root: &Path, item: &TreeItem) -> std::fmt::Result {
    for child in &item.children {
        writeln!(out, "item {}", key(root, &child.path))?;
        tell_tree(out, root, child)?;
    }
    Ok(())
}

fn tell_state(out: &mut String, project: &OpenProject) -> std::fmt::Result {
    let state = &project.state;
    let policies = &state.policies;
    writeln!(
        out,
        "project {} id {} setup {}",
        project.file.name, project.file.id, state.setup_done
    )?;
    writeln!(
        out,
        "policies order {} unlock-reason {} unlock-anyone {} warn {} rights {:?}",
        policies.sign_off_order_matters,
        policies.unlock_needs_reason,
        policies.unlock_anyone,
        policies.warn_after_sign_off,
        policies.rights()
    )?;
    writeln!(out, "details {:?}", state.details)?;
    for member in &state.members {
        writeln!(
            out,
            "member {} | {} | {} | {:?} | {:?}",
            member.account, member.name, member.initials, member.role, member.status
        )?;
    }
    for role in &state.sign_rules.roles {
        writeln!(
            out,
            "sign role {} | {} | {:06x} | {:?}",
            role.id, role.name, role.color, role.allowed
        )?;
    }
    for tag in &state.tags {
        writeln!(
            out,
            "tag {} | {} | {} | {:06x}",
            tag.id, tag.name, tag.emoji, tag.color
        )?;
    }
    for (key, tags) in &state.file_tags {
        writeln!(out, "tagged {key} {tags:?}")?;
    }
    Ok(())
}

fn tell_lists(
    out: &mut String,
    root: &Path,
    lists: &[(PathBuf, Checklist)],
    verdict: &Verdict,
) -> std::fmt::Result {
    let mut shown = HashSet::new();
    for (_, list) in lists {
        let seen = verdict.shown(list);
        shown.extend(seen.groups);
        shown.extend(seen.steps);
    }
    for (path, list) in lists {
        writeln!(
            out,
            "list {} | {} | {} | revision {}",
            key(root, path),
            list.id,
            list.title,
            list.revision
        )?;
        for group in &list.groups {
            writeln!(
                out,
                "  group {} | {} | tags {:?} | shown {}",
                group.id,
                group.title,
                group.tags,
                shown.contains(&group.id)
            )?;
            tell_rules(out, &group.rules)?;
            for step in &group.steps {
                let answer = &step.answer;
                writeln!(
                    out,
                    "  step {} | {} | {} | {:?} | required {} | tags {:?} | shown {}",
                    step.id,
                    step.code,
                    step.text,
                    step.answer_type,
                    step.required,
                    step.tags,
                    shown.contains(&step.id)
                )?;
                writeln!(
                    out,
                    "    answer {} | {} | {} | {:?} {:?} {:?} | revision {}",
                    value(answer.value.as_ref()),
                    answer.comment,
                    answer.complete,
                    answer.initials,
                    answer.completed_by,
                    answer.completed_at,
                    answer.revision
                )?;
                tell_rules(out, &step.rules)?;
            }
        }
    }
    let book = Book::of_lists(lists.iter().map(|(_, list)| list));
    let style = NumberStyle::default();
    let groups = lists.iter().flat_map(|(_, list)| &list.groups);
    for step in groups.flat_map(|group| &group.steps) {
        let Some(mut grid) = step.grid(step.answer.value.as_ref()) else {
            continue;
        };
        let results = book.work_out(&[&step.id], verdict.cells());
        results.put_in(&step.id, &mut grid);
        for (at, row) in grid.rows.iter().enumerate() {
            let cells = row.cells.iter();
            let cells: Vec<String> = cells
                .map(|cell| cell.figure.shown(cell.setup.shape, &style))
                .collect();
            writeln!(
                out,
                "row {} of {}: {}",
                at + 1,
                step.code,
                cells.join(" | ")
            )?;
        }
    }
    Ok(())
}

fn tell_marks(
    out: &mut String,
    root: &Path,
    locked: &BTreeSet<String>,
    history: &[HistoryEvent],
) -> std::fmt::Result {
    for (key, marks) in load_signoffs(root) {
        for mark in &marks {
            writeln!(out, "signed {key} by {}", signer(mark))?;
        }
    }
    for key in locked {
        writeln!(out, "locked {key}")?;
    }
    for (key, mark) in scan_integrity(root) {
        let mark = match mark {
            ItemIntegrity::Clean => "clean".to_owned(),
            ItemIntegrity::Signed(mark) => format!("signed, {}", signer(&mark)),
            ItemIntegrity::Altered { name, account, .. } => {
                format!("altered, last by {name} {account}")
            }
            ItemIntegrity::AlteredAfterSignOff { sign, name, .. } => {
                format!("altered after {}, last by {name}", signer(&sign))
            }
        };
        writeln!(out, "check {key}: {mark}")?;
    }
    for event in history {
        writeln!(
            out,
            "event {} {} {} | {} | {} | {}",
            event.at, event.account, event.initials, event.action, event.target, event.detail
        )?;
    }
    Ok(())
}

/// All that a project holds, as plain lines. The older versions wrote the same of themselves.
fn tell(root: &Path) -> String {
    let mut out = String::new();
    let project = load_project(root).unwrap();
    let lists = list_checklists(root);
    let verdict = verdict(root, &project.state, &lists);
    tell_state(&mut out, &project).unwrap();
    tell_tree(&mut out, root, &list_tree(root).unwrap()).unwrap();
    tell_lists(&mut out, root, &lists, &verdict).unwrap();
    let locked = locked_lists(root).unwrap();
    let history = load_history(root).unwrap();
    tell_marks(&mut out, root, &locked, &history).unwrap();
    out
}

/// The lines of `was` that are not in `now`.
fn lost<'a>(was: &'a [String], now: &[String]) -> Vec<&'a str> {
    let lost = was.iter().filter(|line| !now.contains(line));
    lost.map(String::as_str).collect()
}

fn step(path: &Path, code: &str) -> Step {
    let list = load_checklist(path).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.find(|step| step.code == code).unwrap().clone()
}

fn answer(path: &Path, code: &str, value: Option<AnswerValue>, complete: bool) {
    let step = step(path, code);
    let saved = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value,
        comment: "Written by the Slide of today".into(),
        complete,
    };
    save_answers(path, &[saved], &iris()).unwrap();
}

/// What a page does as a project is opened.
fn open(old: &Old) {
    open_project(&old.root.join("Harbor.slide")).unwrap();
    adopt_dropped_lists(&old.root).unwrap();
    stamp_new_files(&old.root, &iris());
}

fn all_is_there(version: &str) {
    let old = old(version);
    let files = old.files();
    open(&old);
    let told = old.told();
    for (line, (is, was)) in told.iter().zip(&old.expected).enumerate() {
        assert_eq!(is, was, "line {} of what {version} wrote", line + 1);
    }
    assert_eq!(told.len(), old.expected.len());
    assert!(old.files() == files, "opening it changed something");
}

#[test]
fn a_project_of_0_15_has_all_that_was_in_it() {
    all_is_there("0.15");
}

#[test]
fn a_project_of_0_20_has_all_that_was_in_it() {
    all_is_there("0.20");
    let old = old("0.20");
    let root = &old.root;
    assert!(check_password(root, "quay-1").is_ok());
    assert!(matches!(
        check_password(root, "quay-2"),
        Err(Error::WrongPassword)
    ));
    let origins = load_project(root).unwrap().state.origins;
    assert_eq!(origins.libraries.len(), 1);
    assert_eq!(origins.items.len(), 2, "the folder and the letter in it");
}

#[test]
fn work_goes_on_in_a_project_of_0_15_and_nothing_goes() {
    let old = old("0.15");
    open(&old);
    let list = |name: &str| old.list(name);
    // An answer changes its own step, and nothing beside it.
    let planning = list("Planning/Planning.list");
    let was = old.told();
    let text = Some(AnswerValue::Text("Nothing unusual".into()));
    answer(&planning, "PLN-002", text.clone(), true);
    let now = old.told();
    let gone = lost(&was, &now);
    assert_eq!(gone.len(), 2, "its answer and the revision: {gone:#?}");
    assert_eq!(step(&planning, "PLN-002").answer.value, text);

    // What is signed stays locked, and says who signed it.
    let cash = list("Fieldwork/Cash and bank/Cash.list");
    let me = iris();
    let patch = StepPatch {
        step_id: step(&cash, "NEW-001").id,
        expected_revision: 0,
        value: Some(AnswerValue::Text("x".into())),
        comment: String::new(),
        complete: false,
    };
    let refused = save_answers(&cash, std::slice::from_ref(&patch), &me);
    assert!(matches!(refused, Err(Error::SignedLocked)), "{refused:?}");
    let refused = unlock_checklist(&cash, " ", &me);
    assert!(matches!(refused, Err(Error::ReasonRequired)), "{refused:?}");
    unlock_checklist(&cash, "To add a bank", &me).unwrap();
    save_answers(&cash, &[patch], &me).unwrap();
    assert_eq!(load_signoffs(&old.root).len(), 4);
    set_sign_mark(&old.root, &planning, &me, "preparer", true).unwrap();
    assert!(
        locked_lists(&old.root)
            .unwrap()
            .iter()
            .any(|key| key.ends_with("Planning.list"))
    );

    // A tag goes from all that is not signed.
    set_sign_mark(&old.root, &cash, &me, "preparer", false).unwrap();
    let was = old.told();
    delete_project_tag(&old.root, 1, &me).unwrap();
    let state = load_project(&old.root).unwrap().state;
    assert!(state.tags.iter().all(|tag| tag.id != 1));
    let now = old.told();
    for line in lost(&was, &now) {
        let about_it = line.starts_with("tag 1 ")
            || line.starts_with("tagged ")
            || line.starts_with("list ")
            || line.starts_with("locked ")
            || line.starts_with("check ")
            || (line.starts_with("    rule r-group ") && line.ends_with("[1]"))
            || ((line.starts_with("  step ") || line.starts_with("  group "))
                && (line.contains("tags [1]")
                    || line.contains("[1, 2]")
                    || line.contains("shown false")));
        assert!(about_it, "{line} went with the tag");
    }

    // Its library is a plain folder of checklists, which can still be taken from.
    fs::remove_file(list("Stock.list")).unwrap();
    let left = import_library(&old.root, &old.libraries, "Basics", &me).unwrap();
    assert_eq!(
        format!("{left:?}"),
        format!("{:?}", arke_project::LeftBehind::default())
    );
    let lists = list_checklists(&old.root);
    let (_, stock) = lists
        .iter()
        .find(|(_, list)| list.title == "Stock")
        .unwrap();
    let steps = &stock.groups[0].steps;
    assert_eq!(steps[1].rules[0].targets, [steps[2].id.clone()]);
}

#[test]
fn work_goes_on_in_a_project_of_0_20_and_nothing_goes() {
    let old = old("0.20");
    open(&old);
    let me = iris();
    let (loans, sums) = (
        old.list("Fieldwork/Loans.list"),
        old.list("Completion/Sums.list"),
    );
    let rows = |of: &str| -> Vec<String> {
        let told = old.told().into_iter();
        told.filter(|line| line.starts_with("row ") && line.contains(of))
            .collect()
    };
    let signed = rows("SUM-010");
    // 0.20 kept no results with a sign-off: they are as they were signed all the same.
    let table = step(&loans, "LOA-010");
    let north = table.table.as_ref().unwrap().rows[1].id.clone();
    edit_table(
        &loans,
        &table.id,
        &[TableEdit::DeleteRows(vec![north])],
        &me,
    )
    .unwrap();
    assert_eq!(rows("SUM-010"), signed);
    assert!(rows("LOA-010").iter().any(|row| row.contains("12,500.00")));
    let marks = scan_integrity(&old.root);
    let mark = &marks[".slide-docs/Completion/Sums.list"];
    assert!(matches!(mark, ItemIntegrity::Signed(_)), "{mark:?}");
    // Signed anew they are those of today.
    unlock_checklist(&sums, "", &me).unwrap();
    assert!(rows("SUM-010")[0].ends_with("14000"));
    for on in [false, true] {
        set_sign_mark(&old.root, &sums, &me, "preparer", on).unwrap();
    }
    // What the row had that a user added is still in it.
    let grid = step(&loans, "LOA-010");
    let grid = grid.grid(grid.answer.value.as_ref()).unwrap();
    assert!(
        grid.rows
            .iter()
            .any(|row| row.added && row.cells[0].text == "West")
    );

    let was = old.told();
    delete_project_tag(&old.root, 2, &me).unwrap();
    let now = old.told();
    for line in lost(&was, &now) {
        assert!(
            line.contains("[2]") || line.starts_with("tag 2 ") || line.starts_with("list "),
            "{line} went with the tag"
        );
    }
}

#[test]
fn a_project_of_0_20_takes_the_news_of_its_library() {
    let old = old("0.20");
    open(&old);
    let bank = old.list("Cash/Bank.list");
    let before = [step(&bank, "BAN-010").answer, step(&bank, "BAN-030").answer];
    let news = library_news(&old.root, &old.libraries).unwrap();
    assert_eq!(news.len(), 1);
    assert!(news[0].offers());
    let picks: Picks = news[0]
        .items
        .iter()
        .flat_map(|item| {
            let parts = item.parts.iter().map(|part| part.key.clone());
            let itself = item.itself().then(|| item.key.clone());
            parts.chain(itself)
        })
        .map(|id| (id, Take::Library))
        .collect();
    let library = &news[0].id;
    let preview = preview_update(&old.root, &old.libraries, library, &picks).unwrap();
    apply_update(
        &old.root,
        &old.libraries,
        library,
        &picks,
        &preview.agreed,
        &iris(),
    )
    .unwrap();
    let list = load_checklist(&bank).unwrap();
    let texts: Vec<&str> = list
        .groups
        .iter()
        .flat_map(|group| &group.steps)
        .map(|step| step.text.as_str())
        .collect();
    assert!(
        texts.contains(&"Say which ones were not, and why."),
        "{texts:?}"
    );
    assert!(
        texts.contains(&"Were the letters opened by us?"),
        "{texts:?}"
    );
    let after = [step(&bank, "BAN-010").answer, step(&bank, "BAN-030").answer];
    assert_eq!(after, before);
    let left = library_news(&old.root, &old.libraries).unwrap();
    assert!(left.iter().all(|news| !news.offers()), "{left:#?}");
}

fn change(path: &Path, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    edit(&mut value);
    let bytes = serde_json::to_vec_pretty(&value).unwrap();
    fs::write(path, &bytes).unwrap();
    bytes
}

/// A newer Slide that adds something for which older ones may still open the file. What must not be
/// lost as they save needs a format of its own: that is what the next test is about.
#[test]
fn something_new_in_a_file_keeps_nothing_else_from_being_read_and_saved() {
    let old = old("0.20");
    open(&old);
    let was = old.told();
    let planning = old.list("Planning/Planning.list");
    let state = old.root.join(DATA_DIR).join(PROJECT_STATE);
    let project = change(&state, |value| {
        value["later"] = json!({ "a": [1, 2] });
        value["members"][0]["phone"] = json!("none");
        value["policies"]["later"] = json!(true);
    });
    let list = change(&planning, |value| {
        value["later"] = json!("x");
        value["groups"][0]["later"] = json!(7);
        value["groups"][0]["steps"][0]["later"] = json!(null);
        value["groups"][0]["steps"][0]["answer"]["later"] = json!([]);
    });
    open(&old);
    let is_other = |line: &&str| !line.starts_with("check ") || !line.contains("Planning.list");
    let now = old.told();
    assert_eq!(lost(&was, &now).into_iter().filter(is_other).count(), 0);
    assert_eq!(fs::read(&state).unwrap(), project);
    assert_eq!(fs::read(&planning).unwrap(), list);

    answer(
        &planning,
        "PLN-001",
        Some(AnswerValue::Choice("yes".into())),
        true,
    );
    // Steps without an answer look alike, so that this leaves the revision.
    let now = old.told();
    let gone = lost(&was, &now);
    assert!(
        gone.iter().all(|line| line.starts_with("list ")),
        "{gone:#?}"
    );
}

#[test]
fn a_file_of_a_newer_format_is_not_opened_and_left_as_it_is() {
    let old = old("0.20");
    let me = iris();
    let planning = old.list("Planning/Planning.list");
    let bank = old.list("Cash/Bank.list");
    let list = change(&planning, |value| value["format"] = json!(99));
    let is_said = |result: Result<(), Error>, path: &Path| match result {
        Err(Error::Format {
            path: about,
            message,
        }) => {
            assert_eq!(about, path);
            assert!(message.contains("newer"), "{message}");
        }
        other => panic!("{other:?}"),
    };
    is_said(load_checklist(&planning).map(|_| ()), &planning);
    open(&old);
    answer(
        &bank,
        "BAN-020",
        Some(AnswerValue::Text("None".into())),
        false,
    );
    let patch = StepPatch {
        step_id: "any".into(),
        expected_revision: 0,
        value: None,
        comment: "x".into(),
        complete: false,
    };
    is_said(
        save_answers(&planning, &[patch], &me).map(|_| ()),
        &planning,
    );
    delete_project_tag(&old.root, 2, &me).unwrap();
    let _ = scan_integrity(&old.root);
    assert_eq!(fs::read(&planning).unwrap(), list);

    let slide = old.root.join("Harbor.slide");
    let state = old.root.join(DATA_DIR).join(PROJECT_STATE);
    for path in [state, slide] {
        let was = fs::read(&path).unwrap();
        let newer = change(&path, |value| value["format"] = json!(99));
        is_said(load_project(&old.root).map(|_| ()), &path);
        let refused = save_answers(&bank, &[], &me);
        assert!(refused.is_err(), "{refused:?}");
        let refused = arke_project::save_project_tag(&old.root, &me, None, "New", "", 0);
        assert!(refused.is_err());
        assert_eq!(fs::read(&path).unwrap(), newer);
        fs::write(&path, was).unwrap();
    }
    load_project(&old.root).unwrap();
}

#[test]
fn a_cell_of_0_20_is_told_by_the_same_name() {
    let old = old("0.20");
    let list = load_checklist(&old.list("Completion/Sums.list")).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    let sums = steps
        .find(|step| step.answer_type == AnswerType::Table)
        .unwrap();
    let lists = list_checklists(&old.root);
    let book = Book::of_lists(lists.iter().map(|(_, list)| list));
    let table = sums.table.as_ref().unwrap();
    let cell = |row: usize| CellId::new(&table.rows[row].id, &table.columns[1].id);
    let typed = |row: usize| {
        let text = &table.rows[row].cells[&table.columns[1].id].text;
        book.typed(&sums.id, &cell(row), text, &NumberStyle::default())
    };
    // With the row that a user added below it.
    let want = [
        "=SUM('LOA-010'!B2:B5)",
        "=SUM('LOA-010'!C2:C5)/B1",
        "='BAN-030'!B3",
        "=IF(B1>10000,\"high\",\"low\")",
    ];
    assert_eq!([typed(0), typed(1), typed(2), typed(3)], want);
}

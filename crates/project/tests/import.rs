// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking items out of a library, with their tags and rules.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, Checklist, Cut, Error, ImportInto, Imported, MarkFile, Need, Pick, Published, RuleWhen,
    StepRule, Version, add_file, add_missing, add_step, create_checklist, create_folder,
    create_library, create_project, cut_rules, docs_dir, duplicate_library, import_items,
    import_library, item_origin, load_checklist, load_project, move_item, note_deleted,
    publish_library, read_library, rename_item, restore_deleted, save_project_tag, set_file_tags,
    set_step_rules, set_step_tags,
};

/// The version `number`.0.0.0.
const fn v(number: u32) -> Version {
    Version::new([number, 0, 0, 0])
}

/// Publishes `root` as the next whole version.
fn publish_next(root: &Path, note: &str, mark: MarkFile<'_>) -> Result<Published, Error> {
    let last = load_project(root)?.state.library.unwrap().version;
    let next = (1..99).map(v).find(|next| *next > last).unwrap();
    publish_library(root, next, note, &me(), mark)
}

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

struct Held {
    dir: tempfile::TempDir,
    library: PathBuf,
    client: PathBuf,
    /// In the library: a checklist with three steps, one with one, and a file.
    bank: PathBuf,
    loans: PathBuf,
    letter: PathBuf,
}

fn steps(list: &Path) -> Vec<arke_project::Step> {
    let list = load_checklist(list).unwrap();
    list.groups
        .into_iter()
        .flat_map(|group| group.steps)
        .collect()
}

fn held() -> Held {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    let docs = docs_dir(&library);
    let cash = create_folder(&library, &docs, "Cash", &me()).unwrap();
    let bank = create_checklist(&library, &cash, "Bank", &me()).unwrap();
    add_step(&bank, None, &me()).unwrap();
    add_step(&bank, None, &me()).unwrap();
    let loans = create_checklist(&library, &docs, "Loans", &me()).unwrap();
    let from = dir.path().join("Letter.txt");
    fs::write(&from, "Dear bank").unwrap();
    let letter = add_file(&library, &cash, &from, &me()).unwrap();
    let client = create_project(dir.path(), "Client", &me()).unwrap().root;
    Held {
        dir,
        library,
        client,
        bank,
        loans,
        letter,
    }
}

fn rule(list: &Path, step: &str, targets: &[&str], tags: &[u64]) {
    let rule = StepRule {
        id: format!("{step}-{}", tags.len() + targets.len()),
        when: RuleWhen::No,
        targets: targets.iter().map(|&id| id.to_owned()).collect(),
        tags: tags.to_vec(),
        cell: None,
        spots: Vec::new(),
    };
    let was = load_checklist(list)
        .unwrap()
        .step(step)
        .unwrap()
        .rules
        .clone();
    let mut rules = was.clone();
    rules.push(rule);
    set_step_rules(list, step, &was, rules, &me()).unwrap();
}

fn make_tag(root: &Path, name: &str, color: u32) -> u64 {
    let state = save_project_tag(root, &me(), None, name, "", color).unwrap();
    state.tags.last().unwrap().id
}

impl Held {
    fn publish(&self) {
        publish_next(&self.library, "", &|_, _| Ok(None)).unwrap();
    }

    fn pick(&self, needs: &[(&Path, Option<&str>)]) -> Pick {
        let stock = read_library(&self.library).unwrap();
        let mut pick = Pick::default();
        for (path, part) in needs {
            pick.add(&stock, &need(path, *part));
        }
        pick
    }

    fn import(&self, pick: &Pick) -> Imported {
        let into = ImportInto::Folder(Path::new(""));
        let done = import_items(&self.client, &self.library, pick, into, &me()).unwrap();
        assert!(done.failed.is_none(), "{:?}", done.failed);
        done
    }

    fn here(&self, path: &Path) -> PathBuf {
        let inner = path.strip_prefix(docs_dir(&self.library)).unwrap();
        docs_dir(&self.client).join(inner)
    }
}

fn need(path: &Path, part: Option<&str>) -> Need {
    Need {
        path: path.to_path_buf(),
        part: part.map(str::to_owned),
    }
}

fn cuts(held: &Held, pick: &Pick, parts_only: bool) -> Vec<(Cut, Vec<Need>)> {
    let stock = read_library(&held.library).unwrap();
    let found = cut_rules(&stock, pick, parts_only).into_iter();
    found.map(|cut| (cut.cut, cut.missing)).collect()
}

#[test]
fn tags_come_with_the_items_that_have_them() {
    let held = held();
    let bank = steps(&held.bank);
    let cash = make_tag(&held.library, "cash", 1);
    let bound = make_tag(&held.library, "Bound", 2);
    make_tag(&held.library, "Unused", 3);
    let unseen = make_tag(&held.library, "Only in a rule", 4);
    set_step_tags(&held.bank, &[(bank[0].id.clone(), vec![cash])], None, &me()).unwrap();
    set_step_tags(
        &held.bank,
        &[(bank[2].id.clone(), vec![bound])],
        None,
        &me(),
    )
    .unwrap();
    set_file_tags(&held.library, &held.letter, &[bound], None, &me()).unwrap();
    rule(&held.bank, &bank[1].id, &[&bank[0].id], &[unseen]);
    // The project has one of that name, in another color.
    make_tag(&held.client, "Other", 7);
    let own = make_tag(&held.client, "Cash", 9);

    held.import(&held.pick(&[
        (&held.bank, Some(&bank[0].id)),
        (&held.bank, Some(&bank[1].id)),
        (&held.letter, None),
    ]));
    let state = load_project(&held.client).unwrap().state;
    let names: Vec<_> = state
        .tags
        .iter()
        .map(|tag| (tag.name.as_str(), tag.color))
        .collect();
    let came = [("Other", 7), ("Cash", 9), ("Bound", 2)];
    assert_eq!(names, [&came[..], &[("Only in a rule", 4)]].concat());
    let here = steps(&held.here(&held.bank));
    assert_eq!(here.len(), 2);
    assert_eq!(here[0].tags, [own]);
    assert_eq!(here[1].rules[0].tags, [state.tags[3].id]);
    assert_eq!(here[1].rules[0].targets, [here[0].id.clone()]);
    assert_ne!(here[0].id, bank[0].id);
    let letter = held.here(&held.letter);
    let key = arke_project::DOCS_DIR.to_owned() + "/Cash/Letter.txt";
    assert!(letter.is_file());
    assert_eq!(state.file_tags[&key], [state.tags[2].id]);
    let guids: BTreeSet<_> = state.tags.iter().map(|tag| tag.guid.clone()).collect();
    assert_eq!(guids.len(), 4, "each has its own permanent id");
}

#[test]
fn rules_follow_the_copies_and_what_would_be_cut_is_said_first() {
    let held = held();
    let bank = steps(&held.bank);
    let loan = steps(&held.loans)[0].id.clone();
    rule(&held.bank, &bank[0].id, &[&bank[1].id, &loan], &[]);
    let one = |list: &Path, id: &str| held.pick(&[(list, Some(id))]);

    // Only what has the rule; only some of what it hides; only what it hides.
    let missing = vec![
        need(&held.bank, Some(&bank[1].id)),
        need(&held.loans, Some(&loan)),
    ];
    assert_eq!(
        cuts(&held, &one(&held.bank, &bank[0].id), false),
        [(Cut::NoTargets, missing)]
    );
    let some = held.pick(&[
        (&held.bank, Some(&bank[0].id)),
        (&held.bank, Some(&bank[1].id)),
    ]);
    let left = vec![need(&held.loans, Some(&loan))];
    assert_eq!(cuts(&held, &some, false), [(Cut::SomeTargets, left)]);
    let source = vec![need(&held.bank, Some(&bank[0].id))];
    assert_eq!(
        cuts(&held, &one(&held.loans, &loan), false),
        [(Cut::NoSource, source)]
    );
    assert_eq!(cuts(&held, &one(&held.bank, &bank[2].id), false), []);

    // Taken as it is, it keeps the target that came.
    held.import(&some);
    let here = steps(&held.here(&held.bank));
    assert_eq!(here[0].rules[0].targets, [here[1].id.clone()]);
    // With nothing left to hide, it does not come.
    held.import(&one(&held.bank, &bank[0].id));
    let again = held.here(&held.bank).with_file_name("Bank 2.list");
    assert!(steps(&again)[0].rules.is_empty());

    // With what it misses, it does, across two checklists.
    let stock = read_library(&held.library).unwrap();
    let mut pick = one(&held.bank, &bank[0].id);
    let found = cut_rules(&stock, &pick, false);
    add_missing(&stock, &mut pick, &found, false);
    assert_eq!(cut_rules(&stock, &pick, false), []);
    let made = held.import(&pick).made;
    let lists: Vec<_> = made.iter().filter(|path| path.is_file()).collect();
    let mut all: Vec<_> = lists.iter().flat_map(|path| steps(path)).collect();
    let rule = all
        .iter()
        .find(|step| !step.rules.is_empty())
        .unwrap()
        .rules[0]
        .clone();
    all.retain(|step| step.rules.is_empty());
    let ids: BTreeSet<_> = all.into_iter().map(|step| step.id).collect();
    assert_eq!(rule.targets.into_iter().collect::<BTreeSet<_>>(), ids);
}

#[test]
fn a_rule_about_a_tag_needs_what_has_the_tag() {
    let held = held();
    let bank = steps(&held.bank);
    let (used, bare) = (
        make_tag(&held.library, "Used", 1),
        make_tag(&held.library, "Bare", 1),
    );
    set_file_tags(&held.library, &held.letter, &[used], None, &me()).unwrap();
    rule(&held.bank, &bank[0].id, &[], &[used]);
    let pick = held.pick(&[(&held.bank, Some(&bank[0].id))]);
    let letter = vec![need(&held.letter, None)];
    assert_eq!(
        cuts(&held, &pick, false),
        [(Cut::NoTargets, letter.clone())]
    );
    // A file can never go into a checklist, so there it is no use to add it.
    let both = held.pick(&[(&held.bank, Some(&bank[0].id)), (&held.letter, None)]);
    assert_eq!(cuts(&held, &both, false), []);
    assert_eq!(cuts(&held, &both, true), [(Cut::NoTargets, letter)]);
    let stock = read_library(&held.library).unwrap();
    let (mut more, found) = (pick.clone(), cut_rules(&stock, &pick, true));
    add_missing(&stock, &mut more, &found, true);
    assert_eq!(more, pick);
    // Nothing has this tag, and something that is gone does not count.
    rule(&held.bank, &bank[1].id, &["gone"], &[bare, 99]);
    rule(&held.bank, &bank[2].id, &["gone"], &[99]);
    assert_eq!(cuts(&held, &Pick::all(&stock), false), []);
}

/// It is for the files that whoever works in the project adds.
#[test]
fn a_tag_that_nothing_in_the_library_has_comes_with_the_rule_about_it() {
    let held = held();
    let bank = steps(&held.bank);
    let bare = make_tag(&held.library, "Bare", 1);
    make_tag(&held.library, "Unused", 2);
    rule(&held.bank, &bank[0].id, &[&bank[1].id], &[bare]);
    // One of two things it hides comes along, and the rule with it.
    let pick = held.pick(&[(&held.bank, Some(&bank[0].id))]);
    let missing = vec![need(&held.bank, Some(&bank[1].id))];
    assert_eq!(cuts(&held, &pick, false), [(Cut::SomeTargets, missing)]);
    held.import(&held.pick(&[(&held.bank, Some(&bank[2].id))]));
    let tags = |root: &Path| load_project(root).unwrap().state.tags;
    assert!(tags(&held.client).is_empty(), "the rule stayed behind");

    let made = create_project(held.dir.path(), "Fresh", &me())
        .unwrap()
        .root;
    import_library(&made, held.dir.path(), "Audit", &me()).unwrap();
    let names: Vec<_> = tags(&made).into_iter().map(|tag| tag.name).collect();
    assert_eq!(names, ["Bare"]);
    let inner = held.bank.strip_prefix(docs_dir(&held.library)).unwrap();
    let here = steps(&docs_dir(&made).join(inner));
    assert_eq!(here[0].rules[0].tags, [tags(&made)[0].id]);
}

#[test]
fn what_came_says_which_version_of_what_it_is() {
    let held = held();
    // Not published yet: a checklist and its steps have their ids, a file has none.
    held.import(&held.pick(&[(&held.loans, None), (&held.letter, None)]));
    let list = load_checklist(&held.here(&held.loans)).unwrap();
    let mother = load_checklist(&held.loans).unwrap();
    let is = list.library.unwrap();
    assert_eq!((is.id.as_str(), is.version), (mother.id.as_str(), v(0)));
    assert_eq!(item_origin(&held.here(&held.letter)), None);

    held.publish();
    held.publish_change();
    held.import(&held.pick(&[(&held.bank, None), (&held.letter, None)]));
    let bank = load_checklist(&held.here(&held.bank)).unwrap();
    let mother = load_checklist(&held.bank).unwrap();
    let is = bank.library.clone().unwrap();
    assert_eq!(is.version, v(2));
    let versions = |list: &Checklist, is: &arke_project::ListVersion| -> Vec<(String, Version)> {
        let steps = list.groups.iter().flat_map(|group| &group.steps);
        let part = |id: &String| (is.parts[id].id.clone(), is.parts[id].version);
        steps.map(|step| part(&step.id)).collect()
    };
    let ids: Vec<_> = mother.groups[0]
        .steps
        .iter()
        .map(|step| step.id.clone())
        .collect();
    let expected: Vec<_> = ids.into_iter().zip([v(1), v(1), v(1), v(2)]).collect();
    assert_eq!(versions(&bank, &is), expected);
    let base = held
        .client
        .join(".slide-data/origins")
        .join(is.base + ".json");
    assert!(fs::read_to_string(base).unwrap().contains(&mother.id));

    let letter = held.here(&held.letter).with_file_name("Letter 2.txt");
    let (name, origin) = item_origin(&letter).unwrap();
    assert_eq!((name.as_str(), origin.version), ("Audit", v(1)));
    let state = load_project(&held.client).unwrap().state;
    let library = state.origins.libraries.values().next().unwrap();
    assert_eq!(
        library.version,
        v(0),
        "the news since the first import are still open"
    );

    // Into a checklist, each group says so, and the answers of the others stay.
    let dest = held.here(&held.loans);
    let pick = held.pick(&[(&held.bank, None)]);
    let into = ImportInto::Checklist(&dest);
    let done = import_items(&held.client, &held.library, &pick, into, &me()).unwrap();
    let list = done.list.unwrap();
    assert_eq!(list, load_checklist(&dest).unwrap());
    assert_eq!((list.groups.len(), list.taken.len()), (2, 1));
    assert!(list.taken[0].parts.contains_key(&list.groups[1].id));

    // A copy in the project is an item of its own.
    let copied = arke_project::copy_item(&held.client, &dest, dest.parent().unwrap(), &me());
    let copy = load_checklist(&copied.unwrap()).unwrap();
    assert!(copy.library.is_none() && copy.taken.is_empty());
}

impl Held {
    fn publish_change(&self) {
        add_step(&self.bank, None, &me()).unwrap();
        self.publish();
    }
}

#[test]
fn the_origin_of_a_file_follows_it() {
    let held = held();
    held.publish();
    held.import(&held.pick(&[(&held.letter, None)]));
    let docs = docs_dir(&held.client);
    let here = held.here(&held.letter);
    let is = item_origin(&here).unwrap();
    let here = rename_item(&held.client, &here, "Note.txt", &me()).unwrap();
    let here = move_item(&held.client, &here, &docs, &me()).unwrap();
    assert_eq!(item_origin(&here), Some(is.clone()));
    let bytes = fs::read(&here).unwrap();
    fs::remove_file(&here).unwrap();
    let marks = note_deleted(&held.client, &here, &me()).unwrap();
    assert_eq!(item_origin(&here), None);
    fs::write(&here, bytes).unwrap();
    restore_deleted(&held.client, &marks, &me()).unwrap();
    assert_eq!(item_origin(&here), Some(is));
}

#[test]
fn folders_are_shared_and_files_never_replaced() {
    let held = held();
    held.publish();
    let docs = docs_dir(&held.client);
    // Windows takes it for the library's folder.
    let own = if cfg!(windows) { "cash" } else { "Cash" };
    let folder = create_folder(&held.client, &docs, own, &me()).unwrap();
    fs::write(folder.join("Letter.txt"), "Mine").unwrap();
    let tag = make_tag(&held.library, "Post", 1);
    set_file_tags(&held.library, &held.letter, &[tag], None, &me()).unwrap();
    held.import(&held.pick(&[(&held.letter, None)]));
    assert_eq!(
        fs::read_to_string(folder.join("Letter.txt")).unwrap(),
        "Mine"
    );
    let came = folder.join("Letter 2.txt");
    assert_eq!(fs::read_to_string(&came).unwrap(), "Dear bank");
    assert!(item_origin(&came).is_some());
    let state = load_project(&held.client).unwrap().state;
    let key = format!("{}/{own}/Letter 2.txt", arke_project::DOCS_DIR);
    assert!(state.file_tags.contains_key(&key));
    assert!(state.origins.items.contains_key(&key));
}

#[test]
fn an_import_that_is_refused_leaves_nothing_behind() {
    let held = held();
    let bank = steps(&held.bank);
    let tag = make_tag(&held.library, "Post", 1);
    set_step_tags(&held.bank, &[(bank[0].id.clone(), vec![tag])], None, &me()).unwrap();
    let pick = held.pick(&[(&held.bank, None)]);
    let docs = docs_dir(&held.client);
    let dest = create_checklist(&held.client, &docs, "Signed", &me()).unwrap();
    let lock = held.client.join(".slide-data/project.json");
    let before = fs::read_to_string(&lock).unwrap();
    let other = Actor {
        account: "eleni".into(),
        name: "Eleni".into(),
        initials: "EL".into(),
    };
    for into in [ImportInto::Checklist(&dest), ImportInto::Folder(&docs)] {
        assert!(import_items(&held.client, &held.library, &pick, into, &other).is_err());
    }
    let nothing = import_items(
        &held.client,
        &held.library,
        &Pick::default(),
        ImportInto::Folder(&docs),
        &me(),
    );
    assert!(matches!(nothing, Err(Error::EmptyLibrary(_))));
    assert_eq!(fs::read_to_string(&lock).unwrap(), before);
}

#[test]
fn a_damaged_checklist_and_a_client_s_project_stay_behind() {
    let held = held();
    let plain = held.dir.path().join("Shelf").join("Old");
    fs::create_dir_all(&plain).unwrap();
    fs::copy(&held.bank, plain.join("Bank.list")).unwrap();
    fs::write(plain.join("Broken.list"), "{").unwrap();
    create_project(&plain, "Someone", &me()).unwrap();
    let stock = read_library(&plain).unwrap();
    assert_eq!((stock.lists.len(), stock.unread.len()), (1, 1));
    assert_eq!(Pick::all(&stock).items, BTreeSet::new());
    let shelf = held.dir.path().join("Shelf");
    let docs = docs_dir(&held.client);
    let left = import_library(&held.client, &shelf, "Old", &me()).unwrap();
    assert_eq!(left.unread, [shelf.join("Old").join("Broken.list")]);
    assert!(docs.join("Bank.list").is_file() && !docs.join("Broken.list").exists());
    let list = load_checklist(&docs.join("Bank.list")).unwrap();
    assert!(list.library.is_none(), "a plain folder has no versions");
    assert!(load_project(&held.client).unwrap().state.origins.is_empty());
}

#[test]
fn one_library_can_take_from_another() {
    let held = held();
    let tag = make_tag(&held.library, "Post", 1);
    set_file_tags(&held.library, &held.letter, &[tag], None, &me()).unwrap();
    held.publish();
    let copy = duplicate_library(&held.library, "Copy", &me()).unwrap();
    let guid = |root: &Path| load_project(root).unwrap().state.tags[0].guid.clone();
    assert_ne!(guid(&copy), guid(&held.library));
    let other = create_library(held.dir.path(), "Tax", &me()).unwrap();
    import_library(&other, held.dir.path(), "Audit", &me()).unwrap();
    let state = load_project(&other).unwrap().state;
    assert!(state.origins.is_empty());
    assert_ne!(state.tags[0].guid, guid(&held.library));
    let bank = docs_dir(&other).join("Cash").join("Bank.list");
    assert!(load_checklist(&bank).unwrap().library.is_none());
    publish_next(&other, "", &|_, _| Ok(None)).unwrap();
    assert_eq!(
        load_checklist(&bank).unwrap().library.unwrap().version,
        v(1)
    );
}

#[test]
fn ticking_follows_what_is_in_a_group() {
    let held = held();
    let stock = read_library(&held.library).unwrap();
    let list = load_checklist(&held.bank).unwrap();
    let group = need(&held.bank, Some(&list.groups[0].id));
    let step = |ix: usize| need(&held.bank, Some(&list.groups[0].steps[ix].id));
    let mut pick = Pick::default();
    pick.add(&stock, &step(0));
    assert!(pick.holds(&group) && !pick.holds(&step(1)));
    pick.add(&stock, &group);
    assert!(pick.holds(&step(2)));
    for ix in 0..3 {
        assert!(pick.holds(&group));
        pick.remove(&stock, &step(ix));
    }
    assert!(pick.is_empty());
}

#[test]
fn a_checklist_leaves_behind_what_it_took_from_another_library() {
    let dir = tempfile::tempdir().unwrap();
    let me = me();
    let first = create_library(dir.path(), "First", &me).unwrap();
    create_checklist(&first, &docs_dir(&first), "Bank", &me).unwrap();
    let client = create_project(dir.path(), "Client", &me).unwrap().root;
    let plan = create_checklist(&client, &docs_dir(&client), "Plan", &me).unwrap();
    let pick = Pick::all(&read_library(&first).unwrap());
    import_items(&client, &first, &pick, ImportInto::Checklist(&plan), &me).unwrap();
    assert_eq!(load_checklist(&plan).unwrap().taken.len(), 1);
    let second = dir.path().join("Second");
    fs::create_dir(&second).unwrap();
    fs::copy(&plan, second.join("Plan.list")).unwrap();
    let other = create_project(dir.path(), "Other", &me).unwrap().root;
    let pick = Pick::all(&read_library(&second).unwrap());
    let into = docs_dir(&other);
    import_items(&other, &second, &pick, ImportInto::Folder(&into), &me).unwrap();
    assert!(
        load_checklist(&into.join("Plan.list"))
            .unwrap()
            .taken
            .is_empty()
    );
}

#[test]
fn a_tag_on_a_deleted_file_cuts_no_rule() {
    let dir = tempfile::tempdir().unwrap();
    let me = me();
    let library = create_library(dir.path(), "Audit", &me).unwrap();
    let docs = docs_dir(&library);
    let list = create_checklist(&library, &docs, "Bank", &me).unwrap();
    let from = dir.path().join("Letter.txt");
    fs::write(&from, "Dear bank").unwrap();
    let letter = add_file(&library, &docs, &from, &me).unwrap();
    let state = save_project_tag(&library, &me, None, "Risk", "", 1).unwrap();
    let tag = state.tags[0].id;
    set_file_tags(&library, &letter, &[tag], None, &me).unwrap();
    let step = load_checklist(&list).unwrap().groups[0].steps[0].clone();
    let rule = StepRule {
        id: "rule".into(),
        when: RuleWhen::No,
        targets: Vec::new(),
        tags: vec![tag],
        cell: None,
        spots: Vec::new(),
    };
    set_step_rules(&list, &step.id, &[], vec![rule], &me).unwrap();
    fs::remove_file(&letter).unwrap();
    let stock = read_library(&library).unwrap();
    let cuts = cut_rules(&stock, &Pick::all(&stock), false);
    assert!(cuts.iter().all(|cut| cut.missing.is_empty()), "{cuts:?}");
}

#[test]
fn a_library_checklist_that_cannot_be_read_is_named_and_the_rest_comes() {
    let held = held();
    fs::write(&held.loans, "{ broken").unwrap();
    let project = create_project(held.dir.path(), "Fresh", &me()).unwrap();
    let left = import_library(&project.root, held.dir.path(), "Audit", &me()).unwrap();
    assert_eq!(left.unread, std::slice::from_ref(&held.loans));
    assert!(left.failed.is_none());
    let inner = held.bank.strip_prefix(docs_dir(&held.library)).unwrap();
    assert!(docs_dir(&project.root).join(inner).exists());
}

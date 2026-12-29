// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking over what is new in the library a project was made from.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AnswerType, AnswerValue, CellId, ChangeKind, Checklist, Error, Field, Held, ItemNews,
    LibraryNews, MarkFile, Picks, Published, Renumber, Role, RuleIssue, RuleWhen, Step, StepPatch,
    StepRule, TableEdit, TableEntries, Take, Updated, Version, add_file, add_group, add_step,
    apply_update, create_checklist, create_folder, create_library, create_project, delete_item,
    delete_steps, docs_dir, duplicate_library, edit_table, import_library, item_origin,
    library_news, link_by_name, load_checklist, load_project, move_step, place_step,
    preview_update, publish_library, rename_item, renumber_steps, save_answers, save_project_tag,
    set_file_tags, set_signoff, set_step_rules, set_step_tags, set_table, unlock_checklist,
    update_step,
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

struct World {
    dir: tempfile::TempDir,
    library: PathBuf,
    client: PathBuf,
    /// The library's: a checklist with three steps and a file.
    bank: PathBuf,
    letter: PathBuf,
}

fn steps(list: &Path) -> Vec<Step> {
    let groups = load_checklist(list).unwrap().groups;
    groups.into_iter().flat_map(|group| group.steps).collect()
}

fn texts(list: &Path) -> Vec<String> {
    steps(list).into_iter().map(|step| step.text).collect()
}

fn say(list: &Path, at: usize, text: &str) {
    let step = &steps(list)[at];
    update_step(list, &step.id, &step.code, text, step.answer_type, &me()).unwrap();
}

fn kind(list: &Path, at: usize, answer: AnswerType) {
    let step = &steps(list)[at];
    update_step(list, &step.id, &step.code, &step.text, answer, &me()).unwrap();
}

fn answer(list: &Path, at: usize, value: Option<AnswerValue>, comment: &str, complete: bool) {
    let step = &steps(list)[at];
    let patch = StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value,
        comment: comment.into(),
        complete,
    };
    save_answers(list, &[patch], &me()).unwrap();
}

#[expect(clippy::unnecessary_wraps, reason = "it is what a patch takes")]
fn yes() -> Option<AnswerValue> {
    Some(AnswerValue::Choice("yes".into()))
}

fn hide(list: &Path, at: usize, when: RuleWhen, targets: &[usize]) {
    let steps = steps(list);
    let mut rules = steps[at].rules.clone();
    rules.push(StepRule {
        id: format!("rule-{}-{}", steps[at].id, rules.len()),
        when,
        targets: targets.iter().map(|&at| steps[at].id.clone()).collect(),
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    });
    set_step_rules(list, &steps[at].id, &steps[at].rules, rules, &me()).unwrap();
}

fn publish(library: &Path) {
    publish_next(library, "", &|_, _| Ok(None)).unwrap();
}

/// A library of version 1, and a project made from it.
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    let docs = docs_dir(&library);
    let cash = create_folder(&library, &docs, "Cash", &me()).unwrap();
    let bank = create_checklist(&library, &cash, "Bank", &me()).unwrap();
    add_step(&bank, None, &me()).unwrap();
    add_step(&bank, None, &me()).unwrap();
    for (at, text) in ["One", "Two", "Three"].into_iter().enumerate() {
        let code = format!("B{at}");
        let id = &steps(&bank)[at].id;
        update_step(&bank, id, &code, text, AnswerType::YesNo, &me()).unwrap();
    }
    let from = dir.path().join("Letter.txt");
    fs::write(&from, "Dear bank").unwrap();
    let letter = add_file(&library, &cash, &from, &me()).unwrap();
    publish(&library);
    let client = create_project(dir.path(), "Client", &me()).unwrap().root;
    import_library(&client, dir.path(), "Audit", &me()).unwrap();
    World {
        dir,
        library,
        client,
        bank,
        letter,
    }
}

/// Picks everything that can be taken.
fn all(news: &LibraryNews, take: Take) -> Picks {
    let mut picks = Picks::new();
    for item in news.items.iter().filter(|item| item.held.is_none()) {
        if item.itself() {
            picks.insert(item.key.clone(), take);
        }
        for part in item.parts.iter().filter(|part| part.offers()) {
            picks.insert(part.key.clone(), take);
        }
    }
    picks
}

impl World {
    fn publish(&self) {
        publish(&self.library);
    }

    fn here(&self, path: &Path) -> PathBuf {
        let inner = path.strip_prefix(docs_dir(&self.library)).unwrap();
        docs_dir(&self.client).join(inner)
    }

    fn all_news(&self) -> Vec<LibraryNews> {
        library_news(&self.client, self.dir.path()).unwrap()
    }

    fn news(&self) -> LibraryNews {
        let mut news = self.all_news();
        assert_eq!(news.len(), 1);
        news.remove(0)
    }

    fn issues(&self, news: &LibraryNews, picks: &Picks) -> Vec<RuleIssue> {
        let done = preview_update(&self.client, self.dir.path(), &news.id, picks);
        done.unwrap().issues
    }

    fn apply(&self, news: &LibraryNews, picks: &Picks) -> Updated {
        let folder = self.dir.path();
        let agreed = preview_update(&self.client, folder, &news.id, picks)
            .unwrap()
            .agreed;
        apply_update(&self.client, folder, &news.id, picks, &agreed, &me()).unwrap()
    }

    fn take_all(&self, take: Take) -> Updated {
        let news = self.news();
        self.apply(&news, &all(&news, take))
    }
}

fn item<'a>(news: &'a LibraryNews, name: &str) -> &'a ItemNews {
    let found = news.items.iter().find(|item| item.path.ends_with(name));
    found.unwrap_or_else(|| panic!("no {name} in {:?}", news.items))
}

fn mine(list: &Path) -> Checklist {
    load_checklist(list).unwrap()
}

#[test]
fn only_a_newer_version_of_the_same_library_is_news() {
    let world = world();
    assert!(world.all_news().is_empty(), "the same version");
    say(&world.bank, 0, "First");
    assert!(world.all_news().is_empty(), "not published yet");
    let copy = duplicate_library(&world.library, "Mine", &me()).unwrap();
    publish(&copy);
    say(&docs_dir(&copy).join("Cash").join("Bank.list"), 1, "Second");
    publish(&copy);
    assert!(world.all_news().is_empty(), "another library");
    world.publish();
    let news = world.news();
    assert_eq!((news.from, news.to, news.releases.len()), (v(1), v(2), 2));
    assert_eq!(news.items.len(), 1);
    let part = &item(&news, "Bank.list").parts[0];
    assert_eq!((part.from, part.to), (Some(v(1)), v(2)));
    assert_eq!(part.fields[0].field, Field::Text);
    assert!(!part.fields[0].conflict);
}

#[test]
fn everything_new_comes_and_what_is_here_stays() {
    let world = world();
    let here = world.here(&world.bank);
    answer(&here, 0, yes(), "Seen", false);
    add_step(&here, None, &me()).unwrap();
    say(&here, 3, "Own");
    say(&world.bank, 0, "First");
    add_step(&world.bank, None, &me()).unwrap();
    say(&world.bank, 3, "Four");
    fs::write(&world.letter, "Dear Bank").unwrap();
    let docs = docs_dir(&world.library);
    let tax = create_folder(&world.library, &docs, "Tax", &me()).unwrap();
    create_checklist(&world.library, &tax, "Vat", &me()).unwrap();
    world.publish();

    let done = world.take_all(Take::Merge);
    assert_eq!((done.added, done.changed), (3, 2), "{done:?}");
    assert_eq!(texts(&here), ["First", "Two", "Three", "Four", "Own"]);
    let first = &steps(&here)[0].answer;
    assert_eq!((&first.value, first.comment.as_str()), (&yes(), "Seen"));
    assert_eq!(
        fs::read_to_string(world.here(&world.letter)).unwrap(),
        "Dear Bank"
    );
    let vat = docs_dir(&world.client).join("Tax").join("Vat.list");
    assert_eq!(mine(&vat).library.unwrap().version, v(2));
    assert_eq!(mine(&here).library.unwrap().version, v(2));
    assert_eq!(
        item_origin(&world.here(&world.letter)).unwrap().1.version,
        v(2)
    );
    assert!(world.all_news().is_empty());

    // And the next one goes on from there.
    say(&world.bank, 3, "Fourth");
    world.publish();
    assert_eq!(world.news().items.len(), 1);
    world.take_all(Take::Merge);
    assert_eq!(texts(&here), ["First", "Two", "Three", "Fourth", "Own"]);
}

#[test]
fn what_both_changed_is_asked_about() {
    for (take, text) in [(Take::Merge, "Mine"), (Take::Library, "Theirs")] {
        let world = world();
        let here = world.here(&world.bank);
        say(&here, 0, "Mine");
        say(&world.bank, 0, "Theirs");
        fs::write(world.here(&world.letter), "Mine").unwrap();
        fs::write(&world.letter, "Theirs").unwrap();
        world.publish();
        let news = world.news();
        assert!(item(&news, "Bank.list").parts[0].fields[0].conflict);
        assert!(item(&news, "Letter.txt").fields[0].conflict);
        world.apply(&news, &all(&news, take));
        assert_eq!(texts(&here)[0], text);
        let letter = world.here(&world.letter);
        assert_eq!(fs::read_to_string(&letter).unwrap(), "Mine");
        let files = fs::read_dir(letter.parent().unwrap()).unwrap().count();
        assert_eq!(files, if take == Take::Merge { 2 } else { 3 });
        assert!(world.all_news().is_empty(), "decided on");
    }
}

#[test]
fn what_is_done_or_signed_waits() {
    let world = world();
    let here = world.here(&world.bank);
    answer(&here, 0, yes(), "", true);
    say(&world.bank, 0, "First");
    say(&world.bank, 1, "Second");
    world.publish();
    let news = world.news();
    let parts = &item(&news, "Bank.list").parts;
    assert_eq!((parts[0].held, parts[1].held), (Some(Held::Complete), None));
    let mut picks = all(&news, Take::Merge);
    // Even if it is asked for.
    picks.insert(parts[0].key.clone(), Take::Library);
    world.apply(&news, &picks);
    assert_eq!(texts(&here), ["One", "Second", "Three"]);
    assert!(world.all_news().is_empty(), "nothing can be taken now");
    answer(&here, 0, yes(), "", false);
    assert_eq!(world.news().items[0].parts.len(), 1);

    set_signoff(&world.client, &here, &me(), Role::Preparer, true).unwrap();
    assert!(world.all_news().is_empty());
    unlock_checklist(&here, "", &me()).unwrap();
    world.take_all(Take::Merge);
    assert_eq!(texts(&here), ["First", "Second", "Three"]);
}

#[test]
fn an_answer_that_does_not_fit_keeps_its_kind() {
    let world = world();
    let here = world.here(&world.bank);
    answer(&here, 0, yes(), "", false);
    kind(&world.bank, 0, AnswerType::Text);
    kind(&world.bank, 1, AnswerType::Text);
    say(&world.bank, 0, "First");
    world.publish();
    let news = world.news();
    let fields = &item(&news, "Bank.list").parts[0].fields;
    assert!(
        fields
            .iter()
            .any(|news| news.field == Field::Answer && news.held)
    );
    world.apply(&news, &all(&news, Take::Library));
    let now = steps(&here);
    assert_eq!(
        (now[0].text.as_str(), now[0].answer_type),
        ("First", AnswerType::YesNo)
    );
    assert_eq!(now[0].answer.value, yes());
    assert_eq!(now[1].answer_type, AnswerType::Text);
    assert!(world.all_news().is_empty());
    answer(&here, 0, None, "", false);
    world.take_all(Take::Merge);
    assert_eq!(steps(&here)[0].answer_type, AnswerType::Text);
}

#[test]
fn what_is_not_taken_stays_on_offer_and_what_was_deleted_stays_gone() {
    let world = world();
    let here = world.here(&world.bank);
    delete_steps(&here, &[steps(&here)[2].id.clone()], &me()).unwrap();
    say(&world.bank, 0, "First");
    say(&world.bank, 1, "Second");
    say(&world.bank, 2, "Third");
    world.publish();
    let news = world.news();
    let parts = &item(&news, "Bank.list").parts;
    assert_eq!(parts.len(), 2);
    world.apply(&news, &[(parts[1].key.clone(), Take::Merge)].into());
    assert_eq!(texts(&here), ["One", "Second"]);
    assert_eq!(world.news().items[0].parts.len(), 1);
    assert_eq!(mine(&here).library.unwrap().version, v(1));
    world.take_all(Take::Merge);
    assert_eq!(texts(&here), ["First", "Second"]);
    assert_eq!(mine(&here).library.unwrap().version, v(2));
}

#[test]
fn what_the_library_dropped_goes_only_if_nothing_was_done_with_it() {
    let world = world();
    let here = world.here(&world.bank);
    answer(&here, 1, None, "Look here", false);
    let drop: Vec<String> = steps(&world.bank)[1..]
        .iter()
        .map(|s| s.id.clone())
        .collect();
    delete_steps(&world.bank, &drop, &me()).unwrap();
    delete_item(&world.library, &world.letter, &me()).unwrap();
    world.publish();
    let news = world.news();
    let parts = &item(&news, "Bank.list").parts;
    assert!(parts.iter().all(|part| part.change == ChangeKind::Removed));
    assert_eq!((parts[0].held, parts[1].held), (Some(Held::Worked), None));
    let done = world.apply(&news, &all(&news, Take::Merge));
    assert_eq!(texts(&here), ["One", "Two"]);
    assert_eq!(done.to_delete, [world.here(&world.letter)]);
    assert!(done.to_delete[0].exists(), "the caller deletes it");
    assert!(world.all_news().is_empty());
}

#[test]
fn a_changed_file_that_the_library_dropped_stays() {
    let world = world();
    fs::write(world.here(&world.letter), "Mine").unwrap();
    delete_item(&world.library, &world.letter, &me()).unwrap();
    say(&world.bank, 0, "First");
    world.publish();
    let news = world.news();
    assert_eq!(item(&news, "Letter.txt").held, Some(Held::Worked));
    assert!(world.take_all(Take::Library).to_delete.is_empty());
}

#[test]
fn a_new_order_comes_with_the_own_steps_in_place() {
    let world = world();
    let here = world.here(&world.bank);
    add_step(&here, None, &me()).unwrap();
    say(&here, 3, "Own");
    let own = steps(&here)[3].id.clone();
    move_step(&here, &own, -1, &me()).unwrap();
    move_step(&here, &own, -1, &me()).unwrap();
    let last = steps(&world.bank)[2].id.clone();
    move_step(&world.bank, &last, -1, &me()).unwrap();
    move_step(&world.bank, &last, -1, &me()).unwrap();
    world.publish();
    let news = world.news();
    assert_eq!(item(&news, "Bank.list").fields[0].field, Field::Order);
    world.take_all(Take::Merge);
    assert_eq!(texts(&here), ["Three", "One", "Own", "Two"]);
}

#[test]
fn a_new_group_comes_with_its_rules_and_tags() {
    let world = world();
    let here = world.here(&world.bank);
    let tag = |root: &Path, name: &str| {
        let state = save_project_tag(root, &me(), None, name, "", 1).unwrap();
        state.tags.last().unwrap().id
    };
    let own = tag(&world.client, "Own");
    set_step_tags(
        &here,
        &[(steps(&here)[0].id.clone(), vec![own])],
        None,
        &me(),
    )
    .unwrap();
    let late = tag(&world.library, "Late");
    let first = steps(&world.bank)[0].id.clone();
    set_step_tags(&world.bank, &[(first, vec![late])], None, &me()).unwrap();
    set_file_tags(&world.library, &world.letter, &[late], None, &me()).unwrap();
    add_group(&world.bank, "More", &me()).unwrap();
    say(&world.bank, 3, "Four");
    hide(&world.bank, 0, RuleWhen::No, &[3]);
    world.publish();
    world.take_all(Take::Merge);
    let now = steps(&here);
    assert_eq!(now[3].text, "Four");
    assert_eq!(now[0].rules[0].targets, [now[3].id.clone()]);
    let state = load_project(&world.client).unwrap().state;
    let late = state.tags.iter().find(|tag| tag.name == "Late").unwrap().id;
    assert_eq!(now[0].tags, [own, late]);
    let key = ".slide-docs/Cash/Letter.txt";
    assert_eq!(state.file_tags[key], [late]);
    assert!(world.all_news().is_empty());
}

#[test]
fn rules_that_would_go_in_a_circle_are_said_first() {
    let world = world();
    let here = world.here(&world.bank);
    hide(&here, 0, RuleWhen::Yes, &[1]);
    hide(&world.bank, 1, RuleWhen::Yes, &[0]);
    world.publish();
    let news = world.news();
    let picks = all(&news, Take::Merge);
    let issues = world.issues(&news, &picks);
    let [RuleIssue::Circle(links)] = issues.as_slice() else {
        panic!("{issues:?}");
    };
    assert_eq!(links.len(), 2);
    assert_eq!(steps(&here)[1].rules.len(), 0, "only looked at");
    world.apply(&news, &picks);
    assert_eq!(steps(&here)[1].rules.len(), 1);

    // One that is there already is no news.
    say(&world.bank, 2, "Third");
    world.publish();
    let news = world.news();
    assert_eq!(world.issues(&news, &all(&news, Take::Merge)), []);
}

#[test]
fn rules_at_odds_are_said_first() {
    let world = world();
    let here = world.here(&world.bank);
    // About something that goes.
    hide(&here, 0, RuleWhen::Yes, &[2]);
    // With the library's, one that hides for good.
    hide(&here, 1, RuleWhen::Complete, &[0]);
    hide(&world.bank, 1, RuleWhen::Incomplete, &[0]);
    // One that the new kind of answer never meets.
    let step = steps(&world.bank)[2].id.clone();
    delete_steps(&world.bank, &[step], &me()).unwrap();
    kind(&world.bank, 0, AnswerType::Completion);
    world.publish();
    let news = world.news();
    let issues = world.issues(&news, &all(&news, Take::Merge));
    let has = |found: &dyn Fn(&RuleIssue) -> bool| issues.iter().filter(|x| found(x)).count();
    assert_eq!(has(&|x| matches!(x, RuleIssue::Never(_))), 1, "{issues:?}");
    assert_eq!(
        has(&|x| matches!(x, RuleIssue::Opposed { .. })),
        1,
        "{issues:?}"
    );
    let gone = |x: &RuleIssue| matches!(x, RuleIssue::Gone { targets, .. } if targets.len() == 1 && targets[0].ends_with("Three"));
    assert_eq!(has(&gone), 1, "{issues:?}");
}

#[test]
fn a_rule_that_both_changed_is_kept_once() {
    for take in [Take::Merge, Take::Library] {
        let world = world();
        hide(&world.bank, 0, RuleWhen::Yes, &[1]);
        world.publish();
        world.take_all(Take::Merge);
        let here = world.here(&world.bank);
        let change = |list: &Path, targets: &[usize]| {
            let steps = steps(list);
            let mut rules = steps[0].rules.clone();
            rules[0].targets = targets.iter().map(|&at| steps[at].id.clone()).collect();
            set_step_rules(list, &steps[0].id, &steps[0].rules, rules, &me()).unwrap();
        };
        change(&here, &[2]);
        change(&world.bank, &[1, 2]);
        world.publish();
        let news = world.news();
        let picks = all(&news, take);
        let issues = world.issues(&news, &picks);
        assert!(
            matches!(issues.as_slice(), [RuleIssue::BothChanged { .. }]),
            "{issues:?}"
        );
        world.apply(&news, &picks);
        let rules = &steps(&here)[0].rules;
        assert_eq!(rules.len(), 1);
        let count = if take == Take::Merge { 1 } else { 2 };
        assert_eq!(rules[0].targets.len(), count);
        assert!(world.all_news().is_empty());
    }
}

#[test]
fn only_what_was_shown_is_done() {
    let world = world();
    let here = world.here(&world.bank);
    say(&world.bank, 0, "First");
    add_step(&world.bank, None, &me()).unwrap();
    world.publish();
    let news = world.news();
    let picks = all(&news, Take::Merge);
    let folder = world.dir.path();
    let look = || {
        preview_update(&world.client, folder, &news.id, &picks)
            .unwrap()
            .agreed
    };
    let agreed = look();
    answer(&here, 1, yes(), "", false);
    assert_eq!(agreed, look(), "an answer changes nothing");
    say(&here, 0, "Mine");
    let before = fs::read(&here).unwrap();
    let done = apply_update(&world.client, folder, &news.id, &picks, &agreed, &me());
    assert!(matches!(done, Err(Error::UpdateChanged)));
    assert_eq!(fs::read(&here).unwrap(), before);
}

#[test]
fn renamed_and_moved_items_are_still_found() {
    let world = world();
    let here = world.here(&world.bank);
    let list = rename_item(&world.client, &here, "Banks", &me()).unwrap();
    let letter = world.here(&world.letter);
    let letter = rename_item(&world.client, &letter, "Post.txt", &me()).unwrap();
    say(&world.bank, 0, "First");
    fs::write(&world.letter, "Dear Bank").unwrap();
    world.publish();
    world.take_all(Take::Merge);
    assert_eq!(texts(&list)[0], "First");
    assert_eq!(mine(&list).title, "Banks");
    assert_eq!(fs::read_to_string(letter).unwrap(), "Dear Bank");
}

/// New steps of the project go on with the codes that the library gave its own.
#[test]
fn codes_the_library_renumbered_come_with_their_beginning() {
    let world = world();
    let here = world.here(&world.bank);
    renumber_steps(&world.bank, "AR", Renumber::All, &me()).unwrap();
    world.publish();
    world.take_all(Take::Merge);
    add_step(&here, None, &me()).unwrap();
    let codes: Vec<String> = steps(&here).into_iter().map(|step| step.code).collect();
    assert_eq!(codes, ["AR-001", "AR-002", "AR-003", "AR-004"]);
}

#[test]
fn an_older_project_is_matched_by_name_once() {
    let world = world();
    let here = world.here(&world.bank);
    // As Slide 0.15 made it.
    let mut list = mine(&here);
    list.library = None;
    fs::write(&here, serde_json::to_vec(&list).unwrap()).unwrap();
    let at = world.client.join(".slide-data").join("project.json");
    let mut state = load_project(&world.client).unwrap().state;
    state.origins = arke_project::Origins::default();
    state.notes_origins = false;
    fs::write(&at, serde_json::to_vec(&state).unwrap()).unwrap();
    answer(&here, 0, yes(), "Seen", false);
    say(&world.bank, 0, "First");
    world.publish();

    let news = world.news();
    let id = mine(&world.bank).id;
    assert_eq!(news.matches, [(here.clone(), id)]);
    let folder = world.dir.path();
    let refused = [here.clone()];
    let refuse = |pairs: &[(PathBuf, String)], refused: &[PathBuf]| {
        link_by_name(&world.client, folder, &news.id, pairs, refused, &me()).unwrap();
    };
    refuse(&[], &refused);
    assert!(world.all_news().is_empty(), "asked once");
    refuse(&news.matches, &[]);
    let news = world.news();
    assert!(news.matches.is_empty());
    let parts = &item(&news, "Bank.list").parts;
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert!(parts[0].fields[0].conflict, "nobody knows who changed it");
    world.apply(&news, &all(&news, Take::Library));
    assert_eq!(texts(&here), ["First", "Two", "Three"]);
    assert_eq!(steps(&here)[0].answer.comment, "Seen");
    assert!(world.all_news().is_empty());
}

fn tag(root: &Path, id: Option<u64>, name: &str) -> u64 {
    let state = save_project_tag(root, &me(), id, name, "", 1).unwrap();
    state.tags.iter().find(|tag| tag.name == name).unwrap().id
}

#[test]
fn a_tag_that_only_a_new_rule_names_comes_with_it() {
    let world = world();
    let bare = tag(&world.library, None, "Bare");
    tag(&world.library, None, "Unused");
    let about = |list: &Path| {
        let step = &steps(list)[0];
        let rule = StepRule {
            id: format!("rule-{}", step.id),
            when: RuleWhen::No,
            targets: Vec::new(),
            tags: vec![bare],
            cell: None,
            spots: Vec::new(),
        };
        set_step_rules(list, &step.id, &step.rules, vec![rule], &me()).unwrap();
    };
    about(&world.bank);
    let cash = world.bank.parent().unwrap();
    let new = create_checklist(&world.library, cash, "New", &me()).unwrap();
    about(&new);
    world.publish();
    world.take_all(Take::Merge);
    let tags = load_project(&world.client).unwrap().state.tags;
    let names: Vec<_> = tags.iter().map(|tag| tag.name.as_str()).collect();
    assert_eq!(names, ["Bare"]);
    for list in [&world.bank, &new] {
        let rules = &steps(&world.here(list))[0].rules;
        assert_eq!(rules[0].tags, [tags[0].id]);
    }
    assert!(world.all_news().is_empty());
}

#[test]
fn the_projects_own_order_stays_when_only_the_tags_change() {
    let world = world();
    let here = world.here(&world.bank);
    let first = steps(&here)[0].id.clone();
    move_step(&here, &first, 1, &me()).unwrap();
    move_step(&here, &first, 1, &me()).unwrap();
    assert_eq!(texts(&here), ["Two", "Three", "One"]);
    let tag = tag(&world.library, None, "Risk");
    set_file_tags(&world.library, &world.bank, &[tag], None, &me()).unwrap();
    world.publish();
    let news = world.news();
    let fields: Vec<_> = item(&news, "Bank.list")
        .fields
        .iter()
        .map(|f| f.field)
        .collect();
    assert_eq!(fields, [Field::Tags]);
    world.take_all(Take::Merge);
    assert_eq!(texts(&here), ["Two", "Three", "One"]);
    assert!(world.all_news().is_empty());
}

#[test]
fn what_is_new_goes_where_the_import_folder_is_now() {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    create_checklist(&library, &docs_dir(&library), "Bank", &me()).unwrap();
    publish(&library);
    let client = create_project(dir.path(), "Client", &me()).unwrap().root;
    let into = create_folder(&client, &docs_dir(&client), "Audit", &me()).unwrap();
    let stock = arke_project::read_library(&library).unwrap();
    let pick = arke_project::Pick::all(&stock);
    arke_project::import_items(
        &client,
        &library,
        &pick,
        arke_project::ImportInto::Folder(&into),
        &me(),
    )
    .unwrap();
    let into = rename_item(&client, &into, "Audit 2025", &me()).unwrap();
    create_checklist(&library, &docs_dir(&library), "Tax", &me()).unwrap();
    publish(&library);
    let news = library_news(&client, dir.path()).unwrap().remove(0);
    let picks = all(&news, Take::Merge);
    let agreed = preview_update(&client, dir.path(), &news.id, &picks).unwrap();
    apply_update(&client, dir.path(), &news.id, &picks, &agreed.agreed, &me()).unwrap();
    assert!(into.join("Tax.list").exists());
}

#[test]
fn a_step_keeps_its_tag_when_another_one_gets_the_name() {
    let world = world();
    let risk = tag(&world.library, None, "Risk");
    let first = steps(&world.bank)[0].id.clone();
    set_step_tags(&world.bank, &[(first, vec![risk])], None, &me()).unwrap();
    world.publish();
    world.take_all(Take::Merge);
    let here = world.here(&world.bank);
    let was = steps(&here)[0].tags.clone();
    assert_eq!(was.len(), 1);
    tag(&world.client, None, "Fraud");
    tag(&world.library, Some(risk), "Fraud");
    say(&world.bank, 0, "First");
    world.publish();
    world.take_all(Take::Merge);
    assert_eq!(steps(&here)[0].text, "First");
    assert_eq!(steps(&here)[0].tags, was);
}

#[test]
fn a_group_whose_steps_went_elsewhere_can_go() {
    let world = world();
    add_group(&world.bank, "Cash", &me()).unwrap();
    let group = load_checklist(&world.bank).unwrap().groups[1].clone();
    let first = steps(&world.bank)[0].id.clone();
    place_step(&world.bank, &first, None, Some(&group.id), &me()).unwrap();
    world.publish();
    world.take_all(Take::Merge);
    let here = world.here(&world.bank);
    assert_eq!(load_checklist(&here).unwrap().groups.len(), 2);

    let list = load_checklist(&world.bank).unwrap();
    let main = list.groups[0].id.clone();
    place_step(&world.bank, &first, None, Some(&main), &me()).unwrap();
    for step in &group.steps {
        delete_steps(&world.bank, std::slice::from_ref(&step.id), &me()).unwrap();
    }
    let mut list = load_checklist(&world.bank).unwrap();
    list.groups.pop();
    fs::write(&world.bank, serde_json::to_vec(&list).unwrap()).unwrap();
    world.publish();
    let news = world.news();
    let part = item(&news, "Bank.list").parts.iter();
    let part = part.clone().find(|part| part.is_group).unwrap();
    assert_eq!((part.change, part.held), (ChangeKind::Removed, None));
    world.take_all(Take::Merge);
    assert_eq!(load_checklist(&here).unwrap().groups.len(), 1);
}

#[test]
fn a_dropped_folder_goes_only_with_all_that_is_in_it() {
    let world = world();
    let cash = world.bank.parent().unwrap();
    delete_item(&world.library, cash, &me()).unwrap();
    world.publish();
    let news = world.news();
    let folder = item(&news, "Cash");
    assert_eq!(folder.change, ChangeKind::Removed);
    let mut picks = Picks::new();
    picks.insert(folder.key.clone(), Take::Merge);
    let done = world.apply(&news, &picks);
    assert!(done.to_delete.is_empty(), "what is in it was not ticked");
    let news = world.news();
    let done = world.apply(&news, &all(&news, Take::Merge));
    assert!(done.to_delete.contains(&world.here(cash)), "{done:?}");
}

#[test]
fn a_dropped_checklist_with_a_rule_of_its_own_was_worked_on() {
    let world = world();
    hide(&world.bank, 0, RuleWhen::No, &[1]);
    world.publish();
    world.take_all(Take::Merge);
    let here = world.here(&world.bank);
    let step = steps(&here)[0].clone();
    let mut rules = step.rules.clone();
    rules[0].when = RuleWhen::Yes;
    set_step_rules(&here, &step.id, &step.rules, rules, &me()).unwrap();
    fs::write(&world.letter, "Dear Bank").unwrap();
    delete_item(&world.library, &world.bank, &me()).unwrap();
    world.publish();
    let news = world.news();
    assert_eq!(item(&news, "Bank.list").held, Some(Held::Worked));
}

#[test]
fn what_came_before_the_library_was_published_is_not_new() {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    let docs = docs_dir(&library);
    let bank = create_checklist(&library, &docs, "Bank", &me()).unwrap();
    let from = dir.path().join("Letter.txt");
    fs::write(&from, "Dear bank").unwrap();
    let letter = add_file(&library, &docs, &from, &me()).unwrap();
    let client = create_project(dir.path(), "Client", &me()).unwrap().root;
    import_library(&client, dir.path(), "Audit", &me()).unwrap();
    // Publishing writes the version into the file.
    fs::write(&letter, "Dear bank, version 1").unwrap();
    say(&bank, 0, "One");
    publish(&library);
    let news = library_news(&client, dir.path()).unwrap().remove(0);
    let letter = item(&news, "Letter.txt");
    assert_eq!(letter.change, ChangeKind::Changed, "{:?}", news.items);
    assert!(!letter.fields[0].conflict);
    assert!(news.items.iter().all(|item| item.change != ChangeKind::New));
    let picks = all(&news, Take::Merge);
    let agreed = preview_update(&client, dir.path(), &news.id, &picks).unwrap();
    apply_update(&client, dir.path(), &news.id, &picks, &agreed.agreed, &me()).unwrap();
    assert!(library_news(&client, dir.path()).unwrap().is_empty());
}

#[test]
fn an_update_whose_files_cannot_be_read_changes_nothing() {
    let world = world();
    let id = steps(&world.bank)[0].id.clone();
    update_step(&world.bank, &id, "B0", "Changed", AnswerType::YesNo, &me()).unwrap();
    let from = world.dir.path().join("Extra.txt");
    fs::write(&from, "Extra").unwrap();
    let folder = world.letter.parent().unwrap();
    let extra = add_file(&world.library, folder, &from, &me()).unwrap();
    world.publish();
    let news = world.news();
    let picks = all(&news, Take::Merge);
    let agreed = preview_update(&world.client, world.dir.path(), &news.id, &picks).unwrap();
    fs::write(&extra, "Saved since").unwrap();
    let done = apply_update(
        &world.client,
        world.dir.path(),
        &news.id,
        &picks,
        &agreed.agreed,
        &me(),
    );
    assert!(done.is_err(), "{done:?}");
    assert_eq!(steps(&world.here(&world.bank))[0].text, "One");
    let left = fs::read_dir(world.client.join(".slide-data")).unwrap();
    let left = left.flatten().map(|entry| entry.file_name());
    assert!(
        !left
            .into_iter()
            .any(|name| name.to_string_lossy().starts_with("update-")),
        "what was fetched is cleared away"
    );
}

#[test]
fn a_project_that_notes_its_origins_is_not_asked_about_names() {
    let world = world();
    // A checklist with the name and a step of the library's, but not from it.
    let other = create_project(world.dir.path(), "Own", &me()).unwrap().root;
    let list = create_checklist(&other, &docs_dir(&other), "Bank", &me()).unwrap();
    let id = steps(&list)[0].id.clone();
    update_step(&list, &id, "X", "One", AnswerType::YesNo, &me()).unwrap();
    assert!(library_news(&other, world.dir.path()).unwrap().is_empty());
    // One made with Slide up to 0.15 may be.
    let state = other.join(".slide-data/project.json");
    let text = fs::read_to_string(&state).unwrap();
    fs::write(
        &state,
        text.replace("\"notes_origins\": true", "\"notes_origins\": false"),
    )
    .unwrap();
    assert_eq!(library_news(&other, world.dir.path()).unwrap().len(), 1);
}

#[test]
fn a_table_comes_over_unless_it_would_lose_figures() {
    let world = world();
    let here = world.here(&world.bank);
    let first = steps(&world.bank)[0].id.clone();
    set_table(&world.bank, &first, 2, 3, &me()).unwrap();
    world.publish();
    world.take_all(Take::Merge);
    let table = steps(&here)[0].table.clone().unwrap();
    assert_eq!(steps(&world.bank)[0].table, Some(table.clone()));
    assert!(world.all_news().is_empty());

    // A figure in the first column stays through a new title, and holds up the column's end.
    let cell = CellId::new(&table.rows[1].id, &table.columns[0].id);
    let mut entries = TableEntries::default();
    assert!(entries.write(&table, &cell, "12"));
    let entered = Some(AnswerValue::Table(entries));
    answer(&here, 0, entered.clone(), "", false);
    let title = CellId::new(&table.rows[0].id, &table.columns[0].id);
    let edit = TableEdit::Write(vec![(title, "Amount".into())]);
    edit_table(&world.bank, &first, &[edit], &me()).unwrap();
    world.publish();
    let news = world.news();
    let field = &item(&news, "Bank.list").parts[0].fields[0];
    assert_eq!((field.field, field.held), (Field::Table, false));
    world.take_all(Take::Merge);
    let now = steps(&here).remove(0);
    assert_eq!(now.table, steps(&world.bank)[0].table);
    assert_eq!(now.answer.value, entered);

    let gone = TableEdit::DeleteColumns(vec![table.columns[0].id.clone()]);
    edit_table(&world.bank, &first, &[gone], &me()).unwrap();
    say(&world.bank, 0, "First");
    world.publish();
    let news = world.news();
    let fields = &item(&news, "Bank.list").parts[0].fields;
    let held: Vec<_> = fields.iter().map(|news| (news.field, news.held)).collect();
    assert_eq!(held, [(Field::Text, false), (Field::Table, true)]);
    world.apply(&news, &all(&news, Take::Library));
    assert_eq!(steps(&here)[0].table, now.table);
    assert!(world.all_news().is_empty(), "it waits");
    answer(&here, 0, None, "", false);
    world.take_all(Take::Merge);
    assert_eq!(steps(&here)[0].table, steps(&world.bank)[0].table);

    // What both changed is asked about, and one changed here was worked on.
    let second = CellId::new(&table.rows[0].id, &table.columns[1].id);
    let write = |list: &Path, text: &str| {
        let id = steps(list)[0].id.clone();
        let edit = TableEdit::Write(vec![(second.clone(), text.into())]);
        edit_table(list, &id, &[edit], &me()).unwrap();
    };
    write(&here, "Mine");
    write(&world.bank, "Theirs");
    world.publish();
    assert!(item(&world.news(), "Bank.list").parts[0].fields[0].conflict);
    world.take_all(Take::Merge);
    delete_steps(&world.bank, std::slice::from_ref(&first), &me()).unwrap();
    world.publish();
    assert!(world.all_news().is_empty(), "it was worked on");
    assert_eq!(steps(&here).len(), 3);
}

/// The cells that a library's rules go by and hide are those of the tables in the project.
#[test]
fn rules_for_cells_come_from_a_library() {
    let world = world();
    let ids: Vec<String> = steps(&world.bank).into_iter().map(|step| step.id).collect();
    for id in &ids[..2] {
        set_table(&world.bank, id, 1, 3, &me()).unwrap();
    }
    let held = load_checklist(&world.bank).unwrap();
    let book = arke_project::Book::of_lists([&held]);
    let spot = |name: &str| book.spot(&ids[0], name).unwrap();
    let cell = spot("A1");
    let rule = StepRule {
        id: "cell".into(),
        when: RuleWhen::Less("10".into()),
        targets: Vec::new(),
        tags: Vec::new(),
        cell: Some(CellId::new(&cell.row.unwrap(), &cell.column.unwrap())),
        spots: vec![spot("3"), spot("'B1'!2")],
    };
    set_step_rules(&world.bank, &ids[0], &[], vec![rule], &me()).unwrap();
    world.publish();
    world.take_all(Take::Merge);
    let here = world.here(&world.bank);
    let names = || {
        let held = load_checklist(&here).unwrap();
        let book = arke_project::Book::of_lists([&held]);
        let step = steps(&here).remove(0);
        let name = |spot: &arke_project::Spot| book.spot_name(&step.id, spot).unwrap();
        let rules = step.rules.iter();
        // They are kept in the order of the steps' ids, which are different each time.
        rules
            .map(|rule| (rule.when.clone(), rule.spots.iter().map(name).collect()))
            .collect::<Vec<(RuleWhen, std::collections::BTreeSet<_>)>>()
    };
    let three = (None, "3".to_owned());
    let two = (Some("B1".to_owned()), "2".to_owned());
    let less = |than: &str| RuleWhen::Less(than.into());
    let both = || [three.clone(), two.clone()].into();
    assert_eq!(names(), [(less("10"), both())]);
    assert!(world.all_news().is_empty(), "nothing is left to take");
    // The library changes what its rule goes by: one rule here is changed, none is added.
    let was = steps(&world.bank).remove(0).rules;
    let mut rules = was.clone();
    rules[0].when = less("20");
    set_step_rules(&world.bank, &ids[0], &was, rules, &me()).unwrap();
    world.publish();
    world.take_all(Take::Merge);
    assert_eq!(names(), [(less("20"), both())]);
    assert!(world.all_news().is_empty());
}

/// Writes `typed` into the first column of the table of a step, a formula as it is typed there.
fn write(list: &Path, step: usize, row: usize, typed: &str) {
    write_beside(list, step, row, typed, &[]);
}

/// As [`write`], for a formula that takes from tables in `others`.
fn write_beside(list: &Path, step: usize, row: usize, typed: &str, others: &[&Path]) {
    let step = steps(list).remove(step);
    let table = step.table.unwrap();
    let cell = CellId::new(&table.rows[row].id, &table.columns[0].id);
    let style = arke_project::NumberStyle::default();
    let text = if typed.starts_with('=') {
        let held: Vec<Checklist> = [&[list], others].concat().into_iter().map(mine).collect();
        let book = arke_project::Book::of_lists(&held);
        book.read(&step.id, &cell, typed, &style).unwrap()
    } else {
        typed.to_owned()
    };
    let edit = TableEdit::Write(vec![(cell, text)]);
    edit_table(list, &step.id, &[edit], &me()).unwrap();
}

/// What a cell in the first column says, for the table of a step in the first of `lists`.
fn shown(lists: &[&Path], step: usize, row: usize) -> String {
    let held: Vec<Checklist> = lists.iter().map(|list| mine(list)).collect();
    let step = steps(lists[0]).remove(step);
    let table = step.table.as_ref().unwrap();
    let cell = CellId::new(&table.rows[row].id, &table.columns[0].id);
    let results =
        arke_project::Book::of_lists(&held).work_out(&[&step.id], &arke_project::Hidden::default());
    let style = arke_project::NumberStyle::default();
    results.figure(&step.id, &cell).unwrap().shown(None, &style)
}

/// A formula in a library names the library's steps. In a project it takes from the ones made of
/// them, whether these come with it, later, or are the project's own word for the same thing.
#[test]
fn formulas_of_a_library_work_in_a_project() {
    let world = world();
    let ids: Vec<String> = steps(&world.bank).into_iter().map(|step| step.id).collect();
    for id in &ids[..2] {
        set_table(&world.bank, id, 1, 2, &me()).unwrap();
    }
    let result = |list: &Path, row: usize| shown(&[list], 1, row);
    write(&world.bank, 0, 0, "21");
    write(&world.bank, 1, 0, "='B0'!A1*2");
    world.publish();
    world.take_all(Take::Merge);
    let here = world.here(&world.bank);
    assert_eq!(result(&here, 0), "42");
    assert!(world.all_news().is_empty(), "nothing is left to take");
    // The same formula again, now with the project's ids in it, is no change.
    write(&here, 1, 0, "='B0'!A1*2");
    assert!(world.all_news().is_empty());

    // A new formula comes over, and so does a new checklist as a whole.
    write(&world.bank, 1, 1, "='B0'!A1+1");
    world.publish();
    world.take_all(Take::Merge);
    assert_eq!(
        (result(&here, 0), result(&here, 1)),
        ("42".into(), "22".into())
    );

    // A copy in the project is its own, and takes from its own table.
    let copy = here.with_file_name("Bank 2.list");
    arke_project::copy_checklist(&here, &copy, &me()).unwrap();
    write(&copy, 0, 0, "100");
    assert_eq!(
        (result(&copy, 0), result(&here, 0)),
        ("200".into(), "42".into())
    );

    // A project made from the library has them at once.
    let client = create_project(world.dir.path(), "Other", &me())
        .unwrap()
        .root;
    import_library(&client, world.dir.path(), "Audit", &me()).unwrap();
    let inner = world.bank.strip_prefix(docs_dir(&world.library)).unwrap();
    assert_eq!(result(&docs_dir(&client).join(inner), 0), "42");
}

/// Enters `text` in the first column of the table of a step, in its second row.
fn enter(list: &Path, at: usize, text: &str, complete: bool) {
    let table = steps(list)[at].table.clone().unwrap();
    let cell = CellId::new(&table.rows[1].id, &table.columns[0].id);
    let mut entries = TableEntries::default();
    assert!(entries.write(&table, &cell, text));
    answer(list, at, Some(AnswerValue::Table(entries)), "", complete);
}

/// Has the formulas in `list` name the library's steps, as Slide wrote them before.
fn name_mothers(list: &Path) {
    let mut held = mine(list);
    let others = mine_beside(list);
    let parts = others.iter().flat_map(|list| &list.library);
    let parts: Vec<_> = parts.flat_map(|is| is.parts.clone()).collect();
    for step in held.groups.iter_mut().flat_map(|group| &mut group.steps) {
        let rows = step.table.iter_mut().flat_map(|table| &mut table.rows);
        for cell in rows.flat_map(|row| row.cells.values_mut()) {
            for (here, part) in &parts {
                cell.text = cell.text.replace(here, &part.id);
            }
        }
    }
    fs::write(list, serde_json::to_vec(&held).unwrap()).unwrap();
}

/// The checklists in the folder of `list`, itself among them.
fn mine_beside(list: &Path) -> Vec<Checklist> {
    let beside = fs::read_dir(list.parent().unwrap()).unwrap().flatten();
    let beside = beside.map(|entry| entry.path());
    let lists = beside.filter(|path| path.extension().is_some_and(|ext| ext == "list"));
    lists.map(|path| mine(&path)).collect()
}

fn drop_steps(list: &Path, which: std::ops::Range<usize>) {
    let ids: Vec<String> = steps(list)[which].iter().map(|s| s.id.clone()).collect();
    delete_steps(list, &ids, &me()).unwrap();
}

/// Version 2 of the library has two tables in new steps, the second of which takes from the first.
fn with_tables(world: &World) {
    for at in 3..5 {
        add_step(&world.bank, None, &me()).unwrap();
        let id = steps(&world.bank)[at].id.clone();
        let code = format!("T{at}");
        update_step(&world.bank, &id, &code, &code, AnswerType::Text, &me()).unwrap();
        set_table(&world.bank, &id, 1, 3, &me()).unwrap();
    }
    write(&world.bank, 4, 0, "='T3'!A2*2");
    world.publish();
}

#[test]
fn a_formula_outlives_the_step_that_the_library_drops() {
    for before in [false, true] {
        let world = world();
        with_tables(&world);
        world.take_all(Take::Merge);
        let here = world.here(&world.bank);
        if before {
            name_mothers(&here);
        }
        enter(&here, 3, "12", false);
        enter(&here, 4, "x", true);
        assert_eq!(shown(&[&here], 4, 0), "24");

        drop_steps(&world.bank, 3..5);
        say(&world.bank, 0, "First");
        world.publish();
        world.take_all(Take::Merge);
        assert_eq!(texts(&here)[0], "First");
        assert_eq!(shown(&[&here], 4, 0), "24", "before: {before}");
        assert!(world.all_news().is_empty());
    }
}

#[test]
fn formulas_that_come_name_the_steps_of_the_project() {
    let world = world();
    let first = steps(&world.bank)[0].id.clone();
    set_table(&world.bank, &first, 1, 3, &me()).unwrap();
    let folder = world.bank.parent().unwrap();
    let sums = create_checklist(&world.library, folder, "Sums", &me()).unwrap();
    let id = steps(&sums)[0].id.clone();
    set_table(&sums, &id, 1, 3, &me()).unwrap();
    write_beside(&sums, 0, 0, "='B0'!A2+1", &[&world.bank]);
    with_tables(&world);
    world.take_all(Take::Merge);
    // One that was there and gets a formula.
    write(&world.bank, 0, 0, "='T3'!A2*3");
    world.publish();
    world.take_all(Take::Merge);
    for list in [&world.bank, &sums] {
        let text = fs::read_to_string(world.here(list)).unwrap();
        let held: serde_json::Value = serde_json::from_str(&text).unwrap();
        let groups = held["groups"].to_string();
        for step in steps(&world.bank) {
            assert!(!groups.contains(&step.id), "{groups}");
        }
    }
    assert!(world.all_news().is_empty(), "nothing is left to take");
    // Nothing was done with these: a formula with the project's ids is no change of its own.
    write(&world.bank, 0, 0, "='T3'!A2*4");
    world.publish();
    let news = world.news();
    assert!(!item(&news, "Bank.list").parts[0].fields[0].conflict);
}

#[test]
fn a_table_is_not_changed_here_because_what_it_takes_from_was_dropped() {
    let world = world();
    with_tables(&world);
    world.take_all(Take::Merge);
    let here = world.here(&world.bank);
    enter(&here, 3, "12", false);
    write(&world.bank, 4, 0, "7");
    drop_steps(&world.bank, 3..4);
    say(&world.bank, 0, "First");
    world.publish();
    let news = world.news();
    let parts = &item(&news, "Bank.list").parts;
    let first = parts.iter().find(|part| part.label.ends_with("First"));
    let picks = [(first.unwrap().key.clone(), Take::Merge)].into();
    world.apply(&news, &picks);
    assert_eq!(shown(&[&here], 4, 0), "24");
    let news = world.news();
    let parts = item(&news, "Bank.list").parts.iter();
    let mut table = parts.filter(|part| part.label.starts_with("T4"));
    let field = &table.next().unwrap().fields[0];
    assert_eq!((field.field, field.conflict), (Field::Table, false));
}

#[test]
fn a_signed_checklist_still_finds_a_table_that_the_library_drops() {
    let world = world();
    let folder = world.bank.parent().unwrap();
    let sums = create_checklist(&world.library, folder, "Sums", &me()).unwrap();
    let id = steps(&sums)[0].id.clone();
    with_tables(&world);
    set_table(&sums, &id, 1, 3, &me()).unwrap();
    write_beside(&sums, 0, 0, "='T3'!A2+1", &[&world.bank]);
    world.publish();
    world.take_all(Take::Merge);
    let (here, signed) = (world.here(&world.bank), world.here(&sums));
    name_mothers(&signed);
    enter(&here, 3, "12", false);
    set_signoff(&world.client, &signed, &me(), Role::Preparer, true).unwrap();
    assert_eq!(shown(&[&signed, &here], 0, 0), "13");

    for text in ["First", "Second"] {
        if text == "First" {
            drop_steps(&world.bank, 3..5);
        }
        say(&world.bank, 0, text);
        world.publish();
        world.take_all(Take::Merge);
        assert_eq!(texts(&here)[0], text);
        assert_eq!(shown(&[&signed, &here], 0, 0), "13");
        assert!(world.all_news().is_empty());
    }
}

#[test]
fn a_folder_of_libraries_that_is_away_is_not_up_to_date() {
    let world = world();
    let away = world.dir.path().join("Away");
    assert!(matches!(
        library_news(&world.client, &away),
        Err(Error::LibrariesAway { .. })
    ));
    assert!(
        library_news(&world.client, Path::new(""))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_checklist_that_cannot_be_read_holds_up_nothing_else() {
    let world = world();
    let folder = world.bank.parent().unwrap();
    let loans = create_checklist(&world.library, folder, "Loans", &me()).unwrap();
    let loan = steps(&loans)[0].id.clone();
    let rule = StepRule {
        id: "both".into(),
        when: RuleWhen::No,
        targets: vec![loan, steps(&world.bank)[1].id.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    let first = steps(&world.bank)[0].id.clone();
    set_step_rules(&world.bank, &first, &[], vec![rule], &me()).unwrap();
    world.publish();
    world.take_all(Take::Merge);
    say(&world.bank, 2, "Third");
    world.publish();
    let whole = fs::read(&loans).unwrap();
    fs::write(&loans, "{ broken").unwrap();
    let news = world.news();
    assert_eq!(news.waiting, ["Loans.list"]);
    assert_eq!(news.items.len(), 1, "it is not taken for a deleted one");
    let parts = &item(&news, "Bank.list").parts;
    assert_eq!(parts.len(), 1, "the rule about it stays: {parts:?}");
    world.take_all(Take::Merge);
    assert_eq!(texts(&world.here(&world.bank))[2], "Third");
    // Nobody publishes a library without it.
    assert!(publish_next(&world.library, "", &|_, _| Ok(None)).is_err());
    fs::write(&loans, whole).unwrap();
    assert!(world.all_news().is_empty());
}

#[test]
fn a_library_that_cannot_be_read_does_not_stop_the_others() {
    let world = world();
    let tax = create_library(world.dir.path(), "Tax", &me()).unwrap();
    let vat = create_checklist(&tax, &docs_dir(&tax), "Vat", &me()).unwrap();
    publish(&tax);
    import_library(&world.client, world.dir.path(), "Tax", &me()).unwrap();
    say(&vat, 0, "Paid?");
    publish(&tax);
    let record = world.library.join(".slide-data/library.json");
    say(&world.bank, 0, "First");
    world.publish();
    fs::write(record, "{ broken").unwrap();
    assert_eq!(world.news().name, "Tax");
    // With nothing else to say, it says why it knows of nothing.
    world.take_all(Take::Merge);
    assert!(library_news(&world.client, world.dir.path()).is_err());
}

#[test]
fn what_was_added_by_hand_and_deleted_is_not_offered_again() {
    let world = world();
    let docs = docs_dir(&world.library);
    let vat = create_checklist(&world.library, &docs, "Vat", &me()).unwrap();
    let from = world.dir.path().join("Note.txt");
    fs::write(&from, "Note").unwrap();
    let note = add_file(&world.library, &docs, &from, &me()).unwrap();
    create_checklist(&world.library, &docs, "Loans", &me()).unwrap();
    world.publish();
    let stock = arke_project::read_library(&world.library).unwrap();
    let mut pick = arke_project::Pick::default();
    for path in [&vat, &note] {
        let path = path.clone();
        pick.add(&stock, &arke_project::Need { path, part: None });
    }
    let into = arke_project::ImportInto::Folder(Path::new(""));
    arke_project::import_items(&world.client, &world.library, &pick, into, &me()).unwrap();
    for path in [&vat, &note] {
        let here = world.here(path);
        fs::remove_file(&here).unwrap();
        arke_project::note_deleted(&world.client, &here, &me()).unwrap();
    }
    let news = world.news();
    let new: Vec<_> = news.items.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(new, ["Loans.list"]);
}

#[test]
fn what_came_before_the_library_was_published_is_known_by_another_name() {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    let docs = docs_dir(&library);
    let cash = create_folder(&library, &docs, "Cash", &me()).unwrap();
    let from = dir.path().join("Letter.txt");
    fs::write(&from, "Dear bank").unwrap();
    let letter = add_file(&library, &docs, &from, &me()).unwrap();
    let client = create_project(dir.path(), "Client", &me()).unwrap().root;
    import_library(&client, dir.path(), "Audit", &me()).unwrap();
    publish(&library);
    assert!(library_news(&client, dir.path()).unwrap().is_empty());

    rename_item(&library, &cash, "Money", &me()).unwrap();
    let letter = rename_item(&library, &letter, "Mail.txt", &me()).unwrap();
    publish(&library);
    assert!(library_news(&client, dir.path()).unwrap().is_empty());
    fs::write(&letter, "Dear Bank").unwrap();
    publish(&library);
    let news = library_news(&client, dir.path()).unwrap().remove(0);
    let found: Vec<_> = news
        .items
        .iter()
        .map(|item| (item.path.as_str(), item.change))
        .collect();
    assert_eq!(found, [("Letter.txt", ChangeKind::Changed)]);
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

    fn of<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len())]
    }

    fn cell(&mut self, step: &Step) -> CellId {
        let table = step.table.as_ref().unwrap();
        let row = &self.of(&table.rows).id;
        CellId::new(row, &self.of(&table.columns).id)
    }
}

/// Everything a checklist's author made, with names in place of ids. Without what rules have to do
/// with steps that are gone: they do nothing there.
fn told(root: &Path, lists: &[PathBuf], which: usize) -> Vec<String> {
    let held: Vec<Checklist> = lists.iter().map(|path| mine(path)).collect();
    let book = arke_project::Book::of_lists(&held);
    let style = arke_project::NumberStyle::default();
    let all: Vec<&Step> = held
        .iter()
        .flat_map(|list| list.groups.iter().flat_map(|group| &group.steps))
        .collect();
    let name = |id: &String| {
        let found = all.iter().find(|step| step.id == *id);
        found.map(|step| step.code.as_str())
    };
    assert!(load_project(root).is_ok());
    let mut out = Vec::new();
    for group in &held[which].groups {
        out.push(format!("group {}", group.title));
        for step in &group.steps {
            out.push(format!(
                "{} {} {:?}",
                step.code, step.text, step.answer_type
            ));
            if let Some(grid) = step.grid(None) {
                for row in &grid.rows {
                    let cells = row.cells.iter().map(|cell| {
                        let typed = book.typed(&step.id, &cell.id, &cell.text, &style);
                        let setup = (cell.setup.required, cell.setup.locked);
                        format!("{typed} {setup:?}")
                    });
                    out.push(cells.collect::<Vec<_>>().join(" | "));
                }
            }
            let mut rules: Vec<String> = step
                .rules
                .iter()
                .filter_map(|rule| {
                    let mut targets: Vec<&str> = rule.targets.iter().filter_map(name).collect();
                    targets.sort_unstable();
                    let mut spots: Vec<String> = rule
                        .spots
                        .iter()
                        .filter_map(|spot| Some(format!("{:?}", book.spot_name(&step.id, spot)?)))
                        .collect();
                    spots.sort_unstable();
                    let cell = rule.cell.as_ref();
                    let cell = cell.map(|cell| book.cell_name(&step.id, &step.id, cell));
                    let idle = targets.is_empty() && spots.is_empty();
                    (!idle).then(|| format!("{:?} {cell:?} {targets:?} {spots:?}", rule.when))
                })
                .collect();
            rules.sort_unstable();
            rules.dedup();
            out.extend(rules);
        }
    }
    out
}

/// One change of a library's checklists by its author.
#[expect(
    clippy::too_many_lines,
    reason = "each kind of change is one short arm"
)]
fn change_at_random(dice: &mut Dice, lists: &[PathBuf], turn: usize) {
    let path = dice.of(lists).clone();
    let all: Vec<Step> = lists.iter().flat_map(|path| steps(path)).collect();
    let own = steps(&path);
    let step = dice.of(&own).clone();
    let tables: Vec<&Step> = all.iter().filter(|step| step.table.is_some()).collect();
    let has_table = step.answer_type == AnswerType::Table;
    match dice.below(12) {
        0 => {
            let made = add_step(&path, None, &me()).unwrap();
            let new = made.groups.iter().flat_map(|group| &group.steps);
            let new = new
                .into_iter()
                .find(|new| own.iter().all(|step| step.id != new.id));
            let new = new.unwrap();
            let code = format!("N{turn}");
            update_step(&path, &new.id, &code, "New", AnswerType::YesNo, &me()).unwrap();
        }
        1 if own.len() > 3 => {
            delete_steps(&path, std::slice::from_ref(&step.id), &me()).unwrap();
        }
        2 => {
            let before = dice.of(&own).id.clone();
            if before != step.id {
                place_step(&path, &step.id, Some(&before), None, &me()).unwrap();
            }
        }
        3 => {
            let text = format!("Text {turn}");
            update_step(&path, &step.id, &step.code, &text, step.answer_type, &me()).unwrap();
        }
        4 if !has_table => {
            let (columns, rows) = (1 + dice.below(3), 1 + dice.below(4));
            set_table(&path, &step.id, columns, rows, &me()).unwrap();
        }
        5..=8 if has_table => {
            let table = step.table.as_ref().unwrap();
            let cell = dice.cell(&step);
            let edit = match dice.below(6) {
                0 => TableEdit::InsertRow {
                    beside: cell.row,
                    after: dice.below(2) == 0,
                },
                1 => TableEdit::InsertColumn {
                    beside: cell.column,
                    after: dice.below(2) == 0,
                },
                2 if table.rows.len() > 1 => TableEdit::DeleteRows(vec![cell.row]),
                3 => {
                    let held: Vec<Checklist> = lists.iter().map(|path| mine(path)).collect();
                    let book = arke_project::Book::of_lists(&held);
                    let from = *dice.of(&tables);
                    let other = dice.cell(from);
                    let name = book.cell_name(&step.id, &from.id, &other).unwrap();
                    let style = arke_project::NumberStyle::default();
                    let typed = format!("={name}+{}", dice.below(9));
                    let text = book.read(&step.id, &cell, &typed, &style).unwrap();
                    TableEdit::Write(vec![(cell, text)])
                }
                4 => TableEdit::Set(
                    arke_project::Part::Row(cell.row),
                    arke_project::Change::Required(dice.below(2) == 0),
                ),
                _ => TableEdit::Write(vec![(cell, dice.below(50).to_string())]),
            };
            edit_table(&path, &step.id, &[edit], &me()).unwrap();
        }
        _ => {
            let mut rules = step.rules.clone();
            if rules.len() > 1 {
                rules.remove(dice.below(rules.len()));
            }
            let cell = (has_table && dice.below(3) > 0).then(|| dice.cell(&step));
            let spots = tables
                .iter()
                .filter(|to| cell.is_some() || to.id != step.id)
                .filter(|_| dice.below(3) == 0)
                .map(|to| arke_project::Spot {
                    step: to.id.clone(),
                    row: Some(to.table.as_ref().unwrap().rows[0].id.clone()),
                    column: None,
                });
            let spots: Vec<_> = spots.collect();
            let target = dice.of(&all).id.clone();
            rules.push(StepRule {
                id: format!("rule-{turn}"),
                when: if cell.is_some() {
                    RuleWhen::AtMost(turn.to_string())
                } else {
                    RuleWhen::Complete
                },
                targets: if target == step.id {
                    Vec::new()
                } else {
                    vec![target]
                },
                tags: Vec::new(),
                cell,
                spots,
            });
            set_step_rules(&path, &step.id, &step.rules, rules, &me()).unwrap();
        }
    }
}

/// Whatever changes in a library, a project in which nobody changed anything becomes the same by
/// taking all of it, and nothing is left to take.
#[test]
fn a_project_follows_a_library_through_any_changes() {
    for seed in 1..=2 {
        let mut dice = Dice(seed);
        let world = world();
        let folder = world.bank.parent().unwrap();
        let more = create_checklist(&world.library, folder, "Stock", &me()).unwrap();
        add_step(&more, None, &me()).unwrap();
        for at in 0..2 {
            let id = &steps(&more)[at].id;
            let code = format!("S{at}");
            update_step(&more, id, &code, "Count", AnswerType::YesNo, &me()).unwrap();
        }
        set_table(&more, &steps(&more)[0].id, 2, 3, &me()).unwrap();
        world.publish();
        world.take_all(Take::Library);
        let there = [world.bank.clone(), more];
        let here = [world.here(&there[0]), world.here(&there[1])];
        for round in 0..8 {
            for turn in 0..6 {
                change_at_random(&mut dice, &there, round * 10 + turn);
            }
            world.publish();
            if let Some(news) = world.all_news().pop() {
                world.apply(&news, &all(&news, Take::Library));
            }
            for which in 0..2 {
                let is = told(&world.client, &here, which);
                let wanted = told(&world.library, &there, which);
                let extra: Vec<_> = is.iter().filter(|line| !wanted.contains(line)).collect();
                let lost: Vec<_> = wanted.iter().filter(|line| !is.contains(line)).collect();
                assert!(
                    is == wanted,
                    "seed {seed}, round {round}, extra: {extra:#?}, lost: {lost:#?}, now: {is:#?}"
                );
            }
            let left = world.all_news();
            assert!(left.is_empty(), "seed {seed}, round {round}: {left:#?}");
        }
    }
}

/// Fills in something of a project at random, and completes some of its steps.
fn work_at_random(dice: &mut Dice, lists: &[PathBuf]) {
    for path in lists {
        for step in steps(path) {
            if step.answer.complete || dice.below(3) > 0 {
                continue;
            }
            let value = match (&step.table, step.answer_type) {
                (Some(table), AnswerType::Table) => {
                    let mut entries = match step.answer.value.clone() {
                        Some(AnswerValue::Table(entries)) => entries,
                        _ => TableEntries::default(),
                    };
                    if dice.below(4) == 0 {
                        let beside = dice.of(&table.rows).id.clone();
                        entries.add_row(table, &beside, true);
                    }
                    let cell = dice.cell(&step);
                    entries.write(table, &cell, &(100 + dice.below(900)).to_string());
                    (entries != TableEntries::default()).then_some(AnswerValue::Table(entries))
                }
                (_, AnswerType::YesNo) => yes(),
                _ => continue,
            };
            let patch = |complete| StepPatch {
                step_id: step.id.clone(),
                expected_revision: step.answer.revision,
                value: value.clone(),
                comment: format!("Note {}", dice.0 % 100),
                complete,
            };
            // It may be that not all is filled in for that.
            if !dice.0.is_multiple_of(3) || save_answers(path, &[patch(true)], &me()).is_err() {
                save_answers(path, &[patch(false)], &me()).unwrap();
            }
        }
    }
}

/// What people did in a project stays through any update: an answer, a comment and that a step is
/// complete, and each step in which something was done.
#[test]
fn no_update_loses_what_was_done() {
    for seed in 1..=2 {
        let mut dice = Dice(seed);
        let world = world();
        let there = [world.bank.clone()];
        let here = [world.here(&there[0])];
        for round in 0..8 {
            for turn in 0..5 {
                change_at_random(&mut dice, &there, round * 10 + turn);
            }
            // It can be that the changes come to nothing.
            let _ = publish_next(&world.library, "", &|_, _| Ok(None));
            work_at_random(&mut dice, &here);
            let was = steps(&here[0]);
            let take = if dice.below(2) == 0 {
                Take::Library
            } else {
                Take::Merge
            };
            if let Some(news) = world.all_news().pop() {
                world.apply(&news, &all(&news, take));
            }
            let now = steps(&here[0]);
            for old in &was {
                if old.answer.value.is_none() && old.answer.comment.is_empty() {
                    continue;
                }
                let step = now.iter().find(|step| step.id == old.id);
                let step =
                    step.unwrap_or_else(|| panic!("seed {seed}, round {round}: {old:?} went"));
                // A new table counts as a change, for whoever has the old one open.
                let mut answer = step.answer.clone();
                answer.revision = old.answer.revision;
                assert_eq!(answer, old.answer, "seed {seed}, round {round}");
                let shown = |step: &Step| {
                    let grid = step.grid(step.answer.value.as_ref())?;
                    let cells = grid.rows.into_iter().flat_map(|row| row.cells);
                    let entered = cells.filter(|cell| cell.entered && !cell.text.is_empty());
                    Some(entered.map(|cell| (cell.id, cell.text)).collect::<Vec<_>>())
                };
                let (before, after) = (shown(old), shown(step));
                let kept = before
                    .iter()
                    .flatten()
                    .all(|cell| after.iter().flatten().any(|held| held == cell));
                assert!(
                    kept,
                    "seed {seed}, round {round}: {before:?} became {after:?}"
                );
                if old.answer.complete {
                    assert_eq!((&step.text, &step.table), (&old.text, &old.table));
                }
            }
        }
    }
}

#[test]
fn new_steps_of_both_are_not_taken_for_one() {
    let world = world();
    let here = world.here(&world.bank);
    let mut list = mine(&here);
    list.library = None;
    fs::write(&here, serde_json::to_vec(&list).unwrap()).unwrap();
    let at = world.client.join(".slide-data").join("project.json");
    let mut state = load_project(&world.client).unwrap().state;
    state.origins = arke_project::Origins::default();
    state.notes_origins = false;
    fs::write(&at, serde_json::to_vec(&state).unwrap()).unwrap();
    for (list, text) in [
        (&here, "Count the cash"),
        (&world.bank, "Confirm receivables"),
    ] {
        add_step(list, None, &me()).unwrap();
        say(list, 3, text);
    }
    assert_eq!(steps(&here)[3].code, steps(&world.bank)[3].code);
    world.publish();
    let news = world.news();
    let folder = world.dir.path();
    link_by_name(&world.client, folder, &news.id, &news.matches, &[], &me()).unwrap();
    let news = world.news();
    world.apply(&news, &all(&news, Take::Library));
    let mut found = texts(&here);
    found.sort_unstable();
    let wanted = [
        "Confirm receivables",
        "Count the cash",
        "One",
        "Three",
        "Two",
    ];
    assert_eq!(found, wanted);
}

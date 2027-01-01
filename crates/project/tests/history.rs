// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reading the history again only opens what is new, and still says what is there.

#![expect(clippy::unwrap_used, reason = "a failing test should stop right there")]

use arke_project::{
    Actor, DATA_DIR, HISTORY_DIR, HistoryCache, create_folder, create_project, docs_dir,
    load_history,
};

fn actor() -> Actor {
    Actor {
        account: "PC\\ann".into(),
        name: "Ann".into(),
        initials: "AN".into(),
    }
}

#[test]
fn a_history_read_again_is_the_history_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let project = create_project(dir.path(), "Held", &actor()).unwrap();
    let root = &project.root;
    let folder = root.join(DATA_DIR).join(HISTORY_DIR);
    let mut cache = HistoryCache::default();
    let first = cache.load(root).unwrap();
    assert_eq!(first, load_history(root).unwrap());

    create_folder(root, &docs_dir(root), "Added", &actor()).unwrap();
    let added = cache.load(root).unwrap();
    assert_eq!(added.len(), first.len() + 1, "an event since then is read");
    assert_eq!(added, load_history(root).unwrap());

    let event = |target: &str| {
        format!(
            r#"{{"at":1,"account":"","name":"","initials":"","action":"x","target":"{target}","detail":""}}"#
        )
    };
    let odd = folder.join("0-odd.json");
    std::fs::write(&odd, "not finished").unwrap();
    assert_eq!(cache.load(root).unwrap(), added, "a broken one is left out");
    std::fs::write(&odd, event("now whole")).unwrap();
    assert_eq!(cache.load(root).unwrap()[0].target, "now whole");
    std::fs::write(&odd, event("written over")).unwrap();
    assert_eq!(cache.load(root).unwrap()[0].target, "written over");
    std::fs::remove_file(&odd).unwrap();
    assert_eq!(cache.load(root).unwrap(), added, "a removed one is gone");
}

#[test]
fn a_long_history_is_whole_and_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let project = create_project(dir.path(), "Held", &actor()).unwrap();
    let folder = project.root.join(DATA_DIR).join(HISTORY_DIR);
    for entry in std::fs::read_dir(&folder).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
    let event = |n: usize, detail: &str| {
        let event = arke_project::HistoryEvent {
            at: n as u64,
            account: "PC\\ann".into(),
            name: "Αννα".into(),
            initials: "AN".into(),
            action: "x".into(),
            target: format!("{n}"),
            detail: detail.into(),
        };
        (format!("{n:04}-x.json"), event)
    };
    let mut told = Vec::new();
    for n in 0..200 {
        // One of them is so long that it takes several reads.
        let detail = "a".repeat(if n == 77 { 300_000 } else { n });
        let (name, event) = event(n, &detail);
        let text = serde_json::to_vec_pretty(&event).unwrap();
        std::fs::write(folder.join(name), text).unwrap();
        told.push(event);
    }
    for (name, text) in [
        ("0003-broken.json", r#"{"at": 3,"#),
        ("0050-empty.json", ""),
        ("0060-list.json", r#"[1,"a","b","c","d","e","f"]"#),
        ("0070-more.json", "{} {}"),
        ("0080-note.txt", "{}"),
    ] {
        std::fs::write(folder.join(name), text).unwrap();
    }
    std::fs::create_dir(folder.join("0090-folder.json")).unwrap();
    let mut cache = HistoryCache::default();
    for _ in 0..2 {
        assert_eq!(cache.load(&project.root).unwrap(), told);
        assert_eq!(cache.unread(), 5, "four files and a folder");
    }
}

#[test]
fn what_is_done_in_one_second_stays_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let project = create_project(dir.path(), "Quick", &actor()).unwrap();
    let names: Vec<String> = (0..30).map(|n| format!("Folder {n}")).collect();
    for name in &names {
        create_folder(&project.root, &docs_dir(&project.root), name, &actor()).unwrap();
    }
    let history = arke_project::load_history(&project.root).unwrap();
    let made = history
        .iter()
        .filter(|event| event.action == "create_folder");
    let made: Vec<&str> = made.map(|event| event.target.as_str()).collect();
    assert_eq!(made, names);
}

#[test]
fn a_cache_used_for_another_project_forgets_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let one = create_project(dir.path(), "One", &actor()).unwrap();
    let two = create_project(dir.path(), "Two", &actor()).unwrap();
    create_folder(&one.root, &docs_dir(&one.root), "Only here", &actor()).unwrap();
    let mut cache = HistoryCache::default();
    cache.load(&one.root).unwrap();
    assert_eq!(
        cache.load(&two.root).unwrap(),
        load_history(&two.root).unwrap()
    );
}

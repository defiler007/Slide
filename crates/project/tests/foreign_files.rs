// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Files of a project that somebody else wrote: nothing in them leads Slide out of the project, and
//! nothing keeps it busy for ever.

#![expect(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use arke_project::{
    Actor, ChangeKind, Checklist, DATA_DIR, Error, LibraryNews, OPEN_DIR, PROJECT_STATE, Picks,
    SIGNOFFS_FILE, TABLE_TOO_LARGE, Take, TreeItem, Updated, Version, add_file, add_step,
    add_table_step, apply_update, clear_list_open, copy_item, create_checklist, create_folder,
    create_library, create_project, delete_item, docs_dir, duplicate_library, import_library,
    library_news, list_checklists, list_tree, load_checklist, mark_list_open, missing_files,
    open_project, preview_update, publish_library, scan_integrity, stamp_new_files, update_step,
};
use serde_json::{Value, json};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

fn change(path: &Path, how: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    how(&mut value);
    fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}

/// A link at `at` to the folder `to`: on Windows a junction, which anybody may make.
fn link(at: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let mut made = std::process::Command::new("cmd");
        let made = made.args(["/c", "mklink", "/J"]).arg(at).arg(to);
        let made = made.output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
}

/// How a file says a path.
fn said(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

struct World {
    dir: tempfile::TempDir,
    library: PathBuf,
    client: PathBuf,
    letter: PathBuf,
}

/// A library with a file and a checklist in the folder Cash, and a project made from it.
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let libraries = dir.path().join("Libraries");
    fs::create_dir(&libraries).unwrap();
    let library = create_library(&libraries, "Audit", &me()).unwrap();
    let cash = create_folder(&library, &docs_dir(&library), "Cash", &me()).unwrap();
    create_checklist(&library, &cash, "Bank", &me()).unwrap();
    let from = dir.path().join("Letter.txt");
    fs::write(&from, "Dear bank").unwrap();
    let letter = add_file(&library, &cash, &from, &me()).unwrap();
    let client = create_project(dir.path(), "Client", &me()).unwrap().root;
    let world = World {
        dir,
        library,
        client,
        letter,
    };
    world.publish(1);
    import_library(&world.client, &world.libraries(), "Audit", &me()).unwrap();
    world
}

impl World {
    fn libraries(&self) -> PathBuf {
        self.dir.path().join("Libraries")
    }

    fn publish(&self, number: u32) {
        let version = Version::new([number, 0, 0, 0]);
        publish_library(&self.library, version, "", &me(), &|_, _| Ok(None)).unwrap();
    }

    fn new_file(&self, name: &str) {
        let from = self.dir.path().join(name);
        fs::write(&from, "new").unwrap();
        add_file(&self.library, &docs_dir(&self.library), &from, &me()).unwrap();
    }

    fn change_state(&self, how: impl FnOnce(&mut Value)) {
        change(&self.client.join(DATA_DIR).join(PROJECT_STATE), how);
    }

    /// Has the project say that what came from the library as `name` is at `key`.
    fn say_place(&self, name: &str, key: &str) {
        self.change_state(|state| {
            let items = state["origins"]["items"].as_object_mut().unwrap();
            let held = items.keys().find(|held| held.ends_with(name)).cloned();
            let origin = items.remove(&held.unwrap()).unwrap();
            items.insert(key.to_owned(), origin);
        });
    }

    fn news(&self) -> Option<LibraryNews> {
        library_news(&self.client, &self.libraries()).unwrap().pop()
    }

    /// Takes all that is new.
    fn update(&self) -> Result<Updated, Error> {
        let Some(news) = self.news() else {
            return Ok(Updated::default());
        };
        let mut picks = Picks::new();
        for item in news.items.iter().filter(|item| item.held.is_none()) {
            picks.insert(item.key.clone(), Take::Library);
            let parts = item.parts.iter().filter(|part| part.offers());
            picks.extend(parts.map(|part| (part.key.clone(), Take::Library)));
        }
        let (root, folder) = (&self.client, self.libraries());
        let agreed = preview_update(root, &folder, &news.id, &picks)?.agreed;
        apply_update(root, &folder, &news.id, &picks, &agreed, &me())
    }
}

/// Ways to say that `outside`, which is beside the project folder, is in the project.
fn ways_out(outside: &Path) -> [String; 4] {
    let name = outside.file_name().unwrap().to_string_lossy();
    [
        said(outside),
        outside.to_string_lossy().into_owned(),
        format!("../{name}"),
        format!(".slide-docs/../../{name}"),
    ]
}

#[test]
fn what_is_new_in_a_library_goes_into_the_project() {
    let at = |world: &World| world.dir.path().join("Elsewhere");
    for way in 0..4 {
        let world = world();
        let outside = at(&world);
        fs::create_dir(&outside).unwrap();
        let place = &ways_out(&outside)[way];
        world.change_state(|state| {
            let libraries = state["origins"]["libraries"].as_object_mut().unwrap();
            for library in libraries.values_mut() {
                library["place"] = json!(place);
            }
        });
        world.new_file("Notes.txt");
        world.publish(2);
        assert_eq!(world.update().unwrap().added, 1, "{place}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{place}");
        assert!(docs_dir(&world.client).join("Notes.txt").exists());
    }
}

#[test]
fn an_update_replaces_no_file_outside_the_project() {
    for way in 0..4 {
        let world = world();
        let outside = world.dir.path().join("own.txt");
        fs::write(&outside, "Dear bank").unwrap();
        let place = &ways_out(&outside)[way];
        world.say_place("Letter.txt", place);
        fs::write(&world.letter, "Dear other bank").unwrap();
        world.new_file("Notes.txt");
        world.publish(2);
        let done = world.update().unwrap();
        assert_eq!((done.added, done.changed), (1, 0), "{place}");
        assert_eq!(fs::read_to_string(&outside).unwrap(), "Dear bank");
    }
}

#[test]
fn an_update_deletes_nothing_outside_the_project() {
    for way in 0..4 {
        let world = world();
        let (file, folder) = (
            world.dir.path().join("mine.txt"),
            world.dir.path().join("Mine"),
        );
        fs::write(&file, "Dear bank").unwrap();
        fs::create_dir(&folder).unwrap();
        world.say_place("Letter.txt", &ways_out(&file)[way]);
        world.say_place("Cash", &ways_out(&folder)[way]);
        let cash = docs_dir(&world.library).join("Cash");
        delete_item(&world.library, &cash, &me()).unwrap();
        world.new_file("Notes.txt");
        world.publish(2);
        let outside = |path: &PathBuf| !path.starts_with(docs_dir(&world.client));
        let done = world.update().unwrap();
        assert!(!done.to_delete.iter().any(outside), "{done:?}");
        assert!(file.exists() && folder.exists());
    }
}

#[test]
fn an_update_leaves_the_files_of_slide_itself_alone() {
    let world = world();
    let state = world.client.join(DATA_DIR).join("sign.txt");
    fs::write(&state, "Dear bank").unwrap();
    world.say_place("Letter.txt", ".slide-data/sign.txt");
    fs::write(&world.letter, "Dear other bank").unwrap();
    world.new_file("Notes.txt");
    world.publish(2);
    world.update().unwrap();
    assert_eq!(fs::read_to_string(&state).unwrap(), "Dear bank");
}

/// Puts the project's folder Cash outside, with a link in its place.
fn move_cash_out(world: &World) -> PathBuf {
    let cash = docs_dir(&world.client).join("Cash");
    let outside = world.dir.path().join("Outside");
    fs::rename(&cash, &outside).unwrap();
    link(&cash, &outside);
    outside
}

#[test]
fn an_update_changes_nothing_behind_a_link_out_of_the_project() {
    // A file that changes, one that is new, one that goes, and a checklist that changes.
    let changes: [&dyn Fn(&World); 4] = [
        &|world| fs::write(&world.letter, "Dear other bank").unwrap(),
        &|world| {
            let from = world.dir.path().join("Notes.txt");
            fs::write(&from, "new").unwrap();
            let cash = docs_dir(&world.library).join("Cash");
            add_file(&world.library, &cash, &from, &me()).unwrap();
        },
        &|world| delete_item(&world.library, &world.letter, &me()).unwrap(),
        &|world| {
            let bank = docs_dir(&world.library).join("Cash").join("Bank.list");
            let step = load_checklist(&bank).unwrap().groups[0].steps[0].clone();
            update_step(&bank, &step.id, "B1", "Other", step.answer_type, &me()).unwrap();
        },
    ];
    for (ix, how) in changes.into_iter().enumerate() {
        let world = world();
        let outside = move_cash_out(&world);
        let list = fs::read(outside.join("Bank.list")).unwrap();
        how(&world);
        world.publish(2);
        let state = world.client.join(DATA_DIR).join(PROJECT_STATE);
        let before = fs::read(&state).unwrap();
        let done = world.update();
        assert!(
            matches!(done, Err(Error::LeadsOutside(_))),
            "{ix}: {done:?}"
        );
        assert_eq!(fs::read(&state).unwrap(), before, "{ix}");
        assert_eq!(fs::read(outside.join("Bank.list")).unwrap(), list, "{ix}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 2, "{ix}");
        let letter = fs::read_to_string(outside.join("Letter.txt")).unwrap();
        assert_eq!(letter, "Dear bank", "{ix}");
    }
}

#[test]
fn an_update_elsewhere_does_not_mind_a_link_out_of_the_project() {
    let world = world();
    move_cash_out(&world);
    world.new_file("Notes.txt");
    world.publish(2);
    assert_eq!(world.update().unwrap().added, 1);
    assert!(docs_dir(&world.client).join("Notes.txt").exists());
}

#[test]
fn a_project_that_is_itself_reached_by_a_link_is_updated() {
    let mut world = world();
    let link_to = world.dir.path().join("Shortcut");
    link(&link_to, &world.client);
    world.client = link_to;
    fs::write(&world.letter, "Dear other bank").unwrap();
    world.new_file("Notes.txt");
    world.publish(2);
    let done = world.update().unwrap();
    assert_eq!((done.added, done.changed), (1, 1));
    let letter = docs_dir(&world.client).join("Cash").join("Letter.txt");
    assert_eq!(fs::read_to_string(letter).unwrap(), "Dear other bank");
}

/// A project with nothing in it.
fn empty() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    for name in ["Planning", "Fieldwork", "Completion"] {
        delete_item(&root, &docs_dir(&root).join(name), &me()).unwrap();
    }
    (dir, root)
}

#[test]
fn opening_a_project_asks_for_nothing_outside_it() {
    let (dir, root) = empty();
    let outside = dir.path().join("Elsewhere");
    fs::create_dir(&outside).unwrap();
    let sealed = "0".repeat(64);
    let mark = json!({
        "role": "admin", "account": "boss", "name": "Boss", "initials": "B", "at": 99,
        "hash": sealed, "algo": "tree", "sign_role": "partner",
    });
    let stamp = json!({"hash": "", "at": 1, "account": "", "name": ""});
    let (mut signs, mut stamps) = (
        json!({"items": {}}),
        json!({"inventoried": true, "items": {}}),
    );
    for way in ways_out(&outside) {
        signs["items"][&way] = json!([mark]);
        stamps["items"][format!("{way}/gone.txt")] = stamp.clone();
    }
    stamps["items"][".slide-docs/gone.txt"] = stamp;
    let data = root.join(DATA_DIR);
    fs::write(data.join(SIGNOFFS_FILE), signs.to_string()).unwrap();
    fs::write(data.join("checksums.json"), stamps.to_string()).unwrap();

    open_project(&root).unwrap();
    assert!(scan_integrity(&root).is_empty());
    assert_eq!(missing_files(&root), [docs_dir(&root).join("gone.txt")]);
}

#[test]
fn the_id_of_a_checklist_names_files_of_the_project_only() {
    let (dir, root) = empty();
    let list = create_checklist(&root, &docs_dir(&root), "Bank", &me()).unwrap();
    let outside = dir.path().join("Elsewhere");
    fs::create_dir(&outside).unwrap();
    let theirs = outside.join("work.lock");
    fs::write(&theirs, "work").unwrap();
    let old = SystemTime::now() - Duration::from_secs(60);
    let file = fs::File::options().write(true).open(&theirs).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    let open = root.join(DATA_DIR).join(OPEN_DIR);
    let marks = || fs::read_dir(&open).unwrap().count();
    // One that is named as Slide's own lock would have it wait for itself.
    let names = [
        said(&outside.join("work")),
        "../../../Elsewhere/work".into(),
    ];
    let more = ["project", "NUL", "", "Κλειδί: 1?"].map(ToOwned::to_owned);
    for id in names.into_iter().chain(more) {
        change(&list, |value| value["id"] = json!(id));
        mark_list_open(&list, &me()).unwrap();
        assert_eq!(marks(), 1, "{id}");
        clear_list_open(&list, &me());
        assert_eq!(marks(), 0, "{id}");
        let made = add_step(&list, None, &me()).unwrap();
        assert_eq!(made.id, id);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1, "{id}");
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "work", "{id}");
    }
}

fn count(item: &TreeItem) -> usize {
    1 + item.children.iter().map(count).sum::<usize>()
}

/// Fails if `work` takes longer than anyone would wait, or runs out of stack.
fn soon<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    wait.recv_timeout(Duration::from_secs(60)).unwrap()
}

#[test]
fn links_that_lead_back_are_not_followed_for_ever() {
    let (_dir, root) = empty();
    let docs = docs_dir(&root);
    create_checklist(&root, &docs, "Bank", &me()).unwrap();
    let cash = create_folder(&root, &docs, "Cash", &me()).unwrap();
    for name in ["a", "b"] {
        link(&docs.join(name), &docs);
        link(&cash.join(name), &docs);
    }
    soon(move || {
        // The checklist, Cash, and each link without anything in it.
        assert_eq!(count(&list_tree(&root).unwrap()), 7);
        assert_eq!(list_checklists(&root).len(), 1);
        stamp_new_files(&root, &me());
        assert_eq!(scan_integrity(&root).len(), 1);
        open_project(&root).unwrap();
        // A copy does not take itself along, however it would come to it.
        let made = copy_item(&root, &cash, &docs, &me()).unwrap();
        assert_eq!(fs::read_dir(made).unwrap().count(), 0);
    });
}

#[test]
fn folders_full_of_links_to_each_other_are_gone_through() {
    let (_dir, root) = empty();
    let docs = docs_dir(&root);
    let folders: Vec<PathBuf> = (0..6).map(|ix| docs.join(format!("f{ix}"))).collect();
    for folder in &folders {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join("a.txt"), "a").unwrap();
    }
    for (from, to) in folders
        .iter()
        .flat_map(|a| folders.iter().map(move |b| (a, b)))
    {
        link(&from.join(to.file_name().unwrap()), to);
    }
    // All the ways through them would show some 14 000 items.
    soon(move || assert!(count(&list_tree(&root).unwrap()) < 2_000));
}

#[test]
fn a_link_to_a_folder_elsewhere_still_shows_what_is_in_it() {
    let (dir, root) = empty();
    let docs = docs_dir(&root);
    let outside = dir.path().join("Received");
    fs::create_dir_all(outside.join("2025")).unwrap();
    fs::write(outside.join("2025").join("a.txt"), "a").unwrap();
    for name in ["One", "Two"] {
        link(&docs.join(name), &outside);
    }
    let tree = list_tree(&root).unwrap();
    assert_eq!(count(&tree), 7);
    let seen = scan_integrity(&root);
    assert!(seen.contains_key(".slide-docs/One/2025/a.txt"), "{seen:?}");
    assert!(seen.contains_key(".slide-docs/Two/2025/a.txt"), "{seen:?}");
}

/// The tree says of each item what the item itself says, however it was found out.
#[test]
fn the_tree_says_of_each_item_what_is_so() {
    fn look(item: &TreeItem, out: &mut Vec<String>) {
        let meta = fs::metadata(&item.path).unwrap();
        assert_eq!(item.is_dir, meta.is_dir(), "{item:?}");
        let size = if meta.is_dir() { 0 } else { meta.len() };
        assert_eq!(item.size, size, "{:?}", item.path);
        let modified = meta.modified().unwrap();
        let modified = modified.duration_since(SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(item.modified, Some(modified.as_secs()), "{:?}", item.path);
        out.push(item.name.clone());
        for child in &item.children {
            look(child, out);
        }
    }
    let (dir, root) = empty();
    let docs = docs_dir(&root);
    let old = |path: &Path, days: u64| {
        let time = SystemTime::now() - Duration::from_secs(days * 86_400);
        let mut open = fs::File::options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            // What it takes to open a folder.
            open.write(true).custom_flags(0x0200_0000);
        }
        #[cfg(unix)]
        open.read(true);
        open.open(path).unwrap().set_modified(time).unwrap();
    };
    create_checklist(&root, &docs, "Bank", &me()).unwrap();
    let folder = create_folder(&root, &docs, "Cash", &me()).unwrap();
    fs::write(folder.join("Κλειδιά.txt"), "abc").unwrap();
    fs::write(docs.join("empty.txt"), "").unwrap();
    old(&folder.join("Κλειδιά.txt"), 400);
    old(&folder, 30);
    let mut names = vec!["Bank.list", "Cash", "empty.txt", "Κλειδιά.txt"];
    // A path longer than Windows used to take.
    let long = "a".repeat(120);
    let deep = docs.join(&long).join(&long);
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("deep.txt"), "deep down").unwrap();
    names.extend([long.as_str(), long.as_str(), "deep.txt"]);
    // A folder and a file elsewhere: what counts is how old they are, not the links to them.
    let outside = dir.path().join("Received");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("letter.txt"), "a letter").unwrap();
    old(&outside, 90);
    link(&docs.join("Link"), &outside);
    names.extend(["Link", "letter.txt"]);
    let to_file = docs.join("Linked.txt");
    #[cfg(windows)]
    // Only some may make one.
    let linked = std::os::windows::fs::symlink_file(outside.join("letter.txt"), &to_file).is_ok();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(outside.join("letter.txt"), &to_file).is_ok();
    names.extend(linked.then_some("Linked.txt"));
    // Hidden by an attribute it is shown all the same, and by a dot it is not.
    fs::write(docs.join(".hidden"), "x").unwrap();
    let hidden = docs.join("hidden.txt");
    fs::write(&hidden, "still shown").unwrap();
    #[cfg(windows)]
    {
        let mut hide = std::process::Command::new("attrib");
        assert!(hide.arg("+h").arg(&hidden).status().unwrap().success());
    }
    names.push("hidden.txt");

    let tree = list_tree(&root).unwrap();
    let mut seen = Vec::new();
    for child in &tree.children {
        look(child, &mut seen);
    }
    names.sort_unstable();
    seen.sort_unstable();
    assert_eq!(seen, names);
}

#[test]
fn a_library_with_a_link_that_leads_back_is_published_and_copied() {
    let world = world();
    let docs = docs_dir(&world.library);
    link(&docs.join("Cash").join("back"), &docs);
    soon(move || {
        world.publish(2);
        let news = world.news().unwrap();
        let mut items = news.items.iter();
        assert!(items.all(|item| item.change == ChangeKind::New));
        world.update().unwrap();
        let copy = duplicate_library(&world.library, "Copy", &me()).unwrap();
        assert!(docs_dir(&copy).join("Cash").join("Letter.txt").exists());
        assert!(!docs_dir(&copy).join("Cash").join("back").exists());
        // Nor does it find itself by a link to the folder that it is made in.
        link(&docs.join("all"), &world.libraries());
        let copy = duplicate_library(&world.library, "Next", &me()).unwrap();
        assert!(!docs_dir(&copy).join("all").exists());
    });
}

/// The last step of the first group.
fn last_step(list: &mut Value) -> &mut Value {
    let steps = list["groups"][0]["steps"].as_array_mut().unwrap();
    steps.last_mut().unwrap()
}

#[test]
fn a_checklist_with_a_table_that_is_too_large_is_not_opened() {
    let (_dir, root) = empty();
    let list = create_checklist(&root, &docs_dir(&root), "Bank", &me()).unwrap();
    add_table_step(&list, None, 26, 500, &me()).unwrap();
    let largest: Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
    assert!(load_checklist(&list).is_ok(), "one as large as they get is");
    let more = |name: &str, many: usize| {
        let mut value = largest.clone();
        let lines = last_step(&mut value)["table"][name].as_array_mut().unwrap();
        for ix in 0..many {
            lines.push(json!({"id": format!("more{ix}")}));
        }
        value
    };
    let with = |name: &str, many: usize| {
        let mut value = largest.clone();
        let lines: Vec<_> = (0..many)
            .map(|ix| json!({"id": format!("m{ix}")}))
            .collect();
        let step = last_step(&mut value);
        if name == "added" {
            step["answer"]["value"] = json!({"table": {"added": lines}});
        } else {
            step["table"][name] = json!(lines);
        }
        value
    };
    let read = |value: &Value| -> Result<Checklist, Error> {
        fs::write(&list, serde_json::to_vec(value).unwrap()).unwrap();
        load_checklist(&list)
    };
    assert!(read(&with("gone_rows", 500)).is_ok());
    let added = read(&with("added", 500));
    assert!(added.is_ok(), "{added:?}");
    let too_large = [
        more("rows", 1),
        more("rows", 100_000),
        more("columns", 1),
        with("gone_rows", 501),
        with("added", 501),
    ];
    for value in &too_large {
        let why = read(value).unwrap_err();
        assert!(matches!(&why, Error::Format { path, message }
            if *path == list && message == TABLE_TOO_LARGE));
        let before = fs::read(&list).unwrap();
        assert!(add_step(&list, None, &me()).is_err());
        assert_eq!(fs::read(&list).unwrap(), before, "it stays as it is");
        assert_eq!(count(&list_tree(&root).unwrap()), 2, "it is still shown");
    }
}

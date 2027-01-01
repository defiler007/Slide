// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Each file of a project or library damaged in each way that happens: by a power cut, a full disk,
//! a program that syncs, or an editor. Work goes on where it can, nothing is written over what
//! could still be rescued, and with the file back all is as it was.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use arke_project::{
    Actor, AnswerValue, Checklist, DATA_DIR, Error, Figure, ImportInto, ItemIntegrity, Pick, Picks,
    ProjectState, Step, StepPatch, TableEdit, Take, Version, adopt_dropped_lists, apply_update,
    checks_lost, copy_item, create_checklist, create_project, delete_project_tag, docs_dir,
    docs_fingerprint, duplicate_library, edit_table, import_items, join_library, libraries,
    library_changes, library_news, list_checklists, list_tree, load_checklist, load_history,
    load_project, load_signoffs, locked_lists, mark_list_open, missing_files, note_project_open,
    open_project, preview_update, project_summary, publish_library, read_library, rename_item,
    save_answers, save_project_tag, scan_integrity, set_file_tags, set_sign_mark, stamp_new_files,
    unlock_checklist,
};

fn iris() -> Actor {
    Actor {
        account: "HARBOR\\iris".into(),
        name: "Iris Vale".into(),
        initials: "IV".into(),
    }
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

/// What happened to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Harm {
    Empty,
    /// Cut off after this many hundredths of it.
    Cut(usize),
    /// Without its last sign.
    Short,
    /// As long as it was, with nothing in it: what a power cut leaves.
    Zeros,
    /// Some bits turned over in the middle.
    Flipped,
    /// Good JSON of something else.
    Other(&'static str),
    /// Saved by an editor as UTF-16.
    Wide,
    /// Saved by an editor with a mark at its beginning.
    Mark,
    /// Text of an old code page.
    Page,
    /// A folder with its name.
    Folder,
    Missing,
    /// Whole, and nobody may write it. The last of [`Self::ALL`], for all others cannot be read.
    ReadOnly,
}

impl Harm {
    const ALL: [Self; 16] = [
        Self::Empty,
        Self::Cut(1),
        Self::Cut(50),
        Self::Cut(90),
        Self::Short,
        Self::Zeros,
        Self::Flipped,
        Self::Other("null"),
        Self::Other("[]"),
        Self::Other(r#"{"format":"one","id":7,"items":[],"groups":{},"lists":[]}"#),
        Self::Wide,
        Self::Mark,
        Self::Page,
        Self::Folder,
        Self::Missing,
        Self::ReadOnly,
    ];

    /// One of each sort, for files that hold nothing people wrote, and for a library, which is only
    /// read from.
    const SOME: [Self; 7] = [
        Self::Empty,
        Self::Cut(50),
        Self::Zeros,
        Self::Other("[]"),
        Self::Folder,
        Self::Missing,
        Self::ReadOnly,
    ];

    fn bytes(self, whole: &[u8]) -> Option<Vec<u8>> {
        Some(match self {
            Self::Empty => Vec::new(),
            Self::Cut(part) => whole[..whole.len() * part / 100].to_vec(),
            Self::Short => whole[..whole.trim_ascii_end().len() - 1].to_vec(),
            Self::Zeros => vec![0; whole.len()],
            Self::Flipped => {
                let mut bytes = whole.to_vec();
                let middle = bytes.len() / 2;
                for byte in bytes.iter_mut().skip(middle).step_by(3).take(9) {
                    *byte ^= 0x91;
                }
                bytes
            }
            Self::Other(text) => text.into(),
            Self::Wide => {
                let text = String::from_utf8_lossy(whole).into_owned();
                let wide = text.encode_utf16().flat_map(u16::to_le_bytes);
                [0xFF, 0xFE].into_iter().chain(wide).collect()
            }
            Self::Mark => [b"\xEF\xBB\xBF", whole].concat(),
            Self::Page => {
                let mut bytes = whole.to_vec();
                bytes.splice(1..1, *b"\"\xC5\xEB\xE5\": 1, ");
                bytes
            }
            Self::ReadOnly => whole.to_vec(),
            Self::Folder | Self::Missing => return None,
        })
    }

    fn does(self, path: &Path) {
        let whole = fs::read(path).unwrap();
        let bytes = self.bytes(&whole);
        fs::remove_file(path).unwrap();
        if let Some(bytes) = bytes {
            fs::write(path, bytes).unwrap();
        } else if self == Self::Folder {
            fs::create_dir(path).unwrap();
        }
        if self == Self::ReadOnly {
            may_write(path, false);
        }
    }

    /// Whether the file is as this left it.
    fn is_still_there(self, path: &Path, whole: &[u8]) -> bool {
        match self.bytes(whole) {
            Some(bytes) => fs::read(path).is_ok_and(|held| held == bytes),
            None if self == Self::Folder => path.is_dir(),
            None => !path.exists(),
        }
    }

    /// Puts the file back as it was before this.
    fn undo(self, path: &Path, whole: &[u8]) {
        match self {
            Self::Folder => fs::remove_dir_all(path).unwrap(),
            Self::ReadOnly => may_write(path, true),
            _ => {}
        }
        fs::write(path, whole).unwrap();
    }
}

fn may_write(path: &Path, on: bool) {
    let mut held = fs::metadata(path).unwrap().permissions();
    held.set_readonly(!on);
    fs::set_permissions(path, held).unwrap();
}

/// The project and the library that Slide 0.20 wrote, with what the Slide of today adds: results
/// kept with a signature, and marks of what is open.
struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/old/0.20");
        let place = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        for part in ["Harbor", "Libraries"] {
            copy(&from.join(part), &place.dir.path().join(part));
        }
        // A few events are enough.
        for root in [place.root(), place.library()] {
            let events = fs::read_dir(root.join(DATA_DIR).join("history")).unwrap();
            for event in events.skip(3) {
                fs::remove_file(event.unwrap().path()).unwrap();
            }
        }
        let (root, me) = (place.root(), iris());
        let sums = place.list("Completion/Sums.list");
        for on in [false, true] {
            set_sign_mark(&root, &sums, &me, "preparer", on).unwrap();
        }
        note_project_open(&root, &place.list("Cash/Letter.txt"), &me);
        assert!(scan_integrity(&root).len() > 5);
        let marks = [
            "project.json",
            "signoff.json",
            "frozen.json",
            "checksums.json",
            "tree-order.json",
            "opened-files.json",
        ];
        for name in marks {
            assert!(place.data(name).is_file(), "{name}");
        }
        place
    }

    fn again(&self) -> Self {
        let place = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        copy(self.dir.path(), place.dir.path());
        place
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("Harbor")
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("Libraries")
    }

    fn library(&self) -> PathBuf {
        self.folder().join("Basics")
    }

    fn list(&self, name: &str) -> PathBuf {
        docs_dir(&self.root()).join(name)
    }

    fn data(&self, name: &str) -> PathBuf {
        self.root().join(DATA_DIR).join(name)
    }
}

fn step(path: &Path, code: &str) -> Step {
    let list = load_checklist(path).unwrap();
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.find(|step| step.code == code).unwrap().clone()
}

fn write(path: &Path, code: &str, text: &str) -> Result<(), Error> {
    let step = step(path, code);
    let saved = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        value: Some(AnswerValue::Text(text.into())),
        comment: String::new(),
        complete: false,
    };
    save_answers(path, &[saved], &iris()).map(|_| ())
}

/// What people did in a project, which must not go.
struct Work {
    lists: BTreeMap<PathBuf, Checklist>,
    state: ProjectState,
    signed: BTreeSet<String>,
    locked: BTreeSet<String>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    events: usize,
}

impl Work {
    fn of(root: &Path) -> Self {
        let lists = list_checklists(root).into_iter();
        let mut files = BTreeMap::new();
        for name in ["Cash/Letter.txt", "Planning/Minutes.txt"] {
            let path = docs_dir(root).join(name);
            files.insert(path.clone(), fs::read(path).unwrap());
        }
        let marks = load_signoffs(root).into_iter();
        let marks = marks.flat_map(|(key, marks)| {
            let marks = marks.into_iter();
            marks.map(move |mark| format!("{key} {} {} {}", mark.account, mark.sign_role, mark.at))
        });
        Self {
            lists: lists.collect(),
            state: load_project(root).unwrap().state,
            signed: marks.collect(),
            locked: locked_lists(root).unwrap(),
            files,
            events: load_history(root).unwrap().len(),
        }
    }

    /// Whether all of it is in `now`, but for what [`Place::work`] did.
    fn is_in(&self, now: &Self, said: &str) {
        for (path, was) in &self.lists {
            let Some(list) = now.lists.get(path) else {
                panic!("{said}: {} went", path.display());
            };
            assert_eq!((&list.id, &list.title), (&was.id, &was.title), "{said}");
            assert_eq!(list.frozen, was.frozen, "{said}: results of {}", was.title);
            let steps = |list: &Checklist| -> Vec<Step> {
                let groups = list.groups.iter();
                groups.flat_map(|group| group.steps.clone()).collect()
            };
            assert_eq!(steps(list).len(), steps(was).len(), "{said}: {}", was.title);
            for (is, was) in steps(list).iter().zip(&steps(was)) {
                if was.code == "BAN-020" {
                    continue;
                }
                let mut was = was.clone();
                was.tags.retain(|tag| *tag != CASH_WORK);
                let mut is = is.clone();
                is.tags.retain(|tag| *tag != CASH_WORK);
                assert_eq!(is, was, "{said}");
            }
        }
        let tags = |state: &ProjectState| -> Vec<String> {
            let tags = state.tags.iter().filter(|tag| tag.id != CASH_WORK);
            tags.map(|tag| tag.name.clone()).collect()
        };
        let (is, was) = (&now.state, &self.state);
        assert!(tags(is).starts_with(&tags(was)), "{said}: {:?}", is.tags);
        assert_eq!(is.members, was.members, "{said}");
        assert_eq!(is.details, was.details, "{said}");
        assert_eq!(is.policies, was.policies, "{said}");
        assert_eq!(is.origins.libraries, was.origins.libraries, "{said}");
        for (key, origin) in &was.origins.items {
            assert_eq!(is.origins.items.get(key), Some(origin), "{said}: {key}");
        }
        for (key, tags) in &was.file_tags {
            if *tags != [CASH_WORK] {
                assert_eq!(is.file_tags.get(key), Some(tags), "{said}: tags of {key}");
            }
        }
        let gone: Vec<_> = self.signed.difference(&now.signed).collect();
        assert!(gone.is_empty(), "{said}: sign-offs went: {gone:?}");
        assert!(self.locked.is_subset(&now.locked), "{said}");
        for (path, bytes) in &self.files {
            assert_eq!(
                &fs::read(path).unwrap(),
                bytes,
                "{said}: {}",
                path.display()
            );
        }
        assert!(now.events >= self.events, "{said}: {}", now.events);
    }
}

/// The tag that is deleted.
const CASH_WORK: u64 = 2;

/// What of the work in a project was refused, by what it was.
type Refused = BTreeMap<&'static str, String>;

impl Place {
    /// What a page reads as it opens a project and shows it.
    fn look(&self) {
        let root = self.root();
        let me = iris();
        let _ = open_project(&root.join("Harbor.slide"));
        let _ = adopt_dropped_lists(&root);
        stamp_new_files(&root, &me);
        let _ = list_tree(&root);
        let _ = scan_integrity(&root);
        let _ = project_summary(&root);
        let _ = missing_files(&root);
        let _ = docs_fingerprint(&root);
        let _ = load_history(&root);
        let _ = library_news(&root, &self.folder());
    }

    /// A bit of everything that people do in one, away from what is damaged.
    fn work(&self) -> Refused {
        self.look();
        let (root, me) = (self.root(), iris());
        let docs = docs_dir(&root);
        let bank = self.list("Cash/Bank.list");
        let planning = self.list("Planning/Planning.list");
        let mut refused = Refused::new();
        let mut done = |what, result: Result<(), Error>| {
            if let Err(error) = result {
                refused.insert(what, format!("{error} ({error:?})"));
            }
        };
        if bank.is_file() && load_checklist(&bank).is_ok() {
            done("answer", write(&bank, "BAN-020", "None"));
        }
        let opened = mark_list_open(&planning, &me);
        done("open", opened);
        arke_project::clear_list_open(&planning, &me);
        let sign = |on| set_sign_mark(&root, &planning, &me, "preparer", on).map(|_| ());
        done("sign", sign(true));
        let made = create_checklist(&root, &docs, "New", &me);
        done("create", made.map(|_| ()));
        let copied = copy_item(&root, &planning, &docs.join("Completion"), &me);
        done("copy", copied.map(|_| ()));
        // There and back.
        let minutes = self.list("Planning/Minutes.txt");
        let renamed = rename_item(&root, &minutes, "Meeting", &me);
        done(
            "rename",
            renamed.and_then(|path| rename_item(&root, &path, "Minutes", &me).map(|_| ())),
        );
        let tagged = save_project_tag(&root, &me, None, "New", "", 0);
        done("tag", tagged.map(|_| ()));
        let tagged = set_file_tags(&root, &minutes, &[1], None, &me);
        done("tag a file", tagged.map(|_| ()));
        done(
            "delete a tag",
            delete_project_tag(&root, CASH_WORK, &me).map(|_| ()),
        );
        let planned = docs.join("Planning");
        let imported = read_library(&self.library()).and_then(|stock| {
            let into = ImportInto::Folder(&planned);
            import_items(&root, &self.library(), &Pick::all(&stock), into, &me)
        });
        done(
            "import",
            imported.and_then(|done| done.failed.map_or(Ok(()), Err)),
        );
        self.look();
        refused
    }
}

/// Does `work` for each of `harms`, a few at a time: most of the time goes to waiting for the disk.
fn each(harms: &[Harm], work: impl Fn(Harm) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(harm) = harms.get(next.fetch_add(1, Ordering::Relaxed)) {
                    work(*harm);
                }
            });
        }
    });
}

/// Damages a file of the project in each way.
///
/// - `may_heal`: Slide may write it anew, for it holds nothing that people did.
/// - `goes_on`: whether this work has to be possible all the same.
fn harm_project(
    file: impl Fn(&Place) -> PathBuf + Sync,
    harms: &[Harm],
    may_heal: bool,
    goes_on: impl Fn(Harm, &str) -> bool + Sync,
) {
    let base = Place::new();
    each(harms, |harm| {
        // Where there is no file, none is written over. Windows alone keeps a read-only one from
        // being replaced: elsewhere it goes by the folder.
        let may_be_new = harm == Harm::Missing || !cfg!(windows) && harm == Harm::ReadOnly;
        let may_heal = may_heal || may_be_new;
        let place = base.again();
        let path = file(&place);
        let whole = fs::read(&path).unwrap();
        let was = Work::of(&place.root());
        harm.does(&path);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let said = format!("{name}, {harm:?}");
        let refused = place.work();
        for (what, why) in &refused {
            assert!(!goes_on(harm, what), "{said}: {what}: {why}");
        }
        if !may_heal {
            assert!(
                harm.is_still_there(&path, &whole),
                "{said}: was written over"
            );
        }
        if harm.is_still_there(&path, &whole) || harm == Harm::Missing {
            harm.undo(&path, &whole);
        } else if harm == Harm::ReadOnly {
            may_write(&path, true);
        }
        was.is_in(&Work::of(&place.root()), &said);
        let marks = scan_integrity(&place.root());
        let sums = &marks[".slide-docs/Completion/Sums.list"];
        assert!(
            may_heal || matches!(sums, ItemIntegrity::Signed(_)),
            "{said}: {sums:?}"
        );
    });
}

/// Whether the error is about the file at `path`.
fn names(error: &Error, path: &Path) -> bool {
    match error {
        Error::Io { path: about, .. } | Error::Format { path: about, .. } => about == path,
        _ => false,
    }
}

#[test]
fn a_damaged_project_file_says_so_and_stops_all_work() {
    harm_project(
        |place| place.root().join("Harbor.slide"),
        &Harm::ALL,
        false,
        |harm, _| harm == Harm::ReadOnly,
    );
}

#[test]
fn a_damaged_project_state_says_so_and_stops_all_work() {
    harm_project(
        |place| place.data("project.json"),
        &Harm::ALL,
        false,
        |_, _| false,
    );
}

#[test]
fn a_project_that_cannot_be_read_names_the_file() {
    let base = Place::new();
    each(&Harm::ALL[..15], |harm| {
        for name in ["Harbor.slide", ".slide-data/project.json"] {
            let place = base.again();
            let path = place.root().join(name);
            harm.does(&path);
            let error = load_project(&place.root()).unwrap_err();
            let is_gone = matches!(harm, Harm::Missing | Harm::Folder) && name == "Harbor.slide";
            assert!(
                names(&error, &path) || (is_gone && matches!(error, Error::NotProject(_))),
                "{name}, {harm:?}: {error:?}"
            );
        }
    });
}

#[test]
fn a_damaged_checklist_keeps_no_other_from_being_worked_in() {
    harm_project(
        |place| place.list("Completion/Open points.list"),
        &Harm::ALL,
        false,
        |_, _| true,
    );
}

#[test]
fn a_damaged_checklist_names_its_file() {
    let base = Place::new();
    each(&Harm::ALL[..15], |harm| {
        let place = base.again();
        let path = place.list("Completion/Open points.list");
        harm.does(&path);
        let error = load_checklist(&path).unwrap_err();
        assert!(names(&error, &path), "{harm:?}: {error:?}");
        let error = edit_table(&path, "any", &[TableEdit::FixRows(true)], &iris()).unwrap_err();
        assert!(names(&error, &path), "{harm:?}: {error:?}");
    });
}

#[test]
fn a_damaged_signed_checklist_is_still_known_as_signed() {
    harm_project(
        |place| place.list("Completion/Sums.list"),
        &Harm::ALL,
        false,
        |_, _| true,
    );
}

#[test]
fn damaged_sign_offs_are_not_written_over() {
    harm_project(
        |place| place.data("signoff.json"),
        &Harm::ALL,
        false,
        // Nobody can tell which checklists are locked.
        |harm, what| match what {
            "open" | "tag" => true,
            // Nor what is kept of a former file of the name, which may only be away for a moment.
            "create" => harm != Harm::Folder,
            _ => false,
        },
    );
}

#[test]
fn damaged_kept_results_are_not_written_over() {
    // A folder is waited for each time, as if someone were just replacing the file.
    let harms = Harm::ALL.into_iter().filter(|harm| *harm != Harm::Folder);
    let harms: Vec<Harm> = harms.collect();
    harm_project(
        |place| place.data("frozen.json"),
        &harms,
        false,
        // None are needed for these.
        |_, what| !["sign", "delete a tag"].contains(&what),
    );
}

#[test]
fn a_damaged_record_of_checks_holds_nothing_up() {
    harm_project(
        |place| place.data("checksums.json"),
        &Harm::SOME,
        true,
        |_, _| true,
    );
}

#[test]
fn a_damaged_order_of_the_tree_holds_nothing_up() {
    harm_project(
        |place| place.data("tree-order.json"),
        &Harm::SOME,
        true,
        // All is there after the import, and it says that the order could not be kept.
        |harm, what| !matches!(harm, Harm::Folder | Harm::ReadOnly) || what != "import",
    );
}

#[test]
fn a_damaged_mark_of_what_is_open_holds_nothing_up() {
    harm_project(
        |place| place.data("opened-files.json"),
        &Harm::SOME,
        true,
        |_, _| true,
    );
}

#[test]
fn a_damaged_copy_of_what_came_from_a_library_holds_nothing_up() {
    let origin = |place: &Place| {
        let mut files = fs::read_dir(place.data("origins")).unwrap();
        files.next().unwrap().unwrap().path()
    };
    harm_project(origin, &Harm::SOME, false, |_, _| true);
}

#[test]
fn a_damaged_event_holds_nothing_up() {
    let event = |place: &Place| {
        let files = fs::read_dir(place.data("history")).unwrap();
        files.map(|file| file.unwrap().path()).min().unwrap()
    };
    harm_project(event, &Harm::SOME, false, |_, _| true);
}

/// A lock that a crash left, of any age and with anything in it, and marks of open checklists.
#[test]
fn what_a_crash_left_behind_holds_nothing_up() {
    let base = Place::new();
    for text in ["", "\0\0\0\0", "4294967295-x"] {
        let place = base.again();
        let was = Work::of(&place.root());
        for name in ["locks", "open"] {
            fs::create_dir_all(place.data(name)).unwrap();
        }
        let old = std::time::SystemTime::now() - std::time::Duration::from_hours(1);
        for name in [
            "project",
            "signoff",
            "checksums",
            "order",
            "opened",
            "frozen",
            "adopt",
        ] {
            let path = place.data("locks").join(format!("{name}.lock"));
            fs::write(&path, text).unwrap();
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(old).unwrap();
        }
        fs::write(place.data("open").join("left.json"), text).unwrap();
        let refused = place.work();
        assert!(refused.is_empty(), "{text:?}: {refused:?}");
        was.is_in(&Work::of(&place.root()), text);
    }
}

/// Damages a file of the library in each way, and takes from it and from another one.
fn harm_library(name: &str) {
    let base = Place::new();
    duplicate_library(&base.library(), "Second", &iris()).unwrap();
    each(&Harm::SOME, |harm| {
        let place = base.again();
        let path = place.library().join(name);
        let whole = fs::read(&path).unwrap();
        let said = format!("{name}, {harm:?}");
        let was = Work::of(&place.root());
        harm.does(&path);
        let (root, me) = (place.root(), iris());
        let held = libraries(&place.folder()).unwrap();
        assert!(
            held.iter().any(|library| library.name == "Second"),
            "{said}"
        );
        let _ = join_library(&place.library(), &me);
        let _ = library_changes(&place.library());
        if let Ok(news) = library_news(&root, &place.folder()) {
            for news in news {
                let items = news.items.iter();
                let picks: Picks = items
                    .flat_map(|item| {
                        let parts = item.parts.iter().map(|part| part.key.clone());
                        parts.chain([item.key.clone()])
                    })
                    .map(|key| (key, Take::Merge))
                    .collect();
                if let Ok(preview) = preview_update(&root, &place.folder(), &news.id, &picks) {
                    let agreed = &preview.agreed;
                    let _ = apply_update(&root, &place.folder(), &news.id, &picks, agreed, &me);
                }
            }
        }
        // A new project from either: what comes is whole, and the good one gives everything.
        for (client, library) in [("One", "Basics"), ("Two", "Second")] {
            let made = create_project(place.dir.path(), client, &me).unwrap().root;
            let result = arke_project::import_library(&made, &place.folder(), library, &me);
            if library == "Second" {
                let left = result.unwrap();
                assert!(
                    left.unread.is_empty() && left.failed.is_none(),
                    "{said}: {left:?}"
                );
                assert_eq!(list_checklists(&made).len(), 2, "{said}");
            }
            for (path, _) in list_checklists(&made) {
                load_checklist(&path).unwrap();
            }
        }
        let next = Version::new([3, 0, 0, 0]);
        let published = publish_library(&place.library(), next, "", &me, &|_, _| Ok(None));
        if harm != Harm::Missing {
            assert!(
                harm.is_still_there(&path, &whole),
                "{said}: was written over, {published:?}"
            );
        }
        if harm == Harm::ReadOnly {
            may_write(&path, true);
        }
        let now = Work::of(&root);
        for (path, list) in &was.lists {
            for (old, new) in list.groups.iter().zip(&now.lists[path].groups) {
                for step in &old.steps {
                    let held = new.steps.iter().find(|held| held.id == step.id);
                    let held = held.unwrap_or_else(|| panic!("{said}: {} went", step.code));
                    assert_eq!(held.answer.value, step.answer.value, "{said}");
                    assert_eq!(held.answer.comment, step.answer.comment, "{said}");
                }
            }
        }
        assert!(was.signed.is_subset(&now.signed), "{said}");
    });
}

#[test]
fn a_library_with_a_damaged_file_of_its_own_stops_no_other() {
    harm_library("Basics.slidelib");
}

#[test]
fn a_library_with_a_damaged_state_stops_no_other() {
    harm_library(".slide-data/project.json");
}

#[test]
fn a_library_with_a_damaged_record_of_its_versions_stops_no_other() {
    harm_library(".slide-data/library.json");
}

#[test]
fn a_library_with_a_damaged_checklist_stops_no_other() {
    harm_library(".slide-docs/Cash/Bank.list");
}

/// Without the record of checks nothing can be said of changes from outside. That is told, and a
/// new record is made only by who may.
#[test]
fn a_record_of_checks_that_is_lost_is_said_in_each_case() {
    let base = Place::new();
    each(&Harm::ALL, |harm| {
        let place = base.again();
        harm.does(&place.data("checksums.json"));
        place.look();
        let is_there = matches!(harm, Harm::ReadOnly | Harm::Folder);
        assert_eq!(checks_lost(&place.root()), !is_there, "{harm:?}");
        if is_there {
            return;
        }
        arke_project::rebuild_checks(&place.root(), &iris()).unwrap();
        assert!(!checks_lost(&place.root()), "{harm:?}");
        assert_eq!(locked_lists(&place.root()).unwrap().len(), 1);
        unlock_checklist(&place.list("Completion/Sums.list"), "", &iris()).unwrap();
    });
}

/// Another program holds the file for a moment, such as one that syncs or looks for viruses. What is
/// noted then is not worth the loss of what is in it.
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_read_just_now_is_not_begun_anew() {
    use std::os::windows::fs::OpenOptionsExt as _;

    const DELETE: u32 = 4;
    let (place, me) = (Place::new(), iris());
    let root = place.root();
    let (planning, minutes) = (
        place.list("Planning/Planning.list"),
        place.list("Planning/Minutes.txt"),
    );
    arke_project::place_item(
        &root,
        &minutes,
        minutes.parent().unwrap(),
        Some(&planning),
        &me,
    )
    .unwrap();
    for name in ["tree-order.json", "opened-files.json"] {
        let path = place.data(name);
        let whole = fs::read(&path).unwrap();
        // It can still be replaced, as over a network.
        let held = fs::File::options()
            .read(true)
            .share_mode(DELETE)
            .open(&path);
        let held = held.unwrap();
        assert!(fs::read(&path).is_err());
        note_project_open(&root, &minutes, &me);
        let _ = rename_item(&root, &planning, "Plan", &me);
        let _ = rename_item(
            &root,
            &planning.with_file_name("Plan.list"),
            "Planning",
            &me,
        );
        drop(held);
        assert_eq!(fs::read(&path).unwrap(), whole, "{name}");
    }
}

/// Without the loans the sums would be signed as `#REF!`, and stay so when the loans are back.
#[test]
fn nothing_is_signed_that_works_with_a_checklist_that_cannot_be_read() {
    let base = Place::new();
    let sums = |place: &Place| place.list("Completion/Sums.list");
    unlock_checklist(&sums(&base), "", &iris()).unwrap();
    let sign =
        |place: &Place| set_sign_mark(&place.root(), &sums(place), &iris(), "preparer", true);
    each(&Harm::ALL, |harm| {
        let place = base.again();
        let loans = place.list("Fieldwork/Loans.list");
        let whole = fs::read(&loans).unwrap();
        harm.does(&loans);
        let signed = sign(&place);
        // One that is gone, or that has something else in it, may never have been a checklist.
        let may_sign = matches!(
            harm,
            Harm::Missing | Harm::ReadOnly | Harm::Folder | Harm::Other(_)
        );
        if may_sign {
            return;
        }
        let error = signed.unwrap_err();
        assert!(names(&error, &loans), "{harm:?}: {error:?}");
        harm.undo(&loans, &whole);
        sign(&place).unwrap();
        let mut list = list_checklists(&place.root()).into_iter();
        let (_, list) = list.rfind(|(path, _)| *path == sums(&place)).unwrap();
        assert_eq!(list.frozen[0].figure(), Figure::read("15000"), "{harm:?}");
    });
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reports that lie in another project than the one their cells come from, and projects that are
//! there but cannot be read.

use std::fs;

use arke_project::{DATA_DIR, create_library, duplicate_library, import_library, slide_file};

use super::*;

/// A library with a tag, and a report of all kinds of cells beside its checklist.
struct Library {
    client: Client,
    report: Report,
}

/// Slide keeps no answers of steps in a library, but what is in its tables.
const WANTED: [&str; 5] = ["", "5%", "7", "5", "10"];

impl Library {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = create_library(dir.path(), "Audit", &me()).unwrap();
        let client = Client::of(dir, root);
        client.write("A1", "5");
        client.write("A2", "7");
        let state = save_project_tag(&client.root, &me(), None, "Cash", "", 0).unwrap();
        let cash = state.tags.last().unwrap().id;
        let cells = [client.at("A1")];
        set_cell_tags(&client.path, &client.table, &cells, &[cash], None, &me()).unwrap();
        let source = Snapshot::read(&client.root).unwrap();
        let mut report = client.report(vec![
            client.link("answer", &client.text, None),
            client.link("cell", &client.table, Some(client.at("B2"))),
        ]);
        report.tags = source.tags().to_vec();
        let code = client.step(&client.table).code;
        for (id, typed) in [
            ("direct", format!("='{code}'!A2+0")),
            ("tag", "=SUMTAG(\"Cash\")".to_owned()),
            ("own", "=R4*2".to_owned()),
        ] {
            let formula = Names::new(&report, Some(&source), &GREEK).read(&typed);
            let formula = formula.unwrap();
            report.cells.push(cell_of(id, Kind::Formula { formula }));
        }
        report.places = places_now(&report, &source);
        assert_eq!(texts(&client.shown(&report)), WANTED);
        Self { client, report }
    }

    /// A project with all that is in the library, which has other answers.
    fn project(&self) -> PathBuf {
        let folder = self.client.dir.path();
        let root = create_project(folder, "Client", &me()).unwrap().root;
        import_library(&root, folder, "Audit", &me()).unwrap();
        root
    }

    fn follow(&self, root: &Path) -> (Live, Receiver<Update>) {
        let (mut live, heard) = live();
        let path = docs_dir(root).join("Letter.slidereport");
        live.follow(self.report.clone(), vec![path]);
        (live, heard)
    }
}

fn project_of(root: &Path) -> ProjectRef {
    let project = load_project(root).unwrap();
    ProjectRef {
        id: project.file.id,
        name: project.file.name,
        path: root.to_path_buf(),
    }
}

fn why(shown: &[Shown]) -> Vec<Option<Gone>> {
    shown.iter().map(|cell| cell.gone).collect()
}

/// The checklist in `root` that came from the library.
fn planning(root: &Path) -> (PathBuf, Checklist) {
    let path = docs_dir(root).join("Planning.list");
    let list = load_checklist(&path).unwrap();
    (path, list)
}

/// The id that a step of the library has there.
fn here(list: &Checklist, step: &str) -> String {
    let parts = &list.library.as_ref().unwrap().parts;
    let mut parts = parts.iter().filter(|(_, part)| part.id == step);
    parts.next().unwrap().0.clone()
}

#[test]
fn a_report_that_came_with_a_library_says_so_and_can_be_linked() {
    let library = Library::new();
    let root = library.project();
    let (path, list) = planning(&root);
    let (table, text) = (
        here(&list, &library.client.table),
        here(&list, &library.client.text),
    );
    let (_live, heard) = library.follow(&root);
    let update = next(&heard, |_| true);
    assert_eq!(texts(&update.cells), WANTED, "of the library");
    assert_eq!(why(&update.cells), [Some(Gone::Elsewhere); 5]);
    let around = update.elsewhere.unwrap();
    assert_eq!(around.project, project_of(&root));
    assert_eq!(around.cells, ["answer", "cell", "direct", "tag"]);

    // Something is written in the project, and one of the steps is deleted.
    let place = list.step(&table).unwrap().grid(None).unwrap().rows[0].cells[0]
        .id
        .clone();
    let edit = TableEdit::Write(vec![(place, "40".into())]);
    edit_table(&path, &table, &[edit], &me()).unwrap();
    delete_steps(&path, &[text], &me()).unwrap();
    let update = next(&heard, |update| {
        update.elsewhere.as_ref().unwrap().cells.len() == 3
    });
    assert_eq!(texts(&update.cells), WANTED, "nothing of the project");

    let source = Snapshot::read(&root).unwrap();
    let (linked, cells) = library.report.moved_to(project_of(&root), &source);
    assert_eq!(cells, ["cell", "direct", "tag"]);
    assert_eq!(linked.project, Some(project_of(&root)));
    let shown = work_out(&linked, Ok(&source), &GREEK);
    assert_eq!(texts(&shown)[1..], ["5%", "7", "40", "80"]);
    let list = Some(Gone::List);
    assert_eq!(why(&shown), [list, None, None, None, None]);
}

/// Which of the two is meant nobody knows.
#[test]
fn nothing_is_linked_by_itself_to_one_of_two_copies() {
    let library = Library::new();
    let root = library.project();
    import_library(&root, library.client.dir.path(), "Audit", &me()).unwrap();
    let source = Snapshot::read(&root).unwrap();
    let (linked, cells) = library.report.moved_to(project_of(&root), &source);
    assert_eq!(cells, ["tag"], "it goes by its name");
    let shown = work_out(&linked, Ok(&source), &GREEK);
    assert!(shown[..3].iter().all(|cell| cell.gone == Some(Gone::List)));
}

/// It has new ids for all, and nothing that says which they were.
#[test]
fn a_report_in_a_duplicate_of_its_library_says_so() {
    let library = Library::new();
    let root = duplicate_library(&library.client.root, "Second", &me()).unwrap();
    let (_live, heard) = library.follow(&root);
    let update = next(&heard, |_| true);
    assert_eq!(why(&update.cells), [Some(Gone::Elsewhere); 5]);
    assert_eq!(update.elsewhere.unwrap().project.name, "Second");
    let source = Snapshot::read(&root).unwrap();
    let mut report = library.report.clone();
    // A tag that the other one does not have must not pass for the one with the same number.
    report.tags[0].name = "Bank".into();
    let (linked, cells) = report.moved_to(project_of(&root), &source);
    assert!(cells.is_empty());
    let shown = work_out(&linked, Ok(&source), &GREEK);
    assert_eq!(shown[3].text, "#REF!");
    assert!(shown[..3].iter().all(|cell| cell.gone == Some(Gone::List)));
}

/// The library is on another computer.
#[test]
fn a_report_from_a_library_that_is_away_says_where_it_is() {
    let library = Library::new();
    let root = library.project();
    fs::rename(&library.client.root, library.client.dir.path().join("Away")).unwrap();
    let (_live, heard) = library.follow(&root);
    let update = next(&heard, |_| true);
    assert_eq!(why(&update.cells), [Some(Gone::Elsewhere); 5]);
    assert_eq!(update.away, Some(Gone::Project));
    assert_eq!(update.elsewhere.unwrap().cells.len(), 4);
}

/// What a report shows at once, with its project at `client`, if it lies at `place`.
fn first(client: &Client, place: Option<PathBuf>) -> (Option<Gone>, Option<Gone>) {
    let report = client.report(vec![client.link("a", &client.text, None)]);
    first_of(report, place)
}

fn first_of(report: Report, place: Option<PathBuf>) -> (Option<Gone>, Option<Gone>) {
    let (mut live, heard) = live();
    live.follow(report, place.into_iter().collect());
    let update = next(&heard, |_| true);
    (update.cells[0].gone, update.away)
}

#[test]
fn a_project_that_is_there_but_cannot_be_read_is_not_called_lost() {
    let client = Client::new();
    let report = client.report(vec![client.link("a", &client.text, None)]);
    let show = |place: Option<PathBuf>| first_of(report.clone(), place);
    let inside = || Some(docs_dir(&client.root).join("Letter.slidereport"));
    let both = |why| (Some(why), Some(why));
    assert_eq!(first(&client, None), (None, None));
    let state = client.root.join(DATA_DIR).join("project.json");
    let entry = slide_file(&client.root).unwrap();
    for path in [&state, &entry] {
        let whole = fs::read_to_string(path).unwrap();
        let newer = whole.replacen("\"format\": 1", "\"format\": 99", 1);
        assert_ne!(newer, whole);
        fs::write(path, newer).unwrap();
        assert_eq!(show(None), both(Gone::Newer));
        assert_eq!(show(inside()), both(Gone::Newer));
        fs::write(path, "{").unwrap();
        assert_eq!(show(None), both(Gone::Unreadable));
        assert_eq!(show(inside()), both(Gone::Unreadable));
        fs::write(path, whole).unwrap();
    }
    // A folder around it with a damaged project has nothing to do with it.
    let outer = client.dir.path();
    fs::create_dir(outer.join(DATA_DIR)).unwrap();
    fs::write(outer.join("Other.slide"), "{").unwrap();
    fs::rename(&client.root, outer.join("Moved")).unwrap();
    assert_eq!(show(None), both(Gone::Project));
}

/// Last year's copy of a project has the same id. It must not stand in for the one that the report
/// is in, while that cannot be read.
#[test]
fn a_damaged_project_is_not_replaced_by_its_copy() {
    let client = Client::new();
    let report = client.report(vec![client.link("a", &client.text, None)]);
    let year = client.dir.path().join("This year");
    copy(&client.root, &year);
    fs::write(year.join(DATA_DIR).join("project.json"), "{").unwrap();
    let place = docs_dir(&year).join("Letter.slidereport");
    let (gone, _) = first_of(report, Some(place));
    assert_eq!(gone, Some(Gone::Unreadable));
}

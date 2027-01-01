// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tags on the cells of tables, and the functions that go by them.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is not as it should be"
)]

use std::fs;
use std::path::{Path, PathBuf};

use arke_project::{
    Actor, AddedRow, AnswerType, AnswerValue, BadFormula, Book, CellId, Checklist, Error, Fault,
    Figure, Hidden, NumberStyle, Placed, ProjectTag, RuleWhen, Shape, Step, StepPatch, StepRule,
    TableEdit, TableEntries, TagFigures, Take, Verdict, Version, add_step, answer_cell,
    apply_update, copy_checklist, create_checklist, create_library, create_project, docs_dir,
    edit_table, import_library, library_news, load_checklist, load_project, preview_update,
    publish_library, replace_table, save_answers, save_project_tag, set_cell_tags, set_step_rules,
    set_step_tags, set_table, update_step,
};

fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

/// A folder with a project, or a library, and a checklist in it.
struct Place {
    root: PathBuf,
    list: PathBuf,
}

impl Place {
    /// With as many tables of three columns and five rows.
    fn of(root: PathBuf, tables: usize) -> Self {
        let list = create_checklist(&root, &docs_dir(&root), "Audit", &me()).unwrap();
        for _ in 1..tables {
            add_step(&list, None, &me()).unwrap();
        }
        let out = Self { root, list };
        for step in out.steps() {
            set_table(&out.list, &step.id, 3, 5, &me()).unwrap();
        }
        out
    }

    fn project(dir: &Path, tables: usize) -> Self {
        Self::of(create_project(dir, "Client", &me()).unwrap().root, tables)
    }

    fn steps(&self) -> Vec<Step> {
        let groups = load_checklist(&self.list).unwrap().groups;
        groups.into_iter().flat_map(|group| group.steps).collect()
    }

    fn tags(&self) -> Vec<ProjectTag> {
        load_project(&self.root).unwrap().state.tags
    }

    fn tag(&self, name: &str) -> u64 {
        let state = save_project_tag(&self.root, &me(), None, name, "", 1).unwrap();
        state.tags.last().unwrap().id
    }

    fn placed(list: &Checklist) -> [Placed<'_>; 1] {
        [Placed { list, tags: &[] }]
    }

    fn cell(&self, step: usize, place: &str) -> CellId {
        let step = &self.steps()[step];
        let grid = step.grid(step.answer.value.as_ref()).unwrap();
        let column = usize::from(place.as_bytes()[0] - b'A');
        let row: usize = place[1..].parse().unwrap();
        grid.rows[row - 1].cells[column].id.clone()
    }

    fn put_tags(&self, step: usize, cells: &[&str], tags: &[u64]) {
        let cells: Vec<CellId> = cells.iter().map(|place| self.cell(step, place)).collect();
        let step = &self.steps()[step].id;
        set_cell_tags(&self.list, step, &cells, tags, None, &me()).unwrap();
    }

    fn book(&self) -> Book {
        Book::of_lists([&load_checklist(&self.list).unwrap()]).with_tags(&self.tags())
    }

    fn read(&self, step: usize, place: &str, typed: &str) -> Result<String, BadFormula> {
        let id = &self.steps()[step].id;
        let style = NumberStyle::default();
        self.book().read(id, &self.cell(step, place), typed, &style)
    }

    fn write(&self, step: usize, place: &str, typed: &str) {
        let text = if typed.starts_with('=') {
            self.read(step, place, typed).unwrap()
        } else {
            typed.to_owned()
        };
        let edit = TableEdit::Write(vec![(self.cell(step, place), text)]);
        edit_table(&self.list, &self.steps()[step].id, &[edit], &me()).unwrap();
    }

    fn typed(&self, step: usize, place: &str) -> String {
        let (held, cell) = (&self.steps()[step], self.cell(step, place));
        let grid = held.grid(held.answer.value.as_ref()).unwrap();
        let text = grid.cell(&cell).unwrap().text.clone();
        self.book()
            .typed(&held.id, &cell, &text, &NumberStyle::default())
    }

    fn figure(&self, step: usize, place: &str, hidden: &Hidden) -> Figure {
        let held = &self.steps()[step];
        let mut grid = held.grid(held.answer.value.as_ref()).unwrap();
        let sums = self.book().work_out(&[&held.id], hidden);
        sums.put_in(&held.id, &mut grid);
        let cell = grid.cell(&self.cell(step, place)).unwrap();
        cell.figure.clone()
    }

    fn shown(&self, step: usize, place: &str) -> String {
        let figure = self.figure(step, place, &Hidden::default());
        figure.shown(None, &NumberStyle::default())
    }

    fn format(&self) -> u64 {
        let text = fs::read_to_string(&self.list).unwrap();
        let list: serde_json::Value = serde_json::from_str(&text).unwrap();
        list["format"].as_u64().unwrap()
    }
}

#[test]
fn formulas_go_by_the_tags_on_cells() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 2);
    let (cash, one) = (place.tag("Cash"), place.tag("Say \"it\", now"));
    for (cell, text) in [("A1", "100"), ("A2", "20"), ("B4", "3"), ("C1", "Name")] {
        place.write(0, cell, text);
    }
    place.put_tags(0, &["A1", "A2", "B4", "C1"], &[cash]);
    place.put_tags(0, &["B4"], &[cash, one]);
    place.write(1, "A1", "=sumtag(\"cash\")");
    place.write(1, "A2", "=COUNTTAG( Cash )*2");
    place.write(1, "A3", "=TAGVALUE(\"say \"\"IT\"\", now\")+1");
    place.write(1, "A4", "=IFERROR(TAGVALUE(\"Cash\"),\"many\")");
    place.write(1, "A5", "=TAGVALUE(\"Cash\")");
    assert_eq!(place.shown(1, "A1"), "123");
    assert_eq!(place.shown(1, "A2"), "8");
    assert_eq!(place.shown(1, "A3"), "4");
    assert_eq!(place.shown(1, "A4"), "many");
    let hidden = Hidden::default();
    assert_eq!(
        place.figure(1, "A5", &hidden),
        Figure::Fault(Fault::ManyTagged)
    );
    // It is written the way it is meant, with the tag as it is called now.
    assert_eq!(place.typed(1, "A2"), "=COUNTTAG(\"Cash\")*2");
    assert_eq!(place.typed(1, "A3"), "=TAGVALUE(\"Say \"\"it\"\", now\")+1");
    save_project_tag(&place.root, &me(), Some(cash), "Money", "", 1).unwrap();
    assert_eq!(place.typed(1, "A1"), "=SUMTAG(\"Money\")");
    assert_eq!(place.shown(1, "A1"), "123");
    assert_eq!(
        place.read(1, "B1", "=SUMTAG(\"Cash\")"),
        Err(BadFormula::NoTag("Cash".into()))
    );
    for bad in ["=SUMTAG(", "=SUMTAG(\"Money\"", "=SUMTAG(\"Money\",1)"] {
        assert_eq!(
            place.read(1, "B1", bad),
            Err(BadFormula::Unreadable),
            "{bad}"
        );
    }
}

#[test]
fn a_tag_that_nothing_has_or_that_goes_round_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 1);
    let cash = place.tag("Cash");
    for (cell, name) in [("A1", "SUMTAG"), ("A2", "COUNTTAG"), ("A3", "TAGVALUE")] {
        place.write(0, cell, &format!("={name}(\"Cash\")"));
    }
    assert_eq!(
        (place.shown(0, "A1"), place.shown(0, "A2")),
        ("0".into(), "0".into())
    );
    let hidden = Hidden::default();
    assert_eq!(
        place.figure(0, "A3", &hidden),
        Figure::Fault(Fault::NoneTagged)
    );
    // The sum has the tag that it adds up.
    place.put_tags(0, &["A1"], &[cash]);
    assert_eq!(place.figure(0, "A1", &hidden), Figure::Fault(Fault::Circle));
    // It was written in another project.
    let edit = TableEdit::Write(vec![(place.cell(0, "B1"), "=SUMTAG(⟦#0⟧)".into())]);
    edit_table(&place.list, &place.steps()[0].id, &[edit], &me()).unwrap();
    assert_eq!(
        place.figure(0, "B1", &hidden),
        Figure::Fault(Fault::TagGone)
    );
    assert_eq!(place.typed(0, "B1"), "=SUMTAG(#REF!)");
}

#[test]
fn what_is_hidden_does_not_count_and_what_is_added_does() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 2);
    let cash = place.tag("Cash");
    for (cell, text) in [("A1", "1"), ("A2", "2"), ("A3", "4")] {
        place.write(0, cell, text);
    }
    place.put_tags(0, &["A1", "A2", "A3"], &[cash]);
    place.write(1, "A1", "=SUMTAG(\"Cash\")");
    place.write(1, "A2", "=COUNTTAG(\"Cash\")");
    let step = place.steps()[0].clone();
    // Its second row is hidden while a cell has 5 or more.
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::AtLeast("5".into()),
        targets: Vec::new(),
        tags: Vec::new(),
        cell: Some(place.cell(0, "C1")),
        spots: vec![place.book().spot(&step.id, "2").unwrap()],
    };
    set_step_rules(&place.list, &step.id, &[], vec![rule], &me()).unwrap();
    place.write(0, "C1", "5");
    let list = load_checklist(&place.list).unwrap();
    let hidden = Verdict::of(&Place::placed(&list)).cells().clone();
    let shown = |cell| {
        place
            .figure(1, cell, &hidden)
            .shown(None, &NumberStyle::default())
    };
    assert_eq!((shown("A1"), shown("A2")), ("5".into(), "2".into()));
    // If that cell goes by the tag, its rule leaves alone what it takes from.
    place.write(0, "C1", "=SUMTAG(\"Cash\")");
    let list = load_checklist(&place.list).unwrap();
    let hidden = Verdict::of(&Place::placed(&list)).cells().clone();
    let shown = |cell| {
        place
            .figure(1, cell, &hidden)
            .shown(None, &NumberStyle::default())
    };
    assert_eq!((shown("A1"), shown("A2")), ("7".into(), "3".into()));
    place.write(0, "C1", "0");

    // A row that a user added is one more of the author's.
    let like = place.cell(0, "A3").row;
    let mut entries = TableEntries::default();
    entries.added.push(AddedRow {
        id: "mine".into(),
        after: Some(like.clone()),
        like: Some(like),
    });
    entries.cells.insert(
        CellId::new("mine", &place.cell(0, "A1").column),
        "10".into(),
    );
    let patch = StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: Some(AnswerValue::Table(entries)),
        comment: String::new(),
        complete: false,
    };
    save_answers(&place.list, &[patch], &me()).unwrap();
    assert_eq!(
        (place.shown(1, "A1"), place.shown(1, "A2")),
        ("17".into(), "4".into())
    );
    let tagged = place.book().tagged(cash, &Hidden::default());
    let figures: Vec<_> = tagged.iter().map(|one| one.figure.clone()).collect();
    let number = |number| Figure::Number(number, Shape::General);
    assert_eq!(figures, [1., 2., 4., 10.].map(number));
}

#[test]
fn a_step_without_a_table_counts_with_its_answer() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 2);
    let cash = place.tag("Cash");
    let steps = place.steps();
    let (first, second) = (&steps[0], &steps[1]);
    update_step(
        &place.list,
        &first.id,
        "1",
        "How much?",
        AnswerType::Text,
        &me(),
    )
    .unwrap();
    // On a step with a table it says nothing of the cells.
    let tags = [&first.id, &second.id].map(|id| (id.clone(), vec![cash]));
    set_step_tags(&place.list, &tags, None, &me()).unwrap();
    let step = place.steps()[0].clone();
    let patch = StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: Some(AnswerValue::Text("250".into())),
        comment: String::new(),
        complete: false,
    };
    save_answers(&place.list, &[patch], &me()).unwrap();
    place.write(1, "A1", "=TAGVALUE(\"Cash\")*2");
    place.write(1, "A2", "=COUNTTAG(\"Cash\")");
    assert_eq!(
        (place.shown(1, "A1"), place.shown(1, "A2")),
        ("500".into(), "1".into())
    );
    let tagged = place.book().tagged(cash, &Hidden::default());
    assert_eq!(
        (&tagged[0].step, &tagged[0].cell),
        (&step.id, &answer_cell())
    );
}

#[test]
fn many_cells_apart_from_each_other_are_added_up() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 1);
    let cash = place.tag("Cash");
    let step = &place.steps()[0].id;
    let model = place.cell(0, "A1").row;
    let more = TableEdit::InsertRow {
        beside: model,
        after: true,
    };
    edit_table(&place.list, step, &vec![more; 395], &me()).unwrap();
    let grid = place.steps()[0].grid(None).unwrap();
    let every_other = grid.rows.iter().step_by(2);
    let cells: Vec<CellId> = every_other.map(|row| row.cells[0].id.clone()).collect();
    let texts = cells
        .iter()
        .map(|cell| (cell.clone(), "1".to_owned()))
        .collect();
    edit_table(&place.list, step, &[TableEdit::Write(texts)], &me()).unwrap();
    set_cell_tags(&place.list, step, &cells, &[cash], None, &me()).unwrap();
    place.write(0, "C1", "=SUMTAG(\"Cash\")");
    place.write(0, "C2", "=COUNTTAG(\"Cash\")");
    assert_eq!(
        (place.shown(0, "C1"), place.shown(0, "C2")),
        ("200".into(), "200".into())
    );
}

#[test]
fn the_format_of_the_cell_comes_with_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 1);
    let rate = place.tag("Rate");
    let percent = Shape::Percent(1);
    let part = arke_project::Part::Cells(vec![place.cell(0, "A1")]);
    let shape = TableEdit::Set(part, arke_project::Change::Shape(percent));
    edit_table(&place.list, &place.steps()[0].id, &[shape], &me()).unwrap();
    place.write(0, "A1", "0.05");
    place.put_tags(0, &["A1"], &[rate]);
    place.write(0, "B1", "=TAGVALUE(\"Rate\")");
    let hidden = Hidden::default();
    assert_eq!(
        place.figure(0, "B1", &hidden),
        Figure::Number(0.05, percent)
    );

    // The same for a formula outside the project, which gets the figures and not the cells.
    let figures = place.book().tag_figures(&[rate, 77], &hidden);
    let one = Figure::Number(1., Shape::General);
    let sum = Figure::Number(0.05, Shape::General);
    assert_eq!(
        figures[&rate],
        TagFigures {
            value: Figure::Number(0.05, percent),
            sum,
            count: one,
        }
    );
    assert_eq!(figures[&77].value, Figure::Fault(Fault::NoneTagged));
    let given = TagFigures {
        value: Figure::Number(7., percent),
        sum: Figure::Number(8., Shape::General),
        count: Figure::Number(9., Shape::General),
    };
    let step = &place.steps()[0].id;
    place.write(0, "B2", "=SUMTAG(\"Rate\")+COUNTTAG(\"Rate\")");
    let list = [load_checklist(&place.list).unwrap()];
    let book = Book::of_lists(&list).with_tag_figures([(rate, given)]);
    let found = book.work_out(&[step], &hidden);
    let figure = |cell| found.figure(step, &place.cell(0, cell)).cloned();
    assert_eq!(figure("B1"), Some(Figure::Number(7., percent)));
    assert_eq!(figure("B2"), Some(Figure::Number(17., Shape::General)));
}

#[test]
fn a_file_with_tags_in_tables_is_not_for_an_older_slide() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 1);
    let cash = place.tag("Cash");
    assert_eq!(place.format(), 1);
    place.put_tags(0, &["B2"], &[cash]);
    assert_eq!(place.format(), 2);
    place.put_tags(0, &["B2"], &[]);
    assert_eq!(place.format(), 1);
    // Nothing is left of the cell, which says nothing else.
    let table = place.steps()[0].table.clone().unwrap();
    assert!(table.rows.iter().all(|row| row.cells.is_empty()));
    // One that the project does not have is not put there.
    place.put_tags(0, &["B2"], &[99]);
    assert_eq!(place.format(), 1);
    let step = &place.steps()[0].id;
    let gone = set_cell_tags(
        &place.list,
        step,
        &[CellId::new("x", "y")],
        &[cash],
        None,
        &me(),
    );
    assert!(matches!(gone, Err(Error::CellGone)), "{gone:?}");
}

#[test]
fn a_change_can_be_taken_back_after_cells_were_tagged() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 1);
    let cash = place.tag("Cash");
    let step = &place.steps()[0].id;
    let write = TableEdit::Write(vec![(place.cell(0, "A1"), "5".into())]);
    let made = edit_table(&place.list, step, &[write], &me()).unwrap();
    let was = made.was;
    let now = made.list.step(step).unwrap().table.clone().unwrap();
    place.put_tags(0, &["A1", "B1"], &[cash]);
    replace_table(&place.list, step, [&now, &was], &[], &me()).unwrap();
    let table = place.steps()[0].table.clone().unwrap();
    assert!(table.cell_tags().contains(&cash) && !table.has_text());
    place.write(0, "C1", "someone else's");
    let again = replace_table(&place.list, step, [&was, &now], &[], &me());
    assert!(matches!(again, Err(Error::CellGone)), "{again:?}");
}

const fn v(number: u32) -> Version {
    Version::new([number, 0, 0, 0])
}

fn publish(place: &Place, version: u32) {
    publish_library(&place.root, v(version), "", &me(), &|_, _| Ok(None)).unwrap();
}

/// All that is new in the library comes into the project.
fn update(client: &Place, folder: &Path, take: Take) -> usize {
    let mut news = library_news(&client.root, folder).unwrap();
    let Some(news) = news.pop() else { return 0 };
    let mut picks = arke_project::Picks::new();
    for item in &news.items {
        picks.insert(item.key.clone(), take);
        for part in &item.parts {
            picks.insert(part.key.clone(), take);
        }
    }
    let library = &news.stock.id;
    let preview = preview_update(&client.root, folder, library, &picks).unwrap();
    let agreed = &preview.agreed;
    apply_update(&client.root, folder, library, &picks, agreed, &me()).unwrap();
    news.items.len()
}

#[test]
fn tags_in_tables_come_from_a_library_and_with_its_updates() {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    let library = Place::of(library, 2);
    let (_, cash) = (library.tag("Unused"), library.tag("Cash"));
    library.write(0, "A1", "10");
    library.put_tags(0, &["A1"], &[cash]);
    library.write(1, "A1", "=SUMTAG(\"Cash\")");
    publish(&library, 1);

    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let client = Place {
        list: docs_dir(&root).join(library.list.file_name().unwrap()),
        root,
    };
    // It has tags of its own, with the number that the library's has.
    client.tag("One");
    client.tag("Two");
    import_library(&client.root, dir.path(), "Audit", &me()).unwrap();
    assert_eq!(client.typed(1, "A1"), "=SUMTAG(\"Cash\")");
    assert_eq!(client.shown(1, "A1"), "10");
    assert_eq!(update(&client, dir.path(), Take::Library), 0);

    // A new tag, on a cell and in a formula.
    let bank = library.tag("Bank");
    library.write(0, "B1", "7");
    library.put_tags(0, &["B1"], &[bank]);
    library.write(1, "A2", "=TAGVALUE(\"Bank\")");
    publish(&library, 2);
    assert_eq!(update(&client, dir.path(), Take::Library), 1);
    assert_eq!(client.typed(1, "A2"), "=TAGVALUE(\"Bank\")");
    assert_eq!(
        (client.shown(1, "A1"), client.shown(1, "A2")),
        ("10".into(), "7".into())
    );
    let news = library_news(&client.root, dir.path()).unwrap();
    assert!(news.iter().all(|news| news.items.is_empty()), "{news:?}");

    // A tag that was only put on a cell is a change too.
    library.put_tags(0, &["A2"], &[cash]);
    library.write(0, "A2", "1");
    publish(&library, 3);
    assert_eq!(update(&client, dir.path(), Take::Library), 1);
    assert_eq!(client.shown(1, "A1"), "11");

    // Its own stay when the library changes something else.
    let own = client.tags()[0].id;
    client.put_tags(0, &["C3"], &[own]);
    let step = &library.steps()[1];
    update_step(
        &library.list,
        &step.id,
        "X",
        "Other",
        step.answer_type,
        &me(),
    )
    .unwrap();
    publish(&library, 4);
    assert_eq!(update(&client, dir.path(), Take::Library), 1);
    assert!(
        client.steps()[0]
            .table
            .as_ref()
            .unwrap()
            .cell_tags()
            .contains(&own)
    );
    assert_eq!(client.steps()[1].text, "Other");

    // Or something in that same table: it is no change that both made.
    library.write(0, "C1", "New");
    library.put_tags(0, &["C3"], &[bank]);
    publish(&library, 5);
    let news = library_news(&client.root, dir.path()).unwrap();
    let fields: Vec<_> = news
        .iter()
        .flat_map(|news| &news.items)
        .flat_map(|item| &item.parts)
        .flat_map(|part| &part.fields)
        .collect();
    assert_eq!(fields.len(), 1, "{fields:?}");
    assert!(!fields[0].conflict);
    assert_eq!(update(&client, dir.path(), Take::Library), 1);
    let table = client.steps()[0].table.clone().unwrap();
    let cell = client.cell(0, "C3");
    let tags = &table.row(&cell.row).unwrap().cells[&cell.column].tags;
    assert!(tags.contains(&own) && tags.len() == 2, "{tags:?}");
    let news = library_news(&client.root, dir.path()).unwrap();
    assert!(news.iter().all(|news| news.items.is_empty()), "{news:?}");

    // The library takes off only its own.
    library.write(0, "C1", "Newer");
    set_cell_tags(
        &library.list,
        &library.steps()[0].id,
        &[library.cell(0, "C3")],
        &[],
        None,
        &me(),
    )
    .unwrap();
    publish(&library, 6);
    client.write(0, "C2", "Mine");
    assert_eq!(update(&client, dir.path(), Take::Merge), 1);
    let table = client.steps()[0].table.clone().unwrap();
    assert_eq!(
        table.row(&cell.row).unwrap().cells[&cell.column].tags,
        [own]
    );
}

/// Of two steps with one tag, that which shows is the one whose value is taken.
#[test]
fn a_step_that_a_rule_hides_has_no_tag() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 3);
    let tag = place.tag("Materiality");
    let me = me();
    let text = AnswerType::Text;
    for (step, answer) in [(1, "500"), (2, "200")] {
        let id = place.steps()[step].id.clone();
        update_step(&place.list, &id, "M", "How much?", text, &me).unwrap();
        let patch = StepPatch {
            step_id: id.clone(),
            expected_revision: place.steps()[step].answer.revision,
            comment: String::new(),
            complete: true,
            value: Some(AnswerValue::Text(answer.into())),
        };
        save_answers(&place.list, &[patch], &me).unwrap();
        set_step_tags(&place.list, &[(id, vec![tag])], None, &me).unwrap();
    }
    place.write(0, "A1", "=TAGVALUE(\"Materiality\")");
    place.write(0, "A2", "=SUMTAG(\"Materiality\")");
    let verdict = || {
        let list = load_checklist(&place.list).unwrap();
        Verdict::of(&Place::placed(&list))
    };
    let shown = |cell: &str| {
        let figure = place.figure(0, cell, verdict().cells());
        figure.shown(None, &NumberStyle::default())
    };
    assert_eq!((shown("A1"), shown("A2")), ("#VALUE!".into(), "700".into()));
    let steps = place.steps();
    let hide = |of: usize, target: usize, when: RuleWhen, cell: Option<CellId>| {
        let rule = StepRule {
            id: String::new(),
            when,
            targets: vec![steps[target].id.clone()],
            tags: Vec::new(),
            cell,
            spots: Vec::new(),
        };
        let held = place.steps()[of].rules.clone();
        set_step_rules(&place.list, &steps[of].id, &held, vec![rule], &me).unwrap();
    };
    hide(1, 2, RuleWhen::Complete, None);
    assert_eq!((shown("A1"), shown("A2")), ("500".into(), "500".into()));
    assert!(!verdict().shows_step(&steps[2].id));

    // A rule that goes by the sum hides what is in it, unless that would undo the rule.
    set_step_rules(
        &place.list,
        &steps[1].id,
        &place.steps()[1].rules,
        Vec::new(),
        &me,
    )
    .unwrap();
    let list = load_checklist(&place.list).unwrap();
    let patch = StepPatch {
        step_id: steps[0].id.clone(),
        expected_revision: list.step(&steps[0].id).unwrap().answer.revision,
        comment: String::new(),
        complete: true,
        value: Some(AnswerValue::Table(TableEntries {
            cells: [(place.cell(0, "C3"), "Done".to_owned())].into(),
            ..TableEntries::default()
        })),
    };
    save_answers(&place.list, &[patch], &me).unwrap();
    for (more_than, sum, is_there) in [("300", "500", false), ("600", "700", true)] {
        let when = RuleWhen::More(more_than.into());
        hide(0, 2, when, Some(place.cell(0, "A2")));
        assert_eq!(shown("A2"), sum, "more than {more_than}");
        assert_eq!(verdict().shows_step(&steps[2].id), is_there);
    }
}

#[test]
fn a_copy_in_another_project_takes_the_tags_of_the_same_name() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 1);
    let cash = place.tag("Cash");
    let lost = place.tag("Lost");
    place.write(0, "A1", "5");
    place.put_tags(0, &["A1"], &[cash, lost]);
    place.write(0, "B1", "=SUMTAG(\"Cash\")");
    place.write(0, "B2", "=SUMTAG(\"Lost\")");
    let root = create_project(dir.path(), "Other", &me()).unwrap().root;
    let mut other = Place {
        list: docs_dir(&root).join("Copy.list"),
        root,
    };
    other.tag("First");
    other.tag("Second");
    other.tag("cash");
    // As one that was put there with another program.
    fs::copy(&place.list, &other.list).unwrap();
    arke_project::open_project(&other.root).unwrap();
    arke_project::adopt_dropped_lists(&other.root).unwrap();
    let lists: Vec<(PathBuf, Checklist)> = arke_project::list_checklists(&other.root);
    let copy = lists
        .into_iter()
        .find(|(path, _)| path.ends_with("Copy.list"));
    other.list = copy.unwrap().0;
    assert_eq!(other.typed(0, "B1"), "=SUMTAG(\"cash\")");
    assert_eq!(other.shown(0, "B1"), "5");
    // The project gets the one that it did not have.
    assert_eq!(other.typed(0, "B2"), "=SUMTAG(\"Lost\")");
    assert_eq!(other.shown(0, "B2"), "5");
    let count = other.tags().len();
    arke_project::adopt_dropped_lists(&other.root).unwrap();
    assert_eq!(other.tags().len(), count);

    // In the same project all stays.
    let copy = place.list.with_file_name("Again.list");
    copy_checklist(&place.list, &copy, &me()).unwrap();
    let again = Place {
        list: copy,
        root: place.root,
    };
    assert_eq!(again.shown(0, "B2"), "5");
}

/// What a library takes out does not change what a signed checklist comes to.
#[test]
fn an_update_leaves_signed_results_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let library = create_library(dir.path(), "Audit", &me()).unwrap();
    let library = Place::of(library, 1);
    let step = library.steps()[0].clone();
    let kind = step.answer_type;
    update_step(&library.list, &step.id, "LOA", "Loans", kind, &me()).unwrap();
    for (place, amount) in [("A1", "1"), ("A2", "2"), ("A3", "4")] {
        library.write(0, place, amount);
    }
    publish(&library, 1);
    let root = create_project(dir.path(), "Client", &me()).unwrap().root;
    let sums = create_checklist(&root, &docs_dir(&root), "Sums", &me()).unwrap();
    let client = Place {
        list: docs_dir(&root).join(library.list.file_name().unwrap()),
        root,
    };
    import_library(&client.root, dir.path(), "Audit", &me()).unwrap();

    let own = Place {
        root: client.root.clone(),
        list: sums,
    };
    let step = own.steps()[0].id.clone();
    set_table(&own.list, &step, 2, 2, &me()).unwrap();
    let lists = || [&own.list, &client.list].map(|list| load_checklist(list).unwrap());
    let cell = own.cell(0, "A1");
    let style = NumberStyle::default();
    let book = Book::of_lists(&lists());
    let text = book.read(&step, &cell, "=SUM(LOA!A1:A3)", &style).unwrap();
    let write = TableEdit::Write(vec![(cell.clone(), text)]);
    edit_table(&own.list, &step, &[write], &me()).unwrap();
    arke_project::set_sign_mark(&own.root, &own.list, &me(), "preparer", true).unwrap();
    let bytes = fs::read(&own.list).unwrap();

    let row = library.cell(0, "A3").row;
    let delete = TableEdit::DeleteRows(vec![row]);
    edit_table(&library.list, &library.steps()[0].id, &[delete], &me()).unwrap();
    publish(&library, 2);
    assert_eq!(update(&client, dir.path(), Take::Library), 1);
    assert_eq!(client.steps()[0].table.as_ref().unwrap().rows.len(), 4);
    assert_eq!(fs::read(&own.list).unwrap(), bytes);
    let book = Book::of_lists(&lists());
    let results = book.work_out(&[&step], &Hidden::default());
    let figure = results.figure(&step, &cell).unwrap();
    assert_eq!(figure.shown(None, &style), "7");
    let why = book.frozen(&step, &cell).unwrap();
    assert_eq!(
        (&*why.lost[0].name, &*why.lost[0].row_names()),
        ("LOA", "3")
    );
}

#[test]
fn tags_add_up_to_what_their_cells_do() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::project(dir.path(), 2);
    let tag = place.tag("Cash");
    let cells = [
        ("A1", "0.1"),
        ("A2", "0.2"),
        ("A3", "-0.3"),
        ("A4", "text"),
        ("A5", "5%"),
        ("B1", "2026-12-31"),
        ("B2", "TRUE"),
        ("B3", "'100"),
        ("B4", "=0.1+0.2"),
        ("B5", "=\"\""),
        ("C1", "1234567.89"),
    ];
    for (cell, text) in cells {
        place.write(0, cell, text);
    }
    place.put_tags(0, &cells.map(|(cell, _)| cell), &[tag]);
    let name = &place.steps()[0].code;
    for (row, ours, theirs) in [
        (
            1,
            "=SUMTAG(\"Cash\")",
            format!("=SUM('{name}'!A1:B5,'{name}'!C1)"),
        ),
        (
            2,
            "=COUNTTAG(\"Cash\")",
            format!("=COUNTA('{name}'!A1:B5,'{name}'!C1)"),
        ),
    ] {
        place.write(1, &format!("A{row}"), ours);
        place.write(1, &format!("B{row}"), &theirs);
        let figure = |column| place.figure(1, &format!("{column}{row}"), &Hidden::default());
        assert!(matches!(figure('A'), Figure::Number(..)));
        assert_eq!(figure('A'), figure('B'), "{ours}");
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reading a Slide project, without changing anything in it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use arke_project::{
    AnswerType, AnswerValue, Book, CellId, Checklist, DATA_DIR, Error, FORMAT_VERSION, Fault,
    Figure, Grid, GridCell, Group, Hidden, NumberStyle, OpenProject, PROJECT_FORMAT, PROJECT_STATE,
    Placed, ProjectTag, Results, Shape, Step, TreeItem, Verdict, attach_signed, choice_word,
    column_name, docs_dir, first_come, is_formula, is_list_path, is_truth, list_tree, load_project,
    read_list, slide_file, tags_over, was_checklist,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::links::link_to;
use crate::record::{Held, Kind, Report, Tag, Value, truth};
use crate::work_out::text;

/// How often a file is tried that is just being replaced, and how long is waited in between.
const TRIES: usize = 10;
const TRY_AGAIN: Duration = Duration::from_millis(40);

/// The functions that go by the number and the order of the tables, or find one by a name that only
/// the engine knows.
const BY_SHEETS: [&str; 4] = ["SHEET", "INDIRECT", "CELL(", "INFO("];

/// Why a link has no new value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The project is not where it was.
    Project,
    /// The project is on a server that nobody here wanted to be looked at: see
    /// [`may_read`](crate::may_read).
    Remote,
    /// The project cannot be read at the moment.
    Unreadable,
    /// A newer version of Slide made the project, or changed it.
    Newer,
    /// It comes from another project than the one that the report is in.
    Elsewhere,
    /// The project has no such checklist any more.
    List,
    /// The checklist has no such step any more.
    Step,
    /// The table has no such cell any more.
    Cell,
}

/// What was read for a link.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    /// The value.
    pub held: Held,
    /// A rule of the project hides it, so it counts as empty.
    pub hidden: bool,
}

/// A checklist that cells can be linked to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListChoice {
    /// Its id.
    pub id: String,
    /// The folder it is in, such as `Planning › Loans`. Empty for one that is in none.
    pub folder: String,
    /// Its title.
    pub title: String,
    /// Its steps, from top to bottom.
    pub steps: Vec<StepChoice>,
}

/// A step that a cell can be linked to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepChoice {
    /// Its id.
    pub id: String,
    /// Its code.
    pub code: String,
    /// What it asks for.
    pub text: String,
    /// Its answer, if it has no table.
    pub answer: String,
    /// The cells of its table, row by row, with what is in them.
    pub rows: Vec<Vec<(CellId, String)>>,
}

/// The first of `places` that is in, or is, the project with this id.
pub fn find_project(id: &str, places: &[PathBuf]) -> Option<OpenProject> {
    places.iter().find_map(|place| {
        // Of a file that is not there, its folder still says which project it was in.
        place
            .ancestors()
            .filter_map(|folder| project_at(folder).ok())
            .find(|project| project.file.id == id)
    })
}

/// What the entry file of a project says, also if this program knows no more of the project.
#[derive(Deserialize)]
pub(crate) struct Head {
    format: u32,
    pub(crate) id: String,
    pub(crate) name: String,
}

pub(crate) fn head(root: &Path) -> Option<Head> {
    read_json(&slide_file(root)?)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Whether `root` was written in a format from after this program.
fn is_newer(root: &Path) -> bool {
    #[derive(Deserialize)]
    struct Format {
        format: u32,
    }
    let state = root.join(DATA_DIR).join(PROJECT_STATE);
    let state = read_json::<Format>(&state).map(|state| state.format);
    let own = head(root).map(|head| head.format);
    own > Some(PROJECT_FORMAT) || state > Some(FORMAT_VERSION)
}

/// Why the project with this id cannot be read, if it is there: around one of `places`, or at
/// `last`, where it was. Of one whose entry file is damaged only that place says which it is: a
/// folder around a report may have nothing to do with it.
pub(crate) fn unreadable(id: &str, places: &[PathBuf], last: Option<&Path>) -> Option<Gone> {
    let around = places.iter().flat_map(|place| place.ancestors());
    around.chain(last).find_map(|folder| {
        if matches!(project_at(folder), Ok(_) | Err(Error::NotProject(_))) {
            return None;
        }
        // An entry file may also lie alone among the documents of someone.
        let is_last = last == Some(folder);
        let is_there = is_last || folder.join(DATA_DIR).is_dir();
        let is_it = is_there && head(folder).map_or(is_last, |head| head.id == id);
        is_it.then(|| {
            if is_newer(folder) {
                Gone::Newer
            } else {
                Gone::Unreadable
            }
        })
    })
}

/// The project whose folder is `root`, also if it is just being saved.
pub(crate) fn project_at(root: &Path) -> Result<OpenProject, Error> {
    patient(|| load_project(root))
}

/// The checklists of a project as they were at one moment.
#[derive(Debug)]
pub struct Snapshot {
    lists: Vec<(Checklist, bool)>,
    /// The folder of each of them, as people read it.
    folders: Vec<String>,
    verdict: Verdict,
    book: Book,
    tags: Vec<Tag>,
    numbers: Option<NumberStyle>,
    /// The names of the checklists that could not be read. One may be what is missing where
    /// something is.
    damaged: Vec<String>,
    /// The tables that were worked out, by step.
    grids: Mutex<HashMap<String, Arc<Grid>>>,
    /// Whether one of [`BY_SHEETS`] is in a formula, once that was asked.
    by_sheets: OnceLock<bool>,
}

impl Snapshot {
    /// Reads all checklists of the project at `root`. As in Slide, files that hold no checklist are
    /// left out. If one of them may be a damaged checklist, links that lack something cannot be read
    /// now, and tags are as they were.
    ///
    /// # Errors
    ///
    /// Fails if one of them cannot be read now: other checklists may work with what is in it, and
    /// would come to something else.
    pub fn read(root: &Path) -> Result<Self, Error> {
        let project = project_at(root)?;
        let mut paths = Vec::new();
        let (mut read, mut damaged) = (Vec::new(), Vec::new());
        list_paths(&list_tree(root)?, &mut paths, &mut damaged);
        for path in paths {
            match patient(|| read_list(&path)) {
                Ok(list) => read.push((path, list)),
                Err(Error::Format { .. }) => {
                    if was_checklist(&path) {
                        let name = path.file_stem().unwrap_or_default();
                        damaged.push(name.to_string_lossy().into_owned());
                    }
                }
                Err(why) => return Err(why),
            }
        }
        leave_out_copies(root, &mut read);
        attach_signed(root, &mut read)?;
        let (mut lists, mut tags, mut folders) = (Vec::new(), Vec::new(), Vec::new());
        for (path, list) in read {
            folders.push(folder_of(&docs_dir(root), &path));
            tags.push(tags_over(root, &project.state.file_tags, &path));
            lists.push(list);
        }
        let placed: Vec<_> = lists
            .iter()
            .zip(&tags)
            .map(|(list, tags)| Placed { list, tags })
            .collect();
        let verdict = Verdict::of(&placed);
        let book = Book::of_lists(&lists);
        let tags = tags_now(&book, &project.state.tags, &verdict);
        let lists = lists
            .into_iter()
            .map(|list| {
                let hidden = verdict.hides_list(&list.id);
                (list, hidden)
            })
            .collect();
        Ok(Self {
            lists,
            folders,
            grids: Mutex::default(),
            by_sheets: OnceLock::new(),
            verdict,
            book,
            tags,
            numbers: project.state.numbers,
            damaged,
        })
    }

    /// How the project writes numbers, if it says so.
    #[must_use]
    pub const fn numbers(&self) -> Option<NumberStyle> {
        self.numbers
    }

    /// The tags of the project, with what the functions about them come to.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// The tags for a report that has had `last` until now.
    pub(crate) fn tags_after(&self, last: &[Tag]) -> Vec<Tag> {
        let tags = self.tags.iter().map(|tag| {
            let was = last.iter().find(|was| !self.is_whole() && was.id == tag.id);
            was.unwrap_or(tag).clone()
        });
        tags.collect()
    }

    /// All that a cell can be linked to, without what rules hide.
    pub fn choices(&self, style: &NumberStyle) -> Vec<ListChoice> {
        self.work_out_all();
        let lists = self.lists.iter().zip(&self.folders);
        let shown = lists.filter(|((list, hidden), _)| !hidden && !list.groups.is_empty());
        let lists = shown.map(|((list, _), folder)| {
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            let steps = steps.filter_map(|step| self.step_choice(list, step, style));
            ListChoice {
                id: list.id.clone(),
                folder: folder.clone(),
                title: list.title.clone(),
                steps: steps.collect(),
            }
        });
        lists.filter(|list| !list.steps.is_empty()).collect()
    }

    fn step_choice(
        &self,
        list: &Checklist,
        step: &Step,
        style: &NumberStyle,
    ) -> Option<StepChoice> {
        let (answer, hidden) = match self.linked(&list.id, &step.id, None) {
            Ok(read) => (text(&read.held, None, style), read.hidden),
            // One with a table has none of its own.
            Err(Gone::Cell) => (String::new(), self.is_hidden(list, step)),
            Err(_) => return None,
        };
        let mut rows = Vec::new();
        if let Some(grid) = self.grid(step) {
            for row in &grid.rows {
                let cells = row.cells.iter().map(|cell| {
                    let text = cell.figure.shown(cell.setup.shape, style);
                    (cell.id.clone(), text)
                });
                rows.push(cells.collect());
            }
        }
        (!hidden).then(|| StepChoice {
            id: step.id.clone(),
            code: step.code.clone(),
            text: step.text.clone(),
            answer,
            rows,
        })
    }

    /// Where a link goes, such as `Planning · PLA-103 · B3`, by the names that are there now.
    pub fn label(&self, kind: &Kind) -> Option<String> {
        let Kind::Link { list, step, cell } = kind else {
            return None;
        };
        let (list, _) = self.list(list)?;
        let step = list.step(step)?;
        let mut label = format!("{} · {}", list.title, step.code);
        if let Some(cell) = cell {
            // Where a cell is does not depend on what its formulas come to.
            let held = self.held().get(&step.id).cloned();
            let grid = held.or_else(|| step.grid(step.answer.value.as_ref()).map(Arc::new));
            label.push_str(" · ");
            label.push_str(&grid?.name(cell)?);
        }
        Some(label)
    }

    /// The checklists, for choosing what to link to.
    pub fn lists(&self) -> impl Iterator<Item = &Checklist> {
        self.lists.iter().map(|(list, _)| list)
    }

    /// The value of a link. `None` for a formula, which no project knows.
    pub fn value(&self, kind: &Kind) -> Option<Result<Read, Gone>> {
        match kind {
            Kind::Link { list, step, cell } => Some(self.linked(list, step, cell.as_ref())),
            Kind::Formula { .. } => None,
        }
    }

    fn list(&self, id: &str) -> Option<&(Checklist, bool)> {
        self.lists.iter().find(|(list, _)| list.id == id)
    }

    fn linked(&self, list: &str, step: &str, cell: Option<&CellId>) -> Result<Read, Gone> {
        let found = self.list(list);
        let gone = if self.is_whole() {
            Gone::List
        } else {
            Gone::Unreadable
        };
        let (list, hidden) = found.ok_or(gone)?;
        let step = list.step(step).ok_or(Gone::Step)?;
        let hidden = *hidden || self.is_hidden(list, step);
        let mut read = match cell {
            Some(cell) => self.table_cell(step, cell)?,
            // It had an answer when it was linked.
            None if step.answer_type == AnswerType::Table => return Err(Gone::Cell),
            None => Read {
                held: answer(list, step),
                hidden: false,
            },
        };
        if hidden || read.hidden {
            read = Read {
                held: Held::default(),
                hidden: true,
            };
        }
        Ok(read)
    }

    /// Whether a rule hides a step, or its group or checklist.
    pub(crate) fn hides(&self, list: &Checklist, step: &Step) -> bool {
        let mut lists = self.lists.iter();
        let hidden = lists.any(|(held, hidden)| *hidden && held.id == list.id);
        hidden || self.is_hidden(list, step)
    }

    pub(crate) const fn book(&self) -> &Book {
        &self.book
    }

    /// Whether all checklists could be read. Then what is missing is gone.
    pub(crate) const fn is_whole(&self) -> bool {
        self.damaged.is_empty()
    }

    /// The names of the checklists that could not be read.
    pub(crate) fn damaged(&self) -> &[String] {
        &self.damaged
    }

    /// The table of a step with what its formulas come to. `None` for one without a table.
    pub(crate) fn grid(&self, step: &Step) -> Option<Arc<Grid>> {
        if let Some(grid) = self.held().get(&step.id) {
            return Some(Arc::clone(grid));
        }
        self.work_out(&[step]);
        self.held().get(&step.id).cloned()
    }

    fn held(&self) -> MutexGuard<'_, HashMap<String, Arc<Grid>>> {
        self.grids.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Works out all tables that were not yet, so that whatever is asked for later is there at once.
    pub fn work_out_all(&self) {
        self.work_out(&self.steps().collect::<Vec<_>>());
    }

    /// Works out the tables that the cells of `report` take from, if they were not yet.
    pub(crate) fn work_out_for(&self, report: &Report) {
        let direct = report
            .direct()
            .into_iter()
            .map(|link| (None, link.to_owned()));
        let linked = report.cells.iter().filter_map(|cell| match &cell.kind {
            Kind::Link { list, step, cell } => {
                Some((Some(list.as_str()), link_to(step, cell.as_ref())))
            }
            Kind::Formula { .. } => None,
        });
        self.work_out_links(direct.chain(linked));
    }

    /// Works out the tables that `links` go to, each with its checklist if that is known.
    pub(crate) fn work_out_links<'a>(
        &self,
        links: impl Iterator<Item = (Option<&'a str>, String)>,
    ) {
        let mut seen = HashSet::new();
        let mut wanted = Vec::new();
        for (list, link) in links {
            let Some((id, _)) = link.split_once('!') else {
                continue;
            };
            if link == link_to(id, None)
                || self.held().contains_key(id)
                || !seen.insert(id.to_owned())
            {
                continue;
            }
            wanted.extend(match list {
                Some(list) => self.list(list).and_then(|(list, _)| list.step(id)),
                None => self.step(id).map(|(_, step)| step),
            });
        }
        self.work_out(&wanted);
    }

    fn steps(&self) -> impl Iterator<Item = &Step> {
        let groups = self.lists.iter().flat_map(|(list, _)| &list.groups);
        groups.flat_map(|group| &group.steps)
    }

    /// Works out these tables in one go, as most of the time goes into those that they take from,
    /// and these are often the same.
    fn work_out(&self, steps: &[&Step]) {
        let mut held = self.held();
        let new = steps.iter().filter(|step| !held.contains_key(&step.id));
        let mut grids: Vec<(&str, Grid)> = new
            .filter_map(|step| Some((&*step.id, step.grid(step.answer.value.as_ref())?)))
            .collect();
        if grids.is_empty() {
            return;
        }
        let ids: Vec<&str> = grids.iter().map(|(id, _)| *id).collect();
        let hidden = self.verdict.cells();
        let is_one = ids.len() == 1;
        let together = (is_one || !self.goes_by_sheets())
            .then(|| self.book.work_out(&ids, hidden))
            .filter(|results| is_one || is_done(results, &grids, hidden));
        for (id, grid) in &mut grids {
            match &together {
                Some(results) => results.put_in(id, grid),
                None => self.book.work_out(&[id], hidden).put_in(id, grid),
            }
        }
        if !is_one && together.is_some() {
            self.work_out_apart(&mut grids);
        }
        let grids = grids.into_iter();
        held.extend(grids.map(|(id, grid)| (id.to_owned(), Arc::new(grid))));
    }

    /// If one table takes too much, the others that were worked out with it have no results for all
    /// but simple formulas. These are done again by themselves, but for those that need a table
    /// that took too much alone.
    fn work_out_apart(&self, grids: &mut [(&str, Grid)]) {
        let is_too_much = |grid: &Grid| {
            let mut cells = grid.rows.iter().flat_map(|row| &row.cells);
            cells.any(|cell| cell.figure == Figure::Fault(Fault::TooMuch))
        };
        let mut again: Vec<_> = grids
            .iter_mut()
            .filter(|(_, grid)| is_too_much(grid))
            .map(|(id, grid)| (self.book.needed_by(id), *id, grid))
            .collect();
        again.sort_by_key(|(needed, ..)| needed.len());
        let mut heavy = Vec::new();
        for (needed, id, grid) in again {
            if heavy
                .iter()
                .any(|one: &BTreeSet<&str>| one.is_subset(&needed))
            {
                continue;
            }
            self.book
                .work_out(&[id], self.verdict.cells())
                .put_in(id, grid);
            if is_too_much(grid) {
                heavy.push(needed);
            }
        }
    }

    /// Whether a value can become another one with nothing changed but the time.
    pub(crate) fn goes_by_time(&self) -> bool {
        let ids: Vec<&str> = self.steps().map(|step| &*step.id).collect();
        self.book.goes_by_time(&ids)
    }

    /// Whether a formula has one of the functions whose results depend on which tables are worked
    /// out together. Each table is worked out alone then.
    fn goes_by_sheets(&self) -> bool {
        *self.by_sheets.get_or_init(|| {
            let mut texts = self.steps().flat_map(|step| {
                let rows = step.table.iter().flat_map(|table| &table.rows);
                let own = rows.flat_map(|row| row.cells.values().map(|cell| &cell.text));
                let entered = match &step.answer.value {
                    Some(AnswerValue::Table(entries)) => Some(entries.cells.values()),
                    _ => None,
                };
                own.chain(entered.into_iter().flatten())
            });
            texts.any(|text| {
                let has = |text: &str| BY_SHEETS.iter().any(|name| text.contains(name));
                is_formula(text) && has(&text.to_ascii_uppercase())
            })
        })
    }

    /// Whether a rule hides a step, or its group.
    fn is_hidden(&self, list: &Checklist, step: &Step) -> bool {
        let shown = self.verdict.shown(list);
        let has = |group: &&Group| group.steps.iter().any(|held| held.id == step.id);
        let group = list.groups.iter().find(has);
        !group.is_some_and(|group| shown.groups.contains(&group.id))
            || !shown.steps.contains(&step.id)
    }

    /// Whether what cells come to lacks something from a checklist that could not be read. That
    /// need not show: `IFERROR` makes a 0 of it, and a sum of all with a tag is only smaller.
    pub(crate) fn may_be_wrong<'a>(
        &self,
        step: &Step,
        cells: impl Iterator<Item = &'a GridCell>,
    ) -> bool {
        if self.is_whole() {
            return false;
        }
        let shown: Vec<&CellId> = cells
            .filter(|cell| !cell.hidden)
            .map(|cell| &cell.id)
            .collect();
        self.book.may_lack(&step.id, &shown)
    }

    fn table_cell(&self, step: &Step, cell: &CellId) -> Result<Read, Gone> {
        let grid = self.grid(step).ok_or(Gone::Cell)?;
        let cell = grid.cell(cell).ok_or(Gone::Cell)?;
        if self.may_be_wrong(step, std::iter::once(cell)) {
            return Err(Gone::Unreadable);
        }
        Ok(Read {
            held: Held {
                value: cell_value(cell),
                words: None,
            },
            hidden: cell.hidden,
        })
    }
}

/// Whether there are results. If the engine fails for one table, no other that was worked out with
/// it has any.
fn is_done(results: &Results, grids: &[(&str, Grid)], hidden: &Hidden) -> bool {
    let mut formulas = grids.iter().flat_map(|(id, grid)| {
        let cells = grid.rows.iter().flat_map(|row| {
            let like = row.like.as_deref();
            row.cells.iter().map(move |cell| (cell, like))
        });
        cells
            .filter(|(cell, like)| is_formula(&cell.text) && !hidden.hides(id, &cell.id, *like))
            .map(|(cell, _)| results.figure(id, &cell.id))
    });
    formulas.next().is_none_or(|first| first.is_some())
}

fn tags_now(book: &Book, tags: &[ProjectTag], verdict: &Verdict) -> Vec<Tag> {
    let ids: Vec<u64> = tags.iter().map(|tag| tag.id).collect();
    let figures = book.tag_figures(&ids, verdict.cells());
    let tags = tags.iter().filter_map(|tag| {
        let figures = figures.get(&tag.id)?;
        Some(Tag {
            id: tag.id,
            name: tag.name.clone(),
            value: (&figures.value).into(),
            sum: (&figures.sum).into(),
            count: (&figures.count).into(),
        })
    });
    tags.collect()
}

/// The answer of a step of `list` without a table. One that reads as a number is one for formulas,
/// the same as in Slide, and keeps its words, such as `€ 1.500`.
pub(crate) fn answer(list: &Checklist, step: &Step) -> Held {
    let text = match &step.answer.value {
        None | Some(AnswerValue::Table(_)) => return Held::default(),
        Some(AnswerValue::Choice(choice)) => {
            let word = choice_word(choice).unwrap_or(choice);
            return Held {
                value: Value::Text(word.to_owned()),
                words: None,
            };
        }
        Some(AnswerValue::Text(text)) => text,
    };
    let figure = Figure::answered_in(text, list.numbers.as_ref());
    Held {
        words: matches!(figure, Figure::Number(_, shape) if shape != Shape::Date)
            .then(|| text.trim().to_owned()),
        value: (&figure).into(),
    }
}

/// What a cell of a table has, written as its author wants it.
pub(crate) fn cell_value(cell: &GridCell) -> Value {
    let is_made = is_formula(&cell.text);
    match (&cell.figure, cell.setup.shape) {
        // A text without letters is something for formulas.
        (Figure::Empty, _) if is_made => Value::Text(String::new()),
        (Figure::Text(text), _) if is_made && is_truth(text) => Value::Truth(text == truth(true)),
        (Figure::Text(_), _) if let Some(is) = cell.typed_truth() => Value::Truth(is),
        (Figure::Number(number, _), Some(shape)) if shape.is_number() => {
            Value::Number(*number, shape)
        }
        (figure, _) => figure.into(),
    }
}

/// The folders between `docs` and the file `path`.
fn folder_of(docs: &Path, path: &Path) -> String {
    let inside = path
        .parent()
        .and_then(|folder| folder.strip_prefix(docs).ok());
    let parts = inside.into_iter().flat_map(Path::components);
    let names = parts.filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_string_lossy()),
        _ => None,
    });
    names.collect::<Vec<_>>().join(" › ")
}

/// Leaves out all but the original of checklists with the same id. One that was copied outside of
/// Slide has that until Slide gives the copy an id of its own.
fn leave_out_copies(root: &Path, read: &mut Vec<(PathBuf, Checklist)>) {
    let mut ids = HashSet::new();
    if read.iter().all(|(_, list)| ids.insert(list.id.clone())) {
        return;
    }
    let mut paths: Vec<PathBuf> = read.iter().map(|(path, _)| path.clone()).collect();
    first_come(root, &mut paths);
    let mut first: HashMap<String, PathBuf> = HashMap::new();
    for path in paths {
        if let Some((_, list)) = read.iter().find(|(held, _)| *held == path) {
            first.entry(list.id.clone()).or_insert(path);
        }
    }
    read.retain(|(path, list)| first.get(&list.id) == Some(path));
}

/// The name of a cell of a table, such as `B3`, by its place from 0.
pub fn cell_name(column: usize, row: usize) -> String {
    format!("{}{}", column_name(column), row + 1)
}

/// The checklists in `item`, and in `closed` the names of folders that cannot be looked into now, or
/// that are elsewhere, where nothing answers: nobody knows what is in them.
fn list_paths(item: &TreeItem, out: &mut Vec<PathBuf>, closed: &mut Vec<String>) {
    if item.conflict_of.is_some() {
        // Slide leaves it out as well, until people decided which version counts.
        return;
    }
    if !item.is_dir && is_list_path(&item.path) {
        out.push(item.path.clone());
    } else if (item.is_dir && item.children.is_empty() && std::fs::read_dir(&item.path).is_err())
        || (!item.is_dir && item.modified.is_none() && std::fs::metadata(&item.path).is_err())
    {
        closed.push(item.name.clone());
    }
    for child in &item.children {
        list_paths(child, out, closed);
    }
}

/// Slide replaces a file as it saves it, and for a moment it may not be read. One that is not as it
/// should be stays so.
fn patient<T>(read: impl Fn() -> Result<T, Error>) -> Result<T, Error> {
    let mut last = read();
    for _ in 1..TRIES {
        if !matches!(last, Err(Error::Io { .. })) {
            break;
        }
        std::thread::sleep(TRY_AGAIN);
        last = read();
    }
    last
}

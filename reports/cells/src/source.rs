// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Reading a Slide project, without changing anything in it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use arke_project::{
    AnswerType, AnswerValue, Book, CellId, Checklist, Error, Fault, Figure, Group, NumberStyle,
    OpenProject, Placed, ProjectTag, Shape, Step, TreeItem, Verdict, attach_signed, choice_word,
    column_name, is_list_path, list_tree, load_project, read_list, tags_over, was_checklist,
};

use crate::record::{Held, Kind, Tag, Value};
use crate::work_out::text;

/// How often a file is tried that is just being replaced, and how long is waited in between.
const TRIES: usize = 10;
const TRY_AGAIN: Duration = Duration::from_millis(40);

/// Why a link has no new value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The project is not where it was.
    Project,
    /// The project cannot be read at the moment.
    Unreadable,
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

/// The project whose folder is `root`, also if it is just being saved.
pub(crate) fn project_at(root: &Path) -> Result<OpenProject, Error> {
    patient(|| load_project(root))
}

/// The checklists of a project as they were at one moment.
#[derive(Debug)]
pub struct Snapshot {
    lists: Vec<(Checklist, bool)>,
    verdict: Verdict,
    book: Book,
    tags: Vec<Tag>,
    /// All checklists were read. A damaged one may be what is missing where something is.
    is_whole: bool,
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
        list_paths(&list_tree(root)?, &mut paths);
        let (mut read, mut is_whole) = (Vec::new(), true);
        for path in paths {
            match patient(|| read_list(&path)) {
                Ok(list) => read.push((path, list)),
                Err(Error::Format { .. }) => is_whole &= !was_checklist(&path),
                Err(why) => return Err(why),
            }
        }
        attach_signed(root, &mut read)?;
        let (mut lists, mut tags) = (Vec::new(), Vec::new());
        for (path, list) in read {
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
            verdict,
            book,
            tags,
            is_whole,
        })
    }

    /// The tags of the project, with what the functions about them come to.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// Whether what goes by tags is what it comes to now.
    pub(crate) fn knows_tags(&self) -> bool {
        self.is_whole
    }

    /// The tags for a report that has had `last` until now.
    pub(crate) fn tags_after(&self, last: &[Tag]) -> Vec<Tag> {
        let tags = self.tags.iter().map(|tag| {
            let was = last.iter().find(|was| !self.is_whole && was.id == tag.id);
            was.unwrap_or(tag).clone()
        });
        tags.collect()
    }

    /// All that a cell can be linked to, without what rules hide.
    pub fn choices(&self, style: &NumberStyle) -> Vec<ListChoice> {
        let shows = |(list, hidden): &&(Checklist, bool)| !hidden && !list.groups.is_empty();
        let lists = self.lists.iter().filter(shows).map(|(list, _)| {
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            let steps = steps.filter_map(|step| self.step_choice(list, step, style));
            ListChoice {
                id: list.id.clone(),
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
        if let Some(mut grid) = step.grid(step.answer.value.as_ref()) {
            self.book
                .work_out(&[&step.id], self.verdict.cells())
                .put_in(&step.id, &mut grid);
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
        let (list, _) = self.lists.iter().find(|(held, _)| held.id == *list)?;
        let step = list.step(step)?;
        let mut label = format!("{} · {}", list.title, step.code);
        if let Some(cell) = cell {
            let grid = step.grid(step.answer.value.as_ref())?;
            let at = grid.rows.iter().enumerate().find_map(|(row, held)| {
                let column = held.cells.iter().position(|held| held.id == *cell)?;
                Some(cell_name(column, row))
            })?;
            label.push_str(" · ");
            label.push_str(&at);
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

    fn linked(&self, list: &str, step: &str, cell: Option<&CellId>) -> Result<Read, Gone> {
        let found = self.lists.iter().find(|(held, _)| held.id == list);
        let gone = if self.is_whole {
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
                held: answer(step),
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

    /// Whether a rule hides a step, or its group.
    fn is_hidden(&self, list: &Checklist, step: &Step) -> bool {
        let shown = self.verdict.shown(list);
        let has = |group: &&Group| group.steps.iter().any(|held| held.id == step.id);
        let group = list.groups.iter().find(has);
        !group.is_some_and(|group| shown.groups.contains(&group.id))
            || !shown.steps.contains(&step.id)
    }

    fn table_cell(&self, step: &Step, cell: &CellId) -> Result<Read, Gone> {
        let mut grid = step.grid(step.answer.value.as_ref()).ok_or(Gone::Cell)?;
        self.book
            .work_out(&[&step.id], self.verdict.cells())
            .put_in(&step.id, &mut grid);
        let cell = grid.cell(cell).ok_or(Gone::Cell)?;
        let gone = Fault::CellGone.sign();
        if !self.is_whole && matches!(&cell.figure, Figure::Fault(fault) if fault.sign() == gone) {
            return Err(Gone::Unreadable);
        }
        let value = match (&cell.figure, cell.setup.shape) {
            (Figure::Number(number, _), Some(shape)) if shape.is_number() => {
                Value::Number(*number, shape)
            }
            (figure, _) => figure.into(),
        };
        Ok(Read {
            held: Held { value, words: None },
            hidden: cell.hidden,
        })
    }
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

/// The answer of a step without a table. One that reads as a number is one for formulas, and keeps
/// its words, such as `€ 1.500`.
fn answer(step: &Step) -> Held {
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
    let figure = Figure::answered(text);
    Held {
        words: matches!(figure, Figure::Number(_, shape) if shape != Shape::Date)
            .then(|| text.trim().to_owned()),
        value: (&figure).into(),
    }
}

/// The name of a cell of a table, such as `B3`, by its place from 0.
pub fn cell_name(column: usize, row: usize) -> String {
    format!("{}{}", column_name(column), row + 1)
}

fn list_paths(item: &TreeItem, out: &mut Vec<PathBuf>) {
    if !item.is_dir && is_list_path(&item.path) {
        out.push(item.path.clone());
    }
    for child in &item.children {
        list_paths(child, out);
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

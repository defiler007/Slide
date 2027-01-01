// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Formulas in the tables of the open checklist: what they come to, typing them, and the bar that
//! shows them to the author.

use std::ops::Range;
use std::rc::Rc;

use arke_project::{
    AnswerType, AnswerValue, BadFormula, Book, CellId, Checklist, Fault, Figure, FrozenCell, Grid,
    GridCell, Hidden, Leaf, ListVersion, NumberStyle, ProjectTag, Results, Shape, Step, Table,
    is_formula,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Pixels, Point, Role, SharedString, Window, div,
    prelude::*, px,
};

use super::super::rules::this_minute;
use super::super::{ProjectPane, spoken};
use super::{Access, Block, Editor, Picked};
use crate::a11y::A11yExt as _;
use crate::components::{Button, ButtonSize};
use crate::theme;

/// All tables of the project, with what their formulas come to.
pub(in crate::workspace::project) struct Worked {
    /// The checklists by their numbers. The open one has none.
    made_of: Vec<Option<u64>>,
    /// The open one, with what is typed there.
    open: Option<Opened>,
    /// The project's tags, by what formulas call them.
    tags: Vec<(u64, String)>,
    pub(super) book: Book,
    /// The open checklist's steps with a table.
    steps: Vec<String>,
    /// Of these, and of those that they need.
    pub(super) results: Results,
    /// The same without what the open checklist keeps because it is signed, if it does.
    live: Option<Results>,
    hidden: Hidden,
    /// When they were worked out, if they ask for the time.
    minute: Option<u64>,
    /// Whether there is a checklist that could not be read.
    lacks: bool,
}

impl Worked {
    /// Why a cell of the open checklist shows something else than its formula comes to now, with
    /// what that is.
    pub(super) fn frozen(&self, step: &str, cell: &CellId) -> Option<(&FrozenCell, &Figure)> {
        let held = self.book.frozen(step, cell)?;
        if held.is_unread() {
            return None;
        }
        let now = self.live.as_ref()?.figure(step, cell)?;
        // Nobody knows what it is now.
        if *now == Figure::Fault(Fault::ListUnread) {
            return None;
        }
        (!held.signed || !held.is_as(now)).then_some((held, now))
    }

    /// Whether a cell shows no result because the one that was signed cannot be read now.
    pub(super) fn is_unread(&self, step: &str, cell: &CellId) -> bool {
        let held = self.book.frozen(step, cell);
        held.is_some_and(FrozenCell::is_unread)
    }

    /// What a part of a formula that is being written comes to.
    pub(super) fn part(
        &self,
        step: &str,
        cell: &CellId,
        part: [&str; 2],
        style: &NumberStyle,
    ) -> Result<Vec<Figure>, BadFormula> {
        self.book.part(step, cell, part, style, &self.hidden)
    }

    /// What a formula of `step` takes by tags: a line for each of them, with the first of the cells
    /// that have it and what is in them.
    pub(super) fn tag_lines(&self, step: &str, formula: &str, style: &NumberStyle) -> Vec<String> {
        let line = |(tag, name): (u64, &str)| {
            let tagged = self.book.tagged(tag, &self.hidden);
            let more = tagged.len() > MOST_TAGGED;
            let cells = tagged.iter().take(MOST_TAGGED).map(|one| {
                let cell = self.book.cell_name(step, &one.step, &one.cell);
                let figure = one.figure.shown(one.shape, style);
                format!("{} = {figure}", cell.unwrap_or_default())
            });
            let mut cells: Vec<String> = cells.collect();
            if more {
                cells.push("…".to_owned());
            }
            format!("{name} ({}): {}", tagged.len(), cells.join(" · "))
        };
        self.book.tags_of(formula).into_iter().map(line).collect()
    }

    /// How many cells and answers have a tag, without those that rules hide.
    pub(super) fn tag_count(&self, tag: u64) -> usize {
        self.book.tag_count(tag, &self.hidden)
    }

    /// Puts the results in the table of any step of the project.
    pub(super) fn put_in(&self, step: &str, grid: &mut Grid) {
        let results = self.book.work_out(&[step], &self.hidden);
        results.put_in(step, grid);
    }
}

/// How many cells with a tag are told of.
const MOST_TAGGED: usize = 12;

/// The open checklist as it was when the formulas were worked out: what they go by in it.
struct Opened {
    id: String,
    title: String,
    /// Which steps of a library its own came from.
    library: Option<ListVersion>,
    taken: Vec<ListVersion>,
    /// The results that stay as they were, for it is signed.
    kept: Vec<FrozenCell>,
    /// How the project writes the numbers in answers.
    numbers: Option<NumberStyle>,
    steps: Vec<Source>,
}

impl Opened {
    fn of(list: &Checklist, leaves: &[Leaf<'_>]) -> Self {
        Self {
            id: list.id.clone(),
            title: list.title.clone(),
            library: list.library.clone(),
            taken: list.taken.clone(),
            kept: list.frozen.clone(),
            numbers: list.numbers,
            steps: leaves.iter().map(Source::of).collect(),
        }
    }

    fn is(&self, list: &Checklist, leaves: &[Leaf<'_>]) -> bool {
        self.id == list.id
            && self.title == list.title
            && self.library == list.library
            && self.taken == list.taken
            && self.kept == list.frozen
            && self.numbers == list.numbers
            && self.steps.len() == leaves.len()
            && self.steps.iter().zip(leaves).all(|(was, now)| was.is(now))
    }
}

/// A table, or an answer, as it was when the formulas were worked out.
struct Source {
    step: String,
    code: String,
    kind: AnswerType,
    /// `None` for a step without one.
    table: Option<Table>,
    value: Option<AnswerValue>,
    tags: Vec<u64>,
}

impl Source {
    fn of(leaf: &Leaf<'_>) -> Self {
        Self {
            step: leaf.step.id.clone(),
            code: leaf.step.code.clone(),
            kind: leaf.step.answer_type,
            table: table_of(leaf.step).cloned(),
            value: leaf.value.cloned(),
            tags: leaf.step.tags.clone(),
        }
    }

    fn is(&self, leaf: &Leaf<'_>) -> bool {
        self.step == leaf.step.id
            && self.code == leaf.step.code
            && self.kind == leaf.step.answer_type
            && self.table.as_ref() == table_of(leaf.step)
            && self.value.as_ref() == leaf.value
            && self.tags == leaf.step.tags
    }
}

/// The formulas as they were worked out last, by whether the open checklist's tables are as their
/// author made them.
#[derive(Default)]
pub(super) struct Sums {
    held: [Option<Rc<Worked>>; 2],
    /// Whether it was looked at in the frame being drawn. Nothing changes until that is done.
    seen: [bool; 2],
    drawing: bool,
}

impl Sums {
    pub(super) fn draw(&mut self, drawing: bool) {
        self.drawing = drawing;
        self.seen = [false; 2];
    }
}

/// What clicked cells put in the formula being typed.
pub(super) struct Pointed {
    /// Where it is in the text.
    pub(super) at: Range<usize>,
    pub(super) from: Picked,
    /// The mouse button is still down.
    pub(super) dragging: bool,
    /// Where it went down, until the mouse was moved from there.
    pub(super) pressed: Option<Point<Pixels>>,
}

/// Cells that were copied here: pasted in the same table, their formulas go along.
pub(super) struct Copied {
    /// As they are on the clipboard. Something else there was copied since.
    pub(super) shown: Vec<Vec<String>>,
    pub(super) step: String,
    pub(super) cells: Vec<Vec<GridCell>>,
    /// Whether they were cut out and are yet to be pasted. Their formulas still take what they did.
    pub(super) cut: bool,
}

/// Why a cell with a formula shows a sign and no result.
pub(super) fn fault_text(fault: Fault) -> String {
    match fault {
        Fault::Waiting => t!("table.fault_waiting"),
        Fault::Zero => t!("table.fault_zero"),
        Fault::Circle => t!("table.fault_circle"),
        Fault::CellGone => t!("table.fault_cell"),
        Fault::NoTable => t!("table.fault_table"),
        Fault::ListUnread => t!("table.fault_list_unread"),
        Fault::Value => t!("table.fault_value"),
        Fault::Number => t!("table.fault_number"),
        Fault::TooMuch => t!("table.fault_too_much"),
        Fault::NotAvailable => t!("table.fault_none"),
        Fault::NoneTagged => t!("table.fault_none_tagged"),
        Fault::ManyTagged => t!("table.fault_many_tagged"),
        Fault::TagGone => t!("table.fault_tag_gone"),
        Fault::Unreadable => t!("table.bad_formula"),
    }
    .into_owned()
}

/// Why a formula is not taken.
pub(super) fn bad_text(bad: &BadFormula) -> String {
    match bad {
        BadFormula::Unreadable => t!("table.bad_formula"),
        BadFormula::NoCell(name) => t!("table.bad_cell", name = name),
        BadFormula::NoTable(name) => t!("table.bad_table", name = name),
        BadFormula::NoAnswer(name) => {
            t!(
                "table.bad_answer",
                name = name,
                answer = arke_project::ANSWER
            )
        }
        BadFormula::NoWord(name) => t!("table.bad_word", name = name),
        BadFormula::Grouped(number) => t!("table.bad_grouped", number = number),
        BadFormula::NoTag(name) => t!("table.bad_tag", name = name),
        BadFormula::NoFunction => t!("table.bad_function"),
        BadFormula::ManyValues => t!("table.bad_many"),
        BadFormula::TooLong => t!("table.bad_long"),
        BadFormula::ListUnread => t!("table.bad_list_unread"),
    }
    .into_owned()
}

/// The table that the step is answered in. One that is answered in another way can still keep one.
pub(in crate::workspace::project) fn table_of(step: &Step) -> Option<&Table> {
    let table = step.table.as_ref();
    table.filter(|_| step.answer_type == AnswerType::Table)
}

/// The ids of a checklist's steps with a table.
pub(in crate::workspace::project) fn table_steps(list: &Checklist) -> impl Iterator<Item = &str> {
    let steps = list.groups.iter().flat_map(|group| &group.steps);
    steps
        .filter(|step| table_of(step).is_some())
        .map(|step| step.id.as_str())
}

impl ProjectPane {
    /// The tags of the project.
    pub(in crate::workspace::project) fn project_tags(&self) -> &[ProjectTag] {
        let project = self.project.as_ref();
        project.map_or(&[], |project| project.state.tags.as_slice())
    }

    /// The steps of the project's checklists, if any of them has a table. In the open one they have
    /// what is typed so far, or with `defines` nothing that was entered.
    pub(super) fn leaves(&self, defines: bool) -> Vec<Leaf<'_>> {
        let open_path = self.checklist_path.as_ref();
        let open = self.checklist.as_ref();
        let mut lists: Vec<(&Checklist, bool)> = self
            .lists
            .iter()
            .map(|(path, held)| match open {
                Some(open) if open_path == Some(path) => (open, true),
                _ => (held, false),
            })
            .collect();
        if let Some(open) = open
            && !lists.iter().any(|(_, open)| *open)
        {
            // A second version is worked out in the place of the first one.
            lists.retain(|(list, _)| list.id != open.id);
            lists.push((open, true));
        }
        let mut out = Vec::new();
        if !lists
            .iter()
            .any(|(list, _)| table_steps(list).next().is_some())
        {
            return out;
        }
        for (list, open) in lists {
            if open {
                out.extend(self.open_leaves(list, defines));
                continue;
            }
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            out.extend(steps.map(|step| Leaf {
                list,
                step,
                value: step.answer.value.as_ref(),
            }));
        }
        out
    }

    /// The steps of `list`, which is the open one: see [`Self::leaves`].
    fn open_leaves<'a>(
        &'a self,
        list: &'a Checklist,
        defines: bool,
    ) -> impl Iterator<Item = Leaf<'a>> {
        let steps = list.groups.iter().flat_map(|group| &group.steps);
        steps.map(move |step| {
            let value = match self.drafts.get(&step.id) {
                _ if defines && table_of(step).is_some() => None,
                Some(draft) => draft.value.as_ref(),
                None => step.answer.value.as_ref(),
            };
            Leaf { list, step, value }
        })
    }

    /// The project's tables with their formulas worked out, as they are now.
    pub(super) fn worked(&self, defines: bool) -> Rc<Worked> {
        let at = usize::from(defines);
        let mut sums = self.tables.sums.borrow_mut();
        if sums.drawing
            && sums.seen[at]
            && let Some(held) = &sums.held[at]
        {
            return Rc::clone(held);
        }
        sums.seen[at] = true;
        let open = self.checklist.as_ref().map(|open| {
            let leaves: Vec<_> = self.open_leaves(open, defines).collect();
            (open, leaves)
        });
        let numbers = open.as_ref().and(self.checklist_path.as_deref());
        let numbers = self.lists.numbers(numbers);
        // Its author sees all of a table.
        let hidden = if defines {
            Hidden::default()
        } else {
            self.judged().cells().clone()
        };
        let steps: Vec<&str> = self.checklist.iter().flat_map(table_steps).collect();
        let lacks = !self.lists_unread.is_empty();
        if let Some(held) = &sums.held[at]
            && held.steps == steps
            && held.hidden == hidden
            && held.minute.is_none_or(|minute| minute == this_minute())
            && held
                .tags
                .iter()
                .map(|(id, name)| (*id, name.as_str()))
                .eq(self
                    .project_tags()
                    .iter()
                    .map(|tag| (tag.id, tag.name.as_str())))
            && held.made_of == numbers
            && held.lacks == lacks
            && match (&held.open, &open) {
                (Some(was), Some((open, leaves))) => was.is(open, leaves),
                (was, now) => was.is_none() && now.is_none(),
            }
        {
            return Rc::clone(held);
        }
        // Not that of the minute it ends in.
        let minute = this_minute();
        let book = Book::new(self.leaves(defines))
            .with_tags(self.project_tags())
            .with_unread(lacks);
        let mut by_time = book.goes_by_time(&steps);
        let results = book.work_out(&steps, &hidden);
        let keeps = self.checklist.as_ref();
        let keeps = keeps.filter(|open| !open.frozen.is_empty());
        let live = keeps.map(|open| {
            let book = book.without_kept(&open.id);
            by_time |= book.goes_by_time(&steps);
            book.work_out(&steps, &hidden)
        });
        let tags = self.project_tags().iter();
        let worked = Rc::new(Worked {
            made_of: numbers,
            open: open.map(|(open, leaves)| Opened::of(open, &leaves)),
            tags: tags.map(|tag| (tag.id, tag.name.clone())).collect(),
            book,
            steps: steps.into_iter().map(str::to_owned).collect(),
            results,
            live,
            hidden,
            minute: by_time.then_some(minute),
            lacks,
        });
        sums.held[at] = Some(Rc::clone(&worked));
        worked
    }

    /// What is in a cell as it would be typed.
    pub(super) fn typed_text(&self, step: &str, cell: &GridCell, defines: bool) -> String {
        let style = &self.tables.style;
        if is_formula(&cell.text) {
            let worked = self.worked(defines);
            worked.book.typed(step, &cell.id, &cell.text, style)
        } else {
            style.typed(&cell.text)
        }
    }

    /// What is typed or pasted for a cell as it is stored.
    pub(super) fn stored_text(
        &self,
        step: &str,
        cell: &GridCell,
        typed: &str,
        defines: bool,
    ) -> Result<String, BadFormula> {
        self.stored_from(&self.tables.style, step, cell, typed, defines)
    }

    /// As [`Self::stored_text`], of what was written as in `style`.
    fn stored_from(
        &self,
        style: &NumberStyle,
        step: &str,
        cell: &GridCell,
        typed: &str,
        defines: bool,
    ) -> Result<String, BadFormula> {
        if is_formula(typed.trim()) {
            let worked = self.worked(defines);
            worked.book.read(step, &cell.id, typed.trim(), style)
        } else {
            Ok(style.stored(typed, cell.setup.shape))
        }
    }

    /// The text for a cell that `value` is pasted in. `source` is what it was copied from, if that
    /// was here.
    pub(super) fn pasted_text(
        &self,
        step: &str,
        cell: &GridCell,
        value: &str,
        source: Option<(&str, &GridCell)>,
        defines: bool,
    ) -> Result<String, BadFormula> {
        let sheet = &self.tables.sheet;
        let Some((from, source)) = source else {
            // From another program, which writes numbers and formulas as this computer does.
            return self.stored_from(sheet, step, cell, value, defines);
        };
        if !is_formula(&source.text) {
            // Not as it is shown: that may be rounded.
            return Ok(source.text.clone());
        }
        if from == step {
            let book = &self.worked(defines).book;
            let copied = self.tables.copied.as_ref().filter(|copied| copied.cut);
            return Ok(match copied {
                Some(copied) => {
                    let ids = copied.cells.iter().flatten().map(|cell| &cell.id);
                    let ids: Vec<&CellId> = ids.collect();
                    book.carried(step, &source.text, (&source.id, &cell.id), &ids)
                }
                None => book.copied(step, &source.text, &source.id, &cell.id),
            });
        }
        // What it comes to. A sign or a text that looks like a formula is not one.
        Ok(match &source.figure {
            Figure::Number(number, Shape::General | Shape::Number(_)) => number.to_string(),
            _ => sheet.stored(value.trim_start_matches('='), cell.setup.shape),
        })
    }

    /// What is typed in the open cell as it is to be stored. `None` if that is no change.
    pub(super) fn typed_cell(
        &self,
        editor: &Editor,
        cx: &App,
    ) -> Option<Result<Vec<(CellId, String)>, BadFormula>> {
        let typed = editor.input.read(cx).text();
        let same = typed == editor.was && (editor.fill.is_empty() || !editor.confirmed);
        if same || typed.trim() == "=" {
            return None;
        }
        let step = self.open_step(&editor.step)?;
        let grid = self.table_grid(step, editor.defines)?;
        let cell = grid.cell(&editor.cell)?;
        let cells = self.for_cells(&editor.step, cell, typed, &editor.fill, editor.defines);
        let all = match cells {
            Ok(cells) => cells.into_iter(),
            Err(bad) => return Some(Err(bad)),
        };
        let new: Vec<_> = all
            .filter(|(id, text)| grid.cell(id).is_some_and(|cell| cell.text != *text))
            .collect();
        (!new.is_empty()).then_some(Ok(new))
    }

    /// What was typed for `cell` as it is stored there and in the cells of `fill`, in each with its
    /// own cells in the formula.
    pub(super) fn for_cells(
        &self,
        step: &str,
        cell: &GridCell,
        typed: &str,
        fill: &[CellId],
        defines: bool,
    ) -> Result<Vec<(CellId, String)>, BadFormula> {
        let text = self.stored_text(step, cell, typed, defines)?;
        let worked = self.worked(defines);
        let others = fill.iter().map(|id| {
            let text = if is_formula(&text) {
                worked.book.copied(step, &text, &cell.id, id)
            } else {
                text.clone()
            };
            (id.clone(), text)
        });
        let first = (cell.id.clone(), text.clone());
        Ok(std::iter::once(first).chain(others).collect())
    }

    /// What picked cells, which are in `grid`, are called in a formula of the step `own`.
    pub(super) fn picked_name(
        &self,
        own: &str,
        grid: &Grid,
        picked: &Picked,
        defines: bool,
    ) -> Option<String> {
        let block = Block::of(grid, picked)?;
        let corner = |row: usize, column: usize| &grid.rows[row].cells[column].id;
        let first = corner(block.top, block.left);
        let last = corner(block.bottom, block.right);
        let book = &self.worked(defines).book;
        let mut name = book.cell_name(own, &picked.step, first)?;
        if first != last {
            name.push(':');
            name.push_str(&grid.name(last)?);
        }
        Some(name)
    }

    /// Opens the picked cell for a formula. With more of them picked it goes in all that are empty
    /// or have one, each with its own cells in it.
    pub(super) fn write_formula(
        &mut self,
        picked: &Picked,
        grid: &Grid,
        block: Block,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cells = block.cells(grid);
        let takes = |cell: &&&GridCell| cell.text.is_empty() || is_formula(&cell.text);
        let first = cells.iter().find(takes).filter(|_| cells.len() > 1);
        let Some(start) = first.copied().or_else(|| grid.cell(&picked.from)) else {
            return;
        };
        let rest = cells.iter().filter(takes).filter(|c| c.id != start.id);
        let rest: Vec<CellId> = rest.map(|cell| cell.id.clone()).collect();
        self.tables.picked = Some(Picked::one(&picked.step, start.id.clone()));
        let typed = (!is_formula(&start.text)).then_some("=");
        self.write_cell(typed, window, cx);
        if let Some(editor) = &mut self.tables.editor
            && editor.cell == start.id
        {
            editor.fill = rest;
        }
    }

    /// Puts clicked cells in the formula being typed, where one can be. Whether it was.
    pub(super) fn point_at(&mut self, picked: &Picked, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &self.tables.editor else {
            return false;
        };
        let input = editor.input.read(cx);
        let (text, caret) = (input.text().to_owned(), input.selection());
        if !is_formula(text.trim_start()) {
            return false;
        }
        // The cells clicked before are replaced, unless something was typed after them.
        let last = editor.pointed.as_ref();
        let last = last.filter(|last| caret == (last.at.end..last.at.end));
        let at = last.map_or(caret, |last| last.at.clone());
        let Some((before, after)) = text.get(..at.start).zip(text.get(at.end..)) else {
            return false;
        };
        let opens = |c: char| "=+-*/^&<>(,;:".contains(c);
        if !before.trim_end().ends_with(opens) {
            return false;
        }
        let name = || {
            let grid = self.table_grid(self.open_step(&picked.step)?, editor.defines)?;
            self.picked_name(&editor.step, &grid, picked, editor.defines)
        };
        let Some(name) = name() else {
            return false;
        };
        let text = format!("{before}{name}{after}");
        let end = before.len() + name.len();
        let at = before.len()..end;
        editor.input.clone().update(cx, |input, cx| {
            input.replace_text(text, cx);
            input.select_range(end..end, cx);
        });
        if let Some(editor) = &mut self.tables.editor {
            self.tables.picked = Some(Picked::one(&editor.step, editor.cell.clone()));
            let from = match editor.pointed.take() {
                Some(last) if last.dragging => last.from,
                _ => picked.clone(),
            };
            editor.pointed = Some(Pointed {
                at,
                from,
                dragging: true,
                pressed: None,
            });
        }
        cx.notify();
        true
    }

    /// The mouse goes over a cell with the button down: the formula gets all from the first one.
    pub(super) fn point_over(
        &mut self,
        over: &Picked,
        (at, down): (Point<Pixels>, bool),
        cx: &mut Context<Self>,
    ) {
        let editor = self.tables.editor.as_mut();
        let Some(pointed) = editor.and_then(|editor| editor.pointed.as_mut()) else {
            return;
        };
        pointed.dragging &= down;
        if !pointed.dragging || pointed.from.step != over.step {
            return;
        }
        // A hand that only trembles means the one cell, also if another one came under the mouse.
        let tremble = cx.drag_threshold();
        let moved = pointed
            .pressed
            .map(|pressed| (at - pressed).map(|v| v.abs()));
        if moved.is_some_and(|moved| moved.x < tremble.width && moved.y < tremble.height) {
            return;
        }
        let picked = Picked {
            to: over.from.clone(),
            ..pointed.from.clone()
        };
        self.point_at(&picked, cx);
    }

    /// The bar over a table, for its author and for users who are to see it: the picked cell, and
    /// what is in it as it is typed.
    pub(super) fn formula_bar(
        &self,
        step: &Step,
        grid: &Grid,
        picked: Option<(usize, usize)>,
        access: Access,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cell = picked.map(|(row, column)| &grid.rows[row].cells[column]);
        let editor = self.tables.editor.as_ref();
        let editor = editor.filter(|editor| editor.step == step.id);
        let text = match (editor, cell) {
            (Some(editor), _) => editor.input.read(cx).text().to_owned(),
            (None, Some(cell)) => self.typed_text(&step.id, cell, self.defines_tables(cx)),
            _ => String::new(),
        };
        let mut name = cell.and_then(|cell| grid.name(&cell.id));
        if let Some(editor) = editor {
            name = grid.name(&editor.cell);
            if let Some(last) = editor.fill.last().and_then(|id| grid.name(id)) {
                name = name.map(|first| format!("{first}–{last}"));
            }
        }
        let writes = match access {
            Access::Define => cell.is_some(),
            Access::Fill => cell.is_some_and(GridCell::is_open),
            Access::Look => false,
        };
        let empty = is_formula(text.trim()) && text.trim() == "=";
        let selector = format!("table-formula-{}", step.id);
        let part = || div().flex_none().text_color(theme::text_subtle());
        let field = editor.filter(|editor| editor.in_bar);
        let field = field.map(|editor| editor.input.clone());
        let own = step.id.clone();
        let shown = if empty {
            t!("table.formula_hint").into_owned()
        } else {
            text.replace(['\r', '\n'], " ")
        };
        let can_write = writes || editor.is_some();
        let written = if let Some(field) = field {
            let place = div()
                .debug_selector(|| "table-formula-field".into())
                .flex_1()
                .min_w(px(0.));
            let name = name.clone().unwrap_or_default();
            spoken::field_in(place, || name, field).into_any_element()
        } else {
            div()
                .id("formula-text")
                .debug_selector({
                    let selector = format!("table-formula-text-{}", step.id);
                    move || selector
                })
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .when(empty, |d| d.text_color(theme::text_muted()))
                .map(|line| {
                    let said = || format!("{} {shown}", name.as_deref().unwrap_or_default());
                    if can_write {
                        line.a11y_lazy(Role::Button, said)
                    } else {
                        line.a11y_text_only(said)
                    }
                })
                .child(shown)
                .when(can_write, |d| {
                    d.cursor_text()
                        // An open cell keeps the keyboard, or it would be closed first.
                        .capture_any_mouse_down(|_, window, _| window.prevent_default())
                        .on_click(cx.listener(move |pane, event: &ClickEvent, window, cx| {
                            pane.write_in_bar(&own, event.position(), window, cx);
                        }))
                })
                .into_any_element()
        };
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .flex()
            .items_center()
            .gap(theme::s_8())
            .mb(theme::s_4())
            .px(theme::s_8())
            .min_h(theme::h_row())
            .border_1()
            .border_color(theme::line())
            .rounded(theme::r_8())
            .bg(theme::surface())
            .text_size(theme::fs_12())
            .child(
                part()
                    .min_w(theme::scaled_px(44.))
                    .child(name.unwrap_or_default()),
            )
            .child(
                // The cell being written keeps the keyboard, and so stays open until the builder
                // takes over what was typed there.
                div()
                    .flex_none()
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .child(Self::formula_button(&step.id, can_write, cx)),
            )
            .child(written)
            .into_any_element()
    }

    /// Opens the formula builder for the picked cell.
    fn formula_button(step: &str, on: bool, cx: &mut Context<Self>) -> Button {
        let id = step.to_owned();
        Button::new(SharedString::from(format!("table-fx-{step}")), "fx")
            .read_as(|| t!("table.builder_open"))
            .key_stop()
            .size(ButtonSize::Small)
            .disabled(!on)
            .tooltip(crate::workspace::tooltip(
                t!("table.builder_open").into_owned(),
            ))
            .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                pane.open_builder(&id, window, cx);
            }))
    }
}

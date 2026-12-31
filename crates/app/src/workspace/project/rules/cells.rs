// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Rules about tables: the cell that a rule goes by, and the parts of tables it hides, in the rule
//! dialog and in words.

use std::collections::BTreeSet;
use std::rc::Rc;

use arke_project::{
    AnswerType, Book, CellId, Checklist, Figure, Leaf, NumberStyle, RuleWhen, Spot, Step, StepRule,
    Table, Verdict, column_name,
};
use gpui::{
    AnyElement, App, Context, Entity, Focusable as _, SharedString, Window, div, prelude::*,
};

use super::super::{ProjectPane, grown_project_field, spoken};
use super::{MarkTip, RuleEdit, look, small_line};
use crate::components::{Button, ButtonSize};
use crate::text_input::TextInput;
use crate::theme;

/// What was picked in a table when the dialog is opened from there.
#[derive(Default)]
pub(in crate::workspace::project) struct Offer {
    /// The parts that the new rule hides.
    pub(in crate::workspace::project) spots: Vec<Spot>,
    /// The name of the cell that it may go by.
    pub(in crate::workspace::project) cell: Option<String>,
}

/// The part of the dialog that is about tables.
pub(super) struct Tables {
    /// The project's tables as their authors made them.
    book: Rc<Book>,
    pub(super) style: NumberStyle,
    /// The cell that the rule goes by, by its name.
    cell: Entity<TextInput>,
    /// Whether there is one.
    pub(super) by_cell: bool,
    /// A part of a table to add.
    spot: Entity<TextInput>,
    /// The parts that are listed, ticked or not.
    listed: Vec<Spot>,
    /// Those that were ticked from the start: they alone are no rule begun.
    given: BTreeSet<Spot>,
    pub(super) offer: Offer,
}

impl Tables {
    pub(super) fn new(
        book: Rc<Book>,
        style: NumberStyle,
        cell: Entity<TextInput>,
        spot: Entity<TextInput>,
        offer: Offer,
    ) -> Self {
        Self {
            book,
            style,
            cell,
            by_cell: false,
            spot,
            listed: offer.spots.clone(),
            given: offer.spots.iter().cloned().collect(),
            offer,
        }
    }
}

/// The conditions that a cell can meet, with their names.
pub(super) fn conditions() -> Vec<(SharedString, String, RuleWhen)> {
    let none = String::new;
    [
        ("equals", RuleWhen::Equals(none())),
        ("differs", RuleWhen::Differs(none())),
        ("less", RuleWhen::Less(none())),
        ("at-most", RuleWhen::AtMost(none())),
        ("more", RuleWhen::More(none())),
        ("at-least", RuleWhen::AtLeast(none())),
        ("contains", RuleWhen::Contains(none())),
        ("empty", RuleWhen::Empty),
        ("filled", RuleWhen::Filled),
    ]
    .into_iter()
    .map(|(id, when)| (id.into(), when_text(&when, None), when))
    .collect()
}

/// A condition in words. With `style`, what it compares with is written as in a cell.
pub(super) fn when_text(when: &RuleWhen, style: Option<&NumberStyle>) -> String {
    let word = match when {
        RuleWhen::Yes => t!("project.yes"),
        RuleWhen::No => t!("project.no"),
        RuleWhen::Na => t!("project.na"),
        RuleWhen::Complete => t!("project.complete"),
        RuleWhen::Incomplete => t!("project.rule_incomplete"),
        RuleWhen::Empty => t!("project.rule_empty"),
        RuleWhen::Filled => t!("project.rule_filled"),
        RuleWhen::Equals(_) => t!("project.rule_equals"),
        RuleWhen::Contains(_) => t!("project.rule_contains"),
        RuleWhen::Differs(_) => t!("table.rule_differs"),
        RuleWhen::Less(_) => t!("table.rule_less"),
        RuleWhen::AtMost(_) => t!("table.rule_at_most"),
        RuleWhen::More(_) => t!("table.rule_more"),
        RuleWhen::AtLeast(_) => t!("table.rule_at_least"),
    };
    let value = when.value().filter(|value| !value.is_empty());
    value.map_or_else(
        || word.clone().into_owned(),
        |value| {
            let value = style.map_or_else(|| value.clone(), |style| style.typed(value));
            format!("{word} {value}")
        },
    )
}

/// `when` with the `text` that was typed to compare a cell with, or what is wrong with that.
pub(super) fn when_cell(
    when: &RuleWhen,
    text: &str,
    style: &NumberStyle,
) -> Result<RuleWhen, String> {
    let value = style.stored(text, None);
    let compares = matches!(
        when,
        RuleWhen::Less(_) | RuleWhen::AtMost(_) | RuleWhen::More(_) | RuleWhen::AtLeast(_)
    );
    if compares && !matches!(Figure::read(&value), Figure::Number(..)) {
        return Err(t!("table.rule_need_number").into_owned());
    }
    Ok(match when {
        RuleWhen::Differs(_) => RuleWhen::Differs(value),
        RuleWhen::Contains(_) => RuleWhen::Contains(value),
        RuleWhen::Less(_) => RuleWhen::Less(value),
        RuleWhen::AtMost(_) => RuleWhen::AtMost(value),
        RuleWhen::More(_) => RuleWhen::More(value),
        RuleWhen::AtLeast(_) => RuleWhen::AtLeast(value),
        _ => RuleWhen::Equals(value),
    })
}

/// The names in `text` between its commas, except for those in the quotes of a step's code.
fn listed(text: &str) -> Vec<&str> {
    let mut quoted = false;
    text.split(|c| {
        quoted ^= c == '\'';
        !quoted && matches!(c, ',' | ';')
    })
    .collect()
}

fn steps(list: &Checklist) -> impl Iterator<Item = &Step> {
    list.groups.iter().flat_map(|group| &group.steps)
}

/// `B3`, for a cell that its author made.
fn place_of(table: &Table, row: Option<&str>, column: Option<&str>) -> Option<String> {
    let mut out = String::new();
    if let Some(column) = column {
        let at = table.columns.iter().position(|held| held.id == column)?;
        out.push_str(&column_name(at));
    }
    if let Some(row) = row {
        let at = table.rows.iter().position(|held| held.id == row)?;
        out.push_str(&(at + 1).to_string());
    }
    Some(out)
}

/// What a cell is called in its own table, wherever that is.
pub(super) fn cell_name<'a>(
    lists: impl Iterator<Item = &'a Checklist>,
    cell: &CellId,
) -> Option<String> {
    let mut tables = lists.flat_map(steps).filter_map(|step| step.table.as_ref());
    tables.find_map(|table| place_of(table, Some(&cell.row), Some(&cell.column)))
}

/// A part of a table in words: `MAT-004 · Row 3`, with the checklist before it if that is not the
/// one with the id `own`.
pub(super) fn spot_label<'a>(
    mut lists: impl Iterator<Item = &'a Checklist>,
    own: &str,
    spot: &Spot,
) -> Option<String> {
    let (list, step) = lists.find_map(|list| Some((list, list.step(&spot.step)?)))?;
    let place = place_of(
        step.table.as_ref()?,
        spot.row.as_deref(),
        spot.column.as_deref(),
    )?;
    let part = match (&spot.row, &spot.column) {
        (Some(_), Some(_)) => place,
        (Some(_), None) => t!("table.row", name = place).into_owned(),
        (None, Some(_)) => t!("table.column", name = place).into_owned(),
        (None, None) => t!("table.whole").into_owned(),
    };
    let code = step.code.trim();
    let step = if code.is_empty() { &step.text } else { code };
    Some(if list.id == own {
        format!("{step} · {part}")
    } else {
        format!("{} · {step} · {part}", list.title)
    })
}

impl RuleEdit {
    /// Puts what `rule` has to do with tables in the fields. Whether its cell is still there.
    pub(super) fn fill_tables(&mut self, rule: Option<&StepRule>, cx: &mut App) -> bool {
        self.spots = rule.map_or_default(|rule| rule.spots.iter().cloned().collect());
        self.tables.given.clear();
        for spot in &self.spots {
            if !self.tables.listed.contains(spot) {
                self.tables.listed.push(spot.clone());
            }
        }
        let cell = rule.and_then(|rule| rule.cell.as_ref());
        let name = cell.and_then(|cell| self.name_of(cell));
        self.tables.by_cell = name.is_some();
        let known = cell.is_none() || name.is_some();
        self.tables
            .cell
            .update(cx, |input, cx| input.set_text(name.unwrap_or_default(), cx));
        self.tables
            .spot
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        known
    }

    /// All fields that are typed in.
    pub(in crate::workspace::project) const fn fields(&self) -> [&Entity<TextInput>; 4] {
        let tables = &self.tables;
        [&self.value, &self.find, &tables.cell, &tables.spot]
    }

    fn name_of(&self, cell: &CellId) -> Option<String> {
        self.tables.book.cell_name(&self.source, &self.source, cell)
    }

    /// Whether `rule` goes by a cell that is gone.
    pub(super) fn lost_cell(&self, rule: &StepRule) -> bool {
        let cell = rule.cell.as_ref();
        cell.is_some_and(|cell| self.name_of(cell).is_none())
    }

    pub(super) fn begun_tables(&self, cx: &App) -> bool {
        let blank = |input: &Entity<TextInput>| input.read(cx).text().trim().is_empty();
        // Unticking all of them leaves nothing that could be meant.
        let ticked = !self.spots.is_empty() && self.spots != self.tables.given;
        ticked || !blank(&self.tables.cell) || !blank(&self.tables.spot)
    }

    /// Adds the parts of tables that are written in their field, if there are any.
    pub(super) fn take_spot(&mut self, cx: &mut App) -> Result<(), String> {
        let text = self.tables.spot.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return Ok(());
        }
        let find = |name: &str| self.tables.book.spot(&self.source, name);
        // A step's code can have a comma in it.
        let spots = match find(&text) {
            Some(spot) => vec![spot],
            None => listed(&text)
                .into_iter()
                .map(|name| {
                    find(name)
                        .ok_or_else(|| t!("table.rule_bad_part", name = name.trim()).into_owned())
                })
                .collect::<Result<_, _>>()?,
        };
        for spot in spots {
            if !self.tables.listed.contains(&spot) {
                self.tables.listed.push(spot.clone());
            }
            self.spots.insert(spot);
        }
        self.tables
            .spot
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        Ok(())
    }

    /// The cell that the rule goes by, if one is written.
    pub(super) fn written_cell(&self, cx: &App) -> Result<Option<CellId>, String> {
        if !self.tables.by_cell {
            return Ok(None);
        }
        let name = self.tables.cell.read(cx).text().trim();
        let spot = self.tables.book.spot(&self.source, name);
        let spot = spot.filter(|spot| spot.step == self.source);
        let cell = spot.and_then(|spot| Some(CellId::new(&spot.row?, &spot.column?)));
        cell.map(Some)
            .ok_or_else(|| t!("table.rule_bad_cell", name = name).into_owned())
    }
}

impl ProjectPane {
    /// The parts of the table of `step` that rules of the project can hide, with where such a rule
    /// is and what it says.
    pub(in crate::workspace::project) fn hiding_rules(
        &self,
        step: &str,
    ) -> Vec<(Spot, SharedString)> {
        let open_path = self.checklist_path.as_ref();
        let others = self.lists.iter();
        let others = others.filter(|(path, _)| Some(path) != open_path);
        let all = self.checklist.iter().chain(others.map(|(_, list)| list));
        let mut out = Vec::new();
        for list in all {
            for group in &list.groups {
                let steps = group.steps.iter().map(|step| (Some(step), &step.rules));
                for (source, rules) in std::iter::once((None, &group.rules)).chain(steps) {
                    for rule in rules {
                        let spots = rule.spots.iter().filter(|spot| spot.step == step);
                        let mut spots = spots.peekable();
                        if spots.peek().is_none() {
                            continue;
                        }
                        // Once for all of them: it names each one.
                        let rule = self.rule_line(rule, Some(list));
                        let (list, from) = self.names(list, group, source);
                        let tip = format!("{list} / {from}: {rule}");
                        let tip = SharedString::from(tip);
                        out.extend(spots.map(|spot| (spot.clone(), tip.clone())));
                    }
                }
            }
        }
        out
    }

    /// Why a cell is hidden, told when it is asked for.
    pub(in crate::workspace::project) fn hidden_cell_tip(
        cx: &Context<Self>,
        step: &str,
        cell: &CellId,
        like: Option<String>,
    ) -> MarkTip {
        let pane = cx.entity().downgrade();
        let (step, cell) = (step.to_owned(), cell.clone());
        Box::new(move |cx| {
            pane.upgrade()
                .map_or_default(|pane| {
                    let pane = pane.read(cx);
                    pane.hidden_cell_text(&step, &cell, like.as_deref())
                })
                .into()
        })
    }

    fn hidden_cell_text(&self, step: &str, cell: &CellId, like: Option<&str>) -> String {
        let open = self.checklist_with_drafts();
        let mut lines: Vec<String> = self.with_placed(open.as_ref(), |lists| {
            let verdict = Verdict::of(lists);
            let reasons = arke_project::reasons_for_cell(lists, &verdict, step, cell, like);
            reasons
                .iter()
                .map(|reason| self.hidden_line(reason))
                .collect()
        });
        lines.dedup();
        lines.join("\n")
    }

    /// The project's tables as their authors made them.
    pub(super) fn author_book(&self) -> Rc<Book> {
        let open_path = self.checklist_path.as_ref();
        let others = self.lists.iter();
        let others = others.filter(|(path, _)| Some(path) != open_path);
        let all = self.checklist.iter().chain(others.map(|(_, list)| list));
        let book = Book::new(all.flat_map(|list| {
            steps(list).map(move |step| Leaf {
                list,
                step,
                value: None,
            })
        }));
        Rc::new(book.with_tags(self.project_tags()))
    }

    /// Something was typed in the field of the cell that the rule goes by.
    pub(super) fn rule_cell_written(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.rule_edit else {
            return;
        };
        let by_cell = !edit.tables.cell.read(cx).text().trim().is_empty();
        if edit.tables.by_cell != by_cell {
            edit.tables.by_cell = by_cell;
            edit.settle_when();
        }
        cx.notify();
    }

    pub(super) fn add_rule_spot(&mut self, cx: &mut Context<Self>) {
        self.change_rule(cx, |edit, cx| {
            edit.problem = edit.take_spot(cx).err();
        });
    }

    fn rule_field(
        id: &'static str,
        input: &Entity<TextInput>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        div()
            .min_w_0()
            .debug_selector(move || id.to_owned())
            .child(grown_project_field(input, focused, 230., 420., window, cx))
    }

    /// Which cell of the step's table the rule goes by.
    pub(super) fn rule_cell_rows(
        edit: &RuleEdit,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if edit.answer != Some(AnswerType::Table) {
            return Vec::new();
        }
        let mut row = spoken::field_in(
            div().flex().items_center().gap(theme::s_8()),
            || t!("table.rule_cell").into_owned(),
            Self::rule_field("rule-cell", &edit.tables.cell, window, cx),
        );
        let written = edit.tables.cell.read(cx).text().trim().to_owned();
        let offer = edit.tables.offer.cell.as_ref();
        if let Some(name) = offer.filter(|name| **name != written) {
            let (pane, cell) = (cx.entity().downgrade(), name.clone());
            let button = Button::new("rule-cell-picked", name.clone())
                .key_stop()
                .size(ButtonSize::Small)
                .on_click(move |_, _, cx| {
                    let _ = pane.update(cx, |pane, cx| {
                        if let Some(edit) = &pane.rule_edit {
                            let input = edit.tables.cell.clone();
                            input.update(cx, |input, cx| input.set_text(cell.clone(), cx));
                        }
                        pane.rule_cell_written(cx);
                    });
                });
            row = row.child(
                div()
                    .debug_selector(|| "rule-cell-picked".to_owned())
                    .child(button),
            );
        }
        let mut out = vec![
            small_line(t!("table.rule_cell").into_owned()),
            row.into_any_element(),
        ];
        if edit.tables.by_cell {
            out.push(small_line(t!("table.rule_at_once").into_owned()));
        }
        out
    }

    /// The parts of tables that the rule hides, and the field to add more.
    pub(super) fn rule_spot_rows(
        &self,
        edit: &RuleEdit,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let lists = || {
            let others = self.lists.iter().map(|(_, list)| list);
            self.checklist.iter().chain(others)
        };
        let any = lists().flat_map(steps).any(|step| step.table.is_some());
        if !any && edit.tables.listed.is_empty() {
            return Vec::new();
        }
        let own = self.checklist.as_ref().map_or("", |list| &list.id);
        let mut out = vec![look::heading(t!("table.rule_parts").into_owned()).into_any_element()];
        for (ix, spot) in edit.tables.listed.iter().enumerate() {
            let label = spot_label(lists(), own, spot);
            let label = label.unwrap_or_else(|| t!("project.rule_gone").into_owned());
            let (on, spot) = (edit.spots.contains(spot), spot.clone());
            let look = look::spot_look(label.clone());
            let set = move |edit: &mut RuleEdit, on| {
                if on {
                    edit.spots.insert(spot.clone());
                } else {
                    edit.spots.remove(&spot);
                }
            };
            let row = Self::rule_checkbox(format!("rule-spot-{ix}"), label, look, on, cx, set);
            out.push(row.into_any_element());
        }
        let pane = cx.entity().downgrade();
        let add = Button::new("rule-spot-add", t!("table.rule_part_add").into_owned())
            .key_stop()
            .size(ButtonSize::Small)
            .on_click(move |_, _, cx| {
                let _ = pane.update(cx, Self::add_rule_spot);
            });
        let row = div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(Self::rule_field("rule-spot", &edit.tables.spot, window, cx))
            .child(
                div()
                    .debug_selector(|| "rule-spot-add".to_owned())
                    .child(add),
            );
        out.push(row.into_any_element());
        out
    }
}

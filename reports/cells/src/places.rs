// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The cells of checklists that formulas name: what is in them, and what stands where one was.

use arke_project::{ANSWER, AnswerType, CellId, Checklist, Fault, NumberStyle, Spot, Step};

use crate::links::{is_range, link_to};
use crate::record::{Cell, Held, Kind, Place, Report, Value};
use crate::source::{Gone, Snapshot, answer, cell_value};
use crate::work_out::text;

/// How many values are named of cells that stand together.
const NAMED: usize = 5;

/// What stands now where a cell was that is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The id of its checklist.
    pub list: String,
    /// The cells as formulas keep them: see [`link_to`].
    pub link: String,
    /// What is in them.
    pub text: String,
}

/// What a formula names, and why that is only what was there last.
pub(crate) struct Found {
    pub(crate) place: Place,
    pub(crate) gone: Option<Gone>,
}

/// All cells of checklists that the formulas of `report` name. What was never read is left out.
pub(crate) fn look_up(report: &Report, source: Result<&Snapshot, Gone>) -> Vec<Found> {
    if let Ok(source) = source {
        source.work_out_for(report);
    }
    let links = report.direct().into_iter();
    let found = links.map(|link| {
        let last = report.place(link);
        let read = source.and_then(|source| source.place(link, last.map(|last| &*last.list)));
        match read {
            Ok(place) => Found { place, gone: None },
            Err(why) => Found {
                place: last.cloned().unwrap_or_else(|| nowhere(link)),
                gone: Some(why),
            },
        }
    });
    found.collect()
}

/// The cells of checklists that the formulas of `report` name, as they are now: see
/// [`Report::places`].
pub fn places_now(report: &Report, source: &Snapshot) -> Vec<Place> {
    let found = look_up(report, Ok(source)).into_iter();
    found
        .map(|found| found.place)
        .filter(|place| !place.at.is_empty())
        .collect()
}

/// Stands for a cell of which nothing is known.
fn nowhere(link: &str) -> Place {
    Place {
        link: link.to_owned(),
        list: String::new(),
        code: String::new(),
        called: String::new(),
        at: String::new(),
        rows: Vec::new(),
    }
}

/// Where a cell of the report is linked to, by what it was called last: `Planning · PLA-103 · B3`.
/// So also reports from before formulas could name such cells know where one was.
pub(crate) fn place_of_link(cell: &Cell) -> Option<Place> {
    let Kind::Link {
        list,
        step,
        cell: at,
    } = &cell.kind
    else {
        return None;
    };
    let (rest, place) = match at {
        Some(_) => cell.label.rsplit_once(" · ")?,
        None => (cell.label.as_str(), ANSWER),
    };
    let (_, code) = rest.rsplit_once(" · ")?;
    let is_good = at.is_none() || corner(place).is_some();
    (is_good && !code.trim().is_empty()).then(|| Place {
        link: link_to(step, at.as_ref()),
        list: list.clone(),
        code: code.to_owned(),
        called: code.to_owned(),
        at: place.to_owned(),
        rows: vec![vec![cell.last.value.clone()]],
    })
}

/// The column and the row of `B3`, from 0.
pub(crate) fn corner(name: &str) -> Option<(usize, usize)> {
    let digits = name.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = name.split_at(digits);
    let is_good = (1..=3).contains(&letters.len())
        && letters.bytes().all(|letter| letter.is_ascii_alphabetic())
        && digits.bytes().all(|digit| digit.is_ascii_digit());
    if !is_good {
        return None;
    }
    let column = letters.bytes().fold(0, |sum, letter| {
        sum * 26 + usize::from(letter.to_ascii_uppercase() - b'A') + 1
    });
    Some((column - 1, digits.parse::<usize>().ok()?.checked_sub(1)?))
}

/// The columns and rows at both ends of `B3` or `A1:B3`.
pub(crate) fn area(name: &str) -> Option<[(usize, usize); 2]> {
    let (from, to) = name.split_once(':').unwrap_or((name, name));
    Some([corner(from)?, corner(to)?])
}

impl Snapshot {
    /// What is in the cells that formulas keep as `link`. Their checklist was `list`.
    pub(crate) fn place(&self, link: &str, list: Option<&str>) -> Result<Place, Gone> {
        let (id, cells) = link.split_once('!').ok_or(Gone::Cell)?;
        let Some((list, step)) = self.step(id) else {
            let has_list = list.is_some_and(|id| self.lists().any(|held| held.id == id));
            return Err(match (has_list, self.is_whole()) {
                (true, _) => Gone::Step,
                (false, true) => Gone::List,
                (false, false) => Gone::Unreadable,
            });
        };
        let (at, rows) = if link == link_to(id, None) {
            // It had an answer when it was named.
            if step.answer_type == AnswerType::Table {
                return Err(Gone::Cell);
            }
            (ANSWER.to_owned(), vec![vec![answer(step).value]])
        } else {
            self.cells_at(step, cells)?
        };
        let is_hidden = self.hides(list, step);
        let empty = |row: Vec<Value>| row.into_iter().map(|_| Value::Empty).collect();
        let whole = Spot {
            step: id.to_owned(),
            row: None,
            column: None,
        };
        let code = step.code.trim();
        let called = self.book().spot_name("", &whole).and_then(|(name, _)| name);
        Ok(Place {
            link: link.to_owned(),
            list: list.id.clone(),
            code: code.to_owned(),
            called: called.unwrap_or_else(|| code.to_owned()),
            at,
            rows: if is_hidden {
                rows.into_iter().map(empty).collect()
            } else {
                rows
            },
        })
    }

    /// What the cells of a table are called now, and what is in them. The table knows what is left
    /// of cells whose ends went.
    fn cells_at(&self, step: &Step, cells: &str) -> Result<(String, Vec<Vec<Value>>), Gone> {
        let grid = self.grid(step).ok_or(Gone::Cell)?;
        let (own, style) = (CellId::new("", ""), NumberStyle::default());
        let link = format!("=⟦{cells}⟧");
        let typed = self.book().typed(&step.id, &own, &link, &style);
        let at = typed.trim_start_matches('=').replace('$', "");
        let [(left, top), (right, bottom)] = area(&at).ok_or(Gone::Cell)?;
        let rows = grid.rows.get(top..=bottom).ok_or(Gone::Cell)?.iter();
        let rows = rows.map(|row| row.cells.get(left..=right).unwrap_or_default());
        let rows: Vec<Vec<Value>> = rows
            .map(|cells| cells.iter().map(cell_value).collect())
            .collect();
        let lacks =
            |value: &Value| matches!(value, Value::Fault(sign) if sign == Fault::CellGone.sign());
        if !self.is_whole() && rows.iter().flatten().any(lacks) {
            return Err(Gone::Unreadable);
        }
        Ok((at, rows))
    }

    /// What stands where `place` was: in the same step, or in the only one of its checklist that has
    /// the same code now, and called the same. `None` if there is nothing, or a rule hides it.
    pub(crate) fn standing(&self, place: &Place, style: &NumberStyle) -> Option<Standing> {
        let id = place.link.split_once('!')?.0;
        let same_code = |step: &&Step| step.code.trim().to_lowercase() == place.code.to_lowercase();
        let (list, step) = self.step(id).or_else(|| {
            let list = self.lists().find(|list| list.id == place.list)?;
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            let mut steps = steps.filter(same_code);
            let step = steps.next()?;
            steps.next().is_none().then_some((list, step))
        })?;
        if self.hides(list, step) {
            return None;
        }
        let link = if place.at == ANSWER {
            link_to(&step.id, None)
        } else {
            let grid = self.grid(step)?;
            let [from, to] = area(&place.at)?;
            let id =
                |(column, row): (usize, usize)| Some(&grid.rows.get(row)?.cells.get(column)?.id);
            let (from, to) = (id(from)?, id(to)?);
            let link = link_to(&step.id, Some(from));
            if is_range(&place.at) {
                format!("{link}:{}.{}", to.row, to.column)
            } else {
                link
            }
        };
        // Also says that a step that now has a table has no answer.
        let held = self.place(&link, None).ok()?;
        let text = if place.at == ANSWER {
            text(&answer(step), None, style)
        } else {
            words_of(held.rows.iter().flatten(), style)
        };
        Some(Standing {
            list: list.id.clone(),
            link,
            text,
        })
    }

    /// The step with this id, wherever it is.
    pub(crate) fn step(&self, id: &str) -> Option<(&Checklist, &Step)> {
        self.lists().find_map(|list| Some((list, list.step(id)?)))
    }
}

/// Some values in words. Of many, the first.
pub(crate) fn words_of<'a>(values: impl Iterator<Item = &'a Value>, style: &NumberStyle) -> String {
    listed(values.map(|value| {
        let held = Held {
            value: value.clone(),
            words: None,
        };
        text(&held, None, style)
    }))
}

/// Some texts beside each other. Of many, the first.
pub(crate) fn listed(mut texts: impl Iterator<Item = String>) -> String {
    let mut out: Vec<String> = texts.by_ref().take(NAMED).collect();
    if texts.next().is_some() {
        out.push("…".into());
    }
    out.join(" · ")
}

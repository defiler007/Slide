// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a report keeps about its cells.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use arke_project::{CellId, Fault, Figure, NumberStyle, Shape, goes_by_time, is_formula};
use serde::{Deserialize, Serialize};

use crate::links::{self, Piece};

/// All cells of a report, and the project they are linked to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The project, once a cell is linked to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectRef>,
    /// In the order in which they were made. What formulas keep as all from one cell to another is
    /// so in this order.
    #[serde(default)]
    pub cells: Vec<Cell>,
    /// The tags of the project that its formulas go by, as they were last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// The cells of checklists that its formulas name, as they were last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
    /// How numbers and dates are written in it, as its project did or as on the computer where it
    /// was made.
    #[serde(
        default,
        deserialize_with = "sound_style",
        skip_serializing_if = "Option::is_none"
    )]
    pub numbers: Option<NumberStyle>,
    /// The ids of the cells in the order in which they stand in the text: the first is R1, the
    /// second R2. Whoever has the text says this, also that none is in it. Without a text they are
    /// as in `cells`.
    #[serde(skip)]
    pub order: Option<Vec<String>>,
}

fn sound_style<'de, D>(from: D) -> Result<Option<NumberStyle>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let style = Option::<NumberStyle>::deserialize(from)?;
    Ok(style.filter(NumberStyle::is_sound))
}

impl Report {
    /// How numbers are written in it, which is as `here` as long as it does not say.
    #[must_use]
    pub fn style(&self, here: &NumberStyle) -> NumberStyle {
        self.numbers.unwrap_or(*here)
    }
}

/// Cells of a checklist that a formula names, with what they had last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Which ones, as formulas keep them: see [`link_to`](crate::link_to).
    pub link: String,
    /// The id of their checklist.
    pub list: String,
    /// The code of their step.
    pub code: String,
    /// What formulas call the step. That is its code, unless more than one has that.
    pub called: String,
    /// What they are called in its table, such as `B1` or `A1:A3`, or `ANSWER`.
    pub at: String,
    /// What is in them, row by row.
    pub rows: Vec<Vec<Value>>,
}

/// A tag of the project, with what the functions about it came to last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    /// Its id.
    pub id: u64,
    /// Its name, by which it is typed.
    pub name: String,
    /// What the one cell with it has.
    pub value: Value,
    /// The sum of all that has it.
    pub sum: Value,
    /// How many have it.
    pub count: Value,
}

impl Report {
    /// The cell with this id.
    pub fn cell(&self, id: &str) -> Option<&Cell> {
        self.cells.iter().find(|cell| cell.id == id)
    }

    /// The ids of the cells that the formulas of `cell` work with, also those of its colors.
    pub fn used_by<'a>(&'a self, cell: &'a Cell) -> impl Iterator<Item = &'a str> {
        cell.formulas().flat_map(|formula| self.used(formula))
    }

    /// The cells that a formula works with.
    pub(crate) fn used<'a>(&'a self, formula: &str) -> Vec<&'a str> {
        let at = |id: &str| self.cells.iter().position(|cell| cell.id == id);
        let mut out = Vec::new();
        for piece in links::pieces(formula) {
            match piece {
                Piece::One(id) => out.extend(links::own_id(id).and_then(at)),
                Piece::List(ids) => out.extend(ids.into_iter().filter_map(at)),
                Piece::Range(from, to) => {
                    if let (Some(from), Some(to)) = (at(from), at(to)) {
                        out.extend(from.min(to)..=from.max(to));
                    }
                }
                Piece::Text(_) | Piece::Tag(_) | Piece::Direct(_) | Piece::Unknown => {}
            }
        }
        out.into_iter()
            .map(|ix| self.cells[ix].id.as_str())
            .collect()
    }

    /// The ids of all cells in the order in which they are numbered.
    pub fn numbered(&self) -> Vec<&str> {
        let order = self.order.as_deref().unwrap_or_default();
        let held: HashSet<&str> = self.cells.iter().map(|cell| cell.id.as_str()).collect();
        let in_text: HashSet<&str> = order.iter().map(String::as_str).collect();
        let first = order.iter().map(String::as_str);
        let first = first.filter(|id| held.contains(id));
        let rest = self.cells.iter();
        let rest = rest.filter(|cell| !in_text.contains(cell.id.as_str()));
        first.chain(rest.map(|cell| cell.id.as_str())).collect()
    }

    /// These cells from top to bottom, if they stand below each other in the text and in another
    /// order here. A formula calls them `R1:R3` then, so that has to be what it works with: the
    /// first one is not the same for all functions.
    pub(crate) fn as_in_text<'a>(&self, ids: &[&'a str]) -> Option<Vec<&'a str>> {
        let numbered = self.numbered();
        let at = |id: &str| numbered.iter().position(|held| *held == id);
        let places: Vec<(usize, &str)> = ids
            .iter()
            .map(|id| Some((at(id)?, *id)))
            .collect::<Option<_>>()?;
        let mut sorted = places.clone();
        sorted.sort_unstable();
        let is_whole = sorted.windows(2).all(|two| two[1].0 == two[0].0 + 1);
        (is_whole && sorted != places).then(|| sorted.into_iter().map(|(_, id)| id).collect())
    }

    /// What the cell is called in formulas, such as `R2`.
    pub fn name(&self, id: &str) -> Option<String> {
        let at = self.numbered().iter().position(|held| *held == id)?;
        Some(own_name(at))
    }

    /// What all cells are called in formulas, by their ids. For many of them this is much faster
    /// than [`Self::name`], which numbers all of them each time.
    pub fn names(&self) -> HashMap<&str, String> {
        let mut out = HashMap::new();
        for (at, id) in self.numbered().into_iter().enumerate() {
            out.entry(id).or_insert_with(|| own_name(at));
        }
        out
    }

    /// The cells of checklists that formulas name, each of them once.
    pub(crate) fn direct(&self) -> BTreeSet<&str> {
        self.cells.iter().flat_map(Cell::direct).collect()
    }

    /// Whether one of its own formulas can come to something else with nothing changed but the time.
    pub(crate) fn goes_by_time(&self) -> bool {
        let mut formulas = self.cells.iter().flat_map(Cell::formulas);
        formulas.any(goes_by_time)
    }

    /// What was in cells of a checklist last.
    pub fn place(&self, link: &str) -> Option<&Place> {
        self.places.iter().find(|place| place.link == link)
    }

    /// Keeps only those of `places` that a formula names.
    pub fn set_places(&mut self, places: &[Place]) {
        let used = self.direct();
        let used = places
            .iter()
            .filter(|place| used.contains(place.link.as_str()));
        self.places = used.cloned().collect();
    }

    /// Keeps only those of `tags` that a formula goes by.
    pub fn set_tags(&mut self, tags: &[Tag]) {
        let used: BTreeSet<u64> = self.cells.iter().flat_map(Cell::tags).collect();
        let used = tags.iter().filter(|tag| used.contains(&tag.id));
        self.tags = used.cloned().collect();
    }
}

/// Which project a report is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRef {
    /// Its id. A project elsewhere with the same id is the same one.
    pub id: String,
    /// Its name, to say which one is missing.
    pub name: String,
    /// Where it was last.
    pub path: PathBuf,
}

/// One cell of a report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Its id, which no other cell of the report has, without a full stop.
    pub id: String,
    /// What people know it by. Nothing is found by it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// What it shows.
    pub kind: Kind,
    /// How its number is written. Without one, as at the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// It can be neither changed nor deleted in the report.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// It must not stay empty.
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    /// Its looks under conditions. The first whose condition holds is shown.
    #[serde(default, rename = "colors", skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<LookRule>,
    /// The look of its text at each of its places, in the words of the document, while one of
    /// `looks` is there instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plain: Vec<serde_json::Value>,
    /// The one of `looks` that is there now. It tells what someone chose meanwhile from that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worn: Option<Look>,
    /// What it showed last.
    #[serde(default)]
    pub last: Held,
}

impl Cell {
    /// A cell with nothing set but what it shows.
    pub fn new(id: String, label: String, kind: Kind) -> Self {
        Self {
            id,
            label,
            kind,
            shape: None,
            locked: false,
            required: false,
            looks: Vec::new(),
            plain: Vec::new(),
            worn: None,
            last: Held::default(),
        }
    }

    /// Its formula, and those of its conditions.
    fn formulas(&self) -> impl Iterator<Item = &str> {
        let own = match &self.kind {
            Kind::Formula { formula } => Some(formula.as_str()),
            Kind::Link { .. } => None,
        };
        let limits = self.looks.iter().map(|rule| rule.limit.as_str());
        own.into_iter()
            .chain(limits.filter(|limit| is_formula(limit)))
    }

    /// The tags that its formulas go by. One may be there more than once.
    pub fn tags(&self) -> impl Iterator<Item = u64> {
        self.formulas().flat_map(links::tags)
    }

    /// The cells of checklists that its formulas name. Some may be there more than once.
    pub(crate) fn direct(&self) -> impl Iterator<Item = &str> {
        self.formulas().flat_map(links::direct)
    }

    /// Whether something in it comes from the project.
    pub fn is_of_project(&self) -> bool {
        matches!(self.kind, Kind::Link { .. })
            || self.tags().next().is_some()
            || self.direct().next().is_some()
    }
}

/// The name of the cell of the report at a place from 0.
pub(crate) fn own_name(at: usize) -> String {
    format!("R{}", at + 1)
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde calls it")]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// How the text of a cell looks under a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is there or not, whatever the others are"
)]
pub struct Look {
    /// The color of the text: red, green and blue.
    pub color: [u8; 3],
    /// The color behind it. Without one, that is as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<[u8; 3]>,
    /// It is bold. If not, this is as it was, and so are the others.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    /// It is italic.
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    /// It is underlined.
    #[serde(default, skip_serializing_if = "is_false")]
    pub underline: bool,
    /// It is struck through.
    #[serde(default, skip_serializing_if = "is_false")]
    pub strike: bool,
}

impl Look {
    /// Nothing but another color.
    pub const fn of(color: [u8; 3]) -> Self {
        Self {
            color,
            fill: None,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
        }
    }
}

/// A look that the text of a cell has under a condition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookRule {
    /// How its value has to be to the limit.
    pub when: When,
    /// The limit, as [`read_limit`](crate::read_limit) returns it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub limit: String,
    /// What it looks like then.
    #[serde(flatten)]
    pub look: Look,
}

/// How a value is to a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// A number below it.
    Below,
    /// A number above it.
    Above,
    /// The same number or text.
    Equal,
    /// Another number or text.
    Other,
    /// Nothing at all. This has no limit.
    Empty,
}

impl When {
    /// Whether `value` is so to `limit`. What has no sense, such as a text below a number, does not
    /// hold.
    pub fn holds(self, value: &Value, limit: &Value) -> bool {
        if let Value::Truth(is) = value {
            return self.holds(&Value::Text(truth(*is).to_owned()), limit);
        }
        let order = match (value, limit) {
            (Value::Number(value, _), Value::Number(limit, _)) => {
                // What was worked out has traces of rounding, which nobody sees.
                // Near 0 they are less than half of the last of the ten decimals that are shown.
                let trace = (value.abs().max(limit.abs()) * 1e-12).max(4e-11);
                let near = (value - limit).abs() <= trace;
                if near {
                    Some(Ordering::Equal)
                } else {
                    value.partial_cmp(limit)
                }
            }
            (Value::Text(value), Value::Text(limit)) => {
                let same = value.trim().to_lowercase() == limit.trim().to_lowercase();
                return match self {
                    Self::Equal => same,
                    Self::Other => !same,
                    Self::Below | Self::Above | Self::Empty => false,
                };
            }
            (Value::Number(..), Value::Text(_)) | (Value::Text(_), Value::Number(..)) => {
                return self == Self::Other;
            }
            _ => None,
        };
        match self {
            Self::Below => order == Some(Ordering::Less),
            Self::Above => order == Some(Ordering::Greater),
            Self::Equal => order == Some(Ordering::Equal),
            Self::Other => order.is_some_and(|order| order != Ordering::Equal),
            Self::Empty => value.is_blank(),
        }
    }
}

/// What a cell shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// Something in a checklist.
    Link {
        /// The checklist's id.
        list: String,
        /// The step's id.
        step: String,
        /// The cell of its table. Without one, its answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell: Option<CellId>,
    },
    /// The result of a formula, kept as [`read_formula`](crate::read_formula) returns it.
    Formula {
        /// The formula, with the other cells by their ids.
        formula: String,
    },
}

/// A value, and how it is written where it comes from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Held {
    /// What formulas work with.
    pub value: Value,
    /// The words of an answer as they were typed, where those are more than the value says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}

/// What a cell comes to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    /// Nothing.
    #[default]
    Empty,
    /// A text.
    Text(String),
    /// What a formula says is so or not. It is shown as a text, but formulas tell them apart.
    Truth(bool),
    /// A number, and how it is written.
    Number(f64, Shape),
    /// No result, with the sign for it that spreadsheets have.
    Fault(String),
}

impl Value {
    /// Whether there is nothing to see.
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Text(text) => text.trim().is_empty(),
            Self::Truth(_) | Self::Number(..) | Self::Fault(_) => false,
        }
    }
}

/// What the engine calls something that is so or not.
pub(crate) const fn truth(is: bool) -> &'static str {
    if is { "TRUE" } else { "FALSE" }
}

impl From<&Value> for Figure {
    fn from(value: &Value) -> Self {
        match value {
            Value::Empty => Self::Empty,
            Value::Text(text) => Self::Text(text.clone()),
            Value::Truth(is) => Self::Text(truth(*is).to_owned()),
            Value::Number(number, shape) => Self::Number(*number, *shape),
            Value::Fault(sign) => Self::Fault(Fault::of(sign)),
        }
    }
}

impl From<&Figure> for Value {
    fn from(figure: &Figure) -> Self {
        match figure {
            Figure::Empty => Self::Empty,
            Figure::Text(text) => Self::Text(text.clone()),
            Figure::Number(number, shape) => Self::Number(*number, *shape),
            Figure::Fault(fault) => Self::Fault(Fault::sign(*fault).to_owned()),
        }
    }
}

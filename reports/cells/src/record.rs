// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a report keeps about its cells.

use std::cmp::Ordering;
use std::path::PathBuf;

use arke_project::{CellId, Fault, Figure, Shape, is_formula};
use serde::{Deserialize, Serialize};

use crate::work_out::used;

/// All cells of a report, and the project they are linked to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The project, once a cell is linked to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectRef>,
    /// In the order in which formulas number them: the first is A1, the second A2.
    #[serde(default)]
    pub cells: Vec<Cell>,
}

impl Report {
    /// The cell with this id.
    pub fn cell(&self, id: &str) -> Option<&Cell> {
        self.cells.iter().find(|cell| cell.id == id)
    }

    /// The ids of the cells that the formulas of `cell` work with, also those of its colors.
    pub fn used_by<'a>(&'a self, cell: &'a Cell) -> impl Iterator<Item = &'a str> {
        let own = match &cell.kind {
            Kind::Formula { formula } => Some(formula.as_str()),
            Kind::Link { .. } => None,
        };
        let limits = cell.colors.iter().map(|rule| rule.limit.as_str());
        let limits = limits.filter(|limit| is_formula(limit));
        own.into_iter()
            .chain(limits)
            .flat_map(|formula| used(self, formula))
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
    /// Its colors. The first whose condition holds is shown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<ColorRule>,
    /// The color of its text at each of its places, in the words of the document, while one of
    /// `colors` is there instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plain: Vec<String>,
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
            colors: Vec::new(),
            plain: Vec::new(),
            last: Held::default(),
        }
    }
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde calls it")]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// A color that the text of a cell has under a condition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRule {
    /// How its value has to be to the limit.
    pub when: When,
    /// The limit, as [`read_limit`](crate::read_limit) returns it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub limit: String,
    /// Red, green and blue.
    pub color: [u8; 3],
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
            Self::Number(..) | Self::Fault(_) => false,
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

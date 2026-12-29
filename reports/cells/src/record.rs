// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a report keeps about its cells.

use std::path::PathBuf;

use arke_project::{CellId, Fault, Figure, Shape};
use serde::{Deserialize, Serialize};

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
    /// What it showed last.
    #[serde(default)]
    pub last: Held,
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

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tables that are in no project, for the formulas of a report to stand in or to take from.

use std::collections::BTreeMap;

use arke_project::{
    Answer, AnswerType, Checklist, Setup, Step, Table, TableCell, TableColumn, TableRow,
};

use crate::record::{Value, truth};

/// A step with a table. The rows are given with their ids.
pub(crate) fn table(id: &str, columns: &[String], rows: Vec<(String, Vec<TableCell>)>) -> Step {
    let rows = rows.into_iter().map(|(id, cells)| TableRow {
        id,
        cells: columns
            .iter()
            .cloned()
            .zip(cells)
            .collect::<BTreeMap<_, _>>(),
        ..TableRow::default()
    });
    let table = Table {
        rows: rows.collect(),
        columns: columns
            .iter()
            .map(|id| TableColumn {
                id: id.clone(),
                ..TableColumn::default()
            })
            .collect(),
        ..Table::default()
    };
    Step {
        answer_type: AnswerType::Table,
        table: Some(table),
        ..step(id)
    }
}

/// A step with a text for an answer.
pub(crate) fn step(id: &str) -> Step {
    Step {
        id: id.to_owned(),
        code: String::new(),
        text: String::new(),
        answer_type: AnswerType::Text,
        table: None,
        required: false,
        answer: Answer::default(),
        rules: Vec::new(),
        tags: Vec::new(),
    }
}

pub(crate) fn list(id: &str, steps: Vec<Step>) -> Checklist {
    Checklist {
        format: arke_project::FORMAT_VERSION,
        id: id.to_owned(),
        title: String::new(),
        revision: 0,
        groups: vec![arke_project::Group {
            id: "cells".to_owned(),
            title: String::new(),
            steps,
            rules: Vec::new(),
            tags: Vec::new(),
        }],
        sign_off: None,
        tag_source: None,
        library: None,
        taken: Vec::new(),
        code_begin: String::new(),
        frozen: Vec::new(),
        numbers: None,
    }
}

/// A cell that has just this value, for what formulas make of it.
pub(crate) fn literal(value: &Value) -> TableCell {
    let text = match value {
        Value::Empty => String::new(),
        Value::Text(text) => format!("'{text}"),
        Value::Truth(is) => format!("={}", truth(*is)),
        // As a formula it keeps all its digits: a number that is typed has fifteen.
        Value::Number(number, _) => format!("={number}"),
        // What goes on with it has the same fault.
        Value::Fault(sign) if sign.starts_with('#') => format!("={sign}"),
        Value::Fault(_) => "=NA()".to_owned(),
    };
    let shape = match value {
        Value::Number(_, shape) => Some(*shape),
        _ => None,
    };
    TableCell {
        text,
        setup: Setup {
            shape,
            ..Setup::default()
        },
        ..TableCell::default()
    }
}

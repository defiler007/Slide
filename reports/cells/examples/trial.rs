// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Makes a small project to try a report on: `trial <folder>`, then `trial <folder> <B1>` to write
//! another number into its table, as Slide would.

#![allow(clippy::unwrap_used, reason = "it is only run by hand")]

use std::path::Path;

use arke_project::{
    Actor, AnswerType, AnswerValue, StepPatch, TableEdit, add_step, add_table_step,
    create_checklist, create_project, docs_dir, edit_table, load_checklist, save_answers,
    update_step,
};
use reports_cells::NumberStyle;

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args.next().unwrap();
    let me = Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    };
    let root = Path::new(&folder).join("Client");
    if !root.exists() {
        std::fs::create_dir_all(&folder).unwrap();
        create_project(Path::new(&folder), "Client", &me).unwrap();
        create_checklist(&root, &docs_dir(&root), "Materiality", &me).unwrap();
    }
    let path = std::fs::read_dir(docs_dir(&root))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().contains("Materiality"))
        .unwrap();
    let list = load_checklist(&path).unwrap();
    let held = list.groups.iter().flat_map(|group| &group.steps);
    let table = held.clone().find_map(|step| {
        let grid = step.grid(step.answer.value.as_ref())?;
        Some((step.id.clone(), grid))
    });
    if let Some((id, grid)) = table {
        let write = TableEdit::Write(vec![(
            grid.rows[0].cells[1].id.clone(),
            args.next().unwrap(),
        )]);
        edit_table(&path, &id, &[write], &me).unwrap();
        return;
    }
    let group = list.groups[0].id.clone();
    let list = add_step(&path, Some(&group), &me).unwrap();
    let step = list.groups[0].steps.last().unwrap().clone();
    let text = AnswerType::Text;
    update_step(&path, &step.id, "MAT-001", "Name of the client", text, &me).unwrap();
    let step = load_checklist(&path)
        .unwrap()
        .step(&step.id)
        .unwrap()
        .clone();
    let answer = StepPatch {
        step_id: step.id,
        expected_revision: step.answer.revision,
        comment: String::new(),
        complete: false,
        value: Some(AnswerValue::Text("Αιγαίο Α.Ε.".into())),
    };
    save_answers(&path, &[answer], &me).unwrap();
    let list = add_table_step(&path, None, 2, 3, &me).unwrap();
    let step = list.groups.last().unwrap().steps.last().unwrap().clone();
    let grid = step.grid(None).unwrap();
    let texts = [["Total assets", "2400000"], ["Rate", "5%"]];
    let mut cells = Vec::new();
    for (row, texts) in grid.rows.iter().zip(texts) {
        for (cell, text) in row.cells.iter().zip(texts) {
            cells.push((cell.id.clone(), text.to_owned()));
        }
    }
    let write = TableEdit::Write(cells);
    let list = edit_table(&path, &step.id, &[write], &me).map(|_| load_checklist(&path).unwrap());
    let book = arke_project::Book::of_lists([&list.unwrap()]);
    let product = grid.rows[2].cells[1].id.clone();
    let formula = book.read(&step.id, &product, "=B1*B2", &NumberStyle::default());
    let write = TableEdit::Write(vec![
        (grid.rows[2].cells[0].id.clone(), "Materiality".into()),
        (product, formula.unwrap()),
    ]);
    edit_table(&path, &step.id, &[write], &me).unwrap();
}

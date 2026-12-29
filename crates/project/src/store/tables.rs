// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tables in checklists: what authors make of them, and what users may save in them.

use super::{
    Actor, Checklist, ChecklistRight, Path, append_history, known_tags, load_checklist,
    lock_checklist, merge_tags, require_right, retype, stamp_path, write_list,
};
use crate::Error;
use crate::format::{AnswerType, AnswerValue, Step};
use crate::table::{CellId, Table, TableEdit};

/// What of `value`, which someone sent for `step`, users may save: in a table, only the cells that
/// are open to them. Nothing entered is no answer.
pub(super) fn allowed(step: &Step, value: Option<&AnswerValue>) -> Option<AnswerValue> {
    let (Some(table), Some(AnswerValue::Table(new))) = (&step.table, value) else {
        return value.cloned();
    };
    let held = match &step.answer.value {
        Some(AnswerValue::Table(held)) => held.clone(),
        _ => crate::table::TableEntries::default(),
    };
    AnswerValue::Table(new.allowed(table, &held)).unless_blank()
}

/// Gives a step a new table with this many columns and rows, to answer it in. A written answer goes
/// into the comment.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn set_table(
    path: &Path,
    step_id: &str,
    columns: usize,
    rows: usize,
    actor: &Actor,
) -> Result<Checklist, Error> {
    change(path, step_id, actor, |step| {
        retype(step, AnswerType::Table);
        step.table = Some(Table::new(columns, rows));
        Ok(())
    })
}

/// Makes `edits` in the table of a step, all of them or none. Returns what the table was before, too:
/// [`replace_table`] takes them back with that.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist, when a cell in question is not there any more, or
/// when the file cannot be written.
pub fn edit_table(
    path: &Path,
    step_id: &str,
    edits: &[TableEdit],
    actor: &Actor,
) -> Result<(Checklist, Table), Error> {
    let mut was = Table::default();
    let list = change(path, step_id, actor, |step| {
        let table = step.table.as_mut().ok_or(Error::CellGone)?;
        was.clone_from(table);
        edits.iter().try_for_each(|edit| table.edit(edit))
    })?;
    Ok((list, was))
}

/// Puts `next` in place of the table `was`, to take changes of it back.
///
/// # Errors
///
/// As for [`edit_table`]; also when the table is not as `was` any more, for then someone else's
/// changes would go too.
pub fn replace_table(
    path: &Path,
    step_id: &str,
    was: &Table,
    next: &Table,
    actor: &Actor,
) -> Result<Checklist, Error> {
    change(path, step_id, actor, |step| {
        let table = step.table.as_mut().ok_or(Error::CellGone)?;
        // Tags are not taken back: those given meanwhile stay.
        if table.tagged_as(was) != *was {
            return Err(Error::CellGone);
        }
        *table = next.tagged_as(table);
        Ok(())
    })
}

/// Sets the tags on cells of a table, for formulas that go by them. With `touched`, only those of
/// them change. As for the tags of a step, it may be complete.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist, when a cell is not there any more, or when the
/// file cannot be written.
pub fn set_cell_tags(
    path: &Path,
    step_id: &str,
    cells: &[CellId],
    tags: &[u64],
    touched: Option<&[u64]>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::RulesTags)?;
    let known = known_tags(&root);
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let step = list
        .step_mut(step_id)
        .ok_or_else(|| Error::StepGone(step_id.to_owned()))?;
    let table = step.table.as_mut().ok_or(Error::CellGone)?;
    let was = table.clone();
    for cell in cells {
        table.tag(cell, |held| merge_tags(held, tags, touched, &known))?;
    }
    if *table == was {
        return Ok(list);
    }
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "set_cell_tags", step_id, "tagged table cells")?;
    Ok(list)
}

fn change(
    path: &Path,
    step_id: &str,
    actor: &Actor,
    edit: impl FnOnce(&mut Step) -> Result<(), Error>,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::EditSteps)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let step = list
        .step_mut(step_id)
        .ok_or_else(|| Error::StepGone(step_id.to_owned()))?;
    if step.answer.complete {
        return Err(Error::StepComplete);
    }
    let was = step.clone();
    edit(step)?;
    if *step == was {
        return Ok(list);
    }
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "edit_table", step_id, "edited a table")?;
    Ok(list)
}

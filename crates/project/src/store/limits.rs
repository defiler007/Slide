// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How large the tables of a checklist are that Slide opens. It makes none that are larger; one that
//! some other program made would keep it busy for a long time.

use super::{Checklist, Error, Path};
use crate::format::AnswerValue;
use crate::table::{MAX_COLUMNS, MAX_ROWS};

/// What [`Error::Format`] says about a checklist with a table that is too large.
pub const TABLE_TOO_LARGE: &str = "a table in it has more than 26 columns or 500 rows";

/// Whether all tables of `list` are as large as Slide makes them, or smaller. The rows that users
/// added count apart from the author's, who may have added some since.
pub(super) fn tables_fit(list: &Checklist) -> bool {
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    steps.all(|step| {
        let table = step.table.as_ref().is_none_or(|table| {
            table.columns.len() <= MAX_COLUMNS
                && table.rows.len() <= MAX_ROWS
                && table.gone_columns.fits()
                && table.gone_rows.fits()
        });
        let entered = match &step.answer.value {
            Some(AnswerValue::Table(held)) => held.added.len() <= MAX_ROWS && held.gone.fits(),
            _ => true,
        };
        table && entered
    })
}

/// Refuses a checklist with a table that is too large. It is not cut down: a save would then lose
/// what was left out.
pub(super) fn check_tables(path: &Path, list: &Checklist) -> Result<(), Error> {
    if tables_fit(list) {
        return Ok(());
    }
    Err(Error::Format {
        path: path.to_path_buf(),
        message: TABLE_TOO_LARGE.into(),
    })
}

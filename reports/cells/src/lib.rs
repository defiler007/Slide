// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The cells of a report.
//!
//! - A [`Kind::Link`] shows the answer of a step, or a cell of its table. It goes by ids, which
//!   stay when steps get other codes or files other names.
//! - A [`Kind::Formula`] works with other cells of the report, on the formulas of Slide's tables.
//! - Projects are only read: nothing here writes in one, or takes a lock in it.
//! - What cannot be read keeps the value it had, with word of why.

mod live;
mod record;
mod source;
mod work_out;

pub use live::{Live, Update};
pub use record::{Cell, ColorRule, Held, Kind, ProjectRef, Report, Tag, Value, When};
pub use source::{Gone, ListChoice, Read, Snapshot, StepChoice, cell_name, find_project};
pub use work_out::{Shown, read_formula, read_limit, typed_formula, typed_limit, work_out};

pub use arke_project::{
    BadFormula, CellId, DateOrder, Figure, NumberStyle, Shape, account_name, find_project_root,
    is_before_tag, load_project,
};

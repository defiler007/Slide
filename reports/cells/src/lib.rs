// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The cells of a report.
//!
//! - A [`Kind::Link`] shows the answer of a step, or a cell of its table. It goes by ids, which
//!   stay when steps get other codes or files other names.
//! - A [`Kind::Formula`] works with other cells of the report and with cells of checklists, on the
//!   formulas of Slide's tables.
//! - Projects are only read: nothing here writes in one, or takes a lock in it.
//! - What cannot be read keeps the value it had, with word of why.

mod elsewhere;
mod links;
mod live;
mod names;
mod network;
mod places;
mod record;
mod source;
mod tables;
mod work_out;

pub use elsewhere::Elsewhere;
pub use links::link_to;
pub use live::{Live, ReadLast, Update, read_last};
pub use names::{BadEntry, Named, Names, Part};
pub use network::{may_read, share_of};
pub use places::{Standing, places_now};
pub use record::{Cell, Held, Kind, Look, LookRule, Place, ProjectRef, Report, Tag, Value, When};
pub use source::{Gone, ListChoice, Read, Snapshot, StepChoice, cell_name, find_project};
pub use work_out::{Lost, Shown, work_out, work_out_one};

pub use arke_project::{
    BadFormula, CellId, DateOrder, Figure, NumberStyle, Shape, account_name, find_project_root,
    is_before_tag, load_project, outline,
};

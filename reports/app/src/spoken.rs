// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What assistive programs are told without asking. A fault comes while something else has the
//! keys. And to them the value of a cell is text as any other on the page: its border, and what is
//! said with the mouse over it, are only for the eye.

use egui::accesskit::{Live, Role};
use egui::{Context, Id, Ui};

/// How many seconds a text stays: a screen reader comes for it after it was told of it.
const STAYS: f64 = 3.;

/// What was told of last. Each text is a node of its own, or the same one would not be read twice.
#[derive(Default)]
pub(crate) struct Told {
    /// The document and the cell.
    of: Option<(u64, String)>,
    text: String,
    turn: u64,
    until: f64,
}

impl Told {
    /// Once in each frame: tells of the cell `at` the caret as that comes there. `say` is what it
    /// is, once that is known.
    pub(crate) fn tell(
        &mut self,
        ctx: &Context,
        at: Option<(u64, String)>,
        say: impl FnOnce(&str) -> Option<String>,
    ) {
        let now = ctx.input(|input| input.time);
        match at {
            None => self.of = None,
            Some(at) if self.of.as_ref() != Some(&at) => {
                if let Some(text) = say(&at.1) {
                    self.text = text;
                    self.of = Some(at);
                    self.turn = self.turn.wrapping_add(1);
                    self.until = now + STAYS;
                }
            }
            Some(_) => {}
        }
        if now >= self.until {
            return;
        }
        let shown =
            ctx.accesskit_node_builder(Id::unique(("slide-cell-told", self.turn)), |node| {
                // The text of a label is its value.
                node.set_role(Role::Label);
                node.set_live(Live::Polite);
                node.set_value(self.text.clone());
            });
        if shown.is_some() {
            // It goes without anything else happening.
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.until - now));
        }
    }
}

/// Shows what is wrong, and tells of it too: it comes while something else has the keys.
pub(crate) fn fault(ui: &mut Ui, text: &str) {
    let shown = ui.colored_label(ui.visuals().error_fg_color, text);
    let _ = ui
        .ctx()
        .accesskit_node_builder(shown.id, |node| node.set_live(Live::Polite));
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Asks whether a report is to write numbers as its project does, and lists those in the text that
//! only its author can judge.

use craft::ui::contract::ShowContainer as _;
use craft::ui::dialog::{
    Dialog, DialogId, DialogResult, DialogStack, Prompt, StackDialog, dialog_id,
};
use craft::ui::runtime::focus::Initial;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{ScrollArea, Ui, Vec2};
use reports_cells::NumberStyle;
use wordcraft_doc::Pos;

use super::{Keys, body, follow};
use crate::numbers::{Check, Typed};

const SIZE: Vec2 = Vec2::new(620., 307.);

/// The project of a report writes numbers in another way.
pub(crate) struct NumbersDialog {
    pub(crate) wanted: NumberStyle,
    message: String,
}

impl NumbersDialog {
    /// For a report that writes them like `now`.
    pub(crate) fn new(
        project: &str,
        now: &NumberStyle,
        wanted: NumberStyle,
        typed: &Typed,
    ) -> Self {
        let mut message = format!(
            "The project “{project}” writes numbers and dates like {}. This report writes them \
             like {}.\n\nIf you switch it, its cells, its totals and the numbers in its tables \
             stay the same and are only written in the other way.",
            wanted.sample(),
            now.sample(),
        );
        let left = match typed.checks.len() {
            0 => String::new(),
            1 => " One number in the text stays as it is, and is shown to you afterward.".into(),
            count => format!(
                " {count} numbers in the text stay as they are, and are shown to you afterward."
            ),
        };
        message.push_str(&left);
        Self { wanted, message }
    }
}

impl StackDialog for NumbersDialog {
    type Result = NumberStyle;

    fn id(&self) -> DialogId {
        dialog_id("slide.numbers")
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let answers = [
            FooterButton::new("Switch This Report".to_owned(), DialogRole::Accept),
            FooterButton::new("Not Now".to_owned(), DialogRole::Cancel),
        ];
        let shown = Prompt::new("Another Number Format".to_owned(), self.message.clone())
            .answers(answers)
            .show(ui);
        match shown.picked {
            Some(0) => Some(DialogResult::Ok(self.wanted)),
            _ => shown.closed.map(|_| DialogResult::Cancel),
        }
    }
}

/// The numbers in the text that mean something else since the report was switched.
pub(crate) struct ChecksDialog {
    now: NumberStyle,
    checks: Vec<Check>,
}

impl ChecksDialog {
    pub(crate) const fn new(now: NumberStyle, checks: Vec<Check>) -> Self {
        Self { now, checks }
    }
}

impl StackDialog for ChecksDialog {
    /// Where to go.
    type Result = Option<Pos>;

    fn id(&self) -> DialogId {
        dialog_id("slide.checks")
    }

    fn show(&mut self, ui: &mut Ui, stack: &DialogStack) -> Option<DialogResult<Self::Result>> {
        let close = FooterButton::new("Close".to_owned(), DialogRole::Cancel);
        let keys = Keys::new(ui.ctx());
        let mut picked = None;
        let mut shown = Dialog::new("Numbers in the Text".to_owned())
            .buttons(vec![close])
            .initial_focus(Initial::First)
            .show(ui, |ui, _| {
                body(ui, SIZE, |ui| {
                    ui.label(format!(
                        "This report now writes numbers and dates like {}. These in the text were \
                         left as they were typed, as they may be something else, such as the number \
                         of a section. Click one to go there:",
                        self.now.sample()
                    ));
                    ui.weak("The project window on the Slide tab shows this list again.");
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        for check in &self.checks {
                            if ui.selectable_label(false, &check.line).clicked() {
                                picked = Some(check.at.clone());
                            }
                        }
                        follow(ui);
                    });
                });
            });
        keys.close(ui.ctx(), &mut shown.output, stack.is_top(self.id()), false);
        if picked.is_some() {
            return Some(DialogResult::Ok(picked));
        }
        shown.output.result(|| None)
    }
}

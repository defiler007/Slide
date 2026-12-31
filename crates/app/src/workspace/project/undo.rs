// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Undo and Redo in a checklist, for all that is done to it: answers and completed steps, tables,
//! and what its author changes.
//!
//! Each change is kept as what takes it back. That is a change, too, so what Undo did is for Redo in
//! the same way. Only what the change did is taken back; what others did since stays.

use std::collections::{HashMap, VecDeque};

use arke_project::{AnswerValue, ChecklistRight, Error, ListChange, Moved, Table, TableEntries};
use gpui::{App, AppContext as _, Context, KeyDownEvent, Window};

use super::tables::entries_of;
use super::{ListField, ProjectPane, actor, error_text};

/// How many changes of a checklist can be taken back.
const LIMIT: usize = 100;

/// Which of the two it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Undo,
    Redo,
}

impl Way {
    /// The one whose keys these are.
    pub(super) fn of(event: &KeyDownEvent) -> Option<Self> {
        let mods = &event.keystroke.modifiers;
        if !mods.control || mods.alt || mods.platform {
            return None;
        }
        match (
            event.keystroke.key.to_ascii_lowercase().as_str(),
            mods.shift,
        ) {
            ("z", false) => Some(Self::Undo),
            ("z", true) | ("y", false) => Some(Self::Redo),
            _ => None,
        }
    }

    const fn other(self) -> Self {
        match self {
            Self::Undo => Self::Redo,
            Self::Redo => Self::Undo,
        }
    }
}

/// A change that is being taken back: which way, and its number, which what takes it back keeps.
#[derive(Clone, Copy)]
pub(super) struct Back {
    way: Way,
    at: u64,
}

/// A change that was made.
pub(super) enum Done {
    /// It is on its way to the file.
    Saving,
    /// What was entered in the table of a step, before and after.
    Entries {
        step: String,
        both: Box<(TableEntries, TableEntries)>,
    },
    /// The table of a step before and after, with the formulas elsewhere that changed with it.
    Table {
        step: String,
        both: Box<(Table, Table)>,
        moved: Vec<Moved>,
    },
    /// Anything else, and the right that it took.
    List(Box<ListChange>, ChecklistRight),
}

/// From the first change to the last, each with its number: a later change has a higher one.
#[derive(Default)]
struct Stacks {
    undo: Vec<(u64, Done)>,
    redo: Vec<(u64, Done)>,
}

impl Stacks {
    const fn of(&mut self, way: Way) -> &mut Vec<(u64, Done)> {
        match way {
            Way::Undo => &mut self.undo,
            Way::Redo => &mut self.redo,
        }
    }

    fn put(&mut self, way: Way, at: u64, done: Done) {
        let stack = self.of(way);
        if stack.len() >= LIMIT {
            stack.remove(0);
        }
        stack.push((at, done));
    }
}

/// A change that is being saved.
pub(super) struct Saving {
    list: String,
    id: u64,
}

/// What can be taken back in the checklists of a page, by their ids.
#[derive(Default)]
pub(super) struct Undos {
    lists: HashMap<String, Stacks>,
    /// The number of the last change.
    last_id: u64,
    /// The checklist in which something is being taken back now.
    busy: Option<String>,
    /// Those that were asked for before the last change was in the file. Each begins once told.
    waiting: VecDeque<flume::Sender<()>>,
    /// The number of the last thing done elsewhere that can be taken back, such as a deleted file.
    elsewhere: u64,
}

impl Undos {
    const fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// Something was done in a checklist. With `after`, that took something else back.
    pub(super) fn note(&mut self, list: &str, after: Option<Back>, done: Done) {
        let at = after.map_or_else(|| self.next_id(), |back| back.at);
        let stacks = self.lists.entry(list.to_owned()).or_default();
        if after.is_none() {
            stacks.redo.clear();
        }
        stacks.put(after.map_or(Way::Undo, |back| back.way.other()), at, done);
    }

    /// Something is about to be saved in a checklist: [`Self::saved`] says what came of it.
    pub(super) fn begin(&mut self, list: &str) -> Saving {
        let id = self.next_id();
        let stacks = self.lists.entry(list.to_owned()).or_default();
        stacks.put(Way::Undo, id, Done::Saving);
        Saving {
            list: list.to_owned(),
            id,
        }
    }

    pub(super) fn saved(
        &mut self,
        saving: &Saving,
        change: Option<ListChange>,
        right: ChecklistRight,
    ) {
        let Some(stacks) = self.lists.get_mut(&saving.list) else {
            return;
        };
        let is_it = |(id, done): &(u64, Done)| matches!(done, Done::Saving) && *id == saving.id;
        let Some(at) = stacks.undo.iter().position(is_it) else {
            return;
        };
        if let Some(change) = change {
            stacks.undo[at].1 = Done::List(Box::new(change), right);
            stacks.redo.clear();
        } else {
            stacks.undo.remove(at);
        }
    }

    /// Something else was done that can be taken back, such as deleting a file.
    pub(super) const fn changed_elsewhere(&mut self) {
        self.elsewhere = self.next_id();
    }

    /// Another checklist is shown.
    pub(super) fn leave(&mut self) {
        self.waiting.clear();
    }

    fn is_saving(&self, list: &str) -> bool {
        let saves = |(_, done): &(u64, Done)| matches!(done, Done::Saving);
        let stacks = self.lists.get(list);
        stacks.is_some_and(|stacks| stacks.undo.iter().any(saves))
            || self.busy.as_deref() == Some(list)
    }
}

impl ProjectPane {
    /// Whether a change can be taken back now. What an author did waits until the checklist is in
    /// author mode again, and what a user entered until it is not.
    fn applies(&self, done: &Done, cx: &App) -> bool {
        match done {
            Done::Saving => false,
            Done::Entries { step, .. } => self.may_fill(step, cx),
            Done::Table { step, .. } => self.may_define(step, cx),
            Done::List(change, right) => {
                let Some((answered, marked)) = change.answers() else {
                    return self.may_author(*right, cx);
                };
                let shown = !self.authoring(cx) || self.is_library();
                (!answered || shown && self.may_in_list(ChecklistRight::Answer, cx))
                    && (!marked || self.may_in_list(ChecklistRight::Complete, cx))
            }
        }
    }

    /// The place of the change that is next.
    fn next_change(&self, way: Way, cx: &App) -> Option<usize> {
        let stacks = self.undos.lists.get(&self.checklist.as_ref()?.id)?;
        let stack = match way {
            Way::Undo => &stacks.undo,
            Way::Redo => &stacks.redo,
        };
        stack.iter().rposition(|(_, done)| self.applies(done, cx))
    }

    /// Whether what Undo would take back in the open checklist was done after the last thing
    /// elsewhere that can be taken back.
    pub(super) fn undo_is_in_list(&self, cx: &App) -> bool {
        let list = self.checklist.as_ref();
        let Some(stacks) = list.and_then(|list| self.undos.lists.get(&list.id)) else {
            return self.has_typed_answer();
        };
        let mut done = stacks.undo.iter().rev();
        let next = done.find(|(_, done)| matches!(done, Done::Saving) || self.applies(done, cx));
        next.is_some_and(|(at, _)| *at > self.undos.elsewhere) || self.has_typed_answer()
    }

    /// Whether something of the open checklist is still on its way to the file.
    fn list_is_saving(&self) -> bool {
        let list = self.checklist.as_ref();
        self.tables.is_writing() || list.is_some_and(|list| self.undos.is_saving(&list.id))
    }

    /// Whether there is something to undo or redo in the open checklist.
    pub(super) fn can_step_back(&self, way: Way, cx: &App) -> bool {
        if self.checklist.is_none() || self.steps_covered(cx) {
            return false;
        }
        self.next_change(way, cx).is_some()
            || way == Way::Undo && (self.list_is_saving() || self.has_typed_answer())
    }

    /// Whether an answer in a step that is open differs from the one in the file.
    fn has_typed_answer(&self) -> bool {
        let Some(list) = &self.checklist else {
            return false;
        };
        self.selected_steps.iter().any(|id| {
            let both = list.step(id).zip(self.drafts.get(id));
            both.is_some_and(|(step, draft)| draft.differs(&step.answer))
        })
    }

    /// Saves what is typed in a field of the checklist: that is the last change then.
    fn save_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pull_comments(cx);
        let changed = |(id, draft): (&String, &super::StepDraft)| {
            let step = self.checklist.as_ref()?.step(id)?;
            draft.differs(&step.answer).then(|| id.clone())
        };
        let changed: Vec<String> = self.drafts.iter().filter_map(changed).collect();
        self.save_steps(&changed, cx);
        match self.focused_field(window, cx) {
            Some(ListField::Title) => self.save_title(cx),
            Some(ListField::Code(id) | ListField::Text(id)) => self.save_step_def(&id, window, cx),
            _ => {}
        }
        if self.renaming_group.is_some() {
            self.save_group_rename(window, cx);
        }
    }

    /// Undo or Redo was pressed.
    pub(super) fn press_step_back(
        &mut self,
        way: Way,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What is being typed counts as the last change.
        if !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return;
        }
        self.save_typed(window, cx);
        self.step_back(way, window, cx);
    }

    /// Takes the last change of the open checklist back, or the last time that was done.
    fn step_back(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_is_saving() {
            // The change it is for is not known yet.
            let (tell, told) = flume::bounded(1);
            self.undos.waiting.push_back(tell);
            cx.spawn_in(window, async move |this, cx| {
                if told.recv_async().await.is_ok() {
                    let _ = this.update_in(cx, |pane, window, cx| pane.step_back(way, window, cx));
                }
            })
            .detach();
            return;
        }
        let next = self.next_change(way, cx);
        let list = self.checklist.as_ref().map(|list| list.id.clone());
        let stacks = list
            .as_ref()
            .and_then(|list| self.undos.lists.get_mut(list));
        let (Some(at), Some(list), Some(stacks)) = (next, list, stacks) else {
            self.tell_waiting();
            return;
        };
        let (at, done) = stacks.of(way).remove(at);
        let back = Back { way, at };
        match done {
            Done::Saving => {}
            Done::Entries { step, both } => {
                let (was, next) = *both;
                if let Some(draft) = self.drafts.get_mut(&step) {
                    let now = entries_of(draft.value.as_ref()).cloned();
                    // Only this change goes, not what came since, also in the same cells.
                    let (back, _) = TableEntries::merged(&next, &now.unwrap_or_default(), &was);
                    draft.value = AnswerValue::Table(back).unless_blank();
                }
                let done = Done::Entries {
                    step: step.clone(),
                    both: Box::new((next, was)),
                };
                self.undos.note(&list, Some(back), done);
                self.save_step(&step, cx);
                self.tell_waiting();
            }
            Done::Table { step, both, moved } => self.put_table_back(step, *both, moved, back, cx),
            Done::List(change, right) => self.take_list_back(list, change, right, back, window, cx),
        }
        cx.notify();
    }

    fn take_list_back(
        &mut self,
        list: String,
        change: Box<ListChange>,
        right: ChecklistRight,
        back: Back,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        self.undos.busy = Some(list.clone());
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (done, change, path) = cx
                .background_spawn(async move {
                    let done = arke_project::take_back(&path, &change, right, &who);
                    (done, change, path)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.undos.busy = None;
                match done {
                    Ok(now) => {
                        let done = Done::List(Box::new(change.reversed()), right);
                        pane.undos.note(&list, Some(back), done);
                        pane.error = None;
                        pane.show_edited(path, now, window, cx);
                        pane.refresh_lists(cx);
                    }
                    Err(error) => {
                        pane.not_taken_back(&list, Done::List(change, right), back, &error);
                    }
                }
                pane.tell_waiting();
                cx.notify();
            });
        })
        .detach();
    }

    /// Says why a change could not be taken back. It can be tried again, unless what it was about
    /// is another by now: then the ones before it are next.
    pub(super) fn not_taken_back(&mut self, list: &str, done: Done, back: Back, error: &Error) {
        let is_lost = matches!(
            error,
            Error::ChangedSince | Error::StepGone(_) | Error::CellGone
        );
        if !is_lost {
            let stacks = self.undos.lists.entry(list.to_owned()).or_default();
            stacks.put(back.way, back.at, done);
        }
        self.error = Some(error_text(error));
    }

    /// Something was saved: the next one that waited for that begins.
    pub(super) fn tell_waiting(&mut self) {
        if !self.list_is_saving()
            && let Some(next) = self.undos.waiting.pop_front()
        {
            let _ = next.send(());
        }
    }

    /// An edit of a checklist is about to be saved.
    pub(super) fn begin_change(&mut self) -> Option<Saving> {
        let list = self.checklist.as_ref()?;
        Some(self.undos.begin(&list.id))
    }

    /// An edit of a checklist was saved, or refused. `change` is what it did.
    pub(super) fn end_change(
        &mut self,
        saving: Option<&Saving>,
        change: Option<ListChange>,
        right: ChecklistRight,
    ) {
        if let Some(saving) = saving {
            self.undos.saved(saving, change, right);
        }
        self.tell_waiting();
    }
}

/// What Undo is told about answers that were saved: what is entered in tables was noted as it was
/// entered.
pub(super) fn entered(change: Option<ListChange>) -> Option<ListChange> {
    let change = change.map(ListChange::without_entries);
    change.filter(|change| !change.is_empty())
}

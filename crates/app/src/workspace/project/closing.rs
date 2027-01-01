// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What a checklist still holds as its tab or window closes. It is saved at once. What cannot be
//! saved for now is tried again while Slide goes on, and what is lost is told in the list of
//! operations, as the page that could say it is gone.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use arke_project::{Actor, Error, late_history, write_late_history};
use gpui::{App, AppContext as _, Global, Subscription};

use super::tables::{RETRY, may_pass};
use super::{LEFT_TRIES, ProjectPane, Unsaved, actor, error_text, item_name};
use crate::op_center::OpCenter;
use crate::shell::OpOutcome;

/// How the list of operations calls it.
const VERB: &str = "op.save_changes";

/// How long Slide goes on trying as it quits. Windows gives a program five seconds as it shuts down.
const QUITTING: Duration = Duration::from_secs(3);

/// What could not be saved as a checklist was closed.
pub(super) struct Left {
    /// The name of the checklist.
    name: String,
    waiting: Unsaved,
    /// Why some of it is lost, or will be if it cannot be saved soon either.
    why: Why,
}

/// Why some of what was typed is not saved.
#[derive(Default)]
pub(super) struct Why {
    lost: Option<String>,
    waits: Option<String>,
}

impl Why {
    /// Whether some of it can still be saved later.
    pub(super) const fn waits(&self) -> bool {
        self.waits.is_some()
    }

    /// What to say, if anything is lost by now.
    pub(super) fn told(self) -> Option<String> {
        self.lost.or(self.waits)
    }

    /// Notes what came of an edit. Returns whether it can be saved later.
    fn note(&mut self, error: &Error) -> bool {
        log::warn!("saving a checklist after it was closed: {error}");
        let waits = may_pass(error);
        let text = if matches!(error, Error::Conflict { .. }) {
            t!("project.closed_conflict").to_string()
        } else {
            error_text(error)
        };
        let told = if waits {
            &mut self.waits
        } else {
            &mut self.lost
        };
        told.get_or_insert(text);
        waits
    }
}

impl ProjectPane {
    /// The tab or the window is going away with the pane: what is unsaved is written now. Returns
    /// what could not be.
    pub(super) fn save_before_closing(&mut self, cx: &App) -> Option<Left> {
        let path = self.checklist_path.clone()?;
        let unsaved = self.unsaved(cx);
        // The cell is still open only if what was typed in it cannot be read.
        let unread = self.tables.cell_is_open();
        let unread = unread.then(|| self.error.take()).flatten();
        self.checklist = None;
        if unsaved.is_none() && unread.is_none() {
            return None;
        }
        let mut waiting = unsaved.unwrap_or_else(|| Unsaved::none(path, actor(cx)));
        let mut why = Why {
            lost: unread,
            waits: None,
        };
        waiting.save_what_waits(&mut why);
        (why.lost.is_some() || why.waits.is_some()).then(|| Left {
            name: item_name(&waiting.path),
            waiting,
            why,
        })
    }
}

impl Unsaved {
    const fn none(path: PathBuf, who: Actor) -> Self {
        Self {
            path,
            who,
            answers: Vec::new(),
            running: None,
            tables: Vec::new(),
            wording: Vec::new(),
            title: None,
            group: None,
        }
    }

    /// Saves every edit on its own and keeps only those that can be saved later.
    pub(super) fn save_what_waits(&mut self, why: &mut Why) {
        why.waits = None;
        self.save_waiting_tables(why);
        self.save_waiting_others(why);
    }

    pub(super) fn save_waiting_tables(&mut self, why: &mut Why) {
        if let Err(error) = self.save_tables() {
            why.note(&error);
        }
    }

    pub(super) fn save_waiting_others(&mut self, why: &mut Why) {
        let one = || Self::none(self.path.clone(), self.who.clone());
        let answers = std::mem::take(&mut self.answers).into_iter();
        let wording = std::mem::take(&mut self.wording).into_iter();
        let edits = answers
            .map(|answer| Self {
                answers: vec![answer],
                ..one()
            })
            .chain(wording.map(|wording| Self {
                wording: vec![wording],
                ..one()
            }))
            .chain(self.title.take().map(|title| Self {
                title: Some(title),
                ..one()
            }))
            .chain(self.group.take().map(|group| Self {
                group: Some(group),
                ..one()
            }));
        let waiting: Vec<Self> = edits
            .filter(|edit| edit.save_others().is_err_and(|error| why.note(&error)))
            .collect();
        for edit in waiting {
            self.answers.extend(edit.answers);
            self.wording.extend(edit.wording);
            self.title = self.title.take().or(edit.title);
            self.group = self.group.take().or(edit.group);
        }
    }
}

impl Left {
    /// Tries again at once, as Slide itself is about to end and can do nothing later.
    pub(super) fn save_now(mut self, cx: &mut App) {
        let until = quit_until(cx);
        while self.why.waits() && Instant::now() < until {
            std::thread::sleep(QUITTING / 20);
            self.waiting.save_what_waits(&mut self.why);
        }
        if let Some(why) = self.why.told() {
            log::error!("{}: not saved as Slide was quit: {why}", self.name);
        }
    }

    /// Tries again for a while, and tells what is lost.
    pub(super) fn save_later(self, cx: &mut App) {
        let Self {
            name,
            mut waiting,
            mut why,
        } = self;
        let (job, progress) = OpCenter::begin(cx, VERB, Some((name, 1)));
        cx.spawn(async move |cx| {
            for _ in 0..LEFT_TRIES {
                if !why.waits() {
                    break;
                }
                cx.background_executor().timer(RETRY).await;
                if progress.cancel.load(Ordering::Relaxed) {
                    let given_up: Result<_, String> = Ok(OpOutcome::Cancelled);
                    cx.update(|cx| OpCenter::finish(cx, job, VERB, &given_up));
                    return;
                }
                (waiting, why) = cx
                    .background_executor()
                    .spawn(async move {
                        waiting.save_what_waits(&mut why);
                        (waiting, why)
                    })
                    .await;
            }
            let result = why.told().map_or(Ok(OpOutcome::Done), Err);
            cx.update(|cx| {
                OpCenter::finish(cx, job, VERB, &result);
                keep_history(cx);
            });
        })
        .detach();
    }
}

/// What goes on for as long as entries of the history wait, whichever pages are closed meanwhile.
#[derive(Default)]
struct Waiting {
    trying: bool,
    at_quit: Option<Subscription>,
    /// Until when all that is unsaved is tried as Slide quits.
    until: Option<Instant>,
}

impl Global for Waiting {}

/// Until when Slide goes on trying as it quits: for all tabs and windows together.
fn quit_until(cx: &mut App) -> Instant {
    let until = &mut cx.default_global::<Waiting>().until;
    *until.get_or_insert_with(|| Instant::now() + QUITTING)
}

/// Writes the entries of the history that wait, in all projects. Returns how many still do.
fn write_history() -> usize {
    let projects = late_history().into_iter();
    projects.map(|(root, _)| write_late_history(&root)).sum()
}

/// Goes on trying to write the entries of the history that wait, if there are any.
pub(super) fn keep_history(cx: &mut App) {
    let waiting = late_history();
    if waiting.is_empty() || cx.default_global::<Waiting>().trying {
        return;
    }
    for (root, events) in waiting {
        log::warn!(
            "{}: {} not in the history yet",
            root.display(),
            events.len()
        );
    }
    let at_quit = cx.on_app_quit(|cx| {
        write_history_now(cx);
        async {}
    });
    let kept = cx.default_global::<Waiting>();
    kept.trying = true;
    kept.at_quit = Some(at_quit);
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(RETRY).await;
            if cx.background_spawn(async { write_history() }).await == 0 {
                break;
            }
        }
        cx.update(|cx| cx.default_global::<Waiting>().trying = false);
    })
    .detach();
}

/// Writes the entries of the history that wait, as Slide itself is about to end.
pub(super) fn write_history_now(cx: &mut App) {
    if late_history().is_empty() {
        return;
    }
    let until = quit_until(cx);
    while write_history() > 0 && Instant::now() < until {
        std::thread::sleep(QUITTING / 20);
    }
    for (root, events) in late_history() {
        for event in events {
            let (root, action) = (root.display(), &event.action);
            log::error!(
                "{root}: not in the history as Slide was quit: {action} {}",
                event.target
            );
        }
    }
}

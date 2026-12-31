// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Undo and Redo of what is done to a checklist, by the buttons and the keys.

use arke_project::{AnswerType, AnswerValue, Group, StepPatch};

use super::project_library::{open_row, right_click};
use super::project_password::type_in;
use super::project_rules::{open_rules, tick_target};
use super::project_tables::Sheet;
use super::projects::{
    colleague, drawn, let_refresh, open_planning, open_ready_project, planning_list, press_drawn,
    project_actor, ready_project, step_ids, type_comment, wait_for, wait_for_row,
};
use super::*;

/// What a person sees of a checklist: all but how often it was written, and when.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    title: String,
    groups: Vec<Group>,
}

fn seen(list: &Path) -> Seen {
    let list = arke_project::load_checklist(list).unwrap();
    let mut groups = list.groups;
    for step in groups.iter_mut().flat_map(|group| &mut group.steps) {
        step.answer.revision = 0;
        step.answer.completed_at = None;
    }
    Seen {
        title: list.title,
        groups,
    }
}

/// The planning checklist of a new project, whose first step is a yes or no question.
struct Desk {
    dir: tempfile::TempDir,
    project: arke_project::OpenProject,
    list: PathBuf,
    ids: Vec<String>,
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Undo All");
        let list = planning_list(&project);
        let ids = step_ids(&list);
        let me = project_actor();
        for (at, kind) in [AnswerType::YesNo, AnswerType::Text]
            .into_iter()
            .enumerate()
        {
            let code = format!("PLN-{at}");
            arke_project::update_step(&list, &ids[at], &code, "Seen?", kind, &me).unwrap();
        }
        Self {
            dir,
            project,
            list,
            ids,
        }
    }

    fn open<'a>(&self, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
        let (_ws, _view, _shell, cx) = open_ready_project(cx, self.dir.path(), &self.project);
        cx.update(|window, _| window.activate_window());
        open_planning(cx, &self.ids[0]);
        cx
    }

    fn seen(&self) -> Seen {
        seen(&self.list)
    }

    /// Does one thing and waits until it is in the file.
    fn after(
        &self,
        cx: &mut VisualTestContext,
        what: &str,
        act: impl FnOnce(&mut VisualTestContext),
    ) -> Seen {
        let was = self.seen();
        act(cx);
        wait_for(cx, what, || self.seen() != was);
        cx.run_until_parked();
        self.seen()
    }

    fn wait(&self, cx: &mut VisualTestContext, what: &str, seen: &Seen) {
        wait_for(cx, what, || self.seen() == *seen);
        cx.run_until_parked();
    }
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Undoes all that led from the first of `stages` to the last, does it again, and undoes it again.
fn there_and_back(desk: &Desk, cx: &mut VisualTestContext, stages: &[(&str, Seen)]) {
    let undo = |cx: &mut VisualTestContext| {
        for at in (1..stages.len()).rev() {
            press_drawn(cx, "bar-undo".into());
            desk.wait(cx, &format!("undo of: {}", stages[at].0), &stages[at - 1].1);
        }
    };
    undo(cx);
    for (what, seen) in &stages[1..] {
        press_drawn(cx, "bar-redo".into());
        desk.wait(cx, &format!("redo of: {what}"), seen);
    }
    undo(cx);
    assert!(cx.debug_bounds("project-error").is_none());
}

#[gpui::test]
fn what_a_user_does_is_undone_and_redone(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let ids = desk.ids.clone();
    let cx = desk.open(cx);
    let mut stages = vec![("", desk.seen())];
    let mut act = |cx: &mut VisualTestContext, what, act: &dyn Fn(&mut VisualTestContext)| {
        stages.push((what, desk.after(cx, what, act)));
    };
    act(cx, "yes", &|cx| press_drawn(cx, format!("{}-yes", ids[0])));
    act(cx, "no", &|cx| press_drawn(cx, format!("{}-no", ids[0])));
    act(cx, "a comment", &|cx| {
        type_comment(cx, &ids[0], "Ask first");
        // Its line is left, so it is saved.
        press_drawn(cx, format!("select-{}", ids[1]));
    });
    act(cx, "complete", &|cx| {
        press_drawn(cx, format!("done-{}", ids[0]));
    });
    act(cx, "open again", &|cx| {
        press_drawn(cx, format!("done-{}", ids[0]));
    });
    there_and_back(&desk, cx, &stages);
}

#[gpui::test]
fn what_an_author_does_is_undone_and_redone(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let ids = desk.ids.clone();
    let group = desk.seen().groups[0].id.clone();
    let root = &desk.project.root;
    let tags = arke_project::save_project_tag(root, &project_actor(), None, "Cash", "", 1);
    let tag = tags.unwrap().tags[0].id;
    let cx = desk.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let mut stages = vec![("", desk.seen())];
    let mut act = |cx: &mut VisualTestContext, what, act: &dyn Fn(&mut VisualTestContext)| {
        stages.push((what, desk.after(cx, what, act)));
    };
    let step = |part: &str| format!("project-step-{part}{}", ids[0]);
    act(cx, "the title", &|cx| {
        type_in(cx, "list-title", "Plans");
        keys(cx, "enter");
    });
    act(cx, "a code", &|cx| {
        type_in(cx, &step("code-wrap-"), "Q-7");
        keys(cx, "enter");
    });
    act(cx, "a text", &|cx| {
        type_in(cx, &step("text-wrap-"), "Read?");
        press_drawn(cx, format!("select-{}", ids[1]));
    });
    act(cx, "a type", &|cx| {
        press_drawn(cx, format!("step-type-{}", ids[0]));
        press_drawn(cx, "step-type-yesnona".into());
    });
    act(cx, "the order of steps", &|cx| {
        right_click(cx, drawn(step("")));
        press_drawn(cx, "step-menu-down".into());
    });
    act(cx, "the tags of a step", &|cx| {
        right_click(cx, drawn(step("")));
        press_drawn(cx, "step-menu-tags".into());
        press_drawn(cx, format!("tag-pick-{tag}"));
        press_drawn(cx, "tag-save".into());
    });
    act(cx, "a rule", &|cx| {
        open_rules(cx, &ids[0]);
        press_drawn(cx, "rule-when-no".into());
        tick_target(cx, &desk.list, &ids[1]);
        press_drawn(cx, "rule-save".into());
    });
    act(cx, "a new group", &|cx| {
        press_drawn(cx, "bar-add".into());
        press_drawn(cx, "bar-add-group".into());
    });
    act(cx, "the order of groups", &|cx| {
        right_click(cx, drawn(format!("project-group-{group}")));
        press_drawn(cx, "group-menu-down".into());
    });
    act(cx, "the name of a group", &|cx| {
        right_click(cx, drawn(format!("project-group-{group}")));
        press_drawn(cx, "group-menu-rename".into());
        cx.simulate_input("Named");
        keys(cx, "enter");
    });
    act(cx, "new codes", &|cx| {
        press_drawn(cx, "bar-codes".into());
        press_drawn(cx, "codes-all".into());
        press_drawn(cx, "codes-give".into());
    });
    act(cx, "a new step", &|cx| {
        press_drawn(cx, "bar-add".into());
        press_drawn(cx, "bar-add-step".into());
    });
    act(cx, "a deleted step", &|cx| {
        right_click(cx, drawn(step("")));
        press_drawn(cx, "step-menu-delete".into());
    });
    act(cx, "a deleted group", &|cx| {
        right_click(cx, drawn(format!("project-group-{group}")));
        press_drawn(cx, "group-menu-delete".into());
    });
    there_and_back(&desk, cx, &stages);
}

/// The keys do the same as the buttons, and doing something else ends what can be redone.
#[gpui::test]
fn the_keys_undo_and_redo_until_something_else_is_done(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let first = desk.ids[0].clone();
    let cx = desk.open(cx);
    let none = desk.seen();
    let yes = desk.after(cx, "yes", |cx| press_drawn(cx, format!("{first}-yes")));
    let no = desk.after(cx, "no", |cx| press_drawn(cx, format!("{first}-no")));
    keys(cx, "ctrl-z");
    desk.wait(cx, "yes is back", &yes);
    keys(cx, "ctrl-y");
    desk.wait(cx, "no is back", &no);
    // Pressed at once, each has its turn.
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    desk.wait(cx, "both are undone", &none);
    keys(cx, "ctrl-shift-z");
    desk.wait(cx, "yes is there again", &yes);
    let done = desk.after(cx, "complete", |cx| {
        press_drawn(cx, format!("done-{first}"));
    });
    keys(cx, "ctrl-y");
    let_refresh(cx);
    assert_eq!(desk.seen(), done, "there is nothing to redo any more");
}

/// Tables are in the same row as all else: the last thing done goes first.
#[gpui::test]
fn cells_and_answers_are_undone_in_the_order_they_were_done(cx: &mut TestAppContext) {
    let sheet = Sheet::new();
    let ids = step_ids(&sheet.list);
    let second = ids[1].clone();
    let (_ws, _view, _shell, cx) = sheet.open(cx);
    let mut stages = vec![seen(&sheet.list)];
    let mut done = |cx: &mut VisualTestContext, what: &str| {
        let was = stages.last().unwrap().clone();
        wait_for(cx, what, || seen(&sheet.list) != was);
        cx.run_until_parked();
        stages.push(seen(&sheet.list));
    };
    press_drawn(cx, sheet.at("B2").into());
    cx.simulate_input("5");
    keys(cx, "enter");
    done(cx, "a number");
    type_comment(cx, &second, "Later");
    press_drawn(cx, format!("select-{}", sheet.step));
    done(cx, "a comment");
    press_drawn(cx, sheet.at("B3").into());
    cx.simulate_input("6");
    keys(cx, "enter");
    done(cx, "another number");
    for at in (0..3).rev() {
        press_drawn(cx, "bar-undo".into());
        wait_for(cx, &format!("undo {at}"), || {
            seen(&sheet.list) == stages[at]
        });
        cx.run_until_parked();
    }
    for (at, stage) in stages.iter().enumerate().skip(1) {
        press_drawn(cx, "bar-redo".into());
        wait_for(cx, &format!("redo {at}"), || seen(&sheet.list) == *stage);
        cx.run_until_parked();
    }
}

/// What an author did stays while the steps are only filled in, and the other way round: nothing is
/// undone that is not seen.
#[gpui::test]
fn each_mode_undoes_what_belongs_to_it(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let first = desk.ids[0].clone();
    let cx = desk.open(cx);
    let none = desk.seen();
    let yes = desk.after(cx, "yes", |cx| press_drawn(cx, format!("{first}-yes")));
    press_drawn(cx, "bar-author-mode".into());
    desk.after(cx, "a new type", |cx| {
        press_drawn(cx, format!("step-type-{}", desk.ids[1]));
        press_drawn(cx, "step-type-completion".into());
    });
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, "bar-undo".into());
    wait_for(cx, "the answer is undone", || {
        desk.seen().groups[0].steps[0].answer.value.is_none()
    });
    cx.run_until_parked();
    let kind = |seen: &Seen| seen.groups[0].steps[1].answer_type;
    assert_eq!(kind(&desk.seen()), AnswerType::Completion);
    // Nothing else belongs to this mode.
    press_drawn(cx, "bar-undo".into());
    let_refresh(cx);
    assert_eq!(kind(&desk.seen()), AnswerType::Completion);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, "bar-undo".into());
    desk.wait(cx, "the type is back", &none);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, "bar-redo".into());
    desk.wait(cx, "the answer is back", &yes);
}

/// What someone else wrote since is not taken away, and what is beside it can still be undone.
#[gpui::test]
fn undo_leaves_what_a_colleague_changed_since(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let eleni = colleague(&desk.project);
    let ids = desk.ids.clone();
    let cx = desk.open(cx);
    desk.after(cx, "yes", |cx| press_drawn(cx, format!("{}-yes", ids[0])));
    desk.after(cx, "a comment", |cx| {
        type_comment(cx, &ids[1], "Mine");
        press_drawn(cx, format!("select-{}", ids[0]));
    });
    let theirs = |at: usize, value: Option<AnswerValue>, comment: &str| {
        let now = desk.seen();
        let list = arke_project::load_checklist(&desk.list).unwrap();
        let patch = StepPatch {
            step_id: ids[at].clone(),
            expected_revision: list.step(&ids[at]).unwrap().answer.revision,
            value: value.or_else(|| now.groups[0].steps[at].answer.value.clone()),
            comment: comment.into(),
            complete: false,
        };
        arke_project::save_answers(&desk.list, &[patch], &eleni).unwrap();
    };
    theirs(1, None, "Hers");
    theirs(0, None, "Beside it");
    let_refresh(cx);
    press_drawn(cx, "bar-undo".into());
    wait_for_row(cx, "project-error");
    let answer = |at: usize| desk.seen().groups[0].steps[at].answer.clone();
    assert_eq!(answer(1).comment, "Hers");
    // That one is given up; the one before it is next.
    press_drawn(cx, "bar-undo".into());
    wait_for(cx, "the answer is undone", || answer(0).value.is_none());
    assert_eq!(answer(0).comment, "Beside it");
}

/// Ctrl+Z takes back what was done last, first in the checklist and then a deleted file.
#[gpui::test]
fn a_deleted_file_and_changes_of_a_checklist_are_undone_in_turn(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let file = desk.list.with_file_name("notes.txt");
    std::fs::write(&file, b"notes").unwrap();
    let ids = desk.ids.clone();
    let (_ws, _view, shell, cx) = open_ready_project(cx, desk.dir.path(), &desk.project);
    cx.update(|window, _| window.activate_window());
    *shell.on_op.lock() = Some(Box::new(|op| {
        if let FileOp::Delete { paths, .. } = op {
            for path in paths {
                std::fs::remove_file(path).unwrap();
            }
        }
    }));
    open_planning(cx, &ids[0]);
    let none = desk.seen();
    let yes = desk.after(cx, "yes", |cx| press_drawn(cx, format!("{}-yes", ids[0])));
    right_click(cx, "project-row-notes.txt");
    press_drawn(cx, "project-menu-delete".into());
    if cx.debug_bounds("project-delete-yes").is_some() {
        press_drawn(cx, "project-delete-yes".into());
    }
    wait_for(cx, "the file is deleted", || !file.exists());
    let_refresh(cx);
    desk.after(cx, "no", |cx| press_drawn(cx, format!("{}-no", ids[0])));
    let undone = || shell.undone.lock().len();
    keys(cx, "ctrl-z");
    desk.wait(cx, "the later answer is undone", &yes);
    assert_eq!(undone(), 0);
    keys(cx, "ctrl-z");
    wait_for(cx, "the file is put back", || undone() == 1);
    let_refresh(cx);
    assert_eq!(desk.seen(), yes, "the answer before it is still there");
    keys(cx, "ctrl-z");
    desk.wait(cx, "the first answer is undone", &none);
}

/// Each checklist keeps what can be undone in it while another one is open.
#[gpui::test]
fn undo_waits_in_its_checklist(cx: &mut TestAppContext) {
    let desk = Desk::new();
    let (root, me) = (&desk.project.root, project_actor());
    let docs = arke_project::docs_dir(root);
    let other = arke_project::create_checklist(root, &docs, "Loans", &me).unwrap();
    let there = step_ids(&other)[0].clone();
    let first = desk.ids[0].clone();
    let cx = desk.open(cx);
    let none = desk.seen();
    // On its way to the file as the other one is opened.
    type_comment(cx, &first, "Typed last");
    open_row(cx, "project-row-Loans.list");
    wait_for_row(cx, drawn(format!("project-step-{there}")));
    wait_for(cx, "the comment is saved", || desk.seen() != none);
    cx.run_until_parked();
    let was = seen(&other);
    keys(cx, "ctrl-z");
    let_refresh(cx);
    assert_eq!(seen(&other), was);
    assert_ne!(desk.seen(), none, "it is not open");
    open_planning(cx, &first);
    press_drawn(cx, "bar-undo".into());
    desk.wait(cx, "the comment is undone", &none);
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Visibility rules as they show in a project: what an answer hides and brings back, in the
//! checklist, the tree and the folder page, and the dialog the rules are written in.

use arke_project::{AnswerType, AnswerValue, RuleWhen, StepRule};

use super::projects::{
    drawn, let_refresh, open_ready_project, planning_list, press_drawn, project_actor,
    ready_project, set_policies, wait_for, wait_for_row,
};
use super::*;

/// A project whose checklist "Scope" asks about stock and cash, with all there is about them.
pub(super) struct Audit {
    pub(super) dir: tempfile::TempDir,
    pub(super) project: arke_project::OpenProject,
    pub(super) list: PathBuf,
    /// The tag of everything about stock.
    pub(super) stock: u64,
    /// "Scope": the question about stock.
    pub(super) ask: String,
    /// "Stock": two steps.
    stock_group: String,
    pub(super) stock_steps: [String; 2],
    /// "Cash": two steps, the second about stock too.
    cash_group: String,
    pub(super) cash_steps: [String; 2],
}

pub(super) fn audit() -> Audit {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Audit");
    set_policies(&project, |policies| policies.hide_skipped = true);
    let me = project_actor();
    let docs = arke_project::docs_dir(&project.root);
    let list = arke_project::create_checklist(&project.root, &docs, "Scope", &me).unwrap();
    for title in ["Stock", "Cash"] {
        arke_project::add_group(&list, title, &me).unwrap();
    }
    let ids = |title: &str| {
        let held = arke_project::load_checklist(&list).unwrap();
        let group = held.groups.iter().find(|group| group.title == title);
        let group = group.expect("the group was added").clone();
        let steps: Vec<String> = group.steps.iter().map(|step| step.id.clone()).collect();
        (group.id, steps)
    };
    for title in ["Stock", "Cash"] {
        while ids(title).1.len() < 2 {
            arke_project::add_step(&list, Some(&ids(title).0), &me).unwrap();
        }
    }
    let held = arke_project::load_checklist(&list).unwrap();
    let ask = held.groups[0].steps[0].id.clone();
    for (ix, step) in held
        .groups
        .iter()
        .flat_map(|group| &group.steps)
        .enumerate()
    {
        let (code, text) = (format!("S-{ix}"), format!("Question {ix}"));
        arke_project::update_step(&list, &step.id, &code, &text, AnswerType::YesNoNa, &me).unwrap();
    }
    let papers = arke_project::create_folder(&project.root, &docs, "Papers", &me).unwrap();
    std::fs::write(papers.join("count.txt"), b"count").unwrap();
    std::fs::write(docs.join("stock.txt"), b"stock").unwrap();
    std::fs::write(docs.join("cash.txt"), b"cash").unwrap();
    let work = arke_project::create_checklist(&project.root, &docs, "Stock work", &me).unwrap();
    let state = arke_project::save_project_tag(&project.root, &me, None, "Stock", "📦", 0).unwrap();
    let stock = state.tags.last().unwrap().id;
    for item in [&papers, &docs.join("stock.txt"), &work] {
        arke_project::set_file_tags(&project.root, item, &[stock], None, &me).unwrap();
    }
    let (stock_group, stock_steps) = ids("Stock");
    let (cash_group, cash_steps) = ids("Cash");
    Audit {
        dir,
        project,
        list,
        stock,
        ask,
        stock_group,
        stock_steps: stock_steps.try_into().unwrap(),
        cash_group,
        cash_steps: cash_steps.try_into().unwrap(),
    }
}

impl Audit {
    pub(super) fn rule(&self, when: RuleWhen, targets: &[&String], tags: &[u64]) {
        let rule = StepRule {
            id: String::new(),
            when,
            targets: targets.iter().map(|id| (*id).clone()).collect(),
            tags: tags.to_vec(),
            cell: None,
            spots: Vec::new(),
        };
        arke_project::set_step_rules(&self.list, &self.ask, &[], vec![rule], &project_actor())
            .unwrap();
    }

    fn rules(&self) -> Vec<StepRule> {
        let list = arke_project::load_checklist(&self.list).unwrap();
        list.step(&self.ask).unwrap().rules.clone()
    }

    pub(super) fn open<'a>(&self, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
        let (_ws, _view, _shell, cx) = open_ready_project(cx, self.dir.path(), &self.project);
        cx.update(|window, _| window.activate_window());
        cx.simulate_resize(gpui::size(gpui::px(1300.), gpui::px(1400.)));
        double_click(cx, "project-row-Scope.list");
        wait_for_row(cx, drawn(format!("project-step-{}", self.ask)));
        cx
    }

    /// Answers the question about stock and ticks it off.
    fn answer(&self, cx: &mut VisualTestContext, choice: &str) {
        press_drawn(cx, format!("{}-{choice}", self.ask));
        press_drawn(cx, format!("done-{}", self.ask));
    }
}

fn double_click(cx: &mut VisualTestContext, selector: &'static str) {
    wait_for_row(cx, selector);
    let position = cx.debug_bounds(selector).unwrap().center();
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
        });
    }
    cx.run_until_parked();
}

fn is_drawn(cx: &mut VisualTestContext, selector: String) -> bool {
    cx.debug_bounds(drawn(selector)).is_some()
}

fn shows_step(cx: &mut VisualTestContext, id: &str) -> bool {
    is_drawn(cx, format!("project-step-{id}"))
}

fn shows_group(cx: &mut VisualTestContext, id: &str) -> bool {
    is_drawn(cx, format!("project-group-{id}"))
}

/// Everything with the tag of the rule goes with one answer, whatever it is, and comes back with
/// another. The rest stays.
#[gpui::test]
fn an_answer_hides_all_that_has_a_tag(cx: &mut TestAppContext) {
    let audit = audit();
    let me = project_actor();
    audit.rule(RuleWhen::No, &[], &[audit.stock]);
    arke_project::set_group_tags(&audit.list, &audit.stock_group, &[audit.stock], None, &me)
        .unwrap();
    let step = (audit.cash_steps[1].clone(), vec![audit.stock]);
    arke_project::set_step_tags(&audit.list, &[step], None, &me).unwrap();
    let cx = audit.open(cx);
    let rows = ["Papers", "count.txt", "stock.txt", "Stock work.list"];
    let check = |cx: &mut VisualTestContext, shown: bool, when: &str| {
        for row in rows {
            let there = is_drawn(cx, format!("project-row-{row}"));
            assert_eq!(there, shown, "{row} {when}");
        }
        assert_eq!(shows_group(cx, &audit.stock_group), shown, "group {when}");
        for id in [
            &audit.stock_steps[0],
            &audit.stock_steps[1],
            &audit.cash_steps[1],
        ] {
            assert_eq!(shows_step(cx, id), shown, "step {when}");
        }
        assert!(shows_group(cx, &audit.cash_group), "{when}");
        assert!(shows_step(cx, &audit.cash_steps[0]), "{when}");
        assert!(shows_step(cx, &audit.ask), "{when}");
        assert!(is_drawn(cx, "project-row-cash.txt".into()), "{when}");
        assert!(is_drawn(cx, "project-row-Scope.list".into()), "{when}");
    };
    check(cx, true, "before an answer");
    press_drawn(cx, format!("{}-no", audit.ask));
    check(cx, true, "before the step is ticked off");
    press_drawn(cx, format!("done-{}", audit.ask));
    check(cx, false, "after No");
    let_refresh(cx);
    check(cx, false, "after No is saved");
    press_drawn(cx, format!("done-{}", audit.ask));
    check(cx, true, "after the tick is taken away");
    audit.answer(cx, "yes");
    check(cx, true, "after Yes");
}

#[gpui::test]
fn an_answer_hides_one_step_or_a_whole_group(cx: &mut TestAppContext) {
    let audit = audit();
    audit.rule(
        RuleWhen::Na,
        &[&audit.stock_group, &audit.cash_steps[0]],
        &[],
    );
    let cx = audit.open(cx);
    assert!(shows_group(cx, &audit.stock_group));
    audit.answer(cx, "na");
    assert!(!shows_group(cx, &audit.stock_group));
    assert!(!shows_step(cx, &audit.stock_steps[0]));
    assert!(!shows_step(cx, &audit.stock_steps[1]));
    assert!(!shows_step(cx, &audit.cash_steps[0]));
    assert!(shows_group(cx, &audit.cash_group));
    assert!(shows_step(cx, &audit.cash_steps[1]));
    assert!(is_drawn(cx, format!("step-rule-{}", audit.ask)));
}

/// A group that is all done hides what its rule names.
#[gpui::test]
fn a_finished_group_hides_what_its_rule_names(cx: &mut TestAppContext) {
    let audit = audit();
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::Complete,
        targets: vec![audit.stock_group.clone()],
        tags: vec![audit.stock],
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_group_rules(
        &audit.list,
        &audit.cash_group,
        &[],
        vec![rule],
        &project_actor(),
    )
    .unwrap();
    let cx = audit.open(cx);
    for (step, still) in audit.cash_steps.iter().zip([true, false]) {
        press_drawn(cx, format!("{step}-yes"));
        press_drawn(cx, format!("done-{step}"));
        assert_eq!(shows_group(cx, &audit.stock_group), still);
        assert_eq!(is_drawn(cx, "project-row-Papers".into()), still);
    }
}

/// Hidden things can be looked at, each with a mark, and are left out again after.
#[gpui::test]
fn everything_shows_what_is_hidden_with_a_mark(cx: &mut TestAppContext) {
    let audit = audit();
    audit.rule(
        RuleWhen::No,
        &[&audit.stock_group, &audit.cash_steps[0]],
        &[audit.stock],
    );
    let cx = audit.open(cx);
    audit.answer(cx, "no");
    let pick = |cx: &mut VisualTestContext, row: &str| {
        press_drawn(cx, "bar-step-visibility".into());
        press_drawn(cx, row.to_owned());
    };
    pick(cx, "steps-all");
    assert!(is_drawn(cx, format!("group-hidden-{}", audit.stock_group)));
    assert!(is_drawn(cx, format!("step-hidden-{}", audit.cash_steps[0])));
    assert!(is_drawn(cx, "project-hidden-stock.txt".into()));
    assert!(is_drawn(cx, "project-hidden-Papers".into()));
    assert!(!is_drawn(cx, "project-hidden-cash.txt".into()));
    // Resting on the mark says which rule hides it, and where that is.
    super::screen::connect(cx);
    let mark = cx.debug_bounds("project-hidden-stock.txt").unwrap();
    cx.simulate_mouse_move(mark.center(), None, gpui::Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    cx.run_until_parked();
    assert!(is_drawn(cx, "tooltip-card".into()));
    let heard: Vec<String> = super::screen::Screen::read(cx)
        .with_role("Tooltip")
        .map(|tip| tip.label().to_owned())
        .collect();
    let [tip] = heard.as_slice() else {
        panic!("{heard:?}")
    };
    assert!(
        tip.contains("Hidden by Scope") && tip.contains('\n'),
        "{tip}"
    );
    pick(cx, "steps-rules");
    assert!(!shows_group(cx, &audit.stock_group));
    assert!(!is_drawn(cx, "project-row-stock.txt".into()));
}

/// Completing all steps leaves the hidden ones as they are.
#[gpui::test]
fn completing_all_steps_leaves_the_hidden_ones(cx: &mut TestAppContext) {
    let audit = audit();
    audit.rule(RuleWhen::No, &[&audit.stock_group], &[]);
    let cx = audit.open(cx);
    // Picked while it still shows.
    press_drawn(cx, format!("select-{}", audit.stock_steps[0]));
    press_drawn(cx, format!("select-{}", audit.cash_steps[0]));
    audit.answer(cx, "no");
    let place = cx
        .debug_bounds(drawn(format!("project-step-{}", audit.cash_steps[0])))
        .unwrap();
    cx.simulate_mouse_down(
        place.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        place.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    press_drawn(cx, "step-menu-complete".into());
    let done = |id: &String| {
        let list = arke_project::load_checklist(&audit.list).unwrap();
        list.step(id).unwrap().answer.complete
    };
    wait_for(cx, "the step is complete", || done(&audit.cash_steps[0]));
    let_refresh(cx);
    assert!(!done(&audit.stock_steps[0]), "a hidden step is left alone");
}

/// Opens the rule dialog of a step, from its menu.
pub(super) fn open_rules(cx: &mut VisualTestContext, step: &str) {
    let row = drawn(format!("project-step-{step}"));
    let place = cx.debug_bounds(row).unwrap();
    let at = place.origin + gpui::point(gpui::px(3.), gpui::px(3.));
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.run_until_parked();
    press_drawn(cx, "step-menu-rules".into());
    assert!(is_drawn(cx, "project-rule-edit".into()));
}

/// Ticks a step in the rule dialog, which its search brings up, and empties the search.
pub(super) fn tick_target(cx: &mut VisualTestContext, list: &Path, step: &str) {
    let held = arke_project::load_checklist(list).unwrap();
    press_drawn(cx, "rule-find".into());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(&held.step(step).unwrap().code);
    press_drawn(cx, format!("rule-target-{step}"));
}

/// Rules that hide each other are told of before they are saved, and in the bar once they are.
#[gpui::test]
fn a_circle_of_rules_is_told_of(cx: &mut TestAppContext) {
    let audit = audit();
    // The step about cash hides, by its tag, all about stock; the question has that tag.
    let me = project_actor();
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::Yes,
        targets: Vec::new(),
        tags: vec![audit.stock],
        cell: None,
        spots: Vec::new(),
    };
    let cash = &audit.cash_steps[0];
    arke_project::set_step_rules(&audit.list, cash, &[], vec![rule], &me).unwrap();
    arke_project::set_step_tags(
        &audit.list,
        &[(audit.ask.clone(), vec![audit.stock])],
        None,
        &me,
    )
    .unwrap();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let_refresh(cx);
    assert!(!is_drawn(cx, "bar-rule-circles".into()));
    open_rules(cx, &audit.ask);
    press_drawn(cx, "rule-when-no".into());
    tick_target(cx, &audit.list, cash);
    assert!(!is_drawn(cx, "rule-circle".into()));
    press_drawn(cx, "rule-save".into());
    assert!(is_drawn(cx, "rule-circle".into()), "told of first");
    assert!(audit.rules().is_empty(), "nothing is saved yet");
    press_drawn(cx, "rule-remove-0".into());
    assert!(!is_drawn(cx, "rule-circle".into()), "the circle is broken");
    press_drawn(cx, "rule-when-no".into());
    tick_target(cx, &audit.list, cash);
    press_drawn(cx, "rule-add".into());
    assert!(is_drawn(cx, "rule-circle".into()));
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "it is saved all the same", || !audit.rules().is_empty());
    wait_for_row(cx, "bar-rule-circles");
    press_drawn(cx, "bar-rule-circles".into());
    assert!(is_drawn(cx, "rule-circles".into()));
    // In user mode nobody can do anything about it.
    cx.simulate_keystrokes("escape");
    let_refresh(cx);
    assert!(!is_drawn(cx, "rule-circles".into()));
    press_drawn(cx, "bar-author-mode".into());
    let_refresh(cx);
    assert!(!is_drawn(cx, "bar-rule-circles".into()));
}

/// Escape closes the dialog from its search too, and the page behind it takes no press.
#[gpui::test]
fn the_rule_dialog_closes_by_escape_only_when_asked(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    open_rules(cx, &audit.ask);
    press_drawn(cx, "project-row-cash.txt".into());
    assert!(is_drawn(cx, "project-rule-edit".into()));
    press_drawn(cx, "rule-find".into());
    cx.simulate_keystrokes("escape");
    let_refresh(cx);
    assert!(!is_drawn(cx, "project-rule-edit".into()));
    assert!(shows_step(cx, &audit.ask), "the checklist is still open");
}

/// A rule that someone else adds while the dialog is open is kept.
#[gpui::test]
fn saving_rules_keeps_those_added_meanwhile(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    open_rules(cx, &audit.ask);
    audit.rule(RuleWhen::Na, &[&audit.stock_group], &[]);
    press_drawn(cx, "rule-when-no".into());
    tick_target(cx, &audit.list, &audit.cash_steps[0]);
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "both are there", || audit.rules().len() == 2);
}

/// The dialog writes a rule for a tag and for a step it found by a search, and changes it later.
#[gpui::test]
fn a_rule_is_written_and_changed_in_its_dialog(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let tick = |cx: &mut VisualTestContext| tick_target(cx, &audit.list, &audit.cash_steps[0]);
    let menu = |cx: &mut VisualTestContext| open_rules(cx, &audit.ask);
    menu(cx);
    // A question with three answers offers those, and no text to compare with.
    for id in ["yes", "no", "na"] {
        assert!(is_drawn(cx, format!("rule-when-{id}")), "{id}");
    }
    assert!(!is_drawn(cx, "rule-when-contains".into()));
    // Nothing to act on yet.
    press_drawn(cx, "rule-when-no".into());
    press_drawn(cx, "rule-add".into());
    assert!(is_drawn(cx, "rule-problem".into()));
    press_drawn(cx, format!("rule-tag-{}", audit.stock));
    assert!(!is_drawn(cx, format!("rule-target-{}", audit.ask)));
    tick(cx);
    assert!(!is_drawn(
        cx,
        format!("rule-target-{}", audit.stock_steps[0])
    ));
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "the rule is saved", || !audit.rules().is_empty());
    let rules = audit.rules();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].when, RuleWhen::No);
    assert_eq!(rules[0].tags, [audit.stock]);
    assert_eq!(rules[0].targets, [audit.cash_steps[0].clone()]);
    let_refresh(cx);
    menu(cx);
    press_drawn(cx, "rule-change-0".into());
    press_drawn(cx, "rule-when-na".into());
    tick(cx);
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "the rule is changed", || {
        audit
            .rules()
            .first()
            .is_some_and(|rule| rule.when == RuleWhen::Na)
    });
    let rules = audit.rules();
    assert_eq!(rules.len(), 1, "changed, not added");
    assert!(rules[0].targets.is_empty());
    let_refresh(cx);
    menu(cx);
    press_drawn(cx, "rule-remove-0".into());
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "the rule is gone", || audit.rules().is_empty());
}

/// A rule in one checklist acts on the steps of another, and on what has its tag there.
#[gpui::test]
fn a_rule_reaches_other_checklists(cx: &mut TestAppContext) {
    let audit = audit();
    let me = project_actor();
    let other = planning_list(&audit.project);
    arke_project::add_step(&other, None, &me).unwrap();
    let held = arke_project::load_checklist(&other).unwrap();
    let steps: Vec<_> = held.groups.iter().flat_map(|group| &group.steps).collect();
    arke_project::set_step_tags(
        &other,
        &[(steps[1].id.clone(), vec![audit.stock])],
        None,
        &me,
    )
    .unwrap();
    audit.rule(RuleWhen::No, &[&steps[0].id], &[audit.stock]);
    let asked = arke_project::load_checklist(&audit.list).unwrap();
    let patch = arke_project::StepPatch {
        step_id: audit.ask.clone(),
        expected_revision: asked.step(&audit.ask).unwrap().answer.revision,
        value: Some(AnswerValue::Choice("no".into())),
        comment: String::new(),
        complete: true,
    };
    arke_project::save_answers(&audit.list, &[patch], &me).unwrap();
    let cx = audit.open(cx);
    double_click(cx, "project-row-Planning.list");
    wait_for_row(cx, drawn(format!("project-step-{}", steps[2].id)));
    assert!(!shows_step(cx, &steps[0].id));
    assert!(!shows_step(cx, &steps[1].id));
}

/// What is made where a rule hides it is shown all the same: a step in a hidden group, a checklist
/// in a folder that stays only for the one it holds.
#[gpui::test]
fn what_is_made_out_of_sight_is_shown(cx: &mut TestAppContext) {
    let audit = audit();
    let held = arke_project::load_checklist(&audit.list).unwrap();
    // The last group stays for the step whose rule hides it.
    let (cash, step) = (&audit.cash_group, &audit.cash_steps[0]);
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::Yes,
        targets: vec![cash.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_step_rules(&audit.list, step, &[], vec![rule], &project_actor()).unwrap();
    let cx = audit.open(cx);
    press_drawn(cx, format!("{step}-yes"));
    press_drawn(cx, format!("done-{step}"));
    assert!(!shows_step(cx, &audit.cash_steps[1]));
    assert!(shows_group(cx, cash));
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, "bar-add".into());
    press_drawn(cx, "bar-add-step".into());
    let before: Vec<String> = held.groups[2].steps.iter().map(|s| s.id.clone()).collect();
    let made = || {
        let list = arke_project::load_checklist(&audit.list).unwrap();
        let mut steps = list.groups.into_iter().flat_map(|group| group.steps);
        let new = |id: &String| !before.contains(id) && held.step(id).is_none();
        steps.find(|step| new(&step.id)).map(|step| step.id)
    };
    wait_for(cx, "the step is added", || made().is_some());
    let_refresh(cx);
    assert!(shows_step(cx, &made().unwrap()));
}

/// The keyboard goes on from where the step it was on was, once an answer hid that one.
#[gpui::test]
fn the_keyboard_goes_on_past_a_step_that_was_hidden(cx: &mut TestAppContext) {
    past_a_hidden_step(cx, "down", |audit| &audit.cash_steps[1]);
}

#[gpui::test]
fn the_keyboard_goes_back_past_a_step_that_was_hidden(cx: &mut TestAppContext) {
    past_a_hidden_step(cx, "up", |audit| &audit.stock_steps[1]);
}

fn past_a_hidden_step(
    cx: &mut TestAppContext,
    key: &str,
    next: impl for<'a> Fn(&'a Audit) -> &'a String,
) {
    let audit = audit();
    let rule = StepRule {
        id: String::new(),
        when: RuleWhen::Yes,
        targets: vec![audit.cash_steps[0].clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    let hides = &audit.stock_steps[0];
    arke_project::set_step_rules(&audit.list, hides, &[], vec![rule], &project_actor()).unwrap();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let row = drawn(format!("project-step-{}", audit.cash_steps[0]));
    let place = cx.debug_bounds(row).unwrap();
    let at = place.origin + gpui::point(gpui::px(3.), gpui::px(3.));
    cx.simulate_click(at, gpui::Modifiers::none());
    // A colleague's answer hides it.
    let list = arke_project::load_checklist(&audit.list).unwrap();
    let patch = arke_project::StepPatch {
        step_id: hides.clone(),
        expected_revision: list.step(hides).unwrap().answer.revision,
        value: Some(AnswerValue::Choice("yes".into())),
        comment: String::new(),
        complete: true,
    };
    arke_project::save_answers(&audit.list, &[patch], &project_actor()).unwrap();
    let gone = Instant::now() + Duration::from_secs(20);
    while shows_step(cx, &audit.cash_steps[0]) {
        assert!(Instant::now() < gone, "the step is hidden");
        let_refresh(cx);
    }
    cx.simulate_keystrokes(key);
    // What is deleted tells which step it went to.
    cx.simulate_keystrokes("delete");
    let there = |id: &String| {
        let list = arke_project::load_checklist(&audit.list).unwrap();
        list.step(id).is_some()
    };
    wait_for(cx, "the next one is deleted", || !there(next(&audit)));
    assert!(there(&audit.ask) && there(&audit.cash_steps[0]));
}

/// The preview of a checklist follows the answers in another one.
#[gpui::test]
fn a_previewed_checklist_follows_answers_elsewhere(cx: &mut TestAppContext) {
    let audit = audit();
    let me = project_actor();
    let plan = planning_list(&audit.project);
    let step = arke_project::load_checklist(&plan).unwrap().groups[0].steps[0].clone();
    let text = "Hidden by the question";
    arke_project::update_step(&plan, &step.id, "P-1", text, AnswerType::YesNo, &me).unwrap();
    audit.rule(RuleWhen::No, &[&step.id], &[audit.stock]);
    let (ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1300.), gpui::px(1000.)));
    wait_for_row(cx, "project-row-Planning");
    if !is_drawn(cx, "project-row-Planning.list".into()) {
        double_click(cx, "project-row-Planning");
    }
    wait_for_row(cx, "project-row-Planning.list");
    press_drawn(cx, "project-row-Planning.list".into());
    // One click opens it; closed, it stays selected and is previewed.
    wait_for_row(cx, drawn(format!("project-step-{}", step.id)));
    press_drawn(cx, "project-close-corner".into());
    let_refresh(cx);
    assert!(!shows_step(cx, &step.id), "it is closed");
    super::project_files::wait_shown(cx, &ws, "Planning.list", |held| held.contains(text));
    let asked = arke_project::load_checklist(&audit.list).unwrap();
    let patch = arke_project::StepPatch {
        step_id: audit.ask.clone(),
        expected_revision: asked.step(&audit.ask).unwrap().answer.revision,
        value: Some(AnswerValue::Choice("no".into())),
        comment: String::new(),
        complete: true,
    };
    arke_project::save_answers(&audit.list, &[patch], &me).unwrap();
    super::project_files::wait_shown(cx, &ws, "Planning.list", |held| {
        held.contains("Planning") && !held.contains(text)
    });
    press_drawn(cx, "bar-step-visibility".into());
    press_drawn(cx, "steps-all".into());
    super::project_files::wait_shown(cx, &ws, "Planning.list", |held| held.contains(text));
}

/// A folder says what it holds that nobody can see, before it is deleted with it.
#[gpui::test]
fn deleting_a_folder_tells_of_hidden_items(cx: &mut TestAppContext) {
    let audit = audit();
    let me = project_actor();
    let root = &audit.project.root;
    let papers = arke_project::docs_dir(root).join("Papers");
    arke_project::set_file_tags(root, &papers, &[], None, &me).unwrap();
    let count = papers.join("count.txt");
    arke_project::set_file_tags(root, &count, &[audit.stock], None, &me).unwrap();
    audit.rule(RuleWhen::Incomplete, &[], &[audit.stock]);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-Papers");
    press_drawn(cx, "project-row-Papers".into());
    assert!(is_drawn(cx, "hidden-inside".into()), "the folder's page");
    cx.simulate_keystrokes("delete");
    let_refresh(cx);
    assert!(papers.exists(), "asked first");
    assert!(is_drawn(cx, "project-confirm-delete".into()));
}

/// What is signed is not deleted without a word of who signed it, be it in a folder.
#[gpui::test]
fn deleting_a_folder_tells_who_signed_in_it(cx: &mut TestAppContext) {
    let audit = audit();
    let me = project_actor();
    let root = &audit.project.root;
    let papers = arke_project::docs_dir(root).join("Papers");
    let count = papers.join("count.txt");
    arke_project::set_sign_mark(root, &count, &me, "preparer", true).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, audit.dir.path(), &audit.project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-Papers");
    press_drawn(cx, "project-row-Papers".into());
    cx.simulate_keystrokes("delete");
    let_refresh(cx);
    assert!(papers.exists(), "asked first");
    assert!(is_drawn(cx, "project-confirm-delete".into()));
    assert!(is_drawn(cx, "signed-inside".into()));
}

/// A rule whose condition went with the old kind of answer says so.
#[gpui::test]
fn a_condition_that_cannot_be_met_is_told_of(cx: &mut TestAppContext) {
    let audit = audit();
    audit.rule(RuleWhen::No, &[&audit.stock_group], &[]);
    let kind = AnswerType::Completion;
    arke_project::update_step(&audit.list, &audit.ask, "S-0", "Q", kind, &project_actor()).unwrap();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    open_rules(cx, &audit.ask);
    assert!(is_drawn(cx, "rule-never-0".into()));
    press_drawn(cx, "rule-change-0".into());
    assert!(is_drawn(cx, "rule-problem".into()));
    press_drawn(cx, "rule-when-na".into());
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "it is saved", || audit.rules()[0].when == RuleWhen::Na);
}

/// "No" as it was typed for a written answer is the choice "No" once the step has choices.
#[gpui::test]
fn a_typed_condition_opens_as_the_choice_it_names(cx: &mut TestAppContext) {
    let audit = audit();
    audit.rule(RuleWhen::Equals("No".into()), &[&audit.stock_group], &[]);
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    open_rules(cx, &audit.ask);
    assert!(!is_drawn(cx, "rule-never-0".into()));
    press_drawn(cx, "rule-change-0".into());
    assert!(!is_drawn(cx, "rule-problem".into()));
    press_drawn(cx, "rule-save".into());
    wait_for(cx, "it is saved", || audit.rules()[0].when == RuleWhen::No);
}

/// The dialog opens as wide as the longest step's name, and its edges resize it.
#[gpui::test]
fn the_rule_dialog_fits_its_contents_and_is_resized(cx: &mut TestAppContext) {
    let audit = audit();
    let me = project_actor();
    let short = arke_project::load_checklist(&audit.list).unwrap();
    let step = short.step(&audit.cash_steps[0]).unwrap().clone();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let name = "project-rule-edit";
    let size = |cx: &mut VisualTestContext| cx.debug_bounds(name).unwrap();
    open_rules(cx, &audit.ask);
    let narrow = size(cx).size.width;
    cx.simulate_keystrokes("escape");
    let long =
        "A step with a name that is a good deal longer than those of all the other steps are";
    arke_project::update_step(
        &audit.list,
        &step.id,
        &step.code,
        long,
        step.answer_type,
        &me,
    )
    .unwrap();
    wait_for(cx, "the page has the name", || true);
    let_refresh(cx);
    open_rules(cx, &audit.ask);
    let wide = size(cx);
    let page = cx.update(|window, _| window.viewport_size());
    assert!(wide.size.width > narrow, "{narrow:?} {wide:?}");
    assert!(wide.right() <= page.width && wide.bottom() <= page.height);
    let row = cx
        .debug_bounds(drawn(format!("rule-target-{}", step.id)))
        .unwrap();
    assert!(
        row.size.height < crate::theme::h_row_list() * 1.5,
        "the name is on one line: {row:?}"
    );
    for (side, by) in [("bottom-right", -40.), ("left", 30.)] {
        let before = size(cx);
        let edge = drawn(format!("{name}-resize-{side}"));
        let from = cx.debug_bounds(edge).unwrap().center();
        let to = from + gpui::point(gpui::px(by), gpui::px(by));
        cx.simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(to, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(from, None, gpui::Modifiers::none());
        cx.run_until_parked();
        let (after, moved) = (size(cx), cx.debug_bounds(edge).unwrap().center());
        assert!(after.size.width < before.size.width, "{side}");
        assert!(
            (moved.x - to.x).abs() < gpui::px(2.),
            "it is at the pointer"
        );
        assert_eq!(side == "left", after.size.height == before.size.height);
        let opposite = |bounds: gpui::Bounds<gpui::Pixels>| {
            if side == "left" {
                bounds.right()
            } else {
                bounds.left()
            }
        };
        let (now, then) = (opposite(after), opposite(before));
        assert!((now - then).abs() < gpui::px(2.), "the other edge stays");
    }
}

/// A dialog that a low window cut off has its full height again once there is room.
#[gpui::test]
fn the_rule_dialog_gets_its_height_back(cx: &mut TestAppContext) {
    let audit = audit();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let page = cx.update(|window, _| window.viewport_size());
    open_rules(cx, &audit.ask);
    let height = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        cx.debug_bounds("project-rule-edit").unwrap().size.height
    };
    let full = height(cx);
    cx.simulate_resize(gpui::size(page.width, gpui::px(420.)));
    assert!(height(cx) < full);
    cx.simulate_resize(page);
    assert_eq!(height(cx), full);
}

/// However long the names are, the dialog opens no wider than its limit. It opens the next time
/// with the size and at the place that it was given by hand, and a double click resets both.
#[gpui::test]
fn the_rule_dialog_has_a_limit_and_is_where_it_was_left(cx: &mut TestAppContext) {
    let audit = audit();
    let step = arke_project::load_checklist(&audit.list).unwrap();
    let step = step.step(&audit.cash_steps[0]).unwrap().clone();
    let long = "A name with a great many words in it ".repeat(12);
    arke_project::update_step(
        &audit.list,
        &step.id,
        &step.code,
        &long,
        step.answer_type,
        &project_actor(),
    )
    .unwrap();
    let cx = audit.open(cx);
    press_drawn(cx, "bar-author-mode".into());
    let name = "project-rule-edit";
    let size = |cx: &mut VisualTestContext| cx.debug_bounds(name).unwrap();
    let drag = |cx: &mut VisualTestContext, part: &'static str, x: f32, y: f32| {
        let from = cx.debug_bounds(part).unwrap().center();
        let to = from + gpui::point(gpui::px(x), gpui::px(y));
        cx.simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(to, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    open_rules(cx, &audit.ask);
    let first = size(cx);
    assert_eq!(first.size.width, crate::theme::scaled_px(720.));
    drag(cx, "project-rule-edit-resize-left", -60., 0.);
    let wide = size(cx);
    assert!(wide.size.width > first.size.width, "by hand it goes beyond");
    drag(cx, "project-rule-edit-resize-bottom", 0., -40.);
    drag(cx, "project-rule-edit-head", 25., 15.);
    let left = size(cx);
    assert!(left.left() > wide.left() && left.top() > wide.top());
    assert!((left.size.width - wide.size.width).abs() < gpui::px(1.));
    cx.simulate_keystrokes("escape");
    open_rules(cx, &audit.ask);
    let again = size(cx);
    for (now, then) in [
        (again.left(), left.left()),
        (again.top(), left.top()),
        (again.size.width, left.size.width),
        (again.size.height, left.size.height),
    ] {
        assert!((now - then).abs() < gpui::px(2.), "{again:?} {left:?}");
    }
    // An edge stops at the end of the page, and the one across from it does not give way.
    let before = size(cx);
    drag(cx, "project-rule-edit-resize-right", 5000., 0.);
    let after = size(cx);
    assert!(after.right() > before.right());
    assert!(
        (after.left() - before.left()).abs() < gpui::px(2.),
        "{before:?} {after:?}"
    );
    drag(cx, "project-rule-edit-resize-right", -400., 0.);
    drag(cx, "project-rule-edit-head", 5000., 5000.);
    let page = cx.update(|window, _| window.viewport_size());
    let far = size(cx);
    assert!(far.right() <= page.width && far.bottom() <= page.height);
    let head = cx.debug_bounds("project-rule-edit-head").unwrap().center();
    cx.simulate_event(gpui::MouseDownEvent {
        position: head,
        modifiers: gpui::Modifiers::none(),
        button: gpui::MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_mouse_up(head, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let reset = size(cx);
    assert!(
        (reset.left() - first.left()).abs() < gpui::px(2.),
        "{reset:?}"
    );
    assert!((reset.size.height - first.size.height).abs() < gpui::px(2.));
    let saved = cx.update(|_, cx| {
        let settings = &crate::settings::SettingsStore::global(cx).read(cx).settings;
        settings.project_windows.clone()
    });
    assert_eq!(saved, ["rules:0:0:0:0:0"]);
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The whole program as `main` starts it, but without a window: tests click and type in it.
//!
//! Its settings are in a temporary folder, never in that of the user.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use arke_project::{
    Actor, AnswerType, AnswerValue, Checklist, SaveOutcome, Step, StepPatch, TableEdit, add_step,
    add_table_step, create_checklist, create_project, docs_dir, edit_table, load_checklist,
    save_answers, update_step,
};
use craft::behavior::Mixed;
use craft::host::{Host, ScriptedFiles, Wake};
use craft::platform::open::FileIntake;
use craft::ui::runtime::access::Role;
use craft::ui::shell::embed::CloseDecision;
use craft::ui::testing::Frames;
use craft::ui::testing::access::{AccessTree, NodeKey, is_interactive, name};
use craft::window::restore::{self, Store};
use eframe::App as _;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect};
use reports_cells::{CellId, DateOrder, NumberStyle};
use serde_json::{Value, json};
use wordcraft_doc::{Document, StoryRef};
use wordcraft_engine::Session;
use wordcraft_ui_egui::{Services, WordApp};

use crate::dialogs::{InsertDialog, PropertiesDialog, reading::hold};
use crate::{App, Start, first_theme, joint::Overview, prefs, running::Running};

/// How long something that another thread does is waited for.
const PATIENCE: Duration = Duration::from_secs(20);

/// The checklist of [`Client`]. Each new project has an empty one of its own beside it.
pub(crate) const LIST: &str = "Receivables";

/// How the tests write numbers, if they do not say it.
pub(crate) const GREEK: NumberStyle = NumberStyle {
    decimal: ',',
    group: '.',
    order: DateOrder::DayMonthYear,
    date: '/',
};

/// The settings folder and what commands ask for are one for the whole process, so one test at a
/// time works with them.
pub(crate) fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Names the settings folder of a test that runs in a process of its own.
pub(crate) const SETTINGS: &str = "SLIDE_TEST_SETTINGS";

/// The settings folder of this process. It can be chosen once.
fn settings_folder() -> PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    let folder = FOLDER.get_or_init(|| {
        let folder = std::env::var_os(SETTINGS);
        let folder = folder.map_or_else(|| tempfile::tempdir().unwrap().keep(), PathBuf::from);
        wordcraft_control_key::use_settings_dir(folder.clone()).unwrap();
        folder
    });
    assert_eq!(wordcraft_control_key::settings_dir().as_ref(), Some(folder));
    folder.clone()
}

pub(crate) struct Window {
    pub(crate) app: App,
    pub(crate) ctx: egui::Context,
    /// What is left there for the next start.
    pub(crate) settings: PathBuf,
    frames: Frames,
    tree: Option<AccessTree>,
    frame: eframe::Frame,
    is_closed: bool,
    one: Option<MutexGuard<'static, ()>>,
}

impl Window {
    pub(crate) fn new() -> Self {
        Self::open(&[])
    }

    /// Started with the names of these files.
    pub(crate) fn open(files: &[&Path]) -> Self {
        let one = alone();
        let folder = settings_folder();
        std::fs::create_dir_all(&folder).unwrap();
        Self::start(files, folder, one, GREEK)
    }

    /// Of someone who writes numbers and dates in this way.
    pub(crate) fn styled(style: NumberStyle) -> Self {
        let one = alone();
        let folder = settings_folder();
        std::fs::create_dir_all(&folder).unwrap();
        Self::start(&[], folder, one, style)
    }

    /// Closes the program, and starts it again with the settings that it left.
    pub(crate) fn again(self, files: &[&Path]) -> Self {
        self.again_after(files, |_| {})
    }

    /// As [`Self::again`], after something was done to the settings folder.
    pub(crate) fn again_after(mut self, files: &[&Path], change: impl FnOnce(&Path)) -> Self {
        self.app.on_exit();
        self.is_closed = true;
        let one = self.one.take().unwrap();
        let folder = self.settings.clone();
        drop(self);
        change(&folder);
        Self::start(files, folder, one, GREEK)
    }

    fn start(
        files: &[&Path],
        folder: PathBuf,
        one: MutexGuard<'static, ()>,
        style: NumberStyle,
    ) -> Self {
        let mut placement = Store::at(&folder.join(restore::FILE_NAME));
        let (settings, _) = prefs::open(true, &mut placement);
        // Not that of the computer that runs the test.
        settings.lock().update(|prefs| prefs.language = "en".into());
        let (intake, sender) = FileIntake::new(Wake::new(|| {}));
        let running = Running::new(&folder, || {}).unwrap();
        let start = Start {
            window: Arc::default(),
            settings,
            placement,
            system_theme: first_theme::FirstTheme::start(false, || {}),
            intake,
            drops: sender,
            files: files
                .iter()
                .map(|file| file.to_str().unwrap().to_owned())
                .collect(),
            has_font_dir: false,
            region: wordcraft_engine::Region::from_tag("el-GR"),
            style,
            running,
        };
        let ctx = egui::Context::default();
        // What is on the screen is read there.
        ctx.enable_accesskit();
        let app = start
            .run(&eframe::CreationContext::_new_kittest(ctx.clone()))
            .unwrap();
        let mut frames = Frames::over(ctx.clone());
        frames.window(egui::vec2(1440., 920.));
        let mut window = Self {
            app,
            ctx,
            settings: folder,
            frames,
            tree: None,
            frame: eframe::Frame::_new_kittest(),
            is_closed: false,
            one: Some(one),
        };
        window.settle();
        window
    }

    /// Has questions for files answered by `files`, not by the system.
    pub(crate) fn answer_files(&mut self, files: Arc<ScriptedFiles>) {
        let host = Host::builder(wordcraft_ui_egui::APP).files(files).build();
        let blank = WordApp::new(Session::new(Document::new()), Services::default());
        let word = std::mem::replace(&mut self.app.word, blank);
        self.app.word = word.with_host(Arc::new(host));
    }

    /// Whether the window may close now, as it is asked for that.
    pub(crate) fn may_close(&mut self) -> bool {
        self.app.word.close_decision() == CloseDecision::Close
    }

    /// One frame, as eframe does it.
    pub(crate) fn step(&mut self, events: Vec<Event>) {
        self.step_with(events, &mut egui::RawInput::default());
    }

    /// Files are dropped by what the window gets before a frame.
    pub(crate) fn step_with(&mut self, events: Vec<Event>, raw: &mut egui::RawInput) {
        self.tree = None;
        let Self {
            app,
            ctx,
            frames,
            frame,
            ..
        } = self;
        app.raw_input_hook(ctx, raw);
        let mut is_first = true;
        frames.frame_without_input(events, |ui| {
            if std::mem::take(&mut is_first) {
                app.logic(ctx, frame);
            }
            app.ui(ui, frame);
        });
    }

    /// One frame, and the boxes that are painted in it, with their fill.
    pub(crate) fn boxes(&mut self, events: Vec<Event>) -> Vec<(Rect, egui::Color32)> {
        self.frames.record_paint();
        self.step(events);
        let mut painted = self.frames.take_paint().unwrap();
        painted.textures_delta.clear();
        let boxes = painted
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(held) => Some((held.rect, held.fill)),
                _ => None,
            });
        boxes.collect()
    }

    /// One frame, and what the system is asked to do with the first window.
    pub(crate) fn step_window(&mut self) -> Vec<egui::ViewportCommand> {
        self.tree = None;
        let Self {
            app, ctx, frame, ..
        } = self;
        let mut is_first = true;
        let done = ctx.run_ui(egui::RawInput::default(), |ui| {
            if std::mem::take(&mut is_first) {
                app.logic(ctx, frame);
            }
            app.ui(ui, frame);
        });
        let of = done.viewport_output.get(&egui::ViewportId::ROOT);
        of.map_or_else(Vec::new, |window| window.commands.clone())
    }

    pub(crate) fn settle(&mut self) {
        for _ in 0..4 {
            self.step(Vec::new());
        }
        if self.is_reading() && !hold::is_held() {
            self.wait("the project of a dialog", |window| !window.is_reading());
            self.settle();
        }
    }

    /// Whether a dialog is open whose project is still being read.
    pub(crate) fn is_reading(&mut self) -> bool {
        let host = self.app.word.dialog_host_mut();
        host.get_mut::<InsertDialog>()
            .is_some_and(|dialog| dialog.is_reading())
            || host
                .get_mut::<PropertiesDialog>()
                .is_some_and(|dialog| dialog.is_reading())
    }

    /// Goes on until `is_done`.
    pub(crate) fn wait(&mut self, what: &str, is_done: impl Fn(&mut Self) -> bool) {
        let until = Instant::now() + PATIENCE;
        while !is_done(self) {
            assert!(
                Instant::now() < until,
                "waited for {what}; the report is {:?}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(5));
            self.step(Vec::new());
        }
    }

    pub(crate) fn run(&mut self, command: &str, params: Value) -> Value {
        let done = self.app.word.run(command, params);
        let done = done.unwrap_or_else(|why| panic!("{command}: {why}"));
        self.settle();
        done
    }

    /// Runs one of the commands of the Slide tab.
    pub(crate) fn ask(&mut self, command: &str) {
        self.run(command, json!({}));
    }

    pub(crate) fn save_as(&mut self, path: &Path) {
        self.run("file.saveAs", json!({"path": path}));
    }

    /// What the text of the report shows.
    pub(crate) fn text(&self) -> String {
        self.app.word.session.doc.shown_text(StoryRef::Body)
    }

    pub(crate) fn overview(&self) -> Overview {
        self.app.joint.overview(&self.app.word.session.doc)
    }

    pub(crate) fn has_dialog(&mut self) -> bool {
        self.app.word.dialog_host_mut().shows_modal()
    }

    /// The controls of the last frame, which gives them only once.
    pub(crate) fn tree(&mut self) -> AccessTree {
        let frames = &mut self.frames;
        self.tree.get_or_insert_with(|| frames.tree()).clone()
    }

    /// Whether a text is anywhere on the screen, or part of one.
    pub(crate) fn shows(&mut self, text: &str) -> bool {
        self.frames
            .texts()
            .iter()
            .any(|painted| painted.text.contains(text))
    }

    /// Whether who hears the screen finds a text with this value.
    pub(crate) fn tells(&mut self, value: &str) -> bool {
        let tree = self.tree();
        let mut keys = tree.keys().into_iter();
        keys.any(|key| tree.value_of(key) == Some(value))
    }

    /// What can be clicked or is only off now, from the top to the bottom.
    fn all(&mut self) -> (AccessTree, Vec<NodeKey>) {
        let tree = self.tree();
        let mut keys = tree.keys();
        keys.retain(|key| is_interactive(&tree, *key) || tree.is_disabled_key(*key));
        keys.sort_by(|a, b| {
            let place = |key: &NodeKey| {
                let at = tree.bounds_of(*key).unwrap_or(Rect::ZERO).min;
                (at.y.round(), at.x)
            };
            place(a).partial_cmp(&place(b)).unwrap()
        });
        (tree, keys)
    }

    /// The last of the controls with this name. An open dialog has the only ones.
    fn control(&mut self, called: &str) -> Option<(AccessTree, NodeKey)> {
        let (tree, keys) = self.all();
        let key = keys
            .into_iter()
            .rfind(|key| name(&tree, *key) == Some(called))?;
        Some((tree, key))
    }

    pub(crate) fn has(&mut self, called: &str) -> bool {
        self.control(called).is_some()
    }

    pub(crate) fn is_enabled(&mut self, called: &str) -> bool {
        let (tree, key) = self
            .control(called)
            .unwrap_or_else(|| panic!("there is no {called:?}"));
        !tree.is_disabled_key(key)
    }

    /// Clicks on the control whose name begins so.
    pub(crate) fn click_box(&mut self, begin: &str) {
        let called = self
            .controls()
            .into_iter()
            .rfind(|name| name.starts_with(begin));
        self.click(&called.unwrap_or_else(|| panic!("there is no {begin:?}")));
    }

    /// Whether a box is ticked, or the one of several that is chosen.
    pub(crate) fn is_on(&mut self, called: &str) -> bool {
        let (tree, key) = self
            .control(called)
            .unwrap_or_else(|| panic!("there is no {called:?}"));
        tree.toggled_of(key) == Some(Mixed::Same(true)) || tree.selected_of(key) == Some(true)
    }

    /// The fields for text, those of an open dialog last.
    fn fields(&mut self) -> Vec<(Rect, String)> {
        let tree = self.tree();
        let keys = tree.with_role(Role::TEXT_INPUT).into_iter();
        let held = keys.filter_map(|key| {
            let text = tree.value_of(key).unwrap_or_default().to_owned();
            Some((tree.bounds_of(key)?, text))
        });
        let mut held: Vec<_> = held.collect();
        held.sort_by_key(|(at, _)| (at.top().round() as i32, at.left().round() as i32));
        held
    }

    /// Clicks in a field for text, counted from the last one.
    pub(crate) fn click_field(&mut self, from_last: usize) {
        let at = self.fields().iter().rev().nth(from_last).unwrap().0;
        self.click_at(at.right_center() - egui::vec2(4., 0.));
    }

    /// What is in a field for text, counted from the last one.
    pub(crate) fn field(&mut self, from_last: usize) -> String {
        let mut fields = self.fields();
        let at = fields.len() - 1 - from_last;
        fields.swap_remove(at).1
    }

    /// What is in the field for text with this name.
    pub(crate) fn field_called(&mut self, called: &str) -> String {
        let Some((tree, key)) = self.control(called) else {
            panic!("there is no {called:?} in {:?}", self.controls());
        };
        tree.value_of(key).unwrap_or_default().to_owned()
    }

    /// The control that has the keys, by its name, or by its role if it has none.
    pub(crate) fn focused(&mut self) -> String {
        let tree = self.tree();
        let key = focused(&tree);
        let called = name(&tree, key).filter(|name| !name.is_empty());
        called.map_or_else(|| format!("{:?}", tree.role_of(key)), str::to_owned)
    }

    /// Where the control that has the keys is.
    pub(crate) fn focused_at(&mut self) -> Pos2 {
        let tree = self.tree();
        tree.bounds_of(focused(&tree)).unwrap().center()
    }

    /// The names of all controls, for a message.
    pub(crate) fn controls(&mut self) -> Vec<String> {
        let (tree, keys) = self.all();
        keys.into_iter()
            .filter_map(|key| name(&tree, key).map(str::to_owned))
            .collect()
    }

    /// Clicks with the mouse on the control with this name.
    pub(crate) fn click(&mut self, called: &str) {
        let Some((tree, key)) = self.control(called) else {
            panic!("there is no {called:?} in {:?}", self.controls());
        };
        let at = tree.bounds_of(key).unwrap().center();
        self.click_at(at);
    }

    /// The name of a control for an answer, or for a cell with this value: `B1 2400`.
    fn value(&mut self, called: &str) -> Option<String> {
        let end = format!(" {called}");
        let names = self.controls().into_iter();
        let mut fitting = names.filter(|name| name == called || name.ends_with(&end));
        fitting.next_back()
    }

    /// Where the control with this name is.
    pub(crate) fn at(&mut self, called: &str) -> Pos2 {
        let Some((tree, key)) = self.control(called) else {
            panic!("there is no {called:?} in {:?}", self.controls());
        };
        tree.bounds_of(key).unwrap().center()
    }

    /// Makes the window of another size.
    pub(crate) fn resize(&mut self, size: egui::Vec2) {
        self.frames.window(size);
        self.settle();
    }

    /// Clicks on an answer in the checklist of the client, or on a cell of its table, whichever of
    /// the two is open.
    pub(crate) fn pick(&mut self, called: &str) {
        if self.value(called).is_none() && self.has(LIST) {
            // Into the checklist, or back from the table.
            self.click(LIST);
        }
        if self.value(called).is_none() {
            self.open_table();
        }
        let name = self.value(called);
        self.click(&name.unwrap_or_else(|| panic!("there is no {called:?}")));
    }

    /// Opens the table in the checklist of the client.
    pub(crate) fn open_table(&mut self) {
        if !self.has_table() {
            self.click(LIST);
        }
        let mut names = self.controls().into_iter();
        let table = names.find(|name| name.contains("table of"));
        self.click(&table.unwrap());
    }

    /// Whether the table is among the steps that are listed.
    pub(crate) fn has_table(&mut self) -> bool {
        self.controls().iter().any(|name| name.contains("table of"))
    }

    /// Links a cell to something in that list.
    pub(crate) fn link(&mut self, called: &str) {
        self.ask("slide.insert");
        self.pick(called);
        self.click("Insert");
        assert!(!self.has_dialog(), "{called} was inserted");
    }

    /// Clicks on the last place where this text is, for what has no name of its own.
    pub(crate) fn click_text(&mut self, text: &str) {
        let painted = self.frames.texts().iter();
        let places = painted.filter(|painted| painted.text == text);
        let last = places.max_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
        let at = last.map(|painted| painted.rect.center());
        self.click_at(at.unwrap_or_else(|| panic!("there is no {text:?}")));
    }

    /// Goes on until the report shows this. The value of a cell that was changed comes later.
    pub(crate) fn wait_for(&mut self, text: &str) {
        self.wait(text, |window| window.text().trim_end() == text);
    }

    pub(crate) fn click_at(&mut self, at: Pos2) {
        self.point_at(at);
        self.button(at, true, Modifiers::NONE);
        self.button(at, false, Modifiers::NONE);
        self.settle();
    }

    pub(crate) fn double_click_at(&mut self, at: Pos2) {
        self.point_at(at);
        // A click right before would be counted with these.
        for _ in 0..30 {
            self.step(Vec::new());
        }
        for pressed in [true, false, true, false] {
            self.button(at, pressed, Modifiers::NONE);
        }
        self.settle();
    }

    /// The main button of the mouse, without what comes of it later.
    pub(crate) fn button(&mut self, at: Pos2, pressed: bool, modifiers: Modifiers) {
        self.step(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        }]);
    }

    /// Where the cells are on the page.
    pub(crate) fn cells(&mut self) -> Vec<Rect> {
        self.settle();
        let Self { app, ctx, .. } = self;
        app.joint.rects(&mut app.word, ctx)
    }

    pub(crate) fn point_at(&mut self, at: Pos2) {
        self.step(vec![Event::PointerMoved(at)]);
        self.step(Vec::new());
    }

    pub(crate) fn press(&mut self, key: Key) {
        self.press_with(key, Modifiers::NONE);
    }

    pub(crate) fn press_with(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.step(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.settle();
    }

    /// Types a text where the caret is.
    pub(crate) fn write(&mut self, text: &str) {
        self.step(vec![Event::Text(text.to_owned())]);
        self.settle();
    }

    /// Puts another text in the only field of a dialog, or in the one that has the caret.
    pub(crate) fn write_over(&mut self, text: &str) {
        self.press_with(Key::A, Modifiers::COMMAND);
        self.press(Key::Delete);
        self.write(text);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if self.is_closed {
            return;
        }
        self.app.finish();
        // What is still open there is of threads that are about to end.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.settings).is_ok() || !self.settings.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub(crate) fn me() -> Actor {
    Actor {
        account: "maria".into(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

/// A project with one checklist: two text steps, a yes or no, and a table of two columns and three
/// rows.
pub(crate) struct Client {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(crate) path: PathBuf,
    pub(crate) text: String,
    pub(crate) other: String,
    pub(crate) table: String,
}

impl Client {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = create_project(dir.path(), "Client", &me()).unwrap().root;
        Self::of(dir, root)
    }

    /// Of the project or library that is at `root`.
    pub(crate) fn of(dir: tempfile::TempDir, root: PathBuf) -> Self {
        let path = create_checklist(&root, &docs_dir(&root), LIST, &me()).unwrap();
        let first = load_checklist(&path).unwrap();
        let group = first.groups[0].id.clone();
        let add = |code: &str, text: &str, kind| {
            let list = add_step(&path, Some(&group), &me()).unwrap();
            let id = list.groups[0].steps.last().unwrap().id.clone();
            update_step(&path, &id, code, text, kind, &me()).unwrap();
            id
        };
        let text = add("PLA-101", "Name of the client", AnswerType::Text);
        let other = add("PLA-102", "Έλεγχος ταμείου", AnswerType::Text);
        add("PLA-103", "Is it listed?", AnswerType::YesNo);
        let made = add_table_step(&path, None, 2, 3, &me()).unwrap();
        let table = made.groups.last().unwrap().steps.last().unwrap().id.clone();
        let client = Self {
            dir,
            root,
            path,
            text,
            other,
            table,
        };
        client.say(&client.text, "Alpha");
        client.say(&client.other, "Σωστό");
        client.write("A1", "Cash");
        client.write("B1", "2400");
        client.write("B2", "5%");
        client
    }

    pub(crate) fn list(&self) -> Checklist {
        load_checklist(&self.path).unwrap()
    }

    fn step(&self, id: &str) -> Step {
        self.list().step(id).unwrap().clone()
    }

    pub(crate) fn at(&self, place: &str) -> CellId {
        let grid = self.step(&self.table).grid(None).unwrap();
        let column = usize::from(place.as_bytes()[0] - b'A');
        let row: usize = place[1..].parse().unwrap();
        grid.rows[row - 1].cells[column].id.clone()
    }

    pub(crate) fn write(&self, place: &str, text: &str) {
        let edit = TableEdit::Write(vec![(self.at(place), text.to_owned())]);
        edit_table(&self.path, &self.table, &[edit], &me()).unwrap();
    }

    pub(crate) fn say(&self, step: &str, text: &str) {
        let patch = StepPatch {
            step_id: step.to_owned(),
            expected_revision: self.step(step).answer.revision,
            comment: String::new(),
            complete: false,
            value: Some(AnswerValue::Text(text.into())),
        };
        let done = save_answers(&self.path, &[patch], &me()).unwrap();
        assert!(matches!(done, SaveOutcome::Saved(..)), "{done:?}");
    }

    /// Where a report of the project would be.
    pub(crate) fn report(&self) -> PathBuf {
        docs_dir(&self.root).join("Letter.slidereport")
    }
}

/// What has the keys. Of a list it is the line that they are at, as for who hears the screen.
fn focused(tree: &AccessTree) -> NodeKey {
    let key = tree.focused_key();
    let mut nodes = tree.update().nodes.iter();
    let list = nodes.find(|(id, _)| id.0 == key.raw());
    let line = list.and_then(|(_, node)| node.active_descendant());
    line.map_or(key, |line| NodeKey::from_raw(line.0))
}

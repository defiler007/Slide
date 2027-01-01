// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Slide Reports: documents whose cells show what is in Slide's checklists.
//!
//! `slide-reports [files…]`. The word processor is WordCraft, whose own start this follows, without
//! its updates, agents and control channel. `first_theme.rs`, `gpu_limits.rs`, `gpu_memory.rs`,
//! `prefs.rs`, `region.rs` and `start_failure.rs` are WordCraft's: see `LICENSES`.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod brand;
mod commands;
mod dialogs;
mod doc_cells;
mod first_theme;
mod gpu_limits;
mod gpu_memory;
mod joint;
mod known;
mod looks;
mod network;
mod numbers;
mod opened;
mod prefs;
mod recent;
mod region;
mod running;
mod spoken;
mod start_failure;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod totals;

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use craft::color_ui::ui::ColorPickerDialog;
use craft::dialogs::service::{FilePanels, FileService};
use craft::host::target::{Backend, ShellInfo};
use craft::host::{Host, Wake};
use craft::platform::clipboard::{Clipboard, ClipboardImage, SystemClipboard};
use craft::platform::logs::{self, LogNames, crash};
use craft::platform::open::{DroppedFile, FileIntake, IntakeSender};
use craft::print::spool::Spool;
use craft::settings::SharedSettings;
use craft::ui::InstallSpec;
use craft::ui::dialog::{DialogResult, HostedUnsavedChangesDialog, StackDialog};
use craft::ui::runtime::windows::{WindowAction, WindowHost};
use craft::ui::shell::embed;
use craft::window::restore::{self, Store};
use craft::window::system::SystemWindows;
use reports_cells::{NumberStyle, ProjectRef, Report, Snapshot, may_read};
use wordcraft_doc::Rgb;
use wordcraft_engine::Session;
use wordcraft_engine::io::file_stamp;
use wordcraft_ui_egui::colors::{Palette, push_recent};
use wordcraft_ui_egui::prefs::Prefs;
use wordcraft_ui_egui::theme::Appearance;
use wordcraft_ui_egui::{Services, WordApp};

use brand::{About, NAME};
use commands::Ask;
use dialogs::{
    Bar, ChecksDialog, Chosen, Deed, InsertDialog, Made, NumbersDialog, Overwrite, OverwriteDialog,
    ProjectDialog, PropertiesDialog,
};
use joint::{Clicked, Joint};
use running::Running;

const APP_ID: &str = "slide.reports";
/// What is said of a cell that must stay as it is.
const LOCKED: &str = "This cell is locked. Unlock it in Cell Properties first.";

/// How long nobody has typed before a question comes by itself.
const QUIET: Duration = Duration::from_millis(1500);

struct App {
    word: WordApp,
    joint: Joint,
    /// The bar under the ribbon, which `word` shows in each of its windows.
    bar: Rc<RefCell<Bar>>,
    about: About,
    style: NumberStyle,
    panels: FilePanels,
    drops: IntakeSender,
    settings: SharedSettings<Prefs>,
    spool: Spool,
    /// None if another one runs that does not answer.
    running: Option<Running>,
    /// When the last key was pressed.
    typed: Option<Instant>,
}

/// What a dialog for a cell has to know of the rest of the report.
struct Around {
    /// Where the report is, and its project was last.
    near: Vec<PathBuf>,
    style: NumberStyle,
    /// The project that other cells are linked to.
    tied: Option<ProjectRef>,
}

impl App {
    fn open(&mut self, files: &[String]) {
        for file in files {
            if let Err(why) = self.word.open_from_platform(file, None) {
                self.word.report_open_failure(file, &why);
            }
        }
    }

    /// Opens the files that further starts of the program handed over, and comes to the front.
    fn further_starts(&mut self, ctx: &egui::Context) {
        // They would be lost with the window. The other program opens them if none is taken.
        if self.word.quit_requested || ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        let starts = self.running.as_ref().map(Running::take);
        for files in starts.into_iter().flatten() {
            self.open(&files);
            // It was started without any file, as for a new report.
            if files.is_empty()
                && !self.word.session.is_untouched_blank()
                && let Err(why) = self.word.run("file.new", serde_json::json!({}))
            {
                self.word.status_long(why);
            }
            // A new window comes to the front by itself, but only if the first is not minimized.
            WindowHost::of(ctx).act(self.word.active_viewport(), WindowAction::Focus);
        }
    }

    /// The dialogs and the bar are drawn by egui itself, which WordCraft tells nothing of the theme
    /// that is chosen in its settings.
    fn theme(&self, ctx: &egui::Context) {
        let theme = match self.word.ui.theme {
            Appearance::Light => egui::ThemePreference::Light,
            Appearance::Dark => egui::ThemePreference::Dark,
            Appearance::System => egui::ThemePreference::System,
        };
        let is_so = |options: &egui::Options| {
            options.theme_preference == theme && options.fallback_theme == egui::Theme::Light
        };
        if !ctx.options(is_so) {
            ctx.options_mut(|options| {
                options.theme_preference = theme;
                // As WordCraft does it where the system has none.
                options.fallback_theme = egui::Theme::Light;
            });
            ctx.request_repaint();
        }
    }

    /// Opens the dialogs that were asked for, and does what they were answered.
    fn cells(&mut self, ctx: &egui::Context) {
        // Its settings can put the ribbon back as WordCraft has it, which knows no such tab.
        if self.word.session.ribbon.ribbon_is_default()
            && let Err(why) = commands::add_tab(&mut self.word.session)
        {
            log::warn!("ribbon: {why}");
        }
        for ask in commands::asked() {
            if let Err(why) = self.ask(ctx, ask) {
                self.word.status_long(why);
            }
        }
        // Before it is drawn.
        self.about.step(&mut self.word);
        self.answered::<InsertDialog>();
        self.answered::<PropertiesDialog>();
        self.any_color();
        self.numbers();
        let how = self.word.dialog_host_mut().take::<OverwriteDialog>();
        if let Some(DialogResult::Ok(how)) = how {
            self.save(how);
        }
        let chosen = self.word.dialog_host_mut().take::<ProjectDialog>();
        if let Some(DialogResult::Ok(Some(chosen))) = chosen
            && let Err(why) = self.chosen(&chosen)
        {
            self.word.status_long(why);
        }
        let open = self.word.dialog_host_mut().get_mut::<ProjectDialog>();
        if let Some(chosen) = open.and_then(ProjectDialog::take_picked)
            && let Err(why) = self.chosen(&chosen)
            && let Some(dialog) = self.word.dialog_host_mut().get_mut::<ProjectDialog>()
        {
            dialog.say(why);
        }
    }

    /// Shows all colors when they are wanted for a condition of a cell, and takes the chosen one.
    fn any_color(&mut self) {
        let host = self.word.dialog_host_mut();
        let Some(dialog) = host.get_mut::<PropertiesDialog>() else {
            return;
        };
        if let Some(picker) = dialog.take_picker() {
            host.open(picker);
        } else if let Some(DialogResult::Ok(result)) = host.take::<ColorPickerDialog>()
            && let Some(dialog) = host.get_mut::<PropertiesDialog>()
            && let Some([r, g, b]) = dialog.picked(&result)
        {
            push_recent(&mut self.word.ui.recent_colors, &Rgb(r, g, b).hex());
        }
    }

    /// Does what was answered about the way in which numbers are written.
    fn numbers(&mut self) {
        let wanted = self.word.dialog_host_mut().take::<NumbersDialog>();
        if let Some(DialogResult::Ok(wanted)) = wanted {
            let before = self.joint.style();
            let params = serde_json::json!({"numbers": wanted});
            match self.word.run(commands::NUMBERS, params) {
                Ok(_) => {
                    self.joint.switched(&self.word.session.doc, before, wanted);
                    self.list_checks(wanted);
                }
                Err(why) => self.word.status_long(why),
            }
        }
        let place = self.word.dialog_host_mut().take::<ChecksDialog>();
        if let Some(DialogResult::Ok(Some(at))) = place
            && let Err(why) = self.word.run("caret.set", serde_json::json!({"pos": at}))
        {
            self.word.status_long(why);
        }
    }

    fn list_checks(&mut self, now: NumberStyle) {
        let (left, codes) = self.joint.to_check(&self.word.session.doc, &now);
        if !left.is_empty() || !codes.is_empty() {
            let dialog = ChecksDialog::new(now, left, codes);
            self.word.dialog_host_mut().open(dialog);
        }
    }

    /// Asks whether the report is to write numbers as its project does, once nothing else is asked
    /// and nobody types.
    fn ask_numbers(&mut self, ctx: &egui::Context) {
        let is_key = |event: &egui::Event| {
            use egui::Event::{Ime, Key, Paste, Text};
            matches!(event, Key { .. } | Text(_) | Paste(_) | Ime(_))
        };
        let window = self.word.active_viewport();
        if ctx.input_for(window, |input| input.events.iter().any(is_key)) {
            self.typed = Some(Instant::now());
        }
        let left = self
            .typed
            .and_then(|typed| QUIET.checked_sub(typed.elapsed()));
        self.joint.is_quiet = left.is_none();
        if let Some(left) = left {
            ctx.request_repaint_after(left);
        }
        if !self.word.dialog_host_mut().shows_modal()
            && let Some(dialog) = self.joint.ask_numbers(&mut self.word.session, false)
        {
            self.word.dialog_host_mut().open(dialog);
        }
    }

    /// Has the open dialog of the project say how the report is now.
    fn show_overview(&mut self) {
        if !self.word.dialog_host_mut().is_open::<ProjectDialog>() {
            return;
        }
        let overview = self.joint.overview(&self.word.session.doc);
        if let Some(dialog) = self.word.dialog_host_mut().get_mut::<ProjectDialog>() {
            dialog.set(overview);
        }
    }

    /// Does what was chosen of a cell that needs a look.
    fn chosen(&mut self, chosen: &Chosen) -> Result<(), String> {
        let gone = || "This cell is no longer in the text.".to_owned();
        let doc = &self.word.session.doc;
        let (command, params) = match chosen {
            Chosen::Switch => {
                if let Some(dialog) = self.joint.ask_numbers(&mut self.word.session, true) {
                    self.word.dialog_host_mut().open(dialog);
                }
                return Ok(());
            }
            Chosen::Check => {
                self.list_checks(self.joint.style());
                return Ok(());
            }
            // The command also scrolls there.
            Chosen::Go(id) => ("caret.set", doc_cells::to_go(doc, id).ok_or_else(gone)?),
            Chosen::GoTo(at) => ("caret.set", serde_json::json!({"pos": at})),
            Chosen::Relink { cell, lost, now } => {
                let mut report = doc_cells::report(doc)?;
                report.relink(cell, lost, now);
                let held = report.cell(cell).ok_or_else(gone)?;
                if held.locked {
                    return Err(LOCKED.into());
                }
                // What it shows then comes as each new value does.
                let text = doc_cells::text_of(doc, cell);
                (commands::PUT, doc_cells::to_put(held, None, text, false))
            }
            Chosen::Moved(project) | Chosen::Tie(project) => {
                let mut report = doc_cells::report(doc)?;
                report.project = Some(project.clone());
                (commands::TIE, serde_json::json!({"report": report}))
            }
            Chosen::Link(project) => {
                let source = Snapshot::read(&project.path).map_err(|why| {
                    format!("The project “{}” cannot be read now: {why}", project.name)
                })?;
                let (report, _) = doc_cells::report(doc)?.moved_to(project.clone(), &source);
                (commands::TIE, serde_json::json!({"report": report}))
            }
        };
        self.word.run(command, params).map(|_| ())
    }

    fn ask(&mut self, ctx: &egui::Context, ask: Ask) -> Result<(), String> {
        if ask == Ask::About {
            let which = serde_json::json!({"name": "about"});
            return self.word.run("ui.dialog", which).map(|_| ());
        }
        let session = &self.word.session;
        if let Ask::Overwrite(document) = ask {
            let path = session.path.as_ref().and_then(|path| path.file_name());
            if let Some(name) = path.filter(|_| session.document_id() == document) {
                let dialog = OverwriteDialog::new(name.to_string_lossy().into_owned());
                self.word.dialog_host_mut().open(dialog);
            }
            return Ok(());
        }
        let report = self.report()?;
        if ask == Ask::Project {
            let overview = self.joint.overview(&session.doc);
            let dialog = ProjectDialog::new(ctx, overview, session.path.clone());
            self.word.dialog_host_mut().open(dialog);
            return Ok(());
        }
        let is_at = matches!(ask, Ask::Edit | Ask::Formula | Ask::Properties);
        let held = is_at
            .then(|| doc_cells::at_caret(session))
            .flatten()
            .and_then(|id| report.cell(&id).cloned());
        let is_locked = held.as_ref().is_some_and(|cell| cell.locked);
        if is_at && held.is_none() {
            return Err("This cell has no source.".into());
        }
        if matches!(ask, Ask::Edit | Ask::Formula) && is_locked {
            return Err(LOCKED.into());
        }
        if ask == Ask::Formula {
            self.bar.borrow_mut().go_to();
            return Ok(());
        }
        let id = held.as_ref().map(|cell| cell.id.as_str());
        let Around { near, style, tied } = self.around(&report, id);
        if let Some(id) = id.filter(|_| ask == Ask::Properties) {
            let palette = Palette::of(&self.word);
            let report = report.clone();
            let dialog =
                PropertiesDialog::new(ctx, report, id, tied.as_ref(), &near, style, palette);
            let dialog = dialog.ok_or("This cell cannot be changed.")?;
            self.word.dialog_host_mut().open(dialog);
            return Ok(());
        }
        let dialog = InsertDialog::new(ctx, report, id, tied.as_ref(), &near, style);
        let dialog = dialog.ok_or("This cell cannot be edited.")?;
        self.word.dialog_host_mut().open(dialog);
        Ok(())
    }

    /// The cells of the document in use.
    fn report(&self) -> Result<Report, String> {
        let doc = &self.word.session.doc;
        let mut report = doc_cells::report(doc)?;
        report.order = Some(doc_cells::order(doc, &report));
        if let Some(tags) = self.joint.tags() {
            report.tags = tags.to_vec();
        }
        Ok(report)
    }

    /// What a dialog for the cell `id` has to know of the rest.
    fn around(&self, report: &Report, id: Option<&str>) -> Around {
        let session = &self.word.session;
        let mut near: Vec<PathBuf> = session.path.iter().cloned().collect();
        if let Some(project) = &report.project
            && may_read(&project.path, &near, &network::shares())
        {
            near.push(project.path.clone());
        }
        Around {
            near,
            style: report.style(&self.style),
            tied: doc_cells::tied(&session.doc, report, id).cloned(),
        }
    }

    /// Does what the bar under the ribbon was used for.
    fn bar(&mut self, ctx: &egui::Context) {
        let deed = self.bar.borrow_mut().step(ctx, &self.word.session);
        let done = match deed {
            None => return,
            Some(Deed::Begin(id)) => {
                let editor = self.report().and_then(|report| {
                    let Around { near, style, tied } = self.around(&report, Some(&id));
                    Bar::editor(ctx, report, &id, tied.as_ref(), &near, style)
                        .ok_or_else(|| "this cell is not there".to_owned())
                });
                self.bar.borrow_mut().begin(ctx, editor);
                Ok(())
            }
            Some(Deed::Open(typed)) => self.ask(ctx, Ask::Edit).map(|()| {
                let host = self.word.dialog_host_mut();
                if let Some(typed) = typed
                    && let Some(dialog) = host.get_mut::<InsertDialog>()
                {
                    dialog.type_over(typed);
                }
            }),
            Some(Deed::Put(made, goes_to_page)) => {
                if goes_to_page {
                    self.word.canvas.focus_page(ctx);
                }
                self.put(&made)
            }
            Some(Deed::Leave) => {
                self.word.canvas.focus_page(ctx);
                Ok(())
            }
            Some(Deed::Say(why)) => Err(why),
        };
        if let Err(why) = done {
            self.word.status_long(why);
        }
        ctx.request_repaint();
    }

    /// Selects a cell that was clicked, and opens its dialog at the second click.
    fn click(&mut self, ctx: &egui::Context) {
        let Some(Clicked::Twice { is_locked }) = self.joint.click(&mut self.word, ctx) else {
            return;
        };
        // What can be changed of a locked one is there, and that it is locked.
        let command = if is_locked {
            commands::PROPERTIES
        } else {
            commands::EDIT
        };
        if let Err(why) = self.word.run(command, serde_json::json!({})) {
            self.word.status_long(why);
        }
        ctx.request_repaint();
    }

    /// Saves a document whose file another program changed, as it was answered.
    fn save(&mut self, how: Overwrite) {
        // The window may be closing, and then WordCraft's question is still open below this one.
        let host = self.word.dialog_host_mut();
        let is_closing = host.is_open::<HostedUnsavedChangesDialog>();
        let answer = |answer| ("ui.saveChanges", serde_json::json!({"answer": answer}));
        let (command, params) = match how {
            Overwrite::SaveAs => {
                if is_closing {
                    let (command, params) = answer("cancel");
                    let _ = self.word.run(command, params);
                }
                self.word.save_as_dialog();
                return;
            }
            Overwrite::Yes if is_closing => answer("save"),
            Overwrite::Yes => ("file.save", serde_json::json!({})),
        };
        let session = &mut self.word.session;
        session.disk_stamp = session.path.as_deref().and_then(file_stamp);
        // What goes wrong is said by WordCraft.
        let saved = self.word.run(command, params);
        // The File page waits there for a place to save in, as if the question was not answered.
        if !is_closing && saved.is_ok_and(|saved| saved["saved"] == true) {
            self.word.ui.backstage = false;
        }
    }

    fn answered<D: StackDialog<Result = Option<Made>>>(&mut self) {
        let answer = self.word.dialog_host_mut().take::<D>();
        if let Some(DialogResult::Ok(Some(made))) = answer
            && let Err(why) = self.put(&made)
        {
            self.word.status_long(why);
        }
    }

    /// Puts a cell in the report, or changes it there.
    fn put(&mut self, made: &Made) -> Result<(), String> {
        // A dialog only stops its own window, and the report may be in another too.
        if let Some(before) = &made.before
            && !doc_cells::is_unchanged(&self.word.session.doc, before)
        {
            return Err("This cell was changed meanwhile. Open it again to change it.".into());
        }
        let project = made.project.as_ref();
        let params = doc_cells::to_put(&made.cell, project, &made.text, made.is_new);
        let params = doc_cells::with_named(params, &made.tags, &made.places);
        self.word.run(commands::PUT, params).map(|_| ())
    }

    fn finish(&mut self) {
        self.running = None;
        // What is being printed goes to the printer first.
        self.spool.shutdown();
        self.word.session.finish_recovery();
        if let Err(why) = self.settings.lock().flush() {
            log::warn!("preferences: {why}");
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let files = dropped_files(raw);
        if !files.is_empty() {
            self.drops.dropped(files);
        }
        embed::before_input(ctx, |out| self.word.frame_input(out));
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.word.logic(ctx);
        self.theme(ctx);
        self.cells(ctx);
        self.joint.step(&mut self.word);
        self.ask_numbers(ctx);
        self.show_overview();
        self.panels
            .pump_with(self.word.dialog_host_mut(), Some(&*frame));
        if self.word.quit_requested && !self.word.printing.busy() {
            WindowHost::of(ctx).act(egui::ViewportId::ROOT, WindowAction::Close);
        }
        brand::name_windows(ctx);
        embed::logic(ctx, || self.word.close_decision());
        self.further_starts(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        embed::before_ui(ui.ctx(), frame);
        self.word.ui(ui);
        self.click(ui.ctx());
        self.bar(ui.ctx());
        self.joint.mark(&mut self.word, ui);
        self.joint.tell(&self.word, ui.ctx());
        self.word.show_print_properties(ui.ctx());
        self.panels
            .pump_with(self.word.dialog_host_mut(), Some(&*frame));
    }

    fn on_exit(&mut self) {
        self.finish();
    }
}

/// Files dropped on a further window, which `raw_input_hook` does not tell of.
struct ChildWindows(IntakeSender);

impl eframe::ViewportHooks for ChildWindows {
    fn raw_input(&self, _: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport_id != egui::ViewportId::ROOT && !raw.dropped_files.is_empty() {
            self.0.dropped(dropped_files(raw));
            raw.dropped_files.clear();
        }
    }
}

fn dropped_files(raw: &egui::RawInput) -> Vec<DroppedFile> {
    let files = raw.dropped_files.iter().map(|file| {
        let path = file.path().to_path_buf();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        DroppedFile {
            name: name.into_owned(),
            path: Some(path),
            bytes: None,
            handle: None,
        }
    });
    files.collect()
}

fn decode_png(bytes: &[u8]) -> Option<ClipboardImage> {
    let rgba = wordcraft_geom::picture::decode_memory(bytes)
        .ok()?
        .to_rgba8();
    Some(ClipboardImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

fn services(spool: Spool, intake: FileIntake) -> Services {
    Services {
        print: Some(spool),
        #[cfg(any(windows, unix))]
        print_papers: Some(wordcraft_ui_egui::native_print_papers),
        #[cfg(windows)]
        print_properties: Some(Box::new(|job, ctx, viewport| {
            let owner = WindowHost::of(ctx)
                .native_window_handle(viewport)
                .ok_or("the print window has no native owner")?;
            craft::print::driver_settings_dialog(job, Some(owner.get()))
                .map_err(|why| why.to_string())
        })),
        templates_dir: wordcraft_control_key::settings_dir().map(|dir| dir.join("Templates")),
        intake: Some(intake),
        ..Services::default()
    }
}

/// Its own folder, so that nothing of an installed WordCraft is read or changed.
/// `SLIDE_REPORTS_DIR` names another, for tests.
fn choose_settings_dir() -> Result<(), String> {
    let dir = settings_dir(|name| std::env::var_os(name));
    wordcraft_control_key::use_settings_dir(dir.ok_or("there is no folder for settings")?)
}

/// The folder for settings, by what the variables of the system are.
fn settings_dir(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let path = |name| var(name).map(PathBuf::from);
    if let Some(named) = path("SLIDE_REPORTS_DIR") {
        return Some(named);
    }
    Some(settings_base(var)?.join(NAME))
}

/// The folder in which each program has its own one for settings.
fn settings_base(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let path = |name| var(name).map(PathBuf::from);
    if cfg!(windows) {
        path("APPDATA")
    } else {
        path("XDG_CONFIG_HOME").or_else(|| Some(path("HOME")?.join(".config")))
    }
}

/// The files named on the command line. One whose name is no text is not found, which is said, while
/// `std::env::args` would stop the program.
fn files(args: impl Iterator<Item = OsString>) -> Vec<String> {
    args.skip(1)
        .map(|file| file.to_string_lossy().into_owned())
        .collect()
}

/// What wakes the window, once there is one.
fn waker(ctx: &Arc<OnceLock<egui::Context>>) -> impl Fn() + Clone + Send + Sync + 'static {
    let ctx = Arc::clone(ctx);
    move || {
        if let Some(ctx) = ctx.get() {
            ctx.request_repaint();
        }
    }
}

fn main() -> eframe::Result {
    // Printing starts this program once more, for that job alone.
    #[cfg(windows)]
    if let Some(code) = craft::print::spool::isolated::helper_main() {
        std::process::exit(code);
    }
    if let Err(why) = choose_settings_dir() {
        let mut out = std::io::stderr();
        let _ = std::io::Write::write_fmt(&mut out, format_args!("{NAME}: {why}\n"));
        std::process::exit(2);
    }
    let logger = logs::install(LogNames::new("slide-reports"));
    let logs_dir = wordcraft_control_key::settings_dir().map(|dir| dir.join("logs"));
    if let (Some(logger), Some(dir)) = (logger, &logs_dir)
        && let Err(why) = logger.attach_dir(dir)
    {
        log::warn!("no log file: {why}");
    }
    crash::install(NAME, brand::VERSION, logs_dir);
    let files = files(std::env::args_os());
    let window = Arc::new(OnceLock::new());
    let running = wordcraft_control_key::settings_dir().and_then(|dir| {
        let running = Running::new(&dir, waker(&window)).unwrap_or_else(|why| {
            log::warn!("further starts will not find this one: {why}");
            None
        });
        if running.is_none() && running::hand_over(&dir, &files) {
            std::process::exit(0);
        }
        running
    });
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(NAME)
            .with_app_id(APP_ID)
            .with_inner_size([1440., 920.])
            .with_min_inner_size(wordcraft_ui_egui::window_geometry::MIN_SIZE)
            .with_drag_and_drop(true),
        ..eframe::NativeOptions::default()
    };
    if let Some(icon) = brand::icon() {
        options.viewport = options.viewport.with_icon(icon);
    }
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        craft::gpu::configure(setup);
        gpu_limits::keep_within_adapter(setup);
        #[cfg(any(windows, target_os = "macos"))]
        gpu_memory::configure_memory_hints(setup);
    }
    let has_font_dir = prefs::load_user_fonts();
    let settings_dir = wordcraft_control_key::settings_dir();
    let mut placement = settings_dir.map_or_else(Store::in_memory, |dir| {
        Store::at(&dir.join(restore::FILE_NAME))
    });
    let (settings, report) = prefs::open(true, &mut placement);
    if report.has_problems() {
        log::warn!("preferences: {report:?}");
    }
    let system_theme = {
        let follows = settings.lock().get().theme == Appearance::System;
        first_theme::FirstTheme::start(follows, waker(&window))
    };
    let (intake, sender) = FileIntake::new(Wake::new(waker(&window)));
    let drops = intake.sender();
    drop(sender);
    options.viewport_hooks = Some(Arc::new(ChildWindows(drops.clone())));
    let start = Start {
        window,
        settings,
        placement,
        system_theme,
        intake,
        drops,
        files,
        has_font_dir,
        // WordCraft knows the region, but not what the person changed in its settings.
        style: NumberStyle::of_system(),
        region: region::system(),
        running,
    };
    let result = eframe::run_native(NAME, options, Box::new(|cc| Ok(Box::new(start.run(cc)?))));
    if let Err(why) = &result {
        start_failure::report(why);
    }
    result
}

/// What there is before the window.
struct Start {
    window: Arc<OnceLock<egui::Context>>,
    settings: SharedSettings<Prefs>,
    placement: Store,
    system_theme: first_theme::FirstTheme,
    intake: FileIntake,
    drops: IntakeSender,
    files: Vec<String>,
    has_font_dir: bool,
    region: wordcraft_engine::Region,
    style: NumberStyle,
    running: Option<Running>,
}

impl Start {
    fn run(self, cc: &eframe::CreationContext<'_>) -> Result<App, String> {
        let ctx = cc.egui_ctx.clone();
        let _ = self.window.set(ctx.clone());
        let settings = self.settings;
        let lang = wordcraft_ui_egui::i18n::Lang::from_pref(&settings.lock().get().language);
        let (file_service, panels) = FileService::new(Wake::new(waker(&self.window)));
        let host = Arc::new(
            Host::builder(wordcraft_ui_egui::APP)
                .i18n(wordcraft_ui_egui::i18n::catalogs())
                .files(Arc::new(file_service))
                .settings(Arc::new(settings.clone()))
                .lang(lang.craft_lang())
                .build(),
        );
        // The first window is this program's own, not one more beside a hidden one as WordCraft has
        // it: only on that can the cells be marked.
        let spec = InstallSpec::new(
            ShellInfo::current().backend(Backend::from_env()),
            Arc::new(SystemWindows),
        )
        .app_id(APP_ID)
        .system(self.system_theme.into_reader())
        .clipboard(Clipboard::new(SystemClipboard::new().decoder(decode_png)))
        .placement(Arc::new(Mutex::new(self.placement)));
        embed::install(&ctx, spec, &wordcraft_ui_egui::ui_fonts(lang))
            .map_err(|why| format!("the window cannot be set up: {why}"))?;
        let mut session = Session::new(wordcraft_engine::doc::Document::new());
        session.system_region = self.region;
        session.normal_store = prefs::normal_store();
        // Before the settings, which drop what no command is known for from the ribbon.
        commands::add_to(&mut session);
        if let Some(path) = prefs::user_dict_path() {
            prefs::load_user_dictionary(&mut session, &settings, path);
        }
        let spool = Spool::new(host.jobs_shared().clone());
        let mut services = services(spool.clone(), self.intake);
        if self.has_font_dir {
            let catalog = craft::font_manager::Catalog::global().clone();
            let refresh = prefs::user_font_refresh(catalog, waker(&self.window));
            services.refresh_user_fonts = Some(refresh);
        }
        let mut app = WordApp::new(session, services)
            .with_host(host)
            .with_settings(settings.clone());
        if let Some(state) = &cc.wgpu_render_state {
            // Without a graphics card, animations would take the processor's time.
            let kind = state.adapter.get_info().device_type;
            app.set_software_drawing(kind == eframe::wgpu::DeviceType::Cpu);
        }
        // Its updates would put WordCraft in the place of this program.
        app.disable_self_update();
        // An empty name is someone's choice.
        if app.session.author == "WordCraft User" {
            app.session.author = brand::person();
        }
        match commands::add_tab(&mut app.session) {
            // The button of WordCraft's community, who know nothing of this program. The options
            // can bring it back.
            Ok(true) => app.ui.show_discord = false,
            Ok(false) => {}
            Err(why) => log::warn!("ribbon: {why}"),
        }
        if let Some(dir) = wordcraft_control_key::settings_dir() {
            // For checking the spelling in other languages. One is only fetched when asked for.
            wordcraft_engine::packs::use_font_store_in(dir.join("FontStore"), true);
        }
        let doc = app.session.normal_document();
        app.replace_startup_document(doc);
        if let Some(dir) = wordcraft_control_key::settings_dir() {
            let wake = Arc::new(waker(&self.window));
            if let Err(why) = app.session.enable_recovery(dir.join("recovery"), wake) {
                log::warn!("recovery: {why}");
            }
        }
        network::load();
        recent::load();
        let joint = Joint::new(&ctx, self.style);
        let bar = Rc::new(RefCell::new(Bar::new(self.style)));
        let of_window = Rc::clone(&bar);
        app.under_ribbon = Some(Rc::new(move |ui, app| of_window.borrow_mut().show(ui, app)));
        let mut app = App {
            word: app,
            joint,
            bar,
            about: About::default(),
            style: self.style,
            panels,
            drops: self.drops,
            settings,
            spool,
            running: self.running,
            typed: None,
        };
        app.open(&self.files);
        Ok(app)
    }
}

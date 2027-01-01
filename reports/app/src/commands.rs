// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The commands of Slide Reports, and their tab in the ribbon.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use serde_json::Value;
use wordcraft_engine::io::file_stamp;
use wordcraft_engine::{CmdError, CmdResult, CommandSpec, Registry, Session};

use crate::{doc_cells, numbers, totals};

/// Adds or changes a cell.
pub(crate) const PUT: &str = "slide.putCell";
/// Ties the report to its project in another place, or to another project.
pub(crate) const TIE: &str = "slide.tie";
/// Has the report write numbers and dates in another way.
pub(crate) const NUMBERS: &str = "slide.numbers";
const INSERT: &str = "slide.insert";
pub(crate) const EDIT: &str = "slide.edit";
pub(crate) const PROPERTIES: &str = "slide.properties";
/// Not `slide.formula`, which a tab from an earlier version may still have for something else.
const FORMULA_BAR: &str = "slide.formulaBar";
const PROJECT: &str = "slide.project";
const ABOUT: &str = "slide.about";
const SET_CODE: &str = "fields.setCode";
const TOGGLE_CODE: &str = "fields.toggleCode";
const SAVE: &str = "file.save";
const SAVE_AS: &str = "file.saveAs";
const TAB: &str = "Slide";
/// The groups of the tab, with one command each: `WordCraft` stacks two or three as high as the whole
/// ribbon, and then only the first is seen.
const GROUPS: [(&str, &str); 5] = [
    ("Project", PROJECT),
    ("Insert", INSERT),
    ("Cell", EDIT),
    ("Properties", PROPERTIES),
    (HELP, ABOUT),
];
const HELP: &str = "Help";
/// The groups that a tab from an earlier version has in the place of the one with the insert button.
const OLD_GROUPS: [&str; 2] = ["Link", "Formula"];
/// What the command says without a project.
const NO_PROJECT: &str = "No project yet";
/// The longest name of a project that fits in the ribbon.
const NAME_LENGTH: usize = 28;

/// What was asked for that needs a dialog. Commands are plain functions, so it waits here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// A new cell.
    Insert,
    /// The cell at the caret.
    Edit,
    /// The cell at the caret, in the bar under the ribbon.
    Formula,
    /// How the cell at the caret looks and behaves.
    Properties,
    /// The project of the report.
    Project,
    /// What this program is.
    About,
    /// Whether to save this document over a file that another program changed.
    Overwrite(u64),
}

static ASKED: Mutex<Vec<Ask>> = Mutex::new(Vec::new());

#[expect(clippy::unnecessary_wraps, reason = "it is what commands return")]
fn ask(what: Ask) -> CmdResult {
    ASKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(what);
    Ok(Value::Null)
}

/// Takes what was asked for since the last time.
pub(crate) fn asked() -> Vec<Ask> {
    std::mem::take(&mut *ASKED.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Saves the document as WordCraft does, but asks first if another program changed its file since
/// it was opened or saved here. WordCraft only looks at that when it saves by itself.
fn save(session: &mut Session, params: &Value) -> CmdResult {
    static OWN: LazyLock<Option<Run>> = LazyLock::new(|| own(SAVE));
    // Who names a file was asked about it when it was chosen.
    let is_own = params.get("path").is_none() && params["ifUnchanged"] != true;
    if let Some(path) = session.path.as_ref().filter(|_| is_own)
        && let there @ Some(_) = file_stamp(path)
        && there != session.disk_stamp
    {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let why =
            format!("“{name}” was changed by another program after it was opened or saved here");
        ask(Ask::Overwrite(session.document_id()))?;
        return Err(CmdError::Failed(why));
    }
    save_with(*OWN, session, params)
}

fn save_as(session: &mut Session, params: &Value) -> CmdResult {
    static OWN: LazyLock<Option<Run>> = LazyLock::new(|| own(SAVE_AS));
    save_with(*OWN, session, params)
}

pub(crate) type Run = fn(&mut Session, &Value) -> CmdResult;

/// WordCraft's own command of this name.
pub(crate) fn own(id: &str) -> Option<Run> {
    Some(wordcraft_engine::cmd::registry().get(id)?.run)
}

/// Saves with WordCraft's own command. That takes a document for saved in the types it knows and
/// in the file it has. A report's type is none of those, so it has the new file from the start.
fn save_with(own: Option<Run>, session: &mut Session, params: &Value) -> CmdResult {
    let own = own.ok_or_else(|| CmdError::Failed("this program cannot save".into()))?;
    let to = params["path"].as_str().map(Path::new);
    numbers::note(session, to);
    let is_new = |path: &PathBuf| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("slidereport"))
            && session.path.as_ref() != Some(path)
            && params["copy"] != true
            && params["ifUnchanged"] != true
    };
    let named = params["path"].as_str().map(PathBuf::from);
    let Some(path) = named.filter(is_new) else {
        return own(session, params);
    };
    let before = session.path.replace(path);
    let saved = own(session, params);
    if saved.is_err() {
        session.path = before;
    }
    saved
}

fn no_cell(session: &Session) -> Option<&'static str> {
    let none = doc_cells::at_caret(session).is_none();
    none.then_some("Put the caret beside a Slide cell first")
}

/// The code of a cell is how the report finds it: with another it would be a plain text for good.
fn is_cell(session: &Session) -> Option<&'static str> {
    let mut fields = wordcraft_engine::cmd::fields::selected(session).into_iter();
    let is_cell = fields.any(|field| {
        let para = session.doc.para_at(&field.at);
        let object = para.and_then(|para| para.object_at(field.at.off));
        object.is_some_and(|object| doc_cells::cell_of(object).is_some())
    });
    is_cell.then_some("This is a Slide cell: use Edit Cell on the Slide tab")
}

/// The document that the name on the command is of. All windows have the same commands.
static NAMED: AtomicU64 = AtomicU64::new(0);

fn is_other(session: &Session) -> Option<&'static str> {
    let named = NAMED.load(Ordering::Relaxed);
    let other = named != 0 && named != session.document_id();
    other.then_some("Click in this window to see its project")
}

/// Names the project of the open document on the tab.
pub(crate) fn name_project(session: &mut Session, name: Option<&str>) {
    NAMED.store(session.document_id(), Ordering::Relaxed);
    let label = name.map_or(NO_PROJECT, label_of);
    if session
        .registry
        .get(PROJECT)
        .is_none_or(|held| held.label == label)
    {
        return;
    }
    let mut all = session.registry.all().to_vec();
    for command in all.iter_mut().filter(|command| command.id == PROJECT) {
        command.label = label;
    }
    session.registry = Arc::new(Registry::new(all));
}

/// The name of a project as a label, which has to last. Each name is kept once.
fn label_of(name: &str) -> &'static str {
    static HELD: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let name = name.trim();
    let mut label: String = name.chars().take(NAME_LENGTH).collect();
    if label.len() < name.len() {
        label.push('…');
    }
    if label.is_empty() {
        return "Project";
    }
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(held) = held.iter().find(|held| **held == label) {
        return held;
    }
    let label = &*label.leak();
    held.push(label);
    label
}

/// Adds the commands to those of the word processor.
pub(crate) fn add_to(session: &mut Session) {
    let place = "Slide › Cells";
    let mut all = session.registry.all().to_vec();
    for command in &mut all {
        match command.id {
            SAVE => command.run = save,
            SAVE_AS => command.run = save_as,
            // They are always there otherwise.
            SET_CODE | TOGGLE_CODE => command.enabled = is_cell,
            totals::INSERT => command.run = totals::insert,
            totals::UPDATE => command.run = totals::update,
            _ => {}
        }
    }
    all.extend([
        CommandSpec::new(PUT, "Slide Cell", place, doc_cells::put),
        CommandSpec::new(TIE, "Project of the Slide Cells", place, doc_cells::tie),
        CommandSpec::new(
            NUMBERS,
            "Number Format of the Report",
            place,
            numbers::switch,
        ),
        CommandSpec::new(INSERT, "Insert Slide Cell", place, |_, _| ask(Ask::Insert)).pure(),
        CommandSpec::new(EDIT, "Edit Cell", place, |_, _| ask(Ask::Edit))
            .pure()
            .when(no_cell),
        // The key for it in a spreadsheet.
        CommandSpec::new(FORMULA_BAR, "Edit in the Formula Bar", place, |_, _| {
            ask(Ask::Formula)
        })
        .key("F2")
        .pure()
        .when(no_cell),
        CommandSpec::new(PROPERTIES, "Cell Properties", place, |_, _| {
            ask(Ask::Properties)
        })
        .pure()
        .when(no_cell),
        CommandSpec::new(PROJECT, NO_PROJECT, place, |_, _| ask(Ask::Project))
            .pure()
            .when(is_other),
        CommandSpec::new(ABOUT, "About Slide Reports", place, |_, _| ask(Ask::About)).pure(),
    ]);
    session.registry = Arc::new(Registry::new(all));
}

/// Adds the tab, unless it is there from the last time. Whether it is new.
pub(crate) fn add_tab(session: &mut Session) -> Result<bool, String> {
    let registry = Arc::clone(&session.registry);
    let ribbon = &mut session.ribbon;
    let tabs = ribbon.tabs().into_owned();
    let held = tabs.iter().find(|tab| tab.custom && tab.name == TAB);
    let is_new = held.is_none_or(|tab| tab.groups.iter().all(|group| group.name != HELP));
    if is_new {
        // It has WordCraft's updates and community. What else is there is on this tab. Who wants
        // it back finds it among the tabs of the ribbon.
        ribbon.set_hidden("Help", true)?;
    }
    let tab = match held {
        Some(tab) => tab.name.clone(),
        None => ribbon.new_tab(Some(TAB), Some("Home"))?,
    };
    let is_known = |id: &String| registry.get(id).is_some();
    let groups = tabs.iter().find(|held| held.name == tab).into_iter();
    for group in groups.flat_map(|held| &held.groups) {
        // One that someone put another command in stays.
        if OLD_GROUPS.contains(&group.name.as_str()) && !group.commands.iter().any(is_known) {
            ribbon.remove(&tab, Some(&group.name), None)?;
        }
    }
    for (wanted, (group, id)) in GROUPS.into_iter().enumerate() {
        let tabs = ribbon.tabs().into_owned();
        let Some(entry) = tabs.iter().find(|held| held.name == tab) else {
            return Err("the tab is gone".into());
        };
        if !entry.groups.iter().any(|held| held.name == group) {
            // A new tab comes with an empty group.
            let empty = entry.groups.iter().find(|held| held.commands.is_empty());
            match empty {
                Some(empty) => ribbon.rename(&tab, Some(&empty.name), group)?,
                None => ribbon.new_group(&tab, Some(group))?,
            };
            // A tab from an earlier version gets it where it belongs.
            let tabs = ribbon.tabs().into_owned();
            let entry = tabs.iter().find(|held| held.name == tab);
            let at = entry
                .and_then(|entry| entry.groups.iter().position(|held| held.name == group))
                .unwrap_or(wanted);
            let by = |index: usize| i64::try_from(index).unwrap_or_default();
            ribbon.move_by(&tab, Some(group), None, by(wanted) - by(at))?;
        }
        ribbon.add(&registry, &tab, group, id, None)?;
    }
    Ok(is_new)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;

    #[test]
    fn the_tab_is_added_once() {
        let mut session = Session::new(wordcraft_doc::Document::new());
        add_to(&mut session);
        assert!(add_tab(&mut session).unwrap());
        let hidden = |session: &Session| {
            let tabs = session.ribbon.tabs();
            tabs.iter().find(|tab| tab.name == "Help").unwrap().hidden
        };
        assert!(hidden(&session));
        // Who shows WordCraft's tab again keeps it.
        session.ribbon.set_hidden("Help", false).unwrap();
        let once = session.ribbon.tabs().into_owned();
        assert!(!add_tab(&mut session).unwrap());
        assert!(!hidden(&session));
        assert_eq!(session.ribbon.tabs().into_owned(), once);
        let tab = once.iter().find(|tab| tab.name == TAB).unwrap();
        let groups = tab
            .groups
            .iter()
            .map(|group| (group.name.as_str(), group.commands.join(" ")));
        let wanted = GROUPS.map(|(group, id)| (group, id.to_owned()));
        assert_eq!(groups.collect::<Vec<_>>(), wanted);
        // One from before some of the groups were there gets those, and nothing else.
        session
            .ribbon
            .remove(TAB, Some("Project"), None)
            .and_then(|()| session.ribbon.remove(TAB, Some("Properties"), None))
            .unwrap();
        assert!(!add_tab(&mut session).unwrap());
        assert!(!hidden(&session));
        assert_eq!(session.ribbon.tabs().into_owned(), once);
        // One with the two buttons that the insert button came for gets that one in their place.
        let specs = ["slide.link", "slide.formula"];
        let old = specs.map(|id| CommandSpec::new(id, "Old", "Slide", |_, _| ask(Ask::Edit)));
        let old = Registry::new(old.to_vec());
        session.ribbon.remove(TAB, Some("Insert"), None).unwrap();
        for (group, id) in OLD_GROUPS.into_iter().zip(specs) {
            session.ribbon.new_group(TAB, Some(group)).unwrap();
            session.ribbon.add(&old, TAB, group, id, None).unwrap();
        }
        assert!(!add_tab(&mut session).unwrap());
        assert_eq!(session.ribbon.tabs().into_owned(), once);
        session.run(INSERT, &serde_json::json!({})).unwrap();
        assert_eq!(asked(), [Ask::Insert]);
        assert!(session.run(EDIT, &serde_json::json!({})).is_err());
        assert!(session.run(PROPERTIES, &serde_json::json!({})).is_err());
    }

    #[test]
    fn each_command_of_the_tab_has_an_icon_of_its_own() {
        use craft::ui::primitives::IconSource;
        use wordcraft_ui_egui::icons::{WORDCRAFT_ICONS, for_command};
        let mut session = Session::new(wordcraft_doc::Document::new());
        add_to(&mut session);
        add_tab(&mut session).unwrap();
        let tabs = session.ribbon.tabs();
        let tab = tabs.iter().find(|tab| tab.name == TAB).unwrap();
        let mut seen = Vec::new();
        for id in tab.groups.iter().flat_map(|group| &group.commands) {
            let IconSource::Svg(icon) = for_command(id).source else {
                panic!("{id} has letters for an icon");
            };
            // One that is not there is drawn as an empty tile.
            let name = icon.name().to_owned();
            let mut all = WORDCRAFT_ICONS.icons.iter();
            assert!(all.any(|(held, _)| *held == name), "{id}: {name}");
            assert!(!seen.contains(&name), "{id}: {name}");
            seen.push(name);
        }
        assert_eq!(seen.len(), GROUPS.len());
    }

    #[test]
    fn the_tab_names_the_project() {
        let mut session = Session::new(wordcraft_doc::Document::new());
        add_to(&mut session);
        let label = |session: &Session| session.registry.get(PROJECT).unwrap().label;
        assert_eq!(label(&session), NO_PROJECT);
        name_project(&mut session, Some("Client 4"));
        assert_eq!(label(&session), "Client 4");
        let registry = Arc::clone(&session.registry);
        name_project(&mut session, Some("Client 4"));
        assert!(Arc::ptr_eq(&registry, &session.registry), "nothing is new");
        name_project(&mut session, Some(&"Ω".repeat(40)));
        assert_eq!(label(&session), "Ω".repeat(NAME_LENGTH) + "…");
        name_project(&mut session, None);
        assert_eq!(label(&session), NO_PROJECT);
    }
}

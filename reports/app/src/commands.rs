// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The commands of Slide Reports, and their tab in the ribbon.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use serde_json::Value;
use wordcraft_engine::io::file_stamp;
use wordcraft_engine::{CmdError, CmdResult, CommandSpec, Registry, Session};

use crate::doc_cells;

/// Adds or changes a cell.
pub(crate) const PUT: &str = "slide.putCell";
const LINK: &str = "slide.link";
const FORMULA: &str = "slide.formula";
const EDIT: &str = "slide.edit";
const PROPERTIES: &str = "slide.properties";
const PROJECT: &str = "slide.project";
const ABOUT: &str = "slide.about";
const SAVE: &str = "file.save";
const TAB: &str = "Slide";
/// The groups of the tab, with one command each: `WordCraft` stacks two or three as high as the whole
/// ribbon, and then only the first is seen.
const GROUPS: [(&str, &str); 6] = [
    ("Project", PROJECT),
    ("Link", LINK),
    ("Formula", FORMULA),
    ("Cell", EDIT),
    ("Properties", PROPERTIES),
    (HELP, ABOUT),
];
const HELP: &str = "Help";
/// What the command says without a project.
const NO_PROJECT: &str = "No project yet";
/// The longest name of a project that fits in the ribbon.
const NAME_LENGTH: usize = 28;

/// What was asked for that needs a dialog. Commands are plain functions, so it waits here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// A new link.
    Link,
    /// A new formula.
    Formula,
    /// The cell at the caret.
    Edit,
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
    type Save = fn(&mut Session, &Value) -> CmdResult;
    static OWN: LazyLock<Option<Save>> =
        LazyLock::new(|| Some(wordcraft_engine::cmd::registry().get(SAVE)?.run));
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
    let own = OWN.ok_or_else(|| CmdError::Failed("this program cannot save".into()))?;
    own(session, params)
}

fn no_cell(session: &Session) -> Option<&'static str> {
    let none = doc_cells::at_caret(session).is_none();
    none.then_some("Put the caret beside a Slide cell first")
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
    for command in all.iter_mut().filter(|command| command.id == SAVE) {
        command.run = save;
    }
    all.extend([
        CommandSpec::new(PUT, "Slide Cell", place, doc_cells::put),
        CommandSpec::new(LINK, "Link to Slide", place, |_, _| ask(Ask::Link)).pure(),
        CommandSpec::new(FORMULA, "Formula Cell", place, |_, _| ask(Ask::Formula)).pure(),
        CommandSpec::new(EDIT, "Edit Cell", place, |_, _| ask(Ask::Edit))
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
        session.run(LINK, &serde_json::json!({})).unwrap();
        assert_eq!(asked(), [Ask::Link]);
        assert!(session.run(EDIT, &serde_json::json!({})).is_err());
        assert!(session.run(PROPERTIES, &serde_json::json!({})).is_err());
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

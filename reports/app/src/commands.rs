// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The commands of Slide Reports, and their tab in the ribbon.

use std::sync::{Arc, Mutex, PoisonError};

use wordcraft_engine::{CommandSpec, Registry, Session};

use crate::doc_cells;

/// Adds or changes a cell.
pub(crate) const PUT: &str = "slide.putCell";
const LINK: &str = "slide.link";
const FORMULA: &str = "slide.formula";
const EDIT: &str = "slide.edit";
const ABOUT: &str = "slide.about";
const TAB: &str = "Slide";
/// The groups of the tab, with one command each: `WordCraft` stacks two or three as high as the whole
/// ribbon, and then only the first is seen.
const GROUPS: [(&str, &str); 4] = [
    ("Link", LINK),
    ("Formula", FORMULA),
    ("Cell", EDIT),
    ("Help", ABOUT),
];

/// What was asked for that needs a dialog. Commands are plain functions, so it waits here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// A new link.
    Link,
    /// A new formula.
    Formula,
    /// The cell at the caret.
    Edit,
    /// What this program is.
    About,
}

static ASKED: Mutex<Vec<Ask>> = Mutex::new(Vec::new());

#[expect(clippy::unnecessary_wraps, reason = "it is what commands return")]
fn ask(what: Ask) -> wordcraft_engine::CmdResult {
    ASKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(what);
    Ok(serde_json::Value::Null)
}

/// Takes what was asked for since the last time.
pub(crate) fn asked() -> Vec<Ask> {
    std::mem::take(&mut *ASKED.lock().unwrap_or_else(PoisonError::into_inner))
}

fn no_cell(session: &Session) -> Option<&'static str> {
    let none = doc_cells::at_caret(session).is_none();
    none.then_some("Put the caret beside a Slide cell first")
}

/// Adds the commands to those of the word processor.
pub(crate) fn add_to(session: &mut Session) {
    let place = "Slide › Cells";
    let mut all = session.registry.all().to_vec();
    all.extend([
        CommandSpec::new(PUT, "Slide Cell", place, doc_cells::put),
        CommandSpec::new(LINK, "Link to Slide", place, |_, _| ask(Ask::Link)).pure(),
        CommandSpec::new(FORMULA, "Formula Cell", place, |_, _| ask(Ask::Formula)).pure(),
        CommandSpec::new(EDIT, "Edit Cell", place, |_, _| ask(Ask::Edit))
            .pure()
            .when(no_cell),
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
    let is_new = held.is_none_or(|tab| tab.groups.len() < GROUPS.len());
    if is_new {
        // It has WordCraft's updates and community. What else is there is on this tab. Who wants
        // it back finds it among the tabs of the ribbon.
        ribbon.set_hidden("Help", true)?;
    }
    let tab = match held {
        Some(tab) => tab.name.clone(),
        None => ribbon.new_tab(Some(TAB), Some("Home"))?,
    };
    for (group, id) in GROUPS {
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
        session.run(LINK, &serde_json::json!({})).unwrap();
        assert_eq!(asked(), [Ask::Link]);
        assert!(session.run(EDIT, &serde_json::json!({})).is_err());
    }
}

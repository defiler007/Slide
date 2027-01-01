// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The projects that were used last, to choose from for a report that has none.
//!
//! Those of reports are kept in `projects.json` in the settings folder, the newest first. Slide
//! keeps the projects that were opened and the folders that were visited in its `session.json`,
//! which is only read: those come after. What is damaged in either counts for nothing.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use reports_cells::{ProjectRef, find_project_root, load_project, may_read};
use serde_json::Value;

const FILE: &str = "projects.json";
/// How many are kept, and how many are offered at most.
const MOST: usize = 20;

static HELD: Mutex<Vec<ProjectRef>> = Mutex::new(Vec::new());

fn file() -> Option<PathBuf> {
    wordcraft_control_key::settings_dir().map(|dir| dir.join(FILE))
}

/// Where Slide keeps what it was used for last.
fn file_of_slide() -> Option<PathBuf> {
    // Tests have one of their own.
    let base = if cfg!(test) {
        wordcraft_control_key::settings_dir()
    } else {
        crate::settings_base(|name| std::env::var_os(name))
    };
    Some(base?.join("Slide").join("session.json"))
}

/// Takes what the last time left.
pub(crate) fn load() {
    let text = file().and_then(|file| std::fs::read(file).ok());
    let all: Vec<Value> = text
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default();
    let all = all.into_iter();
    let held = all.filter_map(|held| serde_json::from_value::<ProjectRef>(held).ok());
    let held = held.filter(|project| project.path.is_absolute());
    *HELD.lock().unwrap_or_else(PoisonError::into_inner) = held.take(MOST).collect();
}

/// Notes that a report shows what is in `project`.
pub(crate) fn note(project: &ProjectRef) {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    if held.first() == Some(project) {
        return;
    }
    // A copy in another folder is another one.
    held.retain(|other| other.path != project.path);
    held.insert(0, project.clone());
    held.truncate(MOST);
    let Some(file) = file() else {
        return;
    };
    // One that is only half written would lose the others.
    let part = file.with_extension("part");
    let text = serde_json::json!(*held).to_string();
    let done = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &file));
    if let Err(why) = done {
        log::warn!("the recent projects are only known until the program ends: {why}");
    }
}

/// The project or library at `root`, if there is one that can be read.
pub(crate) fn at(root: &Path) -> Option<ProjectRef> {
    let held = load_project(root).ok()?;
    Some(ProjectRef {
        id: held.file.id,
        name: held.file.name,
        path: held.root,
    })
}

/// The projects to choose from, the newest first. Before those is the one that the report at `path`
/// lies in. What is not there any more is left out. One on the network is only looked for if it may
/// be, which `shares` are for, and is offered all the same.
///
/// This reads files, which takes a moment.
pub(crate) fn list(path: Option<&Path>, shares: &[String]) -> Vec<ProjectRef> {
    let near: Vec<PathBuf> = path.iter().map(|path| path.to_path_buf()).collect();
    let may = |place: &Path| may_read(place, &near, shares);
    let mut out: Vec<ProjectRef> = Vec::new();
    let mut add = |project: ProjectRef| {
        if out.len() < MOST && out.iter().all(|other| other.path != project.path) {
            out.push(project);
        }
    };
    if let Some(around) = path.and_then(find_project_root).and_then(|root| at(&root)) {
        add(around);
    }
    let held = HELD.lock().unwrap_or_else(PoisonError::into_inner).clone();
    for project in held {
        if !may(&project.path) {
            add(project);
        } else if let Some(now) = at(&project.path).filter(|now| now.id == project.id) {
            add(now);
        }
    }
    let of_slide = file_of_slide().and_then(|file| std::fs::read(file).ok());
    let of_slide = of_slide.map_or_else(Vec::new, |text| visited(&text));
    for place in of_slide.iter().filter(|place| may(place)) {
        if let Some(project) = find_project_root(place).and_then(|root| at(&root)) {
            add(project);
        }
    }
    out
}

/// The projects that Slide had open last, and the folders on a drive, or on the network, that it was
/// in last. It also has places in archives
/// and on servers there.
fn visited(text: &[u8]) -> Vec<PathBuf> {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let held: Value = serde_json::from_slice(text).unwrap_or_default();
    // The projects that were opened in it come before the folders that were only visited.
    let projects = held["projects"].as_array().into_iter().flatten();
    let projects = projects.map(|project| &project["path"]);
    let recent = held["recent"].as_array().into_iter().flatten();
    let recent = projects.chain(recent).filter_map(|place| place.as_str());
    let places = recent.filter(|place| !place.contains("://"));
    places
        .map(PathBuf::from)
        .filter(|place| place.is_absolute())
        .collect()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use arke_project::create_project;

    use super::*;
    use crate::testing::{Window, me};

    fn paths(list: &[ProjectRef]) -> Vec<&Path> {
        list.iter().map(|project| project.path.as_path()).collect()
    }

    #[test]
    fn the_last_one_is_first_and_what_is_gone_is_left_out() {
        let window = Window::new();
        let dir = tempfile::tempdir().unwrap();
        let made = ["One", "Two", "Three"].map(|name| {
            let root = create_project(dir.path(), name, &me()).unwrap().root;
            at(&root).unwrap()
        });
        let [one, two, three] = &made;
        assert!(list(None, &[]).is_empty());
        note(one);
        note(two);
        note(one);
        assert_eq!(list(None, &[]), [one.clone(), two.clone()]);
        // What Slide was in, be it a folder of a project or not.
        let of_slide = file_of_slide().unwrap();
        let places = [
            serde_json::json!("archive://C:/Work/Old.7z!"),
            serde_json::json!(three.path.join("Missing").join("note.txt")),
            serde_json::json!(two.path),
            serde_json::json!(dir.path()),
            serde_json::json!(5),
        ];
        std::fs::create_dir_all(of_slide.parent().unwrap()).unwrap();
        std::fs::write(&of_slide, serde_json::json!({"recent": places}).to_string()).unwrap();
        // The next start knows them.
        let window = window.again(&[]);
        let all = list(None, &[]);
        assert_eq!(paths(&all), [&*one.path, &*two.path, &*three.path]);
        // The one that the report lies in comes before all others.
        let all = list(Some(&two.path.join("Letter.slidereport")), &[]);
        assert_eq!(paths(&all), [&*two.path, &*one.path, &*three.path]);
        // One that was opened in Slide comes before the folders that were only visited there.
        let opened = serde_json::json!({
            "recent": [two.path, one.path],
            "projects": [{"path": three.path, "name": "Three"}, 5, {"name": "No place"}],
        });
        assert_eq!(visited(opened.to_string().as_bytes())[0], three.path);
        std::fs::remove_dir_all(&one.path).unwrap();
        // One on the network is not looked for, and still there to choose.
        let far = ProjectRef {
            id: "far".into(),
            name: "Far".into(),
            path: r"\\server.invalid\share\Far".into(),
        };
        note(&far);
        let all = list(None, &[]);
        assert_eq!(paths(&all), [&*far.path, &*two.path, &*three.path]);
        // What is damaged counts for nothing.
        for text in ["", "[", "{}", "[5, {\"id\": 1}]"] {
            std::fs::write(file().unwrap(), text).unwrap();
            std::fs::write(&of_slide, text).unwrap();
            load();
            assert!(list(None, &[]).is_empty(), "{text}");
        }
        drop(window);
    }
}

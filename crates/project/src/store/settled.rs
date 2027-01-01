// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Which checklists were looked into already and had nothing to take up. After each save the project
//! is gone through for checklists that were dropped into it; reading all of them again for that
//! would take longer than anything else does.

use super::{
    Checklist, FileFacts, HashMap, LazyLock, Mutex, Path, PathBuf, ProjectState,
    collect_list_paths, copies, docs_dir, ensure_docs, file_facts, library, load_writable,
    read_checksums, read_list, signoff_key,
};
use std::collections::HashSet;

/// The checklists of one project that had nothing to take up.
struct Settled {
    /// What it was found for. A library takes no answers, and tags are those of one project.
    project: String,
    is_library: bool,
    /// What each file was like before it was read, and the id of the checklist in it.
    lists: HashMap<PathBuf, (FileFacts, String)>,
}

/// By the folder of the project. What is not in here is read again, so that nothing but time is
/// lost with it.
static SETTLED: LazyLock<Mutex<HashMap<PathBuf, Settled>>> = LazyLock::new(Mutex::default);

/// Whether no checklist of the project at `root` is there to be taken up. Only those are read that are
/// new or changed, or that have no checksum yet. The files themselves are asked whether they changed:
/// what the listing of a folder says can be older than that. `false` if it cannot be told.
pub(super) fn is_settled(root: &Path) -> bool {
    let Ok(project) = load_writable(root) else {
        return false;
    };
    if ensure_docs(root).is_err() {
        return false;
    }
    let state = project.state;
    let mut lists = Vec::new();
    collect_list_paths(&docs_dir(root), &mut lists);
    let (record, whole) = read_checksums(root);
    let whole = whole && record.inventoried;
    let stamps = record.items;
    let is_library = state.library.is_some();
    // Not locked while files are read: another thread that comes meanwhile reads them, too.
    let held = SETTLED.lock().remove(root);
    let mut held = held
        .filter(|held| held.project == state.id && held.is_library == is_library)
        .map_or_default(|held| held.lists);
    let mut settled = true;
    let mut ids = HashSet::new();
    let mut now = HashMap::new();
    for path in &lists {
        let known = stamps.contains_key(&signoff_key(root, path));
        let facts = file_facts(path);
        // Without a time of the last change, one that was put back to its old time would not show.
        let before = held
            .remove(path)
            .filter(|(before, _)| known && facts.ctime != 0 && *before == facts);
        let id = if let Some((_, id)) = before {
            id
        } else {
            let Ok(list) = read_list(path) else {
                continue;
            };
            let id = list.id.clone();
            let foreign = whole && !known && super::is_done_elsewhere(root, &list);
            if foreign || comes_from_elsewhere(list, &state, !known) {
                settled = false;
                continue;
            }
            id
        };
        settled &= ids.insert(id.clone());
        now.insert(path.clone(), (facts, id));
    }
    let now = Settled {
        project: state.id,
        is_library,
        lists: now,
    };
    SETTLED.lock().insert(root.to_path_buf(), now);
    settled
}

/// Whether `list` has something in it that is changed when it is taken up, but for its id.
fn comes_from_elsewhere(mut list: Checklist, state: &ProjectState, new_here: bool) -> bool {
    !copies::foreign_tags(&list, state, new_here).is_empty()
        || (state.library.is_some() && library::holds_answers(&list))
        || copies::take_tags(&mut list, state, new_here)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failing test should stop right there")]
mod tests {
    use super::super::{
        ADOPT_LOCK, Actor, adopt_all_lists, adopt_dropped_lists, lock_list_id, lock_shared,
        write_list,
    };
    use super::*;
    use crate::{add_step, create_checklist, create_project, stamp_new_files};

    /// The ids that are held, each after `change` had its way with it.
    fn ids_with(root: &Path, change: impl Fn(&Path, &mut String)) -> HashMap<PathBuf, String> {
        let one = |(path, (_, id)): (&PathBuf, &mut (FileFacts, String))| {
            change(path, id);
            (path.clone(), id.clone())
        };
        let mut settled = SETTLED.lock().remove(root).unwrap();
        let ids = settled.lists.iter_mut().map(one).collect();
        SETTLED.lock().insert(root.to_path_buf(), settled);
        ids
    }

    fn ids(root: &Path) -> HashMap<PathBuf, String> {
        ids_with(root, |_, _| {})
    }

    #[test]
    fn only_what_is_new_or_changed_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let me = Actor {
            account: "maria".into(),
            name: "Maria".into(),
            initials: "MA".into(),
        };
        let root = create_project(dir.path(), "Client", &me).unwrap().root;
        let docs = docs_dir(&root);
        let new = |name: &str| create_checklist(&root, &docs, name, &me).unwrap();
        let (one, two) = (new("One"), new("Two"));
        adopt_dropped_lists(&root).unwrap();
        let first = ids(&root);
        // An id that only this has: it stays for as long as the file is not read.
        let held = ids_with(&root, |path, id| *id = format!("held {}", path.display()));
        add_step(&two, None, &me).unwrap();
        // Nothing is there to be taken up: whoever is at it now does not have to be waited for.
        let busy = lock_shared(&root, ADOPT_LOCK).unwrap();
        assert!(is_settled(&root));
        assert_eq!(ids(&root)[&one], held[&one]);
        assert_eq!(ids(&root)[&two], first[&two]);

        // One that has no checksum yet is new here, whatever it was like before.
        let dropped = docs.join("Dropped.list");
        std::fs::copy(&one, &dropped).unwrap();
        let mut list = read_list(&dropped).unwrap();
        list.id = crate::ids::new_id();
        std::fs::write(&dropped, serde_json::to_vec(&list).unwrap()).unwrap();
        let mark = || {
            assert!(is_settled(&root));
            ids_with(&root, |path, id| {
                if path == dropped {
                    *id = "held".into();
                }
            });
        };
        mark();
        assert!(is_settled(&root));
        assert_eq!(ids(&root)[&dropped], list.id);
        stamp_new_files(&root, &me);
        mark();
        assert!(is_settled(&root));
        assert_eq!(ids(&root)[&dropped], "held");
        drop(busy);

        // The same checklist twice is not settled, and is after it was taken up.
        std::fs::copy(&two, docs.join("Again.list")).unwrap();
        assert!(!is_settled(&root));
        adopt_all_lists(&root).unwrap();
        assert!(is_settled(&root));
        std::fs::remove_file(&dropped).unwrap();
        assert!(is_settled(&root));
        assert!(!ids(&root).contains_key(&dropped));
    }

    /// A copy can be open already while it is taken up.
    #[test]
    fn what_is_saved_in_a_copy_as_it_is_taken_up_stays() {
        let dir = tempfile::tempdir().unwrap();
        let me = Actor {
            account: "maria".into(),
            name: "Maria".into(),
            initials: "MA".into(),
        };
        let root = create_project(dir.path(), "Client", &me).unwrap().root;
        let one = create_checklist(&root, &docs_dir(&root), "One", &me).unwrap();
        add_step(&one, None, &me).unwrap();
        let copy = docs_dir(&root).join("Copy.list");
        std::fs::copy(&one, &copy).unwrap();
        let id = read_list(&one).unwrap().id;
        let save = lock_list_id(&root, &id).unwrap();
        std::thread::scope(|scope| {
            let adopted = scope.spawn(|| adopt_all_lists(&root));
            let mut list = read_list(&copy).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(700));
            list.groups[0].steps[0].answer.comment = "Seen".into();
            write_list(&root, &copy, &mut list).unwrap();
            drop(save);
            adopted.join().unwrap().unwrap();
        });
        let list = read_list(&copy).unwrap();
        assert_eq!(list.groups[0].steps[0].answer.comment, "Seen");
        assert_ne!(list.id, id);
        assert_eq!(read_list(&one).unwrap().id, id);
    }
}

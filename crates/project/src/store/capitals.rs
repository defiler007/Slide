// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Files and folders whose names were given other capitals outside of Slide. To Windows each of
//! them is the same item as before, and its sign-offs, checksum and tags go on to be about it.

use super::told::place;
use super::{
    Actor, BTreeMap, HashMap, ItemSignOff, LazyLock, Mutex, ORDER_LOCK, Path, PathBuf, Records,
    SignOffFile, StoredMarks, TreeOrder, append_history, collect_files, docs_dir, edit_open_log,
    folder_order_key, library, lock_shared, open_log_path, place_in, read_checksums,
    read_to_change, sign_role_of, signoff_key, signoff_path, tree_order_path, with_changes,
    write_checksums, write_json, write_project_state,
};
use std::collections::HashSet;

/// How often the same new name is followed. Where a sync service has the same file in other capitals
/// on another PC, the two would write over each other for ever.
const FOLLOWED_AT_MOST: u32 = 5;

/// A project, and the key of something in it before and after.
type Renamed = (PathBuf, String, String);

/// What was followed already, and how often.
static FOLLOWED: LazyLock<Mutex<HashMap<Renamed, u32>>> = LazyLock::new(Mutex::default);

/// The keys of what is in the project now, folders too.
struct Names {
    now: HashSet<String>,
    /// By the key in small letters. `None` where two items differ only in capitals.
    small: HashMap<String, Option<String>>,
}

impl Names {
    fn of<'a>(root: &Path, files: impl Iterator<Item = &'a Path>) -> Self {
        let docs = docs_dir(root);
        let mut now = HashSet::new();
        for file in files {
            for item in file.ancestors().take_while(|item| item.starts_with(&docs)) {
                if !now.insert(signoff_key(root, item)) {
                    break;
                }
            }
        }
        let mut small = HashMap::<String, Option<String>>::new();
        for key in &now {
            small
                .entry(key.to_lowercase())
                .and_modify(|held| *held = None)
                .or_insert_with(|| Some(key.clone()));
        }
        Self { now, small }
    }

    /// What the item with this `key` is called now, if that differs in nothing but capitals.
    fn other(&self, key: &str) -> Option<&str> {
        if self.now.contains(key) {
            return None;
        }
        self.small.get(&key.to_lowercase())?.as_deref()
    }

    /// Gives the entries of `items` their keys of now. What is there under that already is newer.
    fn put_right<V>(&self, items: &mut BTreeMap<String, V>) -> bool {
        self.put_right_by(items, |_, _| {})
    }

    /// As [`Self::put_right`]; `join` gets the newer one of two, and the older one.
    fn put_right_by<V>(&self, items: &mut BTreeMap<String, V>, join: impl Fn(&mut V, V)) -> bool {
        let moved = items.keys().filter_map(|key| {
            let now = self.other(key)?;
            Some((key.clone(), now.to_owned()))
        });
        let moved: Vec<(String, String)> = moved.collect();
        for (before, now) in &moved {
            let Some(held) = items.remove(before) else {
                continue;
            };
            match items.entry(now.clone()) {
                std::collections::btree_map::Entry::Vacant(free) => {
                    free.insert(held);
                }
                std::collections::btree_map::Entry::Occupied(mut newer) => {
                    join(newer.get_mut(), held);
                }
            }
        }
        !moved.is_empty()
    }
}

/// Has all that the project at `root` holds about its items by their names follow those that were
/// given other capitals outside of Slide. Does nothing where such a name is of another file.
///
/// What cannot be written now is followed the next time; nothing is lost until then.
pub fn follow_capitals(root: &Path) {
    if cfg!(windows) {
        let mut files = Vec::new();
        collect_files(&docs_dir(root), &mut files);
        follow(root, files.iter().map(PathBuf::as_path));
    }
}

/// As [`follow_capitals`], for whoever knows already that these are the `files` of the project.
pub(super) fn follow<'a>(root: &Path, files: impl Iterator<Item = &'a Path> + Clone) {
    if !cfg!(windows) {
        return;
    }
    let (stamps, _) = read_checksums(root);
    let unknown = |file: &Path| !stamps.items.contains_key(&signoff_key(root, file));
    if !files.clone().any(unknown) {
        return;
    }
    let names = Names::of(root, files);
    let Ok(signoffs) = super::read_signoffs(root) else {
        return;
    };
    let held = signoffs.items.keys().chain(stamps.items.keys());
    let moved = held.filter_map(|key| Some((key.clone(), names.other(key)?.to_owned())));
    let moved: BTreeMap<String, String> = moved.collect();
    let is_new = |(before, now): (&String, &String)| {
        let one = (root.to_path_buf(), before.clone(), now.clone());
        let times = FOLLOWED.lock().get(&one).copied();
        times.unwrap_or_default() < FOLLOWED_AT_MOST
    };
    if !moved.iter().any(is_new) || put_right(root, &names).is_err() {
        return;
    }
    follow_order(root, &names);
    if open_log_path(root).is_file() {
        edit_open_log(root, |log| {
            for notes in log.people.values_mut() {
                names.put_right(notes);
            }
        });
    }
    library::follow_names(root, |key| names.other(key).map(str::to_owned));
    say(root, &moved);
    for (before, now) in moved {
        let one = (root.to_path_buf(), before, now);
        *FOLLOWED.lock().entry(one).or_default() += 1;
    }
}

/// The sign-offs, the checksums, and what the project's own file has.
fn put_right(root: &Path, names: &Names) -> Result<(), super::Error> {
    let mut records = Records::hold(root)?;
    if join_signs(&mut records.signoffs, names) {
        write_json(&signoff_path(root), &records.signoffs)?;
    }
    let (mut stamps, trusted) = read_checksums(root);
    if trusted && names.put_right(&mut stamps.items) {
        write_checksums(root, &mut stamps);
    }
    let state = &mut records.state;
    let mut changed = names.put_right(&mut state.file_tags);
    changed |= names.put_right(&mut state.origins.items);
    for library in state.origins.libraries.values_mut() {
        if let Some(now) = names.other(&library.place) {
            library.place = now.to_owned();
            changed = true;
        }
    }
    if changed {
        write_project_state(root, state)?;
    }
    Ok(())
}

/// Nobody's sign-off is dropped: where the item was signed under both names, it has them all.
fn join_signs(file: &mut SignOffFile, names: &Names) -> bool {
    let signed = names.put_right_by(&mut file.items, |newer, older| {
        let mut marks = std::mem::replace(newer, StoredMarks::Many(Vec::new())).into_vec();
        let is_held = |marks: &[ItemSignOff], older: &ItemSignOff| {
            let account = older.account.to_lowercase();
            marks.iter().any(|mark| {
                mark.account.to_lowercase() == account && sign_role_of(mark) == sign_role_of(older)
            })
        };
        for older in older.into_vec() {
            if !is_held(&marks, &older) {
                marks.push(older);
            }
        }
        *newer = StoredMarks::Many(marks);
    });
    names.put_right(&mut file.unlocked) | signed
}

/// The order that the items were put in by hand.
fn follow_order(root: &Path, names: &Names) {
    let Ok(_lock) = lock_shared(root, ORDER_LOCK) else {
        return;
    };
    let Ok(mut order) = read_to_change::<TreeOrder>(&tree_order_path(root)) else {
        return;
    };
    let docs = docs_dir(root);
    let mut changed = false;
    let mut folders = BTreeMap::new();
    for (folder, mut items) in std::mem::take(&mut order.folders) {
        let at = if folder.is_empty() {
            signoff_key(root, &docs)
        } else {
            format!("{}/{folder}", signoff_key(root, &docs))
        };
        for item in &mut items {
            if let Some((_, now)) = names
                .other(&format!("{at}/{item}"))
                .and_then(|now| now.rsplit_once('/'))
                && now != item
            {
                now.clone_into(item);
                changed = true;
            }
        }
        let now = names.other(&at).and_then(|now| place_in(root, now));
        changed |= now.is_some();
        let folder = now.map_or(folder, |now| folder_order_key(&docs, &now));
        folders.entry(folder).or_insert(items);
    }
    order.folders = folders.into_iter().collect();
    if changed {
        let _ = write_json(&tree_order_path(root), &order);
    }
}

/// Says in the history what has another name now: a folder once, and not all that is in it.
fn say(root: &Path, moved: &BTreeMap<String, String>) {
    let mut told = HashSet::new();
    for (before, now) in moved {
        let parts = before.split('/').zip(now.split('/'));
        let Some(depth) = parts.into_iter().position(|(was, is)| was != is) else {
            continue;
        };
        let upto = |key: &str| key.split('/').take(depth + 1).collect::<Vec<_>>().join("/");
        let (before, now) = (upto(before), upto(now));
        if let Some(from) = place_in(root, &before)
            && told.insert(now.clone())
        {
            let detail = with_changes("renamed an item", &place(root, &from));
            let _ = append_history(root, &Actor::nobody(), "rename", &now, &detail);
        }
    }
}

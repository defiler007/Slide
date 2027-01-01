// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking folders, files, checklists and steps out of a library. The tags on them and the rules
//! among them come along; answers never do. What came remembers which item of which library it is,
//! and of which version, for the day the library has a newer one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;

use serde::{Deserialize, Serialize};

use super::copies::{NewIds, retag, take_tags};
use super::library::{clear_answers, is_library, load_library, read_record};
use super::limits::tables_fit;
use super::places::{is_id, place_in};
use super::{
    ADOPT_LOCK, Actor, Checklist, ChecklistRight, DATA_DIR, Error, OpenProject, PROJECT_LOCK, Path,
    PathBuf, ProjectState, ProjectTag, Stamping, StepRule, TreeItem, append_history, clean_name,
    docs_dir, ensure_docs, find_project_root, forget_former, hash_file_sha256, is_list_path,
    is_slide_path, key_name, list_tree, load_checklist, load_project, load_tree_order,
    load_writable, lock_checklist, lock_shared, new_id, new_names, order_in_folder, parent_dir,
    read_tree, require_library, require_right, require_structure, signoff_key, slide_file_in,
    split_name, stamp_files, unique_child, write_json, write_list, write_project_state,
};
use crate::Version;
use crate::format::{ItemOrigin, LibraryOrigin, ListVersion, PartVersion, TagOrigin};
use crate::table::table_tags;

/// What a library has to give.
#[derive(Clone, Debug)]
pub struct LibraryStock {
    /// The library's folder.
    pub root: PathBuf,
    /// Its name.
    pub name: String,
    /// Its id. Empty for a plain folder of checklists.
    pub id: String,
    /// The version published last.
    pub version: Version,
    /// Its folders and files.
    pub tree: TreeItem,
    /// Its checklists, without answers.
    pub lists: Vec<(PathBuf, Checklist)>,
    /// Checklists that cannot be read, which stay behind.
    pub unread: Vec<PathBuf>,
    /// Its tags.
    pub tags: Vec<ProjectTag>,
    /// The tags on its folders, files and checklists.
    pub file_tags: BTreeMap<PathBuf, Vec<u64>>,
    /// What was published of its folders and files, by place: id, version and when.
    published: BTreeMap<PathBuf, (String, Version, u64)>,
    /// The ids of all that was published.
    known: BTreeSet<String>,
}

/// What is to be taken out of a library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pick {
    /// Folders and files that are no checklists.
    pub items: BTreeSet<PathBuf>,
    /// The ids of groups and steps, by checklist.
    pub lists: BTreeMap<PathBuf, BTreeSet<String>>,
}

/// Where the things from a library go.
#[derive(Clone, Copy, Debug)]
pub enum ImportInto<'a> {
    /// A folder of the project. An empty path is the project's own.
    Folder(&'a Path),
    /// To the end of a checklist: only groups and steps can go there.
    Checklist(&'a Path),
}

/// Something in a library.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Need {
    /// The folder, file or checklist.
    pub path: PathBuf,
    /// The group or step in it. `None` for the item itself.
    pub part: Option<String>,
}

/// Why a rule does not come along as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// What has the rule is not taken, so the rule stays behind.
    NoSource,
    /// Nothing the rule hides is taken, so it stays behind.
    NoTargets,
    /// Only some of what it hides is taken.
    SomeTargets,
}

/// A rule that would not come along as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutRule {
    /// The checklist it is in.
    pub path: PathBuf,
    /// The group or step that has it.
    pub source: String,
    /// The rule.
    pub rule: StepRule,
    /// What becomes of it.
    pub cut: Cut,
    /// What would have to be taken too.
    pub missing: Vec<Need>,
}

/// What an import made.
#[derive(Debug, Default)]
pub struct Imported {
    /// The new folders, files and checklists.
    pub made: Vec<PathBuf>,
    /// The checklist things were added to.
    pub list: Option<Checklist>,
    /// The first thing that went wrong. The rest was taken.
    pub failed: Option<Error>,
}

/// A library's checklist as a project took it, to tell later what each of the two changed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct ListBase {
    /// With the library's ids and without answers. All of it, also what was not taken.
    pub(super) list: Checklist,
    /// The permanent ids of the tags in it, by the ids they have in the library.
    pub(super) tags: BTreeMap<u64, String>,
    /// The tags on the checklist itself, by permanent id.
    #[serde(default)]
    pub(super) own: Vec<String>,
    /// The groups and steps of which it is not known what they were when they were taken, by id.
    /// An empty one is the checklist itself.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) undecided: BTreeSet<String>,
    /// What the library dropped since: its ids there, by those here. A formula that names it here
    /// was not changed by that.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) dropped: BTreeMap<String, String>,
    /// Which version the library's checklist is, as it is there now.
    #[serde(skip)]
    pub(super) is: Option<ListVersion>,
}

/// Where the base called `name` is. `None` if that is no name Slide gives one.
fn base_path(root: &Path, name: &str) -> Option<PathBuf> {
    let folder = root.join(DATA_DIR).join("origins");
    is_id(name).then(|| folder.join(format!("{name}.json")))
}

pub(super) fn read_base(root: &Path, name: &str) -> Option<ListBase> {
    let base: ListBase = super::read_json(&base_path(root, name)?).ok()?;
    tables_fit(&base.list).then_some(base)
}

pub(super) fn remove_base(root: &Path, name: &str) {
    if let Some(path) = base_path(root, name) {
        let _ = fs::remove_file(path);
    }
}

/// Keeps `base` in the project. Its name, for [`ListVersion::base`].
pub(super) fn keep_base(root: &Path, base: &ListBase) -> Result<String, Error> {
    let folder = root.join(DATA_DIR).join("origins");
    fs::create_dir_all(&folder).map_err(|e| Error::io(&folder, e))?;
    let name = new_id();
    write_json(&folder.join(format!("{name}.json")), base)?;
    Ok(name)
}

/// The permanent id of a library's tag. One made before tags had any gets it from its library.
pub(super) fn tag_guid(library: &str, tag: &ProjectTag) -> String {
    if tag.guid.is_empty() {
        format!("{library}:{}", tag.id)
    } else {
        tag.guid.clone()
    }
}

/// What of a folder can be taken: no hidden file, and nothing of a project inside it.
fn prune(item: &mut TreeItem) {
    item.children.retain(|child| {
        !child.name.starts_with('.')
            && child.conflict_of.is_none()
            && if child.is_dir {
                slide_file_in(&child.path).is_none()
            } else {
                !is_slide_path(&child.path)
            }
    });
    item.children.iter_mut().for_each(prune);
}

fn find_lists(item: &TreeItem, out: &mut Vec<PathBuf>) {
    if !item.is_dir && item.conflict_of.is_none() && is_list_path(&item.path) {
        out.push(item.path.clone());
    }
    for child in &item.children {
        find_lists(child, out);
    }
}

/// Reads all that the library at `root` has to give. Writes nothing in it.
///
/// # Errors
///
/// Fails when it is no folder, a project, or cannot be read.
pub fn read_library(root: &Path) -> Result<LibraryStock, Error> {
    if !root.is_dir() {
        return Err(Error::EmptyLibrary(root.to_path_buf()));
    }
    let state = if slide_file_in(root).is_some() {
        Some(load_library(root)?)
    } else {
        None
    };
    let docs = docs_dir(root);
    let base = if docs.is_dir() {
        docs
    } else {
        root.to_path_buf()
    };
    let mut tree = read_tree(&base, true, &base, &load_tree_order(root))?;
    prune(&mut tree);
    let mut stock = LibraryStock {
        root: root.to_path_buf(),
        name: key_name(root),
        id: String::new(),
        version: Version::default(),
        tree,
        lists: Vec::new(),
        unread: Vec::new(),
        tags: Vec::new(),
        file_tags: BTreeMap::new(),
        published: BTreeMap::new(),
        known: BTreeSet::new(),
    };
    let mut paths = Vec::new();
    find_lists(&stock.tree, &mut paths);
    for path in paths {
        match load_checklist(&path) {
            Ok(mut list) => {
                clear_answers(&mut list);
                // Where it was before, it may have had parts of another library.
                list.taken.clear();
                match &state {
                    // Dropped in with another program, it still has the tags of where it was.
                    Some((OpenProject { state, .. }, _)) => {
                        take_tags(&mut list, state, false);
                    }
                    None => retag(&mut list, &HashMap::new()),
                }
                stock.lists.push((path, list));
            }
            Err(_) => stock.unread.push(path),
        }
    }
    if let Some((OpenProject { state, .. }, info)) = state {
        for (id, item) in read_record(root)?.items {
            if !item.gone {
                let was = (id.clone(), item.version, item.at);
                let place = place_in(root, &item.path);
                stock.published.extend(place.map(|place| (place, was)));
            }
            stock.known.insert(id);
        }
        stock.name = state.name;
        stock.id = state.id;
        stock.version = info.version;
        stock.tags = state.tags;
        let tags = state.file_tags.into_iter();
        let tags = tags.filter_map(|(key, tags)| Some((place_in(root, &key)?, tags)));
        stock.file_tags = tags.collect();
    }
    Ok(stock)
}

impl LibraryStock {
    pub(super) fn tags_of(&self, path: &Path) -> &[u64] {
        self.file_tags.get(path).map_or(&[], Vec::as_slice)
    }

    /// The checklist at `path`.
    #[must_use]
    pub fn list(&self, path: &Path) -> Option<&Checklist> {
        let held = self.lists.iter().find(|(held, _)| held == path);
        held.map(|(_, list)| list)
    }

    pub(super) fn base_of(&self, path: &Path, list: &Checklist) -> ListBase {
        let mut list = list.clone();
        let is = list.library.take();
        list.tag_source = None;
        let guids: BTreeMap<u64, String> = self
            .tags
            .iter()
            .map(|tag| (tag.id, tag_guid(&self.id, tag)))
            .collect();
        ListBase {
            own: self
                .tags_of(path)
                .iter()
                .filter_map(|tag| guids.get(tag).cloned())
                .collect(),
            list,
            tags: guids,
            undecided: BTreeSet::new(),
            dropped: BTreeMap::new(),
            is,
        }
    }
}

/// The ids of all groups and steps of `list`.
pub(super) fn part_ids(list: &Checklist) -> BTreeSet<String> {
    let of_group = |group: &crate::Group| -> Vec<String> {
        let steps = group.steps.iter().map(|step| step.id.clone());
        std::iter::once(group.id.clone()).chain(steps).collect()
    };
    list.groups.iter().flat_map(of_group).collect()
}

impl Pick {
    /// Everything that can be taken.
    #[must_use]
    pub fn all(stock: &LibraryStock) -> Self {
        fn add(item: &TreeItem, out: &mut BTreeSet<PathBuf>) {
            for child in &item.children {
                if child.is_dir || !is_list_path(&child.path) {
                    out.insert(child.path.clone());
                }
                add(child, out);
            }
        }
        let mut items = BTreeSet::new();
        add(&stock.tree, &mut items);
        let lists = stock.lists.iter();
        Self {
            items,
            lists: lists
                .map(|(path, list)| (path.clone(), part_ids(list)))
                .collect(),
        }
    }

    /// Whether nothing is picked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.lists.is_empty()
    }

    /// Picks `need`: a checklist or group with all that is in it, a step with its group.
    pub fn add(&mut self, stock: &LibraryStock, need: &Need) {
        let Some(list) = stock.list(&need.path) else {
            if need.part.is_none() {
                self.items.insert(need.path.clone());
            }
            return;
        };
        let held = self.lists.entry(need.path.clone()).or_default();
        let Some(part) = &need.part else {
            held.extend(part_ids(list));
            return;
        };
        for group in &list.groups {
            if group.id == *part {
                held.extend(group.steps.iter().map(|step| step.id.clone()));
            }
            if group.id == *part || group.steps.iter().any(|step| step.id == *part) {
                held.insert(part.clone());
                held.insert(group.id.clone());
            }
        }
    }

    /// Takes `need` out again: a checklist or group with all that is in it, and with the last step
    /// its group.
    pub fn remove(&mut self, stock: &LibraryStock, need: &Need) {
        let Some(list) = stock.list(&need.path) else {
            self.items.remove(&need.path);
            return;
        };
        let (Some(part), Some(held)) = (&need.part, self.lists.get_mut(&need.path)) else {
            self.lists.remove(&need.path);
            return;
        };
        held.remove(part);
        for group in &list.groups {
            if group.id == *part {
                for step in &group.steps {
                    held.remove(&step.id);
                }
            } else if group.steps.iter().any(|step| step.id == *part)
                && !group.steps.iter().any(|step| held.contains(&step.id))
            {
                held.remove(&group.id);
            }
        }
        if held.is_empty() {
            self.lists.remove(&need.path);
        }
    }

    /// Whether `need` is picked itself.
    #[must_use]
    pub fn holds(&self, need: &Need) -> bool {
        match &need.part {
            Some(part) => {
                let held = self.lists.get(&need.path);
                held.is_some_and(|ids| ids.contains(part))
            }
            None => self.items.contains(&need.path) || self.lists.contains_key(&need.path),
        }
    }

    /// Leaves out what the library does not have, or cannot go into a checklist.
    fn fitting(&self, stock: &LibraryStock, parts_only: bool) -> Self {
        let all = Self::all(stock);
        let mut out = Self::default();
        if !parts_only {
            out.items = self.items.intersection(&all.items).cloned().collect();
        }
        for (path, ids) in &self.lists {
            let Some(list) = stock.list(path) else {
                continue;
            };
            let mut held = BTreeSet::new();
            for group in &list.groups {
                let steps = group.steps.iter().map(|step| &step.id);
                held.extend(steps.filter(|id| ids.contains(*id)).cloned());
                let any = group.steps.iter().any(|step| ids.contains(&step.id));
                if any || ids.contains(&group.id) {
                    held.insert(group.id.clone());
                }
            }
            if !(parts_only && held.is_empty()) {
                out.lists.insert(path.clone(), held);
            }
        }
        out
    }
}

/// What has each tag of the library.
pub(super) fn carriers(stock: &LibraryStock) -> HashMap<u64, Vec<Need>> {
    let mut out: HashMap<u64, Vec<Need>> = HashMap::new();
    // What was deleted with another program still has its tags.
    let all = Pick::all(stock);
    let is_there = |path: &PathBuf| all.items.contains(path) || all.lists.contains_key(path);
    for (path, tags) in stock.file_tags.iter().filter(|(path, _)| is_there(path)) {
        for tag in tags {
            let item = Need {
                path: path.clone(),
                part: None,
            };
            out.entry(*tag).or_default().push(item);
        }
    }
    for (path, list) in &stock.lists {
        for group in &list.groups {
            let steps = group.steps.iter().map(|step| (&step.id, &step.tags));
            for (id, tags) in std::iter::once((&group.id, &group.tags)).chain(steps) {
                for tag in tags {
                    let part = Need {
                        path: path.clone(),
                        part: Some(id.clone()),
                    };
                    out.entry(*tag).or_default().push(part);
                }
            }
        }
    }
    out
}

/// Which rules `pick` would not take along as they are. With `parts_only`, for an import into a
/// checklist, only groups and steps come.
#[must_use]
pub fn cut_rules(stock: &LibraryStock, pick: &Pick, parts_only: bool) -> Vec<CutRule> {
    let pick = pick.fitting(stock, parts_only);
    let taken = |need: &Need| !(parts_only && need.part.is_none()) && pick.holds(need);
    let part = |path: &Path, id: &str| Need {
        path: path.to_path_buf(),
        part: Some(id.to_owned()),
    };
    let mut places: HashMap<&str, Vec<&Path>> = HashMap::new();
    for (path, list) in &stock.lists {
        for group in &list.groups {
            let steps = group.steps.iter().map(|step| &step.id);
            for id in std::iter::once(&group.id).chain(steps) {
                places.entry(id).or_default().push(path);
            }
        }
    }
    let carriers = carriers(stock);
    let live = |tag: &u64| stock.tags.iter().any(|held| held.id == *tag);
    let mut out = Vec::new();
    for (path, list) in &stock.lists {
        for group in &list.groups {
            let steps = group.steps.iter().map(|step| (&step.id, &step.rules));
            for (id, rules) in std::iter::once((&group.id, &group.rules)).chain(steps) {
                let source = part(path, id);
                let comes = taken(&source);
                for rule in rules {
                    let mut needs = BTreeSet::new();
                    let spots = rule.spots.iter().map(|spot| &spot.step);
                    for target in rule.targets.iter().chain(spots) {
                        let at = places.get(target.as_str()).map_or(&[][..], Vec::as_slice);
                        // The same id twice: the rule means the one in its own checklist.
                        let own = at.iter().find(|held| **held == path.as_path());
                        if let Some(held) = own.or_else(|| at.first()) {
                            needs.insert(part(held, target));
                        }
                    }
                    // A tag that nothing has comes with the rule.
                    let mut any = false;
                    for tag in rule.tags.iter().filter(|tag| live(tag)) {
                        match carriers.get(tag) {
                            Some(held) => needs.extend(held.iter().cloned()),
                            None => any = comes,
                        }
                    }
                    any |= needs.iter().any(&taken);
                    let missing: Vec<Need> =
                        needs.into_iter().filter(|need| !taken(need)).collect();
                    let cut = match (comes, any) {
                        (true, _) if missing.is_empty() => continue,
                        (true, true) => Cut::SomeTargets,
                        (true, false) => Cut::NoTargets,
                        (false, true) => Cut::NoSource,
                        (false, false) => continue,
                    };
                    out.push(CutRule {
                        path: path.clone(),
                        source: id.clone(),
                        rule: rule.clone(),
                        cut,
                        missing: if comes { missing } else { vec![source.clone()] },
                    });
                }
            }
        }
    }
    out
}

/// Adds to `pick` what the rules in `cuts` miss. That can cut other rules.
pub fn add_missing(stock: &LibraryStock, pick: &mut Pick, cuts: &[CutRule], parts_only: bool) {
    for need in cuts.iter().flat_map(|cut| &cut.missing) {
        if need.part.is_some() || !parts_only {
            pick.add(stock, need);
        }
    }
}

/// An import on its way.
struct Import<'a> {
    root: &'a Path,
    stock: &'a LibraryStock,
    pick: Pick,
    actor: &'a Actor,
    /// Whether what comes remembers where it is from: not in another library, and not from a plain
    /// folder.
    tracked: bool,
    done: Imported,
    /// Project folders and files by what they are in the library.
    placed: Vec<(PathBuf, PathBuf)>,
    /// Checklists, and the project folder each goes to.
    lists: Vec<(PathBuf, PathBuf)>,
    /// What arrived in each folder, in the library's order.
    arrived: Vec<(PathBuf, Vec<String>)>,
}

/// Takes what is picked out of the library at `library`.
///
/// # Errors
///
/// Fails when this person may not do it, nothing is picked, or the library cannot be read. What
/// goes wrong with one item is in [`Imported::failed`].
pub fn import_items(
    root: &Path,
    library: &Path,
    pick: &Pick,
    into: ImportInto<'_>,
    actor: &Actor,
) -> Result<Imported, Error> {
    require_library(root, actor)?;
    let into = match into {
        ImportInto::Folder(folder) => {
            require_structure(root, actor)?;
            ensure_docs(root)?;
            Ok(parent_dir(root, folder)?)
        }
        ImportInto::Checklist(list) => {
            require_right(list, actor, ChecklistRight::EditSteps)?;
            Err(list)
        }
    };
    let stock = read_library(library)?;
    let pick = pick.fitting(&stock, into.is_err());
    if pick.is_empty() {
        return Err(Error::EmptyLibrary(library.to_path_buf()));
    }
    // Nobody takes up what is only half made.
    let _adopt = lock_shared(root, ADOPT_LOCK)?.kept();
    let mut import = Import {
        root,
        stock: &stock,
        pick,
        actor,
        tracked: !stock.id.is_empty() && !is_library(root),
        done: Imported::default(),
        placed: Vec::new(),
        lists: Vec::new(),
        arrived: Vec::new(),
    };
    match into {
        Ok(folder) => import.fill_folder(&folder)?,
        Err(list) => import.fill_list(list)?,
    }
    append_history(
        root,
        actor,
        "add_from_library",
        &stock.name,
        "added items from a library",
    )?;
    Ok(import.done)
}

/// What of a library could not be taken into a new project. The rest was.
#[derive(Debug, Default)]
pub struct LeftBehind {
    /// Checklists that cannot be read.
    pub unread: Vec<PathBuf>,
    /// Why something else was not taken.
    pub failed: Option<Error>,
}

/// Takes all of a library into a new project, and returns what could not be taken.
///
/// # Errors
///
/// Fails when nothing was taken, such as when the library is empty.
pub fn import_library(
    root: &Path,
    libraries: &Path,
    name: &str,
    actor: &Actor,
) -> Result<LeftBehind, Error> {
    let library = libraries.join(name);
    let stock = read_library(&library)?;
    let into = ImportInto::Folder(Path::new(""));
    let done = import_items(root, &library, &Pick::all(&stock), into, actor)?;
    match done.failed {
        Some(error) if done.made.is_empty() => Err(error),
        failed => Ok(LeftBehind {
            unread: stock.unread,
            failed,
        }),
    }
}

impl Import<'_> {
    fn failed(&mut self, error: Error) {
        self.done.failed.get_or_insert(error);
    }

    fn fill_folder(&mut self, folder: &Path) -> Result<(), Error> {
        let keep = self.bring_tags(true)?;
        let tree = &self.stock.tree;
        self.place(tree, folder, false);
        self.bring_lists(&keep);
        self.note_items(&keep, folder)?;
        stamp_files(self.root, &self.done.made, self.actor, Stamping::Saved);
        let tree = list_tree(self.root)?;
        for (folder, names) in &self.arrived {
            order_in_folder(self.root, &tree, folder, names, None)?;
        }
        Ok(())
    }

    /// Makes the tags that come along, unless the project has one of that name. Their ids here, by
    /// the ids they have in the library. One that only rules name is for what the project adds, and
    /// comes with them.
    fn bring_tags(&self, with_items: bool) -> Result<HashMap<u64, u64>, Error> {
        let mut used: BTreeSet<u64> = BTreeSet::new();
        let carriers = carriers(self.stock);
        if with_items {
            for path in self.pick.items.iter().chain(self.pick.lists.keys()) {
                used.extend(self.stock.tags_of(path));
            }
        }
        for (path, ids) in &self.pick.lists {
            for group in self.stock.list(path).iter().flat_map(|list| &list.groups) {
                let steps = group.steps.iter();
                let tables = steps.clone().filter(|step| ids.contains(&step.id));
                used.extend(tables.flat_map(table_tags));
                let steps = steps.map(|step| (&step.id, &step.tags, &step.rules));
                for (_, tags, rules) in std::iter::once((&group.id, &group.tags, &group.rules))
                    .chain(steps)
                    .filter(|(id, ..)| ids.contains(*id))
                {
                    used.extend(tags);
                    let named = rules.iter().flat_map(|rule| &rule.tags);
                    used.extend(named.filter(|tag| !carriers.contains_key(tag)));
                }
            }
        }
        if used.is_empty() {
            return Ok(HashMap::new());
        }
        let tags = self.stock.tags.iter().filter(|tag| used.contains(&tag.id));
        add_tags(self.root, &self.stock.id, tags, self.tracked)
    }

    /// Whether `item` or something in it is picked.
    fn comes(&self, item: &TreeItem) -> bool {
        self.pick.items.contains(&item.path)
            || self.pick.lists.contains_key(&item.path)
            || item.children.iter().any(|child| self.comes(child))
    }

    /// Makes the folders and copies the files in `item` to `into`, which was `made` just now or
    /// was there.
    fn place(&mut self, item: &TreeItem, into: &Path, made: bool) {
        let mut names = Vec::new();
        for child in &item.children {
            if !self.comes(child) {
                continue;
            }
            if child.is_dir {
                match self.folder(child, into, made) {
                    Ok((path, new)) => {
                        names.push(key_name(&path));
                        self.place(child, &path, new);
                    }
                    Err(error) => self.failed(error),
                }
            } else if is_list_path(&child.path) {
                self.lists.push((child.path.clone(), into.to_path_buf()));
            } else {
                match copy_file(self.root, &child.path, into, made) {
                    Ok(path) => {
                        names.push(key_name(&path));
                        self.placed.push((child.path.clone(), path.clone()));
                        self.done.made.push(path);
                    }
                    Err(error) => self.failed(error),
                }
            }
        }
        self.arrived.push((into.to_path_buf(), names));
    }

    /// The folder in `into` for a library's folder, and whether it is new.
    fn folder(
        &mut self,
        item: &TreeItem,
        into: &Path,
        made: bool,
    ) -> Result<(PathBuf, bool), Error> {
        let (path, new) = open_folder(self.root, into, &item.name, made)?;
        if self.pick.items.contains(&item.path) {
            self.placed.push((item.path.clone(), path.clone()));
        }
        if new {
            self.done.made.push(path.clone());
        }
        Ok((path, new))
    }

    /// The picked parts of the checklists as they are to be here, each with its version.
    fn picked_lists(&self, keep: &HashMap<u64, u64>) -> Vec<(PathBuf, Checklist, ListVersion)> {
        let mut lists = Vec::new();
        for (path, ids) in &self.pick.lists {
            let Some(mother) = self.stock.list(path) else {
                continue;
            };
            let mut list = mother.clone();
            list.groups.retain(|group| ids.contains(&group.id));
            for group in &mut list.groups {
                group.steps.retain(|step| ids.contains(&step.id));
            }
            lists.push((path.clone(), list));
        }
        let mut ids = NewIds::default();
        let owns: Vec<_> = lists.iter_mut().map(|(_, list)| ids.renew(list)).collect();
        let mut out = Vec::with_capacity(lists.len());
        for ((path, mut list), own) in lists.into_iter().zip(owns) {
            retag(&mut list, keep);
            ids.aim(&mut list, &own, &HashSet::new());
            let is = versions(&self.stock.id, &list, &own);
            list.library = None;
            list.taken.clear();
            out.push((path, list, is));
        }
        out
    }

    fn bring_lists(&mut self, keep: &HashMap<u64, u64>) {
        let mut picked = self.picked_lists(keep);
        for (path, into) in std::mem::take(&mut self.lists) {
            let Some(at) = picked.iter().position(|(held, ..)| *held == path) else {
                continue;
            };
            let (_, mut list, is) = picked.swap_remove(at);
            list.id = new_id();
            list.revision = 1;
            let made = self.write_new_list(&path, &into, &mut list, is);
            match made {
                Ok(to) => {
                    if let Some((_, names)) = self.arrived.iter_mut().find(|(at, _)| *at == into) {
                        names.push(key_name(&to));
                    }
                    self.placed.push((path, to.clone()));
                    self.done.made.push(to);
                }
                Err(error) => self.failed(error),
            }
        }
    }

    fn write_new_list(
        &self,
        from: &Path,
        into: &Path,
        list: &mut Checklist,
        mut is: ListVersion,
    ) -> Result<PathBuf, Error> {
        if self.tracked {
            is.base = self.keep_base(from)?;
            list.library = Some(is);
        }
        let name = key_name(from);
        new_names::make_new(self.root, into, split_name(&name), |to| {
            new_names::put_new(to, |tmp| write_list(self.root, tmp, list))
        })
    }

    fn keep_base(&self, from: &Path) -> Result<String, Error> {
        let Some(held) = self.stock.list(from) else {
            return Ok(String::new());
        };
        keep_base(self.root, &self.stock.base_of(from, held))
    }

    /// Writes down the tags of what came, and where it is from.
    fn note_items(&self, keep: &HashMap<u64, u64>, into: &Path) -> Result<(), Error> {
        let origins: Vec<_> = self
            .placed
            .iter()
            .filter(|_| self.tracked)
            .filter_map(|(from, to)| self.origin_of(from, to))
            .collect();
        let _lock = lock_shared(self.root, PROJECT_LOCK)?;
        let mut state = load_writable(self.root)?.state;
        for (from, to) in &self.placed {
            let tags = self.stock.tags_of(from).iter();
            let tags: Vec<u64> = tags.filter_map(|tag| keep.get(tag).copied()).collect();
            if !tags.is_empty() {
                let held = state.file_tags.entry(signoff_key(self.root, to));
                let held = held.or_default();
                held.extend(tags);
                held.sort_unstable();
                held.dedup();
            }
        }
        for (to, origin) in origins {
            let key = signoff_key(self.root, &to);
            state.origins.items.entry(key).or_insert(origin);
        }
        if self.tracked {
            self.note_library(&mut state, signoff_key(self.root, into));
        }
        write_project_state(self.root, &state)
    }

    fn note_library(&self, state: &mut ProjectState, place: String) {
        let held = state.origins.libraries.entry(self.stock.id.clone());
        let held = held.or_insert_with(|| {
            // What is not published yet has no id, and is not new later all the same.
            let all = Pick::all(self.stock);
            let all = all.items.iter().chain(all.lists.keys());
            let early = all.filter(|path| !self.stock.published.contains_key(*path));
            let mut known = self.stock.known.clone();
            known.extend(early.map(|path| early_id(&self.stock.root, path)));
            LibraryOrigin {
                name: self.stock.name.clone(),
                version: self.stock.version,
                known,
                place: String::new(),
            }
        });
        // What came and is deleted later is not offered as new.
        let came = self.placed.iter().map(|(from, _)| from);
        held.known.extend(came.map(|from| {
            let published = self.stock.published.get(from);
            published.map_or_else(|| early_id(&self.stock.root, from), |(id, ..)| id.clone())
        }));
        // Steps for a checklist are put nowhere: the first folder that is chosen counts.
        if held.place.is_empty() {
            held.place = place;
        }
    }

    fn origin_of(&self, from: &Path, to: &Path) -> Option<(PathBuf, ItemOrigin)> {
        if is_list_path(from) {
            return None;
        }
        let early = (early_id(&self.stock.root, from), Version::default(), 0);
        let (id, version, at) = self.stock.published.get(from).unwrap_or(&early);
        let content = if to.is_dir() {
            String::new()
        } else {
            hash_file_sha256(to, &mut |_| {})?
        };
        let tags = self.stock.tags.iter();
        let own = self.stock.tags_of(from);
        let origin = ItemOrigin {
            library: self.stock.id.clone(),
            id: id.clone(),
            version: *version,
            at: *at,
            content,
            tags: tags
                .filter(|tag| own.contains(&tag.id))
                .map(|tag| tag_guid(&self.stock.id, tag))
                .collect(),
        };
        Some((to.to_path_buf(), origin))
    }

    /// Adds the picked groups to the end of the checklist at `dest`.
    fn fill_list(&mut self, dest: &Path) -> Result<(), Error> {
        let root = find_project_root(dest).ok_or_else(|| Error::NotProject(dest.to_path_buf()))?;
        // Before any tag is made: a signed one takes nothing.
        let _lock = lock_checklist(dest, &root)?.kept();
        let keep = self.bring_tags(false)?;
        let mut list = load_checklist(dest)?;
        for (from, incoming, mut is) in self.picked_lists(&keep) {
            if self.tracked {
                is.base = self.keep_base(&from)?;
                list.taken.push(is);
            }
            list.groups.extend(incoming.groups);
            self.placed.push((from, dest.to_path_buf()));
        }
        list.revision = list.revision.saturating_add(1);
        write_list(&root, dest, &mut list)?;
        stamp_files(&root, &[dest.to_path_buf()], self.actor, Stamping::Saved);
        self.done.list = Some(list);
        if self.tracked {
            let _lock = lock_shared(&root, PROJECT_LOCK)?;
            let mut state = load_writable(&root)?.state;
            self.note_library(&mut state, String::new());
            write_project_state(&root, &state)?;
        }
        Ok(())
    }
}

pub(super) const EARLY: &str = "early:";

/// Stands for the id of an item that the library was not published with yet.
pub(super) fn early_id(root: &Path, path: &Path) -> String {
    format!("{EARLY}{}", signoff_key(root, path))
}

/// Makes these tags of the library `library` in the project, unless it has one of the name, or
/// took that very one before. Their ids here, by the ids they have in the library.
pub(super) fn add_tags<'a>(
    root: &Path,
    library: &str,
    tags: impl Iterator<Item = &'a ProjectTag>,
    tracked: bool,
) -> Result<HashMap<u64, u64>, Error> {
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut state = load_writable(root)?.state;
    let mut keep = HashMap::new();
    for tag in tags {
        keep.insert(tag.id, tag_here(&mut state, library, tag, tracked));
    }
    write_project_state(root, &state)?;
    Ok(keep)
}

/// The id that a library's tag has in the project, which gets it if it has none like it.
pub(super) fn tag_here(
    state: &mut ProjectState,
    library: &str,
    tag: &ProjectTag,
    tracked: bool,
) -> u64 {
    let guid = tag_guid(library, tag);
    let name = tag.name.trim().to_lowercase();
    let same = |held: &&ProjectTag| held.name.trim().to_lowercase() == name;
    let taken = state.origins.tags.iter();
    let taken = taken.filter(|from| from.library == library && from.id == guid);
    let taken: Vec<u64> = taken.map(|from| from.here).collect();
    let held = state.tags.iter().find(same);
    let held = held.or_else(|| state.tags.iter().find(|held| taken.contains(&held.id)));
    let id = if let Some(held) = held {
        held.id
    } else {
        let id = super::tags::next_tag(state);
        state.tags.push(ProjectTag {
            id,
            guid: new_id(),
            ..tag.clone()
        });
        id
    };
    if tracked && !taken.contains(&id) {
        state.origins.tags.push(TagOrigin {
            library: library.to_owned(),
            id: guid,
            here: id,
        });
    }
    id
}

/// Which version the parts of `list` are, as a copy whose ids `own` has by the library's.
pub(super) fn versions(
    library: &str,
    list: &Checklist,
    own: &HashMap<String, String>,
) -> ListVersion {
    // One dropped into the library from elsewhere says another's version until it is published.
    let was = list.library.as_ref();
    let was = was.filter(|was| was.library == library && was.id == list.id);
    let parts = own.iter().map(|(mother, here)| {
        let part = was.and_then(|was| was.parts.get(mother));
        let part = PartVersion {
            id: mother.clone(),
            version: part.map_or_default(|part| part.version),
            at: part.map_or(0, |part| part.at),
        };
        (here.clone(), part)
    });
    ListVersion {
        library: library.to_owned(),
        id: list.id.clone(),
        version: was.map_or_default(|was| was.version),
        at: was.map_or(0, |was| was.at),
        parts: parts.collect(),
        base: String::new(),
    }
}

/// The folder called `name` in `into`, however its name is written there, or a new one. Whether it
/// is new.
pub(super) fn open_folder(
    root: &Path,
    into: &Path,
    name: &str,
    made: bool,
) -> Result<(PathBuf, bool), Error> {
    let name = clean_name(name)?;
    let entries = fs::read_dir(into).map_err(|e| Error::io(into, e))?;
    let held = entries.flatten().find(|entry| {
        let held = entry.file_name().to_string_lossy().to_lowercase();
        held == name.to_lowercase() && entry.path().is_dir()
    });
    if let Some(held) = held {
        return Ok((held.path(), false));
    }
    let path = unique_child(into, &name, "");
    if !made {
        forget_former(root, &path)?;
    }
    fs::create_dir(&path).map_err(|e| Error::io(&path, e))?;
    Ok((path, true))
}

/// A free name in `into` for a copy of `from`.
pub(super) fn free_name(into: &Path, from: &Path) -> PathBuf {
    let name = key_name(from);
    let (stem, ext) = split_name(&name);
    unique_child(into, stem, ext)
}

/// Copies a library's file to `into`, which was `made` just now or was there.
pub(super) fn copy_file(
    root: &Path,
    from: &Path,
    into: &Path,
    made: bool,
) -> Result<PathBuf, Error> {
    if made {
        let to = free_name(into, from);
        return new_names::copy_new(from, &to).map(|()| to);
    }
    new_names::copy_into(root, from, into)
}

/// Which library item the file or folder at `path` of a project is, if it was taken from one.
#[must_use]
pub fn item_origin(path: &Path) -> Option<(String, ItemOrigin)> {
    let root = find_project_root(path)?;
    let state = load_project(&root).ok()?.state;
    let origin = state.origins.items.get(&signoff_key(&root, path));
    let origin = origin.filter(|origin| !origin.id.starts_with(EARLY))?;
    let library = state.origins.libraries.get(&origin.library);
    let name = library.map_or_else(String::new, |library| library.name.clone());
    Some((name, origin.clone()))
}

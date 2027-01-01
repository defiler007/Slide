// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Libraries: folders like a project's that projects are made from, and their versions.
//!
//! Publishing gives the library its next version. An item that is new or changed gets that number
//! too; the others keep theirs, so an item's version is the library version it last changed in.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::links::{Way, is_link};
use super::places::place_in;
use super::{
    Actor, BTreeMap, Checklist, DATA_DIR, Deserialize, Error, FORMAT_VERSION, HISTORY_DIR,
    LIBRARY_EXT, LOCKS_DIR, Member, MemberStatus, OpenProject, PROJECT_FORMAT, PROJECT_LOCK, Path,
    PathBuf, ProjectDetails, ProjectFile, ProjectState, Role, Serialize, Sha256, adopt_all_lists,
    append_history, clean_name, collect_list_paths, copies, docs_dir, ensure_docs, fs,
    hash_file_sha256, hex_bytes, is_list_path, is_passing, load_checklist, load_project,
    lock_checklist, lock_shared, mark_inventoried, new_id, read_json, relocate_keys,
    require_identity, require_structure, signoff_key, slide_file_in, stamp_path, unix_now,
    write_json, write_project_state,
};
use crate::Version;
use crate::format::{LibraryInfo, ListVersion, PartVersion, Release};
use sha2::Digest as _;

/// What was published last: one entry for each item, in `.slide-data`.
const RECORD: &str = "library.json";
const LIBRARY_LOCK: &str = "library.lock";

/// One library in the libraries folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySummary {
    /// Its folder.
    pub root: PathBuf,
    /// Its name.
    pub name: String,
    /// Its id. Empty for a plain folder of checklists that is not set up as a library yet.
    pub id: String,
    /// What it says about itself.
    pub info: LibraryInfo,
    /// How many checklists it has.
    pub lists: usize,
    /// Whether it asks for a password before it is edited.
    pub protected: bool,
}

impl LibrarySummary {
    /// Whether it can be edited in Slide. A plain folder of checklists has to be set up first.
    #[must_use]
    pub const fn is_set_up(&self) -> bool {
        !self.id.is_empty()
    }
}

/// What an item of a library is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// A folder.
    Folder,
    /// Any file that is no checklist.
    File,
    /// A checklist.
    Checklist,
}

/// How an item differs from the version published last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// It is not in it.
    New,
    /// It says something else, is elsewhere, or has another name or other tags.
    Changed,
    /// It is only in that version.
    Removed,
}

/// One item that differs from the version published last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryChange {
    /// Where it is, relative to the library's documents.
    pub path: String,
    /// What it is.
    pub item: ItemKind,
    /// How it differs.
    pub change: ChangeKind,
}

/// Which version an item is of, and of what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemVersion {
    /// The library's name.
    pub library_name: String,
    /// The library's id.
    pub library: String,
    /// The item's id in the library.
    pub id: String,
    /// The library version it last changed in.
    pub version: Version,
    /// When that was published, in Unix seconds.
    pub at: u64,
}

/// What publishing came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    /// The library's new version.
    pub version: Version,
    /// Files that could not carry their version in themselves, such as signed ones.
    pub unmarked: Vec<PathBuf>,
}

/// Gives a file's bytes with its version in them, where its type has a place for it. `Ok(None)` if
/// it has none; an error if the file must not be changed, such as a signed one.
pub type MarkFile<'a> = &'a dyn Fn(&Path, &ItemVersion) -> Result<Option<Vec<u8>>, MarkRefused>;

/// Why a file did not get its version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkRefused {
    /// It must not be written, such as a signed file.
    Never,
    /// It could not be read or written just now: the next version tries again.
    NotNow,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Items {
    format: u32,
    pub(super) items: BTreeMap<String, Item>,
}

/// An item as it was published.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Item {
    /// Relative to the library's folder, and followed when Slide moves it.
    pub(super) path: String,
    /// Something else has its place by now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) gone: bool,
    pub(super) kind: ItemKind,
    pub(super) version: Version,
    pub(super) at: u64,
    /// What it held, to know a file again that another program moved.
    content: String,
    /// Everything that makes it another version: name, folder, tags and content.
    look: String,
    /// The file itself does not say its version yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unmarked: bool,
    /// The same for a checklist's groups and steps.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    parts: BTreeMap<String, String>,
    /// Where it was when it was first published: what was taken before that knows it by its place.
    /// Empty if that is not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    first: String,
}

/// An item as it is now.
struct Seen {
    path: PathBuf,
    id: String,
    kind: ItemKind,
    content: String,
    look: String,
    parts: BTreeMap<String, String>,
    /// The version a checklist says it is.
    says: Option<Version>,
    was: Option<Item>,
}

impl Seen {
    fn change(&self) -> Option<ChangeKind> {
        match &self.was {
            None => Some(ChangeKind::New),
            Some(was) => (was.look != self.look).then_some(ChangeKind::Changed),
        }
    }

    /// Where it was when it was first published, for [`Item::first`].
    fn first(&self, root: &Path) -> String {
        let was = self.was.as_ref();
        was.map_or_else(|| signoff_key(root, &self.path), |was| was.first.clone())
    }

    /// Whether the item itself does not say the version it has, though it did not change: it was in
    /// use, or a publishing that failed half way gave it a number that never came to be.
    fn says_another(&self) -> bool {
        self.was.as_ref().is_some_and(|was| {
            was.unmarked || self.says.is_some_and(|version| version != was.version)
        })
    }
}

/// Whether the folder at `root` is a library.
pub(super) fn is_library(root: &Path) -> bool {
    load_project(root).is_ok_and(|project| project.state.library.is_some())
}

/// Whether `folder` is a project that is no library, whose checklists are one client's.
pub(super) fn is_client_project(folder: &Path) -> bool {
    slide_file_in(folder).is_some() && !is_library(folder)
}

/// Whether anything was answered in `list`, or it was signed.
pub(super) fn holds_answers(list: &Checklist) -> bool {
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    list.sign_off.is_some() || steps.any(|step| step.answer != crate::Answer::default())
}

/// Takes the answers and the sign-off out of `list`.
pub(super) fn clear_answers(list: &mut Checklist) {
    for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
        step.answer = crate::Answer::default();
    }
    list.sign_off = None;
}

pub(super) fn hash_of(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.len().to_le_bytes());
        hash.update(part.as_bytes());
    }
    hex_bytes(&hash.finalize())
}

fn record_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(RECORD)
}

pub(super) fn read_record(root: &Path) -> Result<Items, Error> {
    match read_json(&record_path(root)) {
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(Items::default())
        }
        read => read,
    }
}

pub(super) fn load_library(root: &Path) -> Result<(OpenProject, LibraryInfo), Error> {
    let project = load_project(root)?;
    let info = project
        .state
        .library
        .clone()
        .ok_or_else(|| Error::NotLibrary(root.to_path_buf()))?;
    Ok((project, info))
}

fn lead(actor: &Actor) -> Member {
    Member {
        account: actor.account.clone(),
        name: actor.name.clone(),
        initials: actor.initials.trim().to_owned(),
        role: Role::Admin,
        status: MemberStatus::Approved,
    }
}

/// Writes the files that make the folder at `root` a library.
fn found(root: &Path, name: &str, actor: &Actor) -> Result<(), Error> {
    let data = root.join(DATA_DIR);
    for folder in [data.join(HISTORY_DIR), data.join(LOCKS_DIR), docs_dir(root)] {
        fs::create_dir_all(&folder).map_err(|e| Error::io(&folder, e))?;
    }
    let id = new_id();
    let state = ProjectState {
        format: FORMAT_VERSION,
        id: id.clone(),
        name: name.to_owned(),
        members: vec![lead(actor)],
        reserved_initials: Vec::new(),
        policies: crate::ProjectPolicies::default(),
        setup_done: true,
        details: ProjectDetails::default(),
        tags: Vec::new(),
        retired_tags: Vec::new(),
        retired_guids: Vec::new(),
        sign_rules: crate::SignRules::default(),
        archived: None,
        checks_kept: false,
        file_tags: BTreeMap::new(),
        library: Some(LibraryInfo {
            author: actor.name.trim().to_owned(),
            ..LibraryInfo::default()
        }),
        password: None,
        origins: crate::Origins::default(),
        notes_origins: false,
        numbers: None,
    };
    write_project_state(root, &state)?;
    let slide = ProjectFile {
        format: PROJECT_FORMAT,
        id,
        name: name.to_owned(),
    };
    write_json(&entry_file(root, name), &slide)?;
    mark_inventoried(root);
    append_history(root, actor, "create_library", name, "created the library")
}

/// The entry file of the library called `name` at `root`.
fn entry_file(root: &Path, name: &str) -> PathBuf {
    root.join(format!("{name}.{LIBRARY_EXT}"))
}

/// Gives a library from before libraries had a file type of their own that type: its entry file was
/// a project's `.slide`. One that cannot be renamed keeps working as it is.
fn name_as_library(root: &Path) {
    let Some(old) = slide_file_in(root) else {
        return;
    };
    let new = old.with_extension(LIBRARY_EXT);
    if old != new && !new.exists() {
        let _ = fs::rename(&old, &new);
    }
}

/// Makes an empty library called `name` in the libraries folder.
///
/// # Errors
///
/// Fails when the name is taken or cannot be used, or the folder cannot be written.
pub fn create_library(folder: &Path, name: &str, actor: &Actor) -> Result<PathBuf, Error> {
    require_identity(actor)?;
    let name = clean_name(name)?;
    let root = folder.join(&name);
    if root.exists() {
        return Err(Error::ProjectExists(root));
    }
    fs::create_dir_all(folder).map_err(|e| Error::io(folder, e))?;
    fs::create_dir(&root).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => Error::ProjectExists(root.clone()),
        _ => Error::io(&root, error),
    })?;
    found(&root, &name, actor)?;
    Ok(root)
}

/// Makes a plain folder of checklists a library. Its files move to the library's documents.
///
/// # Errors
///
/// Fails when the folder is a project or a library already, or cannot be written.
pub fn set_up_library(root: &Path, actor: &Actor) -> Result<(), Error> {
    require_identity(actor)?;
    if root.join(DATA_DIR).exists() || slide_file_in(root).is_some() {
        return Err(Error::ProjectExists(root.to_path_buf()));
    }
    let name = root
        .file_name()
        .ok_or_else(|| Error::NotProject(root.to_path_buf()))?
        .to_string_lossy()
        .into_owned();
    found(root, &clean_name(&name)?, actor)?;
    ensure_docs(root)?;
    // Checklists taken from a finished project still hold that client's answers.
    let mut lists = Vec::new();
    collect_list_paths(&docs_dir(root), &mut lists);
    for path in lists {
        if let Ok(mut list) = load_checklist(&path)
            && holds_answers(&list)
        {
            super::write_list(root, &path, &mut list)?;
        }
    }
    stamp_path(root, &docs_dir(root), actor);
    Ok(())
}

/// The libraries in `folder`, by name. A project that was put there is none. Without a folder there
/// are none.
///
/// # Errors
///
/// [`Error::LibrariesAway`] when the folder cannot be read, such as on a drive that is away.
pub fn libraries(folder: &Path) -> Result<Vec<LibrarySummary>, Error> {
    if folder.as_os_str().is_empty() {
        return Ok(Vec::new());
    }
    let found = super::list_libraries(folder)?
        .into_iter()
        .filter_map(|name| {
            let root = folder.join(&name);
            let mut lists = Vec::new();
            let (name, id, info, protected) = if slide_file_in(&root).is_some() {
                let (project, info) = load_library(&root).ok()?;
                {
                    let state = project.state;
                    (state.name, state.id, info, state.password.is_some())
                }
            } else {
                (name, String::new(), LibraryInfo::default(), false)
            };
            let docs = docs_dir(&root);
            collect_list_paths(if docs.is_dir() { &docs } else { &root }, &mut lists);
            Some(LibrarySummary {
                root,
                name,
                id,
                info,
                lists: lists.len(),
                protected,
            })
        })
        .collect();
    Ok(found)
}

/// Lets the person work in a library: whoever may open it for editing may change everything in it.
///
/// # Errors
///
/// Fails when this is no library, the person has no name, or it cannot be written.
pub fn join_library(root: &Path, actor: &Actor) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let (project, _) = load_library(root)?;
    name_as_library(root);
    let me = lead(actor);
    if project.state.member(&actor.account) == Some(&me) {
        return Ok(project.state);
    }
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut state = load_library(root)?.0.state;
    state
        .members
        .retain(|held| !held.account.eq_ignore_ascii_case(&actor.account));
    state.members.push(me);
    write_project_state(root, &state)?;
    Ok(state)
}

/// Writes what a library says about itself. Its version and releases stay.
///
/// # Errors
///
/// Fails when this is no library, or it cannot be written.
pub fn save_library_info(
    root: &Path,
    info: LibraryInfo,
    actor: &Actor,
) -> Result<ProjectState, Error> {
    require_structure(root, actor)?;
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let (project, held) = load_library(root)?;
    let mut state = project.state;
    state.library = Some(LibraryInfo {
        version: held.version,
        releases: held.releases,
        ..info
    });
    write_project_state(root, &state)?;
    append_history(
        root,
        actor,
        "library_info",
        &state.name,
        "changed the library's details",
    )?;
    Ok(state)
}

/// Renames a folder, once whatever was just closed in it has let go of it.
fn rename_soon(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..20 {
        match fs::rename(from, to) {
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            done => return done,
        }
    }
    fs::rename(from, to)
}

/// The folder a library called `name` goes to, instead of `root`.
///
/// # Errors
///
/// Fails when the name is taken or cannot be used.
pub fn check_library_name(root: &Path, name: &str) -> Result<PathBuf, Error> {
    let name = clean_name(name)?;
    let dest = root.with_file_name(&name);
    let recase = root
        .file_name()
        .is_some_and(|held| held.to_string_lossy().to_lowercase() == name.to_lowercase());
    if dest.exists() && !recase {
        return Err(Error::ProjectExists(dest));
    }
    Ok(dest)
}

/// Gives a library and its folder another name. Its id stays. Whoever does it works in the library
/// from then on, as if they had opened it.
///
/// # Errors
///
/// Fails when the name is taken or cannot be used, or something in the folder is in use.
pub fn rename_library(root: &Path, name: &str, actor: &Actor) -> Result<PathBuf, Error> {
    let name = clean_name(name)?;
    let (project, _) = load_library(root)?;
    if project.state.name == name {
        return Ok(root.to_path_buf());
    }
    let dest = check_library_name(root, &name)?;
    let mut state = join_library(root, actor)?;
    if dest != root {
        rename_soon(root, &dest).map_err(|e| Error::io(root, e))?;
    }
    let old = slide_file_in(&dest);
    state.name.clone_from(&name);
    let slide = ProjectFile {
        name: name.clone(),
        ..project.file
    };
    let next = entry_file(&dest, &name);
    if let Some(old) = old.filter(|old| *old != next) {
        fs::rename(&old, &next).map_err(|e| Error::io(&old, e))?;
    }
    write_json(&next, &slide)?;
    write_project_state(&dest, &state)?;
    append_history(&dest, actor, "rename_library", &name, "renamed the library")?;
    Ok(dest)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), Error> {
    copy_on_way(from, to, &Way::from(from))
}

fn copy_on_way(from: &Path, to: &Path, way: &Way<'_>) -> Result<(), Error> {
    fs::create_dir_all(to).map_err(|e| Error::io(to, e))?;
    for entry in fs::read_dir(from).map_err(|e| Error::io(from, e))? {
        let entry = entry.map_err(|e| Error::io(from, e))?;
        let (path, name) = (entry.path(), entry.file_name());
        if is_passing(&name.to_string_lossy()) {
            continue;
        }
        if path.is_dir() {
            let copy = |way: &Way<'_>| copy_on_way(&path, &to.join(name), way);
            super::go_copying(way, &entry, to, copy).transpose()?;
        } else {
            fs::copy(&path, to.join(name)).map_err(|e| Error::io(&path, e))?;
        }
    }
    Ok(())
}

/// Makes a library of its own from a copy of the one at `root`: everything in it gets a new id, and
/// its versions start again. Projects made from the first one take nothing from the copy.
///
/// # Errors
///
/// Fails when the name is taken or cannot be used, or a file cannot be copied.
pub fn duplicate_library(root: &Path, name: &str, actor: &Actor) -> Result<PathBuf, Error> {
    let (project, info) = load_library(root)?;
    let folder = root
        .parent()
        .ok_or_else(|| Error::NotProject(root.to_path_buf()))?;
    let dest = create_library(folder, name, actor)?;
    let made = || {
        copy_tree(&docs_dir(root), &docs_dir(&dest))?;
        let mut state = load_project(&dest)?.state;
        state.tags = project.state.tags;
        state.retired_tags = project.state.retired_tags;
        for tag in &mut state.tags {
            tag.guid = new_id();
        }
        state.file_tags = project.state.file_tags;
        state.password = project.state.password;
        state.library = Some(LibraryInfo {
            version: Version::default(),
            releases: Vec::new(),
            ..info
        });
        write_project_state(&dest, &state)?;
        super::copy_tree_order(root, &dest);
        let mut lists = Vec::new();
        collect_list_paths(&docs_dir(&dest), &mut lists);
        copies::reidentify_all(&dest, lists, Some(root), Some(actor))?;
        stamp_path(&dest, &docs_dir(&dest), actor);
        Ok(())
    };
    match made() {
        Ok(()) => Ok(dest),
        Err(error) => {
            // Half a library must not pass for a whole one.
            let _ = fs::remove_dir_all(&dest);
            Err(error)
        }
    }
}

/// A checklist without what a published one never has: answers, sign-off and the marks of a save.
fn as_published(list: &Checklist) -> Checklist {
    let mut list = list.clone();
    clear_answers(&mut list);
    list
}

/// What a checklist's groups and steps say, by id, and what it says itself.
pub(super) fn looks(list: &Checklist) -> (BTreeMap<String, String>, String) {
    let list = as_published(list);
    let mut parts = BTreeMap::new();
    let mut order = vec![list.title.clone()];
    for group in list.groups {
        let steps = group.steps;
        let bare = crate::Group {
            steps: Vec::new(),
            ..group
        };
        order.push(bare.id.clone());
        parts.insert(bare.id.clone(), hash_of(&[&json(&bare)]));
        for step in steps {
            order.push(step.id.clone());
            parts.insert(step.id.clone(), hash_of(&[&json(&step)]));
        }
    }
    let all: Vec<&str> = order
        .iter()
        .chain(parts.values())
        .map(String::as_str)
        .collect();
    let whole = hash_of(&all);
    (parts, whole)
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// Every folder and file under `dir`, each after the folder it is in.
fn walk(dir: &Path, way: &Way<'_>, out: &mut Vec<(PathBuf, ItemKind)>) -> Result<(), Error> {
    let entries = fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    let mut paths: Vec<(PathBuf, bool)> = entries
        .flatten()
        .filter(|entry| !is_passing(&entry.file_name().to_string_lossy()))
        .map(|entry| (entry.path(), is_link(&entry)))
        .collect();
    paths.sort();
    for (path, is_link) in paths {
        if path.is_dir() {
            out.push((path.clone(), ItemKind::Folder));
            way.go(&path, is_link, |way| walk(&path, way, out))
                .transpose()?;
        } else if super::conflict_of(&path).is_some() {
            // People decide first which of the two counts.
        } else if is_list_path(&path) {
            out.push((path, ItemKind::Checklist));
        } else {
            out.push((path, ItemKind::File));
        }
    }
    Ok(())
}

/// What a file or checklist holds.
fn contents(
    path: &Path,
    kind: ItemKind,
) -> Result<(String, String, BTreeMap<String, String>), Error> {
    match kind {
        ItemKind::Folder => Ok((String::new(), String::new(), BTreeMap::new())),
        ItemKind::Checklist => {
            let list = load_checklist(path)?;
            let (parts, look) = looks(&list);
            Ok((list.id, look, parts))
        }
        ItemKind::File => {
            let hash = hash_file_sha256(path, &mut |_| {})
                .ok_or_else(|| Error::io(path, std::io::Error::other("the file cannot be read")))?;
            Ok((String::new(), hash, BTreeMap::new()))
        }
    }
}

/// An item that still is as it was published.
pub(super) struct Stable {
    pub(super) path: PathBuf,
    pub(super) kind: ItemKind,
    pub(super) version: Version,
    pub(super) at: u64,
    /// The SHA-256 of a file, or how a checklist looks.
    pub(super) content: String,
    /// Where it was when it was first published, or is now if that is not known.
    pub(super) first: PathBuf,
}

/// What a library offers.
pub(super) struct PublishedItems {
    pub(super) stable: BTreeMap<String, Stable>,
    /// The ids of all that was published last.
    pub(super) record: BTreeSet<String>,
    /// What was changed since or cannot be read, by name.
    pub(super) waiting: Vec<String>,
    /// The groups and steps of the checklists that cannot be read.
    pub(super) unread: BTreeSet<String>,
}

pub(super) fn published_items(root: &Path) -> Result<PublishedItems, Error> {
    let (project, _) = load_library(root)?;
    let mut unread = Vec::new();
    let (seen, gone) = survey(root, &project.state, Some(&mut unread))?;
    let mut out = PublishedItems {
        stable: BTreeMap::new(),
        record: read_record(root)?.items.into_keys().collect(),
        waiting: Vec::new(),
        unread: BTreeSet::new(),
    };
    for (path, was) in unread {
        out.waiting.push(super::key_name(&path));
        out.unread
            .extend(was.into_iter().flat_map(|was| was.parts.into_keys()));
    }
    for item in seen {
        match (&item.was, item.change()) {
            (Some(was), None) => {
                let first = place_in(root, &was.first).unwrap_or_else(|| item.path.clone());
                let is = Stable {
                    path: item.path,
                    first,
                    kind: item.kind,
                    version: was.version,
                    at: was.at,
                    content: item.content,
                };
                out.stable.insert(item.id, is);
            }
            _ => out.waiting.push(super::key_name(&item.path)),
        }
    }
    let gone = gone.iter().map(|(_, item)| Path::new(&item.path));
    out.waiting.extend(gone.map(super::key_name));
    Ok(out)
}

/// What was published and is no longer there, by id.
type Gone = Vec<(String, Item)>;

/// What cannot be read, with what was published of it.
type Unread = Vec<(PathBuf, Option<Item>)>;

/// Everything in the library, with what was published of it, and what is no longer there, by id.
/// What cannot be read goes into `unread`; without that, it is an error.
fn survey(
    root: &Path,
    state: &ProjectState,
    mut unread: Option<&mut Unread>,
) -> Result<(Vec<Seen>, Gone), Error> {
    let mut held = read_record(root)?.items;
    let mut paths = Vec::new();
    let docs = docs_dir(root);
    walk(&docs, &Way::from(&docs), &mut paths)?;
    let here: HashSet<String> = paths
        .iter()
        .map(|(path, _)| signoff_key(root, path))
        .collect();
    let mut ids: HashMap<PathBuf, String> = HashMap::new();
    let mut seen = Vec::with_capacity(paths.len());
    for (path, kind) in paths {
        let key = signoff_key(root, &path);
        let (own, content, parts) = match (contents(&path, kind), &mut unread) {
            (Ok(read), _) => read,
            (Err(_), Some(unread)) => {
                let mut was = held.iter();
                let was = was.find(|(_, item)| item.path == key && !item.gone);
                let was = was.map(|(id, _)| id.clone());
                unread.push((path, was.and_then(|id| held.remove(&id))));
                continue;
            }
            (Err(error), None) => return Err(error),
        };
        let id = if kind == ItemKind::Checklist {
            own
        } else {
            let mut known = held.iter().filter(|(_, item)| item.kind == kind);
            known
                .clone()
                .find(|(_, item)| item.path == key && !item.gone)
                // Moved by another program: the same content, and nothing is where it was.
                .or_else(|| {
                    known.find(|(_, item)| {
                        kind == ItemKind::File
                            && item.content == content
                            && (item.gone || !here.contains(&item.path))
                    })
                })
                .map_or_else(new_id, |(id, _)| id.clone())
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let above = path.parent().and_then(|above| ids.get(above));
        let tags = state.file_tags.get(&key);
        let mut tags: Vec<String> = tags.into_iter().flatten().map(u64::to_string).collect();
        tags.sort();
        let look = hash_of(&[
            &name,
            above.map_or("", String::as_str),
            &tags.join(","),
            &content,
        ]);
        ids.insert(path.clone(), id.clone());
        let was = held.remove(&id);
        let says = (kind == ItemKind::Checklist && was.is_some())
            .then(|| load_checklist(&path).ok()?.library)
            .flatten()
            .map(|says| says.version);
        seen.push(Seen {
            path,
            id,
            kind,
            content,
            look,
            parts,
            says,
            was,
        });
    }
    Ok((seen, held.into_iter().collect()))
}

pub(super) fn shown_key(key: &str) -> String {
    let docs = format!("{}/", super::DOCS_DIR);
    key.strip_prefix(&docs).unwrap_or(key).to_owned()
}

/// What publishing the library now would change, in the order of its folders.
///
/// # Errors
///
/// Fails when this is no library or something in it cannot be read.
pub fn library_changes(root: &Path) -> Result<Vec<LibraryChange>, Error> {
    let (project, _) = load_library(root)?;
    let (seen, gone) = survey(root, &project.state, None)?;
    let removed = gone.into_iter().map(|(_, item)| LibraryChange {
        path: shown_key(&item.path),
        item: item.kind,
        change: ChangeKind::Removed,
    });
    Ok(seen
        .iter()
        .filter_map(|item| {
            Some(LibraryChange {
                path: shown_key(&signoff_key(root, &item.path)),
                item: item.kind,
                change: item.change()?,
            })
        })
        .chain(removed)
        .collect())
}

/// Publishes the library as `version`. `mark` writes a file's version into the file itself.
///
/// # Errors
///
/// Fails when nothing changed since the last version, `version` is not higher than it, something in
/// the library cannot be read, or it cannot be written.
pub fn publish_library(
    root: &Path,
    version: Version,
    note: &str,
    actor: &Actor,
    mark: MarkFile<'_>,
) -> Result<Published, Error> {
    require_structure(root, actor)?;
    load_library(root)?;
    // A checklist copied in with another program has the id of the first one until then.
    adopt_all_lists(root)?;
    let _lock = lock_shared(root, LIBRARY_LOCK)?.kept();
    let (project, info) = load_library(root)?;
    let last = info.version;
    if version <= last {
        return Err(Error::VersionTooLow);
    }
    let state = project.state;
    let (seen, gone) = survey(root, &state, None)?;
    lists_are_writable(&seen)?;
    let count = |kind| {
        seen.iter()
            .filter(|item| item.change() == Some(kind))
            .count()
    };
    let release = Release {
        version,
        at: unix_now(),
        by: actor.name.trim().to_owned(),
        note: note.trim().to_owned(),
        added: count(ChangeKind::New),
        changed: count(ChangeKind::Changed),
        removed: gone.len(),
    };
    if release.added + release.changed + release.removed == 0 {
        return Err(Error::NothingToPublish);
    }
    let mut record = Items {
        format: FORMAT_VERSION,
        items: BTreeMap::new(),
    };
    let mut unmarked = Vec::new();
    for mut item in seen {
        let (is_of, at) = match (&item.was, item.change()) {
            (Some(was), None) => (was.version, was.at),
            _ => (release.version, release.at),
        };
        let mut later = false;
        if item.change().is_some() || item.says_another() {
            let is = ItemVersion {
                library_name: state.name.clone(),
                library: state.id.clone(),
                id: item.id.clone(),
                version: is_of,
                at,
            };
            match item.kind {
                ItemKind::Folder => {}
                ItemKind::Checklist => mark_list(root, &item, &is, actor)?,
                ItemKind::File => match write_mark(&item, &is, mark) {
                    Ok(false) => {}
                    Ok(true) => {
                        let (_, content, _) = contents(&item.path, item.kind)?;
                        item.look = relook(root, &item, &content, &record, &state);
                        item.content = content;
                        stamp_path(root, &item.path, actor);
                    }
                    Err(refused) => {
                        later = refused == MarkRefused::NotNow;
                        unmarked.push(item.path.clone());
                    }
                },
            }
        }
        record.items.insert(
            item.id.clone(),
            Item {
                first: item.first(root),
                path: signoff_key(root, &item.path),
                gone: false,
                kind: item.kind,
                version: is_of,
                at,
                content: item.content,
                look: item.look,
                unmarked: later,
                parts: item.parts,
            },
        );
    }
    let _state = lock_shared(root, PROJECT_LOCK)?;
    let (mut project, mut info) = load_library(root)?;
    if info.version != last {
        return Err(Error::Busy);
    }
    info.version = version;
    info.releases.push(release);
    project.state.library = Some(info);
    // The number first: were the record to fail, the next publishing takes the one after it.
    write_project_state(root, &project.state)?;
    write_json(&record_path(root), &record)?;
    append_history(
        root,
        actor,
        "publish_library",
        &format!("{} {version}", project.state.name),
        note.trim(),
    )?;
    Ok(Published { version, unmarked })
}

/// Known before a version is written anywhere: a checklist that takes none would stop it half way.
fn lists_are_writable(seen: &[Seen]) -> Result<(), Error> {
    let lists = seen.iter().filter(|item| {
        item.kind == ItemKind::Checklist && (item.change().is_some() || item.says_another())
    });
    for item in lists {
        if fs::metadata(&item.path).is_ok_and(|meta| meta.permissions().readonly()) {
            let kind = std::io::ErrorKind::PermissionDenied;
            return Err(Error::io(&item.path, kind.into()));
        }
    }
    Ok(())
}

/// Writes its version into a file. Whether there is a place for it; an error if it was left alone.
fn write_mark(item: &Seen, is: &ItemVersion, mark: MarkFile<'_>) -> Result<bool, MarkRefused> {
    let path = &item.path;
    let look = || {
        let meta = fs::metadata(path).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    };
    let before = look().ok_or(MarkRefused::NotNow)?;
    // Saved since the library was gone through: that is a change for the next version.
    let same = || contents(path, item.kind).is_ok_and(|(_, content, _)| content == item.content);
    if item.change().is_none() && !same() {
        return Err(MarkRefused::NotNow);
    }
    let Some(bytes) = mark(path, is)? else {
        return Ok(false);
    };
    if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(MarkRefused::NotNow);
    }
    super::replace_same(path, &bytes, || look() == Some(before))
        .map_err(|_error| MarkRefused::NotNow)?;
    Ok(true)
}

/// The look of a file that got its version written into it.
fn relook(root: &Path, item: &Seen, content: &str, record: &Items, state: &ProjectState) -> String {
    let above = item.path.parent().map(|above| signoff_key(root, above));
    let above = record
        .items
        .iter()
        .find(|(_, held)| Some(&held.path) == above.as_ref())
        .map_or("", |(id, _)| id.as_str());
    let name = item.path.file_name().unwrap_or_default().to_string_lossy();
    let tags = state.file_tags.get(&signoff_key(root, &item.path));
    let mut tags: Vec<String> = tags.into_iter().flatten().map(u64::to_string).collect();
    tags.sort();
    hash_of(&[&name, above, &tags.join(","), content])
}

/// Writes its version into a checklist, and those of its groups and steps.
fn mark_list(root: &Path, item: &Seen, is: &ItemVersion, actor: &Actor) -> Result<(), Error> {
    let _lock = lock_checklist(&item.path, root)?;
    let mut list = as_published(&load_checklist(&item.path)?);
    let before = list.library.take().map_or_default(|held| held.parts);
    let parts = item.parts.iter().map(|(id, look)| {
        let same = item
            .was
            .as_ref()
            .is_some_and(|was| was.parts.get(id) == Some(look));
        // One above the item's own number is from a publishing that failed.
        let held = before
            .get(id)
            .filter(|part| same && part.version <= is.version);
        let held = held.cloned();
        let part = held.unwrap_or_else(|| PartVersion {
            id: id.clone(),
            version: is.version,
            at: is.at,
        });
        (id.clone(), part)
    });
    list.library = Some(ListVersion {
        library: is.library.clone(),
        id: is.id.clone(),
        version: is.version,
        at: is.at,
        parts: parts.collect(),
        base: String::new(),
    });
    list.taken.clear();
    super::write_list(root, &item.path, &mut list)?;
    stamp_path(root, &item.path, actor);
    Ok(())
}

/// The published version of the item at `path`, in a library. `None` if it was not published yet.
#[must_use]
pub fn item_version(path: &Path) -> Option<ItemVersion> {
    let root = super::find_project_root(path)?;
    let (project, _) = load_library(&root).ok()?;
    let key = signoff_key(&root, path);
    let record = read_record(&root).ok()?;
    let own = is_list_path(path)
        .then(|| load_checklist(path).ok())
        .flatten()
        .map(|list| list.id);
    let (id, item) = record.items.into_iter().find(|(id, item)| match &own {
        Some(own) => own == id,
        None => item.path == key && !item.gone,
    })?;
    Some(ItemVersion {
        library_name: project.state.name,
        library: project.state.id,
        id,
        version: item.version,
        at: item.at,
    })
}

/// Keeps a library from being published while something in it moves. `None` in a project.
pub(super) fn lock_items(root: &Path) -> Result<Option<crate::lock::FileLock>, Error> {
    is_library(root)
        .then(|| lock_shared(root, LIBRARY_LOCK))
        .transpose()
}

/// Follows an item that Slide moved, or marks it as gone when something new takes its place.
pub(super) fn relocate_items(root: &Path, from: &Path, to: Option<&Path>) {
    if !record_path(root).exists() {
        return;
    }
    if let Ok(_lock) = lock_shared(root, LIBRARY_LOCK) {
        relocate_held(root, from, to);
    }
}

/// Gives each item of a library the path that `now` has for it, if it has one.
pub(super) fn follow_names(root: &Path, now: impl Fn(&str) -> Option<String>) {
    if !record_path(root).exists() {
        return;
    }
    let Ok(_lock) = lock_shared(root, LIBRARY_LOCK) else {
        return;
    };
    let Ok(mut record) = read_record(root) else {
        return;
    };
    let mut changed = false;
    for item in record.items.values_mut().filter(|item| !item.gone) {
        if let Some(now) = now(&item.path) {
            item.path = now;
            changed = true;
        }
    }
    if changed {
        let _ = write_json(&record_path(root), &record);
    }
}

/// As [`relocate_items`], for whoever has [`lock_items`].
pub(super) fn relocate_held(root: &Path, from: &Path, to: Option<&Path>) {
    if !record_path(root).exists() {
        return;
    }
    let Ok(mut record) = read_record(root) else {
        return;
    };
    let mut paths: BTreeMap<String, String> = record
        .items
        .iter()
        .filter(|(_, item)| !item.gone)
        .map(|(id, item)| (item.path.clone(), id.clone()))
        .collect();
    let gone = relocate_keys(&mut paths, root, from, to);
    for id in gone.values() {
        if let Some(item) = record.items.get_mut(id) {
            item.gone = true;
        }
    }
    for (path, id) in paths {
        if let Some(item) = record.items.get_mut(&id) {
            item.path = path;
        }
    }
    let _ = write_json(&record_path(root), &record);
}

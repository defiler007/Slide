// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Create, open, save and copy projects and checklists.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::changed::{FileFacts, file_facts};
use crate::format::{
    AnswerType, Checklist, ChecklistRight, FORMAT_VERSION, Group, ItemOrigin, LIST_FORMAT_TAGS,
    Member, MemberStatus, PROJECT_FORMAT, ProjectDetails, ProjectFile, ProjectPolicies,
    ProjectState, ProjectTag, Role, SignRules, Step, StepRule,
};
use crate::ids::new_id;
use crate::lock::FileLock;
use crate::rules::{Placed, Verdict, for_groups};
use crate::table::Table;
use sha2::{Digest, Sha256};

use crate::{
    DATA_DIR, DOCS_DIR, Error, FROZEN_FILE, HISTORY_DIR, LOCKS_DIR, NumberStyle, OPEN_DIR,
    PROJECT_STATE, SIGN_RULES_FILE, SIGNOFFS_FILE,
};

mod capitals;
mod checks;
mod codes;
mod conflicts;
mod copies;
mod frozen;
mod groups;
mod history;
mod import;
mod late_history;
mod late_stamps;
mod leftovers;
mod library;
mod limits;
mod links;
mod members;
mod merge;
mod new_names;
mod numbers;
mod password;
mod places;
mod settled;
mod signing;
mod tables;
mod tags;
mod told;
mod trial;
mod undo;
mod updates;

pub use capitals::follow_capitals;
use checks::{Record, missing_but, note_checks_kept, read_record};
pub use checks::{checks_lost, forget_missing, missing_files, rebuild_checks};
pub use codes::{
    NewCode, Renumber, clean_code_begin, code_begin, new_codes, recommended_code, renumber_steps,
};
use codes::{first_code, next_new_code};
pub use conflicts::{
    Difference, Differs, compare_versions, conflict_of, conflicted_copy_of, conflicted_records,
};
use copies::renew_alone;
pub use frozen::{attach_signed, keep_before_delete};
pub use groups::delete_group;
pub use history::{HistoryCache, load_history};
pub use import::{
    Cut, CutRule, ImportInto, Imported, LeftBehind, LibraryStock, Need, Pick, add_missing,
    cut_rules, import_items, import_library, item_origin, read_library,
};
pub use late_history::{late_history, write_late_history};
pub use leftovers::clear_leftovers;
pub use library::{
    ChangeKind, ItemKind, ItemVersion, LibraryChange, LibrarySummary, MarkFile, MarkRefused,
    Published, check_library_name, create_library, duplicate_library, item_version, join_library,
    libraries, library_changes, publish_library, rename_library, save_library_info, set_up_library,
};
pub use limits::TABLE_TOO_LARGE;
use links::{Way, is_link};
use places::{id_name, place_in};
use signing::{
    Unlock, check_sign_policies, folder_digest, is_archived, read_folder_digest, sign_role_of,
};
pub use signing::{
    archive_project, holds_key, list_is_locked, locked_lists, may_archive, may_unlock,
    unlock_checklist,
};

pub use members::{correct_name, set_member_role};
pub use merge::{Field, FieldNews, Value};
pub use numbers::{OtherNumber, other_numbers, save_numbers};
pub use password::{check_password, set_password};
pub use tables::{Edited, edit_table, replace_table, set_cell_tags, set_table};
pub use tags::{TagUses, delete_project_tag, tag_uses};
pub use trial::{forget_trial, hold_trial, release_trial, show_trial};
pub use undo::{ListChange, recorded, take_back};
pub use updates::{
    Held, ItemNews, LibraryNews, PartNews, Picks, RuleAt, RuleIssue, Take, UpdatePreview, Updated,
    apply_update, library_news, link_by_name, preview_update, tags_over,
};

/// Who is saving: Windows account plus the name and initials from settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor {
    /// `DOMAIN\user` or the local user name.
    pub account: String,
    /// Display name.
    pub name: String,
    /// Unique initials.
    pub initials: String,
}

impl Actor {
    /// For what Slide does by itself, in no one's name.
    const fn nobody() -> Self {
        Self {
            account: String::new(),
            name: String::new(),
            initials: String::new(),
        }
    }
}

/// A project opened from its folder.
#[derive(Clone, Debug)]
pub struct OpenProject {
    /// Folder that holds the `.slide` file.
    pub root: PathBuf,
    /// Entry file contents.
    pub file: ProjectFile,
    /// Members and policies.
    pub state: ProjectState,
}

/// One step the caller wants to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepPatch {
    /// Step id.
    pub step_id: String,
    /// Answer revision the caller last saw.
    pub expected_revision: u64,
    /// New value.
    pub value: Option<crate::AnswerValue>,
    /// New comment.
    pub comment: String,
    /// Whether the step is marked complete.
    pub complete: bool,
}

/// Result of a merge save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Written; the checklist as saved.
    Saved(Checklist),
}

/// One visible item in the project tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeItem {
    /// Full path.
    pub path: PathBuf,
    /// File or folder name.
    pub name: String,
    /// Folder.
    pub is_dir: bool,
    /// File size in bytes. Folders are 0.
    pub size: u64,
    /// Last modified, seconds since the Unix epoch.
    pub modified: Option<u64>,
    /// Children: folders, then checklists, then other files.
    pub children: Vec<Self>,
    /// The file beside it that this is a conflicted copy of: see [`conflict_of`].
    pub conflict_of: Option<PathBuf>,
}

fn tree_rank(item: &TreeItem) -> u8 {
    if item.is_dir {
        0
    } else if is_list_path(&item.path) {
        1
    } else {
        2
    }
}

/// One change recorded in the project's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEvent {
    /// Unix seconds.
    pub at: u64,
    /// Windows account.
    pub account: String,
    /// Display name.
    pub name: String,
    /// Initials.
    pub initials: String,
    /// What kind of change it was.
    pub action: String,
    /// Id, name, account or path of what was changed.
    pub target: String,
    /// The change in words. For saved answers, the ids of the steps.
    pub detail: String,
}

/// The extension of a library's entry file. A project's is `.slide`.
pub const LIBRARY_EXT: &str = "slidelib";

/// Whether `path` is an entry file: the `.slide` of a project or the `.slidelib` of a library.
#[must_use]
pub fn is_slide_path(path: &Path) -> bool {
    ext_is(path, "slide") || ext_is(path, LIBRARY_EXT)
}

/// Whether `path` is a `.list` checklist.
#[must_use]
pub fn is_list_path(path: &Path) -> bool {
    ext_is(path, "list")
}

fn ext_is(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|held| held.eq_ignore_ascii_case(ext))
}

/// Walks parents of `path` looking for a folder that holds a `.slide` file.
#[must_use]
pub fn find_project_root(path: &Path) -> Option<PathBuf> {
    let mut current = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()?.to_path_buf()
    };
    // A `.slide` file alone, such as one copied in among the documents, makes no project: the folder
    // around it is still part of the project it is in.
    let mut alone = None;
    loop {
        if slide_file_in(&current).is_some() {
            if current.join(DATA_DIR).is_dir() {
                return Some(current);
            }
            alone.get_or_insert_with(|| current.clone());
        }
        if !current.pop() {
            return alone;
        }
    }
}

/// The entry file of the project or library in the folder `root`. Disk I/O.
#[must_use]
pub fn slide_file(root: &Path) -> Option<PathBuf> {
    slide_file_in(root)
}

fn slide_file_in(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut found = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if is_slide_path(&path) {
            if path
                .file_stem()
                .is_some_and(|stem| stem.eq_ignore_ascii_case(dir.file_name().unwrap_or_default()))
            {
                return Some(path);
            }
            found = Some(path);
        }
    }
    found
}

/// Creates a project folder under `parent` named `name`. The creator is the administrator.
///
/// # Errors
///
/// Fails when identity is missing, the name is empty, the folder already holds a project, or the
/// disk cannot be written.
pub fn create_project(parent: &Path, name: &str, actor: &Actor) -> Result<OpenProject, Error> {
    create_project_with(parent, name, actor, None)
}

/// As [`create_project`], for a project that writes `numbers` like this. A style that not everyone
/// can write in is left out.
///
/// # Errors
///
/// As [`create_project`].
pub fn create_project_with(
    parent: &Path,
    name: &str,
    actor: &Actor,
    numbers: Option<NumberStyle>,
) -> Result<OpenProject, Error> {
    require_identity(actor)?;
    let name = clean_name(name)?;
    let name = name.as_str();
    let root = parent.join(name);
    if root.join(DATA_DIR).exists()
        || root.join(DOCS_DIR).exists()
        || slide_file_in(&root).is_some()
    {
        return Err(Error::ProjectExists(root));
    }
    fs::create_dir_all(&root).map_err(|e| Error::io(&root, e))?;
    let data = root.join(DATA_DIR);
    // Someone else can be making one of this name at the same moment.
    fs::create_dir(&data).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => Error::ProjectExists(root.clone()),
        _ => Error::io(&data, error),
    })?;
    fs::create_dir_all(data.join(HISTORY_DIR)).map_err(|e| Error::io(&data, e))?;
    fs::create_dir_all(data.join(LOCKS_DIR)).map_err(|e| Error::io(&data, e))?;
    let docs = docs_dir(&root);
    fs::create_dir_all(&docs).map_err(|e| Error::io(&docs, e))?;
    fs::create_dir_all(docs.join("Planning")).map_err(|e| Error::io(&docs, e))?;
    fs::create_dir_all(docs.join("Fieldwork")).map_err(|e| Error::io(&docs, e))?;
    fs::create_dir_all(docs.join("Completion")).map_err(|e| Error::io(&docs, e))?;

    let id = new_id();
    let slide = ProjectFile {
        format: PROJECT_FORMAT,
        id: id.clone(),
        name: name.to_owned(),
    };
    let state = ProjectState {
        format: FORMAT_VERSION,
        id,
        name: name.to_owned(),
        members: vec![Member {
            account: actor.account.clone(),
            name: actor.name.clone(),
            initials: actor.initials.trim().to_owned(),
            role: Role::Admin,
            status: MemberStatus::Approved,
        }],
        reserved_initials: Vec::new(),
        policies: crate::ProjectPolicies::default(),
        setup_done: false,
        details: ProjectDetails::default(),
        tags: Vec::new(),
        retired_tags: Vec::new(),
        retired_guids: Vec::new(),
        sign_rules: crate::SignRules::default(),
        archived: None,
        checks_kept: false,
        file_tags: std::collections::BTreeMap::new(),
        library: None,
        password: None,
        origins: crate::Origins::default(),
        notes_origins: true,
        numbers: numbers.filter(NumberStyle::is_sound),
    };
    write_json(&root.join(format!("{name}.slide")), &slide)?;
    write_json(&data.join(PROJECT_STATE), &state)?;
    let sample = docs.join("Planning").join("Planning.list");
    write_json(&sample, &sample_checklist())?;
    stamp_path(&root, &sample, actor);
    mark_inventoried(&root);
    append_history(&root, actor, "create_project", name, "created the project")?;
    load_project(&root)
}

fn sample_checklist() -> Checklist {
    Checklist {
        format: FORMAT_VERSION,
        id: new_id(),
        title: "Planning".into(),
        revision: 1,
        groups: vec![Group {
            id: new_id(),
            title: "Planning".into(),
            rules: Vec::new(),
            tags: Vec::new(),
            steps: vec![
                Step {
                    id: new_id(),
                    code: "PLN-001".into(),
                    text: "Have we identified the engagement risks?".into(),
                    answer_type: AnswerType::YesNo,
                    table: None,
                    required: true,
                    answer: crate::Answer::default(),
                    rules: Vec::new(),
                    tags: Vec::new(),
                },
                Step {
                    id: new_id(),
                    code: "PLN-002".into(),
                    text: "Note any unusual year-end items.".into(),
                    answer_type: AnswerType::Text,
                    table: None,
                    required: false,
                    answer: crate::Answer::default(),
                    rules: Vec::new(),
                    tags: Vec::new(),
                },
            ],
        }],
        sign_off: None,
        tag_source: None,
        library: None,
        taken: Vec::new(),
        code_begin: String::new(),
        frozen: Vec::new(),
        numbers: None,
    }
}

/// Reads the project at `root` (the folder that holds the `.slide` file).
///
/// # Errors
///
/// Fails when the folder is not a project or a file cannot be read.
pub fn load_project(root: &Path) -> Result<OpenProject, Error> {
    let slide = slide_file_in(root).ok_or_else(|| Error::NotProject(root.to_path_buf()))?;
    let file: ProjectFile = read_json(&slide)?;
    if file.format > PROJECT_FORMAT {
        return Err(Error::Format {
            path: slide,
            message: format!("format {} is newer than this Slide", file.format),
        });
    }
    let state_path = root.join(DATA_DIR).join(PROJECT_STATE);
    let state: ProjectState = read_json(&state_path)?;
    if state.format > FORMAT_VERSION {
        return Err(Error::Format {
            path: state_path,
            message: format!("format {} is newer than this Slide", state.format),
        });
    }
    Ok(OpenProject {
        root: root.to_path_buf(),
        file,
        state,
    })
}

/// [`load_project`], for a change: an archived project takes none.
fn load_writable(root: &Path) -> Result<OpenProject, Error> {
    let project = load_project(root)?;
    if project.state.archived.is_some() {
        return Err(Error::Archived);
    }
    Ok(project)
}

/// Before something is written in the project at `root`: from then on no Slide of before opens it.
fn raise_format(root: &Path) -> Result<(), Error> {
    let Some(slide) = slide_file_in(root) else {
        return Ok(());
    };
    let mut file: ProjectFile = read_json(&slide)?;
    if file.format >= PROJECT_FORMAT {
        return Ok(());
    }
    file.format = PROJECT_FORMAT;
    write_json(&slide, &file)
}

/// Opens a `.slide` file or a path inside the project.
///
/// # Errors
///
/// Fails when no project is found or a file cannot be read.
pub fn open_project(path: &Path) -> Result<OpenProject, Error> {
    let root = if is_slide_path(path) {
        path.parent()
            .ok_or_else(|| Error::NotProject(path.to_path_buf()))?
            .to_path_buf()
    } else {
        find_project_root(path).ok_or_else(|| Error::NotProject(path.to_path_buf()))?
    };
    let project = load_project(&root)?;
    ensure_docs(&project.root)?;
    Ok(project)
}

/// Names of libraries in `folder`: its subfolders.
///
/// # Errors
///
/// [`Error::LibrariesAway`] when the folder cannot be read, such as on a drive that is away.
pub fn list_libraries(folder: &Path) -> Result<Vec<String>, Error> {
    let entries = fs::read_dir(folder).map_err(|source| Error::LibrariesAway {
        path: folder.to_path_buf(),
        source,
    })?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.') && !library::is_client_project(&folder.join(name)))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}

/// Writes the administrator's first-open setup and marks it done.
///
/// # Errors
///
/// Fails when the caller is not the administrator or the project cannot be written.
pub fn save_setup(
    root: &Path,
    actor: &Actor,
    policies: ProjectPolicies,
) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_writable(root)?;
    let admin = project.state.member(&actor.account).is_some_and(|member| {
        member.role == Role::Admin && member.status == MemberStatus::Approved
    });
    if !admin {
        return Err(Error::Format {
            path: root.to_path_buf(),
            message: "only an administrator can finish project setup".into(),
        });
    }
    let changed = told::rule_changes(&project.state.policies, &policies);
    let (action, done) = if project.state.setup_done {
        ("policies", "changed the rules of the project")
    } else {
        ("setup", "finished project setup")
    };
    let detail = with_changes(done, &changed);
    project.state.policies = policies;
    project.state.setup_done = true;
    write_project_state(root, &project.state)?;
    append_history(root, actor, action, &project.state.name, &detail)?;
    Ok(project.state)
}

/// What was `done`, and from what to what if that is known.
fn with_changes(done: &str, changed: &str) -> String {
    if changed.is_empty() {
        done.to_owned()
    } else {
        format!("{done}: {changed}")
    }
}

/// Writes engagement details. Administrators and authors may change them.
///
/// # Errors
///
/// Fails when the caller cannot edit the project or the file cannot be written.
pub fn save_details(
    root: &Path,
    actor: &Actor,
    details: ProjectDetails,
) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_writable(root)?;
    let allowed = project.state.member(&actor.account).is_some_and(|member| {
        member.status == MemberStatus::Approved && matches!(member.role, Role::Admin | Role::Author)
    });
    if !allowed {
        return Err(Error::Format {
            path: root.to_path_buf(),
            message: "only an administrator or author can change project details".into(),
        });
    }
    let changed = told::changes(&project.state.details, &details);
    let detail = with_changes("updated project details", &changed);
    project.state.details = details;
    write_project_state(root, &project.state)?;
    append_history(root, actor, "details", &project.state.name, &detail)?;
    Ok(project.state)
}

/// Asks to join with `role`. The creator is already admin; anyone else stays pending. Nothing changes
/// for who is in already.
///
/// # Errors
///
/// Fails when identity is missing, initials clash, or the project cannot be written.
pub fn request_role(root: &Path, actor: &Actor, role: Role) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_project(root)?;
    if !members::may_take_initials(root, &project.state, actor) {
        return Err(Error::InitialsTaken);
    }
    if let Some(member) = project
        .state
        .members
        .iter_mut()
        .find(|member| member.account.eq_ignore_ascii_case(&actor.account))
    {
        // What they did is under the name and the initials they came in with.
        if member.status == MemberStatus::Approved {
            return Ok(project.state);
        }
        member.name.clone_from(&actor.name);
        actor.initials.trim().clone_into(&mut member.initials);
        member.role = role;
    } else {
        project.state.members.push(Member {
            account: actor.account.clone(),
            name: actor.name.clone(),
            initials: actor.initials.trim().to_owned(),
            role,
            status: MemberStatus::Pending,
        });
    }
    write_project_state(root, &project.state)?;
    let detail = format!("asked to join as {}", members::role_name(role));
    append_history(root, actor, "request_role", &actor.account, &detail)?;
    Ok(project.state)
}

/// Administrator approves a pending member.
///
/// # Errors
///
/// Fails when the actor is not an administrator or the member is missing.
pub fn approve_member(root: &Path, admin: &Actor, account: &str) -> Result<ProjectState, Error> {
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_project(root)?;
    let admin_member = project
        .state
        .member(&admin.account)
        .ok_or(Error::NotMember)?;
    if admin_member.role != Role::Admin || admin_member.status != MemberStatus::Approved {
        return Err(Error::NotAdmin);
    }
    let member = project
        .state
        .members
        .iter_mut()
        .find(|member| member.account.eq_ignore_ascii_case(account))
        .ok_or(Error::NotMember)?;
    member.status = MemberStatus::Approved;
    let (who, role) = (members::who(member), members::role_name(member.role));
    let detail = format!("approved {who} as {role}");
    write_told(root, &project_state_path(root), &project.state, || {
        append_history_now(root, admin, "approve_member", account, &detail)
    })?;
    Ok(project.state)
}

/// Reads a `.list` file.
///
/// # Errors
///
/// Fails when the file is missing or not a checklist of this format.
pub fn load_checklist(path: &Path) -> Result<Checklist, Error> {
    frozen::attach_one(path, read_list(path)?)
}

/// What is in a `.list` file, and nothing else: not the results that it keeps if it is signed,
/// which [`attach_signed`] adds for many at once.
///
/// # Errors
///
/// Fails when the file is missing or not a checklist of this format.
pub fn read_list(path: &Path) -> Result<Checklist, Error> {
    let list: Checklist = read_json(path)?;
    if list.format > LIST_FORMAT_TAGS {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: format!("format {} is newer than this Slide", list.format),
        });
    }
    limits::check_tables(path, &list)?;
    Ok(list)
}

/// Merges `patches` into the latest `.list` and writes it back.
///
/// # Errors
///
/// Fails on a conflict, a missing membership, or a disk error. A conflict leaves the file as it was.
pub fn save_answers(
    path: &Path,
    patches: &[StepPatch],
    actor: &Actor,
) -> Result<SaveOutcome, Error> {
    require_identity(actor)?;
    let root = find_project_root(path).ok_or_else(|| Error::NotProject(path.to_path_buf()))?;
    let project = load_writable(&root)?;
    match project.state.member(&actor.account) {
        Some(member) if member.status == MemberStatus::Approved => {}
        Some(_) => return Err(Error::RolePending),
        None => return Err(Error::NotMember),
    }
    let actor = &members::known(&project.state, actor);
    let may_answer = project.state.may(&actor.account, ChecklistRight::Answer);
    let may_complete = project.state.may(&actor.account, ChecklistRight::Complete);
    if !may_answer && !may_complete {
        return Err(Error::AnswerLocked);
    }
    let library = project.state.library.is_some();
    let _lock = lock_checklist(path, &root)?.kept();
    let mut latest = load_checklist(path)?;
    if library {
        trial::show(&root, &mut latest);
    }
    for patch in patches {
        let step = latest
            .step(&patch.step_id)
            .ok_or_else(|| Error::StepGone(patch.step_id.clone()))?;
        if step.answer.revision != patch.expected_revision {
            return Err(Error::Conflict {
                step_id: patch.step_id.clone(),
                latest: Box::new(latest),
            });
        }
    }
    let now = unix_now();
    let was = latest.clone();
    let relieved = relieved_steps(&root, path, &latest, patches);
    for patch in patches {
        let Some(step) = latest.step_mut(&patch.step_id) else {
            return Err(Error::Format {
                path: path.to_path_buf(),
                message: format!("no step {}", patch.step_id),
            });
        };
        // A save that started before the answer type changed can still carry the old value.
        let value = if step.answer_type.takes(patch.value.as_ref()) {
            tables::allowed(step, patch.value.as_ref())
        } else {
            step.answer.value.clone()
        };
        let answered = step.answer.value != value || step.answer.comment != patch.comment;
        let marked = step.answer.complete != patch.complete;
        if answered && !may_answer {
            return Err(Error::AnswerLocked);
        }
        if marked && !may_complete {
            return Err(Error::CompleteLocked);
        }
        if step.answer.complete && answered {
            return Err(Error::StepComplete);
        }
        if marked
            && patch.complete
            && !step.is_answered(value.as_ref())
            && !relieved.contains(&patch.step_id)
        {
            return Err(Error::AnswerMissing);
        }
        step.answer.revision = step.answer.revision.saturating_add(1);
        step.answer.value = value;
        step.answer.comment.clone_from(&patch.comment);
        step.answer.complete = patch.complete;
        // Only marking the step signs it: any other save keeps who completed it.
        if !marked {
            continue;
        }
        if patch.complete {
            step.answer.initials = Some(actor.initials.clone());
            step.answer.completed_by = Some(actor.name.clone());
            step.answer.completed_account = Some(actor.account.clone());
            step.answer.completed_at = Some(now);
        } else {
            step.answer.unmark();
        }
    }
    if library {
        undo::note(path, || Some(was), &latest);
        trial::keep(&root, &latest);
        return Ok(SaveOutcome::Saved(latest));
    }
    latest.revision = latest.revision.saturating_add(1);
    frozen::before_write(&root, path, &was, &latest, actor)?;
    write_list(&root, path, &mut latest)?;
    stamp_path(&root, path, actor);
    let detail = patches
        .iter()
        .map(|patch| patch.step_id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    append_history(&root, actor, "save_answers", &latest.id, &detail)?;
    Ok(SaveOutcome::Saved(latest))
}

/// Those steps to be completed whose tables ask for more than was entered, but only in cells that
/// rules hide once these `patches` of `list` are saved.
fn relieved_steps(
    root: &Path,
    path: &Path,
    list: &Checklist,
    patches: &[StepPatch],
) -> std::collections::HashSet<String> {
    let mut next = list.clone();
    let mut open = Vec::new();
    for patch in patches {
        let Some(step) = next.step_mut(&patch.step_id) else {
            continue;
        };
        let value = tables::allowed(step, patch.value.as_ref());
        let is_table = step.answer_type == crate::AnswerType::Table;
        if patch.complete && is_table && !step.is_answered(value.as_ref()) {
            open.push(patch.step_id.clone());
        }
        if step.answer_type.takes(value.as_ref()) {
            step.answer.value = value;
        }
        step.answer.complete = patch.complete;
    }
    if open.is_empty() {
        return std::collections::HashSet::new();
    }
    let mut lists = list_checklists(root);
    for (held, list) in &mut lists {
        show_trial(held, list);
    }
    lists.retain(|(held, _)| held != path);
    lists.push((path.to_path_buf(), next.clone()));
    let file_tags = load_project(root).map_or_default(|project| project.state.file_tags);
    let tags: Vec<Vec<u64>> = lists
        .iter()
        .map(|(path, _)| tags_over(root, &file_tags, path))
        .collect();
    let placed: Vec<Placed<'_>> = lists
        .iter()
        .zip(&tags)
        .map(|((_, list), tags)| Placed { list, tags })
        .collect();
    let verdict = Verdict::of(&placed);
    open.retain(|id| {
        let step = next.step(id);
        step.is_some_and(|step| step.is_answered_with(step.answer.value.as_ref(), verdict.cells()))
    });
    open.into_iter().collect()
}

/// Copies a checklist to `dest`, with a new id. Answers stay; completion marks are cleared.
///
/// # Errors
///
/// Fails when the source cannot be read, the role cannot change the structure there, the name is
/// taken or the destination cannot be written.
pub fn copy_checklist(source: &Path, dest: &Path, actor: &Actor) -> Result<Checklist, Error> {
    if let Some(root) = find_project_root(dest) {
        require_structure(&root, actor)?;
    }
    if dest.exists() {
        return Err(Error::Format {
            path: dest.to_path_buf(),
            message: "that name is already used".into(),
        });
    }
    let mut list = load_checklist(source)?;
    let old_id = list.id.clone();
    list.id = new_id();
    list.revision = 1;
    list.sign_off = None;
    copies::settle_formulas(std::iter::once(&mut list));
    list.library = None;
    list.taken.clear();
    let known = find_project_root(dest).map_or_default(|root| project_target_ids(&root));
    renew_alone(&mut list, &known);
    for group in &mut list.groups {
        for step in &mut group.steps {
            step.answer.unmark();
            step.answer.revision = 0;
        }
    }
    write_json(dest, &list)?;
    if let Some(root) = find_project_root(dest) {
        stamp_path(&root, dest, actor);
        append_history(
            &root,
            actor,
            "copy_checklist",
            &list.id,
            &format!("copied from {old_id}"),
        )?;
    }
    Ok(list)
}

/// Manual order of checklists and files in each project folder.
const TREE_ORDER: &str = "tree-order.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct TreeOrder {
    #[serde(default)]
    folders: BTreeMap<String, Vec<String>>,
}

fn tree_order_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(TREE_ORDER)
}

fn load_tree_order(root: &Path) -> TreeOrder {
    read_json(&tree_order_path(root)).unwrap_or_default()
}

/// What the file at `path` holds, to be changed and written again. A damaged one begins anew. One
/// that cannot be read just now does not: what it holds would be gone.
fn read_to_change<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> Result<T, Error> {
    match read_json(path) {
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(T::default())
        }
        Err(Error::Format { .. }) => Ok(T::default()),
        read => read,
    }
}

fn copy_tree_order(from: &Path, to: &Path) {
    let _ = write_json(&tree_order_path(to), &load_tree_order(from));
}

fn folder_order_key(docs: &Path, folder: &Path) -> String {
    folder.strip_prefix(docs).map_or_else(
        |_| String::new(),
        |rel| rel.to_string_lossy().replace('\\', "/"),
    )
}

fn apply_child_order(children: &mut [TreeItem], order: &[String]) {
    let mut places = HashMap::new();
    for (ix, name) in order.iter().enumerate() {
        places.entry(name.as_str()).or_insert(ix);
    }
    children.sort_by(|a, b| {
        tree_rank(a).cmp(&tree_rank(b)).then_with(|| {
            if tree_rank(a) == 0 {
                return a.name.to_lowercase().cmp(&b.name.to_lowercase());
            }
            let place = |item: &TreeItem| places.get(item.name.as_str());
            match (place(a), place(b)) {
                (Some(i), Some(j)) => i.cmp(j),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            }
        })
    });
}

/// Visible tree of the project documents in `.slide-docs`.
///
/// Folders come first, then checklists, then other files. Checklists and files keep the
/// project's manual order when one is stored. Reads only: [`open_project`] is what brings loose
/// files in.
///
/// # Errors
///
/// Fails when the folder cannot be listed.
pub fn list_tree(root: &Path) -> Result<TreeItem, Error> {
    let docs = docs_dir(root);
    let order = load_tree_order(root);
    read_tree(&docs, true, &docs, &order)
}

fn read_tree(
    path: &Path,
    is_root: bool,
    docs: &Path,
    order: &TreeOrder,
) -> Result<TreeItem, Error> {
    let meta = fs::metadata(path).ok();
    read_item(path, meta, is_root, docs, order, &Way::from(path))
}

fn read_item(
    path: &Path,
    meta: Option<fs::Metadata>,
    is_root: bool,
    docs: &Path,
    order: &TreeOrder,
    way: &Way<'_>,
) -> Result<TreeItem, Error> {
    let name = path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let is_dir = meta.as_ref().is_some_and(fs::Metadata::is_dir);
    let mut children = Vec::new();
    if is_dir {
        // A folder this person may not look into is shown empty; it must not take the tree away.
        let entries = match fs::read_dir(path) {
            Err(error) if is_root => return Err(Error::io(path, error)),
            entries => entries.into_iter().flatten().flatten(),
        };
        for entry in entries {
            let child = entry.path();
            let child_name = entry.file_name().to_string_lossy().into_owned();
            if child_name == DATA_DIR || child_name == DOCS_DIR || is_passing(&child_name) {
                continue;
            }
            if is_root && is_slide_path(&child) {
                continue;
            }
            let item = way.go(&child, is_link(&entry), |way| {
                read_item(&child, look_at(&entry), false, docs, order, way)
            });
            children.push(item.unwrap_or_else(|| {
                // It leads back to a folder that it is in.
                Ok(TreeItem {
                    name: child_name,
                    path: child,
                    is_dir: true,
                    size: 0,
                    modified: None,
                    children: Vec::new(),
                    conflict_of: None,
                })
            })?);
        }
        let key = folder_order_key(docs, path);
        let held = order.folders.get(&key).map_or(&[][..], Vec::as_slice);
        apply_child_order(&mut children, held);
    }
    let (size, modified) = meta.map_or((0, None), |meta| item_stat(&meta));
    Ok(TreeItem {
        path: path.to_path_buf(),
        name,
        is_dir,
        size,
        modified,
        children,
        conflict_of: if is_dir { None } else { conflict_of(path) },
    })
}

/// What there is to say about an entry of a folder. Each reload asks this of every item of the
/// project, and Windows has told it of the files along with the folder. That size and time can be old
/// while a program still writes to the file, or after one wrote to it by another name that it has:
/// good enough to be shown, but not to tell whether a file changed ([`file_facts`] does). The time of
/// a folder can stay old for long, and a link has only its own: they are asked themselves.
fn look_at(entry: &fs::DirEntry) -> Option<fs::Metadata> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        };
        let asked = FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0;
        if let Ok(meta) = entry.metadata()
            && meta.file_attributes() & asked == 0
        {
            return Some(meta);
        }
    }
    fs::metadata(entry.path()).ok()
}

/// Files other programs keep beside the documents for a while (Word's `~$` files) or for themselves
/// (folder icons, thumbnails), and hidden ones. They are no documents of the project.
fn is_passing(name: &str) -> bool {
    let lower = name.to_lowercase();
    name.starts_with('.')
        || name.starts_with("~$")
        || (name.starts_with('~') && ext_is(Path::new(name), "tmp"))
        || lower == "desktop.ini"
        || lower == "thumbs.db"
}

fn item_stat(meta: &fs::Metadata) -> (u64, Option<u64>) {
    let size = if meta.is_dir() { 0 } else { meta.len() };
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|held| held.as_secs());
    (size, modified)
}

fn find_tree_item<'a>(item: &'a TreeItem, path: &Path) -> Option<&'a TreeItem> {
    if item.path == path {
        return Some(item);
    }
    item.children
        .iter()
        .find_map(|child| find_tree_item(child, path))
}

fn write_folder_order(
    root: &Path,
    docs: &Path,
    folder: &Path,
    names: Vec<String>,
) -> Result<(), Error> {
    let _lock = lock_shared(root, ORDER_LOCK)?;
    let mut order: TreeOrder = read_to_change(&tree_order_path(root))?;
    order.folders.insert(folder_order_key(docs, folder), names);
    write_json(&tree_order_path(root), &order)
}

/// Keeps the manual order of `from` and of what is in it once it is `to`.
fn relocate_order(root: &Path, from: &Path, to: &Path) {
    let Ok(_lock) = lock_shared(root, ORDER_LOCK) else {
        return;
    };
    let Ok(mut order) = read_to_change::<TreeOrder>(&tree_order_path(root)) else {
        return;
    };
    if order.folders.is_empty() {
        return;
    }
    let docs = docs_dir(root);
    let (from_key, to_key) = (folder_order_key(&docs, from), folder_order_key(&docs, to));
    let prefix = format!("{from_key}/");
    order.folders = std::mem::take(&mut order.folders)
        .into_iter()
        .map(|(key, names)| {
            if key == from_key || key.starts_with(&prefix) {
                (format!("{to_key}{}", &key[from_key.len()..]), names)
            } else {
                (key, names)
            }
        })
        .collect();
    if let Some(folder) = from.parent()
        && let Some(names) = order.folders.get_mut(&folder_order_key(&docs, folder))
    {
        let (old, new) = (key_name(from), key_name(to));
        if to.parent() == Some(folder) {
            for name in names.iter_mut().filter(|name| **name == old) {
                name.clone_from(&new);
            }
        } else {
            names.retain(|name| *name != old);
        }
    }
    let _ = write_json(&tree_order_path(root), &order);
}

fn band_names(children: &[TreeItem], rank: u8) -> Vec<String> {
    children
        .iter()
        .filter(|child| tree_rank(child) == rank)
        .map(|child| child.name.clone())
        .collect()
}

/// Moves `path` into `dest_dir` when needed, then places it before `before` in that folder.
///
/// Checklists stay above ordinary files. `before` of another band is clamped to the edge of
/// the moving item's band. `before` of `None` puts the item at the end of its band.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the place is not allowed.
pub fn place_item(
    root: &Path,
    path: &Path,
    dest_dir: &Path,
    before: Option<&Path>,
    actor: &Actor,
) -> Result<PathBuf, Error> {
    require_structure(root, actor)?;
    let dest_dir = parent_dir(root, dest_dir)?;
    let mut path = path.to_path_buf();
    let from_dir = path.parent().map(Path::to_path_buf);
    if from_dir.as_deref() != Some(dest_dir.as_path()) {
        path = move_item(root, &path, &dest_dir, actor)?;
    }
    let tree = list_tree(root)?;
    let moved = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    order_in_folder(root, &tree, &dest_dir, moved.as_slice(), before)?;
    if let Some(from) = from_dir
        && from != dest_dir
        && let Some(old) = find_tree_item(&tree, &from)
    {
        let mut left = band_names(&old.children, 1);
        left.extend(band_names(&old.children, 2));
        write_folder_order(root, &docs_dir(root), &from, left)?;
    }
    Ok(path)
}

/// Places the items called `names`, already in the folder `dir`, before `before` as
/// [`place_item`] does, in that order. Returns those that were there.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the order cannot be written.
pub fn place_arrived(
    root: &Path,
    dir: &Path,
    names: &[String],
    before: Option<&Path>,
    actor: &Actor,
) -> Result<Vec<String>, Error> {
    require_structure(root, actor)?;
    let dir = parent_dir(root, dir)?;
    order_in_folder(root, &list_tree(root)?, &dir, names, before)
}

fn order_in_folder(
    root: &Path,
    tree: &TreeItem,
    dir: &Path,
    names: &[String],
    before: Option<&Path>,
) -> Result<Vec<String>, Error> {
    let Some(folder) = find_tree_item(tree, dir) else {
        return Ok(Vec::new());
    };
    let mut children = folder.children.clone();
    let mut placed = Vec::new();
    let mut ordered = false;
    for name in names {
        let Some(at) = children.iter().position(|child| child.name == *name) else {
            continue;
        };
        let item = children.remove(at);
        ordered |= tree_rank(&item) > 0;
        // Before itself is where it is.
        let to = if before == Some(item.path.as_path()) {
            at
        } else {
            landing_index(&children, &item, before)
        };
        children.insert(to, item);
        placed.push(name.clone());
    }
    if ordered {
        let mut stored = band_names(&children, 1);
        stored.extend(band_names(&children, 2));
        write_folder_order(root, &docs_dir(root), dir, stored)?;
    }
    Ok(placed)
}

/// Where among `siblings` (a folder's items, without `item`) `item` goes when it is placed before
/// `before`: folders by name, then checklists, then other files, so a place in another band is the
/// nearest edge of its own. `before` of `None` is the end of its band.
#[must_use]
pub fn landing_index(siblings: &[TreeItem], item: &TreeItem, before: Option<&Path>) -> usize {
    let rank = tree_rank(item);
    let start = siblings
        .iter()
        .position(|held| tree_rank(held) >= rank)
        .unwrap_or(siblings.len());
    let end = siblings
        .iter()
        .position(|held| tree_rank(held) > rank)
        .unwrap_or(siblings.len());
    if rank == 0 {
        let name = item.name.to_lowercase();
        return siblings[..end]
            .iter()
            .position(|held| held.name.to_lowercase() > name)
            .unwrap_or(end);
    }
    before
        .and_then(|target| siblings.iter().position(|held| held.path == target))
        .map_or(end, |at| at.clamp(start, end))
}

/// Whether `actor` may add, rename, move, or delete items in the project tree.
#[must_use]
pub fn can_change_structure(root: &Path, actor: &Actor) -> bool {
    load_project(root).is_ok_and(|project| structure_allowed(&project.state, actor))
}

fn structure_allowed(state: &ProjectState, actor: &Actor) -> bool {
    if state.archived.is_some() {
        return false;
    }
    let Some(member) = state.member(&actor.account) else {
        return false;
    };
    if member.status != MemberStatus::Approved {
        return false;
    }
    if !state.policies.lock_structure {
        return member.role != Role::Viewer;
    }
    match member.role {
        Role::Admin => true,
        Role::Author => state.policies.structure_author,
        Role::Preparer => state.policies.structure_preparer,
        Role::Reviewer => state.policies.structure_reviewer,
        Role::Viewer => false,
    }
}

fn require_structure(root: &Path, actor: &Actor) -> Result<(), Error> {
    require_identity(actor)?;
    let project = load_writable(root)?;
    if structure_allowed(&project.state, actor) {
        Ok(())
    } else {
        Err(Error::StructureLocked)
    }
}

fn role_flag(
    state: &ProjectState,
    actor: &Actor,
    author: bool,
    preparer: bool,
    reviewer: bool,
) -> bool {
    let Some(member) = state.member(&actor.account) else {
        return false;
    };
    if member.status != MemberStatus::Approved {
        return false;
    }
    match member.role {
        Role::Admin => true,
        Role::Author => author,
        Role::Preparer => preparer,
        Role::Reviewer => reviewer,
        Role::Viewer => false,
    }
}

fn library_allowed(state: &ProjectState, actor: &Actor) -> bool {
    if state.archived.is_some() {
        return false;
    }
    role_flag(
        state,
        actor,
        state.policies.library_author,
        state.policies.library_preparer,
        state.policies.library_reviewer,
    )
}

/// Whether `actor` may add, change, or remove steps and groups.
#[must_use]
pub fn can_edit_checklist(root: &Path, actor: &Actor) -> bool {
    load_project(root)
        .is_ok_and(|project| project.state.may(&actor.account, ChecklistRight::EditSteps))
}

/// Whether `actor` may add from a library or check for library updates.
#[must_use]
pub fn can_use_library(root: &Path, actor: &Actor) -> bool {
    load_project(root).is_ok_and(|project| library_allowed(&project.state, actor))
}

fn require_right(path: &Path, actor: &Actor, right: ChecklistRight) -> Result<PathBuf, Error> {
    require_identity(actor)?;
    let root = find_project_root(path).ok_or_else(|| Error::NotProject(path.to_path_buf()))?;
    let project = load_writable(&root)?;
    if project.state.may(&actor.account, right) {
        Ok(root)
    } else {
        Err(Error::ChecklistLocked)
    }
}

/// Holds a checklist for a change to what is in it. A signed one takes no changes until it is
/// unlocked.
fn lock_checklist(path: &Path, root: &Path) -> Result<FileLock, Error> {
    conflicts::refuse(path)?;
    let lock = lock_list_id(root, &read_list(path)?.id)?;
    // Sign-offs that cannot be read may well be there: then nothing is saved.
    if signing::holds_key(&signing::locked_lists(root)?, &signoff_key(root, path)) {
        return Err(Error::SignedLocked);
    }
    Ok(lock)
}

fn lock_list_id(root: &Path, id: &str) -> Result<FileLock, Error> {
    lock_shared(root, &format!("{}.lock", id_name(id)))
}

/// Holds all of these checklists. Everyone takes them in the same order, and after [`ADOPT_LOCK`], so
/// that nobody waits for another who waits for them.
fn lock_list_ids<'a>(
    root: &Path,
    ids: impl Iterator<Item = &'a str>,
) -> Result<Vec<crate::lock::KeptLock>, Error> {
    let ids: std::collections::BTreeSet<&str> = ids.collect();
    let locks = ids.into_iter().map(|id| lock_list_id(root, id));
    locks.map(|lock| Ok(lock?.kept())).collect()
}

/// Holds one of the files every checklist shares, such as the sign-offs, for a read and a write.
fn lock_shared(root: &Path, name: &str) -> Result<FileLock, Error> {
    FileLock::acquire(&root.join(DATA_DIR).join(LOCKS_DIR).join(name))
}

/// What a new step says until it is written.
const NEW_STEP_TEXT: &str = "Describe the step and set answer type to the right.";

const PROJECT_LOCK: &str = "project.lock";
const SIGNOFF_LOCK: &str = "signoff.lock";
const CHECKSUM_LOCK: &str = "checksums.lock";
const ORDER_LOCK: &str = "order.lock";
const OPENED_LOCK: &str = "opened.lock";
const FROZEN_LOCK: &str = "frozen.lock";
/// Held while checklists that were copied get ids of their own: two who do it at once would mix them.
const ADOPT_LOCK: &str = "adopt.lock";

fn require_library(root: &Path, actor: &Actor) -> Result<(), Error> {
    require_identity(actor)?;
    let project = load_writable(root)?;
    if library_allowed(&project.state, actor) {
        Ok(())
    } else {
        Err(Error::LibraryLocked)
    }
}

/// A heading: any text but none at all. It names no file.
fn clean_heading(text: &str) -> Result<String, Error> {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_control) {
        return Err(Error::Format {
            path: PathBuf::from(text),
            message: "that name cannot be used".into(),
        });
    }
    Ok(text.to_owned())
}

fn clean_name(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.contains(char::is_control)
        // Windows drops a dot at the end, so the item would not be where Slide looks for it.
        || name.ends_with('.')
        // The tree does not show these, so the item would seem to be gone.
        || is_passing(name)
        || name.eq_ignore_ascii_case(DATA_DIR)
        || name.eq_ignore_ascii_case(DOCS_DIR)
    {
        return Err(Error::Format {
            path: PathBuf::from(name),
            message: "that name cannot be used".into(),
        });
    }
    Ok(name.to_owned())
}

/// Folder that holds the project's documents.
#[must_use]
pub fn docs_dir(root: &Path) -> PathBuf {
    root.join(DOCS_DIR)
}

fn inside_project(root: &Path, path: &Path) -> bool {
    let docs = docs_dir(root);
    path == docs || path.starts_with(&docs)
}

fn protected_item(root: &Path, path: &Path) -> bool {
    path == root || path == docs_dir(root) || is_slide_path(path) || !inside_project(root, path)
}

/// What the names of the reports that Slide Reports writes ended in before `.slidereport`.
const REPORT_EXTS: [&str; 2] = ["report.docx", "report.odt"];

/// A file name without its extension, and the extension: both of them for an older report.
fn split_name(name: &str) -> (&str, &str) {
    let of_report = REPORT_EXTS.iter().find_map(|ext| {
        let dot = name.len().checked_sub(ext.len() + 1).filter(|at| *at > 0)?;
        let (stem, end) = name.split_at_checked(dot)?;
        let end = end.strip_prefix('.')?;
        end.eq_ignore_ascii_case(ext).then_some((stem, end))
    });
    if let Some(split) = of_report {
        return split;
    }
    name.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .unwrap_or((name, ""))
}

fn unique_child(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = if ext.is_empty() {
        dir.join(stem)
    } else {
        dir.join(format!("{stem}.{ext}"))
    };
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let name = if ext.is_empty() {
            format!("{stem} {n}")
        } else {
            format!("{stem} {n}.{ext}")
        };
        let path = dir.join(name);
        if !path.exists() {
            return path;
        }
    }
    dir.join(format!("{stem}-{}", new_id()))
}

fn parent_dir(root: &Path, parent: &Path) -> Result<PathBuf, Error> {
    let parent = if parent.as_os_str().is_empty() || parent == root {
        docs_dir(root)
    } else {
        parent.to_path_buf()
    };
    if !parent.is_dir() || !inside_project(root, &parent) {
        return Err(Error::Format {
            path: parent,
            message: "choose a folder in the project".into(),
        });
    }
    Ok(parent)
}

/// Creates a folder in the project.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the folder cannot be written.
pub fn create_folder(
    root: &Path,
    parent: &Path,
    name: &str,
    actor: &Actor,
) -> Result<PathBuf, Error> {
    require_structure(root, actor)?;
    let parent = parent_dir(root, parent)?;
    let name = clean_name(name)?;
    let path = unique_child(&parent, &name, "");
    forget_former(root, &path)?;
    fs::create_dir(&path).map_err(|e| Error::io(&path, e))?;
    append_history(root, actor, "create_folder", &name, "created a folder")?;
    Ok(path)
}

/// Creates a checklist in `parent`.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the file cannot be written.
pub fn create_checklist(
    root: &Path,
    parent: &Path,
    title: &str,
    actor: &Actor,
) -> Result<PathBuf, Error> {
    require_structure(root, actor)?;
    let parent = parent_dir(root, parent)?;
    let title = clean_name(title)?;
    // One of several that begin with the same name is titled as its file: its title, and the code
    // of its step, follow the name it is given.
    let titled = |path: &Path| file_stem(path).unwrap_or(&title).to_owned();
    let path = new_names::make_new(root, &parent, (&title, "list"), |path| {
        new_names::put_new(path, |tmp| write_json(tmp, &blank_checklist(&titled(path))))
    })?;
    stamp_path(root, &path, actor);
    append_history(
        root,
        actor,
        "create_checklist",
        &titled(&path),
        "created a checklist",
    )?;
    Ok(path)
}

fn blank_checklist(title: &str) -> Checklist {
    Checklist {
        format: FORMAT_VERSION,
        id: new_id(),
        title: title.to_owned(),
        revision: 1,
        groups: vec![Group {
            id: new_id(),
            title: title.to_owned(),
            rules: Vec::new(),
            tags: Vec::new(),
            steps: vec![Step {
                id: new_id(),
                code: first_code(title),
                text: NEW_STEP_TEXT.into(),
                answer_type: AnswerType::Text,
                table: None,
                required: false,
                answer: crate::Answer::default(),
                rules: Vec::new(),
                tags: Vec::new(),
            }],
        }],
        sign_off: None,
        tag_source: None,
        library: None,
        taken: Vec::new(),
        code_begin: String::new(),
        frozen: Vec::new(),
        numbers: None,
    }
}

/// Copies an ordinary file into a project folder.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the file cannot be copied.
pub fn add_file(
    root: &Path,
    parent: &Path,
    source: &Path,
    actor: &Actor,
) -> Result<PathBuf, Error> {
    require_structure(root, actor)?;
    let parent = parent_dir(root, parent)?;
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| Error::Format {
            path: source.to_path_buf(),
            message: "the file has no name".into(),
        })?;
    let name = clean_name(&name)?;
    let dest = new_names::make_new(root, &parent, split_name(&name), |dest| {
        new_names::copy_new(source, dest)
    })?;
    stamp_path(root, &dest, actor);
    append_history(root, actor, "add_file", &name, "added a file")?;
    Ok(dest)
}

/// Creates a file called `name`, or that with a number, with this `content` in `parent`.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the file cannot be written.
pub fn create_file(
    root: &Path,
    parent: &Path,
    name: &str,
    content: &[u8],
    actor: &Actor,
) -> Result<PathBuf, Error> {
    require_structure(root, actor)?;
    let parent = parent_dir(root, parent)?;
    let name = clean_name(name)?;
    let path = new_names::make_new(root, &parent, split_name(&name), |path| {
        new_names::put_new(path, |tmp| {
            write_synced(tmp, content).map_err(|e| Error::io(path, e))
        })
    })?;
    stamp_path(root, &path, actor);
    append_history(root, actor, "add_file", &name, "added a file")?;
    Ok(path)
}

/// The name of a file without its extension: without both if it is an older report.
#[must_use]
pub fn name_stem(path: &Path) -> String {
    let name = path.file_name().map_or_default(OsStr::to_string_lossy);
    split_name(&name).0.to_owned()
}

/// Renames a folder, checklist, or file. The extension of a file is kept.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the item cannot be renamed.
pub fn rename_item(root: &Path, path: &Path, name: &str, actor: &Actor) -> Result<PathBuf, Error> {
    require_structure(root, actor)?;
    if protected_item(root, path) {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "this item cannot be renamed".into(),
        });
    }
    let name = clean_name(name)?;
    let parent = path.parent().unwrap_or(root);
    let dest = if path.is_dir() {
        parent.join(&name)
    } else {
        let held = path.file_name().map_or_default(OsStr::to_string_lossy);
        let (_, ext) = split_name(&held);
        if ext.is_empty() {
            parent.join(&name)
        } else {
            // Typed with it, or with the last part of it.
            let last = ext.rsplit('.').next().unwrap_or(ext);
            let typed = [ext, last].into_iter().find_map(|ext| {
                let (stem, end) = name.split_at_checked(name.len().checked_sub(ext.len())?)?;
                let stem = stem.strip_suffix('.')?;
                end.eq_ignore_ascii_case(ext).then_some(stem)
            });
            parent.join(format!("{}.{ext}", typed.unwrap_or(&name)))
        }
    };
    if dest == path {
        return Ok(dest);
    }
    // On Windows a name that differs only in capitals is this very item.
    let recase = cfg!(windows)
        && dest.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
    if dest.exists() && !recase {
        return Err(Error::Format {
            path: dest,
            message: "that name is already used".into(),
        });
    }
    if list_is_open_elsewhere(root, path, actor) {
        return Err(Error::ChecklistOpen);
    }
    let goes = conflicts::Goes::from(path)?;
    // Nobody may take the two for a checklist and its copy the other way round meanwhile.
    let _adopts = lock_shared(root, ADOPT_LOCK)?.kept();
    if !recase {
        forget_former(root, &dest)?;
    }
    move_with_records(root, path, &dest)?;
    goes.arrived(root, &dest, actor)?;
    relocate_opened(root, path, &dest);
    relocate_order(root, path, &dest);
    let found = stamp_unknown(root, &dest, actor);
    checks::note_found(root, &found, actor);
    let old_stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let before = hash_file(&dest);
    // What is signed stays as it was signed, its title too.
    if !is_signed(root, &dest)
        && sync_renamed_list_title(root, &dest, old_stem)
        && let (Some(before), Some(after)) = (before, hash_file(&dest))
    {
        carry_checks(root, &dest, &before, &after);
    }
    let detail = with_changes("renamed an item", &told::place(root, path));
    append_history(root, actor, "rename", &signoff_key(root, &dest), &detail)?;
    Ok(dest)
}

/// Writes `title` into a checklist. Answers stay as they are.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn set_checklist_title(path: &Path, title: &str, actor: &Actor) -> Result<(), Error> {
    let root = require_right(path, actor, ChecklistRight::EditSteps)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let old = std::mem::replace(&mut list.title, title.trim().to_owned());
    name_first_step(&mut list, &old);
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(
        &root,
        actor,
        "title",
        &list.title,
        "changed a checklist title",
    )?;
    Ok(())
}

/// After a rename, a title that still matches the old file name follows the new name.
/// A title the user typed stays as it is. Empty titles take the new file name. Whether the file
/// was changed.
fn sync_renamed_list_title(root: &Path, path: &Path, old_stem: &str) -> bool {
    if !crate::is_list_path(path) {
        return false;
    }
    // Whoever has it open can be saving an answer now.
    let lock = read_list(path).and_then(|list| lock_list_id(root, &list.id));
    let (Ok(_lock), Ok(mut list)) = (lock, load_checklist(path)) else {
        return false;
    };
    let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
        return false;
    };
    let mut changed = false;
    if (list.title.trim().is_empty() || (!old_stem.is_empty() && list.title == old_stem))
        && list.title != stem
    {
        let old = std::mem::replace(&mut list.title, stem.to_owned());
        name_first_step(&mut list, &old);
        changed = true;
    }
    for group in &mut list.groups {
        if !old_stem.is_empty() && group.title == old_stem {
            stem.clone_into(&mut group.title);
            changed = true;
        }
    }
    changed && write_json(path, &list).is_ok()
}

/// Slide itself changed a file from `before` to `after` without changing what it says, such as the
/// title that follows a new file name: a checksum that held still holds.
fn carry_checks(root: &Path, path: &Path, before: &str, after: &str) {
    let Ok(_lock) = lock_shared(root, CHECKSUM_LOCK) else {
        return;
    };
    let (mut file, trusted) = read_checksums(root);
    let sealed = file.sealed;
    if trusted
        && let Some(stamp) = file.items.get_mut(&signoff_key(root, path))
        && hashes_match(&stamp.hash, before, sealed)
    {
        let fresh = new_stamp(path, after, None, sealed);
        *stamp = FileStamp {
            account: std::mem::take(&mut stamp.account),
            name: std::mem::take(&mut stamp.name),
            at: stamp.at,
            open: stamp.open,
            ..fresh
        };
        write_checksums(root, &mut file);
    }
}

/// Whether the item at `path` has sign-offs, be it unlocked or not, or may have some because they
/// cannot be read.
fn is_signed(root: &Path, path: &Path) -> bool {
    read_signoffs(root).map_or(true, |file| {
        let key = signing::held_key(&file.items, signoff_key(root, path));
        file.items.contains_key(&key)
    })
}

/// A checklist nobody has written in yet: the code of its one step goes with its title.
fn name_first_step(list: &mut Checklist, old_title: &str) {
    let code = first_code(&list.title);
    let [group] = list.groups.as_mut_slice() else {
        return;
    };
    if let [step] = group.steps.as_mut_slice()
        && step.text == NEW_STEP_TEXT
        && step.code == first_code(old_title)
        && step.answer.value.is_none()
        && !step.answer.complete
    {
        step.code = code;
    }
}

fn file_stem(path: &Path) -> Option<&str> {
    path.file_stem()?.to_str()
}

/// Whether `path` may be deleted from the project.
///
/// # Errors
///
/// Fails when the role cannot change the structure, the item is protected, or someone else has a
/// checklist there open.
pub fn check_delete(root: &Path, path: &Path, actor: &Actor) -> Result<(), Error> {
    require_structure(root, actor)?;
    if protected_item(root, path) || !path.exists() {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "this item cannot be deleted".into(),
        });
    }
    if list_is_open_elsewhere(root, path, actor) {
        return Err(Error::ChecklistOpen);
    }
    Ok(())
}

/// Whether `actor` may move `path` out of the project, into another one. Sign-offs stay behind
/// with the project they were made in, so what is signed does not leave it.
///
/// # Errors
///
/// As [`check_delete`], and fails when something there is signed.
pub fn check_leaving(root: &Path, path: &Path, actor: &Actor) -> Result<(), Error> {
    check_delete(root, path, actor)?;
    let mut lists = Vec::new();
    collect_list_paths(path, &mut lists);
    let locked = signing::locked_lists(root)?;
    let signed = |list: &PathBuf| signing::holds_key(&locked, &signoff_key(root, list));
    if lists.iter().any(signed) {
        return Err(Error::SignedLocked);
    }
    let held = |key: &String| {
        let place = place_in(root, key).filter(|place| place.starts_with(path))?;
        (!is_list_path(&place)).then_some(place)
    };
    match read_signoffs(root)?.items.keys().find_map(held) {
        Some(signed) => Err(Error::SignedStays(signed)),
        None => Ok(()),
    }
}

/// Whether `actor` works in the project, which takes changes: what else they may do was asked before
/// what they did.
fn require_worker(root: &Path, actor: &Actor) -> Result<(), Error> {
    match approved(&load_writable(root)?.state, actor)?.role {
        Role::Viewer => Err(Error::StructureLocked),
        _ => Ok(()),
    }
}

/// What the project knew about an item that was deleted, for [`restore_deleted`].
#[derive(Clone, Debug, Default)]
pub struct DeletedMarks {
    signoffs: BTreeMap<String, StoredMarks>,
    unlocked: BTreeMap<String, Unlock>,
    stamps: BTreeMap<String, FileStamp>,
    tags: BTreeMap<String, Vec<u64>>,
    origins: BTreeMap<String, ItemOrigin>,
}

/// Records that `path` has left the project after a recycle or a permanent delete, and returns
/// its sign-offs, checksums and tags so that undoing the delete can put them back.
///
/// # Errors
///
/// Fails when the item is still there, `actor` does not work in the project, or what the project
/// holds about the item cannot be written. All of it is then still
/// there: for the item, should it come back, but not for another that takes its name.
pub fn note_deleted(root: &Path, path: &Path, actor: &Actor) -> Result<DeletedMarks, Error> {
    require_worker(root, actor)?;
    if !matches!(path.try_exists(), Ok(false)) {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "this item was not deleted".into(),
        });
    }
    let marks = Records::hold(root)?.relocate(path, None)?;
    // They are nowhere else by now: a history that cannot be written must not lose them.
    let gone = told::signed_by(&marks.signoffs, &signoff_key(root, path));
    let detail = match gone {
        Some(who) => format!("deleted an item, signed off by {who}"),
        None => "deleted an item".to_owned(),
    };
    let _ = append_history(root, actor, "delete", &signoff_key(root, path), &detail);
    Ok(marks)
}

/// Puts back what [`note_deleted`] took out, once the item itself is back in its place.
///
/// # Errors
///
/// Fails when `actor` does not work in the project or its files cannot be read or written.
pub fn restore_deleted(root: &Path, marks: &DeletedMarks, actor: &Actor) -> Result<(), Error> {
    require_worker(root, actor)?;
    if !marks.signoffs.is_empty() {
        let _lock = lock_shared(root, SIGNOFF_LOCK)?;
        let mut file = read_signoffs(root)?;
        for (key, held) in &marks.signoffs {
            file.items
                .entry(key.clone())
                .or_insert_with(|| held.clone());
        }
        for (key, held) in &marks.unlocked {
            file.unlocked
                .entry(key.clone())
                .or_insert_with(|| held.clone());
        }
        write_json(&signoff_path(root), &file)?;
    }
    if !marks.stamps.is_empty() {
        let _lock = lock_shared(root, CHECKSUM_LOCK)?;
        let (mut file, trusted) = read_checksums(root);
        if trusted {
            // Over a stamp made when the file reappeared: the old one says who last saved it.
            file.items.extend(marks.stamps.clone());
            write_checksums(root, &mut file);
        }
    }
    if !marks.tags.is_empty() || !marks.origins.is_empty() {
        let _lock = lock_shared(root, PROJECT_LOCK)?;
        let mut project = load_project(root)?;
        for (key, held) in &marks.tags {
            // One can have been deleted meanwhile.
            let retired = &project.state.retired_tags;
            let mut held = held.clone();
            held.retain(|tag| !retired.contains(tag));
            if !held.is_empty() {
                let tags = &mut project.state.file_tags;
                tags.entry(key.clone()).or_insert(held);
            }
        }
        for (key, held) in &marks.origins {
            let items = &mut project.state.origins.items;
            items.entry(key.clone()).or_insert_with(|| held.clone());
        }
        write_project_state(root, &project.state)?;
    }
    append_history(root, actor, "undo_delete", "", "undid a delete")
}

/// Deletes a folder, checklist, or file. The project file and `.slide-data` stay.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the item cannot be deleted.
pub fn delete_item(root: &Path, path: &Path, actor: &Actor) -> Result<(), Error> {
    check_delete(root, path, actor)?;
    keep_before_delete(root, &[path.to_path_buf()], actor)?;
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|e| Error::io(path, e))?;
    } else {
        fs::remove_file(path).map_err(|e| Error::io(path, e))?;
    }
    note_deleted(root, path, actor).map(|_| ())
}

/// Moves a folder, checklist, or file into `dest_dir`.
///
/// # Errors
///
/// Fails when the role cannot change the structure or the move is not allowed.
pub fn move_item(
    root: &Path,
    path: &Path,
    dest_dir: &Path,
    actor: &Actor,
) -> Result<PathBuf, Error> {
    require_structure(root, actor)?;
    let dest_dir = parent_dir(root, dest_dir)?;
    if protected_item(root, path) || !path.exists() {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "this item cannot be moved".into(),
        });
    }
    if path.is_dir() && (dest_dir == path || dest_dir.starts_with(path)) {
        return Err(Error::Format {
            path: dest_dir,
            message: "a folder cannot be moved into itself".into(),
        });
    }
    let name = path.file_name().ok_or_else(|| Error::Format {
        path: path.to_path_buf(),
        message: "the item has no name".into(),
    })?;
    let dest = dest_dir.join(name);
    if dest == path {
        return Ok(dest);
    }
    if dest.exists() {
        return Err(Error::Format {
            path: dest,
            message: "that name is already used".into(),
        });
    }
    let goes = conflicts::Goes::from(path)?;
    let _adopts = lock_shared(root, ADOPT_LOCK)?.kept();
    forget_former(root, &dest)?;
    move_with_records(root, path, &dest)?;
    goes.arrived(root, &dest, actor)?;
    relocate_open_marks(root, path, &dest);
    relocate_opened(root, path, &dest);
    relocate_order(root, path, &dest);
    let found = stamp_unknown(root, &dest, actor);
    checks::note_found(root, &found, actor);
    let detail = with_changes("moved an item", &told::place(root, path));
    append_history(root, actor, "move", &signoff_key(root, &dest), &detail)?;
    Ok(dest)
}

/// Copies a folder, checklist, or file into `dest_dir` of a project.
///
/// A checklist is copied with a new id. Answers stay; completion marks are cleared.
///
/// # Errors
///
/// Fails when the destination role cannot change the structure or the copy cannot be written.
pub fn copy_item(
    dest_root: &Path,
    source: &Path,
    dest_dir: &Path,
    actor: &Actor,
) -> Result<PathBuf, Error> {
    let (mut made, failed) = copy_items(dest_root, &[(source, dest_dir)], actor, || ())?;
    match (failed, made.pop()) {
        (None, Some(dest)) => Ok(dest),
        (failed, _) => Err(failed.unwrap_or_else(|| Error::Format {
            path: source.to_path_buf(),
            message: "nothing was copied".into(),
        })),
    }
}

/// Copies each item into the folder beside it, as [`copy_item`] does. Rules between checklists that
/// are copied together act on the copies. `copied` is called after each item. Returns the copies, in
/// order, and why the next one could not be made if not all were.
///
/// # Errors
///
/// Fails when the destination role cannot change the structure or the copies cannot be finished.
pub fn copy_items(
    dest_root: &Path,
    items: &[(&Path, &Path)],
    actor: &Actor,
    mut copied: impl FnMut(),
) -> Result<(Vec<PathBuf>, Option<Error>), Error> {
    require_structure(dest_root, actor)?;
    // Whoever watches the folder must not take the checklists up before they are finished.
    let _lock = lock_shared(dest_root, ADOPT_LOCK).ok().map(FileLock::kept);
    let mut out = Vec::new();
    let mut failed = None;
    // The checklists by the project they come from: that is where their tags have names.
    let mut lists: BTreeMap<Option<PathBuf>, Vec<PathBuf>> = BTreeMap::new();
    for (source, dest_dir) in items {
        match copy_one(dest_root, source, dest_dir, actor) {
            Ok(dest) => {
                collect_list_paths(&dest, lists.entry(find_project_root(source)).or_default());
                out.push((source, dest));
                copied();
            }
            Err(error) => {
                failed = Some(error);
                break;
            }
        }
    }
    for (source_root, paths) in lists {
        copies::reidentify_all(dest_root, paths, source_root.as_deref(), Some(actor))?;
    }
    for (source, dest) in &out {
        copy_file_tags(dest_root, source, dest);
        stamp_path(dest_root, dest, actor);
        append_history(dest_root, actor, "copy", &key_name(dest), "copied an item")?;
    }
    Ok((out.into_iter().map(|(_, dest)| dest).collect(), failed))
}

/// Copies the files of one item for [`copy_items`].
fn copy_one(
    dest_root: &Path,
    source: &Path,
    dest_dir: &Path,
    actor: &Actor,
) -> Result<PathBuf, Error> {
    let dest_dir = parent_dir(dest_root, dest_dir)?;
    if is_slide_path(source) || source.ends_with(DATA_DIR) || source.ends_with(DOCS_DIR) {
        return Err(Error::Format {
            path: source.to_path_buf(),
            message: "this item cannot be copied".into(),
        });
    }
    if source.is_dir() && folder_holds(source, &dest_dir) {
        return Err(Error::Format {
            path: dest_dir,
            message: "a folder cannot be copied into itself".into(),
        });
    }
    if item_is_busy(source, actor) {
        return Err(Error::ChecklistOpen);
    }
    let name = source.file_name().ok_or_else(|| Error::Format {
        path: source.to_path_buf(),
        message: "the item has no name".into(),
    })?;
    let stem_ext = name.to_string_lossy();
    let (stem, ext) = if source.is_dir() {
        (&*stem_ext, "")
    } else {
        split_name(&stem_ext)
    };
    if source.is_dir() {
        let dest = new_names::make_new(dest_root, &dest_dir, (stem, ext), |dest| {
            fs::create_dir(dest).map_err(|e| Error::io(dest, e))
        })?;
        copy_tree(source, &dest)?;
        return Ok(dest);
    }
    let dest = new_names::copy_into(dest_root, source, &dest_dir)?;
    let_write(&dest)?;
    Ok(dest)
}

/// Whether `inner` is `folder` or lies in it, however either path is written.
fn folder_holds(folder: &Path, inner: &Path) -> bool {
    match (fs::canonicalize(folder), fs::canonicalize(inner)) {
        (Ok(folder), Ok(inner)) => inner.starts_with(folder),
        _ => inner.starts_with(folder),
    }
}

fn copy_tree(source: &Path, dest: &Path) -> Result<(), Error> {
    copy_on_way(source, dest, &Way::from(source))
}

/// As [`links::Way::go`], for a copy to `dest`: a link to a folder that this is in would find the copy
/// there and copy that too.
fn go_copying<T>(
    way: &Way<'_>,
    entry: &fs::DirEntry,
    dest: &Path,
    go: impl FnOnce(&Way<'_>) -> T,
) -> Option<T> {
    let path = entry.path();
    let is_link = is_link(entry);
    if is_link && path.is_dir() && folder_holds(&path, dest) {
        return None;
    }
    way.go(&path, is_link, go)
}

fn copy_on_way(source: &Path, dest: &Path, way: &Way<'_>) -> Result<(), Error> {
    if source.is_dir() {
        fs::create_dir_all(dest).map_err(|e| Error::io(dest, e))?;
        let entries = fs::read_dir(source).map_err(|e| Error::io(source, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| Error::io(source, e))?;
            let name = entry.file_name();
            // What a save is writing right now is hidden too, and gone in a moment.
            let shown = name.to_string_lossy();
            if name == DATA_DIR || shown.starts_with('.') && shown.ends_with(".tmp") {
                continue;
            }
            go_copying(way, &entry, dest, |way| {
                copy_on_way(&entry.path(), &dest.join(&name), way)
            })
            .transpose()?;
        }
        return Ok(());
    }
    new_names::copy_new(source, dest)?;
    let_write(dest)
}

/// Lets the copied checklist at `dest` be written once more, as one of its own.
fn let_write(dest: &Path) -> Result<(), Error> {
    if cfg!(windows) && is_list_path(dest) {
        let mut rights = fs::metadata(dest)
            .map_err(|e| Error::io(dest, e))?
            .permissions();
        if rights.readonly() {
            #[expect(
                clippy::permissions_set_readonly_false,
                reason = "it only opens a file to everyone on Unix"
            )]
            rights.set_readonly(false);
            fs::set_permissions(dest, rights).map_err(|e| Error::io(dest, e))?;
        }
    }
    Ok(())
}

/// Adds a blank step to `group_id`, or to the last group.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn add_step(path: &Path, group_id: Option<&str>, actor: &Actor) -> Result<Checklist, Error> {
    add_step_with(path, group_id, None, actor)
}

/// Adds a blank step to answer in a table with this many columns and rows, as [`add_step`] does.
///
/// # Errors
///
/// As for [`add_step`].
pub fn add_table_step(
    path: &Path,
    group_id: Option<&str>,
    columns: usize,
    rows: usize,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let table = Table::new(columns, rows);
    add_step_with(path, group_id, Some(table), actor)
}

fn add_step_with(
    path: &Path,
    group_id: Option<&str>,
    table: Option<Table>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::EditSteps)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    if list.groups.is_empty() {
        list.groups.push(Group {
            id: new_id(),
            title: list.title.clone(),
            rules: Vec::new(),
            tags: Vec::new(),
            steps: Vec::new(),
        });
    }
    let code = next_new_code(&list);
    let group = match group_id {
        Some(id) => list
            .groups
            .iter_mut()
            .find(|group| group.id == id)
            .ok_or_else(|| Error::Format {
                path: path.to_path_buf(),
                message: "that group is not in the checklist".into(),
            })?,
        None => list.groups.last_mut().ok_or_else(|| Error::Format {
            path: path.to_path_buf(),
            message: "the checklist has no group".into(),
        })?,
    };
    group.steps.push(Step {
        id: new_id(),
        code,
        text: NEW_STEP_TEXT.into(),
        answer_type: if table.is_some() {
            AnswerType::Table
        } else {
            AnswerType::Text
        },
        table,
        required: false,
        answer: crate::Answer::default(),
        rules: Vec::new(),
        tags: Vec::new(),
    });
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "add_step", &list.id, "added a step")?;
    Ok(list)
}

/// Adds a group with one blank step.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn add_group(path: &Path, title: &str, actor: &Actor) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::EditSteps)?;
    let title = clean_heading(title)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let code = next_new_code(&list);
    list.groups.push(Group {
        id: new_id(),
        title: title.clone(),
        rules: Vec::new(),
        tags: Vec::new(),
        steps: vec![Step {
            id: new_id(),
            code,
            text: NEW_STEP_TEXT.into(),
            answer_type: AnswerType::Text,
            table: None,
            required: false,
            answer: crate::Answer::default(),
            rules: Vec::new(),
            tags: Vec::new(),
        }],
    });
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "add_group", &title, "added a group")?;
    Ok(list)
}

/// Renames a group in a checklist.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn rename_group(
    path: &Path,
    group_id: &str,
    title: &str,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::EditSteps)?;
    let title = clean_heading(title)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let group = list
        .groups
        .iter_mut()
        .find(|group| group.id == group_id)
        .ok_or_else(|| Error::Format {
            path: path.to_path_buf(),
            message: "that group is not in the checklist".into(),
        })?;
    group.title.clone_from(&title);
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "rename_group", &title, "renamed a group")?;
    Ok(list)
}

/// One item's sign-off in the project tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSignOff {
    /// Role that signed the item.
    pub role: Role,
    /// Account that signed.
    pub account: String,
    /// Display name.
    pub name: String,
    /// Initials.
    pub initials: String,
    /// Unix seconds.
    pub at: u64,
    /// CRC32 of the file when it was signed, or a digest of everything in the folder. Empty for
    /// an older sign-off of a folder.
    /// Older sign-offs may still hold a SHA-256 digest.
    #[serde(default)]
    pub hash: String,
    /// `crc32` for a file, `tree` for a folder. Empty is an older SHA-256 digest.
    #[serde(default)]
    pub algo: String,
    /// Sign-role id (`preparer`, `reviewer`, `partner`). Empty on an older sign-off.
    #[serde(default)]
    pub sign_role: String,
    /// What tells the results of the formulas that were signed from others. Empty if there are none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub results: String,
    /// Whether the checklist was signed again since with other results than this is about.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
}

impl ItemSignOff {
    /// Whether the results that were signed are others than those that `told` tells. Without any it
    /// is not known which they were.
    fn is_about_other(&self, told: &str) -> bool {
        !self.results.is_empty() && self.results != told
    }
}

/// One stored value: a single older sign-off, or every current sign-off on the item.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredMarks {
    Many(Vec<ItemSignOff>),
    One(ItemSignOff),
}

impl StoredMarks {
    fn into_vec(self) -> Vec<ItemSignOff> {
        match self {
            Self::Many(marks) => marks,
            Self::One(mark) => vec![mark],
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct SignOffFile {
    #[serde(default)]
    items: std::collections::BTreeMap<String, StoredMarks>,
    /// Signed checklists that were unlocked for changes, until they are signed again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    unlocked: BTreeMap<String, Unlock>,
}

fn signoff_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(SIGNOFFS_FILE)
}

fn signoff_key(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The stored sign-offs. A file that is there but cannot be read is an error, so that no save
/// replaces it with an empty one.
fn read_signoffs(root: &Path) -> Result<SignOffFile, Error> {
    let path = signoff_path(root);
    match read_json(&path) {
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(SignOffFile::default())
        }
        read => read,
    }
}

/// Every sign-off on each item, keyed by path relative to the project root.
#[must_use]
pub fn load_signoffs(root: &Path) -> std::collections::BTreeMap<String, Vec<ItemSignOff>> {
    read_json::<SignOffFile>(&signoff_path(root)).map_or_default(|file| {
        file.items
            .into_iter()
            .map(|(key, marks)| (key, marks.into_vec()))
            .collect()
    })
}

fn sign_role_for(role: Role) -> &'static str {
    match role {
        Role::Reviewer => "reviewer",
        Role::Admin => "partner",
        Role::Author | Role::Preparer | Role::Viewer => "preparer",
    }
}

/// Signs `path` off as `actor`'s membership role, or clears that sign-off when `on` is false.
///
/// # Errors
///
/// Fails when the actor is not an approved member or the file cannot be written.
pub fn set_signoff(
    root: &Path,
    path: &Path,
    actor: &Actor,
    role: Role,
    on: bool,
) -> Result<std::collections::BTreeMap<String, Vec<ItemSignOff>>, Error> {
    set_sign_mark(root, path, actor, sign_role_for(role), on)
}

/// Adds or removes `actor`'s sign-off of role `sign_role` on `path`.
///
/// The last sign-off of a locked checklist is only removed by who may unlock it. Where the project
/// wants a reason for that it has to be unlocked first, for here nobody is asked for one.
///
/// # Errors
///
/// Fails when the actor is not an approved member, the role is not allowed, or the file cannot be written.
pub fn set_sign_mark(
    root: &Path,
    path: &Path,
    actor: &Actor,
    sign_role: &str,
    on: bool,
) -> Result<std::collections::BTreeMap<String, Vec<ItemSignOff>>, Error> {
    require_identity(actor)?;
    if protected_item(root, path) {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "this item cannot be signed off".into(),
        });
    }
    let project = load_writable(root)?;
    let member = approved(&project.state, actor)?;
    if !project.state.sign_rules.allows(sign_role, member.role) && on {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "this sign-off is not allowed for this role".into(),
        });
    }
    let actor = &members::known(&project.state, actor);
    // Nobody saves it between what is looked at here and the sign-off.
    let _saves = if on && is_list_path(path) {
        Some(conflicts::hold_to_sign(root, path)?)
    } else {
        None
    };
    let digest = if on {
        digest_now(root, path)?
    } else {
        String::new()
    };
    // Worked out before the lock: that can take a while, and others may be waiting to sign.
    let (results, told) = if on && is_list_path(path) {
        frozen::AtSigning::of(root, path)?
    } else {
        (None, String::new())
    };
    let mut outside = if on {
        checks::changed_outside(root, path)
    } else {
        Vec::new()
    };
    let lock = lock_shared(root, SIGNOFF_LOCK)?;
    let mut file = read_signoffs(root)?;
    let key = signing::held_key(&file.items, signoff_key(root, path));
    let was_locked = file.items.contains_key(&key) && !file.unlocked.contains_key(&key);
    let mut marks = file
        .items
        .remove(&key)
        .map_or_default(StoredMarks::into_vec);
    if on {
        // It was said when that was signed for the first time.
        if marks
            .iter()
            .any(|mark| signing::is_about(path, mark, &digest))
        {
            outside.clear();
        }
        // Whoever signed other results does not stand for these.
        for mark in &mut marks {
            mark.outdated = mark.is_about_other(&told);
        }
        check_sign_policies(&project.state, path, actor, sign_role, &digest, &marks)?;
        // Signed again, so what was unlocked is locked again.
        file.unlocked.remove(&key);
    }
    let is_own = |mark: &ItemSignOff| {
        mark.account.eq_ignore_ascii_case(&actor.account) && sign_role_of(mark) == sign_role
    };
    // Without its last sign-off a checklist can be changed, as if it was unlocked.
    if !on && was_locked && is_list_path(path) && marks.iter().all(is_own) {
        signing::may_open_unasked(&project.state, actor, &marks)?;
    }
    marks.retain(|mark| !is_own(mark));
    checks::note_outside(root, &outside)?;
    if on {
        marks.push(ItemSignOff {
            role: member.role,
            account: actor.account.clone(),
            name: actor.name.clone(),
            initials: actor.initials.clone(),
            at: unix_now(),
            hash: seal_hash(&digest),
            algo: if path.is_dir() { "tree" } else { "crc32" }.into(),
            sign_role: sign_role.to_owned(),
            results: told,
            outdated: false,
        });
        if is_list_path(path) {
            frozen::keep_signed(root, path, results, was_locked, &marks)?;
        }
    }
    let is_open = marks.is_empty();
    if is_open {
        file.unlocked.remove(&key);
    } else {
        file.items.insert(key.clone(), StoredMarks::Many(marks));
    }
    let (action, detail) = sign_line(&project.state.sign_rules, sign_role, on);
    write_told(root, &signoff_path(root), &file, || {
        append_history_now(root, actor, action, &key, &detail)
    })?;
    if is_open {
        // Only tidied up: they count for signed checklists alone.
        let _ = frozen::thaw(root, path);
    }
    drop(lock);
    if is_open {
        let _ = tags::catch_up(root, path, actor);
    }
    Ok(load_signoffs(root))
}

/// The member that `actor` is, if they were let in.
fn approved<'a>(state: &'a ProjectState, actor: &Actor) -> Result<&'a Member, Error> {
    match state.member(&actor.account) {
        Some(member) if member.status == MemberStatus::Approved => Ok(member),
        Some(_) => Err(Error::RolePending),
        None => Err(Error::NotMember),
    }
}

/// What is signed when `path` is signed now.
fn digest_now(root: &Path, path: &Path) -> Result<String, Error> {
    if path.is_dir() {
        read_folder_digest(root, path)
    } else {
        hash_file(path).ok_or(Error::Busy)
    }
}

/// The action and the words of a sign-off, or of one that is cleared, for the history.
fn sign_line(rules: &SignRules, sign_role: &str, on: bool) -> (&'static str, String) {
    // As that role is called now: it can have another name later.
    let role = rules.role(sign_role);
    let role = role.map_or(sign_role, |role| role.name.as_str());
    if on {
        ("sign_off", format!("signed off an item as {role}"))
    } else {
        ("unsign", format!("cleared a sign-off as {role}"))
    }
}

/// Saves the project's sign-off roles. An administrator only.
///
/// # Errors
///
/// Fails when the actor is not an approved administrator or the file cannot be written.
pub fn save_sign_rules(
    root: &Path,
    actor: &Actor,
    rules: SignRules,
) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_writable(root)?;
    let admin = project.state.member(&actor.account).is_some_and(|member| {
        member.role == Role::Admin && member.status == MemberStatus::Approved
    });
    if !admin {
        return Err(Error::Format {
            path: root.to_path_buf(),
            message: "only an administrator can change sign-off rules".into(),
        });
    }
    let changed = told::role_changes(&project.state.sign_rules, &rules);
    let detail = with_changes("changed sign-off rules", &changed);
    project.state.sign_rules = rules;
    write_told(root, &project_state_path(root), &project.state, || {
        append_history_now(root, actor, "sign_rules", "", &detail)
    })?;
    Ok(project.state)
}

/// How a tree item compares with its recorded checksum and sign-off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemIntegrity {
    /// Checksum matches and the item is not signed off.
    Clean,
    /// Signed off and unchanged since.
    Signed(ItemSignOff),
    /// The file no longer matches the recorded checksum.
    Altered {
        /// Unix seconds when the change was detected.
        at: u64,
        /// File modification time, if known.
        modified: u64,
        /// Last Slide writer, if the checksum file recorded one.
        name: String,
        /// Account of that writer.
        account: String,
    },
    /// Signed off, then changed.
    AlteredAfterSignOff {
        /// The sign-off that is no longer current.
        sign: ItemSignOff,
        /// Unix seconds when the change was detected.
        at: u64,
        /// Who last wrote the file through Slide, if known.
        name: String,
        /// Account of that writer.
        account: String,
        /// When that write was recorded.
        changed_at: u64,
        /// What changed.
        how: HowChanged,
    },
}

/// What a sign-off is out of date for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HowChanged {
    /// The item itself, saved by the one named if anybody is.
    Item,
    /// The item itself, while the one named had it open. Nobody knows whether it was them.
    WhileOpen,
    /// What the formulas in the checklist come to, by a change in another one.
    Results,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    hash: String,
    at: u64,
    account: String,
    name: String,
    /// File length when the stamp was written. Zero with a zero mtime means an older stamp.
    #[serde(default)]
    size: u64,
    /// Modification time in Unix seconds when the stamp was written.
    #[serde(default)]
    mtime: u64,
    /// When the file system last saw the file change, in its own units. Zero is not known.
    #[serde(default)]
    ctime: u64,
    /// `crc32` for current stamps. Empty or `sha256` is an older SHA-256 digest.
    #[serde(default)]
    algo: String,
    /// Whether the person named had it open when it changed, and did not save it in Slide.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    open: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct ChecksumFile {
    #[serde(default)]
    inventoried: bool,
    #[serde(default)]
    sealed: bool,
    #[serde(default)]
    items: std::collections::BTreeMap<String, FileStamp>,
}

fn checksum_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join("checksums.json")
}

/// Makes the documents folder, and moves what lies loose beside the `.slide` file into it. A file
/// another program holds stays where it is until the next time.
fn ensure_docs(root: &Path) -> Result<(), Error> {
    if is_archived(root) {
        return Ok(());
    }
    let docs = docs_dir(root);
    fs::create_dir_all(&docs).map_err(|e| Error::io(&docs, e))?;
    let entries = fs::read_dir(root).map_err(|e| Error::io(root, e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == DATA_DIR
            || name == DOCS_DIR
            || name == SIGN_RULES_FILE
            || is_passing(&name)
            || is_slide_path(&path)
        {
            continue;
        }
        // One with a name that is taken gets a number: left here, nobody would see it in Slide.
        let (stem, ext) = if path.is_dir() {
            (name.as_str(), "")
        } else {
            split_name(&name)
        };
        let dest = unique_child(&docs, stem, ext);
        // One that cannot be moved now is moved the next time.
        let _ = move_with_records(root, &path, &dest);
    }
    Ok(())
}

fn hash_file(path: &Path) -> Option<String> {
    hash_file_with(path, &mut |_| {})
}

fn hash_file_with(path: &Path, on_bytes: &mut dyn FnMut(u64)) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hasher = crc32fast::Hasher::new();
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        on_bytes(read as u64);
    }
    Some(format!("{:08x}", hasher.finalize()))
}

fn hash_file_sha256(path: &Path, on_bytes: &mut dyn FnMut(u64)) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        on_bytes(read as u64);
    }
    Some(hex_bytes(&hasher.finalize()))
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

fn stamp_is_crc32(stamp: &FileStamp) -> bool {
    stamp.algo == "crc32"
}

fn stamp_fresh(stamp: &FileStamp, size: u64, mtime: u64, ctime: u64) -> bool {
    stamp_is_crc32(stamp)
        && stamp.mtime != 0
        && stamp.size == size
        && stamp.mtime == mtime
        && stamp.ctime == ctime
}

fn stored_hash(plain: &str, sealed: bool) -> String {
    if sealed {
        seal_hash(plain)
    } else {
        plain.to_owned()
    }
}

fn new_stamp(path: &Path, plain: &str, actor: Option<&Actor>, sealed: bool) -> FileStamp {
    stamp_of(file_facts(path), plain, actor, sealed)
}

fn stamp_of(facts: FileFacts, plain: &str, actor: Option<&Actor>, sealed: bool) -> FileStamp {
    let FileFacts { size, mtime, ctime } = facts;
    FileStamp {
        hash: stored_hash(plain, sealed),
        at: unix_now(),
        account: actor.map_or_else(String::new, |who| who.account.clone()),
        name: actor.map_or_else(String::new, |who| who.name.clone()),
        size,
        mtime,
        ctime,
        algo: "crc32".into(),
        open: false,
    }
}

fn stamp_matches_file(
    path: &Path,
    stamp: &FileStamp,
    crc: &str,
    sealed: bool,
    on_bytes: &mut dyn FnMut(u64),
) -> bool {
    if stamp_is_crc32(stamp) {
        hashes_match(&stamp.hash, crc, sealed)
    } else {
        hash_file_sha256(path, on_bytes).is_some_and(|sha| hashes_match(&stamp.hash, &sha, sealed))
    }
}

/// Adds the signed folders to a scan: signed and as they were, or changed since.
fn mark_folders(
    root: &Path,
    file: &ChecksumFile,
    signoffs: &BTreeMap<String, Vec<ItemSignOff>>,
    sealed: &BTreeMap<String, String>,
    now: u64,
    out: &mut BTreeMap<String, ItemIntegrity>,
) {
    for (key, marks) in signoffs {
        if marks.is_empty() || !place_in(root, key).is_some_and(|path| path.is_dir()) {
            continue;
        }
        let prefix = format!("{key}/");
        let digest =
            seal_hash(&folder_digest(sealed.iter().filter_map(|(file, hash)| {
                Some((file.strip_prefix(&prefix)?, hash.as_str()))
            })));
        let last = file
            .items
            .iter()
            .filter(|(file, _)| file.starts_with(&prefix))
            .map(|(_, stamp)| stamp)
            .max_by_key(|stamp| stamp.at);
        let stale = marks
            .iter()
            .filter(|mark| {
                if mark.hash.is_empty() {
                    last.is_some_and(|stamp| stamp.at > mark.at)
                } else {
                    mark.hash != digest
                }
            })
            .max_by_key(|mark| mark.at);
        let mark = if let Some(sign) = stale {
            let by = last.filter(|stamp| stamp.at >= sign.at);
            ItemIntegrity::AlteredAfterSignOff {
                sign: sign.clone(),
                at: now,
                name: by.map_or_default(|stamp| stamp.name.clone()),
                account: by.map_or_default(|stamp| stamp.account.clone()),
                changed_at: by.map_or(now, |stamp| stamp.at),
                how: how_saved(by),
            }
        } else if let Some(sign) = marks.iter().max_by_key(|mark| mark.at) {
            ItemIntegrity::Signed(sign.clone())
        } else {
            continue;
        };
        out.insert(key.clone(), mark);
    }
}

/// For a project that does not warn about changes after a sign-off: a change made in Slide leaves
/// the item unsigned without a warning. One made outside Slide is still reported as such.
fn quiet_change(mark: &mut ItemIntegrity, is_file: bool, signs: &[ItemSignOff]) {
    let ItemIntegrity::AlteredAfterSignOff {
        at,
        name,
        account,
        changed_at,
        how,
        ..
    } = mark
    else {
        return;
    };
    if *how == HowChanged::Results {
        // Those who signed the results there are now still do.
        let current = signs.iter().filter(|sign| sign.at > *changed_at);
        let current = current.max_by_key(|sign| sign.at);
        *mark = current.map_or(ItemIntegrity::Clean, |sign| {
            ItemIntegrity::Signed(sign.clone())
        });
        return;
    }
    *mark = if is_file && account.is_empty() {
        ItemIntegrity::Altered {
            at: *at,
            modified: *changed_at,
            name: std::mem::take(name),
            account: String::new(),
        }
    } else {
        ItemIntegrity::Clean
    };
}

fn sign_matches_file(
    path: &Path,
    signed: &ItemSignOff,
    crc: &str,
    on_bytes: &mut dyn FnMut(u64),
) -> bool {
    if signed.hash.is_empty() {
        return false;
    }
    if signed.hash == crc || signed.hash == seal_hash(crc) {
        return true;
    }
    hash_file_sha256(path, on_bytes)
        .is_some_and(|sha| signed.hash == sha || signed.hash == seal_hash(&sha))
}

const CHECKSUM_PASS: &[u8] = b"Ippo-Slide";

fn hex_bytes(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn parse_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        key_block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn seal_hash(plain: &str) -> String {
    hex_bytes(&hmac_sha256(CHECKSUM_PASS, plain.as_bytes()))
}

fn hashes_match(stored: &str, current_plain: &str, sealed: bool) -> bool {
    if sealed {
        stored == seal_hash(current_plain)
    } else {
        stored == current_plain || stored == seal_hash(current_plain)
    }
}

fn checksum_key() -> [u8; 32] {
    Sha256::digest(CHECKSUM_PASS).into()
}

fn xor_keystream(key: &[u8; 32], nonce: &[u8], data: &mut [u8]) {
    let mut offset = 0;
    let mut counter = 0u64;
    while offset < data.len() {
        let mut block = Sha256::new();
        block.update(key);
        block.update(nonce);
        block.update(counter.to_le_bytes());
        let stream = block.finalize();
        for byte in stream {
            if offset == data.len() {
                break;
            }
            data[offset] ^= byte;
            offset += 1;
        }
        counter = counter.saturating_add(1);
    }
}

#[derive(Serialize, Deserialize)]
struct SealedChecksums {
    v: u32,
    nonce: String,
    mac: String,
    blob: String,
}

/// The recorded checksums, and whether they can be believed and written over.
fn read_checksums(root: &Path) -> (ChecksumFile, bool) {
    match read_record(root) {
        Record::Read(file) => (file, true),
        Record::Lost | Record::Unreachable => (ChecksumFile::default(), false),
    }
}

fn open_checksums(sealed: &SealedChecksums) -> Option<ChecksumFile> {
    let nonce = parse_hex(&sealed.nonce)?;
    let mut blob = parse_hex(&sealed.blob)?;
    let key = checksum_key();
    let mut mac_data = nonce.clone();
    mac_data.extend_from_slice(&blob);
    if hex_bytes(&hmac_sha256(&key, &mac_data)) != sealed.mac {
        return None;
    }
    xor_keystream(&key, &nonce, &mut blob);
    serde_json::from_slice(&blob).ok()
}

/// Writes the record of checksums, and says whether it could.
fn write_checksums(root: &Path, file: &mut ChecksumFile) -> bool {
    if !file.sealed {
        for stamp in file.items.values_mut() {
            stamp.hash = seal_hash(&stamp.hash);
        }
        file.sealed = true;
    }
    let Ok(plain) = serde_json::to_vec(file) else {
        return false;
    };
    let key = checksum_key();
    let nonce_src = Sha256::digest(
        [
            unix_now().to_le_bytes().as_slice(),
            root.as_os_str().as_encoded_bytes(),
        ]
        .concat(),
    );
    let nonce = &nonce_src[..16];
    let mut blob = plain;
    xor_keystream(&key, nonce, &mut blob);
    let mut mac_data = nonce.to_vec();
    mac_data.extend_from_slice(&blob);
    let sealed = SealedChecksums {
        v: 2,
        nonce: hex_bytes(nonce),
        mac: hex_bytes(&hmac_sha256(&key, &mac_data)),
        blob: hex_bytes(&blob),
    };
    write_json(&checksum_path(root), &sealed).is_ok()
}

/// Records the checksum of the file at `path`, or of every file in that folder, as it is now.
fn stamp_path(root: &Path, path: &Path, actor: &Actor) {
    let mut paths = Vec::new();
    every_file(path, &mut paths);
    paths.retain(|path| inside_project(root, path));
    stamp_files(root, &paths, actor, Stamping::Saved);
}

/// Why checksums are recorded.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stamping {
    /// The files were saved in Slide.
    Saved,
    /// They changed while the person had them open.
    WhileOpen,
    /// They have none yet. Those that have one keep it.
    New,
}

/// The files in `path`, or `path` itself, with those that are no documents ([`is_passing`]).
fn every_file(path: &Path, out: &mut Vec<PathBuf>) {
    fn look(path: &Path, way: &Way<'_>, out: &mut Vec<PathBuf>) {
        if path.is_dir() {
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                let path = entry.path();
                way.go(&path, is_link(&entry), |way| look(&path, way, out));
            }
        } else if path.is_file() {
            out.push(path.to_path_buf());
        }
    }
    look(path, &Way::from(path), out);
}

/// How many files are recorded at once. The whole record is written each time, so one file at a
/// time takes longer and longer; what is not written yet is lost if Slide is closed.
const STAMPED_AT_ONCE: usize = 200;

/// Records the checksums of `paths`, and returns the keys of those it recorded.
fn stamp_files(root: &Path, paths: &[PathBuf], actor: &Actor, why: Stamping) -> Vec<String> {
    let mut done = Vec::new();
    let replace = why != Stamping::New;
    let while_open = why == Stamping::WhileOpen;
    let actor = &members::known_in(root, actor);
    for some in paths.chunks(STAMPED_AT_ONCE) {
        // Reading the files can take long: nobody else waits for the record meanwhile.
        let read: Vec<_> = some
            .iter()
            .filter_map(|path| Some((signoff_key(root, path), hash_steady(path)?)))
            .collect();
        if read.is_empty() {
            continue;
        }
        let lock = lock_shared(root, CHECKSUM_LOCK);
        let (mut file, trusted) = read_checksums(root);
        if lock.is_err() || !trusted {
            if replace {
                late_stamps::keep(root, read, actor, while_open);
            }
            continue;
        }
        let mut new = Vec::new();
        for (key, (hash, facts)) in &read {
            if replace || !file.items.contains_key(key) {
                let mut stamp = stamp_of(*facts, hash, Some(actor), file.sealed);
                stamp.open = while_open;
                file.items.insert(key.clone(), stamp);
                new.push(key.clone());
            }
        }
        if new.is_empty() || late_stamps::write_with(root, &mut file) {
            done.extend(new);
        } else if replace {
            late_stamps::keep(root, read, actor, while_open);
        }
    }
    done
}

/// The checksum of the file at `path` and the facts it had then. They are looked at before and
/// after: one written to meanwhile is read again, so that its record is never of two states.
fn hash_steady(path: &Path) -> Option<(String, FileFacts)> {
    let mut before = file_facts(path);
    let mut hash = hash_file(path)?;
    for _ in 0..3 {
        let after = file_facts(path);
        if after == before {
            break;
        }
        before = after;
        hash = hash_file(path)?;
    }
    Some((hash, before))
}

/// [`stamp_path`] for the files in `path` that have no checksum yet. The others keep theirs: moving
/// a file that was altered does not make it unaltered.
///
/// Returns the keys of those, or none if the project was not looked through before.
fn stamp_unknown(root: &Path, path: &Path, actor: &Actor) -> Vec<String> {
    let (file, trusted) = read_checksums(root);
    if !trusted {
        return Vec::new();
    }
    let mut paths = Vec::new();
    collect_files(path, &mut paths);
    paths.retain(|path| {
        inside_project(root, path) && !file.items.contains_key(&signoff_key(root, path))
    });
    let found = stamp_files(root, &paths, actor, Stamping::New);
    if file.inventoried { found } else { Vec::new() }
}

fn mark_inventoried(root: &Path) {
    let Ok(_lock) = lock_shared(root, CHECKSUM_LOCK) else {
        return;
    };
    let (mut file, trusted) = read_checksums(root);
    if !trusted {
        return;
    }
    file.inventoried = true;
    write_checksums(root, &mut file);
    note_checks_kept(root);
}

/// Drops what is still recorded about an item that was at `path` before and is gone. A new item of
/// the same name must not come up signed off, or tagged, as the old one was.
fn forget_former(root: &Path, path: &Path) -> Result<(), Error> {
    if path.exists() {
        return Ok(());
    }
    match Records::hold(root) {
        // Someone else made one of this name while this waited: what is recorded is about that.
        Ok(_) if path.exists() => return Ok(()),
        Ok(records) => {
            let marks = records.relocate(path, None)?;
            let key = signoff_key(root, path);
            if let Some(who) = told::signed_by(&marks.signoffs, &key) {
                let detail = format!("cleared the sign-offs of what was there before: {who}");
                append_history(root, &Actor::nobody(), "signs_gone", &key, &detail)?;
            }
        }
        // What cannot be read cannot be cleared either, and keeps nobody from adding items.
        Err(Error::Format { .. }) => {}
        Err(error) => return Err(error),
    }
    library::relocate_items(root, path, None);
    Ok(())
}

/// Moves what is at `from` to `to`, with all that the project holds about it by its place. If that
/// cannot follow, the item stays where it is: a signed checklist must not come loose from its
/// sign-offs.
fn move_with_records(root: &Path, from: &Path, to: &Path) -> Result<(), Error> {
    // A save that is going on ends first: it would write the checklist to its old place again.
    let lists = lists_at(from).into_iter();
    let ids = lists.filter_map(|path| Some(read_list(&path).ok()?.id));
    let ids: std::collections::BTreeSet<String> = ids.collect();
    let ids = ids.iter().map(|id| lock_list_id(root, id));
    let _saves = ids.collect::<Result<Vec<_>, _>>()?;
    // Publishing writes down where everything is: nothing may move meanwhile.
    let _items = library::lock_items(root)?;
    let mut records = Records::hold(root)?;
    // First at the new place, too: if this is the last that Slide can do, a signed checklist is
    // signed wherever it is then.
    let before = (records.signoffs.clone(), records.state.file_tags.clone());
    let moved = records.announce(from, to);
    if let Err(error) = moved.and_then(|()| new_names::move_new(from, to)) {
        records.take_back(before);
        return Err(error);
    }
    if let Err(error) = records.relocate(from, Some(to)) {
        fs::rename(to, from).map_err(|e| Error::io(to, e))?;
        return Err(error);
    }
    library::relocate_held(root, from, Some(to));
    Ok(())
}

/// What the project holds about its items by their place, locked so that nobody else writes it.
struct Records<'a> {
    root: &'a Path,
    signoffs: SignOffFile,
    state: ProjectState,
    _locks: [FileLock; 3],
}

impl<'a> Records<'a> {
    fn hold(root: &'a Path) -> Result<Self, Error> {
        let locks = [
            lock_shared(root, SIGNOFF_LOCK)?,
            lock_shared(root, CHECKSUM_LOCK)?,
            lock_shared(root, PROJECT_LOCK)?,
        ];
        Ok(Self {
            root,
            signoffs: read_signoffs(root)?,
            state: load_project(root)?.state,
            _locks: locks,
        })
    }

    /// Says of `to` what is held about `from`, which is about to go there.
    fn announce(&mut self, from: &Path, to: &Path) -> Result<(), Error> {
        let root = self.root;
        let items = copy_keys(&mut self.signoffs.items, root, from, to);
        let unlocked = copy_keys(&mut self.signoffs.unlocked, root, from, to);
        if items || unlocked {
            write_json(&signoff_path(root), &self.signoffs)?;
        }
        if copy_keys(&mut self.state.file_tags, root, from, to) {
            write_project_state(root, &self.state)?;
        }
        Ok(())
    }

    /// Writes what was held before [`Self::announce`], as nothing was moved after all. Someone
    /// else's item can be at the new place, and is not signed by that.
    fn take_back(&mut self, (signoffs, tags): (SignOffFile, BTreeMap<String, Vec<u64>>)) {
        let root = self.root;
        self.signoffs = signoffs;
        self.state.file_tags = tags;
        // The move failed already, and that is told. A new item there clears what is left.
        let _ = write_json(&signoff_path(root), &self.signoffs);
        let _ = write_project_state(root, &self.state);
    }

    /// Moves what is held about `from` to `to`, or takes it out and returns it. On an error all is
    /// as it was.
    fn relocate(mut self, from: &Path, to: Option<&Path>) -> Result<DeletedMarks, Error> {
        let root = self.root;
        let held = |key: &String| place_in(root, key).is_some_and(|place| place.starts_with(from));
        let signed = self.signoffs.items.keys().any(held);
        let signed = signed || self.signoffs.unlocked.keys().any(held);
        let before = if signed {
            Some(fs::read(signoff_path(root)).map_err(|e| Error::io(signoff_path(root), e))?)
        } else {
            None
        };
        let mut marks = DeletedMarks {
            signoffs: relocate_keys(&mut self.signoffs.items, root, from, to),
            unlocked: relocate_keys(&mut self.signoffs.unlocked, root, from, to),
            ..DeletedMarks::default()
        };
        if signed {
            write_json(&signoff_path(root), &self.signoffs)?;
        }
        let was = (self.state.file_tags.clone(), self.state.origins.clone());
        (marks.tags, marks.origins) = relocate_file_tags(&mut self.state, root, from, to);
        if (&was.0, &was.1) != (&self.state.file_tags, &self.state.origins)
            && let Err(error) = write_project_state(root, &self.state)
        {
            if let Some(before) = before {
                let path = signoff_path(root);
                // Whole or not at all: whatever stops this must not leave half of them.
                replace_file(&path, &before)?;
            }
            return Err(error);
        }
        marks.stamps = relocate_stamps(root, from, to);
        Ok(marks)
    }
}

/// Gives `to` the entries of `from` and everything in it, which keeps them. Whether there are any.
fn copy_keys<V: Clone>(
    items: &mut BTreeMap<String, V>,
    root: &Path,
    from: &Path,
    to: &Path,
) -> bool {
    let (from_key, to_key) = (signoff_key(root, from), signoff_key(root, to));
    let inner = |key: &String| {
        let rest = key.strip_prefix(&from_key)?;
        let is_it = rest.is_empty() || rest.starts_with('/');
        is_it.then(|| format!("{to_key}{rest}"))
    };
    let copied = items.iter();
    let copied = copied.filter_map(|(key, value)| Some((inner(key)?, value.clone())));
    let copied: Vec<(String, V)> = copied.collect();
    let any = !copied.is_empty();
    items.extend(copied);
    any
}

/// Splits off the entries of `from` and everything in it. With `to` they come back under that
/// path; without it they are returned apart, as the marks of an item that left the project.
fn relocate_keys<V>(
    items: &mut BTreeMap<String, V>,
    root: &Path,
    from: &Path,
    to: Option<&Path>,
) -> BTreeMap<String, V> {
    let from_key = signoff_key(root, from);
    let prefix = format!("{from_key}/");
    let mut gone = BTreeMap::new();
    for (key, value) in std::mem::take(items) {
        if key == from_key || key.starts_with(&prefix) {
            gone.insert(key, value);
        } else {
            items.insert(key, value);
        }
    }
    let Some(to) = to else {
        return gone;
    };
    let to_key = signoff_key(root, to);
    for (key, value) in gone {
        let rest = key.strip_prefix(&from_key).unwrap_or("");
        items.insert(format!("{to_key}{rest}"), value);
    }
    BTreeMap::new()
}

/// Moves the checksums of `from` to `to`, or takes them out and returns them. For whoever holds
/// their lock.
fn relocate_stamps(root: &Path, from: &Path, to: Option<&Path>) -> BTreeMap<String, FileStamp> {
    let (mut file, trusted) = read_checksums(root);
    if !trusted || file.items.is_empty() {
        return BTreeMap::new();
    }
    let gone = relocate_keys(&mut file.items, root, from, to);
    write_checksums(root, &mut file);
    gone
}

fn file_mtime(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

fn inventory_if_needed_with(root: &Path, file: &ChecksumFile, on_bytes: &mut dyn FnMut(u64)) {
    if file.inventoried {
        return;
    }
    let mut paths = Vec::new();
    collect_files(&docs_dir(root), &mut paths);
    let mut found = Vec::new();
    for path in paths {
        let size = file_len(&path);
        if let Some(hash) = hash_file_with(&path, on_bytes) {
            found.push((path, hash));
        } else {
            on_bytes(size);
        }
    }
    let Ok(_lock) = lock_shared(root, CHECKSUM_LOCK) else {
        return;
    };
    let (mut file, trusted) = read_checksums(root);
    if !trusted {
        return;
    }
    for (path, hash) in found {
        file.items
            .entry(signoff_key(root, &path))
            .or_insert_with(|| new_stamp(&path, &hash, None, file.sealed));
    }
    file.inventoried = true;
    write_checksums(root, &mut file);
}

/// Writes the stamps a scan brought up to date. A stamp someone wrote meanwhile is newer and stays.
fn write_scanned_stamps(root: &Path, scanned: Vec<(String, FileStamp, FileStamp, String)>) {
    if scanned.is_empty() {
        return;
    }
    let Ok(_lock) = lock_shared(root, CHECKSUM_LOCK) else {
        return;
    };
    let (mut file, trusted) = read_checksums(root);
    if !trusted {
        return;
    }
    let sealed = file.sealed;
    for (key, before, mut after, plain) in scanned {
        if let Some(held) = file.items.get_mut(&key)
            && *held == before
        {
            after.hash = stored_hash(&plain, sealed);
            *held = after;
        }
    }
    write_checksums(root, &mut file);
}

/// Writes the sign-off digests a scan brought up to date, leaving every other mark as it is now.
fn write_scanned_signs(root: &Path, scanned: &[(String, ItemSignOff, String)]) {
    if scanned.is_empty() {
        return;
    }
    let Ok(_lock) = lock_shared(root, SIGNOFF_LOCK) else {
        return;
    };
    let Ok(mut file) = read_signoffs(root) else {
        return;
    };
    for (key, before, hash) in scanned {
        let Some(held) = file.items.remove(key) else {
            continue;
        };
        let mut marks = held.into_vec();
        for mark in &mut marks {
            if mark == before {
                mark.hash.clone_from(hash);
                mark.algo = "crc32".into();
            }
        }
        file.items.insert(key.clone(), StoredMarks::Many(marks));
    }
    let _ = write_json(&signoff_path(root), &file);
}

fn collect_files(path: &Path, out: &mut Vec<PathBuf>) {
    collect_on_way(path, &Way::from(path), out);
}

fn collect_on_way(path: &Path, way: &Way<'_>, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        collect_folder(path, way, out);
    } else if path.is_file() {
        out.push(path.to_path_buf());
    }
}

/// [`collect_files`] of a folder. Reading a folder already says which entries are folders; only a
/// link has to be asked where it leads.
fn collect_folder(dir: &Path, way: &Way<'_>, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if is_passing(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => collect_folder(&path, way, out),
            Ok(kind) if kind.is_file() => out.push(path),
            _ => {
                way.go(&path, is_link(&entry), |way| {
                    collect_on_way(&path, way, out);
                });
            }
        }
    }
}

/// Every document of the project with what the file system says about it now.
fn collect_documents(root: &Path) -> Vec<(PathBuf, FileFacts)> {
    let mut paths = Vec::new();
    collect_files(&docs_dir(root), &mut paths);
    paths
        .into_iter()
        .map(|path| {
            let facts = file_facts(&path);
            (path, facts)
        })
        .collect()
}

/// What [`scan_documents`] found.
#[derive(Clone, Debug, Default)]
pub struct DocumentScan {
    /// Integrity of every document, keyed like sign-offs.
    pub integrity: BTreeMap<String, ItemIntegrity>,
    /// How many bytes were read.
    pub hashed: u64,
    /// [`docs_fingerprint`] of the documents as the scan found them.
    pub fingerprint: u64,
    /// What [`missing_files`] says. Only those are looked for that the scan did not come across.
    pub missing: Vec<PathBuf>,
}

/// Integrity of every file in `.slide-docs`, keyed like sign-offs.
#[must_use]
pub fn scan_integrity(root: &Path) -> std::collections::BTreeMap<String, ItemIntegrity> {
    scan_integrity_progress(root, &mut |_, _| {})
}

/// [`scan_integrity`], reporting hashed bytes and the total as it goes.
pub fn scan_integrity_progress(
    root: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> std::collections::BTreeMap<String, ItemIntegrity> {
    scan_integrity_counted(root, progress).0
}

/// [`scan_integrity_progress`], plus how many bytes were actually read.
pub fn scan_integrity_counted(
    root: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> (std::collections::BTreeMap<String, ItemIntegrity>, u64) {
    let scan = scan_documents(root, progress);
    (scan.integrity, scan.hashed)
}

/// Checks every document against the recorded checksums, reporting hashed bytes and the total.
#[expect(
    clippy::too_many_lines,
    reason = "one scan walks every document, updates stamps, and records the mark"
)]
pub fn scan_documents(root: &Path, progress: &mut dyn FnMut(u64, u64)) -> DocumentScan {
    let _ = ensure_docs(root);
    late_stamps::catch_up(root);
    let mut documents = collect_documents(root);
    capitals::follow(root, documents.iter().map(|(path, _)| path.as_path()));
    let (mut file, trusted) = read_checksums(root);
    let fingerprint = fingerprint_of(root, &mut documents);
    let scan_bytes: u64 = documents.iter().map(|(_, facts)| facts.size).sum();
    let inventory_bytes = if trusted && !file.inventoried {
        scan_bytes
    } else {
        0
    };
    let total = inventory_bytes.saturating_add(scan_bytes).max(1);
    let mut done = 0_u64;
    let mut hashed = 0_u64;
    progress(done, total);
    if trusted {
        inventory_if_needed_with(root, &file, &mut |n| {
            done = done.saturating_add(n);
            hashed = hashed.saturating_add(n);
            progress(done.min(total), total);
        });
        let (fresh, _) = read_checksums(root);
        file = fresh;
        note_checks_kept(root);
    }
    let policies = load_project(root).map_or_default(|project| project.state.policies);
    let mut sealed_now = BTreeMap::new();
    let mut signoffs = load_signoffs(root);
    let now = unix_now();
    let mut stamps_now = Vec::new();
    let mut signs_now = Vec::new();
    let mut out = std::collections::BTreeMap::new();
    for (path, FileFacts { size, mtime, ctime }) in documents {
        let key = signoff_key(root, &path);
        let stamp = file.items.get(&key);
        let marks = signoffs.get(&key).map_or(&[][..], Vec::as_slice);
        let sign_digest_ok = signoffs.get(&key).is_none_or(|marks| {
            marks.iter().all(|sign| {
                sign.hash.is_empty() || stamp.is_some_and(|held| held.hash == sign.hash)
            })
        });
        if trusted
            && let Some(held) = stamp.filter(|held| stamp_fresh(held, size, mtime, ctime))
            && sign_digest_ok
        {
            let sealed = if file.sealed {
                held.hash.clone()
            } else {
                seal_hash(&held.hash)
            };
            sealed_now.insert(key.clone(), sealed);
            done = done.saturating_add(size);
            progress(done.min(total), total);
            let mark = opened_clean(
                root,
                &key,
                integrity_mark(&path, None, stamp, marks, trusted, true, now),
            );
            out.insert(key, mark);
            continue;
        }
        let mut counted = 0_u64;
        let current = hash_file_with(&path, &mut |n| {
            counted = counted.saturating_add(n);
            done = done.saturating_add(n);
            progress(done.min(total), total);
        })
        .unwrap_or_else(|| {
            done = done.saturating_add(size);
            progress(done.min(total), total);
            String::new()
        });
        hashed = hashed.saturating_add(counted);
        // Another program can hold the file so that it cannot be read. It is then as it was as far
        // as its size and time tell.
        let read = !current.is_empty();
        if read {
            sealed_now.insert(key.clone(), seal_hash(&current));
        } else if let Some(held) = stamp {
            sealed_now.insert(key.clone(), held.hash.clone());
        }
        let matched = stamp.is_some_and(|held| {
            if !read {
                return held.size == size && held.mtime == mtime;
            }
            stamp_matches_file(&path, held, &current, file.sealed, &mut |n| {
                hashed = hashed.saturating_add(n);
            })
        });
        if trusted
            && matched
            && !current.is_empty()
            && let Some(held) = file.items.get_mut(&key)
        {
            let before = held.clone();
            held.hash = stored_hash(&current, file.sealed);
            held.size = size;
            held.mtime = mtime;
            held.ctime = ctime;
            held.algo = "crc32".into();
            // Writing down what is there already would be a change in the project's folder, which
            // is looked at again for each.
            if *held != before {
                stamps_now.push((key.clone(), before, held.clone(), current.clone()));
            }
        }
        if let Some(marks) = signoffs.get_mut(&key)
            && !current.is_empty()
        {
            for signed in marks {
                if sign_matches_file(&path, signed, &current, &mut |n| {
                    hashed = hashed.saturating_add(n);
                }) && (signed.algo != "crc32" || signed.hash != seal_hash(&current))
                {
                    let before = signed.clone();
                    signed.hash = seal_hash(&current);
                    signed.algo = "crc32".into();
                    signs_now.push((key.clone(), before, signed.hash.clone()));
                }
            }
        }
        let mark = opened_clean(
            root,
            &key,
            integrity_mark(
                &path,
                read.then_some(current.as_str()),
                file.items.get(&key),
                signoffs.get(&key).map_or(&[][..], Vec::as_slice),
                trusted,
                matched,
                now,
            ),
        );
        out.insert(key, mark);
    }
    mark_folders(root, &file, &signoffs, &sealed_now, now, &mut out);
    mark_unlocked(root, &signoffs, now, &mut out);
    if !policies.warn_after_sign_off {
        for (key, mark) in &mut out {
            let marks = signoffs.get(key).map_or(&[][..], Vec::as_slice);
            quiet_change(mark, file.items.contains_key(key), marks);
        }
    }
    write_scanned_stamps(root, stamps_now);
    write_scanned_signs(root, &signs_now);
    DocumentScan {
        missing: missing_but(root, |key| out.contains_key(key)),
        integrity: out,
        hashed,
        fingerprint,
    }
}

/// Size and mtime of every document, for a cheap "did anything change?" check.
#[must_use]
pub fn docs_fingerprint(root: &Path) -> u64 {
    fingerprint_of(root, &mut collect_documents(root))
}

/// Puts `documents` in order and sums up what is known about them.
fn fingerprint_of(root: &Path, documents: &mut [(PathBuf, FileFacts)]) -> u64 {
    documents.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = crc32fast::Hasher::new();
    for (path, facts) in documents.iter() {
        hasher.update(signoff_key(root, path).as_bytes());
        hasher.update(&facts.size.to_le_bytes());
        hasher.update(&facts.mtime.to_le_bytes());
        hasher.update(&facts.ctime.to_le_bytes());
    }
    u64::from(hasher.finalize())
}

/// How a document changed that was last recorded so.
fn how_saved(stamp: Option<&FileStamp>) -> HowChanged {
    if stamp.is_some_and(|stamp| stamp.open) {
        HowChanged::WhileOpen
    } else {
        HowChanged::Item
    }
}

/// Marks a checklist as changed since the last of `signs` whose results are `other` ones now.
fn other_results(
    signs: &[ItemSignOff],
    other: impl Fn(&ItemSignOff) -> bool,
    now: u64,
) -> Option<ItemIntegrity> {
    let stale = signs.iter().filter(|sign| other(sign));
    let sign = stale.max_by_key(|sign| sign.at)?;
    // Before the sign-offs after it that are about the results there are now.
    let current = signs.iter().filter(|one| !other(one) && one.at > sign.at);
    let until = current.map(|sign| sign.at.saturating_sub(1)).min();
    Some(ItemIntegrity::AlteredAfterSignOff {
        sign: sign.clone(),
        at: now,
        name: String::new(),
        account: String::new(),
        changed_at: until.unwrap_or(now).max(sign.at),
        how: HowChanged::Results,
    })
}

/// A checklist that was unlocked is not signed any more once its formulas come to something else,
/// though nobody wrote in it.
fn mark_unlocked(
    root: &Path,
    signoffs: &BTreeMap<String, Vec<ItemSignOff>>,
    now: u64,
    out: &mut BTreeMap<String, ItemIntegrity>,
) {
    let Ok(file) = read_signoffs(root) else {
        return;
    };
    let mut asked = BTreeMap::new();
    for key in file.unlocked.keys() {
        if matches!(out.get(key), Some(ItemIntegrity::Signed(_)))
            && let Some(marks) = signoffs.get(key)
            && marks.iter().any(|mark| !mark.results.is_empty())
            && let Some(path) = place_in(root, key)
        {
            asked.insert(path, (key, marks));
        }
    }
    let paths: Vec<PathBuf> = asked.keys().cloned().collect();
    for (path, told) in frozen::results_now(root, &paths) {
        if let Some((key, marks)) = asked.get(&path)
            && let Some(mark) = other_results(marks, |sign| sign.is_about_other(&told), now)
        {
            out.insert((*key).clone(), mark);
        }
    }
}

fn integrity_mark(
    path: &Path,
    current: Option<&str>,
    stamp: Option<&FileStamp>,
    signs: &[ItemSignOff],
    trusted: bool,
    stamp_ok: bool,
    now: u64,
) -> ItemIntegrity {
    let hash_changed = !trusted || stamp.is_none() || !stamp_ok;
    let changed_since = |signed: &ItemSignOff| {
        let later_write = stamp.is_some_and(|held| held.at > signed.at);
        if signed.hash.is_empty() {
            hash_changed || later_write
        } else if let Some(current) = current {
            signed.hash != current
                && signed.hash != seal_hash(current)
                && !sign_matches_file(path, signed, current, &mut |_| {})
        } else if stamp.is_some_and(|held| held.hash == signed.hash) {
            false
        } else {
            later_write
        }
    };
    // One sign-off of what is no longer there counts, however new the others are.
    let stale = signs
        .iter()
        .filter(|sign| changed_since(sign))
        .max_by_key(|sign| sign.at);
    if stale.is_none()
        && let Some(mark) = other_results(signs, |sign| sign.outdated, now)
    {
        return mark;
    }
    let signed_changed = stale.is_some();
    let sign = stale
        .or_else(|| signs.iter().max_by_key(|sign| sign.at))
        .cloned();
    let outside = hash_changed;
    let changer = if outside {
        String::new()
    } else {
        stamp.map_or_default(|held| held.name.clone())
    };
    let changer_account = if outside {
        String::new()
    } else {
        stamp.map_or_default(|held| held.account.clone())
    };
    let changed_at = if outside {
        file_mtime(path)
    } else {
        stamp.map_or_else(|| file_mtime(path), |held| held.at)
    };
    if let Some(sign) = sign {
        if signed_changed {
            ItemIntegrity::AlteredAfterSignOff {
                sign,
                at: now,
                name: changer,
                account: changer_account,
                changed_at,
                how: how_saved(stamp.filter(|_| !outside)),
            }
        } else {
            ItemIntegrity::Signed(sign)
        }
    } else if hash_changed {
        ItemIntegrity::Altered {
            at: now,
            modified: file_mtime(path),
            name: String::new(),
            account: String::new(),
        }
    } else {
        ItemIntegrity::Clean
    }
}

/// Removes the steps with these ids. Empty groups stay. Returns the checklist, and the steps as
/// they were, for [`restore_steps`].
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn delete_steps(
    path: &Path,
    ids: &[String],
    actor: &Actor,
) -> Result<(Checklist, Vec<DeletedStep>), Error> {
    let root = require_right(path, actor, ChecklistRight::RemoveSteps)?;
    let _lock = lock_checklist(path, &root)?.kept();
    let mut list = load_checklist(path)?;
    if list.groups.iter().any(|group| {
        group
            .steps
            .iter()
            .any(|step| step.answer.complete && ids.iter().any(|id| id == &step.id))
    }) {
        return Err(Error::StepComplete);
    }
    let was = list.clone();
    let mut deleted = Vec::new();
    for group in &mut list.groups {
        for (index, step) in group.steps.iter().enumerate() {
            if ids.contains(&step.id) {
                deleted.push(DeletedStep {
                    group_id: group.id.clone(),
                    index,
                    step: step.clone(),
                });
            }
        }
        group.steps.retain(|step| !ids.contains(&step.id));
    }
    list.revision = list.revision.saturating_add(1);
    frozen::before_write(&root, path, &was, &list, actor)?;
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "delete_steps", &list.id, "deleted steps")?;
    Ok((list, deleted))
}

/// One step removed by [`delete_steps`], with the place it held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedStep {
    /// Group the step belonged to.
    pub group_id: String,
    /// Index in that group before the delete.
    pub index: usize,
    /// The step as it was stored.
    pub step: Step,
}

/// Puts deleted steps back where they were.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn restore_steps(
    path: &Path,
    deleted: &[DeletedStep],
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::RemoveSteps)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let mut ordered = deleted.to_vec();
    ordered.sort_by(|a, b| a.group_id.cmp(&b.group_id).then(a.index.cmp(&b.index)));
    for item in ordered {
        if list.step(&item.step.id).is_some() {
            continue;
        }
        let Some(group) = list
            .groups
            .iter_mut()
            .find(|group| group.id == item.group_id)
        else {
            continue;
        };
        let at = item.index.min(group.steps.len());
        group.steps.insert(at, item.step);
    }
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "restore_steps", &list.id, "restored steps")?;
    Ok(list)
}

/// Changes a step's code, instruction, or answer type.
/// A type change drops an answer that no longer fits the new type.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn update_step(
    path: &Path,
    step_id: &str,
    code: &str,
    text: &str,
    answer_type: AnswerType,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::EditSteps)?;
    let _lock = lock_checklist(path, &root)?.kept();
    let mut list = load_checklist(path)?;
    let was = list.clone();
    let step = list.step_mut(step_id).ok_or_else(|| Error::Format {
        path: path.to_path_buf(),
        message: format!("no step {step_id}"),
    })?;
    if step.answer.complete {
        return Err(Error::StepComplete);
    }
    code.trim().clone_into(&mut step.code);
    text.clone_into(&mut step.text);
    retype(step, answer_type);
    list.revision = list.revision.saturating_add(1);
    frozen::before_write(&root, path, &was, &list, actor)?;
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "update_step", step_id, "edited a step")?;
    Ok(list)
}

/// Changes how a step is answered. What was written for it is kept in the comment.
fn retype(step: &mut Step, answer_type: AnswerType) {
    if step.answer_type == answer_type {
        return;
    }
    match answer_type {
        AnswerType::Text => {
            if !matches!(step.answer.value, Some(crate::AnswerValue::Text(_))) {
                step.answer.value = Some(crate::AnswerValue::Text(String::new()));
            }
        }
        AnswerType::YesNo | AnswerType::YesNoNa | AnswerType::Completion | AnswerType::Table => {
            match step.answer.value.take() {
                // What was written is kept with the comment.
                Some(crate::AnswerValue::Text(text)) if !text.trim().is_empty() => {
                    if step.answer.comment.trim().is_empty() {
                        step.answer.comment = text;
                    } else {
                        step.answer.comment = format!("{}; {text}", step.answer.comment);
                    }
                }
                Some(crate::AnswerValue::Text(_)) => {}
                other => step.answer.value = other,
            }
            if !answer_type.takes(step.answer.value.as_ref()) {
                step.answer.value = None;
            }
        }
    }
    step.answer_type = answer_type;
    step.table = (answer_type == AnswerType::Table).then(|| crate::Table::new(3, 3));
    step.answer.revision = step.answer.revision.saturating_add(1);
}

/// Moves a step up (`delta` < 0) or down (`delta` > 0) inside its group.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn move_step(
    path: &Path,
    step_id: &str,
    delta: i32,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::Reorder)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let Some(group) = list
        .groups
        .iter_mut()
        .find(|group| group.steps.iter().any(|step| step.id == step_id))
    else {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: format!("no step {step_id}"),
        });
    };
    let Some(ix) = group.steps.iter().position(|step| step.id == step_id) else {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: format!("no step {step_id}"),
        });
    };
    let next = if delta < 0 {
        ix.saturating_sub(1)
    } else {
        (ix + 1).min(group.steps.len().saturating_sub(1))
    };
    if next != ix {
        group.steps.swap(ix, next);
        list.revision = list.revision.saturating_add(1);
        write_list(&root, path, &mut list)?;
        stamp_path(&root, path, actor);
        append_history(&root, actor, "move_step", step_id, "moved a step")?;
    }
    Ok(list)
}

/// Moves `step_id` so it sits before `before_id`, or at the end of `group_id` without one. The
/// last group takes it when neither says where.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn place_step(
    path: &Path,
    step_id: &str,
    before_id: Option<&str>,
    group_id: Option<&str>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::Reorder)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let missing = || Error::Format {
        path: path.to_path_buf(),
        message: format!("no step {step_id}"),
    };
    if list.step(step_id).is_none() {
        return Err(missing());
    }
    // Before itself is where it is. Once it is taken out, that place could not be found.
    if before_id == Some(step_id) {
        return Ok(list);
    }
    let mut moving = None;
    for group in &mut list.groups {
        if let Some(ix) = group.steps.iter().position(|step| step.id == step_id) {
            moving = Some(group.steps.remove(ix));
            break;
        }
    }
    let step = moving.ok_or_else(missing)?;
    let place = before_id
        .and_then(|before| {
            list.groups.iter().enumerate().find_map(|(at, group)| {
                let ix = group.steps.iter().position(|held| held.id == before)?;
                Some((at, ix))
            })
        })
        .or_else(|| {
            let at = list
                .groups
                .iter()
                .position(|group| Some(group.id.as_str()) == group_id)
                .or_else(|| list.groups.len().checked_sub(1))?;
            Some((at, list.groups.get(at)?.steps.len()))
        });
    let Some((at, ix)) = place else {
        return Err(missing());
    };
    if let Some(group) = list.groups.get_mut(at) {
        group.steps.insert(ix, step);
    }
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "move_step", step_id, "moved a step")?;
    Ok(list)
}

/// Moves a group, with every step in it, so it sits before `before_id` or at the end.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the group is missing.
pub fn place_group(
    path: &Path,
    group_id: &str,
    before_id: Option<&str>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::Reorder)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let Some(ix) = list.groups.iter().position(|group| group.id == group_id) else {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: format!("no group {group_id}"),
        });
    };
    // Dropping a group before itself leaves the order as it is. After the move
    // that id is gone, and treating it as missing would send the group to the end.
    if before_id == Some(group_id) {
        return Ok(list);
    }
    let group = list.groups.remove(ix);
    if let Some(before) = before_id
        && let Some(at) = list.groups.iter().position(|held| held.id == before)
    {
        list.groups.insert(at, group);
    } else {
        list.groups.push(group);
    }
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "move_group", group_id, "moved a group")?;
    Ok(list)
}

/// Moves a group, with every step in it, up (`delta < 0`) or down.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the group is missing.
pub fn move_group(
    path: &Path,
    group_id: &str,
    delta: i32,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let list = load_checklist(path)?;
    let Some(ix) = list.groups.iter().position(|group| group.id == group_id) else {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: format!("no group {group_id}"),
        });
    };
    let next = if delta < 0 {
        ix.saturating_sub(1)
    } else {
        (ix + 1).min(list.groups.len().saturating_sub(1))
    };
    if next == ix {
        return Ok(list);
    }
    let before = if next > ix {
        list.groups.get(next + 1).map(|group| group.id.clone())
    } else {
        list.groups.get(next).map(|group| group.id.clone())
    };
    place_group(path, group_id, before.as_deref(), actor)
}

/// Replaces the visibility rules on one step.
///
/// `was` is what the rules were when they were read: what others changed since then stays.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the step is missing.
pub fn set_step_rules(
    path: &Path,
    step_id: &str,
    was: &[StepRule],
    rules: Vec<StepRule>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::RulesTags)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let step = list.step_mut(step_id).ok_or_else(|| Error::Format {
        path: path.to_path_buf(),
        message: format!("no step {step_id}"),
    })?;
    let rules = merge_rules(&step.rules, was, rules);
    step.rules = clean_rules(&root, step_id, &step.rules, rules);
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "set_step_rules", step_id, "edited step rules")?;
    Ok(list)
}

/// One step in any checklist of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRef {
    /// Checklist file.
    pub list_path: PathBuf,
    /// Checklist title.
    pub list_title: String,
    /// Step id.
    pub step_id: String,
    /// Step code.
    pub code: String,
    /// Step text.
    pub text: String,
}

/// Every checklist under the project documents, with its path.
#[must_use]
pub fn list_checklists(root: &Path) -> Vec<(PathBuf, Checklist)> {
    list_tree(root).map_or_default(|tree| checklists_in(&tree))
}

/// The checklists among the items of `tree`, as [`list_checklists`] reads them.
#[must_use]
pub fn checklists_in(tree: &TreeItem) -> Vec<(PathBuf, Checklist)> {
    checklists_with_results(tree).lists
}

/// The checklists of a project as far as they can be read.
#[derive(Debug)]
pub struct Checklists {
    /// Each with its path.
    pub lists: Vec<(PathBuf, Checklist)>,
    /// Those that cannot be read. Files of other programs are not among them.
    pub unread: Vec<PathBuf>,
    /// Why the results that the signed ones keep cannot be read, if they cannot: their formulas have
    /// none then.
    pub results: Result<(), Error>,
}

/// As [`checklists_in`], with what is missing.
#[must_use]
pub fn checklists_with_results(tree: &TreeItem) -> Checklists {
    let (mut lists, unread) = collect_checklists(tree);
    let root = find_project_root(&tree.path).filter(|_| !lists.is_empty());
    let results = root.map_or(Ok(()), |root| attach_signed(&root, &mut lists));
    Checklists {
        lists,
        unread,
        results,
    }
}

/// As [`list_checklists`], without the results that signed ones keep.
fn read_lists(root: &Path) -> Result<Vec<(PathBuf, Checklist)>, Error> {
    Ok(collect_checklists(&list_tree(root)?).0)
}

/// Every step in every checklist of the project.
#[must_use]
pub fn project_steps(root: &Path) -> Vec<StepRef> {
    steps_in(&list_checklists(root))
}

/// Every step of `lists`, as [`project_steps`] gives them.
#[must_use]
pub fn steps_in(lists: &[(PathBuf, Checklist)]) -> Vec<StepRef> {
    let mut out = Vec::new();
    for (path, list) in lists {
        for group in &list.groups {
            for step in &group.steps {
                out.push(StepRef {
                    list_path: path.clone(),
                    list_title: list.title.clone(),
                    step_id: step.id.clone(),
                    code: step.code.clone(),
                    text: step.text.clone(),
                });
            }
        }
    }
    out
}

/// The checklists among the items of `tree`, and those that cannot be read.
fn collect_checklists(tree: &TreeItem) -> (Vec<(PathBuf, Checklist)>, Vec<PathBuf>) {
    let (mut lists, mut unread) = (Vec::new(), Vec::new());
    let mut tries = 5;
    for_each_list(tree, &mut |path| {
        let mut read = read_list(path);
        // Another program replacing the file takes it away for a moment.
        while tries > 0 && matches!(read, Err(Error::Io { .. })) {
            tries -= 1;
            std::thread::sleep(std::time::Duration::from_millis(40));
            read = read_list(path);
        }
        match read {
            Ok(list) => lists.push((path.to_path_buf(), list)),
            // One that is not there any more lacks nothing.
            Err(error) if path.exists() && is_damaged(path, &error) => {
                unread.push(path.to_path_buf());
            }
            Err(_) => {}
        }
        Ok(())
    })
    .unwrap_or_default();
    (lists, unread)
}

fn for_each_list(
    item: &TreeItem,
    each: &mut impl FnMut(&Path) -> Result<(), Error>,
) -> Result<(), Error> {
    if !item.is_dir && item.conflict_of.is_none() && is_list_path(&item.path) {
        each(&item.path)?;
    }
    item.children
        .iter()
        .try_for_each(|child| for_each_list(child, each))
}

/// Checks that every checklist of the project can be read. The error is about one that cannot.
fn lists_are_whole(root: &Path) -> Result<(), Error> {
    for_each_list(&list_tree(root)?, &mut |path| match read_list(path) {
        Err(error) if is_damaged(path, &error) => Err(error),
        _ => Ok(()),
    })
}

/// Whether the file at `path`, which `error` came of, may be a checklist all the same.
fn is_damaged(path: &Path, error: &Error) -> bool {
    !matches!(error, Error::Format { .. }) || was_checklist(path)
}

/// Whether a file that cannot be read as a checklist may be a damaged one, and not that of another
/// program. What is left of a checklist begins as one, or there is nothing left in it.
#[must_use]
pub fn was_checklist(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return true;
    };
    // An editor may have saved it with a mark at its beginning.
    let marks: [&[u8]; 3] = [b"\xEF\xBB\xBF", b"\xFF\xFE", b"\xFE\xFF"];
    let text = marks.iter().find_map(|mark| bytes.strip_prefix(*mark));
    let mut text = text.unwrap_or(&bytes).iter();
    let first = text.find(|byte| **byte != 0 && !byte.is_ascii_whitespace());
    first.is_none_or(|first| *first == b'{')
}

/// The ids of all steps and groups.
fn project_target_ids(root: &Path) -> std::collections::HashSet<String> {
    let lists = list_checklists(root).into_iter();
    let groups = lists.flat_map(|(_, list)| list.groups);
    let ids = groups.flat_map(|group| {
        let steps = group.steps.into_iter().map(|step| step.id);
        steps.chain([group.id])
    });
    ids.collect()
}

/// `rules`, made from what the rules `was` before, with what `held`, those on disk, has besides: a
/// rule that someone else added or changed meanwhile stays unless it was changed here too.
fn merge_rules(held: &[StepRule], was: &[StepRule], mut rules: Vec<StepRule>) -> Vec<StepRule> {
    for now in held {
        let before = was.iter().find(|rule| rule.id == now.id);
        if before == Some(now) {
            continue;
        }
        let here = rules.iter_mut().find(|rule| rule.id == now.id);
        match (here, before) {
            (Some(here), Some(before)) if here == before => here.clone_from(now),
            (None, None) => rules.push(now.clone()),
            _ => {}
        }
    }
    // One that is gone from disk and was not changed here was removed by someone else.
    rules.retain(|rule| !was.contains(rule) || held.iter().any(|now| now.id == rule.id));
    rules
}

/// Leaves out of `rules` what they cannot act on: the step or group they belong to, targets and
/// tags that are not in the project, and conditions without the text they look for. A target that
/// `held`, the rules so far, had already stays: its checklist may only be unreadable just now.
fn clean_rules(
    root: &Path,
    source_id: &str,
    held: &[StepRule],
    rules: Vec<StepRule>,
) -> Vec<StepRule> {
    let mut known = project_target_ids(root);
    let spots = held.iter().flat_map(|rule| &rule.spots);
    known.extend(spots.map(|spot| spot.step.clone()));
    known.extend(held.iter().flat_map(|rule| rule.targets.iter().cloned()));
    let mut tags: std::collections::HashSet<u64> = load_project(root)
        .map_or_default(|project| project.state.tags.iter().map(|tag| tag.id).collect());
    tags.extend(held.iter().flat_map(|rule| &rule.tags));
    let mut ids = std::collections::HashSet::new();
    let mut cleaned = Vec::new();
    for mut rule in rules {
        rule.targets
            .retain(|target| known.contains(target) && target != source_id);
        rule.tags.retain(|tag| tags.contains(tag));
        let by_cell = rule.cell.is_some();
        rule.spots
            .retain(|spot| known.contains(&spot.step) && (by_cell || spot.step != source_id));
        let value = rule.when.value();
        if value.is_some_and(|value| value.trim().is_empty()) || rule.is_idle() {
            continue;
        }
        if rule.id.trim().is_empty() || !ids.insert(rule.id.clone()) {
            rule.id = new_id();
        }
        cleaned.push(rule);
    }
    cleaned
}

/// Replaces the visibility rules on one group.
///
/// `was` is what the rules were when they were read: what others changed since then stays.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the group is missing.
pub fn set_group_rules(
    path: &Path,
    group_id: &str,
    was: &[StepRule],
    rules: Vec<StepRule>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::RulesTags)?;
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let group = list
        .groups
        .iter_mut()
        .find(|group| group.id == group_id)
        .ok_or_else(|| Error::Format {
            path: path.to_path_buf(),
            message: format!("no group {group_id}"),
        })?;
    let rules = merge_rules(&group.rules, was, rules);
    group.rules = clean_rules(&root, group_id, &group.rules, rules);
    let fits = |rule: &StepRule| rule.cell.is_none() && for_groups(&rule.when);
    group.rules.retain(fits);
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(
        &root,
        actor,
        "set_group_rules",
        group_id,
        "changed group rules",
    )?;
    Ok(list)
}

/// Sets the tags on a group.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist or the file cannot be written.
pub fn set_group_tags(
    path: &Path,
    group_id: &str,
    tags: &[u64],
    touched: Option<&[u64]>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::RulesTags)?;
    let known = known_tags(&root);
    let _lock = lock_checklist(path, &root)?;
    let mut list = load_checklist(path)?;
    let group = list
        .groups
        .iter_mut()
        .find(|group| group.id == group_id)
        .ok_or_else(|| Error::Format {
            path: path.to_path_buf(),
            message: format!("no group {group_id}"),
        })?;
    group.tags = merge_tags(&group.tags, tags, touched, &known);
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    append_history(&root, actor, "set_group_tags", group_id, "tagged a group")?;
    Ok(list)
}

/// The ids of the tags that the project at `root` has.
fn known_tags(root: &Path) -> std::collections::HashSet<u64> {
    load_project(root)
        .map_or_default(|project| project.state.tags.iter().map(|tag| tag.id).collect())
}

/// The tags `held` has on disk after they were set to `tags`. With `touched`, only those tags change
/// and the others stay: someone else can have put them there meanwhile.
fn merge_tags(
    held: &[u64],
    tags: &[u64],
    touched: Option<&[u64]>,
    known: &std::collections::HashSet<u64>,
) -> Vec<u64> {
    let changes = |tag: &&u64| touched.is_none_or(|touched| touched.contains(tag));
    let kept = held.iter().filter(|tag| !changes(tag));
    let mut out: Vec<u64> = kept
        .chain(tags.iter().filter(changes))
        .copied()
        .filter(|tag| known.contains(tag))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn require_project_edit(root: &Path, actor: &Actor) -> Result<(), Error> {
    require_identity(actor)?;
    let project = load_writable(root)?;
    if project.state.may(&actor.account, ChecklistRight::RulesTags) {
        Ok(())
    } else {
        Err(Error::ChecklistLocked)
    }
}

fn write_project_state(root: &Path, state: &ProjectState) -> Result<(), Error> {
    raise_format(root)?;
    write_json(&project_state_path(root), state)
}

fn project_state_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(PROJECT_STATE)
}

/// Adds a project tag, or updates the tag with `id`.
///
/// # Errors
///
/// Fails when the role cannot edit the project or the file cannot be written.
pub fn save_project_tag(
    root: &Path,
    actor: &Actor,
    id: Option<u64>,
    name: &str,
    emoji: &str,
    color: u32,
) -> Result<ProjectState, Error> {
    require_project_edit(root, actor)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Format {
            path: root.to_path_buf(),
            message: "tag name is empty".into(),
        });
    }
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_writable(root)?;
    // Two tags with one name could not be told apart, and a rule on one would leave the other.
    let said = name.to_lowercase();
    let namesake = |tag: &ProjectTag| Some(tag.id) != id && tag.name.to_lowercase() == said;
    if project.state.tags.iter().any(namesake) {
        return Err(Error::TagExists);
    }
    if let Some(id) = id {
        let tag = project
            .state
            .tags
            .iter_mut()
            .find(|tag| tag.id == id)
            .ok_or_else(|| Error::Format {
                path: root.to_path_buf(),
                message: format!("no tag {id}"),
            })?;
        name.clone_into(&mut tag.name);
        emoji.trim().clone_into(&mut tag.emoji);
        tag.color = color;
    } else {
        let next = tags::next_tag(&project.state);
        project.state.tags.push(ProjectTag {
            id: next,
            guid: new_id(),
            name: name.to_owned(),
            emoji: emoji.trim().to_owned(),
            color,
        });
    }
    write_project_state(root, &project.state)?;
    append_history(root, actor, "save_tag", name, "saved a project tag")?;
    Ok(project.state)
}

/// Sets the tags on a file or checklist. With `touched`, only those of them change.
///
/// # Errors
///
/// Fails when the role cannot edit the project or the file cannot be written.
pub fn set_file_tags(
    root: &Path,
    path: &Path,
    tags: &[u64],
    touched: Option<&[u64]>,
    actor: &Actor,
) -> Result<ProjectState, Error> {
    require_project_edit(root, actor)?;
    if protected_item(root, path) {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "this item cannot be tagged".into(),
        });
    }
    let lock_path = root.join(DATA_DIR).join(LOCKS_DIR).join("project.lock");
    let _lock = FileLock::acquire(&lock_path)?;
    let mut project = load_writable(root)?;
    let known: std::collections::HashSet<u64> =
        project.state.tags.iter().map(|tag| tag.id).collect();
    let key = signoff_key(root, path);
    let held = project.state.file_tags.get(&key);
    let tags = merge_tags(held.map_or(&[], Vec::as_slice), tags, touched, &known);
    if tags.is_empty() {
        project.state.file_tags.remove(&key);
    } else {
        project.state.file_tags.insert(key, tags);
    }
    write_project_state(root, &project.state)?;
    append_history(
        root,
        actor,
        "set_file_tags",
        &key_name(path),
        "tagged an item",
    )?;
    Ok(project.state)
}

/// Sets the tags on steps of one checklist, each step's own. With `touched`, only those of them
/// change.
///
/// # Errors
///
/// Fails when the role cannot edit the checklist, a step is missing or the file cannot be written.
pub fn set_step_tags(
    path: &Path,
    steps: &[(String, Vec<u64>)],
    touched: Option<&[u64]>,
    actor: &Actor,
) -> Result<Checklist, Error> {
    let root = require_right(path, actor, ChecklistRight::RulesTags)?;
    let known = known_tags(&root);
    let lock = lock_checklist(path, &root)?.kept();
    let mut list = load_checklist(path)?;
    let was = list.clone();
    for (step_id, tags) in steps {
        let step = list.step_mut(step_id).ok_or_else(|| Error::Format {
            path: path.to_path_buf(),
            message: format!("no step {step_id}"),
        })?;
        step.tags = merge_tags(&step.tags, tags, touched, &known);
    }
    frozen::before_write(&root, path, &was, &list, actor)?;
    list.revision = list.revision.saturating_add(1);
    write_list(&root, path, &mut list)?;
    stamp_path(&root, path, actor);
    // An entry for each of many steps takes a while, and others may be waiting to save.
    drop(lock);
    for (step_id, _) in steps {
        append_history(&root, actor, "set_step_tags", step_id, "tagged a step")?;
    }
    Ok(list)
}

fn key_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

type TagsAndOrigins = (BTreeMap<String, Vec<u64>>, BTreeMap<String, ItemOrigin>);

/// Moves the tags of `from`, and what it came from, to `to`, or takes them out and returns them.
fn relocate_file_tags(
    state: &mut ProjectState,
    root: &Path,
    from: &Path,
    to: Option<&Path>,
) -> TagsAndOrigins {
    let tags = relocate_keys(&mut state.file_tags, root, from, to);
    let origins = relocate_keys(&mut state.origins.items, root, from, to);
    // Where what is new in a library goes follows its folder. A deleted one can come back.
    if let Some(to) = to {
        for library in state.origins.libraries.values_mut() {
            if let Some(place) = place_in(root, &library.place)
                && let Ok(inner) = place.strip_prefix(from)
            {
                let next = to.components().chain(inner.components());
                library.place = signoff_key(root, &next.collect::<PathBuf>());
            }
        }
    }
    (tags, origins)
}

fn copy_file_tags(dest_root: &Path, source: &Path, dest: &Path) {
    let Some(source_root) = find_project_root(source) else {
        return;
    };
    let Ok(_lock) = lock_shared(dest_root, PROJECT_LOCK) else {
        return;
    };
    let Ok(mut project) = load_project(dest_root) else {
        return;
    };
    let from_key = signoff_key(&source_root, source);
    let prefix = format!("{from_key}/");
    // Another project has its own ids for tags of the same name.
    let there = if source_root == dest_root {
        None
    } else {
        let Ok(there) = load_project(&source_root) else {
            return;
        };
        let used: Vec<u64> = there
            .state
            .file_tags
            .iter()
            .filter(|(key, _)| *key == &from_key || key.starts_with(&prefix))
            .flat_map(|(_, tags)| tags.iter().copied())
            .collect();
        let mut tags = there.state.tags.clone();
        tags.retain(|tag| used.contains(&tag.id));
        copies::add_missing(&mut project.state, &tags);
        let ids = copies::matching_tags(&there.state.tags, &project.state.tags);
        Some((there.state.file_tags, ids))
    };
    let held = there
        .as_ref()
        .map_or(&project.state.file_tags, |(held, _)| held);
    let mut added = Vec::new();
    for (key, value) in held {
        if key == &from_key || key.starts_with(&prefix) {
            let rest = key.strip_prefix(&from_key).unwrap_or("");
            let mut tags = value.clone();
            if let Some((_, ids)) = &there {
                tags = tags
                    .iter()
                    .filter_map(|tag| ids.get(tag).copied())
                    .collect();
                tags.sort_unstable();
            }
            if !tags.is_empty() {
                added.push((format!("{}{rest}", signoff_key(dest_root, dest)), tags));
            }
        }
    }
    if added.is_empty() {
        return;
    }
    for (key, value) in added {
        project.state.file_tags.insert(key, value);
    }
    let _ = write_project_state(dest_root, &project.state);
}

/// Counts and live users for a project preview.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectSummary {
    /// Folders under the documents tree.
    pub folders: usize,
    /// Checklists.
    pub checklists: usize,
    /// Other files.
    pub files: usize,
    /// People with a live open marker.
    pub open_users: usize,
    /// Approved members.
    pub members: usize,
}

/// Counts documents and people currently in the project.
#[must_use]
pub fn project_summary(root: &Path) -> ProjectSummary {
    let mut summary = ProjectSummary::default();
    if let Ok(project) = load_project(root) {
        summary.members = project
            .state
            .members
            .iter()
            .filter(|member| member.status == MemberStatus::Approved)
            .count();
    }
    if let Ok(tree) = list_tree(root) {
        count_tree(&tree, true, &mut summary);
    }
    summary.open_users = open_user_count(root);
    summary
}

fn count_tree(item: &TreeItem, root: bool, summary: &mut ProjectSummary) {
    if !root {
        if item.is_dir {
            summary.folders += 1;
        } else if is_list_path(&item.path) {
            summary.checklists += 1;
        } else {
            summary.files += 1;
        }
    }
    for child in &item.children {
        count_tree(child, false, summary);
    }
}

fn open_user_count(root: &Path) -> usize {
    let dir = root.join(DATA_DIR).join(OPEN_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return 0;
    };
    let now = unix_now();
    let mut accounts = std::collections::HashSet::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(mark) = read_json::<OpenMark>(&path) else {
            continue;
        };
        if now.saturating_sub(mark.at) <= 45 {
            accounts.insert(mark.account.to_lowercase());
        }
    }
    accounts.len()
}

/// Records that `actor` has `path` open.
///
/// # Errors
///
/// Fails when the checklist or the marker cannot be written.
pub fn mark_list_open(path: &Path, actor: &Actor) -> Result<(), Error> {
    let root = find_project_root(path).ok_or_else(|| Error::NotProject(path.to_path_buf()))?;
    let list = read_list(path)?;
    let dir = root.join(DATA_DIR).join(OPEN_DIR);
    fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    let marker = dir.join(open_marker_name(&list.id, actor));
    write_json(
        &marker,
        &OpenMark {
            id: list.id,
            path: path.to_string_lossy().into_owned(),
            account: actor.account.clone(),
            pid: std::process::id(),
            at: unix_now(),
        },
    )
}

/// Drops the open marker this process wrote for `path`.
pub fn clear_list_open(path: &Path, actor: &Actor) {
    let Some(root) = find_project_root(path) else {
        return;
    };
    let Ok(list) = read_list(path) else {
        return;
    };
    let marker = root
        .join(DATA_DIR)
        .join(OPEN_DIR)
        .join(open_marker_name(&list.id, actor));
    let _ = fs::remove_file(marker);
}

/// How many pages of this process show each checklist.
static LISTS_SHOWN: LazyLock<Mutex<HashMap<PathBuf, usize>>> = LazyLock::new(Mutex::default);

/// Says that a page shows the checklist at `path`, until [`release_list`].
pub fn hold_list(path: &Path) {
    *LISTS_SHOWN.lock().entry(path.to_path_buf()).or_default() += 1;
}

/// Says that a page that [`hold_list`] was called for shows it no more.
pub fn release_list(path: &Path) {
    let mut shown = LISTS_SHOWN.lock();
    if let Some(count) = shown.get_mut(path) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            shown.remove(path);
        }
    }
    drop(shown);
}

/// Whether a page of this process shows the checklist at `path`.
#[must_use]
pub fn list_held(path: &Path) -> bool {
    LISTS_SHOWN.lock().contains_key(path)
}

/// Drops every open marker this process wrote under `root`.
pub fn clear_open_for_pid(root: &Path) {
    let dir = root.join(DATA_DIR).join(OPEN_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let pid = std::process::id();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(mark) = read_json::<OpenMark>(&path) else {
            let _ = fs::remove_file(&path);
            continue;
        };
        if mark.pid == pid {
            let _ = fs::remove_file(path);
        }
    }
}

/// Whether a live marker says someone has this checklist open.
#[must_use]
pub fn list_is_open(root: &Path, path: &Path) -> bool {
    lists_at(path)
        .iter()
        .any(|list| list_marker_live(root, list, None))
}

/// Whether someone other than `actor` in this Slide has this checklist open, or one in this folder.
#[must_use]
pub fn list_is_open_elsewhere(root: &Path, path: &Path, actor: &Actor) -> bool {
    lists_at(path)
        .iter()
        .any(|list| list_marker_live(root, list, Some(actor)))
}

/// Whether someone other than `actor` in this Slide has `path` open, or another program locks it,
/// so that it cannot be copied.
#[must_use]
pub fn item_is_busy(path: &Path, actor: &Actor) -> bool {
    if let Some(root) = find_project_root(path)
        && list_is_open_elsewhere(&root, path, actor)
    {
        return true;
    }
    file_locked(path)
}

fn file_locked(path: &Path) -> bool {
    some_file_locked(path, &Way::from(path))
}

fn some_file_locked(path: &Path, way: &Way<'_>) -> bool {
    if path.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return false;
        };
        return entries.flatten().any(|entry| {
            let path = entry.path();
            let look = |way: &Way<'_>| some_file_locked(&path, way);
            way.go(&path, is_link(&entry), look).unwrap_or(false)
        });
    }
    if !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .is_err()
    }
    #[cfg(not(windows))]
    {
        fs::OpenOptions::new().read(true).open(path).is_err()
    }
}

/// Files each person opened from the project, so that what they save there is known to be theirs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct OpenLog {
    /// Older notes: one person per file.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    items: BTreeMap<String, OpenNote>,
    /// Account in lower case, then the file.
    #[serde(default)]
    people: BTreeMap<String, BTreeMap<String, OpenNote>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct OpenNote {
    at: u64,
    account: String,
    name: String,
}

fn open_log_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join("opened-files.json")
}

fn read_open_log(root: &Path) -> OpenLog {
    by_person(read_json(&open_log_path(root)).unwrap_or_default())
}

/// Older ones had only the last note of each file.
fn by_person(mut log: OpenLog) -> OpenLog {
    for (key, note) in std::mem::take(&mut log.items) {
        log.people
            .entry(note.account.to_lowercase())
            .or_default()
            .insert(key, note);
    }
    log
}

/// Changes the notes of opened files, one writer at a time.
fn edit_open_log<T>(root: &Path, edit: impl FnOnce(&mut OpenLog) -> T) -> Option<T> {
    let _lock = lock_shared(root, OPENED_LOCK).ok()?;
    let mut log = by_person(read_to_change(&open_log_path(root)).ok()?);
    let done = edit(&mut log);
    write_json(&open_log_path(root), &log).ok()?;
    Some(done)
}

fn relocate_opened(root: &Path, from: &Path, to: &Path) {
    if open_log_path(root).is_file() {
        edit_open_log(root, |log| {
            for notes in log.people.values_mut() {
                relocate_keys(notes, root, from, Some(to));
            }
        });
    }
}

/// Records that `path` was opened from the project, with the time of that open.
pub fn note_project_open(root: &Path, path: &Path, actor: &Actor) {
    if !path.is_file() || !inside_project(root, path) || is_archived(root) {
        return;
    }
    let actor = &members::known_in(root, actor);
    edit_open_log(root, |log| {
        log.people
            .entry(actor.account.to_lowercase())
            .or_default()
            .insert(
                signoff_key(root, path),
                OpenNote {
                    at: unix_now(),
                    account: actor.account.clone(),
                    name: actor.name.clone(),
                },
            );
    });
}

fn file_was_opened(root: &Path, key: &str) -> bool {
    read_open_log(root)
        .people
        .values()
        .any(|notes| notes.contains_key(key))
}

fn opened_clean(root: &Path, key: &str, mark: ItemIntegrity) -> ItemIntegrity {
    if matches!(mark, ItemIntegrity::Altered { .. }) && file_was_opened(root, key) {
        ItemIntegrity::Clean
    } else {
        mark
    }
}

/// Updates the checksums of the files `actor` opened from the project and changed, one or all of
/// them, and forgets those opens. A file still open in another program keeps its note, as it can
/// be saved again; so do the files other people opened.
fn reseal_opens(root: &Path, only: Option<&str>, actor: &Actor) {
    let who = actor.account.to_lowercase();
    let mine = |log: &OpenLog| -> Vec<String> {
        log.people.get(&who).map_or_default(|notes| {
            notes
                .keys()
                .filter(|key| only.is_none_or(|only| only == *key))
                .cloned()
                .collect()
        })
    };
    if is_archived(root) || mine(&read_open_log(root)).is_empty() {
        return;
    }
    let (held, _) = read_checksums(root);
    let mut closed = Vec::new();
    for key in mine(&read_open_log(root)) {
        let Some(path) = places::document_in(root, &key) else {
            continue;
        };
        if !file_locked(&path) {
            closed.push(key.clone());
        }
        // Only looking at a file does not make this person the one who saved it last. A sign-off has
        // a checksum of its own, so a signed file still shows as changed, and now by whom.
        let same = held.items.get(&key).is_some_and(|stamp| {
            hash_file(&path)
                .is_some_and(|now| stamp_matches_file(&path, stamp, &now, held.sealed, &mut |_| {}))
        });
        if !same && inside_project(root, &path) {
            stamp_files(root, &[path], actor, Stamping::WhileOpen);
            let who = members::known_in(root, actor);
            let detail = format!("changed while {} ({}) had it open", who.name, who.initials);
            let _ = append_history(root, &Actor::nobody(), "changed_open", &key, &detail);
        }
    }
    edit_open_log(root, |log| {
        if let Some(notes) = log.people.get_mut(&who) {
            notes.retain(|key, _| !closed.contains(key));
        }
    });
}

/// Updates the checksum of one file that `actor` opened from the project, then forgets
/// that open.
pub fn reseal_project_open(root: &Path, path: &Path, actor: &Actor) {
    reseal_opens(root, Some(&signoff_key(root, path)), actor);
}

/// Updates checksums of the files `actor` opened from the project, then forgets those
/// opens.
pub fn reseal_project_opens(root: &Path, actor: &Actor) {
    reseal_opens(root, None, actor);
}

/// Records checksums for files that have none yet, such as items just dropped into the project.
pub fn stamp_new_files(root: &Path, actor: &Actor) {
    if !is_archived(root) {
        let found = stamp_unknown(root, &docs_dir(root), actor);
        checks::note_found(root, &found, actor);
    }
}

/// Gives a new id to any checklist in `root` whose id is already used by another list, and the tags
/// of this project to one that came from another.
///
/// # Errors
///
/// Fails when a checklist cannot be read or written.
pub fn adopt_dropped_lists(root: &Path) -> Result<(), Error> {
    // Under another name it would be taken for a new one.
    follow_capitals(root);
    if settled::is_settled(root) {
        return Ok(());
    }
    match adopt_all_lists(root) {
        // Someone else is at it, or still copying: what they write is looked at after.
        Err(Error::Busy) => Ok(()),
        adopted => adopted,
    }
}

/// Sorts checklists of the project at `root` that may be copies of each other: the one Slide already
/// knows is the original, or else the one that was here first. A name says nothing:
/// "Planning - Copy.list" sorts before "Planning.list".
pub fn first_come(root: &Path, lists: &mut [PathBuf]) {
    let (stamps, _) = read_checksums(root);
    let known = |path: &Path| stamps.items.contains_key(&signoff_key(root, path));
    lists.sort_by_cached_key(|path| {
        let created = fs::metadata(path)
            .and_then(|meta| meta.created())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let by_sync = conflicts::is_named_by_sync(path);
        (!known(path), by_sync, created, path.clone())
    });
}

/// As [`adopt_dropped_lists`], for work that cannot begin before it is done.
fn adopt_all_lists(root: &Path) -> Result<(), Error> {
    let mut seen = std::collections::HashMap::<String, PathBuf>::new();
    let mut lists = Vec::new();
    if is_archived(root) {
        return Ok(());
    }
    ensure_docs(root)?;
    let _lock = lock_shared(root, ADOPT_LOCK)?.kept();
    collect_list_paths(&docs_dir(root), &mut lists);
    first_come(root, &mut lists);
    let (stamps, whole) = read_checksums(root);
    // Without the whole record of the files, those that were here all along are not known either.
    let whole = whole && stamps.inventoried;
    let known = |path: &Path| stamps.items.contains_key(&signoff_key(root, path));
    // One that cannot be written, such as a read-only file, does not keep the others back.
    let mut failed = None;
    let mut state = load_project(root).map(|project| project.state);
    // Those copied together get new ids together, so that rules between them act on the copies.
    let mut together: BTreeMap<(PathBuf, usize), Vec<(PathBuf, String)>> = BTreeMap::new();
    let mut times = std::collections::HashMap::<(PathBuf, String), usize>::new();
    for path in lists {
        let Ok(mut list) = read_list(&path) else {
            continue;
        };
        if let Ok(state) = &mut state {
            let tags = copies::foreign_tags(&list, state, !known(&path));
            match copies::bring_tags(root, &tags) {
                Ok(Some(more)) => *state = more,
                Ok(None) => {}
                // It would lose them for good: it is looked at again the next time.
                Err(error) => {
                    failed.get_or_insert(error);
                    continue;
                }
            }
            let answered = state.library.is_some() && library::holds_answers(&list);
            let foreign = whole && !known(&path) && is_done_elsewhere(root, &list);
            if (copies::take_tags(&mut list, state, !known(&path)) || answered || foreign)
                && let Err(error) =
                    adopt_tags(root, &path, &list.id, state, (!known(&path), foreign))
            {
                failed.get_or_insert(error);
            }
        }
        match seen.entry(list.id.clone()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(path);
            }
            std::collections::hash_map::Entry::Occupied(first) => {
                let folder = copied_folder(first.get(), &path);
                // The same one twice is two copies, not one of them both.
                let nth = times.entry((folder.clone(), list.id.clone())).or_default();
                let same = together.entry((folder, *nth)).or_default();
                same.push((path, list.id));
                *nth += 1;
            }
        }
    }
    for paths in together.into_values() {
        // Someone may have one open already and type in it: that is waited for, and comes along.
        let locks = lock_list_ids(root, paths.iter().map(|(_, id)| id.as_str()));
        let paths: Vec<_> = paths.into_iter().map(|(path, _)| path).collect();
        let new = paths.iter().filter(|path| whole && !known(path));
        let new: Vec<String> = new.map(|path| signoff_key(root, path)).collect();
        match locks.and_then(|_locks| copies::reidentify_all(root, paths, Some(root), None)) {
            Ok(()) => checks::note_found(root, &new, &Actor::nobody()),
            Err(error) => {
                failed.get_or_insert(error);
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Whether steps of `list` were completed, and not in this project: its history knows nothing of the
/// checklist. One that was moved or brought back here is no such one, and nobody can tell while the
/// history is not whole.
fn is_done_elsewhere(root: &Path, list: &Checklist) -> bool {
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    if !steps.any(|step| step.answer.complete) || write_late_history(root) > 0 {
        return false;
    }
    let mut cache = HistoryCache::default();
    let history = cache.load(root).unwrap_or_default();
    cache.unread() == 0
        && !history.is_empty()
        && history.iter().all(|event| event.target != list.id)
}

/// Takes the marks of who completed the steps of `list` off.
fn unmark(list: &mut Checklist) {
    for step in list.groups.iter_mut().flat_map(|group| &mut group.steps) {
        if step.answer.complete {
            step.answer.unmark();
            step.answer.revision = step.answer.revision.saturating_add(1);
        }
    }
}

/// Gives the checklist at `path` the tags of this project, as it is in the file now: someone may have
/// saved it since it was read. One that is `foreign` loses the marks of who completed its steps.
fn adopt_tags(
    root: &Path,
    path: &Path,
    id: &str,
    state: &ProjectState,
    (is_new, foreign): (bool, bool),
) -> Result<(), Error> {
    let _lock = lock_list_id(root, id)?;
    let mut list = read_list(path)?;
    copies::take_tags(&mut list, state, is_new);
    if foreign {
        unmark(&mut list);
    }
    write_list(root, path, &mut list)?;
    if foreign {
        let key = signoff_key(root, path);
        let detail = "cleared the completion marks it came with";
        append_history(root, &Actor::nobody(), "unmark", &key, detail)?;
    }
    Ok(())
}

/// The folder that was copied when `copy` came of `first`: without what both paths end in.
fn copied_folder(first: &Path, copy: &Path) -> PathBuf {
    let mut folder = copy;
    let mut from = first;
    while folder.file_name() == from.file_name()
        && let (Some(above), Some(from_above)) = (folder.parent(), from.parent())
    {
        folder = above;
        from = from_above;
    }
    if folder == copy {
        folder = copy.parent().unwrap_or(copy);
    }
    folder.to_path_buf()
}

#[derive(Serialize, Deserialize)]
struct OpenMark {
    id: String,
    path: String,
    account: String,
    pid: u32,
    at: u64,
}

fn open_marker_name(id: &str, actor: &Actor) -> String {
    let account: String = actor
        .account
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("{}-{}-{account}.json", id_name(id), std::process::id())
}

/// The checklist `path`, or all in that folder.
fn lists_at(path: &Path) -> Vec<PathBuf> {
    let mut lists = Vec::new();
    if path.is_dir() {
        collect_list_paths(path, &mut lists);
    } else if is_list_path(path) {
        lists.push(path.to_path_buf());
    }
    lists
}

fn relocate_open_marks(root: &Path, from: &Path, to: &Path) {
    let dir = root.join(DATA_DIR).join(OPEN_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let from_text = from.to_string_lossy();
    let prefix = format!("{from_text}{}", std::path::MAIN_SEPARATOR);
    for entry in entries.flatten() {
        let marker = entry.path();
        let Ok(mut mark) = read_json::<OpenMark>(&marker) else {
            continue;
        };
        if mark.path == from_text {
            mark.path = to.to_string_lossy().into_owned();
            let _ = write_json(&marker, &mark);
        } else if let Some(rest) = mark.path.strip_prefix(&prefix)
            && let Some(place) = place_in(to, rest)
        {
            mark.path = place.to_string_lossy().into_owned();
            let _ = write_json(&marker, &mark);
        }
    }
}

/// Whether the checklist is open, by someone else than `but` in this Slide.
fn list_marker_live(root: &Path, path: &Path, but: Option<&Actor>) -> bool {
    let Ok(list) = read_list(path) else {
        return false;
    };
    let dir = root.join(DATA_DIR).join(OPEN_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return false;
    };
    let now = std::cell::OnceCell::new();
    for entry in entries.flatten() {
        let marker = entry.path();
        let Ok(mark) = read_json::<OpenMark>(&marker) else {
            continue;
        };
        let own = but
            .is_some_and(|actor| mark.pid == std::process::id() && mark.account == actor.account);
        if mark.id != list.id || own {
            continue;
        }
        // How old it is goes by the clock of the disk it is on, as clocks of computers differ.
        let now = *now.get_or_init(|| crate::lock::time_at(&root.join(DATA_DIR).join(LOCKS_DIR)));
        let written = fs::metadata(&marker).and_then(|meta| meta.modified());
        let age = written.map(|written| now.duration_since(written).unwrap_or_default());
        if age.is_ok_and(|age| age.as_secs() <= 45) {
            return true;
        }
        let _ = fs::remove_file(marker);
    }
    false
}

fn collect_list_paths(path: &Path, out: &mut Vec<PathBuf>) {
    lists_on_way(path, &Way::from(path), out);
}

fn lists_on_way(path: &Path, way: &Way<'_>, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            let name = entry.file_name();
            if name == DATA_DIR || name.to_string_lossy().starts_with('.') {
                continue;
            }
            // The folder said already that this is a file: most of them are no checklists.
            if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                if is_list_path(&child) && conflict_of(&child).is_none() {
                    out.push(child);
                }
                continue;
            }
            way.go(&child, is_link(&entry), |way| {
                lists_on_way(&child, way, out);
            });
        }
        return;
    }
    if is_list_path(path) {
        out.push(path.to_path_buf());
    }
}

fn require_identity(actor: &Actor) -> Result<(), Error> {
    if actor.name.trim().is_empty() || actor.initials.trim().is_empty() {
        Err(Error::IdentityRequired)
    } else {
        Ok(())
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Reads the file at `path`. A virus scanner or a program that keeps folders the same on several
/// computers can hold one that is new for a moment.
fn read_soon(path: &Path) -> std::io::Result<Vec<u8>> {
    for _ in 0..10 {
        match fs::read(path) {
            Err(error) if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) => {
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            done => return done,
        }
    }
    fs::read(path)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, Error> {
    let bytes = read_soon(path).map_err(|e| Error::io(path, e))?;
    // All of these files hold an object. A list would be read as one too, with everything it lacks
    // left out, and then be written over.
    if bytes
        .trim_ascii_start()
        .first()
        .is_some_and(|first| *first == b'[')
    {
        return Err(Error::Format {
            path: path.to_path_buf(),
            message: "a list is not what belongs in this file".into(),
        });
    }
    serde_json::from_slice(&bytes).map_err(|e| Error::Format {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

/// Writes a checklist of the project at `root`, with the names of the tags in it.
fn write_list(root: &Path, path: &Path, list: &mut Checklist) -> Result<(), Error> {
    copies::name_tags(root, list);
    list.format = if copies::has_table_tags(list) {
        LIST_FORMAT_TAGS
    } else {
        FORMAT_VERSION
    };
    // Whatever was tried out in a library stays out of it.
    if library::holds_answers(list) && library::is_library(root) {
        library::clear_answers(list);
    }
    raise_format(root)?;
    undo::note(path, || undo::in_file(path), list);
    let changed = checks::changed_outside(root, path);
    write_json(path, list)?;
    // The save stands, also when nothing can be written about what it covers.
    let _ = checks::note_outside(root, &changed);
    Ok(())
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), Error> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| Error::Format {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    replace_file(path, &bytes)
}

/// Writes `value` to the file at `path`, whose lock is held, and the `line` about it in the history.
/// Without the line the file is as it was: what the history cannot tell is not done.
fn write_told(
    root: &Path,
    path: &Path,
    value: &impl Serialize,
    line: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    raise_format(root)?;
    let before = fs::read(path).ok();
    write_json(path, value)?;
    line().inspect_err(|_| {
        let _ = match before {
            Some(before) => replace_file(path, &before),
            None => fs::remove_file(path).map_err(|e| Error::io(path, e)),
        };
    })
}

/// Replaces a document of the user's, unless it is no longer what `same` knows or stays in use.
fn replace_same(path: &Path, bytes: &[u8], same: impl Fn() -> bool) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.tmp", new_id()));
    let run = || {
        write_synced(&tmp, bytes)?;
        let mut tries = 0;
        loop {
            // Looked at before each try: a program that has it open may save it meanwhile.
            if !same() {
                return Err(std::io::Error::other("the file was changed"));
            }
            match fs::rename(&tmp, path) {
                Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 33)) && tries < 8 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
                done => return done,
            }
        }
    };
    let done = run();
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

fn replace_file(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    // A hidden name of its own: no file of the user's, and no other save, can hold it.
    let tmp = path.with_file_name(format!(".{}.tmp", new_id()));
    let written = write_synced(&tmp, bytes)
        .map_err(|e| Error::io(&tmp, e))
        .and_then(|()| put_in_place(&tmp, path).map_err(|e| Error::io(path, e)));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Renames `tmp` to `path`. Windows refuses that while a backup, a virus scanner or another reader has
/// the old file open, which is over in a moment.
fn put_in_place(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let fixed = || fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly());
    for _ in 0..40 {
        match fs::rename(tmp, path) {
            Err(error)
                if cfg!(windows)
                    && matches!(error.raw_os_error(), Some(5 | 32 | 33))
                    && !fixed() =>
            {
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            done => return done,
        }
    }
    fs::rename(tmp, path)
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Makes the folder `dir` of Slide itself, but not the one it belongs in: a project that was moved,
/// or is away for now, must not be begun anew in its old place.
pub(crate) fn make_inside(dir: &Path) -> Result<(), Error> {
    match fs::create_dir(dir) {
        Err(_) if dir.is_dir() => Ok(()),
        made => made.map_err(|e| Error::io(dir, e)),
    }
}

/// Notes what was done. If that cannot be written now, it is later: the change itself is made.
fn append_history(
    root: &Path,
    actor: &Actor,
    action: &str,
    target: &str,
    detail: &str,
) -> Result<(), Error> {
    let (name, event) = history_entry(root, actor, action, target, detail);
    late_history::note(root, name, event)
}

/// [`append_history`] for what is not done without its entry: to sign, to unlock, to archive, and
/// to say who may do what ([`write_told`]). It fails if that cannot be written now.
fn append_history_now(
    root: &Path,
    actor: &Actor,
    action: &str,
    target: &str,
    detail: &str,
) -> Result<(), Error> {
    let (name, event) = history_entry(root, actor, action, target, detail);
    late_history::write(root, &name, &event)
}

/// An entry of the history for what is done now, with the name of its file.
fn history_entry(
    root: &Path,
    actor: &Actor,
    action: &str,
    target: &str,
    detail: &str,
) -> (String, HistoryEvent) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.unwrap_or_default();
    let actor = &members::known_in(root, actor);
    let event = HistoryEvent {
        at: now.as_secs(),
        account: actor.account.clone(),
        name: actor.name.clone(),
        initials: actor.initials.clone(),
        action: action.to_owned(),
        target: target.to_owned(),
        detail: detail.to_owned(),
    };
    // They are read in the order of their names, and several things are done in one second.
    let name = format!("{}-{:09}-{}.json", event.at, now.subsec_nanos(), new_id());
    (name, event)
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! JSON shapes of a `.slide` project, a `.list` checklist, and `project.json`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Version;
use crate::table::{CellId, FrozenCell, Grid, Hidden, NumberStyle, Spot, Table, TableEntries};

/// Format version written in every project and checklist file.
pub const FORMAT_VERSION: u32 = 1;

/// What a checklist says that has tags in its tables: a Slide that does not know them would lose
/// them as it saves, so it is not to open it.
pub(crate) const LIST_FORMAT_TAGS: u32 = 2;

/// What the `.slide` file says since projects have a number format and remember the tags that were
/// deleted. A Slide that does not know these would lose them as it saves, so it is not to open it.
pub const PROJECT_FORMAT: u32 = 2;

/// The `.slide` entry file: enough to recognise the folder as a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFile {
    /// Two since a Slide of before would lose what is in the project.
    pub format: u32,
    /// Stable project id.
    pub id: String,
    /// Display name.
    pub name: String,
}

/// Shared project state in `.slide-data/project.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectState {
    /// [`FORMAT_VERSION`].
    pub format: u32,
    /// Same id as the `.slide` file.
    pub id: String,
    /// Display name.
    pub name: String,
    /// People who have opened or been added to the project.
    pub members: Vec<Member>,
    /// Initials of removed members, kept so they cannot be reused.
    #[serde(default)]
    pub reserved_initials: Vec<String>,
    /// Sign-off, unlock, archive and skip defaults chosen at setup.
    #[serde(default)]
    pub policies: ProjectPolicies,
    /// Whether the administrator has finished the first-open setup.
    #[serde(default)]
    pub setup_done: bool,
    /// Client, period, address and other engagement details.
    #[serde(default)]
    pub details: ProjectDetails,
    /// Tags that travel with this project.
    #[serde(default)]
    pub tags: Vec<ProjectTag>,
    /// The ids of tags that were deleted. No other tag gets them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired_tags: Vec<u64>,
    /// The guids that those had. A project folder that was copied has the same id as the first one,
    /// and gives the same numbers to other tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired_guids: Vec<String>,
    /// Sign-off roles, their colors, and who may use them. Travels with the project.
    #[serde(default)]
    pub sign_rules: SignRules,
    /// Who archived the project and when. Nothing in an archived project can be changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<Archived>,
    /// The documents' checksums have been recorded once, so a missing record means it was lost.
    #[serde(default)]
    pub checks_kept: bool,
    /// Tag ids on files and checklists, keyed by path relative to the project root.
    #[serde(default)]
    pub file_tags: BTreeMap<String, Vec<u64>>,
    /// Set when this is a library that projects are made from, not a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<LibraryInfo>,
    /// Asked for before a library is edited, and before author mode in a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Password>,
    /// What of it was taken from which library.
    #[serde(default, skip_serializing_if = "Origins::is_empty")]
    pub origins: Origins,
    /// It has noted what comes from a library since it was made. Slide up to 0.15 did not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes_origins: bool,
    /// How everyone in the project writes numbers and dates. Without it each does as on their own
    /// computer.
    #[serde(
        default,
        deserialize_with = "crate::table::sound_style",
        skip_serializing_if = "Option::is_none"
    )]
    pub numbers: Option<NumberStyle>,
}

/// Which items of a project came from which library. Checklists say so themselves, in
/// [`Checklist::library`] and [`Checklist::taken`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Origins {
    /// The libraries, by id.
    pub libraries: BTreeMap<String, LibraryOrigin>,
    /// Folders and files, keyed as [`ProjectState::file_tags`].
    pub items: BTreeMap<String, ItemOrigin>,
    /// Tags.
    pub tags: Vec<TagOrigin>,
    /// Checklists that were asked about by their name: library id, `/`, checklist id.
    pub asked: BTreeSet<String>,
}

impl Origins {
    /// Whether nothing came from a library.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A library that something was taken from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryOrigin {
    /// Its name then.
    pub name: String,
    /// The version whose news were all taken or decided on.
    pub version: Version,
    /// The ids of what it had then, taken or not: anything else is new.
    pub known: BTreeSet<String>,
    /// The project folder it was put in, keyed as [`ProjectState::file_tags`]. Empty for the
    /// project's own.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub place: String,
}

/// The library item that a folder or file is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemOrigin {
    /// The library's id.
    pub library: String,
    /// The item's id in it.
    pub id: String,
    /// The library version it last changed in.
    pub version: Version,
    /// When that was published, in Unix seconds.
    pub at: u64,
    /// The SHA-256 of the file as it was taken. Empty for a folder.
    pub content: String,
    /// The permanent ids of the tags it had in the library.
    pub tags: Vec<String>,
}

/// The library tag that a tag is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagOrigin {
    /// The library's id.
    pub library: String,
    /// The tag's permanent id in it.
    pub id: String,
    /// Its id here.
    pub here: u64,
}

/// What a password is known by. The password itself is kept nowhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Password {
    pub(crate) salt: String,
    /// Argon2id, in hex.
    pub(crate) hash: String,
    /// The memory it takes to make the hash, in KiB.
    pub(crate) memory: u32,
    pub(crate) rounds: u32,
}

/// What a library says about itself, and which versions of it were published.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryInfo {
    /// The version published last, if any was.
    pub version: Version,
    /// What it is for.
    pub description: String,
    /// Who wrote it.
    pub author: String,
    /// The firm or body behind it.
    pub organisation: String,
    /// The standards it follows, such as ISA or IFRS.
    pub framework: String,
    /// Where it applies.
    pub country: String,
    /// The language it is written in.
    pub language: String,
    /// From when it applies.
    pub effective: String,
    /// Whom to ask about it.
    pub contact: String,
    /// Anything else.
    pub notes: String,
    /// The published versions, oldest first.
    pub releases: Vec<Release>,
}

/// One published version of a library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    /// Its number.
    pub version: Version,
    /// Unix seconds.
    pub at: u64,
    /// Who published it.
    pub by: String,
    /// What they said has changed.
    pub note: String,
    /// How many items were new in it.
    pub added: usize,
    /// How many items were changed.
    pub changed: usize,
    /// How many items were no longer in it.
    pub removed: usize,
}

/// One project tag: a name, an emoji and a color.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTag {
    /// Its id in this project.
    pub id: u64,
    /// Its permanent id, which no other tag anywhere has. Empty in one made by Slide up to 0.15.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guid: String,
    /// Display name.
    pub name: String,
    /// Emoji shown with the name.
    #[serde(default)]
    pub emoji: String,
    /// Color as `0xRRGGBB`.
    #[serde(default)]
    pub color: u32,
}

/// Who archived a project, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archived {
    /// Windows account.
    pub account: String,
    /// Display name.
    pub name: String,
    /// Unix seconds.
    pub at: u64,
}

/// Engagement details asked when a project is created.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDetails {
    /// Client or entity name.
    #[serde(default)]
    pub client: String,
    /// Period covered, such as a year end.
    #[serde(default)]
    pub period: String,
    /// Address of the client or site.
    #[serde(default)]
    pub address: String,
    /// People to contact.
    #[serde(default)]
    pub contacts: String,
    /// Why the work is done.
    #[serde(default)]
    pub purpose: String,
}

impl ProjectDetails {
    /// Whether every field is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.client.trim().is_empty()
            && self.period.trim().is_empty()
            && self.address.trim().is_empty()
            && self.contacts.trim().is_empty()
            && self.purpose.trim().is_empty()
    }
}

/// Project policies. Defaults match the agreed first-open setup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent project policy chosen at setup"
)]
pub struct ProjectPolicies {
    /// The same person may prepare and review a checklist.
    #[serde(default = "yes")]
    pub same_person_prepare_review: bool,
    /// Preparer must sign off before the reviewer.
    #[serde(default)]
    pub sign_off_order_matters: bool,
    /// A change after sign-off shows a warning and keeps the old sign-off visible.
    #[serde(default = "yes")]
    pub warn_after_sign_off: bool,
    /// Anyone may unlock a signed checklist.
    #[serde(default = "yes")]
    pub unlock_anyone: bool,
    /// Unlocking needs a reason.
    #[serde(default)]
    pub unlock_needs_reason: bool,
    /// Anyone may archive the project. Archive cannot be undone.
    #[serde(default = "yes")]
    pub archive_anyone: bool,
    /// Skipped steps stay hidden until a menu command shows them.
    #[serde(default = "yes")]
    pub hide_skipped: bool,
    /// Folders, checklists and files can be rearranged only by the roles below.
    #[serde(default)]
    pub lock_structure: bool,
    /// Administrators may rearrange when the structure is locked. Always treated as allowed.
    #[serde(default = "yes")]
    pub structure_admin: bool,
    /// Authors may rearrange when the structure is locked.
    #[serde(default)]
    pub structure_author: bool,
    /// Preparers may rearrange when the structure is locked.
    #[serde(default)]
    pub structure_preparer: bool,
    /// Reviewers may rearrange when the structure is locked.
    #[serde(default)]
    pub structure_reviewer: bool,
    /// Authors may add, change, or remove checklist steps and groups.
    #[serde(default = "yes")]
    pub edit_author: bool,
    /// Preparers may add, change, or remove checklist steps and groups.
    #[serde(default)]
    pub edit_preparer: bool,
    /// Reviewers may add, change, or remove checklist steps and groups.
    #[serde(default)]
    pub edit_reviewer: bool,
    /// Authors may add checklists from a library.
    #[serde(default = "yes")]
    pub library_author: bool,
    /// Preparers may add checklists from a library.
    #[serde(default)]
    pub library_preparer: bool,
    /// Reviewers may add checklists from a library.
    #[serde(default)]
    pub library_reviewer: bool,
    /// Who may take over what is new in a library. `None`: whoever may add from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_roles: Option<Vec<Role>>,
    /// Who may do what in checklists. `None` in projects saved before these rights existed: see
    /// [`Self::rights`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checklist_rights: Option<ChecklistRights>,
}

/// One thing a role may do in a checklist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChecklistRight {
    /// Turn on author mode. The other editing rights need this one too.
    AuthorMode,
    /// Add steps and groups, and change their text and answer type.
    EditSteps,
    /// Remove steps.
    RemoveSteps,
    /// Reorder steps and groups.
    Reorder,
    /// Change rules and tags.
    RulesTags,
    /// Answer steps and comment on them.
    Answer,
    /// Complete steps and reopen them.
    Complete,
}

impl ChecklistRight {
    /// Every right, in the order settings list them.
    pub const ALL: [Self; 7] = [
        Self::AuthorMode,
        Self::EditSteps,
        Self::RemoveSteps,
        Self::Reorder,
        Self::RulesTags,
        Self::Answer,
        Self::Complete,
    ];

    /// Whether the right changes the checklist itself, which only happens in author mode.
    #[must_use]
    pub const fn needs_author_mode(self) -> bool {
        matches!(
            self,
            Self::EditSteps | Self::RemoveSteps | Self::Reorder | Self::RulesTags
        )
    }
}

/// The member roles that hold each [`ChecklistRight`]. Administrators hold them all, listed or not.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistRights {
    /// [`ChecklistRight::AuthorMode`].
    #[serde(default)]
    pub author_mode: Vec<Role>,
    /// [`ChecklistRight::EditSteps`].
    #[serde(default)]
    pub edit_steps: Vec<Role>,
    /// [`ChecklistRight::RemoveSteps`].
    #[serde(default)]
    pub remove_steps: Vec<Role>,
    /// [`ChecklistRight::Reorder`].
    #[serde(default)]
    pub reorder: Vec<Role>,
    /// [`ChecklistRight::RulesTags`].
    #[serde(default)]
    pub rules_tags: Vec<Role>,
    /// [`ChecklistRight::Answer`].
    #[serde(default)]
    pub answer: Vec<Role>,
    /// [`ChecklistRight::Complete`].
    #[serde(default)]
    pub complete: Vec<Role>,
}

impl ChecklistRights {
    fn roles(&self, right: ChecklistRight) -> &Vec<Role> {
        match right {
            ChecklistRight::AuthorMode => &self.author_mode,
            ChecklistRight::EditSteps => &self.edit_steps,
            ChecklistRight::RemoveSteps => &self.remove_steps,
            ChecklistRight::Reorder => &self.reorder,
            ChecklistRight::RulesTags => &self.rules_tags,
            ChecklistRight::Answer => &self.answer,
            ChecklistRight::Complete => &self.complete,
        }
    }

    fn roles_mut(&mut self, right: ChecklistRight) -> &mut Vec<Role> {
        match right {
            ChecklistRight::AuthorMode => &mut self.author_mode,
            ChecklistRight::EditSteps => &mut self.edit_steps,
            ChecklistRight::RemoveSteps => &mut self.remove_steps,
            ChecklistRight::Reorder => &mut self.reorder,
            ChecklistRight::RulesTags => &mut self.rules_tags,
            ChecklistRight::Answer => &mut self.answer,
            ChecklistRight::Complete => &mut self.complete,
        }
    }

    /// Whether `role` is ticked for `right`. Administrators always are.
    #[must_use]
    pub fn ticked(&self, right: ChecklistRight, role: Role) -> bool {
        role == Role::Admin || self.roles(right).contains(&role)
    }

    /// Whether `role` may use `right`: ticked for it and, for an editing right, for author mode.
    #[must_use]
    pub fn allows(&self, right: ChecklistRight, role: Role) -> bool {
        self.ticked(right, role)
            && (!right.needs_author_mode() || self.ticked(ChecklistRight::AuthorMode, role))
    }
}

impl ProjectPolicies {
    /// Whether `role` may update the project from a library. Administrators always may, viewers
    /// never.
    #[must_use]
    pub fn may_update(&self, role: Role) -> bool {
        match (role, &self.update_roles) {
            (Role::Admin, _) => true,
            (Role::Viewer, _) => false,
            (_, Some(roles)) => roles.contains(&role),
            (Role::Author, None) => self.library_author,
            (Role::Preparer, None) => self.library_preparer,
            (Role::Reviewer, None) => self.library_reviewer,
        }
    }

    /// Lets `role` update the project from a library, or not.
    pub fn set_may_update(&mut self, role: Role, on: bool) {
        let mut roles = vec![Role::Author, Role::Preparer, Role::Reviewer];
        roles.retain(|held| {
            if *held == role {
                on
            } else {
                self.may_update(*held)
            }
        });
        self.update_roles = Some(roles);
    }

    /// The checklist rights in force. A project saved before they existed keeps the edit rights it
    /// gave each role, and everyone but viewers may answer and complete.
    #[must_use]
    pub fn rights(&self) -> ChecklistRights {
        if let Some(rights) = &self.checklist_rights {
            return rights.clone();
        }
        let editors: Vec<Role> = [
            (Role::Author, self.edit_author),
            (Role::Preparer, self.edit_preparer),
            (Role::Reviewer, self.edit_reviewer),
        ]
        .into_iter()
        .filter_map(|(role, on)| on.then_some(role))
        .collect();
        let team = vec![Role::Author, Role::Preparer, Role::Reviewer];
        ChecklistRights {
            author_mode: editors.clone(),
            edit_steps: editors.clone(),
            remove_steps: editors.clone(),
            reorder: editors.clone(),
            rules_tags: editors,
            answer: team.clone(),
            complete: team,
        }
    }

    /// Gives `role` a checklist right, or takes it away.
    pub fn set_right(&mut self, right: ChecklistRight, role: Role, on: bool) {
        let mut rights = self.rights();
        let roles = rights.roles_mut(right);
        roles.retain(|held| *held != role);
        if on {
            roles.push(role);
        }
        // An older Slide knows one edit flag for everything, so it only gets a role that may do it all.
        let edits_all = |role| {
            ChecklistRight::ALL
                .into_iter()
                .filter(|right| right.needs_author_mode())
                .all(|right| rights.allows(right, role))
        };
        self.edit_author = edits_all(Role::Author);
        self.edit_preparer = edits_all(Role::Preparer);
        self.edit_reviewer = edits_all(Role::Reviewer);
        self.checklist_rights = Some(rights);
    }
}

const fn yes() -> bool {
    true
}

/// Sign-off roles for a project: names, tick colors, and which membership roles may use them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignRules {
    /// Preparer, reviewer and partner, in menu order.
    #[serde(default = "default_sign_roles")]
    pub roles: Vec<SignRole>,
}

impl Default for SignRules {
    fn default() -> Self {
        Self {
            roles: default_sign_roles(),
        }
    }
}

/// One way a person can sign an item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignRole {
    /// Stable id: `preparer`, `reviewer` or `partner`.
    pub id: String,
    /// Name shown in menus. Editable.
    pub name: String,
    /// Tick color as `0xRRGGBB`.
    pub color: u32,
    /// Membership roles allowed to sign as this role.
    #[serde(default)]
    pub allowed: Vec<Role>,
}

fn default_sign_roles() -> Vec<SignRole> {
    vec![
        SignRole {
            id: "preparer".into(),
            name: "Preparer".into(),
            color: 0x2E7D32,
            allowed: vec![Role::Admin, Role::Author, Role::Preparer],
        },
        SignRole {
            id: "reviewer".into(),
            name: "Reviewer".into(),
            color: 0xC62828,
            allowed: vec![Role::Admin, Role::Reviewer],
        },
        SignRole {
            id: "partner".into(),
            name: "Partner".into(),
            color: 0x1565C0,
            allowed: vec![Role::Admin],
        },
    ]
}

impl SignRules {
    /// The rules in an exported file. Without at least one role, or with two of the same id, it is
    /// no rule set: taking it would leave nobody to sign.
    #[must_use]
    pub fn from_export(bytes: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Exported {
            roles: Vec<SignRole>,
        }
        let Exported { roles } = serde_json::from_slice(bytes).ok()?;
        let mut ids: Vec<&str> = roles.iter().map(|role| role.id.trim()).collect();
        ids.sort_unstable();
        let clear = ids.first().is_some_and(|id| !id.is_empty())
            && ids.windows(2).all(|pair| pair[0] != pair[1]);
        clear.then_some(Self { roles })
    }

    /// The sign role `id`, if the project still has it.
    #[must_use]
    pub fn role(&self, id: &str) -> Option<&SignRole> {
        self.roles.iter().find(|role| role.id == id)
    }

    /// Whether a member of `role` may sign as `id`.
    #[must_use]
    pub fn allows(&self, id: &str, role: Role) -> bool {
        self.role(id)
            .is_some_and(|sign| sign.allowed.contains(&role))
    }
}

impl Default for ProjectPolicies {
    fn default() -> Self {
        Self {
            same_person_prepare_review: true,
            sign_off_order_matters: false,
            warn_after_sign_off: true,
            unlock_anyone: true,
            unlock_needs_reason: false,
            archive_anyone: true,
            hide_skipped: true,
            lock_structure: false,
            structure_admin: true,
            structure_author: false,
            structure_preparer: false,
            structure_reviewer: false,
            edit_author: true,
            edit_preparer: false,
            edit_reviewer: false,
            library_author: true,
            library_preparer: false,
            library_reviewer: false,
            update_roles: None,
            checklist_rights: None,
        }
    }
}

/// One person in the project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Windows account (`DOMAIN\user`) or the local user name.
    pub account: String,
    /// Display name.
    pub name: String,
    /// Unique initials shown on completed steps.
    pub initials: String,
    /// Role in this project.
    pub role: Role,
    /// Whether an administrator has approved the role.
    pub status: MemberStatus,
}

/// What a member may do. Enforcement in this experiment is advisory for a trusted team.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Creates the project, approves roles, edits structure.
    Admin,
    /// Edits checklist definitions.
    Author,
    /// Answers steps.
    Preparer,
    /// Signs off checklists.
    Reviewer,
    /// Reads only.
    Viewer,
}

/// Whether a member may work in the project yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberStatus {
    /// Waiting for an administrator.
    Pending,
    /// Allowed in.
    Approved,
}

/// A `.list` checklist: groups of text steps, with each step's answer in the same file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checklist {
    /// [`FORMAT_VERSION`], or [`LIST_FORMAT_TAGS`] if that is what it needs.
    pub format: u32,
    /// Stable checklist id; renaming the file does not change it.
    pub id: String,
    /// Title shown in the tab.
    pub title: String,
    /// Checklist-wide revision, bumped on every successful save.
    pub revision: u64,
    /// Groups in display order.
    pub groups: Vec<Group>,
    /// Preparer / reviewer sign-off, if any.
    #[serde(default)]
    pub sign_off: Option<SignOff>,
    /// What the tag ids in it stand for, if it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_source: Option<TagSource>,
    /// The published library version it is, if it was published in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<ListVersion>,
    /// The library checklists that groups in it were added from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<ListVersion>,
    /// What the codes of its steps begin with, if that was chosen. Else it goes by the title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code_begin: String,
    /// Results in it that stay as they were, for it is signed. They are not in its file.
    #[serde(skip)]
    pub frozen: Vec<FrozenCell>,
    /// How its project writes numbers, which says what the texts in its answers are. It is not in
    /// its file.
    #[serde(skip)]
    pub numbers: Option<NumberStyle>,
}

/// Which version of a library's checklist this is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListVersion {
    /// The library's id.
    pub library: String,
    /// The checklist's id in the library.
    pub id: String,
    /// The library version it last changed in.
    pub version: Version,
    /// When that was published, in Unix seconds.
    pub at: u64,
    /// The same for its groups and steps, by the id they have here.
    #[serde(default)]
    pub parts: BTreeMap<String, PartVersion>,
    /// Where the project keeps that version, to tell later what changed since. Empty in a library.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base: String,
}

/// Which version of a library's group or step this is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartVersion {
    /// Its id in the library.
    pub id: String,
    /// The library version it last changed in.
    pub version: Version,
    /// When that was published, in Unix seconds.
    pub at: u64,
}

/// The project that the tag ids in a checklist belong to. Another project has other ids.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagSource {
    /// The project's id.
    pub project: String,
    /// The names of the tags, by id.
    pub names: BTreeMap<u64, String>,
    /// How they look. Slide up to 0.20 does not say.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub looks: BTreeMap<u64, TagLook>,
}

/// How a tag looks, and which one it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagLook {
    /// The guid of the tag. Empty if nobody knows it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guid: String,
    /// Emoji shown with the name.
    #[serde(default)]
    pub emoji: String,
    /// Color as `0xRRGGBB`.
    #[serde(default)]
    pub color: u32,
}

impl Default for TagLook {
    /// As a new tag is before anything is picked for it.
    fn default() -> Self {
        Self {
            guid: String::new(),
            emoji: "🏷️".to_owned(),
            color: 0x00_78D4,
        }
    }
}

/// A named group of steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Stable group id.
    pub id: String,
    /// Heading.
    pub title: String,
    /// Steps in display order.
    pub steps: Vec<Step>,
    /// Rules that hide things from this group's completion.
    #[serde(default, deserialize_with = "hide_rules")]
    pub rules: Vec<StepRule>,
    /// Project tag ids assigned to this group.
    #[serde(default)]
    pub tags: Vec<u64>,
}

/// One text step and its answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Stable step id.
    pub id: String,
    /// Human-readable code such as `REV-014`.
    #[serde(default)]
    pub code: String,
    /// Instruction text (plain or Markdown).
    pub text: String,
    /// How the answer is entered.
    pub answer_type: AnswerType,
    /// The table to fill in, for [`AnswerType::Table`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Table>,
    /// Must be complete before sign-off.
    #[serde(default)]
    pub required: bool,
    /// The answer stored with the step.
    #[serde(default)]
    pub answer: Answer,
    /// Rules that hide things from this step's answer.
    #[serde(default, deserialize_with = "hide_rules")]
    pub rules: Vec<StepRule>,
    /// Project tag ids assigned to this step.
    #[serde(default)]
    pub tags: Vec<u64>,
}

/// One visibility rule on a step or group: it hides its targets while its condition matches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(into = "StoredRule")]
pub struct StepRule {
    /// Stable rule id.
    pub id: String,
    /// When this matches the step's answer.
    pub when: RuleWhen,
    /// Ids of the steps and groups it hides.
    pub targets: Vec<String>,
    /// Tag ids: it hides the files, folders, checklists, groups and steps with any of these.
    pub tags: Vec<u64>,
    /// The cell in the step's own table that `when` is about, in place of its answer.
    pub cell: Option<CellId>,
    /// The parts of tables that it hides.
    pub spots: Vec<Spot>,
}

impl StepRule {
    /// Whether it hides nothing.
    #[must_use]
    pub const fn is_idle(&self) -> bool {
        self.targets.is_empty() && self.tags.is_empty() && self.spots.is_empty()
    }
}

/// A rule as it is in the file. Slide up to 0.15 also had rules that showed their targets.
#[derive(Serialize, Deserialize)]
struct StoredRule {
    id: String,
    when: RuleWhen,
    action: StoredAction,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    tags: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cell: Option<CellId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    spots: Vec<Spot>,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredAction {
    Show,
    Hide,
    /// Also parts of tables, or by a cell. An older Slide cannot open such a checklist: it would
    /// leave out what it doesn't know the next time it saves.
    HideParts,
}

impl From<StepRule> for StoredRule {
    fn from(rule: StepRule) -> Self {
        let for_tables = rule.cell.is_some() || !rule.spots.is_empty();
        Self {
            id: rule.id,
            when: rule.when,
            action: if for_tables {
                StoredAction::HideParts
            } else {
                StoredAction::Hide
            },
            targets: rule.targets,
            tags: rule.tags,
            cell: rule.cell,
            spots: rule.spots,
        }
    }
}

/// Reads rules and leaves out those that show their targets: nothing waits for them any more.
fn hide_rules<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<StepRule>, D::Error> {
    let stored = Vec::<StoredRule>::deserialize(from)?;
    Ok(stored
        .into_iter()
        .filter(|rule| rule.action != StoredAction::Show)
        .map(|rule| StepRule {
            id: rule.id,
            when: rule.when,
            targets: rule.targets,
            tags: rule.tags,
            cell: rule.cell,
            spots: rule.spots,
        })
        .collect())
}

/// When a rule matches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleWhen {
    /// The answer is Yes.
    Yes,
    /// The answer is No.
    No,
    /// The answer is N/A.
    Na,
    /// The step is marked complete.
    Complete,
    /// The step is not complete.
    Incomplete,
    /// There is no answer yet.
    Empty,
    /// There is an answer.
    Filled,
    /// The answer equals this text.
    Equals(String),
    /// The answer contains this text.
    Contains(String),
    /// A cell has something else than this. The conditions from here on are for cells only.
    Differs(String),
    /// The number in a cell is less than this.
    Less(String),
    /// The number in a cell is this or less.
    AtMost(String),
    /// The number in a cell is more than this.
    More(String),
    /// The number in a cell is this or more.
    AtLeast(String),
}

impl RuleWhen {
    /// What it compares with, if there is such a thing.
    #[must_use]
    pub const fn value(&self) -> Option<&String> {
        match self {
            Self::Equals(value)
            | Self::Contains(value)
            | Self::Differs(value)
            | Self::Less(value)
            | Self::AtMost(value)
            | Self::More(value)
            | Self::AtLeast(value) => Some(value),
            _ => None,
        }
    }
}

/// How a step is answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerType {
    /// Yes or No.
    #[default]
    YesNo,
    /// Yes, No, or not applicable.
    YesNoNa,
    /// Complete without exceptions, complete with a comment to read, or not applicable.
    Completion,
    /// Short free text.
    Text,
    /// Cells of a [`Table`].
    Table,
}

/// The answer to [`AnswerType::Completion`] that leaves nothing more to say about the step.
pub const NO_EXCEPTIONS: &str = "no_exceptions";
/// The answer to [`AnswerType::Completion`] whose comment says more.
pub const SEE_COMMENT: &str = "see_comment";

impl AnswerType {
    /// What there is to choose from, as it is stored. Nothing for an answer that is written.
    #[must_use]
    pub const fn choices(self) -> &'static [&'static str] {
        match self {
            Self::YesNo => &["yes", "no"],
            Self::YesNoNa => &["yes", "no", "na"],
            Self::Completion => &[NO_EXCEPTIONS, SEE_COMMENT, "na"],
            Self::Text | Self::Table => &[],
        }
    }

    /// Whether `value` answers a step of this type. No answer always does.
    #[must_use]
    pub fn takes(self, value: Option<&AnswerValue>) -> bool {
        match value {
            None => true,
            Some(AnswerValue::Text(_)) => self == Self::Text,
            Some(AnswerValue::Table(_)) => self == Self::Table,
            Some(AnswerValue::Choice(choice)) => self.choices().contains(&choice.as_str()),
        }
    }
}

impl Step {
    /// The table with what is entered in it by `value`, if the step has one.
    #[must_use]
    pub fn grid(&self, value: Option<&AnswerValue>) -> Option<Grid> {
        let table = self.table.as_ref()?;
        let entries = match value {
            Some(AnswerValue::Table(entries)) => Some(entries),
            _ => None,
        };
        (self.answer_type == AnswerType::Table).then(|| table.grid(entries))
    }

    /// Whether `value` answers the step, and not just with blanks. A table is answered once what
    /// its author requires is filled in.
    #[must_use]
    pub fn is_answered(&self, value: Option<&AnswerValue>) -> bool {
        self.is_answered_with(value, &Hidden::default())
    }

    /// As [`Step::is_answered`]. Cells that are `hidden` need nothing.
    #[must_use]
    pub fn is_answered_with(&self, value: Option<&AnswerValue>, hidden: &Hidden) -> bool {
        if let Some(mut grid) = self.grid(value) {
            grid.hide(&self.id, hidden);
            return grid.open_cells().is_empty();
        }
        let blank = matches!(value, Some(AnswerValue::Text(text)) if text.trim().is_empty());
        value.is_some() && !blank && self.answer_type.takes(value)
    }
}

/// A step's stored answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// Bumped each time this answer is saved.
    #[serde(default)]
    pub revision: u64,
    /// Chosen or typed value.
    #[serde(default)]
    pub value: Option<AnswerValue>,
    /// Extra comment.
    #[serde(default)]
    pub comment: String,
    /// Whether the user marked the step complete.
    #[serde(default)]
    pub complete: bool,
    /// Initials of the person who completed it.
    #[serde(default)]
    pub initials: Option<String>,
    /// Display name of the person who completed it.
    #[serde(default)]
    pub completed_by: Option<String>,
    /// Account of that person, which no one else has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_account: Option<String>,
    /// Unix seconds when it was completed.
    #[serde(default)]
    pub completed_at: Option<u64>,
}

impl Answer {
    /// Not complete, and by nobody.
    pub(crate) fn unmark(&mut self) {
        self.complete = false;
        self.initials = None;
        self.completed_by = None;
        self.completed_account = None;
        self.completed_at = None;
    }
}

/// A stored answer value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerValue {
    /// Yes / No / N/A.
    Choice(String),
    /// Free text.
    Text(String),
    /// What was entered in a table.
    Table(TableEntries),
}

impl AnswerValue {
    /// This, unless it is as good as no answer.
    #[must_use]
    pub fn unless_blank(self) -> Option<Self> {
        match &self {
            Self::Text(text) if text.trim().is_empty() => None,
            Self::Table(entries) if entries.is_empty() => None,
            _ => Some(self),
        }
    }
}

/// Checklist sign-off record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignOff {
    /// Who signed.
    pub by: String,
    /// Their initials.
    pub initials: String,
    /// Unix seconds.
    pub at: u64,
    /// Checklist revision that was signed.
    pub revision: u64,
}

impl Checklist {
    /// The step with `id`, if it is in this checklist.
    #[must_use]
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.groups
            .iter()
            .flat_map(|group| group.steps.iter())
            .find(|step| step.id == id)
    }

    /// Mutable step with `id`.
    pub fn step_mut(&mut self, id: &str) -> Option<&mut Step> {
        self.groups
            .iter_mut()
            .flat_map(|group| group.steps.iter_mut())
            .find(|step| step.id == id)
    }
}

impl ProjectState {
    /// Whether the approved member `account` may use a checklist right. Nobody may in an archived
    /// project.
    #[must_use]
    pub fn may(&self, account: &str, right: ChecklistRight) -> bool {
        self.archived.is_none()
            && self.member(account).is_some_and(|member| {
                member.status == MemberStatus::Approved
                    && self.policies.rights().allows(right, member.role)
            })
    }

    /// Whether the approved member `account` may update the project from a library.
    #[must_use]
    pub fn may_update(&self, account: &str) -> bool {
        self.archived.is_none()
            && self.member(account).is_some_and(|member| {
                member.status == MemberStatus::Approved && self.policies.may_update(member.role)
            })
    }

    /// Member for `account`, if present.
    #[must_use]
    pub fn member(&self, account: &str) -> Option<&Member> {
        self.members
            .iter()
            .find(|member| member.account.eq_ignore_ascii_case(account))
    }

    /// Whether `initials` are free, ignoring `except_account`.
    #[must_use]
    pub fn initials_free(&self, initials: &str, except_account: Option<&str>) -> bool {
        let key = initials.trim();
        if key.is_empty() {
            return false;
        }
        let taken = |held: &str| held.eq_ignore_ascii_case(key);
        if self.reserved_initials.iter().any(|held| taken(held)) {
            return false;
        }
        !self.members.iter().any(|member| {
            taken(&member.initials)
                && except_account
                    .is_none_or(|account| !member.account.eq_ignore_ascii_case(account))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sign_off_rule_set_is_imported_as_one() {
        let rules = SignRules::default();
        let exported = serde_json::to_vec(&rules).unwrap_or_default();
        assert_eq!(SignRules::from_export(&exported), Some(rules));
        assert_eq!(SignRules::from_export(b"{\"theme\":\"dark\"}"), None);
        assert_eq!(SignRules::from_export(b"{\"roles\":[]}"), None);
        let twice =
            br#"{"roles":[{"id":"a","name":"A","color":1},{"id":"a","name":"B","color":2}]}"#;
        assert_eq!(SignRules::from_export(twice), None);
    }
}

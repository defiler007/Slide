// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Errors from reading or writing a project.

use std::path::PathBuf;

/// What went wrong in a project operation.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Disk I/O failed.
    #[error("{path}: {source}")]
    Io {
        /// File or folder involved.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A project or checklist file is not valid JSON of this format.
    #[error("{path}: {message}")]
    Format {
        /// File that could not be read.
        path: PathBuf,
        /// Why it was rejected.
        message: String,
    },
    /// The path is not a Slide project or checklist.
    #[error("{0} is not a Slide project")]
    NotProject(PathBuf),
    /// The folder already holds a project.
    #[error("{0} already holds a Slide project")]
    ProjectExists(PathBuf),
    /// Another save held the lock too long.
    #[error("the checklist is busy; try again")]
    Busy,
    /// The same step changed since this save started.
    #[error("step {step_id} was changed by someone else")]
    Conflict {
        /// Step whose revision no longer matches.
        step_id: String,
        /// Checklist as it is on disk now.
        latest: Box<crate::Checklist>,
    },
    /// What a change is to be taken back from was changed by someone else since.
    #[error("it was changed again since, so this cannot be taken back")]
    ChangedSince,
    /// The step was deleted since it was read.
    #[error("the step was deleted by someone else")]
    StepGone(String),
    /// Initials are empty or already used in this project.
    #[error("initials must be unique in the project")]
    InitialsTaken,
    /// Another tag of the project has this name.
    #[error("the project already has a tag with this name")]
    TagExists,
    /// Name or initials are missing.
    #[error("set your name and initials before opening a project")]
    IdentityRequired,
    /// The Windows account is not an approved member.
    #[error("this account is not an approved member of the project")]
    NotMember,
    /// A role request is waiting for an administrator.
    #[error("your role is waiting for an administrator")]
    RolePending,
    /// Only an administrator can do this.
    #[error("only an administrator can do this")]
    NotAdmin,
    /// An administrator can't change or remove themselves.
    #[error("another administrator has to change your role")]
    OwnRole,
    /// The project's folder structure is locked for this role.
    #[error("the project structure is locked for your role")]
    StructureLocked,
    /// This role cannot change checklist steps or groups.
    #[error("your role cannot edit this checklist")]
    ChecklistLocked,
    /// This role cannot answer steps or comment on them.
    #[error("your role cannot answer steps")]
    AnswerLocked,
    /// This role cannot complete or reopen steps.
    #[error("your role cannot complete steps")]
    CompleteLocked,
    /// A step is complete only with an answer.
    #[error("answer this step before completing it")]
    AnswerMissing,
    /// This role cannot archive the project.
    #[error("your role cannot archive this project")]
    ArchiveRefused,
    /// A library's next version has a higher number than its last.
    #[error("the new version must be higher than the last")]
    VersionTooLow,
    /// This role cannot use the project library.
    #[error("your role cannot use the project library")]
    LibraryLocked,
    /// This role cannot update the project from a library.
    #[error("your role cannot update from a library")]
    UpdateLocked,
    /// The project or the library is no longer what the update was worked out for.
    #[error("the project or the library changed meanwhile")]
    UpdateChanged,
    /// What an update would change is reached through a link that leads out of the project.
    #[error("{0} is in a folder that is a link to outside the project, so no update changes it")]
    LeadsOutside(PathBuf),
    /// A user still has this checklist open.
    #[error("this checklist is open; close it before renaming")]
    ChecklistOpen,
    /// The project was archived, so nothing in it can be changed.
    #[error("this project is archived; nothing in it can be changed")]
    Archived,
    /// A signed checklist cannot be changed until it is unlocked.
    #[error("this checklist is signed off; unlock it before changing it")]
    SignedLocked,
    /// A second version that a sync service kept is only looked at.
    #[error("this is a second version of {0} that a sync service kept; it is not changed")]
    ConflictedCopy(PathBuf),
    /// A checklist stays where it is while a sync service's second version of it is beside it.
    #[error("{0} is a second version of this checklist; decide between them first")]
    HasConflictedCopy(PathBuf),
    /// Sign-offs stay with their project, and so does what they are on.
    #[error("{0} is signed off, so it stays in this project")]
    SignedStays(PathBuf),
    /// This person may not unlock the checklist.
    #[error("only an administrator or someone who signed it can unlock this checklist")]
    UnlockRefused,
    /// The project wants a reason for unlocking.
    #[error("give a reason to unlock this checklist")]
    ReasonRequired,
    /// The project does not let one person both prepare and review.
    #[error("the same person cannot sign off this item as both preparer and reviewer")]
    SamePerson,
    /// The project wants the preparer to sign before the reviewer.
    #[error("the preparer must sign off this item first")]
    PreparerFirst,
    /// A library has no checklists to copy.
    #[error("{0} has no checklists")]
    EmptyLibrary(PathBuf),
    /// The folder is a project, or nothing of Slide's.
    #[error("{0} is not a library")]
    NotLibrary(PathBuf),
    /// The folder with the libraries cannot be read, such as on a drive that is away.
    #[error("the libraries folder {path} cannot be reached: {source}")]
    LibrariesAway {
        /// That folder.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// Nothing in the library changed since its last version.
    #[error("nothing changed since the last version")]
    NothingToPublish,
    /// The password typed is not the one it has.
    #[error("this is not the password")]
    WrongPassword,
    /// Only an administrator of the project may do this.
    #[error("only an administrator can do this")]
    AdminOnly,
    /// A completed step cannot be changed until it is unmarked.
    #[error("this step is complete; unmark it before changing it")]
    StepComplete,
    /// A cell, row or column that somebody else took out of the table meanwhile.
    #[error("this part of the table is not there any more")]
    CellGone,
    /// A table cannot have more rows or columns.
    #[error("the table has no room for more")]
    TableFull,
    /// A table keeps at least one row and one column.
    #[error("a table keeps at least one row and one column")]
    LastOfTable,
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

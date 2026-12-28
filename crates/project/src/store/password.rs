// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The password of a library, asked for before it is edited, and of a project, asked for before
//! author mode. It keeps others from editing by accident or without leave in Slide. Nothing is
//! encrypted: the files can be read and changed with other programs.

use argon2::{Algorithm, Argon2, Params, Version};

use super::{
    Actor, Error, MemberStatus, PROJECT_LOCK, Path, ProjectState, Role, append_history, hex_bytes,
    load_project, load_writable, lock_shared, new_id, require_identity, write_project_state,
};
use crate::Password;

/// More memory than this, in KiB, is not from Slide: a file could ask for all there is.
const MOST_MEMORY: u32 = 256 * 1024;
const MOST_ROUNDS: u32 = 16;

impl Password {
    fn of(text: &str) -> Option<Self> {
        let mut made = Self {
            salt: new_id(),
            hash: String::new(),
            memory: Params::DEFAULT_M_COST,
            rounds: Params::DEFAULT_T_COST,
        };
        made.hash = made.hash_of(text)?;
        Some(made)
    }

    fn hash_of(&self, text: &str) -> Option<String> {
        if self.memory > MOST_MEMORY || self.rounds > MOST_ROUNDS {
            return None;
        }
        let params = Params::new(self.memory, self.rounds, Params::DEFAULT_P_COST, None).ok()?;
        let mut hash = [0_u8; Params::DEFAULT_OUTPUT_LEN];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(text.as_bytes(), self.salt.as_bytes(), &mut hash)
            .ok()?;
        Some(hex_bytes(&hash))
    }

    fn is(&self, text: &str) -> bool {
        self.hash_of(text).is_some_and(|hash| hash == self.hash)
    }
}

/// Checks the password of the library or project at `root` as it is now. `None` without one. Takes
/// a moment, as it should.
///
/// # Errors
///
/// Fails when it is another password, or the project cannot be read.
pub fn check_password(root: &Path, text: &str) -> Result<Option<Password>, Error> {
    let held = load_project(root)?.state.password;
    match held {
        Some(held) if !held.is(text) => Err(Error::WrongPassword),
        held => Ok(held),
    }
}

/// Sets, changes or, with an empty `next`, removes the password.
///
/// # Errors
///
/// Fails when `current` is not the password it has, the person is no administrator of the project,
/// or it cannot be written.
pub fn set_password(
    root: &Path,
    actor: &Actor,
    current: &str,
    next: &str,
) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let refused = || Error::Format {
        path: root.to_path_buf(),
        message: "this password cannot be used".into(),
    };
    // Made before the lock is taken: it takes a moment.
    let checked = check_password(root, current)?;
    let made = if next.is_empty() {
        None
    } else {
        Some(Password::of(next).ok_or_else(refused)?)
    };
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut state = load_writable(root)?.state;
    let admin = state.member(&actor.account).is_some_and(|member| {
        member.role == Role::Admin && member.status == MemberStatus::Approved
    });
    if !admin {
        return Err(Error::AdminOnly);
    }
    if state.password != checked {
        // Somebody else changed it meanwhile.
        return Err(Error::WrongPassword);
    }
    state.password = made;
    write_project_state(root, &state)?;
    let action = if state.password.is_some() {
        ("set_password", "set a password")
    } else {
        ("remove_password", "removed the password")
    };
    append_history(root, actor, action.0, &state.name, action.1)?;
    Ok(state)
}

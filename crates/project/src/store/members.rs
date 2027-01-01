// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The people of a project: what an administrator decides about them, who comes in, as what, and
//! who leaves it, and the name that each of them goes by.

use super::{
    Actor, Error, Member, MemberStatus, PROJECT_LOCK, Path, ProjectState, Role, append_history_now,
    history_entry, late_history, load_history, load_project, lock_shared, project_state_path,
    require_identity, write_told,
};

/// How the history names a role.
pub(super) const fn role_name(role: Role) -> &'static str {
    match role {
        Role::Admin => "Administrator",
        Role::Author => "Author",
        Role::Preparer => "Preparer",
        Role::Reviewer => "Reviewer",
        Role::Viewer => "Viewer",
    }
}

/// The person as the project knows them: under the name and the initials they came in with. What
/// someone has in their settings by now could be anybody's.
pub(super) fn known(state: &ProjectState, actor: &Actor) -> Actor {
    state.member(&actor.account).map_or_else(
        || actor.clone(),
        |member| Actor {
            account: actor.account.clone(),
            name: member.name.clone(),
            initials: member.initials.clone(),
        },
    )
}

/// [`known`] in the project at `root`, or as they are if that cannot be read.
pub(super) fn known_in(root: &Path, actor: &Actor) -> Actor {
    load_project(root).map_or_else(|_| actor.clone(), |project| known(&project.state, actor))
}

pub(super) fn who(member: &Member) -> String {
    format!("{} ({})", member.name, member.initials)
}

/// Gives a member the role, which also lets in who was waiting. `None` takes them out of the
/// project: someone who was waiting is declined. What they did in the project stays, and so do
/// their initials, for nobody else to take. They can ask to join again.
///
/// Administrators can't do this to themselves, so that one always remains.
///
/// # Errors
///
/// Fails when the actor is not an administrator, it is about themselves, the account is not in the
/// project, the project is archived and this is not about someone waiting, or it cannot be written.
pub fn set_member_role(
    root: &Path,
    admin: &Actor,
    account: &str,
    role: Option<Role>,
) -> Result<ProjectState, Error> {
    require_identity(admin)?;
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut state = load_project(root)?.state;
    let me = state.member(&admin.account).ok_or(Error::NotMember)?;
    if me.role != Role::Admin || me.status != MemberStatus::Approved {
        return Err(Error::NotAdmin);
    }
    if admin.account.eq_ignore_ascii_case(account) {
        return Err(Error::OwnRole);
    }
    let is_it = |member: &Member| member.account.eq_ignore_ascii_case(account);
    let at = state.members.iter().position(is_it);
    let at = at.ok_or(Error::NotMember)?;
    let was = state.members[at].clone();
    let waiting = was.status == MemberStatus::Pending;
    if !waiting && state.archived.is_some() {
        return Err(Error::Archived);
    }
    if !waiting && role == Some(was.role) {
        return Ok(state);
    }
    let (action, detail) = if let Some(role) = role {
        state.members[at].role = role;
        state.members[at].status = MemberStatus::Approved;
        let (who, now) = (who(&was), role_name(role));
        if waiting {
            ("approve_member", format!("approved {who} as {now}"))
        } else {
            let before = role_name(was.role);
            let detail = format!("changed the role of {who} from {before} to {now}");
            ("member_role", detail)
        }
    } else {
        state.members.remove(at);
        if waiting {
            ("decline_member", format!("declined {}", who(&was)))
        } else {
            // Those on what they signed keep meaning them.
            let held = &mut state.reserved_initials;
            if !held.iter().any(|one| same_initials(one, &was.initials)) {
                held.push(was.initials.clone());
            }
            ("remove_member", format!("removed {}", who(&was)))
        }
    };
    write_told(root, &project_state_path(root), &state, || {
        append_history_now(root, admin, action, &was.account, &detail)
    })?;
    Ok(state)
}

/// Gives the person the name and the initials of `actor` from now on, whatever their role. What
/// they signed or did before keeps those of then, and nobody else can take the old initials.
///
/// # Errors
///
/// Fails when the name or the initials are empty, the person is not in the project, someone else
/// has or had the initials, the project is archived, or it cannot be written.
pub fn correct_name(root: &Path, actor: &Actor) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let _lock = lock_shared(root, PROJECT_LOCK)?;
    let mut state = load_project(root)?.state;
    let is_me = |member: &Member| member.account.eq_ignore_ascii_case(&actor.account);
    let at = state.members.iter().position(is_me);
    let at = at.ok_or(Error::NotMember)?;
    let was = state.members[at].clone();
    if was.status != MemberStatus::Approved {
        return Err(Error::NotMember);
    }
    if state.archived.is_some() {
        return Err(Error::Archived);
    }
    let (name, initials) = (actor.name.trim(), actor.initials.trim());
    if was.name == name && was.initials == initials {
        return Ok(state);
    }
    if !same_initials(&was.initials, initials) {
        if !may_take_initials(root, &state, actor) {
            return Err(Error::InitialsTaken);
        }
        let held = &mut state.reserved_initials;
        held.retain(|one| !same_initials(one, initials));
        if !held.iter().any(|one| same_initials(one, &was.initials)) {
            held.push(was.initials.clone());
        }
    }
    let member = &mut state.members[at];
    name.clone_into(&mut member.name);
    initials.clone_into(&mut member.initials);
    let detail = format!("changed the name of {} to {}", who(&was), who(member));
    // Made first, so that it is under the name until then.
    let (file, line) = history_entry(root, actor, "member_name", &was.account, &detail);
    write_told(root, &project_state_path(root), &state, || {
        late_history::write(root, &file, &line)
    })?;
    Ok(state)
}

fn same_initials(one: &str, other: &str) -> bool {
    one.trim().eq_ignore_ascii_case(other.trim())
}

/// Whether the person may have their initials: free ones, or their own from before they were
/// removed or took others.
pub(super) fn may_take_initials(root: &Path, state: &ProjectState, actor: &Actor) -> bool {
    if state.initials_free(&actor.initials, Some(&actor.account)) {
        return true;
    }
    let mut bare = state.clone();
    bare.reserved_initials.clear();
    if !bare.initials_free(&actor.initials, Some(&actor.account)) {
        return false;
    }
    let history = load_history(root).unwrap_or_default();
    let is_me = |account: &str| account.eq_ignore_ascii_case(&actor.account);
    history.iter().any(|event| {
        matches!(event.action.as_str(), "remove_member" | "member_name") && is_me(&event.target)
    }) && history
        .iter()
        .any(|event| is_me(&event.account) && same_initials(&event.initials, &actor.initials))
}

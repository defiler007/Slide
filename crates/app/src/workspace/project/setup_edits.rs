// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Saving the settings of a project: only what was changed on the page is written. The rest stays
//! as it is by then, for a colleague may have changed it while the page was open.

use std::path::Path;

use arke_project::{
    Actor, ChecklistRight, Error, NumberStyle, ProjectDetails, ProjectPolicies, Role, SignRole,
    SignRules,
};

/// The roles whose rights can be ticked.
const ROLES: [Role; 3] = [Role::Author, Role::Preparer, Role::Reviewer];

/// The parts of the settings, each as the page began with it and as it is there now.
pub(super) struct SetupEdits {
    pub(super) policies: [ProjectPolicies; 2],
    pub(super) details: Option<[ProjectDetails; 2]>,
    pub(super) rules: Option<[SignRules; 2]>,
    pub(super) numbers: [Option<NumberStyle>; 2],
}

impl SetupEdits {
    /// Whether anything on the page is not as the page began with it.
    pub(super) fn any(&self) -> bool {
        let [was, page] = &self.policies;
        let details = self.details.as_ref();
        let rules = self.rules.as_ref();
        policies(was, page, was) != *was
            || self.numbers[0] != self.numbers[1]
            || details.is_some_and(|[was, page]| was != page)
            || rules.is_some_and(|[was, page]| sign_rules(was, page, was) != *was)
    }

    pub(super) fn save(&self, root: &Path, who: &Actor) -> Result<(), Error> {
        let now = arke_project::load_project(root)?.state;
        let [was, page] = &self.policies;
        let policies = policies(was, page, &now.policies);
        if policies != now.policies || !now.setup_done {
            arke_project::save_setup(root, who, policies)?;
        }
        let [was, page] = self.numbers;
        if was != page && page != now.numbers {
            arke_project::save_numbers(root, who, page)?;
        }
        if let Some([was, page]) = &self.details {
            let details = details(was, page, &now.details);
            if details != now.details {
                arke_project::save_details(root, who, details)?;
            }
        }
        if let Some([was, page]) = &self.rules {
            let rules = sign_rules(was, page, &now.sign_rules);
            if rules != now.sign_rules {
                arke_project::save_sign_rules(root, who, rules)?;
            }
        }
        Ok(())
    }
}

/// Takes over into `$out` the fields that differ between `$was` and `$page`. It names every field,
/// so that a new one cannot be forgotten; those after `except` are left to the caller.
macro_rules! take_changed {
    ($kind:ident { $($field:ident),* } except { $($other:ident),* }, $was:expr, $page:expr, $out:expr) => {
        let $kind { $($field,)* $($other: _,)* } = $page;
        $(if *$field != $was.$field {
            $out.$field.clone_from($field);
        })*
    };
}

fn policies(
    was: &ProjectPolicies,
    page: &ProjectPolicies,
    now: &ProjectPolicies,
) -> ProjectPolicies {
    let mut out = now.clone();
    // The rights to edit go with the checklist rights, tick by tick.
    take_changed!(
        ProjectPolicies {
            same_person_prepare_review,
            sign_off_order_matters,
            warn_after_sign_off,
            unlock_anyone,
            unlock_needs_reason,
            archive_anyone,
            hide_skipped,
            lock_structure,
            structure_admin,
            structure_author,
            structure_preparer,
            structure_reviewer,
            library_author,
            library_preparer,
            library_reviewer
        } except { edit_author, edit_preparer, edit_reviewer, update_roles, checklist_rights },
        was, page, out
    );
    let (old, new) = (was.rights(), page.rights());
    for role in ROLES {
        for right in ChecklistRight::ALL {
            let on = new.ticked(right, role);
            if on != old.ticked(right, role) {
                out.set_right(right, role, on);
            }
        }
        // Without a list of its own, this follows who may add from a library.
        let on = page.may_update(role);
        if page.update_roles != was.update_roles && on != was.may_update(role) {
            out.set_may_update(role, on);
        }
    }
    out
}

fn details(was: &ProjectDetails, page: &ProjectDetails, now: &ProjectDetails) -> ProjectDetails {
    let mut out = now.clone();
    take_changed!(
        ProjectDetails { client, period, address, contacts, purpose } except {},
        was, page, out
    );
    out
}

fn sign_rules(was: &SignRules, page: &SignRules, now: &SignRules) -> SignRules {
    let find = |rules: &SignRules, id: &str| rules.roles.iter().find(|role| role.id == id).cloned();
    let mut roles = Vec::new();
    for held in &now.roles {
        match (find(was, &held.id), find(page, &held.id)) {
            (Some(was), Some(page)) => roles.push(sign_role(&was, &page, held)),
            // Removed on the page.
            (Some(_), None) => {}
            (None, page) => roles.push(page.unwrap_or_else(|| held.clone())),
        }
    }
    for role in &page.roles {
        // New on the page, or changed there while someone else removed it.
        if find(now, &role.id).is_none() && find(was, &role.id).as_ref() != Some(role) {
            roles.push(role.clone());
        }
    }
    SignRules { roles }
}

fn sign_role(was: &SignRole, page: &SignRole, now: &SignRole) -> SignRole {
    let mut out = now.clone();
    take_changed!(SignRole { id, name, color } except { allowed }, was, page, out);
    out.allowed
        .retain(|role| page.allowed.contains(role) || !was.allowed.contains(role));
    for role in &page.allowed {
        if !was.allowed.contains(role) && !out.allowed.contains(role) {
            out.allowed.push(*role);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_left_alone_stays_as_it_is_by_now() {
        let was = ProjectPolicies::default();
        let mut now = was.clone();
        now.set_right(ChecklistRight::Answer, Role::Reviewer, false);
        now.set_may_update(Role::Preparer, true);
        now.unlock_anyone = !was.unlock_anyone;
        assert_eq!(policies(&was, &was, &now), now);
        let mut page = was.clone();
        page.set_right(ChecklistRight::Complete, Role::Preparer, false);
        page.set_may_update(Role::Author, false);
        page.unlock_needs_reason = true;
        let mut both = now.clone();
        both.set_right(ChecklistRight::Complete, Role::Preparer, false);
        both.set_may_update(Role::Author, false);
        both.unlock_needs_reason = true;
        assert_eq!(policies(&was, &page, &now), both);
    }

    #[test]
    fn sign_off_roles_of_both_are_kept() {
        let role = |id: &str| SignRole {
            id: id.into(),
            name: id.into(),
            color: 1,
            allowed: vec![Role::Admin],
        };
        let rules = |ids: &[&str]| SignRules {
            roles: ids.iter().map(|id| role(id)).collect(),
        };
        let was = rules(&["a", "b", "c"]);
        let mut now = rules(&["a", "b", "theirs"]);
        now.roles[0].name = "Theirs".into();
        now.roles[0].allowed.push(Role::Author);
        let mut page = rules(&["a", "c", "mine"]);
        page.roles[0].color = 2;
        page.roles[0].allowed.push(Role::Reviewer);
        let mut both = rules(&["a", "theirs", "mine"]);
        both.roles[0] = SignRole {
            id: "a".into(),
            name: "Theirs".into(),
            color: 2,
            allowed: vec![Role::Admin, Role::Author, Role::Reviewer],
        };
        assert_eq!(sign_rules(&was, &page, &now), both);
        assert_eq!(sign_rules(&was, &was, &now), now);
    }
}

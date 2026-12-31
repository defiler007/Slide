// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Who comes into a project, as what, and who leaves it.

#![expect(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::path::PathBuf;

use arke_project::{
    Actor, Error, HistoryEvent, MemberStatus, Role, approve_member, archive_project,
    create_project, load_history, load_project, request_role, set_member_role,
};

fn actor(account: &str, initials: &str) -> Actor {
    Actor {
        account: format!("OFFICE\\{account}"),
        name: account.into(),
        initials: initials.into(),
    }
}

struct Office {
    _dir: tempfile::TempDir,
    root: PathBuf,
    maria: Actor,
    eleni: Actor,
}

impl Office {
    /// Maria's project, which Eleni asked to join as a reviewer.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let maria = actor("maria", "MA");
        let root = create_project(dir.path(), "Members", &maria).unwrap().root;
        let eleni = actor("eleni", "EL");
        request_role(&root, &eleni, Role::Reviewer).unwrap();
        Self {
            _dir: dir,
            root,
            maria,
            eleni,
        }
    }

    fn role(&self, who: &Actor) -> Option<(Role, MemberStatus)> {
        let state = load_project(&self.root).unwrap().state;
        let member = state.member(&who.account)?;
        Some((member.role, member.status))
    }

    fn set(&self, by: &Actor, who: &Actor, role: Option<Role>) -> Result<(), Error> {
        set_member_role(&self.root, by, &who.account, role).map(drop)
    }

    /// The last thing in the history about Eleni, or by her.
    fn last(&self, action: &str) -> HistoryEvent {
        let events = load_history(&self.root).unwrap();
        let mut events = events.into_iter().rev();
        events.find(|event| event.action == action).unwrap()
    }
}

#[test]
fn the_history_says_which_role_was_asked_for_and_given() {
    let office = Office::new();
    assert_eq!(
        office.last("request_role").detail,
        "asked to join as Reviewer"
    );
    office
        .set(&office.maria, &office.eleni, Some(Role::Viewer))
        .unwrap();
    assert_eq!(
        office.role(&office.eleni),
        Some((Role::Viewer, MemberStatus::Approved))
    );
    let given = office.last("approve_member");
    assert_eq!(given.detail, "approved eleni (EL) as Viewer");
    assert_eq!(given.target, office.eleni.account);
}

#[test]
fn a_role_that_was_given_can_be_another_later() {
    let office = Office::new();
    approve_member(&office.root, &office.maria, &office.eleni.account).unwrap();
    office
        .set(&office.maria, &office.eleni, Some(Role::Author))
        .unwrap();
    assert_eq!(
        office.role(&office.eleni),
        Some((Role::Author, MemberStatus::Approved))
    );
    assert_eq!(
        office.last("member_role").detail,
        "changed the role of eleni (EL) from Reviewer to Author"
    );
}

#[test]
fn who_is_declined_can_ask_again_with_the_same_initials() {
    let office = Office::new();
    office.set(&office.maria, &office.eleni, None).unwrap();
    assert_eq!(office.role(&office.eleni), None);
    assert_eq!(office.last("decline_member").detail, "declined eleni (EL)");
    // Nothing was done under them, so anyone may have them.
    request_role(&office.root, &actor("elias", "EL"), Role::Preparer).unwrap();
    let refused = request_role(&office.root, &office.eleni, Role::Preparer);
    assert!(matches!(refused, Err(Error::InitialsTaken)));
}

#[test]
fn the_initials_of_a_removed_member_stay_theirs() {
    let office = Office::new();
    approve_member(&office.root, &office.maria, &office.eleni.account).unwrap();
    office.set(&office.maria, &office.eleni, None).unwrap();
    assert_eq!(office.role(&office.eleni), None);
    assert_eq!(office.last("remove_member").detail, "removed eleni (EL)");
    let refused = request_role(&office.root, &actor("elias", "el"), Role::Preparer);
    assert!(matches!(refused, Err(Error::InitialsTaken)));
    // She may come back, and is then waiting like anyone else.
    request_role(&office.root, &office.eleni, Role::Preparer).unwrap();
    assert_eq!(
        office.role(&office.eleni),
        Some((Role::Preparer, MemberStatus::Pending))
    );
}

#[test]
fn an_administrator_always_remains() {
    let office = Office::new();
    let (maria, eleni) = (&office.maria, &office.eleni);
    for role in [Some(Role::Viewer), None] {
        let refused = office.set(maria, maria, role);
        assert!(matches!(refused, Err(Error::OwnRole)), "{role:?}");
    }
    let refused = office.set(eleni, maria, None);
    assert!(matches!(refused, Err(Error::NotAdmin)), "still waiting");
    office.set(maria, eleni, Some(Role::Admin)).unwrap();
    office.set(eleni, maria, Some(Role::Preparer)).unwrap();
    let refused = office.set(maria, eleni, None);
    assert!(matches!(refused, Err(Error::NotAdmin)));
    assert!(matches!(
        office.set(eleni, eleni, None),
        Err(Error::OwnRole)
    ));
    let gone = actor("nikos", "NI");
    let refused = office.set(eleni, &gone, Some(Role::Author));
    assert!(matches!(refused, Err(Error::NotMember)));
}

#[test]
fn an_archived_project_only_takes_in_who_is_waiting() {
    let office = Office::new();
    let (maria, eleni) = (&office.maria, &office.eleni);
    archive_project(&office.root, maria).unwrap();
    office.set(maria, eleni, Some(Role::Viewer)).unwrap();
    for role in [Some(Role::Author), None] {
        let refused = office.set(maria, eleni, role);
        assert!(matches!(refused, Err(Error::Archived)), "{role:?}");
    }
}

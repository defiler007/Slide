// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Who comes into a project, as what, and who leaves it.

#![expect(clippy::unwrap_used, reason = "a failing test should stop right there")]

use std::path::PathBuf;

use arke_project::{
    Actor, Error, HistoryEvent, MemberStatus, Role, approve_member, archive_project, correct_name,
    create_project, docs_dir, load_history, load_project, load_signoffs, request_role,
    set_member_role, set_sign_mark,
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

fn renamed(who: &Actor, name: &str, initials: &str) -> Actor {
    Actor {
        name: name.into(),
        initials: initials.into(),
        ..who.clone()
    }
}

#[test]
fn a_member_corrects_their_own_name() {
    let office = Office::new();
    let (root, eleni) = (&office.root, &office.eleni);
    let right = renamed(eleni, " Eleni P. ", "EP");
    let refused = correct_name(root, &right);
    assert!(matches!(refused, Err(Error::NotMember)), "still waiting");
    office
        .set(&office.maria, eleni, Some(Role::Reviewer))
        .unwrap();
    let file = docs_dir(root).join("memo.txt");
    std::fs::write(&file, "text").unwrap();
    set_sign_mark(root, &file, eleni, "reviewer", true).unwrap();

    let state = correct_name(root, &right).unwrap();
    let member = state.member(&eleni.account).unwrap();
    assert_eq!(
        (member.name.as_str(), member.initials.as_str(), member.role),
        ("Eleni P.", "EP", Role::Reviewer)
    );
    assert_eq!(load_project(root).unwrap().state, state);
    let told = office.last("member_name");
    assert_eq!(
        told.detail,
        "changed the name of eleni (EL) to Eleni P. (EP)"
    );
    assert_eq!(told.initials, "EL", "under the name until then");
    // What was signed stays as it was signed, and is still hers to take back.
    let signed = |initials: &str| {
        let signs = load_signoffs(root);
        serde_json::to_string(&signs).unwrap().contains(initials)
    };
    assert!(signed("\"EL\"") && !signed("\"EP\""));
    set_sign_mark(root, &file, &right, "reviewer", false).unwrap();
    set_sign_mark(root, &file, &right, "reviewer", true).unwrap();
    assert!(signed("\"EP\"") && !signed("\"EL\""));

    // Nobody else becomes what she was, but she may be it again.
    let other = request_role(root, &actor("elias", "el"), Role::Preparer);
    assert!(matches!(other, Err(Error::InitialsTaken)));
    correct_name(root, eleni).unwrap();
    let other = request_role(root, &actor("epp", "EP"), Role::Preparer);
    assert!(matches!(other, Err(Error::InitialsTaken)));
}

#[test]
fn nobody_takes_the_initials_of_another_or_changes_an_archive() {
    let office = Office::new();
    let (root, maria, eleni) = (&office.root, &office.maria, &office.eleni);
    office.set(maria, eleni, Some(Role::Viewer)).unwrap();
    let before = load_project(root).unwrap().state;
    let taken = correct_name(root, &renamed(eleni, "Eleni", "ma"));
    assert!(matches!(taken, Err(Error::InitialsTaken)));
    for (name, initials) in [("", "EL"), ("Eleni", " ")] {
        assert!(correct_name(root, &renamed(eleni, name, initials)).is_err());
    }
    let stranger = correct_name(root, &actor("nikos", "NI"));
    assert!(matches!(stranger, Err(Error::NotMember)));
    assert_eq!(load_project(root).unwrap().state, before);
    archive_project(root, maria).unwrap();
    let closed = correct_name(root, &renamed(eleni, "Eleni P.", "EL"));
    assert!(matches!(closed, Err(Error::Archived)));
}

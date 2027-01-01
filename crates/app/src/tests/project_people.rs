// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The people of a project: who asks to join and as what, the roles its administrator gives, and
//! the roles to sign as.

use arke_core::fs::RealFs;
use arke_project::{Actor, MemberStatus, Role};

use super::projects::{
    colleague, drawn, let_refresh, open_parent, open_ready_project, open_sign_menu, planning_list,
    press_drawn, project_actor, ready_project, wait_for, wait_for_row, wheel,
};
use super::*;

fn person(name: &str, initials: &str) -> Actor {
    Actor {
        account: format!("OFFICE\\{}", name.to_lowercase()),
        name: name.into(),
        initials: initials.into(),
    }
}

/// The role someone has in the project, once they were let in.
fn role_of(project: &arke_project::OpenProject, who: &Actor) -> Option<Role> {
    let state = arke_project::load_project(&project.root).unwrap().state;
    let member = state.member(&who.account)?;
    (member.status == MemberStatus::Approved).then_some(member.role)
}

#[gpui::test]
fn someone_is_let_in_as_what_the_administrator_picks_or_declined(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Joining");
    let [eleni, petros, anna] =
        [("Eleni", "EL"), ("Petros", "PE"), ("Anna", "AN")].map(|(name, id)| person(name, id));
    for (who, role) in [
        (&eleni, Role::Author),
        (&petros, Role::Admin),
        (&anna, Role::Reviewer),
    ] {
        arke_project::request_role(&project.root, who, role).unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let button = |id: &str, who: &Actor| format!("{id}-{}", who.account);
    wait_for_row(cx, drawn(button("approve", &eleni)));
    press_drawn(cx, button("role-of", &eleni));
    press_drawn(cx, "role-menu-Viewer".into());
    assert!(cx.debug_bounds("role-menu-Viewer").is_none(), "it closed");
    assert_eq!(role_of(&project, &eleni), None, "not let in yet");
    press_drawn(cx, button("approve", &eleni));
    wait_for(cx, "Eleni is let in", || {
        role_of(&project, &eleni) == Some(Role::Viewer)
    });
    press_drawn(cx, button("decline", &petros));
    wait_for(cx, "Petros is declined", || {
        let state = arke_project::load_project(&project.root).unwrap().state;
        state.member(&petros.account).is_none()
    });
    press_drawn(cx, button("approve", &anna));
    wait_for(cx, "Anna gets what she asked for", || {
        role_of(&project, &anna) == Some(Role::Reviewer)
    });
}

#[gpui::test]
fn an_administrator_changes_the_role_of_a_member_and_removes_them(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Members");
    let eleni = colleague(&project);
    let me = project_actor();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "bar-setup".into());
    assert!(cx.debug_bounds("setup-welcome").is_none());
    press_drawn(cx, "setup-tab-sign".into());
    for who in [&eleni, &me] {
        let row = drawn(format!("member-{}", who.account));
        assert!(cx.debug_bounds(row).is_some(), "{row}");
    }
    let mine = drawn(format!("role-of-{}", me.account));
    assert!(cx.debug_bounds(mine).is_none(), "one administrator stays");
    let hers = drawn(format!("role-of-{}", eleni.account));
    press_drawn(cx, hers.into());
    press_drawn(cx, "role-menu-Reviewer".into());
    wait_for(cx, "she is a reviewer", || {
        role_of(&project, &eleni) == Some(Role::Reviewer)
    });
    let_refresh(cx);
    press_drawn(cx, hers.into());
    press_drawn(cx, "role-menu-remove".into());
    wait_for(cx, "she is removed", || role_of(&project, &eleni).is_none());
    let_refresh(cx);
    assert!(cx.debug_bounds(hers).is_none());
}

#[gpui::test]
fn a_viewer_sees_the_members_but_changes_none(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Looking");
    let eleni = colleague(&project);
    let petros = person("Petros", "PE");
    arke_project::request_role(&project.root, &petros, Role::Author).unwrap();
    super::projects::become_role(&project, Role::Viewer);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let approve = drawn(format!("approve-{}", petros.account));
    assert!(cx.debug_bounds(approve).is_none());
    if cx.debug_bounds("bar-setup").is_some() {
        press_drawn(cx, "bar-setup".into());
        press_drawn(cx, "setup-tab-sign".into());
        let hers = drawn(format!("role-of-{}", eleni.account));
        assert!(cx.debug_bounds(hers).is_none());
        assert!(cx.debug_bounds(approve).is_none());
    }
}

/// Someone else in the project has the same initials: the page says so and leads to where they
/// are changed.
#[gpui::test]
fn taken_initials_can_be_changed_before_asking_for_a_role(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mina = person("Mina", "MA");
    let project = arke_project::create_project(dir.path(), "Theirs", &mina).unwrap();
    let (ws, _view, _shell, cx) = open_parent(cx, dir.path(), Arc::new(RealFs));
    let slide = project.root.join("Theirs.slide");
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, slide, window, cx);
    });
    wait_for_row(cx, "role-author");
    press_drawn(cx, "role-author".into());
    wait_for_row(cx, "project-error");
    assert_eq!(role_of(&project, &project_actor()), None);
    press_drawn(cx, "role-settings".into());
    wait_for_row(cx, "settings-nav");
}

#[gpui::test]
fn a_role_added_in_the_settings_can_be_signed_as(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "New Role");
    let list = planning_list(&project);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-sign".into());
    let page = cx.debug_bounds("project-page").unwrap();
    for _ in 0..40 {
        let button = cx.debug_bounds("role-add");
        if button.is_some_and(|button| button.bottom() < page.bottom()) {
            break;
        }
        wheel(cx, page.center(), -200.);
    }
    press_drawn(cx, "role-add".into());
    press_drawn(cx, "project-setup-save".into());
    let roles = || {
        let state = arke_project::load_project(&project.root).unwrap().state;
        state.sign_rules.roles
    };
    wait_for(cx, "the role is saved", || roles().len() == 4);
    let_refresh(cx);
    if cx.debug_bounds("project-setup-close").is_some() {
        press_drawn(cx, "project-setup-close".into());
    }
    wait_for_row(cx, "project-row-Planning");
    if cx.debug_bounds("project-row-Planning.list").is_none() {
        press_drawn(cx, "project-row-Planning".into());
    }
    open_sign_menu(cx, "project-row-Planning.list");
    let ids: Vec<String> = roles().into_iter().map(|role| role.id).collect();
    let row = |id: &String| drawn(format!("project-menu-sign-{id}"));
    let tops: Vec<_> = ids
        .iter()
        .map(|id| {
            cx.debug_bounds(row(id))
                .unwrap_or_else(|| panic!("{id}"))
                .top()
        })
        .collect();
    assert!(tops.is_sorted(), "in the order of the settings: {tops:?}");
    press_drawn(cx, row(&ids[3]).into());
    wait_for(cx, "it is signed", || {
        arke_project::list_is_locked(&project.root, &list)
    });
    let signed = arke_project::load_signoffs(&project.root);
    assert_eq!(signed.len(), 1);
}

/// Who came in under a wrong name goes by the one in their settings once they say so.
#[gpui::test]
fn a_member_takes_the_name_of_their_settings(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Named");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-sign".into());
    assert!(cx.debug_bounds("member-name-settings").is_some());
    assert!(
        cx.debug_bounds("member-name-take").is_none(),
        "they are the same"
    );
    super::kit::change(cx, |settings| {
        settings.project_user_name = "Tess User".into();
        settings.project_initials = "TE".into();
    });
    wait_for_row(cx, "member-name-take");
    press_drawn(cx, "member-name-take".into());
    let account = project_actor().account;
    wait_for(cx, "the project has the new name", || {
        let state = arke_project::load_project(&project.root).unwrap().state;
        let me = state.member(&account).unwrap();
        me.name == "Tess User" && me.initials == "TE"
    });
    let_refresh(cx);
    assert!(cx.debug_bounds("member-name-take").is_none());
}

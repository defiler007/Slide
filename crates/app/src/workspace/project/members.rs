// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The people of a project, for its administrator: who asks to join and as what, and the list of
//! the members in the settings, where each one's role can be changed.

use std::collections::HashMap;

use arke_project::{Member, MemberStatus, Role};
use gpui::{
    AnyElement, App, ClickEvent, Context, Pixels, Point, SharedString, Window, anchored, div,
    prelude::*, px,
};

use super::library::muted;
use super::{ProjectPane, actor, error_text, menu_split, project_menu, role_label, spoken};
use crate::a11y::readable;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, MenuRow};
use crate::theme;

/// The roles that a member can have, in the order they are offered in.
pub(super) const ROLES: [Role; 5] = [
    Role::Admin,
    Role::Author,
    Role::Preparer,
    Role::Reviewer,
    Role::Viewer,
];

/// What the administrator is doing about the people of the project.
#[derive(Default)]
pub(super) struct People {
    /// The open list of roles: where, and the account it is for.
    menu: Option<(Point<Pixels>, String)>,
    /// The role picked for someone who is waiting, by their account. Without one they get the role
    /// they asked for.
    picks: HashMap<String, Role>,
}

impl People {
    pub(super) const fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub(super) fn close_menu(&mut self) {
        self.menu = None;
    }

    fn role_for(&self, member: &Member) -> Role {
        let pick = self.picks.get(&member.account);
        pick.copied().unwrap_or(member.role)
    }
}

impl ProjectPane {
    fn members(&self, status: MemberStatus) -> Vec<&Member> {
        let members = self.project.iter().flat_map(|held| &held.state.members);
        members.filter(|member| member.status == status).collect()
    }

    /// Gives a member this role, which also lets in who is waiting. `None` takes them out.
    fn set_member(
        &mut self,
        account: String,
        role: Option<Role>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (done, account) = cx
                .background_spawn(async move {
                    let done = arke_project::set_member_role(&root, &who, &account, role);
                    (done, account)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                match done {
                    Ok(_) => {
                        pane.people.picks.remove(&account);
                    }
                    Err(error) => pane.error = Some(error_text(&error)),
                }
                pane.reload(window, cx);
            });
        })
        .detach();
    }

    /// Has the project know this person by the name and initials that the settings have now.
    fn correct_name(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let done = cx
                .background_spawn(async move { arke_project::correct_name(&root, &who) })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                if let Err(error) = done {
                    pane.error = Some(error_text(&error));
                }
                pane.reload(window, cx);
            });
        })
        .detach();
    }

    /// Opens the settings where this person's name and initials are.
    fn name_settings(&self, id: &'static str) -> Button {
        let settings = self.workspace.clone();
        Button::new(id, t!("project.ask_change").to_string())
            .key_stop()
            .size(ButtonSize::Small)
            .on_click(move |_, window: &mut Window, cx: &mut App| {
                let _ = settings.update(cx, |workspace, cx| {
                    workspace.open_settings_page_projects(window, cx);
                });
            })
    }

    /// Below this person among the members: how to go by another name here. Each project keeps the
    /// one they came in with until they say so, as others know them by it.
    fn own_name(&self, member: &Member, cx: &Context<Self>) -> AnyElement {
        let me = actor(cx);
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s_8())
            .px(theme::s_12())
            .pb(theme::s_8());
        let (name, initials) = (me.name.trim(), me.initials.trim());
        let is_same = member.name == name && member.initials == initials;
        if is_same || name.is_empty() || initials.is_empty() {
            return row
                .child(self.name_settings("member-name-settings"))
                .into_any_element();
        }
        let says = t!("project.name_differs", name = name, initials = initials);
        let says = says.into_owned();
        row.child(spoken::text_line(
            "member-name-differs",
            div().min_w_0().child(says.clone()),
            says,
        ))
        .child(
            Button::new("member-name-take", t!("project.name_take").into_owned())
                .key_stop()
                .variant(ButtonVariant::Primary)
                .size(ButtonSize::Small)
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.correct_name(window, cx);
                })),
        )
        .child(self.name_settings("member-name-settings"))
        .into_any_element()
    }

    /// The button that shows a role and opens the list of them.
    fn role_button(member: &Member, role: Role, cx: &Context<Self>) -> Button {
        let account = member.account.clone();
        let id = SharedString::from(format!("role-of-{account}"));
        Button::new(id, format!("{} \u{25be}", role_label(role)))
            .read_as(|| format!("{}: {}", role_label(role), member.name))
            .key_stop()
            .size(ButtonSize::Small)
            .on_click(cx.listener(move |pane, event: &ClickEvent, _, cx| {
                pane.people.menu = Some((event.position(), account.clone()));
                if matches!(event, ClickEvent::Keyboard(_)) {
                    pane.menu_keys.rows.open();
                }
                cx.notify();
            }))
    }

    /// Those who asked for a role, to be let in or declined.
    pub(super) fn pending_block(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let waiting = self.members(MemberStatus::Pending);
        if waiting.is_empty() || !self.is_admin(cx) {
            return None;
        }
        let mut col = div().flex().flex_col().gap(theme::s_8()).child(
            div()
                .text_color(theme::text_muted())
                .child(readable(
                    "words-pending-members",
                    t!("project.pending_members").to_string(),
                ))
                .child(
                    div()
                        .text_color(theme::text_subtle())
                        .text_size(theme::fs_12())
                        .child(readable(
                            "words-pending-members-desc",
                            t!("project.pending_members_desc").to_string(),
                        )),
                ),
        );
        for member in waiting {
            let account = member.account.clone();
            let role = self.people.role_for(member);
            let answer = |id: &str, label: String, role: Option<Role>| {
                let id = SharedString::from(format!("{id}-{account}"));
                let account = account.clone();
                Button::new(id, label.clone())
                    .read_as(|| format!("{label}: {}", member.name))
                    .key_stop()
                    .size(ButtonSize::Small)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                        pane.set_member(account.clone(), role, window, cx);
                    }))
            };
            let asks = t!(
                "project.asks_for",
                name = member.name,
                account = member.account,
                role = role_label(member.role)
            );
            let approve = answer("approve", t!("project.approve").into_owned(), Some(role));
            col = col.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme::s_8())
                    .child(div().min_w_0().child(asks.into_owned()))
                    .child(Self::role_button(member, role, cx))
                    .child(approve.variant(ButtonVariant::Primary))
                    .child(answer("decline", t!("project.decline").into_owned(), None)),
            );
        }
        Some(col.into_any_element())
    }

    /// The members with their roles, for the settings. An administrator can change those of the
    /// others.
    pub(super) fn member_rows(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let project = self.project.as_ref()?;
        if project.state.library.is_some() {
            return None;
        }
        let me = actor(cx).account;
        let changes = self.is_admin(cx) && project.state.archived.is_none();
        let mut table = div()
            .flex()
            .flex_col()
            .py(theme::s_4())
            .rounded(theme::r_8())
            .bg(theme::card());
        for (ix, member) in self.members(MemberStatus::Approved).into_iter().enumerate() {
            let is_me = member.account.eq_ignore_ascii_case(&me);
            let role = if changes && !is_me {
                Self::role_button(member, member.role, cx).into_any_element()
            } else {
                muted(role_label(member.role))
            };
            let who = format!("{} ({})", member.name, member.initials);
            let said = format!("{who}, {}, {}", member.account, role_label(member.role));
            let who = div().flex_1().min_w_0().child(who).child(
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_subtle())
                    .child(member.account.clone()),
            );
            let who = spoken::text_line(format!("member-who-{}", member.account), who, said);
            let account = member.account.clone();
            table = table.child(
                div()
                    .debug_selector(move || format!("member-{account}"))
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .min_h(theme::h_row())
                    .px(theme::s_12())
                    .when(ix > 0, |row| row.border_t_1().border_color(theme::line()))
                    .child(who)
                    .child(role),
            );
            if is_me && project.state.archived.is_none() {
                table = table.child(self.own_name(member, cx));
            }
        }
        let about = t!("project.members_desc").into_owned();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .pt(theme::s_8())
                .children(self.pending_block(cx))
                .child(readable(
                    "words-members-title",
                    t!("project.members_title").to_string(),
                ))
                .child(spoken::text_line(
                    "members-about",
                    div().child(muted(about.clone())),
                    about,
                ))
                .child(table)
                .into_any_element(),
        )
    }

    /// The list of roles for one person, and for a member also the way out of the project.
    pub(super) fn render_role_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (at, account) = self.people.menu.clone()?;
        let member = self.project.as_ref()?.state.member(&account)?;
        let waiting = member.status == MemberStatus::Pending;
        let now = self.people.role_for(member);
        let mut menu = project_menu("project-role-menu");
        for role in ROLES {
            let account = account.clone();
            menu = menu.child(
                MenuRow::new(
                    SharedString::from(format!("role-menu-{role:?}")),
                    role_label(role),
                )
                .marks(true)
                .checked(role == now)
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.close_menus(cx);
                    if waiting {
                        pane.people.picks.insert(account.clone(), role);
                    } else if role != now {
                        pane.set_member(account.clone(), Some(role), window, cx);
                    }
                })),
            );
        }
        if !waiting {
            let label = t!("project.member_remove").to_string();
            let remove = MenuRow::new("role-menu-remove", label).icon(Icon::Trash);
            menu = menu.child(menu_split()).child(remove.on_click(cx.listener(
                move |pane, _: &ClickEvent, window, cx| {
                    pane.close_menus(cx);
                    pane.set_member(account.clone(), None, window, cx);
                },
            )));
        }
        Some(self.menu_panel(anchored().position(at), super::spoken::menu(menu), 0))
    }

    /// Asks for a role in a project this person is not in yet, under the name and initials that the
    /// settings have: others may use the same initials already.
    pub(super) fn role_form(&self, cx: &Context<Self>) -> AnyElement {
        let role_button = |id: &'static str, role: Role| {
            Button::new(id, role_label(role))
                .key_stop()
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.request_role(role, window, cx);
                }))
        };
        let me = actor(cx);
        let asks = t!("project.ask_as", name = me.name, initials = me.initials);
        let settings = self.name_settings("role-settings");
        div()
            .p(theme::s_16())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(readable(
                "words-pick-role",
                t!("project.pick_role").to_string(),
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme::s_8())
                    .pb(px(4.))
                    .child(muted(asks.into_owned()))
                    .child(settings),
            )
            .child(role_button("role-preparer", Role::Preparer))
            .child(role_button("role-reviewer", Role::Reviewer))
            .child(role_button("role-author", Role::Author))
            .child(role_button("role-viewer", Role::Viewer))
            .into_any_element()
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The password of a library, asked for before its page is shown, and of a project, asked for each
//! time it goes to author mode.

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, Focusable as _, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::library::{LibraryBox, OpenBox, muted, row_of};
use super::{ProjectPane, actor, project_field};
use crate::components::Button;
use crate::text_input::TextInput;

/// A field that shows dots.
pub(super) fn password_field(label: String, cx: &mut App) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut input = TextInput::new(label, cx).key_stop();
        input.set_masked(true, cx);
        input
    })
}

/// A password field as it is drawn, under its name.
pub(super) fn password_row(
    id: &'static str,
    label: String,
    input: &Entity<TextInput>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = input.focus_handle(cx).is_focused(window);
    div()
        .flex()
        .flex_col()
        .child(muted(label))
        .child(
            project_field(focused)
                .debug_selector(move || id.to_owned())
                .w(crate::theme::scaled_px(280.))
                .child(input.clone()),
        )
        .into_any_element()
}

/// The fields that set, change or remove a password.
pub(super) struct PasswordFields {
    /// Without a password yet there is none to type.
    current: Option<Entity<TextInput>>,
    next: Entity<TextInput>,
    again: Entity<TextInput>,
}

impl PasswordFields {
    pub(super) fn inputs(&self) -> Vec<Entity<TextInput>> {
        let current = self.current.iter();
        current.chain([&self.next, &self.again]).cloned().collect()
    }
}

impl ProjectPane {
    fn has_password(&self) -> bool {
        self.project
            .as_ref()
            .is_some_and(|project| project.state.password.is_some())
    }

    /// Whether the page shows a library whose password was not typed yet.
    pub(super) fn password_wanted(&self) -> bool {
        let held = self.project.as_ref().map(|project| &project.state);
        held.is_some_and(|state| {
            state.library.is_some() && state.password.is_some() && state.password != self.unlocked
        })
    }

    /// Asks for the password if the library that was just read has one that was not typed here.
    pub(super) fn guard_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asking = matches!(&self.library_box, Some(open) if open.asks());
        let wanted = self.password_wanted();
        if wanted && !asking && !self.box_busy() {
            self.ask_password(window, cx);
        } else if asking && !wanted && self.is_library() {
            self.library_box = None;
        }
    }

    /// Turns author mode on, once the password was typed where the project has one.
    pub(super) fn enter_author_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_library() {
            self.turn_author_mode(true, window, cx);
            return;
        }
        if self.box_busy() {
            return;
        }
        if self.has_password() {
            self.ask_password(window, cx);
            return;
        }
        let Some(root) = self.project_folder() else {
            return;
        };
        let list = self.checklist_path.clone();
        // It may have got one since the page was read.
        cx.spawn_in(window, async move |this, cx| {
            let held = cx
                .background_spawn(async move { arke_project::check_password(&root, "") })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                if pane.checklist_path != list || pane.box_busy() {
                    return;
                }
                match held {
                    Ok(_) => pane.turn_author_mode(true, window, cx),
                    Err(arke_project::Error::WrongPassword) => pane.ask_password(window, cx),
                    Err(error) => {
                        pane.error = Some(super::error_text(&error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn ask_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = password_field(t!("library.password").into_owned(), cx);
        // A tab opened behind another one leaves the keyboard where it is.
        if self.focus.contains_focused(window, cx) {
            window.focus(&input.focus_handle(cx), cx);
        }
        self.library_box = Some(OpenBox::new(LibraryBox::Ask(input), window, cx));
        cx.notify();
    }

    /// Goes on with what the password was asked for, if it is the right one.
    pub(super) fn try_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let Some(open) = self.library_box.as_mut().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Ask(input) = &open.shows else {
            return;
        };
        let input = input.clone();
        let text = input.read(cx).text().to_owned();
        window.focus(&input.focus_handle(cx), cx);
        if text.is_empty() {
            return;
        }
        open.busy = true;
        open.error = None;
        cx.spawn_in(window, async move |this, cx| {
            let held = cx
                .background_spawn(async move { arke_project::check_password(&root, &text) })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                match held {
                    Ok(held) => {
                        // It may have been changed since the page was read.
                        if let Some(project) = pane.project.as_mut() {
                            project.state.password.clone_from(&held);
                        }
                        pane.library_box = None;
                        window.focus(&pane.focus, cx);
                        if pane.is_library() {
                            pane.unlocked = held;
                        } else {
                            pane.turn_author_mode(true, window, cx);
                        }
                    }
                    Err(error) => {
                        input.update(cx, |input, cx| input.set_text("", cx));
                        pane.box_failed(&error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens the fields that set, change or remove the password.
    pub(super) fn open_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.box_busy() || self.password_wanted() {
            return;
        }
        let fields = PasswordFields {
            current: self
                .has_password()
                .then(|| password_field(t!("library.password_current").into_owned(), cx)),
            next: password_field(t!("library.password_new").into_owned(), cx),
            again: password_field(t!("library.password_again").into_owned(), cx),
        };
        if let Some(first) = fields.inputs().first() {
            window.focus(&first.focus_handle(cx), cx);
        }
        self.library_box = Some(OpenBox::new(LibraryBox::Password(fields), window, cx));
        cx.notify();
    }

    pub(super) fn save_password(
        &mut self,
        remove: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let Some(open) = self.library_box.as_mut().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Password(fields) = &open.shows else {
            return;
        };
        let text = |input: &Entity<TextInput>| input.read(cx).text().to_owned();
        let current = fields.current.as_ref().map_or_default(text);
        let (next, again) = (text(&fields.next), text(&fields.again));
        let wrong = if remove {
            None
        } else if next.is_empty() {
            Some(t!("library.password_empty"))
        } else if next != again {
            Some(t!("library.password_differ"))
        } else {
            None
        };
        if let Some(wrong) = wrong {
            open.error = Some(wrong.into_owned());
            cx.notify();
            return;
        }
        let next = if remove { String::new() } else { next };
        open.busy = true;
        open.error = None;
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx
                .background_spawn(async move {
                    arke_project::set_password(&root, &who, &current, &next)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                let saved = saved.map(|state| {
                    pane.unlocked.clone_from(&state.password);
                    if let Some(project) = pane.project.as_mut() {
                        project.state.password = state.password;
                    }
                });
                pane.box_done(saved, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn ask_rows(
        &self,
        input: &Entity<TextInput>,
        window: &Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let why = if self.is_library() {
            t!("library.password_ask_library")
        } else {
            t!("library.password_ask_author")
        };
        let label = t!("library.password").into_owned();
        vec![
            muted(why.into_owned()),
            password_row("password-ask", label, input, window, cx),
        ]
    }

    pub(super) fn password_rows(
        &self,
        fields: &PasswordFields,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = vec![
            muted(self.password_does()),
            muted(t!("library.password_note").into_owned()),
        ];
        if let Some(current) = &fields.current {
            let label = t!("library.password_current").into_owned();
            rows.push(password_row("password-current", label, current, window, cx));
        }
        let label = t!("library.password_new").into_owned();
        rows.push(password_row(
            "password-new",
            label,
            &fields.next,
            window,
            cx,
        ));
        let label = t!("library.password_again").into_owned();
        rows.push(password_row(
            "password-again",
            label,
            &fields.again,
            window,
            cx,
        ));
        if fields.current.is_some() {
            let busy = self.box_busy();
            rows.push(row_of(vec![
                Button::new("password-remove", t!("library.password_remove").to_string())
                    .key_stop()
                    .disabled(busy)
                    .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                        pane.save_password(true, window, cx);
                    })),
            ]));
        }
        rows
    }

    fn password_does(&self) -> String {
        if self.is_library() {
            t!("library.password_library").into_owned()
        } else {
            t!("library.password_author").into_owned()
        }
    }

    /// The password in the settings of a project.
    pub(super) fn password_setting(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = if self.has_password() {
            t!("library.password_change")
        } else {
            t!("library.password_set")
        };
        let refused = !self.is_admin(cx) || self.archived().is_some();
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(crate::theme::s_4())
            .child(
                Button::new("setup-password", label.into_owned())
                    .key_stop()
                    .disabled(refused)
                    .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                        pane.open_password(window, cx);
                    })),
            )
            .child(
                div()
                    .pl(crate::theme::s_16())
                    .text_color(crate::theme::text_subtle())
                    .child(self.password_does()),
            )
            .into_any_element()
    }
}

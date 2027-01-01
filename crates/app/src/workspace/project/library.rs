// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Libraries: the box that lists them, their details and publishing, and an item's properties.

mod import;
mod update;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use arke_core::library_mark::{self, LibraryMark, MarkError};
use arke_project::{
    ChangeKind, Checklist, ItemVersion, LibraryChange, LibraryInfo, LibrarySummary, MarkRefused,
    Version,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable as _, KeyDownEvent,
    MouseButton, ScrollHandle, SharedString, Subscription, Window, div, prelude::*,
};

pub(super) use self::update::{follow_libraries, update_error};
use super::codes::CodesPage;
use super::frame::FrameOf;
use super::password::{PasswordFields, password_field, password_row};
use super::{
    ProjectPane, actor, error_text, field_text_width, format_unix, grown_project_field, item_key,
    item_name, project_field,
};

use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant};
use crate::settings::SettingsStore;
use crate::shell::{FileOp, OpProgress};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::Workspace;
use crate::workspace::tooltips::TooltipBelowExt as _;

/// The least and the most that the details of a library open to, before scaling.
const DETAILS_WIDTH: (f32, f32) = (520., 760.);

/// How many lines of a detail are seen before it scrolls.
const DETAILS_LINES: usize = 12;

/// What the name typed under the list of libraries is for.
#[derive(Clone, PartialEq, Eq)]
enum Naming {
    New,
    Rename(PathBuf),
    Duplicate(PathBuf),
}

/// The box that lists the libraries, over the window.
pub(crate) struct LibraryDesk {
    folder: PathBuf,
    /// `None` until the folder was read.
    held: Option<Vec<LibrarySummary>>,
    naming: Option<Naming>,
    name: Entity<TextInput>,
    /// The password of the library that is to be renamed or deleted, if it has one.
    password: Entity<TextInput>,
    _enter: [Subscription; 2],
    /// The library that is to be deleted, once that is confirmed.
    deleting: Option<PathBuf>,
    busy: bool,
    error: Option<String>,
    focus: FocusHandle,
    /// The button that keeps a library when it is asked if it may go.
    keep: FocusHandle,
    scroll: ScrollHandle,
    bar: crate::scrollbar::ScrollbarDrag,
}

impl LibraryDesk {
    fn protects(&self, root: &Path) -> bool {
        let mut held = self.held.iter().flatten();
        held.any(|library| library.root == root && library.protected)
    }

    fn password_row(&self, root: &Path, window: &Window, cx: &App) -> Option<AnyElement> {
        self.protects(root).then(|| {
            let label = t!("library.password").into_owned();
            password_row("library-password", label, &self.password, window, cx)
        })
    }
}

fn libraries_folder(cx: &App) -> String {
    SettingsStore::try_global(cx).map_or_default(|store| {
        let folder = &store.read(cx).settings.project_libraries;
        folder.trim().to_owned()
    })
}

/// A library's version, and whether it has a password.
fn version_text(library: &LibrarySummary) -> String {
    let version = library.info.version;
    let said = if version.is_published() {
        t!("library.version", version = version)
    } else {
        t!("library.unpublished")
    };
    if library.protected {
        format!("{said} · {}", t!("library.protected"))
    } else {
        said.into_owned()
    }
}

/// Keeps Tab in a [`boxed`] over the window. Outside a project's page the key would do nothing.
pub(super) fn keeps_tab(
    boxed: gpui::Stateful<gpui::Div>,
    focus: &FocusHandle,
) -> gpui::Stateful<gpui::Div> {
    let scope = focus.clone();
    boxed
        .track_focus(focus)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let mods = event.keystroke.modifiers;
            if event.keystroke.key != "tab" || mods.control || mods.alt || mods.platform {
                return;
            }
            if mods.shift {
                crate::keynav::prev_within(&scope, window, cx);
            } else {
                crate::keynav::next_within(&scope, window, cx);
            }
            cx.stop_propagation();
        })
}

/// A box in the middle of what it is over, with `below` always in sight under its scrolling `body`.
/// Clicking beside it does what `close` says.
pub(super) fn boxed(
    (id, title): (&'static str, String),
    width: f32,
    scroll: &ScrollHandle,
    bar: &crate::scrollbar::ScrollbarDrag,
    close: impl Fn(&mut Window, &mut App) + 'static,
    body: Vec<AnyElement>,
    below: Vec<AnyElement>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| close(window, cx))
        .child(
            super::spoken::dialog(div().id((id, 1usize)), title)
                .debug_selector(move || format!("{id}-card"))
                .occlude()
                .w(theme::scaled_px(width))
                .max_w_full()
                .max_h(gpui::relative(0.9))
                .rounded(theme::r_8())
                .bg(theme::overlay())
                .shadow(theme::elev_3())
                .text_color(theme::text())
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .relative()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("library-box-body")
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(scroll)
                                .p(theme::s_16())
                                // One child as high as all of it: rows of their own would be
                                // squeezed to the height that is left, and their text not.
                                .map(|area| {
                                    let all = div().flex().flex_col().gap(theme::s_8());
                                    let all = all.children(body).into_any_element();
                                    super::choices::shown_by(area, scroll, [all])
                                }),
                        )
                        .child(crate::scrollbar::scrollbar(scroll.clone(), Rc::clone(bar))),
                )
                .child(
                    div()
                        .flex_none()
                        .p(theme::s_16())
                        .flex()
                        .flex_col()
                        .gap(theme::s_8())
                        .children(below),
                ),
        )
}

fn heading(text: String) -> AnyElement {
    div()
        .text_size(theme::fs_14())
        .child(text)
        .into_any_element()
}

/// What stands before a text of several lines: in the middle of its first one.
pub(super) fn before_text(mark: impl IntoElement) -> gpui::Div {
    /// How high a line is for the size of its text, where nothing else is said.
    const LINE: f32 = 1.618;
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(theme::fs_14() * LINE)
        .child(mark)
}

pub(super) fn muted(text: String) -> AnyElement {
    div()
        .text_color(theme::text_muted())
        .child(text)
        .into_any_element()
}

pub(super) fn failed(error: &str) -> AnyElement {
    let line = div()
        .debug_selector(|| "library-error".to_owned())
        .text_color(theme::danger())
        .child(error.to_owned());
    super::spoken::said("library-error", line, true, error.to_owned()).into_any_element()
}

pub(super) fn row_of(children: Vec<Button>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap(theme::s_8())
        .children(children)
        .into_any_element()
}

impl Workspace {
    /// Opens the box that lists the libraries.
    pub(crate) fn open_library_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextInput::new(t!("project.col_name").to_string(), cx).key_stop());
        let enter =
            cx.subscribe_in(
                &name,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Confirm => this.finish_naming(window, cx),
                    InputEvent::Cancel => this.name_library(None, String::new(), window, cx),
                    InputEvent::Changed => {}
                },
            );
        let password = password_field(t!("library.password").into_owned(), cx);
        let unlock = cx.subscribe_in(
            &password,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Confirm => {
                    let deleting = this.library_desk.as_ref();
                    match deleting.and_then(|desk| desk.deleting.clone()) {
                        Some(root) => this.delete_library(root, window, cx),
                        None => this.finish_naming(window, cx),
                    }
                }
                InputEvent::Cancel => this.name_library(None, String::new(), window, cx),
                InputEvent::Changed => {}
            },
        );
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.library_desk = Some(LibraryDesk {
            folder: PathBuf::from(libraries_folder(cx)),
            held: None,
            naming: None,
            name,
            password,
            _enter: [enter, unlock],
            deleting: None,
            busy: false,
            error: None,
            focus,
            keep: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            bar: crate::scrollbar::ScrollbarDrag::default(),
        });
        self.list_libraries(cx);
    }

    fn list_libraries(&self, cx: &mut Context<Self>) {
        let Some(desk) = &self.library_desk else {
            return;
        };
        let folder = desk.folder.clone();
        cx.spawn(async move |this, cx| {
            let held = cx
                .background_spawn({
                    let folder = folder.clone();
                    async move { arke_project::libraries(&folder) }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(desk) = this.library_desk.as_mut()
                    && desk.folder == folder
                {
                    match held {
                        Ok(held) => desk.held = Some(held),
                        Err(error) => {
                            desk.held = None;
                            // What was just tried and failed is said first.
                            desk.error.get_or_insert_with(|| error_text(&error));
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn close_library_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library_desk = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Runs `change` away from the window. A library it gives opens; the list is read again. If it
    /// fails or is cancelled, `back` is opened again under the list.
    fn change_libraries(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        back: Option<PathBuf>,
        change: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    ) {
        let Some(desk) = self.library_desk.as_mut().filter(|desk| !desk.busy) else {
            return;
        };
        desk.busy = true;
        desk.error = None;
        let (tx, rx) = flume::bounded(1);
        // A thread of its own: the Recycle Bin needs one.
        crate::explorer::spawn_thread("project-library", move || {
            let done = change();
            let _ = tx.send((done, back.filter(|root| root.is_dir())));
        });
        cx.spawn_in(window, async move |this, cx| {
            let (done, back) = rx.recv_async().await.unwrap_or((Ok(None), None));
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(desk) = this.library_desk.as_mut() {
                    desk.busy = false;
                }
                match done {
                    Ok(Some(root)) => this.open_library(&root, window, cx),
                    Ok(None) => {
                        // Windows asked about deleting it, and the answer was no.
                        if let Some(root) = back {
                            this.show_library(&root, window, cx);
                        }
                        if let Some(desk) = this.library_desk.as_mut() {
                            window.focus(&desk.focus, cx);
                            desk.naming = None;
                            desk.deleting = None;
                        }
                    }
                    Err(error) => {
                        if let Some(root) = back {
                            this.show_library(&root, window, cx);
                        }
                        if let Some(desk) = this.library_desk.as_mut() {
                            window.focus(&desk.focus, cx);
                            desk.error = Some(error);
                        }
                    }
                }
                this.list_libraries(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn open_library(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.library_desk = None;
        self.show_library(root, window, cx);
        cx.notify();
    }

    fn show_library(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let slide = root.join(format!("{}.{}", item_name(root), arke_project::LIBRARY_EXT));
        self.open_project_tab(self.active, slide, window, cx);
    }

    fn name_library(
        &mut self,
        naming: Option<Naming>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(desk) = self.library_desk.as_mut() else {
            return;
        };
        desk.error = None;
        desk.deleting = None;
        desk.password.update(cx, |input, cx| input.set_text("", cx));
        let focus = if naming.is_some() {
            desk.name.update(cx, |input, cx| input.set_text(name, cx));
            desk.name.read(cx).focus_handle(cx)
        } else {
            desk.focus.clone()
        };
        desk.naming = naming;
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Closes the library's tabs: Windows neither renames nor deletes a folder while something in
    /// it is watched. Whether there were any.
    fn leave_library(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut any = self.close_library_tabs(root, window, cx);
        let own = window.window_handle();
        for other in cx.windows().into_iter().filter(|other| *other != own) {
            if let Some(other) = other.downcast::<Self>() {
                let closed = other.update(cx, |this, window, cx| {
                    this.close_library_tabs(root, window, cx)
                });
                any |= closed.unwrap_or(false);
            }
        }
        if let Some(desk) = self.library_desk.as_ref().filter(|_| any) {
            window.focus(&desk.focus, cx);
        }
        any
    }

    fn close_library_tabs(
        &mut self,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut any = false;
        for ix in (0..self.tabs.len()).rev() {
            let shows = self.tabs[ix].project.as_ref().is_some_and(|pane| {
                let folder = pane.read(cx).project_folder();
                folder.is_some_and(|folder| arke_core::path::same(&folder, root))
            });
            if !shows {
                continue;
            }
            any = true;
            if self.tabs.len() > 1 {
                self.close_tab(ix, window, cx);
                continue;
            }
            self.dismiss_project(ix, window, cx);
            let view = self.active_view().clone();
            let parent = root.parent().map(Path::to_path_buf);
            view.update(cx, |view, cx| {
                view.leave_project_cover();
                if let Some(parent) = parent {
                    view.navigate_selecting(parent, arke_core::NavKind::New, None, cx);
                }
            });
        }
        any
    }

    /// Does `run` with the library at `root` once its password was typed, where it has one.
    fn with_password(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(desk) = self.library_desk.as_mut().filter(|desk| !desk.busy) else {
            return;
        };
        let known = desk.protects(&root);
        let mut text = String::new();
        if known {
            desk.password.read(cx).text().clone_into(&mut text);
            window.focus(&desk.password.read(cx).focus_handle(cx), cx);
            if text.is_empty() {
                return;
            }
        }
        desk.busy = true;
        desk.error = None;
        cx.spawn_in(window, async move |this, cx| {
            let library = root.clone();
            // It may have got one since the list was made.
            let held = cx
                .background_spawn(async move { arke_project::check_password(&root, &text) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(desk) = this.library_desk.as_mut() else {
                    return;
                };
                desk.busy = false;
                match held {
                    Ok(_) => run(this, window, cx),
                    Err(arke_project::Error::WrongPassword) if !known => {
                        let mut held = desk.held.iter_mut().flatten();
                        if let Some(held) = held.find(|held| held.root == library) {
                            held.protected = true;
                        }
                        desk.error = Some(t!("library.password_needed").into_owned());
                    }
                    Err(error) => {
                        desk.error = Some(error_text(&error));
                        desk.password.update(cx, |input, cx| input.set_text("", cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let naming = self
            .library_desk
            .as_ref()
            .and_then(|desk| desk.naming.clone());
        if let Some(Naming::Rename(root)) = naming {
            self.with_password(root, window, cx, Self::give_name);
        } else {
            self.give_name(window, cx);
        }
    }

    fn give_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &self.library_desk else {
            return;
        };
        let Some(naming) = desk.naming.clone() else {
            return;
        };
        let name = desk.name.read(cx).text().trim().to_owned();
        let folder = desk.folder.clone();
        let who = actor(cx);
        let mut back = None;
        if let Naming::Rename(root) = &naming {
            // Refused before its tab is closed.
            if let Err(error) = arke_project::check_library_name(root, &name) {
                if let Some(desk) = self.library_desk.as_mut() {
                    desk.error = Some(error_text(&error));
                }
                cx.notify();
                return;
            }
            back = self.leave_library(root, window, cx).then(|| root.clone());
        }
        let was_open = back.is_some();
        self.change_libraries(window, cx, back, move || {
            match naming {
                Naming::New => arke_project::create_library(&folder, &name, &who).map(Some),
                Naming::Duplicate(root) => {
                    arke_project::duplicate_library(&root, &name, &who).map(Some)
                }
                Naming::Rename(root) => arke_project::rename_library(&root, &name, &who)
                    .map(|root| was_open.then_some(root)),
            }
            .map_err(|error| error_text(&error))
        });
    }

    fn delete_library(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.with_password(root.clone(), window, cx, move |this, window, cx| {
            let desk = this.library_desk.as_ref();
            // Cancelled meanwhile, it stays.
            if desk.is_some_and(|desk| desk.deleting.as_ref() == Some(&root)) {
                this.recycle_library(root, window, cx);
            }
        });
    }

    fn recycle_library(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let shell = Arc::clone(&self.services.shell);
        let owner = crate::shell::window_ref(window);
        let was_open = self.leave_library(&root, window, cx);
        let back = was_open.then(|| root.clone());
        self.change_libraries(window, cx, back, move || {
            if was_open {
                // Its watches end on threads of their own.
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            let op = FileOp::Delete {
                recycle: shell.has_recycle_bin(&root),
                paths: vec![root],
            };
            let (done, _) = shell.file_op_tracked(&op, owner, &Arc::new(OpProgress::default()));
            done.map(|_| None).map_err(|error| error.to_string())
        });
    }

    /// Draws the box that lists the libraries over the window.
    pub(in crate::workspace) fn render_library_design(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let desk = self.library_desk.as_ref()?;
        let this = cx.entity().downgrade();
        let mut body = vec![heading(t!("library.design").to_string())];
        if desk.folder.as_os_str().is_empty() {
            body.push(muted(t!("project.library_unset").to_string()));
        } else {
            body.push(muted(desk.folder.display().to_string()));
            if desk.held.as_ref().is_some_and(Vec::is_empty) {
                body.push(muted(t!("library.none").to_string()));
            }
            for (ix, library) in desk.held.iter().flatten().enumerate() {
                body.push(Self::library_row(ix, library, desk, window, cx));
            }
            body.extend(Self::library_naming(desk, window, cx));
        }

        let mut below = Vec::new();
        if desk.naming.is_none() && !desk.folder.as_os_str().is_empty() {
            below.push(
                Button::new("library-new", t!("library.new").to_string())
                    .key_stop()
                    .variant(ButtonVariant::Primary)
                    .disabled(desk.busy)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        let who = actor(cx);
                        if who.name.trim().is_empty() || who.initials.trim().is_empty() {
                            this.library_desk = None;
                            this.open_settings_for_projects(window, cx);
                            return;
                        }
                        this.name_library(Some(Naming::New), String::new(), window, cx);
                    })),
            );
        }
        below.push(
            Button::new("library-close", t!("project.close_setup").to_string())
                .key_stop()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.close_library_design(window, cx);
                })),
        );
        let error = desk.error.as_deref().map(failed);
        let below = error.into_iter().chain([row_of(below)]).collect();
        let close = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.close_library_design(window, cx));
        };
        let desk_box = boxed(
            ("library-design", t!("library.design").into_owned()),
            560.,
            &desk.scroll,
            &desk.bar,
            close,
            body,
            below,
        );
        Some(
            keeps_tab(desk_box, &desk.focus)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        let desk = this.library_desk.as_ref();
                        if desk.is_some_and(|desk| desk.naming.is_some() || desk.deleting.is_some())
                        {
                            // Only what is asked in the window ends.
                            this.name_library(None, String::new(), window, cx);
                        } else {
                            this.close_library_design(window, cx);
                        }
                        cx.stop_propagation();
                    }
                }))
                .into_any_element(),
        )
    }

    /// Says the libraries are in `folder`, for a picture that is the same on every machine.
    #[cfg(test)]
    pub(crate) fn set_library_folder_for_test(&mut self, folder: PathBuf) {
        if let Some(desk) = &mut self.library_desk {
            desk.folder = folder;
        }
    }

    fn library_row(
        ix: usize,
        library: &LibrarySummary,
        desk: &LibraryDesk,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (root, name) = (library.root.clone(), library.name.clone());
        let quiet = |id: &str, label: String| {
            Button::new(SharedString::from(format!("{id}-{ix}")), label.clone())
                .read_as(|| format!("{label}: {name}"))
                .key_stop()
                .size(ButtonSize::Small)
                .disabled(desk.busy)
        };
        let count = t!("library.lists", count = library.lists);
        let facts = if library.is_set_up() {
            format!("{} · {count}", version_text(library))
        } else {
            count.into_owned()
        };
        let acts = if library.is_set_up() {
            let (open, rename, copy, delete) =
                (root.clone(), root.clone(), root.clone(), root.clone());
            let copied = name.clone();
            let held = name.clone();
            vec![
                quiet("library-open", t!("project.menu_open").to_string()).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| this.open_library(&open, window, cx),
                )),
                quiet("library-rename", t!("project.menu_rename").to_string()).on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let naming = Naming::Rename(rename.clone());
                        this.name_library(Some(naming), held.clone(), window, cx);
                    }),
                ),
                quiet("library-duplicate", t!("library.duplicate").to_string()).on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let naming = Naming::Duplicate(copy.clone());
                        this.name_library(Some(naming), format!("{copied} 2"), window, cx);
                    }),
                ),
                quiet("library-delete", t!("project.menu_delete").to_string()).on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.name_library(None, String::new(), window, cx);
                        if let Some(desk) = this.library_desk.as_mut() {
                            desk.deleting = Some(delete.clone());
                            // On the button that keeps it.
                            window.focus(&desk.keep, cx);
                        }
                    }),
                ),
            ]
        } else {
            let plain = root.clone();
            vec![
                quiet("library-set-up", t!("library.set_up").to_string()).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| {
                        let root = plain.clone();
                        let who = actor(cx);
                        this.change_libraries(window, cx, None, move || {
                            arke_project::set_up_library(&root, &who)
                                .map(|()| None)
                                .map_err(|error| error_text(&error))
                        });
                    },
                )),
            ]
        };
        let said = if library.is_set_up() {
            library.info.description.clone()
        } else {
            t!("library.set_up_desc").into_owned()
        };
        let mut row = div()
            .debug_selector(move || format!("library-row-{ix}"))
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .py(theme::s_8())
            .border_b_1()
            .border_color(theme::line())
            .child(name.clone())
            .child(muted(facts))
            .children((!said.is_empty()).then(|| muted(said)))
            .child(row_of(acts));
        if desk.deleting.as_ref() == Some(&root) {
            row = row
                .child(t!("library.delete_ask", name = name).into_owned())
                .children(desk.password_row(&root, window, cx))
                .child(row_of(vec![
                    Button::new("library-delete-yes", t!("project.menu_delete").to_string())
                        .key_stop()
                        .variant(ButtonVariant::Primary)
                        .disabled(desk.busy)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.delete_library(root.clone(), window, cx);
                        })),
                    Button::new("library-delete-no", t!("project.cancel").to_string())
                        .track_focus(&desk.keep)
                        .key_stop()
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.name_library(None, String::new(), window, cx);
                        })),
                ]));
        }
        row.into_any_element()
    }

    /// The field for a library's name, and what is done with it.
    fn library_naming(
        desk: &LibraryDesk,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(naming) = &desk.naming else {
            return Vec::new();
        };
        let (title, run) = match naming {
            Naming::New => (t!("library.new"), t!("project.create")),
            Naming::Rename(root) => {
                let title = format!("{}: {}", t!("project.menu_rename"), item_name(root));
                (title.into(), t!("project.menu_rename"))
            }
            Naming::Duplicate(root) => {
                let title = format!("{}: {}", t!("library.duplicate"), item_name(root));
                (title.into(), t!("library.duplicate"))
            }
        };
        let focused = desk.name.focus_handle(cx).is_focused(window);
        let mut rows = vec![
            muted(title.into_owned()),
            grown_project_field(&desk.name, focused, 280., 500., window, cx).into_any_element(),
        ];
        if let Naming::Rename(root) = naming {
            rows.extend(desk.password_row(root, window, cx));
        }
        rows.push(row_of(vec![
            Button::new("library-name-ok", run.into_owned())
                .key_stop()
                .variant(ButtonVariant::Primary)
                .disabled(desk.busy)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.finish_naming(window, cx);
                })),
            Button::new("library-name-cancel", t!("project.cancel").to_string())
                .key_stop()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.name_library(None, String::new(), window, cx);
                })),
        ]));
        rows
    }
}

/// The fields of a library's details, in the order they are listed.
const FIELDS: usize = 9;

fn field_label(ix: usize) -> String {
    match ix {
        0 => t!("library.f_description"),
        1 => t!("library.f_author"),
        2 => t!("library.f_organisation"),
        3 => t!("library.f_framework"),
        4 => t!("library.f_country"),
        5 => t!("library.f_language"),
        6 => t!("library.f_effective"),
        7 => t!("library.f_contact"),
        _ => t!("library.f_notes"),
    }
    .into_owned()
}

fn field_values(info: &mut LibraryInfo) -> [&mut String; FIELDS] {
    [
        &mut info.description,
        &mut info.author,
        &mut info.organisation,
        &mut info.framework,
        &mut info.country,
        &mut info.language,
        &mut info.effective,
        &mut info.contact,
        &mut info.notes,
    ]
}

/// What a library page has open over it.
pub(super) enum LibraryBox {
    /// The library's details.
    Info(Vec<Entity<TextInput>>),
    /// What the next version would change. `None` until it is known.
    Publish {
        changes: Option<Result<Vec<LibraryChange>, String>>,
        version: Entity<TextInput>,
        note: Entity<TextInput>,
    },
    /// An item's properties.
    Item(Box<ItemFacts>),
    /// Asks for the password.
    Ask(Entity<TextInput>),
    /// Sets, changes or removes the password.
    Password(PasswordFields),
    /// Takes items out of a library.
    Import(Box<import::ImportPage>),
    /// Takes over what is new in a library.
    Update(Box<update::UpdatePage>),
    /// Gives the steps of the open checklist other codes.
    Codes(CodesPage),
}

/// What is shown of an item.
pub(super) struct ItemFacts {
    name: String,
    place: String,
    is: Option<ItemVersion>,
    list: Option<Checklist>,
}

/// The box open over the page.
pub(super) struct OpenBox {
    pub(super) shows: LibraryBox,
    /// Escape in one of its fields closes it.
    _fields: Vec<Subscription>,
    pub(super) busy: bool,
    /// What it is busy with: the end of anything else is not its own.
    run: u64,
    pub(super) error: Option<String>,
    scroll: ScrollHandle,
    bar: crate::scrollbar::ScrollbarDrag,
}

impl OpenBox {
    pub(super) fn asks(&self) -> bool {
        matches!(self.shows, LibraryBox::Ask(_))
    }

    pub(super) fn new(shows: LibraryBox, window: &Window, cx: &mut Context<ProjectPane>) -> Self {
        let fields = match &shows {
            LibraryBox::Info(inputs) => inputs.clone(),
            LibraryBox::Publish { version, note, .. } => vec![version.clone(), note.clone()],
            LibraryBox::Ask(input) => vec![input.clone()],
            LibraryBox::Password(fields) => fields.inputs(),
            LibraryBox::Codes(page) => vec![page.begin.clone()],
            LibraryBox::Item(_) | LibraryBox::Import(_) | LibraryBox::Update(_) => Vec::new(),
        };
        let fields = fields
            .iter()
            .map(|input| {
                cx.subscribe_in(input, window, |pane, _, event: &InputEvent, window, cx| {
                    let shows = pane.library_box.as_ref().map(|open| &open.shows);
                    match (event, shows) {
                        (InputEvent::Cancel, _) => pane.close_library_box(window, cx),
                        (InputEvent::Confirm, Some(LibraryBox::Ask(_))) => {
                            pane.try_password(window, cx);
                        }
                        (InputEvent::Confirm, Some(LibraryBox::Password(_))) => {
                            pane.save_password(false, window, cx);
                        }
                        (InputEvent::Confirm, Some(LibraryBox::Codes(_))) => {
                            pane.give_codes(window, cx);
                        }
                        // What it says about the version or the codes follows what is typed.
                        (
                            InputEvent::Changed,
                            Some(LibraryBox::Publish { .. } | LibraryBox::Codes(_)),
                        ) => cx.notify(),
                        _ => {}
                    }
                })
            })
            .collect();
        Self {
            shows,
            _fields: fields,
            busy: false,
            run: 0,
            error: None,
            scroll: ScrollHandle::new(),
            bar: crate::scrollbar::ScrollbarDrag::default(),
        }
    }
}

/// The bytes of the file at `path` with its version in them, if its type has a place for it.
fn marked(path: &Path, is: &ItemVersion) -> Result<Option<Vec<u8>>, MarkRefused> {
    let extension = path
        .extension()
        .map_or_default(|ext| ext.to_string_lossy().to_lowercase());
    let write: fn(Vec<u8>, &LibraryMark) -> Result<Vec<u8>, MarkError> = if extension == "pdf" {
        arke_core::pdf_properties::mark
    } else if library_mark::is_markable_office(&extension) {
        |bytes, mark| library_mark::mark_office(&bytes, mark)
    } else {
        return Ok(None);
    };
    let bytes = std::fs::read(path).map_err(|_error| MarkRefused::NotNow)?;
    let mark = LibraryMark {
        name: is.library_name.clone(),
        library: is.library.clone(),
        item: is.id.clone(),
        version: is.version.to_string(),
    };
    write(bytes, &mark)
        .map(Some)
        .map_err(|_error| MarkRefused::Never)
}

/// The version of the item at `path`: as its library has it, or as it says itself outside one. In a
/// library it can still say the version of the one it was copied from.
fn version_of(path: &Path, list: Option<&Checklist>) -> Option<ItemVersion> {
    arke_project::item_version(path).or_else(|| {
        let in_library = arke_project::find_project_root(path)
            .and_then(|root| arke_project::load_project(&root).ok())
            .is_some_and(|project| project.state.library.is_some());
        (!in_library).then(|| version_inside(path, list)).flatten()
    })
}

/// The version an item says it is of itself, or that was noted when it was taken from a library.
fn version_inside(path: &Path, list: Option<&Checklist>) -> Option<ItemVersion> {
    let published = |is: &ItemVersion| is.version.is_published();
    version_in_file(path, list).filter(published).or_else(|| {
        let (library_name, is) = arke_project::item_origin(path)?;
        Some(ItemVersion {
            library_name,
            library: is.library,
            id: is.id,
            version: is.version,
            at: is.at,
        })
    })
}

fn version_in_file(path: &Path, list: Option<&Checklist>) -> Option<ItemVersion> {
    if let Some(is) = list.and_then(|list| list.library.as_ref()) {
        return Some(ItemVersion {
            library_name: String::new(),
            library: is.library.clone(),
            id: is.id.clone(),
            version: is.version,
            at: is.at,
        });
    }
    let is_pdf = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    let mark = if is_pdf {
        arke_core::pdf_properties::read(path)?.library
    } else {
        let file = std::fs::File::open(path).ok()?;
        arke_core::office_properties::read(std::io::BufReader::new(file))?.library
    }?;
    Some(ItemVersion {
        library_name: mark.name,
        library: mark.library,
        id: mark.item,
        version: mark.version.parse().ok()?,
        at: 0,
    })
}

/// The checklist at `path`, with the answers tried out in it if it is a library's.
pub(super) fn read_list(path: &Path) -> Result<Checklist, arke_project::Error> {
    let mut list = arke_project::load_checklist(path)?;
    arke_project::show_trial(path, &mut list);
    Ok(list)
}

/// As [`read_list`], for checklists that were read already.
pub(super) fn with_trials(mut lists: Vec<(PathBuf, Checklist)>) -> Vec<(PathBuf, Checklist)> {
    for (path, list) in &mut lists {
        arke_project::show_trial(path, list);
    }
    lists
}

/// Which version of a library's checklist the file at `path` is.
pub(crate) fn list_mark(path: &Path) -> Option<LibraryMark> {
    let list = arke_project::load_checklist(path).ok()?;
    let is = version_of(path, Some(&list))?;
    Some(LibraryMark {
        name: is.library_name,
        library: is.library,
        item: is.id,
        version: is.version.to_string(),
    })
}

/// The line that says which version a checklist is, in its preview.
pub(super) fn version_line(path: &Path, list: &Checklist) -> Option<String> {
    let is = version_of(path, Some(list))?;
    let version = t!("library.version", version = is.version);
    Some(if is.library_name.is_empty() {
        version.into_owned()
    } else {
        format!("{} · {version}", is.library_name)
    })
}

impl ProjectPane {
    /// Whether the checklist's wording and rules are being edited.
    pub(super) fn in_author_mode(&self) -> bool {
        self.author_mode || self.is_library()
    }

    /// Whether the page shows a library, which is always edited as in author mode.
    pub(super) fn is_library(&self) -> bool {
        self.library_info().is_some()
    }

    /// The icon of the whole project, or the library.
    pub(super) fn project_icon(&self) -> Icon {
        if self.is_library() {
            Icon::SlideLibrary
        } else {
            Icon::SlideProject
        }
    }

    /// The icon beside the title of this page.
    pub(in crate::workspace) fn page_icon(&self) -> Icon {
        if self.is_alone() {
            Icon::SlideChecklist
        } else {
            self.project_icon()
        }
    }

    /// How the file of this page looks in the list of tabs. A library's has a project's name, and
    /// only the page knows what it is.
    pub(in crate::workspace) fn file_look(&self) -> arke_core::file_look::Look {
        let name = self
            .path
            .file_name()
            .map_or_default(|n| n.to_string_lossy());
        let ext = self.path.extension().and_then(|e| e.to_str());
        let ext = if self.is_library() && !self.is_alone() {
            "slidelib"
        } else {
            ext.unwrap_or("slide")
        };
        let kind = arke_core::filetype::kind_for_extension(ext);
        if ext == "slidelib" {
            arke_core::file_look::Look::of(kind, ext)
        } else {
            arke_core::file_look::Look::of_name(kind, &name)
        }
    }

    fn library_info(&self) -> Option<&LibraryInfo> {
        self.project.as_ref()?.state.library.as_ref()
    }

    pub(super) fn open_library_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let info = self.library_info().cloned();
        let Some(mut info) = info.filter(|_| !self.box_busy()) else {
            return;
        };
        let inputs: Vec<_> = field_values(&mut info)
            .into_iter()
            .enumerate()
            .map(|(ix, value)| {
                let value = std::mem::take(value);
                cx.new(|cx| {
                    let mut input = TextInput::new(field_label(ix), cx).key_stop().multiline();
                    input.set_text(value, cx);
                    input
                })
            })
            .collect();
        if let Some(first) = inputs.first() {
            window.focus(&first.read(cx).focus_handle(cx), cx);
        }
        let widest = inputs
            .iter()
            .map(|input| field_text_width(input.read(cx).text(), window))
            .fold(gpui::px(0.), gpui::Pixels::max);
        let scale = f32::from(theme::scaled_px(1.)).max(0.1);
        let width = (f32::from(widest) / scale + 80.).clamp(DETAILS_WIDTH.0, DETAILS_WIDTH.1);
        self.open_frame(FrameOf::Details, width, cx);
        self.library_box = Some(OpenBox::new(LibraryBox::Info(inputs), window, cx));
        cx.notify();
    }

    /// Whether a box over the page is still at work: no other may take its place.
    pub(super) fn box_busy(&self) -> bool {
        self.library_box.as_ref().is_some_and(|open| open.busy)
    }

    /// The library whose tried-out answers this page keeps.
    pub(in crate::workspace) fn trial_library(&self) -> Option<PathBuf> {
        self.trial_held.clone()
    }

    /// Keeps the answers tried out in `root` before the page is read: the page it takes over from
    /// closes sooner.
    pub(in crate::workspace) fn keep_trial(&mut self, root: PathBuf) {
        if self.trial_held.is_none() {
            arke_project::hold_trial(&root);
            self.trial_held = Some(root);
        }
    }

    pub(super) fn open_publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder().filter(|_| !self.box_busy()) else {
            return;
        };
        // A field saves when it loses the focus.
        window.focus(&self.focus, cx);
        let note = cx.new(|cx| {
            TextInput::new(t!("library.publish_note").to_string(), cx)
                .key_stop()
                .multiline()
        });
        let next = self.last_version().next().to_string();
        let version = cx.new(|cx| {
            let mut input = TextInput::new(t!("library.version_label").to_string(), cx).key_stop();
            input.set_text(next, cx);
            input
        });
        let shows = LibraryBox::Publish {
            changes: None,
            version,
            note,
        };
        self.library_box = Some(OpenBox::new(shows, window, cx));
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    arke_project::library_changes(&root).map_err(|error| error_text(&error))
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                if let Some(LibraryBox::Publish { changes, .. }) =
                    pane.library_box.as_mut().map(|open| &mut open.shows)
                {
                    *changes = Some(found);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn open_item_facts(&self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let facts = cx
                .background_spawn(async move {
                    let list = arke_project::load_checklist(&path)
                        .ok()
                        .filter(|_| arke_project::is_list_path(&path));
                    let key = item_key(&root, &path);
                    let docs = format!("{}/", arke_project::DOCS_DIR);
                    ItemFacts {
                        name: item_name(&path),
                        place: key.strip_prefix(&docs).unwrap_or(&key).to_owned(),
                        is: version_of(&path, list.as_ref()),
                        list,
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                if pane.box_busy() {
                    return;
                }
                let shows = LibraryBox::Item(Box::new(facts));
                pane.library_box = Some(OpenBox::new(shows, window, cx));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn close_library_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What it is doing is waited for: only the box can say how it went.
        let Some(open) = self.library_box.take_if(|open| !open.busy) else {
            return;
        };
        window.focus(&self.focus, cx);
        if open.asks() && self.password_wanted() {
            // There is nothing to see of it without its password.
            self.close_project(window, cx);
        }
        cx.notify();
    }

    fn save_library_info(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let Some(open) = self.library_box.as_mut().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Info(inputs) = &open.shows else {
            return;
        };
        let mut info = LibraryInfo::default();
        for (value, input) in field_values(&mut info).into_iter().zip(inputs) {
            input.read(cx).text().trim().clone_into(value);
        }
        open.busy = true;
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx
                .background_spawn(async move {
                    arke_project::save_library_info(&root, info, &who).map(|_| ())
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| pane.box_done(saved, window, cx));
        })
        .detach();
        cx.notify();
    }

    /// The open box is busy from now on. Which work that is, for [`Self::stop_box`].
    fn start_box(&mut self) -> u64 {
        self.box_runs += 1;
        if let Some(open) = &mut self.library_box {
            open.busy = true;
            open.run = self.box_runs;
        }
        self.box_runs
    }

    /// The work `run` is done. Whether the box that waited for it is still there.
    fn stop_box(&mut self, run: u64) -> bool {
        let open = self.library_box.as_mut().filter(|open| open.run == run);
        open.map(|open| open.busy = false).is_some()
    }

    /// Says in the open box why it could not be done.
    pub(super) fn box_failed(&mut self, error: &arke_project::Error) {
        if let Some(open) = self.library_box.as_mut() {
            open.busy = false;
            open.error = Some(error_text(error));
        }
    }

    pub(super) fn box_done(
        &mut self,
        done: Result<(), arke_project::Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.library_box.as_mut() else {
            return;
        };
        open.busy = false;
        match done {
            Ok(()) => {
                self.close_library_box(window, cx);
                self.reload_and_check(window, cx);
            }
            Err(error) => {
                open.error = Some(error_text(&error));
                cx.notify();
            }
        }
    }

    fn publish(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let Some(open) = self.library_box.as_mut().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Publish { note, version, .. } = &open.shows else {
            return;
        };
        let note = note.read(cx).text().to_owned();
        let Ok(version) = version.read(cx).text().parse::<Version>() else {
            open.error = Some(t!("library.version_wrong").into_owned());
            cx.notify();
            return;
        };
        open.busy = true;
        open.error = None;
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let done = cx
                .background_spawn(async move {
                    arke_project::publish_library(&root, version, &note, &who, &marked)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                let done = done.map(|made| {
                    let mut said = t!("library.published", version = made.version).into_owned();
                    if !made.unmarked.is_empty() {
                        let names: Vec<String> =
                            made.unmarked.iter().map(|path| item_name(path)).collect();
                        said.push(' ');
                        said.push_str(&t!("library.unmarked", names = names.join(", ")));
                    }
                    pane.notice = Some(said);
                    cx.set_global(update::Published);
                });
                pane.box_done(done, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// What can be done in the box, the main thing first, and Close.
    fn box_buttons(acts: Vec<Button>, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut acts: Vec<Button> = acts.into_iter().map(Button::key_stop).collect();
        if !acts.is_empty() {
            let main = acts.remove(0);
            acts.insert(0, main.variant(ButtonVariant::Primary));
        }
        let close = Button::new("library-box-close", t!("project.close_setup").to_string());
        acts.push(close.key_stop().disabled(busy).on_click(cx.listener(
            |pane, _: &ClickEvent, window, cx| {
                pane.close_library_box(window, cx);
            },
        )));
        row_of(acts)
    }

    /// The box that is open over the page.
    pub(super) fn render_library_box(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.library_box.as_ref()?;
        let this = cx.entity().downgrade();
        let (id, title, mut body, acts) = match &open.shows {
            LibraryBox::Info(inputs) => {
                return Some(self.render_library_info(open, inputs, window, cx));
            }
            LibraryBox::Publish {
                changes,
                version,
                note,
            } => {
                let any = matches!(changes, Some(Ok(changes)) if !changes.is_empty());
                (
                    "library-publish",
                    t!("library.publish"),
                    self.publish_rows(changes.as_ref(), version, note, window, cx),
                    any.then(|| {
                        Button::new("library-publish-now", t!("library.publish").to_string())
                            .disabled(open.busy)
                            .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                                pane.publish(window, cx);
                            }))
                    })
                    .into_iter()
                    .collect(),
                )
            }
            LibraryBox::Import(page) => {
                let (rows, acts) = Self::import_rows(page, open.busy, cx);
                ("library-import", t!("project.library_pick"), rows, acts)
            }
            LibraryBox::Update(page) => {
                let (rows, acts) = self.update_rows(page, open.busy, cx);
                ("library-updates", t!("library.updates"), rows, acts)
            }
            LibraryBox::Codes(page) => {
                let (rows, acts) = self.codes_rows(page, open.busy, window, cx);
                ("step-codes", t!("project.codes_title"), rows, acts)
            }
            LibraryBox::Item(facts) => (
                "item-properties",
                t!("menu.properties"),
                self.fact_rows(facts),
                Vec::new(),
            ),
            LibraryBox::Ask(input) => (
                "password-box",
                t!("library.password"),
                self.ask_rows(input, window, cx),
                vec![
                    Button::new("password-ok", t!("library.password_unlock").to_string())
                        .disabled(open.busy)
                        .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                            pane.try_password(window, cx);
                        })),
                ],
            ),
            LibraryBox::Password(fields) => (
                "password-settings",
                t!("library.password"),
                self.password_rows(fields, window, cx),
                vec![
                    Button::new("password-save", t!("library.password_set").to_string())
                        .disabled(open.busy)
                        .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                            pane.save_password(false, window, cx);
                        })),
                ],
            ),
        };
        body.insert(0, heading(title.clone().into_owned()));
        let mut below: Vec<AnyElement> = open.error.as_deref().map(failed).into_iter().collect();
        below.push(Self::box_buttons(acts, open.busy, cx));
        let close = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |pane, cx| {
                // The page behind it is empty then: closing the tab takes more than a slip.
                if !pane.password_wanted() {
                    pane.close_library_box(window, cx);
                }
            });
        };
        let width = if id == "library-updates" { 720. } else { 560. };
        Some(
            boxed(
                (id, title.into_owned()),
                width,
                &open.scroll,
                &open.bar,
                close,
                body,
                below,
            )
            .on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    pane.close_library_box(window, cx);
                    cx.stop_propagation();
                }
            }))
            .into_any_element(),
        )
    }

    /// The details of the library, in a window of their own size.
    fn render_library_info(
        &self,
        open: &OpenBox,
        inputs: &[Entity<TextInput>],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let save = Button::new("library-info-save", t!("workspaces.save").to_string())
            .disabled(open.busy)
            .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                pane.save_library_info(window, cx);
            }));
        let body = div()
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .children(self.info_rows(inputs, window, cx));
        let foot = div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .children(open.error.as_deref().map(failed))
            .child(Self::box_buttons(vec![save], open.busy, cx));
        let head = div()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(t!("library.info").to_string());
        let parts = [
            head.into_any_element(),
            body.into_any_element(),
            foot.into_any_element(),
        ];
        let (of, name) = (FrameOf::Details, "library-info");
        let info = Self::framed(of, &self.details_frame, name, parts, cx);
        super::spoken::dialog(info, t!("library.info"))
            .text_color(theme::text())
            .on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    pane.close_library_box(window, cx);
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }

    /// The first and the last field have a row each, the short ones between them share theirs
    /// where there is room.
    fn info_rows(
        &self,
        inputs: &[Entity<TextInput>],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if let Some(project) = &self.project {
            rows.push(fact("library-id", t!("library.guid"), &project.state.id));
        }
        let mut fields = inputs.iter().enumerate().map(|(ix, input)| {
            let focused = input.focus_handle(cx).is_focused(window);
            // However narrow the window is made, all of the text is seen.
            input.update(cx, |input, cx| input.set_wrap_left(Some(DETAILS_LINES), cx));
            div()
                .debug_selector(move || format!("library-field-{ix}"))
                .min_w_0()
                .flex()
                .flex_col()
                .gap(theme::s_4())
                .child(muted(field_label(ix)))
                .child(
                    project_field(focused)
                        .debug_selector(move || format!("library-field-box-{ix}"))
                        .w_full()
                        .child(input.clone()),
                )
        });
        rows.extend(fields.next().map(IntoElement::into_any_element));
        let mut short: Vec<_> = fields.collect();
        let last = short.pop();
        let short = short
            .into_iter()
            .map(|field| field.flex_grow(1.).flex_basis(theme::scaled_px(200.)));
        rows.push(
            div()
                .flex()
                .flex_wrap()
                .gap_x(theme::s_16())
                .gap_y(theme::s_12())
                .children(short)
                .into_any_element(),
        );
        rows.extend(last.map(IntoElement::into_any_element));
        let releases = self.library_info().map_or(&[][..], |info| &info.releases);
        if !releases.is_empty() {
            rows.push(heading(t!("library.releases").to_string()));
        }
        for release in releases.iter().rev() {
            let when = format_unix(&*self.shell, release.at);
            let version = t!("library.version", version = release.version);
            rows.push(
                div()
                    .child(format!("{version} · {when} · {}", release.by))
                    .children((!release.note.is_empty()).then(|| muted(release.note.clone())))
                    .into_any_element(),
            );
        }
        rows
    }

    fn publish_rows(
        &self,
        changes: Option<&Result<Vec<LibraryChange>, String>>,
        version: &Entity<TextInput>,
        note: &Entity<TextInput>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let changes = match changes {
            None => return vec![muted(t!("info.loading").to_string())],
            Some(Err(error)) => return vec![failed(error)],
            Some(Ok(changes)) if changes.is_empty() => {
                return vec![muted(t!("library.publish_none").to_string())];
            }
            Some(Ok(changes)) => changes,
        };
        let last = self.last_version();
        let next = version.read(cx).text().parse::<Version>().ok();
        let next = next.filter(|next| *next > last);
        let focused = version.focus_handle(cx).is_focused(window);
        let mut rows = vec![
            muted(t!("library.version_label").to_string()),
            grown_project_field(version, focused, 120., 200., window, cx)
                .debug_selector(|| "library-version-field".to_owned())
                .into_any_element(),
        ];
        rows.push(match next {
            Some(next) => muted(t!("library.publish_items", version = next).into_owned()),
            None if last.is_published() => failed(&t!("library.version_above", version = last)),
            None => failed(&t!("library.version_wrong")),
        });
        for (ix, change) in changes.iter().enumerate() {
            let how = match change.change {
                ChangeKind::New => t!("library.is_new"),
                ChangeKind::Changed => t!("library.is_changed"),
                ChangeKind::Removed => t!("library.is_removed"),
            };

            rows.push(
                div()
                    .debug_selector(move || format!("library-change-{ix}"))
                    .flex()
                    .gap(theme::s_8())
                    .child(div().flex_1().min_w_0().child(change.path.clone()))
                    .child(muted(how.into_owned()))
                    .into_any_element(),
            );
        }
        let focused = note.focus_handle(cx).is_focused(window);
        rows.push(muted(t!("library.publish_note").to_string()));
        rows.push(grown_project_field(note, focused, 280., 480., window, cx).into_any_element());
        rows
    }

    fn fact_rows(&self, facts: &ItemFacts) -> Vec<AnyElement> {
        let mut rows = vec![
            fact("item-name", t!("project.col_name"), &facts.name),
            fact("item-place", t!("project.col_path"), &facts.place),
        ];
        if let Some(is) = &facts.is {
            let version = is.version.to_string();
            rows.push(fact("item-version", t!("library.version_label"), &version));
            if is.at > 0 {
                let when = format_unix(&*self.shell, is.at);
                rows.push(fact("item-published", t!("library.published_on"), &when));
            }
            if !is.library_name.is_empty() {
                rows.push(fact(
                    "item-library",
                    t!("library.library"),
                    &is.library_name,
                ));
            }
            rows.push(fact("item-guid", t!("library.guid"), &is.id));
        } else {
            if self.is_library() {
                let none = t!("library.unpublished");
                rows.push(fact("item-version", t!("library.version_label"), &none));
            }
            if let Some(list) = &facts.list {
                rows.push(fact("item-guid", t!("library.guid"), &list.id));
            }
        }
        rows
    }

    fn last_version(&self) -> Version {
        self.library_info().map_or_default(|info| info.version)
    }

    /// The version of a step or group of the open checklist, in a small box. In a library, one that
    /// was not published yet has an empty one.
    pub(super) fn part_version(&self, id: &str) -> Option<AnyElement> {
        let list = self.checklist.as_ref()?;
        let mut from = list.library.iter().chain(&list.taken);
        let version = from
            .find_map(|is| is.parts.get(id))
            .map(|part| part.version)
            .filter(|version| version.is_published());
        if version.is_none() && !self.is_library() {
            return None;
        }
        let selector = format!("project-part-version-{id}");
        let (text, tip) = version.map_or_else(
            || ("–".to_owned(), t!("library.unpublished").into_owned()),
            |version| {
                let tip = t!("library.version", version = version).into_owned();
                (version.to_string(), tip)
            },
        );
        Some(
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .a11y_text_only(|| tip.clone())
                .flex_none()
                .px(theme::s_4())
                .rounded(theme::r_4())
                .border_1()
                .border_color(theme::line())
                .text_size(theme::fs_12())
                .text_color(theme::text_subtle())
                .child(text)
                .tooltip_below(tip)
                .into_any_element(),
        )
    }

    /// At the end of the bar: which library the project was made from, and its version.
    pub(super) fn origin_mark(&self) -> Option<AnyElement> {
        let state = &self.project.as_ref()?.state;
        let mut lines: Vec<String> = Vec::new();
        for library in state.origins.libraries.values() {
            let version = if library.version.is_published() {
                t!("library.version", version = library.version)
            } else {
                t!("library.unpublished")
            };
            let name = &library.name;
            lines.push(t!("library.origin", name = name, version = version).into_owned());
        }
        (!lines.is_empty()).then(|| {
            div()
                .flex_1()
                .flex()
                .justify_end()
                .child(
                    div()
                        .id("bar-library-origin")
                        .map(|mark| super::spoken::picture(mark, || lines.join("\n")))
                        .debug_selector(|| "bar-library-origin".to_owned())
                        .flex_none()
                        .px(theme::s_4())
                        .tooltip_below(lines.join("\n"))
                        .child(
                            gpui::svg()
                                .path(Icon::Info.path())
                                .size(theme::icon())
                                .text_color(theme::text_muted()),
                        ),
                )
                .into_any_element()
        })
    }

    /// Says that answers in a library only try out its rules.
    pub(super) fn trial_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.is_library() && self.checklist.is_some()).then(|| {
            div()
                .debug_selector(|| "library-trial".to_owned())
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(
                    div()
                        .min_w_0()
                        .text_color(theme::text_muted())
                        .child(t!("library.trial").to_string()),
                )
                .child(
                    Button::new("library-trial-clear", t!("library.trial_clear").to_string())
                        .key_stop()
                        .size(ButtonSize::Small)
                        .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                            pane.clear_trial(window, cx);
                        })),
                )
                .into_any_element()
        })
    }

    fn clear_trial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(path)) = (self.project_folder(), self.checklist_path.clone()) else {
            return;
        };
        window.focus(&self.focus, cx);
        arke_project::forget_trial(&root);
        // What is typed but not saved goes too.
        self.drafts.clear();
        self.release_list_open(cx);
        self.checklist_path = None;
        self.checklist = None;
        self.pending_open = Some(path);
        self.reload(window, cx);
    }
}

fn fact(id: &'static str, label: impl Into<SharedString>, value: &str) -> AnyElement {
    div()
        .flex()
        .gap(theme::s_8())
        .child(
            div()
                .flex_none()
                .w(theme::scaled_px(130.))
                .text_color(theme::text_muted())
                .child(label.into()),
        )
        .child(
            div()
                .debug_selector(move || id.to_owned())
                .min_w_0()
                .child(value.to_owned()),
        )
        .into_any_element()
}

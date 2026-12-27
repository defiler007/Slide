// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Settings > General > Settings data > Backup: export settings to `.json` for another machine, or
//! import a backup.
//!
//! - Exports go to Downloads under a unique name and can be revealed in Arke afterwards.
//! - Import with Browse (the Windows "Open" dialog, run in its own process so its shell
//!   extensions never load into Arke, see `platform/src/windows/picker.rs`), by pasting a path and pressing
//!   Enter, or via the `.json` context menu entry. The previous settings are kept so the import
//!   can be undone.
//! - No save dialog: exports go to Downloads under a unique name.
//! - File I/O runs on background threads; the UI thread only gets the result.
//! - The same section picker gates every route. File tags and their paths are opt-in.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, MouseDownEvent, SharedString,
    Window, div, prelude::*, relative, svg,
};
use rust_i18n::t;

use super::rows::{readable, row_desc};
use super::{Browse, SettingsEvent, SettingsPanel};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, CheckState, Checkbox, Dialog, DialogButtons, DialogWidth};
use crate::settings::backup::{Backup, Section, Selection};
use crate::settings::{BackupError, SettingsStore};
use crate::shell::{KnownFolder, PlaceKind};
use crate::slide_tags::TagStore;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::Workspace;

/// What the last backup action did, shown in the card.
pub(super) enum BackupNote {
    Exported(PathBuf),
    /// Imported file name, the settings from before the import, for undo, and what the file would
    /// have Arke run that isn't here: only shown until the user adds it.
    Imported {
        name: String,
        before: Box<Backup>,
        selected: Selection,
    },
    Undone,
    Failed(String),
}

pub(super) struct BackupAsk {
    /// None when exporting. Hold the checked file, not its path: it may change before confirmation.
    import: Option<(String, Box<Backup>)>,
    available: Selection,
    selected: Selection,
    focus: FocusHandle,
    needs_focus: bool,
}

impl Workspace {
    /// Exports to Downloads, falling back to the user profile folder.
    pub(super) fn export_settings(&mut self, selected: Selection, cx: &mut Context<Self>) {
        let Some(panel) = self
            .pages
            .settings
            .as_ref()
            .map(|page| page.panel.downgrade())
        else {
            return;
        };
        let explorer = self.active_view().read(cx);
        let places = Arc::clone(&explorer.places);
        let shell = Arc::clone(&explorer.services.shell);
        let folder = places
            .iter()
            .find(|p| matches!(p.kind, PlaceKind::Folder(KnownFolder::Downloads)))
            .or_else(|| {
                places
                    .iter()
                    .find(|p| matches!(p.kind, PlaceKind::Folder(KnownFolder::Profile)))
            })
            .map(|p| p.path.clone());
        let Some(folder) = folder else {
            let _ = panel.update(cx, |panel, cx| {
                panel.set_backup_note(BackupNote::Failed(t!("backup.no_folder").into_owned()), cx);
            });
            return;
        };
        let settings = SettingsStore::global(cx).read(cx).settings.clone();
        let tags = if selected.contains(&Section::Tags) {
            TagStore::global(cx).read(cx).snapshot()
        } else {
            None
        };
        let (tx, rx) = flume::bounded::<Result<PathBuf, BackupError>>(1);
        crate::explorer::spawn_thread("settings-export", move || {
            let result = (|| {
                let bytes =
                    crate::settings::backup::export_json(&settings, &selected, tags.as_ref())?;
                let stem = match shell.local_parts(std::time::SystemTime::now()) {
                    Some([y, m, d, ..]) => t!(
                        "backup.file_stem_dated",
                        date = format!("{y}-{m:02}-{d:02}")
                    )
                    .into_owned(),
                    None => t!("backup.file_stem").into_owned(),
                };
                let name =
                    arke_core::path::unique_file_name(&stem, "json", |n| folder.join(n).exists());
                let path = folder.join(name);
                std::fs::write(&path, bytes).map_err(|source| BackupError::Write {
                    path: path.clone(),
                    source,
                })?;
                Ok(path)
            })();
            let _ = tx.send(result);
        });
        cx.spawn(async move |_, cx| {
            let result = rx.recv_async().await.unwrap_or(Err(BackupError::NotReady));
            let _ = panel.update(cx, |panel, cx| {
                let note = match result {
                    Ok(path) => BackupNote::Exported(path),
                    Err(e) => {
                        BackupNote::Failed(t!("backup.export_failed", error = e).into_owned())
                    }
                };
                panel.set_backup_note(note, cx);
            });
        })
        .detach();
    }

    /// Context menu on a `.json`: open Settings > General and offer the file's sections.
    pub(in crate::workspace) fn import_settings_from_menu(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(&super::OpenSettings, window, cx);
        if let Some(page) = &self.pages.settings {
            page.panel.update(cx, |panel, cx| {
                panel.show_category(super::GENERAL, cx);
                panel.expanded.insert("backup");
                panel.read_backup(path, cx);
            });
        }
    }
}

/// Swap tags first: a store still loading must not cause a partial import. Settings updates
/// are infallible and both stores notify their observers after this UI turn.
fn exchange(backup: &mut Backup, selected: &Selection, cx: &mut App) -> Result<(), BackupError> {
    if selected.contains(&Section::Tags) {
        let tags = backup.tags.as_mut().ok_or(BackupError::InvalidTags)?;
        if !TagStore::global(cx).update(cx, |store, cx| store.exchange(tags, cx)) {
            return Err(BackupError::NotReady);
        }
    }
    SettingsStore::global(cx).update(cx, |store, cx| {
        store.update(|settings| backup.exchange_settings(settings, selected), cx);
    });
    Ok(())
}

impl SettingsPanel {
    pub(super) fn ask_export(&mut self, cx: &mut Context<Self>) {
        if self.backup_busy || self.backup_ask.is_some() {
            return;
        }
        let available = Section::for_export(&SettingsStore::global(cx).read(cx).settings);
        self.ask_backup(None, available, cx);
    }

    /// Validate off the UI thread. Closing the panel while reading discards the request.
    pub(super) fn read_backup(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.backup_busy || self.backup_ask.is_some() {
            return;
        }
        self.backup_busy = true;
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("settings-import", move || {
            let result = std::fs::read(&path)
                .map_err(|source| match source.kind() {
                    std::io::ErrorKind::NotFound => BackupError::Missing { path: path.clone() },
                    _ => BackupError::Read {
                        path: path.clone(),
                        source,
                    },
                })
                .and_then(|bytes| Backup::parse(&bytes).map(Box::new));
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            let result = rx.recv_async().await.unwrap_or(Err(BackupError::NotReady));
            let _ = this.update(cx, |this, cx| {
                this.backup_busy = false;
                match result {
                    Ok(backup) => {
                        let available = backup.available();
                        this.ask_backup(Some((name, backup)), available, cx);
                    }
                    Err(error) => this.set_backup_note(
                        BackupNote::Failed(
                            t!("backup.import_failed", name = name, error = error).into_owned(),
                        ),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    fn ask_backup(
        &mut self,
        import: Option<(String, Box<Backup>)>,
        available: Selection,
        cx: &mut Context<Self>,
    ) {
        self.close_dropdown(cx);
        let mut selected = available.clone();
        selected.retain(|s| {
            !matches!(
                s,
                Section::Tags
                    | Section::Other
                    | Section::Programs
                    | Section::Network
                    | Section::Integration
            )
        });
        self.backup_ask = Some(BackupAsk {
            import,
            available,
            selected,
            focus: cx.focus_handle(),
            needs_focus: true,
        });
        cx.notify();
    }

    pub(super) fn cancel_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.backup_ask = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn confirm_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .backup_ask
            .as_ref()
            .is_none_or(|ask| ask.selected.is_empty())
        {
            return;
        }
        let Some(BackupAsk {
            import, selected, ..
        }) = self.backup_ask.take()
        else {
            return;
        };
        window.focus(&self.focus, cx);
        if let Some((name, mut before)) = import {
            if !selected.contains(&Section::Tags) {
                before.tags = None;
            }
            let note = match exchange(&mut before, &selected, cx) {
                Ok(()) => BackupNote::Imported {
                    name,
                    before,
                    selected,
                },
                Err(error) => BackupNote::Failed(
                    t!("backup.import_failed", name = name, error = error).into_owned(),
                ),
            };
            self.set_backup_note(note, cx);
        } else {
            self.backup_busy = true;
            cx.emit(SettingsEvent::Export(selected));
            cx.notify();
        }
    }

    fn undo_import(&mut self, cx: &mut Context<Self>) {
        if self.backup_busy {
            return;
        }
        let Some(BackupNote::Imported {
            mut before,
            selected,
            ..
        }) = self.backup.take()
        else {
            return;
        };
        let note = match exchange(&mut before, &selected, cx) {
            Ok(()) => BackupNote::Undone,
            Err(error) => BackupNote::Failed(error.to_string()),
        };
        self.set_backup_note(note, cx);
    }

    fn set_backup_note(&mut self, note: BackupNote, cx: &mut Context<Self>) {
        self.backup_busy = false;
        self.backup = Some(note);
        self.expanded.insert("backup");
        cx.notify();
    }

    /// Import path field. Enter imports (quotes from Explorer's "Copy as path" are stripped), Esc cancels.
    pub(super) fn on_import_input(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *event == InputEvent::Changed {
            return;
        }
        if *event == InputEvent::Confirm {
            let text = input.read(cx).committed_text();
            let text = text.trim().trim_matches('"').trim().to_string();
            if !text.is_empty() {
                input.update(cx, |input, cx| input.set_text("", cx));
                self.read_backup(PathBuf::from(text), cx);
            }
        }
        window.focus(&self.focus, cx);
    }
}

fn section_label(section: Section) -> Cow<'static, str> {
    match section {
        Section::General => t!("settings.page_general"),
        Section::Appearance => t!("settings.appearance"),
        Section::Browsing => t!("settings.page_browsing"),
        Section::Tabs => t!("settings.page_tabs_windows"),
        Section::Sidebar => t!("settings.page_sidebar_home"),
        Section::Operations => t!("settings.page_file_ops"),
        Section::Search => t!("settings.search"),
        Section::Menus => t!("settings.context_menu"),
        Section::Shortcuts => t!("settings.shortcuts"),
        Section::Favorites => t!("sidebar.favorites"),
        Section::Network => t!("sidebar.network"),
        Section::Programs => t!("settings.group_programs"),
        Section::Integration => t!("settings.page_integration"),
        Section::Other => t!("backup.other"),
        Section::Tags => t!("backup.tags"),
    }
}

impl SettingsPanel {
    pub(super) fn backup_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ask = self.backup_ask.as_mut()?;
        if std::mem::take(&mut ask.needs_focus) {
            window.focus(&ask.focus, cx);
        }
        let (title, message) = match &ask.import {
            Some((name, _)) => (
                t!("backup.import_title"),
                t!("backup.choose_import", name = name),
            ),
            None => (t!("backup.export_title"), t!("backup.choose_export")),
        };
        let all = if ask.selected.is_empty() {
            CheckState::Unchecked
        } else if ask.selected == ask.available {
            CheckState::Checked
        } else {
            CheckState::Mixed
        };
        let panel = cx.weak_entity();
        let choices = div()
            .id("backup-sections")
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .children(ask.available.iter().copied().map(|section| {
                let panel = panel.clone();
                let wide = matches!(section, Section::Tags | Section::Other);
                Checkbox::new(
                    ("backup-section", section as usize),
                    section_label(section).into_owned(),
                    ask.selected.contains(&section),
                )
                .w(relative(if wide { 1. } else { 0.5 }))
                .px(theme::s_4())
                .py(theme::s_6())
                .key_stop()
                .on_toggle(move |on, _, cx| {
                    let _ = panel.update(cx, |this, cx| {
                        if let Some(ask) = &mut this.backup_ask {
                            if on {
                                ask.selected.insert(section);
                            } else {
                                ask.selected.remove(&section);
                            }
                            cx.notify();
                        }
                    });
                })
            }));
        let dialog = Dialog::new("backup-dialog", title.clone().into_owned())
            .width(DialogWidth::Form)
            .max_h_full()
            .message(message.into_owned())
            .focus_scope(&ask.focus)
            .on_dismiss(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.cancel_backup(window, cx);
            }))
            .child(
                Checkbox::new("backup-all", t!("checks.select_all").into_owned(), all)
                    .key_stop()
                    .px(theme::s_4())
                    .on_toggle(move |on, _, cx| {
                        let _ = panel.update(cx, |this, cx| {
                            if let Some(ask) = &mut this.backup_ask {
                                if on {
                                    ask.selected.clone_from(&ask.available);
                                } else {
                                    ask.selected.clear();
                                }
                                cx.notify();
                            }
                        });
                    }),
            )
            .child(choices)
            .buttons(DialogButtons::new(
                Button::new("backup-cancel", t!("confirm.cancel").into_owned()).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.cancel_backup(window, cx);
                    }),
                ),
                Button::new("backup-confirm", title.into_owned())
                    .disabled(ask.selected.is_empty())
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.confirm_backup(window, cx);
                    })),
            ));
        Some(dialog.into_any_element())
    }
}

/// Summary text on the right side of the card.
pub(super) fn backup_summary() -> AnyElement {
    div()
        .text_size(theme::fs_12())
        .text_color(theme::text_muted())
        .child(t!("backup.summary").to_string())
        .into_any_element()
}

/// Expanded card content: export, import and result.
pub(super) fn backup_body(
    note: Option<&BackupNote>,
    input: &Entity<TextInput>,
    window: &Window,
    cx: &mut Context<SettingsPanel>,
) -> AnyElement {
    let field = crate::components::field(input, window, cx)
        .flex_1()
        .min_w_0();
    div()
        .flex()
        .flex_col()
        .gap(theme::s_12())
        .child(section(
            t!("backup.export_title"),
            t!("backup.export_desc"),
            button(
                "backup-export",
                t!("backup.export"),
                true,
                cx.listener(|this, _: &ClickEvent, _, cx| this.ask_export(cx)),
            ),
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme::s_6())
                .child(section_text(
                    t!("backup.import_title"),
                    t!("backup.import_desc"),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s_8())
                        .child(field)
                        .child(button(
                            "backup-browse",
                            t!("settings.browse"),
                            false,
                            cx.listener(|_, _: &ClickEvent, _, cx| {
                                cx.emit(SettingsEvent::Browse(Browse::ImportSettings));
                            }),
                        )),
                ),
        )
        .children(note.map(|note| note_line(note, cx)))
        .into_any_element()
}

fn section(title: Cow<'static, str>, desc: Cow<'static, str>, control: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(theme::s_12())
        .child(div().flex_1().min_w_0().child(section_text(title, desc)))
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn section_text(title: Cow<'static, str>, desc: Cow<'static, str>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::s_2())
        .child(
            div()
                .text_size(theme::fs_14())
                .child(readable(title.into_owned())),
        )
        .child(row_desc(desc))
        .into_any_element()
}

fn button(
    id: &'static str,
    label: Cow<'static, str>,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    use crate::components::ButtonVariant;
    Button::new(id, label)
        .variant(if primary {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Standard
        })
        .key_stop()
        .on_click(on_click)
        .into_any_element()
}

/// Result line: what happened, plus follow-up actions (reveal, undo).
fn note_line(note: &BackupNote, cx: &mut Context<SettingsPanel>) -> AnyElement {
    // A failure interrupts the screen reader; the rest wait their turn.
    let role = if matches!(note, BackupNote::Failed(_)) {
        gpui::Role::Alert
    } else {
        gpui::Role::Status
    };
    let (icon, color, text, action): (Icon, gpui::Rgba, String, Option<AnyElement>) = match note {
        BackupNote::Exported(path) => {
            let path = path.clone();
            (
                Icon::Check,
                theme::signal(),
                t!("backup.exported", path = path.display().to_string()).into_owned(),
                Some(button(
                    "backup-reveal",
                    t!("backup.reveal"),
                    false,
                    cx.listener(move |_, _: &ClickEvent, _, cx| {
                        cx.emit(SettingsEvent::Reveal(path.clone()));
                    }),
                )),
            )
        }
        BackupNote::Imported { name, .. } => (
            Icon::Check,
            theme::signal(),
            t!("backup.imported", name = name).into_owned(),
            Some(button(
                "backup-undo",
                t!("backup.undo"),
                false,
                cx.listener(|this, _: &ClickEvent, _, cx| this.undo_import(cx)),
            )),
        ),
        BackupNote::Undone => (
            Icon::Restore,
            theme::text_muted(),
            t!("backup.undone").into_owned(),
            None,
        ),
        BackupNote::Failed(why) => (Icon::Close, theme::danger(), why.clone(), None),
    };
    let text = SharedString::from(text);
    div()
        .id("backup-note")
        // Read out as it appears: a screen reader hears how the export or import went.
        .a11y_live(role, text.clone())
        .px(theme::s_12())
        .py(theme::s_8())
        .flex()
        .items_center()
        .gap(theme::s_8())
        .rounded(theme::r_8())
        .bg(theme::wash())
        .child(
            svg()
                .path(icon.path())
                .flex_none()
                .size(theme::icon_sm())
                .text_color(color),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme::fs_12())
                .child(text),
        )
        .children(action)
        .min_h(crate::theme::scaled_px(36.))
        .into_any_element()
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Slide projects stay off the ordinary listing path.

use std::sync::Arc;

use arke_core::file_look::Look;
use arke_core::filetype::kind_for_extension;
use arke_core::fs::{Fs, RealFs};
use gpui::{ExternalPaths, FileDropEvent};

use super::*;
use crate::explorer::Services;

/// The code of the project page.
const SOURCE: &str = concat!(
    include_str!("../workspace/project.rs"),
    include_str!("../workspace/project/rules.rs"),
    include_str!("../workspace/project/search_panel.rs"),
);

#[test]
fn ordinary_files_keep_their_look() {
    let txt = Look::of(kind_for_extension("txt"), "txt");
    let pdf = Look::of(kind_for_extension("pdf"), "pdf");
    assert_ne!(txt, pdf);
    let slide = Look::of(kind_for_extension("slide"), "slide");
    let list = Look::of(kind_for_extension("list"), "list");
    assert_ne!(slide, list);
    assert_eq!(slide.art, arke_core::file_look::Art::Slide);
    assert_eq!(list.art, arke_core::file_look::Art::Checklist);
    assert_ne!(slide.art, pdf.art);
    assert_eq!(
        Look::of(kind_for_extension("slidelib"), "slidelib").art,
        arke_core::file_look::Art::SlideLib
    );
    assert_eq!(
        Look::of_name(kind_for_extension("json"), "settings.json").art,
        arke_core::file_look::Art::SlideSettings
    );
    assert_eq!(
        Look::of_name(kind_for_extension("json"), "session.json").art,
        arke_core::file_look::Art::SlideSettings
    );
    assert_eq!(
        Look::of_name(kind_for_extension("json"), "folder_views.json").art,
        arke_core::file_look::Art::SlideSettings
    );
    assert_eq!(
        Look::of_name(kind_for_extension("json"), "data.json").art,
        Look::of(kind_for_extension("json"), "json").art
    );
    assert_eq!(
        Look::of(kind_for_extension("slidetemplate"), "slidetemplate").art,
        arke_core::file_look::Art::SlideTemplate
    );
    assert_eq!(
        Look::of(kind_for_extension("slidearchive"), "slidearchive").art,
        arke_core::file_look::Art::SlideArchive
    );
}

#[test]
fn listing_code_does_not_open_projects() {
    let listing = include_str!("../explorer.rs");
    assert!(
        !listing.contains("arke_project"),
        "folder listing must not depend on Slide projects"
    );
}

#[test]
fn opening_a_project_does_not_scan_on_the_ui_thread() {
    let open = SOURCE;
    let start = open
        .find("pub(crate) fn opens_in_place")
        .expect("opens_in_place");
    let rest = &open[start..];
    let end = rest.find("\n}\n").expect("opens_in_place body") + 2;
    let body = &rest[..end];
    assert!(
        !body.contains("find_project_root"),
        "opens_in_place must not touch the disk"
    );
}

#[test]
fn checklist_history_starts_collapsed_at_the_bottom() {
    let src = SOURCE;
    assert!(
        src.contains("history_open: false"),
        "a checklist opens with the history log collapsed"
    );
    let body = src.find("id(\"project-body\")").expect("project body");
    let footer = src.rfind(".children(below)").expect("history footer");
    assert!(
        footer > body,
        "the history footer sits after the scrolling checklist body"
    );
    assert!(
        src.contains(".then(|| self.history_footer"),
        "the history log belongs on an open checklist"
    );
}

#[test]
fn project_tab_title_and_open_list_guard_are_wired() {
    let src = SOURCE;
    assert!(src.contains("project.tab_title"));
    assert!(src.contains("project.open_list_move"));
    assert!(src.contains("project.open_list_copy"));
    assert!(src.contains("holds_open_list"));
    assert!(src.contains("copy_default"));
    assert!(src.contains("stamp_new_files"));
}

#[test]
fn project_tree_opens_files_and_closes_the_checklist() {
    let src = SOURCE;
    assert!(src.contains("fn on_tree_click"));
    assert!(src.contains("clicks >= 2"));
    assert!(src.contains("close_checklist"));
    assert!(src.contains("rename_box"));
    assert!(src.contains("project.list_open"));
    assert!(src.contains("DropPlace::folder"));
    assert!(src.contains("place_step"));
    assert!(src.contains("selected_steps.insert"));
    assert!(src.contains("scan_documents"));
    assert!(src.contains("project.status_altered"));
    assert!(src.contains("rename_token"));
    assert!(src.contains("project-up"));
    assert!(src.contains("go_up_from_project"));
    assert!(src.contains("Icon::ArrowUp"));
    assert!(src.contains("project.step_complete"));
    assert!(src.contains("fill_last_saved_by"));
    assert!(src.contains("refresh_integrity"));
    assert!(src.contains("no_spring"));
    assert!(src.contains("op.hash"));
    assert!(src.contains("set_checklist_title"));
    assert!(src.contains("FW_STRONG"));
    assert!(src.contains("scan_documents"));
    assert!(src.contains("project_change_matters"));
    assert!(src.contains("schedule_listing_refresh"));
    assert!(src.contains("reload_and_check"));
    assert!(src.contains("ExplorerEvent::Arrived"));
    assert!(src.contains("follow_moved"));
    assert!(src.contains("Dragging inside the project moves; Ctrl copies."));
    assert!(src.contains("refresh_projects_touching"));
    assert!(src.contains("follow_project_folders"));
    assert!(src.contains("selected.as_deref() == Some(path)"));
    assert!(src.contains("sort_by_column"));
    assert!(src.contains("finish_column_drag"));
    assert!(src.contains("reset_tree_layout"));
    assert!(src.contains("confirm_recycle"));
    assert!(src.contains("op.recycle"));
    assert!(src.contains("undo_delete"));
    assert!(src.contains("project.detail_client"));
    assert!(src.contains("project.preview_open_users"));
    assert!(src.contains("Icon::Rule"));
    assert!(src.contains("Icon::RuleTarget"));
    assert!(src.contains("project.steps_rules"));
    assert!(src.contains("open_rule_edit"));
    assert!(src.contains("apply_tree_layout"));
    assert!(src.contains("project.step_visibility"));
    assert!(src.contains("col-reset"));
    assert!(src.contains("column_resize_handle"));
    assert!(src.contains("project.col_tags"));
    assert!(src.contains("open_tag_dialog"));
    assert!(src.contains("drop_hidden"));
    assert!(src.contains("present_project_file"));
    assert!(src.contains("project-file-preview"));
    assert!(src.contains("Icon::EyeOff"));
    assert!(src.contains("project.step_hidden_by"));
    assert!(src.contains("Icon::ViewList"));
    assert!(src.contains("note_project_open"));
    assert!(src.contains("menu.open_in_new_tab"));
    assert!(src.contains("FileLaunch::NewTab"));
    assert!(src.contains("project_opens_inside"));
    assert!(src.contains("list_label"));
    assert!(src.contains("remember_project_opener"));
    assert!(src.contains("may_sign_roles"));
    assert!(src.contains("may_sign_as"));
    assert!(src.contains("rule_frame"));
    assert!(src.contains("grown_project_field"));
    assert!(src.contains("place_group"));
    assert!(src.contains("close_settings"));
    assert!(src.contains("project.menu_add"));
    assert!(src.contains("finish_group_drag"));
    assert!(src.contains("select_step_range"));
    assert!(src.contains("step_marks"));
    assert!(src.contains("select_all_steps"));
    assert!(src.contains("tag_editor.emoji"));
    assert!(src.contains("blend_sign_colors"));
    assert!(src.contains("toggle_folder"));
    assert!(src.contains("move_tree_selection"));
    assert!(src.contains("track_scroll"));
    assert!(src.contains("place_item"));
    assert!(src.contains("tree_band"));
    assert!(src.contains("render_project_drop_menu"));
    assert!(src.contains("\"manual\""));
    assert!(src.contains("after_listing_change"));
    assert!(src.contains("reload_applied"));
    assert!(!src.contains("project-tree-reset"));

    let dnd = include_str!("../explorer/dnd.rs");
    assert!(
        dnd.contains("place.decide(&drag, window, cx)"),
        "a drop uses the place decision, including copy-by-default"
    );
}

#[test]
fn project_tags_groups_and_sign_off_settings_are_wired() {
    let src = SOURCE;
    assert!(src.contains("tag_editor.more"));
    assert!(src.contains("settings.selection_picker"));
    assert!(src.contains("TagPage::Gallery"));
    assert!(src.contains("TagPage::Color"));
    assert!(src.contains("TagTarget::Group"));
    assert!(src.contains("group-menu-tags"));
    assert!(src.contains("group-menu-rules"));
    assert!(src.contains("set_group_tags"));
    assert!(src.contains("set_group_rules"));
    assert!(src.contains("SetupTab::Roles"));
    assert!(src.contains("system_icons"));
    assert!(src.contains("add_sign_role"));
    assert!(src.contains("group-drop-line"));
    assert!(src.contains("Icon::Signature"));
    assert!(src.contains("BASIC_COLORS"));
    assert!(src.contains("project_recent_colors"));
    assert!(src.contains("sign_theme_colors"));
    assert!(src.contains("sign_basic_colors"));
    assert!(src.contains("sign_recent_colors"));
    assert!(src.contains("icon_element"));
    assert!(src.contains("setup_scroll"));
    assert!(!src.contains("bar-sign-rules"));
    let settings = include_str!("../workspace/settings_panel/registry.rs");
    assert!(!settings.contains("ProjectsSign"));
    assert!(!settings.contains("project_sign_admin"));
    assert!(src.contains("col-size"));
    assert!(src.contains("col-modified"));
    assert!(src.contains("tree_submenu_origin"));
    assert!(src.contains("tree_submenu_host"));
    assert!(src.contains("render_tree_flyout"));
    assert!(src.contains("fitted_column_width"));
    assert!(src.contains("fit_columns_into_tree"));
    assert!(src.contains("fit_shown_columns"));
    assert!(src.contains("refit_columns_to_tree"));
    assert!(src.contains("fit_column_to_contents"));
    assert!(src.contains("check_beside_icon"));
    assert!(src.contains("tree_row_look"));
    assert!(src.contains("is_group_path(path)"));
    assert!(src.contains("kind_icon"));
    assert!(src.contains("system_folder"));
    assert!(src.contains("group.no_extension"));
    assert!(src.contains("fit_content_columns"));
    assert!(src.contains("col-group-by"));
    assert!(src.contains("project-col-drop-line"));
    assert!(src.contains("clamp(MIN_COLUMN_WIDTH, 480.)"));
    assert!(src.contains("max_w(theme::scaled_px(width))"));
    assert!(src.contains("right(px(-7.))"));
    assert!(src.contains(".pl(indent)"));
    assert!(src.contains("column_user_sized"));
    assert!(src.contains("justify_center"));
    assert!(src.contains("menu.group_by"));
    assert!(src.contains("project.text_answer"));
    assert!(src.contains("press_step_back"));
    assert!(src.contains("editing_text"));
    assert!(src.contains("refresh_open_checklist"));
    assert!(src.contains("same_checklist_fields"));
    let input = include_str!("../../../ui/src/text_input.rs");
    assert!(input.contains("window.prevent_default();"));
    assert!(input.contains("cx.stop_propagation();"));
    assert!(src.contains("tree_width_limit"));
    assert!(src.contains("project-tree-pane"));
    assert!(src.contains("tree_pane_measure"));
    assert!(src.contains("roles.join(\", \")"));
    assert!(src.contains("project.col_size"));
    assert!(src.contains("project.col_modified"));
    let keys = include_str!("../workspace/sidebar_keys.rs");
    let shortcuts = include_str!("../commands.rs");
    assert!(shortcuts.contains("ProjectPage"));
    assert!(shortcuts.contains("PdfPage"));
    assert!(keys.contains("keynav::next"));
    let nav = include_str!("../workspace/nav.rs");
    assert!(nav.contains("holds_project_file_tab"));
    assert!(src.contains("size_project_preview"));
    let preview = include_str!("../explorer/preview.rs");
    assert!(preview.contains("props.fill = true"));
    let pane = include_str!("../explorer/preview/pane.rs");
    assert!(pane.contains("preview_fill"));
    let explorer = include_str!("../explorer.rs");
    assert!(explorer.contains("hold_back"));
    let navigation = include_str!("../explorer/navigation.rs");
    assert!(navigation.contains("self.on_pdf()"));
    let tabs = include_str!("../workspace/tabs.rs");
    assert!(tabs.contains("from_project"));
    let session = include_str!("../workspace/session_save.rs");
    assert!(session.contains("saved_project"));
    assert!(session.contains("saved_project_checklist"));
    assert!(src.contains("restore_open_checklist"));
    assert!(src.contains("scroll_tree_to"));
    assert!(src.contains("pending_open"));
    assert!(src.contains("rename_starting"));
    let store = include_str!("../../../project/src/store.rs");
    assert!(store.contains("fn lock_checklist"));
}

pub(super) fn project_actor() -> arke_project::Actor {
    arke_project::Actor {
        account: arke_project::account_name(),
        name: "Maria".into(),
        initials: "MA".into(),
    }
}

pub(super) fn ready_project(parent: &Path, name: &str) -> arke_project::OpenProject {
    let actor = project_actor();
    let project = arke_project::create_project(parent, name, &actor).unwrap();
    arke_project::save_setup(
        &project.root,
        &actor,
        arke_project::ProjectPolicies::default(),
    )
    .unwrap();
    project
}

pub(super) type Opened<'a> = (
    Entity<Workspace>,
    Entity<crate::explorer::Explorer>,
    Arc<FakeShell>,
    &'a mut VisualTestContext,
);

pub(super) fn open_ready_project<'a>(
    cx: &'a mut TestAppContext,
    parent: &Path,
    project: &arke_project::OpenProject,
) -> Opened<'a> {
    let opened = open_parent(cx, parent, Arc::new(RealFs));
    let slide = project.root.join(format!("{}.slide", project.file.name));
    opened.0.update_in(opened.3, |ws, window, cx| {
        ws.open_project_tab(0, slide, window, cx);
    });
    wait_for_row(opened.3, "project-row-Planning");
    opened
}

/// The settings of a new project that were closed stay away while its checklists are used.
#[gpui::test]
fn closed_setup_does_not_come_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = arke_project::create_project(dir.path(), "New", &project_actor()).unwrap();
    let (ws, _view, _shell, cx) = open_parent(cx, dir.path(), Arc::new(RealFs));
    let slide = project.root.join("New.slide");
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, slide, window, cx);
    });
    wait_for_row(cx, "project-setup-close");
    assert!(cx.debug_bounds("setup-welcome").is_some());
    press_drawn(cx, "project-setup-close".into());
    wait_for_row(cx, "project-row-Planning");
    // Its folders are watched by then.
    let_refresh(cx);
    let me = project_actor();
    let docs = arke_project::docs_dir(&project.root);
    arke_project::create_checklist(&project.root, &docs, "Later", &me).unwrap();
    wait_for_refresh(cx, "project-row-Later.list");
    assert!(cx.debug_bounds("project-setup-close").is_none());
}

/// A window on `parent`, with a shell that copies and moves real files.
pub(super) fn open_parent<'a>(
    cx: &'a mut TestAppContext,
    parent: &Path,
    fs: Arc<dyn Fs>,
) -> Opened<'a> {
    let shell = Arc::new(FakeShell::default());
    *shell.on_op.lock() = Some(Box::new(|op| match op {
        FileOp::Copy { sources, dest } => {
            for source in sources {
                let Some(name) = source.file_name() else {
                    continue;
                };
                let to = dest.join(name);
                if source.is_dir() {
                    let _ = copy_dir(source, &to);
                } else {
                    let _ = std::fs::copy(source, &to);
                }
            }
        }
        FileOp::Move { sources, dest } => {
            for source in sources {
                let Some(name) = source.file_name() else {
                    continue;
                };
                let _ = std::fs::rename(source, dest.join(name));
            }
        }
        _ => {}
    }));
    let services = Services {
        fs,
        shell: Arc::clone(&shell) as Arc<dyn crate::shell::Shell>,
        remotes: crate::remote_shell::test_remotes(),
    };
    let (ws, cx) = setup_workspace_services(cx, services, parent.to_path_buf());
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |settings| {
                    settings.project_user_name = "Maria".into();
                    settings.project_initials = "MA".into();
                },
                cx,
            );
        });
    });
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    let start = parent.to_str().expect("utf-8 path");
    wait_until(cx, &view, "load", loaded(start));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(900.)));
    (ws, view, shell, cx)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

pub(super) fn wait_for_row(cx: &mut VisualTestContext, selector: &'static str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if cx.debug_bounds(selector).is_some() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {selector}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn drop_on_project_tree(cx: &mut VisualTestContext, paths: &[&Path]) {
    let bounds = cx
        .debug_bounds("project-tree")
        .expect("project tree is drawn");
    let at = bounds.center();
    cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths(paths.iter().map(|p| p.to_path_buf()).collect()),
    });
    cx.simulate_event(FileDropEvent::Pending {
        position: at + gpui::point(gpui::px(1.), gpui::px(0.)),
    });
    cx.run_until_parked();
    cx.simulate_event(FileDropEvent::Submit {
        position: at + gpui::point(gpui::px(1.), gpui::px(0.)),
    });
    cx.run_until_parked();
}

#[gpui::test]
fn dropping_a_file_into_an_open_project_shows_in_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Drop In");
    let incoming = dir.path().join("notes.txt");
    std::fs::write(&incoming, b"field notes").unwrap();
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    drop_on_project_tree(cx, &[incoming.as_path()]);
    wait_shell_in(cx, "the drop", || !shell.ops().is_empty());
    let landed = arke_project::docs_dir(&project.root).join("notes.txt");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !landed.exists() && Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        landed.exists(),
        "the dropped file is copied into the project documents: ops={:?}",
        shell.ops()
    );
    wait_for_row(cx, "project-row-notes.txt");
}

#[gpui::test]
fn pasting_a_file_into_an_open_project_shows_in_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Paste In");
    let incoming = dir.path().join("memo.txt");
    std::fs::write(&incoming, b"memo").unwrap();
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    *shell.clipboard.lock() = Some((
        ClipboardFiles {
            paths: vec![incoming],
            cut: false,
        },
        1,
    ));
    cx.simulate_keystrokes("ctrl-v");
    let landed = arke_project::docs_dir(&project.root).join("memo.txt");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !landed.exists() && Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(landed.exists(), "paste copies into the project documents");
    wait_for_row(cx, "project-row-memo.txt");
}

#[gpui::test]
fn cutting_an_open_checklist_and_pasting_it_moves_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Move Open");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-Planning.list");
    click_drawn(cx, "project-row-Planning.list");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-x");
    let cut_deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < cut_deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    click_drawn(cx, "project-row-Fieldwork");
    cx.simulate_keystrokes("ctrl-v");
    let from = arke_project::docs_dir(&project.root)
        .join("Planning")
        .join("Planning.list");
    let to = arke_project::docs_dir(&project.root)
        .join("Fieldwork")
        .join("Planning.list");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !to.exists() && Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.run_until_parked();
    assert!(
        to.exists(),
        "an open checklist can be cut and pasted into another folder"
    );
    assert!(!from.exists(), "the open checklist left its old folder");
    wait_for_row(cx, "project-row-Planning.list");
}

/// The copy in the other project begins anew, so the original goes to the Recycle Bin, and a signed
/// one stays.
#[gpui::test]
fn what_is_cut_into_another_project_is_recycled(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let from = ready_project(dir.path(), "From");
    let to = ready_project(dir.path(), "To");
    let list = |project: &arke_project::OpenProject| {
        let docs = arke_project::docs_dir(&project.root);
        docs.join("Fieldwork").join("Planning.list")
    };
    let docs = arke_project::docs_dir(&from.root);
    std::fs::rename(docs.join("Planning").join("Planning.list"), list(&from)).unwrap();
    let sign = |on| {
        arke_project::set_sign_mark(&from.root, &list(&from), &project_actor(), "preparer", on)
            .unwrap();
    };
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &to);
    wait_for_row(cx, "project-row-Fieldwork");
    let paste = |cx: &mut VisualTestContext| {
        *shell.clipboard.lock() = Some((
            ClipboardFiles {
                paths: vec![list(&from)],
                cut: true,
            },
            1,
        ));
        click_drawn(cx, "project-row-Fieldwork");
        cx.simulate_keystrokes("ctrl-v");
    };
    sign(true);
    paste(cx);
    wait_for_row(cx, "project-error");
    assert!(!list(&to).exists(), "a signed checklist stays where it is");
    sign(false);
    paste(cx);
    let deadline = Instant::now() + Duration::from_secs(10);
    while shell.tracked_deletes.lock().is_empty() && Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(list(&to).exists());
    let deletes = shell.tracked_deletes.lock().clone();
    let recycled = FileOp::Delete {
        paths: vec![list(&from)],
        recycle: true,
    };
    assert_eq!(format!("{deletes:?}"), format!("{:?}", [recycled]));
}

#[gpui::test]
fn an_open_project_tab_is_kept_in_the_session(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Keep Open");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let slide = project.root.join(format!("{}.slide", project.file.name));
    ws.update(cx, |ws, cx| {
        let tabs = ws.session_snapshot(cx).tabs;
        assert!(
            tabs.iter().any(|tab| tab.project.as_ref() == Some(&slide)),
            "the project tab is saved with the session: {tabs:?}"
        );
    });
    wait_for_row(cx, "project-row-Planning.list");
    click_drawn(cx, "project-row-Planning.list");
    let list = arke_project::docs_dir(&project.root)
        .join("Planning")
        .join("Planning.list");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let saved = ws.update(cx, |ws, cx| {
            ws.session_snapshot(cx)
                .tabs
                .iter()
                .any(|tab| tab.project_checklist.as_ref() == Some(&list))
        });
        if saved {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the open checklist is saved with the session"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui::test]
fn sign_submenu_click_lands_on_the_drawn_row(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Sign Click");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-Planning.list");
    let row = cx
        .debug_bounds("project-row-Planning.list")
        .expect("Planning.list is drawn");
    cx.simulate_mouse_down(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    wait_for_row(cx, "project-menu-rename");
    click_drawn(cx, "project-menu-rename");
    wait_for_row(cx, "place-rename-box");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    let row = cx
        .debug_bounds("project-row-Planning.list")
        .expect("Planning.list is drawn");
    cx.simulate_mouse_down(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    wait_for_row(cx, "project-menu-sign");
    let sign = cx
        .debug_bounds("project-menu-sign")
        .expect("Sign off is drawn");
    cx.simulate_mouse_move(sign.center(), None, gpui::Modifiers::none());
    cx.run_until_parked();
    wait_for_row(cx, "project-menu-sign-preparer");
    let preparer = cx
        .debug_bounds("project-menu-sign-preparer")
        .expect("Sign off as preparer is drawn");
    cx.simulate_mouse_move(preparer.center(), None, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_click(preparer.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        cx.run_until_parked();
        if !arke_project::load_signoffs(&project.root).is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "clicking the drawn Sign off as preparer row signs the file"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn dragging_the_project_tree_separator_resizes_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Tree Split");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-tree-split-handle");
    let tree = cx
        .debug_bounds("project-tree")
        .expect("project tree is drawn");
    let handle = cx
        .debug_bounds("project-tree-split-handle")
        .expect("tree separator is drawn");
    let start = handle.center();
    let to = gpui::point(start.x + gpui::px(80.), start.y);
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let after = cx
        .debug_bounds("project-tree")
        .expect("project tree stays drawn");
    assert!(
        after.size.width > tree.size.width + gpui::px(40.),
        "dragging the separator widens the tree: before={tree:?} handle={handle:?} after={after:?}"
    );
    let handle = cx
        .debug_bounds("project-tree-split-handle")
        .expect("tree separator stays drawn");
    let start = handle.center();
    let to = gpui::point(start.x - gpui::px(80.), start.y);
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let shrunk = cx
        .debug_bounds("project-tree")
        .expect("project tree stays drawn");
    assert!(
        shrunk.size.width < after.size.width - gpui::px(40.),
        "dragging the separator narrows the tree: after={after:?} shrunk={shrunk:?}"
    );
}

#[gpui::test]
fn dragging_a_project_tree_column_follows_the_pointer(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Column Drag");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-col-resize-name");
    let before = cx
        .debug_bounds("project-col-name")
        .expect("Name column is drawn");
    let handle = cx
        .debug_bounds("project-col-resize-name")
        .expect("Name resize handle is drawn");
    let start = handle.center();
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let mid = gpui::point(start.x - gpui::px(30.), start.y);
    cx.simulate_mouse_move(mid, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    cx.run_until_parked();
    let after_mid = cx
        .debug_bounds("project-col-name")
        .expect("Name column stays drawn");
    let end = gpui::point(start.x - gpui::px(60.), start.y);
    cx.simulate_mouse_move(end, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    cx.run_until_parked();
    let after_end = cx
        .debug_bounds("project-col-name")
        .expect("Name column stays drawn");
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let after_up = cx
        .debug_bounds("project-col-name")
        .expect("Name column stays drawn");
    assert!(
        after_mid.size.width < before.size.width - gpui::px(15.),
        "first drag narrows Name: before={before:?} mid={after_mid:?} handle={handle:?}"
    );
    assert!(
        after_end.size.width < after_mid.size.width - gpui::px(15.),
        "second drag keeps narrowing Name: mid={after_mid:?} end={after_end:?}"
    );
    assert!(
        (after_up.size.width - after_end.size.width).abs() <= gpui::px(2.),
        "Name keeps the dragged width after release: end={after_end:?} up={after_up:?}"
    );
}

#[gpui::test]
fn deep_project_rows_shrink_with_the_name_column_to_its_minimum(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Column Minimum");
    let deep = arke_project::docs_dir(&project.root)
        .join("one")
        .join("two");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("deep.txt"), b"deep").unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-cell-name-deep.txt");
    let start = cx
        .debug_bounds("project-col-resize-name")
        .expect("Name resize handle is drawn")
        .center();
    let left = cx
        .debug_bounds("project-col-name")
        .expect("Name column is drawn")
        .origin
        .x;
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    for width in [60., 30., 20., 12., 0.] {
        let at = gpui::point(left + gpui::px(width), start.y);
        cx.simulate_mouse_move(at, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        cx.run_until_parked();
        let header = cx
            .debug_bounds("project-col-name")
            .expect("Name column stays drawn");
        let cell = cx
            .debug_bounds("project-cell-name-deep.txt")
            .expect("the deep row stays drawn");
        assert!(
            (cell.size.width - header.size.width).abs() <= gpui::px(1.),
            "a deep row's Name cell is as wide as its header: header={header:?} cell={cell:?}"
        );
    }
    let end = gpui::point(left, start.y);
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn showing_a_project_tree_column_keeps_it_inside_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Column Fit");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-tree-header");
    let header = cx
        .debug_bounds("project-tree-header")
        .expect("project tree header is drawn");
    cx.simulate_mouse_down(
        header.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        header.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    wait_for_row(cx, "col-size");
    click_drawn(cx, "col-size");
    wait_for_row(cx, "project-col-size");
    let tree = cx
        .debug_bounds("project-tree")
        .expect("project tree stays drawn");
    let size = cx
        .debug_bounds("project-col-size")
        .expect("Size column is drawn");
    assert!(
        size.origin.x >= tree.origin.x
            && size.origin.x + size.size.width <= tree.origin.x + tree.size.width + gpui::px(1.),
        "Size stays inside the tree: tree={tree:?} size={size:?}"
    );
    let signed = cx
        .debug_bounds("project-col-signed")
        .expect("Signed off column stays drawn");
    assert!(
        signed.origin.x + signed.size.width <= tree.origin.x + tree.size.width + gpui::px(1.),
        "Signed off stays inside the tree: tree={tree:?} signed={signed:?}"
    );
}

#[test]
fn project_watch_ignores_bookkeeping_writes() {
    let root = Path::new(r"C:\work\Client");
    assert!(!crate::workspace::project::project_change_matters(
        root,
        &root.join(".slide-data").join("open").join("list.json")
    ));
    assert!(!crate::workspace::project::project_change_matters(
        root,
        &root.join(".slide-docs").join("Planning").join("note.tmp")
    ));
    assert!(crate::workspace::project::project_change_matters(
        root,
        &root
            .join(".slide-docs")
            .join("Planning")
            .join("Planning.list")
    ));
    assert!(crate::workspace::project::project_change_matters(
        root,
        &root.join(".slide-docs").join("Planning").join("sample.pdf")
    ));
}

#[test]
fn what_slide_keeps_of_a_project_is_followed_without_its_locks() {
    let root = Path::new("work").join("Client");
    let data = root.join(arke_project::DATA_DIR);
    let matters = |paths: &[PathBuf]| {
        let event = arke_core::fs::WatchEvent::Changed(paths.to_vec());
        crate::workspace::project::data_change_matters(&root, &event)
    };
    let settings = data.join("project.json");
    assert!(matters(&[data.join(".1.tmp"), settings.clone()]));
    assert!(!matters(&[data.join(".1.tmp")]));
    assert!(!matters(&[data
        .join(arke_project::LOCKS_DIR)
        .join("project.lock")]));
    assert!(!matters(&[data.join(arke_project::OPEN_DIR)]));
    assert!(!matters(&[data, root.join("Client.slide")]));
    assert!(matters(&[settings]));
}

#[gpui::test]
fn a_reload_during_a_column_drag_keeps_the_dragged_width(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Column Reload");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-col-resize-name");
    let start = cx
        .debug_bounds("project-col-resize-name")
        .expect("Name resize handle is drawn")
        .center();
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let at = gpui::point(start.x - gpui::px(60.), start.y);
    cx.simulate_mouse_move(at, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    cx.run_until_parked();
    let dragged = cx
        .debug_bounds("project-col-name")
        .expect("Name column stays drawn");

    // Another program adds a file: its row shows once the project has reloaded.
    std::fs::write(
        arke_project::docs_dir(&project.root).join("arrived.txt"),
        b"arrived",
    )
    .unwrap();
    // The clock is the test's: the refresh waits on it before it reloads.
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.debug_bounds("project-row-arrived.txt").is_none() {
        assert!(Instant::now() < deadline, "the project never reloaded");
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
    }
    let reloaded = cx
        .debug_bounds("project-col-name")
        .expect("Name column stays drawn");
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    let released = cx
        .debug_bounds("project-col-name")
        .expect("Name column stays drawn");
    assert!(
        (reloaded.size.width - dragged.size.width).abs() <= gpui::px(1.),
        "a reload leaves the column being dragged alone: dragged={dragged:?} reloaded={reloaded:?}"
    );
    assert!(
        (released.size.width - dragged.size.width).abs() <= gpui::px(1.),
        "the dragged width is kept on release: dragged={dragged:?} released={released:?}"
    );
}

#[gpui::test]
fn project_tree_columns_stop_at_20_px_and_status_starts_there(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Column Floor");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-col-resize-status");
    let floor = crate::theme::scaled_px(20.);
    let status = cx
        .debug_bounds("project-col-status")
        .expect("Status column is drawn");
    assert!(
        (status.size.width - floor).abs() <= gpui::px(1.),
        "Status opens 20 px wide: {status:?}"
    );
    // Right to left, so each handle is still where the tree shows it.
    for (column, handle) in [
        ("project-col-signed", "project-col-resize-signed"),
        ("project-col-tags", "project-col-resize-tags"),
        ("project-col-name", "project-col-resize-name"),
        ("project-col-status", "project-col-resize-status"),
    ] {
        let start = cx
            .debug_bounds(handle)
            .expect("resize handle is drawn")
            .center();
        let wide = gpui::point(start.x + gpui::px(15.), start.y);
        let end = gpui::point(start.x - gpui::px(500.), start.y);
        cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(wide, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        cx.run_until_parked();
        let widened = cx.debug_bounds(column).expect("column stays drawn");
        assert!(
            widened.size.width > floor + gpui::px(5.),
            "{column} follows the drag: {widened:?}"
        );
        cx.simulate_mouse_move(end, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        let narrow = cx.debug_bounds(column).expect("column stays drawn");
        assert!(
            (narrow.size.width - floor).abs() <= gpui::px(1.),
            "{column} stops at 20 px: {narrow:?}"
        );
    }
}

#[gpui::test]
fn hand_set_project_column_widths_are_there_after_reopening(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Column Memory");
    let later = ready_project(dir.path(), "Opened Later");
    std::fs::write(
        arke_project::docs_dir(&later.root).join("later.txt"),
        b"later",
    )
    .unwrap();
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-col-resize-signed");
    let columns = [
        ("project-col-signed", "project-col-resize-signed", -40.),
        ("project-col-tags", "project-col-resize-tags", 90.),
        ("project-col-name", "project-col-resize-name", 200.),
        ("project-col-status", "project-col-resize-status", 25.),
    ];
    for (_, handle, by) in columns {
        let start = cx
            .debug_bounds(handle)
            .expect("resize handle is drawn")
            .center();
        let end = gpui::point(start.x + gpui::px(by), start.y);
        cx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(end, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
    }
    let set = columns.map(|(column, _, _)| {
        cx.debug_bounds(column)
            .expect("column stays drawn")
            .size
            .width
    });

    // A new tab starts from the saved settings alone, as Slide does when it starts.
    let slide = later.root.join(format!("{}.slide", later.file.name));
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, slide, window, cx);
    });
    wait_for_row(cx, "project-row-later.txt");
    for ((column, _, _), set) in columns.into_iter().zip(set) {
        let now = cx.debug_bounds(column).expect("column is drawn").size.width;
        assert!(
            (now - set).abs() <= gpui::px(1.),
            "{column} keeps the width set by hand: set={set:?} now={now:?}"
        );
    }
}

#[gpui::test]
fn project_tree_children_are_indented_under_their_folder(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Tree Indent");
    let docs = arke_project::docs_dir(&project.root);
    std::fs::create_dir_all(docs.join("outer").join("inner")).unwrap();
    std::fs::write(docs.join("top.txt"), b"top").unwrap();
    std::fs::write(docs.join("outer").join("child.txt"), b"child").unwrap();
    std::fs::write(docs.join("outer").join("inner").join("deep.txt"), b"deep").unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-icon-deep.txt");
    let mut left = |selector: &'static str| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
            .origin
            .x
    };
    let step = crate::theme::tree_indent();
    let outer = left("project-icon-outer");
    assert_eq!(left("project-icon-top.txt"), outer, "siblings line up");
    assert_eq!(left("project-icon-child.txt"), outer + step);
    assert_eq!(left("project-icon-inner"), outer + step);
    assert_eq!(left("project-icon-deep.txt"), outer + step * 2.);
}

#[test]
fn project_selection_uses_the_file_lists_look() {
    let src = SOURCE;
    assert!(src.contains("theme::selection_edge(selected"));
    assert!(src.contains("theme::list_selection(focused)"));
    assert!(
        !src.contains("theme::selection()"),
        "project rows and choices follow the selection and accent settings"
    );
}

/// A selector made at run time, for `debug_bounds`.
pub(super) fn drawn(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

pub(super) fn planning_list(project: &arke_project::OpenProject) -> PathBuf {
    arke_project::docs_dir(&project.root)
        .join("Planning")
        .join("Planning.list")
}

pub(super) fn first_step(list: &Path) -> arke_project::Step {
    arke_project::load_checklist(list).unwrap().groups[0].steps[0].clone()
}

/// Gives every step of the list the answer a step needs to be completed.
pub(super) fn answer_all(list: &Path) {
    let mut held = arke_project::load_checklist(list).unwrap();
    for step in held.groups.iter_mut().flat_map(|group| &mut group.steps) {
        step.answer.value = Some(match step.answer_type {
            arke_project::AnswerType::Text => arke_project::AnswerValue::Text("Seen".into()),
            _ => arke_project::AnswerValue::Choice("yes".into()),
        });
    }
    std::fs::write(list, serde_json::to_vec(&held).unwrap()).unwrap();
}

/// Saves the project as if this person had `role` in it.
pub(super) fn become_role(project: &arke_project::OpenProject, role: arke_project::Role) {
    let mut state = arke_project::load_project(&project.root).unwrap().state;
    state.members[0].role = role;
    std::fs::write(
        project
            .root
            .join(arke_project::DATA_DIR)
            .join(arke_project::PROJECT_STATE),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();
}

pub(super) fn open_planning(cx: &mut VisualTestContext, step: &str) {
    wait_for_row(cx, "project-row-Planning.list");
    let at = cx
        .debug_bounds("project-row-Planning.list")
        .unwrap()
        .center();
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            modifiers: gpui::Modifiers::none(),
            button: gpui::MouseButton::Left,
            click_count,
        });
    }
    wait_for_row(cx, drawn(format!("project-step-{step}")));
}

pub(super) fn press_drawn(cx: &mut VisualTestContext, selector: String) {
    let selector = drawn(selector);
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn a_checklist_opens_in_user_mode_and_author_mode_shows_the_editing_tools(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Modes");
    let list = planning_list(&project);
    let step = first_step(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step.id);
    let field = drawn(format!("project-step-text-wrap-{}", step.id));
    let done = drawn(format!("done-{}", step.id));
    assert!(cx.debug_bounds(field).is_none(), "user mode has no fields");
    assert!(cx.debug_bounds("bar-add").is_none());
    let row = cx
        .debug_bounds(drawn(format!("project-step-{}", step.id)))
        .unwrap();
    assert!(
        row.size.height <= crate::theme::h_row_list() * 2.,
        "a closed step is a line of text, two when it wraps: {row:?}"
    );
    let select = drawn(format!("select-{}", step.id));
    let select = cx.debug_bounds(select).unwrap();
    assert!(
        select.origin.x < row.origin.x + gpui::px(24.),
        "the box that selects is on the left"
    );
    assert!(cx.debug_bounds(done).unwrap().right() > row.right() - gpui::px(24.));

    press_drawn(cx, "bar-author-mode".into());
    assert!(cx.debug_bounds(field).is_some());
    assert!(cx.debug_bounds("bar-add").is_some());
    for button in [
        "bar-author-mode",
        "bar-add",
        "bar-complete-steps",
        "bar-step-visibility",
    ] {
        let bounds = cx.debug_bounds(button).unwrap();
        assert!(
            bounds.right() <= gpui::px(1200.),
            "{button} is inside the window: {bounds:?}"
        );
    }

    // What was typed is saved when author mode is turned off with the field still focused.
    let at = cx.debug_bounds(field).unwrap().origin + gpui::point(gpui::px(30.), gpui::px(16.));
    cx.simulate_click(at, gpui::Modifiers::none());
    // A field only saves on losing the focus in the window in front, as on a real screen.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.simulate_input("Typed ");
    press_drawn(cx, "bar-author-mode".into());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !first_step(&list).text.contains("Typed ") {
        assert!(Instant::now() < deadline, "the typed text was saved");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.run_until_parked();
    assert!(cx.debug_bounds(field).is_none(), "back in user mode");
}

#[gpui::test]
fn selecting_a_step_opens_its_comment(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Details");
    let list = planning_list(&project);
    let step = first_step(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step.id);
    let comment = drawn(format!("project-step-comment-wrap-{}", step.id));
    assert!(cx.debug_bounds(comment).is_none());
    let row = cx
        .debug_bounds(drawn(format!("project-step-{}", step.id)))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(90.), row.size.height / 2.),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(cx.debug_bounds(comment).is_some());
}

#[gpui::test]
fn delete_in_user_mode_leaves_the_steps_and_the_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "No Delete");
    let list = planning_list(&project);
    let step = first_step(&list);
    let before = std::fs::read(&list).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step.id);
    let row = cx
        .debug_bounds(drawn(format!("project-step-{}", step.id)))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(90.), row.size.height / 2.),
        gpui::Modifiers::none(),
    );
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(100));
    cx.run_until_parked();
    assert!(
        std::fs::read(&list).unwrap() == before,
        "neither Delete nor opening the checklist changes its file"
    );
}

#[gpui::test]
fn a_role_without_the_right_has_no_author_mode(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Preparer");
    let list = planning_list(&project);
    answer_all(&list);
    let step = first_step(&list);
    become_role(&project, arke_project::Role::Preparer);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step.id);
    assert!(cx.debug_bounds("bar-author-mode").is_none());
    press_drawn(cx, format!("done-{}", step.id));
    let deadline = Instant::now() + Duration::from_secs(20);
    while !first_step(&list).answer.complete {
        assert!(Instant::now() < deadline, "a preparer completes a step");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn a_viewer_cannot_complete_a_step(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Viewer");
    let list = planning_list(&project);
    let step = first_step(&list);
    become_role(&project, arke_project::Role::Viewer);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step.id);
    press_drawn(cx, format!("done-{}", step.id));
    std::thread::sleep(Duration::from_millis(100));
    cx.run_until_parked();
    assert!(!first_step(&list).answer.complete);
}

#[gpui::test]
fn the_roles_screen_saves_checklist_rights(cx: &mut TestAppContext) {
    use arke_project::{ChecklistRight, Role};
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Rights");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-sign".into());
    // Reorder can be ticked only once the role may use author mode.
    press_drawn(cx, "right-Reorder-Preparer".into());
    press_drawn(cx, "right-AuthorMode-Preparer".into());
    press_drawn(cx, "right-Reorder-Preparer".into());
    press_drawn(cx, "project-setup-save".into());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let rights = arke_project::load_project(&project.root)
            .unwrap()
            .state
            .policies
            .rights();
        if rights.allows(ChecklistRight::Reorder, Role::Preparer) {
            assert!(!rights.allows(ChecklistRight::EditSteps, Role::Preparer));
            break;
        }
        assert!(Instant::now() < deadline, "the rights were saved");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn the_tree_scrollbar_sits_at_the_trees_right_edge(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Tree Scrollbar");
    let docs = arke_project::docs_dir(&project.root);
    for ix in 0..80 {
        std::fs::write(docs.join(format!("file {ix:02}.txt")), b"x").unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-file 00.txt");
    let tree = cx.debug_bounds("project-tree").unwrap();
    let split = cx.debug_bounds("project-tree-split-handle").unwrap();
    let before = cx.debug_bounds("project-row-file 00.txt").unwrap();
    // The track pages the list right up to the separator, which starts where the tree ends.
    assert!(split.left() >= tree.right(), "{split:?} covers {tree:?}");
    cx.simulate_click(
        gpui::point(tree.right() - gpui::px(2.), tree.bottom() - gpui::px(40.)),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    let after = cx.debug_bounds("project-row-file 00.txt");
    assert!(
        after.is_none_or(|after| after.top() < before.top()),
        "the list scrolled"
    );
}

pub(super) fn wheel(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, by: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

/// Runs the frames the window asked for after the last one.
fn next_frames(cx: &mut VisualTestContext) {
    for _ in 0..5 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return;
        }
        cx.run_until_parked();
    }
}

/// The numbers of the items drawn, of those whose selector `name` gives. Fails where the part of
/// `view` between the first and the last item shows none.
fn drawn_without_gaps(
    cx: &mut VisualTestContext,
    count: usize,
    view: gpui::Bounds<gpui::Pixels>,
    name: impl Fn(usize) -> &'static str,
) -> Vec<usize> {
    let places: Vec<_> = (0..count)
        .filter_map(|ix| Some((ix, cx.debug_bounds(name(ix))?)))
        .collect();
    let seen: Vec<_> = places
        .iter()
        .filter(|(_, place)| place.intersects(&view))
        .collect();
    let (first, last) = (seen.first().unwrap(), seen.last().unwrap());
    let slack = gpui::px(8.);
    assert!(first.0 == 0 || first.1.top() <= view.top() + slack);
    assert!(last.0 + 1 == count || last.1.bottom() >= view.bottom() - slack);
    for pair in seen.windows(2) {
        assert_eq!(pair[0].0 + 1, pair[1].0, "a row in view is missing");
        assert!((pair[1].1.top() - pair[0].1.bottom()).abs() <= slack);
    }
    places.into_iter().map(|(ix, _)| ix).collect()
}

#[gpui::test]
fn a_long_tree_draws_the_rows_in_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Long Tree");
    let docs = arke_project::docs_dir(&project.root);
    std::fs::remove_dir_all(docs.join("Planning")).unwrap();
    std::fs::create_dir(docs.join("Planning")).unwrap();
    for ix in 0..400 {
        std::fs::write(docs.join(format!("file {ix:03}.txt")), b"x").unwrap();
    }
    let names: Vec<_> = (0..400)
        .map(|ix| drawn(format!("project-row-file {ix:03}.txt")))
        .collect();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, names[0]);
    let_refresh(cx);
    let tree = cx.debug_bounds("project-tree").unwrap();
    let start = cx.debug_bounds(names[0]).unwrap();

    let top = drawn_without_gaps(cx, 400, tree, |ix| names[ix]);
    assert!(top.contains(&0) && top.len() < 200, "{} rows", top.len());
    for _ in 0..20 {
        wheel(cx, tree.center(), -377.);
        drawn_without_gaps(cx, 400, tree, |ix| names[ix]);
    }
    wheel(cx, tree.center(), -1_000_000.);
    let end = drawn_without_gaps(cx, 400, tree, |ix| names[ix]);
    assert!(end.contains(&399) && !end.contains(&0));
    let last = cx.debug_bounds(names[399]).unwrap();
    assert!(
        last.bottom() <= tree.bottom(),
        "the last row can be reached"
    );

    // Most of the files go while the end of the list is in view.
    for ix in 20..400 {
        std::fs::remove_file(docs.join(format!("file {ix:03}.txt"))).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.debug_bounds(names[19]).is_none() || cx.debug_bounds(names[399]).is_some() {
        assert!(
            Instant::now() < deadline,
            "the files are gone from the tree"
        );
        let_refresh(cx);
    }
    drawn_without_gaps(cx, 20, tree, |ix| names[ix]);
    wheel(cx, tree.center(), 1_000_000.);
    assert_eq!(cx.debug_bounds(names[0]).unwrap(), start);
}

#[gpui::test]
fn tab_goes_through_the_steps_that_are_not_in_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Tabs");
    let list = planning_list(&project);
    let mut saved = arke_project::load_checklist(&list).unwrap();
    saved.groups.truncate(1);
    let made = saved.groups[0].steps[0].clone();
    saved.groups[0].steps = (0..50)
        .map(|ix| arke_project::Step {
            id: format!("s{ix:03}"),
            ..made.clone()
        })
        .collect();
    std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, "s000");
    press_drawn(cx, "project-step-select-s000".into());
    let end = drawn("project-step-s049".into());
    let view = cx.debug_bounds("project-body").unwrap();
    let mut stops = Vec::new();
    let mut presses = 0;
    while !cx
        .debug_bounds(end)
        .is_some_and(|step| step.intersects(&view))
    {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        next_frames(cx);
        let focus = cx.update(|window, cx| window.focused(cx));
        assert!(
            !stops.contains(&focus),
            "Tab went round before the last step"
        );
        stops.push(focus);
        presses += 1;
        assert!(presses < 3000);
    }
    assert!(presses > 100, "each step has its stops: {presses}");
}

#[gpui::test]
fn a_long_checklist_draws_the_steps_in_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Long List");
    let list = planning_list(&project);
    let mut saved = arke_project::load_checklist(&list).unwrap();
    saved.groups.truncate(1);
    let made = saved.groups[0].steps[0].clone();
    saved.groups[0].steps = (0..200)
        .map(|ix| {
            let mut step = made.clone();
            step.id = format!("s{ix:03}");
            step.code = format!("S-{ix:03}");
            // Steps of different heights.
            step.text = "Compare it with the ledger. ".repeat(1 + ix % 7 * 3);
            step.answer.comment = "Seen.".repeat(ix % 3);
            step
        })
        .collect();
    std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
    let names: Vec<_> = (0..200)
        .map(|ix| drawn(format!("project-step-s{ix:03}")))
        .collect();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, "s000");
    // The first frame measures every step; the next ones draw those around the view.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let body = |cx: &mut VisualTestContext| cx.debug_bounds("project-body").unwrap();
    let view = body(cx);
    let start = cx.debug_bounds(names[0]).unwrap();

    let top = drawn_without_gaps(cx, 200, view, |ix| names[ix]);
    assert!(top.contains(&0) && top.len() < 100, "{} steps", top.len());
    for _ in 0..30 {
        wheel(cx, view.center(), -433.);
        drawn_without_gaps(cx, 200, view, |ix| names[ix]);
    }
    wheel(cx, view.center(), -1_000_000.);
    let end = drawn_without_gaps(cx, 200, view, |ix| names[ix]);
    assert!(end.contains(&199) && !end.contains(&1));

    // Another width wraps the steps differently, those out of view too.
    let size = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(gpui::size(size.width - gpui::px(200.), size.height));
    cx.run_until_parked();
    next_frames(cx);
    let narrow = body(cx);
    drawn_without_gaps(cx, 200, narrow, |ix| names[ix]);
    cx.simulate_resize(size);
    cx.run_until_parked();
    next_frames(cx);

    // So does the author's view of them, which has fields.
    press_drawn(cx, "bar-author-mode".into());
    cx.run_until_parked();
    let view = body(cx);
    drawn_without_gaps(cx, 200, view, |ix| names[ix]);
    press_drawn(cx, "bar-author-mode".into());
    wheel(cx, view.center(), 1_000_000.);
    next_frames(cx);
    assert_eq!(cx.debug_bounds(names[0]).unwrap(), start);
}

#[gpui::test]
fn comments_and_written_answers_show_on_steps_that_are_not_selected(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Comments");
    let list = planning_list(&project);
    let steps = arke_project::load_checklist(&list).unwrap().groups[0]
        .steps
        .clone();
    let (first, second) = (&steps[0], &steps[1]);
    let changes = [
        arke_project::StepPatch {
            step_id: first.id.clone(),
            expected_revision: first.answer.revision,
            value: None,
            comment: "Discussed with the client.".into(),
            complete: false,
        },
        arke_project::StepPatch {
            step_id: second.id.clone(),
            expected_revision: second.answer.revision,
            value: Some(arke_project::AnswerValue::Text("Nothing unusual.".into())),
            comment: String::new(),
            complete: true,
        },
    ];
    arke_project::save_answers(&list, &changes, &project_actor()).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &first.id);
    for (step, kind, shown) in [
        (first, "comment", true),
        (first, "answer", false),
        (second, "answer", true),
        (second, "comment", false),
    ] {
        let text = drawn(format!("project-step-{kind}-text-{}", step.id));
        assert_eq!(
            cx.debug_bounds(text).is_some(),
            shown,
            "{kind} {}",
            step.code
        );
        let field = drawn(format!("project-step-{kind}-wrap-{}", step.id));
        assert!(cx.debug_bounds(field).is_none(), "nothing is selected");
    }
}

/// Waits for `selector`, letting the project's own delayed refresh run.
fn wait_for_refresh(cx: &mut VisualTestContext, selector: &'static str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.debug_bounds(selector).is_none() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {selector}"
        );
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
    }
}

/// Selects `step`, puts the keyboard in its comment and types `text`.
pub(super) fn type_comment(cx: &mut VisualTestContext, step: &str, text: &str) {
    let row = cx
        .debug_bounds(drawn(format!("project-step-{step}")))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(90.), row.size.height / 2.),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    let field = cx
        .debug_bounds(drawn(format!("project-step-comment-wrap-{step}")))
        .expect("a selected step shows its comment");
    cx.simulate_click(
        field.origin + gpui::point(gpui::px(30.), gpui::px(16.)),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    cx.simulate_input(text);
    cx.run_until_parked();
}

pub(super) fn colleague(project: &arke_project::OpenProject) -> arke_project::Actor {
    let who = arke_project::Actor {
        account: "OFFICE\\eleni".into(),
        name: "Eleni".into(),
        initials: "EL".into(),
    };
    arke_project::request_role(&project.root, &who, arke_project::Role::Author).unwrap();
    arke_project::approve_member(&project.root, &project_actor(), &who.account).unwrap();
    who
}

#[gpui::test]
fn a_colleagues_edits_stay_while_the_checklist_is_open_here(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Colleague");
    let eleni = colleague(&project);
    let list = planning_list(&project);
    let steps = arke_project::load_checklist(&list).unwrap().groups[0]
        .steps
        .clone();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &steps[0].id);
    type_comment(cx, &steps[0].id, "Mine");

    // Reworded, retitled, answered and given a new step while a comment is being typed here.
    arke_project::update_step(
        &list,
        &steps[0].id,
        "PLN-100",
        "Reworded",
        steps[0].answer_type,
        &eleni,
    )
    .unwrap();
    arke_project::set_checklist_title(&list, "Retitled", &eleni).unwrap();
    let answer = arke_project::StepPatch {
        step_id: steps[1].id.clone(),
        expected_revision: steps[1].answer.revision,
        value: Some(arke_project::AnswerValue::Text("Theirs".into())),
        comment: String::new(),
        complete: false,
    };
    arke_project::save_answers(&list, &[answer], &eleni).unwrap();
    let added = arke_project::add_step(&list, None, &eleni).unwrap();
    let new_step = &added.groups[0].steps[2].id;
    wait_for_refresh(cx, drawn(format!("project-step-{new_step}")));
    let deadline = Instant::now() + Duration::from_secs(20);
    while first_step(&list).answer.comment != "Mine" {
        assert!(Instant::now() < deadline, "the typed comment is saved");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }

    let now = arke_project::load_checklist(&list).unwrap();
    let (first, second) = (&now.groups[0].steps[0], &now.groups[0].steps[1]);
    assert_eq!(now.title, "Retitled");
    assert_eq!(
        (first.code.as_str(), first.text.as_str()),
        ("PLN-100", "Reworded")
    );
    assert_eq!(
        second.answer.value,
        Some(arke_project::AnswerValue::Text("Theirs".into()))
    );
    assert_eq!(now.groups[0].steps.len(), 3);
}

#[gpui::test]
fn a_save_here_takes_in_what_a_colleague_saved_meanwhile(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Meanwhile");
    let eleni = colleague(&project);
    let list = planning_list(&project);
    answer_all(&list);
    let steps = arke_project::load_checklist(&list).unwrap().groups[0]
        .steps
        .clone();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &steps[0].id);
    let answer = arke_project::StepPatch {
        step_id: steps[1].id.clone(),
        expected_revision: steps[1].answer.revision,
        value: Some(arke_project::AnswerValue::Text("Theirs".into())),
        comment: "Their note".into(),
        complete: false,
    };
    arke_project::save_answers(&list, &[answer], &eleni).unwrap();
    // This save comes back with Eleni's answer in it, before the project has refreshed.
    press_drawn(cx, format!("done-{}", steps[0].id));
    let deadline = Instant::now() + Duration::from_secs(20);
    while !first_step(&list).answer.complete {
        assert!(Instant::now() < deadline, "the step is completed");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    // Typing in the other step and leaving it saves that step as shown here.
    wait_for_refresh(
        cx,
        drawn(format!("project-step-comment-text-{}", steps[1].id)),
    );
    let added = arke_project::add_step(&list, None, &eleni).unwrap();
    let new_step = &added.groups[0].steps[2].id;
    wait_for_refresh(cx, drawn(format!("project-step-{new_step}")));
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let second = arke_project::load_checklist(&list).unwrap().groups[0].steps[1]
        .answer
        .clone();
    assert_eq!(second.comment, "Their note");
    assert_eq!(
        second.value,
        Some(arke_project::AnswerValue::Text("Theirs".into()))
    );
}

#[gpui::test]
fn a_comment_being_typed_is_saved_when_the_tab_closes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Closing");
    let list = planning_list(&project);
    let step = first_step(&list);
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    type_comment(cx, &step.id, "Typed last");
    assert_eq!(first_step(&list).answer.comment, "");
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    cx.run_until_parked();
    assert_eq!(first_step(&list).answer.comment, "Typed last");
}

/// The tab is gone, so the list of operations says what became of what was typed in it.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "a read-only file is still replaced")]
fn what_cannot_be_saved_as_the_tab_closes_is_tried_again(cx: &mut TestAppContext) {
    use crate::op_center::{JobState, OpCenter};
    for comes_back in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Closing");
        let list = planning_list(&project);
        let step = first_step(&list);
        let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.update(|window, _| window.activate_window());
        open_planning(cx, &step.id);
        type_comment(cx, &step.id, "Typed last");
        let read_only = |on: bool| {
            let mut rights = std::fs::metadata(&list).unwrap().permissions();
            rights.set_readonly(on);
            std::fs::set_permissions(&list, rights).unwrap();
        };
        read_only(true);
        ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
        cx.run_until_parked();
        let state = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let job = OpCenter::jobs(cx).last()?;
                (job.verb == "op.save_changes").then_some(match &job.state {
                    JobState::Running => "tries",
                    JobState::Failed(_) => "lost",
                    _ => "saved",
                })
            })
        };
        assert_eq!(state(cx), Some("tries"));
        assert_eq!(first_step(&list).answer.comment, "");
        if comes_back {
            read_only(false);
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while state(cx) == Some("tries") {
            assert!(Instant::now() < deadline, "it ends");
            cx.executor().advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        read_only(false);
        let (told, comment) = if comes_back {
            ("saved", "Typed last")
        } else {
            ("lost", "")
        };
        assert_eq!(state(cx), Some(told));
        assert_eq!(first_step(&list).answer.comment, comment);
    }
}

#[gpui::test]
fn a_group_title_being_typed_is_saved_when_the_checklist_closes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Titles");
    let list = planning_list(&project);
    let group = arke_project::load_checklist(&list).unwrap().groups[0]
        .id
        .clone();
    let step = first_step(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    press_drawn(cx, "bar-author-mode".into());
    super::project_library::right_click(cx, drawn(format!("project-group-{group}")));
    press_drawn(cx, "group-menu-rename".into());
    cx.simulate_input("Typed last");
    press_drawn(cx, "project-close-corner".into());
    let deadline = Instant::now() + Duration::from_secs(20);
    while arke_project::load_checklist(&list).unwrap().groups[0].title != "Typed last" {
        assert!(Instant::now() < deadline, "the title is saved");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn a_group_title_being_typed_is_saved_when_something_else_is_begun(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "More Titles");
    let list = planning_list(&project);
    arke_project::add_group(&list, "Second", &project_actor()).unwrap();
    let groups = || arke_project::load_checklist(&list).unwrap().groups;
    let row = |ix: usize| drawn(format!("project-group-{}", groups()[ix].id));
    let step = first_step(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    press_drawn(cx, "bar-author-mode".into());
    let rename = |cx: &mut VisualTestContext, ix: usize| {
        super::project_library::right_click(cx, row(ix));
        press_drawn(cx, "group-menu-rename".into());
    };
    rename(cx, 0);
    cx.simulate_input("Typed first");
    // The keyboard leaves the box, which stays open.
    press_drawn(cx, row(1).into());
    rename(cx, 1);
    wait_for(cx, "the first title is saved", || {
        groups()[0].title == "Typed first"
    });
    cx.simulate_input("Typed last");
    press_drawn(cx, "bar-author-mode".into());
    wait_for(cx, "the second title is saved", || {
        groups()[1].title == "Typed last"
    });
    assert!(cx.debug_bounds("project-error").is_none());
}

#[gpui::test]
fn undoing_a_delete_in_the_project_brings_its_sign_off_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Undo");
    let file = arke_project::docs_dir(&project.root).join("signed.txt");
    std::fs::write(&file, b"signed").unwrap();
    arke_project::set_sign_mark(&project.root, &file, &project_actor(), "preparer", true).unwrap();
    let signed = arke_project::load_signoffs(&project.root);
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    *shell.on_op.lock() = Some(Box::new(|op| {
        if let FileOp::Delete { paths, .. } = op {
            for path in paths {
                let _ = std::fs::remove_file(path);
            }
        }
    }));
    wait_for_row(cx, "project-row-signed.txt");
    press_drawn(cx, "project-row-signed.txt".into());
    cx.simulate_keystrokes("delete");
    press_drawn(cx, "project-delete-yes".into());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !arke_project::load_signoffs(&project.root).is_empty()
        || cx.debug_bounds("project-row-signed.txt").is_some()
    {
        assert!(Instant::now() < deadline, "the file is deleted");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    // As from a file list: Windows doesn't ask after Slide has.
    assert_eq!(shell.tracked_deletes.lock().len(), 1);
    // The Recycle Bin puts the file back; the project puts back what it knew about it.
    std::fs::write(&file, b"signed").unwrap();
    cx.simulate_keystrokes("ctrl-z");
    let deadline = Instant::now() + Duration::from_secs(20);
    while arke_project::load_signoffs(&project.root) != signed {
        assert!(Instant::now() < deadline, "the sign-off is back");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn pasting_a_folder_onto_itself_makes_a_copy_beside_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Beside");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-Planning");
    press_drawn(cx, "project-row-Planning".into());
    cx.simulate_keystrokes("ctrl-c");
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    cx.simulate_keystrokes("ctrl-v");
    wait_for_refresh(cx, "project-row-Planning 2");
    let docs = arke_project::docs_dir(&project.root);
    assert!(docs.join("Planning 2").join("Planning.list").is_file());
    assert!(!docs.join("Planning").join("Planning").exists());
}

#[gpui::test]
fn a_new_project_with_a_taken_name_says_so_and_keeps_the_box_open(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Taken");
    let state = arke_project::load_project(&project.root).unwrap().state;
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    // Back to the folder that holds the project: a new one goes beside it.
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    cx.run_until_parked();
    cx.dispatch_action(crate::workspace::NewSlideProject);
    wait_for_row(cx, "project-create");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Taken");
    // The box scrolls: its buttons are below the details.
    cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(gpui::px(600.), gpui::px(450.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    press_drawn(cx, "project-create".into());
    wait_for_row(cx, "project-ask-error");
    assert!(cx.debug_bounds("project-create").is_some());
    let now = arke_project::load_project(&project.root).unwrap().state;
    assert_eq!(now, state);
}

pub(super) fn wait_for(cx: &mut VisualTestContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Lets a few refreshes of the project come and go.
pub(super) fn let_refresh(cx: &mut VisualTestContext) {
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub(super) fn set_policies(
    project: &arke_project::OpenProject,
    change: impl FnOnce(&mut arke_project::ProjectPolicies),
) {
    let mut policies = arke_project::load_project(&project.root)
        .unwrap()
        .state
        .policies;
    change(&mut policies);
    arke_project::save_setup(&project.root, &project_actor(), policies).unwrap();
}

#[gpui::test]
fn a_signed_checklist_takes_changes_only_after_unlocking(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Locked");
    set_policies(&project, |policies| policies.unlock_needs_reason = true);
    let list = planning_list(&project);
    answer_all(&list);
    let step = first_step(&list).id;
    arke_project::set_sign_mark(&project.root, &list, &project_actor(), "preparer", true).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step);
    wait_for_row(cx, "project-list-signed");
    press_drawn(cx, format!("done-{step}"));
    let_refresh(cx);
    assert!(!first_step(&list).answer.complete);

    // The first press asks for the reason and puts the cursor there.
    press_drawn(cx, "project-unlock".into());
    assert!(arke_project::list_is_locked(&project.root, &list));
    cx.simulate_input("Wrong year");
    press_drawn(cx, "project-unlock".into());
    wait_for(cx, "the checklist is unlocked", || {
        !arke_project::list_is_locked(&project.root, &list)
    });
    wait_for(cx, "the reason is kept", || {
        arke_project::load_history(&project.root)
            .unwrap()
            .iter()
            .any(|event| event.detail.ends_with("Wrong year"))
    });
    let_refresh(cx);
    assert!(cx.debug_bounds("project-list-signed").is_none());
    press_drawn(cx, format!("done-{step}"));
    wait_for(cx, "the step is completed", || {
        first_step(&list).answer.complete
    });
}

#[gpui::test]
fn archiving_from_the_settings_ends_all_changes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Archive");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let archived = || {
        arke_project::load_project(&project.root)
            .unwrap()
            .state
            .archived
            .is_some()
    };
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    press_drawn(cx, "project-archive".into());
    press_drawn(cx, "project-archive-no".into());
    let_refresh(cx);
    assert!(!archived());
    press_drawn(cx, "project-archive".into());
    press_drawn(cx, "project-archive-yes".into());
    wait_for(cx, "the project is archived", archived);
    wait_for_refresh(cx, "project-archived");
    open_planning(cx, &step);
    press_drawn(cx, format!("done-{step}"));
    let_refresh(cx);
    assert!(!first_step(&list).answer.complete);
}

#[gpui::test]
fn steps_hidden_by_a_rule_are_listed_when_the_project_says_so(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Skipped");
    let list = planning_list(&project);
    let steps = arke_project::load_checklist(&list).unwrap().groups[0]
        .steps
        .clone();
    let rule = arke_project::StepRule {
        id: String::new(),
        when: arke_project::RuleWhen::Incomplete,
        targets: vec![steps[1].id.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_step_rules(&list, &steps[0].id, &[], vec![rule], &project_actor()).unwrap();
    set_policies(&project, |policies| policies.hide_skipped = true);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &steps[0].id);
    let hidden = drawn(format!("project-step-{}", steps[1].id));
    assert!(cx.debug_bounds(hidden).is_none());
    set_policies(&project, |policies| policies.hide_skipped = false);
    wait_for_refresh(cx, hidden);
}

#[gpui::test]
fn a_refused_sign_off_says_why_until_the_next_click(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Refused");
    set_policies(&project, |policies| policies.sign_off_order_matters = true);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-Planning.list");
    let row = cx.debug_bounds("project-row-Planning.list").unwrap();
    cx.simulate_mouse_down(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    wait_for_row(cx, "project-menu-sign");
    let sign = cx.debug_bounds("project-menu-sign").unwrap();
    cx.simulate_mouse_move(sign.center(), None, gpui::Modifiers::none());
    wait_for_row(cx, "project-menu-sign-reviewer");
    press_drawn(cx, "project-menu-sign-reviewer".into());
    wait_for_row(cx, "project-error");
    let_refresh(cx);
    assert!(cx.debug_bounds("project-error").is_some(), "still said");
    press_drawn(cx, "project-row-Planning".into());
    assert!(cx.debug_bounds("project-error").is_none());
    assert!(arke_project::load_signoffs(&project.root).is_empty());
}

#[gpui::test]
fn a_checklist_deleted_elsewhere_closes_and_the_tree_goes_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Gone");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &step);
    std::fs::remove_file(&list).unwrap();
    std::fs::write(
        arke_project::docs_dir(&project.root).join("later.txt"),
        b"later",
    )
    .unwrap();
    wait_for_refresh(cx, "project-row-later.txt");
    wait_for_refresh(cx, "project-error");
    assert!(
        cx.debug_bounds(drawn(format!("project-step-{step}")))
            .is_none()
    );
    // It is listed as missing until someone accepts that.
    wait_for_refresh(cx, "project-missing");
    press_drawn(cx, "project-missing-accept".into());
    wait_for(cx, "the loss is accepted", || {
        arke_project::missing_files(&project.root).is_empty()
    });
    let_refresh(cx);
    assert!(cx.debug_bounds("project-missing").is_none());
}

#[gpui::test]
fn a_tab_opened_on_a_checklist_lets_it_be_closed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Direct");
    let list = planning_list(&project);
    let step = drawn(format!("project-step-{}", first_step(&list).id));
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, list, window, cx);
    });
    wait_for_row(cx, step);
    press_drawn(cx, "project-close-corner".into());
    std::fs::write(
        arke_project::docs_dir(&project.root).join("later.txt"),
        b"later",
    )
    .unwrap();
    wait_for_refresh(cx, "project-row-later.txt");
    let_refresh(cx);
    assert!(cx.debug_bounds(step).is_none(), "it stays closed");
}

#[gpui::test]
fn ticks_in_the_settings_stay_through_a_refresh(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Ticks");
    let before = project.state.policies.hide_skipped;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    press_drawn(cx, "setup-skipped".into());
    std::fs::write(
        arke_project::docs_dir(&project.root).join("later.txt"),
        b"later",
    )
    .unwrap();
    let_refresh(cx);
    press_drawn(cx, "project-setup-save".into());
    wait_for(cx, "the tick is saved", || {
        arke_project::load_project(&project.root)
            .unwrap()
            .state
            .policies
            .hide_skipped
            != before
    });
}

/// The settings write what was changed on the page, not what a colleague changed since it opened.
#[gpui::test]
fn saving_the_settings_keeps_what_someone_else_changed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Both");
    let (root, me) = (&project.root, project_actor());
    let state = || arke_project::load_project(root).unwrap().state;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "bar-setup".into());
    for (field, text) in [("period", "2026"), ("purpose", "Mine")] {
        press_drawn(cx, format!("project.detail_{field}"));
        cx.simulate_input(text);
    }
    press_drawn(cx, "setup-tab-access".into());
    press_drawn(cx, "setup-skipped".into());
    let before = state().policies;
    let details = arke_project::ProjectDetails {
        client: "Theirs".into(),
        purpose: "Theirs".into(),
        ..Default::default()
    };
    arke_project::save_details(root, &me, details).unwrap();
    set_policies(&project, |policies| {
        policies.lock_structure = !before.lock_structure;
        policies.set_right(
            arke_project::ChecklistRight::Answer,
            arke_project::Role::Reviewer,
            false,
        );
    });
    let mut rules = state().sign_rules;
    rules.roles[0].name = "Made by".into();
    arke_project::save_sign_rules(root, &me, rules.clone()).unwrap();
    let theirs = state();
    press_drawn(cx, "project-setup-save".into());
    wait_for(cx, "the settings are saved", || {
        state().details.period == "2026"
    });
    let_refresh(cx);
    let now = state();
    assert_eq!(now.details.client, "Theirs");
    assert_eq!(now.details.purpose, "Mine", "the one who saves last wins");
    let mut policies = theirs.policies;
    policies.hide_skipped = !before.hide_skipped;
    assert_eq!(now.policies, policies);
    assert_eq!(now.sign_rules, rules);
}

#[gpui::test]
fn a_step_dropped_below_a_groups_last_step_stays_in_the_group(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Drop");
    let list = planning_list(&project);
    let with = arke_project::add_group(&list, "Second", &project_actor()).unwrap();
    let ids: Vec<String> = with.groups[0].steps.iter().map(|s| s.id.clone()).collect();
    let second = with.groups[1].steps.len();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &ids[0]);
    press_drawn(cx, "bar-author-mode".into());
    let order = || -> Vec<String> {
        arke_project::load_checklist(&list).unwrap().groups[0]
            .steps
            .iter()
            .map(|step| step.id.clone())
            .collect()
    };
    // By the step's number at its left: the fields in a step take the mouse for themselves.
    let drop = |cx: &mut VisualTestContext, from: &str, over: &str, before: bool| {
        let from = cx
            .debug_bounds(drawn(format!("project-step-{from}")))
            .unwrap();
        let over = cx
            .debug_bounds(drawn(format!("project-step-{over}")))
            .unwrap();
        let y = if before {
            over.top() + gpui::px(3.)
        } else {
            over.bottom() - gpui::px(3.)
        };
        let start = gpui::point(from.left() + gpui::px(4.), from.top() + gpui::px(4.));
        let end = gpui::point(over.left() + gpui::px(4.), y);
        let left = gpui::MouseButton::Left;
        cx.simulate_mouse_down(start, left, gpui::Modifiers::none());
        cx.simulate_mouse_move(end, left, gpui::Modifiers::none());
        cx.simulate_mouse_up(end, left, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    drop(cx, &ids[0], ids.last().unwrap(), false);
    let mut turned = ids.clone();
    turned.rotate_left(1);
    wait_for(cx, "the step is last in its group", || order() == turned);
    assert_eq!(
        arke_project::load_checklist(&list).unwrap().groups[1]
            .steps
            .len(),
        second
    );
    let_refresh(cx);
    // Just above the step after it is where it already is.
    drop(cx, &turned[0], &turned[1], true);
    let_refresh(cx);
    assert_eq!(order(), turned);
}

#[gpui::test]
fn files_copied_in_windows_later_are_what_paste_uses(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Newer");
    let incoming = dir.path().join("memo.txt");
    std::fs::write(&incoming, b"memo").unwrap();
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    press_drawn(cx, "project-row-Planning".into());
    cx.simulate_keystrokes("ctrl-c");
    let_refresh(cx);
    *shell.clipboard.lock() = Some((
        ClipboardFiles {
            paths: vec![incoming],
            cut: false,
        },
        99,
    ));
    shell.seq.store(99, std::sync::atomic::Ordering::SeqCst);
    press_drawn(cx, "project-row-Fieldwork".into());
    cx.simulate_keystrokes("ctrl-v");
    let fieldwork = arke_project::docs_dir(&project.root).join("Fieldwork");
    wait_for(cx, "the newer copy is pasted", || {
        fieldwork.join("memo.txt").is_file()
    });
    assert!(!fieldwork.join("Planning").exists());
}

#[test]
fn history_lines_can_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "History");
    let list = planning_list(&project);
    let step = first_step(&list);
    let answer = arke_project::StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: None,
        comment: "Note".into(),
        complete: false,
    };
    arke_project::save_answers(&list, &[answer], &project_actor()).unwrap();
    let event = arke_project::load_history(&project.root)
        .unwrap()
        .into_iter()
        .rfind(|event| event.action == "save_answers")
        .unwrap();
    let steps = arke_project::project_steps(&project.root);
    let line = crate::workspace::project::history::history_line(&event, "26/12/2026", &steps);
    assert!(line.contains(&step.code), "{line}");
    assert!(!line.contains(&step.id), "{line}");
    assert!(!line.contains(&event.at.to_string()), "{line}");

    let said = |action: &str, target: &str, detail: &str| {
        let event = arke_project::HistoryEvent {
            action: action.into(),
            target: target.into(),
            detail: detail.into(),
            initials: "TU".into(),
            ..event.clone()
        };
        crate::workspace::project::history::history_line(&event, "Now", &steps)
    };
    let edited = said("edit_table", &step.id, "edited a table");
    assert_eq!(edited, format!("Now  TU  edited a table: {}", step.code));
    let gone = said("edit_table", "gone", "edited a table");
    assert_eq!(gone, "Now  TU  edited a table");
    let deleted = said("delete", ".slide-docs/Planning/Memo.txt", "deleted an item");
    assert_eq!(deleted, "Now  TU  deleted an item: Planning/Memo.txt");
    let unlocked = "unlocked a signed checklist: a sum was wrong";
    assert_eq!(
        said("unlock", ".slide-docs/Loans.list", unlocked),
        "Now  TU  unlocked a signed checklist: Loans.list (a sum was wrong)"
    );
    let codes = "renumbered steps in Loans: A to B, C to D, E to F, G to H, I to J";
    assert_eq!(
        said("renumber_steps", "id", codes),
        "Now  TU  renumbered steps: A to B, C to D, E to F, G to H, …"
    );
    let role = "changed the role of Eleni P. (EP) from Author to Reviewer";
    assert_eq!(
        said("member_role", "PC\\eleni", role),
        "Now  TU  changed the role of a member: Eleni P. (EP), Author → Reviewer"
    );
    let name = "changed the name of Eleni to be (EL) to Eleni P. (EP)";
    assert_eq!(
        said("member_name", "PC\\eleni", name),
        "Now  TU  corrected their own name: Eleni to be (EL) → Eleni P. (EP)"
    );
    let open = "changed while Eleni P. (EP) had it open";
    assert_eq!(
        said("changed_open", ".slide-docs/Bank.xlsx", open),
        "Now  TU  changed while someone had it open: Bank.xlsx, Eleni P. (EP)"
    );
    assert_eq!(
        said("found", ".slide-docs/Bank", "found new files: 30"),
        "Now  TU  found a new file in the folder: Bank (30)"
    );
    let gone = said("remove_member", "PC\\eleni", "removed Eleni P. (EP)");
    assert_eq!(gone, "Now  TU  removed a member: Eleni P. (EP)");
    let joined = said(
        "approve_member",
        "PC\\eleni",
        "approved Eleni P. (EP) as Viewer",
    );
    assert_eq!(joined, "Now  TU  approved a member: Eleni P. (EP), Viewer");
    let before = said("approve_member", "PC\\eleni", "approved a member");
    assert_eq!(before, "Now  TU  approved a member: PC\\eleni");
    // One that only a newer Slide knows is said as that wrote it.
    assert_eq!(
        said("later", "Loans", "did more"),
        "Now  TU  did more: Loans"
    );
}

/// What was before and after, in the words that the settings have for it.
#[test]
fn history_lines_tell_from_what_to_what() {
    let said = |action: &str, target: &str, detail: &str| {
        let event = arke_project::HistoryEvent {
            at: 1,
            account: "PC\\test".into(),
            name: "Test User".into(),
            initials: "TU".into(),
            action: action.into(),
            target: target.into(),
            detail: detail.into(),
        };
        crate::workspace::project::history::history_line(&event, "Now", &[])
    };
    let client = "updated project details: client: Ionian: old → Ionian SA; period: – → 2026";
    assert_eq!(
        said("details", "History", client),
        "Now  TU  changed the project's details: Client: Ionian: old → Ionian SA; Period: – → 2026"
    );
    let policies = "changed the rules of the project: unlock_anyone: on → off; \
                 structure_author: off → on; complete: Author, Preparer → –; later: 1 → 2";
    let rules = said("policies", "History", policies);
    assert!(
        rules.contains("Anyone may unlock a signed checklist: On → Off; "),
        "{rules}"
    );
    assert!(rules.contains(" (Author): Off → On; "), "{rules}");
    assert!(
        rules.ends_with("Complete and reopen steps: Author, Preparer → –; later: 1 → 2"),
        "{rules}"
    );
    let signing = "changed sign-off rules: Partner → In charge; + Second (Author → Viewer)";
    let signers = said("sign_rules", "", signing);
    assert!(
        signers.ends_with(": Partner → In charge; + Second (Author → Viewer)"),
        "{signers}"
    );
    let moved = said(
        "move",
        ".slide-docs/Loans/Memo.txt",
        "moved an item: Planning/Memo.txt",
    );
    assert!(
        moved.ends_with(": Planning/Memo.txt → Loans/Memo.txt"),
        "{moved}"
    );
    let signed = said("sign_off", "Loans.list", "signed off an item as Partner");
    assert!(signed.ends_with(": Loans.list (Partner)"), "{signed}");
    let gone = said(
        "delete",
        ".slide-docs/Loans.list",
        "deleted an item, signed off by Eleni P. (EP)",
    );
    assert_eq!(
        gone,
        "Now  TU  deleted an item: Loans.list (signed off by Eleni P. (EP))"
    );
}

/// Every kind of change that is written down has its words, in the languages of Slide.
#[test]
fn every_change_in_the_history_has_words() {
    let sources = [
        include_str!("../../../project/src/store.rs"),
        include_str!("../../../project/src/store/checks.rs"),
        include_str!("../../../project/src/store/codes.rs"),
        include_str!("../../../project/src/store/frozen.rs"),
        include_str!("../../../project/src/store/groups.rs"),
        include_str!("../../../project/src/store/import.rs"),
        include_str!("../../../project/src/store/library.rs"),
        include_str!("../../../project/src/store/signing.rs"),
        include_str!("../../../project/src/store/tables.rs"),
        include_str!("../../../project/src/store/tags.rs"),
        include_str!("../../../project/src/store/undo.rs"),
        include_str!("../../../project/src/store/updates.rs"),
    ];
    let words = include_str!("../workspace/project/history.rs");
    for action in [
        "approve_member",
        "decline_member",
        "member_role",
        "remove_member",
    ] {
        let given = include_str!("../../../project/src/store/members.rs");
        assert!(given.contains(&format!("(\"{action}\", ")), "{action}");
        assert!(words.contains(&format!("t!(\"history.{action}\")")));
    }
    let mut seen = 0;
    for source in sources {
        let code = source.split("#[cfg(test)]\nmod tests").next().unwrap();
        for call in code.split("append_history(").skip(1) {
            let Some(action) = call.split(';').next().unwrap().split('"').nth(1) else {
                continue;
            };
            seen += 1;
            let arm = format!("t!(\"history.{action}\")");
            assert!(words.contains(&arm), "{action} has no words");
        }
    }
    assert!(seen > 40, "only {seen} found");
}

#[test]
fn previewing_a_project_moves_no_files() {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Preview");
    let loose = project.root.join("loose.txt");
    std::fs::write(&loose, b"loose").unwrap();
    let preview = crate::workspace::project::preview_markdown(
        &project.root.join("Preview.slide"),
        &arke_project::NumberStyle::default(),
    );
    assert!(preview.unwrap().contains("# Preview"));
    assert!(loose.is_file());
}

pub(super) fn open_sign_menu(cx: &mut VisualTestContext, row: &'static str) {
    let at = cx.debug_bounds(row).unwrap().center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    wait_for_row(cx, "project-menu-sign");
    let sign = cx.debug_bounds("project-menu-sign").unwrap();
    cx.simulate_mouse_move(sign.center(), None, gpui::Modifiers::none());
    wait_for_row(cx, "project-menu-sign-preparer");
}

#[gpui::test]
fn signing_a_checklist_keeps_the_comment_being_typed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Sign Typed");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step);
    type_comment(cx, &step, "Typed before signing");
    open_sign_menu(cx, "project-row-Planning.list");
    assert_eq!(first_step(&list).answer.comment, "");
    press_drawn(cx, "project-menu-sign-preparer".into());
    wait_for(cx, "the checklist is signed", || {
        arke_project::list_is_locked(&project.root, &list)
    });
    let_refresh(cx);
    assert_eq!(first_step(&list).answer.comment, "Typed before signing");
    assert!(cx.debug_bounds("project-error").is_none());
}

#[gpui::test]
fn a_new_checklist_opens_when_its_name_is_refused(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "New Name");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "project-row-Fieldwork".into());
    cx.simulate_keystrokes("ctrl-shift-l");
    let folder = arke_project::docs_dir(&project.root).join("Fieldwork");
    let made = || {
        let mut found = std::fs::read_dir(&folder).unwrap().flatten();
        found.find(|entry| arke_project::is_list_path(&entry.path()))
    };
    wait_for(cx, "the checklist is made", || made().is_some());
    let_refresh(cx);
    let step = first_step(&made().unwrap().path()).id;
    cx.simulate_input("2025/2026");
    cx.simulate_keystrokes("enter");
    wait_for_row(cx, "project-error");
    wait_for_refresh(cx, drawn(format!("project-step-{step}")));
}

/// What comes back is the step as it was deleted, with what a colleague changed just before.
#[gpui::test]
fn a_deleted_step_comes_back_with_a_colleagues_change(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Undo Theirs");
    let eleni = colleague(&project);
    let list = planning_list(&project);
    let step = first_step(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    press_drawn(cx, "bar-author-mode".into());
    let row = cx
        .debug_bounds(drawn(format!("project-step-{}", step.id)))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(3.), gpui::px(3.)),
        gpui::Modifiers::none(),
    );
    let kind = step.answer_type;
    arke_project::update_step(&list, &step.id, &step.code, "Theirs", kind, &eleni).unwrap();
    let text = || {
        let held = arke_project::load_checklist(&list).unwrap();
        held.step(&step.id).map(|step| step.text.clone())
    };
    cx.simulate_keystrokes("delete");
    wait_for(cx, "the step is deleted", || text().is_none());
    cx.simulate_keystrokes("ctrl-z");
    wait_for(cx, "the step is back", || text().is_some());
    assert_eq!(text().as_deref(), Some("Theirs"));
}

#[gpui::test]
fn deleted_steps_come_back_after_an_undo_that_was_refused(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Undo Steps");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let me = project_actor();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step);
    press_drawn(cx, "bar-author-mode".into());
    let row = cx
        .debug_bounds(drawn(format!("project-step-{step}")))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(3.), gpui::px(3.)),
        gpui::Modifiers::none(),
    );
    cx.simulate_keystrokes("delete");
    let there = || {
        arke_project::load_checklist(&list)
            .unwrap()
            .step(&step)
            .is_some()
    };
    wait_for(cx, "the step is deleted", || !there());
    let_refresh(cx);
    // Signed by now, so the checklist takes no changes for the moment.
    arke_project::set_sign_mark(&project.root, &list, &me, "preparer", true).unwrap();
    cx.simulate_keystrokes("ctrl-z");
    wait_for_row(cx, "project-error");
    assert!(!there());
    arke_project::set_sign_mark(&project.root, &list, &me, "preparer", false).unwrap();
    let_refresh(cx);
    cx.simulate_keystrokes("ctrl-z");
    wait_for(cx, "the step is back", there);
}

#[test]
fn a_checklist_preview_shows_every_comment_and_a_title() {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "List Preview");
    let list = planning_list(&project);
    let read = arke_project::load_checklist(&list).unwrap();
    let step = read
        .groups
        .iter()
        .flat_map(|group| &group.steps)
        .find(|step| step.answer_type == arke_project::AnswerType::Text)
        .unwrap();
    let answer = arke_project::StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: Some(arke_project::AnswerValue::Text("Sales".into())),
        comment: "Ask first".into(),
        complete: false,
    };
    arke_project::save_answers(&list, &[answer], &project_actor()).unwrap();
    arke_project::set_checklist_title(&list, "", &project_actor()).unwrap();
    let shown =
        crate::workspace::project::preview_markdown(&list, &arke_project::NumberStyle::default())
            .unwrap();
    assert!(
        shown.contains("Sales") && shown.contains("Ask first"),
        "{shown}"
    );
    assert!(shown.starts_with("# Planning"), "{shown}");
}

#[gpui::test]
fn arrow_keys_keep_the_selected_row_in_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Arrows");
    for n in 10..90 {
        let name = format!("file{n}.txt");
        std::fs::write(arke_project::docs_dir(&project.root).join(name), b"x").unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    press_drawn(cx, "project-row-Planning".into());
    for _ in 0..70 {
        cx.simulate_keystrokes("down");
    }
    cx.run_until_parked();
    let row = cx.debug_bounds("project-row-file60.txt").unwrap();
    assert!(row.top() < gpui::px(900.), "{row:?}");
}

fn press_at(
    cx: &mut VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
) {
    let left = gpui::MouseButton::Left;
    cx.simulate_mouse_down(from, left, gpui::Modifiers::none());
    cx.simulate_mouse_move(to, left, gpui::Modifiers::none());
    cx.simulate_mouse_up(to, left, gpui::Modifiers::none());
    cx.run_until_parked();
}

pub(super) fn tree_names(project: &arke_project::OpenProject) -> Vec<String> {
    arke_project::list_tree(&project.root)
        .unwrap()
        .children
        .into_iter()
        .map(|item| item.name)
        .collect()
}

#[gpui::test]
fn a_click_that_slips_a_little_moves_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Slip");
    for name in ["a.txt", "b.txt"] {
        std::fs::write(arke_project::docs_dir(&project.root).join(name), b"x").unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let names = tree_names(&project);
    for row in ["project-row-a.txt", "project-row-Planning"] {
        wait_for_row(cx, row);
        let at = cx.debug_bounds(row).unwrap().center();
        press_at(cx, at, at + gpui::point(gpui::px(1.), gpui::px(1.)));
        let_refresh(cx);
        assert!(cx.debug_bounds("project-error").is_none(), "{row}");
        assert_eq!(tree_names(&project), names, "{row}");
    }
}

#[gpui::test]
fn a_drag_let_go_outside_the_tree_is_over(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Let Go");
    let file = arke_project::docs_dir(&project.root).join("a.txt");
    std::fs::write(&file, b"x").unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-a.txt");
    let from = cx.debug_bounds("project-row-a.txt").unwrap().center();
    let folder = cx.debug_bounds("project-row-Planning").unwrap().center();
    let left = gpui::MouseButton::Left;
    let none = gpui::Modifiers::none();
    cx.simulate_mouse_down(from, left, none);
    cx.simulate_mouse_move(from + gpui::point(gpui::px(10.), gpui::px(0.)), left, none);
    let outside = gpui::point(gpui::px(900.), gpui::px(600.));
    cx.simulate_mouse_move(outside, left, none);
    cx.simulate_mouse_up(outside, left, none);
    cx.simulate_mouse_move(folder, None, none);
    // A press that began elsewhere ends over the folder.
    cx.simulate_mouse_up(folder, left, none);
    let_refresh(cx);
    assert!(file.is_file());
}

#[gpui::test]
fn a_search_result_opens_when_it_is_clicked(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Hits");
    let step = first_step(&planning_list(&project)).id;
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    let _ = ws;
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("engagement risks");
    wait_for_row(cx, "project-hit-0");
    press_drawn(cx, "project-hit-0".into());
    wait_for_row(cx, drawn(format!("project-step-{step}")));
}

#[gpui::test]
fn a_colleagues_answer_stays_beside_a_comment_typed_here(cx: &mut TestAppContext) {
    for reworked in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Both");
        let eleni = colleague(&project);
        let list = planning_list(&project);
        let step = first_step(&list);
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.update(|window, _| window.activate_window());
        open_planning(cx, &step.id);
        type_comment(cx, &step.id, "Mine");
        let yes = Some(arke_project::AnswerValue::Choice("yes".into()));
        let answer = arke_project::StepPatch {
            step_id: step.id.clone(),
            expected_revision: step.answer.revision,
            value: yes.clone(),
            comment: String::new(),
            complete: false,
        };
        arke_project::save_answers(&list, &[answer], &eleni).unwrap();
        if reworked {
            arke_project::add_step(&list, None, &eleni).unwrap();
        }
        let_refresh(cx);
        // Leaving the field saves the comment.
        press_drawn(cx, "project-row-Fieldwork".into());
        wait_for(cx, "the comment is saved", || {
            first_step(&list).answer.comment == "Mine"
        });
        let_refresh(cx);
        assert_eq!(first_step(&list).answer.value, yes, "reworked: {reworked}");
        assert_eq!(first_step(&list).answer.comment, "Mine");
    }
}

#[gpui::test]
fn select_all_leaves_out_the_steps_that_are_not_shown(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "All Shown");
    let list = planning_list(&project);
    let steps = arke_project::load_checklist(&list).unwrap().groups[0]
        .steps
        .clone();
    let rule = arke_project::StepRule {
        id: String::new(),
        when: arke_project::RuleWhen::Incomplete,
        targets: vec![steps[1].id.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_step_rules(&list, &steps[0].id, &[], vec![rule], &project_actor()).unwrap();
    set_policies(&project, |policies| policies.hide_skipped = true);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &steps[0].id);
    press_drawn(cx, "bar-author-mode".into());
    cx.simulate_keystrokes("ctrl-a delete");
    let left = || -> Vec<String> {
        arke_project::load_checklist(&list).unwrap().groups[0]
            .steps
            .iter()
            .map(|step| step.id.clone())
            .collect()
    };
    wait_for(cx, "the shown step is deleted", || left().len() < 2);
    assert_eq!(left(), [steps[1].id.clone()]);
}

#[gpui::test]
fn delete_does_nothing_to_the_tree_behind_the_settings(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Behind");
    std::fs::write(arke_project::docs_dir(&project.root).join("a.txt"), b"x").unwrap();
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-a.txt");
    press_drawn(cx, "project-row-a.txt".into());
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    cx.simulate_keystrokes("delete");
    let_refresh(cx);
    assert!(
        !shell
            .ops
            .lock()
            .iter()
            .any(|op| matches!(op, FileOp::Delete { .. })),
        "the file behind the settings is not deleted"
    );
}

#[gpui::test]
fn a_file_that_was_not_deleted_after_all_keeps_its_sign_off(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Kept");
    let file = arke_project::docs_dir(&project.root).join("signed.txt");
    std::fs::write(&file, b"signed").unwrap();
    arke_project::set_sign_mark(&project.root, &file, &project_actor(), "preparer", true).unwrap();
    // The shell here deletes nothing, as when the question Windows asks is answered with No.
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-signed.txt");
    press_drawn(cx, "project-row-signed.txt".into());
    cx.simulate_keystrokes("delete");
    press_drawn(cx, "project-delete-yes".into());
    wait_for(cx, "the delete is asked for", || {
        !shell.ops.lock().is_empty()
    });
    let_refresh(cx);
    assert_eq!(arke_project::load_signoffs(&project.root).len(), 1);
}

#[gpui::test]
fn applying_tags_to_several_steps_leaves_untouched_tags_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Some Tags");
    let who = project_actor();
    let list = planning_list(&project);
    let steps = arke_project::load_checklist(&list).unwrap().groups[0]
        .steps
        .clone();
    for name in ["Cash", "Tax"] {
        arke_project::save_project_tag(&project.root, &who, None, name, "*", 0).unwrap();
    }
    arke_project::set_step_tags(&list, &[(steps[0].id.clone(), vec![1])], None, &who).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &steps[0].id);
    press_drawn(cx, "bar-author-mode".into());
    cx.simulate_keystrokes("ctrl-a");
    let row = cx
        .debug_bounds(drawn(format!("project-step-{}", steps[0].id)))
        .unwrap();
    let at = row.origin + gpui::point(gpui::px(4.), gpui::px(4.));
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    wait_for_row(cx, "step-menu-tags");
    press_drawn(cx, "step-menu-tags".into());
    assert!(cx.debug_bounds("project-tag-dialog").is_some());
    press_drawn(cx, "tag-custom".into());
    assert!(cx.debug_bounds("tag-color-back").is_some());
    cx.simulate_keystrokes("escape");
    assert!(
        cx.debug_bounds("tag-color-back").is_none(),
        "back to the tags"
    );
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("project-tag-dialog").is_none());
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    wait_for_row(cx, "step-menu-tags");
    press_drawn(cx, "step-menu-tags".into());
    press_drawn(cx, "tag-pick-2".into());
    press_drawn(cx, "tag-save".into());
    let tags = || -> Vec<Vec<u64>> {
        arke_project::load_checklist(&list).unwrap().groups[0]
            .steps
            .iter()
            .map(|step| step.tags.clone())
            .collect()
    };
    wait_for(cx, "both steps are tagged", || {
        tags().iter().all(|tags| tags.contains(&2))
    });
    assert_eq!(tags(), [vec![1, 2], vec![2]]);
}

#[gpui::test]
fn dragging_a_file_still_orders_and_moves_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Drag");
    let docs = arke_project::docs_dir(&project.root);
    for name in ["a.txt", "b.txt"] {
        std::fs::write(docs.join(name), b"x").unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let drag = |cx: &mut VisualTestContext, from: &'static str, over: &'static str| {
        wait_for_row(cx, from);
        let start = cx.debug_bounds(from).unwrap().center();
        let row = cx.debug_bounds(over).unwrap();
        // The top of a file is above it; a folder is dropped into at its middle.
        let end = if over == "project-row-Planning" {
            row.center()
        } else {
            gpui::point(row.center().x, row.top() + gpui::px(3.))
        };
        let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_down(start, left, none);
        cx.simulate_mouse_move(start + gpui::point(gpui::px(8.), gpui::px(0.)), left, none);
        cx.simulate_mouse_move(end, left, none);
        cx.simulate_mouse_up(end, left, none);
        cx.run_until_parked();
    };
    drag(cx, "project-row-b.txt", "project-row-a.txt");
    wait_for(cx, "b.txt is above a.txt", || {
        tree_names(&project).ends_with(&["b.txt".to_owned(), "a.txt".to_owned()])
    });
    let_refresh(cx);
    drag(cx, "project-row-a.txt", "project-row-Planning");
    wait_for(cx, "a.txt is in the folder", || {
        docs.join("Planning").join("a.txt").is_file()
    });
}

#[gpui::test]
fn a_row_dragged_in_the_tree_shows_where_it_lands(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Tree Line");
    let docs = arke_project::docs_dir(&project.root);
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(docs.join(name), b"x").unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-c.txt");
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    let line = |cx: &mut VisualTestContext| cx.debug_bounds("project-drop-line");
    let row = |cx: &mut VisualTestContext, name| cx.debug_bounds(name).unwrap();
    let start = row(cx, "project-row-a.txt").center();
    cx.simulate_mouse_down(start, left, none);
    cx.simulate_mouse_move(start + gpui::point(gpui::px(8.), gpui::px(0.)), left, none);
    cx.run_until_parked();
    assert!(line(cx).is_none(), "on itself it stays");

    let c = row(cx, "project-row-c.txt");
    let above_c = gpui::point(start.x, c.top() + gpui::px(3.));
    cx.simulate_mouse_move(above_c, left, none);
    cx.run_until_parked();
    let shown = line(cx).expect("a line above c.txt");
    assert!((shown.center().y - c.top()).abs() <= gpui::px(2.));

    // Under every row: the end.
    cx.simulate_mouse_move(gpui::point(start.x, c.bottom() + gpui::px(30.)), left, none);
    cx.run_until_parked();
    let shown = line(cx).expect("a line under c.txt");
    assert!((shown.center().y - c.bottom()).abs() <= gpui::px(2.));

    cx.simulate_mouse_move(gpui::point(gpui::px(900.), start.y), left, none);
    cx.run_until_parked();
    assert!(line(cx).is_none(), "beside the tree it lands nowhere");

    // Ctrl copies, to the same place.
    let ctrl = gpui::Modifiers::control();
    cx.simulate_modifiers_change(ctrl);
    cx.simulate_mouse_move(above_c, left, ctrl);
    cx.simulate_mouse_up(above_c, left, ctrl);
    cx.run_until_parked();
    wait_for(cx, "the copy is above c.txt", || {
        let names = tree_names(&project);
        let at = names.iter().position(|name| name == "c.txt").unwrap();
        names.len() > 3 && names[at - 1] != "b.txt" && names[at - 2] == "b.txt"
    });
    cx.run_until_parked();
    assert!(line(cx).is_none());
}

#[gpui::test]
fn two_different_answers_to_one_step_are_not_settled_silently(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Clash");
    let eleni = colleague(&project);
    let list = planning_list(&project);
    let step = first_step(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    type_comment(cx, &step.id, "Mine");
    let answer = arke_project::StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: None,
        comment: "Theirs".into(),
        complete: false,
    };
    arke_project::save_answers(&list, &[answer], &eleni).unwrap();
    wait_for_refresh(cx, "project-conflict");
    let now = first_step(&list);
    assert_eq!(now.answer.comment, "Theirs");
    // Once both say the same there is nothing left to settle.
    let agreed = arke_project::StepPatch {
        step_id: step.id,
        expected_revision: now.answer.revision,
        value: None,
        comment: "Mine".into(),
        complete: false,
    };
    arke_project::save_answers(&list, &[agreed], &eleni).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.debug_bounds("project-conflict").is_some() {
        assert!(Instant::now() < deadline, "the notice goes");
        let_refresh(cx);
    }
}

#[gpui::test]
fn an_undo_that_failed_can_be_tried_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Again");
    let file = arke_project::docs_dir(&project.root).join("signed.txt");
    std::fs::write(&file, b"signed").unwrap();
    arke_project::set_sign_mark(&project.root, &file, &project_actor(), "preparer", true).unwrap();
    let signed = arke_project::load_signoffs(&project.root);
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    *shell.on_op.lock() = Some(Box::new(|op| {
        if let FileOp::Delete { paths, .. } = op {
            for path in paths {
                let _ = std::fs::remove_file(path);
            }
        }
    }));
    wait_for_row(cx, "project-row-signed.txt");
    press_drawn(cx, "project-row-signed.txt".into());
    cx.simulate_keystrokes("delete");
    press_drawn(cx, "project-delete-yes".into());
    wait_for(cx, "the file is deleted", || {
        arke_project::load_signoffs(&project.root).is_empty()
    });
    let_refresh(cx);
    let failing = |on| {
        shell
            .fail_undo
            .store(on, std::sync::atomic::Ordering::Relaxed);
    };
    failing(true);
    cx.simulate_keystrokes("ctrl-z");
    wait_for(cx, "the undo is tried", || shell.undone.lock().len() == 1);
    let_refresh(cx);
    failing(false);
    std::fs::write(&file, b"signed").unwrap();
    cx.simulate_keystrokes("ctrl-z");
    wait_for(cx, "the sign-off is back", || {
        arke_project::load_signoffs(&project.root) == signed
    });
}

#[gpui::test]
fn opening_another_checklist_saves_a_comment_beside_a_colleagues_answer(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Leaving");
    let eleni = colleague(&project);
    let list = planning_list(&project);
    let step = first_step(&list);
    let other = arke_project::create_checklist(
        &project.root,
        &arke_project::docs_dir(&project.root),
        "Other",
        &project_actor(),
    )
    .unwrap();
    let other_step = first_step(&other).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    type_comment(cx, &step.id, "Mine");
    let yes = Some(arke_project::AnswerValue::Choice("yes".into()));
    let answer = arke_project::StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: yes.clone(),
        comment: String::new(),
        complete: false,
    };
    arke_project::save_answers(&list, &[answer], &eleni).unwrap();
    let at = cx.debug_bounds("project-row-Other.list").unwrap().center();
    for click_count in [1, 2] {
        let (button, modifiers) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            modifiers,
            button,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            modifiers,
            button,
            click_count,
        });
    }
    wait_for_row(cx, drawn(format!("project-step-{other_step}")));
    let_refresh(cx);
    let saved = first_step(&list).answer;
    assert_eq!((saved.value, saved.comment.as_str()), (yes, "Mine"));
}

#[gpui::test]
fn closing_the_project_saves_a_comment_beside_a_colleagues_answer(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Closing");
    let eleni = colleague(&project);
    let list = planning_list(&project);
    let step = first_step(&list);
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    type_comment(cx, &step.id, "Mine");
    let yes = Some(arke_project::AnswerValue::Choice("yes".into()));
    let answer = arke_project::StepPatch {
        step_id: step.id.clone(),
        expected_revision: step.answer.revision,
        value: yes.clone(),
        comment: String::new(),
        complete: false,
    };
    arke_project::save_answers(&list, &[answer], &eleni).unwrap();
    ws.update_in(cx, |ws, window, cx| {
        // The project is in the second tab, beside the folder it was opened from.
        ws.close_tab(1, window, cx);
    });
    let_refresh(cx);
    let saved = first_step(&list).answer;
    assert_eq!((saved.value, saved.comment.as_str()), (yes, "Mine"));
}

/// The selected steps, in the order of the checklist.
fn ticked(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> Vec<String> {
    ws.update(cx, |ws, cx| ws.selected_steps_for_test(cx))
}

#[gpui::test]
fn the_left_box_selects_steps_and_the_right_one_completes_them(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Boxes");
    let list = planning_list(&project);
    let ids = step_ids(&list);
    let kind = arke_project::AnswerType::YesNo;
    arke_project::update_step(&list, &ids[0], "1", "Seen?", kind, &project_actor()).unwrap();
    let (ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    *shell.clock.lock() = Some([2026, 12, 26, 9, 5, 0]);
    open_planning(cx, &ids[0]);
    press_drawn(cx, format!("select-{}", ids[0]));
    press_drawn(cx, format!("select-{}", ids[1]));
    assert_eq!(ticked(cx, &ws), ids[..2]);
    press_drawn(cx, format!("select-{}", ids[0]));
    assert_eq!(ticked(cx, &ws), ids[1..2]);
    let_refresh(cx);
    assert!(
        !first_step(&list).answer.complete,
        "selecting completes nothing"
    );

    let stamp = drawn(format!("project-step-stamp-{}", ids[0]));
    assert!(cx.debug_bounds(stamp).is_none());
    press_drawn(cx, format!("done-{}", ids[0]));
    let_refresh(cx);
    assert!(!first_step(&list).answer.complete, "it has no answer yet");
    press_drawn(cx, format!("{}-yes", ids[0]));
    press_drawn(cx, format!("done-{}", ids[0]));
    wait_for(cx, "the step is complete", || {
        first_step(&list).answer.complete
    });
    wait_for_row(cx, stamp);
    assert_eq!(ticked(cx, &ws), ids[1..2], "completing selects nothing");
    let at = |cx: &mut VisualTestContext, id: String| cx.debug_bounds(drawn(id)).unwrap();
    let row = at(cx, format!("project-step-{}", ids[0]));
    let select = at(cx, format!("select-{}", ids[0]));
    let done = at(cx, format!("done-{}", ids[0]));
    let open = at(cx, format!("done-{}", ids[1]));
    let stamp = cx.debug_bounds(stamp).unwrap();
    assert!(select.right() < row.center().x && row.center().x < done.left());
    assert!(done.right() <= stamp.left() && stamp.right() <= row.right());
    assert_eq!(done.left(), open.left(), "the boxes are under each other");
    let day = ws.update(cx, |ws, cx| ws.step_day_for_test(1, cx));
    assert_eq!(day, "26/12/2026");
}

#[gpui::test]
fn a_step_is_selected_anywhere_on_its_line_in_author_mode(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Whole Line");
    let ids = step_ids(&planning_list(&project));
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &ids[0]);
    press_drawn(cx, "bar-author-mode".into());
    cx.simulate_resize(gpui::size(gpui::px(1800.), gpui::px(900.)));
    cx.run_until_parked();
    let row = |cx: &mut VisualTestContext, id: &str| {
        cx.debug_bounds(drawn(format!("project-step-{id}")))
            .unwrap()
    };
    let field = cx
        .debug_bounds(drawn(format!("project-step-text-wrap-{}", ids[1])))
        .unwrap();
    let kind = cx
        .debug_bounds(drawn(format!("project-step-types-{}", ids[1])))
        .unwrap();
    assert!(
        field.right() < kind.left() - gpui::px(8.),
        "room beside the field"
    );
    let y = row(cx, &ids[1]).center().y;
    for x in [
        field.center().x,
        field.right() + gpui::px(4.),
        kind.left() - gpui::px(4.),
        row(cx, &ids[1]).right() - gpui::px(4.),
    ] {
        let first = row(cx, &ids[0]);
        cx.simulate_click(
            gpui::point(first.right() - gpui::px(4.), first.center().y),
            gpui::Modifiers::none(),
        );
        assert_eq!(ticked(cx, &ws), ids[..1]);
        cx.simulate_click(gpui::point(x, y), gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(ticked(cx, &ws), ids[1..2], "at {x:?}");
    }
}

#[gpui::test]
fn the_arrow_keys_move_through_the_steps_in_both_modes(cx: &mut TestAppContext) {
    for author in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Arrows");
        let list = planning_list(&project);
        for _ in 0..25 {
            arke_project::add_step(&list, None, &project_actor()).unwrap();
        }
        let ids = step_ids(&list);
        let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        cx.update(|window, _| window.activate_window());
        open_planning(cx, &ids[0]);
        if author {
            press_drawn(cx, "bar-author-mode".into());
        }
        cx.simulate_keystrokes("down");
        assert_eq!(ticked(cx, &ws), ids[..1], "author mode: {author}");
        cx.simulate_keystrokes("down down up");
        assert_eq!(ticked(cx, &ws), ids[1..2]);
        cx.simulate_keystrokes("shift-down");
        assert_eq!(ticked(cx, &ws), ids[1..3]);
        cx.simulate_keystrokes("up up up up");
        assert_eq!(ticked(cx, &ws), ids[..1], "the first step stays");
        // Past the last one on screen, the list scrolls along.
        for _ in 0..ids.len() + 2 {
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
        }
        let bottom_step = ids.last().unwrap();
        assert_eq!(ticked(cx, &ws), std::slice::from_ref(bottom_step));
        let row = cx
            .debug_bounds(drawn(format!("project-step-{bottom_step}")))
            .unwrap();
        let bottom = cx.update(|window, _| window.viewport_size().height);
        assert!(row.top() > gpui::px(0.) && row.bottom() <= bottom);
    }
}

/// Where the page has less room than the text of a step takes, its field gets higher.
#[gpui::test]
fn the_text_of_a_step_is_seen_whole_in_a_narrow_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Narrow");
    let ids = step_ids(&planning_list(&project));
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &ids[0]);
    press_drawn(cx, "bar-author-mode".into());
    let field = drawn(format!("project-step-text-wrap-{}", ids[0]));
    let mut heights = Vec::new();
    for width in [1800., 1184.] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(800.)));
        cx.run_until_parked();
        let row = cx.debug_bounds(drawn(format!("project-step-{}", ids[0])));
        let (row, field) = (row.unwrap(), cx.debug_bounds(field).unwrap());
        assert!(field.right() <= row.right() && field.bottom() <= row.bottom());
        heights.push(field.size.height);
    }
    assert!(heights[1] > heights[0] * 1.4, "{heights:?}");
}

#[gpui::test]
fn arrows_in_a_step_field_go_to_the_field_of_the_next_step(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Fields");
    let list = planning_list(&project);
    let ids = step_ids(&list);
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    // Wide enough for each text to be on one line: in a higher field they go by its lines first.
    cx.simulate_resize(gpui::size(gpui::px(1800.), gpui::px(800.)));
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &ids[0]);
    press_drawn(cx, "bar-author-mode".into());
    press_drawn(cx, format!("project-step-text-wrap-{}", ids[0]));
    assert_eq!(ticked(cx, &ws), ids[..1]);
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_eq!(ticked(cx, &ws), ids[1..2]);
    cx.simulate_input("Second ");
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(ticked(cx, &ws), ids[..1]);
    wait_for(cx, "the text typed in the second step is saved", || {
        let saved = arke_project::load_checklist(&list).unwrap();
        saved.step(&ids[1]).unwrap().text.contains("Second ")
            && !saved.step(&ids[0]).unwrap().text.contains("Second ")
    });
}

pub(super) fn step_ids(list: &std::path::Path) -> Vec<String> {
    arke_project::load_checklist(list)
        .unwrap()
        .groups
        .iter()
        .flat_map(|group| group.steps.iter().map(|step| step.id.clone()))
        .collect()
}

#[gpui::test]
fn steps_are_reordered_in_author_mode_only(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Fixed Order");
    let list = planning_list(&project);
    answer_all(&list);
    let ids = step_ids(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &ids[0]);
    let drag = |cx: &mut VisualTestContext| {
        let row = |cx: &mut VisualTestContext, id: &str| {
            cx.debug_bounds(drawn(format!("project-step-{id}")))
                .unwrap()
        };
        let (from, over) = (row(cx, &ids[0]), row(cx, &ids[1]));
        let start = from.origin + gpui::point(gpui::px(4.), gpui::px(4.));
        let end = gpui::point(start.x, over.bottom() - gpui::px(3.));
        let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_down(start, left, none);
        cx.simulate_mouse_move(end, left, none);
        cx.simulate_mouse_up(end, left, none);
        let_refresh(cx);
    };
    drag(cx);
    assert_eq!(step_ids(&list), ids, "user mode");
    // Every step complete: nothing in the steps themselves tells the modes apart.
    cx.simulate_keystrokes("ctrl-a");
    press_drawn(cx, "bar-complete-steps".into());
    wait_for(cx, "every step is complete", || {
        all_steps(&list).iter().all(|step| step.answer.complete)
    });
    let_refresh(cx);
    drag(cx);
    assert_eq!(step_ids(&list), ids, "complete, in user mode");
    press_drawn(cx, "bar-author-mode".into());
    assert!(cx.debug_bounds("project-author-badge").is_some());
    press_drawn(cx, "bar-author-mode".into());
    assert!(cx.debug_bounds("project-author-badge").is_none());
    drag(cx);
    assert_eq!(step_ids(&list), ids, "back in user mode");
    press_drawn(cx, "bar-author-mode".into());
    drag(cx);
    assert_ne!(step_ids(&list), ids, "author mode");
}

/// "Complete no exceptions" signs the step off and closes it; "Complete see comment" opens its
/// comment and leaves the signing to whoever wrote it.
#[gpui::test]
fn completing_without_exceptions_signs_the_step_and_closes_it(cx: &mut TestAppContext) {
    use arke_project::{AnswerType, AnswerValue};
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Exceptions");
    let list = planning_list(&project);
    let mut saved = arke_project::load_checklist(&list).unwrap();
    for step in &mut saved.groups[0].steps {
        step.answer_type = AnswerType::Completion;
    }
    std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
    let ids = step_ids(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &ids[0]);
    let comment = |id: &str| drawn(format!("project-step-comment-wrap-{id}"));
    let row = cx
        .debug_bounds(drawn(format!("project-step-{}", ids[0])))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(90.), row.size.height / 2.),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(cx.debug_bounds(comment(&ids[0])).is_some(), "it is open");
    press_drawn(cx, format!("{}-{}", ids[0], arke_project::NO_EXCEPTIONS));
    wait_for(cx, "the step is signed", || {
        let answer = &all_steps(&list)[0].answer;
        answer.complete && answer.initials.is_some() && answer.completed_at.is_some()
    });
    assert_eq!(
        all_steps(&list)[0].answer.value,
        Some(AnswerValue::Choice(arke_project::NO_EXCEPTIONS.into()))
    );
    assert!(cx.debug_bounds(comment(&ids[0])).is_none(), "it is closed");
    let_refresh(cx);

    let second = cx
        .debug_bounds(drawn(format!("project-step-{}", ids[1])))
        .unwrap();
    assert!(
        second.size.height < gpui::px(120.),
        "its text has room: {second:?}"
    );
    press_drawn(cx, format!("{}-{}", ids[1], arke_project::SEE_COMMENT));
    wait_for(cx, "the step is answered", || {
        all_steps(&list)[1].answer.value.is_some()
    });
    assert!(!all_steps(&list)[1].answer.complete);
    assert!(cx.debug_bounds(comment(&ids[1])).is_some(), "it is opened");
    cx.simulate_input("Stock was recounted");
    press_drawn(cx, format!("project-step-done-{}", ids[1]));
    wait_for(cx, "it is signed with its comment", || {
        let answer = &all_steps(&list)[1].answer;
        answer.complete && answer.comment == "Stock was recounted"
    });
}

#[gpui::test]
fn completing_the_selected_steps_leaves_those_without_an_answer(cx: &mut TestAppContext) {
    use arke_project::{AnswerType, AnswerValue};
    for author in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Yes");
        let list = planning_list(&project);
        for _ in 0..3 {
            arke_project::add_step(&list, None, &project_actor()).unwrap();
        }
        // Yes/No, Yes/No/N/A, text, and one answered No already.
        let mut saved = arke_project::load_checklist(&list).unwrap();
        let kinds = [
            AnswerType::YesNo,
            AnswerType::YesNoNa,
            AnswerType::Text,
            AnswerType::YesNo,
        ];
        let ids = step_ids(&list);
        for (id, kind) in ids.iter().zip(kinds) {
            saved.step_mut(id).unwrap().answer_type = kind;
        }
        saved.step_mut(&ids[3]).unwrap().answer.value = Some(AnswerValue::Choice("no".into()));
        std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        open_planning(cx, &ids[0]);
        if author {
            press_drawn(cx, "bar-author-mode".into());
        }
        cx.simulate_keystrokes("ctrl-a");
        press_drawn(cx, "bar-complete-steps".into());
        // An author gives no answers, and nobody can give a text for someone else.
        let done = [!author, !author, false, true];
        let complete = || {
            let steps = all_steps(&list).into_iter().take(4);
            steps.map(|step| step.answer.complete).collect::<Vec<_>>()
        };
        wait_for(cx, "those with an answer to be complete", || {
            complete() == done
        });
        let answers: Vec<_> = all_steps(&list)
            .into_iter()
            .take(4)
            .map(|step| step.answer.value)
            .collect();
        let choice = |text: &str| Some(AnswerValue::Choice(text.into()));
        let given = if author { None } else { choice("yes") };
        assert_eq!(answers, [given.clone(), given, None, choice("no")]);
    }
}

fn all_steps(list: &std::path::Path) -> Vec<arke_project::Step> {
    arke_project::load_checklist(list)
        .unwrap()
        .groups
        .into_iter()
        .flat_map(|group| group.steps)
        .collect()
}

#[gpui::test]
fn a_group_left_without_steps_takes_them_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Empty Group");
    let list = planning_list(&project);
    arke_project::add_group(&list, "Second", &project_actor()).unwrap();
    let mut saved = arke_project::load_checklist(&list).unwrap();
    let mut moving = saved.groups[0].steps.pop().unwrap();
    moving.id = "only-step".into();
    saved.groups[1].steps = vec![moving];
    std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
    let first = saved.groups[0].steps[0].id.clone();
    let second = drawn(format!("project-group-{}", saved.groups[1].id));
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    open_planning(cx, &first);
    press_drawn(cx, "bar-author-mode".into());
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    let in_second = || -> Vec<String> {
        arke_project::load_checklist(&list).unwrap().groups[1]
            .steps
            .iter()
            .map(|step| step.id.clone())
            .collect()
    };
    let press = |cx: &mut VisualTestContext, step: &str| {
        let row = cx
            .debug_bounds(drawn(format!("project-step-{step}")))
            .unwrap();
        let at = row.origin + gpui::point(gpui::px(4.), gpui::px(4.));
        cx.simulate_mouse_down(at, left, none);
    };

    press(cx, "only-step");
    let over = cx
        .debug_bounds(drawn(format!("project-step-{first}")))
        .unwrap();
    let at = over.origin + gpui::point(gpui::px(4.), gpui::px(3.));
    cx.simulate_mouse_move(at, left, none);
    cx.simulate_mouse_up(at, left, none);
    wait_for(cx, "the second group is empty", || in_second().is_empty());
    let_refresh(cx);

    // Back into the empty group, then another above it, by the heading both times.
    for (step, now) in [
        ("only-step", vec!["only-step".to_owned()]),
        (&first, vec![first.clone(), "only-step".to_owned()]),
    ] {
        press(cx, step);
        let heading = cx.debug_bounds(second).unwrap().center();
        cx.simulate_mouse_move(heading, left, none);
        cx.run_until_parked();
        assert!(cx.debug_bounds("project-step-drop-line").is_some());
        cx.simulate_mouse_up(heading, left, none);
        wait_for(cx, "the step is in the second group", || in_second() == now);
        let_refresh(cx);
        assert!(cx.debug_bounds("project-step-drop-line").is_none());
    }
}

/// Presses the left button at `from`, takes it to `to` and lets go, as a hand does.
pub(super) fn drag_over(
    cx: &mut VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
) {
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_down(from, left, none);
    cx.simulate_mouse_move(from + gpui::point(gpui::px(8.), gpui::px(0.)), left, none);
    cx.simulate_mouse_move(to, left, none);
    cx.simulate_mouse_up(to, left, none);
    cx.run_until_parked();
}

#[gpui::test]
fn the_end_of_a_long_tree_can_be_worked_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Far Rows");
    let docs = arke_project::docs_dir(&project.root);
    for ix in 0..160 {
        std::fs::write(docs.join(format!("file {ix:03}.txt")), b"x").unwrap();
    }
    let name = |ix: usize| drawn(format!("project-row-file {ix:03}.txt"));
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, name(0));
    let_refresh(cx);
    let tree = cx.debug_bounds("project-tree").unwrap();

    // The arrow keys take the selection past what is drawn, and the tree along.
    press_drawn(cx, "project-row-file 000.txt".into());
    for _ in 0..70 {
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
    }
    let row = cx.debug_bounds(name(70)).expect("the selected row");
    assert!(row.top() >= tree.top() && row.bottom() <= tree.bottom());

    // A selected row that is no longer drawn still takes the keys.
    wheel(cx, tree.center(), 1_000_000.);
    assert!(cx.debug_bounds(name(70)).is_none());
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    next_frames(cx);
    let row = cx.debug_bounds(name(71)).expect("the tree went back");
    assert!(row.top() >= tree.top() && row.bottom() <= tree.bottom());

    // A name being typed is kept while its row is scrolled away.
    cx.simulate_keystrokes("f2");
    let_refresh(cx);
    cx.simulate_input("ren");
    wheel(cx, tree.center(), -1_000_000.);
    cx.simulate_input("amed");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "the file has the name typed", || {
        docs.join("renamed.txt").is_file() && !docs.join("file 071.txt").exists()
    });
    let_refresh(cx);

    // Rows at the end are put in order and moved into a folder.
    wheel(cx, tree.center(), -1_000_000.);
    let (from, over) = (
        cx.debug_bounds(name(159)).unwrap(),
        cx.debug_bounds(name(155)).unwrap(),
    );
    let above = gpui::point(over.center().x, over.top() + gpui::px(3.));
    drag_over(cx, from.center(), above);
    wait_for(cx, "file 159 is above file 155", || {
        let names = tree_names(&project);
        let at = |name: &str| names.iter().position(|held| held == name).unwrap();
        at("file 159.txt") + 1 == at("file 155.txt") && names.len() >= 160
    });

    // One held while the wheel goes to the start lands there.
    let_refresh(cx);
    wheel(cx, tree.center(), -1_000_000.);
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    let from = cx.debug_bounds(name(158)).unwrap().center();
    cx.simulate_mouse_down(from, left, none);
    cx.simulate_mouse_move(from - gpui::point(gpui::px(0.), gpui::px(9.)), left, none);
    wheel(cx, tree.center(), 1_000_000.);
    next_frames(cx);
    let end = cx.debug_bounds("project-row-Planning").unwrap().center();
    cx.simulate_mouse_move(end, left, none);
    cx.simulate_mouse_up(end, left, none);
    wait_for(cx, "file 158 is in the folder", || {
        docs.join("Planning").join("file 158.txt").is_file()
    });
}

#[gpui::test]
fn the_end_of_a_long_checklist_can_be_worked_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Far Steps");
    let list = planning_list(&project);
    let mut saved = arke_project::load_checklist(&list).unwrap();
    saved.groups.truncate(1);
    let made = saved.groups[0].steps[0].clone();
    saved.groups[0].steps = (0..80)
        .map(|ix| arke_project::Step {
            id: format!("s{ix:03}"),
            text: "Compare it with the ledger. ".repeat(1 + ix % 5 * 3),
            answer_type: arke_project::AnswerType::YesNo,
            ..made.clone()
        })
        .collect();
    std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
    let step = |ix: usize| drawn(format!("project-step-s{ix:03}"));
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, "s000");
    next_frames(cx);
    let view = cx.debug_bounds("project-body").unwrap();

    // A comment being typed is kept while its step is scrolled away.
    type_comment(cx, "s001", "Agreed ");
    wheel(cx, view.center(), -1_000_000.);
    next_frames(cx);
    cx.simulate_input("with Eleni");
    next_frames(cx);

    // From the first step to one at the end: those between are selected, drawn or not.
    wheel(cx, view.center(), 1_000_000.);
    next_frames(cx);
    press_drawn(cx, "select-s000".into());
    if !ticked(cx, &ws).contains(&"s000".to_owned()) {
        press_drawn(cx, "select-s000".into());
    }
    wait_for(cx, "the whole comment is saved", || {
        all_steps(&list)[1].answer.comment == "Agreed with Eleni"
    });
    wheel(cx, view.center(), -1_000_000.);
    next_frames(cx);
    let far = cx.debug_bounds(drawn("select-s078".into())).unwrap();
    cx.simulate_click(far.center(), gpui::Modifiers::shift());
    cx.run_until_parked();
    assert_eq!(ticked(cx, &ws).len(), 79);

    // Every step is completed, those out of view too.
    cx.simulate_keystrokes("ctrl-a");
    press_drawn(cx, "bar-complete-steps".into());
    wait_for(cx, "every step is complete", || {
        all_steps(&list).iter().all(|step| step.answer.complete)
    });
    let_refresh(cx);
    let kept = &all_steps(&list)[1].answer.comment;
    assert_eq!(kept, "Agreed with Eleni");

    // The author holds the last step, turns the wheel and lets go near the start.
    press_drawn(cx, "bar-author-mode".into());
    wheel(cx, view.center(), -1_000_000.);
    next_frames(cx);
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    let view = cx.debug_bounds("project-body").unwrap();
    let from = cx.debug_bounds(step(79)).unwrap();
    let hold = gpui::point(from.left() + gpui::px(4.), from.bottom() - gpui::px(4.));
    assert!(view.contains(&hold));
    cx.simulate_mouse_down(hold, left, none);
    cx.simulate_mouse_move(hold - gpui::point(gpui::px(0.), gpui::px(9.)), left, none);
    wheel(cx, view.center(), 1_000_000.);
    next_frames(cx);
    let over = cx.debug_bounds(step(1)).unwrap();
    let end = gpui::point(hold.x, over.bottom() - gpui::px(3.));
    assert!(view.contains(&end));
    cx.simulate_mouse_move(end, left, none);
    cx.simulate_mouse_up(end, left, none);
    wait_for(cx, "the last step is the third one", || {
        step_ids(&list)[..4] == ["s000", "s001", "s079", "s002"]
    });
}

/// Lets time go by with the pointer held still, until `there` is so.
pub(super) fn hold_until(
    cx: &mut VisualTestContext,
    what: &str,
    mut there: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for _ in 0..3000 {
        if there(cx) {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    panic!("held at the edge: {what}");
}

#[gpui::test]
fn a_row_held_at_the_edge_of_the_tree_scrolls_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Tree Edge");
    let docs = arke_project::docs_dir(&project.root);
    for ix in 0..50 {
        std::fs::write(docs.join(format!("file {ix:03}.txt")), b"x").unwrap();
    }
    let name = |ix: usize| drawn(format!("project-row-file {ix:03}.txt"));
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, name(0));
    let_refresh(cx);
    let tree = cx.debug_bounds("project-tree").unwrap();
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    let first = cx.debug_bounds(name(0)).unwrap();

    // Held a little above the bottom, the tree goes down to its end and stays there.
    let bottom = gpui::point(first.center().x, tree.bottom() - gpui::px(12.));
    cx.simulate_mouse_down(first.center(), left, none);
    cx.simulate_mouse_move(
        first.center() + gpui::point(gpui::px(8.), gpui::px(0.)),
        left,
        none,
    );
    cx.simulate_mouse_move(bottom, left, none);
    hold_until(cx, "the last row is in view", |cx| {
        cx.debug_bounds(name(49))
            .is_some_and(|row| row.bottom() <= tree.bottom())
    });
    // The pointer has not moved since: it lands beside the row that is under it now.
    for _ in 0..5 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(bottom, left, none);
    wait_for(cx, "file 000 is at the end", || {
        let names = tree_names(&project);
        let at = names
            .iter()
            .position(|held| held == "file 000.txt")
            .unwrap();
        at + 3 >= names.len()
    });
    let_refresh(cx);

    // Let go, nothing scrolls any more; back in the middle neither.
    wheel(cx, tree.center(), 1_000_000.);
    let still = cx.debug_bounds(name(1)).unwrap();
    cx.simulate_mouse_move(bottom, None, none);
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    assert_eq!(cx.debug_bounds(name(1)).unwrap(), still);
}

#[gpui::test]
fn a_step_held_at_the_edge_of_the_checklist_scrolls_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "List Edge");
    let list = planning_list(&project);
    let mut saved = arke_project::load_checklist(&list).unwrap();
    saved.groups.truncate(1);
    let made = saved.groups[0].steps[0].clone();
    saved.groups[0].steps = (0..34)
        .map(|ix| arke_project::Step {
            id: format!("s{ix:03}"),
            ..made.clone()
        })
        .collect();
    std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
    let step = |ix: usize| drawn(format!("project-step-s{ix:03}"));
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, "s000");
    next_frames(cx);
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    let corner = gpui::point(gpui::px(4.), gpui::px(4.));
    let rest = |cx: &mut VisualTestContext| {
        for _ in 0..20 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
        }
    };
    let view = cx.debug_bounds("project-body").unwrap();
    let bottom = view.bottom() - gpui::px(6.);

    // Steps stay in their order in user mode, so nothing is dragged and nothing scrolls.
    let from = cx.debug_bounds(step(0)).unwrap();
    let hold = from.origin + corner;
    cx.simulate_mouse_down(hold, left, none);
    cx.simulate_mouse_move(gpui::point(hold.x, bottom), left, none);
    rest(cx);
    assert_eq!(cx.debug_bounds(step(0)).unwrap(), from);
    cx.simulate_mouse_up(gpui::point(hold.x, bottom), left, none);
    cx.run_until_parked();

    press_drawn(cx, "bar-author-mode".into());
    next_frames(cx);
    wheel(cx, view.center(), 1_000_000.);
    next_frames(cx);
    // The author's bar takes some of the height.
    let view = cx.debug_bounds("project-body").unwrap();
    let bottom = view.bottom() - gpui::px(6.);
    let start = cx.debug_bounds(step(0)).unwrap();
    let hold = start.origin + corner;
    let at_edge = gpui::point(hold.x, bottom);

    // Let go beside the steps, the drag is over: the list stands still.
    cx.simulate_mouse_down(hold, left, none);
    cx.simulate_mouse_move(at_edge, left, none);
    rest(cx);
    assert_ne!(cx.debug_bounds(step(0)), Some(start), "it scrolls");
    let outside = gpui::point(view.left() - gpui::px(40.), bottom);
    cx.simulate_mouse_move(outside, left, none);
    cx.simulate_mouse_up(outside, left, none);
    cx.run_until_parked();
    wheel(cx, view.center(), 1_000_000.);
    next_frames(cx);
    cx.simulate_mouse_move(at_edge, None, none);
    rest(cx);
    assert_eq!(cx.debug_bounds(step(0)).unwrap(), start);
    assert_eq!(step_ids(&list)[0], "s000");

    // Down to the end, and let go where the pointer has been all along.
    cx.simulate_mouse_down(hold, left, none);
    cx.simulate_mouse_move(at_edge, left, none);
    hold_until(cx, "the last step is in view", |cx| {
        cx.debug_bounds(step(33))
            .is_some_and(|row| row.bottom() <= view.bottom())
    });
    rest(cx);
    let bottom_row = cx.debug_bounds(step(33)).unwrap();
    let on_last = gpui::point(hold.x, bottom_row.bottom() - gpui::px(3.));
    cx.simulate_mouse_move(on_last, left, none);
    cx.simulate_mouse_up(on_last, left, none);
    wait_for(cx, "the first step is the last one", || {
        step_ids(&list).last().is_some_and(|id| id == "s000")
    });
    let_refresh(cx);

    // And up again.
    wheel(cx, view.center(), -1_000_000.);
    next_frames(cx);
    let bottom_row = cx.debug_bounds(step(0)).unwrap();
    let top = gpui::point(hold.x, view.top() + gpui::px(6.));
    cx.simulate_mouse_down(bottom_row.origin + corner, left, none);
    cx.simulate_mouse_move(top, left, none);
    hold_until(cx, "the first step is in view", |cx| {
        cx.debug_bounds(step(1))
            .is_some_and(|row| row.top() >= view.top())
    });
    let over = cx.debug_bounds(step(1)).unwrap().origin + corner;
    cx.simulate_mouse_move(over, left, none);
    cx.simulate_mouse_up(over, left, none);
    wait_for(cx, "the step is back near the start", || {
        step_ids(&list)[..3].contains(&"s000".to_owned())
    });
}

#[gpui::test]
fn a_group_held_at_the_edge_of_the_checklist_scrolls_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Group Edge");
    let list = planning_list(&project);
    for title in ["Second", "Third"] {
        arke_project::add_group(&list, title, &project_actor()).unwrap();
    }
    let mut saved = arke_project::load_checklist(&list).unwrap();
    let made = saved.groups[0].steps[0].clone();
    let count = saved.groups.len();
    for (at, group) in saved.groups.iter_mut().enumerate() {
        group.steps = (0..10)
            .map(|ix| arke_project::Step {
                id: format!("g{at}s{ix:02}"),
                ..made.clone()
            })
            .collect();
    }
    std::fs::write(&list, serde_json::to_vec(&saved).unwrap()).unwrap();
    let moved = saved.groups[0].id.clone();
    let end = drawn(format!("project-step-g{}s09", count - 1));
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, "g0s00");
    press_drawn(cx, "bar-author-mode".into());
    next_frames(cx);
    let view = cx.debug_bounds("project-body").unwrap();
    let heading = cx
        .debug_bounds(drawn(format!("project-group-{moved}")))
        .unwrap();
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    let at_edge = gpui::point(heading.center().x, view.bottom() - gpui::px(20.));
    cx.simulate_mouse_down(heading.center(), left, none);
    cx.simulate_mouse_move(at_edge, left, none);
    hold_until(cx, "the last step is in view", |cx| {
        cx.debug_bounds(end)
            .is_some_and(|row| row.bottom() <= view.bottom())
    });
    for _ in 0..5 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(at_edge, left, none);
    wait_for(cx, "the first group is the last one", || {
        let groups = arke_project::load_checklist(&list).unwrap().groups;
        groups.len() == count && groups.last().unwrap().id == moved
    });
}

#[gpui::test]
fn search_results_follow_what_happens_to_the_files(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Fresh Hits");
    let file = arke_project::docs_dir(&project.root).join("ledger.txt");
    std::fs::write(&file, b"ledger").unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("ledger");
    wait_for_row(cx, "project-hit-0");
    std::fs::remove_file(&file).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.debug_bounds("project-hit-0").is_some() {
        assert!(
            Instant::now() < deadline,
            "a file that is gone leaves the results"
        );
        let_refresh(cx);
    }
}

#[gpui::test]
fn ctrl_z_brings_a_file_back_after_a_closed_checklist_lost_a_step(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Undo Both");
    let file = arke_project::docs_dir(&project.root).join("signed.txt");
    std::fs::write(&file, b"signed").unwrap();
    arke_project::set_sign_mark(&project.root, &file, &project_actor(), "preparer", true).unwrap();
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    *shell.on_op.lock() = Some(Box::new(|op| {
        if let FileOp::Delete { paths, .. } = op {
            for path in paths {
                let _ = std::fs::remove_file(path);
            }
        }
    }));
    wait_for_row(cx, "project-row-signed.txt");
    press_drawn(cx, "project-row-signed.txt".into());
    cx.simulate_keystrokes("delete");
    press_drawn(cx, "project-delete-yes".into());
    wait_for(cx, "the file is deleted", || {
        arke_project::load_signoffs(&project.root).is_empty()
    });
    let_refresh(cx);
    open_planning(cx, &step);
    press_drawn(cx, "bar-author-mode".into());
    let row = cx
        .debug_bounds(drawn(format!("project-step-{step}")))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(3.), gpui::px(3.)),
        gpui::Modifiers::none(),
    );
    cx.simulate_keystrokes("delete");
    wait_for(cx, "the step is deleted", || {
        let list = arke_project::load_checklist(&list).unwrap();
        list.step(&step).is_none()
    });
    let_refresh(cx);
    // Another item closes the checklist: its steps can't come back now, but the file can.
    press_drawn(cx, "project-row-Fieldwork".into());
    let_refresh(cx);
    std::fs::write(&file, b"signed").unwrap();
    cx.simulate_keystrokes("ctrl-z");
    wait_for(cx, "the sign-off of the file is back", || {
        !arke_project::load_signoffs(&project.root).is_empty()
    });
}

#[gpui::test]
fn deleted_steps_come_back_to_a_checklist_that_was_renamed_since(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Undo Renamed");
    let list = planning_list(&project);
    let step = first_step(&list).id;
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step);
    press_drawn(cx, "bar-author-mode".into());
    let row = cx
        .debug_bounds(drawn(format!("project-step-{step}")))
        .unwrap();
    cx.simulate_click(
        row.origin + gpui::point(gpui::px(3.), gpui::px(3.)),
        gpui::Modifiers::none(),
    );
    cx.simulate_keystrokes("delete");
    wait_for(cx, "the step is deleted", || {
        let list = arke_project::load_checklist(&list).unwrap();
        list.step(&step).is_none()
    });
    let_refresh(cx);
    // Moved elsewhere while it is open: the page follows the file.
    let moved = arke_project::docs_dir(&project.root).join("Planning.list");
    std::fs::rename(&list, &moved).unwrap();
    wait_for_refresh(cx, "project-row-Planning.list");
    for _ in 0..5 {
        let_refresh(cx);
    }
    cx.simulate_keystrokes("ctrl-z");
    wait_for(cx, "the step is back", || {
        let list = arke_project::load_checklist(&moved).unwrap();
        list.step(&step).is_some()
    });
}

#[test]
fn a_rule_reads_choices_in_the_interface_language_and_names_its_group() {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Rule Words");
    let path = planning_list(&project);
    let list = arke_project::load_checklist(&path).unwrap();
    let group = &list.groups[0];
    rust_i18n::set_locale("el-GR");
    let rule = arke_project::StepRule {
        id: String::new(),
        when: arke_project::RuleWhen::Equals("see_comment".to_owned()),
        targets: vec![group.id.clone()],
        tags: Vec::new(),
        cell: None,
        spots: Vec::new(),
    };
    let line = crate::workspace::project::rules::rule_line_with(
        &rule,
        &list,
        Some(&path),
        &[],
        &[],
        &[],
        &arke_project::NumberStyle::default(),
    );
    rust_i18n::set_locale("en");
    assert!(line.contains("δείτε το σχόλιο"), "{line}");
    assert!(line.contains(&group.title), "{line}");
    assert!(!line.contains(&group.id), "{line}");
}

#[gpui::test]
fn a_folder_closes_after_a_hidden_file_was_searched_for(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Hidden Hit");
    let me = project_actor();
    let folder = arke_project::docs_dir(&project.root).join("Fieldwork");
    let file = folder.join("ledger.txt");
    std::fs::write(&file, b"ledger").unwrap();
    std::fs::write(folder.join("shown.txt"), b"shown").unwrap();
    let state = arke_project::save_project_tag(&project.root, &me, None, "Later", "🏷️", 0).unwrap();
    let tag = state.tags.last().unwrap().id;
    arke_project::set_file_tags(&project.root, &file, &[tag], None, &me).unwrap();
    let list = planning_list(&project);
    let rule = arke_project::StepRule {
        id: String::new(),
        when: arke_project::RuleWhen::Incomplete,
        targets: Vec::new(),
        tags: vec![tag],
        cell: None,
        spots: Vec::new(),
    };
    arke_project::set_step_rules(&list, &first_step(&list).id, &[], vec![rule], &me).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-shown.txt");
    assert!(cx.debug_bounds("project-row-ledger.txt").is_none());
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("ledger");
    wait_for_row(cx, "project-search-state");
    let_refresh(cx);
    assert!(
        cx.debug_bounds("project-hit-0").is_none(),
        "what a rule hides is not found"
    );
    cx.simulate_keystrokes("escape");
    let_refresh(cx);
    press_drawn(cx, "project-row-Fieldwork".into());
    cx.simulate_keystrokes("left");
    let_refresh(cx);
    assert!(
        cx.debug_bounds("project-row-shown.txt").is_none(),
        "the folder stays closed"
    );
}

#[gpui::test]
fn the_button_that_closes_the_project_closes_its_tab(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Closed");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    assert!(cx.debug_bounds("project-page").is_some());
    press_drawn(cx, "bar-close-project".into());
    let_refresh(cx);
    assert!(cx.debug_bounds("project-page").is_none());
}

/// Names a new checklist, and says what the project then shows: the checklist's step, or an error.
fn name_new_checklist(cx: &mut TestAppContext, name: &str) -> (tempfile::TempDir, bool, bool) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Named");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    let folder = arke_project::docs_dir(&project.root).join("Planning");
    std::fs::write(folder.join("Taken.list"), b"taken").unwrap();
    press_drawn(cx, "project-row-Planning".into());
    let lists = || -> Vec<PathBuf> {
        let there = std::fs::read_dir(&folder).unwrap();
        let there = there.map(|entry| entry.unwrap().path());
        there
            .filter(|path| path.extension().is_some_and(|end| end == "list"))
            .collect()
    };
    let old = lists();
    press_drawn(cx, "bar-new".into());
    press_drawn(cx, "bar-new-checklist".into());
    let mut made = None;
    wait_for(cx, "the checklist is made", || {
        made = lists().into_iter().find(|path| !old.contains(path));
        made.is_some()
    });
    let step = first_step(&made.unwrap()).id;
    let_refresh(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(name);
    cx.simulate_keystrokes("enter");
    let_refresh(cx);
    let opened = cx
        .debug_bounds(drawn(format!("project-step-{step}")))
        .is_some();
    let error = cx.debug_bounds("project-error").is_some();
    assert_eq!(folder.join("Test1.list").exists(), name == "Test1");
    (dir, opened, error)
}

#[gpui::test]
fn a_new_checklist_opens_under_the_name_it_is_given(cx: &mut TestAppContext) {
    let (_dir, opened, error) = name_new_checklist(cx, "Test1");
    assert!(!error, "no error is shown");
    assert!(opened, "the checklist is open");
}

/// "New" in the bar and in the tree's menu make a report where Slide Reports is, which stays one
/// whatever it is called.
#[gpui::test]
fn a_project_gets_a_new_report(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Reported");
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    let folder = arke_project::docs_dir(&project.root).join("Planning");
    press_drawn(cx, "project-row-Planning".into());
    press_drawn(cx, "bar-new".into());
    assert!(cx.debug_bounds("bar-new-checklist").is_some());
    assert!(
        cx.debug_bounds("bar-new-report").is_none(),
        "nothing would open it"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell
        .reports
        .store(true, std::sync::atomic::Ordering::Relaxed);

    let made = folder.join(format!("{}.slidereport", t!("menu.new_slide_report")));
    press_drawn(cx, "bar-new".into());
    press_drawn(cx, "bar-new-report".into());
    wait_for(cx, "the report is made", || made.exists());
    assert_eq!(std::fs::read(&made).unwrap(), crate::reports::BLANK);
    let_refresh(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Memo");
    cx.simulate_keystrokes("enter");
    let_refresh(cx);
    let named = folder.join("Memo.slidereport");
    wait_for(cx, "it is renamed", || named.exists());
    assert!(!made.exists());

    let at = cx.debug_bounds("project-row-Planning").unwrap().center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.run_until_parked();
    press_drawn(cx, "project-menu-report".into());
    wait_for(cx, "another report is made", || made.exists());
}

#[gpui::test]
fn a_new_checklist_opens_and_says_why_it_kept_its_name(cx: &mut TestAppContext) {
    let (_dir, opened, error) = name_new_checklist(cx, "Taken");
    assert!(error, "the name is taken");
    assert!(opened, "the checklist is open");
}

/// Renames the open Planning checklist in the tree with a step's text half typed.
fn rename_open_planning(cx: &mut TestAppContext, elsewhere: bool) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Open Rename");
    let list = planning_list(&project);
    let step = first_step(&list);
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    open_planning(cx, &step.id);
    press_drawn(cx, "bar-author-mode".into());
    let field = drawn(format!("project-step-text-wrap-{}", step.id));
    let at = cx.debug_bounds(field).unwrap().origin + gpui::point(gpui::px(30.), gpui::px(16.));
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.simulate_input("Typed ");
    let row = cx.debug_bounds("project-row-Planning.list").unwrap();
    cx.simulate_mouse_down(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    wait_for_row(cx, "project-menu-rename");
    click_drawn(cx, "project-menu-rename");
    wait_for_row(cx, "place-rename-box");
    if elsewhere {
        let other = arke_project::Actor {
            account: "OFFICE\\nikos".into(),
            ..project_actor()
        };
        arke_project::mark_list_open(&list, &other).unwrap();
    }
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Plans");
    cx.simulate_keystrokes("enter");
    let_refresh(cx);
    let_refresh(cx);
    let error = cx.debug_bounds("project-error").is_some();
    assert_eq!(error, elsewhere, "only another person is a reason to wait");
    let now = if elsewhere {
        list
    } else {
        assert!(!list.exists());
        list.with_file_name("Plans.list")
    };
    assert!(first_step(&now).text.contains("Typed "), "it is saved");
    assert!(cx.debug_bounds(field).is_some(), "open, in author mode");
    // What is typed from here goes to the file where it now is.
    let at = cx.debug_bounds(field).unwrap().origin + gpui::point(gpui::px(30.), gpui::px(16.));
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.simulate_input("Later ");
    press_drawn(cx, "bar-author-mode".into());
    wait_for(cx, "the later text is saved", || {
        first_step(&now).text.contains("Later ")
    });
    assert!(cx.debug_bounds("project-error").is_none());
}

#[gpui::test]
fn an_open_checklist_is_renamed_and_stays_open(cx: &mut TestAppContext) {
    rename_open_planning(cx, false);
}

#[gpui::test]
fn a_checklist_someone_else_has_open_keeps_its_name(cx: &mut TestAppContext) {
    rename_open_planning(cx, true);
}

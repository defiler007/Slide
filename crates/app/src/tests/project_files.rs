// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Slide projects inside the file manager: opening and leaving them, previews of their files, and
//! files dragged into them from Windows and from Arke's own lists.

use std::io;
use std::sync::Arc;

use arke_core::fs::{DirIter, Fs, RealFs, WatchCallback};
use gpui::{ExternalPaths, FileDropEvent, Modifiers, MouseButton, px};

use super::projects::{
    Opened, become_role, drawn, first_step, let_refresh, open_parent, open_ready_project,
    planning_list, press_drawn, project_actor, ready_project, set_policies, tree_names, wait_for,
    wait_for_row,
};
use super::*;
use crate::explorer::{Explorer, PreviewBody};

fn docs(project: &arke_project::OpenProject) -> PathBuf {
    arke_project::docs_dir(&project.root)
}

fn put(path: PathBuf, text: &str) -> PathBuf {
    std::fs::write(&path, text).unwrap();
    path
}

fn center(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Point<gpui::Pixels> {
    cx.run_until_parked();
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
        .center()
}

/// Files dragged from Windows Explorer and let go at `at`.
fn drop_from_windows(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, paths: &[&Path]) {
    cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths(paths.iter().map(|p| p.to_path_buf()).collect()),
    });
    let near = at + gpui::point(px(1.), px(0.));
    cx.simulate_event(FileDropEvent::Pending { position: near });
    cx.run_until_parked();
    cx.simulate_event(FileDropEvent::Submit { position: near });
    cx.run_until_parked();
}

/// Lets anything a drop started come to an end, whether or not it should have started.
fn settle(cx: &mut VisualTestContext) {
    let_refresh(cx);
}

/// Drags `row` of the list in the first tab onto the project in the second and lets go on
/// `target` there.
fn drag_from_list(
    cx: &mut VisualTestContext,
    view: &Entity<Explorer>,
    row: usize,
    target: &'static str,
) {
    super::tab_drag::start_row_drag(cx, view, row);
    // The title bar's second tab comes forward under the drag.
    let tab = center(cx, "tab-1");
    super::tab_drag::move_to(cx, tab);
    cx.executor().advance_clock(crate::spring::SPRING_DELAY);
    cx.run_until_parked();
    wait_for_row(cx, target);
    let at = center(cx, target);
    super::tab_drag::move_to(cx, at);
    super::tab_drag::move_to(cx, at + gpui::point(px(1.), px(0.)));
    cx.simulate_mouse_up(
        at + gpui::point(px(1.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
}

fn row_of(cx: &mut VisualTestContext, view: &Entity<Explorer>, name: &str) -> usize {
    view.update(cx, |v, _| {
        names(v)
            .iter()
            .position(|held| held == name)
            .unwrap_or_else(|| panic!("{name} is listed"))
    })
}

/// What the preview of the project tab shows: the file and its text, if it is text.
fn shown(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> Option<(String, String)> {
    cx.run_until_parked();
    ws.update(cx, |ws, cx| {
        let pane = ws.active_view().read(cx).preview.clone();
        let preview = pane.read(cx);
        let shown = preview.shown()?;
        let text = match &shown.body {
            PreviewBody::Text { doc, .. } => doc.head_text(),
            PreviewBody::Markdown(view) => view.text_for_test(),
            PreviewBody::Image { width, height, .. } => format!("image {width}x{height}"),
            PreviewBody::Pdf(_) => "pdf".into(),
            PreviewBody::Loading(_) => "loading".into(),
            PreviewBody::Nothing => "nothing".into(),
            _ => "other".into(),
        };
        Some((shown.path.file_name()?.to_string_lossy().into_owned(), text))
    })
}

pub(super) fn wait_shown(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    name: &str,
    holds: impl Fn(&str) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.executor().advance_clock(Duration::from_millis(100));
        let now = shown(cx, ws);
        if now
            .as_ref()
            .is_some_and(|(file, text)| file == name && holds(text))
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {name}: {now:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn open_slide<'a>(
    cx: &'a mut TestAppContext,
    parent: &Path,
    project: &arke_project::OpenProject,
) -> Opened<'a> {
    let opened = open_parent(cx, &project.root, Arc::new(RealFs));
    let _ = parent;
    double_click_drawn(opened.3, drawn(format!("name:{}.slide", project.file.name)));
    wait_for_row(opened.3, "project-row-Planning");
    opened
}

// Projects in the file manager

#[gpui::test]
fn a_project_opens_from_the_list_and_back_and_forward_step_over_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Steps");
    let (ws, _view, shell, cx) = open_slide(cx, dir.path(), &project);
    assert!(
        shell.opened.lock().is_empty(),
        "Windows is not asked to open it"
    );
    ws.update_in(cx, |ws, window, cx| {
        let view = ws.active_view().clone();
        view.update(cx, |v, cx| v.go_back(&crate::explorer::GoBack, window, cx));
    });
    settle(cx);
    assert!(cx.debug_bounds("project-tree").is_none(), "Back leaves it");
    wait_for_row(cx, "name:Steps.slide");
    ws.update_in(cx, |ws, window, cx| {
        let view = ws.active_view().clone();
        view.update(cx, |v, cx| {
            v.go_forward(&crate::explorer::GoForward, window, cx);
        });
    });
    wait_for_row(cx, "project-row-Planning");
}

#[gpui::test]
fn a_project_that_was_left_lets_go_of_its_folder(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Free");
    put(docs(&project).join("note.txt"), "note");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-note.txt");
    press_drawn(cx, "project-row-note.txt".into());
    wait_shown(cx, &ws, "note.txt", |text| text.contains("note"));
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    settle(cx);
    let moved = dir.path().join("Elsewhere");
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Err(error) = std::fs::rename(&project.root, &moved) {
        assert!(Instant::now() < deadline, "the folder is in use: {error}");
        settle(cx);
    }
    assert!(!project.root.exists());
}

#[gpui::test]
fn leaving_a_project_shows_the_folders_own_preview_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Leave");
    put(docs(&project).join("inside.txt"), "inside the project");
    let (ws, _view, _shell, cx) = open_slide(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-inside.txt");
    press_drawn(cx, "project-row-inside.txt".into());
    wait_shown(cx, &ws, "inside.txt", |text| text.contains("inside"));
    ws.update_in(cx, |ws, window, cx| {
        let view = ws.active_view().clone();
        view.update(cx, |v, cx| v.go_back(&crate::explorer::GoBack, window, cx));
    });
    settle(cx);
    wait_for_row(cx, "name:Leave.slide");
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|settings| settings.preview_pane = true, cx);
        });
    });
    press_drawn(cx, "name:Leave.slide".into());
    wait_shown(cx, &ws, "Leave.slide", |text| text.contains("Leave"));
    let pane = cx.debug_bounds("preview-pane").expect("the preview pane");
    assert!(pane.size.width < px(600.), "a side column again: {pane:?}");
}

// Previews

#[gpui::test]
fn files_of_a_project_are_previewed_beside_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Look");
    let at = docs(&project);
    put(at.join("note.txt"), "first line\nsecond line");
    put(at.join("read.md"), "# Heading\n\ntext");
    put(at.join("empty.txt"), "");
    put(at.join("Σημείωση 1.txt"), "καλημέρα");
    std::fs::write(at.join("blob.bin"), [0u8, 159, 146, 150, 0, 1]).unwrap();
    image::RgbaImage::from_pixel(12, 7, image::Rgba([9, 9, 9, 255]))
        .save(at.join("dot.png"))
        .unwrap();
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let cases: [(&'static str, &str, &str); 5] = [
        ("project-row-note.txt", "note.txt", "second line"),
        ("project-row-read.md", "read.md", "Heading"),
        ("project-row-Σημείωση 1.txt", "Σημείωση 1.txt", "καλημέρα"),
        ("project-row-dot.png", "dot.png", "image 12x7"),
        ("project-row-note.txt", "note.txt", "first line"),
    ];
    for (row, name, holds) in cases {
        wait_for_row(cx, row);
        press_drawn(cx, row.into());
        wait_shown(cx, &ws, name, |text| text.contains(holds));
        assert!(cx.debug_bounds("project-error").is_none(), "{name}");
    }
    for name in ["empty.txt", "blob.bin"] {
        press_drawn(cx, format!("project-row-{name}"));
        wait_shown(cx, &ws, name, |text| text != "loading");
    }
}

#[gpui::test]
fn a_preview_follows_the_file_when_it_is_saved_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Resave");
    let file = put(docs(&project).join("note.txt"), "before");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-note.txt");
    press_drawn(cx, "project-row-note.txt".into());
    wait_shown(cx, &ws, "note.txt", |text| text.contains("before"));
    std::thread::sleep(Duration::from_millis(30));
    put(file, "after it was saved again");
    wait_shown(cx, &ws, "note.txt", |text| text.contains("after it was"));
}

#[gpui::test]
fn a_preview_of_a_file_deleted_elsewhere_goes_away(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Vanish");
    let file = put(docs(&project).join("note.txt"), "here");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-note.txt");
    press_drawn(cx, "project-row-note.txt".into());
    wait_shown(cx, &ws, "note.txt", |text| text.contains("here"));
    std::fs::remove_file(&file).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.debug_bounds("project-row-note.txt").is_some()
        || cx.debug_bounds("project-file-preview").is_some()
    {
        assert!(
            Instant::now() < deadline,
            "the row and the preview of a deleted file go: {:?}",
            shown(cx, &ws)
        );
        settle(cx);
    }
}

/// The real files, but asking about `slow.txt` takes a while, as on a network share.
struct SlowStat;

impl Fs for SlowStat {
    fn read_dir(&self, path: &Path) -> io::Result<DirIter> {
        RealFs.read_dir(path)
    }
    fn stat(&self, path: &Path) -> io::Result<arke_core::Entry> {
        if path.ends_with("slow.txt") {
            std::thread::sleep(Duration::from_millis(400));
        }
        RealFs.stat(path)
    }
    fn watch(&self, path: &Path, on_event: WatchCallback) -> io::Result<Box<dyn Send>> {
        RealFs.watch(path, on_event)
    }
    fn read(&self, path: &Path, max_len: u64) -> io::Result<Vec<u8>> {
        RealFs.read(path, max_len)
    }
    fn read_head(&self, path: &Path, len: u64) -> io::Result<Vec<u8>> {
        RealFs.read_head(path, len)
    }
    fn open(&self, path: &Path) -> io::Result<Box<dyn arke_core::fs::ReadSeek>> {
        RealFs.open(path)
    }
}

#[gpui::test]
fn a_slow_file_does_not_replace_the_preview_of_the_one_selected_after_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Slow");
    put(docs(&project).join("slow.txt"), "slow");
    put(docs(&project).join("quick.txt"), "quick");
    let (ws, _view, _shell, cx) = open_parent(cx, dir.path(), Arc::new(SlowStat));
    let slide = project.root.join("Slow.slide");
    ws.update_in(cx, |ws, window, cx| {
        ws.open_project_tab(0, slide, window, cx);
    });
    wait_for_row(cx, "project-row-slow.txt");
    settle(cx);
    press_drawn(cx, "project-row-slow.txt".into());
    press_drawn(cx, "project-row-quick.txt".into());
    std::thread::sleep(Duration::from_millis(900));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        shown(cx, &ws).map(|(name, _)| name).as_deref(),
        Some("quick.txt")
    );
}

#[gpui::test]
fn previewing_files_changes_nothing_in_the_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Same");
    let file = put(docs(&project).join("note.txt"), "signed");
    arke_project::set_sign_mark(&project.root, &file, &project_actor(), "preparer", true).unwrap();
    let marks = arke_project::load_signoffs(&project.root);
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-note.txt");
    press_drawn(cx, "project-row-note.txt".into());
    wait_shown(cx, &ws, "note.txt", |text| text.contains("signed"));
    settle(cx);
    assert_eq!(arke_project::load_signoffs(&project.root), marks);
    assert!(
        !arke_project::scan_integrity(&project.root)
            .values()
            .any(|state| matches!(state, arke_project::ItemIntegrity::Altered { .. }))
    );
}

// Dropped from Windows

#[gpui::test]
fn files_from_windows_land_in_the_folder_they_are_dropped_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Folders");
    let one = put(dir.path().join("one.txt"), "one");
    let two = put(dir.path().join("two.txt"), "two");
    let many = dir.path().join("Many");
    std::fs::create_dir_all(many.join("deep")).unwrap();
    put(many.join("deep").join("three.txt"), "three");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let at = center(cx, "project-row-Fieldwork");
    drop_from_windows(cx, at, &[&one, &many]);
    let work = docs(&project).join("Fieldwork");
    wait_for(cx, "both are in Fieldwork", || {
        work.join("one.txt").is_file() && work.join("Many/deep/three.txt").is_file()
    });
    wait_for_row(cx, "project-row-one.txt");
    // On a file: beside it.
    let at = center(cx, "project-row-one.txt");
    drop_from_windows(cx, at, &[&two]);
    wait_for(cx, "two is beside one", || work.join("two.txt").is_file());
    assert!(one.is_file() && two.is_file(), "a drop with no key copies");
    settle(cx);
    let rows = arke_project::list_tree(&project.root).unwrap();
    assert!(format!("{rows:?}").contains("three.txt"));
}

#[gpui::test]
fn a_viewer_or_an_archived_project_takes_no_dropped_files(cx: &mut TestAppContext) {
    for archived in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Closed");
        let incoming = put(dir.path().join("notes.txt"), "notes");
        if archived {
            arke_project::archive_project(&project.root, &project_actor()).unwrap();
        } else {
            become_role(&project, arke_project::Role::Viewer);
        }
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        for target in ["project-tree", "project-row-Planning"] {
            let at = center(cx, target);
            drop_from_windows(cx, at, &[&incoming]);
            settle(cx);
        }
        assert!(
            !docs(&project).join("notes.txt").exists()
                && !docs(&project).join("Planning/notes.txt").exists(),
            "archived: {archived}"
        );
    }
}

#[gpui::test]
fn a_file_dropped_on_a_group_heading_goes_into_the_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Groups");
    put(docs(&project).join("here.txt"), "here");
    let incoming = put(dir.path().join("notes.txt"), "notes");
    let (_ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|settings| settings.project_tree_group = "type".into(), cx);
        });
    });
    settle(cx);
    wait_for_row(cx, "project-row-TXT");
    let at = center(cx, "project-row-TXT");
    drop_from_windows(cx, at, &[&incoming]);
    settle(cx);
    assert!(
        docs(&project).join("notes.txt").is_file(),
        "{:?}",
        shell.ops()
    );
}

#[gpui::test]
fn files_grouped_by_status_have_short_headings(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Status");
    let file = put(docs(&project).join("note.txt"), "signed");
    arke_project::set_sign_mark(&project.root, &file, &project_actor(), "preparer", true).unwrap();
    std::fs::write(&file, "changed by another program").unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|settings| settings.project_tree_group = "status".into(), cx);
        });
    });
    settle(cx);
    wait_for_row(cx, "project-row-Changed");
}

#[gpui::test]
fn a_checklist_dropped_in_is_one_of_its_own(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Lists");
    let list = planning_list(&project);
    let copy = dir.path().join("Copied.list");
    std::fs::copy(&list, &copy).unwrap();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let at = center(cx, "project-row-Fieldwork");
    drop_from_windows(cx, at, &[&copy]);
    wait_for_row(cx, "project-row-Copied.list");
    settle(cx);
    let landed = docs(&project).join("Fieldwork").join("Copied.list");
    let (old, new) = (
        arke_project::load_checklist(&list).unwrap(),
        arke_project::load_checklist(&landed).unwrap(),
    );
    assert_ne!(old.id, new.id);
    assert_eq!(first_step(&list).text, first_step(&landed).text);
}

#[gpui::test]
fn a_press_let_go_beside_the_tree_does_not_join_a_later_drop(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Stale");
    let held = put(docs(&project).join("held.txt"), "held");
    let incoming = put(dir.path().join("notes.txt"), "notes");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-held.txt");
    let from = center(cx, "project-row-held.txt");
    let (left, none) = (MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_down(from, left, none);
    cx.simulate_mouse_move(from + gpui::point(px(9.), px(0.)), left, none);
    let beside = gpui::point(px(900.), px(600.));
    cx.simulate_mouse_move(beside, left, none);
    cx.simulate_mouse_up(beside, left, none);
    // The next thing over the tree is a drag from Windows, whose button is down.
    let at = center(cx, "project-row-Planning");
    drop_from_windows(cx, at, &[&incoming]);
    let planning = docs(&project).join("Planning");
    wait_for(cx, "the dropped file is there", || {
        planning.join("notes.txt").is_file()
    });
    settle(cx);
    assert!(held.is_file(), "the file pressed before stays where it was");
}

#[gpui::test]
fn files_dropped_over_the_settings_go_nowhere(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Covered");
    let incoming = put(dir.path().join("notes.txt"), "notes");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let at = center(cx, "project-row-Planning");
    press_drawn(cx, "bar-setup".into());
    press_drawn(cx, "setup-tab-access".into());
    drop_from_windows(cx, at, &[&incoming]);
    settle(cx);
    assert!(!format!("{:?}", arke_project::list_tree(&project.root)).contains("notes.txt"));
}

// Dragged from Arke's own lists

#[gpui::test]
fn a_file_dragged_from_a_list_is_copied_into_the_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Across");
    let file = put(dir.path().join("notes.txt"), "notes");
    let (ws, view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let row = row_of(cx, &view, "notes.txt");
    drag_from_list(cx, &view, row, "project-row-Fieldwork");
    let landed = docs(&project).join("Fieldwork").join("notes.txt");
    wait_for(cx, "the file is in the project", || landed.is_file());
    assert!(file.is_file(), "it is a copy");
    wait_for_row(cx, "project-row-notes.txt");
}

#[gpui::test]
fn a_viewer_cannot_drag_files_from_a_list_into_the_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Look Only");
    put(dir.path().join("notes.txt"), "notes");
    become_role(&project, arke_project::Role::Viewer);
    let (ws, view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let row = row_of(cx, &view, "notes.txt");
    drag_from_list(cx, &view, row, "project-row-Fieldwork");
    settle(cx);
    assert!(!docs(&project).join("Fieldwork").join("notes.txt").exists());
}

#[gpui::test]
fn the_structure_lock_holds_for_dropped_files_too(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Structure");
    set_policies(&project, |policies| policies.lock_structure = true);
    become_role(&project, arke_project::Role::Author);
    let incoming = put(dir.path().join("notes.txt"), "notes");
    let refused = arke_project::copy_item(
        &project.root,
        &incoming,
        &docs(&project).join("Fieldwork"),
        &project_actor(),
    )
    .is_err();
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let before = tree_names(&project);
    let at = center(cx, "project-tree");
    drop_from_windows(cx, at, &[&incoming]);
    settle(cx);
    assert_eq!(tree_names(&project) == before, refused);
}

#[gpui::test]
fn shift_moves_a_file_from_a_list_into_the_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Shift");
    let file = put(dir.path().join("notes.txt"), "notes");
    let (ws, view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let row = row_of(cx, &view, "notes.txt");
    super::tab_drag::start_row_drag(cx, &view, row);
    let tab = center(cx, "tab-1");
    super::tab_drag::move_to(cx, tab);
    cx.executor().advance_clock(crate::spring::SPRING_DELAY);
    wait_for_row(cx, "project-row-Fieldwork");
    let at = center(cx, "project-row-Fieldwork");
    cx.simulate_modifiers_change(Modifiers::shift());
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::shift());
    cx.run_until_parked();
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::shift());
    let landed = docs(&project).join("Fieldwork").join("notes.txt");
    wait_for(cx, "the file is in the project", || landed.is_file());
    assert!(!file.exists(), "it moved");
    wait_for_row(cx, "project-row-notes.txt");
}

#[gpui::test]
fn ctrl_dragging_in_the_tree_copies_and_a_viewer_moves_nothing(cx: &mut TestAppContext) {
    for viewer in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Ctrl");
        let file = put(docs(&project).join("a.txt"), "a");
        if viewer {
            become_role(&project, arke_project::Role::Viewer);
        }
        let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
        wait_for_row(cx, "project-row-a.txt");
        let from = center(cx, "project-row-a.txt");
        let to = center(cx, "project-row-Fieldwork");
        let ctrl = Modifiers::control();
        cx.simulate_modifiers_change(ctrl);
        cx.simulate_mouse_down(from, MouseButton::Left, ctrl);
        cx.simulate_mouse_move(from + gpui::point(px(9.), px(0.)), MouseButton::Left, ctrl);
        cx.simulate_mouse_move(to, MouseButton::Left, ctrl);
        cx.simulate_mouse_up(to, MouseButton::Left, ctrl);
        let copy = docs(&project).join("Fieldwork").join("a.txt");
        if viewer {
            settle(cx);
            assert!(!copy.exists());
        } else {
            wait_for(cx, "the copy is there", || copy.is_file());
        }
        assert!(file.is_file());
    }
}

#[gpui::test]
fn another_project_dropped_in_leaves_this_one_working(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Host");
    let other = ready_project(dir.path(), "Guest");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let at = center(cx, "project-row-Fieldwork");
    drop_from_windows(cx, at, &[&other.root]);
    let landed = docs(&project).join("Fieldwork").join("Guest");
    wait_for(cx, "the folder is there", || landed.is_dir());
    settle(cx);
    assert!(cx.debug_bounds("project-error").is_none());
    let list = planning_list(&project);
    arke_project::add_step(&list, None, &project_actor()).unwrap();
    assert_eq!(
        arke_project::open_project(&list).unwrap().root,
        project.root
    );
    assert!(planning_list(&other).is_file(), "the original stays");
}

#[gpui::test]
fn a_closed_project_tab_comes_back_with_its_files(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Reopen");
    put(docs(&project).join("note.txt"), "note");
    let (ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|window, _| window.activate_window());
    wait_for_row(cx, "project-row-note.txt");
    ws.update_in(cx, |ws, window, cx| ws.close_tab(1, window, cx));
    settle(cx);
    assert!(cx.debug_bounds("project-tree").is_none());
    cx.simulate_keystrokes("ctrl-shift-t");
    wait_for_row(cx, "project-row-note.txt");
    press_drawn(cx, "project-row-note.txt".into());
    wait_shown(cx, &ws, "note.txt", |text| text.contains("note"));
}

#[gpui::test]
fn a_right_button_drag_onto_the_project_asks_what_to_do(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Ask");
    let file = put(dir.path().join("notes.txt"), "notes");
    let (ws, view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let row = row_of(cx, &view, "notes.txt");
    let (bounds, height) = view.update(cx, |v, _| (v.list_bounds_for_test(), v.row_height()));
    let from = gpui::point(
        bounds.left() + px(60.),
        bounds.top() + height * (row as f32 + 0.5),
    );
    let (right, none) = (MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_down(from, right, none);
    cx.run_until_parked();
    cx.simulate_mouse_move(from + gpui::point(px(30.), px(4.)), right, none);
    cx.run_until_parked();
    let tab = center(cx, "tab-1");
    cx.simulate_mouse_move(tab, right, none);
    cx.run_until_parked();
    cx.executor().advance_clock(crate::spring::SPRING_DELAY);
    wait_for_row(cx, "project-row-Fieldwork");
    let at = center(cx, "project-row-Fieldwork");
    cx.simulate_mouse_move(at, right, none);
    cx.simulate_mouse_up(at, right, none);
    cx.run_until_parked();
    let over = ws.update(cx, |ws, _| ws.active_view().clone());
    assert!(
        over.update(cx, |v, _| v.context_menu.open.is_some()),
        "the menu opens over the project"
    );
    assert!(shell.ops().is_empty(), "nothing happens before choosing");
    cx.update(|window, cx| {
        over.update(cx, |v, cx| {
            v.run_menu_command(crate::explorer::MenuCommand::DropCopy, window, cx);
        });
    });
    let landed = docs(&project).join("Fieldwork").join("notes.txt");
    wait_for(cx, "the copy is in the project", || landed.is_file());
    assert!(file.is_file());
}

/// The names of the files at the top of the project, in the tree's order.
fn top_files(project: &arke_project::OpenProject) -> Vec<String> {
    arke_project::list_tree(&project.root)
        .unwrap()
        .children
        .into_iter()
        .filter(|item| !item.is_dir && !arke_project::is_list_path(&item.path))
        .map(|item| item.name)
        .collect()
}

/// How far the drop line is from the top edge of `row`.
fn line_above(cx: &mut VisualTestContext, row: &'static str) -> f32 {
    let line = cx.debug_bounds("project-drop-line").expect("a drop line");
    let row = cx.debug_bounds(row).unwrap();
    f32::from((line.center().y - row.top()).abs())
}

#[gpui::test]
fn files_from_windows_land_at_the_line_shown(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Line");
    for name in ["a.txt", "b.txt", "c.txt"] {
        put(docs(&project).join(name), name);
    }
    let one = put(dir.path().join("y.txt"), "y");
    let two = put(dir.path().join("x.txt"), "x");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-b.txt");
    assert!(cx.debug_bounds("project-drop-line").is_none());
    let row = cx.debug_bounds("project-row-b.txt").unwrap();
    let at = gpui::point(row.center().x, row.top() + px(3.));
    let paths = || ExternalPaths([one.clone(), two.clone()].into_iter().collect());
    cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: paths(),
    });
    let at = at + gpui::point(px(1.), px(0.));
    cx.simulate_event(FileDropEvent::Pending { position: at });
    cx.run_until_parked();
    assert!(line_above(cx, "project-row-b.txt") <= 2., "above b.txt");

    // In the lower half: under it.
    let low = gpui::point(at.x, row.bottom() - px(3.));
    cx.simulate_event(FileDropEvent::Pending { position: low });
    cx.run_until_parked();
    assert!(line_above(cx, "project-row-c.txt") <= 2., "above c.txt");

    // Over a folder it is in the folder, under its row or what the folder holds.
    let folder = cx.debug_bounds("project-row-Fieldwork").unwrap().center();
    cx.simulate_event(FileDropEvent::Pending { position: folder });
    cx.run_until_parked();
    let line = cx.debug_bounds("project-drop-line").unwrap();
    assert!(line.top() > folder.y && line.left() > row.left());

    cx.simulate_event(FileDropEvent::Pending { position: at });
    cx.simulate_event(FileDropEvent::Submit { position: at });
    cx.run_until_parked();
    wait_for(cx, "both are above b.txt", || {
        top_files(&project) == ["a.txt", "y.txt", "x.txt", "b.txt", "c.txt"]
    });
    assert!(
        cx.debug_bounds("project-drop-line").is_none(),
        "the line goes with the drag"
    );
}

#[gpui::test]
fn the_line_follows_a_tree_sorted_by_name(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Sorted");
    for name in ["a.txt", "c.txt"] {
        put(docs(&project).join(name), name);
    }
    let incoming = put(dir.path().join("b.txt"), "b");
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|settings| settings.project_tree_sort = "name".into(), cx);
        });
    });
    settle(cx);
    let at = center(cx, "project-row-c.txt") + gpui::point(px(0.), px(8.));
    cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths([incoming].into_iter().collect()),
    });
    let at = at + gpui::point(px(1.), px(0.));
    cx.simulate_event(FileDropEvent::Pending { position: at });
    cx.run_until_parked();
    assert!(
        line_above(cx, "project-row-c.txt") <= 2.,
        "b.txt will be between the two wherever it is let go"
    );
}

/// By the time of the last change, checklists, reports and files go among each other, and a folder
/// goes by the newest thing in it.
#[gpui::test]
fn the_tree_is_sorted_by_what_was_modified_last(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Newest");
    let list = planning_list(&project);
    super::projects::answer_all(&list);
    let planning = list.parent().unwrap();
    let dated = |path: &Path, day: u64| {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(day * 86_400);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    };
    for (name, day) in [("a.txt", 100), ("Memo.slidereport", 400), ("z.txt", 300)] {
        dated(&put(planning.join(name), name), day);
    }
    dated(&list, 200);
    let deep = docs(&project).join("Fieldwork").join("Deep");
    std::fs::create_dir_all(&deep).unwrap();
    dated(&put(deep.join("new.txt"), "new"), 500);

    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    let step = first_step(&list);
    super::projects::open_planning(cx, &step.id);
    let order = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let names = ["Fieldwork", "Planning", "a.txt", "z.txt", "Planning.list"];
        let names = names.into_iter().chain(["Memo.slidereport"]);
        let mut rows: Vec<_> = names
            .map(|name| {
                let row = cx.debug_bounds(drawn(format!("project-row-{name}")));
                (row.unwrap_or_else(|| panic!("{name}")).top(), name)
            })
            .collect();
        rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        rows.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    let sort = |cx: &mut VisualTestContext, by: &str| {
        super::project_library::right_click(cx, "project-tree-header");
        press_drawn(cx, "col-sort-by".into());
        press_drawn(cx, by.to_owned());
        assert!(cx.debug_bounds("col-sort-by").is_none(), "it was chosen");
    };
    let before = order(cx);
    sort(cx, "col-sort-modified");
    let newest = [
        "Fieldwork",
        "Planning",
        "Memo.slidereport",
        "z.txt",
        "Planning.list",
        "a.txt",
    ];
    assert_eq!(order(cx), newest);
    // Chosen again it is the other way round, with the folders still first.
    sort(cx, "col-sort-modified");
    let oldest = [
        "Planning",
        "a.txt",
        "Planning.list",
        "z.txt",
        "Memo.slidereport",
        "Fieldwork",
    ];
    assert_eq!(order(cx), oldest);
    // By name the checklists are together again.
    sort(cx, "col-sort-name");
    let named = order(cx);
    let at = |name| named.iter().position(|held| *held == name).unwrap();
    assert!(at("Planning.list") < at("a.txt") && at("a.txt") < at("Memo.slidereport"));

    // What is done in the checklist brings it to the top.
    sort(cx, "col-sort-modified");
    assert_eq!(order(cx), newest);
    press_drawn(cx, format!("done-{}", step.id));
    wait_for(cx, "the step is complete", || {
        first_step(&list).answer.complete
    });
    let_refresh(cx);
    let after = order(cx);
    assert_eq!(after[..2], ["Planning", "Planning.list"]);
    sort(cx, "col-sort-manual");
    assert_eq!(order(cx), before);
}

#[gpui::test]
fn a_file_dragged_from_a_list_lands_at_the_line_shown(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "From List");
    for name in ["a.txt", "b.txt"] {
        put(docs(&project).join(name), name);
    }
    put(dir.path().join("notes.txt"), "notes");
    let (ws, view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let row = row_of(cx, &view, "notes.txt");
    super::tab_drag::start_row_drag(cx, &view, row);
    let tab = center(cx, "tab-1");
    super::tab_drag::move_to(cx, tab);
    cx.executor().advance_clock(crate::spring::SPRING_DELAY);
    cx.run_until_parked();
    wait_for_row(cx, "project-row-b.txt");
    let row = cx.debug_bounds("project-row-b.txt").unwrap();
    let at = gpui::point(row.center().x, row.top() + px(3.));
    super::tab_drag::move_to(cx, at);
    super::tab_drag::move_to(cx, at + gpui::point(px(1.), px(0.)));
    assert!(line_above(cx, "project-row-b.txt") <= 2.);
    cx.simulate_mouse_up(
        at + gpui::point(px(1.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    wait_for(cx, "notes.txt is above b.txt", || {
        top_files(&project) == ["a.txt", "notes.txt", "b.txt"]
    });
}

#[gpui::test]
fn a_file_from_a_list_held_at_the_edge_scrolls_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "List To End");
    for ix in 0..50 {
        put(docs(&project).join(format!("file {ix:02}.txt")), "x");
    }
    put(dir.path().join("notes.txt"), "notes");
    let (ws, view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let row = row_of(cx, &view, "notes.txt");
    super::tab_drag::start_row_drag(cx, &view, row);
    let tab = center(cx, "tab-1");
    super::tab_drag::move_to(cx, tab);
    cx.executor().advance_clock(crate::spring::SPRING_DELAY);
    cx.run_until_parked();
    wait_for_row(cx, "project-row-file 00.txt");
    let tree = cx.debug_bounds("project-tree").unwrap();
    let at = gpui::point(tree.center().x, tree.bottom() - px(12.));
    super::tab_drag::move_to(cx, at);
    super::tab_drag::move_to(cx, at + gpui::point(px(1.), px(0.)));
    super::projects::hold_until(cx, "the last row is in view", |cx| {
        cx.debug_bounds("project-row-file 49.txt")
            .is_some_and(|row| row.bottom() <= tree.bottom())
    });
    settle(cx);
    cx.simulate_mouse_up(
        at + gpui::point(px(1.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    wait_for(cx, "notes.txt is near the end", || {
        let files = top_files(&project);
        let at = files.iter().position(|held| held == "notes.txt");
        at.is_some_and(|at| at + 3 >= files.len())
    });
}

// The folders a project is kept in

/// They aren't browsed: the pane stays where it is and says to open the project. A tab that would
/// start there starts in the folder they are in.
#[gpui::test]
fn the_folders_of_a_project_are_not_entered(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Kept");
    let documents = docs(&project);
    let root = project.root;
    let (ws, _view, _shell, cx) = open_parent(cx, &root, Arc::new(RealFs));
    let here = |cx: &mut VisualTestContext| {
        settle(cx);
        ws.update(cx, |ws, cx| {
            let view = ws.active_view().read(cx);
            (
                view.current_path().map(Path::to_path_buf),
                view.error.clone(),
            )
        })
    };
    for own in [
        documents.clone(),
        documents.join("Planning"),
        root.join(".slide-data"),
        root.join(".Slide-other"),
    ] {
        ws.update(cx, |ws, cx| {
            ws.active_view().update(cx, |v, cx| {
                v.error = None;
                v.navigate(own.clone(), arke_core::NavKind::New, cx);
            });
        });
        let (path, error) = here(cx);
        assert_eq!(path.as_deref(), Some(root.as_path()), "{}", own.display());
        assert!(
            error.is_some_and(|text| text.contains(".slide or .slidelib file")),
            "{}",
            own.display()
        );
    }
    ws.update_in(cx, |ws, window, cx| {
        ws.open_tab(documents.join("Planning"), 1, true, window, cx);
    });
    let (path, error) = here(cx);
    assert_eq!(path.as_deref(), Some(root.as_path()));
    assert!(error.is_some());
}

/// What a program writes into a previewed folder all the time shows there without the rows going
/// away meanwhile.
#[gpui::test]
fn a_previewed_folder_keeps_its_rows_while_it_is_listed_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let busy = dir.path().join("busy");
    std::fs::create_dir(&busy).unwrap();
    put(busy.join("one.txt"), "1");
    let (_ws, view, _shell, cx) = open_parent(cx, dir.path(), Arc::new(RealFs));
    cx.update(|_, cx| {
        let store = crate::settings::SettingsStore::global(cx);
        store.update(cx, |store, cx| {
            store.update(|settings| settings.preview_pane = true, cx);
        });
    });
    wait_for_row(cx, "name:busy");
    press_drawn(cx, "name:busy".into());
    let rows = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        view.update(cx, |v, cx| match &v.preview.read(cx).shown()?.body {
            PreviewBody::Folder { total, .. } => Some(*total),
            _ => None,
        })
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while rows(cx) != Some(1) {
        assert!(Instant::now() < deadline, "the folder is previewed");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(30));
    put(busy.join("two.txt"), "2");
    // Windows may tell of it late, and give the folder its new date late: it is refreshed again
    // until the entry comes with another date.
    let mut refreshed: Option<Instant> = None;
    loop {
        if refreshed.is_none_or(|at| at.elapsed() > Duration::from_millis(500)) {
            cx.simulate_keystrokes("f5");
            refreshed = Some(Instant::now());
        }
        let now = rows(cx).expect("its rows stay");
        if now == 2 {
            break;
        }
        assert!(Instant::now() < deadline, "the new file shows");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A folder, a file and a checklist inside a folder go back to the project itself when they are
/// dropped at the edge of a folder that is there, or under the last row of a tree that fills its
/// place.
#[gpui::test]
fn items_are_dragged_out_of_a_folder_to_the_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Out");
    let docs = docs(&project);
    let inside = docs.join("Fieldwork");
    std::fs::create_dir(inside.join("Moved")).unwrap();
    put(inside.join("a.txt"), "a");
    arke_project::create_checklist(&project.root, &inside, "Steps", &project_actor()).unwrap();
    for n in 0..60 {
        std::fs::create_dir(docs.join(format!("Zone {n:02}"))).unwrap();
    }
    let (_ws, _view, _shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-Moved");
    let drag = |cx: &mut VisualTestContext, from: &'static str, to| {
        let start = center(cx, from);
        let (left, none) = (MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_down(start, left, none);
        cx.simulate_mouse_move(start + gpui::point(px(9.), px(0.)), left, none);
        cx.simulate_mouse_move(to, left, none);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("project-drop-line").is_some() || from != "project-row-Moved",
            "a line where the folder lands"
        );
        cx.simulate_mouse_up(to, left, none);
        cx.run_until_parked();
    };

    // The middle of the folder's row is into it; its edges are beside it.
    let planning = cx.debug_bounds("project-row-Planning").unwrap();
    let edge = gpui::point(planning.center().x, planning.top() + px(3.));
    drag(cx, "project-row-Moved", edge);
    wait_for(cx, "the folder is in the project itself", || {
        docs.join("Moved").is_dir() && !inside.join("Moved").exists()
    });
    let_refresh(cx);
    let planning = cx.debug_bounds("project-row-Planning").unwrap();
    let edge = gpui::point(planning.center().x, planning.top() + px(3.));
    drag(cx, "project-row-a.txt", edge);
    wait_for(cx, "the file is in the project itself", || {
        docs.join("a.txt").is_file() && !inside.join("a.txt").exists()
    });
    let_refresh(cx);
    let list = std::fs::read_dir(&inside)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| arke_project::is_list_path(path))
        .unwrap();
    let name = list.file_name().unwrap().to_owned();
    let row: &'static str =
        Box::leak(format!("project-row-{}", name.to_string_lossy()).into_boxed_str());
    let planning = cx.debug_bounds("project-row-Planning").unwrap();
    let edge = gpui::point(planning.center().x, planning.top() + px(3.));
    drag(cx, row, edge);
    wait_for(cx, "the checklist is in the project itself", || {
        docs.join(&name).is_file() && !list.exists()
    });
    let_refresh(cx);

    // Scrolled to its end, the tree still has room for it under the last row.
    let tree = cx.debug_bounds("project-tree").unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: tree.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-9000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let lowest = cx.debug_bounds("project-row-a.txt").unwrap();
    assert!(
        tree.bottom() - lowest.bottom() >= px(20.),
        "{lowest:?} in {tree:?}"
    );
}

/// With the tabs in the sidebar, a project has a title row as a folder has: its search box where
/// the folder's is and as large, and the window's buttons.
#[gpui::test]
fn a_project_beside_sidebar_tabs_has_the_title_row_of_a_folder(cx: &mut TestAppContext) {
    use crate::settings::TabLayout;
    for layout in [TabLayout::Vertical, TabLayout::Horizontal] {
        let dir = tempfile::tempdir().unwrap();
        let project = ready_project(dir.path(), "Row");
        put(docs(&project).join("budget.txt"), "b");
        let (ws, _view, _shell, cx) = open_parent(cx, dir.path(), Arc::new(RealFs));
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(|settings| settings.tab_layout = layout, cx);
            });
        });
        settle(cx);
        cx.simulate_resize(gpui::size(px(1500.), px(900.)));
        settle(cx);
        settle(cx);
        let folder = cx.debug_bounds("filter-box").expect("a folder's box");
        ws.update_in(cx, |ws, window, cx| {
            ws.open_project_tab(0, project.root.join("Row.slide"), window, cx);
        });
        wait_for_row(cx, "project-row-budget.txt");
        let shown = cx.debug_bounds("page-search").expect("the project's box");
        assert_eq!(shown.top(), folder.top());
        assert_eq!(shown.size.height, folder.size.height);
        let own_row = layout == TabLayout::Vertical;
        if own_row {
            assert!((shown.left() - folder.left()).abs() <= px(1.));
            assert!((shown.size.width - folder.size.width).abs() <= px(1.));
        }
        assert_eq!(cx.debug_bounds("project-title-row").is_some(), own_row);
        assert_eq!(cx.debug_bounds("project-caption").is_some(), own_row);

        cx.simulate_click(shown.center(), Modifiers::none());
        wait_for_row(cx, "search-panel");
        cx.simulate_input("budget");
        wait_for_row(cx, "project-hit-0");
        assert!(cx.debug_bounds("search-panel").is_none());
    }
}

/// Home and End go to the first and the last row of the tree, and of an open checklist's steps.
#[gpui::test]
fn home_and_end_go_through_a_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let project = ready_project(dir.path(), "Ends");
    put(docs(&project).join("z last.txt"), "z");
    let list = planning_list(&project);
    arke_project::add_step(&list, None, &project_actor()).unwrap();
    let (ws, _view, shell, cx) = open_ready_project(cx, dir.path(), &project);
    wait_for_row(cx, "project-row-z last.txt");
    press_drawn(cx, "project-row-Planning".into());
    cx.simulate_keystrokes("end");
    settle(cx);
    cx.simulate_keystrokes("delete");
    wait_for(cx, "the last row is deleted", || {
        !shell.tracked_deletes.lock().is_empty()
    });
    assert!(format!("{:?}", shell.tracked_deletes.lock()).contains("z last.txt"));

    let steps = super::projects::step_ids(&list);
    super::projects::open_planning(cx, &steps[0]);
    for (key, step) in [("end", steps.last()), ("home", steps.first())] {
        cx.simulate_keystrokes(key);
        settle(cx);
        let selected = ws.read_with(cx, Workspace::selected_steps_for_test);
        assert_eq!(selected.first(), step, "{key}");
        assert_eq!(selected.len(), 1);
    }
}

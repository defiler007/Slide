// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! PDF and archive tabs that were opened from a project, or out of an archive: they follow their
//! file when it gets another name or place, and can be duplicated.

use std::io::Write as _;

use super::archive_out::{PLAIN, World, go};
use super::pdf_tab::text_pdf;
use super::projects::{
    Opened, drag_over, drawn, let_refresh, open_ready_project, press_drawn, ready_project,
    wait_for_row,
};
use super::*;
use arke_core::archive_path::ArchivePath;

/// Waits until tab `ix` is at `place` and has the name of that.
fn wait_tab(cx: &mut VisualTestContext, ws: &Entity<Workspace>, ix: usize, place: &Path) {
    let shown = arke_core::path::shown_text(place);
    let name = place.file_name().unwrap().to_string_lossy().into_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let tip = ws.update(cx, |ws, cx| ws.tab_tip(ix, cx));
        let names = tab_names(cx);
        if tip.as_deref() == Some(&*shown) && names.get(ix) == Some(&name) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "tab {ix} is at {shown}, not {tip:?}, of {names:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Duplicates the PDF tab `ix`: the new one is beside it, and shows the page.
fn duplicate(cx: &mut VisualTestContext, ws: &Entity<Workspace>, ix: usize, place: &Path) {
    ws.update_in(cx, |ws, window, cx| ws.duplicate_tab(ix, window, cx));
    assert_eq!(ws.update(cx, |ws, _| ws.active), ix + 1);
    wait_tab(cx, ws, ix + 1, place);
    wait_page(cx);
}

fn wait_page(cx: &mut VisualTestContext) {
    wait_screen(cx, "the page", |cx| {
        assert!(cx.debug_bounds("pdf-load-failed").is_none());
        cx.debug_bounds("pdf-page").is_some()
    });
}

fn show(cx: &mut VisualTestContext, ws: &Entity<Workspace>, ix: usize) {
    ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
    cx.run_until_parked();
}

/// Renames the item of the tree named `from` to `to`, as with F2.
fn rename_in_tree(cx: &mut VisualTestContext, from: &str, to: &str) {
    press_drawn(cx, format!("project-row-{from}"));
    rename_selected(cx, to);
    wait_for_row(cx, drawn(format!("project-row-{to}")));
}

/// Gives what is selected the name `to`, extension and all.
fn rename_selected(cx: &mut VisualTestContext, to: &str) {
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(to);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

/// A project with a PDF and an archive in it, and the folder with its files.
fn with_documents<'a>(cx: &'a mut TestAppContext, dir: &Path) -> (PathBuf, Opened<'a>) {
    let project = ready_project(dir, "Papers");
    let docs = arke_project::docs_dir(&project.root);
    std::fs::write(docs.join("page.pdf"), text_pdf(false)).unwrap();
    let world = World::new();
    std::fs::copy(world.path(PLAIN[0]), docs.join("pack.zip")).unwrap();
    let opened = open_ready_project(cx, dir, &project);
    wait_for_row(opened.3, "project-row-pack.zip");
    (docs, opened)
}

#[gpui::test]
fn a_pdf_opened_from_a_project_is_duplicated_and_follows_its_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (docs, (ws, _view, _shell, cx)) = with_documents(cx, dir.path());
    let project = ws.update(cx, |ws, _| ws.active);
    double_click_drawn(cx, "project-row-page.pdf");
    let pdf = project + 1;
    wait_tab(cx, &ws, pdf, &docs.join("page.pdf"));
    duplicate(cx, &ws, pdf, &docs.join("page.pdf"));

    show(cx, &ws, project);
    rename_in_tree(cx, "page.pdf", "letter.pdf");
    for ix in [pdf, pdf + 1] {
        wait_tab(cx, &ws, ix, &docs.join("letter.pdf"));
    }
    duplicate(cx, &ws, pdf, &docs.join("letter.pdf"));

    // Moved into a folder, and then the folder gets another name.
    show(cx, &ws, project);
    let_refresh(cx);
    let center =
        |cx: &mut VisualTestContext, row: &'static str| cx.debug_bounds(row).unwrap().center();
    let (from, to) = (
        center(cx, "project-row-letter.pdf"),
        center(cx, "project-row-Planning"),
    );
    drag_over(cx, from, to);
    for ix in [pdf, pdf + 1, pdf + 2] {
        wait_tab(cx, &ws, ix, &docs.join("Planning").join("letter.pdf"));
    }
    let_refresh(cx);
    rename_in_tree(cx, "Planning", "Plans");
    for ix in [pdf, pdf + 1, pdf + 2] {
        wait_tab(cx, &ws, ix, &docs.join("Plans").join("letter.pdf"));
    }

    // Cut and pasted beside the folder.
    press_drawn(cx, "project-row-letter.pdf".into());
    cx.simulate_keystrokes("ctrl-x");
    press_drawn(cx, "project-row-pack.zip".into());
    cx.simulate_keystrokes("ctrl-v");
    wait_tab(cx, &ws, pdf, &docs.join("letter.pdf"));
    duplicate(cx, &ws, pdf, &docs.join("letter.pdf"));
}

#[gpui::test]
fn an_archive_opened_from_a_project_follows_its_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (docs, (ws, _view, _shell, cx)) = with_documents(cx, dir.path());
    let project = ws.update(cx, |ws, _| ws.active);
    let archive = ArchivePath::new(&docs.join("pack.zip"), "").unwrap();
    ws.update_in(cx, |ws, window, cx| {
        ws.open_tab(archive.to_path(), project + 1, true, window, cx);
    });
    wait_tab(cx, &ws, project + 1, &docs.join("pack.zip"));
    show(cx, &ws, project);
    rename_in_tree(cx, "pack.zip", "box.zip");
    wait_tab(cx, &ws, project + 1, &docs.join("box.zip"));
}

/// A PDF in an archive is open as a copy. Its tab has the name that it has in the archive, and the
/// place, also once it, its archive or the archive around that is renamed.
#[gpui::test]
fn a_pdf_out_of_an_archive_follows_its_names(cx: &mut TestAppContext) {
    let world = World::new();
    world.shell.folder_types.lock().push("zip");
    let outer = world.path("outer.zip");
    let options = zip::write::SimpleFileOptions::default();
    let mut inside = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    inside.start_file("deep.pdf", options).unwrap();
    inside.write_all(&text_pdf(false)).unwrap();
    let inside = inside.finish().unwrap().into_inner();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&outer).unwrap());
    zip.start_file("inner.zip", options).unwrap();
    zip.write_all(&inside).unwrap();
    zip.start_file("page.pdf", options).unwrap();
    zip.write_all(&text_pdf(false)).unwrap();
    zip.finish().unwrap();

    *world.shell.on_op.lock() = Some(Box::new(|op| {
        if let FileOp::Rename { path, new_name } = op {
            std::fs::rename(path, path.with_file_name(new_name)).unwrap();
        }
    }));

    let root = ArchivePath::new(&outer, "").unwrap();
    let (ws, view, cx) = world.window(cx, &root.to_path());
    let open_in_tab = |cx: &mut VisualTestContext, name: &str| {
        let row = view.update(cx, |v, _| view_names(v).iter().position(|n| n == name));
        right_click(&view, cx, row);
        run_command(&view, cx, MenuCommand::OpenInNewTab);
    };
    let shown = |root: &ArchivePath, inner: &str| root.join(inner).shown();
    open_in_tab(cx, "page.pdf");
    wait_tab(cx, &ws, 1, &shown(&root, "page.pdf"));
    show(cx, &ws, 0);
    let inner = root.join("inner.zip").enter().unwrap();
    go(&view, cx, &inner.to_path());
    open_in_tab(cx, "deep.pdf");
    wait_tab(cx, &ws, 1, &shown(&inner, "deep.pdf"));
    wait_tab(cx, &ws, 2, &shown(&root, "page.pdf"));
    // And a tab on the archive in the archive.
    ws.update_in(cx, |ws, window, cx| {
        ws.open_tab(inner.to_path(), 3, true, window, cx);
    });
    wait_tab(cx, &ws, 3, &inner.shown());

    show(cx, &ws, 0);
    go(&view, cx, &root.to_path());
    let rename = |cx: &mut VisualTestContext, from: &'static str, to: &str| {
        click_drawn(cx, from);
        rename_selected(cx, to);
    };
    rename(cx, "name:page.pdf", "letter.pdf");
    wait_tab(cx, &ws, 2, &shown(&root, "letter.pdf"));
    duplicate(cx, &ws, 2, &shown(&root, "letter.pdf"));

    show(cx, &ws, 0);
    wait_screen(cx, "the archive in it", |cx| {
        cx.debug_bounds("name:inner.zip").is_some()
    });
    rename(cx, "name:inner.zip", "other.zip");
    let other = root.join("other.zip").enter().unwrap();
    wait_tab(cx, &ws, 1, &shown(&other, "deep.pdf"));
    wait_tab(cx, &ws, 4, &other.shown());

    show(cx, &ws, 0);
    go(&view, cx, world.dir.path());
    rename(cx, "name:outer.zip", "all.zip");
    let root = ArchivePath::new(&world.path("all.zip"), "").unwrap();
    let other = root.join("other.zip").enter().unwrap();
    wait_tab(cx, &ws, 1, &shown(&other, "deep.pdf"));
    for ix in [2, 3] {
        wait_tab(cx, &ws, ix, &shown(&root, "letter.pdf"));
    }
    wait_tab(cx, &ws, 4, &other.shown());
}

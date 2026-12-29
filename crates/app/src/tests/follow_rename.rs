// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests for a tab following its folder when the folder, or one above it, is renamed
//! (#690): in Properties, or in File Explorer. A deleted folder is not followed.

use arke_core::Location;

use super::*;

fn rename(cx: &mut VisualTestContext, from: &str, to: &str) {
    cx.cx.update(|cx| {
        crate::workspace::follow_rename_everywhere(Path::new(from), Path::new(to), cx);
    });
}

fn back_of(cx: &mut VisualTestContext, view: &Entity<Explorer>) -> Option<Location> {
    view.update(cx, |v, _| v.history.back_target().cloned())
}

/// The folder shown is renamed: the tab, its path bar and its way back follow it, and the new
/// folder's own contents are listed.
#[gpui::test]
fn a_shown_folder_that_is_renamed_is_followed(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![dir("x")]);
    fs.insert_dir(r"C:\a\x", vec![file("old.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), r"C:\a");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\a"));
    view.update(cx, |v, cx| {
        v.navigate(PathBuf::from(r"C:\a\x"), NavKind::New, cx);
    });
    wait_until(cx, &view, "x", loaded(r"C:\a\x"));

    fs.insert_dir(r"C:\a\y", vec![file("old.txt", 1)]);
    rename(cx, r"C:\a\x", r"C:\a\y");
    wait_until(cx, &view, "y", loaded(r"C:\a\y"));
    view.update(cx, |v, _| {
        assert_eq!(v.display_path(), Some(Path::new(r"C:\a\y")));
        assert_eq!(v.error, None, "no error for the old name");
        assert!(v.failed.is_none());
    });
    assert_eq!(back_of(cx, &view), Some(Location::Folder(r"C:\a".into())));
}

/// A folder above the one shown is renamed: the tab keeps the rest of its path, and so does
/// every entry of its history that was under the folder.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_renamed_ancestor_is_followed(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a\b", vec![dir("c")]);
    fs.insert_dir(r"C:\a\b\c", vec![file("f.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), r"C:\a\b");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\a\b"));
    view.update(cx, |v, cx| {
        v.navigate(PathBuf::from(r"C:\a\b\c"), NavKind::New, cx);
    });
    wait_until(cx, &view, "c", loaded(r"C:\a\b\c"));

    fs.insert_dir(r"C:\z\b", vec![dir("c")]);
    fs.insert_dir(r"C:\z\b\c", vec![file("f.txt", 1)]);
    rename(cx, r"C:\a", r"C:\z");
    wait_until(cx, &view, "moved", loaded(r"C:\z\b\c"));
    assert_eq!(back_of(cx, &view), Some(Location::Folder(r"C:\z\b".into())));
    // Back opens the renamed folder, not the old path.
    view.update(cx, |v, cx| {
        v.navigate(PathBuf::from(r"C:\z\b"), NavKind::Back, cx);
    });
    wait_until(cx, &view, "back", loaded(r"C:\z\b"));
}

/// Every tab showing the folder follows, not just the active one; a tab elsewhere stays.
#[gpui::test]
fn every_tab_showing_the_folder_follows(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a\x", vec![file("f.txt", 1)]);
    fs.insert_dir(r"C:\other", vec![file("g.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), r"C:\a\x");
    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &first, "load", loaded(r"C:\a\x"));
    for path in [r"C:\a\x", r"C:\other"] {
        ws.update_in(cx, |ws, window, cx| {
            let at = ws.tab_views().count();
            ws.open_tab(PathBuf::from(path), at, true, window, cx);
        });
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        wait_until(cx, &view, path, loaded(path));
    }
    let views: Vec<_> = ws.update(cx, |ws, _| ws.tab_views().cloned().collect());

    fs.insert_dir(r"C:\a\y", vec![file("f.txt", 1)]);
    rename(cx, r"C:\a\x", r"C:\a\y");
    wait_until(cx, &views[0], "first", loaded(r"C:\a\y"));
    wait_until(cx, &views[1], "second", loaded(r"C:\a\y"));
    wait_until(cx, &views[2], "other", loaded(r"C:\other"));
}

/// A folder that is deleted is not a rename: the tab doesn't follow an unrelated rename, and the
/// refresh that finds it gone goes up to the nearest folder still there, as any deleted folder
/// shown does.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_deleted_folder_is_not_followed(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![dir("x")]);
    fs.insert_dir(r"C:\a\x", vec![file("f.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), r"C:\a\x");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\a\x"));

    fs.remove_dir(Path::new(r"C:\a\x"));
    rename(cx, r"C:\elsewhere", r"C:\renamed");
    view.update(cx, |v, cx| {
        v.navigate(PathBuf::from(r"C:\a\x"), NavKind::Refresh, cx);
    });
    wait_until(cx, &view, "the tab leaves the deleted folder", |v| {
        v.display_path() != Some(Path::new(r"C:\a\x"))
    });
    view.update(cx, |v, _| {
        assert_eq!(v.display_path(), Some(Path::new(r"C:\a")));
    });
}

/// Another program deletes the folder that holds the ones two tabs show: both go up to the
/// nearest folder still there, the tab behind too. A folder that is still there is not left,
/// whatever the notice says (#2605).
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_deleted_parent_is_left_by_every_tab(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\t", vec![dir("1"), dir("3")]);
    fs.insert_dir(r"C:\t\1", vec![dir("2")]);
    fs.insert_dir(r"C:\t\1\2", vec![file("f.txt", 1)]);
    fs.insert_dir(r"C:\t\3", vec![file("g.txt", 1)]);
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), r"C:\t\1\2");
    let behind = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &behind, "load", loaded(r"C:\t\1\2"));
    for path in [r"C:\t\3", r"C:\t\1\2"] {
        ws.update_in(cx, |ws, window, cx| {
            let at = ws.tab_views().count();
            ws.open_tab(PathBuf::from(path), at, true, window, cx);
        });
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        wait_until(cx, &view, path, loaded(path));
    }
    let views: Vec<_> = ws.update(cx, |ws, _| ws.tab_views().cloned().collect());

    fs.remove_dir(Path::new(r"C:\t\1"));
    for gone in [r"C:\t\1", r"C:\t\3"] {
        cx.cx.update(|cx| {
            crate::workspace::folder_gone_everywhere(PathBuf::from(gone), cx);
        });
    }
    wait_until(cx, &views[0], "the tab behind", loaded(r"C:\t"));
    wait_until(cx, &views[2], "the tab shown", loaded(r"C:\t"));
    wait_until(cx, &views[1], "still there", loaded(r"C:\t\3"));
}

/// However a folder is renamed in Arke (in the list, with several others, as administrator, or
/// by undoing or redoing that), a pinned tab behind that shows it follows, and so does the
/// favorite, with the name the user gave it. The system's notices, which tests don't have, only
/// tell of some of these, and of none to the favorites.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn every_rename_is_followed_by_tabs_and_favorites(cx: &mut TestAppContext) {
    use crate::explorer::ops::OpFollowUp;
    use crate::settings::SettingsStore;

    type Step = fn(&Entity<Explorer>, &mut VisualTestContext);
    fn rename_op(from: &str, to: &str) -> FileOp {
        FileOp::Rename {
            path: Path::new(r"C:\a").join(from),
            new_name: to.into(),
        }
    }
    fn run(view: &Entity<Explorer>, cx: &mut VisualTestContext, op: FileOp) {
        view.update(cx, |v, cx| v.run_op(op, OpFollowUp::default(), cx));
    }

    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![dir("x"), dir("other")]);
    for name in ["x", "y", "z", "w"] {
        fs.insert_dir(Path::new(r"C:\a").join(name), vec![file("f.txt", 1)]);
    }
    let (ws, cx) = setup_workspace(cx, Arc::clone(&fs), r"C:\a");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\a"));
    ws.update_in(cx, |ws, window, cx| {
        ws.open_tab(PathBuf::from(r"C:\a\x"), 1, false, window, cx);
    });
    let beside = ws.update(cx, |ws, _| ws.tab_views().nth(1).cloned().unwrap());
    wait_until(cx, &beside, "beside", loaded(r"C:\a\x"));
    ws.update(cx, |ws, cx| ws.toggle_pin(1, cx));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    s.favorites = Some(vec![r"C:\a\x\sub".into(), r"C:\a".into()]);
                    s.pinned = vec![r"C:\a\x".into()];
                    let key = crate::place_names::key(Path::new(r"C:\a\x"));
                    s.favorite_names.insert(key, "Work".into());
                    s.set_favorite_icon(
                        Path::new(r"C:\a\x"),
                        Some(PathBuf::from(r"C:\a\x\work.png")),
                    );
                },
                cx,
            );
        });
    });
    cx.run_until_parked();

    let steps: [(&str, &str, Step); 5] = [
        ("renamed in the list", "y", |view, cx| {
            run(view, cx, rename_op("x", "y"));
        }),
        ("undone", "x", |_, cx| cx.simulate_keystrokes("ctrl-z")),
        ("redone", "y", |_, cx| cx.simulate_keystrokes("ctrl-y")),
        ("renamed with another", "z", |view, cx| {
            let items = [("y", "z"), ("other", "another")]
                .map(|(from, to)| (Path::new(r"C:\a").join(from), to.to_owned()))
                .to_vec();
            run(view, cx, FileOp::RenameMany { items });
        }),
        ("renamed as administrator", "w", |view, cx| {
            view.update(cx, |v, cx| v.run_elevated_for_test(rename_op("z", "w"), cx));
        }),
    ];
    for (how, name, step) in steps {
        step(&view, cx);
        wait_until(cx, &view, how, |v| v.running.count() == 0);
        cx.run_until_parked();
        let now = Path::new(r"C:\a").join(name);
        let shown = beside.update(cx, |v, _| v.display_path().map(Path::to_path_buf));
        assert_eq!(shown.as_deref(), Some(now.as_path()), "the tab, {how}");
        let settings = settings(cx);
        assert_eq!(
            settings.pinned,
            std::slice::from_ref(&now),
            "the favorite, {how}"
        );
        assert_eq!(
            settings.favorites,
            Some(vec![now.join("sub"), PathBuf::from(r"C:\a")]),
            "a favorite inside it, {how}"
        );
        assert_eq!(
            settings.favorite_icon(&now),
            Some(now.join("work.png").as_path()),
            "its icon, and the picture inside it, {how}"
        );
        let given = settings.favorite_names.get(&crate::place_names::key(&now));
        assert_eq!(given.map(String::as_str), Some("Work"), "its name, {how}");
        assert_eq!(
            session_state(cx).recent.first(),
            Some(&now),
            "the folder visited last, {how}"
        );
    }
}

/// An open PDF is still that file under its new name and in its new folder, whoever renamed or
/// moved it, or a folder above it, and after that is undone: its tab, printing, opening it in
/// another program and the saved session go by where it is now.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn an_open_pdf_follows_its_file(cx: &mut TestAppContext) {
    use crate::explorer::ops::OpFollowUp;
    use crate::workspace::pdf::PDF_PRINT_FOR_TEST;

    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![dir("in"), file("notes.pdf", 1)]);
    fs.insert_dir(r"C:\docs\in", vec![]);
    fs.insert_dir(r"C:\papers", vec![dir("in"), file("read.pdf", 1)]);
    let shell = Arc::new(FakeShell::default());
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\docs"));
    cx.update(|_, cx| crate::tags::TagStore::global(cx));
    // One in a tab of its own, and one over the folder it is in.
    ws.update_in(cx, |ws, window, cx| {
        let path = PathBuf::from(r"C:\docs\notes.pdf");
        ws.open_pdf_tab(0, path.clone(), window, cx);
        ws.duplicate_tab(1, window, cx);
        ws.activate(0, window, cx);
        ws.open_clicked(path, gpui::Modifiers::none(), window, cx);
    });
    cx.run_until_parked();

    let follows = |cx: &mut VisualTestContext, how: &str, now: &str| {
        let at = Path::new(now);
        wait_screen(cx, how, |cx| {
            cx.run_until_parked();
            ws.update(cx, |ws, cx| {
                let tabs = ws.session_snapshot(cx).tabs;
                tabs.iter()
                    .filter(|tab| tab.pdf.as_deref() == Some(at))
                    .count()
                    == tabs.len()
            })
        });
        ws.update(cx, |ws, cx| {
            assert_eq!(ws.tab_tip(0, cx).as_deref(), Some(now), "{how}");
            let shown = ws.active_view().read(cx).display_location();
            assert_eq!(shown, Some(Location::Pdf(at.into())), "{how}");
        });
        *PDF_PRINT_FOR_TEST.lock() = None;
        cx.simulate_keystrokes("ctrl-p");
        assert_eq!(PDF_PRINT_FOR_TEST.lock().as_deref(), Some(at), "{how}");
        let page = cx.debug_bounds("pdf-page").unwrap().center();
        cx.simulate_mouse_down(page, gpui::MouseButton::Right, gpui::Modifiers::none());
        cx.simulate_mouse_up(page, gpui::MouseButton::Right, gpui::Modifiers::none());
        super::pdf_tab::settle(cx);
        click_drawn(cx, "pdf-menu-external");
        wait_shell_in(cx, "opened", || !shell.opened.lock().is_empty());
        assert_eq!(shell.opened.lock().pop().as_deref(), Some(at), "{how}");
    };
    let run = |cx: &mut VisualTestContext, op: FileOp| {
        view.update(cx, |v, cx| v.run_op(op, OpFollowUp::default(), cx));
    };
    follows(cx, "opened", r"C:\docs\notes.pdf");
    let op = FileOp::Rename {
        path: r"C:\docs\notes.pdf".into(),
        new_name: "read.pdf".into(),
    };
    run(cx, op);
    follows(cx, "renamed", r"C:\docs\read.pdf");
    let op = FileOp::Move {
        sources: vec![r"C:\docs\read.pdf".into()],
        dest: r"C:\docs\in".into(),
    };
    run(cx, op);
    follows(cx, "moved", r"C:\docs\in\read.pdf");
    view.update_in(cx, |v, window, cx| {
        v.undo_file_op(&crate::explorer::UndoFileOp, window, cx);
    });
    follows(cx, "moved back", r"C:\docs\read.pdf");
    rename(cx, r"C:\docs", r"C:\papers");
    follows(cx, "its folder renamed", r"C:\papers\read.pdf");
}

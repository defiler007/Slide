// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tag results share the normal search view, including when the index is disabled.

use super::*;
use crate::slide_tags::{all, delete, save, toggle};

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn tag_follows_move_and_undo_and_leaves_on_delete(cx: &mut TestAppContext) {
    use crate::explorer::ops::OpFollowUp;

    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![file("notes.txt", 1)]);
    fs.insert_dir(r"C:\b", vec![]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\a");
    wait_until(cx, &view, "folder", loaded(r"C:\a"));
    let paths = [r"C:\a\notes.txt", r"C:\b\notes.txt"].map(PathBuf::from);
    let id = cx.update(|_, cx| {
        let id = all(cx)[0].id;
        toggle(&paths[..1], id, cx);
        id
    });
    let check = |cx: &mut VisualTestContext, expected| {
        wait_until(cx, &view, "file operation", |v| v.running.count() == 0);
        assert_eq!(
            cx.update(|_, cx| paths.each_ref().map(|p| crate::slide_tags::has(p, id, cx))),
            expected
        );
    };
    let op = FileOp::Move {
        sources: vec![paths[0].clone()],
        dest: PathBuf::from(r"C:\b"),
    };
    view.update(cx, |v, cx| v.run_op(op, OpFollowUp::default(), cx));
    check(cx, [false, true]);
    cx.simulate_keystrokes("ctrl-z");
    check(cx, [true, false]);
    let op = FileOp::Delete {
        paths: vec![paths[0].clone()],
        recycle: false,
    };
    view.update(cx, |v, cx| v.run_op(op, OpFollowUp::default(), cx));
    check(cx, [false, false]);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn sidebar_tag_finds_files_across_folders_and_tracks_edits(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\docs", vec![file("notes.txt", 1)]);
    fs.insert_dir(r"C:\other", vec![file("notes.txt", 2)]);
    let (ws, cx) = setup_workspace(cx, fs, r"C:\docs");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "folder", loaded(r"C:\docs"));
    let paths = [r"C:\docs\notes.txt", r"C:\other\notes.txt"].map(PathBuf::from);
    let work = cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|s| s.sidebar_order = vec!["tags".to_owned()], cx);
        });
        let work = all(cx).into_iter().find(|t| t.emoji == "💼").unwrap().id;
        toggle(&paths, work, cx);
        work
    });
    click_drawn(cx, format!("sidebar-tag-{work}").leak());
    wait_until(cx, &view, "two locations", |v| {
        final_hits(v) == [r"C:\docs\notes.txt", r"C:\other\notes.txt"]
    });
    cx.update(|_, cx| {
        assert_eq!(
            save(Some(work), "Client notes", "📎", 0x227799, cx),
            Some(work)
        );
        toggle(&paths[..1], work, cx);
    });
    wait_until(cx, &view, "one left after rename", |v| {
        final_hits(v) == [r"C:\other\notes.txt"]
    });
    cx.update(|_, cx| delete(work, cx));
    wait_until(cx, &view, "empty after deletion", |v| {
        v.search
            .results
            .as_ref()
            .is_some_and(|r| !r.searching && r.hits.is_empty())
    });
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn tag_query_combines_tags_names_and_metadata_without_the_index(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\here", vec![]);
    fs.insert_dir(
        r"C:\elsewhere",
        vec![
            file("plan.pdf", 100),
            file("plan.txt", 10),
            file("other.pdf", 500),
            file("plan2.pdf", 200),
        ],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\here");
    wait_until(cx, &view, "folder", loaded(r"C:\here"));
    cx.update(|_, cx| {
        let paths = ["plan.pdf", "plan.txt", "other.pdf", "plan2.pdf", "gone.pdf"]
            .map(|name| Path::new(r"C:\elsewhere").join(name));
        let first = save(None, "To review", "👀", 0x22bb55, cx).unwrap();
        let second = save(None, "Team", "📁", 0x0055aa, cx).unwrap();
        toggle(&paths, first, cx);
        toggle(&paths[..3], second, cx);
    });
    cx.dispatch_action(FocusFilter);
    cx.simulate_input(r#"tag:"to REVIEW" tag:Team ext:pdf plan"#);
    wait_until(cx, &view, "matching tagged PDF", |v| {
        final_hits(v) == [r"C:\elsewhere\plan.pdf"]
    });
    cx.simulate_keystrokes("down shift-enter");
    wait_until(cx, &view, "open file location", |v| {
        loaded(r"C:\elsewhere")(v) && selected_names(v) == ["plan.pdf"]
    });
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What Slide has of tags beside Arke's: emojis, the sidebar's section, and the tags of 0.15.4
//! and older carried over.

use arke_core::tags::{Tag, TagColor, TagId, named};

use super::*;
use crate::settings::SettingsStore;
use crate::tags::TagStore;
pub(super) use crate::tags::tags as all;

/// Makes a tag, or changes the one with `id`.
pub(super) fn save(
    id: Option<TagId>,
    name: &str,
    emoji: &str,
    rgb: u32,
    cx: &mut App,
) -> Option<TagId> {
    let color = TagColor::Custom(rgb);
    TagStore::global(cx).update(cx, |store, cx| {
        let id = id.or_else(|| store.make_tag(name, Some(color), cx))?;
        store.change_tag(id, name, color, emoji, cx).then_some(id)
    })
}

/// Puts the tag on `paths`, or takes it off when all of them have it.
pub(super) fn toggle(paths: &[PathBuf], id: TagId, cx: &mut App) {
    let on = !paths.iter().all(|path| has(path, id, cx));
    TagStore::global(cx).update(cx, |store, cx| {
        store.set(paths, id, on, cx);
    });
}

pub(super) fn has(path: &Path, id: TagId, cx: &App) -> bool {
    let tags = crate::slide_tags::for_path(path, cx);
    tags.iter().any(|tag| tag.id == id)
}

pub(super) fn delete(id: TagId, cx: &mut App) {
    TagStore::global(cx).update(cx, |store, cx| store.remove_tag(id, cx));
}

/// Starts as `lib.rs` does, with the old list at `old` and the one of now at `new`, and waits
/// until `count` tags are there.
fn start(cx: &mut TestAppContext, old: &Path, new: &Path, count: usize) {
    // The list is read on a thread of its own.
    cx.executor().allow_parking();
    cx.update(|cx| {
        let carry_over = crate::slide_tags::carry_over(Some(old.to_owned()), Some(new));
        TagStore::init(Some(new.to_owned()), None, cx);
        if let Some(carry_over) = carry_over {
            carry_over(cx);
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.update(|cx| all(cx).len() != count || !TagStore::global(cx).read(cx).is_loaded()) {
        assert!(Instant::now() < deadline, "the tags are read");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn the_tags_of_before_are_carried_over_once(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (old, new) = (
        temp.path().join("tags.json"),
        temp.path().join("tags.jsonl"),
    );
    let file = temp.path().join("notes.txt");
    let list = serde_json::json!({
        "next_id": 4,
        "tags": [
            {"id": 1, "name": "tags.work", "emoji": "💼", "color": 0x33_66_99},
            {"id": 3, "name": "Later", "emoji": "🌮", "color": 0x22_aa_55},
        ],
        "files": {"any key": {"path": file, "tags": [3, 1]}},
    });
    let list = serde_json::to_vec(&list).unwrap();
    std::fs::write(&old, &list).unwrap();
    cx.update(|cx| {
        SettingsStore::init(None, cx);
        SettingsStore::global(cx).update(cx, SettingsStore::mark_loaded);
    });
    start(cx, &old, &new, 2);
    let told = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let on = crate::slide_tags::for_path(&file, cx);
            on.into_iter()
                .map(|tag| (tag.name, tag.emoji, tag.color))
                .collect::<Vec<_>>()
        })
    };
    let mut now = told(cx);
    now.sort_by(|a, b| a.0.cmp(&b.0));
    let tag =
        |name: &str, emoji: &str, rgb| (name.to_owned(), emoji.to_owned(), TagColor::Custom(rgb));
    assert_eq!(
        now,
        [
            tag("Later", "🌮", 0x22_aa_55),
            tag("Work", "💼", 0x33_66_99)
        ]
    );
    assert_eq!(
        std::fs::read(&old).unwrap(),
        list,
        "left for an older Slide"
    );

    // The next start finds the new list, and brings nothing deleted back.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !new.exists() {
        assert!(Instant::now() < deadline, "the new list is written");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(crate::slide_tags::carry_over(Some(old), Some(&new)).is_none());
}

/// A tag with an emoji is drawn as it, one without as a bookmark, in the list and in its menu.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_tags_emoji_can_be_taken_away_again(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![file("notes.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\a");
    wait_until(cx, &view, "folder", loaded(r"C:\a"));
    let id = cx.update(|_, cx| save(None, "Work", "💼", 0x33_66_99, cx).unwrap());
    view.update_in(cx, |v, window, cx| v.edit_tags_at(Some(id), window, cx));
    cx.run_until_parked();
    screen::connect(cx);
    screen::click(cx, &t!("tag_editor.no_emoji"));
    screen::click(cx, &t!("workspaces.save"));
    let tag: Tag = cx.update(|_, cx| named(&all(cx), "Work").unwrap().clone());
    assert_eq!((tag.id, tag.emoji.as_str()), (id, ""));
    assert_eq!(tag.color, TagColor::Custom(0x33_66_99));
    assert_eq!(crate::slide_tags::label(&tag), "Work");
}

/// A name that would be cut or changed is refused, and says why.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_name_that_cannot_be_kept_is_refused(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\a", vec![]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\a");
    wait_until(cx, &view, "folder", loaded(r"C:\a"));
    view.update_in(cx, Explorer::edit_tags);
    cx.run_until_parked();
    screen::connect(cx);
    for name in ["one, two", "a name of more than twenty characters"] {
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(name);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let why = t!("tag_editor.invalid", max = arke_core::tags::NAME_MAX);
        assert!(screen::Screen::read(cx).find(&why).is_some(), "{name}");
        assert!(cx.update(|_, cx| all(cx).is_empty()));
    }
}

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
        let id = save(None, "Work", "💼", 0x336699, cx).unwrap();
        toggle(&paths[..1], id, cx);
        id
    });
    let check = |cx: &mut VisualTestContext, expected| {
        wait_until(cx, &view, "file operation", |v| v.running.count() == 0);
        assert_eq!(
            cx.update(|_, cx| paths.each_ref().map(|p| has(p, id, cx))),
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
        let work = save(None, "Work", "💼", 0x336699, cx).unwrap();
        toggle(&paths, work, cx);
        work
    });
    click_drawn(cx, format!("sidebar-tag-{}", work.0).leak());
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
    view.update(cx, |v, cx| {
        v.set_scope(crate::explorer::scope::Scope::Computer, cx);
    });
    wait_until(cx, &view, "matching tagged PDF", |v| {
        final_hits(v) == [r"C:\elsewhere\plan.pdf"]
    });
    cx.simulate_keystrokes("down shift-enter");
    wait_until(cx, &view, "open file location", |v| {
        loaded(r"C:\elsewhere")(v) && selected_names(v) == ["plan.pdf"]
    });
}

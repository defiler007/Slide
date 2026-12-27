// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What Slide adds to the tags of `tags.rs`: how a tag's emoji and color are drawn as text, its
//! term in a search, tags in a backup of the settings, and the tags Slide kept in a list of its
//! own (`tags.json`) until 0.15.4.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use arke_core::path::key;
use arke_core::tags::{Tag, TagColor, TagId, clean_name, named, same_name};
use gpui::{App, Hsla};
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::tags::{Everything, TagStore, tags};
use crate::theme;

/// A tag's color for text on the window's background.
pub(crate) fn color(color: TagColor) -> Hsla {
    match color {
        // Bright yellows and dark blues are kept legible.
        TagColor::Custom(rgb) => theme::accent_preview(rgb).into(),
        of_the_set => theme::tag(of_the_set).into(),
    }
}

/// "💼 Work"; only the name without an emoji.
pub(crate) fn label(tag: &Tag) -> String {
    if tag.emoji.is_empty() {
        tag.name.clone()
    } else {
        format!("{} {}", tag.emoji, tag.name)
    }
}

/// The term that finds what has the tag called `name`.
pub(crate) fn term(name: &str) -> String {
    arke_core::index_query::tag_term("tag", [name])
}

/// The tags of the item at `path`, in the order it got them.
pub(crate) fn for_path(path: &Path, cx: &App) -> Vec<Tag> {
    if !crate::tags::on(cx) {
        return Vec::new();
    }
    let Some(store) = TagStore::try_global(cx) else {
        return Vec::new();
    };
    let has = store.read(cx).items().of(&key(path));
    if has.is_empty() {
        return Vec::new();
    }
    let known = tags(cx);
    has.iter()
        .filter_map(|id| known.iter().find(|tag| tag.id == *id))
        .cloned()
        .collect()
}

/// The tags and what has them, as a backup has them and as they are held for Undo.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    tags: Vec<Tag>,
    items: Vec<(PathBuf, Vec<TagId>)>,
}

impl Snapshot {
    /// What there is now; `None` before it was read.
    pub(crate) fn now(cx: &App) -> Option<Self> {
        let store = TagStore::try_global(cx)?;
        let store = store.read(cx);
        // What is in the Recycle Bin stays on this PC.
        let items = store.items().iter().filter(|(_, item)| !item.gone);
        store.is_loaded().then(|| Self {
            tags: tags(cx),
            items: items
                .map(|(_, item)| (item.path.clone(), item.tags.clone()))
                .collect(),
        })
    }

    pub(crate) fn json(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(self)
    }

    /// Reads what [`Self::json`] wrote, or a backup of Slide 0.15.4 and older. A backup with
    /// anything wrong in it is refused: it would take the place of tags that are fine.
    pub(crate) fn parse(value: serde_json::Value) -> Option<Self> {
        if value.get("next_id").is_some() {
            let old: Catalog = serde_json::from_value(value).ok()?;
            return old.valid().then(|| old.into_tags());
        }
        let data: Self = serde_json::from_value(value).ok()?;
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut paths = HashSet::new();
        let tags = data.tags.iter().all(|tag| {
            !tag.name.is_empty()
                && clean_name(&tag.name) == tag.name
                && !tag.emoji.contains(char::is_control)
                && ids.insert(tag.id)
                && names.insert(tag.name.to_lowercase())
        });
        let items = data.items.iter().all(|(path, has)| {
            let mut seen = HashSet::new();
            path.is_absolute()
                && crate::tags::can_tag(path)
                && paths.insert(key(path))
                && !has.is_empty()
                && has.iter().all(|id| ids.contains(id) && seen.insert(*id))
        });
        (tags && items).then_some(data)
    }

    /// Takes the place of the tags there are, which are kept here instead: the same again undoes
    /// it. `false` before the tags were read.
    pub(crate) fn exchange(&mut self, cx: &mut App) -> bool {
        let (tags, items) = (self.tags.clone(), self.items.clone());
        let had: Option<Everything> =
            TagStore::global(cx).update(cx, |store, cx| store.exchange(tags, items, cx));
        let Some((tags, items)) = had else {
            return false;
        };
        *self = Self { tags, items };
        true
    }
}

/// `tags.json`, the list Slide kept until 0.15.4.
#[derive(Serialize, Deserialize)]
struct Catalog {
    next_id: u64,
    tags: Vec<OldTag>,
    files: BTreeMap<String, OldFile>,
}

#[derive(Serialize, Deserialize)]
struct OldTag {
    id: u64,
    name: String,
    emoji: String,
    color: u32,
}

#[derive(Serialize, Deserialize)]
struct OldFile {
    path: PathBuf,
    tags: Vec<u64>,
}

impl Catalog {
    fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        self.next_id > 0
            && self.tags.iter().all(|tag| {
                (1..self.next_id).contains(&tag.id)
                    && !tag.name.trim().is_empty()
                    && !tag.emoji.contains(char::is_control)
                    && tag.color <= 0xff_ffff
                    && ids.insert(tag.id)
                    && names.insert(tag.name.to_lowercase())
            })
            && self.files.values().all(|file| {
                file.path.is_absolute()
                    && !file.tags.is_empty()
                    && file.tags.iter().all(|id| ids.contains(id))
            })
    }

    /// The same tags as they are kept now, numbered anew. Names are cut to what a tag can be
    /// called now, and told apart by a number where that makes two the same.
    fn into_tags(self) -> Snapshot {
        let mut tags: Vec<Tag> = Vec::new();
        let mut ids = BTreeMap::new();
        for (old, number) in self.tags.into_iter().zip(1..) {
            let id = TagId(number);
            ids.insert(old.id, id);
            tags.push(Tag {
                id,
                name: free_name(&old.label(), &tags),
                color: TagColor::Custom(old.color & 0xff_ffff),
                emoji: old.emoji,
            });
        }
        let items = self.files.into_values().filter_map(|file| {
            let mut has: Vec<TagId> = Vec::new();
            for id in file.tags.iter().filter_map(|id| ids.get(id)) {
                if !has.contains(id) {
                    has.push(*id);
                }
            }
            let kept = !has.is_empty() && crate::tags::can_tag(&file.path);
            kept.then_some((file.path, has))
        });
        Snapshot {
            items: items.collect(),
            tags,
        }
    }
}

impl OldTag {
    /// Early builds saved the first two tags' names untranslated.
    fn label(&self) -> String {
        match self.name.as_str() {
            "tags.star" => t!("tags.star").into_owned(),
            "tags.work" => t!("tags.work").into_owned(),
            name => name.to_owned(),
        }
    }
}

/// `name` as a tag can be called, unlike any of `tags`.
fn free_name(name: &str, tags: &[Tag]) -> String {
    let mut clean = clean_name(name);
    if clean.is_empty() {
        clean = t!("tag.word").into_owned();
    }
    let mut free = clean.clone();
    let mut number = 2;
    while named(tags, &free).is_some() {
        let end = format!(" ({number})");
        let room = arke_core::tags::NAME_MAX - end.chars().count();
        let start: String = clean.chars().take(room).collect();
        free = format!("{}{end}", start.trim_end());
        number += 1;
    }
    free
}

/// Reads the list at `path`; `None` when there is none, or it can't be read.
fn read_old(path: &Path) -> Option<Snapshot> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                log::warn!("the tags of before can't be read: {err}");
            }
            return None;
        }
    };
    match serde_json::from_slice::<Catalog>(&bytes) {
        Ok(old) => Some(old.into_tags()),
        Err(err) => {
            log::warn!("the tags of before can't be read: {err}");
            None
        }
    }
}

/// Carries over the tags of 0.15.4 and older from the list at `old`, once: until there is a list
/// of what is tagged now, at `new`. The old one stays as it is, for an older Slide. Call before
/// [`TagStore::init`] makes the new one, and run what is returned after it.
pub(crate) fn carry_over(
    old: Option<PathBuf>,
    new: Option<&Path>,
) -> Option<impl FnOnce(&mut App) + use<>> {
    let old = old?;
    if new?.exists() {
        return None;
    }
    let (tx, rx) = flume::bounded(1);
    crate::explorer::spawn_thread("tags-carry-over", move || {
        if let Some(found) = read_old(&old) {
            let _ = tx.send(found);
        }
    });
    Some(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            if let Ok(found) = rx.recv_async().await {
                cx.update(|cx| {
                    TagStore::global(cx).update(cx, |store, cx| {
                        store.when_loaded(cx, move |store, cx| take_in(found, store, cx));
                    });
                });
            }
        })
        .detach();
    })
}

/// Adds the tags `found` and what has them to those there are; a tag of the same name is the same.
fn take_in(found: Snapshot, store: &mut TagStore, cx: &mut gpui::Context<TagStore>) {
    let count = found.tags.len();
    for old in found.tags {
        let known = tags(cx).iter().any(|tag| same_name(&tag.name, &old.name));
        let Some(id) = store.make_tag(&old.name, Some(old.color), cx) else {
            continue;
        };
        if !known {
            store.change_tag(id, &old.name, old.color, &old.emoji, cx);
        }
        let having = found.items.iter().filter(|(_, has)| has.contains(&old.id));
        let paths: Vec<PathBuf> = having.map(|(path, _)| path.clone()).collect();
        store.set(&paths, id, true, cx);
    }
    log::info!("{count} tags of before carried over");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_list(file: &Path) -> serde_json::Value {
        serde_json::json!({
            "next_id": 9,
            "tags": [
                {"id": 1, "name": "tags.star", "emoji": "⭐", "color": 0xe6_a000},
                {"id": 2, "name": "Work, and a name that is long", "emoji": "💼", "color": 1},
                {"id": 5, "name": "Work and a name that is also long", "emoji": "📌", "color": 2},
            ],
            "files": {key(file): {"path": file, "tags": [5, 1]}},
        })
    }

    #[test]
    fn the_old_list_keeps_names_emoji_colors_and_files() {
        let file = std::env::current_dir().unwrap().join("tagged.txt");
        let now = Snapshot::parse(old_list(&file)).unwrap();
        let told: Vec<_> = now
            .tags
            .iter()
            .map(|t| (t.name.as_str(), t.emoji.as_str(), t.color))
            .collect();
        assert_eq!(
            told,
            [
                ("Star", "⭐", TagColor::Custom(0xe6_a000)),
                ("Work and a name that", "💼", TagColor::Custom(1)),
                ("Work and a name (2)", "📌", TagColor::Custom(2)),
            ]
        );
        assert_eq!(now.items, [(file, vec![TagId(3), TagId(1)])]);
        assert!(now.tags.iter().all(|tag| clean_name(&tag.name) == tag.name));
    }

    #[test]
    fn a_backup_is_read_back_and_a_damaged_one_refused() {
        let file = std::env::current_dir().unwrap().join("tagged.txt");
        let value = Snapshot::parse(old_list(&file)).unwrap().json().unwrap();
        let again = Snapshot::parse(value.clone()).unwrap();
        assert_eq!(again.json().unwrap(), value);
        for (at, wrong) in [
            ("/tags/1/id", serde_json::json!(1)),
            ("/tags/1/name", " ".into()),
            ("/tags/1/name", "star".into()),
            ("/items/0/1", serde_json::json!([999])),
            ("/items/0/0", "relative.txt".into()),
        ] {
            let mut bad = value.clone();
            *bad.pointer_mut(at).unwrap() = wrong;
            assert!(Snapshot::parse(bad).is_none(), "{at}");
        }
        let mut bad = old_list(&file);
        bad["files"][key(&file)]["tags"] = serde_json::json!([999]);
        assert!(Snapshot::parse(bad).is_none());
    }
}

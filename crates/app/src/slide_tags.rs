// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Slide's private file tags. The path as listed is kept for opening the file; lookups use
//! the same canonical key as favorites. Files themselves are never written to.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::path::key;
use gpui::{App, AppContext, Context, Entity, Global, Hsla, Subscription, Task};
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::theme;
use crate::workspace::Renames;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tag {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) emoji: String,
    pub(crate) color: u32,
}

/// Keep the selected hue, but ensure bright yellows and dark blues are legible as text.
pub(crate) fn color(rgb: u32) -> Hsla {
    theme::accent_preview(rgb).into()
}

pub(crate) fn eligible(path: &Path) -> bool {
    path.is_absolute()
        && path.file_name().is_some()
        && path.to_str().is_some()
        && !arke_core::site::off_disk(path)
        && !matches!(
            arke_core::path::network_hint(path),
            arke_core::path::NetworkHint::Network
        )
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct TaggedFile {
    path: PathBuf,
    tags: Vec<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Catalog {
    next_id: u64,
    tags: Vec<Tag>,
    files: BTreeMap<String, TaggedFile>,
}

impl Default for Catalog {
    fn default() -> Self {
        let mut data = Self {
            next_id: 1,
            tags: Vec::new(),
            files: BTreeMap::new(),
        };
        for (name, emoji, color) in [
            (t!("tags.star"), "⭐", 0xe6a000),
            (t!("tags.work"), "💼", 0x4263ce),
            (t!("accent.red"), "🔴", 0xdc3545),
            (t!("accent.amber"), "🟠", 0xea7800),
            (t!("accent.green"), "🟢", 0x259951),
            (t!("accent.blue"), "🔵", 0x2474df),
            (t!("accent.purple"), "🟣", 0x8b48c5),
        ] {
            data.save(None, &name, emoji, color);
        }
        data
    }
}

impl Catalog {
    fn valid_label(name: &str, emoji: &str) -> bool {
        !name.is_empty()
            && !name.contains('"')
            && !name.contains(char::is_control)
            && !emoji.is_empty()
            && !emoji.contains(char::is_control)
    }

    fn save(&mut self, id: Option<u64>, name: &str, emoji: &str, color: u32) -> Option<u64> {
        let name = name.trim();
        let emoji = emoji.trim();
        if !Self::valid_label(name, emoji)
            || self
                .tags
                .iter()
                .any(|tag| Some(tag.id) != id && tag.name.to_lowercase() == name.to_lowercase())
        {
            return None;
        }
        let tag = Tag {
            id: id.unwrap_or(self.next_id),
            name: name.to_owned(),
            emoji: emoji.to_owned(),
            color: color & 0xff_ffff,
        };
        let saved = tag.id;
        if let Some(id) = id {
            *self.tags.iter_mut().find(|t| t.id == id)? = tag;
        } else {
            self.next_id = saved.checked_add(1)?;
            self.tags.push(tag);
        }
        Some(saved)
    }

    fn delete(&mut self, id: u64) {
        self.tags.retain(|tag| tag.id != id);
        self.files.retain(|_, file| {
            file.tags.retain(|i| *i != id);
            !file.tags.is_empty()
        });
    }

    fn toggle(&mut self, paths: &[PathBuf], id: u64) {
        let paths: BTreeMap<_, _> = paths
            .iter()
            .filter(|p| eligible(p))
            .map(|p| (key(p), p))
            .collect();
        let remove = paths
            .keys()
            .all(|k| self.files.get(k).is_some_and(|f| f.tags.contains(&id)));
        for (k, path) in paths {
            let file = self.files.entry(k.clone()).or_insert_with(|| TaggedFile {
                path: path.clone(),
                tags: Vec::new(),
            });
            if remove {
                file.tags.retain(|i| *i != id);
                if file.tags.is_empty() {
                    self.files.remove(&k);
                }
            } else if !file.tags.contains(&id) {
                file.tags.push(id);
            }
        }
    }

    /// Rebase a batch in one pass so swaps and whole-folder moves keep the right labels.
    fn follow(&mut self, changes: &Renames) -> bool {
        let mut moved = Vec::new();
        let before = self.files.len();
        self.files.retain(|_, file| {
            if let Some(path) = changes.rebased(&file.path) {
                if eligible(&path) {
                    moved.push(TaggedFile {
                        path,
                        tags: file.tags.clone(),
                    });
                }
                false
            } else {
                true
            }
        });
        if before == self.files.len() {
            return false;
        }
        for file in moved {
            self.files.insert(key(&file.path), file);
        }
        true
    }

    fn load(path: &Path) -> std::io::Result<Self> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut data: Self = serde_json::from_slice(&bytes)?;
        let ids: HashSet<_> = data.tags.iter().map(|tag| tag.id).collect();
        if ids.len() != data.tags.len() || ids.iter().any(|id| *id >= data.next_id) {
            return Err(std::io::Error::other("invalid tag IDs"));
        }
        // Early builds saved the untranslated keys as the first two tags' names.
        // Only repair these defaults; keep their IDs, assignments and visual edits.
        for (id, key, label) in [
            (1, "tags.star", t!("tags.star")),
            (2, "tags.work", t!("tags.work")),
        ] {
            if let Some(index) = data
                .tags
                .iter()
                .position(|tag| tag.id == id && tag.name == key)
            {
                let mut name = label.to_string();
                let mut suffix = 2;
                while data
                    .tags
                    .iter()
                    .any(|tag| tag.name.to_lowercase() == name.to_lowercase())
                {
                    name = format!("{label} ({suffix})");
                    suffix += 1;
                }
                data.tags[index].name = name;
            }
        }
        data.files.retain(|k, file| {
            file.tags.retain(|id| ids.contains(id));
            !file.tags.is_empty() && eligible(&file.path) && *k == key(&file.path)
        });
        Ok(data)
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        arke_core::fs::replace_file(
            path,
            &path.with_extension("json.tmp"),
            serde_json::to_vec(self)?,
        )
    }
}

/// Immutable while the backup is being written or held for undo. Unlike startup recovery,
/// never silently discard broken assignments when replacing a working catalog.
#[derive(Clone)]
pub(crate) struct Snapshot(Arc<Catalog>);

impl Snapshot {
    pub(crate) fn json(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(self.0.as_ref())
    }

    pub(crate) fn parse(value: serde_json::Value) -> Option<Self> {
        let data: Catalog = serde_json::from_value(value).ok()?;
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        if data.next_id == 0
            || data.next_id == u64::MAX
            || data.tags.iter().any(|tag| {
                tag.id == 0
                    || tag.id >= data.next_id
                    || !ids.insert(tag.id)
                    || !names.insert(tag.name.to_lowercase())
                    || !Catalog::valid_label(&tag.name, &tag.emoji)
                    || tag.name.trim() != tag.name
                    || tag.emoji.trim() != tag.emoji
                    || tag.color > 0xff_ffff
            })
            || data.files.iter().any(|(k, file)| {
                let mut seen = HashSet::new();
                !eligible(&file.path)
                    || *k != key(&file.path)
                    || file.tags.is_empty()
                    || file
                        .tags
                        .iter()
                        .any(|id| !ids.contains(id) || !seen.insert(*id))
            })
        {
            return None;
        }
        Some(Self(Arc::new(data)))
    }
}

pub(crate) struct TagStore {
    data: Arc<Catalog>,
    path: Option<PathBuf>,
    ready: bool,
    pending: Option<Task<()>>,
    revision: u64,
    writing: Arc<parking_lot::Mutex<u64>>,
    /// Tags of items in the Recycle Bin, by where they are there: Undo gives them back. Only
    /// while Slide runs, as Undo itself.
    recycled: HashMap<PathBuf, Vec<TaggedFile>>,
    _quit: Option<Subscription>,
}

struct GlobalTags(Entity<TagStore>);
impl Global for GlobalTags {}

impl TagStore {
    pub(crate) fn snapshot(&self) -> Option<Snapshot> {
        self.ready.then(|| Snapshot(Arc::clone(&self.data)))
    }

    /// Import and undo use the same swap, including the usual notification and queued save.
    pub(crate) fn exchange(&mut self, snapshot: &mut Snapshot, cx: &mut Context<Self>) -> bool {
        if !self.ready {
            return false;
        }
        std::mem::swap(&mut self.data, &mut snapshot.0);
        self.changed(cx);
        true
    }

    pub(crate) fn init(path: Option<PathBuf>, cx: &mut App) -> Entity<Self> {
        let store = cx.new(|cx| Self {
            data: Arc::default(),
            ready: path.is_none(),
            path: path.clone(),
            pending: None,
            revision: 0,
            writing: Arc::default(),
            recycled: HashMap::new(),
            _quit: path.as_ref().map(|_| cx.on_app_quit(Self::finish_write)),
        });
        cx.set_global(GlobalTags(store.clone()));
        if let Some(path) = path {
            let weak = store.downgrade();
            let read = cx
                .background_executor()
                .spawn(async move { Catalog::load(&path) });
            cx.spawn(async move |cx| {
                let result = read.await;
                let _ = weak.update(cx, |store, cx| {
                    match result {
                        Ok(data) => store.data = Arc::new(data),
                        Err(e) => {
                            // Never replace a damaged or temporarily inaccessible file with defaults.
                            log::warn!("Unable to load tags, keeping changes in memory: {e}");
                            store.path = None;
                        }
                    }
                    store.ready = true;
                    cx.notify();
                });
            })
            .detach();
        }
        store
    }

    pub(crate) fn global(cx: &mut App) -> Entity<Self> {
        match cx.try_global::<GlobalTags>() {
            Some(g) => g.0.clone(),
            None => Self::init(None, cx),
        }
    }

    fn finish_write(&mut self, _: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        let pending = self.pending.take();
        async move {
            if let Some(write) = pending {
                write.await;
            }
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(path) = self.path.clone() {
            self.revision += 1;
            let revision = self.revision;
            let data = Arc::clone(&self.data);
            let writing = Arc::clone(&self.writing);
            self.pending = Some(cx.background_executor().spawn(async move {
                let mut written = writing.lock();
                if revision > *written {
                    match data.write(&path) {
                        Ok(()) => *written = revision,
                        Err(e) => log::warn!("Unable to save tags: {e}"),
                    }
                }
            }));
        }
    }
}

fn catalog(cx: &App) -> Option<&Catalog> {
    let store = cx.try_global::<GlobalTags>()?.0.read(cx);
    store.ready.then_some(&store.data)
}

pub(crate) fn all(cx: &App) -> Vec<Tag> {
    catalog(cx).map_or_default(|data| data.tags.clone())
}

/// Write a tag as a single search term, even if its name has spaces.
pub(crate) fn term(name: &str) -> String {
    if name.contains(char::is_whitespace) {
        format!("tag:\"{name}\"")
    } else {
        format!("tag:{name}")
    }
}

/// Hold a snapshot so the worker can iterate paths without copying them or blocking edits.
pub(crate) struct Candidates {
    data: Arc<Catalog>,
    ids: Option<Vec<u64>>,
}

impl Candidates {
    pub(crate) fn new(names: &[&str], cx: &App) -> Self {
        let data = Arc::clone(&cx.global::<GlobalTags>().0.read(cx).data);
        let ids = names
            .iter()
            .filter(|n| !n.is_empty())
            .map(|name| {
                let folded = name.to_lowercase();
                data.tags
                    .iter()
                    .find(|t| t.name.to_lowercase() == folded)
                    .map(|t| t.id)
            })
            .collect();
        Self { data, ids }
    }

    /// Multiple tag terms intersect; `tag:` alone lists all tagged files. An unknown name
    /// (`None`) yields no results, without even reading the files.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &Path> {
        self.ids.iter().flat_map(|ids| {
            self.data
                .files
                .values()
                .filter(|file| ids.iter().all(|id| file.tags.contains(id)))
                .map(|file| file.path.as_path())
        })
    }

    pub(crate) fn single(&self) -> Option<&Tag> {
        let [id] = self.ids.as_deref()? else {
            return None;
        };
        self.data.tags.iter().find(|t| t.id == *id)
    }
}

pub(crate) fn has(path: &Path, id: u64, cx: &App) -> bool {
    catalog(cx).is_some_and(|data| {
        !data.files.is_empty()
            && data
                .files
                .get(&key(path))
                .is_some_and(|file| file.tags.contains(&id))
    })
}

pub(crate) fn for_path(path: &Path, cx: &App) -> Vec<Tag> {
    let Some(data) = catalog(cx).filter(|d| !d.files.is_empty()) else {
        return Vec::new();
    };
    let Some(file) = data.files.get(&key(path)) else {
        return Vec::new();
    };
    data.tags
        .iter()
        .filter(|tag| file.tags.contains(&tag.id))
        .cloned()
        .collect()
}

pub(crate) fn save(
    id: Option<u64>,
    name: &str,
    emoji: &str,
    color: u32,
    cx: &mut App,
) -> Option<u64> {
    TagStore::global(cx).update(cx, |store, cx| {
        if !store.ready {
            return None;
        }
        let id = Arc::make_mut(&mut store.data).save(id, name, emoji, color)?;
        store.changed(cx);
        Some(id)
    })
}

pub(crate) fn delete(id: u64, cx: &mut App) {
    TagStore::global(cx).update(cx, |store, cx| {
        if store.ready {
            Arc::make_mut(&mut store.data).delete(id);
            store.changed(cx);
        }
    });
}

pub(crate) fn toggle(paths: &[PathBuf], id: u64, cx: &mut App) {
    TagStore::global(cx).update(cx, |store, cx| {
        if store.ready && store.data.tags.iter().any(|t| t.id == id) {
            Arc::make_mut(&mut store.data).toggle(paths, id);
            store.changed(cx);
        }
    });
}

pub(crate) fn follow(changes: &Renames, cx: &mut App) {
    TagStore::global(cx).update(cx, |store, cx| {
        if !store.data.files.is_empty() && Arc::make_mut(&mut store.data).follow(changes) {
            store.changed(cx);
        }
    });
}

pub(crate) fn follow_moves(moved: &[(PathBuf, PathBuf)], cx: &mut App) {
    if !moved.is_empty() && catalog(cx).is_some_and(|d| !d.files.is_empty()) {
        follow(
            &Renames::new(
                moved
                    .iter()
                    .map(|(from, to)| (from.as_path(), to.as_path())),
            ),
            cx,
        );
    }
}

/// Items went to the Recycle Bin (where they are now, where they were): their tags are kept for
/// [`came_back`]. Call before [`forget`].
pub(crate) fn recycled(items: &[(PathBuf, PathBuf)], cx: &mut App) {
    if items.is_empty() || catalog(cx).is_none_or(|d| d.files.is_empty()) {
        return;
    }
    TagStore::global(cx).update(cx, |store, _| {
        let places: HashMap<_, _> = items.iter().map(|(now, was)| (key(was), now)).collect();
        for file in store.data.files.values() {
            if let Some(now) = file.path.ancestors().find_map(|p| places.get(&key(p))) {
                let kept = store.recycled.entry((*now).clone()).or_default();
                kept.push(file.clone());
            }
        }
    });
}

/// Undo put items back from the Recycle Bin (where they were there, where they are now).
pub(crate) fn came_back(items: &[(PathBuf, PathBuf)], cx: &mut App) {
    if items.is_empty() {
        return;
    }
    TagStore::global(cx).update(cx, |store, cx| {
        let files: Vec<_> = items
            .iter()
            .filter_map(|(now, _)| store.recycled.remove(now))
            .flatten()
            .collect();
        if files.is_empty() {
            return;
        }
        let data = Arc::make_mut(&mut store.data);
        for mut file in files {
            // A tag may have been deleted since.
            file.tags.retain(|id| data.tags.iter().any(|t| t.id == *id));
            if !file.tags.is_empty() {
                data.files.entry(key(&file.path)).or_insert(file);
            }
        }
        store.changed(cx);
    });
}

pub(crate) fn forget(paths: &[PathBuf], cx: &mut App) {
    TagStore::global(cx).update(cx, |store, cx| {
        if store.data.files.is_empty() {
            return;
        }
        let removed: HashSet<_> = paths.iter().map(|p| key(p)).collect();
        let files = &mut Arc::make_mut(&mut store.data).files;
        let before = files.len();
        files.retain(|_, file| !file.path.ancestors().any(|p| removed.contains(&key(p))));
        if before != files.len() {
            store.changed(cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_checks_tag_definitions_and_local_assignments() {
        let mut data = Catalog::default();
        let file = std::env::current_dir().unwrap().join("tagged.txt");
        data.toggle(std::slice::from_ref(&file), 1);
        let value = serde_json::to_value(&data).unwrap();
        let parsed = Snapshot::parse(value.clone()).unwrap();
        assert_eq!(parsed.json().unwrap(), value);
        let mut bad = value.clone();
        bad["tags"][1]["id"] = 1.into();
        assert!(Snapshot::parse(bad).is_none());
        let mut bad = value.clone();
        bad["tags"][1]["name"] = "  ".into();
        assert!(Snapshot::parse(bad).is_none());
        let mut bad = value.clone();
        bad["files"][key(&file)]["tags"] = serde_json::json!([999]);
        assert!(Snapshot::parse(bad).is_none());
        let mut bad = value;
        bad["files"][key(&file)]["path"] = "relative.txt".into();
        assert!(Snapshot::parse(bad).is_none());
    }

    #[test]
    fn tags_repair_saved_default_labels_without_losing_custom_tags() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tags.json");
        let mut data = Catalog::default();
        assert_eq!(data.tags[0].name, "Star");
        assert_eq!(data.tags[1].name, "Work");
        data.tags[0].name = "tags.star".into();
        data.tags[1].name = "tags.work".into();
        data.tags[1].emoji = "👓".into();
        data.save(None, "work", "📌", 0);
        let file = dir.path().join("note");
        data.toggle(std::slice::from_ref(&file), 2);
        data.write(&path).unwrap();
        let loaded = Catalog::load(&path).unwrap();
        assert_eq!(loaded.tags[0].name, "Star");
        assert_eq!(loaded.tags[1].name, "Work (2)");
        assert_eq!(loaded.tags[1].emoji, "👓");
        assert_eq!(loaded.files[&key(&file)].tags, [2]);
        assert_eq!(loaded.tags.last().unwrap().name, "work");
    }

    #[test]
    fn tags_survive_reload_moves_and_renames_without_reusing_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tags.json");
        let mut data = Catalog::load(&path).unwrap();
        let count = data.tags.len();
        let review = data.save(None, " Review ", "📝", 0x336699).unwrap();
        assert!(data.save(None, "REVIEW", "❗", 0).is_none());
        assert!(data.save(None, " ", "❗", 0).is_none());
        let old = dir.path().join("project");
        let new = dir.path().join("renamed");
        let file = old.join("notes.txt");
        let moved = new.join("notes.txt");
        data.toggle(&[file.clone(), file.clone()], review);
        data.save(Some(review), "Review later", "📌", 0x124579);
        data.write(&path).unwrap();
        let mut loaded = Catalog::load(&path).unwrap();
        assert_eq!(loaded.tags, data.tags);
        assert_eq!(loaded.tags[count].name, "Review later");
        assert!(loaded.follow(&Renames::new([(old.as_path(), new.as_path())])));
        assert!(!loaded.files.contains_key(&key(&file)));
        assert_eq!(loaded.files[&key(&moved)].tags, [review]);
        loaded.delete(review);
        assert!(loaded.files.is_empty());
        for tag in loaded.tags.clone() {
            loaded.delete(tag.id);
        }
        loaded.write(&path).unwrap();
        let mut empty = Catalog::load(&path).unwrap();
        assert!(empty.tags.is_empty());
        assert_ne!(empty.save(None, "Review", "🌟", 0), Some(review));
    }
}

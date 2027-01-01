// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Taking over what is new in the libraries that a project was made from.
//!
//! A library offers what it published last: something edited in it since waits for its next
//! version. All is worked out in memory first ([`preview_update`]), rules included, and only what
//! was shown there is written ([`apply_update`]).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;

use super::frozen::keep_results;
use super::import::{
    EARLY, ListBase, early_id, free_name, keep_base, open_folder, read_base, remove_base, tag_guid,
    tag_here,
};
use super::library::{
    LibrarySummary, Stable, hash_of, is_library, libraries, looks, published_items,
};
use super::links::{Way, is_link};
use super::merge::{
    self, Field, FieldNews, Form, Names, Part, Skeleton, There, Value, are_opposed, arranged, form,
    meet, merged_set, own, part_news, part_rules,
};
use super::places::{document_in, place_in, stays_in};
use super::signing::{holds_key, locked_lists};
use super::{
    ADOPT_LOCK, Actor, Checklist, DATA_DIR, Error, LibraryStock, NEW_STEP_TEXT, PROJECT_LOCK, Path,
    PathBuf, ProjectState, Stamping, adopt_all_lists, append_history, docs_dir, hash_file_sha256,
    item_is_busy, key_name, list_checklists, load_checklist, load_project, load_signoffs,
    load_writable, lock_checklist, lock_shared, new_names, read_library, replace_same,
    require_identity, signoff_key, split_name, stamp_files, write_list, write_project_state,
};
use crate::format::{
    AnswerType, ItemOrigin, LibraryOrigin, ListVersion, PartVersion, Release, Step, StepRule,
};
use crate::rules::{MAX_CIRCLES, Placed, can_match, circles};
use crate::table::{Table, aim_list};
use crate::{ChangeKind, ItemKind, ProjectTag, Spot, Version};

/// What is new in one library.
#[derive(Clone, Debug)]
pub struct LibraryNews {
    /// The library's id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The version the project has. Not a published one if that is not known.
    pub from: Version,
    /// The version there is.
    pub to: Version,
    /// The library's versions, the newest first.
    pub releases: Vec<Release>,
    /// What differs.
    pub items: Vec<ItemNews>,
    /// What was edited in the library and not published yet.
    pub waiting: Vec<String>,
    /// Checklists that could be the library's, by their names: the one here and the library's.
    pub matches: Vec<(PathBuf, String)>,
    /// The library itself, to name what its rules are about.
    pub stock: LibraryStock,
}

impl LibraryNews {
    /// Whether there is anything to take or to answer.
    #[must_use]
    pub fn offers(&self) -> bool {
        !self.matches.is_empty() || self.items.iter().any(ItemNews::offers)
    }
}

/// Why something has to stay as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// It is signed off.
    Signed,
    /// The step is complete.
    Complete,
    /// It is no longer in the library, but was worked on here.
    Worked,
    /// Another program has it open.
    InUse,
}

/// What is new about one folder, file or checklist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemNews {
    /// What it is picked by.
    pub key: String,
    /// Where it is: in the project, or in the library if it is new.
    pub path: String,
    /// What it is.
    pub kind: ItemKind,
    /// How the library's differs.
    pub change: ChangeKind,
    /// The version here.
    pub from: Option<Version>,
    /// The version in the library.
    pub to: Version,
    /// Why it cannot be taken.
    pub held: Option<Held>,
    /// What changed about the item itself.
    pub fields: Vec<FieldNews>,
    /// What changed in a checklist.
    pub parts: Vec<PartNews>,
}

impl ItemNews {
    fn offers(&self) -> bool {
        self.held.is_none() && (self.itself() || self.parts.iter().any(PartNews::offers))
    }

    /// Whether the item itself can be picked, not only parts of it.
    #[must_use]
    pub fn itself(&self) -> bool {
        self.change != ChangeKind::Changed || !self.fields.is_empty()
    }
}

/// What is new about a group or step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartNews {
    /// What it is picked by.
    pub key: String,
    /// Its name in the library, or here if it is gone there.
    pub label: String,
    /// Whether it is a group.
    pub is_group: bool,
    /// How the library's differs.
    pub change: ChangeKind,
    /// The version here.
    pub from: Option<Version>,
    /// The version in the library.
    pub to: Version,
    /// Why it cannot be taken.
    pub held: Option<Held>,
    /// What changed.
    pub fields: Vec<FieldNews>,
}

impl PartNews {
    /// Whether anything of it can be taken.
    #[must_use]
    pub fn offers(&self) -> bool {
        let mut fields = self.fields.iter();
        self.held.is_none()
            && (self.change != ChangeKind::Changed || fields.any(|field| !field.held))
    }
}

/// What to do where the project and the library both changed something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    /// Keep what the project says there.
    Merge,
    /// Take what the library says.
    Library,
}

/// What is to be taken, by key.
pub type Picks = BTreeMap<String, Take>;

/// A rule, or several of one step or group, for a [`RuleIssue`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleAt {
    /// The checklist.
    pub list: PathBuf,
    /// The step or group that has them.
    pub source: String,
    /// The rules.
    pub rules: Vec<StepRule>,
}

/// Something about the rules that an update would bring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleIssue {
    /// Rules that hide each other in a circle.
    Circle(Vec<RuleAt>),
    /// A rule about something that the update removes.
    Gone {
        /// The rule.
        at: RuleAt,
        /// The names of what goes.
        targets: Vec<String>,
    },
    /// A rule that the step's new way to answer never meets.
    Never(RuleAt),
    /// A rule of the project and one of the library that together always hide the same thing.
    Opposed {
        /// The project's.
        own: RuleAt,
        /// The library's.
        library: RuleAt,
    },
    /// A rule that the project and the library both changed.
    BothChanged {
        /// The project's. No rules if it was deleted here.
        own: RuleAt,
        /// The library's.
        library: RuleAt,
        /// Whether the library's replaces it.
        replaced: bool,
    },
}

/// What an update would come to.
#[derive(Clone, Debug)]
pub struct UpdatePreview {
    /// What it does to the rules.
    pub issues: Vec<RuleIssue>,
    /// What [`apply_update`] has to be given back, so that it does this and nothing else.
    pub agreed: String,
    /// All checklists of the project as they would be.
    pub lists: Vec<(PathBuf, Checklist)>,
    /// All tags of the project as they would be.
    pub tags: Vec<ProjectTag>,
}

/// What an update did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Updated {
    /// How many items and steps are new.
    pub added: usize,
    /// How many changed.
    pub changed: usize,
    /// What is no longer in the library and can be deleted: nothing was done with it here.
    pub to_delete: Vec<PathBuf>,
}

/// A library as it was published last.
struct Depot {
    stock: LibraryStock,
    releases: Vec<Release>,
    /// What it still has as it was published, by id.
    stable: BTreeMap<String, Stable>,
    /// The ids of all that was published.
    record: BTreeSet<String>,
    waiting: Vec<String>,
    /// Its groups and steps that a rule can be about.
    parts: BTreeSet<String>,
}

fn read_depot(root: &Path) -> Result<Depot, Error> {
    let stock = read_library(root)?;
    let found = published_items(root)?;
    let mut stable = found.stable;
    let mut waiting = found.waiting;
    let info = load_project(root)?.state.library.unwrap_or_default();
    // Saved while the library was gone through.
    stable.retain(|_, item| {
        let list = stock.list(&item.path);
        let same = item.kind != ItemKind::Checklist
            || list.is_some_and(|list| looks(list).1 == item.content);
        if !same {
            waiting.push(key_name(&item.path));
        }
        same
    });
    let lists = stock.lists.iter();
    let parts = lists.flat_map(|(_, list)| super::import::part_ids(list));
    Ok(Depot {
        parts: parts.chain(found.unread).collect(),
        releases: info.releases,
        stable,
        record: found.record,
        waiting,
        stock,
    })
}

impl Depot {
    fn mother(&self, id: &str) -> Option<(&Stable, &Checklist)> {
        let item = self.stable.get(id)?;
        Some((item, self.stock.list(&item.path)?))
    }

    fn tag(&self, guid: &str) -> Option<&ProjectTag> {
        let mut tags = self.stock.tags.iter();
        tags.find(|tag| tag_guid(&self.stock.id, tag) == guid)
    }

    fn guid(&self, tag: u64) -> Option<String> {
        self.guids(&[tag]).pop_first()
    }

    fn guids(&self, tags: &[u64]) -> BTreeSet<String> {
        let held = self.stock.tags.iter();
        held.filter(|tag| tags.contains(&tag.id))
            .map(|tag| tag_guid(&self.stock.id, tag))
            .collect()
    }

    fn tags_of(&self, path: &Path) -> BTreeSet<String> {
        self.guids(self.stock.tags_of(path))
    }

    /// Whether `id` was published once and was then deleted for good.
    fn is_gone(&self, id: &str, version: Version) -> bool {
        version.is_published() && !self.record.contains(id)
    }
}

/// The project in memory.
#[derive(Clone)]
struct World {
    root: PathBuf,
    state: ProjectState,
    lists: Vec<(PathBuf, Checklist)>,
    bases: HashMap<String, ListBase>,
    locked: BTreeSet<String>,
    signed: BTreeSet<String>,
}

fn read_world(root: &Path) -> Result<World, Error> {
    let state = load_project(root)?.state;
    let lists = list_checklists(root);
    let units = lists.iter().flat_map(|(_, list)| units_of(list));
    let bases = units.filter_map(|(is, _)| Some((is.base.clone(), read_base(root, &is.base)?)));
    let signs = load_signoffs(root).into_iter();
    Ok(World {
        bases: bases.collect(),
        locked: locked_lists(root)?.into_iter().collect(),
        signed: signs
            .filter(|(_, marks)| !marks.is_empty())
            .map(|(key, _)| key)
            .collect(),
        root: root.to_path_buf(),
        state,
        lists,
    })
}

/// Gives what was taken before the library was published the ids it has since.
fn name_early(world: &mut World, depot: &Depot) {
    let library = depot.stock.id.as_str();
    let mut items: Vec<_> = depot.stable.iter().collect();
    // Of several that were in one place, the last counts: the one that still is there.
    items.sort_by_key(|(_, item)| item.first == item.path);
    let ids: HashMap<String, &String> = items
        .into_iter()
        .map(|(id, item)| (early_id(&depot.stock.root, &item.first), id))
        .collect();
    let origins = &mut world.state.origins;
    let items = origins.items.values_mut();
    for item in items.filter(|item| item.library == library) {
        if let Some(id) = ids.get(&item.id) {
            item.id.clone_from(id);
        }
    }
    if let Some(origin) = origins.libraries.get_mut(library) {
        let known = origin.known.iter().filter_map(|id| ids.get(id));
        let known: Vec<String> = known.map(|id| (*id).clone()).collect();
        origin.known.extend(known);
    }
}

/// The checklist that the key of an item, or of a part of one, is about.
fn list_key(key: &str) -> Option<&str> {
    let is_list = |key: &&str| super::is_list_path(Path::new(key));
    // A name can have a `#` in it, an id has none.
    let of_part = key.rsplit_once('#').map(|(key, _)| key);
    Some(key)
        .filter(is_list)
        .or_else(|| of_part.filter(is_list))
}

/// What of `list` came from which library checklist, and whether that is all of it.
fn units_of(list: &Checklist) -> impl Iterator<Item = (&ListVersion, bool)> {
    let whole = list.library.iter().map(|is| (is, true));
    whole.chain(list.taken.iter().map(|is| (is, false)))
}

/// Which parts and tags of a library the project has.
#[derive(Clone, Default)]
struct Here {
    /// The places of each library part: the project's checklist and the id there.
    places: HashMap<String, Vec<(String, String)>>,
    /// The library's part for each of the project's.
    mothers: HashMap<String, String>,
    /// The same for those that the library dropped.
    dropped: HashMap<String, String>,
    parts: BTreeSet<String>,
    tags: BTreeSet<String>,
}

impl Here {
    fn of(world: &World, library: &str) -> Self {
        let mut out = Self::default();
        for (_, list) in &world.lists {
            let there = super::import::part_ids(list);
            for (is, _) in units_of(list).filter(|(is, _)| is.library == library) {
                for (here, part) in is.parts.iter().filter(|(here, _)| there.contains(*here)) {
                    out.add(&list.id, here, &part.id);
                }
                let base = world.bases.get(&is.base);
                out.dropped
                    .extend(base.map_or_default(|base| base.dropped.clone()));
            }
        }
        let held = world.state.tags.iter().map(|tag| tag.id);
        let held: HashSet<u64> = held.collect();
        let tags = world.state.origins.tags.iter();
        out.tags = tags
            .filter(|tag| tag.library == library && held.contains(&tag.here))
            .map(|tag| tag.id.clone())
            .collect();
        out
    }

    fn add(&mut self, list: &str, here: &str, mother: &str) {
        let places = self.places.entry(mother.to_owned()).or_default();
        places.push((list.to_owned(), here.to_owned()));
        self.mothers.insert(here.to_owned(), mother.to_owned());
        self.parts.insert(mother.to_owned());
    }

    fn there(&self) -> There<'_> {
        There {
            parts: &self.parts,
            tags: &self.tags,
        }
    }

    /// The library's id of a step, or its own if it is none of the library's. A formula works with
    /// both: see [`Book`](crate::Book).
    fn mother(&self, id: &str) -> String {
        let mother = self.mothers.get(id).or_else(|| self.dropped.get(id));
        mother.map_or(id, String::as_str).to_owned()
    }

    /// The project's id for a step that a formula in the checklist `list` names by either. The
    /// library's stays if the project has no such step.
    fn step(&self, list: &str, id: &str) -> String {
        let here = self.id(list, id).filter(|_| !self.mothers.contains_key(id));
        here.map_or(id, String::as_str).to_owned()
    }

    /// The id that the library's `mother` has here, seen from the checklist `list`.
    fn id(&self, list: &str, mother: &str) -> Option<&String> {
        let places = self.places.get(mother)?;
        let own = places.iter().find(|(held, _)| held == list);
        own.or_else(|| places.first()).map(|(_, id)| id)
    }
}

/// The library's id for a tag of the project.
fn guid_here(state: &ProjectState, library: &str, tag: u64) -> Option<String> {
    let mut from = state.origins.tags.iter();
    let from = from.find(|from| from.library == library && from.here == tag);
    let known = state.tags.iter().any(|held| held.id == tag);
    known.then(|| from.map_or_else(|| own(&tag.to_string()), |from| from.id.clone()))
}

fn tag_label(state: &ProjectState, depot: &Depot, tag: &str) -> String {
    let named = |id: u64| state.tags.iter().find(|tag| tag.id == id);
    let name = match tag.strip_prefix("own:") {
        Some(id) => id.parse().ok().and_then(named).map(|tag| &tag.name),
        None => depot.tag(tag).map(|tag| &tag.name).or_else(|| {
            let mut from = state.origins.tags.iter();
            let from = from.find(|from| from.id == tag)?;
            named(from.here).map(|tag| &tag.name)
        }),
    };
    name.cloned().unwrap_or_default()
}

/// One checklist's part that came from a library checklist, and the two others it is held against.
struct Unit<'a> {
    list: &'a Checklist,
    is: &'a ListVersion,
    /// Whether the whole checklist is the library's.
    whole: bool,
    base: ListBase,
    now: ListBase,
    mine: Form,
    had: Form,
    theirs: Form,
}

/// A checklist of the project in the library's ids.
fn form_here(world: &World, here: &Here, list: &Checklist, is: &ListVersion) -> Form {
    let part = |id: &str| match is.parts.get(id) {
        Some(part) => part.id.clone(),
        None => own(id),
    };
    let names = Names {
        part: &part,
        target: &|id| here.mothers.get(id).cloned().unwrap_or_else(|| own(id)),
        source: &|id| here.mother(id),
        tag: &|tag| guid_here(&world.state, &is.library, tag),
    };
    form(list, &names)
}

/// A checklist as the library has or had it.
fn form_there(base: &ListBase) -> Form {
    let same = |id: &str| id.to_owned();
    let names = Names {
        part: &same,
        target: &same,
        source: &same,
        tag: &|tag| base.tags.get(&tag).cloned(),
    };
    form(&base.list, &names)
}

impl<'a> Unit<'a> {
    fn of(
        world: &World,
        depot: &Depot,
        here: &Here,
        list: &'a Checklist,
        is: &'a ListVersion,
        whole: bool,
    ) -> Option<Self> {
        let (item, mother) = depot.mother(&is.id)?;
        let now = depot.stock.base_of(&item.path, mother);
        let base = world.bases.get(&is.base).cloned().unwrap_or_else(|| {
            // Nothing is known of what it was: all that differs is asked about.
            let mut base = now.clone();
            base.undecided = super::import::part_ids(mother);
            base.undecided.insert(String::new());
            base
        });
        Some(Self {
            mine: form_here(world, here, list, is),
            had: form_there(&base),
            theirs: form_there(&now),
            list,
            is,
            whole,
            base,
            now,
        })
    }

    /// What the part said when it was taken, if that is known.
    fn was(&self, id: &str) -> Option<&Part> {
        let known = !self.base.undecided.contains(id);
        self.had.parts.get(id).filter(|_| known)
    }

    fn step(&self, id: &str) -> Option<&Step> {
        let steps = self.list.groups.iter().flat_map(|group| &group.steps);
        let mut steps =
            steps.filter(|step| self.is.parts.get(&step.id).is_some_and(|p| p.id == id));
        steps.next()
    }

    /// The library's parts that are new: they were not there when the checklist was taken. One in a
    /// group that was left out then, or deleted since, is left out like the group.
    fn fresh(&self) -> BTreeSet<String> {
        let is_new = |id: &String| {
            !self.mine.parts.contains_key(id)
                && (!self.had.parts.contains_key(id) || self.base.undecided.contains(id))
        };
        let mut out = BTreeSet::new();
        for (group, steps) in &self.theirs.skeleton {
            if is_new(group) {
                out.insert(group.clone());
            } else if !self.mine.parts.contains_key(group) {
                continue;
            }
            out.extend(steps.iter().filter(|id| is_new(id)).cloned());
        }
        out
    }

    /// The parts here that the library no longer has, and whether they were worked on.
    fn removed(&self, before: &There<'_>) -> BTreeMap<String, bool> {
        let gone = |id: &String| !id.starts_with("own:") && !self.theirs.parts.contains_key(id);
        let mut out = BTreeMap::new();
        for (group, steps) in &self.mine.skeleton {
            for id in steps.iter().filter(|id| gone(id)) {
                let answered = self.step(id).is_some_and(|step| {
                    // How often it was saved says nothing, and an empty text is no answer.
                    let mut answer = step.answer.clone();
                    answer.revision = 0;
                    answer.value = answer.value.and_then(crate::AnswerValue::unless_blank);
                    answer != crate::Answer::default()
                });
                let changed = merge::is_changed(self.was(id), &self.mine.parts[id], before);
                out.insert(id.clone(), answered || changed);
            }
            if gone(group) {
                // Steps that the library has elsewhere now leave it.
                let stays = steps
                    .iter()
                    .any(|id| id.starts_with("own:") || out.get(id) == Some(&true));
                let changed = merge::is_changed(self.was(group), &self.mine.parts[group], before);
                out.insert(group.clone(), stays || changed);
            }
        }
        out
    }

    fn order(&self) -> Option<bool> {
        let known = !self.base.undecided.contains("");
        merge::order_news(
            known.then_some(&self.had.skeleton),
            &self.mine.skeleton,
            &self.theirs.skeleton,
            self.whole,
        )
    }

    fn version(&self, id: &str) -> PartVersion {
        let is = self.now.is.as_ref();
        let part = is.and_then(|is| is.parts.get(id));
        part.cloned().unwrap_or_else(|| PartVersion {
            id: id.to_owned(),
            version: is.map_or_default(|is| is.version),
            at: is.map_or(0, |is| is.at),
        })
    }

    fn parts_news(
        &self,
        world: &World,
        depot: &Depot,
        key: &str,
        views: &Views<'_>,
    ) -> Vec<PartNews> {
        let fresh = self.fresh();
        let removed = self.removed(&views.before);
        let versions: HashMap<&String, Version> = self
            .is
            .parts
            .values()
            .map(|part| (&part.id, part.version))
            .collect();
        let label = |part: &Part| format!("{} {}", part.code, part.text).trim().to_owned();
        let name = |tag: &str| tag_label(&world.state, depot, tag);
        let mut out = Vec::new();
        let mut add = |id: &String, change, held, fields| {
            let part = self
                .theirs
                .parts
                .get(id)
                .unwrap_or_else(|| &self.mine.parts[id]);
            out.push(PartNews {
                key: format!("{key}#{id}"),
                label: label(part),
                is_group: part.is_group,
                change,
                from: versions.get(id).copied(),
                to: self.version(id).version,
                held,
                fields,
            });
        };
        let ids = |skeleton: &Skeleton| -> Vec<String> {
            let all = skeleton.iter();
            all.flat_map(|(id, steps)| std::iter::once(id).chain(steps))
                .cloned()
                .collect()
        };
        for id in ids(&self.theirs.skeleton) {
            if fresh.contains(&id) {
                add(&id, ChangeKind::New, None, Vec::new());
                continue;
            }
            let (Some(mine), Some(theirs)) = (self.mine.parts.get(&id), self.theirs.parts.get(&id))
            else {
                continue;
            };
            let step = self.step(&id);
            let fields = part_news(
                self.was(&id),
                mine,
                theirs,
                &views.before,
                &views.after,
                step.and_then(|step| step.answer.value.as_ref()),
                &name,
            );
            if !fields.is_empty() {
                let complete = step.is_some_and(|step| step.answer.complete);
                add(
                    &id,
                    ChangeKind::Changed,
                    complete.then_some(Held::Complete),
                    fields,
                );
            }
        }
        for id in ids(&self.mine.skeleton) {
            if let Some(worked) = removed.get(&id) {
                add(
                    &id,
                    ChangeKind::Removed,
                    worked.then_some(Held::Worked),
                    Vec::new(),
                );
            }
        }
        out
    }

    /// What is new about the checklist itself: its title, order and tags.
    fn own_news(&self, world: &World, depot: &Depot, path: &Path) -> Vec<FieldNews> {
        let known = !self.base.undecided.contains("");
        let mut out = Vec::new();
        if self.whole {
            let text = |list: &Checklist| Value::Text(list.title.clone());
            let was = known.then_some(&self.base.list);
            let (mine, theirs) = (&self.list.title, &self.now.list.title);
            if mine != theirs && was.is_none_or(|was| was.title != *theirs) {
                out.push(FieldNews {
                    field: Field::Title,
                    was: was.map(text),
                    mine: text(self.list),
                    theirs: text(&self.now.list),
                    conflict: was.is_none_or(|was| was.title != *mine),
                    held: false,
                });
            }
        }
        if let Some(conflict) = self.order() {
            out.push(FieldNews {
                field: Field::Order,
                was: None,
                mine: Value::Other,
                theirs: Value::Other,
                conflict,
                held: false,
            });
        }
        if self.whole {
            let had = self.base.own.iter().filter(|_| known).cloned().collect();
            let theirs = self.now.own.iter().cloned().collect();
            out.extend(tags_news(world, depot, path, &had, &theirs));
        }
        out
    }
}

/// What a library part is compared with: the project before, and after what is offered or taken.
struct Views<'a> {
    before: There<'a>,
    after: There<'a>,
}

fn tags_here(world: &World, library: &str, path: &Path) -> BTreeSet<String> {
    let held = world.state.file_tags.get(&signoff_key(&world.root, path));
    let held = held.into_iter().flatten();
    held.filter_map(|&tag| guid_here(&world.state, library, tag))
        .collect()
}

fn tags_news(
    world: &World,
    depot: &Depot,
    path: &Path,
    had: &BTreeSet<String>,
    theirs: &BTreeSet<String>,
) -> Option<FieldNews> {
    let mine = tags_here(world, &depot.stock.id, path);
    (merged_set(had, &mine, theirs) != mine).then(|| {
        let names = |tags: &BTreeSet<String>| {
            let names = tags.iter().map(|tag| tag_label(&world.state, depot, tag));
            Value::Tags(names.collect())
        };
        FieldNews {
            field: Field::Tags,
            was: Some(names(had)),
            mine: names(&mine),
            theirs: names(theirs),
            conflict: false,
            held: false,
        }
    })
}

/// The parts and tags the project has once `picked` of what is new came, or all of it.
fn after_of(world: &World, depot: &Depot, here: &Here, picks: Option<&Picks>) -> Here {
    let library = depot.stock.id.as_str();
    let taken = |key: &str| picks.is_none_or(|picks| picks.contains_key(key));
    let mut after = here.clone();
    let mut carried: BTreeSet<String> = BTreeSet::new();
    // Tags that nothing in the library has come with the rules that name them.
    let carriers = super::import::carriers(&depot.stock);
    let bare = depot.stock.tags.iter().map(|tag| tag.id);
    let bare: Vec<u64> = bare.filter(|tag| !carriers.contains_key(tag)).collect();
    let bare = depot.guids(&bare);
    for (path, list) in &world.lists {
        let key = signoff_key(&world.root, path);
        for (is, whole) in units_of(list).filter(|(is, _)| is.library == library) {
            let Some(unit) = Unit::of(world, depot, here, list, is, whole) else {
                continue;
            };
            for id in unit.fresh() {
                if taken(&format!("{key}#{id}")) {
                    after.add(&list.id, &derived(&[&list.id, &id]), &id);
                }
            }
            let held = unit.theirs.parts.iter();
            let held = held.filter(|(id, _)| after.id(&list.id, id).is_some());
            for (_, part) in held {
                let named = part.rules.iter().flat_map(|rule| &rule.tags);
                carried.extend(named.filter(|tag| bare.contains(*tag)).cloned());
                carried.extend(part.tags.iter().cloned());
            }
            carried.extend(unit.now.own.iter().cloned());
        }
    }
    for (id, item) in fresh_items(world, depot) {
        if !taken(id) {
            continue;
        }
        carried.extend(depot.tags_of(&item.path));
        if let Some(list) = depot.stock.list(&item.path) {
            let to = derived(&[&world.state.id, id]);
            for part in super::import::part_ids(list) {
                after.add(&to, &derived(&[&to, &part]), &part);
            }
            let tags = list.groups.iter().flat_map(|group| {
                let steps = group.steps.iter().flat_map(|step| &step.tags);
                group.tags.iter().chain(steps)
            });
            carried.extend(depot.guids(&tags.copied().collect::<Vec<_>>()));
            let rules = list.groups.iter().flat_map(|group| {
                let steps = group.steps.iter().flat_map(|step| &step.rules);
                group.rules.iter().chain(steps)
            });
            let named: Vec<u64> = rules.flat_map(|rule| &rule.tags).copied().collect();
            carried.extend(depot.guids(&named).intersection(&bare).cloned());
        }
    }
    for origin in world.state.origins.items.values() {
        if let Some(item) = depot.stable.get(&origin.id) {
            carried.extend(depot.tags_of(&item.path));
        }
    }
    after.parts.retain(|id| depot.parts.contains(id));
    after.tags.extend(carried);
    after
}

/// An id that comes out the same each time, so that an update can be shown before it is made.
fn derived(from: &[&str]) -> String {
    let hash = hash_of(from);
    let at = |from: usize, to: usize| &hash[from..to];
    // As the others look, of version 8: made in a way of its own.
    format!(
        "{}-{}-8{}-8{}-{}",
        at(0, 8),
        at(8, 12),
        at(13, 16),
        at(17, 20),
        at(20, 32)
    )
}

/// What the library has that it did not have when something was last taken from it.
fn fresh_items<'a>(world: &World, depot: &'a Depot) -> Vec<(&'a String, &'a Stable)> {
    let library = depot.stock.id.as_str();
    let origins = &world.state.origins;
    let Some(origin) = origins.libraries.get(library) else {
        return Vec::new();
    };
    let items = origins
        .items
        .values()
        .filter(|item| item.library == library);
    let mut here: BTreeSet<&str> = items.map(|item| item.id.as_str()).collect();
    for (_, list) in &world.lists {
        here.extend(units_of(list).map(|(is, _)| is.id.as_str()));
    }
    let new = depot.stable.iter();
    let mut new: Vec<_> = new
        .filter(|(id, _)| !origin.known.contains(*id) && !here.contains(id.as_str()))
        .collect();
    new.sort_by(|a, b| a.1.path.cmp(&b.1.path));
    new
}

/// Where in the project the library's folder `dir` is, or would be.
fn place_of(world: &World, depot: &Depot, dir: &Path) -> PathBuf {
    let origins = &world.state.origins;
    let top = &depot.stock.tree.path;
    if dir == top || !dir.starts_with(top) {
        let origin = origins.libraries.get(&depot.stock.id);
        let place = origin.and_then(|origin| place_in(&world.root, &origin.place));
        return place
            .filter(|place| place.starts_with(docs_dir(&world.root)) && place.is_dir())
            .unwrap_or_else(|| docs_dir(&world.root));
    }
    let id = depot.stable.iter().find(|(_, item)| item.path == dir);
    let mut items = origins.items.iter();
    let held = id.and_then(|(id, _)| {
        items.find_map(|(key, item)| document_in(&world.root, key).filter(|_| item.id == *id))
    });
    if let Some(held) = held {
        return held;
    }
    let above = dir.parent().unwrap_or(top);
    place_of(world, depot, above).join(dir.file_name().unwrap_or_default())
}

/// A file or folder that was put in the project before the library had an id for it.
fn is_here_already(to: &Path, item: &Stable) -> bool {
    match item.kind {
        ItemKind::Folder => to.is_dir(),
        ItemKind::Checklist => false,
        ItemKind::File => {
            to.is_file() && hash_file_sha256(to, &mut |_| {}).as_ref() == Some(&item.content)
        }
    }
}

fn target_of(world: &World, depot: &Depot, item: &Stable) -> PathBuf {
    let above = item.path.parent().unwrap_or(&depot.stock.tree.path);
    place_of(world, depot, above).join(item.path.file_name().unwrap_or_default())
}

/// What is new about the folders and files. The checklists in `going` can go.
fn item_news(world: &World, depot: &Depot, going: BTreeSet<String>) -> Vec<ItemNews> {
    let mut out = held_news(world, depot);
    // A folder goes only with all that is in it.
    let mut gone = going;
    let removed = out
        .iter()
        .filter(|news| news.change == ChangeKind::Removed && news.held.is_none());
    gone.extend(removed.map(|news| news.key.clone()));
    out.retain(|news| {
        news.change != ChangeKind::Removed
            || news.kind != ItemKind::Folder
            || inside_of(&world.root, &news.key)
                .iter()
                .all(|path| gone.contains(&signoff_key(&world.root, path)))
    });
    for (id, item) in fresh_items(world, depot) {
        if is_here_already(&target_of(world, depot, item), item) {
            continue;
        }
        let shown = item.path.strip_prefix(&depot.stock.tree.path);
        out.push(ItemNews {
            key: id.clone(),
            path: shown
                .unwrap_or(&item.path)
                .to_string_lossy()
                .replace('\\', "/"),
            kind: item.kind,
            change: ChangeKind::New,
            from: None,
            to: item.version,
            held: None,
            fields: Vec::new(),
            parts: Vec::new(),
        });
    }
    out
}

/// What is new about the folders and files that the project has.
fn held_news(world: &World, depot: &Depot) -> Vec<ItemNews> {
    let library = depot.stock.id.as_str();
    let origins = &world.state.origins.items;
    let origins = origins.iter().filter(|(_, from)| from.library == library);
    let mut out: Vec<ItemNews> = Vec::new();
    for (key, from) in origins.clone() {
        // One that says it is somewhere else is none of the project's.
        let Some(path) = document_in(&world.root, key).filter(|path| path.exists()) else {
            continue;
        };
        let is_dir = path.is_dir();
        let mut news = ItemNews {
            key: key.clone(),
            path: super::library::shown_key(key),
            kind: if is_dir {
                ItemKind::Folder
            } else {
                ItemKind::File
            },
            change: ChangeKind::Changed,
            from: Some(from.version),
            to: Version::default(),
            held: None,
            fields: Vec::new(),
            parts: Vec::new(),
        };
        let hash = || hash_file_sha256(&path, &mut |_| {}).unwrap_or_default();
        let locked = |changed: bool| {
            if world.signed.contains(key) {
                Some(Held::Signed)
            } else if changed && !is_dir && item_is_busy(&path) {
                Some(Held::InUse)
            } else {
                None
            }
        };
        let Some(item) = depot.stable.get(&from.id) else {
            if depot.is_gone(&from.id, from.version) {
                news.change = ChangeKind::Removed;
                news.held = locked(true);
                if news.held.is_none() && !is_dir && hash() != from.content {
                    news.held = Some(Held::Worked);
                }
                out.push(news);
            }
            continue;
        };
        news.to = item.version;
        if !is_dir && item.content != from.content {
            let mine = hash();
            if mine != item.content {
                news.fields.push(FieldNews {
                    field: Field::Content,
                    was: None,
                    mine: Value::Other,
                    theirs: Value::Other,
                    conflict: mine != from.content,
                    held: false,
                });
            }
        }
        let had = from.tags.iter().cloned().collect();
        let theirs = depot.tags_of(&item.path);
        let content = !news.fields.is_empty();
        news.fields
            .extend(tags_news(world, depot, &path, &had, &theirs));
        if !news.fields.is_empty() {
            news.held = locked(content);
            out.push(news);
        }
    }
    out
}

/// Everything under the folder of the project that has this `key`.
fn inside_of(root: &Path, key: &str) -> Vec<PathBuf> {
    fn look(path: &Path, way: &Way<'_>, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                way.go(&path, is_link(&entry), |way| look(&path, way, out));
            }
            out.push(path);
        }
    }
    let mut out = Vec::new();
    if let Some(path) = document_in(root, key) {
        look(&path, &Way::from(&path), &mut out);
    }
    out
}

/// All that is new in the library, for a project that is about to lose what is in `going`.
fn news_of(world: &World, depot: &Depot, going: &[PathBuf]) -> Vec<ItemNews> {
    let library = depot.stock.id.as_str();
    let here = Here::of(world, library);
    let offered = after_of(world, depot, &here, None);
    let views = Views {
        before: here.there(),
        after: offered.there(),
    };
    let mut out = Vec::new();
    for (path, list) in &world.lists {
        let key = signoff_key(&world.root, path);
        let mut news = ItemNews {
            path: super::library::shown_key(&key),
            kind: ItemKind::Checklist,
            change: ChangeKind::Changed,
            from: None,
            to: Version::default(),
            held: world.locked.contains(&key).then_some(Held::Signed),
            fields: Vec::new(),
            parts: Vec::new(),
            key,
        };
        for (is, whole) in units_of(list).filter(|(is, _)| is.library == library) {
            let Some(unit) = Unit::of(world, depot, &here, list, is, whole) else {
                if whole && depot.is_gone(&is.id, is.version) {
                    news.change = ChangeKind::Removed;
                    news.from = Some(is.version);
                    if news.held.is_none() && is_worked(world, &here, list, is) {
                        news.held = Some(Held::Worked);
                    }
                }
                continue;
            };
            news.from = news.from.max(Some(is.version));
            news.to = news
                .to
                .max(unit.now.is.as_ref().map_or_default(|is| is.version));
            let parts = unit.parts_news(world, depot, &news.key, &views);
            news.parts.extend(parts);
            // Two parts of one checklist from the same library checklist ask but once.
            for field in unit.own_news(world, depot, path) {
                if !news.fields.iter().any(|held| held.field == field.field) {
                    news.fields.push(field);
                }
            }
        }
        let mut seen = BTreeSet::new();
        news.parts.retain(|part| seen.insert(part.key.clone()));
        if news.itself() || !news.parts.is_empty() {
            out.push(news);
        }
    }
    let lists = out
        .iter()
        .filter(|news| news.change == ChangeKind::Removed && news.held.is_none())
        .map(|news| news.key.clone());
    let going = going.iter().map(|path| signoff_key(&world.root, path));
    let going = lists.chain(going).collect();
    out.extend(item_news(world, depot, going));
    out
}

/// Whether anything was answered or changed in a checklist since it was taken.
fn is_worked(world: &World, here: &Here, list: &Checklist, is: &ListVersion) -> bool {
    let Some(base) = world.bases.get(&is.base) else {
        return true;
    };
    let mut steps = list.groups.iter().flat_map(|group| &group.steps);
    if list.title != base.list.title || steps.any(|step| step.answer != crate::Answer::default()) {
        return true;
    }
    let had = form_there(base);
    let mine = form_here(world, here, list, is);
    let mut parts = mine.parts.iter();
    parts.any(|(id, part)| merge::is_changed(had.parts.get(id), part, &here.there()))
}

/// What an update does with a file.
enum FileOp {
    /// A folder or file that the library has and the project not.
    New { from: PathBuf, to: PathBuf },
    /// The library's version in place of the one here.
    Replace {
        from: PathBuf,
        to: PathBuf,
        was: String,
    },
    /// The library's version beside the one here.
    Beside { from: PathBuf, to: PathBuf },
}

/// An update, worked out.
struct Plan {
    world: World,
    /// The checklists that change, by their place in `world`.
    changed: BTreeSet<usize>,
    /// Those that are new, by the library's file.
    new_lists: Vec<(PathBuf, usize)>,
    files: Vec<(FileOp, String)>,
    /// Tags and origins of folders and files, by key.
    notes: BTreeMap<String, ItemOrigin>,
    issues: Vec<RuleIssue>,
    done: Updated,
}

impl Plan {
    /// Checks that all it writes and deletes is in the project, also where a folder there is a link:
    /// what lies behind that is not the project's to change.
    fn check_places(&self) -> Result<(), Error> {
        let new = self.new_lists.iter().map(|(_, ix)| ix);
        let lists = self.changed.iter().chain(new);
        let lists = lists.map(|ix| &self.world.lists[*ix].0);
        let files = self.files.iter().map(|(op, _)| match op {
            FileOp::New { to, .. } | FileOp::Replace { to, .. } | FileOp::Beside { to, .. } => to,
        });
        let mut all = lists.chain(files).chain(&self.done.to_delete);
        let mut seen = HashSet::new();
        match all.find(|path| !stays_in(&self.world.root, path, &mut seen)) {
            Some(path) => Err(Error::LeadsOutside(path.clone())),
            None => Ok(()),
        }
    }
}

struct Work<'a> {
    depot: &'a Depot,
    picks: &'a Picks,
    here: Here,
    after: Here,
    plan: Plan,
}

fn work_out(world: World, depot: &Depot, picks: &Picks) -> Plan {
    let library = depot.stock.id.as_str();
    let here = Here::of(&world, library);
    let after = after_of(&world, depot, &here, Some(picks));
    let before = world.clone();
    let mut work = Work {
        depot,
        picks,
        here,
        after,
        plan: Plan {
            world,
            changed: BTreeSet::new(),
            new_lists: Vec::new(),
            files: Vec::new(),
            notes: BTreeMap::new(),
            issues: Vec::new(),
            done: Updated::default(),
        },
    };
    let news = news_of(&before, depot, &[]);
    for item in news.iter().filter(|item| item.held.is_none()) {
        work.take(&before, item);
    }
    for (id, item) in fresh_items(&before, depot) {
        let to = target_of(&before, depot, item);
        if is_here_already(&to, item) {
            work.note(&signoff_key(&before.root, &to), id, item);
        }
    }
    work.settle();
    let mut plan = work.plan;
    let gone: Vec<&PathBuf> = plan.done.to_delete.iter().collect();
    plan.world.lists.iter_mut().for_each(|(path, list)| {
        if gone.contains(&&*path) {
            list.library = None;
        }
    });
    let issues = rule_issues(&before, &plan.world, &plan.done.to_delete);
    plan.issues.extend(issues);
    plan
}

impl Work<'_> {
    fn take(&mut self, before: &World, news: &ItemNews) {
        let picked = self.picks.contains_key(&news.key);
        match (news.kind, news.change) {
            (_, ChangeKind::Removed) if !picked || self.keeps_some(before, news) => {}
            (_, ChangeKind::Removed) => {
                let Some(path) = document_in(&before.root, &news.key) else {
                    return;
                };
                self.plan.done.to_delete.push(path);
                // Where it is from is forgotten once it is deleted, which can be undone.
                self.plan.world.state.origins.items.remove(&news.key);
            }
            (ItemKind::Checklist, ChangeKind::Changed) => {
                let mut any = false;
                for part in &news.parts {
                    if self.picks.contains_key(&part.key) && part.offers() {
                        any = true;
                        match part.change {
                            ChangeKind::New => self.plan.done.added += 1,
                            _ => self.plan.done.changed += 1,
                        }
                    }
                }
                if picked && !news.fields.is_empty() {
                    any = true;
                    self.plan.done.changed += 1;
                }
                let at = before.lists.iter();
                let mut at = at.map(|(path, _)| signoff_key(&before.root, path));
                if let Some(ix) = at.position(|key| key == news.key).filter(|_| any) {
                    self.take_list(before, ix, &news.key);
                }
            }
            _ if !picked => {}
            (ItemKind::Checklist, ChangeKind::New) => self.take_new_list(before, &news.key),
            (_, ChangeKind::New) => {
                let Some(item) = self.depot.stable.get(&news.key) else {
                    return;
                };
                let to = target_of(before, self.depot, item);
                let to = if item.kind == ItemKind::Folder {
                    to
                } else {
                    free_name(to.parent().unwrap_or(&before.root), &to)
                };
                let key = signoff_key(&before.root, &to);
                self.note(&key, &news.key, item);
                let from = item.path.clone();
                self.plan.files.push((FileOp::New { from, to }, key));
                self.plan.done.added += 1;
            }
            (_, ChangeKind::Changed) => self.take_file(before, news),
        }
    }

    /// Whether something in the folder is to stay, and so the folder too.
    fn keeps_some(&self, before: &World, news: &ItemNews) -> bool {
        let key = |path: &PathBuf| signoff_key(&before.root, path);
        news.kind == ItemKind::Folder
            && inside_of(&before.root, &news.key)
                .iter()
                .any(|path| !self.picks.contains_key(&key(path)))
    }

    /// Writes down which item of the library the one at `key` is, and gives it the tags.
    fn note(&mut self, key: &str, id: &str, item: &Stable) {
        let state = &mut self.plan.world.state;
        let was = state.origins.items.get(key);
        let had = was.map_or_default(|was| was.tags.iter().cloned().collect());
        let theirs = self.depot.tags_of(&item.path);
        let origin = ItemOrigin {
            library: self.depot.stock.id.clone(),
            id: id.to_owned(),
            version: item.version,
            at: item.at,
            content: item.content.clone(),
            tags: theirs.iter().cloned().collect(),
        };
        state.origins.items.insert(key.to_owned(), origin.clone());
        self.plan.notes.insert(key.to_owned(), origin);
        self.tag_file(key, &had, &theirs);
    }

    /// Gives the item at `key` the tags that the library put on it since `had`.
    fn tag_file(&mut self, key: &str, had: &BTreeSet<String>, theirs: &BTreeSet<String>) {
        let Some(path) = document_in(&self.plan.world.root, key) else {
            return;
        };
        let mine = tags_here(&self.plan.world, &self.depot.stock.id, &path);
        let next = merged_set(had, &mine, theirs);
        let held = self.plan.world.state.file_tags.get(key);
        let held = held.cloned().unwrap_or_default();
        let tags = self.tag_ids(&next, &held);
        let held = &mut self.plan.world.state.file_tags;
        if tags.is_empty() {
            held.remove(key);
        } else {
            held.insert(key.to_owned(), tags);
        }
    }

    /// The project's ids for these tags, those of `held` where they are the same. One that the
    /// project does not have yet is made.
    fn tag_ids(&mut self, tags: &BTreeSet<String>, held: &[u64]) -> Vec<u64> {
        let library = self.depot.stock.id.as_str();
        let state = &mut self.plan.world.state;
        let mut out: Vec<u64> = Vec::new();
        for guid in tags {
            if let Some(id) = guid.strip_prefix("own:") {
                out.extend(id.parse::<u64>());
                continue;
            }
            let is_it = |id: &u64| guid_here(state, library, *id).as_ref() == Some(guid);
            let same: Vec<u64> = held.iter().copied().filter(is_it).collect();
            if !same.is_empty() {
                out.extend(same);
                continue;
            }
            // Either may have been renamed since, and another tag may have the name now.
            let known = state.origins.tags.iter().find(|from| {
                let mut tags = state.tags.iter();
                from.library == library && from.id == *guid && tags.any(|tag| tag.id == from.here)
            });
            if let Some(known) = known {
                out.push(known.here);
            } else if let Some(tag) = self.depot.tag(guid) {
                out.push(tag_here(state, library, tag, true));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn take_file(&mut self, before: &World, news: &ItemNews) {
        let state = &before.state;
        let Some(from) = state.origins.items.get(&news.key) else {
            return;
        };
        let Some(item) = self.depot.stable.get(&from.id) else {
            return;
        };
        let Some(to) = document_in(&before.root, &news.key) else {
            return;
        };
        let content = news.fields.iter().find(|news| news.field == Field::Content);
        if let Some(content) = content {
            let source = item.path.clone();
            let op = match (content.conflict, self.picks.get(&news.key)) {
                (false, _) => Some(FileOp::Replace {
                    from: source,
                    to,
                    was: from.content.clone(),
                }),
                (true, Some(Take::Library)) => Some(FileOp::Beside { from: source, to }),
                (true, _) => None,
            };
            self.plan.files.extend(op.map(|op| (op, news.key.clone())));
        }
        self.plan.done.changed += 1;
        self.note(&news.key, &from.id, item);
    }

    /// The library's rule with the ids of the project, for the part `at` of the checklist `list`.
    fn rule_here(&mut self, list: &str, at: &str, rule: &merge::Rule) -> StepRule {
        let here = |id: &String| match id.strip_prefix("own:") {
            Some(own) => Some(own.to_owned()),
            None => self.after.id(list, id).cloned(),
        };
        let spot = |spot: &Spot| {
            let step = here(&spot.step)?;
            Some(Spot {
                step,
                ..spot.clone()
            })
        };
        StepRule {
            id: derived(&[at, &rule.raw.id]),
            when: rule.raw.when.clone(),
            targets: rule.targets.iter().filter_map(here).collect(),
            cell: rule.raw.cell.clone(),
            spots: rule.spots.iter().filter_map(spot).collect(),
            tags: self.tag_ids(&rule.tags, &[]),
        }
    }

    fn take_new_list(&mut self, before: &World, id: &str) {
        let depot = self.depot;
        let Some((item, mother)) = depot.mother(id) else {
            return;
        };
        let to = target_of(before, depot, item);
        let to = free_name(to.parent().unwrap_or(&before.root), &to);
        let mut list = mother.clone();
        list.id = derived(&[&before.state.id, id]);
        list.revision = 1;
        list.tag_source = None;
        let mut own_ids = HashMap::new();
        let there = self.after.clone();
        let there = there.there();
        for group in &mut list.groups {
            let (rules, tags) =
                self.parts_here(&list.id, &group.id, &group.rules, &group.tags, &there);
            let next = derived(&[&list.id, &group.id]);
            own_ids.insert(std::mem::replace(&mut group.id, next.clone()), next);
            (group.rules, group.tags) = (rules, tags);
            for step in &mut group.steps {
                let (rules, tags) =
                    self.parts_here(&list.id, &step.id, &step.rules, &step.tags, &there);
                let next = derived(&[&list.id, &step.id]);
                own_ids.insert(std::mem::replace(&mut step.id, next.clone()), next);
                (step.rules, step.tags) = (rules, tags);
                step.table = self.table_here(&list.id, step.table.take(), &|tag| depot.guid(tag));
            }
        }
        let mut is = super::import::versions(&depot.stock.id, mother, &own_ids);
        is.base = format!("new-{}", list.id);
        let base = depot.stock.base_of(&item.path, mother);
        self.plan.world.bases.insert(is.base.clone(), base);
        list.library = Some(is);
        let key = signoff_key(&before.root, &to);
        self.tag_file(&key, &BTreeSet::new(), &depot.tags_of(&item.path));
        let at = self.plan.world.lists.len();
        self.plan.world.lists.push((to, list));
        self.plan.new_lists.push((item.path.clone(), at));
        self.plan.done.added += 1;
    }

    /// The library's table with formulas that name the project's steps: which of the library's they
    /// are is forgotten once the library drops them. `guid` says the ids of its tags, in whose place
    /// it gets the project's.
    fn table_here(
        &mut self,
        list: &str,
        mut table: Option<Table>,
        guid: &dyn Fn(u64) -> Option<String>,
    ) -> Option<Table> {
        if let Some(table) = &mut table {
            table.aim(&|id| self.after.step(list, id));
            let tags = table.tags().into_iter();
            let here: HashMap<u64, u64> = tags
                .filter_map(|tag| {
                    let here = self.tag_ids(&BTreeSet::from([guid(tag)?]), &[]);
                    Some((tag, *here.first()?))
                })
                .collect();
            table.retag(&|tag| here.get(&tag).copied());
        }
        table
    }

    /// Whether a formula in another checklist than the one at `path` names the library's step `id`:
    /// one from before [`Self::table_here`] that was not taken over again, such as a signed one.
    fn is_named_beside(&self, path: &Path, id: &str) -> bool {
        let found = Cell::new(false);
        let lists = self.plan.world.lists.iter();
        for (_, list) in lists.filter(|(held, _)| held != path) {
            aim_list(&mut list.clone(), &|step| {
                found.set(found.get() || step == id);
                step.to_owned()
            });
        }
        found.get()
    }

    fn parts_here(
        &mut self,
        list: &str,
        mother: &str,
        rules: &[StepRule],
        tags: &[u64],
        there: &There<'_>,
    ) -> (Vec<StepRule>, Vec<u64>) {
        let at = derived(&[list, mother]);
        let depot = self.depot;
        let mut out = Vec::new();
        for rule in rules {
            let rule = merge::Rule::of(rule, &str::to_owned, depot.guids(&rule.tags));
            if let Some(rule) = rule.within(there) {
                out.push(self.rule_here(list, &at, &rule));
            }
        }
        (out, self.tag_ids(&depot.guids(tags), &[]))
    }

    /// Takes what is picked of the checklist at `ix`.
    fn take_list(&mut self, before: &World, ix: usize, key: &str) {
        let (path, was) = &before.lists[ix];
        let library = self.depot.stock.id.clone();
        let mut list = was.clone();
        // As in `table_here`, for what was taken over before.
        aim_list(&mut list, &|id| self.after.step(&was.id, id));
        let count = units_of(was).count();
        for at in 0..count {
            let here = list.clone();
            let Some((is, whole)) = units_of(&here).nth(at) else {
                continue;
            };
            if is.library != library {
                continue;
            }
            let Some(unit) = Unit::of(before, self.depot, &self.here, &here, is, whole) else {
                continue;
            };
            let next = self.take_unit(&unit, &mut list, path, key);
            let slot = if whole {
                list.library.as_mut()
            } else {
                let first = usize::from(list.library.is_some());
                list.taken.get_mut(at - first)
            };
            if let Some(slot) = slot {
                *slot = next;
            }
        }
        list.revision = list.revision.saturating_add(1);
        self.plan.world.lists[ix].1 = list;
        self.plan.changed.insert(ix);
    }

    fn take_unit(
        &mut self,
        unit: &Unit<'_>,
        list: &mut Checklist,
        path: &Path,
        key: &str,
    ) -> ListVersion {
        let (here, after) = (self.here.clone(), self.after.clone());
        let views = Views {
            before: here.there(),
            after: after.there(),
        };
        let itself = self.picks.get(key).copied();
        let take = |id: &str| self.picks.get(&format!("{key}#{id}")).copied();
        let part = |id: &str| {
            let part = unit.is.parts.get(id);
            part.map_or_else(|| own(id), |part| part.id.clone())
        };
        let mut is = unit.is.clone();
        let mut decided: BTreeSet<String> = BTreeSet::new();
        let mut held_types = BTreeSet::new();
        let fresh: BTreeSet<String> = unit
            .fresh()
            .into_iter()
            .filter(|id| take(id).is_some())
            .collect();
        // A new step comes with its group.
        let mut fresh = with_groups(fresh, &unit.theirs.skeleton, &unit.mine);
        // The same library checklist can be in this one twice: what is new comes once.
        let there = super::import::part_ids(list);
        let twice = |id: &String| there.contains(&derived(&[&list.id, id]));
        decided.extend(fresh.iter().filter(|id| twice(id)).cloned());
        fresh.retain(|id| !twice(id));
        let removed = unit.removed(&views.before);
        let mut gone = BTreeSet::new();
        let mut base = unit.base.clone();
        for (id, worked) in &removed {
            let leaves = !worked && take(id).is_some();
            if leaves || (*worked && !self.is_named_beside(path, id)) {
                // What was worked on stays, as the project's own.
                let_go(&mut is, id, &mut base);
                decided.insert(id.clone());
            }
            if leaves {
                gone.insert(id.clone());
            }
        }
        let picked: Vec<(String, Take)> = unit
            .theirs
            .parts
            .keys()
            .filter(|id| unit.mine.parts.contains_key(*id))
            .filter(|id| unit.step(id).is_none_or(|step| !step.answer.complete))
            .filter_map(|id| Some((id.clone(), take(id)?)))
            .collect();
        let (mut groups, mut steps) = merge::apart(list, &part);
        for (id, take) in picked {
            let place = At {
                list: &list.id,
                path,
                id: &id,
                library_wins: take == Take::Library,
            };
            if self.take_part(unit, &place, &views, &mut groups, &mut steps) {
                held_types.insert(id.clone());
            } else {
                mark(&mut is, &id, &unit.version(&id));
            }
            decided.insert(id);
        }
        for id in &fresh {
            self.add_part(unit, list, id, &views.after, &mut groups, &mut steps);
            is.parts.insert(derived(&[&list.id, id]), unit.version(id));
            decided.insert(id.clone());
        }
        // Only the project's own order is new: that stays.
        let order = unit
            .order()
            .is_some_and(|conflict| itself.is_some_and(|take| !conflict || take == Take::Library));
        let mut skeleton = arranged(
            unit.mine.skeleton.clone(),
            &unit.theirs.skeleton,
            &fresh,
            order,
            unit.whole,
        );
        for (_, steps) in &mut skeleton {
            steps.retain(|id| !gone.contains(id));
        }
        // A group goes only once nothing is left in it.
        skeleton.retain(|(id, steps)| !gone.contains(id) || !steps.is_empty());
        for (id, _) in skeleton.iter().filter(|(id, _)| gone.remove(id)) {
            decided.remove(id);
            let parts = unit.is.parts.clone().into_iter();
            is.parts.extend(parts.filter(|(_, part)| part.id == *id));
        }
        list.groups = merge::build(&skeleton, &mut groups, &mut steps);
        if let Some(take) = itself.filter(|_| unit.whole) {
            self.take_title(unit, take, list, key);
        }
        take_begin(list, &mut base.list, unit);
        merge::rebase(
            &mut base,
            &unit.now,
            &decided,
            &held_types,
            &gone,
            itself.is_some(),
        );
        is.base = format!("new-{}", derived(&[&list.id, &unit.is.base, &unit.is.id]));
        self.plan.world.bases.insert(is.base.clone(), base);
        is
    }

    /// Takes the title and the tags of the checklist itself.
    fn take_title(&mut self, unit: &Unit<'_>, take: Take, list: &mut Checklist, key: &str) {
        let known = !unit.base.undecided.contains("");
        let was = known.then_some(&unit.base.list.title);
        let wins = take == Take::Library;
        choose(&mut list.title, was, &unit.now.list.title, wins);

        let had = unit.base.own.iter().filter(|_| known).cloned().collect();
        let theirs = unit.now.own.iter().cloned().collect();
        self.tag_file(key, &had, &theirs);
    }

    /// Takes the library's changes of one group or step. Whether its answer type had to stay.
    fn take_part(
        &mut self,
        unit: &Unit<'_>,
        at: &At<'_>,
        views: &Views<'_>,
        groups: &mut HashMap<String, crate::Group>,
        steps: &mut HashMap<String, Step>,
    ) -> bool {
        let (mine, theirs) = (&unit.mine.parts[at.id], &unit.theirs.parts[at.id]);
        let was = unit.was(at.id);
        let wins = at.library_wins;
        let rules = part_rules(was, mine, theirs, &views.before, &views.after, wins);
        let none = BTreeSet::new();
        let had = was.map_or(&none, |was| &was.tags);
        let (here, held) = match (groups.get(at.id), steps.get(at.id)) {
            (Some(group), _) => (group.id.clone(), &group.tags),
            (_, Some(step)) => (step.id.clone(), &step.tags),
            _ => return false,
        };
        let tags = self.tag_ids(&merged_set(had, &mine.tags, &theirs.tags), held);
        let added: Vec<StepRule> = rules
            .add
            .iter()
            .map(|rule| self.rule_here(at.list, &here, rule))
            .collect();
        let rule_at = |rules: Vec<StepRule>| RuleAt {
            list: at.path.to_path_buf(),
            source: here.clone(),
            rules,
        };
        for (own, library) in &rules.both {
            let library = self.rule_here(at.list, &here, library);
            self.plan.issues.push(RuleIssue::BothChanged {
                own: rule_at(own.iter().map(|rule| rule.raw.clone()).collect()),
                library: rule_at(vec![library]),
                replaced: wins,
            });
        }
        for own in &rules.own {
            for new in added.iter().filter(|new| {
                let kind = theirs.answer.as_ref().map(|asks| asks.kind);
                meet(&own.raw, new) && are_opposed(&own.raw, new, kind)
            }) {
                self.plan.issues.push(RuleIssue::Opposed {
                    own: rule_at(vec![own.raw.clone()]),
                    library: rule_at(vec![new.clone()]),
                });
            }
        }
        let rules: Vec<StepRule> = rules
            .keep
            .into_iter()
            .map(|rule| rule.raw)
            .chain(added)
            .collect();
        if let Some(group) = groups.get_mut(at.id) {
            choose(
                &mut group.title,
                was.map(|was| &was.text),
                &theirs.text,
                wins,
            );
            (group.rules, group.tags) = (rules, tags);
            return false;
        }
        let Some(step) = steps.get_mut(at.id) else {
            return false;
        };
        choose(&mut step.code, was.map(|was| &was.code), &theirs.code, wins);
        choose(&mut step.text, was.map(|was| &was.text), &theirs.text, wins);
        choose(
            &mut step.required,
            was.map(|was| &was.required),
            &theirs.required,
            wins,
        );
        (step.rules, step.tags) = (rules, tags);
        let Some(asks) = &theirs.answer else {
            return false;
        };
        let state = &self.plan.world.state;
        let library = &self.depot.stock.id;
        let is = merge::Asks::of(step, &|id| self.after.mother(id), &|tag| {
            guid_here(state, library, tag)
        });
        let next = is.merged(was.and_then(|was| was.answer.as_ref()), asks, wins);
        if next == is {
            return false;
        }
        if !next.fits(step.answer.value.as_ref()) {
            return true;
        }
        if !next.kind.takes(step.answer.value.as_ref()) {
            step.answer.value = None;
        }
        let guid = |tag| next.tags.get(&tag).cloned();
        (step.answer_type, step.table) = (next.kind, self.table_here(at.list, next.table, &guid));
        step.answer.revision = step.answer.revision.saturating_add(1);
        false
    }

    /// Adds a group or step that is new in the library.
    fn add_part(
        &mut self,
        unit: &Unit<'_>,
        list: &Checklist,
        id: &str,
        there: &There<'_>,
        groups: &mut HashMap<String, crate::Group>,
        steps: &mut HashMap<String, Step>,
    ) {
        let next = derived(&[&list.id, id]);
        let mother = &unit.now.list;
        if let Some(step) = mother.step(id) {
            let (rules, tags) = self.parts_here(&list.id, id, &step.rules, &step.tags, there);
            let depot = self.depot;
            let guid = |tag| depot.guid(tag);
            let step = Step {
                id: next,
                rules,
                tags,
                table: self.table_here(&list.id, step.table.clone(), &guid),
                ..step.clone()
            };
            steps.insert(id.to_owned(), step);
        } else if let Some(group) = mother.groups.iter().find(|group| group.id == id) {
            let (rules, tags) = self.parts_here(&list.id, id, &group.rules, &group.tags, there);
            let group = crate::Group {
                id: next,
                title: group.title.clone(),
                steps: Vec::new(),
                rules,
                tags,
            };
            groups.insert(id.to_owned(), group);
        }
    }

    /// Writes down that the project is up to date with the library, once nothing is left to decide.
    fn settle(&mut self) {
        let left = news_of(&self.plan.world, self.depot, &self.plan.done.to_delete);
        let done = |path: &str| {
            let mut gone = self.plan.done.to_delete.iter();
            gone.any(|gone| signoff_key(&self.plan.world.root, gone) == path)
        };
        let is_open = |item: &ItemNews| {
            !done(&item.key)
                && item.held != Some(Held::Worked)
                && (item.itself() || item.parts.iter().any(|p| p.held != Some(Held::Worked)))
        };
        let open: BTreeSet<String> = left
            .iter()
            .filter(|item| is_open(item))
            .map(|item| item.key.clone())
            .collect();
        let stock = &self.depot.stock;
        for &ix in &self.plan.changed {
            let (path, list) = &mut self.plan.world.lists[ix];
            if open.contains(&signoff_key(&self.plan.world.root, path)) {
                continue;
            }
            let units = list.library.iter_mut().chain(&mut list.taken);
            for is in units.filter(|is| is.library == stock.id) {
                let mother = self.depot.mother(&is.id);
                if let Some(now) = mother.and_then(|(_, mother)| mother.library.as_ref()) {
                    (is.version, is.at) = (now.version, now.at);
                }
            }
        }
        let oldest = lowest(&self.plan.world, &stock.id);
        let libraries = &mut self.plan.world.state.origins.libraries;
        let origin = libraries
            .entry(stock.id.clone())
            .or_insert_with(|| LibraryOrigin {
                version: oldest,
                // What there was then is not known, so nothing is called new.
                known: self.depot.record.clone(),
                ..LibraryOrigin::default()
            });
        origin.name.clone_from(&stock.name);
        // What was taken and is deleted later is not offered again.
        let taken = self
            .picks
            .keys()
            .filter(|key| self.depot.record.contains(*key));
        origin.known.extend(taken.cloned());
        if open.is_empty() && self.depot.waiting.is_empty() {
            origin.version = stock.version;
            origin.known.clone_from(&self.depot.record);
        }
    }
}

/// Which part of which checklist is taken, and how.
struct At<'a> {
    list: &'a str,
    path: &'a Path,
    id: &'a str,
    library_wins: bool,
}

/// `mine` becomes `theirs` if only the library changed it, or if the library wins.
fn choose<T: PartialEq + Clone>(mine: &mut T, was: Option<&T>, theirs: &T, library_wins: bool) {
    let unchanged = was == Some(&*mine);
    if was != Some(theirs) && (unchanged || library_wins) {
        mine.clone_from(theirs);
    }
}

fn mark(is: &mut ListVersion, id: &str, version: &PartVersion) {
    for part in is.parts.values_mut().filter(|part| part.id == id) {
        part.clone_from(version);
    }
}

/// The part `id`, which the library dropped, is no longer the library's. Only `base` still says
/// that it was.
fn let_go(is: &mut ListVersion, id: &str, base: &mut ListBase) {
    is.parts.retain(|here, part| {
        let stays = part.id != id;
        if !stays {
            base.dropped.insert(here.clone(), id.to_owned());
        }
        stays
    });
}

/// `fresh` with the groups that its steps are in, where the project does not have them.
fn with_groups(mut fresh: BTreeSet<String>, theirs: &Skeleton, mine: &Form) -> BTreeSet<String> {
    for (group, steps) in theirs {
        if !mine.parts.contains_key(group) && steps.iter().any(|step| fresh.contains(step)) {
            fresh.insert(group.clone());
        }
    }
    fresh
}

/// The oldest version of the library that something in the project is of.
fn lowest(world: &World, library: &str) -> Version {
    let lists = world.lists.iter().flat_map(|(_, list)| units_of(list));
    let lists = lists.filter(|(is, _)| is.library == library);
    lists.map(|(is, _)| is.version).min().unwrap_or_default()
}

/// The tag ids of `path` and of each folder above it, up to the project's own.
#[must_use]
pub fn tags_over(root: &Path, held: &BTreeMap<String, Vec<u64>>, path: &Path) -> Vec<u64> {
    if held.is_empty() {
        return Vec::new();
    }
    path.ancestors()
        .take_while(|above| above.starts_with(root))
        .filter_map(|above| held.get(&signoff_key(root, above)))
        .flatten()
        .copied()
        .collect()
}

/// What the rules come to in `after` that they did not in `before`.
fn rule_issues(before: &World, after: &World, to_delete: &[PathBuf]) -> Vec<RuleIssue> {
    let kept: Vec<&(PathBuf, Checklist)> = after
        .lists
        .iter()
        .filter(|(path, _)| !to_delete.contains(path))
        .collect();
    let mut out = new_circles(before, after, &kept);
    let names: HashMap<&str, String> = before
        .lists
        .iter()
        .flat_map(|(_, list)| &list.groups)
        .flat_map(|group| {
            let steps = group.steps.iter().map(|step| {
                let name = format!("{} {}", step.code, step.text);
                (step.id.as_str(), name.trim().to_owned())
            });
            std::iter::once((group.id.as_str(), group.title.clone())).chain(steps)
        })
        .collect();
    let here: HashSet<&str> = kept
        .iter()
        .flat_map(|(_, list)| &list.groups)
        .flat_map(|group| {
            let steps = group.steps.iter().map(|step| step.id.as_str());
            std::iter::once(group.id.as_str()).chain(steps)
        })
        .collect();
    let types: HashMap<&str, AnswerType> = before
        .lists
        .iter()
        .flat_map(|(_, list)| &list.groups)
        .flat_map(|group| &group.steps)
        .map(|step| (step.id.as_str(), step.answer_type))
        .collect();
    for (path, list) in kept {
        for group in &list.groups {
            let own = (&group.id, None, &group.rules);
            let steps = group.steps.iter();
            let steps = steps.map(|step| (&step.id, Some(step.answer_type), &step.rules));
            for (id, answer, rules) in std::iter::once(own).chain(steps) {
                for rule in rules {
                    let at = RuleAt {
                        list: path.clone(),
                        source: id.clone(),
                        rules: vec![rule.clone()],
                    };
                    let spots = rule.spots.iter().map(|spot| spot.step.as_str());
                    let gone: BTreeSet<&str> = rule
                        .targets
                        .iter()
                        .map(String::as_str)
                        .chain(spots)
                        .filter(|target| !here.contains(target))
                        .collect();
                    let targets: Vec<String> = gone
                        .into_iter()
                        .filter_map(|target| names.get(target).cloned())
                        .collect();
                    let was = types.get(id.as_str()).copied();
                    let never = answer.is_some_and(|answer| {
                        Some(answer) != was
                            && !can_match(answer, rule)
                            && was.is_none_or(|was| can_match(was, rule))
                    });
                    if never {
                        out.push(RuleIssue::Never(at.clone()));
                    }
                    if !targets.is_empty() {
                        out.push(RuleIssue::Gone { at, targets });
                    }
                }
            }
        }
    }
    out
}

/// The circles of rules that were not there before.
fn new_circles(before: &World, after: &World, kept: &[&(PathBuf, Checklist)]) -> Vec<RuleIssue> {
    let found =
        |world: &World, lists: &[&(PathBuf, Checklist)]| -> Vec<(BTreeSet<String>, Vec<RuleAt>)> {
            let tags: Vec<Vec<u64>> = lists
                .iter()
                .map(|(path, _)| tags_over(&world.root, &world.state.file_tags, path))
                .collect();
            let placed: Vec<Placed<'_>> = lists
                .iter()
                .zip(&tags)
                .map(|((_, list), tags)| Placed { list, tags })
                .collect();
            let circles = circles(&placed, None).into_iter();
            circles
                .map(|circle| {
                    let links: Vec<RuleAt> = circle
                        .iter()
                        .map(|link| {
                            let at = lists.iter().find(|(_, list)| list.id == link.list.id);
                            RuleAt {
                                list: at.map_or_default(|(path, _)| path.clone()),
                                source: link.step.map_or(&link.group.id, |step| &step.id).clone(),
                                rules: link.rules.iter().map(|&rule| rule.clone()).collect(),
                            }
                        })
                        .collect();
                    (
                        links.iter().map(|link| link.source.clone()).collect(),
                        links,
                    )
                })
                .collect()
        };
    let was = found(before, &before.lists.iter().collect::<Vec<_>>());
    let now = found(after, kept);
    // With so many, some are not told: all count as new.
    let many = was.len().max(now.len()) >= MAX_CIRCLES;
    let known = |ids: &BTreeSet<String>| !many && was.iter().any(|(held, _)| held == ids);
    now.into_iter()
        .filter(|(ids, _)| !known(ids))
        .map(|(_, links)| RuleIssue::Circle(links))
        .collect()
}

/// The newest copy of each library in the folder.
fn newest(folder: &Path) -> Result<BTreeMap<String, LibrarySummary>, Error> {
    let mut out: BTreeMap<String, LibrarySummary> = BTreeMap::new();
    for library in libraries(folder)?
        .into_iter()
        .filter(LibrarySummary::is_set_up)
    {
        let held = out.get(&library.id);
        if held.is_none_or(|held| held.info.version < library.info.version) {
            out.insert(library.id.clone(), library);
        }
    }
    Ok(out)
}

fn asked_key(library: &str, list: &str) -> String {
    format!("{library}/{list}")
}

/// Checklists that say nothing of a library, but have the name of one of its checklists and a step
/// in common with it: made with Slide up to 0.15.
fn matches_in(world: &World, stock: &LibraryStock) -> Vec<(PathBuf, String)> {
    let texts = |list: &Checklist| -> HashSet<String> {
        let steps = list.groups.iter().flat_map(|group| &group.steps);
        steps
            .map(|step| step.text.trim().to_lowercase())
            .filter(|text| !text.is_empty() && *text != NEW_STEP_TEXT.to_lowercase())
            .collect()
    };
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    for (path, list) in &world.lists {
        let known = list.library.is_some()
            || !list.taken.is_empty()
            || world.locked.contains(&signoff_key(&world.root, path))
            || world
                .state
                .origins
                .asked
                .contains(&asked_key(&stock.id, &list.id));
        if known {
            continue;
        }
        let name = key_name(path).to_lowercase();
        let mine = texts(list);
        let mother = stock.lists.iter().find(|(there, mother)| {
            key_name(there).to_lowercase() == name
                && mother.library.is_some()
                && !out.iter().any(|(_, id)| *id == mother.id)
                && !mine.is_disjoint(&texts(mother))
        });
        out.extend(mother.map(|(_, mother)| (path.clone(), mother.id.clone())));
    }
    out
}

/// What is new for the project in the libraries in `folder`.
///
/// # Errors
///
/// Fails when the project or the folder cannot be read, or nothing is new in the libraries that can
/// be and the project uses one that cannot.
pub fn library_news(root: &Path, folder: &Path) -> Result<Vec<LibraryNews>, Error> {
    if is_library(root) || super::is_archived(root) {
        return Ok(Vec::new());
    }
    let world = read_world(root)?;
    let mut out = Vec::new();
    let mut failed = None;
    for library in newest(folder)?.into_values() {
        let id = library.id.as_str();
        let mut lists = world.lists.iter().flat_map(|(_, list)| units_of(list));
        let used =
            world.state.origins.libraries.contains_key(id) || lists.any(|(is, _)| is.library == id);
        match news_from(&world, library, used) {
            Ok(news) => out.extend(news.filter(LibraryNews::offers)),
            Err(error) if used => {
                failed.get_or_insert(error);
            }
            Err(_) => {}
        }
    }
    match failed {
        Some(error) if out.is_empty() => Err(error),
        _ => Ok(out),
    }
}

/// What one library has for the project, which has something of it if it is `used`.
fn news_from(
    world: &World,
    library: LibrarySummary,
    used: bool,
) -> Result<Option<LibraryNews>, Error> {
    if !library.info.version.is_published() {
        return Ok(None);
    }
    let id = library.id;
    let origins = &world.state.origins;
    let origin = origins.libraries.get(&id);
    let from = origin.map_or_else(|| lowest(world, &id), |origin| origin.version);
    let newer = used && library.info.version > from;
    // A project that notes what comes from a library is not asked: a name in common says nothing
    // in it.
    let unnamed = !world.state.notes_origins
        && world.lists.iter().any(|(_, list)| {
            let asked = origins.asked.contains(&asked_key(&id, &list.id));
            list.library.is_none() && list.taken.is_empty() && !asked
        });
    if !newer && !unnamed {
        return Ok(None);
    }
    let stock = read_library(&library.root)?;
    let matches = if unnamed {
        matches_in(world, &stock)
    } else {
        Vec::new()
    };
    let mut news = LibraryNews {
        id,
        name: library.name,
        from,
        to: library.info.version,
        releases: Vec::new(),
        items: Vec::new(),
        waiting: Vec::new(),
        matches,
        stock,
    };
    if newer {
        let depot = read_depot(&library.root)?;
        let mut world = world.clone();
        name_early(&mut world, &depot);
        news.items = news_of(&world, &depot, &[]);
        news.releases = depot.releases;
        news.releases.reverse();
        news.waiting = depot.waiting;
        news.stock = depot.stock;
    }
    Ok(Some(news))
}

fn find_library(folder: &Path, id: &str) -> Result<LibrarySummary, Error> {
    let mut held = newest(folder)?;
    held.remove(id).ok_or(Error::UpdateChanged)
}

/// Says that these ids are about to be made, and nothing that differs each time.
fn agreed_on(plan: &Plan, depot: &Depot, picks: &Picks) -> String {
    let changed = plan.changed.iter().copied();
    let new = plan.new_lists.iter().map(|(_, ix)| *ix);
    let mut lists = Vec::new();
    for ix in changed.chain(new) {
        let (path, list) = &plan.world.lists[ix];
        let mut list = list.clone();
        super::library::clear_answers(&mut list);
        list.revision = 0;
        list.library = None;
        list.taken.clear();
        list.tag_source = None;
        lists.push((path, list));
    }
    let tags: Vec<_> = plan
        .world
        .state
        .tags
        .iter()
        .map(|tag| (tag.id, &tag.name))
        .collect();
    let files: Vec<_> = plan.files.iter().map(|(_, key)| key).collect();
    hash_of(&[
        &format!("{picks:?}"),
        &depot.stock.version.to_string(),
        &format!("{:?}", plan.issues),
        &format!("{lists:?}"),
        &format!("{tags:?} {files:?} {:?}", plan.done.to_delete),
    ])
}

/// Works out what taking `picks` from the library would do. Writes nothing.
///
/// # Errors
///
/// Fails when the project or the library cannot be read.
pub fn preview_update(
    root: &Path,
    folder: &Path,
    library: &str,
    picks: &Picks,
) -> Result<UpdatePreview, Error> {
    let depot = read_depot(&find_library(folder, library)?.root)?;
    let mut world = read_world(root)?;
    name_early(&mut world, &depot);
    let plan = work_out(world, &depot, picks);
    plan.check_places()?;
    Ok(UpdatePreview {
        agreed: agreed_on(&plan, &depot, picks),
        issues: plan.issues,
        lists: plan.world.lists,
        tags: plan.world.state.tags,
    })
}

fn require_update(root: &Path, actor: &Actor) -> Result<ProjectState, Error> {
    require_identity(actor)?;
    let state = load_writable(root)?.state;
    if state.may_update(&actor.account) {
        Ok(state)
    } else {
        Err(Error::UpdateLocked)
    }
}

/// Takes `picks` from the library, as [`preview_update`] showed it.
///
/// # Errors
///
/// Fails when this person may not do it, or a file cannot be written. If it would not come to what
/// was `agreed` on, it fails with [`Error::UpdateChanged`] and nothing is written.
pub fn apply_update(
    root: &Path,
    folder: &Path,
    library: &str,
    picks: &Picks,
    agreed: &str,
    actor: &Actor,
) -> Result<Updated, Error> {
    require_update(root, actor)?;
    adopt_all_lists(root)?;
    let _adopt = lock_shared(root, ADOPT_LOCK)?.kept();
    let mut paths: Vec<(String, PathBuf)> = Vec::new();
    for key in picks.keys() {
        let path = list_key(key).and_then(|key| document_in(root, key));
        if let Some(path) = path.filter(|path| path.is_file()) {
            paths.push((load_checklist(&path)?.id, path));
        }
    }
    paths.sort();
    paths.dedup();
    let mut locks = Vec::new();
    for (_, path) in &paths {
        locks.push(lock_checklist(path, root)?.kept());
    }
    let depot = read_depot(&find_library(folder, library)?.root)?;
    let mut before = read_world(root)?;
    let was = before.state.clone();
    name_early(&mut before, &depot);
    let mut plan = work_out(before.clone(), &depot, picks);
    if agreed_on(&plan, &depot, picks) != agreed {
        return Err(Error::UpdateChanged);
    }
    plan.check_places()?;
    {
        // The tags first: a checklist that is written says what the tags in it are called.
        let _lock = lock_shared(root, PROJECT_LOCK)?;
        let mut state = load_writable(root)?.state;
        if state != was {
            return Err(Error::UpdateChanged);
        }
        state.tags.clone_from(&plan.world.state.tags);
        let origins = &plan.world.state.origins;
        state.origins.tags.clone_from(&origins.tags);
        write_project_state(root, &state)?;
    }
    let mut writer = Writer {
        root,
        depot: &depot,
        moved: BTreeMap::new(),
        written: Vec::new(),
        fetched: Vec::new(),
        store: None,
    };
    let changes = |plan: &Plan| -> Vec<_> {
        let changed = plan.changed.iter().map(|ix| &plan.world.lists[*ix]);
        let changed = changed.map(|(path, list)| (path.clone(), Some(list.clone())));
        // The name of a new one can be taken: it gets another one as it is written.
        let new = plan.new_lists.iter().map(|(_, ix)| &plan.world.lists[*ix]);
        let new = new.map(|(path, list)| {
            let name = format!("{}.list", list.id);
            (path.with_file_name(name), Some(list.clone()))
        });
        changed.chain(new).collect()
    };
    let done = writer
        .fetch(&plan.files)
        .and_then(|()| keep_results(root, &changes(&plan), actor, &before.lists))
        .and_then(|()| writer.write(&before, &mut plan));
    // What is in place is written down even if the rest failed, or it would be offered again.
    let noted = writer.note(&plan, done.is_ok());
    drop(locks);
    stamp_files(root, &writer.written, actor, Stamping::Saved);
    done.and(noted)?;
    let detail = format!("version {}", depot.stock.version);
    append_history(root, actor, "library_update", &depot.stock.name, &detail)?;
    Ok(plan.done)
}

struct Writer<'a> {
    root: &'a Path,
    depot: &'a Depot,
    /// The keys that things got, by those they were to have.
    moved: BTreeMap<String, String>,
    written: Vec<PathBuf>,
    /// The library's files, copied to the project's drive before anything in it changes. In the
    /// order of [`Plan::files`].
    fetched: Vec<Option<PathBuf>>,
    store: Option<tempfile::TempDir>,
}

impl Writer<'_> {
    /// Makes the folder at `path` and those above it. An existing one can be written in capitals.
    fn folder(&self, path: &Path) -> Result<PathBuf, Error> {
        if path.is_dir() || !path.starts_with(self.root) {
            return Ok(path.to_path_buf());
        }
        let above = self.folder(path.parent().unwrap_or(self.root))?;
        open_folder(self.root, &above, &key_name(path), false).map(|(path, _)| path)
    }

    /// Copies the library's files beside the project's, so that one that cannot be read, or a full
    /// drive, stops the update before it begins.
    fn fetch(&mut self, files: &[(FileOp, String)]) -> Result<(), Error> {
        let data = self.root.join(DATA_DIR);
        let store = tempfile::Builder::new()
            .prefix(super::leftovers::FETCHED)
            .tempdir_in(&data);
        let store = store.map_err(|e| Error::io(&data, e))?;
        for (ix, (op, _)) in files.iter().enumerate() {
            let (FileOp::New { from, .. }
            | FileOp::Beside { from, .. }
            | FileOp::Replace { from, .. }) = op;
            if from.is_dir() {
                self.fetched.push(None);
                continue;
            }
            let held = store.path().join(ix.to_string());
            fs::copy(from, &held).map_err(|e| Error::io(from, e))?;
            // Only what was published is taken.
            let item = self.depot.stable.values().find(|item| item.path == *from);
            let hash = hash_file_sha256(&held, &mut |_| {});
            if item.map(|item| &item.content) != hash.as_ref() {
                return Err(Error::UpdateChanged);
            }
            self.fetched.push(Some(held));
        }
        self.store = Some(store);
        Ok(())
    }

    fn write(&mut self, before: &World, plan: &mut Plan) -> Result<(), Error> {
        // The checklists first: they are what others may be working in.
        self.write_lists(before, plan)?;
        for (ix, (op, key)) in plan.files.iter().enumerate() {
            let held = self.fetched.get(ix).cloned().flatten().unwrap_or_default();
            let to = match op {
                FileOp::New { from, to } if from.is_dir() => self.folder(to)?,
                FileOp::New { from, to } => {
                    let into = self.folder(to.parent().unwrap_or(self.root))?;
                    self.place(&held, from, &into)?
                }
                FileOp::Beside { from, to } => {
                    let into = to.parent().unwrap_or(self.root);
                    let made = self.place(&held, from, into)?;
                    self.written.push(made);
                    continue;
                }
                FileOp::Replace { to, was, .. } => {
                    if load_signoffs(self.root)
                        .get(key)
                        .is_some_and(|marks| !marks.is_empty())
                    {
                        return Err(Error::UpdateChanged);
                    }
                    replace(&held, to, was)?;
                    to.clone()
                }
            };
            self.moved.insert(key.clone(), signoff_key(self.root, &to));
            if to.is_file() {
                self.written.push(to);
            }
        }
        Ok(())
    }

    /// Whether the checklist is where it was, as it was, and not signed.
    fn is_same(&self, path: &Path, was: &Checklist) -> Result<bool, Error> {
        let now = load_checklist(path).map_err(|_error| Error::UpdateChanged)?;
        let signed = holds_key(&locked_lists(self.root)?, &signoff_key(self.root, path));
        Ok(!signed && now.id == was.id && now.revision == was.revision)
    }

    fn write_lists(&mut self, before: &World, plan: &mut Plan) -> Result<(), Error> {
        let new: Vec<usize> = plan.new_lists.iter().map(|(_, ix)| *ix).collect();
        for &ix in plan.changed.iter().chain(&new) {
            let (path, list) = &mut plan.world.lists[ix];
            if let Some((_, was)) = before.lists.get(ix)
                && !self.is_same(path, was)?
            {
                return Err(Error::UpdateChanged);
            }
            let mut made = Vec::new();
            let bases = &plan.world.bases;
            for is in list.library.iter_mut().chain(&mut list.taken) {
                if let Some(base) = bases.get(&is.base).filter(|_| is.base.starts_with("new-")) {
                    is.base = keep_base(self.root, base)?;
                    made.push(is.base.clone());
                }
            }
            if new.contains(&ix) {
                let into = self.folder(path.parent().unwrap_or(self.root))?;
                let name = key_name(path);
                let to = new_names::make_new(self.root, &into, split_name(&name), |to| {
                    new_names::put_new(to, |tmp| write_list(self.root, tmp, list))
                })?;
                let key = signoff_key(self.root, path);
                self.moved.insert(key, signoff_key(self.root, &to));
                *path = to;
            } else {
                write_list(self.root, path, list)?;
            }
            self.written.push(path.clone());
            // Nothing points at them any more.
            if let Some((_, was)) = before.lists.get(ix) {
                let now: Vec<&String> = units_of(list).map(|(is, _)| &is.base).collect();
                for (is, _) in units_of(was).filter(|(is, _)| !now.contains(&&is.base)) {
                    remove_base(self.root, &is.base);
                }
            }
        }
        Ok(())
    }

    /// Puts the fetched file `held` into the folder `into`, under the name it has in the library.
    fn place(&self, held: &Path, from: &Path, into: &Path) -> Result<PathBuf, Error> {
        let name = key_name(from);
        new_names::make_new(self.root, into, split_name(&name), |to| {
            new_names::rename_new(held, to).map_err(|e| Error::io(to, e))
        })
    }

    /// Writes down the tags and origins of what came. With `all`, how far the library was taken.
    fn note(&self, plan: &Plan, all: bool) -> Result<(), Error> {
        let _lock = lock_shared(self.root, PROJECT_LOCK)?;
        let mut state = load_writable(self.root)?.state;
        let next = &plan.world.state;
        for (key, origin) in &plan.notes {
            let to = self.moved.get(key).unwrap_or(key);
            // One that was to be replaced and was not is still what it was.
            let waits = plan.files.iter().any(|(_, held)| held == key);
            let done = all || !waits || self.moved.contains_key(key);
            if !done || !document_in(self.root, to).is_some_and(|path| path.exists()) {
                continue;
            }
            state.origins.items.insert(to.clone(), origin.clone());
            tag_as(&mut state, next, key, to);
        }
        // The library can rename them from now on.
        for (key, item) in &mut state.origins.items {
            let named = next.origins.items.get(key);
            if let Some(named) = named.filter(|_| item.id.starts_with(EARLY)) {
                item.id.clone_from(&named.id);
            }
        }
        for (path, _) in &plan.world.lists {
            let key = signoff_key(self.root, path);
            let from = self.moved.iter().find(|(_, to)| **to == key);
            let from = from.map_or(&key, |(from, _)| from).clone();
            if self.written.contains(path) {
                tag_as(&mut state, next, &from, &key);
            }
        }
        if all {
            let library = &self.depot.stock.id;
            if let Some(origin) = next.origins.libraries.get(library) {
                state
                    .origins
                    .libraries
                    .insert(library.clone(), origin.clone());
            }
        }
        write_project_state(self.root, &state)
    }
}

/// Puts the fetched file `held` in place of the one at `to`, if that is still what it `was`.
fn replace(held: &Path, to: &Path, was: &str) -> Result<(), Error> {
    let bytes = fs::read(held).map_err(|e| Error::io(held, e))?;
    let same = || hash_file_sha256(to, &mut |_| {}).as_deref() == Some(was);
    replace_same(to, &bytes, same).map_err(|e| Error::io(to, e))
}

/// Gives the item at `to` the tags that `next` has for `from`.
fn tag_as(state: &mut ProjectState, next: &ProjectState, from: &str, to: &str) {
    match next.file_tags.get(from) {
        Some(tags) => {
            state.file_tags.insert(to.to_owned(), tags.clone());
        }
        None => {
            state.file_tags.remove(to);
        }
    }
}

/// Notes that checklists of a project made with Slide up to 0.15 are the library's: `pairs` of the
/// checklist here and the id of the library's. The lists in `refused` are none, and are not asked
/// about again.
///
/// # Errors
///
/// Fails when this person may not do it, or a file cannot be read or written.
pub fn link_by_name(
    root: &Path,
    folder: &Path,
    library: &str,
    pairs: &[(PathBuf, String)],
    refused: &[PathBuf],
    actor: &Actor,
) -> Result<(), Error> {
    require_update(root, actor)?;
    let summary = find_library(folder, library)?;
    let stock = read_library(&summary.root)?;
    let mut asked = Vec::new();
    for path in refused {
        asked.push(asked_key(library, &load_checklist(path)?.id));
    }
    let mut written = Vec::new();
    for (path, id) in pairs {
        let Some((from, mother)) = stock.lists.iter().find(|(_, list)| list.id == *id) else {
            return Err(Error::UpdateChanged);
        };
        let _lock = lock_checklist(path, root)?;
        let mut list = load_checklist(path)?;
        let parts = same_parts(&list, mother);
        let mut base = stock.base_of(from, mother);
        base.undecided = super::import::part_ids(mother);
        base.undecided.insert(String::new());
        list.library = Some(ListVersion {
            library: library.to_owned(),
            id: id.clone(),
            version: Version::default(),
            at: 0,
            parts,
            base: keep_base(root, &base)?,
        });
        list.revision = list.revision.saturating_add(1);
        write_list(root, path, &mut list)?;
        written.push(path.clone());
        asked.push(asked_key(library, &list.id));
    }
    let known = published_items(&summary.root)?.record;
    let lock = lock_shared(root, PROJECT_LOCK)?;
    let mut state = load_writable(root)?.state;
    state.origins.asked.extend(asked);
    if !pairs.is_empty() {
        for tag in &stock.tags {
            // A tag of the same name is the same tag; the others come with what has them.
            let name = tag.name.to_lowercase();
            if state
                .tags
                .iter()
                .any(|held| held.name.to_lowercase() == name)
            {
                tag_here(&mut state, library, tag, true);
            }
        }
        let origins = &mut state.origins.libraries;
        let origin = origins.entry(library.to_owned());
        let origin = origin.or_insert_with(|| LibraryOrigin {
            name: stock.name.clone(),
            known,
            ..LibraryOrigin::default()
        });
        // What was linked is compared with this version too.
        let older = summary.info.releases.iter().map(|release| release.version);
        let older = older.filter(|version| *version < stock.version).max();
        origin.version = origin.version.min(older.unwrap_or_default());
    }
    write_project_state(root, &state)?;
    drop(lock);
    stamp_files(root, &written, actor, Stamping::Saved);
    if !pairs.is_empty() {
        append_history(
            root,
            actor,
            "link_library",
            &stock.name,
            "noted its checklists",
        )?;
    }
    Ok(())
}

/// Lets the new steps of `list` go on with the codes of the library's, once some of those are here
/// and unless it has a beginning of its own.
fn take_begin(list: &mut Checklist, base: &mut Checklist, unit: &Unit<'_>) {
    let now = &unit.now.list;
    let follows = unit.whole && list.code_begin == base.code_begin;
    if follows && super::codes::begins_codes(now, list) {
        list.code_begin.clone_from(&now.code_begin);
        base.code_begin.clone_from(&now.code_begin);
    }
}

/// Whether two steps are the same one.
type Same<'a> = &'a dyn Fn(&Step, &Step) -> bool;

/// Which parts of `list` are those of `mother`: steps by what they say or their code, groups by
/// their title.
fn same_parts(list: &Checklist, mother: &Checklist) -> BTreeMap<String, PartVersion> {
    let mut out = BTreeMap::new();
    let mut free: Vec<&Step> = mother
        .groups
        .iter()
        .flat_map(|group| &group.steps)
        .collect();
    let mut left: Vec<&Step> = list.groups.iter().flat_map(|group| &group.steps).collect();
    let mut add = |here: &str, there: &str| {
        let part = PartVersion {
            id: there.to_owned(),
            version: Version::default(),
            at: 0,
        };
        out.insert(here.to_owned(), part);
    };
    let text = |step: &Step| step.text.trim().to_lowercase();
    // What Slide calls a new step says nothing: both may have begun one of their own.
    let begun = [list, mother].map(super::codes::given_begins);
    let begun = begun.iter().flatten().map(String::as_str).chain(["NEW-"]);
    let begun: Vec<String> = begun.map(str::to_lowercase).collect();
    let code = |step: &Step| {
        let code = step.code.trim().to_lowercase();
        let given = begun.iter().any(|begin| {
            let number = code.strip_prefix(begin.as_str());
            number.is_some_and(|number| {
                number.len() >= 3 && number.bytes().all(|c| c.is_ascii_digit())
            })
        });
        (!code.is_empty() && !given).then_some(code)
    };
    let ways: [Same<'_>; 3] = [
        &|a, b| text(a) == text(b) && a.code.trim() == b.code.trim(),
        &|a, b| text(a) == text(b),
        &|a, b| code(a).is_some() && code(a) == code(b),
    ];
    for same in ways {
        left.retain(|step| {
            let Some(ix) = free.iter().position(|other| same(step, other)) else {
                return true;
            };
            add(&step.id, &free.remove(ix).id);
            false
        });
    }
    let mut groups: Vec<_> = mother.groups.iter().collect();
    for group in &list.groups {
        let title = |held: &crate::Group| held.title.trim().to_lowercase();
        let same = groups.iter().position(|other| title(other) == title(group));
        if let Some(ix) = same {
            add(&group.id, &groups.remove(ix).id);
        }
    }
    out
}

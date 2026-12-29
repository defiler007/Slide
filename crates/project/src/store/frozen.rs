// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What becomes of the formulas in the other checklists when something is deleted that they take
//! from: a signed one keeps its results, and in the others the ranges are drawn in.

use super::{
    Actor, BTreeMap, Checklist, DATA_DIR, Deserialize, Error, FROZEN_FILE, FROZEN_LOCK, Path,
    PathBuf, Placed, Serialize, Verdict, append_history, find_project_root, list_checklists,
    load_checklist, load_project, lock_checklist, lock_shared, locked_lists, read_json,
    signoff_key, stamp_path, tags_over, unix_now, write_json, write_list,
};
use crate::table::{Book, CellId, Figure, FrozenCell, Hidden, Lost, Moved, Went, lost_between};
use std::collections::{BTreeSet, HashSet};

/// Beside the sign-offs. By the id of the checklist, for that stays when its file is renamed.
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct FrozenFile {
    #[serde(default)]
    lists: BTreeMap<String, Vec<FrozenCell>>,
}

fn frozen_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(FROZEN_FILE)
}

fn read_frozen(root: &Path) -> Result<FrozenFile, Error> {
    let mut tries = 0;
    loop {
        match read_json(&frozen_path(root)) {
            Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                return Ok(FrozenFile::default());
            }
            // Someone is just replacing it.
            Err(Error::Io { .. }) if tries < 5 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            read => return read,
        }
    }
}

/// Gives the signed ones among the checklists of the project at `root` the results that they keep.
pub(super) fn attach(root: &Path, lists: &mut [(PathBuf, Checklist)]) {
    let Ok(mut file) = read_frozen(root) else {
        return;
    };
    if file.lists.is_empty() {
        return;
    }
    // If nobody knows which are signed, any may be.
    let locked = locked_lists(root).ok();
    for (path, list) in lists {
        let is_signed = locked
            .as_ref()
            .is_none_or(|keys| super::holds_key(keys, &signoff_key(root, path)));
        if is_signed && let Some(frozen) = file.lists.remove(&list.id) {
            list.frozen = frozen;
        }
    }
}

/// The formulas of a checklist that is not signed any more, or signed anew, come to what they come
/// to.
pub(super) fn thaw(root: &Path, path: &Path) -> Result<(), Error> {
    if !super::is_list_path(path) || !frozen_path(root).exists() {
        return Ok(());
    }
    let id = load_checklist(path)?.id;
    let _lock = lock_shared(root, FROZEN_LOCK)?;
    let mut file = read_frozen(root)?;
    if file.lists.remove(&id).is_some() {
        write_json(&frozen_path(root), &file)?;
    }
    Ok(())
}

/// Before the checklist at `path`, which `was`, is written as `now`.
pub(super) fn before_write(
    root: &Path,
    path: &Path,
    was: &Checklist,
    now: &Checklist,
    actor: &Actor,
) -> Result<(), Error> {
    if lost_between(was, Some(now), &|_| false, ("", 0)).is_empty() {
        return Ok(());
    }
    let lists = list_checklists(root);
    // As the project writes its path: this one can have other capitals.
    let held = lists.iter().find(|(_, list)| list.id == was.id);
    let path = held.map_or(path, |(path, _)| path);
    let changes = [(path.to_path_buf(), Some(now.clone()))];
    keep_results(root, &changes, actor, &lists)
}

/// Before the items at `paths` are deleted: signed checklists keep what they come to with what is
/// in them. If they are not deleted after all, that changes nothing.
///
/// # Errors
///
/// Fails when the project's files cannot be read or written.
pub fn keep_before_delete(root: &Path, paths: &[PathBuf], actor: &Actor) -> Result<(), Error> {
    if locked_lists(root)?.is_empty() {
        return Ok(());
    }
    let lists = list_checklists(root);
    let name = |path: &Path| {
        let key = signoff_key(root, path);
        PathBuf::from(if cfg!(windows) {
            key.to_lowercase()
        } else {
            key
        })
    };
    let goes = |path: &Path| paths.iter().any(|gone| name(path).starts_with(name(gone)));
    let changes: Vec<_> = lists
        .iter()
        .filter(|(path, _)| goes(path))
        .map(|(path, _)| (path.clone(), None))
        .collect();
    keep_results(root, &changes, actor, &lists)
}

/// What the formulas of some checklists come to, and what rules hide there.
struct Outcome {
    book: Book,
    hidden: Hidden,
}

impl Outcome {
    fn of(
        root: &Path,
        file_tags: &BTreeMap<String, Vec<u64>>,
        lists: &[(PathBuf, Checklist)],
    ) -> Self {
        let tags: Vec<Vec<u64>> = lists
            .iter()
            .map(|(path, _)| tags_over(root, file_tags, path))
            .collect();
        let placed: Vec<Placed<'_>> = lists
            .iter()
            .zip(&tags)
            .map(|((_, list), tags)| Placed { list, tags })
            .collect();
        Self {
            hidden: Verdict::of(&placed).cells().clone(),
            book: Book::of_lists(lists.iter().map(|(_, list)| list)),
        }
    }
}

/// Whether two results say the same: how a number is written is no part of it.
fn is_same(one: &Figure, other: &Figure) -> bool {
    match (one, other) {
        (Figure::Number(one, _), Figure::Number(other, _)) => {
            (one - other).abs() <= one.abs().max(other.abs()) * 1e-12
        }
        _ => one == other,
    }
}

/// A deletion, with what the formulas of the project come to before and after it.
struct Deletion {
    lost: Vec<Lost>,
    /// Those of it that had rules.
    by_rules: Vec<Lost>,
    before: Outcome,
    after: Outcome,
}

impl Deletion {
    /// The results that the signed checklist `list` is to keep, and whether that is more than it
    /// kept.
    fn results_of(&self, list: &Checklist) -> (Vec<FrozenCell>, bool) {
        let cells: Vec<(&str, &CellId, &str)> = self.before.book.formulas_of(list).collect();
        let wanted: Vec<(&str, &CellId)> =
            cells.iter().map(|(step, cell, _)| (*step, *cell)).collect();
        let was = self.before.book.figures(&wanted, &self.before.hidden);
        let now = self.after.book.figures(&wanted, &self.after.hidden);
        let mut frozen = Vec::new();
        let mut is_more = false;
        for ((step, cell, formula), (was, now)) in cells.into_iter().zip(was.iter().zip(&now)) {
            let is_held = self.before.book.frozen(step, cell).is_some();
            let held = list
                .frozen
                .iter()
                .find(|held| held.step == step && held.cell == *cell);
            // One that does not count: its deletion was undone, or someone is just about to do it.
            // If it is what goes now, the result to keep is the one of now.
            let waits = held.filter(|held| {
                !is_held
                    && !held
                        .lost
                        .iter()
                        .any(|one| self.lost.iter().any(|two| one.meets(two)))
            });
            if !is_held && is_same(was, now) {
                frozen.extend(waits.cloned());
                continue;
            }
            let needs = self.before.book.needs(step, cell);
            let needs: Vec<(&str, &CellId)> = needs
                .iter()
                .map(|look| (look.step.as_str(), &look.cell))
                .collect();
            let tags = self.before.book.tags_by(&needs);
            let mut gone: Vec<Lost> = self
                .lost
                .iter()
                .filter_map(|lost| lost.among(&needs, &tags))
                .collect();
            // Or a rule went with it, which hid something that the formula takes from.
            let shows =
                |(step, _): &(&str, &CellId)| self.before.hidden.differs(&self.after.hidden, step);
            if gone.is_empty() && !is_held && needs.iter().any(shows) {
                gone.clone_from(&self.by_rules);
            }
            if let Some(held) = held.filter(|_| is_held) {
                let mut held = held.clone();
                is_more |= !gone.is_empty();
                held.lost.retain(|one| {
                    !gone
                        .iter()
                        .any(|two| one.what == two.what && one.meets(two))
                });
                held.lost.extend(gone);
                frozen.push(held);
                continue;
            }
            if gone.is_empty() {
                frozen.extend(waits.cloned());
                continue;
            }
            gone.extend(waits.into_iter().flat_map(|held| held.lost.iter().cloned()));
            let made = FrozenCell::new(step, cell, formula, was, gone);
            is_more |= made.is_some();
            frozen.extend(made);
        }
        (frozen, is_more)
    }
}

/// Before the checklists at the paths in `changes` become what is beside them, or go: has the
/// signed ones among `lists`, which are all of the project, keep the results that come out another
/// way without what is deleted by that.
pub(super) fn keep_results(
    root: &Path,
    changes: &[(PathBuf, Option<Checklist>)],
    actor: &Actor,
    lists: &[(PathBuf, Checklist)],
) -> Result<(), Error> {
    let locked = locked_lists(root)?;
    if locked.is_empty() {
        return Ok(());
    }
    let change = |path: &Path| changes.iter().find(|(held, _)| held == path);
    let mut lists = lists.to_vec();
    let mut next: Vec<(PathBuf, Checklist)> = Vec::new();
    for (path, list) in &lists {
        match change(path) {
            Some((_, Some(now))) => next.push((path.clone(), now.clone())),
            Some((_, None)) => {}
            None => next.push((path.clone(), list.clone())),
        }
    }
    let new = changes
        .iter()
        .filter(|(path, _)| lists.iter().all(|(held, _)| held != path));
    next.extend(new.filter_map(|(path, list)| Some((path.clone(), list.clone()?))));

    let is_there = |step: &str| next.iter().any(|(_, list)| list.step(step).is_some());
    let who = (actor.name.as_str(), unix_now());
    let written = lists
        .iter()
        .filter_map(|(path, was)| Some((was, change(path)?)));
    let lost: Vec<Lost> = written
        .flat_map(|(was, (_, now))| lost_between(was, now.as_ref(), &is_there, who))
        .collect();
    let is_signed = |locked: &BTreeSet<String>, path: &Path| {
        change(path).is_none() && super::holds_key(locked, &signoff_key(root, path))
    };
    if lost.is_empty() || !lists.iter().any(|(path, _)| is_signed(&locked, path)) {
        return Ok(());
    }

    let file_tags = load_project(root)?.state.file_tags;
    // Two who delete at once would each write down what they saw without the other. Whoever is
    // second goes by what the first wrote.
    let _lock = lock_shared(root, FROZEN_LOCK)?.kept();
    let locked = locked_lists(root)?;
    let signed = |path: &Path| is_signed(&locked, path);
    let file = read_frozen(root);
    for (path, list) in lists.iter_mut().filter(|(path, _)| signed(path)) {
        let held = file.as_ref().ok().and_then(|file| file.lists.get(&list.id));
        list.frozen = held.cloned().unwrap_or_default();
        if let Some((_, next)) = next.iter_mut().find(|(held, _)| held == path) {
            next.frozen.clone_from(&list.frozen);
        }
    }
    let lists = lists.as_slice();
    let by_rules: Vec<Lost> = lost
        .iter()
        .filter(|lost| {
            let mut groups = lists.iter().flat_map(|(_, list)| &list.groups);
            groups.any(|group| lost.has_rules(group))
        })
        .cloned()
        .collect();
    let before = Outcome::of(root, &file_tags, lists);
    // What is not kept now is not to be kept for an earlier deletion that was undone.
    for (_, list) in &mut next {
        let mut frozen = std::mem::take(&mut list.frozen);
        frozen.retain(|held| before.book.frozen(&held.step, &held.cell).is_some());
        list.frozen = frozen;
    }
    let after = Outcome::of(root, &file_tags, &next);
    let gone = Deletion {
        lost,
        by_rules,
        before,
        after,
    };
    let mut kept: Vec<(&Path, &Checklist, Vec<FrozenCell>, bool)> = Vec::new();
    for (path, list) in lists.iter().filter(|(path, _)| signed(path)) {
        let (frozen, is_more) = gone.results_of(list);
        if frozen != list.frozen {
            kept.push((path, list, frozen, is_more));
        }
    }
    if kept.is_empty() {
        return Ok(());
    }
    let mut file = file?;
    for (_, list, frozen, _) in &kept {
        if frozen.is_empty() {
            file.lists.remove(&list.id);
        } else {
            file.lists.insert(list.id.clone(), frozen.clone());
        }
    }
    write_json(&frozen_path(root), &file)?;
    for (path, ..) in kept.iter().filter(|(.., is_more)| *is_more) {
        let key = signoff_key(root, path);
        append_history(root, actor, "freeze_results", &key, "kept signed results")?;
    }
    Ok(())
}

/// The steps in which something is deleted when the checklist that `was` becomes `now`.
pub(super) fn steps_with_less(was: &Checklist, now: &Checklist) -> HashSet<String> {
    let lost = lost_between(was, Some(now), &|_| false, ("", 0));
    let lines = lost.into_iter().filter(|lost| lost.what != Went::Tag);
    lines.map(|lost| lost.step).collect()
}

/// Has the formulas in `list`, which is about to be written, and then those in the other
/// checklists take what is left of ranges in the tables of the steps `about`.
pub(super) struct DrawIn {
    book: Book,
    about: HashSet<String>,
    /// The other checklists that have such formulas.
    others: Vec<PathBuf>,
}

impl DrawIn {
    /// Does so in `list`.
    pub(super) fn begin(
        root: &Path,
        list: &mut Checklist,
        about: HashSet<String>,
    ) -> (Self, Vec<Moved>) {
        let mut lists = list_checklists(root);
        lists.retain(|(_, held)| held.id != list.id);
        let all = lists.iter().map(|(_, list)| list);
        let book = Book::of_lists(all.chain(std::iter::once(&*list)));
        let steps: HashSet<&str> = about.iter().map(String::as_str).collect();
        let moved = book.draw_in(list, &steps);
        let others = lists.iter_mut().filter_map(|(path, list)| {
            (!book.draw_in(list, &steps).is_empty()).then(|| path.clone())
        });
        let others = others.collect();
        (
            Self {
                book,
                about,
                others,
            },
            moved,
        )
    }

    /// Does so in the others, once the first one is written and let go. One that is signed or
    /// cannot be written stays as it is: what is left of a range is found without that too.
    pub(super) fn finish(self, root: &Path, actor: &Actor) -> Vec<Moved> {
        let steps: HashSet<&str> = self.about.iter().map(String::as_str).collect();
        let mut out = Vec::new();
        for path in &self.others {
            let made = rewrite(root, path, actor, |list| self.book.draw_in(list, &steps));
            out.extend(made.unwrap_or_default());
        }
        out
    }
}

/// Puts formulas of other checklists than the one called `id` back as they were before
/// [`DrawIn::finish`].
pub(super) fn put_back(root: &Path, id: &str, moved: &[Moved], actor: &Actor) {
    let ids: HashSet<&str> = moved.iter().map(|one| one.list.as_str()).collect();
    let is_other = |list: &Checklist| list.id != id && ids.contains(list.id.as_str());
    let lists = list_checklists(root).into_iter();
    for (path, _) in lists.filter(|(_, list)| is_other(list)) {
        // Whoever signed it or changed it meanwhile has it as they want it.
        let _ = rewrite(root, &path, actor, |list| {
            moved.iter().filter(|one| one.put_back(list)).collect()
        });
    }
}

/// Changes formulas in the checklist at `path`, unless that comes to nothing.
fn rewrite<T>(
    root: &Path,
    path: &Path,
    actor: &Actor,
    change: impl FnOnce(&mut Checklist) -> Vec<T>,
) -> Result<Vec<T>, Error> {
    let _lock = lock_checklist(path, root)?;
    let mut list = load_checklist(path)?;
    let made = change(&mut list);
    if !made.is_empty() {
        list.revision = list.revision.saturating_add(1);
        write_list(root, path, &mut list)?;
        stamp_path(root, path, actor);
        append_history(
            root,
            actor,
            "follow_table",
            &list.id,
            "formulas followed a table",
        )?;
    }
    Ok(made)
}

/// The checklist at `path` with the results that it keeps.
pub(super) fn attach_one(path: &Path, list: Checklist) -> Checklist {
    let Some(root) = find_project_root(path).filter(|root| frozen_path(root).is_file()) else {
        return list;
    };
    let mut lists = [(path.to_path_buf(), list)];
    attach(&root, &mut lists);
    let [(_, list)] = lists;
    list
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What becomes of the formulas in the other checklists when something is deleted that they take
//! from: a signed one keeps its results, and in the others the ranges are drawn in.

use super::{
    Actor, BTreeMap, Checklist, DATA_DIR, Deserialize, Error, FROZEN_FILE, FROZEN_LOCK,
    ItemSignOff, Path, PathBuf, Placed, Serialize, StoredMarks, Verdict, append_history,
    find_project_root, list_checklists, load_checklist, load_project, lock_checklist, lock_shared,
    locked_lists, read_json, read_signoffs, sign_role_of, signoff_key, stamp_path, tags_over,
    unix_now, write_json, write_list,
};
use crate::NumberStyle;
use crate::table::{
    Book, CellId, Figure, FrozenCell, Hidden, Lost, Moved, Went, hide_results, lost_between,
    reaches_out,
};
use std::collections::{BTreeSet, HashSet};

/// Beside the sign-offs. By the id of the checklist, for that stays when its file is renamed.
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct FrozenFile {
    #[serde(default)]
    lists: BTreeMap<String, Vec<FrozenCell>>,
    /// The revision that each of them is about. An older Slide unlocks a checklist and lets it be
    /// signed again without a look at this file: its results are not those any more.
    #[serde(default)]
    revisions: BTreeMap<String, u64>,
    /// The sign-offs that whoever wrote them knew of. With none of them left, an older Slide signed
    /// it: what that showed are not these results either.
    #[serde(default)]
    marks: BTreeMap<String, Vec<String>>,
}

impl FrozenFile {
    /// Those of `list`, if they are about it as it is, with these sign-offs.
    fn of(&self, list: &Checklist, marks: Option<&[String]>) -> Option<&Vec<FrozenCell>> {
        let revision = self.revisions.get(&list.id);
        let known = self.marks.get(&list.id);
        let counts = revision.is_none_or(|revision| *revision == list.revision)
            && known
                .zip(marks)
                .is_none_or(|(known, marks)| marks.iter().any(|mark| known.contains(mark)));
        self.lists.get(&list.id).filter(|_| counts)
    }

    fn put(&mut self, list: &str, revision: u64, marks: Vec<String>, frozen: Vec<FrozenCell>) {
        if frozen.is_empty() {
            self.take_out(list);
        } else {
            self.lists.insert(list.to_owned(), frozen);
            self.revisions.insert(list.to_owned(), revision);
            self.marks.insert(list.to_owned(), marks);
        }
    }

    fn take_out(&mut self, list: &str) {
        self.lists.remove(list);
        self.revisions.remove(list);
        self.marks.remove(list);
    }
}

/// What tells a sign-off from all others.
fn mark_id(mark: &ItemSignOff) -> String {
    let account = mark.account.to_lowercase();
    format!("{account}|{}|{}", sign_role_of(mark), mark.at)
}

/// The checklists that are signed and were not unlocked, with their sign-offs.
struct Signed(BTreeMap<String, Vec<String>>);

impl Signed {
    fn read(root: &Path) -> Result<Self, Error> {
        let file = read_signoffs(root)?;
        let locked = locked_lists(root)?;
        let items = file.items.into_iter();
        let items = items.filter(|(key, _)| locked.contains(key));
        let ids = |held: StoredMarks| held.into_vec().iter().map(mark_id).collect();
        Ok(Self(items.map(|(key, held)| (key, ids(held))).collect()))
    }

    /// The sign-offs of the checklist at `path`, if it is one of them.
    fn of(&self, root: &Path, path: &Path) -> Option<&[String]> {
        let key = super::signing::held_key(&self.0, signoff_key(root, path));
        self.0.get(&key).map(Vec::as_slice)
    }
}

fn frozen_path(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(FROZEN_FILE)
}

/// How often it is tried to read them while someone replaces them. A write tries for as long.
const TRIES: u32 = 50;

fn read_frozen(root: &Path) -> Result<FrozenFile, Error> {
    match patiently(|| read_json(&frozen_path(root))) {
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(FrozenFile::default())
        }
        read => read,
    }
}

/// No Slide of before is to open the project then: it would not keep these results.
fn write_frozen(root: &Path, file: &FrozenFile) -> Result<(), Error> {
    super::raise_format(root)?;
    write_json(&frozen_path(root), file)
}

/// Reads again what someone is just replacing, or another program has for itself for a moment.
fn patiently<T>(read: impl Fn() -> Result<T, Error>) -> Result<T, Error> {
    let mut tries = 0;
    loop {
        match read() {
            Err(Error::Io { source, .. })
                if tries < TRIES && source.kind() != std::io::ErrorKind::NotFound =>
            {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            read => return read,
        }
    }
}

/// How the project at `root` writes numbers.
///
/// # Errors
///
/// Fails when nobody can tell now: to guess would make other numbers of some answers.
pub(super) fn project_numbers(root: &Path) -> Result<Option<NumberStyle>, Error> {
    Ok(patiently(|| super::load_project(root))?.state.numbers)
}

/// Gives the signed ones among the checklists of the project at `root` the results that they keep,
/// and all of them how the project writes numbers.
///
/// # Errors
///
/// Fails when nobody can tell now which results these are. The formulas in the signed ones then
/// have none: see [`FrozenCell::is_unread`]. Also if the project cannot be read.
pub fn attach_signed(root: &Path, lists: &mut [(PathBuf, Checklist)]) -> Result<(), Error> {
    // First: the ones that are not signed need nothing else.
    let numbers = project_numbers(root);
    if let Ok(numbers) = numbers {
        for (_, list) in &mut *lists {
            list.numbers = numbers;
        }
    }
    attach_results(root, lists)?;
    numbers.map(|_| ())
}

fn attach_results(root: &Path, lists: &mut [(PathBuf, Checklist)]) -> Result<(), Error> {
    let file = match read_frozen(root) {
        Ok(file) => file,
        Err(error) => {
            let signed = Signed::read(root).ok();
            let is_signed =
                |path: &Path| (signed.as_ref()).is_none_or(|held| held.of(root, path).is_some());
            for (_, list) in lists.iter_mut().filter(|(path, _)| is_signed(path)) {
                hide_results(list);
            }
            return Err(error);
        }
    };
    if file.lists.is_empty() {
        return Ok(());
    }
    // If nobody knows which are signed, any may be.
    let signed = Signed::read(root).ok();
    for (path, list) in lists {
        let marks = signed.as_ref().map(|signed| signed.of(root, path));
        if marks != Some(None)
            && let Some(frozen) = file.of(list, marks.flatten())
        {
            list.frozen.clone_from(frozen);
        }
    }
    Ok(())
}

/// What tells results from others, for a sign-off to say which ones it is about. Empty if there are
/// none. As with [`Figure::says`], how a number is written is no part of it, nor is what is left over
/// from adding up in another order.
fn told_apart(frozen: &[FrozenCell]) -> String {
    if frozen.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    for held in frozen {
        let result = match held.figure() {
            Figure::Empty => "empty".to_owned(),
            Figure::Text(text) => format!("text {text}"),
            Figure::Number(number, _) if number.abs() < 1e-9 => "0".to_owned(),
            Figure::Number(number, _) => format!("{number:.9e}"),
            Figure::Fault(fault) => format!("{fault:?}"),
        };
        parts.extend([
            held.step.clone(),
            held.cell.row.clone(),
            held.cell.column.clone(),
            result,
        ]);
    }
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    super::library::hash_of(&parts)
}

/// What the formulas of the unlocked checklists at `paths` come to now, as [`told_apart`]. Those
/// that cannot be worked out are left out.
pub(super) fn results_now(root: &Path, paths: &[PathBuf]) -> BTreeMap<PathBuf, String> {
    if paths.is_empty() {
        return BTreeMap::new();
    }
    let Ok(state) = load_project(root).map(|project| project.state) else {
        return BTreeMap::new();
    };
    let Ok(lists) = lists_with_results(root) else {
        return BTreeMap::new();
    };
    let now = Outcome::of(root, &state.file_tags, &lists);
    let asked = lists.iter().filter(|(path, _)| paths.contains(path));
    asked
        .map(|(path, list)| (path.clone(), told_apart(&now.signed(list))))
        .collect()
}

/// Every checklist of the project at `root`, to work out what signed ones keep.
///
/// # Errors
///
/// Fails when nobody can tell now what they come to: wrong results would be kept for good.
pub(super) fn lists_with_results(root: &Path) -> Result<Vec<(PathBuf, Checklist)>, Error> {
    let mut lists = super::read_lists(root)?;
    attach_signed(root, &mut lists)?;
    Ok(lists)
}

/// What the formulas of a checklist came to as it was signed.
pub(super) struct AtSigning {
    list: String,
    revision: u64,
    /// Whether it was signed before, by a Slide that did not write them down.
    was_signed: bool,
    frozen: Vec<FrozenCell>,
}

impl AtSigning {
    /// Works them out, for the checklist at `path`, which nobody else writes meanwhile. `None` if
    /// it is signed and has them.
    ///
    /// Beside them is what tells these results from others.
    pub(super) fn of(root: &Path, path: &Path) -> Result<(Option<Self>, String), Error> {
        let was_signed = Signed::read(root)?.of(root, path).is_some();
        let mut one = [(path.to_path_buf(), super::read_list(path)?)];
        attach_signed(root, &mut one)?;
        let [(_, list)] = one;
        if list.frozen.iter().any(|held| held.signed) {
            return Ok((None, told_apart(&list.frozen)));
        }
        let made = |frozen: Vec<FrozenCell>| {
            let told = told_apart(&frozen);
            let made = Self {
                list: list.id.clone(),
                revision: list.revision,
                was_signed,
                frozen,
            };
            (Some(made), told)
        };
        let alone = Book::of_lists([&list]);
        let mut formulas = alone.formulas_of(&list).peekable();
        if formulas.peek().is_none() {
            return Ok(made(Vec::new()));
        }
        // What it signs would lack what is in such a file, also once that can be read again.
        if formulas.any(|(_, _, formula)| reaches_out(formula, &list)) {
            super::lists_are_whole(root)?;
        }
        let mut lists = super::read_lists(root)?;
        attach_signed(root, &mut lists)?;
        // In its place among them: numbers added up in another order can come out another way.
        match lists.iter_mut().find(|(_, held)| held.id == list.id) {
            Some((_, held)) => held.clone_from(&list),
            None => lists.push((path.to_path_buf(), list.clone())),
        }
        let now = Outcome::of(root, &load_project(root)?.state.file_tags, &lists);
        Ok(made(now.signed(&list)))
    }
}

/// Writes down what the checklist at `path` comes to as it gets its last one of `marks`. `results`
/// are `None` if it was signed and has them.
pub(super) fn keep_signed(
    root: &Path,
    path: &Path,
    results: Option<AtSigning>,
    was_signed: bool,
    marks: &[ItemSignOff],
) -> Result<(), Error> {
    let is_same = match &results {
        Some(results) => results.was_signed == was_signed,
        None => was_signed,
    };
    if !is_same {
        // Someone unlocked it just now, or signed it.
        return Err(Error::Busy);
    }
    if !frozen_path(root).exists()
        && results
            .as_ref()
            .is_none_or(|results| results.frozen.is_empty())
    {
        return Ok(());
    }
    let marks = marks.iter().map(mark_id).collect();
    let _lock = lock_shared(root, FROZEN_LOCK)?;
    let mut file = read_frozen(root)?;
    match results {
        Some(results) => file.put(&results.list, results.revision, marks, results.frozen),
        None => {
            file.marks.insert(super::read_list(path)?.id, marks);
        }
    }
    write_frozen(root, &file)
}

/// The formulas of a checklist that is not signed any more come to what they come to.
pub(super) fn thaw(root: &Path, path: &Path) -> Result<(), Error> {
    if !super::is_list_path(path) || !frozen_path(root).exists() {
        return Ok(());
    }
    let id = super::read_list(path)?.id;
    let _lock = lock_shared(root, FROZEN_LOCK)?;
    let mut file = read_frozen(root)?;
    if file.lists.contains_key(&id) {
        file.take_out(&id);
        write_frozen(root, &file)?;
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
    // Without the tags that were deleted, as it gets written.
    let mut now = now.clone();
    super::copies::name_tags(root, &mut now);
    if lost_between(was, Some(&now), &|_| false, ("", 0)).is_empty() {
        return Ok(());
    }
    let lists = lists_with_results(root)?;
    // As the project writes its path: this one can have other capitals.
    let held = lists.iter().find(|(_, list)| list.id == was.id);
    now.numbers = held.and_then(|(_, list)| list.numbers);
    let path = held.map_or(path, |(path, _)| path);
    let changes = [(path.to_path_buf(), Some(now))];
    keep_results(root, &changes, actor, &lists)
}

/// Before the items at `paths` are deleted: signed checklists keep what they come to with what is
/// in them. If they are not deleted after all, that changes nothing.
///
/// # Errors
///
/// Fails when `actor` does not work in the project or its files cannot be read or written.
pub fn keep_before_delete(root: &Path, paths: &[PathBuf], actor: &Actor) -> Result<(), Error> {
    super::require_worker(root, actor)?;
    if locked_lists(root)?.is_empty() {
        return Ok(());
    }
    let lists = lists_with_results(root)?;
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

    /// What `list` is signed with if it is signed now.
    fn signed(&self, list: &Checklist) -> Vec<FrozenCell> {
        let cells: Vec<(&str, &CellId, &str)> = self.book.formulas_of(list).collect();
        let wanted: Vec<(&str, &CellId)> =
            cells.iter().map(|(step, cell, _)| (*step, *cell)).collect();
        let figures = self.book.figures(&wanted, &self.hidden);
        let kept = cells.iter().zip(&figures);
        kept.filter_map(|((step, cell, formula), figure)| {
            let mut made = FrozenCell::at_signing(step, cell, formula, figure)?;
            let kept = self.book.frozen(step, cell);
            made.lost = kept.map_or_default(|held| held.lost.clone());
            Some(made)
        })
        .collect()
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
        // Whether something would be another one is told by what they come to without those kept.
        let is_signed = list.frozen.iter().any(|held| held.signed);
        let figures = |one: &Outcome| {
            if is_signed {
                let book = one.book.without_kept(&list.id);
                book.figures(&wanted, &one.hidden)
            } else {
                one.book.figures(&wanted, &one.hidden)
            }
        };
        let (was, now) = (figures(&self.before), figures(&self.after));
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
            if is_signed && was.says(now) {
                frozen.extend(held.cloned());
                continue;
            }
            if !is_held && was.says(now) {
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
            if gone.is_empty() && (is_signed || !is_held) && needs.iter().any(shows) {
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
    leave_unread_out(lists.iter_mut().chain(&mut next));

    let is_there = |step: &str| next.iter().any(|(_, list)| list.step(step).is_some());
    let who = (actor.name.as_str(), unix_now());
    let written = lists
        .iter()
        .filter_map(|(path, was)| Some((was, change(path)?)));
    let mut lost: Vec<Lost> = written
        .flat_map(|(was, (_, now))| lost_between(was, now.as_ref(), &is_there, who))
        .collect();
    let is_signed = |locked: &BTreeSet<String>, path: &Path| {
        change(path).is_none() && super::holds_key(locked, &signoff_key(root, path))
    };
    if lost.is_empty() || !lists.iter().any(|(path, _)| is_signed(&locked, path)) {
        return Ok(());
    }

    let state = load_project(root)?.state;
    for one in &mut lost {
        let mut tags = state.tags.iter();
        if let Some(tag) = tags.find(|tag| Some(tag.id) == one.tag) {
            one.tag_name.clone_from(&tag.name);
        }
    }
    let file_tags = state.file_tags;
    // Two who delete at once would each write down what they saw without the other. Whoever is
    // second goes by what the first wrote.
    let _lock = lock_shared(root, FROZEN_LOCK)?.kept();
    let locked = locked_lists(root)?;
    let signed = |path: &Path| is_signed(&locked, path);
    let marks = Signed::read(root)?;
    let file = match read_frozen(root) {
        // Without them, results of now would be kept in their place.
        Err(error @ Error::Io { .. }) => return Err(error),
        read => read,
    };
    for (path, list) in lists.iter_mut().filter(|(path, _)| signed(path)) {
        let marks = marks.of(root, path);
        let held = file.as_ref().ok().and_then(|file| file.of(list, marks));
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
    for (path, list, frozen, _) in &kept {
        let marks = marks.of(root, path).map_or_default(<[String]>::to_vec);
        file.put(&list.id, list.revision, marks, frozen.clone());
    }
    write_frozen(root, &file)?;
    for (path, ..) in kept.iter().filter(|(.., is_more)| *is_more) {
        let key = signoff_key(root, path);
        append_history(root, actor, "freeze_results", &key, "kept signed results")?;
    }
    Ok(())
}

/// What stands for results that cannot be read is not what they were before a deletion.
fn leave_unread_out<'a>(lists: impl Iterator<Item = &'a mut (PathBuf, Checklist)>) {
    for (_, list) in lists {
        list.frozen.retain(|held| !held.is_unread());
    }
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

/// The checklist at `path` with what [`attach_signed`] gives it.
///
/// # Errors
///
/// Fails when nobody can tell now how the project writes numbers.
pub(super) fn attach_one(path: &Path, mut list: Checklist) -> Result<Checklist, Error> {
    let Some(root) = find_project_root(path) else {
        return Ok(list);
    };
    list.numbers = project_numbers(&root)?;
    let mut lists = [(path.to_path_buf(), list)];
    // Without them it says so itself: its formulas have no results.
    let _ = attach_results(&root, &mut lists);
    let [(_, list)] = lists;
    Ok(list)
}

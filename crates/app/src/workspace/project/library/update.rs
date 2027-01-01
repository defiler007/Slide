// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The box that takes over what is new in the libraries a project was made from, and the button
//! that says there is something.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arke_project::{
    ChangeKind, Checklist, Error, Field, FieldNews, Held, ItemKind, ItemNews, LibraryNews,
    PartNews, Picks, ProjectTag, RuleAt, RuleIssue, StepRule, Take, UpdatePreview, Value, Version,
};
use gpui::{
    AnyElement, ClickEvent, Context, MouseButton, SharedString, Subscription, Window, div,
    prelude::*,
};

use super::super::rules::{circle_text, rule_line_with, source_name};
use super::super::{
    DeletedItem, ProjectPane, Unsaved, actor, error_text, item_name, look_of, type_label,
};
use super::{LibraryBox, OpenBox, before_text, format_unix, heading, libraries_folder, muted};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, CheckState, Checkbox};
use crate::settings::SettingsStore;
use crate::shell::FileOp;
use crate::theme;

/// How long what is known of the libraries counts: looking reads all of a newer one.
const LOOK_AGAIN: Duration = Duration::from_mins(1);

/// How soon to look again after the libraries could not be read.
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// Set each time a library is published here, for the open projects to hear of it.
pub(super) struct Published;

impl gpui::Global for Published {}

/// Looks for updates again once a library is published, or the libraries are elsewhere.
pub(in crate::workspace::project) fn follow_libraries(
    cx: &mut Context<ProjectPane>,
) -> Vec<Subscription> {
    let mut out = vec![cx.observe_global::<Published>(|pane, cx| {
        pane.news_at = None;
        pane.look_for_updates(cx);
    })];
    if let Some(store) = SettingsStore::try_global(cx) {
        out.push(cx.observe(&store, |pane, _, cx| {
            let folder = libraries_folder(cx);
            let looked = pane.news_at.as_ref().map(|(_, looked)| looked.as_str());
            if looked.unwrap_or_default() != folder {
                pane.look_for_updates(cx);
                cx.notify();
            }
        }));
    }
    out
}

/// What is on offer, and what of it was picked.
#[derive(Default)]
pub(in crate::workspace::project) struct UpdatePage {
    /// The libraries with something new. `None` until they were looked through.
    news: Option<Vec<LibraryNews>>,
    /// They could not be: the box says why.
    failed: bool,
    /// The library's versions show in place of what is new.
    history: bool,
    /// Which of them is shown.
    at: usize,
    picks: Picks,
    /// The checklists that are to be linked by their names.
    links: BTreeSet<PathBuf>,
    /// The items whose changes are listed.
    open: BTreeSet<String>,
    /// What the picks would do to the rules, once asked about it.
    check: Option<UpdatePreview>,
}

/// What the tick of a row stands for.
#[derive(Default)]
struct Ticks {
    /// The item, if it is all of one.
    item: Option<String>,
    keys: Vec<String>,
    /// What both sides changed: the row shows it, and each is decided on where it can be seen.
    asks: Vec<String>,
}

impl Ticks {
    fn one(key: &str) -> Self {
        Self {
            keys: vec![key.to_owned()],
            ..Self::default()
        }
    }

    fn of(item: &ItemNews) -> Self {
        let mut out = Self {
            item: Some(item.key.clone()),
            ..Self::default()
        };
        if item.held.is_some() {
            return out;
        }
        // Of a file the choice is always in sight.
        let hides = item.kind == ItemKind::Checklist;
        let own = item.itself().then_some((&item.key, &item.fields));
        let parts = item.parts.iter().filter(|part| part.offers());
        for (key, fields) in own
            .into_iter()
            .chain(parts.map(|part| (&part.key, &part.fields)))
        {
            if hides && in_conflict(fields) {
                out.asks.push(key.clone());
            } else {
                out.keys.push(key.clone());
            }
        }
        out
    }

    const fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.asks.is_empty()
    }
}

fn in_conflict(fields: &[FieldNews]) -> bool {
    fields.iter().any(|field| field.conflict && !field.held)
}

/// What is picked to begin with: all but what goes, and what both sides changed.
fn first_picks(news: &LibraryNews) -> Picks {
    let mut picks = Picks::new();
    for item in news.items.iter().filter(|item| item.held.is_none()) {
        let plain = item.change != ChangeKind::Removed && !in_conflict(&item.fields);
        if item.itself() && plain {
            picks.insert(item.key.clone(), Take::Merge);
        }
        for part in item.parts.iter().filter(|part| part.offers()) {
            if part.change != ChangeKind::Removed && !in_conflict(&part.fields) {
                picks.insert(part.key.clone(), Take::Merge);
            }
        }
    }
    picks
}

impl UpdatePage {
    fn show(&mut self, news: Vec<LibraryNews>) {
        self.news = Some(news);
        self.choose(0);
    }

    /// Opens or closes what is under the item that `key` picks.
    fn fold(&mut self, key: &str) {
        if !self.open.remove(key) {
            self.open.insert(key.to_owned());
        }
    }

    fn choose(&mut self, at: usize) {
        self.at = at;
        self.check = None;
        self.history = false;
        self.open.clear();
        self.picks = self.shown().map_or_else(Picks::new, first_picks);
        self.links = self.shown().map_or_else(BTreeSet::new, |news| {
            news.matches.iter().map(|(path, _)| path.clone()).collect()
        });
    }

    fn shown(&self) -> Option<&LibraryNews> {
        self.news.as_ref()?.get(self.at)
    }

    fn state(&self, ticks: &Ticks) -> CheckState {
        let keys = if ticks.keys.is_empty() {
            &ticks.asks
        } else {
            &ticks.keys
        };
        let held = keys.iter().filter(|key| self.picks.contains_key(*key));
        match held.count() {
            0 => CheckState::Unchecked,
            count if count == keys.len() => CheckState::Checked,
            _ => CheckState::Mixed,
        }
    }

    fn tick(&mut self, ticks: &Ticks, on: bool) {
        if on {
            for key in &ticks.keys {
                self.picks.entry(key.clone()).or_insert(Take::Merge);
            }
            if !ticks.asks.is_empty() {
                self.open.extend(ticks.item.clone());
            }
        } else {
            for key in ticks.keys.iter().chain(&ticks.asks) {
                self.picks.remove(key);
            }
        }
        if let Some(item) = &ticks.item {
            self.tick_folders(item, on);
        }
    }

    /// A folder that goes takes all in it along, and stays if anything in it does.
    fn tick_folders(&mut self, ticked: &str, on: bool) {
        let Some(news) = self.shown() else {
            return;
        };
        let is_in = |key: &str, folder: &str| {
            let inner = key.strip_prefix(folder);
            inner.is_some_and(|inner| inner.starts_with('/'))
        };
        let gone = |item: &&ItemNews| item.change == ChangeKind::Removed && item.held.is_none();
        let gone = news.items.iter().filter(gone);
        if !gone.clone().any(|item| item.key == ticked) {
            return;
        }
        let along: Vec<String> = gone
            .filter(|item| {
                if on {
                    is_in(&item.key, ticked)
                } else {
                    is_in(ticked, &item.key)
                }
            })
            .map(|item| item.key.clone())
            .collect();
        for key in along {
            if on {
                self.picks.insert(key, Take::Merge);
            } else {
                self.picks.remove(&key);
            }
        }
    }
}

const fn chosen_look(chosen: bool) -> ButtonVariant {
    if chosen {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Standard
    }
}

const fn held_text(held: Held) -> &'static str {
    match held {
        Held::Signed => "library.update_signed",
        Held::Complete => "library.update_complete",
        Held::Worked => "library.update_worked",
        Held::InUse => "library.update_in_use",
    }
}

const fn field_text(field: Field) -> &'static str {
    match field {
        Field::Title => "project.title",
        Field::Order => "library.update_order",
        Field::Code => "project.step_code",
        Field::Text => "project.type_text",
        Field::Answer => "project.text_answer",
        Field::Table => "table.type",
        Field::Required => "library.update_required",
        Field::Rules => "project.step_rules",
        Field::Tags => "project.col_tags",
        Field::Content => "library.update_content",
    }
}

/// How an item differs, and of which versions the two sides are.
fn change_text(change: ChangeKind, from: Option<Version>, to: Version) -> String {
    let what = match change {
        ChangeKind::New => t!("library.is_new"),
        ChangeKind::Changed => t!("library.is_changed"),
        ChangeKind::Removed => t!("library.is_removed"),
    };
    let versions = match (change, from.filter(|from| from.is_published())) {
        (ChangeKind::Removed, _) => return what.into_owned(),
        (ChangeKind::Changed, Some(from)) => {
            t!("library.version", version = format!("{from} → {to}"))
        }
        _ => t!("library.version", version = to),
    };
    format!("{what} · {versions}")
}

/// Where the rules of one side find the names of what they are about.
struct Side<'a> {
    lists: &'a [(PathBuf, Checklist)],
    tags: &'a [ProjectTag],
}

impl Side<'_> {
    /// What `rules` of the step or group `source` say.
    fn rules(&self, source: &str, rules: &[StepRule]) -> String {
        let mut held = self.lists.iter();
        let held = held.find(|(_, list)| {
            let mut groups = list.groups.iter();
            list.step(source).is_some() || groups.any(|group| group.id == source)
        });
        // Rules of a step that is gone still name the others.
        let Some((path, list)) = held.or_else(|| self.lists.first()) else {
            return String::new();
        };
        let steps = arke_project::steps_in(self.lists);
        let style = arke_project::NumberStyle::default();
        let line = |rule| {
            rule_line_with(
                rule,
                list,
                Some(path),
                &steps,
                self.lists,
                self.tags,
                &style,
            )
        };
        let lines: Vec<String> = rules.iter().map(line).collect();
        lines.join("; ")
    }
}

impl Side<'_> {
    /// The formulas in a table of the step `source` as they are typed.
    fn formulas(
        &self,
        table: &arke_project::Table,
        grid: &arke_project::Grid,
        source: &str,
        tags: &BTreeMap<u64, String>,
    ) -> std::collections::HashMap<arke_project::CellId, String> {
        let cells = grid.rows.iter().flat_map(|row| &row.cells);
        let cells: Vec<_> = cells
            .filter(|cell| arke_project::is_formula(&cell.text))
            .collect();
        let held = self.lists.iter().map(|(_, list)| list);
        let own = held.clone().find(|list| list.step(source).is_some());
        let (false, Some(list)) = (cells.is_empty(), own.or_else(|| held.clone().next())) else {
            return std::collections::HashMap::new();
        };
        // The step as it is with this table.
        let step = arke_project::Step {
            id: source.to_owned(),
            code: list.step(source).map_or_default(|step| step.code.clone()),
            text: String::new(),
            answer_type: arke_project::AnswerType::Table,
            table: Some(table.clone()),
            required: false,
            answer: arke_project::Answer::default(),
            rules: Vec::new(),
            tags: Vec::new(),
        };
        let leaf = |list, step| arke_project::Leaf {
            list,
            step,
            value: None,
        };
        let others = held.flat_map(|list| {
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            steps.map(move |step| leaf(list, step))
        });
        let others = others.filter(|leaf| leaf.step.id != source);
        let book = arke_project::Book::new(std::iter::once(leaf(list, &step)).chain(others));
        let book = book.with_tag_names(tags.iter().map(|(tag, name)| (*tag, name.as_str())));
        let style = arke_project::NumberStyle::default();
        cells
            .into_iter()
            .map(|cell| {
                let typed = book.typed(source, &cell.id, &cell.text, &style);
                (cell.id.clone(), typed)
            })
            .collect()
    }
}

/// A table in a few words: its size, and what its author wrote in it, with the `tags` on its cells.
fn table_words(
    table: &arke_project::Table,
    tags: &BTreeMap<u64, String>,
    side: &Side<'_>,
    source: &str,
) -> String {
    const MOST: usize = 400;
    let grid = table.grid(None);
    let style = arke_project::NumberStyle::default();
    let formulas = side.formulas(table, &grid, source, tags);
    let mut out = t!(
        "table.size",
        columns = grid.columns.len(),
        rows = grid.rows.len()
    )
    .into_owned();
    for row in &grid.rows {
        let cells = row.cells.iter();
        let cells = cells.map(|cell| {
            let formula = formulas.get(&cell.id).cloned();
            let text = formula.unwrap_or_else(|| cell.figure.shown(cell.setup.shape, &style));
            let tags: Vec<&str> = cell
                .tags
                .iter()
                .filter_map(|tag| tags.get(tag).map(String::as_str))
                .collect();
            if tags.is_empty() {
                text
            } else {
                format!("{text} [{}]", tags.join(", "))
                    .trim_start()
                    .to_owned()
            }
        });
        let cells: Vec<String> = cells.filter(|text| !text.is_empty()).collect();
        if cells.is_empty() {
            continue;
        }
        out.push_str(" · ");
        out.push_str(&cells.join(" | "));
        if out.chars().count() > MOST {
            out = out.chars().take(MOST).collect();
            out.push('…');
            break;
        }
    }
    out
}

fn value_text(value: &Value, side: &Side<'_>, source: &str) -> Option<String> {
    let text = match value {
        Value::Other => return None,
        Value::Text(text) => text.trim().to_owned(),
        Value::Answer(answer) => type_label(*answer),
        Value::Flag(on) => {
            let key = if *on { "project.yes" } else { "project.no" };
            t!(key).into_owned()
        }
        Value::Rules(rules) => side.rules(source, rules),
        Value::Tags(names) => names.join(", "),
        Value::Table(table, tags) => table_words(table, tags, side, source),
    };
    Some(if text.is_empty() {
        t!("library.update_empty").into_owned()
    } else {
        text
    })
}

impl ProjectPane {
    fn may_update(&self, cx: &gpui::App) -> bool {
        let who = actor(cx);
        let state = self.project.as_ref().map(|project| &project.state);
        state.is_some_and(|state| state.library.is_none() && state.may_update(&who.account))
    }

    /// Whether anything in the project came from a library.
    fn has_libraries(&self) -> bool {
        let state = self.project.as_ref().map(|project| &project.state);
        state.is_some_and(|state| !state.origins.libraries.is_empty())
            || self
                .lists
                .iter()
                .any(|(_, list)| list.library.is_some() || !list.taken.is_empty())
    }

    /// The button that says that a library has something new, or else the one that looks whether
    /// there is. What is known may be a while old.
    pub(in crate::workspace::project) fn updates_button(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        if !self.may_update(cx) {
            return None;
        }
        let (id, label) = if !self.library_news.is_empty() {
            ("bar-library-updates", t!("library.updates"))
        } else if self.has_libraries() {
            ("bar-library-check", t!("library.check_updates"))
        } else {
            return None;
        };
        let label = label.into_owned();
        Some(Self::bar_button(
            id,
            Icon::SlideLibrary,
            label,
            true,
            cx,
            Self::open_updates,
        ))
    }

    /// Looks whether a library has something new, unless that was done just now.
    pub(in crate::workspace::project) fn look_for_updates(&mut self, cx: &mut Context<Self>) {
        let folder = libraries_folder(cx);
        if folder.trim().is_empty() || !self.may_update(cx) {
            self.library_news.clear();
            self.news_at = None;
            return;
        }
        let known = self.news_at.as_ref();
        if known.is_some_and(|(at, looked)| at.elapsed() < LOOK_AGAIN && *looked == folder) {
            return;
        }
        let Some(root) = self.project_folder() else {
            return;
        };
        let looked = (Instant::now(), folder.clone());
        self.news_at = Some(looked.clone());
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(
                    async move { arke_project::library_news(&root, Path::new(&folder)) },
                )
                .await;
            let _ = this.update(cx, |pane, cx| {
                // Something was taken over meanwhile, and it was looked again.
                if pane.news_at.as_ref() != Some(&looked) {
                    return;
                }
                match found {
                    Ok(news) => {
                        pane.library_news = news.into_iter().map(|news| news.id).collect();
                    }
                    // Such as a drive that is away for a moment: soon there is another look.
                    Err(error) => {
                        log::warn!("looking for library updates: {error}");
                        Self::look_again_later(looked, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Looks again in a while, unless something else did since the look at `looked`.
    fn look_again_later(looked: (Instant, String), cx: &Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RETRY_AFTER).await;
            let _ = this.update(cx, |pane, cx| {
                if pane.news_at.as_ref() == Some(&looked) {
                    pane.news_at = None;
                    pane.look_for_updates(cx);
                }
            });
        })
        .detach();
    }

    fn open_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.box_busy() || !self.cell_is_done(window, cx) {
            return;
        }
        // A field saves when it loses the focus.
        window.focus(&self.focus, cx);
        let shows = LibraryBox::Update(Box::default());
        self.library_box = Some(OpenBox::new(shows, window, cx));
        self.read_updates(window, cx);
        cx.notify();
    }

    fn change_update(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut UpdatePage)) {
        if let Some(LibraryBox::Update(page)) =
            self.library_box.as_mut().map(|open| &mut open.shows)
        {
            change(page);
            cx.notify();
        }
    }

    /// Reads into the open box what is new, once what was typed in the project is saved.
    fn read_updates(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let folder = libraries_folder(cx);
        let looked = folder.clone();
        let unsaved = self.unsaved(cx);
        let saves = unsaved.is_some();
        let run = self.start_box();
        cx.spawn_in(window, async move |this, cx| {
            let (found, refused) = cx
                .background_spawn(async move {
                    Unsaved::save_first(unsaved, || {
                        arke_project::library_news(&root, Path::new(&folder))
                    })
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.keep_refused(refused, cx);
                if saves {
                    pane.reload_if_docs_changed(window, cx);
                }
                match found {
                    Ok(news) => {
                        pane.library_news = news.iter().map(|news| news.id.clone()).collect();
                        pane.news_at = Some((Instant::now(), looked));
                        if pane.stop_box(run) {
                            pane.change_update(cx, |page| page.show(news));
                        }
                    }
                    Err(error) if pane.stop_box(run) => {
                        pane.change_update(cx, |page| {
                            page.show(Vec::new());
                            page.failed = true;
                        });
                        pane.box_failed(&error);
                    }
                    Err(error) => log::warn!("reading library updates: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Links the ticked checklists with the library's of their names, or `none` of them.
    fn link_matches(&mut self, none: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let Some(open) = self.library_box.as_mut().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Update(page) = &open.shows else {
            return;
        };
        let Some(news) = page.shown() else {
            return;
        };
        let id = news.id.clone();
        let ticked = |path: &Path| !none && page.links.contains(path);
        let (pairs, others): (Vec<_>, Vec<_>) = news
            .matches
            .iter()
            .cloned()
            .partition(|(path, _)| ticked(path));
        let refused: Vec<PathBuf> = others.into_iter().map(|(path, _)| path).collect();
        open.error = None;
        let run = self.start_box();
        let folder = libraries_folder(cx);
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let linked = cx
                .background_spawn(async move {
                    let folder = Path::new(&folder);
                    arke_project::link_by_name(&root, folder, &id, &pairs, &refused, &who)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.reload_if_docs_changed(window, cx);
                pane.read_after(run, linked.err().as_ref(), window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads anew what there is after something was done in the box, which says what went wrong.
    fn read_after(
        &mut self,
        run: u64,
        error: Option<&Error>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let said = error.map(error_text);
        if self.stop_box(run) {
            self.read_updates(window, cx);
            if let Some(open) = &mut self.library_box {
                open.error = said;
            }
        } else if said.is_some() {
            self.error = said;
        }
        cx.notify();
    }

    /// Works out what the picks would do to the rules. If nothing is wrong there, or `anyway`, they
    /// are taken over.
    fn take_updates(&mut self, anyway: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let Some(open) = self.library_box.as_mut().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Update(page) = &open.shows else {
            return;
        };
        let Some(news) = page.shown() else {
            return;
        };
        let (id, name, picks) = (news.id.clone(), news.name.clone(), page.picks.clone());
        let agreed = page.check.as_ref().filter(|_| anyway);
        let agreed = agreed.map(|check| check.agreed.clone());
        open.error = None;
        let run = self.start_box();
        let folder = PathBuf::from(libraries_folder(cx));
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let done = cx
                .background_spawn(async move {
                    let agreed = if let Some(agreed) = agreed {
                        agreed
                    } else {
                        let check = arke_project::preview_update(&root, &folder, &id, &picks)?;
                        if !check.issues.is_empty() {
                            return Ok(Err(check));
                        }
                        check.agreed
                    };
                    let done =
                        arke_project::apply_update(&root, &folder, &id, &picks, &agreed, &who);
                    done.map(Ok)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| match done {
                Ok(Err(check)) => {
                    if pane.stop_box(run) {
                        pane.change_update(cx, |page| page.check = Some(check));
                    }
                }
                Ok(Ok(done)) => {
                    let (added, changed) = (done.added, done.changed);
                    let said = t!(
                        "library.update_done",
                        name = name,
                        added = added,
                        changed = changed
                    );
                    pane.notice = Some(said.into_owned());
                    pane.news_at = None;
                    pane.library_news.clear();
                    if pane.stop_box(run) {
                        pane.box_done(Ok(()), window, cx);
                    } else {
                        pane.reload_and_check(window, cx);
                    }
                    pane.recycle_dropped(done.to_delete, window, cx);
                }
                Err(error) => {
                    pane.reload_if_docs_changed(window, cx);
                    pane.read_after(run, Some(&error), window, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Moves what a library no longer has to the Recycle Bin. What cannot go there stays.
    fn recycle_dropped(&mut self, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        // What is in a folder goes with it.
        let inside = |path: &PathBuf| {
            let mut others = paths.iter();
            others.any(|other| other != path && path.starts_with(other))
        };
        let tops: Vec<PathBuf> = paths.iter().filter(|path| !inside(path)).cloned().collect();
        if tops.is_empty() {
            return;
        }
        let who = actor(cx);
        for path in &tops {
            self.close_everywhere(path, cx);
        }
        let shell = Arc::clone(&self.shell);
        let owner = crate::shell::window_ref(window);
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("project-update-delete", move || {
            let (mut going, mut left): (Vec<_>, Vec<_>) = tops.into_iter().partition(|path| {
                let is_open = || arke_project::list_is_open_elsewhere(&root, path, &who);
                shell.has_recycle_bin(path) && !is_open()
            });
            let mut undo = None;
            let mut gone = false;
            // What signed results come to must not change unseen.
            let kept = arke_project::keep_before_delete(&root, &going, &who);
            if let Err(error) = &kept {
                log::warn!("keeping signed results: {error}");
                left.append(&mut going);
            }
            if !going.is_empty() {
                let op = FileOp::Delete {
                    paths: going.clone(),
                    recycle: true,
                };
                let progress = Arc::new(crate::shell::OpProgress::default());
                let (done, back) = shell.file_op_tracked(&op, owner, &progress);
                if let Err(error) = done {
                    log::warn!("deleting what a library dropped: {error}");
                }
                let mut marks = Vec::new();
                for path in going {
                    if path.exists() {
                        left.push(path);
                        continue;
                    }
                    gone = true;
                    match arke_project::note_deleted(&root, &path, &who) {
                        Ok(noted) => marks.push(noted),
                        Err(error) => log::warn!("noting a deleted item: {error}"),
                    }
                }
                undo = back.map(|undo| DeletedItem {
                    undo,
                    root,
                    marks,
                    is_back: false,
                });
            }
            let _ = tx.send((gone, undo, left));
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((gone, undo, left)) = rx.recv_async().await else {
                return;
            };
            let _ = this.update_in(cx, |pane, window, cx| {
                if gone {
                    let mut said = t!("project.deleted_recycled").into_owned();
                    if undo.is_some() {
                        said = crate::commands::with_key(said, "undo", cx);
                    }
                    let before = pane.notice.take().map(|notice| notice + " · ");
                    pane.notice = Some(before.unwrap_or_default() + &said);
                    pane.last_undo = undo;
                    pane.undos.changed_elsewhere();
                }
                if !left.is_empty() {
                    let names: Vec<String> = left.iter().map(|path| item_name(path)).collect();
                    let said = t!("library.update_left", names = names.join(", "));
                    pane.error = Some(said.into_owned());
                }
                pane.reload_and_check(window, cx);
            });
        })
        .detach();
    }

    /// What the box shows, and what can be done in it.
    pub(super) fn update_rows(
        &self,
        page: &UpdatePage,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Button>) {
        let Some(all) = &page.news else {
            return (vec![muted(t!("info.loading").to_string())], Vec::new());
        };
        let Some(news) = page.shown() else {
            let none = (!page.failed).then(|| {
                // Nothing was looked at then.
                muted(if libraries_folder(cx).trim().is_empty() {
                    t!("project.library_unset").to_string()
                } else {
                    t!("library.update_none").to_string()
                })
            });
            return (none.into_iter().collect(), Vec::new());
        };
        if let Some(check) = &page.check {
            return Self::update_issues(check, busy, cx);
        }
        if page.history {
            return self.update_history(news, cx);
        }
        let mut rows = Vec::new();
        if all.len() > 1 {
            let others = all.iter().enumerate().map(|(ix, news)| {
                let id = SharedString::from(format!("update-lib-{ix}"));
                Button::new(id, news.name.clone())
                    .key_stop()
                    .size(ButtonSize::Small)
                    .variant(chosen_look(ix == page.at))
                    .chosen(ix == page.at)
                    .disabled(busy)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        pane.change_update(cx, |page| page.choose(ix));
                    }))
            });
            rows.push(super::row_of(others.collect()));
        }
        if !news.matches.is_empty() {
            return Self::update_matches(page, news, rows, busy, cx);
        }
        let versions = if news.from.is_published() {
            let (from, to) = (news.from, news.to);
            t!(
                "library.update_from_to",
                name = news.name,
                from = from,
                to = to
            )
        } else {
            t!(
                "library.update_from_unknown",
                name = news.name,
                to = news.to
            )
        };
        rows.push(heading(versions.into_owned()));
        if !news.releases.is_empty() {
            let history = Button::new("update-history", t!("library.history").to_string())
                .key_stop()
                .size(ButtonSize::Small)
                .icon(Icon::History)
                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                    pane.change_update(cx, |page| page.history = true);
                }));
            rows.push(super::row_of(vec![history]));
        }
        rows.push(muted(t!("library.update_pick").to_string()));
        rows.push(Self::update_all(news, busy, cx));
        for (ix, item) in news.items.iter().enumerate() {
            rows.push(self.update_item(page, news, ix, item, busy, cx));
        }
        if !news.waiting.is_empty() {
            let names = news.waiting.join(", ");
            rows.push(muted(
                t!("library.update_waiting", names = names).into_owned(),
            ));
        }
        let act = Button::new("update-now", t!("library.update_now").to_string())
            .disabled(busy || page.picks.is_empty())
            .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                pane.take_updates(false, window, cx);
            }));
        (rows, vec![act])
    }

    /// The buttons that take everything, or nothing.
    fn update_all(news: &LibraryNews, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let each: Rc<Vec<Ticks>> = Rc::new(news.items.iter().map(Ticks::of).collect());
        let off = busy || each.iter().all(Ticks::is_empty);
        let button = |id: &'static str, label: String, on: bool| {
            let each = Rc::clone(&each);
            Button::new(id, label)
                .key_stop()
                .size(ButtonSize::Small)
                .disabled(off)
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.change_update(cx, |page| {
                        for ticks in each.iter() {
                            page.tick(ticks, on);
                        }
                    });
                }))
        };
        super::row_of(vec![
            button("update-all", t!("library.update_all").into_owned(), true),
            button(
                "update-none",
                t!("library.update_clear").into_owned(),
                false,
            ),
        ])
    }

    /// The library's versions with what was said of each, in place of what is new.
    fn update_history(
        &self,
        news: &LibraryNews,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Button>) {
        let mut rows = vec![heading(news.name.clone())];
        for (ix, release) in news.releases.iter().enumerate() {
            let when = format_unix(&*self.shell, release.at);
            let version = t!("library.version", version = release.version);
            let mut line = format!("{version} · {when} · {}", release.by);
            if release.version > news.from {
                line = format!("{line} · {}", t!("library.is_new"));
            }
            rows.push(
                div()
                    .debug_selector(move || format!("update-release-{ix}"))
                    .child(line)
                    .children((!release.note.is_empty()).then(|| muted(release.note.clone())))
                    .into_any_element(),
            );
        }
        let back = Button::new("update-back", t!("nav.back").to_string()).on_click(cx.listener(
            |pane, _: &ClickEvent, _, cx| {
                pane.change_update(cx, |page| page.history = false);
            },
        ));
        (rows, vec![back])
    }

    fn update_matches(
        page: &UpdatePage,
        news: &LibraryNews,
        mut rows: Vec<AnyElement>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Button>) {
        let ask = t!("library.match_ask", name = news.name);
        rows.push(div().child(ask.into_owned()).into_any_element());
        for (ix, (path, _)) in news.matches.iter().enumerate() {
            let this = cx.entity().downgrade();
            let held = path.clone();
            let id = SharedString::from(format!("match-{ix}"));
            let boxed = Checkbox::new(id, item_name(path), page.links.contains(path))
                .key_stop()
                .disabled(busy)
                .on_toggle(move |on, _, cx| {
                    let _ = this.update(cx, |pane, cx| {
                        pane.change_update(cx, |page| {
                            if on {
                                page.links.insert(held.clone());
                            } else {
                                page.links.remove(&held);
                            }
                        });
                    });
                });
            rows.push(boxed.into_any_element());
        }
        let acts = vec![
            Button::new("match-link", t!("library.match_link").to_string())
                .disabled(busy || page.links.is_empty())
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.link_matches(false, window, cx);
                })),
            Button::new("match-none", t!("library.match_no").to_string())
                .disabled(busy)
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.link_matches(true, window, cx);
                })),
        ];
        (rows, acts)
    }

    fn update_item(
        &self,
        page: &UpdatePage,
        news: &LibraryNews,
        ix: usize,
        item: &ItemNews,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ticks = Ticks::of(item);
        let is_open = page.open.contains(&item.key);
        let opens = !item.fields.is_empty() || !item.parts.is_empty();
        let chevron = opens.then(|| {
            let key = item.key.clone();
            let folds = key.clone();
            let id = format!("update-open-{ix}");
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .a11y_button(item.path.clone())
                .a11y_open_close(is_open, cx.entity().downgrade(), move |pane, _, cx| {
                    pane.change_update(cx, |page| page.fold(&folds));
                })
                .cursor_pointer()
                .child(
                    gpui::svg()
                        .path(Icon::ChevronRight.path())
                        .size(theme::scaled_px(12.))
                        .text_color(theme::text_subtle())
                        .when(is_open, |chevron| {
                            let turned = gpui::Transformation::rotate(gpui::percentage(0.25));
                            chevron.with_transformation(turned)
                        }),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.change_update(cx, |page| page.fold(&key));
                }))
        });
        let mut inner: Vec<AnyElement> = Vec::new();
        if !is_open && ticks.asks.iter().any(|key| !page.picks.contains_key(key)) {
            inner.push(muted(t!("library.update_conflict").into_owned()));
        }
        // A conflict in a file is asked about right where the file is.
        let whole = item.kind != ItemKind::Checklist;
        if whole && in_conflict(&item.fields) && item.held.is_none() {
            inner.push(Self::update_choice(page, &item.key, true, busy, cx));
        }
        if is_open {
            if item.itself() && !item.fields.is_empty() {
                let id = format!("update-own-{ix}");
                let name = t!("library.update_itself").into_owned();
                let own = (!whole).then(|| {
                    let ticks = Ticks::one(&item.key);
                    Self::update_tick(page, id, name, ticks, busy || item.held.is_some(), cx)
                });
                inner.extend(own);
                inner.extend(self.field_rows(&item.fields, news, ""));
                if !whole && in_conflict(&item.fields) && item.held.is_none() {
                    inner.push(Self::update_choice(page, &item.key, false, busy, cx));
                }
            }
            for (at, part) in item.parts.iter().enumerate() {
                let id = format!("update-part-{ix}-{at}");
                inner.push(self.update_part(page, news, item, part, id, busy, cx));
            }
        }
        let off = busy || ticks.is_empty();
        let tick = Self::update_tick(
            page,
            format!("update-row-{ix}"),
            item.path.clone(),
            ticks,
            off,
            cx,
        );
        div()
            .flex()
            .items_start()
            .gap(theme::s_4())
            .child(before_text(div().w(theme::s_16()).children(chevron)))
            .child(before_text(self.update_icon(ix, item, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .child(tick)
                    .child(muted(change_text(item.change, item.from, item.to)))
                    .children(
                        item.held
                            .map(|held| muted(t!(held_text(held)).into_owned())),
                    )
                    .children(inner),
            )
            .into_any_element()
    }

    /// The icon the item has in the tree.
    fn update_icon(&self, ix: usize, item: &ItemNews, cx: &Context<Self>) -> impl IntoElement {
        let path = Path::new(&item.path);
        let folder = item.kind == ItemKind::Folder;
        let look = (!folder).then(|| look_of(path));
        let icon = Self::tree_icon(path, folder, look, self.tree_icon_scale, cx);
        div()
            .debug_selector(move || format!("update-icon-{ix}"))
            .flex_none()
            .child(icon)
    }

    fn update_tick(
        page: &UpdatePage,
        id: String,
        label: String,
        ticks: Ticks,
        off: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        let state = page.state(&ticks);
        Checkbox::new(SharedString::from(id), label, state)
            .key_stop()
            .disabled(off)
            .on_toggle(move |on, _, cx| {
                let _ = this.update(cx, |pane, cx| {
                    pane.change_update(cx, |page| page.tick(&ticks, on));
                });
            })
            .into_any_element()
    }

    /// Which side counts where both changed something.
    fn update_choice(
        page: &UpdatePage,
        key: &str,
        file: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = page.picks.get(key).copied();
        let library = if file {
            t!("library.update_beside")
        } else {
            t!("library.update_take_theirs")
        };
        let side = |id: &str, label: String, take: Take| {
            let held = key.to_owned();
            let id = SharedString::from(format!("{id}-{key}"));
            Button::new(id, label)
                .key_stop()
                .size(ButtonSize::Small)
                .variant(chosen_look(chosen == Some(take)))
                .chosen(chosen == Some(take))
                .disabled(busy)
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.change_update(cx, |page| {
                        page.picks.insert(held.clone(), take);
                    });
                }))
        };
        let mine = t!("library.update_keep_mine").into_owned();
        div()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(muted(t!("library.update_conflict").into_owned()))
            .child(super::row_of(vec![
                side("update-mine", mine, Take::Merge),
                side("update-theirs", library.into_owned(), Take::Library),
            ]))
            .into_any_element()
    }

    fn update_part(
        &self,
        page: &UpdatePage,
        news: &LibraryNews,
        item: &ItemNews,
        part: &PartNews,
        id: String,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let off = busy || item.held.is_some() || !part.offers();
        let ticks = Ticks::one(&part.key);
        let tick = Self::update_tick(page, id, part.label.clone(), ticks, off, cx);
        let asks = !off && in_conflict(&part.fields);
        let choice = asks.then(|| Self::update_choice(page, &part.key, false, busy, cx));
        let mother = part.key.rsplit_once('#').map_or("", |(_, id)| id);
        div()
            .when(!part.is_group, |row| row.pl(theme::s_16()))
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(tick)
            .child(muted(change_text(part.change, part.from, part.to)))
            .children(
                part.held
                    .map(|held| muted(t!(held_text(held)).into_owned())),
            )
            .children(self.field_rows(&part.fields, news, mother))
            .children(choice)
            .into_any_element()
    }

    /// What each side says of what changed.
    fn field_rows(
        &self,
        fields: &[FieldNews],
        news: &LibraryNews,
        source: &str,
    ) -> Vec<AnyElement> {
        let tags = self.project.as_ref().map(|project| &project.state.tags);
        let here = Side {
            lists: &self.lists,
            tags: tags.map_or(&[], Vec::as_slice),
        };
        let there = Side {
            lists: &news.stock.lists,
            tags: &news.stock.tags,
        };
        let mut out = Vec::new();
        for field in fields {
            let mut lines = vec![t!(field_text(field.field)).into_owned()];
            let was = field.was.as_ref();
            let was = was.and_then(|was| value_text(was, &there, source));
            // Where only the library changed it, what it was is what it is here.
            if field.conflict
                && let Some(text) = was
            {
                lines.push(t!("library.update_was", text = text).into_owned());
            }
            if let Some(text) = value_text(&field.mine, &here, source) {
                lines.push(t!("library.update_mine", text = text).into_owned());
            }
            if let Some(text) = value_text(&field.theirs, &there, source) {
                lines.push(t!("library.update_theirs", text = text).into_owned());
            }
            if field.held {
                lines.push(t!("library.update_type_kept").into_owned());
            }
            let lines = lines.into_iter().map(muted);
            out.push(
                div()
                    .pl(theme::s_24())
                    .flex()
                    .flex_col()
                    .children(lines)
                    .into_any_element(),
            );
        }
        out
    }

    /// What the picks would leave wrong in the rules.
    fn update_issues(
        check: &UpdatePreview,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Button>) {
        let side = Side {
            lists: &check.lists,
            tags: &check.tags,
        };
        let name = |at: &RuleAt| source_name(side.lists, &at.list, &at.source);
        let rules = |at: &RuleAt| {
            if at.rules.is_empty() {
                t!("library.issue_deleted").into_owned()
            } else {
                side.rules(&at.source, &at.rules)
            }
        };
        let mut rows = vec![
            div()
                .debug_selector(|| "update-issues".to_owned())
                .text_color(theme::danger())
                .child(t!("library.issue_title").to_string())
                .into_any_element(),
        ];
        let mut circles: Vec<Vec<String>> = Vec::new();
        for issue in &check.issues {
            let said = match issue {
                RuleIssue::Circle(links) => {
                    let next = links.iter().skip(1).chain(&links[..1]);
                    let steps = links.iter().zip(next).enumerate();
                    let line = |(ix, (from, to)): (usize, (&RuleAt, &RuleAt))| {
                        let line = t!(
                            "project.rule_circle_line",
                            from = name(from),
                            to = name(to),
                            rule = rules(from)
                        );
                        format!("{}. {line}", ix + 1)
                    };
                    circles.push(steps.map(line).collect());
                    continue;
                }
                RuleIssue::Gone { at, targets } => t!(
                    "library.issue_gone",
                    from = name(at),
                    names = targets.join(", "),
                    rule = rules(at)
                )
                .into_owned(),
                RuleIssue::Never(at) => {
                    t!("library.issue_never", from = name(at), rule = rules(at)).into_owned()
                }
                RuleIssue::Opposed { own, library } => t!(
                    "library.issue_opposed",
                    from = name(own),
                    own = rules(own),
                    library = rules(library)
                )
                .into_owned(),
                RuleIssue::BothChanged {
                    own,
                    library,
                    replaced,
                } => {
                    let said = t!(
                        "library.issue_both",
                        from = name(own),
                        own = rules(own),
                        library = rules(library)
                    );
                    let result = if *replaced {
                        t!("library.issue_result_library")
                    } else {
                        t!("library.issue_result_mine")
                    };
                    format!("{said} {result}")
                }
            };
            rows.push(div().child(said).into_any_element());
        }
        if !circles.is_empty() {
            rows.push(circle_text(&circles).into_any_element());
        }
        let acts = vec![
            Button::new("update-anyway", t!("library.update_anyway").to_string())
                .disabled(busy)
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.take_updates(true, window, cx);
                })),
            Button::new("update-back", t!("nav.back").to_string())
                .disabled(busy)
                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                    pane.change_update(cx, |page| page.check = None);
                })),
        ];
        (rows, acts)
    }
}

/// An error of an update in the interface language.
pub(in crate::workspace::project) fn update_error(error: &Error) -> Option<String> {
    match error {
        Error::UpdateLocked => Some(t!("library.update_locked").into_owned()),
        Error::UpdateChanged => Some(t!("library.update_changed").into_owned()),
        Error::LeadsOutside(path) => {
            Some(t!("library.update_outside", path = path.display()).into_owned())
        }
        _ => None,
    }
}

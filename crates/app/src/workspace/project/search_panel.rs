// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project's search: the options under its box, which are drawn and worked as a folder's
//! (`explorer/scope.rs`, `explorer/filters.rs`), and the search itself, in the background.
//!
//! The scopes are the whole project, the folder selected in the tree and this PC; the last opens
//! a tab of its own. What a rule hides is not found, unless hidden items are shown.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use arke_core::content::{ContentMatcher, worth_reading};
use arke_core::filter::{entry_accepted, entry_matcher};
use arke_core::index_query::{self as iq, Facet, FacetState, Query};
use arke_core::office::Searched;
use arke_core::tags::{Tag, TagColor, TagId};
use arke_core::{Entry, EntryKind, Fs};
use arke_project::{AnswerValue, Checklist, TreeItem};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent, SharedString, Window,
    div, prelude::*,
};

use super::tables::{table_rows, table_steps};
use super::{ProjectPane, choice_label, item_key};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::explorer::Explorer;
use crate::explorer::filters::{
    CHECKLISTS, FACETS, MenuChoice, clear_face, contents_face, facet_choices, facet_clear,
    facet_face, facet_value, filter_menu, filter_section, no_contents, unfiltered,
};
use crate::explorer::scope::{
    Move, PanelActivate, PanelClear, PanelClose, PanelDown, PanelEnd, PanelEnter, PanelHome,
    PanelItem, PanelLeft, PanelNext, PanelPrev, PanelRight, PanelUp, Scope, SearchPanel,
    float_under_box, panel_face, panel_sections, panel_width, scope_section, scope_status,
    segment_face, step,
};
use crate::page_filter::{SearchBox, SearchBoxEvent};
use crate::workspace::{TitleSearchReveal, Workspace};

/// The most results that are listed.
const MAX_HITS: usize = 500;
/// How often results go to the page while files are read for their contents.
const SEND_EVERY: Duration = Duration::from_millis(80);

/// One item or step that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hit {
    /// The file or folder; of a step, its checklist.
    pub(super) path: PathBuf,
    pub(super) title: String,
    /// Where it is, or the text found in it.
    pub(super) detail: String,
}

/// The state of a project's search.
pub(super) struct ProjectSearch {
    pub(super) panel: SearchPanel,
    /// The folder searched, with all in it; `None` for the whole project.
    within: Option<PathBuf>,
    pub(super) hits: Vec<Hit>,
    pub(super) running: bool,
    /// There was more to find than is listed.
    pub(super) full: bool,
    /// What has the keyboard on the first of them.
    pub(super) first: FocusHandle,
    /// Stops the search that runs.
    cancel: Arc<AtomicBool>,
}

impl ProjectSearch {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            panel: SearchPanel::new(cx.focus_handle()),
            within: None,
            hits: Vec::new(),
            running: false,
            full: false,
            first: cx.focus_handle(),
            cancel: Arc::default(),
        }
    }

    const fn scope(&self) -> Scope {
        match self.within {
            Some(_) => Scope::Subfolders,
            None => Scope::Here,
        }
    }
}

impl Drop for ProjectSearch {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A word of the name text that a step has to have in it, or must not.
struct Word {
    text: String,
    without: bool,
}

/// The words of a search box's text, without the signs that say how they match a name.
fn words(text: &str) -> Vec<Word> {
    text.split_whitespace()
        .map(|word| {
            let (without, word) = match word.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, word),
            };
            let text = word
                .trim_start_matches(['\'', '^', '"'])
                .trim_end_matches(['$', '"'])
                .to_lowercase();
            Word { text, without }
        })
        .filter(|word| !word.text.is_empty())
        .collect()
}

/// A search of a project, with all it needs, to run off the UI thread.
struct Search {
    query: Query,
    words: Vec<Word>,
    contents: Option<ContentMatcher>,
    needle: Option<String>,
    /// The tags asked for: one of each of these.
    tags: Vec<HashSet<u64>>,
    root: PathBuf,
    file_tags: BTreeMap<String, Vec<u64>>,
    lists: HashMap<PathBuf, Checklist>,
    hidden: HashSet<PathBuf>,
    /// Steps that rules hide.
    hidden_steps: HashSet<String>,
    /// What rules hide in tables.
    hidden_cells: arke_project::Hidden,
    /// A checklist cannot be read.
    lacks: bool,
    /// What rules hide is not to be found.
    hides: bool,
    /// How the numbers of tables are written.
    numbers: arke_project::NumberStyle,
    fs: Arc<dyn Fs>,
    cancel: Arc<AtomicBool>,
}

/// Where the results go, a batch at a time.
struct Results {
    batch: Vec<Hit>,
    count: usize,
    sent: Instant,
    to: flume::Sender<Vec<Hit>>,
    /// What the formulas in the tables come to.
    sums: arke_project::Results,
}

impl Results {
    fn add(&mut self, hit: Hit) {
        self.count += 1;
        self.batch.push(hit);
    }

    fn send(&mut self, now: bool) {
        if !self.batch.is_empty() && (now || self.sent.elapsed() >= SEND_EVERY) {
            // Nobody waits for them any more: another search began.
            let _ = self.to.send(std::mem::take(&mut self.batch));
            self.sent = Instant::now();
        }
    }
}

impl Search {
    fn run(&self, from: &TreeItem, to: flume::Sender<Vec<Hit>>) {
        let mut out = Results {
            batch: Vec::new(),
            count: 0,
            sent: Instant::now(),
            to,
            sums: arke_project::Results::default(),
        };
        let mut matches = entry_matcher(&self.query);
        out.sums = self.results();
        self.look_in(from, "", &mut matches, &mut out);
        out.send(true);
    }

    fn results(&self) -> arke_project::Results {
        let mut lists: Vec<_> = self.lists.iter().collect();
        lists.sort_unstable_by_key(|(path, _)| *path);
        let steps: Vec<&str> = lists
            .iter()
            .flat_map(|(_, list)| table_steps(list))
            .collect();
        arke_project::Book::of_lists(lists.iter().map(|(_, list)| *list))
            .with_unread(self.lacks)
            .work_out(&steps, &self.hidden_cells)
    }

    fn done(&self, out: &Results) -> bool {
        // One more than is listed, which says that there are more.
        out.count > MAX_HITS || self.cancel.load(Ordering::Relaxed)
    }

    fn look_in(
        &self,
        folder: &TreeItem,
        place: &str,
        matches: &mut impl FnMut(&Entry) -> bool,
        out: &mut Results,
    ) {
        for item in &folder.children {
            if self.done(out) {
                return;
            }
            if self.hidden.contains(&item.path) {
                continue;
            }
            let entry = entry_of(item);
            let list = self.lists.get(&item.path);
            let found = self.has_tags(self.own_tags(&item.path)) && matches(&entry);
            if found && let Some(detail) = self.inside(item, list.is_some(), place) {
                out.add(Hit {
                    path: item.path.clone(),
                    title: item.name.clone(),
                    detail,
                });
            }
            if let Some(list) = list
                && entry_accepted(&self.query, &entry)
            {
                self.look_in_list(item, list, found, out);
            }
            out.send(false);
            if item.is_dir {
                let place = if place.is_empty() {
                    item.name.clone()
                } else {
                    format!("{place}\\{}", item.name)
                };
                self.look_in(item, &place, matches, out);
            }
        }
    }

    /// What to say of an item whose name matches: its folder, or the text found in it. `None` if
    /// it has not the text looked for.
    fn inside(&self, item: &TreeItem, list: bool, place: &str) -> Option<String> {
        let Some(contents) = &self.contents else {
            return Some(place.to_owned());
        };
        // A checklist's steps are looked through one by one.
        if list || item.is_dir {
            return None;
        }
        // Whether it is really here: one kept in the cloud would be downloaded.
        let entry = self.fs.stat(&item.path).ok()?;
        if !worth_reading(&entry) {
            return None;
        }
        match contents.search_file(&*self.fs, &item.path, false, &self.cancel) {
            Searched::Found(line) => Some(line),
            _ => None,
        }
    }

    fn look_in_list(&self, item: &TreeItem, list: &Checklist, named: bool, out: &mut Results) {
        let title = list.title.to_lowercase();
        let by_words = self.words.iter().any(|word| !word.without);
        if by_words
            && !named
            && self.needle.is_none()
            && self.has_words(&title)
            && self.has_tags(self.own_tags(&item.path))
        {
            out.add(Hit {
                path: item.path.clone(),
                title: list.title.clone(),
                detail: item.name.clone(),
            });
        }
        if !by_words && self.needle.is_none() && self.tags.is_empty() {
            return;
        }
        for group in &list.groups {
            for step in &group.steps {
                if self.done(out) {
                    return;
                }
                if self.hidden_steps.contains(&step.id) {
                    continue;
                }
                let mut tags: Vec<u64> = group.tags.iter().chain(&step.tags).copied().collect();
                let grid = super::tables::table_of(step)
                    .filter(|table| !table.cell_tags().is_empty())
                    .and_then(|_| step.grid(step.answer.value.as_ref()));
                for row in grid.iter().flat_map(|grid| &grid.rows) {
                    let like = row.like.as_deref();
                    let shown = row.cells.iter().filter(|cell| {
                        !self.hides || !self.hidden_cells.hides(&step.id, &cell.id, like)
                    });
                    tags.extend(shown.flat_map(|cell| &cell.tags));
                }
                let answer = match &step.answer.value {
                    Some(AnswerValue::Choice(value)) => choice_label(value),
                    Some(AnswerValue::Text(value)) => value.clone(),
                    Some(AnswerValue::Table(_)) | None => {
                        table_rows(step, step.answer.value.as_ref(), &out.sums, &self.numbers)
                            .map_or_default(|rows| rows.concat().join(" "))
                    }
                };
                let said = format!(
                    "{} {} {} {answer}",
                    step.code, step.text, step.answer.comment
                )
                .to_lowercase();
                let holds = self.needle.as_ref().is_none_or(|text| said.contains(text));
                if holds && self.has_words(&said) && self.has_tags(&tags) {
                    out.add(Hit {
                        path: item.path.clone(),
                        title: format!("{} {}", step.code, step.text),
                        detail: list.title.clone(),
                    });
                }
            }
        }
    }

    fn own_tags(&self, path: &Path) -> &[u64] {
        self.file_tags
            .get(&item_key(&self.root, path))
            .map_or(&[], Vec::as_slice)
    }

    fn has_tags(&self, held: &[u64]) -> bool {
        self.tags
            .iter()
            .all(|any| held.iter().any(|tag| any.contains(tag)))
    }

    fn has_words(&self, text: &str) -> bool {
        self.words
            .iter()
            .all(|word| text.contains(&word.text) != word.without)
    }
}

fn entry_of(item: &TreeItem) -> Entry {
    let kind = if item.is_dir {
        EntryKind::Dir
    } else {
        EntryKind::File
    };
    let modified = item.modified.map(|at| UNIX_EPOCH + Duration::from_secs(at));
    Entry::new(item.name.as_str(), kind, item.size, modified, 0)
}

impl ProjectPane {
    pub(super) fn search_query(&self, cx: &App) -> String {
        self.search
            .as_ref()
            .map_or_default(|search| search.read(cx).query(cx))
    }

    /// Whether the search box or its options have the keyboard.
    pub(super) fn searching(&self, window: &Window, cx: &App) -> bool {
        self.finding.panel.focus.is_focused(window)
            || self
                .search
                .as_ref()
                .is_some_and(|search| search.read(cx).is_focused(window, cx))
    }

    pub(super) fn on_search(
        &mut self,
        search: &Entity<SearchBox>,
        event: &SearchBoxEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let empty = self.search_query(cx).trim().is_empty();
        let panel = &mut self.finding.panel;
        match event {
            SearchBoxEvent::Changed => {
                panel.strip_open = false;
                self.run_search(cx);
            }
            SearchBoxEvent::Entered => panel.dismissed = false,
            SearchBoxEvent::Options => {
                panel.strip_open = !panel.strip_open;
                panel.dismissed = false;
                search.update(cx, |search, cx| search.keep_focus(window, cx));
            }
            SearchBoxEvent::Confirm if empty => self.enter_panel(window, cx),
            SearchBoxEvent::Confirm | SearchBoxEvent::ToList { .. } => {
                // Esc and × end the search, and the next one is of the whole project again.
                if matches!(
                    event,
                    SearchBoxEvent::ToList {
                        select_first: false
                    }
                ) {
                    self.finding.within = None;
                }
                panel.dismissed = false;
                panel.strip_open = false;
                // On what was found, if that is there by now.
                let first = &self.finding.first;
                let found = !empty && !self.finding.hits.is_empty() && first.is_rendered(window);
                window.focus(if found { first } else { &self.focus }, cx);
            }
        }
        cx.notify();
    }

    /// Searches for what the box says, in place of the search before.
    pub(super) fn run_search(&mut self, cx: &mut Context<Self>) {
        self.finding.cancel.store(true, Ordering::Relaxed);
        self.finding.cancel = Arc::default();
        let text = self.search_query(cx);
        let mut query = Query::parse(&text, crate::platform::sys::clock());
        let (Some(project), Some(tree)) = (&self.project, &self.tree) else {
            return;
        };
        self.finding.full = false;
        self.finding.running = !query.is_empty();
        if query.is_empty() {
            self.finding.hits.clear();
            cx.notify();
            return;
        }
        let tags = std::mem::take(&mut query.tags)
            .iter()
            .map(|any| tag_ids(&project.state.tags, any))
            .collect();
        let within = self.finding.within.take();
        // The folder may be gone meanwhile: then the whole project is searched.
        self.finding.within = within.filter(|path| Self::find_item(tree, path).is_some());
        let judged = self.judged();
        let mut lists: HashMap<PathBuf, Checklist> = self.lists.iter().cloned().collect();
        if let (Some(path), Some(list)) = (&self.checklist_path, self.checklist_with_drafts()) {
            lists.insert(path.clone(), list);
        }
        let hide = !self.show_all_steps;
        let hidden_steps = lists
            .values()
            .flat_map(|list| &list.groups)
            .flat_map(|group| &group.steps)
            .filter(|step| hide && judged.hides_step(&step.id))
            .map(|step| step.id.clone())
            .collect();
        let needle = query.content_needle().map(str::to_lowercase);
        let search = Search {
            words: words(&query.text),
            contents: query.content_needle().and_then(ContentMatcher::new),
            needle,
            query,
            tags,
            root: project.root.clone(),
            file_tags: project.state.file_tags.clone(),
            lists,
            hidden: if hide {
                judged.hidden_items().clone()
            } else {
                HashSet::new()
            },
            hidden_steps,
            hidden_cells: judged.cells().clone(),
            lacks: !self.lists_unread.is_empty(),
            hides: hide,
            numbers: self.tables.numbers(),
            fs: Arc::clone(&self.fs),
            cancel: Arc::clone(&self.finding.cancel),
        };
        let within = self.finding.within.as_deref();
        let from = within
            .and_then(|path| Self::find_item(tree, path))
            .unwrap_or(tree)
            .clone();
        let cancel = Arc::clone(&self.finding.cancel);
        let (to, batches) = flume::unbounded();
        crate::explorer::spawn_thread("project-search", move || search.run(&from, to));
        cx.spawn(async move |this, cx| {
            let mut first = true;
            loop {
                let batch = batches.recv_async().await.ok();
                let more = batch.is_some();
                let taken = this.update(cx, |pane, cx| {
                    if cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                    // What was found before stays until there is something else to show.
                    if std::mem::take(&mut first) {
                        pane.finding.hits.clear();
                    }
                    pane.finding.hits.extend(batch.into_iter().flatten());
                    if pane.finding.hits.len() > MAX_HITS {
                        pane.finding.hits.truncate(MAX_HITS);
                        pane.finding.full = true;
                    }
                    pane.finding.running = more;
                    cx.notify();
                    true
                });
                if !more || !taken.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Whether there is something to search for, so that the page shows what was found. A term without
    /// its text yet asks for nothing.
    pub(super) fn is_searching(&self, cx: &App) -> bool {
        let text = self.search_query(cx);
        !text.trim().is_empty() && !Query::parse(&text, crate::platform::sys::clock()).is_empty()
    }

    /// Empties the box after something found was opened. The next search is of the whole project.
    pub(super) fn end_search(&mut self, cx: &mut Context<Self>) {
        self.finding.within = None;
        if let Some(search) = self.search.clone() {
            search.update(cx, SearchBox::clear);
        }
    }

    /// What a folder is called here: the project's own holds what the tree shows at its top.
    fn place_name(&self, folder: &Path) -> String {
        let name = |path: &Path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        };
        let project = self.project.as_ref();
        let top = project.filter(|project| folder == arke_project::docs_dir(&project.root));
        name(top.map_or(folder, |project| &project.root)).unwrap_or_default()
    }

    /// The scope the box names.
    pub(super) fn finding_place(&self) -> (Icon, SharedString) {
        match &self.finding.within {
            Some(folder) => (Icon::Folder, self.place_name(folder).into()),
            None => (
                self.project_icon(),
                t!("project.scope_all").into_owned().into(),
            ),
        }
    }

    pub(super) fn finding_placeholder(&self, cx: &App) -> SharedString {
        match &self.finding.within {
            Some(folder) => t!("filter.placeholder_in", folder = self.place_name(folder)).into(),
            None => crate::commands::with_key_in(
                t!("project.search"),
                "focus_filter",
                &rust_i18n::locale(),
                cx,
            )
            .into(),
        }
    }

    /// Searches the whole project, or the folder selected in the tree.
    fn search_here(&mut self, scope: Scope, cx: &mut Context<Self>) {
        let within = match scope {
            Scope::Subfolders => self.destination(),
            Scope::Here | Scope::Computer => None,
        };
        if self.finding.within != within {
            self.finding.within = within;
            self.run_search(cx);
        }
        self.finding.panel.cursor = PanelItem::Scope(scope);
        cx.notify();
    }

    /// Picks a scope in the panel. This PC is searched in a tab of its own.
    fn pick_scope(&mut self, scope: Scope, window: &Window, cx: &mut Context<Self>) {
        if scope != Scope::Computer {
            self.search_here(scope, cx);
            return;
        }
        self.finding.panel.dismiss();
        let (workspace, text) = (self.workspace.clone(), self.search_query(cx));
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |workspace, cx| {
                workspace.search_computer(text, window, cx);
            });
        });
    }

    /// Writes the box's text the way a filter does, and searches for it. The panel stays open.
    fn write_query(
        &mut self,
        text: &str,
        focus_box: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(search) = self.search.clone() else {
            return;
        };
        let to_box = focus_box || !self.finding.panel.focus.is_focused(window);
        search.update(cx, |search, cx| {
            search.set_query(text, cx);
            if to_box {
                search.keep_focus(window, cx);
            }
        });
        self.finding.panel.strip_open = true;
        self.finding.panel.menu = None;
        self.run_search(cx);
        cx.notify();
    }

    fn set_facet(
        &mut self,
        facet: Facet,
        term: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = iq::set_facet(&self.search_query(cx), facet, term);
        self.write_query(&text, false, window, cx);
    }

    fn toggle_contents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search_query(cx);
        let on = !iq::has_content_term(&query);
        let text = iq::set_content_search(&query, on);
        // Without a text yet, the box waits for one.
        let empty = on && text.ends_with("\"\"");
        self.write_query(&text, empty, window, cx);
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = unfiltered(&self.search_query(cx));
        self.write_query(&text, false, window, cx);
        self.finding.panel.cursor = PanelItem::Filter(Facet::Type);
    }

    fn contents_usable(&self, query: &str) -> bool {
        iq::has_content_term(query)
            || self
                .project
                .as_ref()
                .is_some_and(|project| no_contents(&project.root).is_none())
    }

    /// The rows of a filter's menu: a folder's, with the checklists among the types and the
    /// project's own tags.
    fn menu_choices(&self, facet: Facet, cx: &App) -> Vec<MenuChoice> {
        let query = self.search_query(cx);
        let held = self
            .project
            .as_ref()
            .map_or(&[][..], |project| project.state.tags.as_slice());
        let tags: Vec<Tag> = (0..)
            .zip(held)
            .map(|(id, tag)| Tag {
                id: TagId(id),
                name: term_name(&tag.name),
                color: TagColor::Custom(tag.color),
                emoji: tag.emoji.clone(),
            })
            .collect();
        let mut rows = facet_choices(&query, facet, &tags);
        if facet == Facet::Type {
            rows.retain(|row| row.term.as_deref() != Some(CHECKLISTS));
            let selected = matches!(
                iq::type_state(&query),
                FacetState::Custom(raw) if raw == CHECKLISTS
            );
            rows.insert(
                1,
                MenuChoice {
                    label: t!("project.filter_checklists").into_owned(),
                    term: Some(CHECKLISTS.to_owned()),
                    selected,
                },
            );
        }
        rows
    }

    fn toggle_filter_menu(
        &mut self,
        facet: Facet,
        keys: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.finding.panel.menu != Some(facet);
        let at = self.menu_choices(facet, cx);
        let at = at.iter().position(|row| row.selected).unwrap_or(0);
        let panel = &mut self.finding.panel;
        panel.menu = open.then_some(facet);
        if open {
            panel.menu_keys = keys;
            panel.menu_cursor = at;
            panel.menu_scroll = gpui::ScrollHandle::new();
            panel.reveal_menu_cursor();
        }
        panel.cursor = PanelItem::Filter(facet);
        panel.strip_open = true;
        window.focus(&panel.focus, cx);
        cx.notify();
    }

    fn pick_menu_choice(
        &mut self,
        facet: Facet,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(choice) = self.menu_choices(facet, cx).into_iter().nth(ix) {
            self.set_facet(facet, choice.term.as_deref(), window, cx);
        }
    }

    pub(super) fn enter_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = PanelItem::Scope(self.finding.scope());
        self.finding.panel.open_at(at);
        window.focus(&self.finding.panel.focus, cx);
        cx.notify();
    }

    fn panel_to_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finding.panel.menu = None;
        if let Some(search) = &self.search {
            search.update(cx, |search, cx| search.keep_focus(window, cx));
        }
        cx.notify();
    }

    fn panel_rows(&self, cx: &App) -> Vec<Vec<PanelItem>> {
        let mut filters = FACETS.map(PanelItem::Filter).to_vec();
        if any_filter(&self.search_query(cx)) {
            filters.push(PanelItem::ClearFilters);
        }
        vec![
            Scope::ALL.map(PanelItem::Scope).to_vec(),
            filters,
            vec![PanelItem::Contents],
        ]
    }

    /// The keyboard's place in the panel, or one beside it if that went away.
    fn panel_at(&self, rows: &[Vec<PanelItem>]) -> PanelItem {
        let at = self.finding.panel.cursor;
        if rows.iter().any(|row| row.contains(&at)) {
            return at;
        }
        PanelItem::Filter(Facet::Type)
    }

    fn move_in_menu(
        &mut self,
        facet: Facet,
        mv: Move,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.menu_choices(facet, cx).len().max(1);
        let rows = self.panel_rows(cx);
        let panel = &mut self.finding.panel;
        panel.menu_keys = true;
        match mv {
            Move::Up => panel.menu_cursor = (panel.menu_cursor + count - 1) % count,
            Move::Down => panel.menu_cursor = (panel.menu_cursor + 1) % count,
            Move::Home => panel.menu_cursor = 0,
            Move::End => panel.menu_cursor = count - 1,
            // The neighbouring filter's menu opens instead.
            Move::Left | Move::Right => {
                if let Some(PanelItem::Filter(next)) = step(&rows, PanelItem::Filter(facet), mv)
                    && next != facet
                {
                    self.toggle_filter_menu(next, true, window, cx);
                    return;
                }
            }
            Move::NextRow | Move::PrevRow => {
                panel.menu = None;
                self.panel_move(mv, window, cx);
                return;
            }
        }
        panel.reveal_menu_cursor();
        cx.notify();
    }

    fn panel_move(&mut self, mv: Move, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(facet) = self.finding.panel.menu {
            self.move_in_menu(facet, mv, window, cx);
            return;
        }
        // The panel is one Tab stop: Tab leaves it for the window's next, Shift+Tab for the box.
        match mv {
            Move::NextRow => {
                self.finding.panel.strip_open = false;
                crate::keynav::next(window, cx);
                return;
            }
            Move::PrevRow => return self.panel_to_box(window, cx),
            _ => {}
        }
        let rows = self.panel_rows(cx);
        let Some(next) = step(&rows, self.panel_at(&rows), mv) else {
            return self.panel_to_box(window, cx);
        };
        let along = matches!(mv, Move::Left | Move::Right | Move::Home | Move::End);
        match next {
            // The keys only come onto this PC: searching it leaves the project.
            PanelItem::Scope(scope) if along && scope != Scope::Computer => {
                self.search_here(scope, cx);
            }
            PanelItem::Scope(_) if !along => {
                self.finding.panel.cursor = PanelItem::Scope(self.finding.scope());
            }
            next => self.finding.panel.cursor = next,
        }
        cx.notify();
    }

    fn panel_activate(&mut self, _: &PanelActivate, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(facet) = self.finding.panel.menu {
            self.pick_menu_choice(facet, self.finding.panel.menu_cursor, window, cx);
            return;
        }
        let rows = self.panel_rows(cx);
        match self.panel_at(&rows) {
            PanelItem::Scope(scope) => self.pick_scope(scope, window, cx),
            PanelItem::Filter(facet) => self.toggle_filter_menu(facet, true, window, cx),
            PanelItem::ClearFilters => self.clear_filters(window, cx),
            PanelItem::Contents if self.contents_usable(&self.search_query(cx)) => {
                self.toggle_contents(window, cx);
            }
            // A project has nothing of this PC's index in its panel.
            PanelItem::Contents | PanelItem::IndexService | PanelItem::IndexRebuild => {}
        }
    }

    fn panel_close(&mut self, _: &PanelClose, window: &mut Window, cx: &mut Context<Self>) {
        if self.finding.panel.menu.take().is_none() {
            self.finding.panel.dismiss();
            self.panel_to_box(window, cx);
        }
        cx.notify();
    }

    fn panel_clear(&mut self, _: &PanelClear, window: &mut Window, cx: &mut Context<Self>) {
        if self.finding.panel.menu.is_none()
            && let PanelItem::Filter(facet) = self.finding.panel.cursor
        {
            self.set_facet(facet, None, window, cx);
        }
    }

    /// A character typed in the panel goes on into the box.
    fn panel_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys = &event.keystroke;
        if keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform {
            return;
        }
        let typed = keys.key_char.as_deref().filter(|c| !c.trim().is_empty());
        let (Some(text), Some(search)) = (typed, self.search.clone()) else {
            return;
        };
        cx.stop_propagation();
        search.update(cx, |search, cx| search.type_on(text, cx));
        self.panel_to_box(window, cx);
    }

    fn with_panel_keys<E: InteractiveElement>(el: E, cx: &mut Context<Self>) -> E {
        let go = |mv: Move| {
            move |pane: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                pane.panel_move(mv, window, cx);
            }
        };
        let (up, down) = (go(Move::Up), go(Move::Down));
        let (left, right) = (go(Move::Left), go(Move::Right));
        let (home, end) = (go(Move::Home), go(Move::End));
        let (next, prev) = (go(Move::NextRow), go(Move::PrevRow));
        el.on_action(cx.listener(move |pane, _: &PanelUp, w, cx| up(pane, w, cx)))
            .on_action(cx.listener(move |pane, _: &PanelDown, w, cx| down(pane, w, cx)))
            .on_action(cx.listener(move |pane, _: &PanelLeft, w, cx| left(pane, w, cx)))
            .on_action(cx.listener(move |pane, _: &PanelRight, w, cx| right(pane, w, cx)))
            .on_action(cx.listener(move |pane, _: &PanelHome, w, cx| home(pane, w, cx)))
            .on_action(cx.listener(move |pane, _: &PanelEnd, w, cx| end(pane, w, cx)))
            .on_action(cx.listener(move |pane, _: &PanelNext, w, cx| next(pane, w, cx)))
            .on_action(cx.listener(move |pane, _: &PanelPrev, w, cx| prev(pane, w, cx)))
            .on_action(cx.listener(Self::panel_activate))
            .on_action(cx.listener(Self::panel_close))
            .on_action(cx.listener(Self::panel_clear))
            .on_key_down(cx.listener(Self::panel_key_down))
    }

    /// The search box, with the options under it while it or they have the keyboard and nothing
    /// is typed yet, or they were asked for.
    pub(super) fn render_search(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let search = self.search.clone()?;
        let held = search.read(cx);
        let panel = &self.finding.panel;
        let focused = held.is_focused(window, cx) || panel.focus.is_focused(window);
        let shown = focused
            && !panel.dismissed
            && (panel.strip_open || held.query(cx).is_empty())
            && !held.menu_open(cx);
        let width = held.width();
        Some(
            div()
                // The keys of the project work from its box too, among them those of the scopes.
                .key_context("ProjectPage")
                .relative()
                .on_action(cx.listener(|pane, _: &PanelEnter, window, cx| {
                    pane.enter_panel(window, cx);
                }))
                .child(search)
                .when(shown, |d| d.child(self.render_panel(width, window, cx)))
                .into_any_element(),
        )
    }

    fn render_panel(
        &self,
        box_width: gpui::Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = &self.finding.panel;
        let keyboard = state.focus.is_focused(window);
        let rows = self.panel_rows(cx);
        let cursor = (keyboard && state.menu.is_none()).then(|| self.panel_at(&rows));
        let current = self.finding.scope();
        let keys = Explorer::scope_keys(cx);
        let mut shortcuts = keys.clone().into_iter();
        let segments = Scope::ALL.map(|scope| {
            let look = match scope {
                Scope::Here => (self.project_icon(), t!("project.scope_all")),
                Scope::Subfolders => (Icon::Folder, t!("scope.here")),
                Scope::Computer => (scope.icon(), scope.label()),
            };
            let at = cursor == Some(PanelItem::Scope(scope));
            let key = shortcuts.next().flatten();
            segment_face(scope, look, scope == current, at, key)
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.pick_scope(scope, window, cx);
                }))
                .into_any_element()
        });
        let hint = if cursor == Some(PanelItem::Scope(Scope::Computer)) {
            t!("project.scope_pc_hint").into_owned()
        } else {
            self.finding
                .within
                .as_ref()
                .map_or_else(
                    || t!("project.scope_all_hint"),
                    |folder| t!("scope.search_in_hint", name = self.place_name(folder)),
                )
                .into_owned()
        };
        let width = panel_width(box_width, window);
        let panel = panel_face(state, width)
            .child(panel_sections(
                [
                    scope_section(segments, keys, scope_status(hint)).into_any_element(),
                    self.render_filters(cursor, cx),
                    Explorer::scope_footer(keyboard).into_any_element(),
                ],
                window,
            ))
            // Last, so it covers what is below its button.
            .children(self.render_filter_menu(keyboard, window, cx));
        let panel = Self::with_panel_keys(panel, cx);
        float_under_box(
            box_width,
            width,
            crate::motion::appear(panel, "search-panel-appear", 0., -crate::motion::NUDGE),
        )
    }

    fn render_filters(&self, cursor: Option<PanelItem>, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search_query(cx);
        let clear = any_filter(&query).then(|| {
            clear_face(cursor == Some(PanelItem::ClearFilters))
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.clear_filters(window, cx);
                }))
                .into_any_element()
        });
        let buttons = FACETS.map(|facet| {
            let value = facet_value(&query, facet);
            let open = self.finding.panel.menu == Some(facet);
            let remove = value.as_ref().map(|value| {
                facet_clear(facet, value)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        pane.set_facet(facet, None, window, cx);
                    }))
                    .into_any_element()
            });
            let at = cursor == Some(PanelItem::Filter(facet));
            facet_face(facet, value, remove, at, open, &self.finding.panel.geometry)
                .a11y_open_close(open, cx.entity().downgrade(), move |pane, window, cx| {
                    pane.toggle_filter_menu(facet, true, window, cx);
                })
                .on_click(cx.listener(move |pane, e: &ClickEvent, window, cx| {
                    pane.toggle_filter_menu(facet, e.is_keyboard(), window, cx);
                }))
                .into_any_element()
        });
        let why = self
            .project
            .as_ref()
            .and_then(|project| no_contents(&project.root));
        let usable = self.contents_usable(&query);
        let contents = contents_face(
            iq::has_content_term(&query),
            usable,
            cursor == Some(PanelItem::Contents),
            why.unwrap_or_else(|| t!("filter.contents_desc"))
                .into_owned(),
        )
        .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
            if usable {
                pane.finding.panel.cursor = PanelItem::Contents;
                pane.toggle_contents(window, cx);
            }
        }))
        .into_any_element();
        filter_section(clear, buttons, contents)
    }

    fn render_filter_menu(
        &self,
        keyboard: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let facet = self.finding.panel.menu?;
        let (picks, closes) = (cx.entity().downgrade(), cx.entity().downgrade());
        filter_menu(
            &self.finding.panel,
            self.menu_choices(facet, cx),
            keyboard,
            window,
            move |ix, window, cx| {
                let _ = picks.update(cx, |pane, cx| {
                    pane.pick_menu_choice(facet, ix, window, cx);
                });
            },
            move |_, cx| {
                let _ = closes.update(cx, |pane, cx| {
                    if pane.finding.panel.menu == Some(facet) {
                        pane.finding.panel.menu = None;
                        cx.notify();
                    }
                });
            },
        )
    }
}

impl Workspace {
    /// The keys for a search scope, in a project: its box takes the keyboard, set to that scope.
    /// `false` if the active tab shows no project.
    pub(in crate::workspace) fn focus_project_scope(
        &mut self,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pane = self
            .tabs
            .get(self.active)
            .and_then(|tab| tab.project.clone());
        let Some(pane) = pane else {
            return false;
        };
        if scope == Scope::Computer {
            let text = pane.read(cx).search_query(cx);
            self.search_computer(text, window, cx);
            return true;
        }
        pane.update(cx, |pane, cx| pane.search_here(scope, cx));
        // The box is not drawn while the tabs have its place: draw it first.
        if self.title_search_hidden(window, cx) {
            self.reveal_title_search(cx);
            self.title_search_reveal = TitleSearchReveal::Focus;
        } else {
            self.focus_project_search(window, cx);
        }
        true
    }
}

fn any_filter(query: &str) -> bool {
    FACETS
        .into_iter()
        .chain([Facet::Content])
        .any(|facet| facet_value(query, facet).is_some())
}

/// A tag's name as a term in the box can say it.
fn term_name(name: &str) -> String {
    name.replace('"', "").trim().to_owned()
}

/// The ids of the project's tags with one of these names.
fn tag_ids(tags: &[arke_project::ProjectTag], names: &[String]) -> HashSet<u64> {
    let names: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let any = names.iter().any(|name| name == iq::ANY_TAG);
    tags.iter()
        .filter(|tag| any || names.contains(&term_name(&tag.name).to_lowercase()))
        .map(|tag| tag.id)
        .collect()
}

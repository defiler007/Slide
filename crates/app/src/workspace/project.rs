// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Slide projects: a folder opened from its `.slide` file, with a tree of documents and
//! checklists. A `.list` is one JSON document of text steps; answers live in the same file.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use parking_lot::Mutex;

use arke_core::Fs;
use arke_core::fs::WatchEvent;
use arke_project::{
    Actor, AnswerType, AnswerValue, Checklist, ChecklistRight, MemberStatus, OpenProject,
    ProjectDetails, ProjectPolicies, ProjectTag, Role, SignRole, SignRules, StepPatch, StepRef,
    TagUses, TreeItem,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point, Render,
    ScrollHandle, SharedString, Subscription, Window, anchored, div, img, prelude::*, px,
};

mod alone;
mod areas;
mod choices;
mod closing;
mod codes;
mod conflicts;
mod delete_tag;
mod frame;
pub(crate) mod history;
mod leave_setup;
pub(crate) mod library;
mod lists;
mod members;
mod menu_keys;
mod menus;
mod number_format;
mod pages;
mod password;
mod picked;
pub(crate) mod rules;
mod search_panel;
mod setup_edits;
mod spoken;
pub(crate) mod tables;
mod undo;

use self::areas::{Areas, select_box};
use self::choices::{Choices, Line, shown_by};
use self::menu_keys::MenuButton;
use self::rules::{Judged, LastFound, MarkTip, RuleEdit};
use self::search_panel::ProjectSearch;
use self::tables::Tables;
use self::undo::{Undos, Way, entered};
use super::TooltipBelowExt as _;
use super::Workspace;
use super::{ColorChange, Spectrum};
use crate::a11y::{A11yExt as _, readable};
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, Checkbox, MenuRow};
use crate::explorer::drop_policy::Role as DropRole;
use crate::explorer::{DropPlace, Explorer, ExplorerEvent, TakesDrops as _, ghost_button};
use crate::keynav::KeyStop as _;
use crate::page_filter::{FilterPage, FilterTarget, SearchBox};
use crate::settings::{ChecklistOpen, SettingsStore};
use crate::shell::{FileOp, OpOutcome, Shell, Undo};
use crate::splitter::{DragEnd, Look as SplitLook, Splitter};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

/// Whether `path` is a `.slide` or `.list` by extension. No disk I/O.
pub(crate) fn disk_file(path: &Path) -> bool {
    arke_project::is_slide_path(path) || arke_project::is_list_path(path)
}

/// Whether activating this path opens it in Slide instead of the default program.
/// Extension only: folder listing must not pay for a project scan. Only Slide opens these files.
pub(crate) fn opens_in_place(path: &Path, _cx: &App) -> bool {
    disk_file(path)
}

/// A `.slide`, or a `.list` whose folder sits in a project. Disk I/O: call off the UI thread.
pub(crate) fn document_in_project(path: &Path) -> bool {
    if arke_project::is_slide_path(path) {
        true
    } else {
        arke_project::is_list_path(path) && arke_project::find_project_root(path).is_some()
    }
}

/// The actor from settings and the Windows account.
pub(crate) fn actor(cx: &App) -> Actor {
    let settings = SettingsStore::try_global(cx).map(|store| store.read(cx).settings.clone());
    Actor {
        account: arke_project::account_name(),
        name: settings
            .as_ref()
            .map_or_default(|s| s.project_user_name.clone()),
        initials: settings
            .as_ref()
            .map_or_default(|s| s.project_initials.clone()),
    }
}

/// Name asked before a project folder is created.
pub(crate) struct ProjectAsk {
    pub(super) parent: PathBuf,
    pub(super) name: Entity<TextInput>,
    pub(super) location: Entity<TextInput>,
    pub(super) client: Entity<TextInput>,
    pub(super) period: Entity<TextInput>,
    pub(super) address: Entity<TextInput>,
    pub(super) contacts: Entity<TextInput>,
    pub(super) purpose: Entity<TextInput>,
    /// Or why they cannot be listed.
    pub(super) libraries: Result<Vec<String>, String>,
    pub(super) import: Option<String>,
    /// Why the last try made no project.
    pub(super) error: Option<String>,
    pub(super) scroll: ScrollHandle,
    pub(super) bar: crate::scrollbar::ScrollbarDrag,
    /// The window that asks: Tab stays in it.
    pub(super) focus: FocusHandle,
}

/// Whether a reload should hash project documents afterwards.
#[derive(Clone, Copy)]
enum IntegrityAfter {
    /// First open hashes; later metadata reloads do not.
    OpenOnly,
    /// Documents may have changed.
    Always,
    /// Window activation: hash only if size or mtime changed.
    IfChanged,
}

/// The narrowest a tree column gets, before the interface scale.
const MIN_COLUMN_WIDTH: f32 = 20.;

/// Whether a watch event is a real project document change.
#[must_use]
pub(crate) fn project_change_matters(root: &Path, path: &Path) -> bool {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
    {
        return false;
    }
    let data = root.join(arke_project::DATA_DIR);
    if arke_core::path::is_within(path, &data) {
        return false;
    }
    let docs = arke_project::docs_dir(root);
    if arke_core::path::is_within(path, &docs) {
        return true;
    }
    path.parent() == Some(root) && arke_project::is_slide_path(path)
}

fn watch_matters(root: &Path, event: &WatchEvent) -> bool {
    match event {
        WatchEvent::Changed(paths) => paths.iter().any(|path| project_change_matters(root, path)),
        WatchEvent::Rescan | WatchEvent::Partial => true,
    }
}

/// Whether `event` is about what Slide keeps of the project at `root`, such as its settings and
/// tags. The folders in there are of no matter: locks, who has what open, and the history, which
/// is written together with something else.
#[cfg(any(test, not(windows)))]
pub(crate) fn data_change_matters(root: &Path, event: &WatchEvent) -> bool {
    let data = root.join(arke_project::DATA_DIR);
    let folders = [
        arke_project::LOCKS_DIR,
        arke_project::OPEN_DIR,
        arke_project::HISTORY_DIR,
    ]
    .map(|name| data.join(name));
    match event {
        WatchEvent::Changed(paths) => paths.iter().any(|path| {
            path.parent() == Some(data.as_path())
                && !folders.contains(path)
                && path.extension().is_none_or(|ext| ext != "tmp")
        }),
        WatchEvent::Rescan | WatchEvent::Partial => true,
    }
}

/// Watches what Slide keeps of the project at `root`. Only the file systems that say nothing at a
/// folder when something changes in a folder in it need that: Windows' says it to whoever watches
/// the project's own folder.
#[cfg(not(windows))]
fn watch_project_data(
    fs: &dyn Fs,
    root: PathBuf,
    wake: flume::Sender<()>,
) -> Option<Box<dyn Send>> {
    let data = root.join(arke_project::DATA_DIR);
    fs.watch(
        &data,
        Box::new(move |event| {
            if data_change_matters(&root, &event) {
                let _ = wake.send(());
            }
        }),
    )
    .ok()
}

#[cfg(windows)]
fn watch_project_data(_: &dyn Fs, _: PathBuf, _: flume::Sender<()>) -> Option<Box<dyn Send>> {
    None
}

/// A project or checklist covering a tab.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent state of the open project pane"
)]
pub(crate) struct ProjectPane {
    pub(super) path: PathBuf,
    focus: FocusHandle,
    project: Option<OpenProject>,
    tree: Option<TreeItem>,
    checklist_path: Option<PathBuf>,
    checklist: Option<Checklist>,
    drafts: HashMap<String, StepDraft>,
    comments: HashMap<String, Entity<TextInput>>,
    answers: HashMap<String, Entity<TextInput>>,
    comment_events: Vec<gpui::Subscription>,
    conflict: Option<String>,
    error: Option<String>,
    /// The error showing when the mouse was pressed: a click done with it takes it away.
    pressed_error: Option<String>,
    /// The notice showing when the mouse was pressed: it goes when the button is let go, while one
    /// that came with the press stays.
    pressed_notice: Option<String>,
    /// The row that the first click of a double-click was on, and whether it is a folder.
    clicked_row: Option<(PathBuf, bool)>,
    /// Why the project, or its sign-offs, could not be read, until they can be.
    load_error: Option<String>,
    /// The checklists of the project that cannot be read.
    lists_unread: Vec<PathBuf>,
    /// The second versions of checklists that a sync service kept.
    versions: Vec<conflicts::Versions>,
    compared: Option<conflicts::Compared>,
    role_needed: bool,
    /// The library's password that was typed here. Another one is asked for again.
    unlocked: Option<arke_project::Password>,
    pending: bool,
    setup_needed: bool,
    /// The settings of a new project were closed: they do not come up by themselves again.
    setup_put_off: bool,
    setup: ProjectPolicies,
    people: members::People,
    history: Vec<arke_project::HistoryEvent>,
    /// What was read of the history, so that a reload only opens the files that are new.
    history_cache: Arc<parking_lot::Mutex<arke_project::HistoryCache>>,
    history_read: history::Read,
    /// Reads it again while entries of it wait to be written.
    history_again: Option<gpui::Task<()>>,
    /// What the history lacks, in words: what cannot be read, and what is not written yet.
    history_lack: Option<String>,
    loading: bool,
    shell: Arc<dyn Shell>,
    fs: Arc<dyn Fs>,
    watching: bool,
    docs_watch: Option<Box<dyn Send>>,
    root_watch: Option<Box<dyn Send>>,
    data_watch: Option<Box<dyn Send>>,
    search: Option<Entity<SearchBox>>,
    finding: ProjectSearch,
    selected: Option<PathBuf>,
    /// What is selected together with it.
    picked: Option<picked::Picked>,
    menu: Option<TreeMenu>,
    /// Where the open menus are drawn: a press anywhere else closes them.
    menu_zones: Rc<RefCell<Vec<gpui::Bounds<Pixels>>>>,
    /// Closes them with the window; kept while one is open.
    menu_subs: Vec<Subscription>,
    menu_keys: menu_keys::PageKeys,
    renaming: Option<(PathBuf, Entity<TextInput>)>,
    drag_from: Option<PathBuf>,
    drag_at: Option<Point<Pixels>>,
    dragging: bool,
    drop_on: Option<PathBuf>,
    history_open: bool,
    search_sub: Option<Subscription>,
    rename_sub: Option<Subscription>,
    group_rename_sub: Option<Subscription>,
    workspace: gpui::WeakEntity<super::Workspace>,
    setup_open: bool,
    setup_tab: SetupTab,
    setup_scroll: ScrollHandle,
    setup_bar: crate::scrollbar::ScrollbarDrag,
    sign_pick: Option<usize>,
    sign_spectrum: Spectrum,
    sign_hex: Entity<TextInput>,
    selected_steps: HashSet<String>,
    step_anchor: Option<String>,
    /// The step the arrow keys move from: the last one selected.
    step_cursor: Option<String>,
    body_scroll: ScrollHandle,
    body_bar: crate::scrollbar::ScrollbarDrag,
    history_scroll: ScrollHandle,
    history_bar: crate::scrollbar::ScrollbarDrag,

    tag_frame: frame::Frame,
    tag_bar: crate::scrollbar::ScrollbarDrag,
    group_drag: Option<String>,
    group_drop: Option<String>,
    group_drop_before: bool,
    group_bounds: Rc<RefCell<HashMap<String, gpui::Bounds<gpui::Pixels>>>>,
    tree_icon_scale: f32,
    bar_menu: Option<(Point<Pixels>, BarMenu)>,
    tree_sub: Option<TreeSub>,
    tree_sub_at: Option<Point<Pixels>>,
    tree_menu_bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>,
    open_row_bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>,
    sign_row_bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>,

    notice: Option<String>,
    pending_rename: Option<PathBuf>,
    pending_scroll: Option<PathBuf>,
    pending_open: Option<PathBuf>,
    /// The page of one checklist, without the tree of its project.
    alone: bool,
    /// What the recent projects were told of this one.
    remembered: Option<crate::session_state::RecentProject>,
    /// Why such a page has no checklist to show.
    alone_note: Option<String>,
    /// The checklist this page is counted for, among those that show it.
    list_held: Option<PathBuf>,
    rename_starting: bool,
    undos: Undos,
    step_codes: HashMap<String, Entity<TextInput>>,
    step_texts: HashMap<String, Entity<TextInput>>,
    step_events: Vec<Subscription>,
    step_menu: Option<StepMenu>,
    /// The open list of answer types: where, and the step it is for.
    step_type_menu: Option<(Point<Pixels>, String)>,
    /// The open checklist shows its editing fields and commands ([`Self::authoring`]).
    author_mode: bool,
    /// The box about the library, or an item of it, that is open over the page.
    library_box: Option<library::OpenBox>,
    /// The window of a library's details.
    details_frame: frame::Frame,
    /// The libraries with something new for this project, by id.
    library_news: Vec<String>,
    /// When that was looked up, and in which folder.
    news_at: Option<(Instant, String)>,
    _news: Vec<Subscription>,
    /// How often a box over the page began something.
    box_runs: u64,
    /// The library whose tried-out answers this page keeps, for as long as it is open.
    trial_held: Option<PathBuf>,
    step_drag: Option<String>,
    /// Where the button went down on the step or group that may be dragged.
    step_drag_at: Option<Point<Pixels>>,
    step_drop: Option<String>,
    /// The group whose heading a dragged step is over: let go there, it is the first of the group.
    step_drop_group: Option<String>,
    explorer_sub: Option<Subscription>,
    media_observe: Option<Subscription>,
    explorer: Option<Entity<Explorer>>,
    preview: Option<Entity<crate::explorer::PreviewPane>>,
    preview_bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>,
    presented: Option<(PathBuf, Pixels)>,
    /// Files may be dropped on the tree: the same right that adding a file here asks for.
    takes_drops: bool,
    opens_settled: bool,
    reload_token: u64,
    reload_applied: u64,
    /// The last time that only the checklists were read again.
    refresh_token: u64,
    /// The open checklist whose file was not there, and whether that was looked at again.
    gone: Option<(PathBuf, bool)>,
    /// Reloads up to this one began before the last save here, so their checklist is older.
    list_saved_at: u64,
    /// How many codes and texts of steps are being saved.
    wording_saves: usize,
    /// Counts checklists opened and closed, so that a slow one does not come up over a later one.
    open_token: u64,
    /// Signed checklists that take no changes, by path relative to the project root. `None` while
    /// the sign-offs cannot be read: any checklist may be signed then.
    locked: Option<std::collections::BTreeSet<String>>,
    unlock_reason: Option<Entity<TextInput>>,
    unlock_sub: Option<Subscription>,
    /// The "hide skipped steps" setting that `show_all_steps` started from.
    skipped_hidden: Option<bool>,
    /// Documents that went missing without Slide.
    missing: Vec<PathBuf>,
    checks_lost: bool,
    confirm_archive: bool,
    /// It is asked if the setup may close without its changes.
    leaving: bool,
    areas: Areas,
    watch_again: bool,
    open_beat: bool,
    tree_width: Pixels,
    tree_limit: Pixels,
    tree_pane_width: Rc<Cell<Pixels>>,
    tree_drag: Option<(Pixels, Pixels)>,
    columns: Vec<String>,
    column_menu: Option<Point<Pixels>>,
    /// Which submenu of the columns' menu is open.
    column_sub: Option<ColumnSub>,
    column_sort_bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>,
    column_group_bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>,
    tree_sort: String,
    tree_sort_desc: bool,
    tree_group: String,
    column_drag: Option<String>,
    column_drop: Option<String>,
    column_moved: bool,
    column_press: Option<(String, Point<Pixels>)>,
    column_widths: HashMap<String, f32>,
    column_user_sized: HashSet<String>,
    /// The project has the keyboard focus: its selection is drawn like a focused list's.
    list_focused: bool,
    /// The keyboard is in the tree beside an open checklist.
    tree_focused: bool,
    /// Whether it is the page itself, and not something on it, that has the keyboard.
    page_focused: bool,
    column_resize: Option<(String, Pixels, f32)>,
    resize_content: Option<Pixels>,
    last_undo: Option<DeletedItem>,
    confirm_delete: Option<Vec<PathBuf>>,
    confirm_no_bin: bool,
    show_all_steps: bool,
    /// The previewed checklist is to be read again: what it shows depends on the others too.
    preview_again: bool,
    visibility_menu: Option<Point<Pixels>>,
    /// The list of rules that hide each other in a circle is open.
    circles_open: bool,
    rule_edit: Option<RuleEdit>,
    tag_dialog: Option<TagDialog>,
    /// The tables in the open checklist.
    tables: Tables,
    /// The steps whose answers are being saved, and whether they changed again since.
    saving: HashMap<String, bool>,
    lists: lists::Lists,
    project_steps: Vec<StepRef>,
    /// What the page of the settings began with, to save only what was changed on it.
    setup_was: ProjectPolicies,
    /// How numbers are written, as the page of the setup began with it and as it is there now.
    setup_numbers: [Option<arke_project::NumberStyle>; 2],
    /// It is asked if the way in which numbers are written may change though these do not follow.
    other_numbers: Vec<arke_project::OtherNumber>,
    setup_details: ProjectDetails,
    detail_inputs: Option<DetailInputs>,
    signoffs: std::collections::BTreeMap<String, Vec<arke_project::ItemSignOff>>,
    sign_draft: Option<SignRules>,
    sign_was: SignRules,
    sign_names: Vec<Entity<TextInput>>,
    sign_colors: Vec<Entity<TextInput>>,
    sign_color_subs: Vec<Subscription>,
    /// Escape in a field of a sign-off role.
    sign_escapes: Vec<Subscription>,
    rule_frame: frame::Frame,
    integrity: std::collections::BTreeMap<String, arke_project::ItemIntegrity>,
    integrity_token: u64,
    integrity_running: bool,
    integrity_queued: bool,
    integrity_scanned: bool,
    docs_fingerprint: u64,
    watch_wait: bool,
    title_input: Option<Entity<TextInput>>,
    title_sub: Option<Subscription>,
    group_menu: Option<GroupMenu>,
    renaming_group: Option<(String, Entity<TextInput>)>,
    drop_before: bool,
    drop_over: Option<PathBuf>,
    /// The file last dragged in from outside, with what is known of it once it was looked at.
    drag_facts: Option<(PathBuf, Option<TreeItem>)>,
    /// Files let go on the tree that have not all arrived yet, and where they go.
    arriving: Option<Arriving>,
    step_drop_before: bool,
    rename_token: u64,
    row_bounds: Rc<RefCell<HashMap<String, gpui::Bounds<gpui::Pixels>>>>,
    step_bounds: Rc<RefCell<HashMap<String, gpui::Bounds<gpui::Pixels>>>>,
    /// The size of each step when it was last drawn, not only given its space.
    step_sizes: Rc<RefCell<HashMap<String, gpui::Size<Pixels>>>>,
    /// What each step was drawn from then.
    steps_drawn: HashMap<String, DrawnStep>,
    /// How far the checklist was scrolled when `step_bounds` was measured.
    steps_painted_at: Rc<Cell<Pixels>>,
    step_window: StepWindow,
    /// What the open checklist's rules and answers come to, worked out once for each frame.
    /// What the rules come to, for the frame being drawn.
    judged: Option<Rc<Judged>>,
    last_found: LastFound,
    collapsed: HashSet<PathBuf>,
    tree_scroll: ScrollHandle,
    tree_bar: crate::scrollbar::ScrollbarDrag,
    tree_hbar: crate::scrollbar::ScrollbarDrag,
    _closing: [gpui::Subscription; 2],
}

/// Files dropped into the folder `dest`, to be placed there before `before`.
#[derive(Clone)]
struct Arriving {
    dest: PathBuf,
    names: Vec<String>,
    before: Option<PathBuf>,
}

/// What is being dragged over the tree, and where in it letting go would put it.
struct TreeDrag {
    items: Vec<PathBuf>,
    dest: PathBuf,
    over: Option<PathBuf>,
    before: bool,
    /// It leaves the place it has in this project now.
    moving: bool,
}

/// Where the line for a drop is drawn: along an edge of `row` (the top of an empty tree without).
struct Landing {
    row: Option<PathBuf>,
    below: bool,
    depth: usize,
    /// The folder it goes into.
    dest: PathBuf,
}

/// The last deleted item: how to bring it back, and what the project knew about it.
struct DeletedItem {
    undo: Undo,
    root: PathBuf,
    /// One for each item that was deleted at once.
    marks: Vec<arke_project::DeletedMarks>,
    /// Whether the items are back and only what the project knew about them is missing.
    is_back: bool,
}

/// Items copied or cut from a project tree, shared by every window.
#[derive(Clone)]
struct ProjectClip {
    paths: Vec<PathBuf>,
    cut: bool,
    /// The Windows clipboard then: files put on it since are the newer copy.
    seq: u32,
}

fn project_clip() -> &'static Mutex<Option<ProjectClip>> {
    static CLIP: OnceLock<Mutex<Option<ProjectClip>>> = OnceLock::new();
    CLIP.get_or_init(|| Mutex::new(None))
}

/// The items that are dragged, from the tree of any project.
fn project_drag() -> &'static Mutex<Option<Vec<PathBuf>>> {
    static DRAG: OnceLock<Mutex<Option<Vec<PathBuf>>>> = OnceLock::new();
    DRAG.get_or_init(|| Mutex::new(None))
}

/// How long the project's folder is to be quiet before it is listed again, and how often that is
/// waited for.
const COPY_WAIT: Duration = Duration::from_millis(200);
const COPY_WAITS: usize = 8;

/// How long the file of the open checklist may be away before it counts as gone.
const BACK_IN: Duration = Duration::from_secs(2);

/// The room a step's code and text keep beside its answer, which goes under them otherwise.
const STEP_WORDS_WIDTH: f32 = 180.;

/// Room for the initials and the day a step was completed, before the interface scale.
const STAMP_WIDTH: f32 = 96.;

/// A field of a step ([`ProjectPane::focused_step_field`]).
struct StepField {
    step_id: String,
    kind: StepFieldKind,
}

#[derive(Clone, Copy)]
enum StepFieldKind {
    Code,
    Text,
    /// Its answer or comment, shown under the one selected step.
    Details,
}

/// The names of the places here that take files ([`DropPlace::key`]): a row's is followed by its
/// path.
const TREE_KEY: &str = "project-tree";
const BODY_KEY: &str = "project-body";
const TREE_ROW_KEY: &str = "project-row:";

/// Right-click menu on the project tree.
struct TreeMenu {
    at: Point<Pixels>,
    target: Option<PathBuf>,
    is_dir: bool,
}

struct StepMenu {
    at: Point<Pixels>,
    step_id: String,
}

struct GroupMenu {
    at: Point<Pixels>,
    group_id: String,
}

struct DetailInputs {
    /// What they were filled with.
    was: ProjectDetails,
    client: Entity<TextInput>,
    period: Entity<TextInput>,
    address: Entity<TextInput>,
    contacts: Entity<TextInput>,
    purpose: Entity<TextInput>,
    /// Escape in one of them.
    escapes: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SetupTab {
    Details,
    Roles,
    Access,
    Library,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BarMenu {
    New,
    Add,
    Select,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeSub {
    Open,
    Sign,
}

enum TagTarget {
    Files(Vec<PathBuf>),
    Step(String),
    Steps(Vec<String>),
    Group(String),
    /// Cells in the table of a step.
    Cells {
        step: String,
        cells: Vec<arke_project::CellId>,
    },
}

enum TagPage {
    Form,
    Gallery,
    Color,
    /// Whether to delete the tag with this id, and where it is used once that is counted.
    Delete(u64, Option<TagUses>),
}

struct TagDialog {
    target: TagTarget,
    selected: HashSet<u64>,
    /// Tags ticked or unticked here. On several steps the others stay as each step has them.
    touched: HashSet<u64>,
    /// Whether a new tag is on its way to the project, or one is being deleted. A new one is
    /// ticked once it is there.
    adding: bool,
    /// The dialog was applied with a name still typed: it is done once that tag is there.
    applies: bool,
    name: Entity<TextInput>,
    emoji: String,
    color: u32,
    page: TagPage,
    gallery: ScrollHandle,
    spectrum: Spectrum,
    hex: Entity<TextInput>,
    _hex: Option<Subscription>,
}

impl TagDialog {
    /// Chooses an emoji, or none if it is the one that was chosen.
    fn choose_emoji(&mut self, emoji: &str) {
        if self.emoji == emoji {
            self.emoji.clear();
        } else {
            emoji.clone_into(&mut self.emoji);
        }
    }
}

/// The sign of a tag without an emoji of its own, which is drawn in the tag's color.
const PLAIN_TAG: &str = "🏷️";

const TAG_EMOJIS: [&str; 12] = [
    PLAIN_TAG, "⭐", "📌", "❤️", "✅", "⏳", "🔥", "💡", "💼", "🏠", "📚", "🎨",
];

fn tag_gallery() -> impl Iterator<Item = &'static str> {
    TAG_EMOJIS
        .into_iter()
        .chain(include_str!("../explorer/tag_editor/emojis.txt").split_whitespace())
}

const BASIC_COLORS: [u32; 10] = [
    0x000000, 0xFFFFFF, 0xC62828, 0xE65100, 0xF9A825, 0x2E7D32, 0x00838F, 0x1565C0, 0x6A1B9A,
    0x546E7A,
];

#[derive(Clone, PartialEq, Eq)]
struct StepDraft {
    value: Option<AnswerValue>,
    comment: String,
    complete: bool,
    revision: u64,
}

/// The interface scale, whether the steps are edited, and whether hidden ones are listed too.
type StepsLook = (u32, bool, bool);

/// The part of the checklist in view while a frame is made.
#[derive(Default)]
struct StepWindow {
    view: gpui::Bounds<Pixels>,
    /// How far the checklist was scrolled since the steps' places were measured.
    scrolled: Pixels,
    /// The step whose field has the keyboard.
    focused: Option<String>,
    /// The first and the last step listed. Tab comes to the steps from either end.
    ends: [Option<String>; 2],
    look: StepsLook,
}

/// What a step was drawn from. Its height stays the same while this does.
#[derive(PartialEq, Eq)]
struct DrawnStep {
    step: arke_project::Step,
    draft: StepDraft,
    edit: bool,
    look: StepsLook,
    any_complete: bool,
}

/// Which of `count` rows, `stride` apart, to draw in a list scrolled by `scrolled` whose view is at
/// most `view` high: those in it, and as many again around it for a frame that comes late.
fn rows_in_view(
    count: usize,
    stride: Pixels,
    scrolled: Pixels,
    view: Pixels,
) -> std::ops::Range<usize> {
    if stride <= px(0.) {
        return 0..count;
    }
    // Rows can have gone since the list was scrolled.
    let end = (stride * count as f32 - view).max(px(0.));
    let top = scrolled.clamp(px(0.), end);
    let around = view / 2.;
    let first = ((top - around).max(px(0.)) / stride).floor() as usize;
    let last = ((top + view + around) / stride).ceil() as usize;
    first.min(count)..last.min(count)
}

/// Unsaved checklist text, kept while the same checklist is shown again.
struct HeldChecklistEdits {
    drafts: HashMap<String, StepDraft>,
    title: Option<String>,
    codes: HashMap<String, String>,
    texts: HashMap<String, String>,
}

struct Loaded {
    /// The project's or library's own file: opening an older library renames it.
    entry: Option<PathBuf>,
    /// Why this person can only look at the library.
    read_only: Option<arke_project::Error>,
    project: OpenProject,
    tree: Option<TreeItem>,
    checklist: Option<(PathBuf, Checklist)>,
    /// The open checklist is no longer where it was.
    list_gone: bool,
    /// Why the open checklist could not be read just now.
    list_error: Option<arke_project::Error>,
    locked: Result<std::collections::BTreeSet<String>, arke_project::Error>,
    signoffs: std::collections::BTreeMap<String, Vec<arke_project::ItemSignOff>>,
    lists: Vec<(PathBuf, Checklist)>,
    /// The checklists that cannot be read.
    lists_unread: Vec<PathBuf>,
    /// Second versions of the project's own files that a sync service kept.
    second_records: Vec<PathBuf>,
    /// Why the results that signed checklists keep could not be read.
    results_error: Option<arke_project::Error>,
    steps: Vec<StepRef>,
}

impl ProjectPane {
    pub(super) fn title(&self) -> String {
        if self.alone {
            return self.alone_title();
        }
        let name = self.project.as_ref().map_or_else(
            || {
                self.path.file_name().map_or_else(
                    || self.path.display().to_string(),
                    |n| n.to_string_lossy().into(),
                )
            },
            |project| project.file.name.clone(),
        );
        t!("project.tab_title", name = name).into_owned()
    }

    pub(super) fn focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(super) fn checklist_path(&self) -> Option<&Path> {
        self.checklist_path.as_deref()
    }

    pub(super) fn restore_open_checklist(&mut self, path: PathBuf) {
        self.pending_open = Some(path);
    }

    pub(super) fn settings_showing(&self) -> bool {
        self.setup_needed || self.setup_open
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.setup_put_off = true;
        self.setup_open = false;
        self.setup_needed = false;
        self.sign_pick = None;
        cx.notify();
    }
}

impl Focusable for ProjectPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for ProjectPane {
    fn drop(&mut self) {
        if let Some(root) = self.project_folder().filter(|_| !self.alone) {
            rules::forget_shows_all(&root);
        }
    }
}

impl Render for ProjectPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        self.open_pending_checklist(window, cx);
        self.judged = Some(Rc::new(self.judge()));
        self.tables.draw(true);
        // The last circle is gone, or nobody may change the rules any more.
        self.circles_open &= self.authoring(cx) && self.judged().circles() > 0;
        self.leave_hidden_item();
        self.leave_undrawn_field(window, cx);
        self.leave_closed_cell(window, cx);
        let drawn = self.draw(window, cx);
        self.judged = None;
        self.tables.draw(false);
        drawn
    }
}

impl Workspace {
    /// Opens a `.slide` or `.list` in a new tab.
    pub(crate) fn open_project_tab(
        &mut self,
        opener: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self.project_tab(&path, cx) {
            self.activate(ix, window, cx);
            return;
        }
        self.add_project_tab(opener, path, false, window, cx);
    }

    /// The tab that shows the project or checklist `path`.
    pub(super) fn project_tab(&self, path: &Path, cx: &App) -> Option<usize> {
        // A folder holds one project: its file may have been renamed since the tab was opened.
        let place = |path: &Path| {
            let folder = path.parent().filter(|_| arke_project::is_slide_path(path));
            arke_core::path::key(folder.unwrap_or(path))
        };
        let wanted = place(path);
        self.tabs.iter().position(|tab| {
            tab.project
                .as_ref()
                .is_some_and(|pane| place(&pane.read(cx).path) == wanted)
        })
    }

    /// Shows the project page of `path` in a new tab beside tab `opener`: with `alone` that of
    /// one checklist. `false` when there is no such tab.
    pub(super) fn add_project_tab(
        &mut self,
        opener: usize,
        path: PathBuf,
        alone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(parent) = self.tabs.get(opener) else {
            return false;
        };
        let at = self.child_slot(opener, parent.id);
        let folder = path
            .parent()
            .map_or_else(|| path.clone(), Path::to_path_buf);
        let child = self.make_pane(folder, None, std::time::Instant::now(), window, cx);
        let at = self.put_tab(super::Tab::new(child), self.slot_at(at));
        self.attach_project_page(at, path, alone, window, cx);
        self.activate(at, window, cx);
        cx.notify();
        true
    }

    /// Opens a `.slide` or `.list` over the current tab.
    pub(super) fn open_project_here(
        &mut self,
        ix: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .tabs
            .get(ix)
            .is_some_and(|tab| tab.view().read(cx).locked)
        {
            self.open_project_tab(ix, path, window, cx);
            return;
        }
        let here = SettingsStore::try_global(cx)
            .is_none_or(|store| store.read(cx).settings.project_open_here);
        if !here {
            self.open_project_tab(ix, path, window, cx);
            return;
        }
        self.attach_project_page(ix, path, false, window, cx);
        self.activate(ix, window, cx);
    }

    /// Shows a project over the folder of tab `ix`, or with `alone` only the checklist at `path`.
    pub(super) fn attach_project_page(
        &mut self,
        ix: usize,
        path: PathBuf,
        alone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix >= self.tabs.len() {
            return;
        }
        self.release_pdf_at(ix, window, cx);
        if let Some(tab) = self.tabs.get_mut(ix) {
            tab.pdf = None;
        }
        let pane_view = self.tabs[ix].view().clone();
        self.pages.close_owned_by(pane_view.entity_id());
        pane_view.update(cx, |e, _| {
            e.enter_project(&path);
            e.set_lone_list(&path, alone);
        });
        let workspace = cx.entity().downgrade();
        let shell = Arc::clone(&self.services.shell);
        let fs = Arc::clone(&self.services.fs);
        let pane = cx.new(|cx| ProjectPane::blank(path.clone(), shell, fs, workspace, cx));
        pane.update(cx, |pane, cx| {
            pane.alone = alone;
            // Those are the project's, which has a page with them.
            pane.setup_put_off |= alone;
            pane.opens_settled |= alone;
            pane.reload(window, cx);
        });
        let explorer_sub = pane.update(cx, |_, cx| {
            cx.subscribe_in(&pane_view, window, |pane, _, event, window, cx| {
                if let ExplorerEvent::FoldersChanged { dir, .. }
                | ExplorerEvent::FolderRescanned(dir)
                | ExplorerEvent::Arrived { dir, .. } = event
                {
                    pane.folder_changed(dir, window, cx);
                }
            })
        });
        let preview = pane_view.read(cx).preview.clone();
        pane.update(cx, |pane, _| {
            pane.explorer_sub = Some(explorer_sub);
            pane.explorer = Some(pane_view.clone());
            pane.preview = Some(preview);
        });
        let search = cx.new(|cx| SearchBox::new(pane.downgrade(), window, cx).with_conditions());
        let sub = pane.update(cx, |_pane, cx| {
            cx.subscribe_in(&search, window, ProjectPane::on_search)
        });
        pane.update(cx, |pane, _| {
            pane.search = Some(search);
            pane.search_sub = Some(sub);
        });
        if let Some(tab) = self.tabs.get_mut(ix) {
            tab.project = Some(pane.clone());
        }
        if ix == self.active {
            let focus = pane.read(cx).focus();
            window.focus(&focus, cx);
        }
    }

    /// The pane already stepped off the document. Drop only its viewer, not the history.
    /// Up from an open project: the parent folder of the project, or Home from a drive root.
    pub(super) fn go_up_from_project(
        &mut self,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(parent) = arke_core::path::parent(folder) {
            if self.active_pinned_elsewhere(&parent, cx) {
                self.open_child_tab(self.active, parent, true, window, cx);
                return;
            }
            self.drop_shown_page();
            self.dismiss_project(self.active, window, cx);
            let select = arke_core::path::leaf_name(folder).map(std::sync::Arc::from);
            let view = self.active_view().clone();
            view.update(cx, |e, cx| {
                e.leave_project_cover();
                e.navigate_selecting(parent, arke_core::NavKind::New, select, cx);
            });
            self.focus_active(window, cx);
            return;
        }
        if folder_is_drive_root(folder) && crate::workspace::home_on(cx) {
            self.dismiss_project(self.active, window, cx);
            let view = self.active_view().clone();
            view.update(cx, |e, _| e.leave_project_cover());
            self.open_home_from_drive(folder, window, cx);
        }
    }

    pub(super) fn dismiss_project(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.get(ix).is_some_and(super::Tab::is_project) {
            if let Some(tab) = self.tabs.get_mut(ix) {
                tab.project = None;
            }
            if let Some(tab) = self.tabs.get(ix) {
                let view = tab.view().clone();
                view.update(cx, |e, _| e.leave_project_cover());
            }
            if ix == self.active {
                self.focus_active(window, cx);
            }
            cx.notify();
        }
    }

    /// The project the active tab shows, if it is a project tab.
    /// The selected steps of the open checklist, in its order.
    #[cfg(test)]
    pub(crate) fn selected_steps_for_test(&self, cx: &App) -> Vec<String> {
        let pane = self.tabs[self.active].project.as_ref().unwrap().read(cx);
        let mut steps = pane.step_order();
        steps.retain(|id| pane.selected_steps.contains(id));
        steps
    }

    /// What the project page in front says went wrong.
    #[cfg(test)]
    pub(crate) fn project_errors_for_test(&self, cx: &App) -> Vec<String> {
        let pane = self.tabs[self.active].project.as_ref().unwrap().read(cx);
        pane.load_error.iter().chain(&pane.error).cloned().collect()
    }

    /// What the project page in front only mentions.
    #[cfg(test)]
    pub(crate) fn project_notice_for_test(&self, cx: &App) -> Option<String> {
        let pane = self.tabs[self.active].project.as_ref().unwrap().read(cx);
        pane.notice.clone()
    }

    /// Has the project page in front read its project again.
    #[cfg(test)]
    pub(crate) fn read_project_again_for_test(&self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.tabs[self.active].project.as_ref().unwrap();
        pane.update(cx, |pane, cx| pane.reload(window, cx));
    }

    /// How often the rules of the project page in front were judged so far.
    #[cfg(test)]
    pub(crate) fn verdicts_made_for_test(&self, cx: &App) -> usize {
        let pane = self.tabs[self.active].project.as_ref().unwrap().read(cx);
        pane.last_found.made()
    }

    /// The day `at` as a completed step shows it.
    #[cfg(test)]
    pub(crate) fn step_day_for_test(&self, at: u64, cx: &App) -> String {
        let pane = self.tabs[self.active].project.as_ref().unwrap().read(cx);
        pane.day_text(at)
    }

    pub(super) fn project_open(&self) -> bool {
        self.tabs
            .get(self.active)
            .is_some_and(super::Tab::is_project)
    }

    /// Reloads every open project tab from disk (window activation, after another user's save).
    pub(super) fn refresh_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panes: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| tab.project.clone())
            .collect();
        for pane in panes {
            pane.update(cx, |pane, cx| pane.reload_if_docs_changed(window, cx));
        }
    }

    /// A copy or move landed in `dir`. Open projects that keep documents there take the change
    /// into their tree, including drops run by another tab's list.
    pub(super) fn refresh_projects_touching(
        &mut self,
        dir: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panes: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| tab.project.clone())
            .collect();
        for pane in panes {
            pane.update(cx, |pane, cx| pane.folder_changed(dir, window, cx));
        }
    }

    /// Whether the project title search has the keyboard, or the options under it.
    pub(super) fn project_search_focused(&self, window: &Window, cx: &App) -> bool {
        self.tabs
            .get(self.active)
            .and_then(|tab| tab.project.as_ref())
            .is_some_and(|pane| pane.read(cx).searching(window, cx))
    }

    /// Ctrl+F on a project: the title search box takes the keyboard.
    pub(super) fn focus_project_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(search) = self
            .tabs
            .get(self.active)
            .and_then(|tab| tab.project.as_ref())
            .and_then(|pane| pane.read(cx).search.clone())
        else {
            return false;
        };
        search.update(cx, |search, cx| search.focus(window, cx));
        true
    }

    /// The project tab's title search.
    pub(super) fn project_search_box(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pane = self.tabs.get(self.active)?.project.clone()?;
        pane.update(cx, |pane, cx| pane.render_search(window, cx))
    }

    /// Draws the active tab's project or checklist.
    pub(super) fn render_project_page(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pane = self.tabs.get(self.active)?.project.clone()?;
        Some(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .children(self.project_title_row(&pane, window, cx))
                .child(div().flex_1().min_h_0().child(pane))
                .into_any_element(),
        )
    }

    /// A project's own title row, when the tabs are not in the window's (which has all of this
    /// then): its name, its search box where a folder's is, and the window's buttons.
    fn project_title_row(
        &self,
        pane: &Entity<ProjectPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if Self::tabs_in_title(cx) {
            return None;
        }
        let middle = Self::page_title_middle(
            pane.read(cx).title(),
            pane.read(cx).page_icon(),
            self.project_search_box(window, cx),
            ["project-drag", "project-drag-end"],
            &cx.entity().downgrade(),
            window,
            cx,
        );
        Some(
            div()
                .debug_selector(|| "project-title-row".to_owned())
                .h(theme::h_bar())
                .flex_none()
                .flex()
                .items_center()
                .gap(theme::s_2())
                .pr(theme::s_8())
                .children(Self::page_lead(cx))
                .children(middle)
                .children(self.page_caption(window, cx).into_iter().map(|caption| {
                    div()
                        .debug_selector(|| "project-caption".to_owned())
                        .child(caption)
                }))
                .into_any_element(),
        )
    }

    /// The explorer is covered while a project is open, so its drop menu is drawn here.
    pub(super) fn render_project_drop_menu(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.project_open() {
            return None;
        }
        let view = self.active_view().clone();
        view.update(cx, crate::explorer::Explorer::render_menu_keys)
    }

    /// Says a new project goes in `folder`, for a picture that is the same on every machine.
    #[cfg(test)]
    pub(crate) fn set_project_folder_for_test(&self, folder: &str, cx: &mut Context<Self>) {
        if let Some(ask) = &self.project_ask {
            let folder = folder.to_owned();
            ask.location
                .update(cx, |location, cx| location.set_text(folder, cx));
        }
    }

    /// Asks for a project name, then creates the folder in the current tab's folder.
    pub(crate) fn ask_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let actor = actor(cx);
        if actor.name.trim().is_empty() || actor.initials.trim().is_empty() {
            self.open_settings_page_projects(window, cx);
            return;
        }
        let parent = self
            .active_view()
            .read(cx)
            .display_path()
            .map_or_else(super::home, Path::to_path_buf);
        let name = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.name").to_string(), cx).key_stop();
            input.set_text(t!("project.default_name").to_string(), cx);
            input
        });
        let location = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.location").to_string(), cx).key_stop();
            input.set_text(parent.display().to_string(), cx);
            input
        });
        window.focus(&name.read(cx).focus_handle(cx), cx);
        self.project_ask = Some(ProjectAsk {
            parent,
            name,
            location,
            client: detail_field(cx, "project.detail_client", ""),
            period: detail_field(cx, "project.detail_period", ""),
            address: detail_field(cx, "project.detail_address", ""),
            contacts: detail_field(cx, "project.detail_contacts", ""),
            purpose: detail_field(cx, "project.detail_purpose", ""),
            libraries: Ok(Vec::new()),
            import: None,
            error: None,
            scroll: ScrollHandle::new(),
            bar: crate::scrollbar::ScrollbarDrag::default(),
            focus: cx.focus_handle(),
        });
        self.hear_project_ask(window, cx);
        let folder = SettingsStore::try_global(cx)
            .map_or_default(|store| store.read(cx).settings.project_libraries.clone());
        if !folder.trim().is_empty() {
            cx.spawn_in(window, async move |this, cx| {
                let libraries = cx
                    .background_spawn(async move {
                        arke_project::list_libraries(Path::new(folder.trim()))
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(ask) = &mut this.project_ask {
                        ask.libraries = libraries.map_err(|error| {
                            log::warn!("listing the libraries: {error}");
                            error_text(&error)
                        });
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Enter in the name or the place of a new project makes it, and Escape in any field gives up.
    fn hear_project_ask(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(ask) = &self.project_ask else {
            return;
        };
        let facts = [
            &ask.client,
            &ask.period,
            &ask.address,
            &ask.contacts,
            &ask.purpose,
        ];
        let fields = [(&ask.name, true), (&ask.location, true)];
        for (field, makes) in fields.into_iter().chain(facts.map(|field| (field, false))) {
            cx.subscribe_in(
                field,
                window,
                move |this, _, event, window, cx| match event {
                    InputEvent::Cancel => this.close_project_ask(window, cx),
                    InputEvent::Confirm if makes => this.confirm_new_project(window, cx),
                    _ => {}
                },
            )
            .detach();
        }
    }

    fn close_project_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_ask.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Opens the selected `.slide` / `.list`, or the current folder as a project. Asks for one if
    /// there is none.
    pub(super) fn open_current_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.active_view().read(cx).selected_project_document();
        let folder = self
            .active_view()
            .read(cx)
            .display_path()
            .map(Path::to_path_buf);
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    if let Some(path) = selected
                        && document_in_project(&path)
                    {
                        return Some(path);
                    }
                    let folder = folder?;
                    if arke_project::find_project_root(&folder).is_some() {
                        let project = arke_project::open_project(&folder).ok()?;
                        arke_project::slide_file(&project.root)
                    } else {
                        None
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(path) = found {
                    this.open_project_here(this.active, path, window, cx);
                } else {
                    this.pick_project(window, cx);
                }
            });
        })
        .detach();
    }

    fn confirm_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.project_ask.take() else {
            return;
        };
        self.focus_active(window, cx);
        let name = ask.name.read(cx).text().trim().to_owned();
        let location = ask.location.read(cx).text().trim().to_owned();
        let parent = if location.is_empty() {
            ask.parent
        } else {
            PathBuf::from(location)
        };
        let import = ask.import.clone();
        let details = ProjectDetails {
            client: ask.client.read(cx).text().trim().to_owned(),
            period: ask.period.read(cx).text().trim().to_owned(),
            address: ask.address.read(cx).text().trim().to_owned(),
            contacts: ask.contacts.read(cx).text().trim().to_owned(),
            purpose: ask.purpose.read(cx).text().trim().to_owned(),
        };
        let libraries_dir = SettingsStore::try_global(cx)
            .map_or_default(|store| store.read(cx).settings.project_libraries.clone());
        let libraries = ask.libraries;
        let actor = actor(cx);
        let numbers = self.services.shell.number_style();
        cx.spawn_in(window, async move |this, cx| {
            let created = cx
                .background_spawn({
                    let name = name.clone();
                    let parent = parent.clone();
                    let import = import.clone();
                    let libraries_dir = libraries_dir.clone();
                    let details = details.clone();
                    let actor = actor.clone();
                    async move {
                        let library =
                            import.map(|name| (PathBuf::from(libraries_dir.trim()), name));
                        make_project(&parent, &name, numbers, details, library, &actor)
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match created {
                Ok((project, missing)) => {
                    let slide = project.root.join(format!("{}.slide", project.file.name));
                    this.open_project_here(this.active, slide, window, cx);
                    if let Some(missing) = missing
                        && let Some(pane) = this
                            .tabs
                            .get(this.active)
                            .and_then(|tab| tab.project.clone())
                    {
                        pane.update(cx, |pane, _| pane.error = Some(missing));
                    }
                }
                Err(error) => {
                    let name = cx.new(|cx| {
                        let mut input =
                            TextInput::new(t!("project.name").to_string(), cx).key_stop();
                        input.set_text(name, cx);
                        input
                    });
                    window.focus(&name.read(cx).focus_handle(cx), cx);
                    let why = error_text(&error);
                    this.project_ask = Some(ProjectAsk {
                        parent: parent.clone(),
                        name,
                        error: Some(why),
                        location: cx.new(|cx| {
                            let mut input =
                                TextInput::new(t!("project.location").to_string(), cx).key_stop();
                            input.set_text(parent.display().to_string(), cx);
                            input
                        }),
                        client: detail_field(cx, "project.detail_client", &details.client),
                        period: detail_field(cx, "project.detail_period", &details.period),
                        address: detail_field(cx, "project.detail_address", &details.address),
                        contacts: detail_field(cx, "project.detail_contacts", &details.contacts),
                        purpose: detail_field(cx, "project.detail_purpose", &details.purpose),
                        libraries,
                        import,
                        scroll: ScrollHandle::new(),
                        bar: crate::scrollbar::ScrollbarDrag::default(),
                        focus: cx.focus_handle(),
                    });
                    this.hear_project_ask(window, cx);
                    log::warn!("creating a project: {error}");
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The libraries that a new project can begin with, and none of them. The picked one is marked.
    fn library_choices(ask: &ProjectAsk, cx: &Context<Self>) -> Vec<AnyElement> {
        let libraries = ask.libraries.as_deref().unwrap_or_default();
        let none = (!libraries.is_empty()).then_some(None);
        let choices = none.into_iter().chain(libraries.iter().map(Some));
        let buttons = choices.map(|library| {
            let picked = library.cloned();
            let (id, label) = library.map_or_else(
                || ("project-no-lib".into(), t!("project.library_none").into()),
                |name| (format!("project-lib-{name}"), name.clone()),
            );
            Button::new(SharedString::from(id), label)
                .key_stop()
                .chosen(ask.import.as_ref() == library)
                .when(ask.import.as_ref() == library, |button| {
                    button.variant(ButtonVariant::Primary)
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(ask) = &mut this.project_ask {
                        ask.import.clone_from(&picked);
                        cx.notify();
                    }
                }))
                .into_any_element()
        });
        buttons.collect()
    }

    /// Draws the New project name box over the window.
    pub(super) fn render_project_ask(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ask = self.project_ask.as_ref()?;
        let this = cx.entity().downgrade();
        let import_label = ask.import.clone().unwrap_or_else(|| {
            if ask.libraries.as_ref().is_ok_and(Vec::is_empty) {
                t!("project.library_none").to_string()
            } else {
                t!("project.library_pick").to_string()
            }
        });
        let labelled = |ext: &'static str, label: String| {
            let kind = arke_core::filetype::kind_for_extension(ext);
            let look = arke_core::file_look::Look::of(kind, ext);
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(crate::file_icons::icon(look, theme::scaled_px(16.)))
                .child(div().min_w_0().child(label))
                .into_any_element()
        };
        let mut body = vec![t!("project.new").to_string().into_any_element()];
        for (label, input) in [
            (t!("project.name"), &ask.name),
            (t!("project.location"), &ask.location),
        ] {
            let focused = input.focus_handle(cx).is_focused(window);
            body.push(library::muted(label.into_owned()));
            body.push(
                grown_project_field(input, focused, 280., 420., window, cx).into_any_element(),
            );
        }
        body.extend(detail_ask_rows(ask, window, cx));
        body.push(library::muted(t!("project.template").into_owned()));
        body.push(
            div()
                .text_color(theme::text_subtle())
                .child(readable(
                    "words-template-desc",
                    t!("project.template_desc").to_string(),
                ))
                .into_any_element(),
        );
        body.push(labelled(
            "slidetemplate",
            t!("project.template_default").into_owned(),
        ));
        body.push(library::muted(t!("project.library_import").into_owned()));
        body.push(match &ask.libraries {
            Err(error) => library::failed(error),
            Ok(_) => labelled("slidelib", import_label),
        });
        body.extend(Self::library_choices(ask, cx));
        let create = Button::new("project-create", t!("project.create").to_string())
            .key_stop()
            .variant(ButtonVariant::Primary)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.confirm_new_project(window, cx);
            }));
        let cancel = Button::new("project-cancel", t!("project.cancel").to_string())
            .key_stop()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_project_ask(window, cx);
            }));
        let error = ask.error.clone().map(|error| {
            let line = div()
                .debug_selector(|| "project-ask-error".to_owned())
                .text_color(theme::danger())
                .child(error.clone());
            spoken::said("project-ask-error", line, true, error).into_any_element()
        });
        let below = error
            .into_iter()
            .chain([library::row_of(vec![create, cancel])])
            .collect();
        let dismiss = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.close_project_ask(window, cx));
        };
        let (scroll, bar) = (&ask.scroll, &ask.bar);
        let ask_box = ("project-ask", t!("project.new").into_owned());
        let ask_box = library::boxed(ask_box, 460., scroll, bar, dismiss, body, below);
        let ask_box = library::keeps_tab(ask_box, &ask.focus);
        let ask_box = ask_box.on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                this.close_project_ask(window, cx);
            }
        }));
        Some(ask_box.into_any_element())
    }

    fn open_settings_page_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_for_projects(window, cx);
    }
}

impl ProjectPane {
    #[expect(
        clippy::too_many_lines,
        reason = "the pane starts with every field of the project view"
    )]
    fn blank(
        path: PathBuf,
        shell: Arc<dyn Shell>,
        fs: Arc<dyn Fs>,
        workspace: gpui::WeakEntity<super::Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let tables = Tables::new(shell.number_style());
        pages::note_page(cx);
        Self {
            path,
            focus: cx.focus_handle(),
            project: None,
            tree: None,
            checklist_path: None,
            checklist: None,
            drafts: HashMap::new(),
            comments: HashMap::new(),
            answers: HashMap::new(),
            comment_events: Vec::new(),
            conflict: None,
            error: None,
            role_needed: false,
            unlocked: None,
            pending: false,
            setup_needed: false,
            setup_put_off: false,
            setup: ProjectPolicies::default(),
            people: members::People::default(),
            history: Vec::new(),
            history_cache: Arc::default(),
            history_read: history::Read::default(),
            history_again: None,
            history_lack: None,
            loading: true,
            shell,
            fs,
            watching: false,
            docs_watch: None,
            root_watch: None,
            data_watch: None,
            search: None,
            finding: ProjectSearch::new(cx),
            selected: None,
            picked: None,
            menu: None,
            renaming: None,
            drag_from: None,
            drag_at: None,
            dragging: false,
            drop_on: None,
            history_open: false,
            search_sub: None,
            rename_sub: None,
            group_rename_sub: None,
            workspace,
            setup_open: false,
            setup_tab: SetupTab::Details,
            setup_scroll: ScrollHandle::new(),
            setup_bar: crate::scrollbar::ScrollbarDrag::default(),
            sign_pick: None,
            sign_spectrum: Spectrum::new(0x1565C0),
            sign_hex: cx.new(|cx| TextInput::new("#RRGGBB", cx).key_stop()),
            selected_steps: HashSet::new(),
            step_anchor: None,
            step_cursor: None,
            body_scroll: ScrollHandle::new(),
            body_bar: crate::scrollbar::ScrollbarDrag::default(),
            history_scroll: ScrollHandle::new(),
            history_bar: crate::scrollbar::ScrollbarDrag::default(),

            tag_frame: frame::Frame::default(),
            tag_bar: crate::scrollbar::ScrollbarDrag::default(),
            group_drag: None,
            group_drop: None,
            group_drop_before: true,
            tree_icon_scale: 1.,
            group_bounds: Rc::new(RefCell::new(HashMap::new())),
            bar_menu: None,
            tree_sub: None,
            tree_sub_at: None,
            tree_menu_bounds: Rc::new(RefCell::new(None)),
            open_row_bounds: Rc::new(RefCell::new(None)),
            sign_row_bounds: Rc::new(RefCell::new(None)),

            notice: None,
            pending_rename: None,
            pending_scroll: None,
            pending_open: None,
            alone: false,
            remembered: None,
            alone_note: None,
            list_held: None,
            rename_starting: false,
            undos: Undos::default(),
            step_codes: HashMap::new(),
            step_texts: HashMap::new(),
            step_events: Vec::new(),
            step_menu: None,
            step_type_menu: None,
            menu_zones: Rc::default(),
            menu_subs: Vec::new(),
            menu_keys: menu_keys::PageKeys::new(cx),
            author_mode: false,
            library_box: None,
            details_frame: frame::Frame::default(),
            library_news: Vec::new(),
            news_at: None,
            box_runs: 0,
            _news: library::follow_libraries(cx),
            trial_held: None,
            step_drag: None,
            step_drag_at: None,
            step_drop: None,
            step_drop_group: None,
            explorer_sub: None,
            media_observe: None,
            explorer: None,
            preview: None,
            preview_bounds: Rc::new(RefCell::new(None)),
            presented: None,
            takes_drops: false,
            opens_settled: false,
            open_beat: false,
            tree_width: theme::scaled_px(280.),
            tree_limit: theme::scaled_px(640.),
            tree_pane_width: Rc::new(Cell::new(px(0.))),
            tree_drag: None,
            columns: vec![
                "status".into(),
                "name".into(),
                "tags".into(),
                "signed".into(),
            ],
            column_menu: None,
            column_sub: None,
            column_sort_bounds: Rc::new(RefCell::new(None)),
            column_group_bounds: Rc::new(RefCell::new(None)),
            tree_sort: "manual".into(),
            tree_sort_desc: false,
            tree_group: "folder".into(),
            column_drag: None,
            column_drop: None,
            column_moved: false,
            column_press: None,
            column_widths: HashMap::new(),
            column_user_sized: HashSet::new(),
            list_focused: false,
            tree_focused: false,
            page_focused: false,
            column_resize: None,
            resize_content: None,
            last_undo: None,
            confirm_delete: None,
            confirm_no_bin: false,
            show_all_steps: false,
            preview_again: false,
            visibility_menu: None,
            circles_open: false,
            rule_edit: None,
            tag_dialog: None,
            tables,
            saving: HashMap::new(),
            lists: lists::Lists::default(),
            project_steps: Vec::new(),
            setup_was: ProjectPolicies::default(),
            setup_numbers: [None; 2],
            other_numbers: Vec::new(),
            setup_details: ProjectDetails::default(),
            detail_inputs: None,
            signoffs: std::collections::BTreeMap::new(),
            sign_draft: None,
            sign_was: SignRules::default(),
            sign_names: Vec::new(),
            sign_colors: Vec::new(),
            sign_color_subs: Vec::new(),
            sign_escapes: Vec::new(),
            rule_frame: frame::Frame::default(),
            integrity: std::collections::BTreeMap::new(),
            integrity_token: 0,
            integrity_running: false,
            integrity_queued: false,
            integrity_scanned: false,
            docs_fingerprint: 0,
            watch_wait: false,
            reload_token: 0,
            reload_applied: 0,
            refresh_token: 0,
            gone: None,
            list_saved_at: 0,
            wording_saves: 0,
            open_token: 0,
            locked: Some(std::collections::BTreeSet::new()),
            unlock_reason: None,
            unlock_sub: None,
            skipped_hidden: None,
            missing: Vec::new(),
            checks_lost: false,
            confirm_archive: false,
            leaving: false,
            areas: Areas::new(cx),
            pressed_error: None,
            pressed_notice: None,
            clicked_row: None,
            load_error: None,
            versions: Vec::new(),
            compared: None,
            lists_unread: Vec::new(),
            watch_again: false,
            title_input: None,
            title_sub: None,
            group_menu: None,
            renaming_group: None,
            drop_before: false,
            drop_over: None,
            drag_facts: None,
            arriving: None,
            step_drop_before: true,
            rename_token: 0,
            row_bounds: Rc::new(RefCell::new(HashMap::new())),
            step_bounds: Rc::new(RefCell::new(HashMap::new())),
            step_sizes: Rc::default(),
            steps_drawn: HashMap::new(),
            steps_painted_at: Rc::default(),
            step_window: StepWindow::default(),
            judged: None,
            last_found: LastFound::default(),
            collapsed: HashSet::new(),
            tree_scroll: ScrollHandle::new(),
            tree_bar: crate::scrollbar::ScrollbarDrag::default(),
            tree_hbar: crate::scrollbar::ScrollbarDrag::default(),
            _closing: [
                cx.on_release(|pane, cx| {
                    if let Some(left) = pane.save_before_closing(cx) {
                        left.save_later(cx);
                    }
                    closing::keep_history(cx);
                    if let Some(root) = pane.trial_held.take() {
                        arke_project::release_trial(&root);
                    }
                    // For everyone else it is closed now, too.
                    pane.release_list_open(cx);
                }),
                cx.on_app_quit(|pane, cx| {
                    if let Some(left) = pane.save_before_closing(cx) {
                        left.save_now(cx);
                    }
                    closing::write_history_now(cx);
                    if let Some(path) = pane.checklist_path.take() {
                        arke_project::clear_list_open(&path, &actor(cx));
                    }
                    async {}
                }),
            ],
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_with(window, cx, IntegrityAfter::OpenOnly);
    }

    fn reload_and_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_with(window, cx, IntegrityAfter::Always);
    }

    fn reload_if_docs_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_with(window, cx, IntegrityAfter::IfChanged);
    }

    fn reload_with(&mut self, window: &mut Window, cx: &mut Context<Self>, after: IntegrityAfter) {
        self.loading = true;
        self.reload_token = self.reload_token.wrapping_add(1);
        let token = self.reload_token;
        let path = self.path.clone();
        let actor = actor(cx);
        // A tab opened on a checklist shows it once. After that, only the one that is open counts.
        // One that has the page to itself also shows once it is there again.
        let first = self.alone || self.project.is_none() && arke_project::is_list_path(&path);
        let keep_list = self
            .checklist_path
            .clone()
            .or_else(|| first.then(|| path.clone()));
        let asked_list = keep_list.clone();
        let settle_opens = !self.opens_settled;
        self.opens_settled = true;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn({
                    let path = path.clone();
                    let actor = actor.clone();
                    async move {
                        if settle_opens && let Ok(project) = arke_project::open_project(&path) {
                            arke_project::reseal_project_opens(&project.root, &actor);
                        }
                        load_pane(&path, keep_list.as_deref(), &actor)
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                if token < pane.reload_applied {
                    return;
                }
                pane.reload_applied = token;
                let mut loaded = loaded;
                // Closed, changed or saved here meanwhile: what was read is not what is open.
                let same = pane.checklist_path == asked_list
                    || (first
                        && pane.checklist_path.is_none()
                        && (pane.alone || pane.open_token == 0));
                if let Ok(loaded) = &mut loaded
                    && (!same || token <= pane.list_saved_at)
                {
                    loaded.checklist = None;
                    loaded.list_gone = false;
                    loaded.list_error = None;
                }
                if let Ok(loaded) = &mut loaded
                    && arke_project::is_slide_path(&pane.path)
                    && let Some(entry) = loaded.entry.take()
                {
                    pane.path = entry;
                }
                pane.apply_loaded(loaded, &actor, window, cx);
                match after {
                    IntegrityAfter::Always => pane.refresh_integrity(window, cx),
                    IntegrityAfter::OpenOnly if !pane.integrity_scanned => {
                        pane.refresh_integrity(window, cx);
                    }
                    IntegrityAfter::IfChanged => pane.refresh_if_docs_changed(window, cx),
                    IntegrityAfter::OpenOnly => {}
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh_if_docs_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let previous = self.docs_fingerprint;
        cx.spawn_in(window, async move |this, cx| {
            let fingerprint = cx
                .background_spawn({
                    let root = root.clone();
                    async move { arke_project::docs_fingerprint(&root) }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                if fingerprint != previous {
                    pane.refresh_integrity(window, cx);
                }
            });
        })
        .detach();
    }

    fn refresh_integrity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The page with the documents checks them.
        let of_documents = self.project.as_ref().filter(|_| !self.alone);
        let Some(root) = of_documents.map(|project| project.root.clone()) else {
            return;
        };
        if self.integrity_running {
            self.integrity_queued = true;
            return;
        }
        self.integrity_running = true;
        self.integrity_token = self.integrity_token.wrapping_add(1);
        let token = self.integrity_token;
        let show = !self.integrity_scanned;
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let job = show.then(|| crate::op_center::OpCenter::begin(cx, "op.hash", Some((name, 1))));
        cx.spawn_in(window, async move |this, cx| {
            let scanned = cx
                .background_spawn({
                    let root = root.clone();
                    let progress = job.as_ref().map(|(_, progress)| Arc::clone(progress));
                    async move {
                        let scan = arke_project::scan_documents(&root, &mut |done, total| {
                            if let Some(progress) = &progress {
                                progress.set_work(arke_platform::types::Work {
                                    done,
                                    total,
                                    in_bytes: true,
                                });
                            }
                        });
                        let mut integrity = scan.integrity;
                        fill_last_saved_by(&root, &mut integrity);
                        if let Some(progress) = progress {
                            progress.finish_work();
                        }
                        let lost = arke_project::checks_lost(&root);
                        (integrity, scan.fingerprint, scan.missing, lost)
                    }
                })
                .await;
            if let Some((job, _)) = job {
                let _ = cx.update(|_, cx| {
                    crate::op_center::OpCenter::finish(
                        cx,
                        job,
                        "op.hash",
                        &Ok::<_, String>(OpOutcome::Done),
                    );
                });
            }
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.integrity_running = false;
                if pane.integrity_token == token {
                    pane.integrity = scanned.0;
                    pane.docs_fingerprint = scanned.1;
                    pane.missing = scanned.2;
                    pane.checks_lost = scanned.3;
                    pane.integrity_scanned = true;
                    cx.notify();
                }
                if pane.integrity_queued {
                    pane.integrity_queued = false;
                    pane.refresh_integrity(window, cx);
                }
            });
        })
        .detach();
    }

    fn apply_saved_tree_layout(&mut self, cx: &mut Context<Self>) {
        let saved_widths_empty = if let Some(store) = SettingsStore::try_global(cx) {
            let settings = &store.read(cx).settings;
            if self.tree_drag.is_none() && settings.project_tree_width > 0. {
                self.tree_width = theme::scaled_px(settings.project_tree_width);
            }
            if !settings.project_tree_columns.is_empty() {
                self.columns = tree_columns(&settings.project_tree_columns);
            }
            if settings.project_tree_sort.is_empty() {
                self.tree_sort = "manual".into();
            } else {
                self.tree_sort.clone_from(&settings.project_tree_sort);
            }
            self.tree_sort_desc = settings.project_tree_sort_desc;
            if !settings.project_tree_group.is_empty() {
                self.tree_group.clone_from(&settings.project_tree_group);
            }
            // A reload can land while a column is being dragged. The saved widths are older than the
            // drag, and fitting would move the column too; letting go saves the new ones.
            if self.column_resize.is_some() {
                return;
            }
            self.column_widths = parse_column_widths(&settings.project_tree_column_widths);
            self.column_user_sized = settings
                .project_tree_sized_columns
                .iter()
                .cloned()
                .collect();
            Some(settings.project_tree_column_widths.is_empty())
        } else {
            None
        };
        if saved_widths_empty == Some(true)
            || (saved_widths_empty.is_none()
                && self.columns.iter().any(|column| column == "signed")
                && self.column_width("signed") <= 88.)
        {
            self.fit_shown_columns(cx);
        } else {
            let before = self.column_widths.clone();
            self.refit_columns_to_tree();
            if self.column_widths != before {
                self.save_tree_layout(cx);
            }
        }
    }

    fn apply_loaded(
        &mut self,
        loaded: Result<Loaded, arke_project::Error>,
        actor: &Actor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading = false;
        match loaded {
            Ok(loaded) => {
                let member = loaded.project.state.member(&actor.account);
                let library = loaded.project.state.library.is_some();
                self.role_needed = member.is_none() && !library;
                if library {
                    self.keep_trial(loaded.project.root.clone());
                }
                if let Some(error) = &loaded.read_only {
                    self.error = Some(error_text(error));
                }
                self.pending = member.is_some_and(|m| m.status != MemberStatus::Approved);
                let tags = |state: &arke_project::ProjectState| {
                    (state.tags.clone(), state.file_tags.clone())
                };
                let found_again = self.lists.set(loaded.lists)
                    || self.tree != loaded.tree
                    || self.project.as_ref().map(|held| tags(&held.state))
                        != Some(tags(&loaded.project.state))
                    || self.skipped_hidden != Some(loaded.project.state.policies.hide_skipped);
                self.tree = loaded.tree;
                self.signoffs = loaded.signoffs;
                self.load_error = None;
                self.apply_locked(loaded.locked);
                self.say_results_unread(loaded.results_error.as_ref());
                self.say_lists_unread(loaded.lists_unread);
                self.say_second_versions(&loaded.second_records);
                self.project_steps = loaded.steps;
                self.apply_saved_tree_layout(cx);
                let hide = loaded.project.state.policies.hide_skipped;
                if self.skipped_hidden != Some(hide) {
                    self.skipped_hidden = Some(hide);
                    self.show_all(!hide);
                }
                self.preview_loaded(found_again, window, cx);

                // Ticks not saved yet stay while the settings are open.
                if !self.settings_showing() {
                    self.setup = loaded.project.state.policies.clone();
                    self.setup_was = self.setup.clone();
                    self.setup_numbers = [loaded.project.state.numbers; 2];
                    self.setup_details = loaded.project.state.details.clone();
                }
                self.setup_needed =
                    !self.setup_put_off && wants_setup(&loaded.project.state, &actor.account);
                self.clear_leftovers(&loaded.project.root, actor);
                self.take_project(loaded.project, cx);
                self.sync_numbers();
                self.read_history(cx);
                self.guard_library(window, cx);
                if loaded.list_gone {
                    self.open_list_gone(window, cx);
                } else {
                    self.gone = None;
                    if let Some(error) = &loaded.list_error {
                        self.say_unread(error_text(error));
                    }
                }
                if let Some((path, list)) = loaded.checklist {
                    if self.checklist_path.as_ref() == Some(&path)
                        && self.same_checklist_fields(&list)
                    {
                        self.refresh_open_checklist(list, cx);
                    } else {
                        self.show_checklist(path, list, window, cx);
                    }
                }
                if found_again && self.is_searching(cx) {
                    self.run_search(cx);
                }
                if let Some(path) = self.pending_scroll.clone() {
                    self.reveal_tree_path(&path);
                    self.scroll_tree_to(&path);
                }
                if let Some(path) = self.pending_rename.take() {
                    if self.out_of_sight(&path) {
                        self.show_all(true);
                    }
                    self.start_rename(path, window, cx);
                }
                self.open_pending_checklist(window, cx);
                if self.checklist_path.is_some() {
                    self.keep_list_open(cx);
                }
                self.follow_project_folders(window, cx);
                if !self.alone {
                    self.look_for_updates(cx);
                }
                // A signed or archived checklist has no fields: the keyboard goes to the project.
                let closed = self.archived().is_some() || self.list_locked();
                if closed && self.focused_field(window, cx).is_some() {
                    window.focus(&self.focus, cx);
                }
            }
            Err(error) => self.load_error = Some(error_text(&error)),
        }
        if let Some(workspace) = self.workspace.upgrade() {
            workspace.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Has what was left of saves that were cut short deleted as the project at `root` is opened.
    fn clear_leftovers(&self, root: &Path, actor: &Actor) {
        if self.project.as_ref().is_some_and(|held| held.root == root) {
            return;
        }
        let (root, who) = (root.to_path_buf(), actor.clone());
        crate::explorer::spawn_thread("project-leftovers", move || {
            if let Ok(gone @ 1..) = arke_project::clear_leftovers(&root, &who) {
                log::info!(
                    "{}: {gone} left of saves that were cut short",
                    root.display()
                );
            }
        });
    }

    /// Takes over which checklists are locked, or says why nobody knows, for as long as it is so.
    fn apply_locked(
        &mut self,
        locked: Result<std::collections::BTreeSet<String>, arke_project::Error>,
    ) {
        self.locked = match locked {
            Ok(locked) => Some(locked),
            Err(error) => {
                self.add_load_error(&t!("project.signs_unread", why = error_text(&error)));
                None
            }
        };
    }

    /// Says why the results that signed checklists keep cannot be read, for as long as it is so.
    fn say_results_unread(&mut self, error: Option<&arke_project::Error>) {
        let Some(error) = error else {
            return;
        };
        self.add_load_error(&t!("project.results_unread", why = error_text(error)));
    }

    /// Names the checklists that cannot be read, for as long as it is so.
    fn say_lists_unread(&mut self, unread: Vec<PathBuf>) {
        if !unread.is_empty() {
            let names: Vec<String> = unread.iter().map(|path| item_name(path)).collect();
            self.add_load_error(&t!("project.lists_unread", names = names.join(", ")));
        }
        self.lists_unread = unread;
    }

    fn add_load_error(&mut self, said: &str) {
        let before = self.load_error.take();
        let before = before.map(|before| format!("{before}\n"));
        self.load_error = Some(before.unwrap_or_default() + said);
    }

    /// Presents the selected file again after a load. A checklist is read again if the project was
    /// `listed_anew`: what it shows depends on the others.
    fn preview_loaded(&mut self, listed_anew: bool, window: &Window, cx: &mut Context<Self>) {
        let selected_file = self.selected.as_ref().is_some_and(|path| {
            self.tree
                .as_ref()
                .and_then(|tree| Self::find_item(tree, path))
                .is_some_and(|item| !item.is_dir)
        });
        self.preview_again |= listed_anew;
        if selected_file
            && let (Some(path), Some(explorer), Some((_, width))) = (
                self.selected.clone(),
                self.explorer.clone(),
                self.presented.clone(),
            )
        {
            let screen = (window.viewport_size(), window.scale_factor());
            let again =
                std::mem::take(&mut self.preview_again) && arke_project::is_list_path(&path);
            self.tell_preview();
            explorer.update(cx, |explorer, cx| {
                explorer.present_project_file(&path, width, screen, again, cx);
            });
        } else if !selected_file {
            self.presented = None;
        }
    }

    /// The open checklist was moved or deleted elsewhere: follows it, or closes it and says so.
    fn open_list_gone(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(path) = self.checklist_path.clone() else {
            if self.alone {
                self.list_gone_error(&self.path.clone());
            }
            return;
        };
        let id = self.checklist.as_ref().map(|list| list.id.clone());
        let moved = self
            .lists
            .iter()
            .find(|(_, list)| Some(&list.id) == id.as_ref())
            .map(|(path, _)| path.clone());
        if let Some(next) = moved {
            self.gone = None;
            self.follow_moved(&path, &next, cx);
            return;
        }
        // A program that keeps folders the same on several computers has it back in a moment.
        if self.gone.as_ref() != Some(&(path.clone(), true)) {
            self.look_again(path, window, cx);
            return;
        }
        self.gone = None;
        // There is no file left to save into, unless it is back later.
        if let Some(left) = self.save_before_closing(cx) {
            left.save_later(cx);
        }
        self.checklist = None;
        self.close_checklist(cx);
        self.list_gone_error(&path);
    }

    /// Looks once more in a moment whether the file of the open checklist is there.
    fn look_again(&mut self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        if self.gone.as_ref().is_some_and(|(gone, _)| *gone == path) {
            return;
        }
        self.gone = Some((path.clone(), false));
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(BACK_IN).await;
            let _ = this.update_in(cx, |pane, window, cx| {
                if let Some((gone, is_sure)) = &mut pane.gone
                    && *gone == path
                {
                    *is_sure = true;
                    pane.reload(window, cx);
                }
            });
        })
        .detach();
    }

    fn list_gone_error(&mut self, path: &Path) {
        self.say_unread(t!("project.list_gone", name = item_name(path)).into_owned());
    }

    /// Says why the checklist can't be shown. A page with nothing else keeps saying it.
    fn say_unread(&mut self, why: String) {
        if self.alone && self.checklist.is_none() {
            self.alone_note = Some(why);
        } else {
            self.error = Some(why);
        }
    }

    /// Something in `dir` changed. Documents are looked at again, and new ones taken in. Anything
    /// else in the project's folder is what Slide keeps about it, here or at another user's: that
    /// is only read, since writing there would be the next change, and so on for ever.
    fn folder_changed(&mut self, dir: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        if arke_core::path::is_within(dir, &arke_project::docs_dir(&root)) {
            self.after_listing_change(window, cx);
        } else if arke_core::path::is_within(dir, &root) {
            self.reload_if_docs_changed(window, cx);
        }
    }

    /// Follows files that land in the project documents, including copies the explorer made
    /// into `.slide-docs` (the covered list watches the project root, not that folder).
    fn follow_project_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.watching {
            return;
        }
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        self.watching = true;
        let read = self.tree.clone();
        let docs = arke_project::docs_dir(&root);
        let fs = Arc::clone(&self.fs);
        let (wake, changes) = flume::unbounded::<WatchEvent>();
        let (data_wake, data_changes) = flume::unbounded();
        let (ready_tx, ready_rx) = flume::bounded(1);
        let docs_root = root.clone();
        crate::explorer::spawn_thread("project-watch", move || {
            let data_watch = watch_project_data(&*fs, docs_root.clone(), data_wake);
            let docs_wake = wake.clone();
            let docs_filter = docs_root.clone();
            let (late_root, late_wake) = (docs_root.clone(), wake.clone());
            let docs_watch = fs.watch_tree(
                &docs,
                Box::new(move |event| {
                    if watch_matters(&docs_filter, &event) {
                        let _ = docs_wake.send(event);
                    }
                }),
            );
            let root_filter = docs_root;
            let root_watch = fs.watch(
                &root,
                Box::new(move |event| {
                    if watch_matters(&root_filter, &event) {
                        let _ = wake.send(event);
                    }
                }),
            );
            let _ = ready_tx.send((docs_watch.ok(), root_watch.ok(), data_watch));
            // What came after the tree was read, but before anything followed the folder.
            if read != arke_project::list_tree(&late_root).ok() {
                let _ = late_wake.send(WatchEvent::Rescan);
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while data_changes.recv_async().await.is_ok() {
                cx.background_executor().timer(COPY_WAIT).await;
                let _ = data_changes.drain().count();
                // Only read: writing there would be the next change.
                let _ = this.update_in(cx, |pane, window, cx| {
                    pane.reload_if_docs_changed(window, cx);
                });
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(started) = ready_rx.recv_async().await {
                let _ = this.update(cx, |pane, _| {
                    pane.docs_watch = started.0;
                    pane.root_watch = started.1;
                    pane.data_watch = started.2;
                });
            }
            while changes.recv_async().await.is_ok() {
                // What is being copied is looked at once it is there, if that does not take long.
                for _ in 0..COPY_WAITS {
                    cx.background_executor().timer(COPY_WAIT).await;
                    if changes.drain().count() == 0 {
                        break;
                    }
                }
                let _ = this.update_in(cx, |pane, window, cx| {
                    pane.schedule_listing_refresh(window, cx);
                });
            }
        })
        .detach();
    }

    fn schedule_listing_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.watch_wait {
            self.watch_again = true;
            return;
        }
        self.watch_wait = true;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.watch_wait = false;
                pane.after_listing_change(window, cx);
                if pane.watch_again {
                    pane.watch_again = false;
                    pane.schedule_listing_refresh(window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn after_listing_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let who = actor(cx);
        let arriving = self.arriving.clone();
        cx.spawn_in(window, async move |this, cx| {
            let adopted = cx
                .background_spawn({
                    let root = root.clone();
                    async move {
                        // A checklist that cannot be taken up keeps nothing else back.
                        let adopted = arke_project::adopt_dropped_lists(&root);
                        arke_project::stamp_new_files(&root, &who);
                        let placed = arriving.map(|new| {
                            arke_project::place_arrived(
                                &root,
                                &new.dest,
                                &new.names,
                                new.before.as_deref(),
                                &who,
                            )
                            .map(|placed| (new.dest, placed))
                        });
                        let placed = placed.unwrap_or_else(|| Ok(Default::default()))?;
                        Ok::<_, arke_project::Error>((placed, adopted.err()))
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                match adopted {
                    Ok(((dest, placed), failed)) => {
                        if let Some(error) = failed {
                            pane.error = Some(error_text(&error));
                        }
                        if let Some(new) = pane.arriving.as_mut().filter(|new| new.dest == dest) {
                            new.names.retain(|name| !placed.contains(name));
                            if new.names.is_empty() {
                                pane.arriving = None;
                            }
                        }
                    }
                    Err(error) => pane.error = Some(error_text(&error)),
                }
                pane.reload_and_check(window, cx);
            });
        })
        .detach();
    }

    fn keep_list_open(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        let who = actor(cx);
        cx.spawn(async move |this, cx| {
            let marked = cx
                .background_spawn({
                    let path = path.clone();
                    let who = who.clone();
                    async move { arke_project::mark_list_open(&path, &who) }
                })
                .await;
            let _ = marked;
            let already = this
                .update(cx, |pane, _| {
                    if pane.open_beat {
                        true
                    } else {
                        pane.open_beat = true;
                        false
                    }
                })
                .unwrap_or(true);
            if already {
                return;
            }
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                let still = this
                    .update(cx, |pane, cx| {
                        pane.checklist_path
                            .as_ref()
                            .map(|path| (path.clone(), actor(cx)))
                    })
                    .ok()
                    .flatten();
                let Some((path, who)) = still else {
                    let _ = this.update(cx, |pane, _| pane.open_beat = false);
                    break;
                };
                let _ = cx
                    .background_spawn(async move { arke_project::mark_list_open(&path, &who) })
                    .await;
            }
        })
        .detach();
    }

    fn open_checklist(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.open_token = self.open_token.wrapping_add(1);
        let token = self.open_token;
        let path = path.to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn({
                    let path = path.clone();
                    async move { library::read_list(&path).map(|list| (path, list)) }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| match loaded {
                _ if pane.open_token != token => {}
                Ok((path, list)) => {
                    pane.show_checklist(path, list, window, cx);
                    // Opened from the tree, the keys are for its steps now.
                    if pane.in_tree(window) {
                        window.focus(&pane.focus, cx);
                    }
                    cx.notify();
                }
                Err(error) => {
                    pane.error = Some(error_text(&error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one checklist: its drafts, its fields and what saves them"
    )]
    fn show_checklist(
        &mut self,
        path: PathBuf,
        mut list: Checklist,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An edit gives the checklist as it is on disk, where a library keeps no answers.
        if self.is_library() {
            arke_project::show_trial(&path, &mut list);
        }
        let same_list = self.checklist_path.as_ref() == Some(&path);
        if !same_list {
            if !self.cell_is_done(window, cx) {
                return;
            }
            self.save_before_leaving(cx);
            self.tables.leave();
            self.undos.leave();
            self.saving.clear();
            self.rule_edit = None;
            self.unlock_reason = None;
            self.selected_steps.clear();
            self.step_anchor = None;
            self.step_cursor = None;
            self.areas.forget_steps();
            self.areas.on_steps = false;
        }
        let field = self.focused_field(window, cx).filter(|_| same_list);
        let mut held = self.hold_checklist_edits(&path, cx);
        if let Some(was) = self.checklist.as_ref().filter(|_| same_list) {
            for step in list.groups.iter().flat_map(|group| &group.steps) {
                // One that clashes keeps its older revision, so that saving it says so.
                if let (Some(draft), Some(was)) =
                    (held.drafts.get_mut(&step.id), was.step(&step.id))
                    && !draft.follow(&was.answer, &step.answer)
                {
                    draft.revision = step.answer.revision;
                }
            }
        }
        self.drafts.clear();
        self.comments.clear();
        self.answers.clear();
        self.comment_events.clear();
        self.step_codes.clear();
        self.step_texts.clear();
        self.step_events.clear();
        self.forget_drawn_steps();
        self.notice = None;
        for group in &list.groups {
            for step in &group.steps {
                let kept = held.drafts.get(&step.id).filter(|draft| {
                    step.answer_type.takes(draft.value.as_ref())
                        && (draft.value != step.answer.value
                            || draft.comment != step.answer.comment
                            || draft.complete != step.answer.complete)
                });
                let draft = kept.cloned().unwrap_or_else(|| StepDraft::of(&step.answer));
                let comment = draft.comment.clone();
                let answer_value = draft.value.clone();
                self.drafts.insert(step.id.clone(), draft);
                let step_id = step.id.clone();
                let input = cx.new(|cx| {
                    let mut input = TextInput::new(t!("project.comment").to_string(), cx)
                        .key_stop()
                        .multiline();
                    input.set_text(comment, cx);
                    input
                });
                let sub = cx.subscribe(&input, {
                    let step_id = step_id.clone();
                    move |pane, input, event, cx| {
                        pane.take_comment(&step_id, &input, cx);
                        if matches!(event, InputEvent::Confirm) {
                            pane.save_step(&step_id, cx);
                        }
                    }
                });
                let handle = input.read(cx).focus_handle(cx);
                let blur = cx.on_blur(&handle, window, move |pane, _, cx| {
                    pane.save_step(&step_id, cx);
                });
                self.comment_events.push(sub);
                self.comment_events.push(blur);
                self.comments.insert(step.id.clone(), input);
                if step.answer_type == AnswerType::Text {
                    let answer = match &answer_value {
                        Some(AnswerValue::Text(text)) => text.clone(),
                        _ => String::new(),
                    };
                    let answer_input = cx.new(|cx| {
                        let mut input = TextInput::new(t!("project.text_answer").to_string(), cx)
                            .key_stop()
                            .multiline();
                        input.set_text(answer, cx);
                        input
                    });
                    let answer_id = step.id.clone();
                    let answer_sub = cx.subscribe(&answer_input, {
                        let answer_id = answer_id.clone();
                        move |pane, input, event, cx| {
                            pane.take_answer(&answer_id, &input, cx);
                            if matches!(event, InputEvent::Confirm) {
                                pane.save_step(&answer_id, cx);
                            }
                        }
                    });
                    let answer_handle = answer_input.read(cx).focus_handle(cx);
                    let answer_blur = cx.on_blur(&answer_handle, window, move |pane, _, cx| {
                        pane.save_step(&answer_id, cx);
                    });
                    self.comment_events.push(answer_sub);
                    self.comment_events.push(answer_blur);
                    self.answers.insert(step.id.clone(), answer_input);
                }
                self.bind_step_def(step, window, cx);
            }
        }
        if self.checklist_path.as_ref() != Some(&path) {
            self.author_mode = false;
            self.history_open = false;
        }
        self.selected = Some(path.clone());
        self.checklist_path = Some(path.clone());
        self.alone_note = None;
        self.hold_list_open(cx);
        self.checklist = Some(list.clone());
        self.show_jobs();
        self.bind_title(&path, &list, window, cx);
        self.restore_checklist_edits(held, &list, window, cx);
        if let Some(field) = field {
            self.refocus_field(&field, window, cx);
        }
        self.conflict = None;
        self.keep_list_open(cx);
        self.refresh_lists(cx);
    }

    fn hold_checklist_edits(&mut self, path: &Path, cx: &mut Context<Self>) -> HeldChecklistEdits {
        if self.checklist_path.as_deref() != Some(path) {
            return HeldChecklistEdits {
                drafts: HashMap::new(),
                title: None,
                codes: HashMap::new(),
                texts: HashMap::new(),
            };
        }
        self.pull_comments(cx);
        // Only what this person changed. An untouched field may be older than what is on disk by
        // now, and putting it back would undo someone else's edit.
        let step = |id: &str| self.checklist.as_ref().and_then(|list| list.step(id));
        HeldChecklistEdits {
            drafts: self
                .drafts
                .iter()
                .filter(|(id, draft)| step(id).is_some_and(|step| draft.differs(&step.answer)))
                .map(|(id, draft)| (id.clone(), draft.clone()))
                .collect(),
            title: self
                .title_input
                .as_ref()
                .map(|input| input.read(cx).text().to_owned())
                .filter(|title| {
                    self.checklist
                        .as_ref()
                        .is_some_and(|list| !same_text(title, &shown_title(path, list)))
                }),
            codes: self
                .step_codes
                .iter()
                .map(|(id, input)| (id.clone(), input.read(cx).text().to_owned()))
                .filter(|(id, code)| step(id).is_some_and(|step| !same_text(code, &step.code)))
                .collect(),
            texts: self
                .step_texts
                .iter()
                .map(|(id, input)| (id.clone(), input.read(cx).text().to_owned()))
                .filter(|(id, text)| step(id).is_some_and(|step| *text != step.text))
                .collect(),
        }
    }

    fn restore_checklist_edits(
        &mut self,
        held: HeldChecklistEdits,
        list: &Checklist,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(title) = held.title
            && let Some(input) = self.title_input.clone()
            && input.read(cx).text() != title
        {
            input.update(cx, |input, cx| input.set_text(title, cx));
            self.save_title(cx);
        }
        let mut defs_changed = Vec::new();
        for (id, text) in held.texts {
            if let Some(input) = self.step_texts.get(&id).cloned()
                && input.read(cx).text() != text
            {
                input.update(cx, |input, cx| input.set_text(text, cx));
                defs_changed.push(id);
            }
        }
        for (id, code) in held.codes {
            if let Some(input) = self.step_codes.get(&id).cloned()
                && input.read(cx).text() != code
            {
                input.update(cx, |input, cx| input.set_text(code, cx));
                if !defs_changed.iter().any(|kept| kept == &id) {
                    defs_changed.push(id);
                }
            }
        }
        for id in defs_changed {
            self.save_step_def(&id, window, cx);
        }
        for id in held.drafts.keys() {
            if self.drafts.get(id).is_some_and(|draft| {
                list.step(id).is_some_and(|step| {
                    draft.value != step.answer.value
                        || draft.comment != step.answer.comment
                        || draft.complete != step.answer.complete
                })
            }) {
                self.save_step(id, cx);
            }
        }
    }

    fn bind_title(
        &mut self,
        path: &Path,
        list: &Checklist,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = shown_title(path, list);
        let input = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.title").to_string(), cx).key_stop();
            input.set_text(shown, cx);
            input
        });
        let sub = cx.subscribe(&input, |pane, _, event, cx| {
            if matches!(event, InputEvent::Confirm) {
                pane.save_title(cx);
            }
        });
        let handle = input.read(cx).focus_handle(cx);
        let blur = cx.on_blur(&handle, window, |pane, _, cx| {
            pane.save_title(cx);
        });
        self.title_sub = Some(sub);
        self.comment_events.push(blur);
        self.title_input = Some(input);
    }

    fn save_title(&mut self, cx: &mut Context<Self>) {
        if !self.may_in_list(ChecklistRight::EditSteps, cx) {
            return;
        }
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        let Some(input) = self.title_input.clone() else {
            return;
        };
        let title = input.read(cx).text().trim().to_owned();
        if self
            .checklist
            .as_ref()
            .is_some_and(|list| same_text(&title, &shown_title(&path, list)))
        {
            return;
        }
        let who = actor(cx);
        let saving = self.begin_change();
        cx.spawn(async move |this, cx| {
            let (saved, change) = cx
                .background_spawn({
                    let path = path.clone();
                    let title = title.clone();
                    async move {
                        arke_project::recorded(&path, || {
                            arke_project::set_checklist_title(&path, &title, &who)
                        })
                    }
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                match saved {
                    Ok(()) => {
                        if pane.checklist_path.as_ref() == Some(&path)
                            && let Some(list) = pane.checklist.as_mut()
                        {
                            list.title = title;
                            pane.list_saved_at = pane.reload_token;
                        }
                    }
                    Err(error) => pane.error = Some(error_text(&error)),
                }
                pane.end_change(saving.as_ref(), change, ChecklistRight::EditSteps);
                cx.notify();
            });
        })
        .detach();
    }

    fn bind_step_def(
        &mut self,
        step: &arke_project::Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let code = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.step_code").to_string(), cx).key_stop();
            input.set_text(step.code.clone(), cx);
            input
        });
        let text = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.step_text").to_string(), cx)
                .key_stop()
                .multiline();
            input.set_text(step.text.clone(), cx);
            input
        });
        let code_id = step.id.clone();
        let text_id = step.id.clone();
        let code_sub = cx.subscribe_in(&code, window, {
            let code_id = code_id.clone();
            move |pane, _, event, window, cx| {
                if matches!(event, InputEvent::Confirm) {
                    pane.save_step_def(&code_id, window, cx);
                }
            }
        });
        let text_sub = cx.subscribe_in(&text, window, {
            let text_id = text_id.clone();
            move |pane, _, event, window, cx| {
                if matches!(event, InputEvent::Confirm) {
                    pane.save_step_def(&text_id, window, cx);
                }
            }
        });
        let code_handle = code.read(cx).focus_handle(cx);
        let text_handle = text.read(cx).focus_handle(cx);
        let code_blur = cx.on_blur(&code_handle, window, move |pane, window, cx| {
            pane.save_step_def(&code_id, window, cx);
        });
        let text_blur = cx.on_blur(&text_handle, window, move |pane, window, cx| {
            pane.save_step_def(&text_id, window, cx);
        });
        self.step_events.push(code_sub);
        self.step_events.push(text_sub);
        self.step_events.push(code_blur);
        self.step_events.push(text_blur);
        self.step_codes.insert(step.id.clone(), code);
        self.step_texts.insert(step.id.clone(), text);
    }

    /// Counts this page among those that show the open checklist.
    fn hold_list_open(&mut self, cx: &App) {
        if self.list_held != self.checklist_path {
            self.release_list_open(cx);
            if let Some(path) = &self.checklist_path {
                arke_project::hold_list(path);
            }
            self.list_held.clone_from(&self.checklist_path);
        }
    }

    /// This page shows its checklist no more. For everyone else it is closed with the last page
    /// that does.
    fn release_list_open(&mut self, cx: &App) {
        let Some(path) = self.list_held.take() else {
            return;
        };
        arke_project::release_list(&path);
        let who = actor(cx);
        crate::explorer::spawn_thread("project-list-close", move || {
            if !arke_project::list_held(&path) {
                arke_project::clear_list_open(&path, &who);
            }
        });
    }

    /// The open checklist still has the same steps and answer types, so its fields can stay.
    fn same_checklist_fields(&self, list: &Checklist) -> bool {
        let Some(current) = self.checklist.as_ref() else {
            return false;
        };
        if self.title_input.is_none() {
            return false;
        }
        let shape = |list: &Checklist| {
            list.groups
                .iter()
                .flat_map(|group| {
                    group
                        .steps
                        .iter()
                        .map(|step| (step.id.clone(), step.answer_type))
                })
                .collect::<Vec<_>>()
        };
        let held = shape(current);
        held == shape(list)
            && held.iter().all(|(id, kind)| {
                self.step_codes.contains_key(id)
                    && self.step_texts.contains_key(id)
                    && self.comments.contains_key(id)
                    && (*kind != AnswerType::Text || self.answers.contains_key(id))
            })
    }

    /// Whether the open checklist is already newer than `list`, which a save made here returned:
    /// saves made at the same time can come back in another order.
    fn holds_newer(&self, list: &Checklist) -> bool {
        self.checklist
            .as_ref()
            .is_some_and(|held| held.id == list.id && held.revision > list.revision)
    }

    /// Takes a fresh copy of the open checklist. A field nobody edited here follows it, so that the
    /// fields and the checklist differ only where this person has something unsaved; that stays.
    fn refresh_open_checklist(&mut self, mut list: Checklist, cx: &mut Context<Self>) {
        if let Some(path) = self.checklist_path.as_ref().filter(|_| self.is_library()) {
            arke_project::show_trial(path, &mut list);
        }
        self.pull_comments(cx);
        let previous = self.checklist.take();
        if let (Some(path), Some(was), Some(input)) =
            (&self.checklist_path, &previous, &self.title_input)
        {
            follow_input(
                input,
                &shown_title(path, was),
                &shown_title(path, &list),
                cx,
            );
        }
        let mut clash = false;
        for step in list.groups.iter().flat_map(|group| &group.steps) {
            let Some(was) = previous.as_ref().and_then(|held| held.step(&step.id)) else {
                continue;
            };
            if let Some(input) = self.step_codes.get(&step.id) {
                follow_input(input, &was.code, &step.code, cx);
            }
            if let Some(input) = self.step_texts.get(&step.id) {
                follow_input(input, &was.text, &step.text, cx);
            }
            let Some(draft) = self.drafts.get_mut(&step.id) else {
                continue;
            };
            // With the revision known here, the change came from this save and is no clash.
            let theirs = draft.revision != step.answer.revision;
            clash |= draft.follow(&was.answer, &step.answer) && theirs;
            draft.revision = step.answer.revision;
            if let Some(input) = self.comments.get(&step.id) {
                follow_input(input, &was.answer.comment, &step.answer.comment, cx);
            }
            if let Some(input) = self.answers.get(&step.id) {
                follow_input(
                    input,
                    written_answer(&was.answer),
                    written_answer(&step.answer),
                    cx,
                );
            }
        }
        if clash {
            self.conflict = Some(t!("project.conflict").to_string());
        } else if self.conflict.is_some() {
            // Once nothing here differs from what is saved, there is nothing left to decide on.
            let steps = list.groups.iter().flat_map(|group| &group.steps);
            let mut drafts = steps.filter_map(|step| Some((self.drafts.get(&step.id)?, step)));
            if !drafts.any(|(draft, step)| draft.differs(&step.answer)) {
                self.conflict = None;
            }
        }
        self.checklist = Some(list);
        self.show_jobs();
    }

    /// What is typed or ticked in the open checklist and not saved yet.
    fn unsaved(&mut self, cx: &App) -> Option<Unsaved> {
        self.settle_cell(cx);
        self.pull_comments(cx);
        let running = self.tables.give_running();
        let tables = self.tables.take_jobs();
        let path = self.checklist_path.clone()?;
        let list = self.checklist.as_ref()?;
        let steps = || list.groups.iter().flat_map(|group| &group.steps);
        let answers: Vec<_> = steps()
            .filter_map(|step| {
                let draft = self.drafts.get(&step.id)?;
                draft
                    .differs(&step.answer)
                    .then(|| (draft.patch(step.id.clone()), step.answer.clone()))
            })
            .collect();
        let mut wording = Vec::new();
        let mut title = None;
        let mut group = None;
        if self.in_author_mode() {
            group = new_group_title(list, self.renaming_group.take(), cx);
            for step in steps() {
                let (Some(code), Some(text)) =
                    (self.step_codes.get(&step.id), self.step_texts.get(&step.id))
                else {
                    continue;
                };
                let (code, text) = (code.read(cx).text(), text.read(cx).text());
                if !step.answer.complete && (!same_text(code, &step.code) || text != step.text) {
                    wording.push((
                        step.id.clone(),
                        code.to_owned(),
                        text.to_owned(),
                        step.answer_type,
                    ));
                }
            }
            title = self
                .title_input
                .as_ref()
                .map(|input| input.read(cx).text().to_owned())
                .filter(|title| !same_text(title, &shown_title(&path, list)));
        }
        let any = !answers.is_empty() || !wording.is_empty() || !tables.is_empty();
        (any || running.is_some() || title.is_some() || group.is_some()).then(|| Unsaved {
            path,
            who: actor(cx),
            answers,
            running,
            tables,
            wording,
            title,
            group,
        })
    }

    /// Puts changes of tables that could not be written yet back in line and tries them again, if
    /// their checklist is still the open one.
    fn keep_refused(&mut self, refused: Vec<tables::Job>, cx: &mut Context<Self>) {
        let (Some(first), Some(list), Some(path)) =
            (refused.first(), &self.checklist, &self.checklist_path)
        else {
            return;
        };
        if first.is_for(&list.id) {
            self.tables.put_back(refused);
            // It may have been moved since.
            self.tables.follow_moved(path);
            self.retry_jobs(cx);
        }
    }

    /// Saves what the checklist being left still holds, off the UI thread.
    fn save_before_leaving(&mut self, cx: &mut Context<Self>) {
        let Some(mut unsaved) = self.unsaved(cx) else {
            return;
        };
        let left = unsaved.path.clone();
        let saving = self.begin_change();
        cx.spawn(async move |this, cx| {
            let (change, mut why, mut unsaved) = cx
                .background_spawn(async move {
                    let mut why = closing::Why::default();
                    unsaved.save_waiting_tables(&mut why);
                    let path = unsaved.path.clone();
                    let others = || unsaved.save_waiting_others(&mut why);
                    let ((), change) = arke_project::recorded(&path, others);
                    (change, why, unsaved)
                })
                .await;
            let _ = this.update(cx, |pane, _| {
                pane.end_change(saving.as_ref(), entered(change), ChecklistRight::EditSteps);
            });
            // Nobody sees them any more to make them again.
            for _ in 0..LEFT_TRIES {
                if !why.waits() {
                    break;
                }
                cx.background_executor().timer(tables::RETRY).await;
                (why, unsaved) = cx
                    .background_spawn(async move {
                        unsaved.save_what_waits(&mut why);
                        (why, unsaved)
                    })
                    .await;
            }
            if let Some(why) = why.told() {
                let _ = this.update(cx, |pane, cx| {
                    // Another checklist is open by now: say which one it is about.
                    pane.error = Some(format!("{}: {why}", item_name(&left)));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The checklist field that has the keyboard.
    fn focused_field(&self, window: &Window, cx: &App) -> Option<ListField> {
        let focused =
            |input: &Entity<TextInput>| input.read(cx).focus_handle(cx).is_focused(window);
        if self.title_input.as_ref().is_some_and(focused) {
            return Some(ListField::Title);
        }
        let find = |fields: &HashMap<String, Entity<TextInput>>| {
            fields
                .iter()
                .find(|(_, input)| focused(input))
                .map(|(id, _)| id.clone())
        };
        find(&self.comments)
            .map(ListField::Comment)
            .or_else(|| find(&self.answers).map(ListField::Answer))
            .or_else(|| find(&self.step_codes).map(ListField::Code))
            .or_else(|| find(&self.step_texts).map(ListField::Text))
    }

    /// Takes the keyboard from a field that is not drawn any more: its step is not the selected one
    /// now, or it is complete, hidden, or not to be changed.
    fn leave_undrawn_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.focused_field(window, cx) else {
            return;
        };
        let (id, may) = match &field {
            ListField::Title => {
                let may = self.may_author(ChecklistRight::EditSteps, cx);
                if !may || self.steps_covered(cx) {
                    window.focus(&self.focus, cx);
                }
                return;
            }
            ListField::Comment(id) | ListField::Answer(id) => {
                let open = self.selected_steps.len() == 1 && self.selected_steps.contains(id);
                let answers = !self.authoring(cx) || self.is_library();
                (
                    id,
                    open && answers && self.may_in_list(ChecklistRight::Answer, cx),
                )
            }
            ListField::Code(id) | ListField::Text(id) => {
                (id, self.may_author(ChecklistRight::EditSteps, cx))
            }
        };
        let done = self.drafts.get(id).is_some_and(|draft| draft.complete);
        let shown = self.show_all_steps || self.judged().shows_step(id);
        if !may || done || !shown || self.steps_covered(cx) {
            window.focus(&self.focus, cx);
        }
    }

    /// Gives the keyboard back to a field that was drawn anew, or to the project if it is gone.
    fn refocus_field(&self, field: &ListField, window: &mut Window, cx: &mut Context<Self>) {
        let input = match field {
            ListField::Title => self.title_input.as_ref(),
            ListField::Comment(id) => self.comments.get(id),
            ListField::Answer(id) => self.answers.get(id),
            ListField::Code(id) => self.step_codes.get(id),
            ListField::Text(id) => self.step_texts.get(id),
        };
        let handle = input.map_or_else(
            || self.focus.clone(),
            |input| input.read(cx).focus_handle(cx),
        );
        window.focus(&handle, cx);
    }

    fn take_comment(&mut self, step_id: &str, input: &Entity<TextInput>, cx: &App) {
        let text = input.read(cx).text().to_owned();
        if let Some(draft) = self.drafts.get_mut(step_id) {
            draft.comment = text;
        }
    }

    fn take_answer(&mut self, step_id: &str, input: &Entity<TextInput>, cx: &App) {
        let text = input.read(cx).text().to_owned();
        if let Some(draft) = self.drafts.get_mut(step_id) {
            // A field nobody has typed in is no answer: saving it would change the file.
            if text.is_empty() && draft.value.is_none() {
                return;
            }
            draft.value = Some(AnswerValue::Text(text));
        }
    }

    fn pull_comments(&mut self, cx: &App) {
        let Some(list) = self.checklist.clone() else {
            return;
        };
        let pulls: Vec<(String, Entity<TextInput>)> = list
            .groups
            .iter()
            .flat_map(|group| group.steps.iter())
            .filter_map(|step| {
                self.comments
                    .get(&step.id)
                    .cloned()
                    .map(|input| (step.id.clone(), input))
            })
            .collect();
        for (id, input) in pulls {
            self.take_comment(&id, &input, cx);
        }
        let answers: Vec<(String, Entity<TextInput>)> = list
            .groups
            .iter()
            .flat_map(|group| group.steps.iter())
            .filter_map(|step| {
                self.answers
                    .get(&step.id)
                    .cloned()
                    .map(|input| (step.id.clone(), input))
            })
            .collect();
        for (id, input) in answers {
            self.take_answer(&id, &input, cx);
        }
    }

    /// A save this person's role may not make: says so, and shows the step as complete as it is.
    fn show_refused(&mut self, step_id: &str, error: &arke_project::Error) {
        if let Some(step) = self.checklist.as_ref().and_then(|list| list.step(step_id))
            && let Some(draft) = self.drafts.get_mut(step_id)
        {
            draft.complete = step.answer.complete;
        }
        self.error = Some(if matches!(error, arke_project::Error::AnswerLocked) {
            t!("project.answer_locked").to_string()
        } else {
            t!("project.complete_locked").to_string()
        });
    }

    fn save_step(&mut self, step_id: &str, cx: &mut Context<Self>) {
        self.save_steps(&[step_id.to_owned()], cx);
    }

    /// Saves what was changed in these steps, all in one go.
    fn save_steps(&mut self, step_ids: &[String], cx: &mut Context<Self>) {
        self.pull_comments(cx);
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        let list_id = self.checklist.as_ref().map(|list| list.id.clone());
        let edited = |id: &String| {
            let draft = self.drafts.get(id)?;
            let step = self.checklist.as_ref().and_then(|list| list.step(id));
            let same = step.is_some_and(|step| {
                draft.value == step.answer.value
                    && draft.comment == step.answer.comment
                    && draft.complete == step.answer.complete
            });
            (!same).then(|| draft.clone().patch(id.clone()))
        };
        let mut changes: Vec<StepPatch> = step_ids.iter().filter_map(edited).collect();
        // One that is on its way to the file goes again once it is there: sent now, it would
        // clash with itself.
        changes.retain(|change| {
            let on_its_way = self.saving.get_mut(&change.step_id);
            on_its_way.map(|again| *again = true).is_none()
        });
        if changes.is_empty() {
            return;
        }
        if self.drafts_change_what_shows() {
            self.notice = Some(t!("project.rule_change_alert").to_string());
        }
        let actor = actor(cx);
        let ids: Vec<String> = changes
            .iter()
            .map(|change| change.step_id.clone())
            .collect();
        self.saving.extend(ids.iter().map(|id| (id.clone(), false)));
        let saving = self.begin_change();
        cx.spawn(async move |this, cx| {
            let (results, change) = cx
                .background_spawn({
                    let path = path.clone();
                    async move {
                        arke_project::recorded(&path, || save_all(&path, changes, &actor))
                    }
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                let change = entered(change);
                if pane.checklist.as_ref().map(|list| &list.id) != list_id.as_ref() {
                    // Left meanwhile: leaving it saved the same answer, and it must not come back.
                    pane.end_change(saving.as_ref(), change, ChecklistRight::Answer);
                    return;
                }
                let moved = pane.checklist_path.as_ref() != Some(&path);
                let clash = results
                    .iter()
                    .rev()
                    .skip(1)
                    .any(|result| matches!(result, Err(arke_project::Error::Conflict { .. })));
                let mut again: Vec<String> = Vec::new();
                for id in &ids {
                    if pane.saving.remove(id) == Some(true) {
                        again.push(id.clone());
                    }
                }
                for result in results {
                    let clashes = matches!(result, Err(arke_project::Error::Conflict { .. }));
                    if moved && result.is_err() && !clashes {
                        // Renamed or moved meanwhile: it is saved where the checklist is now.
                        again.extend(ids.iter().cloned());
                        continue;
                    }
                    again.extend(pane.steps_saved(result, &ids, cx));
                }
                if clash {
                    pane.conflict = Some(t!("project.conflict").to_string());
                }
                if !again.is_empty() {
                    pane.save_steps(&again, cx);
                }
                pane.end_change(saving.as_ref(), change, ChecklistRight::Answer);
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes over what came of saving these steps. Returns one to save again: two people filled in
    /// other cells of the same table, and both stay.
    fn steps_saved(
        &mut self,
        saved: Result<arke_project::SaveOutcome, arke_project::Error>,
        ids: &[String],
        cx: &mut Context<Self>,
    ) -> Option<String> {
        match saved {
            Ok(arke_project::SaveOutcome::Saved(list)) if self.holds_newer(&list) => {}
            Ok(arke_project::SaveOutcome::Saved(list)) => {
                for id in ids {
                    if let Some(step) = list.step(id)
                        && let Some(draft) = self.drafts.get_mut(id)
                    {
                        draft.revision = step.answer.revision;
                        if !step.answer_type.takes(draft.value.as_ref()) {
                            draft.value.clone_from(&step.answer.value);
                            draft.comment.clone_from(&step.answer.comment);
                        }
                    }
                }
                self.conflict = None;
                self.list_saved_at = self.reload_token;
                self.refresh_open_checklist(list, cx);
                self.refresh_lists(cx);
                self.read_history(cx);
            }
            Err(arke_project::Error::Conflict { latest, step_id }) => {
                let was = self.checklist.as_ref().and_then(|list| list.step(&step_id));
                let both = was.zip(latest.step(&step_id));
                if let Some((was, now)) = both
                    && now.answer_type == AnswerType::Table
                    && !was.answer.complete
                    && !now.answer.complete
                    && let Some(draft) = self.drafts.get_mut(&step_id)
                    && std::mem::take(&mut draft.complete)
                {
                    // It was ticked for what was in the table then. What was entered here is saved.
                    self.error = Some(t!("project.changed_before_tick").to_string());
                }
                let apart = both.is_some_and(|(was, now)| {
                    now.answer_type == AnswerType::Table
                        && self
                            .drafts
                            .get(&step_id)
                            .is_some_and(|draft| !draft.clone().follow(&was.answer, &now.answer))
                });
                if let Some(step) = latest.step(&step_id)
                    && let Some(draft) = self.drafts.get_mut(&step_id)
                {
                    draft.revision = step.answer.revision;

                    if !step.answer_type.takes(draft.value.as_ref()) {
                        draft.value.clone_from(&step.answer.value);
                        draft.comment.clone_from(&step.answer.comment);
                        draft.complete = step.answer.complete;
                    }
                }
                self.refresh_open_checklist(*latest, cx);
                if apart {
                    return Some(step_id);
                }
                self.conflict = Some(t!("project.conflict").to_string());
            }
            Err(arke_project::Error::StepComplete) => {
                self.error = Some(t!("project.step_complete").to_string());
            }
            Err(
                error @ (arke_project::Error::AnswerLocked | arke_project::Error::CompleteLocked),
            ) => {
                for id in ids {
                    self.show_refused(id, &error);
                }
            }
            Err(error) => self.error = Some(error_text(&error)),
        }
        None
    }

    fn request_role(&mut self, role: Role, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = &self.project else {
            return;
        };
        let root = project.root.clone();
        let actor = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { arke_project::request_role(&root, &actor, role) })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| match result {
                Ok(_) => pane.reload(window, cx),
                Err(error) => {
                    pane.error = Some(error_text(&error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "project tree, checklist, roles and history"
    )]
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.tree_icon_scale = window.scale_factor();
        self.sync_area(window, cx);
        self.sync_picked();
        self.sync_numbers();
        self.list_focused = self.focus.contains_focused(window, cx);
        self.tree_focused = self.in_tree(window);
        self.page_focused = self.focus.is_focused(window);

        self.tree_limit = self.current_tree_limit(window);
        self.takes_drops = !self.alone && self.may_edit(cx);
        if let Some(path) = self.pending_scroll.clone()
            && self.tree_scroll.bounds().size.height > px(0.)
        {
            self.reveal_tree_path(&path);
            self.scroll_tree_to(&path);
            // One that the tree doesn't list, once it is read, never comes into view. Waiting for
            // it would open its folder again each time it is closed.
            let listed = self.loading
                || self
                    .visible_tree_rows()
                    .iter()
                    .any(|(row, _, _)| arke_core::path::same(row, &path));
            if !listed || self.tree_row_shown(&path) {
                self.pending_scroll = None;
            }
        }
        if !self.alone && self.tree_drag.is_none() && self.tree_width > self.tree_limit {
            self.tree_width = self.tree_limit;
            self.refit_columns_to_tree();
            self.save_tree_width(cx);
            self.save_tree_layout(cx);
        }
        let mut body = div()
            .id("project-page")
            .debug_selector(|| "project-page".into())
            .key_context("ProjectPage")
            .a11y_lazy(gpui::Role::Group, || item_name(&self.path))
            .relative()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(theme::paper())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::project_key))
            .on_action(cx.listener(Self::next_cell))
            .on_action(cx.listener(Self::prev_cell))
            .on_mouse_move(cx.listener(|pane, event: &MouseMoveEvent, _, cx| {
                // Beside the tree a dragged row lands nowhere.
                if pane.drop_on.is_some() && !pane.tree_scroll.bounds().contains(&event.position) {
                    pane.drop_on = None;
                    pane.drop_over = None;
                    cx.notify();
                }
            }))
            .child(self.menu_watch(window, cx));
        body = body
            .capture_any_mouse_down(cx.listener(|pane, event: &MouseDownEvent, _, _| {
                if event.click_count < 2 {
                    pane.clicked_row = None;
                }
                pane.pressed_error.clone_from(&pane.error);
                pane.pressed_notice = pane.notice.take();
                pane.tables.pressed();
            }))
            .capture_any_mouse_up(cx.listener(|pane, _: &MouseUpEvent, _, cx| {
                // On letting go: taking the line away sooner would move what is being clicked. An
                // error that came with this click, such as a save it caused, stays.
                if pane.error.is_some() && pane.error == pane.pressed_error {
                    pane.error = None;
                    cx.notify();
                }
                if pane.pressed_notice.take().is_some() {
                    cx.notify();
                }
            }));
        for (ix, error) in self.load_error.iter().chain(&self.error).enumerate() {
            let line = div()
                .debug_selector(|| "project-error".to_owned())
                .px(theme::s_12())
                .text_color(theme::danger())
                .child(error.clone());
            body = body.child(spoken::said(
                format!("project-error-{ix}"),
                line,
                true,
                error.clone(),
            ));
        }
        if self.loading && self.project.is_none() {
            return body.into_any_element();
        }
        if actor(cx).name.trim().is_empty() || actor(cx).initials.trim().is_empty() {
            body = body.child(
                div()
                    .p(theme::s_16())
                    .text_color(theme::text_muted())
                    .child(readable(
                        "project-need-identity",
                        t!("project.need_identity"),
                    )),
            );
            return body.into_any_element();
        }
        if self.role_needed {
            body = body.child(self.role_form(cx));
            return body.into_any_element();
        }
        if self.password_wanted() {
            body = body.children(self.over_page(self.render_library_box(window, cx)));
            return body.into_any_element();
        }
        if self.setup_needed || self.setup_open {
            body = body.child(self.menu_bar(cx));
            body = body.children(self.said_lines());
            body = body.child(self.setup_form(window, cx));
            body = body.children(self.render_role_menu(cx));
            body = body.children(self.render_confirm_archive(cx));
            body = body.children(self.render_leaving(cx));
            body = body.children(self.render_other_numbers(cx));
            body = body.children(self.over_page(self.render_library_box(window, cx)));
            return body.into_any_element();
        }
        if self.pending {
            body = body.child(
                div()
                    .p(theme::s_16())
                    .text_color(theme::text_muted())
                    .child(readable("project-role-pending", t!("project.role_pending"))),
            );
            return body.into_any_element();
        }
        let tree = (!self.alone).then(|| self.render_tree(window, cx));
        let split = (!self.alone).then(|| self.render_tree_split(cx));
        let filling = self.file_preview_open(cx);
        let content = self.render_content(window, cx);
        let mut parts: Vec<AnyElement> = self
            .project_warnings(cx)
            .into_iter()
            .chain(self.trial_line(cx))
            .chain(self.opens_apart_line(filling, cx))
            .chain([content])
            .chain(self.pending_block(cx).filter(|_| !self.alone))
            .collect();
        let menu = self.render_tree_menu(cx);
        let flyout = self.render_tree_flyout(cx);
        let history_footer = self.checklist.is_some().then(|| self.history_footer(cx));
        let mut below = vec![];
        below.extend(history_footer);
        below.push(self.close_bar(cx));
        // With large text it would leave the steps hardly any room. The lowest window there can be
        // has enough for text of the usual size.
        let height = theme::scaled_px(480.) * (theme::text_size_pct() as f32 / 100.);
        if self.checklist.is_some() && !filling && window.viewport_size().height < height {
            let below = std::mem::take(&mut below);
            let below = div().flex_none().mx(-theme::s_16()).children(below);
            parts.push(below.into_any_element());
        }

        body = body.child(self.menu_bar(cx)).child(
            div()
                .id("project-tree-pane")
                .relative()
                .flex_1()
                .flex()
                .min_w_0()
                .min_h(theme::scaled_px(0.))
                .overflow_hidden()
                .child(self.tree_pane_measure())
                .children(tree)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .min_h(theme::scaled_px(0.))
                        .children(self.said_lines())
                        .child(
                            div()
                                .id("project-body")
                                .debug_selector(|| "project-body".to_owned())
                                .capture_any_mouse_down(cx.listener(Self::went_to_steps))
                                .when_some(
                                    self.destination().filter(|_| !self.alone),
                                    |body, dest| {
                                        let pane = cx.entity().downgrade();
                                        let land_dest = dest.clone();
                                        body.drop_target(
                                            DropPlace::folder(
                                                dest,
                                                DropRole::ListBackground,
                                                crate::spring::Target::Workspace(
                                                    self.workspace.clone(),
                                                ),
                                            )
                                            .key(BODY_KEY)
                                            .on_land(move |paths, window, cx| {
                                                let _ = pane.update(cx, |pane, _| {
                                                    pane.note_drop(&land_dest, None, paths, window);
                                                });
                                            })
                                            .copy_default()
                                            .no_spring(),
                                        )
                                    },
                                )
                                .relative()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(|pane, _: &MouseUpEvent, window, cx| {
                                        if let Some(over) = pane.group_drop.clone() {
                                            pane.finish_group_drag(&over, window, cx);
                                        } else if pane.group_drag.is_some() {
                                            pane.group_drag = None;
                                            pane.group_drop = None;
                                            cx.notify();
                                        }
                                    }),
                                )
                                .when(filling, gpui::Styled::overflow_hidden)
                                .when(!filling, |body| {
                                    body.overflow_y_scroll()
                                        .track_scroll(&self.body_scroll)
                                        .p(theme::s_16())
                                        .gap(theme::s_12())
                                })
                                .map(|body| shown_by(body, &self.body_scroll, parts))
                                .when(!filling, |body| {
                                    body.child(self.step_edge_scroller(cx))
                                        .child(Self::step_drag_end(cx))
                                        .child(crate::scrollbar::scrollbar(
                                            self.body_scroll.clone(),
                                            Rc::clone(&self.body_bar),
                                        ))
                                }),
                        )
                        .children(below),
                )
                .children(split),
        );
        let bar_menu = self.render_bar_menu(cx);
        let step_menu = self.render_step_menu(cx);
        let step_type_menu = self.render_step_type_menu(cx);
        let cell_menu = self.render_cell_menu(cx);
        let cell_styles = self.render_cell_styles(cx);
        let table_size = self.render_table_size(cx);
        let group_menu = self.render_group_menu(cx);
        let column_menu = self.render_column_menu(cx);
        let column_group = self.render_column_flyout(cx);
        let visibility_menu = self.render_visibility_menu(cx);
        let role_menu = self.render_role_menu(cx);
        let confirm = self.render_confirm_delete(cx);
        let rules = self.render_rule_edit(window, cx);
        let builder = self.render_builder(window, cx);
        let circles = self.render_circles(cx);
        let tags = self.render_tag_dialog(window, cx);
        let library_box = self.render_library_box(window, cx);
        let windows = [circles, rules, builder, tags, library_box];
        let windows = windows.into_iter().flatten();
        body.children(menu)
            .children(flyout)
            .children(bar_menu)
            .children(step_menu)
            .children(step_type_menu)
            .children(cell_menu)
            .children(cell_styles)
            .children(table_size)
            .children(group_menu)
            .children(column_menu)
            .children(column_group)
            .children(visibility_menu)
            .children(role_menu)
            .children(confirm)
            .children(self.over_page(windows))
            .into_any_element()
    }

    /// What there is to say about the last action. It stands above the part that scrolls, to be
    /// seen from anywhere in a long checklist.
    fn said_lines(&self) -> Vec<gpui::Stateful<gpui::Div>> {
        let line = |name: &'static str, color: gpui::Rgba, text: &String| {
            let line = div()
                .debug_selector(move || name.to_owned())
                .flex_none()
                .px(theme::s_16())
                .pt(theme::s_8())
                .text_color(color)
                .child(text.clone());
            spoken::said(name, line, name == "project-conflict", text.clone())
        };
        let conflict = self.conflict.as_ref();
        let notice = self.notice.as_ref().or(self.pressed_notice.as_ref());
        conflict
            .map(|text| line("project-conflict", theme::danger(), text))
            .into_iter()
            .chain(notice.map(|text| line("project-notice", theme::text_muted(), text)))
            .collect()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the setup form lists each policy with its explanation"
    )]
    fn setup_form(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_detail_inputs(cx);
        if self.sign_draft.is_none() {
            let rules = self
                .project
                .as_ref()
                .map_or_default(|project| project.state.sign_rules.clone());
            self.fill_sign_inputs(&rules, cx);
            self.sign_was = rules.clone();
            self.sign_draft = Some(rules);
        }
        let this = cx.entity().downgrade();
        let toggle = |id: &'static str,
                      label: String,
                      desc: String,
                      on: bool,
                      set: fn(&mut ProjectPolicies, bool)| {
            let this = this.clone();
            div()
                .flex()
                .flex_col()
                .gap(theme::s_2())
                .child(
                    Checkbox::new(id, label, on)
                        .key_stop()
                        .on_toggle(move |on, _, cx| {
                            let _ = this.update(cx, |pane, cx| {
                                set(&mut pane.setup, on);
                                cx.notify();
                            });
                        })
                        .into_div()
                        .aria_description(desc.clone()),
                )
                .child(
                    div()
                        .pl(theme::s_16())
                        .text_color(theme::text_subtle())
                        .child(desc),
                )
        };
        let save = this.clone();
        let tab = self.setup_tab;
        let state = self.project.as_ref().map(|project| &project.state);
        let is_new = state.is_some_and(|state| !state.setup_done);
        let tabs = div()
            .id("setup-tabs")
            .a11y_lazy(gpui::Role::TabList, || t!("project.setup_title").into())
            .flex()
            .flex_wrap()
            .gap(theme::s_4())
            .px(theme::s_16())
            .pt(theme::s_8());
        let mut tabs = Choices::new(tabs).in_one_line();
        for (id, label, icon, which) in [
            (
                "setup-tab-details",
                t!("project.setup_tab_details").to_string(),
                Icon::SlideProject,
                SetupTab::Details,
            ),
            (
                "setup-tab-sign",
                t!("project.setup_tab_sign").to_string(),
                Icon::Signature,
                SetupTab::Roles,
            ),
            (
                "setup-tab-access",
                t!("project.setup_tab_access").to_string(),
                Icon::SlideSettings,
                SetupTab::Access,
            ),
            (
                "setup-tab-library",
                t!("project.setup_tab_library").to_string(),
                Icon::SlideLibrary,
                SetupTab::Library,
            ),
        ] {
            let on = tab == which;
            tabs = tabs.choice(
                div()
                    .id(id)
                    .debug_selector(move || id.to_owned())
                    .a11y_lazy(gpui::Role::Tab, || label.clone())
                    .aria_selected(on)
                    .px(theme::s_8())
                    .py(theme::s_4())
                    .rounded(theme::r_8())
                    .cursor_pointer()
                    .when(on, |d| d.bg(theme::signal_wash()))
                    .flex()
                    .items_center()
                    .gap(theme::s_4())
                    .child(
                        gpui::svg()
                            .path(icon.path())
                            .size(theme::scaled_px(14.))
                            .text_color(theme::text()),
                    )
                    .child(label)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        pane.setup_tab = which;
                        pane.setup_scroll.set_offset(gpui::point(px(0.), px(0.)));
                        cx.notify();
                    })),
                on,
            );
        }
        let form = div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(readable("words-setup-title", t!("project.setup_title").to_string()))
            // What a new project begins with, and that nothing here is for good. Not for one that
            // is long at work, where it would stand above every part.
            .when(is_new, |form| {
                let line = |text: String| div().text_color(theme::text_muted()).child(text);
                let first = line(t!("project.setup_desc").to_string());
                form.child(first.debug_selector(|| "setup-welcome".to_owned()))
                    .child(line(t!("project.setup_intro").to_string()))
            })
            .when(tab == SetupTab::Details, |form| {
                form.children(self.setup_detail_rows(window, cx))
                    .children(self.number_format_rows(cx))
            })
            .when(tab == SetupTab::Roles, |form| {
                let trust = div()
                    .debug_selector(|| "roles-are-trust".to_owned())
                    .text_color(theme::text_muted())
                    .child(t!("project.roles_are_trust").to_string());
                form.child(trust)
                    .children(self.member_rows(cx))
                    .child(self.checklist_rights_table(cx))
                    .children(self.sign_rule_rows(window, cx))
                    .child(toggle(
                        "setup-same-person",
                        t!("project.setup_same_person").to_string(),
                        t!("project.setup_same_person_desc").to_string(),
                        self.setup.same_person_prepare_review,
                        |p, on| p.same_person_prepare_review = on,
                    ))
                    .child(toggle(
                        "setup-order",
                        t!("project.setup_order").to_string(),
                        t!("project.setup_order_desc").to_string(),
                        self.setup.sign_off_order_matters,
                        |p, on| p.sign_off_order_matters = on,
                    ))
                    .child(toggle(
                        "setup-warn",
                        t!("project.setup_warn").to_string(),
                        t!("project.setup_warn_desc").to_string(),
                        self.setup.warn_after_sign_off,
                        |p, on| p.warn_after_sign_off = on,
                    ))
            })
            .when(tab == SetupTab::Access, |form| {
                let mut form = form
                    .child(toggle(
                        "setup-unlock",
                        t!("project.setup_unlock").to_string(),
                        t!("project.setup_unlock_desc").to_string(),
                        self.setup.unlock_anyone,
                        |p, on| p.unlock_anyone = on,
                    ))
                    .child(toggle(
                        "setup-reason",
                        t!("project.setup_reason").to_string(),
                        t!("project.setup_reason_desc").to_string(),
                        self.setup.unlock_needs_reason,
                        |p, on| p.unlock_needs_reason = on,
                    ))
                    .child(toggle(
                        "setup-archive",
                        t!("project.setup_archive").to_string(),
                        t!("project.setup_archive_desc").to_string(),
                        self.setup.archive_anyone,
                        |p, on| p.archive_anyone = on,
                    ))
                    .child(toggle(
                        "setup-skipped",
                        t!("project.setup_skipped").to_string(),
                        t!("project.setup_skipped_desc").to_string(),
                        self.setup.hide_skipped,
                        |p, on| p.hide_skipped = on,
                    ))
                    .child(toggle(
                        "setup-lock",
                        t!("project.setup_lock").to_string(),
                        t!("project.setup_lock_desc").to_string(),
                        self.setup.lock_structure,
                        |p, on| p.lock_structure = on,
                    ));
                form = form
                    .child(self.password_setting(cx))
                    .children(self.archive_row(cx));
                if self.setup.lock_structure {
                    form = form
                        .child(
                            div()
                                .text_color(theme::text_muted())
                                .child(readable("words-setup-roles", t!("project.setup_roles").to_string())),
                        )
                        .child(toggle(
                            "setup-role-admin",
                            t!("project.role_admin").to_string(),
                            t!("project.setup_role_admin_desc").to_string(),
                            true,
                            |p, _| p.structure_admin = true,
                        ))
                        .child(toggle(
                            "setup-role-author",
                            t!("project.role_author").to_string(),
                            t!("project.setup_role_author_desc").to_string(),
                            self.setup.structure_author,
                            |p, on| p.structure_author = on,
                        ))
                        .child(toggle(
                            "setup-role-preparer",
                            t!("project.role_preparer").to_string(),
                            t!("project.setup_role_preparer_desc").to_string(),
                            self.setup.structure_preparer,
                            |p, on| p.structure_preparer = on,
                        ))
                        .child(toggle(
                            "setup-role-reviewer",
                            t!("project.role_reviewer").to_string(),
                            t!("project.setup_role_reviewer_desc").to_string(),
                            self.setup.structure_reviewer,
                            |p, on| p.structure_reviewer = on,
                        ));
                }
                form
            })
            .when(tab == SetupTab::Library, |form| {
                form.child(
                    div()
                        .text_color(theme::text_muted())
                        .child(readable("words-setup-library-roles", t!("project.setup_library_roles").to_string())),
                )
                .child(toggle(
                    "setup-library-author",
                    t!("project.role_author").to_string(),
                    t!("project.setup_library_author_desc").to_string(),
                    self.setup.library_author,
                    |p, on| p.library_author = on,
                ))
                .child(toggle(
                    "setup-library-preparer",
                    t!("project.role_preparer").to_string(),
                    t!("project.setup_library_preparer_desc").to_string(),
                    self.setup.library_preparer,
                    |p, on| p.library_preparer = on,
                ))
                .child(toggle(
                    "setup-library-reviewer",
                    t!("project.role_reviewer").to_string(),
                    t!("project.setup_library_reviewer_desc").to_string(),
                    self.setup.library_reviewer,
                    |p, on| p.library_reviewer = on,
                ))
                .child(
                    div()
                        .text_color(theme::text_muted())
                        .child(readable("words-setup-update-roles", t!("library.setup_update_roles").to_string())),
                )
                .child(toggle(
                    "setup-update-author",
                    t!("project.role_author").to_string(),
                    t!("library.setup_update_desc").to_string(),
                    self.setup.may_update(Role::Author),
                    |p, on| p.set_may_update(Role::Author, on),
                ))
                .child(toggle(
                    "setup-update-preparer",
                    t!("project.role_preparer").to_string(),
                    t!("library.setup_update_desc").to_string(),
                    self.setup.may_update(Role::Preparer),
                    |p, on| p.set_may_update(Role::Preparer, on),
                ))
                .child(toggle(
                    "setup-update-reviewer",
                    t!("project.role_reviewer").to_string(),
                    t!("library.setup_update_desc").to_string(),
                    self.setup.may_update(Role::Reviewer),
                    |p, on| p.set_may_update(Role::Reviewer, on),
                ))
            });
        let admin = self.is_admin(cx);
        let close = this.clone();
        let label = if self.setup_needed {
            t!("project.setup_continue").to_string()
        } else {
            t!("project.setup_save").to_string()
        };
        let picker = self.render_sign_color_picker(window, cx);
        div()
            .id("project-setup-page")
            .relative()
            .flex_1()
            .min_h(theme::scaled_px(0.))
            .flex()
            .flex_col()
            .child(tabs)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(theme::scaled_px(0.))
                    .child(
                        div()
                            .id("project-setup")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.setup_scroll)
                            .p(theme::s_16())
                            .map(|area| {
                                shown_by(area, &self.setup_scroll, [form.into_any_element()])
                            }),
                    )
                    .child(crate::scrollbar::scrollbar(
                        self.setup_scroll.clone(),
                        Rc::clone(&self.setup_bar),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_start()
                    .gap(theme::s_8())
                    .px(theme::s_16())
                    .py(theme::s_8())
                    .border_t_1()
                    .border_color(theme::line())
                    .child(
                        Button::new("project-setup-save", label)
                            .key_stop()
                            .variant(ButtonVariant::Primary)
                            .disabled(!admin || self.archived().is_some())
                            .on_click(move |_, window, cx| {
                                let _ = save.update(cx, |pane, cx| pane.finish_setup(window, cx));
                            }),
                    )
                    .child(
                        Button::new("project-setup-close", t!("project.close_setup").to_string())
                            .key_stop()
                            .on_click(move |_, _, cx| {
                                let _ = close.update(cx, Self::leave_settings);
                            }),
                    ),
            )
            .children(self.over_page(picker))
            .into_any_element()
    }

    fn archived(&self) -> Option<&arke_project::Archived> {
        self.project.as_ref()?.state.archived.as_ref()
    }

    /// The button that archives the project, for the people the project lets.
    fn archive_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let project = self.project.as_ref()?;
        if self.setup_needed || !arke_project::may_archive(&project.state, &actor(cx)) {
            return None;
        }
        Some(
            div()
                .flex()
                .child(
                    Button::new("project-archive", t!("project.archive").to_string())
                        .key_stop()
                        .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                            pane.confirm_archive = true;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_confirm_archive(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self
            .project
            .as_ref()
            .filter(|_| self.confirm_archive)?
            .state
            .name
            .clone();
        let asked = t!("project.archive_confirm", name = name).to_string();
        Some(
            div()
                .id("project-confirm-archive")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    spoken::dialog(div().id("project-confirm-archive-card"), asked.clone())
                        .debug_selector(|| "project-confirm-archive-card".to_owned())
                        .track_focus(&self.menu_keys.card)
                        .occlude()
                        .w(theme::scaled_px(360.))
                        .max_w_full()
                        .p(theme::s_16())
                        .rounded(theme::r_8())
                        .bg(theme::overlay())
                        .shadow(theme::elev_3())
                        .flex()
                        .flex_col()
                        .gap(theme::s_8())
                        .child(asked)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(theme::s_8())
                                .child(
                                    Button::new(
                                        "project-archive-yes",
                                        t!("project.archive").to_string(),
                                    )
                                    .key_stop()
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(
                                        |pane, _: &ClickEvent, window, cx| {
                                            pane.menu_keys.answered();
                                            pane.confirm_archive = false;
                                            pane.setup_open = false;
                                            if !pane.cell_is_done(window, cx) {
                                                return;
                                            }
                                            let unsaved = pane.unsaved(cx);
                                            pane.save_and_change_project(
                                                unsaved,
                                                window,
                                                cx,
                                                |root, who| {
                                                    arke_project::archive_project(root, who)
                                                        .map(|_| ())
                                                },
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    Button::new(
                                        "project-archive-no",
                                        t!("project.cancel").to_string(),
                                    )
                                    .key_stop()
                                    .track_focus(&self.menu_keys.first)
                                    .on_click(cx.listener(
                                        |pane, _: &ClickEvent, _, cx| {
                                            pane.confirm_archive = false;
                                            cx.notify();
                                        },
                                    )),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Makes a change to the project off the UI thread, then shows the project as it is.
    fn change_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&Path, &Actor) -> Result<(), arke_project::Error> + Send + 'static,
    ) {
        self.save_and_change_project(None, window, cx, change);
    }

    fn save_and_change_project(
        &mut self,
        unsaved: Option<Unsaved>,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&Path, &Actor) -> Result<(), arke_project::Error> + Send + 'static,
    ) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (changed, refused) = cx
                .background_spawn(
                    async move { Unsaved::save_first(unsaved, || change(&root, &who)) },
                )
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.keep_refused(refused, cx);
                if let Err(error) = changed {
                    pane.error = Some(error_text(&error));
                }
                pane.reload_and_check(window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// What is wrong or final about the project as a whole, above what is open in it.
    fn project_warnings(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut shown = Vec::new();
        let line = |id: &'static str, color: gpui::Rgba, text: String, button: Option<Button>| {
            let words = div().min_w_0().text_color(color).child(text.clone());
            div()
                .debug_selector(move || id.to_owned())
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(spoken::said(id, words, false, text))
                .children(button)
                .into_any_element()
        };
        if let Some(archived) = self.archived() {
            shown.push(line(
                "project-archived",
                theme::text_muted(),
                t!(
                    "project.archived",
                    who = archived.name,
                    when = format_unix(&*self.shell, archived.at)
                )
                .into_owned(),
                None,
            ));
        }
        if self.checks_lost {
            let accept = (self.is_admin(cx) && self.archived().is_none()).then(|| {
                Button::new(
                    "project-checks-accept",
                    t!("project.checks_accept").to_string(),
                )
                .key_stop()
                .size(ButtonSize::Small)
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.change_project(window, cx, arke_project::rebuild_checks);
                }))
            });
            shown.push(line(
                "project-checks-lost",
                theme::danger(),
                t!("project.checks_lost").to_string(),
                accept,
            ));
        }
        if !self.missing.is_empty() {
            let mut names: Vec<String> = self
                .missing
                .iter()
                .take(5)
                .map(|path| item_name(path))
                .collect();
            if self.missing.len() > names.len() {
                names.push(format!("+{}", self.missing.len() - names.len()));
            }
            let missing = self.missing.clone();
            let accept = self.may_edit(cx).then(|| {
                Button::new(
                    "project-missing-accept",
                    t!("project.missing_accept").to_string(),
                )
                .key_stop()
                .size(ButtonSize::Small)
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    let missing = missing.clone();
                    pane.change_project(window, cx, move |root, who| {
                        arke_project::forget_missing(root, &missing, who)
                    });
                }))
            });
            shown.push(line(
                "project-missing",
                theme::danger(),
                t!("project.missing", names = names.join(", ")).into_owned(),
                accept,
            ));
        }
        shown
    }

    /// What the sign role at `ix` is called, as it is typed now.
    fn sign_name_typed(&self, ix: usize, cx: &App) -> String {
        let name = self.sign_names.get(ix);
        name.map_or_default(|name| name.read(cx).text().to_owned())
    }

    /// Says that the open checklist is signed off, with what unlocks it.
    fn unlock_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let project = self.project.as_ref()?;
        let path = self.checklist_path.as_ref()?;
        if self.locked.is_none()
            || !self.list_locked()
            || self.is_second_version()
            || project.state.archived.is_some()
        {
            return None;
        }
        let may = arke_project::may_unlock(&project.state, &actor(cx), self.sign_marks(path));
        let reason = self.unlock_reason.as_ref().map(|input| {
            let focused = input.focus_handle(cx).is_focused(window);
            grown_project_field(input, focused, 240., 420., window, cx).into_any_element()
        });
        Some(
            div()
                .debug_selector(|| "project-list-signed".to_owned())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s_8())
                .child(
                    div()
                        .min_w_0()
                        .text_color(theme::text_muted())
                        .child(readable("project-list-signed", t!("project.list_signed"))),
                )
                .children(reason)
                .children(may.then(|| {
                    Button::new("project-unlock", t!("project.unlock").to_string())
                        .key_stop()
                        .size(ButtonSize::Small)
                        .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                            pane.unlock_list(window, cx);
                        }))
                }))
                .into_any_element(),
        )
    }

    /// Unlocks the open checklist, asking for a reason first where the project wants one.
    fn unlock_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        let wants_reason = self
            .project
            .as_ref()
            .is_some_and(|project| project.state.policies.unlock_needs_reason);
        let reason = self
            .unlock_reason
            .as_ref()
            .map_or_default(|input| input.read(cx).text().trim().to_owned());
        if wants_reason && reason.is_empty() {
            if self.unlock_reason.is_some() {
                self.error = Some(t!("project.unlock_reason_needed").to_string());
            } else {
                let input = cx.new(|cx| {
                    TextInput::new(t!("project.unlock_reason").to_string(), cx)
                        .key_stop()
                        .multiline()
                });
                self.unlock_sub =
                    Some(
                        cx.subscribe_in(&input, window, |pane, _, event, window, cx| {
                            if matches!(event, InputEvent::Confirm) {
                                pane.unlock_list(window, cx);
                            }
                        }),
                    );
                window.focus(&input.read(cx).focus_handle(cx), cx);
                self.unlock_reason = Some(input);
            }
            cx.notify();
            return;
        }
        self.unlock_reason = None;
        window.focus(&self.focus, cx);
        self.change_project(window, cx, move |_, who| {
            arke_project::unlock_checklist(&path, &reason, who)
        });
    }

    fn finish_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ask_numbers(cx) {
            self.save_setup(window, cx);
        }
    }

    fn save_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = &self.project else {
            return;
        };
        let root = project.root.clone();
        let edits = self.setup_edits(cx);
        let actor = actor(cx);
        self.sign_pick = None;
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx
                .background_spawn(async move { edits.save(&root, &actor) })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| match saved {
                Ok(()) => {
                    pane.setup_needed = false;
                    pane.setup_open = false;
                    // Escape came meanwhile: there is nothing to ask any more.
                    pane.leaving = false;
                    pane.other_numbers.clear();
                    pane.reload(window, cx);
                }
                Err(error) => {
                    pane.error = Some(error_text(&error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn collected_sign_rules(&self, cx: &App) -> Option<SignRules> {
        let mut rules = self.sign_draft.clone()?;
        for (role, input) in rules.roles.iter_mut().zip(self.sign_names.iter()) {
            let name = input.read(cx).text().trim().to_owned();
            if !name.is_empty() {
                role.name = name;
            }
        }
        for (role, input) in rules.roles.iter_mut().zip(self.sign_colors.iter()) {
            if let Some(color) = parse_hex(input.read(cx).text()) {
                role.color = color;
            }
        }
        Some(rules)
    }

    fn set_sign_color(&mut self, ix: usize, rgb: u32, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.sign_draft
            && let Some(role) = draft.roles.get_mut(ix)
        {
            role.color = rgb;
        }
        if let Some(input) = self.sign_colors.get(ix) {
            input.update(cx, |input, cx| {
                input.set_text(format!("#{rgb:06X}"), cx);
            });
        }
        remember_color(rgb, cx);
        cx.notify();
    }

    fn open_sign_color(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let color = self
            .sign_draft
            .as_ref()
            .and_then(|draft| draft.roles.get(ix))
            .map_or(0x1565C0, |role| role.color);
        self.sign_spectrum.adopt(color);
        self.sign_hex = cx.new(|cx| {
            let mut input = TextInput::new("#RRGGBB", cx).key_stop();
            input.set_text(format!("#{color:06X}"), cx);
            input
        });
        let hex = self.sign_hex.clone();
        cx.subscribe_in(&hex, window, |pane, _, event, _, cx| {
            if matches!(event, InputEvent::Cancel) {
                pane.sign_pick = None;
                cx.notify();
            }
        })
        .detach();
        self.sign_pick = Some(ix);
        window.focus(&self.sign_hex.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    fn sign_color_changed(&mut self, change: ColorChange, cx: &mut Context<Self>) {
        let Some(ix) = self.sign_pick else {
            return;
        };
        let rgb = self.sign_spectrum.apply(change);
        self.sign_hex
            .update(cx, |input, cx| input.set_text(format!("#{rgb:06X}"), cx));
        if let Some(draft) = &mut self.sign_draft
            && let Some(role) = draft.roles.get_mut(ix)
        {
            role.color = rgb;
        }
        cx.notify();
    }

    fn accept_sign_picker(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.sign_pick else {
            return;
        };
        let Some(rgb) = parse_hex(self.sign_hex.read(cx).text()) else {
            return;
        };
        self.set_sign_color(ix, rgb, cx);
        self.sign_pick = None;
        cx.notify();
    }

    fn render_sign_color_picker(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.sign_pick?;
        Some(tag_overlay(spoken::dialog(
            div()
                .id("project-sign-color-card")
                .debug_selector(|| "project-sign-color-card".to_owned())
                .occlude()
                .p(theme::s_16())
                .rounded(theme::r_8())
                .bg(theme::overlay())
                .shadow(theme::elev_3())
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(t!("settings.selection_picker").to_string())
                .child(self.sign_spectrum.controls(
                    &self.sign_hex,
                    "project-sign-color",
                    window,
                    cx,
                    Self::sign_color_changed,
                ))
                .child(
                    div()
                        .flex()
                        .gap(theme::s_8())
                        .child(
                            Button::new(
                                "sign-color-done",
                                t!("settings.selection_done").to_string(),
                            )
                            .key_stop()
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(
                                |pane, _: &ClickEvent, _, cx| {
                                    pane.accept_sign_picker(cx);
                                },
                            )),
                        )
                        .child(
                            Button::new("sign-color-back", t!("project.cancel").to_string())
                                .key_stop()
                                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                                    pane.sign_pick = None;
                                    cx.notify();
                                })),
                        ),
                ),
            t!("settings.selection_picker"),
        )))
    }

    /// Which member role may do what in checklists: a row for each right, a column for each role.
    fn checklist_rights_table(&self, cx: &mut Context<Self>) -> AnyElement {
        const ROLES: [Role; 5] = [
            Role::Admin,
            Role::Author,
            Role::Preparer,
            Role::Reviewer,
            Role::Viewer,
        ];
        let admin = self.is_admin(cx);
        let rights = self.setup.rights();
        let column = || {
            div()
                .w(theme::scaled_px(104.))
                .flex_none()
                .flex()
                .justify_center()
        };
        let line = || {
            div()
                .flex()
                .items_center()
                .min_h(theme::h_row())
                .px(theme::s_12())
        };
        let mut header = line()
            .text_size(theme::fs_12())
            .text_color(theme::text_muted())
            .child(div().flex_1().min_w(theme::scaled_px(180.)));
        for role in ROLES {
            header = header.child(column().text_center().child(role_label(role)));
        }
        let table = div()
            .id("checklist-rights")
            .a11y_lazy(gpui::Role::Group, || t!("project.rights_title").into())
            .flex()
            .flex_col()
            .overflow_x_scroll()
            .py(theme::s_4())
            .rounded(theme::r_8())
            .bg(theme::card());
        let mut table = Choices::new(table).other(header);
        for right in ChecklistRight::ALL {
            let around = line().border_t_1().border_color(theme::line());
            let mut row = Line::new(around).other(
                div()
                    .flex_1()
                    .min_w(theme::scaled_px(180.))
                    .when(right.needs_author_mode(), |d| d.pl(theme::s_16()))
                    .child(right_label(right)),
            );
            for role in ROLES {
                let this = cx.entity().downgrade();
                // Without author mode the editing rights do nothing, so they can't be ticked.
                let usable =
                    !right.needs_author_mode() || rights.ticked(ChecklistRight::AuthorMode, role);
                let open = admin && role != Role::Admin && usable;
                let tick = Checkbox::new(
                    SharedString::from(format!("right-{right:?}-{role:?}")),
                    format!("{}: {}", right_label(right), role_label(role)),
                    rights.ticked(right, role),
                )
                .disabled(!open)
                .child(div())
                .gap(px(0.))
                .on_toggle(move |on, _, cx| {
                    let _ = this.update(cx, |pane, cx| {
                        pane.setup.set_right(right, role, on);
                        cx.notify();
                    });
                });
                row = if open {
                    row.choice_in(column(), tick.into_div())
                } else {
                    row.other(column().child(tick))
                };
            }
            table = table.line(row);
        }
        div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .pt(theme::s_8())
            .child(t!("project.rights_title").to_string())
            .child(div().text_color(theme::text_muted()).child(readable(
                "words-rights-desc",
                t!("project.rights_desc").to_string(),
            )))
            .child(table)
            .into_any_element()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "each role lists its name, colors, custom picker and what it may do"
    )]
    fn sign_rule_rows(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(draft) = self.sign_draft.as_ref() else {
            return Vec::new();
        };
        let this = cx.entity().downgrade();
        let export = this.clone();
        let import = this.clone();
        let add = this.clone();
        let mut rows = vec![
            div()
                .pt(theme::s_8())
                .text_color(theme::text_muted())
                .child(readable(
                    "words-sign-rules-desc",
                    t!("project.sign_rules_desc").to_string(),
                ))
                .into_any_element(),
            div()
                .flex()
                .child(
                    Button::new("role-add", t!("project.role_add").to_string())
                        .key_stop()
                        .icon(Icon::Plus)
                        .on_click(move |_, _, cx| {
                            let _ = add.update(cx, Self::add_sign_role);
                        }),
                )
                .into_any_element(),
        ];
        let theme_colors: Vec<u32> = theme::ACCENT_PRESETS.iter().map(|&(_, rgb)| rgb).collect();
        let recent = SettingsStore::try_global(cx).map_or_else(Vec::new, |store| {
            store.read(cx).settings.project_recent_colors.clone()
        });
        let can_remove = draft.roles.len() > 1;
        for (ix, role) in draft.roles.iter().enumerate() {
            let shown = role.color;
            let mut card = div()
                .id(("sign-role", ix))
                .a11y_lazy(gpui::Role::Group, || self.sign_name_typed(ix, cx))
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .p(theme::s_12())
                .rounded(theme::r_8())
                .bg(theme::card());
            if let Some(input) = self.sign_names.get(ix) {
                let remove = this.clone();
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s_8())
                        .child(
                            gpui::svg()
                                .path(Icon::Signature.path())
                                .size(theme::scaled_px(16.))
                                .text_color(sign_ink(shown)),
                        )
                        .child(grown_project_field(input, false, 200., 360., window, cx))
                        .child(
                            Button::new(
                                SharedString::from(format!("role-remove-{ix}")),
                                t!("project.role_remove").to_string(),
                            )
                            .key_stop()
                            .disabled(!can_remove)
                            .on_click(move |_, _, cx| {
                                let _ = remove.update(cx, |pane, cx| pane.remove_sign_role(ix, cx));
                            }),
                        ),
                );
            }
            card = card
                .child(
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_muted())
                        .child(readable(
                            "words-sign-color",
                            t!("project.sign_color").to_string(),
                        )),
                )
                .child(
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_muted())
                        .child(readable(
                            "words-sign-theme-colors",
                            t!("project.sign_theme_colors").to_string(),
                        )),
                )
                .child(sign_swatches("theme", ix, shown, &theme_colors, cx))
                .child(
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_muted())
                        .child(readable(
                            "words-sign-basic-colors",
                            t!("project.sign_basic_colors").to_string(),
                        )),
                )
                .child(sign_swatches("basic", ix, shown, &BASIC_COLORS, cx));
            if !recent.is_empty() {
                card = card
                    .child(
                        div()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_muted())
                            .child(readable(
                                "words-sign-recent-colors",
                                t!("project.sign_recent_colors").to_string(),
                            )),
                    )
                    .child(sign_swatches("recent", ix, shown, &recent, cx));
            }
            card = card.child(
                div().flex().child(
                    Button::new(
                        SharedString::from(format!("sign-custom-{ix}")),
                        t!("settings.selection_picker").to_string(),
                    )
                    .key_stop()
                    .on_click(cx.listener(
                        move |pane, _: &ClickEvent, window, cx| {
                            pane.open_sign_color(ix, window, cx);
                        },
                    )),
                ),
            );
            card = card.child(
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(readable(
                        "words-role-can",
                        t!("project.role_can").to_string(),
                    )),
            );
            let ticks = div()
                .id(("sign-allows", ix))
                .a11y_lazy(gpui::Role::Group, || t!("project.role_can").into())
                .flex()
                .flex_col()
                .gap(theme::s_8());
            let mut ticks = Choices::new(ticks);
            for member_role in [
                Role::Admin,
                Role::Author,
                Role::Preparer,
                Role::Reviewer,
                Role::Viewer,
            ] {
                let on = role.allowed.contains(&member_role);
                let label = role_label(member_role);
                ticks = ticks.choice(
                    Checkbox::new(
                        SharedString::from(format!("sign-allow-{ix}-{label}")),
                        label,
                        on,
                    )
                    .on_toggle({
                        let this = this.clone();
                        move |checked, _, cx| {
                            let _ = this.update(cx, |pane, cx| {
                                if let Some(draft) = &mut pane.sign_draft
                                    && let Some(role) = draft.roles.get_mut(ix)
                                {
                                    role.allowed.retain(|held| *held != member_role);
                                    if checked {
                                        role.allowed.push(member_role);
                                    }
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .into_div(),
                    false,
                );
            }
            rows.push(card.child(ticks).into_any_element());
        }
        rows.push(
            div()
                .flex()
                .flex_wrap()
                .gap(theme::s_8())
                .child(
                    Button::new("sign-export", t!("project.sign_rules_export").to_string())
                        .key_stop()
                        .on_click(move |_, _, cx| {
                            let _ = export.update(cx, Self::export_sign_rules);
                        }),
                )
                .child(
                    Button::new("sign-import", t!("project.sign_rules_import").to_string())
                        .key_stop()
                        .on_click(move |_, window, cx| {
                            let _ =
                                import.update(cx, |pane, cx| pane.import_sign_rules(window, cx));
                        }),
                )
                .into_any_element(),
        );
        rows
    }

    fn add_sign_role(&mut self, cx: &mut Context<Self>) {
        let Some(mut rules) = self.collected_sign_rules(cx) else {
            return;
        };
        let n = rules.roles.len() + 1;
        rules.roles.push(SignRole {
            id: format!(
                "role-{n}-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            ),
            name: t!("project.role_new").to_string(),
            color: 0x1565C0,
            allowed: vec![Role::Admin],
        });
        self.fill_sign_inputs(&rules, cx);
        self.sign_draft = Some(rules);
        cx.notify();
    }

    fn remove_sign_role(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(mut rules) = self.collected_sign_rules(cx) else {
            return;
        };
        if rules.roles.len() < 2 || ix >= rules.roles.len() {
            return;
        }
        rules.roles.remove(ix);
        // The color picker stays with the role it was opened for.
        self.sign_pick = match self.sign_pick {
            Some(pick) if pick == ix => None,
            Some(pick) if pick > ix => Some(pick - 1),
            pick => pick,
        };
        self.fill_sign_inputs(&rules, cx);
        self.sign_draft = Some(rules);
        cx.notify();
    }

    /// The keys that move through the lines of the history, while it has the keyboard.
    fn scroll_history(&self, key: &gpui::Keystroke, cx: &mut Context<Self>) {
        let line = theme::h_row();
        let page = self.history_scroll.bounds().size.height - line;
        let end = self.history_scroll.max_offset().y;
        let mut at = self.history_scroll.offset();
        let y = match key.key.as_str() {
            _ if key.modifiers.modified() => return,
            "down" => at.y - line,
            "up" => at.y + line,
            "pagedown" => at.y - page,
            "pageup" => at.y + page,
            "home" => px(0.),
            "end" => Pixels::ZERO - end,
            _ => return,
        };
        at.y = y.max(Pixels::ZERO - end).min(px(0.));
        self.history_scroll.set_offset(at);
        cx.stop_propagation();
        cx.notify();
    }

    fn history_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.history_open;
        let mut col = div()
            .flex_none()
            .border_t_1()
            .border_color(theme::line())
            .px(theme::s_16())
            .py(theme::s_8())
            .flex()
            .flex_col()
            .gap(theme::s_4());
        if open {
            let mut lines = div()
                .id("project-history-lines")
                .max_h(theme::scaled_px(160.))
                .overflow_y_scroll()
                .track_scroll(&self.history_scroll)
                .a11y_lazy(gpui::Role::Group, || t!("project.history").into_owned())
                .key_stop()
                .on_key_down(cx.listener(|pane, event: &KeyDownEvent, _, cx| {
                    pane.scroll_history(&event.keystroke, cx);
                }))
                .flex()
                .flex_col()
                .gap(theme::s_4());
            if self.history.is_empty() && self.history_read != history::Read::Not {
                let waits = t!("info.loading").into_owned();
                lines = lines.child(
                    div()
                        .text_size(theme::fs_12())
                        .child(readable("project-history-waits", waits)),
                );
            }
            lines = lines.children(self.history_lack.clone().map(|lack| {
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::danger())
                    .debug_selector(|| "project-history-lack".to_owned())
                    .child(readable("project-history-lack", lack))
            }));
            for (ix, event) in self.history.iter().rev().take(12).enumerate() {
                let when = format_unix(&*self.shell, event.at);
                let line = history::history_line(event, &when, &self.project_steps);
                lines = lines.child(
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_subtle())
                        .debug_selector(|| format!("project-history-line-{ix}"))
                        .child(readable(("project-history-line", ix), line)),
                );
            }
            col = col.child(
                div()
                    .relative()
                    .child(lines)
                    .child(crate::scrollbar::scrollbar(
                        self.history_scroll.clone(),
                        Rc::clone(&self.history_bar),
                    )),
            );
        }
        let chevron = gpui::svg()
            .path(Icon::ChevronRight.path())
            .size(theme::scaled_px(12.))
            .text_color(theme::text_subtle());
        let chevron = if open {
            chevron
                .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25)))
                .into_any_element()
        } else {
            chevron.into_any_element()
        };
        col.child(
            div()
                .id("project-history")
                .debug_selector(|| "project-history".to_owned())
                .a11y_button(t!("project.history"))
                .a11y_open_close(open, cx.entity().downgrade(), |pane, _, cx| {
                    pane.history_open = !pane.history_open;
                    cx.notify();
                })
                .key_stop()
                .flex()
                .items_center()
                .gap(theme::s_6())
                .cursor_pointer()
                .text_color(theme::text_muted())
                .child(chevron)
                .child(t!("project.history").to_string())
                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                    pane.history_open = !pane.history_open;
                    cx.notify();
                })),
        )
        .into_any_element()
    }

    /// Asks for the system icons of the rows drawn.
    fn want_tree_icons(
        &mut self,
        items: &[(&TreeItem, usize)],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !system_icons_on() {
            return;
        }
        let Some(media) = crate::media::MediaStore::existing(cx) else {
            return;
        };
        if self.media_observe.is_none() {
            self.media_observe = Some(cx.observe(&media, |_, _, cx| cx.notify()));
        }
        let (window_id, view) = (window.window_handle().window_id(), cx.entity_id());
        media.update(cx, |store, cx| store.drawing(window_id, view, cx));
        let px =
            crate::media::icon_source_px(f32::from(theme::scaled_px(16.)), self.tree_icon_scale);
        let keys: Vec<crate::media::MediaKey> = items
            .iter()
            .filter_map(|(item, _)| tree_media_key(item, px))
            .collect();
        media.update(cx, |store, cx| store.want(view, keys, cx));
    }

    fn tree_icon(
        path: &Path,
        is_dir: bool,
        look: Option<arke_core::file_look::Look>,
        scale: f32,
        cx: &App,
    ) -> AnyElement {
        let side = theme::scaled_px(16.);
        let folder = look.is_none() && (is_dir || is_group_path(path));
        if system_icons_on()
            && let Some(key) = tree_icon_key(path, is_dir, look, scale)
            && let Some(media) = crate::media::MediaStore::existing(cx)
            && let Some(image) = media.read(cx).get(&key)
        {
            return img(image)
                .size(side)
                .flex_none()
                .object_fit(ObjectFit::Contain)
                .into_any_element();
        }
        if folder {
            crate::explorer::kind_icon(arke_core::filetype::FileKind::Folder, side)
        } else if let Some(look) = look {
            crate::file_icons::icon(look, side)
        } else {
            div().into_any_element()
        }
    }

    /// The drag that is over the tree now, from the tree itself, a file list or another program.
    fn tree_drag_now(&self, window: &Window, cx: &App) -> Option<TreeDrag> {
        if !self.takes_drops {
            return None;
        }
        let project = self.project.as_ref()?;
        if let Some(dest) = self.drop_on.clone() {
            let items = project_drag().lock().clone()?;
            let from = items.first()?;
            let over = self.drop_over.as_ref();
            if is_group_path(&dest)
                || items
                    .iter()
                    .any(|item| over == Some(item) || arke_core::path::is_within(&dest, item))
            {
                return None;
            }
            return Some(TreeDrag {
                moving: arke_core::path::is_within(from, &project.root)
                    && !window.modifiers().control,
                items,
                dest,
                over: self.drop_over.clone(),
                before: self.drop_before,
            });
        }
        if !cx.has_active_drag() {
            return None;
        }
        let place = crate::explorer::hovered_at(window.mouse_position(), cx)
            .filter(|place| place.decision.accepts)?;
        let over = place.key.strip_prefix(TREE_ROW_KEY).map(PathBuf::from);
        if over.is_none() && place.key != TREE_KEY && place.key != BODY_KEY {
            return None;
        }
        let dest = place.dest.clone()?;
        if !arke_core::path::is_within(&dest, &project.root) {
            return None;
        }
        let items = place.paths.to_vec();
        Some(TreeDrag {
            moving: false,
            before: over
                .as_ref()
                .is_some_and(|over| self.over_top_half(over, window)),
            items,
            dest,
            over,
        })
    }

    fn over_top_half(&self, row: &Path, window: &Window) -> bool {
        before_mid(
            &self.row_bounds,
            &row.display().to_string(),
            window.mouse_position().y,
        )
    }

    /// The dragged item as the tree would list it. One from outside is looked at in the
    /// background; until then it counts as a file.
    fn dragged_item(&mut self, from: &Path, cx: &mut Context<Self>) -> TreeItem {
        if let Some(item) = self.tree_item(from) {
            return item.clone();
        }
        let plain = || TreeItem {
            path: from.to_path_buf(),
            name: item_name(from),
            is_dir: false,
            size: 0,
            modified: None,
            children: Vec::new(),
            conflict_of: None,
        };
        if let Some((held, facts)) = &self.drag_facts
            && held == from
        {
            return facts.clone().unwrap_or_else(plain);
        }
        self.drag_facts = Some((from.to_path_buf(), None));
        let item = plain();
        let mut found = item.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    let meta = std::fs::metadata(&found.path).ok()?;
                    found.is_dir = meta.is_dir();
                    found.size = if found.is_dir { 0 } else { meta.len() };
                    found.modified = meta
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                        .map(|time| time.as_secs());
                    Some(found)
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                if let (Some(found), Some((held, facts))) = (found, &mut pane.drag_facts)
                    && *held == found.path
                {
                    *facts = Some(found);
                    cx.notify();
                }
            });
        })
        .detach();
        item
    }

    /// Where the line for the drag over the tree goes: the item is put into a copy of the tree the
    /// way a drop puts it there, and the line goes where the sorted and grouped rows then show it.
    fn landing(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Landing> {
        let drag = self.tree_drag_now(window, cx)?;
        let mut tree = self.tree.clone()?;
        // The line is for the first one: the others go under it.
        let mut item = self.dragged_item(drag.items.first()?, cx);
        let over = drag.over.as_deref();
        let before = self.drag_place_before(&drag.items, &drag.dest, over, drag.before);
        if drag.moving {
            for item in &drag.items {
                remove_tree_item(&mut tree, item);
            }
        }
        let folder = tree_item_mut(&mut tree, &drag.dest)?;
        // A stand-in name where the item's own is taken: the two rows must be told apart.
        let mut path = drag.dest.join(&item.name);
        if folder.children.iter().any(|held| held.path == path) {
            let ext = path.extension().map(std::ffi::OsStr::to_os_string);
            let mut name = path.file_stem().unwrap_or_default().to_os_string();
            name.push("\u{1}");
            path.set_file_name(name);
            if let Some(ext) = ext {
                path.set_extension(ext);
            }
        }
        item.path.clone_from(&path);
        let at = arke_project::landing_index(&folder.children, &item, before.as_deref());
        folder.children.insert(at, item);

        let real: HashSet<PathBuf> = self
            .visible_tree_rows()
            .into_iter()
            .map(|(row, _, _)| row)
            .collect();
        let mut rows = Vec::new();
        self.collect_row_depths(&self.arranged_tree(tree), 0, &mut rows);
        let Some(ix) = rows.iter().position(|(row, _)| *row == path) else {
            // Inside a closed folder: under the nearest folder that is shown.
            let row = drag.dest.ancestors().find(|dir| real.contains(*dir))?;
            let depth = rows.iter().find(|(held, _)| held == row)?.1;
            return Some(Landing {
                row: Some(row.to_path_buf()),
                below: true,
                depth: depth + 1,
                dest: row.to_path_buf(),
            });
        };
        let depth = rows[ix].1;
        let shown = |(row, _): &&(PathBuf, usize)| real.contains(row);
        let above = rows[..ix].iter().rev().find(shown).map(|(row, _)| row);
        let next = rows[ix + 1..].iter().find(shown).map(|(row, _)| row);
        // Of the two rows it goes between, the one under the pointer.
        let (row, below) = match (above, next) {
            (_, Some(next)) if drag.over.as_ref() == Some(next) => (Some(next), false),
            (Some(above), _) => (Some(above), true),
            (None, next) => (next, false),
        };
        Some(Landing {
            row: row.cloned(),
            below,
            depth,
            dest: drag.dest,
        })
    }

    fn collect_row_depths(&self, item: &TreeItem, depth: usize, rows: &mut Vec<(PathBuf, usize)>) {
        if depth > 0 {
            rows.push((item.path.clone(), depth));
            if item.is_dir && self.collapsed.contains(&item.path) {
                return;
            }
        }
        for child in &item.children {
            self.collect_row_depths(child, depth + 1, rows);
        }
    }

    /// The line where a drop lands, starting where the names of items at `depth` do.
    fn drop_line(&self, depth: usize) -> gpui::Div {
        let before_name: f32 = self
            .columns
            .iter()
            .take_while(|column| *column != "name")
            .map(|column| self.column_width(column))
            .sum();
        let gaps = self
            .columns
            .iter()
            .take_while(|column| *column != "name")
            .count();
        div()
            .debug_selector(|| "project-drop-line".to_owned())
            .absolute()
            .left(
                theme::scaled_px(before_name)
                    + theme::s_6() * gaps as f32
                    + theme::tree_indent() * depth.saturating_sub(1) as f32,
            )
            .right_0()
            .h(px(2.))
            .rounded(theme::r_4())
            .bg(theme::signal_line())
    }

    /// Files are let go on the tree: they are placed at the line once they are in the folder. A
    /// tree sorted by a column keeps its own order.
    fn note_drop(&mut self, dest: &Path, over: Option<&Path>, paths: &[PathBuf], window: &Window) {
        self.arriving = None;
        if paths.is_empty() || self.tree_is_sorted() {
            return;
        }
        let before = over.is_some_and(|over| self.over_top_half(over, window));
        self.arriving = Some(Arriving {
            dest: dest.to_path_buf(),
            names: paths.iter().map(|path| item_name(path)).collect(),
            before: self.drag_place_before(paths, dest, over, before),
        });
    }

    fn render_tree(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        self.apply_tree_layout(cx);
        let landing = self.landing(window, cx);
        let tree = self.tree.clone();
        let root = self
            .project
            .as_ref()
            .map(|project| arke_project::docs_dir(&project.root));
        let width = self.tree_width;
        let content = self.tree_content_width();
        let mut top_rows = 0;
        let mut col = div()
            .w(content)
            .min_w(content)
            .p(theme::s_8())
            .flex()
            .flex_col();
        if let Some(tree) = tree {
            let shown = self.arranged_tree(tree);
            let mut rows = Vec::new();
            self.list_tree_rows(&shown, 0, &mut rows);
            top_rows = shown.children.len();
            col = self.tree_rows(col, &rows, landing.as_ref(), window, cx);
        }
        let to_root = landing
            .as_ref()
            .is_some_and(|landing| root.as_ref() == Some(&landing.dest));
        if let Some(landing) = landing.filter(|landing| landing.row.is_none()) {
            col = col.child(div().relative().child(self.drop_line(landing.depth)));
        }
        // Always some room under the last row, also when the tree is longer than its place: what is
        // dropped there goes into the project itself.
        col = col.child(div().flex_none().h(theme::h_row_list()));
        let tree_el = self
            .read_tree(self.tree_scroll_area(root, col, cx), top_rows)
            .when(to_root, |tree| tree.bg(theme::signal_wash()));
        // The list clamps its offset only when it is laid out, after the header is built. When the
        // columns just got narrower, clamp it here so both move by the same amount this frame.
        let view = self.tree_scroll.bounds().size.width;
        let offset = self.tree_scroll.offset();
        if view > px(0.) {
            let x = offset.x.max((view - content).min(px(0.)));
            if x != offset.x {
                self.tree_scroll.set_offset(gpui::point(x, offset.y));
            }
        }
        let header_shift = self.tree_scroll.offset().x;
        let header = div().w_full().overflow_hidden().child(
            div()
                .w(content)
                .min_w(content)
                .ml(header_shift)
                .px(theme::s_8())
                .pt(theme::s_8())
                .child(self.tree_header(cx)),
        );
        div()
            .relative()
            .h_full()
            .w(width)
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(theme::line())
            .child(header)
            // The scrollbar is beside the list only: the header's last column is resized there.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(theme::scaled_px(0.))
                    .child(tree_el)
                    .children(self.tree_edge_scrollers(cx))
                    .child(crate::scrollbar::scrollbar(
                        self.tree_scroll.clone(),
                        Rc::clone(&self.tree_bar),
                    )),
            )
            .child(crate::scrollbar::hscrollbar(
                self.tree_scroll.clone(),
                Rc::clone(&self.tree_hbar),
            ))
            .into_any_element()
    }

    /// A drag held near the top or the bottom of the tree scrolls it: files from a list, and rows
    /// of a project's tree.
    fn tree_edge_scrollers(&self, cx: &Context<Self>) -> impl Iterator<Item = AnyElement> + use<> {
        let from_list = crate::explorer::edge_scroller(
            self.tree_scroll.clone(),
            crate::explorer::ScrollAxis::Vertical,
            cx,
        );
        let pane = cx.entity().downgrade();
        let rows = crate::explorer::own_edge_scroller(self.tree_scroll.clone(), move |_, cx| {
            pane.upgrade().is_some_and(|pane| {
                let pane = pane.read(cx);
                pane.dragging || (pane.drag_from.is_none() && project_drag().lock().is_some())
            })
        });
        from_list.into_iter().chain([rows])
    }

    /// A step or a group held near the top or the bottom of the checklist scrolls it.
    fn step_edge_scroller(&self, cx: &Context<Self>) -> AnyElement {
        let pane = cx.entity().downgrade();
        crate::explorer::own_edge_scroller(self.body_scroll.clone(), move |window, cx| {
            pane.upgrade().is_some_and(|pane| {
                let (pane, at) = (pane.read(cx), window.mouse_position());
                (pane.step_drag.is_some() || pane.group_drag.is_some())
                    // A press that slips a little is still a click.
                    && pane.step_drag_at.is_some_and(|from| {
                        (at.x - from.x).abs() > px(4.) || (at.y - from.y).abs() > px(4.)
                    })
            })
        })
    }

    /// Ends the drag of a step or a group once the button is let go, wherever that is.
    fn step_drag_end(cx: &Context<Self>) -> impl IntoElement + use<> {
        let pane = cx.entity().downgrade();
        gpui::canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let pane = pane.clone();
                    // What it was let go on takes it first.
                    window.defer(cx, move |_, cx| {
                        let _ = pane.update(cx, |pane, cx| {
                            pane.step_drag_at = None;
                            if pane.step_drag.take().is_some() | pane.group_drag.take().is_some() {
                                pane.step_drop = None;
                                pane.step_drop_group = None;
                                pane.group_drop = None;
                                cx.notify();
                            }
                        });
                    });
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn reveal_tree_path(&mut self, path: &Path) {
        let Some(root) = self.tree.as_ref().map(|tree| tree.path.clone()) else {
            return;
        };
        let mut walk = path.parent();
        while let Some(dir) = walk {
            if arke_core::path::same(dir, &root) {
                break;
            }
            self.collapsed
                .retain(|held| !arke_core::path::same(held, dir));
            walk = dir.parent();
        }
    }

    fn scroll_tree_to(&self, path: &Path) {
        let rows = self.visible_tree_rows();
        let Some(ix) = rows
            .iter()
            .position(|(row, _, _)| arke_core::path::same(row, path))
        else {
            return;
        };
        let stride = theme::h_row_list() + theme::s_2();
        // The space around the rows, which comes into view with the first one.
        let margin = theme::s_8();
        let top = stride * ix as f32;
        let offset = self.tree_scroll.offset();
        let view = self.tree_scroll.bounds().size.height;
        let shown_top = Pixels::ZERO - offset.y;
        let mut y = offset.y;
        if top + margin < shown_top || view <= px(0.) {
            y = Pixels::ZERO - top;
        } else if margin + top + stride > shown_top + view {
            y = view - (margin + top + stride);
        }
        let y = y
            .min(Pixels::ZERO)
            .max(Pixels::ZERO - self.tree_scroll.max_offset().y);
        self.tree_scroll.set_offset(gpui::point(offset.x, y));
    }

    fn tree_row_shown(&self, path: &Path) -> bool {
        let rows = self.visible_tree_rows();
        let Some(ix) = rows
            .iter()
            .position(|(row, _, _)| arke_core::path::same(row, path))
        else {
            return false;
        };
        let stride = theme::h_row_list() + theme::s_2();
        let top = theme::s_8() + stride * ix as f32;
        let view = self.tree_scroll.bounds().size.height;
        if view <= px(0.) {
            return false;
        }
        let shown_top = Pixels::ZERO - self.tree_scroll.offset().y;
        top >= shown_top && top + theme::h_row_list() <= shown_top + view + px(1.)
    }

    fn tree_scroll_area(
        &self,
        root: Option<PathBuf>,
        col: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut tree_el = div()
            .id("project-tree")
            .debug_selector(|| "project-tree".to_owned())
            .when(self.checklist.is_some(), |tree| {
                tree.track_focus(&self.areas.tree)
            })
            .size_full()
            .overflow_x_scroll()
            .overflow_y_scroll()
            .track_scroll(&self.tree_scroll);
        if let Some(root) = root.clone().filter(|_| self.takes_drops) {
            let pane = cx.entity().downgrade();
            let dest = root.clone();
            tree_el = tree_el.drop_target(
                DropPlace::folder(
                    root,
                    DropRole::ListBackground,
                    crate::spring::Target::Workspace(self.workspace.clone()),
                )
                .key(TREE_KEY)
                .on_land(move |paths, window, cx| {
                    let _ = pane.update(cx, |pane, _| pane.note_drop(&dest, None, paths, window));
                })
                .copy_default()
                .no_spring(),
            );
        }
        tree_el
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let root = root.clone();
                    move |pane, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        pane.tree_sub = None;
                        pane.tree_sub_at = None;
                        pane.menu = Some(TreeMenu {
                            at: event.position,
                            target: root.clone(),
                            is_dir: true,
                        });
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener({
                move |pane, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        pane.forget_drag(cx);
                        return;
                    }
                    if pane.drag_from.is_some()
                        && let Some(start) = pane.drag_at
                    {
                        let dx = (event.position.x - start.x).abs();
                        let dy = (event.position.y - start.y).abs();
                        if pane.dragging || dx > px(4.) || dy > px(4.) {
                            pane.dragging = true;
                            pane.drag_over_blank(root.as_ref(), event.position);
                            cx.notify();
                        }
                    } else if project_drag().lock().is_some() {
                        pane.drag_over_blank(root.as_ref(), event.position);
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|pane, _: &MouseUpEvent, window, cx| {
                    pane.finish_drag(window, cx);
                }),
            )
            .child(col)
    }

    /// The pointer of a drag is at `at` in the tree. Off the row it was over last, it is over the
    /// blank space, which is the project's own folder.
    /// Whether `y` is at an edge of a folder's row, where what is dropped goes next to the folder
    /// and not into it: this is how an item leaves the folder it is in when every row in view is a
    /// folder. The lower edge of an open folder is above what is in it, so it goes in.
    fn beside_folder(&self, folder: &Path, unfolded: bool, y: Pixels) -> bool {
        self.row_bounds
            .borrow()
            .get(&folder.display().to_string())
            .is_some_and(|row| {
                let edge = row.size.height / 4.;
                y < row.top() + edge || (!unfolded && y >= row.bottom() - edge)
            })
    }

    fn drag_over_blank(&mut self, root: Option<&PathBuf>, at: Point<Pixels>) {
        let under = |row: &PathBuf| {
            self.row_bounds
                .borrow()
                .get(&row.display().to_string())
                .is_some_and(|bounds| bounds.contains(&at))
        };
        let on_row = self.drop_over.as_ref().is_some_and(under);
        if !on_row {
            // As the drag starts, it is still on its own row.
            self.drop_over = self.drag_from.clone().filter(under);
            self.drop_on = root.cloned();
        } else if self.drop_on.is_none() {
            self.drop_on = root.cloned();
        }
    }

    fn tree_pane_measure(&self) -> impl IntoElement {
        let width = Rc::clone(&self.tree_pane_width);
        gpui::canvas(
            move |bounds, _, _| {
                let changed = (width.get() - bounds.size.width).abs() >= px(1.);
                width.set(bounds.size.width);
                changed
            },
            |_, changed, window, _| {
                if changed {
                    crate::redraw::after_this_frame(window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn render_tree_split(&self, cx: &mut Context<Self>) -> AnyElement {
        // Starts at the tree's border, so it doesn't cover the scrollbar at the tree's edge.
        let hit_w = theme::s_8();
        let hit = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(self.tree_width - px(1.))
            .w(hit_w)
            .occlude()
            .cursor_col_resize();
        let line = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(px(2.))
            .bg(theme::line());
        Splitter::new("project-tree-split-handle", gpui::CursorStyle::ResizeColumn)
            .dragging(self.tree_drag.is_some())
            .on_start(cx.listener(|pane, event: &MouseDownEvent, _, cx| {
                pane.tree_drag = Some((event.position.x, pane.tree_width));
                cx.notify();
            }))
            .on_double_click(cx.listener(|pane, _: &MouseDownEvent, _, cx| {
                pane.tree_width = theme::scaled_px(280.);
                pane.refit_columns_to_tree();
                pane.save_tree_width(cx);
                pane.save_tree_layout(cx);
                cx.notify();
            }))
            .on_drag(cx.listener(|pane, event: &MouseMoveEvent, window, cx| {
                pane.tree_limit = pane.current_tree_limit(window);
                if let Some((from_x, from_w)) = pane.tree_drag {
                    let next = (from_w + event.position.x - from_x)
                        .max(theme::scaled_px(180.))
                        .min(pane.tree_limit);
                    pane.tree_width = next;
                    pane.refit_columns_to_tree();
                    cx.notify();
                }
            }))
            .on_end(cx.listener(|pane, _: &DragEnd, _, cx| {
                pane.tree_drag = None;
                pane.refit_columns_to_tree();
                pane.save_tree_width(cx);
                pane.save_tree_layout(cx);
                cx.notify();
            }))
            .render(hit, line)
            .into_any_element()
    }

    fn save_tree_width(&self, cx: &mut Context<Self>) {
        let width = f32::from(self.tree_width) / f32::from(theme::scaled_px(1.));
        if let Some(store) = SettingsStore::try_global(cx) {
            store.update(cx, |store, cx| {
                store.update(|settings| settings.project_tree_width = width, cx);
            });
        }
    }

    fn tree_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = div()
            .id("project-tree-header")
            .debug_selector(|| "project-tree-header".to_owned())
            .h(theme::h_row())
            .flex()
            .items_center()
            .gap(theme::s_6())
            .text_size(theme::fs_12())
            .text_color(theme::text_subtle())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|pane, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    pane.column_menu = Some(event.position);
                    pane.menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|pane, _: &MouseUpEvent, _, cx| {
                    if let Some(from) = pane.column_drag.clone() {
                        let to = pane.column_drop.clone().unwrap_or(from);
                        pane.finish_column_drag(&to, cx);
                    }
                }),
            );
        let mut row = Choices::new(row).in_one_line();
        for column in &self.columns {
            row = row.choice(self.tree_header_cell(column, cx), false);
        }
        row.into_any_element()
    }

    fn tree_header_cell(&self, column: &str, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let label = column_label(column);
        let mark = if self.tree_sort == column {
            format!(" {}", self.sort_arrow())
        } else {
            String::new()
        };
        let drop_side = self.column_drop_side(column);
        let press_col = column.to_owned();
        let over_col = column.to_owned();
        let drop_col = column.to_owned();
        let sorted = column.to_owned();
        let key_col = column.to_owned();
        let pane = cx.entity().downgrade();
        let width = self.column_width(column);
        // About as wide as its letters are: where they don't fit, the name is told on hover.
        #[expect(clippy::cast_precision_loss, reason = "a name has a few letters")]
        let is_cut = label.chars().count() as f32 * 8. > width;
        let name = label.clone();
        div()
            .id(SharedString::from(format!("project-col-{column}")))
            .a11y_column_header(
                label.clone(),
                (self.tree_sort == column).then_some(!self.tree_sort_desc),
            )
            .a11y_on_click(move |_, cx| {
                let _ = pane.update(cx, |pane, cx| pane.sort_by_column(&sorted, cx));
            })
            .when(is_cut, |d| d.tooltip_below(name))
            .debug_selector({
                let column = column.to_owned();
                move || format!("project-col-{column}")
            })
            .relative()
            .w(theme::scaled_px(width))
            .min_w(theme::scaled_px(MIN_COLUMN_WIDTH))
            .max_w(theme::scaled_px(width))
            .h_full()
            .flex_none()
            .flex()
            .items_center()
            .when(column == "status", gpui::Styled::justify_center)
            .when(column != "status", gpui::Styled::justify_start)
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .truncate()
                    .child(format!("{label}{mark}")),
            )
            .child(self.column_resize_handle(column, cx))
            .when_some(drop_side, |d, right| {
                d.child(
                    div()
                        .id("project-col-drop-line")
                        .debug_selector(|| "project-col-drop-line".to_owned())
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(px(2.))
                        .bg(theme::signal())
                        .when(right, gpui::Styled::right_0)
                        .when(!right, gpui::Styled::left_0),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, event: &MouseDownEvent, _, _| {
                    pane.column_press = Some((press_col.clone(), event.position));
                    pane.column_moved = false;
                }),
            )
            .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                if pane.column_resize.is_some() {
                    return;
                }
                if let Some((from, start)) = pane.column_press.clone() {
                    let dx = (event.position.x - start.x).abs();
                    let dy = (event.position.y - start.y).abs();
                    if dx > px(4.) || dy > px(4.) {
                        pane.column_drag = Some(from);
                    }
                }
                if pane.column_drag.is_some() {
                    pane.column_drop = Some(over_col.clone());
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |pane, _: &MouseUpEvent, window, cx| {
                    pane.end_column_press(&drop_col, cx);
                    // After a click the keys are for the rows, as before it.
                    window.focus(&pane.focus, cx);
                }),
            )
            .child(self.measure_group(&format!("project-col-{column}")))
            .on_key_down(cx.listener(move |pane, event: &KeyDownEvent, _, cx| {
                pane.column_key(&key_col, event, cx);
            }))
    }

    fn column_resize_handle(&self, column: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let hit = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-7.))
            .w(theme::scaled_px(10.))
            .flex()
            .justify_center();
        let line = div()
            .w(px(1.))
            .h(theme::scaled_px(14.))
            .my_auto()
            .bg(theme::line());
        let dragging = self
            .column_resize
            .as_ref()
            .is_some_and(|(held, _, _)| held == column);
        let start_col = column.to_owned();
        let drag_col = column.to_owned();
        Splitter::new(
            SharedString::from(format!("project-col-resize-{column}")),
            gpui::CursorStyle::ResizeLeftRight,
        )
        .look(SplitLook::Subtle)
        .dragging(dragging)
        .on_start(cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            pane.column_press = None;
            pane.column_drag = None;
            pane.column_drop = None;
            pane.column_resize = Some((
                start_col.clone(),
                event.position.x,
                pane.column_width(&start_col),
            ));
            pane.resize_content = Some(pane.tree_content_width());
            cx.notify();
        }))
        .on_drag(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
            if let Some((held, from, start)) = pane.column_resize.clone()
                && held == drag_col
            {
                let scale = f32::from(theme::scaled_px(1.)).max(0.01);
                let painted = theme::scaled_px(start) + event.position.x - from;
                let next = (f32::from(painted) / scale).clamp(MIN_COLUMN_WIDTH, 480.);
                pane.column_user_sized.insert(held.clone());
                pane.column_widths.insert(held, next);
                cx.notify();
            }
        }))
        .on_end(cx.listener(|pane, _: &DragEnd, _, cx| {
            if pane.column_resize.take().is_some() {
                pane.resize_content = None;
                pane.save_tree_layout(cx);
                cx.notify();
            }
        }))
        .on_double_click(cx.listener({
            let column = column.to_owned();
            move |pane, _: &MouseDownEvent, _, cx| {
                pane.fit_column_to_contents(&column, cx);
            }
        }))
        .render(hit, line)
    }

    fn column_width(&self, column: &str) -> f32 {
        self.column_widths
            .get(column)
            .copied()
            .unwrap_or_else(|| default_column_width(column))
            .max(MIN_COLUMN_WIDTH)
    }

    fn column_drop_side(&self, column: &str) -> Option<bool> {
        let moved = self.column_drag.as_deref()?;
        let target = self.column_drop.as_deref()?;
        if target != column {
            return None;
        }
        column_drop_side_for(moved, target, &self.columns)
    }

    fn folder_chevron(
        &self,
        path: &Path,
        is_dir: bool,
        has_children: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The arrow's place stays empty without one, so siblings' icons line up.
        if !is_dir || !has_children {
            return div()
                .w(theme::scaled_px(16.))
                .h(theme::scaled_px(16.))
                .flex_none()
                .into_any_element();
        }
        let open = !self.collapsed.contains(path);
        let toggle = path.to_path_buf();
        div()
            .id(SharedString::from(format!(
                "project-fold-{}",
                path.display()
            )))
            .w(theme::scaled_px(16.))
            .h(theme::scaled_px(16.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                gpui::svg()
                    .path(Icon::ChevronRight.path())
                    .size(theme::scaled_px(12.))
                    .text_color(theme::text_subtle())
                    .when(open, |d| {
                        d.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25)))
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    pane.toggle_folder(&toggle, cx);
                }),
            )
            .into_any_element()
    }

    fn tree_cells(
        &self,
        item: &TreeItem,
        look: Option<arke_core::file_look::Look>,
        renaming: Option<Entity<TextInput>>,
        depth: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let path = item.path.as_path();
        let name = item.name.as_str();
        let is_dir = item.is_dir;
        let has_children = !item.children.is_empty();
        let mut cells = Vec::new();
        for column in &self.columns {
            cells.push(match column.as_str() {
                "status" => div()
                    .w(theme::scaled_px(self.column_width("status")))
                    .min_w(theme::scaled_px(MIN_COLUMN_WIDTH))
                    .max_w(theme::scaled_px(self.column_width("status")))
                    .flex_none()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.status_cell(path))
                    .into_any_element(),
                "name" => {
                    let icon = Self::tree_icon(path, is_dir, look, self.tree_icon_scale, cx);
                    let selected = self.selected.as_deref() == Some(path);
                    let label = if let Some(input) = renaming.clone() {
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(crate::place_names::rename_box(input))
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(selected, |d| d.font_weight(theme::FW_STRONG))
                            .child(name.to_owned())
                            .into_any_element()
                    };
                    let chevron = self.folder_chevron(path, is_dir, has_children, cx);
                    let indent = theme::tree_indent() * depth.saturating_sub(1) as f32;
                    // A box is never laid out narrower than its own padding, so the indent goes on
                    // an inner row: on the cell, a deep row would stop shrinking before its header.
                    div()
                        .debug_selector({
                            let name = name.to_owned();
                            move || format!("project-cell-name-{name}")
                        })
                        .w(theme::scaled_px(self.column_width("name")))
                        .min_w(theme::scaled_px(MIN_COLUMN_WIDTH))
                        .max_w(theme::scaled_px(self.column_width("name")))
                        .flex_none()
                        .overflow_hidden()
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(theme::s_6())
                                .pl(indent)
                                .child(chevron)
                                .child(
                                    div()
                                        .debug_selector({
                                            let name = name.to_owned();
                                            move || format!("project-icon-{name}")
                                        })
                                        .flex_none()
                                        .child(icon),
                                )
                                .child(label)
                                .children(self.second_version_text(path).map(|said| {
                                    let tip = Box::new(move |_: &App| said.clone().into());
                                    step_mark(
                                        format!("project-version-{name}"),
                                        Some((Icon::VersionConflict, theme::danger(), tip)),
                                    )
                                }))
                                .when(self.judged().hides_item(path), |row| {
                                    let mark = Self::hidden_item_mark(path, cx);
                                    row.text_color(theme::text_subtle()).child(step_mark(
                                        format!("project-hidden-{name}"),
                                        Some(mark),
                                    ))
                                }),
                        )
                        .into_any_element()
                }
                "tags" => self.tags_cell(path, window),
                "signed" => self.text_cell("signed", self.signed_label(path), theme::text_muted()),
                "type" => {
                    self.text_cell("type", item_type_label(path, is_dir), theme::text_subtle())
                }
                "path" => self.text_cell("path", path.display().to_string(), theme::text_subtle()),
                "size" => {
                    self.text_cell("size", self.size_label(path, is_dir), theme::text_subtle())
                }
                "modified" => {
                    self.text_cell("modified", self.modified_label(path), theme::text_subtle())
                }
                _ => div().into_any_element(),
            });
        }
        cells
    }

    /// A column that is one line of small text, cut off at the column's width.
    fn text_cell(&self, column: &str, text: String, color: gpui::Rgba) -> AnyElement {
        let width = theme::scaled_px(self.column_width(column));
        div()
            .w(width)
            .min_w(theme::scaled_px(MIN_COLUMN_WIDTH))
            .max_w(width)
            .flex_none()
            .overflow_hidden()
            .flex()
            .justify_start()
            .truncate()
            .text_size(theme::fs_12())
            .text_color(color)
            .child(text)
            .into_any_element()
    }

    /// What the column of states says of `path`: a sign, its color and what it stands for.
    fn status_of(&self, path: &Path) -> Option<(String, gpui::Rgba, String)> {
        let mark = self.integrity_of(path);
        Some(match mark {
            Some(arke_project::ItemIntegrity::AlteredAfterSignOff {
                sign,
                how: arke_project::HowChanged::Results,
                ..
            }) => (
                "!".to_owned(),
                theme::diff_changed(),
                t!(
                    "project.status_results_after",
                    who = sign.name,
                    signed = format_unix(&*self.shell, sign.at)
                )
                .into_owned(),
            ),
            Some(arke_project::ItemIntegrity::AlteredAfterSignOff {
                sign,
                at,
                name,
                changed_at,
                how,
                ..
            }) => {
                let who = sign.name;
                let signed = format_unix(&*self.shell, sign.at);
                let changer = if name.trim().is_empty() {
                    t!("project.status_unknown").to_string()
                } else {
                    name
                };
                let since =
                    format_unix(&*self.shell, if changed_at == 0 { at } else { changed_at });
                let said = if how == arke_project::HowChanged::WhileOpen {
                    t!(
                        "project.status_open_after",
                        who = who,
                        signed = signed,
                        changer = changer,
                        changed = since
                    )
                } else {
                    t!(
                        "project.status_altered_after",
                        who = who,
                        signed = signed,
                        changer = changer,
                        changed = since
                    )
                };
                ("!".to_owned(), theme::diff_changed(), said.into_owned())
            }
            Some(arke_project::ItemIntegrity::Altered {
                at, modified, name, ..
            }) => (
                "✕".to_owned(),
                theme::danger(),
                t!(
                    "project.status_altered",
                    who = if name.trim().is_empty() {
                        t!("project.status_unknown").to_string()
                    } else {
                        name
                    },
                    when = format_unix(&*self.shell, if modified == 0 { at } else { modified })
                )
                .into_owned(),
            ),
            Some(arke_project::ItemIntegrity::Signed(_)) => self.signed_tick(path),
            _ => {
                if self.shown_marks(path).is_empty() {
                    return None;
                }
                self.signed_tick(path)
            }
        })
    }

    fn status_cell(&self, path: &Path) -> AnyElement {
        let Some((symbol, color, tip)) = self.status_of(path) else {
            return div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .into_any_element();
        };
        div()
            .id(SharedString::from(format!("status-{}", path.display())))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(color)
            .tooltip_below(tip)
            .child(symbol)
            .into_any_element()
    }

    fn integrity_of(&self, path: &Path) -> Option<arke_project::ItemIntegrity> {
        let root = self.project.as_ref()?.root.as_path();
        let held = self.integrity.get(&item_key(root, path)).cloned();
        if held.is_none() && self.path_is_dir(path) {
            return self
                .sign_marks(path)
                .iter()
                .max_by_key(|mark| mark.at)
                .cloned()
                .map(arke_project::ItemIntegrity::Signed);
        }
        held
    }

    /// The tags of an item: with their names, or as small signs where there is no room for those
    /// of several.
    fn tags_cell(&self, path: &Path, window: &Window) -> AnyElement {
        let tags = self.file_tags_of(path);
        let width = f32::from(theme::scaled_px(self.column_width("tags")));
        let gap = f32::from(theme::s_4());
        let dot = f32::from(theme::scaled_px(8.));
        let wide = |tag: &ProjectTag| {
            let (size, weight) = (theme::fs_12(), gpui::FontWeight::NORMAL);
            let text = crate::explorer::text_width(window, &tag_name(tag), size, weight);
            // The chip has its edges and the dot of its color beside the name.
            f32::from(text) + dot + gap * 3.
        };
        let all: f32 = tags.iter().map(|tag| wide(tag) + gap).sum();
        if tags.len() > 1 && all - gap > width {
            let names: Vec<String> = tags.iter().map(tag_name).collect();
            let id = format!("tree-tags-{}", path.display());
            return tag_marks(&tags, TREE_TAG_MARK, self.column_width("tags"))
                .id(SharedString::from(id))
                .w(px(width))
                .flex_none()
                .overflow_hidden()
                .px(theme::s_4())
                .tooltip_below(names.join("\n"))
                .into_any_element();
        }
        let mut row = div()
            .w(theme::scaled_px(self.column_width("tags")))
            .min_w(theme::scaled_px(MIN_COLUMN_WIDTH))
            .max_w(theme::scaled_px(self.column_width("tags")))
            .flex_none()
            .flex()
            .items_center()
            .justify_start()
            .gap(theme::s_4())
            .overflow_hidden();
        for tag in tags {
            // Cut off by the cell, never squeezed: a chip that shrinks wraps its name onto more
            // lines, and the text jumps up and down while the column is dragged.
            row = row.child(
                div()
                    .flex()
                    .flex_none()
                    .whitespace_nowrap()
                    .items_center()
                    .gap(theme::s_4())
                    .px(theme::s_4())
                    .rounded(theme::r_8())
                    .text_size(theme::fs_12())
                    .child(
                        div()
                            .flex_none()
                            .w(theme::scaled_px(8.))
                            .h(theme::scaled_px(8.))
                            .rounded(theme::r_8())
                            .bg(tag_ink(tag.color)),
                    )
                    .child(project_tag(&tag)),
            );
        }
        row.into_any_element()
    }

    fn file_tags_of(&self, path: &Path) -> Vec<ProjectTag> {
        let Some(project) = &self.project else {
            return Vec::new();
        };
        let key = path
            .strip_prefix(&project.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let ids = project
            .state
            .file_tags
            .get(&key)
            .cloned()
            .unwrap_or_default();
        ids.into_iter()
            .filter_map(|id| project.state.tags.iter().find(|tag| tag.id == id).cloned())
            .collect()
    }

    fn file_tag_label(&self, path: &Path) -> String {
        self.file_tags_of(path)
            .into_iter()
            .map(|tag| tag.name)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn refresh_lists(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        self.refresh_token = self.refresh_token.wrapping_add(1);
        let (token, began) = (self.refresh_token, self.reload_token);
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn({
                    let root = root.clone();
                    async move {
                        let lists = library::with_trials(arke_project::list_checklists(&root));
                        let steps = arke_project::steps_in(&lists);
                        (lists, steps, arke_project::load_project(&root).ok())
                    }
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                // What began later and is there already, or will be, is newer.
                if token != pane.refresh_token || pane.reload_applied > began {
                    return;
                }
                let changed = pane.lists.set(loaded.0);
                pane.project_steps = loaded.1;
                if let (Some(project), Some(fresh)) = (&mut pane.project, loaded.2) {
                    project.state = fresh.state;
                }
                if changed && pane.is_searching(cx) {
                    pane.run_search(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn step_tag_row(&self, step: &arke_project::Step) -> Option<AnyElement> {
        if step.tags.is_empty() {
            return None;
        }
        let tags = self.project.as_ref()?;
        let mut row = div().flex().flex_wrap().gap(theme::s_4());
        let mut names = Vec::new();
        for id in &step.tags {
            if let Some(tag) = tags.state.tags.iter().find(|tag| tag.id == *id) {
                names.push(tag.name.as_str());
                let look = project_tag(tag);
                row = row.child(look.px(theme::s_6()).text_size(theme::fs_12()));
            }
        }
        let said = format!("{}: {}", column_label("tags"), names.join(", "));
        let id = format!("step-tags-{}", step.id);
        Some(spoken::text_line(id, row, said))
    }

    fn open_tag_dialog(&mut self, target: TagTarget, window: &mut Window, cx: &mut Context<Self>) {
        // A file's tags belong to the project, not to the checklist's author mode.
        if matches!(target, TagTarget::Files(_)) {
            if !self.may_by_role(ChecklistRight::RulesTags, cx) {
                self.error = Some(t!("project.checklist_locked").to_string());
                cx.notify();
                return;
            }
        } else if self.author_refused(ChecklistRight::RulesTags, cx) {
            return;
        }
        let selected = match &target {
            TagTarget::Files(paths) => paths
                .iter()
                .flat_map(|path| self.file_tags_of(path))
                .map(|tag| tag.id)
                .collect(),
            TagTarget::Step(step_id) => self
                .checklist
                .as_ref()
                .and_then(|list| list.step(step_id))
                .map_or_default(|step| step.tags.iter().copied().collect()),
            TagTarget::Steps(ids) => {
                let mut union = std::collections::BTreeSet::new();
                if let Some(list) = &self.checklist {
                    for step_id in ids {
                        if let Some(step) = list.step(step_id) {
                            union.extend(step.tags.iter().copied());
                        }
                    }
                }
                union.into_iter().collect()
            }
            TagTarget::Group(group_id) => self
                .checklist
                .as_ref()
                .and_then(|list| list.groups.iter().find(|group| group.id == *group_id))
                .map_or_default(|group| group.tags.iter().copied().collect()),
            TagTarget::Cells { step, cells } => {
                let step = self.checklist.as_ref().and_then(|list| list.step(step));
                let table = step.and_then(|step| step.table.as_ref());
                let tags = cells.iter().filter_map(|id| {
                    let cell = table?.row(&id.row)?.cells.get(&id.column)?;
                    Some(&cell.tags)
                });
                tags.flatten().copied().collect()
            }
        };
        let name = cx.new(|cx| TextInput::new(t!("project.tags_name").to_string(), cx).key_stop());
        let hex = cx.new(|cx| {
            let mut input = TextInput::new("#RRGGBB", cx).key_stop();
            input.set_text(format!("#{:06X}", theme::ACCENT_PRESETS[0].1), cx);
            input
        });
        for input in [&name, &hex] {
            cx.subscribe_in(input, window, |pane, input, event, window, cx| {
                let dialog = pane.tag_dialog.as_ref();
                let is_name = dialog.is_some_and(|dialog| dialog.name == *input);
                match event {
                    InputEvent::Cancel => pane.close_tag_dialog(window, cx),
                    InputEvent::Confirm if is_name => pane.add_project_tag(window, cx),
                    // The button that adds the tag wants a name.
                    InputEvent::Changed if is_name => cx.notify(),
                    _ => {}
                }
            })
            .detach();
        }
        window.focus(&name.read(cx).focus_handle(cx), cx);
        let tags = self.project.iter().flat_map(|held| &held.state.tags);
        let widest = tags
            .map(|tag| field_text_width(&tag.name, window))
            .fold(px(0.), Pixels::max);
        let scale = f32::from(theme::scaled_px(1.)).max(0.1);
        let width = (f32::from(widest) / scale + 100.).clamp(460., 720.);
        self.open_frame(frame::FrameOf::Tags, width, cx);
        self.tag_dialog = Some(TagDialog {
            target,
            selected,
            touched: HashSet::new(),
            adding: false,
            applies: false,
            name,
            emoji: String::new(),
            color: theme::ACCENT_PRESETS[0].1,
            page: TagPage::Form,
            gallery: ScrollHandle::new(),
            spectrum: Spectrum::new(theme::ACCENT_PRESETS[0].1),
            hex,
            _hex: None,
        });
        self.menu = None;
        self.step_menu = None;
        cx.notify();
    }

    fn tag_color_changed(&mut self, change: ColorChange, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.tag_dialog else {
            return;
        };
        let rgb = dialog.spectrum.apply(change);
        dialog.color = rgb;
        dialog
            .hex
            .update(cx, |input, cx| input.set_text(format!("#{rgb:06X}"), cx));
        cx.notify();
    }

    fn open_tag_gallery(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.tag_dialog {
            dialog.page = TagPage::Gallery;
            cx.notify();
        }
    }

    fn open_tag_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.tag_dialog else {
            return;
        };
        dialog.spectrum.adopt(dialog.color);
        let hex = format!("#{:06X}", dialog.color);
        dialog.hex.update(cx, |input, cx| input.set_text(hex, cx));
        dialog.page = TagPage::Color;
        window.focus(&dialog.hex.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    fn accept_tag_picker(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.tag_dialog else {
            return;
        };
        if matches!(dialog.page, TagPage::Color) {
            let Some(rgb) = parse_hex(dialog.hex.read(cx).text()) else {
                return;
            };
            dialog.color = rgb;
            remember_color(rgb, cx);
        }
        dialog.page = TagPage::Form;
        cx.notify();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the tag dialog lists name, emoji, colors, the gallery and the color picker"
    )]
    fn render_tag_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.tag_dialog.as_ref()?;
        if matches!(dialog.page, TagPage::Gallery) {
            return Some(self.render_tag_gallery(cx));
        }
        if matches!(dialog.page, TagPage::Color) {
            return Some(self.render_tag_color(window, cx));
        }
        if let TagPage::Delete(id, uses) = dialog.page
            && let Some(asks) = self.render_delete_tag(id, uses, cx)
        {
            return Some(asks);
        }
        let focused = dialog.name.focus_handle(cx).is_focused(window);
        let adding = dialog.adding;
        let this = cx.entity().downgrade();
        let save = this.clone();
        let close = this.clone();
        let add = this.clone();
        let mut card = div()
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(grown_project_field(
                &dialog.name,
                focused,
                240.,
                360.,
                window,
                cx,
            ));
        let emojis = div().flex().flex_wrap().gap(theme::s_4());
        let mut emojis = Choices::new(spoken::one_of("tag-emojis", emojis, t!("tag_editor.emoji")));
        for (ix, emoji) in TAG_EMOJIS.into_iter().enumerate() {
            let on = dialog.emoji == emoji;
            let one = div().id(SharedString::from(format!("tag-emoji-{ix}")));
            emojis = emojis.choice(
                spoken::choice(one, on, || emoji.to_owned())
                    .debug_selector(move || format!("tag-emoji-{ix}"))
                    .px(theme::s_6())
                    .py(theme::s_4())
                    .rounded(theme::r_8())
                    .cursor_pointer()
                    .when(on, |d| d.bg(theme::signal_wash()))
                    .child(emoji)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut pane.tag_dialog {
                            dialog.choose_emoji(emoji);
                            cx.notify();
                        }
                    })),
                on,
            );
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(emojis)
                .child(
                    Button::new("tag-more", t!("tag_editor.more").to_string())
                        .key_stop()
                        .on_click(
                            cx.listener(|pane, _: &ClickEvent, _, cx| pane.open_tag_gallery(cx)),
                        ),
                ),
        );
        let colors = div().flex().flex_wrap().gap(theme::s_4());
        let mut colors = Choices::new(spoken::one_of("tag-colors", colors, t!("tag_editor.color")));
        for (ix, rgb) in color_choices(cx).into_iter().enumerate() {
            let on = dialog.color == rgb;
            let one = swatch(rgb, 18., on).id(SharedString::from(format!("tag-color-{ix}")));
            colors = colors.choice(
                spoken::choice(one, on, || spoken::color_name(rgb)).on_click(cx.listener(
                    move |pane, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut pane.tag_dialog {
                            dialog.color = rgb;
                            remember_color(rgb, cx);
                            cx.notify();
                        }
                    },
                )),
                on,
            );
        }
        card = card
            .child(t!("tag_editor.color").to_string())
            .child(colors)
            .child(
                Button::new("tag-custom", t!("settings.selection_picker").to_string())
                    .key_stop()
                    .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                        pane.open_tag_color(window, cx);
                    })),
            )
            .child(
                Button::new("tag-add", t!("project.tags_add").to_string())
                    .key_stop()
                    .disabled(adding || dialog.name.read(cx).text().trim().is_empty())
                    .on_click(move |_, window, cx| {
                        let _ = add.update(cx, |pane, cx| pane.add_project_tag(window, cx));
                    }),
            );
        if let Some(project) = &self.project {
            if project.state.tags.is_empty() {
                card = card.child(div().text_color(theme::text_muted()).child(readable(
                    "words-tags-empty",
                    t!("project.tags_empty").to_string(),
                )));
            }
            let mut tags = div()
                .flex()
                .flex_wrap()
                .gap_x(theme::s_16())
                .gap_y(theme::s_8());
            for tag in &project.state.tags {
                let on = dialog.selected.contains(&tag.id);
                let id = tag.id;
                let toggle = this.clone();
                let pick = Checkbox::new(
                    SharedString::from(format!("tag-pick-{id}")),
                    tag.name.clone(),
                    on,
                )
                .child(project_tag(tag))
                .min_w_0()
                .key_stop()
                .on_toggle(move |checked, _, cx| {
                    let _ = toggle.update(cx, |pane, cx| {
                        if let Some(dialog) = &mut pane.tag_dialog {
                            dialog.touched.insert(id);
                            if checked {
                                dialog.selected.insert(id);
                            } else {
                                dialog.selected.remove(&id);
                            }
                            cx.notify();
                        }
                    });
                });
                tags = tags.child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(theme::s_4())
                        .child(pick)
                        .child(Self::delete_tag_button(id, adding, cx)),
                );
            }
            card = card.child(tags);
        }
        let foot = div()
            .flex()
            .gap(theme::s_8())
            .child(
                Button::new("tag-save", t!("project.tags_apply").to_string())
                    .disabled(adding)
                    .key_stop()
                    .variant(ButtonVariant::Primary)
                    .on_click(move |_, window, cx| {
                        let _ = save.update(cx, |pane, cx| pane.save_tag_dialog(window, cx));
                    }),
            )
            .child(
                Button::new("tag-close", t!("project.cancel").to_string())
                    .key_stop()
                    .on_click(move |_, _, cx| {
                        let _ = close.update(cx, |pane, cx| {
                            pane.tag_dialog = None;
                            cx.notify();
                        });
                    }),
            );
        let head = div()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(t!("project.tags_title").to_string());
        let parts = [
            head.into_any_element(),
            card.into_any_element(),
            foot.into_any_element(),
        ];
        let (of, name) = (frame::FrameOf::Tags, "project-tag-dialog");
        let dialog = Self::framed(of, &self.tag_frame, name, parts, cx);
        let dialog = spoken::dialog(dialog, t!("project.tags_title"));
        let dialog = dialog.on_key_down(cx.listener(|pane, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                pane.close_tag_dialog(window, cx);
            }
        }));
        Some(dialog.into_any_element())
    }

    /// Escape: from the emojis or the colors back to the tags, from there out of the dialog.
    fn close_tag_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.tag_dialog {
            Some(dialog) if !matches!(dialog.page, TagPage::Form) => {
                dialog.page = TagPage::Form;
                window.focus(&dialog.name.focus_handle(cx), cx);
            }
            _ => {
                self.tag_dialog = None;
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }

    fn render_tag_gallery(&self, cx: &mut Context<Self>) -> AnyElement {
        let dialog = self.tag_dialog.as_ref();
        let selected = dialog.map_or("", |dialog| dialog.emoji.as_str());
        let grid = spoken::one_of("project-tag-gallery", div(), t!("tag_editor.emoji"))
            .flex()
            .flex_wrap()
            .gap(theme::s_4())
            .max_h(theme::scaled_px(280.))
            .overflow_y_scroll();
        let mut grid = Choices::new(grid);
        if let Some(dialog) = dialog {
            grid = grid.scrolls_with(&dialog.gallery);
        }
        for (ix, emoji) in tag_gallery().enumerate() {
            let on = selected == emoji;
            let one = div().id(SharedString::from(format!("tag-gallery-{ix}")));
            grid = grid.choice(
                spoken::choice(one, on, || emoji.to_owned())
                    .px(theme::s_6())
                    .py(theme::s_4())
                    .rounded(theme::r_8())
                    .cursor_pointer()
                    .when(on, |d| d.bg(theme::signal_wash()))
                    .child(emoji)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        if let Some(dialog) = &mut pane.tag_dialog {
                            dialog.choose_emoji(emoji);
                            dialog.page = TagPage::Form;
                            cx.notify();
                        }
                    })),
                on,
            );
        }
        tag_overlay(spoken::dialog(
            div()
                .id("project-tag-gallery-card")
                .debug_selector(|| "project-tag-gallery-card".to_owned())
                .occlude()
                .w(theme::scaled_px(420.))
                .p(theme::s_16())
                .rounded(theme::r_8())
                .bg(theme::overlay())
                .shadow(theme::elev_3())
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(t!("tag_editor.emoji").to_string())
                .child(div().relative().child(grid).children(dialog.map(|dialog| {
                    crate::scrollbar::scrollbar(dialog.gallery.clone(), Rc::clone(&self.tag_bar))
                })))
                .child(
                    div()
                        .flex()
                        .gap(theme::s_8())
                        .child(
                            Button::new(
                                "tag-gallery-done",
                                t!("settings.selection_done").to_string(),
                            )
                            .key_stop()
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(
                                |pane, _: &ClickEvent, _, cx| {
                                    if let Some(dialog) = &mut pane.tag_dialog {
                                        dialog.page = TagPage::Form;
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                        .child(
                            Button::new("tag-gallery-back", t!("project.cancel").to_string())
                                .key_stop()
                                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                                    if let Some(dialog) = &mut pane.tag_dialog {
                                        dialog.page = TagPage::Form;
                                        cx.notify();
                                    }
                                })),
                        ),
                ),
            t!("tag_editor.emoji"),
        ))
    }

    fn render_tag_color(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = self.tag_dialog.as_ref() else {
            return div().into_any_element();
        };
        tag_overlay(spoken::dialog(
            div()
                .id("project-tag-color-card")
                .debug_selector(|| "project-tag-color-card".to_owned())
                .occlude()
                .p(theme::s_16())
                .rounded(theme::r_8())
                .bg(theme::overlay())
                .shadow(theme::elev_3())
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(t!("settings.selection_picker").to_string())
                .child(dialog.spectrum.controls(
                    &dialog.hex,
                    "project-tag-color",
                    window,
                    cx,
                    Self::tag_color_changed,
                ))
                .child(
                    div()
                        .flex()
                        .gap(theme::s_8())
                        .child(
                            Button::new(
                                "tag-color-done",
                                t!("settings.selection_done").to_string(),
                            )
                            .key_stop()
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(
                                |pane, _: &ClickEvent, _, cx| {
                                    pane.accept_tag_picker(cx);
                                },
                            )),
                        )
                        .child(
                            Button::new("tag-color-back", t!("project.cancel").to_string())
                                .key_stop()
                                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                                    if let Some(dialog) = &mut pane.tag_dialog {
                                        dialog.page = TagPage::Form;
                                        cx.notify();
                                    }
                                })),
                        ),
                ),
            t!("settings.selection_picker"),
        ))
    }

    fn add_project_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.tag_dialog.as_mut().filter(|dialog| !dialog.adding) else {
            return;
        };
        let name = dialog.name.read(cx).text().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let emoji = dialog.emoji.clone();
        let color = dialog.color;
        remember_color(color, cx);
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        dialog.adding = true;
        // Another dialog may be open by the time it is there.
        let field = dialog.name.entity_id();
        cx.notify();
        let actor = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx
                .background_spawn({
                    let root = root.clone();
                    async move {
                        arke_project::save_project_tag(&root, &actor, None, &name, &emoji, color)
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                let dialog = pane.tag_dialog.as_mut();
                let mut applies = false;
                if let Some(dialog) = dialog.filter(|dialog| dialog.name.entity_id() == field) {
                    dialog.adding = false;
                    applies = std::mem::take(&mut dialog.applies);
                }
                match saved {
                    Ok(state) => {
                        if let Some(project) = &mut pane.project {
                            project.state = state.clone();
                        }
                        if let Some(dialog) = &mut pane.tag_dialog
                            && dialog.name.entity_id() == field
                            && let Some(tag) = state.tags.last()
                        {
                            dialog.selected.insert(tag.id);
                            dialog.touched.insert(tag.id);
                            // The next one begins without an emoji too.
                            dialog.emoji.clear();
                            dialog
                                .name
                                .update(cx, |input, cx| input.set_text(String::new(), cx));
                            window.focus(&dialog.name.focus_handle(cx), cx);
                        }
                        if applies {
                            pane.save_tag_dialog(window, cx);
                        }
                        cx.notify();
                    }
                    Err(error) => {
                        pane.error = Some(error_text(&error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn save_tag_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A tag that is typed and not added yet is meant as well.
        if let Some(dialog) = &mut self.tag_dialog
            && !dialog.name.read(cx).text().trim().is_empty()
        {
            dialog.applies = true;
            self.add_project_tag(window, cx);
            return;
        }
        let Some(dialog) = self.tag_dialog.take() else {
            return;
        };
        let tags: Vec<u64> = dialog.selected.iter().copied().collect();
        let touched: Vec<u64> = dialog.touched.into_iter().collect();
        match dialog.target {
            TagTarget::Files(paths) => {
                let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
                    return;
                };
                let actor = actor(cx);
                cx.spawn(async move |this, cx| {
                    let saved = cx
                        .background_spawn({
                            let root = root.clone();
                            async move {
                                let touched = Some(touched.as_slice());
                                let mut state = None;
                                for path in &paths {
                                    let now = arke_project::set_file_tags(
                                        &root, path, &tags, touched, &actor,
                                    )?;
                                    state = Some(now);
                                }
                                Ok::<_, arke_project::Error>(state)
                            }
                        })
                        .await;
                    let _ = this.update(cx, |pane, cx| match saved {
                        Ok(state) => {
                            if let (Some(project), Some(state)) = (&mut pane.project, state) {
                                project.state = state;
                            }
                            if pane.is_searching(cx) {
                                pane.run_search(cx);
                            }
                            cx.notify();
                        }
                        Err(error) => {
                            pane.error = Some(error_text(&error));
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            TagTarget::Step(step_id) => self.tag_steps(vec![step_id], tags, touched, window, cx),
            TagTarget::Steps(ids) => self.tag_steps(ids, tags, touched, window, cx),
            TagTarget::Group(group_id) => {
                self.edit_checklist(ChecklistRight::RulesTags, window, cx, move |path, actor| {
                    arke_project::set_group_tags(path, &group_id, &tags, Some(&touched), actor)
                });
            }
            TagTarget::Cells { step, cells } => {
                self.edit_checklist(ChecklistRight::RulesTags, window, cx, move |path, actor| {
                    let touched = Some(touched.as_slice());
                    arke_project::set_cell_tags(path, &step, &cells, &tags, touched, actor)
                });
            }
        }
        cx.notify();
    }

    fn tag_steps(
        &mut self,
        ids: Vec<String>,
        tags: Vec<u64>,
        touched: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_checklist(ChecklistRight::RulesTags, window, cx, move |path, actor| {
            let steps: Vec<_> = ids.into_iter().map(|id| (id, tags.clone())).collect();
            arke_project::set_step_tags(path, &steps, Some(&touched), actor)
        });
    }

    fn signed_label(&self, path: &Path) -> String {
        let rules = self
            .project
            .as_ref()
            .map_or_default(|project| project.state.sign_rules.clone());
        let mut people: Vec<(String, String, Vec<String>)> = Vec::new();
        for mark in self.shown_marks(path) {
            let name = if mark.name.trim().is_empty() {
                mark.initials.clone()
            } else {
                mark.name.clone()
            };
            let role = sign_name(&rules, mark);
            let key = if mark.account.trim().is_empty() {
                name.clone()
            } else {
                mark.account.clone()
            };
            if let Some((_, _, roles)) = people.iter_mut().find(|(held, _, _)| held == &key) {
                if !roles.iter().any(|held| held == &role) {
                    roles.push(role);
                }
            } else {
                people.push((key, name, vec![role]));
            }
        }
        people
            .into_iter()
            .map(|(_, name, roles)| format!("{name} ({})", roles.join(", ")))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn sign_marks(&self, path: &Path) -> &[arke_project::ItemSignOff] {
        let Some(root) = self.project.as_ref().map(|project| project.root.as_path()) else {
            return &[];
        };
        self.signoffs
            .get(&item_key(root, path))
            .map_or(&[], Vec::as_slice)
    }

    fn signoff_of(&self, path: &Path) -> Option<&arke_project::ItemSignOff> {
        self.shown_marks(path).iter().max_by_key(|mark| mark.at)
    }

    fn file_preview_open(&self, cx: &App) -> bool {
        !self.is_searching(cx)
            && !self.alone
            && !self.picks_many()
            && self.checklist.is_none()
            && self
                .selected
                .as_ref()
                .is_some_and(|path| !self.path_is_dir(path))
    }

    fn show_file_preview(
        &mut self,
        path: &Path,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let measured = self.preview_bounds.borrow().map(|bounds| bounds.size.width);
        let width = measured.unwrap_or_else(|| {
            self.presented
                .as_ref()
                .map_or_else(|| theme::scaled_px(640.), |(_, width)| *width)
        });
        let path_changed = self.presented.as_ref().is_none_or(|(held, _)| held != path);
        let width_changed = self
            .presented
            .as_ref()
            .is_some_and(|(_, held_width)| (*held_width - width).abs() >= px(16.));
        let again = self.preview_again && arke_project::is_list_path(path);
        if (path_changed || width_changed || again) && width > px(32.) {
            self.preview_again = false;
            if let Some(explorer) = self.explorer.clone() {
                let screen = (window.viewport_size(), window.scale_factor());
                self.tell_preview();
                let path = path.to_path_buf();
                explorer.update(cx, |explorer, cx| {
                    if path_changed || again {
                        explorer.present_project_file(&path, width, screen, again, cx);
                    } else {
                        explorer.size_project_preview(width, screen, cx);
                    }
                });
            }
            self.presented = Some((path.to_path_buf(), width));
        }
        let used = width;
        let bounds = Rc::clone(&self.preview_bounds);
        let measure = gpui::canvas(
            move |layout, _, _| {
                *bounds.borrow_mut() = Some(layout);
            },
            move |layout, (), window, _| {
                if (layout.size.width - used).abs() >= px(16.) {
                    crate::redraw::after_this_frame(window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let preview = self.preview.clone();
        div()
            .id("project-file-preview")
            .relative()
            .flex_1()
            .size_full()
            .min_h(theme::scaled_px(0.))
            .child(measure)
            .children(preview)
            .into_any_element()
    }

    fn render_group_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        type Run = fn(&mut ProjectPane, String, &mut Window, &mut Context<ProjectPane>);
        let menu = self.group_menu.as_ref()?;
        let at = menu.at;
        let group_id = menu.group_id.clone();
        let row = |id: &'static str, label: String, icon: Icon, right: ChecklistRight, run: Run| {
            let group_id = group_id.clone();
            MenuRow::new(id, label)
                .icon(icon)
                .disabled(!self.may_author(right, cx))
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.group_menu = None;
                    run(pane, group_id.clone(), window, cx);
                }))
        };
        let rows = project_menu("project-group-menu")
            .child(row(
                "group-menu-up",
                t!("project.step_up").to_string(),
                Icon::ArrowUp,
                ChecklistRight::Reorder,
                |pane, id, window, cx| pane.move_group_by(id, false, window, cx),
            ))
            .child(row(
                "group-menu-down",
                t!("project.step_down").to_string(),
                Icon::ChevronRight,
                ChecklistRight::Reorder,
                |pane, id, window, cx| pane.move_group_by(id, true, window, cx),
            ))
            .child(menu_split())
            .child(row(
                "group-menu-rename",
                t!("project.menu_rename").to_string(),
                Icon::Rename,
                ChecklistRight::EditSteps,
                Self::start_group_rename,
            ))
            .child(row(
                "group-menu-rules",
                t!("project.step_rules").to_string(),
                Icon::Rule,
                ChecklistRight::RulesTags,
                Self::open_rule_edit,
            ))
            .child(row(
                "group-menu-tags",
                t!("project.step_tags").to_string(),
                Icon::Tag,
                ChecklistRight::RulesTags,
                |pane, id, window, cx| pane.open_tag_dialog(TagTarget::Group(id), window, cx),
            ));
        let list = self.checklist.as_ref()?;
        let group = list.groups.iter().find(|group| group.id == menu.group_id)?;
        let label = match group.steps.len() {
            0 => t!("project.group_delete").into_owned(),
            steps => t!("project.group_delete_steps", count = steps).into_owned(),
        };
        // No step that is complete is deleted, so its group isn't either.
        let mut steps = group.steps.iter();
        let kept = steps.any(|step| self.step_draft(step).complete);
        let delete = row(
            "group-menu-delete",
            label,
            Icon::Trash,
            ChecklistRight::RemoveSteps,
            Self::delete_group,
        );
        let rows = rows
            .child(menu_split())
            .child(delete.when(kept, |row| row.disabled(true)));
        Some(self.menu_panel(anchored().position(at), spoken::menu(rows), 0))
    }

    /// Deletes a group with the steps that it has here. Undo brings them back.
    fn delete_group(&mut self, group_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.checklist.as_ref();
        let group = list.and_then(|list| list.groups.iter().find(|group| group.id == group_id));
        let Some(group) = group else {
            return;
        };
        let steps: Vec<String> = group.steps.iter().map(|step| step.id.clone()).collect();
        self.selected_steps.retain(|id| !steps.contains(id));
        self.edit_checklist(ChecklistRight::RemoveSteps, window, cx, move |path, who| {
            arke_project::delete_group(path, &group_id, &steps, who)
        });
    }

    /// Moves the group past the next one that is listed, and any hidden ones between them.
    fn move_group_by(
        &mut self,
        group_id: String,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.judged();
        let Some(list) = &self.checklist else {
            return;
        };
        let ids: Vec<&str> = list.groups.iter().map(|group| group.id.as_str()).collect();
        let listed = |id: &str| self.show_all_steps || now.shows_group(id);
        let Some(at) = place_past(&ids, &group_id, down, listed) else {
            return;
        };
        let before = ids.get(at).map(|id| (*id).to_owned());
        self.edit_checklist(ChecklistRight::Reorder, window, cx, move |path, who| {
            arke_project::place_group(path, &group_id, before.as_deref(), who)
        });
    }

    /// Moves the step past the next one of its group that is listed.
    fn move_step_by(
        &mut self,
        step_id: &str,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.judged();
        let group = self.checklist.as_ref().and_then(|list| {
            let holds = |group: &&arke_project::Group| group.steps.iter().any(|s| s.id == step_id);
            list.groups.iter().find(holds)
        });
        let Some(group) = group else {
            return;
        };
        let ids: Vec<&str> = group.steps.iter().map(|step| step.id.as_str()).collect();
        let listed = |id: &str| self.show_all_steps || now.shows_step(id);
        let Some(at) = place_past(&ids, step_id, down, listed) else {
            return;
        };
        let before = ids.get(at).map(|id| (*id).to_owned());
        let (step_id, group_id) = (step_id.to_owned(), group.id.clone());
        self.edit_checklist(ChecklistRight::Reorder, window, cx, move |path, who| {
            arke_project::place_step(path, &step_id, before.as_deref(), Some(&group_id), who)
        });
    }

    fn render_column_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.column_menu?;
        let row = |id: &'static str, column: &'static str, icon: Icon| {
            let on = self.columns.iter().any(|held| held == column);
            MenuRow::new(id, column_label(column))
                .icon(icon)
                .checked(on)
                .check_beside_icon()
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.toggle_column(column, cx);
                }))
        };
        Some(
            self.menu_panel(
                anchored().position(at),
                spoken::menu(div().id("project-column-menu"))
                    .occlude()
                    .min_w(theme::scaled_px(200.))
                    .py(theme::s_4())
                    .rounded(theme::r_12())
                    .bg(theme::overlay())
                    .shadow(theme::elev_menu())
                    .text_size(theme::fs_14())
                    .text_color(theme::text())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(row("col-status", "status", Icon::Info))
                    .child(row("col-name", "name", Icon::Font))
                    .child(row("col-tags", "tags", Icon::Tag))
                    .child(row("col-signed", "signed", Icon::Signature))
                    .child(row("col-type", "type", Icon::FileExt))
                    .child(row("col-path", "path", Icon::CopyPath))
                    .child(row("col-size", "size", Icon::Dimensions))
                    .child(row("col-modified", "modified", Icon::Clock))
                    .child(menu_split())
                    .child(self.column_sub_row(ColumnSub::Sort, cx))
                    .child(self.column_sub_row(ColumnSub::Group, cx))
                    .child(menu_split())
                    .child(
                        MenuRow::new("col-reset", t!("project.layout_reset").to_string())
                            .icon(Icon::Refresh)
                            .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                                pane.reset_tree_layout(cx);
                            })),
                    ),
                0,
            ),
        )
    }

    /// The row of the columns' menu that opens one of its submenus.
    fn column_sub_row(&self, sub: ColumnSub, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, label, detail, bounds) = match sub {
            ColumnSub::Sort => {
                let by = if self.tree_is_sorted() {
                    format!("{} {}", column_label(&self.tree_sort), self.sort_arrow())
                } else {
                    t!("settings.project_sort_manual").into_owned()
                };
                let label = t!("settings.project_tree_sort");
                ("col-sort-by", label, by, &self.column_sort_bounds)
            }
            ColumnSub::Group => {
                let by = group_label(&self.tree_group);
                let label = t!("menu.group_by");
                ("col-group-by", label, by, &self.column_group_bounds)
            }
        };
        let open = move |pane: &mut Self, cx: &mut Context<Self>| {
            if pane.column_sub != Some(sub) {
                pane.column_sub = Some(sub);
                cx.notify();
            }
        };
        div()
            .relative()
            .child(menu_bounds_canvas(Rc::clone(bounds)))
            .child(
                MenuRow::new(id, label.into_owned())
                    .icon(Icon::Sort)
                    .detail(detail)
                    .submenu(false)
                    .on_hover(cx.listener(move |pane, hovered: &bool, _, cx| {
                        if *hovered {
                            open(pane, cx);
                        }
                    }))
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| open(pane, cx))),
            )
            .on_mouse_move(cx.listener(move |pane, _: &MouseMoveEvent, _, cx| open(pane, cx)))
    }

    fn toggle_column(&mut self, column: &str, cx: &mut Context<Self>) {
        if let Some(ix) = self.columns.iter().position(|held| held == column) {
            if column != "name" && self.columns.len() > 1 {
                self.columns.remove(ix);
            }
        } else {
            self.columns.push(column.to_owned());
            self.fit_shown_columns(cx);
        }
        if let Some(store) = SettingsStore::try_global(cx) {
            let columns = self.columns.clone();
            store.update(cx, |store, cx| {
                store.update(|settings| settings.project_tree_columns = columns, cx);
            });
        }
        self.save_tree_layout(cx);
        cx.notify();
    }

    fn render_column_flyout(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.column_menu?;
        let sub = self.column_sub?;
        let bounds = match sub {
            ColumnSub::Sort => &self.column_sort_bounds,
            ColumnSub::Group => &self.column_group_bounds,
        };
        let origin = bounds.borrow().map_or(menu, |row| Point {
            x: row.origin.x + row.size.width,
            y: row.origin.y,
        });
        let sort = |id: &'static str, column: &'static str, icon: Icon| {
            let on = if column == "manual" {
                !self.tree_is_sorted()
            } else {
                self.tree_sort == column
            };
            let label = if column == "manual" {
                t!("settings.project_sort_manual").into_owned()
            } else if on {
                format!("{} {}", column_label(column), self.sort_arrow())
            } else {
                column_label(column)
            };
            MenuRow::new(id, label)
                .icon(icon)
                .checked(on)
                .check_beside_icon()
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.column_menu = None;
                    pane.column_sub = None;
                    pane.set_tree_sort(column, cx);
                }))
        };
        let row = |id: &'static str, group: &'static str, icon: Icon| {
            let on = self.tree_group == group;
            MenuRow::new(id, group_label(group))
                .icon(icon)
                .checked(on)
                .check_beside_icon()
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.set_tree_group(group, cx);
                }))
        };
        Some(
            self.menu_panel(
                anchored().position(origin).snap_to_window(),
                spoken::menu(div().id("project-column-group-menu"))
                    .debug_selector(|| "project-column-group-menu".to_owned())
                    .occlude()
                    .min_w(theme::scaled_px(180.))
                    .py(theme::s_4())
                    .rounded(theme::r_12())
                    .bg(theme::overlay())
                    .shadow(theme::elev_menu())
                    .text_size(theme::fs_14())
                    .text_color(theme::text())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(match sub {
                        ColumnSub::Sort => vec![
                            sort("col-sort-manual", "manual", Icon::Folder),
                            sort("col-sort-name", "name", Icon::Font),
                            sort("col-sort-modified", "modified", Icon::Clock),
                            sort("col-sort-type", "type", Icon::FileExt),
                            sort("col-sort-size", "size", Icon::Dimensions),
                            sort("col-sort-tags", "tags", Icon::Tag),
                            sort("col-sort-signed", "signed", Icon::Signature),
                            sort("col-sort-status", "status", Icon::Info),
                            sort("col-sort-path", "path", Icon::CopyPath),
                        ],
                        ColumnSub::Group => vec![
                            row("col-group-folder", "folder", Icon::Folder),
                            row("col-group-type", "type", Icon::FileExt),
                            row("col-group-signed", "signed", Icon::Signature),
                            row("col-group-status", "status", Icon::Info),
                        ],
                    }),
                1,
            ),
        )
    }

    fn set_tree_group(&mut self, group: &str, cx: &mut Context<Self>) {
        group.clone_into(&mut self.tree_group);
        self.column_menu = None;
        self.column_sub = None;
        self.save_tree_layout(cx);
        cx.notify();
    }

    /// Sorts the tree by a column, or the other way round if it is by now. What was modified last
    /// comes first.
    fn set_tree_sort(&mut self, column: &str, cx: &mut Context<Self>) {
        if self.tree_sort == column && column != "manual" {
            self.tree_sort_desc = !self.tree_sort_desc;
        } else {
            column.clone_into(&mut self.tree_sort);
            self.tree_sort_desc = column == "modified";
        }
        self.save_tree_layout(cx);
        cx.notify();
    }

    /// The arrow for the way the tree is sorted.
    const fn sort_arrow(&self) -> &'static str {
        if self.tree_sort_desc { "↓" } else { "↑" }
    }

    fn start_group_rename(
        &mut self,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.author_refused(ChecklistRight::EditSteps, cx) {
            return;
        }
        self.save_group_rename(window, cx);
        let title = self
            .checklist
            .as_ref()
            .and_then(|list| list.groups.iter().find(|group| group.id == group_id))
            .map_or_default(|group| group.title.clone());
        let input = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.menu_rename").to_string(), cx).key_stop();
            input.set_text(title, cx);
            input
        });
        input.update(cx, TextInput::select_all_text);
        window.focus(&input.read(cx).focus_handle(cx), cx);
        self.group_rename_sub =
            Some(
                cx.subscribe_in(&input, window, |pane, _, event, window, cx| {
                    if matches!(event, InputEvent::Confirm) {
                        pane.finish_group_rename(window, cx);
                    } else if matches!(event, InputEvent::Cancel) {
                        pane.renaming_group = None;
                        pane.group_rename_sub = None;
                        cx.notify();
                    } else {
                        cx.notify();
                    }
                }),
            );
        self.renaming_group = Some((group_id, input));
        self.group_menu = None;
        cx.notify();
    }

    fn finish_group_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((group_id, input)) = self.renaming_group.take() else {
            return;
        };
        self.group_rename_sub = None;
        let title = input.read(cx).text().to_string();
        cx.notify();
        self.edit_checklist(ChecklistRight::EditSteps, window, cx, move |path, who| {
            arke_project::rename_group(path, &group_id, &title, who)
        });
    }

    /// Saves the title being typed for a group, as something else begins.
    fn save_group_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_rename_sub = None;
        let typed = self.renaming_group.take();
        let list = self.checklist.as_ref();
        if let Some((group, title)) = list.and_then(|list| new_group_title(list, typed, cx)) {
            self.edit_checklist(ChecklistRight::EditSteps, window, cx, move |path, who| {
                arke_project::rename_group(path, &group, &title, who)
            });
        }
    }

    fn signed_tick(&self, path: &Path) -> (String, gpui::Rgba, String) {
        let marks = self.sign_marks(path);
        let rules = self
            .project
            .as_ref()
            .map_or_default(|project| project.state.sign_rules.clone());
        let mut colors = Vec::new();
        let mut who = Vec::new();
        for mark in marks {
            colors.push(sign_color(&rules, mark));
            let role = sign_name(&rules, mark);
            who.push(format!("{} ({role})", mark.name));
        }
        let color = blend_sign_colors(&colors).map_or_else(theme::text, sign_ink);
        (
            "✓".into(),
            color,
            t!("project.status_signed_by", who = who.join(", ")).into_owned(),
        )
    }

    fn may_sign_as(&self, sign_role: &str, cx: &App) -> bool {
        let Some(project) = &self.project else {
            return false;
        };
        let who = actor(cx);
        let Some(member) = project.state.member(&who.account) else {
            return false;
        };
        if member.status != MemberStatus::Approved
            || project.state.archived.is_some()
            || project.state.library.is_some()
        {
            return false;
        }
        project.state.sign_rules.allows(sign_role, member.role)
    }

    /// The roles of the project that this person may sign as, in the order of the settings.
    fn may_sign_roles(&self, cx: &App) -> Vec<SignRole> {
        let roles = self
            .project
            .iter()
            .flat_map(|project| &project.state.sign_rules.roles);
        roles
            .filter(|role| self.may_sign_as(&role.id, cx))
            .cloned()
            .collect()
    }

    /// Whether `account` signed `path` in this role and what they signed is still what is there.
    /// After a change their sign-off is out of date, and signing makes a new one.
    fn signed_now(&self, path: &Path, account: &str, sign_role: &str) -> bool {
        let changed = match self.integrity_of(path) {
            Some(arke_project::ItemIntegrity::AlteredAfterSignOff {
                sign, changed_at, ..
            }) => Some(changed_at.max(sign.at)),
            Some(
                arke_project::ItemIntegrity::Clean | arke_project::ItemIntegrity::Altered { .. },
            ) if self.sign_offs_end() => Some(u64::MAX),
            _ => None,
        };
        self.sign_marks(path).iter().any(|mark| {
            mark.account.eq_ignore_ascii_case(account)
                && sign_id(mark) == sign_role
                && changed.is_none_or(|changed| mark.at > changed)
        })
    }

    /// Whether this project lets a change end a sign-off without a warning.
    fn sign_offs_end(&self) -> bool {
        self.project
            .as_ref()
            .is_some_and(|project| !project.state.policies.warn_after_sign_off)
    }

    /// The sign-offs to show on `path`: none once a change has ended them.
    fn shown_marks(&self, path: &Path) -> &[arke_project::ItemSignOff] {
        let ended = self.sign_offs_end()
            && matches!(
                self.integrity_of(path),
                Some(
                    arke_project::ItemIntegrity::Clean
                        | arke_project::ItemIntegrity::Altered { .. }
                )
            );
        if ended { &[] } else { self.sign_marks(path) }
    }

    fn toggle_sign_role(
        &mut self,
        path: PathBuf,
        sign_role: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_sign_as(&sign_role, cx) {
            self.error = Some(t!("project.sign_locked").to_string());
            cx.notify();
            return;
        }
        let Some(project) = &self.project else {
            return;
        };
        let root = project.root.clone();
        let who = actor(cx);
        let on = !self.signed_now(&path, &who.account, &sign_role);
        self.menu = None;
        // What is still being typed is part of what gets signed; after that it could not be saved.
        let unsaved = if on && self.holds_open_list(&path) {
            if !self.cell_is_done(window, cx) {
                return;
            }
            self.unsaved(cx)
        } else {
            None
        };
        let saves = unsaved.is_some();
        cx.spawn_in(window, async move |this, cx| {
            let (signed, refused) = cx
                .background_spawn(async move {
                    Unsaved::save_first(unsaved, || {
                        arke_project::set_sign_mark(&root, &path, &who, &sign_role, on)
                    })
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.keep_refused(refused, cx);
                match signed {
                    Ok(_) => pane.reload_and_check(window, cx),
                    Err(error) => {
                        if saves {
                            pane.reload(window, cx);
                        }
                        pane.error = Some(error_text(&error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// The rows shown under `item`, which [`Self::arranged_tree`] has already filtered.
    fn list_tree_rows<'a>(
        &self,
        item: &'a TreeItem,
        depth: usize,
        rows: &mut Vec<(&'a TreeItem, usize)>,
    ) {
        if depth > 0 {
            rows.push((item, depth));
            if item.is_dir && self.collapsed.contains(&item.path) {
                return;
            }
        }
        for child in &item.children {
            self.list_tree_rows(child, depth + 1, rows);
        }
    }

    /// Draws `rows`: those in view, with space where the others are. A project can have thousands
    /// of files, and drawing them all takes many times longer than a frame.
    fn tree_rows(
        &mut self,
        mut col: gpui::Div,
        rows: &[(&TreeItem, usize)],
        landing: Option<&Landing>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let stride = theme::h_row_list() + theme::s_2();
        let range = rows_in_view(
            rows.len(),
            stride,
            Pixels::ZERO - self.tree_scroll.offset().y,
            // The tree is no higher than the window, and its own height is not known at first.
            window.viewport_size().height,
        );
        self.want_tree_icons(&rows[range.clone()], window, cx);
        // Where a row was that is no longer drawn says nothing.
        self.row_bounds.borrow_mut().clear();
        let renaming = self.renaming.as_ref().map(|(path, _)| path.clone());
        let nests = spoken::nests(rows);
        let mut skipped = 0;
        let space = |count: usize| div().flex_none().h(stride * count as f32);
        for (ix, (item, depth)) in rows.iter().enumerate() {
            // The name being typed keeps the keyboard while it is scrolled away.
            if !range.contains(&ix) && renaming.as_ref() != Some(&item.path) {
                skipped += 1;
                continue;
            }
            if skipped > 0 {
                col = col.child(space(skipped));
                skipped = 0;
            }
            let row = self.tree_row(item, *depth, landing, window, cx);
            col = col.child(self.read_tree_row(row, item, *depth, nests.get(ix), cx));
        }
        if skipped > 0 {
            col = col.child(space(skipped));
        }
        col
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one project tree row: icon, rename, drag and menus"
    )]
    fn tree_row(
        &self,
        item: &TreeItem,
        depth: usize,
        landing: Option<&Landing>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let path = item.path.clone();
        let name = item.name.clone();
        let is_dir = item.is_dir;
        let selected = self.is_picked(&path);
        let drop = landing.is_some_and(|landing| landing.dest == path);
        let line = landing.filter(|landing| landing.row.as_ref() == Some(&path));
        let renaming = self
            .renaming
            .as_ref()
            .filter(|(held, _)| held == &path)
            .map(|(_, input)| input.clone());
        let look = tree_row_look(item);
        // What is right under an open folder's row is inside it.
        let unfolded = !item.children.is_empty() && !self.collapsed.contains(&path);
        let click_path = path.clone();
        let menu_path = path.clone();
        let drag_path = path.clone();
        let drop_path = path.clone();
        // A group heading is no folder: what is dropped on it goes into the project itself.
        let group_root = self
            .project
            .as_ref()
            .filter(|_| is_group_path(&path))
            .map(|project| arke_project::docs_dir(&project.root));
        let dest = if let Some(docs) = group_root {
            docs
        } else if is_dir {
            path.clone()
        } else {
            path.parent()
                .map_or_else(|| path.clone(), Path::to_path_buf)
        };
        let renaming_now = renaming.is_some();
        let pane = cx.entity().downgrade();
        let (land_dest, land_over) = (dest.clone(), path.clone());
        let bounds_key = path.display().to_string();
        let group = SharedString::from(format!("project-row:{bounds_key}"));
        let mut row = div()
                .id(SharedString::from(path.display().to_string()))
                .debug_selector(move || format!("project-row-{name}"))
                .relative()
                .group(group.clone())
                // The space between two rows belongs to the upper one: a drag aimed between them
                // is never over neither.
                .h(theme::h_row_list() + theme::s_2())
                .pb(theme::s_2())
                .flex()
                .items_center()
                .gap(theme::s_6())
                .cursor_pointer()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom(theme::s_2())
                        .child(
                            row_look(&group, selected, self.tree_has_keys())
                                .when(drop && !selected, |d| d.bg(theme::signal_wash())),
                        ),
                )
                .child(measure_bounds(Rc::clone(&self.row_bounds), bounds_key))
                .children(self.tree_cells(item, look, renaming, depth, window, cx))
                .children(line.map(|landing| {
                    let line = self.drop_line(landing.depth);
                    if landing.below {
                        line.bottom_0()
                    } else {
                        line.top(px(-2.))
                    }
                }))
                .when(self.takes_drops, |row| {
                    row.drop_target(
                        DropPlace::folder(
                            dest,
                            if is_dir {
                                DropRole::Tree {
                                    children: !item.children.is_empty(),
                                }
                            } else {
                                DropRole::ListRow
                            },
                            crate::spring::Target::Workspace(self.workspace.clone()),
                        )
                        .key(format!("{TREE_ROW_KEY}{}", path.display()))
                        // The line and the folder it goes into are marked instead.
                        .look(crate::explorer::Look::Not)
                        .on_land(move |paths, window, cx| {
                            let _ = pane.update(cx, |pane, _| {
                                pane.note_drop(&land_dest, Some(&land_over), paths, window);
                            });
                        })
                        .copy_default()
                        .no_spring(),
                    )
                })
                .on_click(cx.listener(move |pane, event: &ClickEvent, window, cx| {
                    if pane.renaming.is_some() {
                        pane.finish_rename(window, cx);
                    }
                    let keys = event.modifiers();
                    if (keys.control || keys.platform || keys.shift) && !is_group_path(&click_path)
                    {
                        pane.clicked_row = None;
                        pane.close_menus(cx);
                        pane.pick_by_click(&click_path, keys, window, cx);
                        return;
                    }
                    pane.on_tree_click(&click_path, is_dir, event.click_count(), window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if is_group_path(&menu_path) {
                            return;
                        }
                        // All that is selected, if this is one of it.
                        if pane.is_picked(&menu_path) {
                            pane.lead_with(&menu_path);
                        } else {
                            pane.selected = Some(menu_path.clone());
                        }
                        pane.tree_sub = None;
                        pane.tree_sub_at = None;
                        pane.menu = Some(TreeMenu {
                            at: event.position,
                            target: Some(menu_path.clone()),
                            is_dir,
                        });
                        pane.step_menu = None;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |pane, event: &MouseDownEvent, _, _| {
                        if pane.renaming.is_some() || renaming_now || is_group_path(&drag_path) {
                            return;
                        }
                        pane.drag_from = Some(drag_path.clone());
                        pane.drag_at = Some(event.position);
                        pane.dragging = false;
                        *project_drag().lock() = Some(pane.items_with(&drag_path));
                    }),
                )
                .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                    // A press that slips a little is still a click; a drag from another tab is
                    // under way already.
                    let from_elsewhere =
                        pane.drag_from.is_none() && project_drag().lock().is_some();
                    if event.pressed_button == Some(MouseButton::Left)
                        && (pane.dragging || from_elsewhere)
                    {
                        pane.drop_over = Some(drop_path.clone());
                        if is_group_path(&drop_path) {
                            pane.drop_on = None;
                        } else {
                            let into = is_dir
                                && !pane.beside_folder(&drop_path, unfolded, event.position.y);
                            pane.drop_on = Some(if into {
                                drop_path.clone()
                            } else {
                                drop_path
                                    .parent()
                                    .map_or_else(|| drop_path.clone(), Path::to_path_buf)
                            });
                        }
                        pane.drop_before = before_mid(
                            &pane.row_bounds,
                            &drop_path.display().to_string(),
                            event.position.y,
                        );
                        cx.notify();
                    }
                }));
        if renaming_now {
            row = row.h(theme::h_ctl() + theme::s_2());
        }
        row
    }

    fn render_content(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.is_searching(cx) {
            return self.render_hits(cx);
        }
        if self.checklist.is_some() {
            return self.render_checklist(window, cx);
        }
        if self.alone {
            let note = self.alone_note.clone().filter(|_| !self.loading);
            return div()
                .debug_selector(|| "project-alone-note".to_owned())
                .text_color(theme::text_muted())
                .children(note)
                .into_any_element();
        }
        if let Some(many) = self.render_picked() {
            return many;
        }
        if let Some(path) = self.selected.clone() {
            if !self.path_is_dir(&path) {
                return self.show_file_preview(&path, window, cx);
            }
            return self.render_selected(&path, cx);
        }
        Self::empty_guide()
    }

    /// The first click on an item selects it, and opens a checklist if they open in this pane.
    fn on_tree_click(
        &mut self,
        path: &Path,
        is_dir: bool,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The line of an error comes or goes with the first click and moves the rows, so that the
        // second one lands on another. It is meant for the same.
        let first = match &self.clicked_row {
            Some(first) if clicks >= 2 => first.clone(),
            _ => (path.to_path_buf(), is_dir),
        };
        let (path, is_dir) = (first.0.as_path(), first.1);
        self.clicked_row = Some(first.clone());
        self.menu = None;
        self.step_menu = None;
        self.group_menu = None;
        self.column_menu = None;
        self.column_sub = None;
        if is_group_path(path) {
            cx.notify();
            return;
        }
        let leaves = self
            .checklist_path
            .as_ref()
            .is_some_and(|open| open != path);
        // A formula that cannot be read stays to be put right.
        if leaves && !self.finish_cell(cx) {
            self.back_to_cell(window, cx);
            return;
        }
        self.selected = Some(path.to_path_buf());
        self.picked = None;
        self.areas.on_steps = false;
        self.presented = None;
        self.notice = None;
        if leaves {
            self.close_checklist(cx);
        }
        if clicks >= 2 {
            self.open_tree_item(path, is_dir, window, cx);
            return;
        }
        if arke_project::is_list_path(path) && alone::double_click_opens(cx) == ChecklistOpen::Pane
        {
            self.open_checklist(path, window, cx);
            return;
        }
        cx.notify();
    }

    fn open_tree_item(
        &mut self,
        path: &Path,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if arke_project::is_list_path(path) {
            self.launch_checklist(path, window, cx);
            return;
        }
        if is_dir {
            cx.notify();
            return;
        }
        self.open_project_file(path, FileLaunch::Default, window, cx);
    }

    fn note_opened(&self, path: &Path, cx: &App) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let path = path.to_path_buf();
        let who = actor(cx);
        crate::explorer::spawn_thread("project-note-open", move || {
            arke_project::note_project_open(&root, &path, &who);
        });
    }

    fn open_project_file(
        &mut self,
        path: &Path,
        launch: FileLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note_opened(path, cx);
        let settings = SettingsStore::try_global(cx).map(|store| store.read(cx).settings.clone());
        let open_inside = match launch {
            FileLaunch::Default => settings
                .as_ref()
                .is_some_and(|settings| project_opens_inside(path, settings)),
            FileLaunch::Inside => project_tab_file(path),
            FileLaunch::Outside => false,
            FileLaunch::NewTab => true,
        };
        if open_inside && crate::workspace::pdf::disk_pdf(path) {
            let path = path.to_path_buf();
            let workspace = self.workspace.clone();
            let _ = workspace.update(cx, |workspace, cx| {
                let opener = workspace.active;
                workspace.open_pdf_tab(opener, path, window, cx);
                workspace.remember_project_opener(opener, cx);
            });
            return;
        }
        if open_inside && let Some(folder) = crate::explorer::enter::as_folder(path) {
            let workspace = self.workspace.clone();
            let _ = workspace.update(cx, |workspace, cx| {
                let opener = workspace.active;
                workspace.open_child_tab(opener, folder, true, window, cx);
                workspace.remember_project_opener(opener, cx);
            });
            return;
        }
        let path = path.to_path_buf();
        let shell = Arc::clone(&self.shell);
        crate::explorer::spawn_thread("project-open-file", move || {
            let _ = shell.open(&path, None);
        });
    }

    fn find_item<'a>(item: &'a TreeItem, path: &Path) -> Option<&'a TreeItem> {
        if item.path == path {
            return Some(item);
        }
        item.children
            .iter()
            .find_map(|child| Self::find_item(child, path))
    }

    fn render_selected(&self, path: &Path, cx: &mut Context<Self>) -> AnyElement {
        let Some(tree) = &self.tree else {
            return Self::empty_guide();
        };
        let Some(item) = Self::find_item(tree, path) else {
            return Self::empty_guide();
        };
        if item.is_dir {
            let mut col = div().flex().flex_col().gap(theme::s_8()).child(
                div()
                    .id("project-folder-name")
                    .a11y_lazy(gpui::Role::Heading, || item.name.clone())
                    .text_size(theme::fs_15())
                    .child(item.name.clone()),
            );
            if item.children.is_empty() {
                col = col.child(
                    div()
                        .text_color(theme::text_muted())
                        .child(readable("project-folder-empty", t!("project.folder_empty"))),
                );
            }
            col = col.children(self.hidden_inside_line(&[path.to_path_buf()]));
            for child in &item.children {
                if self.out_of_sight(&child.path) {
                    continue;
                }
                let kind = || item_type_label(&child.path, child.is_dir);
                let child_path = child.path.clone();
                let is_dir = child.is_dir;
                col = col.child(
                    div()
                        .id(SharedString::from(format!(
                            "project-child-{}",
                            child_path.display()
                        )))
                        .a11y_lazy(gpui::Role::Button, || {
                            crate::a11y::item_label(&child.name, &[kind()])
                        })
                        .px(theme::s_8())
                        .py(theme::s_4())
                        .rounded(theme::r_8())
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash()))
                        .debug_selector({
                            let name = child.name.clone();
                            move || format!("project-child-{name}")
                        })
                        .child(child.name.clone())
                        .on_click(cx.listener(move |pane, event: &ClickEvent, window, cx| {
                            pane.on_listed_click(
                                &child_path,
                                is_dir,
                                event.click_count(),
                                window,
                                cx,
                            );
                        })),
                );
            }
            return col.into_any_element();
        }
        Self::empty_guide()
    }

    fn empty_guide() -> AnyElement {
        let line = |ix: usize, text: String| {
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(
                    gpui::svg()
                        .path(Icon::ArrowLeft.path())
                        .flex_none()
                        .size(theme::scaled_px(16.))
                        .text_color(theme::text_subtle()),
                )
                .child(div().min_w_0().child(readable(("project-guide", ix), text)))
        };
        div()
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .child(
                div()
                    .text_size(theme::fs_15())
                    .child(readable("project-guide-title", t!("project.empty_title"))),
            )
            .child(line(0, t!("project.empty_checklist").to_string()))
            .child(line(1, t!("project.empty_file").to_string()))
            .child(line(2, t!("project.empty_drag").to_string()))
            .child(line(3, t!("project.empty_search").to_string()))
            .into_any_element()
    }

    fn render_hits(&self, cx: &mut Context<Self>) -> AnyElement {
        let col = div().id("project-hits").flex().flex_col();
        let mut col = Choices::new(col.gap(theme::s_8())).starts_at(&self.finding.first);
        let found = &self.finding;
        let line = if found.full {
            let count = arke_core::format::format_count(found.hits.len());
            Some(t!("scope.top_hits", count = count))
        } else if !found.hits.is_empty() {
            None
        } else if found.running {
            Some(t!("list.searching"))
        } else {
            Some(t!("project.search_none"))
        };
        if let Some(line) = line {
            let words = div()
                .debug_selector(|| "project-search-state".to_owned())
                .text_color(theme::text_muted())
                .child(line.clone().into_owned());
            col = col.other(spoken::said("project-search-state", words, false, line));
        }
        for (ix, hit) in found.hits.clone().into_iter().enumerate() {
            let path = hit.path.clone();
            col = col.choice(
                div()
                    .id(("project-hit", ix))
                    .a11y_lazy(gpui::Role::Button, || {
                        crate::a11y::item_label(&hit.title, &[&hit.detail])
                    })
                    .debug_selector(move || format!("project-hit-{ix}"))
                    .flex()
                    .flex_col()
                    .gap(theme::s_2())
                    .px(theme::s_8())
                    .py(theme::s_4())
                    .rounded(theme::r_8())
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::wash()))
                    .child(hit.title.clone())
                    .when(!hit.detail.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(theme::fs_12())
                                .text_color(theme::text_subtle())
                                .child(hit.detail.clone()),
                        )
                    })
                    .on_click(cx.listener(move |pane, event: &ClickEvent, window, cx| {
                        let is_dir = pane.path_is_dir(&path);
                        // The results stand where the item is shown, so they make way for it.
                        pane.end_search(cx);
                        window.focus(&pane.focus, cx);
                        if pane.alone {
                            pane.on_alone_hit(path.clone(), window, cx);
                            return;
                        }
                        pane.reveal_tree_path(&path);
                        pane.pending_scroll = Some(path.clone());
                        pane.on_listed_click(&path, is_dir, event.click_count(), window, cx);
                    })),
                false,
            );
        }
        col.into_any_element()
    }

    fn render_checklist(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(list) = self.checklist.clone() else {
            return Self::empty_guide();
        };
        let title = if let Some(input) = self
            .title_input
            .clone()
            .filter(|_| self.may_author(ChecklistRight::EditSteps, cx))
        {
            let focused = input.focus_handle(cx).is_focused(window);
            grown_project_field(&input, focused, 240., 420., window, cx)
                .debug_selector(|| "list-title".to_owned())
                .into_any_element()
        } else {
            div()
                .min_w_0()
                .text_size(theme::fs_15())
                .child(self.title_input.as_ref().map_or_else(
                    || list.title.clone(),
                    |input| input.read(cx).text().to_owned(),
                ))
                .into_any_element()
        };
        let file_name = self
            .checklist_path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_default(|name| name.to_string_lossy().into_owned());
        let mut col = div().flex().flex_col().gap(theme::s_12()).child(
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .min_w_0()
                .child(crate::file_icons::icon(
                    arke_core::file_look::Look::of(
                        arke_core::filetype::kind_for_extension("list"),
                        "list",
                    ),
                    theme::scaled_px(16.),
                ))
                .child(title)
                .children(self.authoring(cx).then(|| {
                    div()
                        .debug_selector(|| "project-author-badge".to_owned())
                        .flex_none()
                        .px(theme::s_6())
                        .rounded(theme::r_4())
                        .bg(theme::signal_wash())
                        .text_size(theme::fs_12())
                        .child(t!("project.author_mode").to_string())
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_subtle())
                        .child(file_name),
                ),
        );
        col = col.children(self.unlock_bar(window, cx));
        col = col.children(self.versions_bar(cx));
        let now = self.judged();
        // The wheel can go past the end; that is put right only while the frame is laid out.
        let end = self.body_scroll.max_offset().y.max(px(0.));
        let scroll = self.body_scroll.offset().y.clamp(-end, px(0.));
        let mut listed = list
            .groups
            .iter()
            .flat_map(|group| &group.steps)
            .filter(|step| self.show_all_steps || now.shows_step(&step.id))
            .map(|step| step.id.clone());
        let ends = [listed.next(), listed.next_back()];
        self.step_window = StepWindow {
            ends,
            view: self.body_scroll.bounds(),
            scrolled: scroll - self.steps_painted_at.get(),
            focused: self
                .focused_step_field(window, cx)
                .map(|field| field.step_id),
            look: (theme::scale_pct(), self.authoring(cx), self.show_all_steps),
        };
        // Tab scrolls the steps along, so that it gets to those not drawn yet.
        let page = Rc::new(RefCell::new(None));
        col = col.child(self.tab_view(&page, true));
        for group in &list.groups {
            if !self.show_all_steps && !now.shows_group(&group.id) {
                continue;
            }
            col = col.child(self.render_group_block(group, &now, window, cx));
        }
        col = col.child(self.tab_view(&page, false));
        col.into_any_element()
    }

    /// Before and after the steps: from here on a control that Tab goes to is scrolled into view
    /// in the checklist, or again in `page`, which held it before.
    fn tab_view(
        &self,
        page: &Rc<RefCell<Option<ScrollHandle>>>,
        begin: bool,
    ) -> impl IntoElement + use<> {
        let page = Rc::clone(page);
        let scroll = self.body_scroll.clone();
        gpui::canvas(
            move |_, _, _| {
                if begin {
                    *page.borrow_mut() = crate::keynav::swap_view(Some(scroll));
                } else {
                    crate::keynav::set_view(page.borrow_mut().take());
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
    }

    fn render_group_block(
        &mut self,
        group: &arke_project::Group,
        now: &Judged,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let over_id = group.id.clone();
        let drop_id = group.id.clone();
        let dropping = self.group_drop.as_ref() == Some(&group.id);
        let mut block = div()
            .id(SharedString::from(format!("group-block-{}", group.id)))
            .relative()
            .flex()
            .flex_col()
            .gap(theme::s_2())
            .child(measure_bounds(
                Rc::clone(&self.group_bounds),
                group.id.clone(),
            ))
            .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    pane.group_drag = None;
                    pane.group_drop = None;
                } else if pane.group_drag.is_some() {
                    pane.group_drop = Some(over_id.clone());
                    pane.group_drop_before =
                        before_mid(&pane.group_bounds, &over_id, event.position.y);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |pane, _: &MouseUpEvent, window, cx| {
                    if pane.group_drag.is_some() {
                        pane.finish_group_drag(&drop_id, window, cx);
                    }
                }),
            );
        if dropping && self.group_drop_before {
            block = block.child(group_drop_line());
        }
        block = block.child(self.render_group(group, window, cx));
        for step in &group.steps {
            if !self.show_all_steps && !now.shows_step(&step.id) {
                continue;
            }
            block = block.child(self.render_step(step, window, cx));
        }
        if dropping && !self.group_drop_before {
            block = block.child(group_drop_line());
        }
        block.into_any_element()
    }

    fn render_group(
        &self,
        group: &arke_project::Group,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group_id = group.id.clone();
        let renaming = self
            .renaming_group
            .as_ref()
            .filter(|(held, _)| held == &group.id)
            .map(|(_, input)| input.clone());
        let drag_id = group.id.clone();
        let over_id = group.id.clone();
        let drop_id = group.id.clone();
        let selector = format!("project-group-{}", group.id);
        let dropping = self.step_drop_group.as_ref() == Some(&group.id);
        let mut row = div()
            .id(SharedString::from(format!("group-{}", group.id)))
            .debug_selector(move || selector)
            .relative()
            .when(dropping, |d| {
                d.child(
                    div()
                        .debug_selector(|| "project-step-drop-line".to_owned())
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(2.))
                        .rounded(theme::r_4())
                        .bg(theme::signal_line()),
                )
            })
            // Steps are let go on each other, but a group without any has only its heading.
            .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    pane.step_drag = None;
                    pane.step_drop = None;
                    pane.step_drop_group = None;
                } else if pane.step_drag.is_some() {
                    pane.step_drop = None;
                    pane.step_drop_group = Some(over_id.clone());
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |pane, _: &MouseUpEvent, window, cx| {
                    pane.finish_step_drag_on_group(&drop_id, window, cx);
                }),
            )
            .min_h(theme::h_row())
            .flex()
            .items_center()
            .gap(theme::s_6())
            .text_color(theme::text_muted())
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                    if pane.may_author(ChecklistRight::Reorder, cx) {
                        pane.step_drag_at = Some(event.position);
                        pane.group_drag = Some(drag_id.clone());
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if !pane.authoring(cx) {
                        return;
                    }
                    pane.menu = None;
                    pane.step_menu = None;
                    pane.group_menu = Some(GroupMenu {
                        at: event.position,
                        group_id: group_id.clone(),
                    });
                    cx.notify();
                }),
            );
        if let Some(input) = renaming {
            row = row.child(crate::place_names::rename_box(input));
        } else {
            if self.authoring(cx) {
                let id = group.id.clone();
                row = row
                    .a11y_button(group.title.clone())
                    .key_stop()
                    .child(self.measure_group(&group.id))
                    .on_key_down(cx.listener(move |pane, event: &KeyDownEvent, window, cx| {
                        pane.group_menu_key(&id, event, window, cx);
                    }));
            }
            if !self.authoring(cx) {
                row = row.a11y_lazy(gpui::Role::Heading, || group.title.clone());
            }
            row = row.children(self.group_title(group, cx));
        }
        row.into_any_element()
    }

    /// What a group's row says: its marks, its title and its tags.
    fn group_title(&self, group: &arke_project::Group, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let shown = self.judged().shows_group(&group.id);
        let rule = self.rule_mark(&group.id, !group.rules.is_empty(), cx);
        if rule.is_some() {
            out.push(step_mark(format!("group-rule-{}", group.id), rule).into_any_element());
        }
        let hidden = Self::hidden_mark(&group.id, shown, cx);
        if hidden.is_some() {
            out.push(step_mark(format!("group-hidden-{}", group.id), hidden).into_any_element());
        }
        let version = self.authoring(cx).then(|| self.part_version(&group.id));
        // What does not fit goes on the next line, beside the marks and not under them.
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s_6())
            .child(div().min_w_0().child(group.title.clone()))
            .children(version.flatten())
            .children(self.tags_named(&group.tags).iter().map(project_tag));
        out.push(words.into_any_element());
        out
    }

    fn tags_named(&self, ids: &[u64]) -> Vec<ProjectTag> {
        let Some(project) = &self.project else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|id| project.state.tags.iter().find(|tag| tag.id == *id).cloned())
            .collect()
    }

    fn render_step(
        &mut self,
        step: &arke_project::Step,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let draft = self.step_draft(step);
        let picked = self.selected_steps.contains(&step.id);
        let dropping = self.step_drop.as_ref() == Some(&step.id);
        let authoring = self.authoring(cx);
        let edit = !draft.complete && self.may_author(ChecklistRight::EditSteps, cx);
        // In a library both are done at once: its answers try out the rules being written.
        let answers = !authoring || self.is_library();
        let open = picked && self.selected_steps.len() == 1 && answers;
        let look = DrawnStep {
            step: step.clone(),
            draft: draft.clone(),
            edit,
            look: self.step_window.look,
            any_complete: self.any_step_complete(),
        };
        // A field that has the keyboard has to be there to keep it.
        let keep = open
            || self.tables.holds(&step.id)
            || [&self.step_window.focused]
                .into_iter()
                .chain(&self.step_window.ends)
                .any(|held| held.as_ref() == Some(&step.id));
        if !keep && let Some(height) = self.step_out_of_view(&look) {
            return self.step_space(&step.id, height);
        }
        self.steps_drawn.insert(step.id.clone(), look);
        let mut line = div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .min_h(theme::h_row_list())
            .child(self.step_marks(step, picked, cx));
        line = if edit {
            line.children(self.step_fields(step, window, cx))
        } else {
            line.child(self.step_words(step, authoring))
        };
        if authoring {
            line = line.child(self.step_type_button(step, edit, cx));
        }
        let done = self.step_done(step, draft.complete, cx);
        // The end goes under the words rather than leave them too little room.
        line = line.flex_wrap();
        line = if answers {
            line.child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme::s_8())
                    .ml_auto()
                    .max_w_full()
                    .children(self.step_answer(step, &draft, open, cx))
                    .child(done),
            )
        } else {
            line.child(done.ml_auto())
        };
        let details = if answers {
            self.step_details(step, &draft, open, window, cx)
        } else {
            None
        };
        let table = self.render_table(step, cx);
        self.step_frame(step, picked, dropping, cx)
            .child(line)
            .children(table)
            .children(details)
            .into_any_element()
    }

    /// The height of a step that is far from the view and would be drawn as it was the last time.
    /// It is only given its space then: a long checklist has hundreds of steps, and drawing them
    /// all takes longer than a frame.
    fn step_out_of_view(&self, look: &DrawnStep) -> Option<Pixels> {
        let id = &look.step.id;
        let size = self.step_sizes.borrow().get(id).copied()?;
        let place = self.step_bounds.borrow().get(id).copied()?;
        let view = self.step_window.view;
        // At another width the text wraps differently.
        if view.size.height <= px(0.)
            || size.width != place.size.width
            || self.steps_drawn.get(id) != Some(look)
        {
            return None;
        }
        let top = place.top() + self.step_window.scrolled;
        let near = top + size.height >= view.top() - view.size.height
            && top <= view.bottom() + view.size.height;
        (!near).then_some(size.height)
    }

    /// The space of a step that is out of view. Should it come into view all the same, because
    /// what is above it got shorter, or get another width, the next frame draws the step.
    fn step_space(&self, id: &str, height: Pixels) -> AnyElement {
        let key = id.to_owned();
        let places = Rc::clone(&self.step_bounds);
        let sizes = Rc::clone(&self.step_sizes);
        let scroll = self.body_scroll.clone();
        let painted_at = Rc::clone(&self.steps_painted_at);
        div()
            .flex_none()
            .w_full()
            .h(height)
            .child(
                gpui::canvas(
                    move |bounds, window, _| {
                        painted_at.set(scroll.offset().y);
                        let known = sizes.borrow().get(&key).map(|size| size.width);
                        if known != Some(bounds.size.width) || bounds.intersects(&scroll.bounds()) {
                            crate::redraw::after_this_frame(window);
                        }
                        places.borrow_mut().insert(key, bounds);
                    },
                    |_, (), _, _| {},
                )
                .size_full(),
            )
            .into_any_element()
    }

    /// Notes where a drawn step is and how large.
    fn measure_step(&self, id: &str) -> impl IntoElement {
        let key = id.to_owned();
        let places = Rc::clone(&self.step_bounds);
        let sizes = Rc::clone(&self.step_sizes);
        let scroll = self.body_scroll.clone();
        let painted_at = Rc::clone(&self.steps_painted_at);
        gpui::canvas(
            move |bounds, _, _| {
                painted_at.set(scroll.offset().y);
                sizes.borrow_mut().insert(key.clone(), bounds.size);
                places.borrow_mut().insert(key, bounds);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The row a step is drawn in: its highlight, selection, menu and dragging.
    fn step_frame(
        &self,
        step: &arke_project::Step,
        picked: bool,
        dropping: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let click_id = step.id.clone();
        let key_id = step.id.clone();
        let menu_id = step.id.clone();
        let drag_id = step.id.clone();
        let over_id = step.id.clone();
        let drop_id = step.id.clone();
        let selector = format!("project-step-{}", step.id);
        let group = SharedString::from(format!("project-step:{}", step.id));
        div()
            .id(SharedString::from(format!("step-{}", step.id)))
            .debug_selector(move || selector)
            .map(|row| self.read_step(row, step, picked))
            .track_focus(&self.areas.step(step.id.clone(), cx).tab_stop(true))
            .key_stop()
            .relative()
            .flex()
            .flex_col()
            .px(theme::s_8())
            .py(theme::s_2())
            .rounded(theme::r_row())
            .group(group.clone())
            .child(row_look(&group, picked, self.steps_have_keys()))
            .child(self.measure_step(&step.id))
            .when(dropping && self.step_drop_before, |d| {
                d.border_t_2().border_color(theme::signal_line())
            })
            .when(dropping && !self.step_drop_before, |d| {
                d.border_b_2().border_color(theme::signal_line())
            })
            .cursor_pointer()
            .on_key_down(cx.listener(move |pane, event: &KeyDownEvent, window, cx| {
                pane.step_menu_key(&key_id, event, window, cx);
            }))
            .on_click(cx.listener(move |pane, event: &ClickEvent, window, cx| {
                let by_key = matches!(event, ClickEvent::Keyboard(_));
                if by_key && pane.enter_table(&click_id, window, cx) {
                    return;
                }
                pane.step_menu = None;
                pane.select_step_click(
                    click_id.clone(),
                    event.modifiers().control,
                    event.modifiers().shift,
                );
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if !pane.selected_steps.contains(&menu_id) {
                        pane.selected_steps.clear();
                        pane.selected_steps.insert(menu_id.clone());
                    }
                    pane.menu = None;
                    pane.step_menu = Some(StepMenu {
                        at: event.position,
                        step_id: menu_id.clone(),
                    });
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                    if pane.may_author(ChecklistRight::Reorder, cx) {
                        pane.step_drag_at = Some(event.position);
                        pane.step_drag = Some(drag_id.clone());
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    pane.step_drag = None;
                    pane.step_drop = None;
                    pane.step_drop_group = None;
                    return;
                }
                if pane.group_drag.is_some() {
                    return;
                }
                if pane.step_drag.is_some() {
                    pane.step_drop = Some(over_id.clone());
                    pane.step_drop_group = None;
                    pane.step_drop_before =
                        before_mid(&pane.step_bounds, &over_id, event.position.y);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |pane, _: &MouseUpEvent, window, cx| {
                    if pane.group_drag.is_some() {
                        return;
                    }
                    pane.finish_step_drag(&drop_id, window, cx);
                }),
            )
    }

    /// The step's answer as typed so far, or as saved.
    fn step_draft(&self, step: &arke_project::Step) -> StepDraft {
        self.drafts
            .get(&step.id)
            .cloned()
            .unwrap_or_else(|| StepDraft::of(&step.answer))
    }

    /// The steps are drawn anew: what is known of the last frame is of other steps.
    fn forget_drawn_steps(&mut self) {
        self.tables.forget_drawn();
        self.steps_drawn.clear();
        self.step_sizes.borrow_mut().clear();
        self.step_bounds.borrow_mut().clear();
    }

    fn any_step_complete(&self) -> bool {
        self.judged().any_complete
    }

    /// The step's end: whether it is complete, then who completed it and when. The boxes of all
    /// steps are under each other: once one is complete, the others leave room for that too.
    fn step_done(
        &self,
        step: &arke_project::Step,
        complete: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let this = cx.entity().downgrade();
        let step_id = step.id.clone();
        let selector = format!("project-step-stamp-{}", step.id);
        let answer = &step.answer;
        let stamp = answer
            .initials
            .clone()
            .filter(|_| complete)
            .map(|initials| {
                let day = answer.completed_at.map(|at| self.day_text(at));
                [Some(initials), day]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        let who = answer
            .completed_by
            .clone()
            .filter(|_| complete)
            .map(|name| {
                let at = answer
                    .completed_at
                    .map(|at| format_unix(self.shell.as_ref(), at));
                [Some(name), at]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(", ")
            });
        // The initials say little to who cannot point at them for the name.
        let said = who.clone().or_else(|| stamp.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_6())
            .child(
                step_control(format!("project-step-done-{}", step.id)).child(
                    Checkbox::new(
                        SharedString::from(format!("done-{}", step.id)),
                        format!("{}: {}", t!("project.complete"), step.code),
                        complete,
                    )
                    .key_stop()
                    .disabled(!self.may_in_list(ChecklistRight::Complete, cx))
                    .child(div())
                    .gap(px(0.))
                    .on_toggle(move |on, window, cx| {
                        let step_id = step_id.clone();
                        let _ = this.update(cx, |pane, cx| {
                            if !pane.finish_cell(cx) {
                                return;
                            }
                            if on && let Some(wanted) = pane.answer_wanted(&step_id, window, cx) {
                                pane.error = Some(wanted);
                                cx.notify();
                                return;
                            }
                            if let Some(draft) = pane.drafts.get_mut(&step_id) {
                                draft.complete = on;
                            }
                            pane.save_step(&step_id, cx);
                        });
                    }),
                ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("step-stamp-{}", step.id)))
                    .when(self.any_step_complete(), |d| {
                        d.min_w(theme::scaled_px(STAMP_WIDTH))
                    })
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .when_some(said, |d, said| d.a11y_text_only(move || said))
                    .when_some(who, super::tooltips::TooltipBelowExt::tooltip_below)
                    .children(stamp.map(|text| div().debug_selector(move || selector).child(text))),
            )
    }

    /// The day of `at` (seconds since the Unix epoch) here, as day/month/year.
    pub(super) fn day_text(&self, at: u64) -> String {
        let parts = self.shell.local_parts(UNIX_EPOCH + Duration::from_secs(at));
        parts.map_or_else(
            || format_unix(self.shell.as_ref(), at),
            |[year, month, day, ..]| format!("{day:02}/{month:02}/{year:04}"),
        )
    }

    /// The step's start, in fixed places so every step's code starts at the same point: whether it
    /// is selected, its rules, and, while every step is listed, whether it is hidden.
    fn step_marks(
        &self,
        step: &arke_project::Step,
        picked: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let this = cx.entity().downgrade();
        let step_id = step.id.clone();
        let shown = self.judged().shows_step(&step.id);
        let rule = self
            .rule_mark(&step.id, !step.rules.is_empty(), cx)
            .filter(|_| shown || !step.rules.is_empty());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_4())
            .child(
                step_control(format!("project-step-select-{}", step.id))
                    .track_focus(&self.areas.step(select_box(&step.id), cx))
                    .child(
                        Checkbox::new(
                            SharedString::from(select_box(&step.id)),
                            format!("{}: {}", t!("project.select_step"), step.code),
                            picked,
                        )
                        .key_stop()
                        .child(div())
                        .gap(px(0.))
                        .on_toggle(move |_, window, cx| {
                            let step_id = step_id.clone();
                            let shift = window.modifiers().shift;
                            let _ = this.update(cx, |pane, cx| {
                                pane.step_menu = None;
                                pane.select_step_click(step_id, true, shift);
                                cx.notify();
                            });
                        }),
                    ),
            )
            .child(step_mark(format!("step-rule-{}", step.id), rule))
            .when(self.show_all_steps, |d| {
                let hidden = Self::hidden_mark(&step.id, shown, cx);
                d.child(step_mark(format!("step-hidden-{}", step.id), hidden))
            })
    }

    /// The step's code, text and tags, to read.
    fn step_words(&self, step: &arke_project::Step, authoring: bool) -> gpui::Div {
        div()
            .flex_1()
            .min_w(theme::scaled_px(STEP_WORDS_WIDTH))
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(
                div()
                    .flex_none()
                    .text_color(theme::text_subtle())
                    .child(step.code.clone()),
            )
            .children(authoring.then(|| self.part_version(&step.id)).flatten())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(step.text.clone())
                    .children(self.step_tag_row(step)),
            )
    }

    /// A field in a step's row, which takes the mouse for itself. Clicking it selects the step:
    /// opened on the press, it could move away under the pointer, which would mark its text.
    fn step_field(
        selector: String,
        step_id: &str,
        field: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let step_id = step_id.to_owned();
        step_control(selector)
            .max_w_full()
            .on_click(cx.listener(move |pane, event: &ClickEvent, _, cx| {
                if !event.modifiers().modified() {
                    pane.select_step_click(step_id.clone(), false, false);
                    cx.notify();
                }
            }))
            .child(field)
    }

    /// The step's code and text, to edit.
    fn step_fields(
        &self,
        step: &arke_project::Step,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut fields = Vec::new();
        if let Some(input) = self.step_codes.get(&step.id) {
            let focused = input.focus_handle(cx).is_focused(window);
            let field = grown_project_field(input, focused, 96., 160., window, cx);
            let selector = format!("project-step-code-wrap-{}", step.id);
            fields.push(
                Self::step_field(selector, &step.id, field, cx)
                    .flex_none()
                    .into_any_element(),
            );
        }
        fields.extend(self.part_version(&step.id));
        if let Some(input) = self.step_texts.get(&step.id) {
            let focused = input.focus_handle(cx).is_focused(window);
            let field = grown_project_field(input, focused, 280., 480., window, cx);
            let selector = format!("project-step-text-wrap-{}", step.id);
            // The line goes on beside the field and is the step's own there: only the field is
            // kept from selecting and dragging it.
            fields.push(
                div()
                    .flex_1()
                    .min_w(theme::scaled_px(STEP_WORDS_WIDTH))
                    .flex()
                    .flex_col()
                    .items_start()
                    // In a row it is as high as its text is at the width that it is left with,
                    // not at the one it asks for.
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .child(Self::step_field(selector, &step.id, field, cx).min_w_0()),
                    )
                    .children(self.step_tag_row(step))
                    .into_any_element(),
            );
        }
        fields
    }

    /// The step's answer type: a button that opens the types while it can be changed.
    fn step_type_button(
        &self,
        step: &arke_project::Step,
        edit: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        let label = type_label(step.answer_type);
        if !edit {
            return div()
                .min_w_0()
                .max_w_full()
                .text_size(theme::fs_12())
                .text_color(theme::text_subtle())
                .child(label)
                .into_any_element();
        }
        let button = MenuButton::StepType(step.id.clone());
        let opener = button.clone();
        let menu = self.step_type_menu.as_ref();
        let open = menu.is_some_and(|(_, shown)| *shown == step.id);
        step_control(format!("project-step-types-{}", step.id))
            .min_w_0()
            .max_w_full()
            .relative()
            .child(self.measure_opener(&button))
            .child(
                Button::new(
                    SharedString::from(format!("step-type-{}", step.id)),
                    format!("{label} \u{25be}"),
                )
                .max_w_full()
                .key_stop()
                .size(ButtonSize::Small)
                .read_as(|| format!("{label}: {}", step.code))
                .on_click(move |event, _, cx| {
                    let by_key = matches!(event, ClickEvent::Keyboard(_));
                    let _ = this.update(cx, |pane, cx| {
                        pane.press_menu_button(button.clone(), by_key, cx);
                    });
                })
                .into_div()
                .a11y_open_close(
                    open,
                    cx.entity().downgrade(),
                    move |pane, _, cx| {
                        if open {
                            pane.close_menus(cx);
                        } else {
                            pane.press_menu_button(opener.clone(), true, cx);
                        }
                    },
                ),
            )
            .into_any_element()
    }

    fn render_step_type_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (at, step_id) = self.step_type_menu.clone()?;
        let current = self.checklist.as_ref()?.step(&step_id)?.answer_type;
        if let Some(confirm) = self.render_table_convert(at, &step_id, cx) {
            return Some(confirm);
        }
        let mut menu = project_menu("project-step-type-menu");
        for (id, answer_type) in [
            ("step-type-yesno", AnswerType::YesNo),
            ("step-type-yesnona", AnswerType::YesNoNa),
            ("step-type-completion", AnswerType::Completion),
            ("step-type-text", AnswerType::Text),
            ("step-type-table", AnswerType::Table),
        ] {
            let step_id = step_id.clone();
            menu = menu.child(
                MenuRow::new(id, type_label(answer_type))
                    .marks(true)
                    .checked(current == answer_type)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                        pane.choose_step_type(&step_id, answer_type, window, cx);
                    })),
            );
        }
        Some(self.menu_panel(anchored().position(at), spoken::menu(menu), 0))
    }

    /// What a step shows at its end: the choices to answer with, or that a written answer is wanted.
    fn step_answer(
        &self,
        step: &arke_project::Step,
        draft: &StepDraft,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut shown = Vec::new();
        if step.answer_type == AnswerType::Table {
            shown.extend(self.table_state(step, draft.complete, cx));
            return shown;
        }
        if step.answer_type == AnswerType::Text {
            // An answer is written out under the step; without one, this says one is wanted.
            let answered = matches!(
                &draft.value,
                Some(AnswerValue::Text(text)) if !text.trim().is_empty()
            );
            if !open && !answered {
                shown.push(
                    div()
                        .flex_none()
                        .text_color(theme::text_muted())
                        .child(t!("project.text_answer").to_string())
                        .into_any_element(),
                );
            }
            return shown;
        }
        let locked = draft.complete || !self.may_in_list(ChecklistRight::Answer, cx);
        let mut choices = step_control(format!("project-step-choices-{}", step.id))
            .flex()
            .flex_wrap()
            .justify_end()
            .min_w_0()
            .gap(theme::s_4());
        for &option in step.answer_type.choices() {
            let this = cx.entity().downgrade();
            let step_id = step.id.clone();
            let selected = matches!(&draft.value, Some(AnswerValue::Choice(v)) if v == option);
            choices = choices.child(
                Button::new(
                    SharedString::from(format!("{}-{option}", step.id)),
                    choice_label(option),
                )
                .key_stop()
                .size(ButtonSize::Small)
                .variant(if selected {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Standard
                })
                .chosen(selected)
                .read_as(|| format!("{}: {}", choice_label(option), step.code))
                .disabled(locked)
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |pane, cx| {
                        pane.pick_answer(&step_id, option, window, cx);
                    });
                }),
            );
        }
        shown.push(choices.into_any_element());
        shown
    }

    /// Answers a step. "Complete, no exceptions" says all there is to say: the step is signed off
    /// with it and closes. "Complete, see comment" opens the step at its comment.
    fn pick_answer(
        &mut self,
        step_id: &str,
        option: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let signs =
            option == arke_project::NO_EXCEPTIONS && self.may_in_list(ChecklistRight::Complete, cx);
        let Some(draft) = self.drafts.get_mut(step_id) else {
            return;
        };
        if draft.complete {
            return;
        }
        draft.value = Some(AnswerValue::Choice(option.to_owned()));
        draft.complete = signs;
        if signs {
            self.selected_steps.remove(step_id);
        } else if option == arke_project::SEE_COMMENT {
            self.select_step_click(step_id.to_owned(), false, false);
            if let Some(comment) = self.comments.get(step_id) {
                window.focus(&comment.focus_handle(cx), cx);
            }
        }
        self.save_step(step_id, cx);
        cx.notify();
    }

    /// Under a step: its written answer and its comment, if it has them. Selecting the step (`open`)
    /// gives the fields to write them in.
    fn step_details(
        &self,
        step: &arke_project::Step,
        draft: &StepDraft,
        open: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let edit = open && !draft.complete && self.may_in_list(ChecklistRight::Answer, cx);
        let places = if self.show_all_steps { 3. } else { 2. };
        let mut details = div()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .pl(theme::icon() * places + theme::s_4() * (places - 1.) + theme::s_8())
            .pb(theme::s_4());
        let answer = match &draft.value {
            Some(AnswerValue::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let fields = [
            (
                "answer",
                self.answers
                    .get(&step.id)
                    .filter(|_| step.answer_type == AnswerType::Text),
                answer,
                theme::text(),
            ),
            (
                "comment",
                self.comments.get(&step.id),
                draft.comment.clone(),
                theme::text_muted(),
            ),
        ];
        let mut any = false;
        for (kind, input, text, color) in fields {
            let Some(input) = input else {
                continue;
            };
            if edit {
                any = true;
                let focused = input.focus_handle(cx).is_focused(window);
                let selector = format!("project-step-{kind}-wrap-{}", step.id);
                details = details.child(
                    step_control(selector)
                        .child(grown_project_field(input, focused, 280., 480., window, cx)),
                );
            } else if !text.trim().is_empty() {
                any = true;
                let selector = format!("project-step-{kind}-text-{}", step.id);
                details = details.child(
                    div()
                        .debug_selector(move || selector)
                        .text_color(color)
                        .child(text.trim().to_owned()),
                );
            }
        }
        any.then(|| details.into_any_element())
    }

    fn set_step_type(
        &mut self,
        step_id: &str,
        answer_type: AnswerType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = &self.checklist else {
            return;
        };
        let Some(step) = list.step(step_id) else {
            return;
        };
        if step.answer.complete || step.answer_type == answer_type {
            return;
        }
        let code = self.step_codes.get(step_id).map_or_else(
            || step.code.clone(),
            |input| input.read(cx).text().to_owned(),
        );
        let text = self.step_texts.get(step_id).map_or_else(
            || step.text.clone(),
            |input| input.read(cx).text().to_owned(),
        );
        self.write_step_def(step_id, code, text, answer_type, window, cx);
    }

    fn save_step_def(&mut self, step_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &self.checklist else {
            return;
        };
        let Some(step) = list.step(step_id) else {
            return;
        };
        let code = self.step_codes.get(step_id).map_or_else(
            || step.code.clone(),
            |input| input.read(cx).text().to_owned(),
        );
        let text = self.step_texts.get(step_id).map_or_else(
            || step.text.clone(),
            |input| input.read(cx).text().to_owned(),
        );
        if step.answer.complete || (same_text(&code, &step.code) && text == step.text) {
            return;
        }
        self.write_step_def(step_id, code, text, step.answer_type, window, cx);
    }

    fn write_step_def(
        &mut self,
        step_id: &str,
        code: String,
        text: String,
        answer_type: AnswerType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_in_list(ChecklistRight::EditSteps, cx) {
            self.error = Some(t!("project.checklist_locked").to_string());
            cx.notify();
            return;
        }
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        let who = actor(cx);
        let step_id = step_id.to_owned();
        let type_changed = self
            .checklist
            .as_ref()
            .and_then(|list| list.step(&step_id))
            .is_some_and(|step| step.answer_type != answer_type);
        self.wording_saves += 1;
        let saving = self.begin_change();
        cx.spawn_in(window, async move |this, cx| {
            let (edited, change) = cx
                .background_spawn({
                    let path = path.clone();
                    let step_id = step_id.clone();
                    async move {
                        arke_project::recorded(&path, || {
                            arke_project::update_step(
                                &path,
                                &step_id,
                                &code,
                                &text,
                                answer_type,
                                &who,
                            )
                        })
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.wording_saves -= 1;
                pane.end_change(saving.as_ref(), change, ChecklistRight::EditSteps);
                cx.notify();
                match edited {
                    Ok(_) if pane.checklist_path.as_ref() != Some(&path) => {}
                    Ok(list) if pane.holds_newer(&list) => {}
                    Ok(list) => {
                        if type_changed {
                            pane.show_edited(path, list, window, cx);
                        } else {
                            pane.list_saved_at = pane.reload_token;
                            pane.refresh_open_checklist(list, cx);
                        }
                        cx.notify();
                    }
                    Err(arke_project::Error::StepComplete) => {
                        pane.error = Some(t!("project.step_complete").to_string());
                        cx.notify();
                    }
                    Err(error) => {
                        pane.error = Some(error_text(&error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// The group of step `id`, and the step after it in that group.
    fn step_place(&self, id: &str) -> Option<(String, Option<String>)> {
        self.checklist.as_ref()?.groups.iter().find_map(|group| {
            let ix = group.steps.iter().position(|step| step.id == id)?;
            Some((
                group.id.clone(),
                group.steps.get(ix + 1).map(|step| step.id.clone()),
            ))
        })
    }

    fn finish_group_drag(&mut self, over_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.group_drag.take() else {
            return;
        };
        self.group_drop = None;
        if from == over_id {
            cx.notify();
            return;
        }
        let before = if self.group_drop_before {
            Some(over_id.to_owned())
        } else {
            self.next_group_id(over_id)
        };
        if before.as_deref() == Some(from.as_str()) {
            cx.notify();
            return;
        }
        self.edit_checklist(ChecklistRight::Reorder, window, cx, move |path, who| {
            arke_project::place_group(path, &from, before.as_deref(), who)
        });
    }

    fn next_group_id(&self, id: &str) -> Option<String> {
        let list = self.checklist.as_ref()?;
        let mut seen = false;
        for group in &list.groups {
            if seen {
                return Some(group.id.clone());
            }
            if group.id == id {
                seen = true;
            }
        }
        None
    }

    fn finish_step_drag(&mut self, before_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.step_drag.take() else {
            return;
        };
        self.step_drop = None;
        self.step_drop_group = None;
        if from == before_id {
            cx.notify();
            return;
        }
        let Some((group, next)) = self.step_place(before_id) else {
            return;
        };
        let before = if self.step_drop_before {
            Some(before_id.to_owned())
        } else {
            next
        };
        if before.as_deref() == Some(from.as_str()) {
            cx.notify();
            return;
        }
        self.edit_checklist(ChecklistRight::Reorder, window, cx, move |path, who| {
            arke_project::place_step(path, &from, before.as_deref(), Some(&group), who)
        });
    }

    /// A step let go on the heading of `group_id` becomes the first step of that group.
    fn finish_step_drag_on_group(
        &mut self,
        group_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self.step_drag.take() else {
            return;
        };
        self.step_drop = None;
        self.step_drop_group = None;
        cx.notify();
        let Some(list) = &self.checklist else {
            return;
        };
        let Some(group) = list.groups.iter().find(|group| group.id == group_id) else {
            return;
        };
        let before = group.steps.first().map(|step| step.id.clone());
        if before.as_ref() == Some(&from) {
            return;
        }
        let group_id = group_id.to_owned();
        self.edit_checklist(ChecklistRight::Reorder, window, cx, move |path, who| {
            arke_project::place_step(path, &from, before.as_deref(), Some(&group_id), who)
        });
    }

    fn render_step_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.step_menu.as_ref()?;
        let at = menu.at;
        let step_id = menu.step_id.clone();
        let open = self
            .checklist
            .as_ref()
            .and_then(|list| list.step(&step_id))
            .is_some_and(|step| !self.step_draft(step).complete);
        let complete = open && self.may_in_list(ChecklistRight::Complete, cx);
        let authoring = self.authoring(cx);
        if !complete && !authoring {
            return None;
        }
        let reorder = self.may_author(ChecklistRight::Reorder, cx);
        let remove = self.may_author(ChecklistRight::RemoveSteps, cx);
        let rules = self.may_author(ChecklistRight::RulesTags, cx);
        let row = |id: &'static str, label: String, icon: Icon, act: StepAct, on: bool| {
            let step_id = step_id.clone();
            MenuRow::new(id, label)
                .icon(icon)
                .disabled(!on)
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.run_step_menu(act, step_id.clone(), window, cx);
                }))
        };
        let mut rows = project_menu("project-step-menu").child(row(
            "step-menu-complete",
            t!("project.complete").to_string(),
            Icon::Check,
            StepAct::Complete,
            complete,
        ));
        if authoring {
            rows = rows
                .child(menu_split())
                .child(row(
                    "step-menu-up",
                    t!("project.step_up").to_string(),
                    Icon::ArrowUp,
                    StepAct::Up,
                    reorder,
                ))
                .child(row(
                    "step-menu-down",
                    t!("project.step_down").to_string(),
                    Icon::ChevronRight,
                    StepAct::Down,
                    reorder,
                ))
                .child(menu_split())
                .child(row(
                    "step-menu-delete",
                    t!("project.step_delete").to_string(),
                    Icon::Trash,
                    StepAct::Delete,
                    remove,
                ))
                .child(row(
                    "step-menu-rules",
                    t!("project.step_rules").to_string(),
                    Icon::Rule,
                    StepAct::Rules,
                    rules,
                ))
                .child(row(
                    "step-menu-tags",
                    t!("project.step_tags").to_string(),
                    Icon::Tag,
                    StepAct::Tags,
                    rules,
                ))
                .children(self.table_bar_shown(&step_id, cx).map(|(shown, on)| {
                    let label = t!("table.user_bar").to_string();
                    let act = StepAct::TableBar(!shown);
                    let row = row("step-menu-table-bar", label, Icon::ViewGrid, act, on);
                    div().child(menu_split()).child(row.checked(shown))
                }));
        }
        Some(self.menu_panel(anchored().position(at), spoken::menu(rows), 0))
    }

    fn run_step_menu(
        &mut self,
        act: StepAct,
        step_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_menu = None;
        match act {
            StepAct::Complete => self.complete_selected_steps(window, cx),
            StepAct::Up => self.move_step_by(&step_id, false, window, cx),
            StepAct::Down => self.move_step_by(&step_id, true, window, cx),
            StepAct::Delete => {
                if !self.selected_steps.contains(&step_id) {
                    self.selected_steps.clear();
                    self.selected_steps.insert(step_id);
                }
                self.delete_selected_steps(window, cx);
            }
            StepAct::Rules => self.open_rule_edit(step_id, window, cx),
            StepAct::Tags => {
                if self.selected_steps.len() > 1 && self.selected_steps.contains(&step_id) {
                    self.tag_selected_steps(window, cx);
                } else {
                    self.open_tag_dialog(TagTarget::Step(step_id), window, cx);
                }
            }
            StepAct::TableBar(on) => self.show_table_bar(&step_id, on, cx),
        }
    }

    fn editing_text(&self, window: &Window, cx: &App) -> bool {
        let focused =
            |input: &Entity<TextInput>| input.read(cx).focus_handle(cx).is_focused(window);
        self.title_input.as_ref().is_some_and(focused)
            || self
                .step_codes
                .values()
                .chain(self.step_texts.values())
                .chain(self.comments.values())
                .chain(self.answers.values())
                .any(focused)
            || self.tables.typing(window, cx)
            || self
                .renaming
                .as_ref()
                .is_some_and(|(_, input)| focused(input))
            || self
                .renaming_group
                .as_ref()
                .is_some_and(|(_, input)| focused(input))
            || self
                .rule_edit
                .as_ref()
                .is_some_and(|edit| edit.fields().into_iter().any(focused))
            || self
                .tag_dialog
                .as_ref()
                .is_some_and(|dialog| focused(&dialog.name) || focused(&dialog.hex))
            || self
                .search
                .as_ref()
                .is_some_and(|search| search.read(cx).is_focused(window, cx))
            || self.unlock_reason.as_ref().is_some_and(focused)
            || self.detail_inputs.as_ref().is_some_and(|inputs| {
                [
                    &inputs.client,
                    &inputs.period,
                    &inputs.address,
                    &inputs.contacts,
                    &inputs.purpose,
                ]
                .into_iter()
                .any(focused)
            })
    }

    fn dismiss_project_keys(&mut self, cx: &mut Context<Self>) {
        self.close_menus(cx);
        self.tables.dismiss();
        self.confirm_delete = None;
        self.confirm_no_bin = false;
        self.circles_open = false;
        self.rule_edit = None;
        self.tag_dialog = None;
        self.sign_pick = None;
        self.renaming = None;
        self.renaming_group = None;
        self.rename_sub = None;
        self.rename_token = self.rename_token.wrapping_add(1);
        self.pending_rename = None;
        self.rename_starting = false;
        self.error = None;
        self.picked = None;
        self.confirm_archive = false;
        self.leaving = false;
        self.other_numbers.clear();
        self.notice = None;
        self.conflict = None;
        self.end_search(cx);
        cx.notify();
    }

    /// Up and Down in an open checklist go through its steps. Returns whether this was one.
    fn step_arrow_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = &event.keystroke.modifiers;
        let down = match event.keystroke.key.as_str() {
            "up" => false,
            "down" => true,
            _ => return false,
        };
        let tree = self.checklist.is_none() || self.in_tree(window);
        if tree || mods.control || mods.alt || mods.platform {
            return false;
        }
        // A field in a step passes on the arrows it has no line of its own for.
        if !mods.shift
            && let Some(field) = self.focused_step_field(window, cx)
        {
            self.leave_step_field(&field, down, window, cx);
            return true;
        }
        if self.editing_text(window, cx) {
            return false;
        }
        self.keys_to_page(window, cx);
        self.move_step_selection(down, mods.shift, cx);
        true
    }

    /// Alt+Enter opens the properties of what is selected in the tree. Whether it was that.
    fn item_facts_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = &event.keystroke.modifiers;
        if event.keystroke.key != "enter"
            || !mods.alt
            || mods.control
            || mods.shift
            || mods.platform
        {
            return false;
        }
        let Some(path) = self.selected.clone() else {
            return true;
        };
        let docs = arke_project::DOCS_DIR;
        if !path.ends_with(docs) && self.project_folder().as_ref() != Some(&path) {
            self.open_item_facts(path, window, cx);
        }
        true
    }

    fn escape_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tag_dialog.is_some() {
            self.close_tag_dialog(window, cx);
        } else if self.escape_leaves_setup() {
            self.leave_settings(cx);
        } else {
            let step = self.left_table(window);
            self.close_library_box(window, cx);
            self.dismiss_project_keys(cx);
            if let Some(step) = step {
                self.select_step_click(step, false, false);
            }
        }
    }

    fn project_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;
        if key == "escape" {
            self.escape_key(window, cx);
            return;
        }

        let steps_covered = self.steps_covered(cx);
        if self.page_covered()
            || self.table_key(event, window, cx)
            || self.item_menu_key(event, window, cx)
            || (!steps_covered && self.step_arrow_key(event, window, cx))
            || self.editing_text(window, cx)
        {
            return;
        }
        let ctrl = mods.control && !mods.shift && !mods.alt;
        if steps_covered && (matches!(key, "delete" | "home" | "end") || (ctrl && key == "a")) {
            return;
        }
        let on_tree = !self.alone && (self.checklist.is_none() || self.in_tree(window));
        if ctrl && key.eq_ignore_ascii_case("a") && on_tree {
            self.pick_all(cx);
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("a") && self.checklist.is_some() {
            self.select_all_steps(cx);
            self.keys_to_page(window, cx);
            return;
        }
        if let Some(way) = Way::of(event) {
            // What was done in a checklist only comes back there: with that closed, the file is next.
            let in_list = self.can_step_back(way, cx);
            let is_last = in_list && self.undo_is_in_list(cx);
            if way == Way::Undo && !is_last && self.last_undo.is_some() {
                self.undo_delete(window, cx);
                return;
            }
            if in_list {
                self.press_step_back(way, window, cx);
                return;
            }
        }
        if self.alone {
            self.alone_key(event, window, cx);
            return;
        }
        if key.eq_ignore_ascii_case("f2") && !mods.modified() {
            if self.acts_on_item(window)
                && let Some(path) = self.selected.clone()
            {
                self.start_rename(path, window, cx);
            }
            return;
        }
        if self.changing_key(event, window, cx) {
            return;
        }
        if self.item_facts_key(event, window, cx) {
            return;
        }
        // On a button it presses that.
        if key == "enter"
            && !mods.modified()
            && self.acts_on_item(window)
            && let Some(path) = self.selected.clone()
        {
            let is_dir = self.path_is_dir(&path);
            self.open_tree_item(&path, is_dir, window, cx);
            return;
        }
        let only_shift = mods.shift && !mods.control && !mods.alt && !mods.platform;
        if on_tree && only_shift && matches!(key, "up" | "down" | "home" | "end") {
            self.pick_to(key, cx);
            return;
        }
        let in_tree = !mods.modified() && on_tree;
        if in_tree && (key == "up" || key == "down") {
            if !self.in_tree(window) {
                self.keys_to_page(window, cx);
            }
            self.move_tree_selection(key == "down", cx);
            return;
        }
        if (key == "home" || key == "end") && !mods.modified() {
            self.select_end(key == "end", !in_tree, cx);
            return;
        }
        if in_tree && key == "left" {
            self.collapse_or_parent(cx);
        } else if in_tree && key == "right" {
            self.expand_selected(cx);
        } else if mods.control && mods.shift && !mods.alt && key.eq_ignore_ascii_case("l") {
            self.create_here("checklist", window, cx);
        } else if mods.control && mods.shift && !mods.alt && key.eq_ignore_ascii_case("n") {
            self.create_here("folder", window, cx);
        } else if mods.control && mods.shift && !mods.alt && key.eq_ignore_ascii_case("i") {
            self.add_file_here(window, cx);
        }
    }

    /// Delete, and the keys to copy, cut and paste. They ask nothing, so they do something only
    /// where the keyboard is. Whether it was one of them.
    fn changing_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.to_ascii_lowercase();
        let mods = &event.keystroke.modifiers;
        let ctrl = mods.control && !mods.shift && !mods.alt;
        let on_item = self.acts_on_item(window);
        match key.as_str() {
            "c" | "x" if ctrl => {
                if on_item {
                    self.copy_selected(key == "x", cx);
                }
            }
            "v" if ctrl => {
                if on_item {
                    self.paste_clip(window, cx);
                }
            }
            "delete" if !mods.modified() => {
                if self.acts_on_steps(window, cx) {
                    self.delete_selected_steps(window, cx);
                    self.areas.on_steps = true;
                } else if let Some(path) = &self.selected.clone().filter(|_| on_item)
                    // One press is for one item: the next one is selected when it is gone.
                    && !event.is_held
                {
                    self.delete_selected(path, window, cx);
                }
            }
            _ => return false,
        }
        true
    }

    /// Whether the arrow keys go from row to row of the tree.
    fn tree_has_keys(&self) -> bool {
        self.tree_focused || (self.list_focused && self.checklist.is_none())
    }

    /// Whether they are for the steps of the open checklist.
    const fn steps_have_keys(&self) -> bool {
        self.list_focused && !self.tree_focused
    }

    /// Whether what a search found is shown in place of the open checklist: no key may reach its
    /// steps then, as nobody sees what it does.
    pub(super) fn steps_covered(&self, cx: &App) -> bool {
        self.checklist.is_some() && self.is_searching(cx)
    }

    /// Whether the settings or a dialog cover the tree and the checklist: no key may reach those
    /// then.
    fn page_covered(&self) -> bool {
        self.settings_showing()
            || self.role_needed
            || self.pending
            || self.confirm_archive
            || self.leaving
            || !self.other_numbers.is_empty()
            || self.confirm_delete.is_some()
            || self.rule_edit.is_some()
            || self.tables.builds()
            || self.circles_open
            || self.tag_dialog.is_some()
            || self.library_box.is_some()
    }

    fn is_admin(&self, cx: &App) -> bool {
        self.project.as_ref().is_some_and(|project| {
            project
                .state
                .member(&actor(cx).account)
                .is_some_and(|m| m.role == Role::Admin && m.status == MemberStatus::Approved)
        })
    }

    /// Whether the open checklist is signed off, and so takes no changes until it is unlocked.
    fn list_locked(&self) -> bool {
        self.is_second_version() || self.list_signed()
    }

    fn list_signed(&self) -> bool {
        self.checklist_path
            .as_ref()
            .zip(self.project.as_ref())
            .is_some_and(|(path, project)| {
                let key = item_key(&project.root, path);
                let locked = self.locked.as_ref();
                locked.is_none_or(|locked| arke_project::holds_key(locked, &key))
            })
    }

    /// Whether this person may use a checklist right on the open checklist, whichever mode it is
    /// in: their role holds it, and no sign-off keeps the checklist as it is.
    fn may_in_list(&self, right: ChecklistRight, cx: &App) -> bool {
        !self.list_locked() && self.may_by_role(right, cx)
    }

    /// Whether this person's role holds a checklist right.
    fn may_by_role(&self, right: ChecklistRight, cx: &App) -> bool {
        self.project
            .as_ref()
            .is_some_and(|project| project.state.may(&actor(cx).account, right))
    }

    /// Whether the checklist is in author mode, and this person's role may still use it.
    fn authoring(&self, cx: &App) -> bool {
        self.in_author_mode() && self.may_in_list(ChecklistRight::AuthorMode, cx)
    }

    /// Whether the checklist itself may be changed now: in author mode, by a role with `right`.
    fn may_author(&self, right: ChecklistRight, cx: &App) -> bool {
        self.authoring(cx) && self.may_in_list(right, cx)
    }

    /// Says why the checklist can't be changed now, if it can't.
    fn author_refused(&mut self, right: ChecklistRight, cx: &mut Context<Self>) -> bool {
        if self.may_author(right, cx) {
            return false;
        }
        let closed = self.closed_reason(right, cx);
        self.error = Some(closed.unwrap_or_else(|| t!("project.author_mode_needed").to_string()));
        cx.notify();
        true
    }

    /// Why nobody, or not this person, may use a right on the open checklist now, whichever mode it
    /// is in. `None` if they may.
    fn closed_reason(&self, right: ChecklistRight, cx: &App) -> Option<String> {
        Some(if self.locked.is_none() {
            t!("project.signs_unknown").into_owned()
        } else if let Some(archived) = self.archived() {
            let when = format_unix(&*self.shell, archived.at);
            t!("project.archived", who = archived.name, when = when).into_owned()
        } else if self.is_second_version() {
            t!("project.version_closed").into_owned()
        } else if self.list_signed() {
            t!("project.list_signed").into_owned()
        } else if self.may_by_role(right, cx) {
            return None;
        } else if right == ChecklistRight::Answer {
            t!("project.answer_locked").into_owned()
        } else {
            t!("project.checklist_locked").into_owned()
        })
    }

    fn set_author_mode(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on {
            self.turn_author_mode(false, window, cx);
        } else if self.may_in_list(ChecklistRight::AuthorMode, cx) {
            self.enter_author_mode(window, cx);
        }
    }

    /// Switches the mode once the password was typed, where there is one.
    fn turn_author_mode(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A field saves when it loses the focus, so what was typed is kept.
        window.focus(&self.focus, cx);
        if !self.finish_cell(cx) {
            return;
        }
        self.save_group_rename(window, cx);
        self.tables.dismiss();
        self.author_mode = on;
        self.circles_open = false;
        self.bar_menu = None;
        self.step_menu = None;
        self.step_type_menu = None;
        self.group_menu = None;
        self.rule_edit = None;
        self.tag_dialog = None;
        self.step_drag = None;
        self.step_drop = None;
        self.step_drop_group = None;
        self.group_drag = None;
        self.group_drop = None;
        self.error = None;
        cx.notify();
    }

    fn may_use_library(&self, cx: &App) -> bool {
        let Some(project) = &self.project else {
            return false;
        };
        let who = actor(cx);
        let Some(member) = project.state.member(&who.account) else {
            return false;
        };
        if member.status != MemberStatus::Approved || project.state.archived.is_some() {
            return false;
        }
        match member.role {
            Role::Admin => true,
            Role::Author => project.state.policies.library_author,
            Role::Preparer => project.state.policies.library_preparer,
            Role::Reviewer => project.state.policies.library_reviewer,
            Role::Viewer => false,
        }
    }

    fn may_edit(&self, cx: &App) -> bool {
        let Some(project) = &self.project else {
            return false;
        };
        let who = actor(cx);
        let Some(member) = project.state.member(&who.account) else {
            return false;
        };
        if member.status != MemberStatus::Approved || project.state.archived.is_some() {
            return false;
        }
        let policies = &project.state.policies;
        if !policies.lock_structure {
            return member.role != Role::Viewer;
        }
        match member.role {
            Role::Admin => true,
            Role::Author => policies.structure_author,
            Role::Preparer => policies.structure_preparer,
            Role::Reviewer => policies.structure_reviewer,
            Role::Viewer => false,
        }
    }

    fn toggle_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.collapsed.remove(path) {
            self.collapsed.insert(path.to_path_buf());
        }
        cx.notify();
    }

    fn visible_tree_rows(&self) -> Vec<(PathBuf, bool, bool)> {
        let Some(tree) = self.tree.clone() else {
            return Vec::new();
        };
        let shown = self.arranged_tree(tree);
        let mut rows = Vec::new();
        self.collect_visible_rows(&shown, 0, &mut rows);
        rows
    }

    /// The rows shown under `item`, which [`Self::arranged_tree`] has already filtered.
    fn collect_visible_rows(
        &self,
        item: &TreeItem,
        depth: usize,
        rows: &mut Vec<(PathBuf, bool, bool)>,
    ) {
        if depth > 0 {
            rows.push((item.path.clone(), item.is_dir, !item.children.is_empty()));
            if item.is_dir && self.collapsed.contains(&item.path) {
                return;
            }
        }
        for child in &item.children {
            self.collect_visible_rows(child, depth + 1, rows);
        }
    }

    /// Home and End: the first or last step of the open checklist, or row of the tree.
    fn select_end(&mut self, last: bool, in_steps: bool, cx: &mut Context<Self>) {
        if in_steps {
            self.step_cursor = None;
            self.move_step_selection(!last, false, cx);
        } else {
            self.selected = None;
            self.move_tree_selection(!last, cx);
        }
    }

    fn move_tree_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        let mut rows = self.visible_tree_rows();
        rows.retain(|(path, _, _)| !is_group_path(path));
        if rows.is_empty() {
            return;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|path| rows.iter().position(|(held, _, _)| held == path));
        let next = match (at, down) {
            (None, true) => 0,
            (None, false) => rows.len() - 1,
            (Some(ix), true) => (ix + 1).min(rows.len() - 1),
            (Some(ix), false) => ix.saturating_sub(1),
        };
        let (path, _, _) = rows[next].clone();
        self.scroll_tree_to(&path);
        self.selected = Some(path);
        self.picked = None;
        self.presented = None;
        cx.notify();
    }

    fn collapse_or_parent(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        if self.path_is_dir(&path) && !self.collapsed.contains(&path) {
            self.collapsed.insert(path);
            cx.notify();
            return;
        }
        if let Some(parent) = path.parent()
            && self.path_is_dir(parent)
            && self
                .project
                .as_ref()
                .is_some_and(|project| parent != arke_project::docs_dir(&project.root))
        {
            self.scroll_tree_to(parent);
            self.selected = Some(parent.to_path_buf());
            cx.notify();
        }
    }

    fn expand_selected(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        if self.path_is_dir(&path) {
            self.collapsed.remove(&path);
            cx.notify();
        }
    }

    /// The row after that of `path` in the same folder, `items` left out.
    fn next_tree_sibling(&self, path: &Path, items: &[PathBuf]) -> Option<PathBuf> {
        let rows = self.visible_tree_rows();
        let at = rows.iter().position(|(held, _, _)| held == path)?;
        let parent = path.parent()?;
        rows.into_iter()
            .skip(at + 1)
            .find(|(held, _, _)| held.parent() == Some(parent) && !items.contains(held))
            .map(|(held, _, _)| held)
    }

    fn path_is_dir(&self, path: &Path) -> bool {
        fn walk(item: &TreeItem, path: &Path) -> Option<bool> {
            if item.path == path {
                return Some(item.is_dir);
            }
            item.children.iter().find_map(|child| walk(child, path))
        }
        self.tree
            .as_ref()
            .and_then(|tree| walk(tree, path))
            .unwrap_or(false)
    }

    fn destination(&self) -> Option<PathBuf> {
        let root = self.project.as_ref()?.root.clone();
        let docs = arke_project::docs_dir(&root);
        let Some(selected) = &self.selected else {
            return Some(docs);
        };
        if self.path_is_dir(selected) {
            Some(selected.clone())
        } else {
            selected.parent().map(Path::to_path_buf).or(Some(docs))
        }
    }

    fn create_here(&mut self, kind: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_edit(cx) {
            self.error = Some(t!("project.locked").to_string());
            cx.notify();
            return;
        }
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let Some(parent) = self.destination() else {
            return;
        };
        let who = actor(cx);
        let title = if kind == "folder" {
            t!("project.new_folder").to_string()
        } else if kind == "report" {
            format!(
                "{}{}",
                t!("menu.new_slide_report"),
                crate::reports::EXTENSION
            )
        } else {
            t!("project.new_checklist").to_string()
        };
        self.menu = None;
        cx.spawn_in(window, async move |this, cx| {
            let made = cx
                .background_spawn(async move {
                    if kind == "folder" {
                        arke_project::create_folder(&root, &parent, &title, &who)
                    } else if kind == "report" {
                        let blank = crate::reports::BLANK;
                        arke_project::create_file(&root, &parent, &title, blank, &who)
                    } else {
                        arke_project::create_checklist(&root, &parent, &title, &who)
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| match made {
                Ok(path) => {
                    pane.selected = Some(path.clone());
                    pane.pending_scroll = Some(path.clone());
                    pane.pending_rename = Some(path.clone());
                    if kind == "checklist" {
                        pane.pending_open = Some(path);
                    }
                    pane.reload_and_check(window, cx);
                }
                Err(error) => {
                    pane.error = Some(error_text(&error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Shows `project` from now on. One just opened, or renamed, goes first in the recent ones,
    /// unless it is a library.
    fn take_project(&mut self, project: arke_project::OpenProject, cx: &mut Context<Self>) {
        let held = self.project.insert(project);
        let library = held.state.library.is_some();
        let held = crate::session_state::RecentProject {
            path: held.root.clone(),
            name: held.file.name.clone(),
        };
        if library || self.remembered.as_ref() == Some(&held) {
            return;
        }
        self.remembered = Some(held.clone());
        if let Some(store) = SettingsStore::try_global(cx) {
            store.update(cx, |store, cx| store.remember_project(held, cx));
        }
    }

    fn add_file_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_edit(cx) {
            self.error = Some(t!("project.locked").to_string());
            cx.notify();
            return;
        }
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let Some(parent) = self.destination() else {
            return;
        };
        let request = crate::shell::PickRequest {
            folders: false,
            title: t!("project.add_file").to_string(),
            filter_name: t!("project.add_file").to_string(),
            patterns: "*.*".into(),
            folder: Some(parent.clone()),
        };
        let shell = Arc::clone(&self.shell);
        let owner = crate::explorer::Explorer::owner_from(window);
        let who = actor(cx);
        self.menu = None;
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("project-pick-file", move || {
            let _ = tx.send(shell.pick_file(&request, owner));
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.recv_async().await.ok().and_then(Result::ok).flatten();
            let Some(source) = picked else {
                return;
            };
            let added = cx
                .background_spawn(
                    async move { arke_project::add_file(&root, &parent, &source, &who) },
                )
                .await;
            let _ = this.update_in(cx, |pane, window, cx| match added {
                Ok(_) => pane.reload_and_check(window, cx),
                Err(error) => {
                    pane.error = Some(error_text(&error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_edit(cx) {
            self.error = Some(t!("project.locked").to_string());
            self.rename_starting = false;
            cx.notify();
            return;
        }
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            self.rename_starting = false;
            return;
        };
        self.rename_starting = true;
        self.rename_token = self.rename_token.wrapping_add(1);
        let token = self.rename_token;
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            let open = cx
                .background_spawn({
                    let root = root.clone();
                    let path = path.clone();
                    async move { arke_project::list_is_open_elsewhere(&root, &path, &who) }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                if pane.rename_token != token {
                    return;
                }
                pane.rename_starting = false;
                if open {
                    pane.error = Some(t!("project.list_open").to_string());
                    pane.open_pending_checklist(window, cx);
                    cx.notify();
                    return;
                }
                pane.begin_rename(path, window, cx);
            });
        })
        .detach();
    }

    fn open_pending_checklist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some()
            || self.pending_rename.is_some()
            || self.rename_starting
            || self.project.is_none()
        {
            return;
        }
        if let Some(path) = self.pending_open.take() {
            self.open_checklist(&path, window, cx);
        }
    }

    fn begin_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let shown = if self.path_is_dir(&path) {
            path.file_name()
                .map_or_default(|n| n.to_string_lossy().into_owned())
        } else {
            arke_project::name_stem(&path)
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.menu_rename").to_string(), cx).key_stop();
            input.set_text(shown, cx);
            input
        });
        input.update(cx, TextInput::select_all_text);
        window.focus(&input.read(cx).focus_handle(cx), cx);
        self.rename_sub = Some(
            cx.subscribe_in(&input, window, |pane, _, event, window, cx| {
                if matches!(event, InputEvent::Confirm) {
                    pane.finish_rename(window, cx);
                } else if matches!(event, InputEvent::Cancel) {
                    pane.renaming = None;
                    pane.rename_sub = None;
                    pane.rename_token = pane.rename_token.wrapping_add(1);
                    if let Some(path) = pane.pending_open.take() {
                        pane.open_checklist(&path, window, cx);
                    }
                    cx.notify();
                } else {
                    cx.notify();
                }
            }),
        );
        self.renaming = Some((path, input));
        self.menu = None;
        cx.notify();
    }

    fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .renaming
            .as_ref()
            .is_some_and(|(path, _)| self.holds_open_list(path));
        if open && !self.cell_is_done(window, cx) {
            return;
        }
        let Some((path, input)) = self.renaming.take() else {
            return;
        };
        self.rename_sub = None;
        self.rename_token = self.rename_token.wrapping_add(1);
        self.pending_rename = None;
        cx.notify();
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let name = input.read(cx).text().to_string();
        let who = actor(cx);
        let renamed_from = path.clone();
        // One that is open here stays open: what is unsaved goes with it.
        let unsaved = if self.holds_open_list(&path) {
            self.unsaved(cx)
        } else {
            None
        };
        // A new checklist opens once it has its name: until then its file is about to move.
        let opens = self.pending_open.take_if(|open| *open == path).is_some();
        let saves = unsaved.is_some();
        cx.spawn_in(window, async move |this, cx| {
            let (renamed, refused) = cx
                .background_spawn(async move {
                    Unsaved::save_first(unsaved, || {
                        arke_project::rename_item(&root, &path, &name, &who)
                    })
                })
                .await;
            let _ = this.update(cx, |pane, cx| pane.keep_refused(refused, cx));
            let _ = this.update_in(cx, |pane, window, cx| match renamed {
                Ok(next) => {
                    pane.follow_moved(&renamed_from, &next, cx);
                    tell_moved(vec![(renamed_from.clone(), next.clone())], cx);
                    if pane.selected.as_ref() == Some(&renamed_from) {
                        pane.selected = Some(next.clone());
                    }
                    if opens {
                        pane.pending_open.get_or_insert_with(|| next.clone());
                    }
                    pane.pending_scroll = Some(next);
                    pane.reload_and_check(window, cx);
                }
                Err(error) => {
                    // It kept its name. Opening it takes away an older error, so that goes first.
                    if opens {
                        pane.open_checklist(&renamed_from, window, cx);
                    } else if saves {
                        pane.reload(window, cx);
                    }
                    pane.error = Some(match error {
                        arke_project::Error::ChecklistOpen => t!("project.list_open").to_string(),
                        error => error_text(&error),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Deletes the item at `path`, with all that is selected if it is one of that.
    fn delete_selected(&mut self, path: &Path, window: &Window, cx: &mut Context<Self>) {
        if !self.may_edit(cx) {
            self.error = Some(t!("project.locked").to_string());
            cx.notify();
            return;
        }
        self.menu = None;
        let paths = self.items_with(path);
        if paths.is_empty() {
            return;
        }
        let recycle = self.shell.has_recycle_bin(path);
        // What nobody can see is not to go without a word.
        let ask = !recycle
            || self.hidden_inside(&paths) > 0
            || !self.signed_by(&paths).is_empty()
            || SettingsStore::try_global(cx)
                .is_some_and(|store| store.read(cx).settings.confirm_recycle);
        if ask {
            self.confirm_delete = Some(paths);
            self.confirm_no_bin = !recycle;
            cx.notify();
            return;
        }
        self.recycle_selected(paths, window, cx);
    }

    fn drag_place_before(
        &self,
        items: &[PathBuf],
        dest: &Path,
        over: Option<&Path>,
        before: bool,
    ) -> Option<PathBuf> {
        let target = over?;
        if target == dest && self.path_is_dir(target) {
            return None;
        }
        if is_group_path(target) {
            return None;
        }
        if before {
            Some(target.to_path_buf())
        } else {
            self.next_tree_sibling(target, items)
        }
    }

    /// Ends a drag whose button was let go where nothing here heard of it.
    fn forget_drag(&mut self, cx: &mut Context<Self>) {
        let held = project_drag().lock().take().is_some();
        if held || self.drag_from.is_some() || self.drop_on.is_some() {
            self.drag_from = None;
            self.drag_at = None;
            self.dragging = false;
            self.drop_on = None;
            self.drop_over = None;
            cx.notify();
        }
    }

    fn finish_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drag_from = None;
        let items = project_drag().lock().take().unwrap_or_default();
        let dest = self.drop_on.take();
        let over = self.drop_over.take();
        let before = self.drop_before;
        let dragging = self.dragging || dest.is_some();
        self.dragging = false;
        self.drag_at = None;
        let (Some(first), Some(dest)) = (items.first().cloned(), dest) else {
            cx.notify();
            return;
        };
        if !dragging {
            cx.notify();
            return;
        }
        self.drop_items(items, &first, dest, over, before, window, cx);
    }

    /// Moves or copies what was dragged within the tree, or from another project, to `dest`.
    fn drop_items(
        &mut self,
        items: Vec<PathBuf>,
        first: &Path,
        dest: PathBuf,
        over: Option<PathBuf>,
        before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Let go on itself, it stays where it is.
        let is_own = |item: &PathBuf| over.as_ref() == Some(item);
        let inside = |item: &PathBuf| arke_core::path::is_within(&dest, item);
        if is_group_path(&dest)
            || items.iter().any(is_own)
            || (items.len() > 1 && items.iter().any(inside))
        {
            cx.notify();
            return;
        }
        if !self.may_edit(cx) {
            self.error = Some(t!("project.locked").to_string());
            cx.notify();
            return;
        }
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let who = actor(cx);
        let same = arke_core::path::is_within(first, &root);
        // Dragging inside the project moves; Ctrl copies.
        let copy = window.modifiers().control;
        let moving = same && !copy;
        let place_before = self.drag_place_before(&items, &dest, over.as_deref(), before);
        let verb = if moving { "op.move" } else { "op.copy" };
        let subject = Some((item_name(first), items.len()));
        let (job, progress) = crate::op_center::OpCenter::begin(cx, verb, subject);
        progress.set_work_total(items.len() as u64, false);
        // A copy has what was typed in the checklist just now.
        let mut typed = self.typed_in(&items, cx);
        cx.spawn_in(window, async move |this, cx| {
            let (moved, typed) = cx
                .background_spawn({
                    let progress = Arc::clone(&progress);
                    async move {
                        if let Err(error) = typed.save() {
                            return ((Vec::new(), Some(error)), typed);
                        }
                        let busy = |item: &PathBuf| arke_project::item_is_busy(item, &who);
                        if !moving && items.iter().any(busy) {
                            let open = arke_project::Error::ChecklistOpen;
                            return ((Vec::new(), Some(open)), typed);
                        }
                        let made = || progress.add_work_done(1);
                        let before = place_before.as_deref();
                        let done = if moving {
                            move_to_place(&root, &items, &dest, before, &who, made)
                        } else {
                            copy_to_place(&root, &items, &dest, before, &who, made)
                        };
                        if done.1.is_none() {
                            progress.finish_work();
                        }
                        (done, typed)
                    }
                })
                .await;
            let _ = this.update(cx, |pane, cx| pane.take_back(typed, cx));
            let (done, failed) = moved;
            let outcome = match &failed {
                None => Ok(OpOutcome::Done),
                Some(error) => Err(error.to_string()),
            };
            let _ = cx.update(|_, cx| {
                crate::op_center::OpCenter::finish(cx, job, verb, &outcome);
            });
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.error = failed.map(|error| match error {
                    arke_project::Error::ChecklistOpen if moving => {
                        t!("project.open_list_move").to_string()
                    }
                    arke_project::Error::ChecklistOpen => t!("project.open_list_copy").to_string(),
                    error => error_text(&error),
                });
                cx.notify();
                // What was done before one that could not be stays so.
                if done.is_empty() {
                    return;
                }
                if moving {
                    for (from, next) in &done {
                        pane.follow_moved(from, next, cx);
                    }
                }
                pane.pick_items(done.iter().map(|(_, next)| next.clone()).collect());
                if moving {
                    tell_moved(done, cx);
                }
                pane.reload_and_check(window, cx);
            });
        })
        .detach();
    }

    fn holds_open_list(&self, path: &Path) -> bool {
        self.checklist_path.as_ref().is_some_and(|open| {
            arke_core::path::same(open, path) || arke_core::path::is_within(open, path)
        })
    }

    fn follow_moved(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let Some(open) = self.checklist_path.clone() else {
            return;
        };
        let next = if arke_core::path::same(&open, from) {
            to.to_path_buf()
        } else if arke_core::path::is_within(&open, from) {
            let rest = open.strip_prefix(from).map_or_else(
                |_| PathBuf::from(open.file_name().unwrap_or_default()),
                Path::to_path_buf,
            );
            to.join(rest)
        } else {
            return;
        };
        self.checklist_path = Some(next.clone());
        self.tables.follow_moved(&next);
        // The mark is the checklist's, wherever its file is.
        if let Some(held) = self.list_held.replace(next.clone()) {
            arke_project::release_list(&held);
        }
        arke_project::hold_list(&next);
        if self.alone {
            self.path.clone_from(&next);
            if let Some(explorer) = &self.explorer {
                explorer.update(cx, |explorer, _| explorer.lone_list_moved(&open, &next));
            }
        }
        if self.selected.as_ref() == Some(&open) {
            self.selected = Some(next);
        }
        // What could not be saved while it was on its way.
        let ids: Vec<String> = self.drafts.keys().cloned().collect();
        self.save_steps(&ids, cx);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the tree menu lists every command for the selected item"
    )]
    fn render_tree_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let target = menu.target.clone();
        let is_dir = menu.is_dir;
        let at = menu.at;
        let row = |id: &'static str, label: String, shortcut: String, icon: Icon, act: TreeAct| {
            let target = target.clone();
            MenuRow::new(id, label)
                .icon(icon)
                .when_some(
                    (!shortcut.is_empty()).then_some(shortcut),
                    MenuRow::shortcut,
                )
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.run_menu(act, target.clone(), window, cx);
                }))
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        // Of several items only what can be done with all of them.
        let items = target
            .as_deref()
            .map_or_default(|path| self.items_with(path));
        let many = items.len() > 1;
        if is_dir && !many {
            rows.push(row(
                "project-menu-checklist",
                t!("project.menu_new_checklist").to_string(),
                "Ctrl+Shift+L".to_string(),
                Icon::SlideChecklist,
                TreeAct::Checklist,
            ));
            rows.push(row(
                "project-menu-folder",
                t!("project.menu_new_folder").to_string(),
                crate::commands::key_now("new_folder", cx).unwrap_or_default(),
                Icon::FolderPlus,
                TreeAct::Folder,
            ));
            if self.shell.makes_reports() {
                rows.push(row(
                    "project-menu-report",
                    t!("menu.new_slide_report").to_string(),
                    String::new(),
                    Icon::SlideReport,
                    TreeAct::Report,
                ));
            }
            rows.push(row(
                "project-menu-file",
                t!("project.menu_add_file").to_string(),
                "Ctrl+Shift+I".to_string(),
                Icon::Plus,
                TreeAct::File,
            ));
            rows.push(menu_split().into_any_element());
        }
        if target.as_ref().is_some_and(|path| {
            self.project.as_ref().is_some_and(|project| {
                path != &project.root && path != &arke_project::docs_dir(&project.root)
            })
        }) {
            if !many {
                rows.push(Self::tree_submenu_host(
                    MenuRow::new("project-menu-open-sub", t!("project.menu_open").to_string())
                        .icon(Icon::Open)
                        .submenu(false)
                        .on_hover(cx.listener(|pane, hovered: &bool, _, cx| {
                            if *hovered {
                                pane.tree_sub = Some(TreeSub::Open);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                            pane.tree_sub = Some(TreeSub::Open);
                            cx.notify();
                        })),
                    TreeSub::Open,
                    Rc::clone(&self.open_row_bounds),
                    cx,
                ));
                rows.push(menu_split().into_any_element());
                rows.push(row(
                    "project-menu-rename",
                    t!("project.menu_rename").to_string(),
                    crate::commands::key_now("rename", cx).unwrap_or_default(),
                    Icon::Rename,
                    TreeAct::Rename,
                ));
            }
            rows.push(row(
                "project-menu-delete",
                t!("project.menu_delete").to_string(),
                crate::commands::key_now("delete", cx).unwrap_or_default(),
                Icon::Trash,
                TreeAct::Delete,
            ));
            rows.push(row(
                "project-menu-copy",
                t!("project.menu_copy").to_string(),
                crate::commands::key_now("copy", cx).unwrap_or_default(),
                Icon::Copy,
                TreeAct::Copy,
            ));
            rows.push(row(
                "project-menu-cut",
                t!("project.menu_cut").to_string(),
                crate::commands::key_now("cut", cx).unwrap_or_default(),
                Icon::Cut,
                TreeAct::Cut,
            ));
            if !many {
                rows.push(row(
                    "project-menu-paste",
                    t!("project.menu_paste").to_string(),
                    crate::commands::key_now("paste", cx).unwrap_or_default(),
                    Icon::Paste,
                    TreeAct::Paste,
                ));
            }
            let tagged = !items.iter().any(|item| self.path_is_dir(item));
            if tagged || !many {
                rows.push(menu_split().into_any_element());
            }
            if tagged {
                rows.push(row(
                    "project-menu-tags",
                    t!("project.menu_tags").to_string(),
                    String::new(),
                    Icon::Tag,
                    TreeAct::Tags,
                ));
            }
            if !many {
                rows.push(row(
                    "project-menu-properties",
                    t!("menu.properties").to_string(),
                    crate::commands::key_now("properties", cx).unwrap_or_default(),
                    Icon::Info,
                    TreeAct::Properties,
                ));
            }
            if !many && !self.may_sign_roles(cx).is_empty() {
                rows.push(Self::tree_submenu_host(
                    MenuRow::new("project-menu-sign", t!("project.menu_sign").to_string())
                        .icon(Icon::Signature)
                        .submenu(false)
                        .on_hover(cx.listener(|pane, hovered: &bool, _, cx| {
                            if *hovered {
                                pane.tree_sub = Some(TreeSub::Sign);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                            pane.tree_sub = Some(TreeSub::Sign);
                            cx.notify();
                        })),
                    TreeSub::Sign,
                    Rc::clone(&self.sign_row_bounds),
                    cx,
                ));
            }
        }
        if !target.as_ref().is_some_and(|path| {
            self.project.as_ref().is_some_and(|project| {
                path != &project.root && path != &arke_project::docs_dir(&project.root)
            })
        }) {
            rows.push(row(
                "project-menu-paste",
                t!("project.menu_paste").to_string(),
                crate::commands::key_now("paste", cx).unwrap_or_default(),
                Icon::Paste,
                TreeAct::Paste,
            ));
        }
        Some(
            self.menu_panel(
                anchored().position(at),
                spoken::menu(div().id("project-tree-menu"))
                    .debug_selector(|| "project-tree-menu".to_owned())
                    .occlude()
                    .relative()
                    .min_w(theme::scaled_px(240.))
                    .py(theme::s_4())
                    .rounded(theme::r_12())
                    .bg(theme::overlay())
                    .shadow(theme::elev_menu())
                    .text_size(theme::fs_14())
                    .text_color(theme::text())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(menu_bounds_canvas(Rc::clone(&self.tree_menu_bounds)))
                    .children(rows),
                0,
            ),
        )
    }

    fn render_tree_flyout(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let target = menu.target.clone();
        let is_dir = menu.is_dir;
        let (sub, panel) = match self.tree_sub {
            Some(TreeSub::Open) => (TreeSub::Open, Self::render_open_submenu(target, is_dir, cx)),
            Some(TreeSub::Sign) => (TreeSub::Sign, self.render_sign_submenu(target, cx)),
            None => return None,
        };
        Some(
            self.menu_panel(
                anchored()
                    .position(self.tree_submenu_origin(sub))
                    .snap_to_window(),
                panel,
                1,
            ),
        )
    }

    fn render_open_submenu(
        target: Option<PathBuf>,
        is_dir: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = |id: &'static str, label: String, shortcut: String, icon: Icon, act: TreeAct| {
            let target = target.clone();
            MenuRow::new(id, label)
                .icon(icon)
                .when_some(
                    (!shortcut.is_empty()).then_some(shortcut),
                    MenuRow::shortcut,
                )
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    pane.run_menu(act, target.clone(), window, cx);
                }))
        };
        if let Some(path) = &target
            && !is_dir
            && arke_project::is_list_path(path)
        {
            return Self::open_submenu_panel(alone::open_rows(path, cx));
        }
        let mut rows = vec![row(
            "project-menu-open",
            t!("project.menu_open").to_string(),
            "Enter".to_string(),
            Icon::Open,
            TreeAct::Open,
        )];
        if let Some(path) = target.as_ref()
            && !is_dir
            && project_tab_file(path)
        {
            let settings =
                SettingsStore::try_global(cx).map(|store| store.read(cx).settings.clone());
            let internal = settings
                .as_ref()
                .map(|settings| project_opens_inside(path, settings));
            rows.push(row(
                "project-menu-open-tab",
                t!("menu.open_in_new_tab").to_string(),
                String::new(),
                Icon::TabOpen,
                TreeAct::OpenTab,
            ));
            if internal == Some(true) {
                rows.push(row(
                    "project-menu-open-externally",
                    t!("menu.open_externally").to_string(),
                    String::new(),
                    Icon::External,
                    TreeAct::OpenOutside,
                ));
            } else if internal == Some(false) {
                rows.push(row(
                    "project-menu-open-internally",
                    t!("menu.open_internally").to_string(),
                    String::new(),
                    Icon::Open,
                    TreeAct::OpenInside,
                ));
            }
        }
        Self::open_submenu_panel(rows)
    }

    fn open_submenu_panel(rows: Vec<MenuRow>) -> AnyElement {
        spoken::menu(div().id("project-open-submenu"))
            .occlude()
            .min_w(theme::scaled_px(220.))
            .py(theme::s_4())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_menu())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(rows)
            .into_any_element()
    }

    fn render_sign_submenu(&self, target: Option<PathBuf>, cx: &mut Context<Self>) -> AnyElement {
        let who = actor(cx);
        let mut rows = Vec::new();
        for role in self.may_sign_roles(cx) {
            let SignRole {
                id, name, color, ..
            } = role;
            let signed = target
                .as_ref()
                .is_some_and(|path| self.signed_now(path, &who.account, &id));
            let target_click = target.clone();
            rows.push(
                MenuRow::new(
                    SharedString::from(format!("project-menu-sign-{id}")),
                    if signed {
                        t!("project.menu_unsign_as", role = name).into_owned()
                    } else {
                        t!("project.menu_sign_as", role = name).into_owned()
                    },
                )
                .icon_element(
                    gpui::svg()
                        .path(Icon::Signature.path())
                        .size(theme::scaled_px(16.))
                        .text_color(sign_ink(color)),
                )
                .on_click(cx.listener(move |pane, _: &ClickEvent, window, cx| {
                    if let Some(path) = target_click.clone() {
                        pane.selected = Some(path.clone());
                        pane.toggle_sign_role(path, id.clone(), window, cx);
                    }
                })),
            );
        }
        spoken::menu(div().id("project-sign-submenu"))
            .debug_selector(|| "project-sign-submenu".to_owned())
            .occlude()
            .min_w(theme::scaled_px(220.))
            .py(theme::s_4())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_menu())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(rows)
            .into_any_element()
    }

    fn tree_submenu_host(
        row: MenuRow,
        sub: TreeSub,
        bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .relative()
            .child(menu_bounds_canvas(bounds))
            .child(row)
            .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                let moved = pane.tree_sub != Some(sub)
                    || pane
                        .tree_sub_at
                        .is_none_or(|at| (at.y - event.position.y).abs() > px(1.));
                pane.tree_sub = Some(sub);
                pane.tree_sub_at = Some(event.position);
                if moved {
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn tree_submenu_origin(&self, sub: TreeSub) -> Point<Pixels> {
        let row = match sub {
            TreeSub::Open => *self.open_row_bounds.borrow(),
            TreeSub::Sign => *self.sign_row_bounds.borrow(),
        };
        if let Some(row) = row {
            return Point {
                x: row.origin.x + row.size.width,
                y: row.origin.y,
            };
        }
        let y = self
            .tree_sub_at
            .map(|at| at.y)
            .or_else(|| self.menu.as_ref().map(|menu| menu.at.y))
            .unwrap_or(px(0.));
        let x = self
            .tree_menu_bounds
            .borrow()
            .map(|menu| menu.origin.x + menu.size.width)
            .or_else(|| {
                self.menu
                    .as_ref()
                    .map(|menu| menu.at.x + theme::scaled_px(240.))
            })
            .unwrap_or(px(0.));
        Point { x, y }
    }

    fn fitted_column_width(&self, column: &str) -> f32 {
        // One mark per row, whatever the header says.
        if column == "status" {
            return default_column_width(column);
        }
        let mut chars = column_label(column).chars().count() + 2;
        for (path, is_dir, _) in self.visible_tree_rows() {
            let text = match column {
                "name" => self.tree_row_name(&path),
                "tags" => self.file_tag_label(&path),
                "signed" => self.signed_label(&path),
                "type" => item_type_label(&path, is_dir),
                "path" => path.display().to_string(),
                "size" => self.size_label(&path, is_dir),
                "modified" => self.modified_label(&path),
                _ => String::new(),
            };
            chars = chars.max(text.chars().count());
        }
        let extra = if column == "name" {
            self.name_column_chrome()
        } else {
            20.
        };
        (chars as f32 * 7.4 + extra)
            .max(header_column_width(column))
            .clamp(MIN_COLUMN_WIDTH, 480.)
    }

    fn tree_row_name(&self, path: &Path) -> String {
        if let Some(name) = path
            .to_string_lossy()
            .strip_prefix("arke-group:")
            .map(str::to_owned)
        {
            return name;
        }
        self.tree_item(path)
            .map_or_else(String::new, |item| item.name.clone())
    }

    fn name_column_chrome(&self) -> f32 {
        let mut extra: f32 = 56.;
        if let Some(tree) = self.tree.clone() {
            let shown = self.arranged_tree(tree);
            extra = extra.max(self.deepest_name_chrome(&shown, 0));
        }
        extra
    }

    fn deepest_name_chrome(&self, item: &TreeItem, depth: usize) -> f32 {
        let mut extra = if depth == 0 {
            56.
        } else {
            let step = f32::from(theme::tree_indent()) / f32::from(theme::scaled_px(1.)).max(0.01);
            step * (depth - 1) as f32 + 16. + 16. + 12.
        };
        let collapsed = depth > 0 && item.is_dir && self.collapsed.contains(&item.path);
        if !collapsed {
            for child in &item.children {
                extra = extra.max(self.deepest_name_chrome(child, depth + 1));
            }
        }
        extra
    }

    fn fit_column_to_contents(&mut self, column: &str, cx: &mut Context<Self>) {
        self.column_user_sized.remove(column);
        let width = self.fitted_column_width(column);
        self.column_widths.insert(column.to_owned(), width);
        self.save_tree_layout(cx);
        cx.notify();
    }

    fn column_span(&self) -> f32 {
        let gaps = 6. * self.columns.len().saturating_sub(1) as f32;
        self.columns
            .iter()
            .map(|column| self.column_width(column))
            .sum::<f32>()
            + gaps
            + 40.
    }

    fn tree_logical_width(&self) -> f32 {
        let scale = f32::from(theme::scaled_px(1.)).max(1.);
        f32::from(self.tree_width) / scale
    }

    fn tree_content_width(&self) -> Pixels {
        let live = theme::scaled_px(self.column_span()).max(self.tree_width);
        self.resize_content.map_or(live, |held| live.max(held))
    }

    fn fit_content_columns(&mut self) {
        for shown in self.columns.clone() {
            if shown == "name" {
                let width = self.column_width("name");
                self.column_widths.insert(shown, width);
                continue;
            }
            if self.column_user_sized.contains(&shown) {
                let width = self.column_width(&shown);
                self.column_widths.insert(shown, width);
                continue;
            }
            let width = self.fitted_column_width(&shown);
            self.column_widths.insert(shown, width);
        }
    }

    fn fit_shown_columns(&mut self, cx: &mut Context<Self>) {
        for shown in self.columns.clone() {
            if self.column_user_sized.contains(&shown) {
                continue;
            }
            let width = self.fitted_column_width(&shown);
            self.column_widths.insert(shown, width);
        }
        self.fit_tree_to_columns(cx);
        self.fit_columns_into_tree();
        self.save_tree_layout(cx);
    }

    fn refit_columns_to_tree(&mut self) {
        self.fit_content_columns();
        self.fit_columns_into_tree();
    }

    /// Narrows the columns until they fit the tree. One set by hand keeps its width: the tree
    /// scrolls sideways instead.
    fn fit_columns_into_tree(&mut self) {
        let avail = self.tree_logical_width();
        loop {
            let span = self.column_span();
            if span <= avail {
                break;
            }
            let mut pick: Option<(String, f32, f32, f32)> = None;
            for column in &self.columns {
                let current = self.column_width(column);
                let spare = current - MIN_COLUMN_WIDTH;
                if spare <= 0.5 || self.column_user_sized.contains(column) {
                    continue;
                }
                let rank = if column == "name" {
                    spare - 1000.
                } else {
                    spare
                };
                if pick.as_ref().is_none_or(|(_, _, _, held)| rank > *held) {
                    pick = Some((column.clone(), current, spare, rank));
                }
            }
            let Some((column, current, spare, _)) = pick else {
                break;
            };
            let cut = (span - avail).min(spare);
            self.column_widths.insert(column, current - cut);
        }
    }

    fn fit_tree_to_columns(&mut self, cx: &mut Context<Self>) {
        let need = theme::scaled_px(self.column_span().max(280.)).min(self.tree_limit);
        if self.tree_width < need {
            self.tree_width = need;
            self.save_tree_width(cx);
        }
    }

    fn current_tree_limit(&self, window: &Window) -> Pixels {
        let measured = self.tree_pane_width.get();
        if measured > px(0.) {
            Self::tree_width_limit_for(measured)
        } else {
            Self::tree_width_limit(window)
        }
    }

    fn tree_width_limit(window: &Window) -> Pixels {
        Self::tree_width_limit_for(window.viewport_size().width - theme::sidebar_width())
    }

    fn tree_width_limit_for(pane: Pixels) -> Pixels {
        let keep = theme::s_12() + theme::scaled_px(240.);
        (pane - keep).max(theme::scaled_px(180.))
    }

    fn run_menu(
        &mut self,
        act: TreeAct,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = &target {
            self.selected = Some(path.clone());
        }
        self.menu = None;
        match act {
            TreeAct::Checklist => self.create_here("checklist", window, cx),
            TreeAct::Folder => self.create_here("folder", window, cx),
            TreeAct::Report => self.create_here("report", window, cx),
            TreeAct::File => self.add_file_here(window, cx),
            TreeAct::Open => {
                let Some(path) = target else {
                    return;
                };
                if arke_project::is_list_path(&path) {
                    self.open_checklist(&path, window, cx);
                    return;
                }
                let is_dir = self.path_is_dir(&path);
                self.open_tree_item(&path, is_dir, window, cx);
            }
            TreeAct::OpenTab => {
                if let Some(path) = target {
                    self.open_project_file(&path, FileLaunch::NewTab, window, cx);
                }
            }
            TreeAct::ListTab => {
                if let Some(path) = target {
                    self.open_checklist_apart(&path, ChecklistOpen::Tab, window, cx);
                }
            }
            TreeAct::ListWindow => {
                if let Some(path) = target {
                    self.open_checklist_apart(&path, ChecklistOpen::Window, window, cx);
                }
            }
            TreeAct::OpenOutside => {
                if let Some(path) = target {
                    self.open_project_file(&path, FileLaunch::Outside, window, cx);
                }
            }
            TreeAct::OpenInside => {
                if let Some(path) = target {
                    self.open_project_file(&path, FileLaunch::Inside, window, cx);
                }
            }
            TreeAct::Rename => {
                if let Some(path) = target {
                    self.start_rename(path, window, cx);
                }
            }
            TreeAct::Delete => {
                if let Some(path) = &target {
                    self.delete_selected(path, window, cx);
                }
            }
            TreeAct::Copy => self.copy_selected(false, cx),
            TreeAct::Cut => self.copy_selected(true, cx),
            TreeAct::Paste => self.paste_clip(window, cx),
            TreeAct::Tags => {
                if let Some(path) = target {
                    self.open_tag_dialog(TagTarget::Files(self.items_with(&path)), window, cx);
                }
            }
            TreeAct::Properties => {
                if let Some(path) = target {
                    self.open_item_facts(path, window, cx);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum TreeAct {
    Properties,
    Checklist,
    Folder,
    Report,
    File,
    Open,
    OpenTab,
    OpenOutside,
    OpenInside,
    /// A checklist in a tab of its own.
    ListTab,
    /// A checklist in a window of its own.
    ListWindow,
    Rename,
    Delete,
    Copy,
    Cut,
    Paste,
    Tags,
}

#[derive(Clone, Copy)]
enum StepAct {
    Complete,
    Up,
    Down,
    Delete,
    Rules,
    Tags,
    /// Whether users see the formula bar of the step's table.
    TableBar(bool),
}

impl ProjectPane {
    #[expect(
        clippy::too_many_lines,
        reason = "the project and checklist bars list every command"
    )]
    fn menu_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut bar = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s_4())
            .px(theme::s_8())
            .py(theme::s_4())
            .border_b_1()
            .border_color(theme::line());
        let settings = self.settings_showing();
        let can_up = settings || self.alone || self.can_go_up(cx);
        let workspace = self.workspace.clone();
        let pane = cx.entity().downgrade();
        bar = bar.child(ghost_button(
            "project-up",
            Icon::ArrowUp,
            can_up,
            crate::commands::with_key(t!("nav.up"), "go_up", cx),
            move |_, window, cx| {
                let workspace = workspace.clone();
                let pane = pane.clone();
                window.defer(cx, move |window, cx| {
                    let Some(held) = pane.upgrade() else {
                        return;
                    };
                    if held.read(cx).settings_showing() {
                        held.update(cx, Self::leave_settings);
                        return;
                    }
                    if held.read(cx).alone {
                        held.update(cx, |pane, cx| pane.up_from_alone(window, cx));
                        return;
                    }
                    let Some(folder) = held.read(cx).project_folder() else {
                        return;
                    };
                    let _ = workspace.update(cx, |ws, cx| {
                        ws.go_up_from_project(&folder, window, cx);
                    });
                });
            },
        ));
        if settings {
            bar = bar.child(Self::bar_button(
                "bar-close-setup",
                Icon::Close,
                t!("project.close_setup").to_string(),
                true,
                cx,
                |pane, _, cx| pane.leave_settings(cx),
            ));
        } else if self.checklist.is_some() {
            let authoring = self.authoring(cx);
            // First, so it stays in place when author mode adds its commands.
            if !self.is_library() && self.may_in_list(ChecklistRight::AuthorMode, cx) {
                bar = bar
                    .child(Self::author_mode_toggle(authoring, cx))
                    .child(menu_bar_split());
            }
            if authoring {
                bar = bar
                    .child(self.bar_menu_button(
                        "bar-add",
                        Icon::Plus,
                        t!("project.menu_add").to_string(),
                        self.may_author(ChecklistRight::EditSteps, cx),
                        BarMenu::Add,
                        cx,
                    ))
                    .child(menu_bar_split());
            }
            bar = bar
                .child(Self::bar_button(
                    "bar-undo",
                    Icon::Undo,
                    t!("cmd.undo").to_string(),
                    self.can_step_back(Way::Undo, cx),
                    cx,
                    |pane, window, cx| pane.press_step_back(Way::Undo, window, cx),
                ))
                .child(Self::bar_button(
                    "bar-redo",
                    Icon::Redo,
                    t!("cmd.redo").to_string(),
                    self.can_step_back(Way::Redo, cx),
                    cx,
                    |pane, window, cx| pane.press_step_back(Way::Redo, window, cx),
                ))
                .child(menu_bar_split());
            // Nothing is done to steps that nobody sees.
            let picked = !self.selected_steps.is_empty() && !self.steps_covered(cx);
            bar = bar.child(self.bar_menu_button(
                "bar-select",
                Icon::Check,
                t!("project.select_steps").to_string(),
                !self.steps_covered(cx),
                BarMenu::Select,
                cx,
            ));
            if authoring {
                bar = bar
                    .child(Self::bar_button(
                        "bar-delete-steps",
                        Icon::Trash,
                        t!("project.step_delete").to_string(),
                        self.may_author(ChecklistRight::RemoveSteps, cx) && picked,
                        cx,
                        Self::delete_selected_steps,
                    ))
                    .child(Self::bar_button(
                        "bar-tag-steps",
                        Icon::Tag,
                        t!("project.step_tags").to_string(),
                        self.may_author(ChecklistRight::RulesTags, cx) && picked,
                        cx,
                        Self::tag_selected_steps,
                    ))
                    .child(Self::bar_button(
                        "bar-codes",
                        Icon::Rename,
                        t!("project.codes_menu").to_string(),
                        self.may_author(ChecklistRight::EditSteps, cx) && !self.steps_covered(cx),
                        cx,
                        Self::open_codes,
                    ));
            }
            bar = bar
                .child(Self::bar_button(
                    "bar-complete-steps",
                    Icon::Check,
                    t!("project.complete").to_string(),
                    self.may_in_list(ChecklistRight::Complete, cx) && picked,
                    cx,
                    Self::complete_selected_steps,
                ))
                .child(menu_bar_split())
                .child(self.visibility_button(cx))
                .children(self.circle_alert(cx));
        } else if !self.alone {
            let structure = self.may_edit(cx);
            bar = bar
                .child(self.bar_menu_button(
                    "bar-new",
                    Icon::Plus,
                    t!("project.menu_new").to_string(),
                    structure,
                    BarMenu::New,
                    cx,
                ))
                .child(menu_bar_split());
            bar = if self.is_library() {
                bar.child(Self::bar_button(
                    "bar-library-info",
                    Icon::SlideLibrary,
                    t!("library.info").to_string(),
                    true,
                    cx,
                    Self::open_library_info,
                ))
                .child(Self::bar_button(
                    "bar-publish",
                    Icon::Check,
                    t!("library.publish").to_string(),
                    structure,
                    cx,
                    Self::open_publish,
                ))
                .child(Self::bar_button(
                    "bar-password",
                    Icon::Lock,
                    t!("library.password").to_string(),
                    structure,
                    cx,
                    Self::open_password,
                ))
            } else {
                bar.child(Self::bar_button(
                    "bar-setup",
                    Icon::SlideSettings,
                    t!("project.setup_project").to_string(),
                    true,
                    cx,
                    |pane, _, cx| {
                        pane.setup = pane
                            .project
                            .as_ref()
                            .map_or_else(ProjectPolicies::default, |p| p.state.policies.clone());
                        pane.setup_was = pane.setup.clone();
                        let project = pane.project.as_ref();
                        let numbers = project.and_then(|project| project.state.numbers);
                        pane.setup_numbers = [numbers; 2];
                        pane.setup_details = pane
                            .project
                            .as_ref()
                            .map_or_else(ProjectDetails::default, |p| p.state.details.clone());
                        pane.detail_inputs = None;
                        pane.setup_tab = SetupTab::Details;
                        pane.sign_draft = None;
                        pane.setup_open = true;
                        cx.notify();
                    },
                ))
                .children(self.updates_button(cx))
            };
            bar = bar
                .child(menu_bar_split())
                .when(self.hides_items(), |bar| {
                    bar.child(self.visibility_button(cx))
                        .child(menu_bar_split())
                })
                .child(Self::bar_button(
                    "bar-close-project",
                    Icon::Close,
                    t!("project.close_project").to_string(),
                    true,
                    cx,
                    Self::close_project,
                ));
        }
        if !settings {
            bar = bar.children(self.origin_mark());
        }
        bar.into_any_element()
    }

    fn bar_menu_button(
        &self,
        id: &'static str,
        icon: Icon,
        label: String,
        enabled: bool,
        kind: BarMenu,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        let open = self.bar_menu.is_some_and(|(_, shown)| shown == kind);
        let press = move |by_key: bool, cx: &mut App| {
            let _ = this.update(cx, |pane, cx| {
                pane.press_menu_button(MenuButton::Bar(kind), by_key, cx);
            });
        };
        let press_key = press.clone();
        Button::new(id, label)
            .key_stop()
            .icon(icon)
            .variant(ButtonVariant::Quiet)
            .size(ButtonSize::Small)
            .disabled(!enabled)
            .key_stop()
            .into_div()
            .a11y_open_close(open, cx.entity().downgrade(), move |pane, _, cx| {
                if open {
                    pane.close_menus(cx);
                } else if enabled {
                    pane.press_menu_button(MenuButton::Bar(kind), true, cx);
                }
            })
            .relative()
            .child(self.measure_opener(&MenuButton::Bar(kind)))
            .when(enabled, |d| {
                d.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    press(false, cx);
                })
                .on_click(move |event, _, cx| {
                    // The mouse opened it when it was pressed.
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        press_key(true, cx);
                    }
                })
            })
            .into_any_element()
    }

    fn render_bar_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (at, kind) = self.bar_menu?;
        let row = |id: &'static str,
                   label: String,
                   icon: Icon,
                   run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            MenuRow::new(id, label).icon(icon).on_click(cx.listener(
                move |pane, _: &ClickEvent, window, cx| {
                    pane.bar_menu = None;
                    run(pane, window, cx);
                },
            ))
        };
        let mut menu = bar_menu_frame();
        match kind {
            BarMenu::New => {
                menu = menu
                    .child(row(
                        "bar-new-checklist",
                        t!("project.menu_new_checklist").to_string(),
                        Icon::SlideChecklist,
                        |pane, window, cx| pane.create_here("checklist", window, cx),
                    ))
                    .child(row(
                        "bar-new-folder",
                        t!("project.menu_new_folder").to_string(),
                        Icon::FolderPlus,
                        |pane, window, cx| pane.create_here("folder", window, cx),
                    ))
                    .children(self.shell.makes_reports().then(|| {
                        row(
                            "bar-new-report",
                            t!("menu.new_slide_report").to_string(),
                            Icon::SlideReport,
                            |pane, window, cx| pane.create_here("report", window, cx),
                        )
                    }))
                    .child(row(
                        "bar-add-file",
                        t!("project.menu_add_file").to_string(),
                        Icon::Plus,
                        Self::add_file_here,
                    ))
                    .child(row(
                        "bar-import-library",
                        t!("library.import_menu").to_string(),
                        Icon::SlideLibrary,
                        Self::open_import_items,
                    ));
            }
            BarMenu::Add => {
                menu = menu
                    .child(row(
                        "bar-add-step",
                        t!("project.add_step").to_string(),
                        Icon::Plus,
                        Self::add_step,
                    ))
                    .child(
                        MenuRow::new("bar-add-table", t!("table.add_step").to_string())
                            .icon(Icon::ViewGrid)
                            .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                                pane.pick_table_size(at, None, cx);
                            })),
                    )
                    .child(row(
                        "bar-add-group",
                        t!("project.add_group").to_string(),
                        Icon::FolderPlus,
                        Self::add_group,
                    ))
                    .child(row(
                        "bar-add-library",
                        t!("project.add_from_library").to_string(),
                        Icon::SlideLibrary,
                        Self::open_import_steps,
                    ));
            }
            BarMenu::Select => {
                menu = menu
                    .child(row(
                        "bar-select-all",
                        t!("project.select_steps").to_string(),
                        Icon::Check,
                        |pane, window, cx| {
                            pane.select_all_steps(cx);
                            // What comes next, such as Delete, is for the steps.
                            pane.keys_to_page(window, cx);
                        },
                    ))
                    .child(row(
                        "bar-clear-steps",
                        t!("project.clear_steps").to_string(),
                        Icon::Close,
                        |pane, _, cx| pane.clear_step_selection(cx),
                    ));
            }
        }
        Some(self.menu_panel(anchored().position(at), spoken::menu(menu), 0))
    }

    /// The checklist menu's switch between user mode and author mode.
    fn author_mode_toggle(on: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        Button::new("bar-author-mode", t!("project.author_mode").to_string())
            .key_stop()
            .icon(Icon::Rename)
            // Filled while it is on: a list of complete steps looks the same in both modes.
            .variant(if on {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Quiet
            })
            .size(ButtonSize::Small)
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |pane, cx| pane.set_author_mode(!on, window, cx));
            })
            .into_div()
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
    }

    fn bar_button(
        id: &'static str,
        icon: Icon,
        label: String,
        enabled: bool,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let this = cx.entity().downgrade();
        Button::new(id, label)
            .key_stop()
            .icon(icon)
            .variant(ButtonVariant::Quiet)
            .size(ButtonSize::Small)
            .disabled(!enabled)
            .key_stop()
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |pane, cx| run(pane, window, cx));
            })
    }

    fn close_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let checklist = self.checklist.is_some() || self.alone;
        let label = if checklist {
            t!("project.close_checklist").to_string()
        } else {
            t!("project.close_project").to_string()
        };
        let this = cx.entity().downgrade();
        div()
            .flex()
            .px(theme::s_16())
            .py(theme::s_8())
            .child(
                div()
                    .debug_selector(|| "project-close-corner".to_owned())
                    .child(
                        Button::new("project-close-corner", label)
                            .key_stop()
                            .variant(if checklist {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::DangerSoft
                            })
                            .size(ButtonSize::Small)
                            .on_click(move |_, window, cx| {
                                let _ = this.update(cx, |pane, cx| {
                                    if !pane.finish_cell(cx) {
                                        pane.back_to_cell(window, cx);
                                    } else if pane.checklist.is_some() && !pane.alone {
                                        pane.close_checklist(cx);
                                        // The next Enter here would close the project.
                                        window.focus(&pane.focus, cx);
                                    } else {
                                        pane.close_project(window, cx);
                                    }
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Shows the open checklist as an edit made here left it.
    fn show_edited(
        &mut self,
        path: PathBuf,
        list: Checklist,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Another checklist was opened, or this one closed, while the edit was being saved.
        if self.checklist_path.as_ref() != Some(&path) || self.holds_newer(&list) {
            return;
        }
        self.list_saved_at = self.reload_token;
        self.show_checklist(path, list, window, cx);
    }

    fn close_checklist(&mut self, cx: &mut Context<Self>) {
        self.save_before_leaving(cx);
        self.leave_checklist(cx);
    }

    /// Closes the open checklist. What wasn't saved has been taken by then.
    fn leave_checklist(&mut self, cx: &mut Context<Self>) {
        self.open_token = self.open_token.wrapping_add(1);
        self.unlock_reason = None;
        self.release_list_open(cx);
        if let Some(path) = self.checklist_path.clone() {
            // What its answers hide stays hidden until the checklists are read again.
            if let Some(list) = self.checklist_with_drafts() {
                self.lists.put(&path, list);
            }
        }
        self.checklist = None;
        self.tables.leave();
        self.undos.leave();
        self.saving.clear();
        self.author_mode = false;
        self.circles_open = false;
        self.rule_edit = None;
        self.step_type_menu = None;
        self.checklist_path = None;
        self.title_input = None;
        self.title_sub = None;

        self.drafts.clear();
        self.comments.clear();
        self.answers.clear();
        self.comment_events.clear();
        self.step_codes.clear();
        self.step_texts.clear();
        self.step_events.clear();
        self.selected_steps.clear();
        self.notice = None;
        self.conflict = None;
        self.step_anchor = None;
        self.step_cursor = None;
        self.step_menu = None;
        self.step_drag = None;
        self.step_drop = None;
        self.step_drop_group = None;
        self.history_open = false;
        cx.notify();
    }

    fn close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        let pane = cx.entity_id();
        // Not `defer_in`, which holds the project while it runs: closing a tab reads its project.
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |ws, cx| {
                let shows = |tab: &super::Tab| {
                    let project = tab.project.as_ref();
                    project.is_some_and(|project| project.entity_id() == pane)
                };
                if let Some(ix) = ws.tabs.iter().position(shows) {
                    ws.close_tab(ix, window, cx);
                }
            });
        });
    }

    /// Folder of the open project, without touching the disk.
    pub(super) fn project_folder(&self) -> Option<PathBuf> {
        if let Some(project) = &self.project {
            return Some(project.root.clone());
        }
        if arke_project::is_slide_path(&self.path) {
            return self.path.parent().map(Path::to_path_buf);
        }
        None
    }

    fn can_go_up(&self, cx: &App) -> bool {
        self.project_folder().is_some_and(|folder| {
            arke_core::path::parent(&folder).is_some()
                || (folder_is_drive_root(&folder) && crate::workspace::home_on(cx))
        })
    }

    fn copy_selected(&mut self, cut: bool, cx: &mut Context<Self>) {
        let Some(path) = self.selected.as_ref() else {
            return;
        };
        if self.project.as_ref().is_some_and(|project| {
            *path == project.root || *path == arke_project::docs_dir(&project.root)
        }) {
            return;
        }
        let paths = self.items_with(path);
        let who = actor(cx);
        cx.spawn(async move |this, cx| {
            let busy = cx
                .background_spawn({
                    let paths = paths.clone();
                    async move {
                        let busy = |path| arke_project::item_is_busy(path, &who);
                        paths.iter().any(|path| busy(path))
                    }
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                if busy && !cut {
                    pane.error = Some(t!("project.open_list_copy").to_string());
                    cx.notify();
                    return;
                }
                *project_clip().lock() = Some(ProjectClip {
                    paths,
                    cut,
                    seq: pane.shell.clipboard_seq(),
                });
                pane.notice = Some(if cut {
                    t!("project.cut_ready").to_string()
                } else {
                    t!("project.copy_ready").to_string()
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn paste_clip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_edit(cx) {
            self.error = Some(t!("project.locked").to_string());
            cx.notify();
            return;
        }
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let Some(dest) = self.destination() else {
            return;
        };
        let clip = project_clip().lock().clone().filter(|clip| {
            clip.seq == self.shell.clipboard_seq() || !self.shell.clipboard_has_files()
        });
        let shell = Arc::clone(&self.shell);
        let who = actor(cx);
        let moving = clip.as_ref().is_some_and(|clip| clip.cut);
        let verb = match &clip {
            Some(clip) if clip.cut => "op.move",
            Some(_) => "op.copy",
            None => "op.paste",
        };
        let subject = clip.as_ref().and_then(|clip| {
            clip.paths
                .first()
                .map(|path| (item_name(path), clip.paths.len()))
        });
        let (job, progress) = crate::op_center::OpCenter::begin(cx, verb, subject);
        if let Some(clip) = &clip {
            progress.set_work_total(clip.paths.len() as u64, false);
        }
        let owner = crate::shell::window_ref(window);
        let (tx, rx) = flume::bounded(1);
        // A copy has what was typed in the checklist just now.
        let from = clip.as_ref().map_or_default(|clip| clip.paths.clone());
        let mut typed = self.typed_in(&from, cx);
        crate::explorer::spawn_thread("project-paste", move || {
            let pasted = typed.save().and_then(|()| {
                paste_into_project(clip, &shell, &root, &dest, &who, owner, &progress)
            });
            let _ = tx.send((pasted, typed));
        });
        cx.spawn_in(window, async move |this, cx| {
            let pasted = match rx.recv_async().await {
                Ok((pasted, typed)) => {
                    let _ = this.update(cx, |pane, cx| pane.take_back(typed, cx));
                    pasted
                }
                Err(_) => Err(arke_project::Error::Busy),
            };
            let outcome = match &pasted {
                Ok(_) => Ok(OpOutcome::Done),
                Err(error) => Err(error.to_string()),
            };
            let _ = cx.update(|_, cx| {
                crate::op_center::OpCenter::finish(cx, job, verb, &outcome);
            });
            let _ = this.update_in(cx, |pane, window, cx| match pasted {
                Ok(Some(pasted)) => {
                    if pasted.cut {
                        *project_clip().lock() = None;
                        for (from, to) in &pasted.moved {
                            pane.follow_moved(from, to, cx);
                            // Of one from another project there is a copy here now.
                            pane.close_everywhere(from, cx);
                        }
                        tell_moved(pasted.moved, cx);
                    }
                    pane.pick_items(pasted.made);
                    pane.reload_and_check(window, cx);
                }
                Ok(None) => {}
                Err(arke_project::Error::ChecklistOpen) => {
                    pane.error = Some(if moving {
                        t!("project.open_list_move").to_string()
                    } else {
                        t!("project.open_list_copy").to_string()
                    });
                    cx.notify();
                }
                Err(arke_project::Error::StepComplete) => {
                    pane.error = Some(t!("project.step_complete").to_string());
                    cx.notify();
                }
                Err(error) => {
                    pane.error = Some(error_text(&error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_step_with(None, window, cx);
    }

    /// Adds a step, to answer in a table of this many columns and rows if that is given.
    fn add_step_with(
        &mut self,
        table: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before: HashSet<String> = self.checklist.as_ref().map_or_default(|list| {
            list.groups
                .iter()
                .flat_map(|group| group.steps.iter().map(|step| step.id.clone()))
                .collect()
        });
        if self.author_refused(ChecklistRight::EditSteps, cx) {
            return;
        }
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        self.pull_comments(cx);
        let dirty: Vec<String> = self
            .drafts
            .keys()
            .filter(|id| {
                self.checklist
                    .as_ref()
                    .and_then(|list| list.step(id))
                    .zip(self.drafts.get(*id))
                    .is_some_and(|(step, draft)| {
                        draft.value != step.answer.value
                            || draft.comment != step.answer.comment
                            || draft.complete != step.answer.complete
                    })
            })
            .cloned()
            .collect();
        self.save_steps(&dirty, cx);
        // The last group that is listed: in one that a rule hides, the step would not be seen.
        let now = self.judged();
        let group = self.checklist.as_ref().and_then(|list| {
            let mut groups = list.groups.iter().rev();
            let seen = groups.find(|group| self.show_all_steps || now.shows_group(&group.id))?;
            Some(seen.id.clone())
        });
        let who = actor(cx);
        let saving = self.begin_change();
        cx.spawn_in(window, async move |this, cx| {
            let (edited, change, path) = cx
                .background_spawn(async move {
                    let group = group.as_deref();
                    let (list, change) = arke_project::recorded(&path, || match table {
                        Some((columns, rows)) => {
                            arke_project::add_table_step(&path, group, columns, rows, &who)
                        }
                        None => arke_project::add_step(&path, group, &who),
                    });
                    (list, change, path)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.end_change(saving.as_ref(), change, ChecklistRight::EditSteps);
                match edited {
                    Ok(list) => {
                        let new_id = list
                            .groups
                            .iter()
                            .flat_map(|group| group.steps.iter())
                            .find(|step| !before.contains(&step.id))
                            .map(|step| step.id.clone());
                        pane.show_edited(path, list, window, cx);
                        if let Some(id) = new_id {
                            // A rule can hide a group's steps and leave its heading.
                            let open = pane.checklist.as_ref();
                            let open = open.is_some_and(|list| list.step(&id).is_some());
                            if open && !pane.show_all_steps && !pane.judged().shows_step(&id) {
                                pane.show_all(true);
                            }
                            pane.selected_steps.clear();
                            pane.selected_steps.insert(id.clone());
                            pane.step_anchor = Some(id.clone());
                            pane.step_cursor = Some(id.clone());
                            cx.defer_in(window, move |pane, window, cx| {
                                if let Some(input) = pane.step_texts.get(&id) {
                                    window.focus(&input.read(cx).focus_handle(cx), cx);
                                    input.update(cx, TextInput::select_all_text);
                                }
                                cx.notify();
                            });
                        }
                        cx.notify();
                    }
                    Err(error) => {
                        pane.error = Some(error_text(&error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn add_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = t!("project.new_group").to_string();
        self.edit_checklist(ChecklistRight::EditSteps, window, cx, move |path, who| {
            arke_project::add_group(path, &title, who)
        });
    }

    /// The steps that are listed, in order. A command on all of them must not reach a step that
    /// nobody can see.
    fn step_order(&self) -> Vec<String> {
        let Some(list) = &self.checklist else {
            return Vec::new();
        };
        let now = self.judged();
        list.groups
            .iter()
            .flat_map(|group| &group.steps)
            .filter(|step| self.show_all_steps || now.shows_step(&step.id))
            .map(|step| step.id.clone())
            .collect()
    }

    /// Where the step is among those listed in `order`, or as the error where it would be if it
    /// were listed. `None` if the checklist has no such step.
    fn place_in(&self, order: &[String], id: &str) -> Option<Result<usize, usize>> {
        if let Some(at) = order.iter().position(|held| held == id) {
            return Some(Ok(at));
        }
        let groups = self.checklist.iter().flat_map(|list| &list.groups);
        let steps: Vec<&str> = groups
            .flat_map(|group| &group.steps)
            .map(|step| step.id.as_str())
            .collect();
        let at = steps.iter().position(|held| *held == id)?;
        let before = |held: &&String| steps[..at].contains(&held.as_str());
        Some(Err(order.iter().filter(before).count()))
    }

    /// The field of a step that has the keyboard.
    fn focused_step_field(&self, window: &Window, cx: &App) -> Option<StepField> {
        [
            (StepFieldKind::Code, &self.step_codes),
            (StepFieldKind::Text, &self.step_texts),
            (StepFieldKind::Details, &self.answers),
            (StepFieldKind::Details, &self.comments),
        ]
        .into_iter()
        .find_map(|(kind, inputs)| {
            inputs
                .iter()
                .find(|(_, input)| input.read(cx).focus_handle(cx).is_focused(window))
                .map(|(id, _)| StepField {
                    step_id: id.clone(),
                    kind,
                })
        })
    }

    /// Up or Down in `field`: the same field of the step above or below, where that has one.
    fn leave_step_field(
        &mut self,
        field: &StepField,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_cursor = Some(field.step_id.clone());
        self.step_anchor.clone_from(&self.step_cursor);
        let Some(next) = self.move_step_selection(down, false, cx) else {
            return;
        };
        if next == field.step_id {
            return;
        }
        let inputs = match field.kind {
            StepFieldKind::Code => &self.step_codes,
            StepFieldKind::Text => &self.step_texts,
            StepFieldKind::Details => {
                self.focus.focus(window, cx);
                return;
            }
        };
        // A complete step is read only: its text is not drawn as a field.
        let open = self
            .checklist
            .as_ref()
            .and_then(|list| list.step(&next))
            .is_some_and(|step| !self.step_draft(step).complete);
        match inputs.get(&next).filter(|_| open) {
            Some(input) => window.focus(&input.read(cx).focus_handle(cx), cx),
            None => self.focus.focus(window, cx),
        }
    }

    /// Selects the step above or below the last one selected, or with `extend` everything from
    /// where the selection began. Returns that step.
    fn move_step_selection(
        &mut self,
        down: bool,
        extend: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let order = self.step_order();
        let last = order.len().checked_sub(1)?;
        let at = self
            .step_cursor
            .as_ref()
            .and_then(|id| self.place_in(&order, id));
        let next = match (at, down) {
            (None, true) => 0,
            (None, false) => last,
            (Some(Ok(ix)), true) => (ix + 1).min(last),
            // The step it was on was hidden: on from where that one was.
            (Some(Err(ix)), true) => ix.min(last),
            (Some(Ok(ix) | Err(ix)), false) => ix.saturating_sub(1),
        };
        let id = order[next].clone();
        self.step_menu = None;
        self.select_step_click(id.clone(), false, extend);
        self.scroll_step_into_view(&id);
        cx.notify();
        Some(id)
    }

    fn scroll_step_into_view(&self, id: &str) {
        let Some(step) = self.step_bounds.borrow().get(id).copied() else {
            return;
        };
        let view = self.body_scroll.bounds();
        let mut offset = self.body_scroll.offset();
        if step.top() < view.top() {
            offset.y += view.top() - step.top();
        } else if step.bottom() > view.bottom() {
            offset.y -= step.bottom() - view.bottom();
        } else {
            return;
        }
        self.body_scroll.set_offset(offset);
    }

    fn select_step_click(&mut self, id: String, control: bool, shift: bool) {
        self.step_cursor = Some(id.clone());
        if shift {
            self.select_step_range(&id);
            return;
        }
        if control {
            if !self.selected_steps.remove(&id) {
                self.selected_steps.insert(id.clone());
            }
            self.step_anchor = Some(id);
            return;
        }
        self.selected_steps.clear();
        self.selected_steps.insert(id.clone());
        self.step_anchor = Some(id);
    }

    fn select_step_range(&mut self, id: &str) {
        let order = self.step_order();
        let Some(to) = order.iter().position(|held| held == id) else {
            return;
        };
        let anchor = self.step_anchor.clone().unwrap_or_else(|| id.to_owned());
        let from = match self.place_in(&order, &anchor) {
            // Hidden meanwhile: from the one next to it, on the side of `to`.
            Some(Err(from)) if from > to => from - 1,
            Some(Ok(from) | Err(from)) => from,
            None => to,
        };
        self.step_anchor = Some(order[from].clone());
        let (start, end) = if from <= to { (from, to) } else { (to, from) };
        self.selected_steps = order[start..=end].iter().cloned().collect();
    }

    fn select_all_steps(&mut self, cx: &mut Context<Self>) {
        let order = self.step_order();
        self.step_anchor = order.first().cloned();
        self.step_cursor = order.last().cloned();
        self.selected_steps = order.into_iter().collect();
        cx.notify();
    }

    fn clear_step_selection(&mut self, cx: &mut Context<Self>) {
        self.selected_steps.clear();
        self.step_anchor = None;
        self.step_cursor = None;
        cx.notify();
    }

    fn tag_selected_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.picked_steps();
        if ids.is_empty() {
            self.error = Some(t!("project.pick_steps").to_string());
            cx.notify();
            return;
        }
        if ids.len() == 1 {
            self.open_tag_dialog(TagTarget::Step(ids[0].clone()), window, cx);
        } else {
            self.open_tag_dialog(TagTarget::Steps(ids), window, cx);
        }
    }

    fn complete_selected_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_in_list(ChecklistRight::Complete, cx) {
            self.error = Some(t!("project.complete_locked").to_string());
            cx.notify();
            return;
        }
        let ids = self.picked_steps();
        if ids.is_empty() {
            self.error = Some(t!("project.pick_steps").to_string());
            cx.notify();
            return;
        }
        if !self.finish_cell(cx) {
            return;
        }
        // Author mode shows no answers, so none is given there unseen.
        self.pull_comments(cx);
        let shown = !self.authoring(cx) || self.is_library();
        let may_answer = shown && self.may_in_list(ChecklistRight::Answer, cx);
        let judge = |pane: &Self| pane.verdict_with(pane.checklist_with_drafts().as_ref());
        let mut verdict = (!self.show_all_steps).then(|| judge(self));
        let mut done = Vec::new();
        let (mut hidden, mut open) = (0, 0);
        for id in ids {
            // One of the answers just given may have hidden it.
            if verdict.as_ref().is_some_and(|now| !now.shows_step(&id)) {
                hidden += 1;
                continue;
            }
            let found = self.checklist.iter().flat_map(|list| &list.groups);
            let found = found.flat_map(|group| group.steps.iter().map(move |step| (group, step)));
            let Some((group, step)) = found.into_iter().find(|(_, step)| step.id == id) else {
                continue;
            };
            let decides = !step.rules.is_empty() || !group.rules.is_empty();
            let choice = step.answer_type.choices().first();
            let draft = self
                .drafts
                .entry(id.clone())
                .or_insert_with(|| StepDraft::of(&step.answer));
            // A complete step takes no new answer, and one that was given stays.
            if let Some(&choice) = choice
                && may_answer
                && !draft.complete
                && draft.value.is_none()
            {
                draft.value = Some(AnswerValue::Choice(choice.to_owned()));
            }
            if !draft.complete && !step.is_answered(draft.value.as_ref()) {
                let value = draft.value.clone();
                // Rules may hide what is left to fill in.
                if step.table.is_none()
                    || !step.is_answered_with(value.as_ref(), judge(self).cells())
                {
                    open += 1;
                    continue;
                }
            }
            if let Some(draft) = self.drafts.get_mut(&id) {
                draft.complete = true;
            }
            done.push(id);
            if decides && verdict.is_some() {
                verdict = Some(judge(self));
            }
        }
        self.save_steps(&done, cx);
        let _ = window;
        let mut left = Vec::new();
        if hidden > 0 {
            left.push(t!("project.left_hidden", count = hidden).into_owned());
        }
        if open > 0 {
            left.push(t!("project.left_unanswered", count = open).into_owned());
        }
        if !left.is_empty() {
            self.notice = Some(left.join(" "));
        }
        cx.notify();
    }

    fn delete_selected_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.author_refused(ChecklistRight::RemoveSteps, cx) {
            return;
        }
        let ids = self.picked_steps();
        if ids.is_empty() {
            self.error = Some(t!("project.pick_steps").to_string());
            cx.notify();
            return;
        }
        self.selected_steps.clear();
        // The arrow keys go on from where they were, not from the first step.
        let order = self.step_order();
        let first = order.iter().position(|id| ids.contains(id));
        self.step_cursor = first.and_then(|ix| order.get(ix.checked_sub(1)?).cloned());
        self.edit_checklist(ChecklistRight::RemoveSteps, window, cx, move |path, who| {
            arke_project::delete_steps(path, &ids, who).map(|(list, _)| list)
        });
    }

    fn edit_checklist(
        &mut self,
        right: ChecklistRight,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&Path, &Actor) -> Result<Checklist, arke_project::Error> + Send + 'static,
    ) {
        if self.author_refused(right, cx) {
            return;
        }
        let Some(path) = self.checklist_path.clone() else {
            return;
        };
        let who = actor(cx);
        let saving = self.begin_change();
        cx.spawn_in(window, async move |this, cx| {
            let (edited, change, path) = cx
                .background_spawn(async move {
                    let (edited, change) = arke_project::recorded(&path, || edit(&path, &who));
                    (edited, change, path)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                match edited {
                    Ok(list) => pane.show_edited(path, list, window, cx),
                    Err(error) => pane.error = Some(error_text(&error)),
                }
                pane.end_change(saving.as_ref(), change, right);
                cx.notify();
            });
        })
        .detach();
    }

    fn arranged_tree(&self, mut tree: TreeItem) -> TreeItem {
        self.drop_hidden(&mut tree);
        if self.tree_group == "folder" {
            self.sort_tree(&mut tree);
            return tree;
        }
        let mut items = Vec::new();
        flatten_tree(&tree, &mut items);
        let mut groups: Vec<(String, Vec<TreeItem>)> = Vec::new();
        for mut item in items {
            item.children.clear();
            let key = self.group_key(&item);
            if let Some((_, held)) = groups.iter_mut().find(|(name, _)| name == &key) {
                held.push(item);
            } else {
                groups.push((key, vec![item]));
            }
        }
        for (_, children) in &mut groups {
            self.sort_items(children);
        }
        groups.sort_by_key(|a| a.0.to_lowercase());
        tree.children = groups
            .into_iter()
            .map(|(name, children)| {
                let name = if name.is_empty() {
                    t!("group.no_extension").to_string()
                } else {
                    name
                };
                TreeItem {
                    path: PathBuf::from(format!("arke-group:{name}")),
                    name,
                    is_dir: true,
                    size: 0,
                    modified: None,
                    children,
                    conflict_of: None,
                }
            })
            .collect();
        tree
    }

    fn sort_tree(&self, item: &mut TreeItem) {
        for child in &mut item.children {
            self.sort_tree(child);
        }
        self.sort_items(&mut item.children);
        // By now those of the folders in it are the ones of what they hold.
        let newest = item.children.iter().filter_map(|child| child.modified);
        item.modified = newest.max().or(item.modified);
    }

    /// Whether a column decides the order of the tree.
    fn tree_is_sorted(&self) -> bool {
        self.tree_sort != "manual" && !self.tree_sort.is_empty()
    }

    /// Puts what is in one folder or group in order. By the time they were modified, checklists,
    /// reports and other files go among each other; otherwise the checklists come first.
    fn sort_items(&self, items: &mut [TreeItem]) {
        if self.tree_sort == "modified" {
            items.sort_by(|a, b| {
                let kind = b.is_dir.cmp(&a.is_dir);
                kind.then_with(|| self.cmp_items(a, b))
            });
            return;
        }
        items.sort_by(|a, b| {
            tree_band(a).cmp(&tree_band(b)).then_with(|| {
                if self.tree_is_sorted() {
                    self.cmp_items(a, b)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
    }

    fn cmp_items(&self, a: &TreeItem, b: &TreeItem) -> std::cmp::Ordering {
        let order = match self.tree_sort.as_str() {
            "size" => a
                .size
                .cmp(&b.size)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            "modified" => a
                .modified
                .unwrap_or(0)
                .cmp(&b.modified.unwrap_or(0))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            _ => self
                .sort_key(a)
                .to_lowercase()
                .cmp(&self.sort_key(b).to_lowercase())
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        };
        if self.tree_sort_desc {
            order.reverse()
        } else {
            order
        }
    }

    fn sort_key(&self, item: &TreeItem) -> String {
        match self.tree_sort.as_str() {
            "type" => item_type_label(&item.path, item.is_dir),
            "signed" => self.signed_label(&item.path),
            "status" => self.status_sort_key(&item.path),
            "path" => item.path.display().to_string(),
            "tags" => self.file_tag_label(&item.path),
            "size" => item.size.to_string(),
            "modified" => item.modified.unwrap_or(0).to_string(),
            _ => item.name.clone(),
        }
    }

    fn tree_item(&self, path: &Path) -> Option<&TreeItem> {
        self.tree
            .as_ref()
            .and_then(|tree| Self::find_item(tree, path))
    }

    fn size_label(&self, path: &Path, is_dir: bool) -> String {
        if is_dir {
            return String::new();
        }
        self.tree_item(path).map_or_else(String::new, |item| {
            arke_core::format::format_size_column(item.size)
        })
    }

    fn modified_label(&self, path: &Path) -> String {
        self.tree_item(path)
            .and_then(last_change)
            .map_or_else(String::new, |at| format_unix(&*self.shell, at))
    }

    fn group_key(&self, item: &TreeItem) -> String {
        match self.tree_group.as_str() {
            "type" => item_type_label(&item.path, item.is_dir),
            "signed" => {
                if self.signoff_of(&item.path).is_some() {
                    t!("project.group_signed").to_string()
                } else {
                    t!("project.group_unsigned").to_string()
                }
            }
            "status" => self.status_sort_key(&item.path),
            _ => item
                .path
                .parent()
                .and_then(|parent| parent.file_name())
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        }
    }

    fn status_sort_key(&self, path: &Path) -> String {
        match self.integrity_of(path) {
            Some(
                arke_project::ItemIntegrity::AlteredAfterSignOff { .. }
                | arke_project::ItemIntegrity::Altered { .. },
            ) => t!("project.group_changed").to_string(),
            Some(arke_project::ItemIntegrity::Signed(_)) => t!("project.col_signed").to_string(),
            _ if self.signoff_of(path).is_some() => t!("project.col_signed").to_string(),
            _ => t!("project.group_unsigned").to_string(),
        }
    }

    fn apply_tree_layout(&mut self, cx: &App) {
        if let Some(store) = SettingsStore::try_global(cx) {
            let settings = &store.read(cx).settings;
            if !settings.project_tree_columns.is_empty() {
                self.columns = tree_columns(&settings.project_tree_columns);
            }
            if settings.project_tree_sort.is_empty() {
                self.tree_sort = "manual".into();
            } else {
                self.tree_sort.clone_from(&settings.project_tree_sort);
            }
            self.tree_sort_desc = settings.project_tree_sort_desc;
            if !settings.project_tree_group.is_empty() {
                self.tree_group.clone_from(&settings.project_tree_group);
            }
            if self.column_resize.is_none()
                && self.column_drag.is_none()
                && !settings.project_tree_column_widths.is_empty()
            {
                self.column_user_sized = settings
                    .project_tree_sized_columns
                    .iter()
                    .cloned()
                    .collect();
                let saved = parse_column_widths(&settings.project_tree_column_widths);
                for (column, width) in saved {
                    if column == "name" || self.column_user_sized.contains(&column) {
                        self.column_widths.insert(column, width);
                    }
                }
            }
        }
        if self.column_resize.is_none() {
            self.fit_content_columns();
        }
    }

    fn end_column_press(&mut self, column: &str, cx: &mut Context<Self>) {
        let pressed = self.column_press.take();
        if self.column_resize.is_some() {
            return;
        }
        if self.column_drag.is_some() {
            let from = self.column_drag.clone();
            self.finish_column_drag(column, cx);
            if from.as_deref() == Some(column) && !self.column_moved {
                self.sort_by_column(column, cx);
            }
            return;
        }
        if pressed.as_ref().is_some_and(|(held, _)| held == column) {
            self.sort_by_column(column, cx);
        }
    }

    fn sort_by_column(&mut self, column: &str, cx: &mut Context<Self>) {
        if self.column_resize.is_some() {
            return;
        }
        if self.column_moved {
            self.column_moved = false;
            self.column_drag = None;
            self.column_press = None;
            return;
        }
        self.column_drag = None;
        self.column_press = None;
        self.set_tree_sort(column, cx);
    }

    fn finish_column_drag(&mut self, column: &str, cx: &mut Context<Self>) {
        let Some(from) = self.column_drag.take() else {
            return;
        };
        let to = self.column_drop.take().unwrap_or_else(|| column.to_owned());
        if from == to {
            return;
        }
        self.column_moved = true;
        let Some(from_ix) = self.columns.iter().position(|held| held == &from) else {
            return;
        };
        let Some(to_ix) = self.columns.iter().position(|held| held == &to) else {
            return;
        };
        let moved = self.columns.remove(from_ix);
        let mut insert = self
            .columns
            .iter()
            .position(|held| held == &to)
            .unwrap_or(self.columns.len());
        if from_ix < to_ix {
            insert += 1;
        }
        self.columns.insert(insert.min(self.columns.len()), moved);
        self.save_tree_layout(cx);
        cx.notify();
    }

    fn reset_tree_layout(&mut self, cx: &mut Context<Self>) {
        self.columns = vec![
            "status".into(),
            "name".into(),
            "tags".into(),
            "signed".into(),
        ];
        self.tree_sort = "manual".into();
        self.tree_sort_desc = false;
        self.tree_group = "folder".into();
        self.column_widths.clear();
        self.column_user_sized.clear();
        self.column_menu = None;
        self.column_sub = None;
        self.fit_shown_columns(cx);
        cx.notify();
    }

    fn save_tree_layout(&self, cx: &mut Context<Self>) {
        if let Some(store) = SettingsStore::try_global(cx) {
            let columns = self.columns.clone();
            let sort = self.tree_sort.clone();
            let desc = self.tree_sort_desc;
            let group = self.tree_group.clone();
            let widths = format_column_widths(&self.column_widths);
            let mut sized: Vec<String> = self.column_user_sized.iter().cloned().collect();
            sized.sort();
            store.update(cx, |store, cx| {
                store.update(
                    |settings| {
                        settings.project_tree_columns = columns;
                        settings.project_tree_sort = sort;
                        settings.project_tree_sort_desc = desc;
                        settings.project_tree_group = group;
                        settings.project_tree_column_widths = widths;
                        settings.project_tree_sized_columns = sized;
                    },
                    cx,
                );
            });
        }
    }

    /// Deletes the item. What of it is open in this Slide is closed first.
    fn recycle_selected(&mut self, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let who = actor(cx);
        cx.spawn_in(window, async move |this, cx| {
            // Asked before anything is closed: someone else may have it open.
            let may = cx.background_spawn({
                let (root, paths, who) = (root.clone(), paths.clone(), who.clone());
                async move { may_delete(&root, &paths, &who) }
            });
            let may = may.await;
            let _ = this.update_in(cx, |pane, window, cx| match may {
                Ok(()) => {
                    for path in &paths {
                        pane.close_everywhere(path, cx);
                    }
                    pane.recycle_closed(root, paths, who, window, cx);
                }
                Err(error) => pane.say_not_deleted(&error, cx),
            });
        })
        .detach();
    }

    fn say_not_deleted(&mut self, error: &arke_project::Error, cx: &mut Context<Self>) {
        self.error = Some(if matches!(error, arke_project::Error::ChecklistOpen) {
            t!("project.list_open_delete").to_string()
        } else {
            error_text(error)
        });
        cx.notify();
    }

    fn recycle_closed(
        &mut self,
        root: PathBuf,
        paths: Vec<PathBuf>,
        who: Actor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gone = paths.clone();
        let beside = self.row_beside(&gone);
        let shell = Arc::clone(&self.shell);
        let owner = crate::shell::window_ref(window);
        let subject = paths.first().map(|path| (item_name(path), paths.len()));
        let (job, progress) = crate::op_center::OpCenter::begin(cx, "op.recycle", subject);
        progress.set_work_total(paths.len() as u64, false);
        let run = Arc::clone(&progress);
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("project-delete", move || {
            let result = (|| {
                may_delete(&root, &paths, &who)?;
                arke_project::keep_before_delete(&root, &paths, &who)?;
                let recycle = paths.iter().all(|path| shell.has_recycle_bin(path));
                let op = FileOp::Delete {
                    paths: paths.clone(),
                    recycle,
                };
                // As the file list does it: Slide has asked, if the settings say so.
                let (done, undo) = shell.file_op_tracked(&op, owner, &run);
                let mut failed = done.err().map(|error| arke_project::Error::Format {
                    path: paths[0].clone(),
                    message: error.to_string(),
                });
                // Windows can ask too, and a No there leaves the item where it is.
                let gone: Vec<_> = paths.iter().filter(|path| !path.exists()).collect();
                if gone.is_empty() {
                    return failed.map_or(Ok(None), Err);
                }
                let mut marks = Vec::new();
                for path in gone {
                    // What could not be noted stays with the project: an undo finds it there.
                    match arke_project::note_deleted(&root, path, &who) {
                        Ok(noted) => marks.push(noted),
                        Err(error) => failed = failed.or(Some(error)),
                    }
                }
                let undo = undo.map(|undo| DeletedItem {
                    undo,
                    root,
                    marks,
                    is_back: false,
                });
                Ok::<_, arke_project::Error>(Some((recycle, undo, failed)))
            })();
            let _ = tx.send(result);
        });
        cx.spawn_in(window, async move |this, cx| {
            let removed = rx
                .recv_async()
                .await
                .unwrap_or(Err(arke_project::Error::Busy));
            let outcome = match &removed {
                Ok(Some(_)) => Ok(OpOutcome::Done),
                Ok(None) => Ok(OpOutcome::Cancelled),
                Err(error) => Err(error.to_string()),
            };
            let _ = cx.update(|_, cx| {
                crate::op_center::OpCenter::finish(cx, job, "op.recycle", &outcome);
            });
            let _ = this.update_in(cx, |pane, window, cx| match removed {
                Ok(None) => pane.reload_and_check(window, cx),
                Ok(Some((recycled, undo, failed))) => {
                    match failed {
                        // It is gone all the same, and a new item of its name clears what is held.
                        Some(arke_project::Error::Busy) => {
                            log::warn!("noting a deleted item: someone else holds the records");
                        }
                        Some(error) => pane.error = Some(error_text(&error)),
                        None => {}
                    }
                    let undoable = undo.is_some();
                    pane.last_undo = undo;
                    pane.undos.changed_elsewhere();
                    // It was opened again meanwhile.
                    for path in &gone {
                        pane.close_everywhere(path, cx);
                    }
                    pane.select_beside(&gone, beside);
                    // Without a Recycle Bin it is gone, as the question before it said.
                    pane.notice = recycled.then(|| {
                        let said = t!("project.deleted_recycled");
                        if undoable {
                            crate::commands::with_key(said, "undo", cx)
                        } else {
                            said.into_owned()
                        }
                    });
                    pane.reload_and_check(window, cx);
                }
                Err(error) => pane.say_not_deleted(&error, cx),
            });
        })
        .detach();
    }

    fn undo_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut deleted) = self.last_undo.take() else {
            return;
        };
        let who = actor(cx);
        let shell = Arc::clone(&self.shell);
        let owner = crate::shell::window_ref(window);
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("project-undo", move || {
            // One that Windows did not do can be tried again.
            let undone = if deleted.is_back {
                Ok(OpOutcome::Done)
            } else {
                shell.undo(&deleted.undo, owner)
            };
            let result = match undone {
                Ok(OpOutcome::Done) => {
                    let mut marks = deleted.marks.iter();
                    let restored = marks.try_for_each(|marks| {
                        arke_project::restore_deleted(&deleted.root, marks, &who)
                    });
                    match restored {
                        Ok(()) => Ok(None),
                        // Sign-offs and tags are nowhere else: another try brings them back.
                        Err(error) => {
                            deleted.is_back = true;
                            Err((error.to_string(), Some(deleted)))
                        }
                    }
                }
                Ok(OpOutcome::Cancelled) => Ok(Some(deleted)),
                Err(error) => Err((error.to_string(), Some(deleted))),
            };
            let _ = tx.send(result);
        });
        cx.spawn_in(window, async move |this, cx| {
            let restored = rx.recv_async().await;
            let _ = this.update_in(cx, |pane, window, cx| match restored {
                Ok(Ok(None)) => {
                    pane.notice = Some(t!("project.delete_undone").to_string());
                    pane.reload_and_check(window, cx);
                }
                Ok(Ok(Some(deleted))) => {
                    pane.last_undo.get_or_insert(deleted);
                    pane.reload_and_check(window, cx);
                }
                Ok(Err((error, deleted))) => {
                    pane.last_undo = pane.last_undo.take().or(deleted);
                    pane.error = Some(error);
                    pane.reload_and_check(window, cx);
                    cx.notify();
                }
                Err(_) => {}
            });
        })
        .detach();
    }

    fn render_confirm_delete(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let paths = self.confirm_delete.clone()?;
        let name = picked::names_of(&paths);
        let no_bin = self.confirm_no_bin;
        let asked = if no_bin {
            t!("project.delete_no_bin", name = name).to_string()
        } else {
            t!("project.delete_confirm", name = name).to_string()
        };
        let this = cx.entity().downgrade();
        let confirm = this.clone();
        Some(
            div()
                .id("project-confirm-delete")
                .debug_selector(|| "project-confirm-delete".to_owned())
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    spoken::dialog(div().id("project-confirm-delete-card"), asked.clone())
                        .debug_selector(|| "project-confirm-delete-card".to_owned())
                        .track_focus(&self.menu_keys.card)
                        .occlude()
                        .w(theme::scaled_px(360.))
                        .max_w_full()
                        .p(theme::s_16())
                        .rounded(theme::r_8())
                        .bg(theme::overlay())
                        .shadow(theme::elev_3())
                        .flex()
                        .flex_col()
                        .gap(theme::s_8())
                        .child(asked)
                        .children(self.hidden_inside_line(&paths))
                        .children(self.signed_by_line(&paths))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(theme::s_8())
                                .child(
                                    Button::new(
                                        "project-delete-yes",
                                        if no_bin {
                                            t!("project.delete_forever").to_string()
                                        } else {
                                            t!("project.delete_yes").to_string()
                                        },
                                    )
                                    .key_stop()
                                    .variant(ButtonVariant::Primary)
                                    .on_click(
                                        move |_, window, cx| {
                                            let _ = confirm.update(cx, |pane, cx| {
                                                pane.menu_keys.answered();
                                                pane.confirm_no_bin = false;
                                                if let Some(paths) = pane.confirm_delete.take() {
                                                    pane.recycle_selected(paths, window, cx);
                                                }
                                            });
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(
                                        "project-delete-no",
                                        t!("project.cancel").to_string(),
                                    )
                                    .key_stop()
                                    .track_focus(&self.menu_keys.first)
                                    .on_click(
                                        move |_, _, cx| {
                                            let _ = this.update(cx, |pane, cx| {
                                                pane.confirm_delete = None;
                                                pane.confirm_no_bin = false;
                                                cx.notify();
                                            });
                                        },
                                    ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn fill_sign_inputs(&mut self, rules: &SignRules, cx: &mut Context<Self>) {
        self.sign_names = rules
            .roles
            .iter()
            .map(|role| {
                let name = role.name.clone();
                cx.new(|cx| {
                    let mut input =
                        TextInput::new(t!("project.sign_rename").to_string(), cx).key_stop();
                    input.set_text(name, cx);
                    input
                })
            })
            .collect();
        self.sign_colors = rules
            .roles
            .iter()
            .map(|role| {
                let hex = format!("#{:06X}", role.color);
                cx.new(|cx| {
                    let mut input =
                        TextInput::new(t!("project.sign_color").to_string(), cx).key_stop();
                    input.set_text(hex, cx);
                    input
                })
            })
            .collect();
        let fields = self.sign_names.iter().chain(&self.sign_colors);
        self.sign_escapes = fields.map(|field| Self::leave_from(field, cx)).collect();
        self.sign_color_subs = self
            .sign_colors
            .iter()
            .enumerate()
            .map(|(ix, input)| {
                cx.subscribe(input, move |pane, input, event, cx| {
                    if matches!(event, InputEvent::Changed)
                        && let Some(color) = parse_hex(input.read(cx).text())
                        && let Some(draft) = &mut pane.sign_draft
                        && let Some(role) = draft.roles.get_mut(ix)
                    {
                        role.color = color;
                        cx.notify();
                    }
                })
            })
            .collect();
    }

    fn export_sign_rules(&mut self, cx: &mut Context<Self>) {
        let Some(project) = &self.project else {
            return;
        };
        let rules = self
            .collected_sign_rules(cx)
            .unwrap_or_else(|| project.state.sign_rules.clone());
        let path = project.root.join(arke_project::SIGN_RULES_FILE);
        match serde_json::to_vec_pretty(&rules) {
            Ok(bytes) => {
                if let Err(error) = std::fs::write(&path, bytes) {
                    self.error = Some(error.to_string());
                } else {
                    self.notice =
                        Some(t!("project.sign_rules_exported", path = path.display()).into_owned());
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn import_sign_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let request = crate::shell::PickRequest {
            folders: false,
            title: t!("project.sign_rules_import").to_string(),
            filter_name: t!("project.sign_rules").to_string(),
            patterns: "*.json".into(),
            folder: Some(folder),
        };
        let shell = Arc::clone(&self.shell);
        let owner = crate::explorer::Explorer::owner_from(window);
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("project-sign-rules", move || {
            let _ = tx.send(shell.pick_file(&request, owner));
        });
        cx.spawn(async move |this, cx| {
            let picked = rx.recv_async().await.ok().and_then(Result::ok).flatten();
            let Some(path) = picked else {
                return;
            };
            let loaded = std::fs::read(&path)
                .ok()
                .and_then(|bytes| SignRules::from_export(&bytes));
            let _ = this.update(cx, |pane, cx| {
                if let Some(rules) = loaded {
                    pane.fill_sign_inputs(&rules, cx);
                    pane.sign_draft = Some(rules);
                    pane.setup_tab = SetupTab::Roles;
                    pane.setup_open = true;
                    cx.notify();
                } else {
                    pane.error = Some(t!("project.sign_rules_bad").to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ensure_detail_inputs(&mut self, cx: &mut Context<Self>) {
        if self.detail_inputs.is_some() {
            return;
        }
        let details = self.setup_details.clone();
        let mut inputs = DetailInputs {
            client: detail_field(cx, "project.detail_client", &details.client),
            period: detail_field(cx, "project.detail_period", &details.period),
            address: detail_field(cx, "project.detail_address", &details.address),
            contacts: detail_field(cx, "project.detail_contacts", &details.contacts),
            purpose: detail_field(cx, "project.detail_purpose", &details.purpose),
            was: details,
            escapes: Vec::new(),
        };
        let fields = [
            &inputs.client,
            &inputs.period,
            &inputs.address,
            &inputs.contacts,
            &inputs.purpose,
        ];
        inputs.escapes = fields.map(|field| Self::leave_from(field, cx)).into();
        self.detail_inputs = Some(inputs);
    }

    fn setup_detail_rows(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(inputs) = &self.detail_inputs else {
            return Vec::new();
        };
        [
            ("project.detail_client", inputs.client.clone()),
            ("project.detail_period", inputs.period.clone()),
            ("project.detail_address", inputs.address.clone()),
            ("project.detail_contacts", inputs.contacts.clone()),
            ("project.detail_purpose", inputs.purpose.clone()),
        ]
        .into_iter()
        .map(|(key, input)| {
            let label = match key {
                "project.detail_client" => t!("project.detail_client").to_string(),
                "project.detail_period" => t!("project.detail_period").to_string(),
                "project.detail_address" => t!("project.detail_address").to_string(),
                "project.detail_contacts" => t!("project.detail_contacts").to_string(),
                _ => t!("project.detail_purpose").to_string(),
            };
            div()
                .flex()
                .flex_col()
                .gap(theme::s_2())
                .child(div().text_color(theme::text_muted()).child(label))
                .child({
                    let focused = input.focus_handle(cx).is_focused(window);
                    grown_project_field(&input, focused, 280., 420., window, cx)
                        .debug_selector(|| key.to_owned())
                })
                .into_any_element()
        })
        .collect()
    }

    /// The details that the page began with, and those typed there now.
    fn read_setup_details(&self, cx: &App) -> Option<[ProjectDetails; 2]> {
        let inputs = self.detail_inputs.as_ref()?;
        let typed = |input: &Entity<TextInput>, was: &str| {
            let text = input.read(cx).text();
            // The spaces around it are no change.
            let text = if same_text(text, was) {
                was
            } else {
                text.trim()
            };
            text.to_owned()
        };
        let was = &inputs.was;
        let page = ProjectDetails {
            client: typed(&inputs.client, &was.client),
            period: typed(&inputs.period, &was.period),
            address: typed(&inputs.address, &was.address),
            contacts: typed(&inputs.contacts, &was.contacts),
            purpose: typed(&inputs.purpose, &was.purpose),
        };
        Some([was.clone(), page])
    }
}

impl FilterPage for ProjectPane {
    fn filter_target(&self) -> Option<FilterTarget> {
        Some(FilterTarget::Items)
    }

    fn search_scope(&self) -> (Icon, SharedString) {
        self.finding_place()
    }

    fn search_placeholder(&self, cx: &App) -> SharedString {
        self.finding_placeholder(cx)
    }

    fn search_box(&self) -> Option<Entity<SearchBox>> {
        self.search.clone()
    }
}

/// Creates a project with its details and library. Once it is there it is returned either way,
/// with what could not be added, so that it opens and says what is missing.
fn make_project(
    parent: &Path,
    name: &str,
    numbers: arke_project::NumberStyle,
    details: ProjectDetails,
    library: Option<(PathBuf, String)>,
    actor: &Actor,
) -> Result<(OpenProject, Option<String>), arke_project::Error> {
    let project = arke_project::create_project_with(parent, name, actor, Some(numbers))?;
    let mut missing = Vec::new();
    if !details.is_empty()
        && let Err(error) = arke_project::save_details(&project.root, actor, details)
    {
        missing.push(error_text(&error));
    }
    if let Some((folder, name)) = library {
        match arke_project::import_library(&project.root, &folder, &name, actor) {
            Ok(left) => {
                missing.extend(left.failed.as_ref().map(error_text));
                if !left.unread.is_empty() {
                    let names: Vec<_> = left.unread.iter().map(|path| item_name(path)).collect();
                    let said = t!("project.library_unread", names = names.join(", "));
                    missing.push(said.into_owned());
                }
            }
            Err(error) => missing.push(error_text(&error)),
        }
    }
    let missing = (!missing.is_empty()).then(|| missing.join(" "));
    Ok((project, missing))
}

fn load_pane(
    path: &Path,
    keep_list: Option<&Path>,
    actor: &Actor,
) -> Result<Loaded, arke_project::Error> {
    let mut project = arke_project::open_project(path)?;
    let mut read_only = None;
    // Without a name nobody can work in it yet: the page asks for one.
    if project.state.library.is_some()
        && !actor.name.trim().is_empty()
        && !actor.initials.trim().is_empty()
    {
        match arke_project::join_library(&project.root, actor) {
            Ok(state) => project.state = state,
            // One who may only read the folder can still look at it.
            Err(error) => read_only = Some(error),
        }
    }
    arke_project::follow_capitals(&project.root);
    let tree = arke_project::list_tree(&project.root).ok();
    let signoffs = arke_project::load_signoffs(&project.root);
    let read = tree.as_ref().map(arke_project::checklists_with_results);
    let read = read.unwrap_or_else(|| arke_project::Checklists {
        lists: Vec::new(),
        unread: Vec::new(),
        results: Ok(()),
    });
    let lists = library::with_trials(read.lists);
    let steps = arke_project::steps_in(&lists);
    let mut list_gone = false;
    let mut list_error = None;
    let checklist = keep_list.and_then(|list| {
        let mut read = library::read_list(list);
        if read.is_err() {
            // Another program replacing the file takes it away for a moment.
            std::thread::sleep(Duration::from_millis(200));
            read = library::read_list(list);
        }
        match read {
            Ok(read) => Some((list.to_path_buf(), read)),
            Err(error) => {
                list_gone = matches!(list.try_exists(), Ok(false));
                list_error = Some(error);
                None
            }
        }
    });
    let project_root = project.root.clone();
    Ok(Loaded {
        entry: arke_project::slide_file(&project_root),
        read_only,
        project,
        tree,
        checklist,
        list_gone,
        list_error,
        locked: arke_project::locked_lists(&project_root),
        second_records: arke_project::conflicted_records(&project_root),
        signoffs,
        lists,
        lists_unread: read.unread,
        results_error: read.results.err(),
        steps,
    })
}

/// Preview of a `.list` or `.slide` file as Markdown.
/// Numbers are written as in `numbers` unless its project says how.
pub(crate) fn preview_markdown(path: &Path, numbers: &arke_project::NumberStyle) -> Option<String> {
    if arke_project::is_list_path(path) {
        return list_preview_markdown(path, numbers);
    }
    if arke_project::is_slide_path(path) {
        return slide_preview_markdown(path);
    }
    None
}

fn list_preview_markdown(path: &Path, numbers: &arke_project::NumberStyle) -> Option<String> {
    use std::fmt::Write as _;
    let list = library::read_list(path).ok()?;
    let mut out = format!("# {}\n\n", shown_title(path, &list));
    if let Some(version) = library::version_line(path, &list) {
        let _ = write!(out, "*{version}*\n\n");
    }
    let shown = rules::shown_on_disk(path, &list);
    let (results, style) = results_on_disk(path, &list);
    let numbers = style.as_ref().unwrap_or(numbers);
    for group in &list.groups {
        if shown
            .as_ref()
            .is_some_and(|shown| !shown.groups.contains(&group.id))
        {
            continue;
        }
        let _ = write!(out, "## {}\n\n", group.title);
        for step in &group.steps {
            if shown
                .as_ref()
                .is_some_and(|shown| !shown.steps.contains(&step.id))
            {
                continue;
            }
            let answer = match &step.answer.value {
                Some(AnswerValue::Choice(v)) => choice_label(v),
                Some(AnswerValue::Text(v)) => v.clone(),
                Some(AnswerValue::Table(_)) | None => String::new(),
            };
            let _ = writeln!(out, "- **{}** {}", step.code, step.text);
            if let Some(table) = tables::markdown(step, &results, numbers) {
                let _ = write!(out, "\n{table}\n");
            }
            if !answer.is_empty() {
                let _ = writeln!(out, "  - {answer}");
            }
            if !step.answer.comment.trim().is_empty() {
                let _ = writeln!(out, "  - {}", step.answer.comment);
            }
        }
        out.push('\n');
    }
    Some(out)
}

/// What the formulas in the checklist at `path` come to where rules hide nothing, and how its project
/// writes numbers. The
/// other checklists of its project are only read if it has any. Disk I/O: call off the UI thread.
fn results_on_disk(
    path: &Path,
    list: &Checklist,
) -> (arke_project::Results, Option<arke_project::NumberStyle>) {
    let steps: Vec<&str> = tables::table_steps(list).collect();
    if steps.is_empty() {
        return Default::default();
    }
    let project = arke_project::find_project_root(path)
        .and_then(|root| arke_project::load_project(&root).ok());
    let tree = project
        .as_ref()
        .and_then(|project| arke_project::list_tree(&project.root).ok());
    let read = tree.as_ref().map(arke_project::checklists_with_results);
    let lacks = read.as_ref().is_some_and(|read| !read.unread.is_empty());
    let mut lists = read.map_or_default(|read| library::with_trials(read.lists));
    lists.retain(|(held, _)| held != path);
    let style = project.as_ref().and_then(|project| project.state.numbers);
    let mut list = list.clone();
    list.numbers = style;
    lists.insert(0, (path.to_path_buf(), list));
    let verdict = project.map(|project| rules::verdict_of(&project.root, &project.state, &lists));
    let hidden = verdict.map_or_default(|verdict| verdict.cells().clone());
    let book = arke_project::Book::of_lists(lists.iter().map(|(_, list)| list)).with_unread(lacks);
    (book.work_out(&steps, &hidden), style)
}

fn slide_preview_markdown(path: &Path) -> Option<String> {
    use std::fmt::Write as _;
    // Only read: a preview must not bring loose files into the project, as opening it does.
    let project = arke_project::load_project(path.parent()?).ok()?;
    let summary = arke_project::project_summary(&project.root);
    let mut out = format!("# {}\n\n", project.file.name);
    let details = &project.state.details;
    if !details.client.trim().is_empty() {
        let _ = writeln!(
            out,
            "- **{}** {}",
            t!("project.detail_client"),
            details.client
        );
    }
    if !details.period.trim().is_empty() {
        let _ = writeln!(
            out,
            "- **{}** {}",
            t!("project.detail_period"),
            details.period
        );
    }
    if !details.address.trim().is_empty() {
        let _ = writeln!(
            out,
            "- **{}** {}",
            t!("project.detail_address"),
            details.address
        );
    }
    if !details.contacts.trim().is_empty() {
        let _ = writeln!(
            out,
            "- **{}** {}",
            t!("project.detail_contacts"),
            details.contacts
        );
    }
    if !details.purpose.trim().is_empty() {
        let _ = writeln!(
            out,
            "- **{}** {}",
            t!("project.detail_purpose"),
            details.purpose
        );
    }
    let _ = writeln!(
        out,
        "- **{}** {}",
        t!("project.preview_members"),
        summary.members
    );
    let _ = writeln!(
        out,
        "- **{}** {}",
        t!("project.preview_open_users"),
        summary.open_users
    );
    let _ = writeln!(
        out,
        "- **{}** {}",
        t!("project.preview_files"),
        summary.files
    );
    let _ = writeln!(
        out,
        "- **{}** {}",
        t!("project.preview_checklists"),
        summary.checklists
    );
    let _ = writeln!(
        out,
        "- **{}** {}",
        t!("project.preview_folders"),
        summary.folders
    );
    Some(out)
}

fn item_type_label(path: &Path, is_dir: bool) -> String {
    if is_dir {
        t!("project.col_folder").to_string()
    } else if arke_project::is_list_path(path) {
        t!("project.col_checklist").to_string()
    } else if arke_project::is_slide_path(path) {
        t!("project.col_project").to_string()
    } else {
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_uppercase();
        if ext.is_empty() {
            t!("group.no_extension").to_string()
        } else {
            ext
        }
    }
}

/// Whether all of `paths` may be deleted now.
fn may_delete(root: &Path, paths: &[PathBuf], who: &Actor) -> Result<(), arke_project::Error> {
    let mut paths = paths.iter();
    paths.try_for_each(|path| arke_project::check_delete(root, path, who))
}

/// Where each item was and is, and why the next one could not go if not all did.
type Placed = (Vec<(PathBuf, PathBuf)>, Option<arke_project::Error>);

/// What a paste put into a project.
struct Pasted {
    made: Vec<PathBuf>,
    cut: bool,
    /// What was cut: where each item was, and where it is.
    moved: Vec<(PathBuf, PathBuf)>,
}

/// Tabs on what was moved or renamed in a project follow it, in every window, as they do after the
/// same in a folder.
fn tell_moved(pairs: Vec<(PathBuf, PathBuf)>, cx: &mut App) {
    crate::tags::Follower::of(cx).moved(pairs.clone());
    // The window is in use until then.
    cx.defer(move |cx| crate::workspace::follow_own_renames(&pairs, cx));
}

fn paste_into_project(
    clip: Option<ProjectClip>,
    shell: &Arc<dyn Shell>,
    root: &Path,
    dest: &Path,
    who: &Actor,
    owner: Option<crate::shell::WindowRef>,
    progress: &arke_platform::types::OpProgress,
) -> Result<Option<Pasted>, arke_project::Error> {
    let clip = if let Some(clip) = clip.filter(|clip| clip.paths.iter().any(|path| path.exists())) {
        clip
    } else {
        let Some((files, _)) = shell.clipboard_files().ok().flatten() else {
            return Ok(None);
        };
        ProjectClip {
            paths: files.paths,
            cut: files.cut,
            seq: 0,
        }
    };
    progress.set_work_total(clip.paths.len() as u64, false);
    let cut = clip.cut;
    let mut made = Vec::new();
    let mut moved = Vec::new();
    let mut copies: Vec<(&Path, &Path, Option<PathBuf>)> = Vec::new();
    for path in &clip.paths {
        let in_this = arke_core::path::is_within(path, root);
        if !(cut && in_this) && arke_project::item_is_busy(path, who) {
            return Err(arke_project::Error::ChecklistOpen);
        }
        if cut && in_this {
            let next = arke_project::move_item(root, path, dest, who)?;
            moved.push((path.clone(), next.clone()));
            made.push(next);
            progress.add_work_done(1);
        } else {
            // A folder copied and pasted while still selected goes beside itself, not into itself.
            let source_root = arke_project::find_project_root(path).filter(|_| cut);
            if let Some(source_root) = &source_root {
                // Asked first: a copy must not stay behind when the original may not go.
                arke_project::check_leaving(source_root, path, who)?;
            }
            let beside = dest.parent().filter(|_| arke_core::path::same(path, dest));
            copies.push((path, beside.unwrap_or(dest), source_root));
        }
    }
    // All in one go: checklists that have rules about each other keep them.
    let items: Vec<_> = copies.iter().map(|(from, to, _)| (*from, *to)).collect();
    if !items.is_empty() {
        let one_done = || progress.add_work_done(1);
        let (done, failed) = arke_project::copy_items(root, &items, who, one_done)?;
        // What was copied is moved, even if a later one could not be.
        for ((path, _, source_root), next) in copies.iter().zip(&done) {
            if let Some(source_root) = source_root {
                recycle_moved(shell, source_root, path, who, owner)?;
                moved.push((path.to_path_buf(), next.clone()));
            }
        }
        if let Some(error) = failed {
            return Err(error);
        }
        made.extend(done);
    }
    progress.finish_work();
    Ok((!made.is_empty()).then_some(Pasted { made, cut, moved }))
}

/// Puts what was copied into another project in the Recycle Bin: the copy begins with nothing
/// completed, and what was is there.
fn recycle_moved(
    shell: &Arc<dyn Shell>,
    root: &Path,
    path: &Path,
    who: &Actor,
    owner: Option<crate::shell::WindowRef>,
) -> Result<(), arke_project::Error> {
    arke_project::keep_before_delete(root, &[path.to_path_buf()], who)?;
    let op = FileOp::Delete {
        paths: vec![path.to_path_buf()],
        recycle: shell.has_recycle_bin(path),
    };
    let (done, _) = shell.file_op_tracked(&op, owner, &Arc::default());
    done.map_err(|error| arke_project::Error::Format {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    // Windows can ask, and a No there leaves the item where it is.
    if !path.exists() {
        arke_project::note_deleted(root, path, who)?;
    }
    Ok(())
}

/// How the project's files name an item: its path relative to the project root.
fn item_key(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Saves `changes` in one go. Where someone else changed or deleted a step meanwhile, the others are
/// saved all the same, and each such error comes before what the save came to.
fn save_all(
    path: &Path,
    mut changes: Vec<StepPatch>,
    actor: &Actor,
) -> Vec<Result<arke_project::SaveOutcome, arke_project::Error>> {
    let mut out = Vec::new();
    loop {
        let saved = arke_project::save_answers(path, &changes, actor);
        if let Err(
            arke_project::Error::Conflict { step_id, .. } | arke_project::Error::StepGone(step_id),
        ) = &saved
            && changes.len() > 1
        {
            changes.retain(|change| change.step_id != *step_id);
            out.push(saved);
            continue;
        }
        out.push(saved);
        return out;
    }
}

/// Where `id` goes to come past its next neighbour that is `listed`: before the one at the place
/// given, or at the end if there is none. `None` if there is no such neighbour.
fn place_past(ids: &[&str], id: &str, down: bool, listed: impl Fn(&str) -> bool) -> Option<usize> {
    let at = ids.iter().position(|held| *held == id)?;
    let is = |ix: &usize| listed(ids[*ix]);
    if down {
        return (at + 1..ids.len()).find(is).map(|next| next + 1);
    }
    (0..at).rev().find(is)
}

/// An error in the interface language, where it is about what the person did.
fn error_text(error: &arke_project::Error) -> String {
    use arke_project::Error;
    if let Some(text) = library::update_error(error) {
        return text;
    }
    match error {
        Error::Format { path, message } if message == arke_project::TABLE_TOO_LARGE => {
            t!("project.table_too_large", name = item_name(path)).into_owned()
        }
        Error::ProjectExists(_) => t!("project.exists").to_string(),
        Error::SignedLocked => t!("project.list_signed").to_string(),
        Error::ConflictedCopy(_) => t!("project.version_closed").to_string(),
        Error::HasConflictedCopy(path) => {
            t!("project.version_decide", name = item_name(path)).into_owned()
        }
        Error::SignedStays(path) => t!("project.signed_stays", name = item_name(path)).into_owned(),
        Error::UnlockRefused => t!("project.unlock_refused").to_string(),
        Error::ReasonRequired => t!("project.unlock_reason_needed").to_string(),
        Error::SamePerson => t!("project.same_person").to_string(),
        Error::PreparerFirst => t!("project.preparer_first").to_string(),
        Error::TagExists => t!("project.tag_exists").to_string(),
        Error::InitialsTaken => t!("project.initials_taken").to_string(),
        Error::OwnRole => t!("project.own_role").to_string(),
        Error::NotMember => t!("project.not_member").to_string(),
        Error::RolePending => t!("project.role_pending").to_string(),
        Error::Archived => t!("project.is_archived").to_string(),
        Error::StructureLocked => t!("project.locked").to_string(),
        Error::ChecklistLocked => t!("project.checklist_locked").to_string(),
        Error::AnswerLocked => t!("project.answer_locked").to_string(),
        Error::CompleteLocked => t!("project.complete_locked").to_string(),
        Error::Busy => t!("project.busy").to_string(),
        Error::AnswerMissing => t!("project.answer_first").to_string(),
        Error::ArchiveRefused => t!("project.archive_refused").to_string(),
        Error::VersionTooLow => t!("library.version_low").to_string(),
        Error::StepGone(_) => t!("project.step_gone").to_string(),
        Error::StepComplete => t!("project.step_complete").to_string(),
        Error::ChangedSince => t!("project.changed_since").to_string(),
        Error::CellGone => t!("table.cell_gone").to_string(),
        Error::TableFull => t!("table.full").to_string(),
        Error::LastOfTable => t!("table.last").to_string(),
        Error::NothingToPublish => t!("library.nothing").to_string(),
        Error::WrongPassword => t!("library.password_wrong").to_string(),
        Error::AdminOnly | Error::NotAdmin => t!("library.admin_only").to_string(),
        Error::NotLibrary(path) => t!("library.not_library", path = path.display()).into_owned(),
        Error::LibrariesAway { path, .. } => {
            t!("library.folder_away", path = path.display()).into_owned()
        }
        Error::EmptyLibrary(path) => {
            t!("project.library_empty", name = item_name(path)).into_owned()
        }
        error => error.to_string(),
    }
}

fn item_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn menu_bar_split() -> gpui::Div {
    div()
        .w(theme::scaled_px(1.))
        .h(theme::scaled_px(16.))
        .mx(theme::s_4())
        .bg(theme::line())
}

fn menu_split() -> gpui::Div {
    div()
        .h(theme::scaled_px(1.))
        .mx(theme::s_8())
        .my(theme::s_4())
        .bg(theme::line())
}

/// Moves a field from the text it was filled with to `now`, unless something was typed in it.
fn follow_input(input: &Entity<TextInput>, was: &str, now: &str, cx: &mut App) {
    let held = input.read(cx).text();
    if held != now && same_text(held, was) {
        input.update(cx, |input, cx| input.set_text(now.to_owned(), cx));
    }
}

/// Whether two titles or codes are the same once saved, which trims them.
fn same_text(a: &str, b: &str) -> bool {
    a.trim() == b.trim()
}

/// The title a checklist shows: its own, or its file name while it has none.
fn shown_title(path: &Path, list: &Checklist) -> String {
    if list.title.trim().is_empty() {
        path.file_stem()
            .map_or_default(|name| name.to_string_lossy().into_owned())
    } else {
        list.title.clone()
    }
}

fn written_answer(answer: &arke_project::Answer) -> &str {
    match &answer.value {
        Some(AnswerValue::Text(text)) => text,
        _ => "",
    }
}

impl StepDraft {
    fn of(answer: &arke_project::Answer) -> Self {
        Self {
            value: answer.value.clone(),
            comment: answer.comment.clone(),
            complete: answer.complete,
            revision: answer.revision,
        }
    }

    fn differs(&self, answer: &arke_project::Answer) -> bool {
        self.value != answer.value
            || self.comment != answer.comment
            || self.complete != answer.complete
    }

    /// Takes in what became of the answer since this draft was begun on `was`: whatever was not
    /// changed here follows `now`, so that saving the rest does not undo someone else's work.
    /// Whether both changed the same thing, and differently.
    fn follow(&mut self, was: &arke_project::Answer, now: &arke_project::Answer) -> bool {
        fn follow<T: Clone + PartialEq>(mine: &mut T, was: &T, now: &T) -> bool {
            if mine == was {
                mine.clone_from(now);
            }
            mine != now && was != now
        }
        let value = if [&self.value, &now.value]
            .into_iter()
            .any(|value| matches!(value, Some(AnswerValue::Table(_))))
        {
            // Each cell on its own: people fill in one table together.
            let entries = |value: &Option<AnswerValue>| match value {
                Some(AnswerValue::Table(entries)) => entries.clone(),
                _ => arke_project::TableEntries::default(),
            };
            let (both, clash) = arke_project::TableEntries::merged(
                &entries(&was.value),
                &entries(&self.value),
                &entries(&now.value),
            );
            self.value = AnswerValue::Table(both).unless_blank();
            clash
        } else {
            follow(&mut self.value, &was.value, &now.value)
        };
        value
            | follow(&mut self.comment, &was.comment, &now.comment)
            | follow(&mut self.complete, &was.complete, &now.complete)
    }

    fn patch(&self, step_id: String) -> StepPatch {
        StepPatch {
            step_id,
            expected_revision: self.revision,
            value: self.value.clone(),
            comment: self.comment.clone(),
            complete: self.complete,
        }
    }
}

/// A checklist field, by the step it belongs to.
enum ListField {
    Title,
    Comment(String),
    Answer(String),
    Code(String),
    Text(String),
}

/// What was typed for the title of a group, with its id, if that is another title.
fn new_group_title(
    list: &Checklist,
    typed: Option<(String, Entity<TextInput>)>,
    cx: &App,
) -> Option<(String, String)> {
    let (id, input) = typed?;
    let held = list.groups.iter().find(|group| group.id == id)?;
    let title = input.read(cx).text().trim();
    let is_new = !title.is_empty() && title != held.title;
    is_new.then(|| (id, title.to_owned()))
}

/// How often the changes of tables in a checklist that was closed are tried again.
const LEFT_TRIES: usize = 10;

/// Edits a checklist still held when it was closed.
struct Unsaved {
    path: PathBuf,
    who: Actor,
    /// Each with the answer it was begun on.
    answers: Vec<(StepPatch, arke_project::Answer)>,
    /// The change of a table that was being written: it comes before those in `tables`.
    running: Option<tables::Running>,
    tables: Vec<tables::Job>,
    wording: Vec<(String, String, String, AnswerType)>,
    title: Option<String>,
    /// The group whose title is being changed, by its id, and what was typed.
    group: Option<(String, String)>,
}

impl Unsaved {
    /// Saves what is unsaved and then does `next`, unless something could not be saved. Those
    /// changes of tables that can only be written later are given back, so that they are not lost.
    fn save_first<T>(
        unsaved: Option<Self>,
        next: impl FnOnce() -> Result<T, arke_project::Error>,
    ) -> (Result<T, arke_project::Error>, Vec<tables::Job>) {
        let Some(mut unsaved) = unsaved else {
            return (next(), Vec::new());
        };
        let saved = unsaved.save();
        (saved.and_then(|()| next()), unsaved.tables)
    }

    /// Saves one answer. If someone else changed the step meanwhile, their part of it is kept
    /// beside what was changed here, unless both changed the same thing.
    fn save_answer(
        &self,
        patch: &StepPatch,
        was: &arke_project::Answer,
    ) -> Result<(), arke_project::Error> {
        let save = |patch: &StepPatch| {
            arke_project::save_answers(&self.path, std::slice::from_ref(patch), &self.who)
        };
        let Err(error) = save(patch) else {
            return Ok(());
        };
        let arke_project::Error::Conflict { latest, .. } = &error else {
            return Err(error);
        };
        let Some(now) = latest.step(&patch.step_id).map(|step| &step.answer) else {
            return Err(error);
        };
        let mut draft = StepDraft {
            value: patch.value.clone(),
            comment: patch.comment.clone(),
            complete: patch.complete,
            revision: now.revision,
        };
        if draft.follow(was, now) {
            return Err(error);
        }
        // The field was saved as it lost the keyboard: the same answer is already there.
        if !draft.differs(now) {
            return Ok(());
        }
        // Nobody signs for an answer that they have not seen. The rest is saved.
        let is_seen = draft.value == patch.value && draft.comment == patch.comment;
        if patch.complete && !was.complete && !is_seen {
            draft.complete = now.complete;
            if draft.differs(now) {
                save(&draft.patch(patch.step_id.clone()))?;
            }
            return Err(error);
        }
        save(&draft.patch(patch.step_id.clone())).map(|_| ())
    }

    /// Whether these are the same edits, with nothing for a table among them.
    fn same_as(&self, other: &Self) -> bool {
        let patches = |held: &Self| -> Vec<StepPatch> {
            held.answers
                .iter()
                .map(|(patch, _)| patch.clone())
                .collect()
        };
        // Not waited for here: one that is locked is being written still.
        let written =
            |running: &tables::Running| running.try_lock().is_some_and(|running| running.is_none());
        self.tables.is_empty()
            && self.running.as_ref().is_none_or(written)
            && self.path == other.path
            && patches(self) == patches(other)
            && self.wording == other.wording
            && self.title == other.title
            && self.group == other.group
    }

    /// Saves every edit on its own, so that one that is refused does not hold back the others.
    /// Only the changes of tables that can still be written later are left in `tables`.
    fn save(&mut self) -> Result<(), arke_project::Error> {
        let (tables, others) = (self.save_tables(), self.save_others());
        tables.and(others)
    }

    /// Writes the changes of tables. From the first one on that has to wait, the others do too:
    /// two for the same cell must not arrive the other way round.
    fn save_tables(&mut self) -> Result<(), arke_project::Error> {
        // This waits until it is written, or failed.
        let running = self
            .running
            .take()
            .and_then(|running| running.lock().take());
        self.tables.splice(0..0, running);
        let mut result = Ok(());
        let mut waits = false;
        let who = &self.who;
        self.tables.retain(|job| {
            if !waits && let Err(error) = job.run(who) {
                waits = tables::may_pass(&error);
                result = Err(error);
            }
            waits
        });
        result
    }

    fn save_others(&self) -> Result<(), arke_project::Error> {
        let mut result = Ok(());
        for (patch, was) in &self.answers {
            if let Err(error) = self.save_answer(patch, was) {
                result = Err(error);
            }
        }
        for (step, code, text, kind) in &self.wording {
            if let Err(error) =
                arke_project::update_step(&self.path, step, code, text, *kind, &self.who)
            {
                result = Err(error);
            }
        }
        if let Some(title) = &self.title
            && let Err(error) = arke_project::set_checklist_title(&self.path, title, &self.who)
        {
            result = Err(error);
        }
        if let Some((id, title)) = &self.group
            && let Err(error) = arke_project::rename_group(&self.path, id, title, &self.who)
        {
            result = Err(error);
        }
        result
    }
}

/// Whether this is a new project whose settings its admin has not gone through yet.
fn wants_setup(state: &arke_project::ProjectState, account: &str) -> bool {
    let admin = state
        .member(account)
        .is_some_and(|m| m.role == Role::Admin && m.status == MemberStatus::Approved);
    admin && !state.setup_done && state.archived.is_none()
}

fn project_field(focused: bool) -> gpui::Div {
    div()
        .min_h(theme::h_ctl())
        .px(theme::s_8())
        .py(theme::s_4())
        .flex()
        .flex_shrink(1.)
        .max_w_full()
        .min_w_0()
        .items_start()
        .rounded(theme::r_8())
        .border_1()
        .when(focused, |d| {
            d.bg(theme::surface()).border_color(theme::signal_line())
        })
        .when(!focused, |d| {
            d.bg(theme::wash()).border_color(theme::line())
        })
}

/// How wide `text` is in a field: the longest of its lines.
fn field_text_width(text: &str, window: &Window) -> Pixels {
    let widths = text.split('\n').map(|line| line_width(line, window));
    widths.fold(px(0.), Pixels::max)
}

fn line_width(text: &str, window: &Window) -> Pixels {
    if text.is_empty() {
        return px(0.);
    }
    let run = gpui::TextRun {
        len: text.len(),
        font: theme::ui_font_at(gpui::FontWeight::NORMAL),
        color: gpui::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(
            SharedString::from(text.to_owned()),
            theme::fs_14(),
            &[run],
            None,
        )
        .width
}

/// A field of a standard width that widens only as the typed text nears its end.
fn grown_project_field(
    input: &Entity<TextInput>,
    focused: bool,
    min: f32,
    max: f32,
    window: &Window,
    cx: &mut App,
) -> gpui::Div {
    let text = input.read(cx).text().to_owned();
    let measured = field_text_width(&text, window);
    let pad = theme::s_8() + theme::s_8() + theme::scaled_px(20.);
    let min_w = theme::scaled_px(min);
    let max_w = theme::scaled_px(max);
    let near_end = measured + theme::scaled_px(24.) >= min_w - pad;
    let width = if near_end {
        (measured + pad).max(min_w).min(max_w)
    } else {
        min_w
    };
    // Always, as there can be less room than it asks for: on one line the rest would not be seen.
    input.update(cx, |input, cx| input.set_wrap_left(Some(6), cx));
    project_field(focused)
        .w(width)
        .max_w_full()
        .child(input.clone())
}

fn detail_field(cx: &mut App, key: &'static str, value: &str) -> Entity<TextInput> {
    let placeholder = match key {
        "project.detail_client" => t!("project.detail_client").to_string(),
        "project.detail_period" => t!("project.detail_period").to_string(),
        "project.detail_address" => t!("project.detail_address").to_string(),
        "project.detail_contacts" => t!("project.detail_contacts").to_string(),
        _ => t!("project.detail_purpose").to_string(),
    };
    cx.new(|cx| {
        let mut input = TextInput::new(placeholder, cx).key_stop().multiline();
        if !value.is_empty() {
            input.set_text(value.to_owned(), cx);
        }
        input
    })
}

fn detail_ask_rows(ask: &ProjectAsk, window: &Window, cx: &mut App) -> Vec<AnyElement> {
    [
        ("project.detail_client", ask.client.clone()),
        ("project.detail_period", ask.period.clone()),
        ("project.detail_address", ask.address.clone()),
        ("project.detail_contacts", ask.contacts.clone()),
        ("project.detail_purpose", ask.purpose.clone()),
    ]
    .into_iter()
    .map(|(key, input)| {
        let focused = input.focus_handle(cx).is_focused(window);
        let label = match key {
            "project.detail_client" => t!("project.detail_client").to_string(),
            "project.detail_period" => t!("project.detail_period").to_string(),
            "project.detail_address" => t!("project.detail_address").to_string(),
            "project.detail_contacts" => t!("project.detail_contacts").to_string(),
            _ => t!("project.detail_purpose").to_string(),
        };
        div()
            .flex()
            .flex_col()
            .gap(theme::s_2())
            .child(div().text_color(theme::text_muted()).child(label))
            .child(grown_project_field(&input, focused, 280., 420., window, cx))
            .into_any_element()
    })
    .collect()
}

fn bar_menu_frame() -> gpui::Stateful<gpui::Div> {
    div()
        .id("project-bar-menu")
        .debug_selector(|| "project-bar-menu".to_owned())
        .occlude()
        .min_w(theme::scaled_px(200.))
        .py(theme::s_4())
        .rounded(theme::r_12())
        .bg(theme::overlay())
        .shadow(theme::elev_menu())
        .text_size(theme::fs_14())
        .text_color(theme::text())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn system_icons_on() -> bool {
    crate::system_look::is_on()
}

fn tree_media_key(item: &TreeItem, px: u32) -> Option<crate::media::MediaKey> {
    if is_group_path(&item.path) {
        return tree_row_look(item)
            .is_none()
            .then(crate::media::MediaKey::system_folder);
    }
    tree_media_key_for(&item.path, item.is_dir, px)
}

fn tree_icon_key(
    path: &Path,
    is_dir: bool,
    look: Option<arke_core::file_look::Look>,
    scale: f32,
) -> Option<crate::media::MediaKey> {
    if look.is_none() && (is_dir || is_group_path(path)) {
        return Some(crate::media::MediaKey::system_folder());
    }
    if is_group_path(path) {
        return None;
    }
    tree_media_key_for(
        path,
        is_dir,
        crate::media::icon_source_px(f32::from(theme::scaled_px(16.)), scale),
    )
}

fn tree_row_look(item: &TreeItem) -> Option<arke_core::file_look::Look> {
    if is_group_path(&item.path) {
        return item.children.first().and_then(tree_row_look);
    }
    if item.is_dir {
        return None;
    }
    Some(look_of(&item.path))
}

/// How the file with this path looks, by its name alone.
fn look_of(path: &Path) -> arke_core::file_look::Look {
    let part = |part: Option<&std::ffi::OsStr>| {
        part.map_or_default(|part| part.to_string_lossy().into_owned())
    };
    let kind =
        arke_core::filetype::kind_for_extension(&part(path.extension()).to_ascii_lowercase());
    arke_core::file_look::Look::of_name(kind, &part(path.file_name()))
}

fn tree_media_key_for(path: &Path, is_dir: bool, px: u32) -> Option<crate::media::MediaKey> {
    if is_group_path(path) {
        return None;
    }
    if is_dir {
        return Some(crate::media::MediaKey::system_folder());
    }
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if crate::media::keeps_slide_icon(&ext) || crate::reports::is_report(path) {
        return None;
    }
    Some(crate::media::MediaKey::system_path(path.to_path_buf(), px))
}

/// Copies `from` into `dest`, before `before` there.
fn copy_to_place(
    root: &Path,
    items: &[PathBuf],
    dest: &Path,
    before: Option<&Path>,
    who: &Actor,
    made: impl FnMut(),
) -> Placed {
    // All in one go: checklists that have rules about each other keep them.
    let pairs: Vec<_> = items.iter().map(|item| (item.as_path(), dest)).collect();
    match arke_project::copy_items(root, &pairs, who, made) {
        Ok((copies, failed)) => {
            for copy in &copies {
                // The copy is made either way; only its place may be missed.
                let _ = arke_project::place_item(root, copy, dest, before, who);
            }
            (items.iter().cloned().zip(copies).collect(), failed)
        }
        Err(error) => (Vec::new(), Some(error)),
    }
}

/// Each of `items` goes before `before`, so they are in the order that they were in.
fn move_to_place(
    root: &Path,
    items: &[PathBuf],
    dest: &Path,
    before: Option<&Path>,
    who: &Actor,
    mut made: impl FnMut(),
) -> Placed {
    let mut done = Vec::new();
    for item in items {
        match arke_project::place_item(root, item, dest, before, who) {
            Ok(next) => done.push((item.clone(), next)),
            Err(error) => return (done, Some(error)),
        }
        made();
    }
    (done, None)
}

fn tree_item_mut<'a>(item: &'a mut TreeItem, path: &Path) -> Option<&'a mut TreeItem> {
    if item.path == path {
        return Some(item);
    }
    item.children
        .iter_mut()
        .find_map(|child| tree_item_mut(child, path))
}

fn remove_tree_item(item: &mut TreeItem, path: &Path) {
    item.children.retain(|child| child.path != path);
    for child in &mut item.children {
        remove_tree_item(child, path);
    }
}

fn group_drop_line() -> AnyElement {
    div()
        .id("group-drop-line")
        .h(px(2.))
        .w_full()
        .rounded(theme::r_4())
        .bg(theme::signal_line())
        .into_any_element()
}

fn flatten_tree(item: &TreeItem, out: &mut Vec<TreeItem>) {
    for child in &item.children {
        out.push(child.clone());
        flatten_tree(child, out);
    }
}

fn is_group_path(path: &Path) -> bool {
    path.to_string_lossy().starts_with("arke-group:")
}

/// When a file was modified, or the last one in a folder.
fn last_change(item: &TreeItem) -> Option<u64> {
    let newest = item.children.iter().filter_map(last_change);
    newest.max().or(item.modified)
}

fn tree_band(item: &TreeItem) -> u8 {
    if item.is_dir {
        0
    } else if arke_project::is_list_path(&item.path) {
        1
    } else {
        2
    }
}

/// A stored choice as the interface says it. Any other answer is what somebody wrote.
fn choice_label(value: &str) -> String {
    match value {
        "yes" => t!("project.yes").into_owned(),
        "no" => t!("project.no").into_owned(),
        "na" => t!("project.na").into_owned(),
        arke_project::NO_EXCEPTIONS => t!("project.no_exceptions").into_owned(),
        arke_project::SEE_COMMENT => t!("project.see_comment").into_owned(),
        _ => value.to_owned(),
    }
}

/// A submenu of the menu for the tree's columns.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ColumnSub {
    Sort,
    Group,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileLaunch {
    Default,
    NewTab,
    Inside,
    Outside,
}

fn project_tab_file(path: &Path) -> bool {
    crate::workspace::pdf::disk_pdf(path) || crate::explorer::enter::as_folder(path).is_some()
}

/// Whether a project double-click opens this PDF or archive inside Slide, from the same settings
/// the file list uses.
fn project_opens_inside(path: &Path, settings: &crate::settings::Settings) -> bool {
    if crate::workspace::pdf::disk_pdf(path) {
        settings.pdf_in_app
    } else {
        crate::explorer::enter::as_folder(path).is_some() && settings.archives_as_folders
    }
}

fn list_label(path: &Path, title: &str) -> String {
    let file = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    if title.trim().is_empty() {
        file
    } else {
        format!("{file} ({title})")
    }
}

fn fill_last_saved_by(
    root: &Path,
    integrity: &mut std::collections::BTreeMap<String, arke_project::ItemIntegrity>,
) {
    for (key, mark) in integrity.iter_mut() {
        if let arke_project::ItemIntegrity::Altered { name, .. }
        | arke_project::ItemIntegrity::AlteredAfterSignOff { name, .. } = mark
            && name.trim().is_empty()
            && let Some(who) = last_saved_by(&root.join(key))
        {
            *name = who;
        }
    }
}

fn last_saved_by(path: &Path) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    #[cfg(windows)]
    if matches!(
        ext.as_str(),
        "doc" | "dot" | "xls" | "xlt" | "ppt" | "pps" | "pot"
    ) {
        return crate::platform::sys::read_legacy_office_details(path)?.last_saved_by;
    }
    if !matches!(
        ext.as_str(),
        "docx" | "docm" | "slidereport" | "xlsx" | "xlsm" | "xlsb" | "pptx" | "pptm"
    ) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    arke_core::office_properties::read(std::io::BufReader::new(file))?.last_saved_by
}

fn format_unix(shell: &dyn Shell, at: u64) -> String {
    shell.format_time(UNIX_EPOCH + Duration::from_secs(at))
}

/// A project row's highlight, drawn under its content: the selection look of the file list (its tint,
/// line and rounding from Settings), or a wash under the pointer.
fn row_look(group: &SharedString, selected: bool, focused: bool) -> gpui::Div {
    let inset = theme::row_wash_inset();
    let (width, color) = theme::selection_edge(selected, false, focused);
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(inset)
        .bottom(inset)
        .rounded(theme::r_row())
        .border(width)
        .border_color(color)
        .when(selected, |d| d.bg(theme::list_selection(focused)))
        .when(!selected, |d| {
            d.group_hover(group.clone(), |s| s.bg(theme::wash()))
        })
}

fn measure_bounds(
    store: Rc<RefCell<HashMap<String, gpui::Bounds<gpui::Pixels>>>>,
    key: String,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, _, _| {
            store.borrow_mut().insert(key.clone(), bounds);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Whether `path` is a drive root (`C:\`), where Up leaves for Home.
fn folder_is_drive_root(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    ) && path.parent().is_none()
}

fn before_mid(
    store: &Rc<RefCell<HashMap<String, gpui::Bounds<gpui::Pixels>>>>,
    key: &str,
    y: gpui::Pixels,
) -> bool {
    store
        .borrow()
        .get(key)
        .is_none_or(|bounds| y < bounds.origin.y + bounds.size.height / 2.)
}

fn menu_bounds_canvas(store: Rc<RefCell<Option<gpui::Bounds<Pixels>>>>) -> impl IntoElement {
    gpui::canvas(
        move |bounds, _, _| {
            let mut slot = store.borrow_mut();
            let changed = slot.as_ref() != Some(&bounds);
            *slot = Some(bounds);
            changed
        },
        |_, changed, window, _| {
            if changed {
                crate::redraw::after_this_frame(window);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn column_label(column: &str) -> String {
    match column {
        "status" => t!("project.col_status").to_string(),
        "name" => t!("project.col_name").to_string(),
        "signed" => t!("project.col_signed").to_string(),
        "type" => t!("project.col_type").to_string(),
        "path" => t!("project.col_path").to_string(),
        "tags" => t!("project.col_tags").to_string(),
        "size" => t!("project.col_size").to_string(),
        "modified" => t!("project.col_modified").to_string(),
        other => other.to_owned(),
    }
}

fn header_column_width(column: &str) -> f32 {
    let chars = column_label(column).chars().count() + 2;
    (chars as f32 * 7.4 + 20.).max(MIN_COLUMN_WIDTH)
}

fn group_label(group: &str) -> String {
    match group {
        "type" => t!("settings.project_group_type").to_string(),
        "signed" => t!("settings.project_group_signed").to_string(),
        "status" => t!("settings.project_group_status").to_string(),
        _ => t!("settings.project_group_folder").to_string(),
    }
}

fn column_drop_side_for(moved: &str, target: &str, order: &[String]) -> Option<bool> {
    if moved == target {
        return None;
    }
    let from = order.iter().position(|held| held == moved)?;
    let to = order.iter().position(|held| held == target)?;
    Some(from < to)
}

fn default_column_width(column: &str) -> f32 {
    match column {
        "status" => MIN_COLUMN_WIDTH,
        "name" => 180.,
        "signed" => 160.,
        "type" | "size" => 72.,
        "path" => 140.,
        "tags" | "modified" => 120.,
        _ => 96.,
    }
}

fn tree_columns(saved: &[String]) -> Vec<String> {
    if saved
        .iter()
        .map(String::as_str)
        .eq(["status", "name", "signed"])
    {
        return vec![
            "status".into(),
            "name".into(),
            "tags".into(),
            "signed".into(),
        ];
    }
    saved.to_vec()
}

fn parse_column_widths(entries: &[String]) -> HashMap<String, f32> {
    let mut out = HashMap::new();
    for entry in entries {
        if let Some((name, width)) = entry.split_once(':')
            && let Ok(width) = width.parse::<f32>()
        {
            out.insert(name.to_owned(), width);
        }
    }
    out
}

fn format_column_widths(widths: &HashMap<String, f32>) -> Vec<String> {
    let mut entries: Vec<String> = widths
        .iter()
        .map(|(name, width)| format!("{name}:{width:.0}"))
        .collect();
    entries.sort();
    entries
}

fn sign_id(mark: &arke_project::ItemSignOff) -> &str {
    if mark.sign_role.is_empty() {
        match mark.role {
            Role::Reviewer => "reviewer",
            Role::Admin => "partner",
            Role::Author | Role::Preparer | Role::Viewer => "preparer",
        }
    } else {
        mark.sign_role.as_str()
    }
}

/// The name of the role that this sign-off was made in. One that the project no longer has is only
/// known by an id that says nothing: then it is what the person is in the project.
fn sign_name(rules: &SignRules, mark: &arke_project::ItemSignOff) -> String {
    rules
        .role(sign_id(mark))
        .map_or_else(|| role_label(mark.role), |role| role.name.clone())
}

fn sign_color(rules: &SignRules, mark: &arke_project::ItemSignOff) -> u32 {
    rules
        .role(sign_id(mark))
        .map_or(0x2E7D32, |role| role.color)
}

/// Average of the sign-off colors on one item. One color stays that color.
fn blend_sign_colors(colors: &[u32]) -> Option<u32> {
    if colors.is_empty() {
        return None;
    }
    let count = colors.len() as u32;
    let mut red = 0_u32;
    let mut green = 0_u32;
    let mut blue = 0_u32;
    for color in colors {
        red += (color >> 16) & 0xff;
        green += (color >> 8) & 0xff;
        blue += color & 0xff;
    }
    let red = (red + count / 2) / count;
    let green = (green + count / 2) / count;
    let blue = (blue + count / 2) / count;
    Some((red << 16) | (green << 8) | blue)
}

fn type_label(answer_type: AnswerType) -> String {
    match answer_type {
        AnswerType::YesNo => t!("project.type_yes_no").to_string(),
        AnswerType::YesNoNa => t!("project.type_yes_no_na").to_string(),
        AnswerType::Completion => t!("project.type_completion").to_string(),
        AnswerType::Text => t!("project.type_text").to_string(),
        AnswerType::Table => t!("table.type").to_string(),
    }
}

fn right_label(right: ChecklistRight) -> String {
    match right {
        ChecklistRight::AuthorMode => t!("project.right_author").to_string(),
        ChecklistRight::EditSteps => t!("project.right_edit").to_string(),
        ChecklistRight::RemoveSteps => t!("project.right_remove").to_string(),
        ChecklistRight::Reorder => t!("project.right_reorder").to_string(),
        ChecklistRight::RulesTags => t!("project.right_rules").to_string(),
        ChecklistRight::Answer => t!("project.right_answer").to_string(),
        ChecklistRight::Complete => t!("project.right_complete").to_string(),
    }
}

/// Holds a step's own control, so using it doesn't also select or drag the step.
fn step_control(id: String) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
}

/// A status icon's place on a step, kept empty without `mark` (its icon, color and tooltip).
fn step_mark(id: String, mark: Option<(Icon, gpui::Rgba, MarkTip)>) -> gpui::Stateful<gpui::Div> {
    let place = div()
        .id(SharedString::from(id.clone()))
        .flex_none()
        .size(theme::icon());
    match mark {
        Some((icon, color, tip)) => place
            .debug_selector(move || id)
            .map(|place| spoken::picture(place, || spoken::mark_name(icon)))
            .tooltip_below_with(tip)
            .child(
                gpui::svg()
                    .path(icon.path())
                    .size(theme::icon())
                    .text_color(color),
            ),
        None => place,
    }
}

/// The panel a menu of the project draws its rows in.
fn project_menu(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .occlude()
        .min_w(theme::scaled_px(200.))
        .py(theme::s_4())
        .rounded(theme::r_12())
        .bg(theme::overlay())
        .shadow(theme::elev_menu())
        .text_size(theme::fs_14())
        .text_color(theme::text())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn role_label(role: Role) -> String {
    match role {
        Role::Admin => t!("project.role_admin").to_string(),
        Role::Author => t!("project.role_author").to_string(),
        Role::Preparer => t!("project.role_preparer").to_string(),
        Role::Reviewer => t!("project.role_reviewer").to_string(),
        Role::Viewer => t!("project.role_viewer").to_string(),
    }
}

fn sign_swatches(
    kind: &'static str,
    ix: usize,
    shown: u32,
    colors: &[u32],
    cx: &mut Context<ProjectPane>,
) -> AnyElement {
    let name = match kind {
        "theme" => t!("project.sign_theme_colors"),
        "basic" => t!("project.sign_basic_colors"),
        _ => t!("project.sign_recent_colors"),
    };
    let row = div().flex().flex_wrap().gap(theme::s_4());
    let mut row = Choices::new(spoken::one_of(format!("sign-{kind}-{ix}"), row, name));
    for (color_ix, &rgb) in colors.iter().enumerate() {
        let on = shown == rgb;
        let id = SharedString::from(format!("sign-{kind}-{ix}-{color_ix}"));
        row = row.choice(
            spoken::choice(swatch(rgb, 16., on).id(id), on, || spoken::color_name(rgb)).on_click(
                cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.set_sign_color(ix, rgb, cx);
                }),
            ),
            on,
        );
    }
    row.into_any_element()
}

/// A tag of the project as it looks everywhere: its emoji and its name in its color.
fn project_tag(tag: &ProjectTag) -> gpui::Div {
    div()
        .min_w_0()
        .text_color(tag_ink(tag.color))
        .child(tag_name(tag))
}

/// The name of a tag, after its emoji if it has one.
fn tag_name(tag: &ProjectTag) -> String {
    let emoji = tag.emoji.trim();
    if emoji.is_empty() {
        tag.name.clone()
    } else {
        format!("{emoji} {}", tag.name)
    }
}

/// How large the sign of a tag is in the tree, and how many of them are shown anywhere.
const TREE_TAG_MARK: f32 = 12.;
const TAG_MARKS: usize = 3;

/// Tags as small signs: as many as there is room for in `width`, up to three, and how many more
/// there are.
fn tag_marks(tags: &[ProjectTag], side: f32, width: f32) -> gpui::Div {
    // An emoji is a little wider than its text size.
    let room = (width / side.mul_add(1.3, 2.)) as usize;
    let shown = room.clamp(1, TAG_MARKS).min(tags.len());
    let more = tags.len() - shown;
    let says_more = more > 0 && room > TAG_MARKS;
    div()
        .flex()
        .items_center()
        .gap(theme::scaled_px(2.))
        .children(tags.iter().take(shown).map(|tag| tag_mark(tag, side)))
        .when(says_more, |d| {
            d.child(
                div()
                    .text_size(theme::scaled_px(side - 1.))
                    .line_height(theme::scaled_px(side + 2.))
                    .text_color(theme::text_muted())
                    .child(format!("+{more}")),
            )
        })
}

/// A tag as a small sign: its emoji, or the usual one in its color if it was given none.
fn tag_mark(tag: &ProjectTag, side: f32) -> AnyElement {
    let emoji = tag.emoji.trim();
    if emoji.is_empty() || emoji == PLAIN_TAG {
        let selector = format!("tag-sign-{}", tag.id);
        let sign = gpui::svg()
            .path(Icon::Tag.path())
            .size(theme::scaled_px(side))
            .text_color(tag_ink(tag.color));
        return div()
            .debug_selector(move || selector)
            .child(sign)
            .into_any_element();
    }
    let selector = format!("tag-mark-{}", tag.id);
    div()
        .debug_selector(move || selector)
        .text_size(theme::scaled_px(side))
        .line_height(theme::scaled_px(side + 2.))
        .child(emoji.to_owned())
        .into_any_element()
}

fn tag_overlay(card: impl IntoElement) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
        .into_any_element()
}

/// A color to pick. Its edge shows it where it is the color of what it is on: white in the light
/// theme, black in the dark one.
fn swatch(rgb: u32, side: f32, on: bool) -> gpui::Div {
    let color = div()
        .w(theme::scaled_px(side))
        .h(theme::scaled_px(side))
        .rounded(theme::r_8())
        .bg(tag_color(rgb))
        .cursor_pointer();
    if on {
        color.border_2().border_color(theme::text())
    } else {
        color.border_1().border_color(theme::line_strong())
    }
}

fn color_choices(cx: &App) -> Vec<u32> {
    let mut colors: Vec<u32> = theme::ACCENT_PRESETS.iter().map(|&(_, rgb)| rgb).collect();
    for rgb in BASIC_COLORS {
        if !colors.contains(&rgb) {
            colors.push(rgb);
        }
    }
    if let Some(store) = SettingsStore::try_global(cx) {
        for rgb in &store.read(cx).settings.project_recent_colors {
            if !colors.contains(rgb) {
                colors.push(*rgb);
            }
        }
    }
    colors
}

fn remember_color(rgb: u32, cx: &mut App) {
    let Some(store) = SettingsStore::try_global(cx) else {
        return;
    };
    store.update(cx, |store, cx| {
        store.update(
            |settings| {
                settings.project_recent_colors.retain(|held| *held != rgb);
                settings.project_recent_colors.insert(0, rgb);
                settings.project_recent_colors.truncate(8);
            },
            cx,
        );
    });
}

fn parse_hex(raw: &str) -> Option<u32> {
    let hex = raw.trim().trim_start_matches('#');
    u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)
}

/// The color of a tag as its name and its mark have it, which are read in any theme.
fn tag_ink(rgb: u32) -> gpui::Rgba {
    theme::mark_text(tag_color(rgb))
}

/// The color of a role that signs, as its tick has it.
fn sign_ink(rgb: u32) -> gpui::Rgba {
    theme::mark_sign(tag_color(rgb))
}

fn tag_color(rgb: u32) -> gpui::Rgba {
    gpui::Rgba {
        r: f32::from(((rgb >> 16) & 0xff) as u8) / 255.,
        g: f32::from(((rgb >> 8) & 0xff) as u8) / 255.,
        b: f32::from((rgb & 0xff) as u8) / 255.,
        a: 1.,
    }
}

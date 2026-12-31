// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The box that takes folders, files, checklists and steps out of a library.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use arke_project::{
    ChecklistRight, Cut, CutRule, ImportInto, LibraryStock, LibrarySummary, Need, Pick, TreeItem,
};
use gpui::{AnyElement, ClickEvent, Context, MouseButton, SharedString, Window, div, prelude::*};

use super::super::rules::rule_line_with;
use super::super::{ProjectPane, actor, error_text, item_name};
use super::{LibraryBox, OpenBox, failed, libraries_folder, muted, version_text};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, ButtonVariant, CheckState, Checkbox};
use crate::theme;

/// What is being taken out of a library.
pub(in crate::workspace::project) struct ImportPage {
    /// The checklist that steps are added to. `None` for a folder.
    list: Option<PathBuf>,
    folder: PathBuf,
    /// The libraries. `None` until they were looked for.
    held: Option<Result<Vec<LibrarySummary>, String>>,
    chosen: Option<PathBuf>,
    stock: Option<Result<LibraryStock, String>>,
    pick: Pick,
    /// The folders and checklists whose contents are listed.
    open: BTreeSet<PathBuf>,
    /// The rules that would not come along as they are, once asked about them.
    cuts: Option<Vec<CutRule>>,
}

/// One line of the library's tree.
struct Row {
    depth: usize,
    label: String,
    /// All that ticking it ticks.
    needs: Vec<Need>,
    /// The folder or checklist it opens.
    opens: Option<PathBuf>,
    unread: bool,
}

fn whole(path: &Path) -> Need {
    Need {
        path: path.to_path_buf(),
        part: None,
    }
}

fn part(path: &Path, id: &str) -> Need {
    Need {
        path: path.to_path_buf(),
        part: Some(id.to_owned()),
    }
}

/// What can be taken of `item` and all in it.
fn needs_in(stock: &LibraryStock, item: &TreeItem, parts_only: bool) -> Vec<Need> {
    let mut out = Vec::new();
    if let Some(list) = stock.list(&item.path) {
        if !parts_only {
            out.push(whole(&item.path));
        }
        for group in &list.groups {
            out.push(part(&item.path, &group.id));
            let steps = group.steps.iter();
            out.extend(steps.map(|step| part(&item.path, &step.id)));
        }
    } else if !parts_only && !stock.unread.contains(&item.path) {
        out.push(whole(&item.path));
    }
    for child in &item.children {
        out.extend(needs_in(stock, child, parts_only));
    }
    out
}

impl ImportPage {
    fn parts_only(&self) -> bool {
        self.list.is_some()
    }

    /// Opens or closes a folder or a checklist.
    fn fold(&mut self, path: &Path) {
        if !self.open.remove(path) {
            self.open.insert(path.to_path_buf());
        }
    }

    fn state(&self, needs: &[Need]) -> CheckState {
        let held = needs.iter().filter(|need| self.pick.holds(need)).count();
        if held == 0 {
            CheckState::Unchecked
        } else if held == needs.len() {
            CheckState::Checked
        } else {
            CheckState::Mixed
        }
    }

    fn rows(&self, stock: &LibraryStock) -> Vec<Row> {
        let mut out = vec![Row {
            depth: 0,
            label: t!("library.import_all").into_owned(),
            needs: stock
                .tree
                .children
                .iter()
                .flat_map(|item| needs_in(stock, item, self.parts_only()))
                .collect(),
            opens: None,
            unread: false,
        }];
        for item in &stock.tree.children {
            self.add_rows(stock, item, 0, &mut out);
        }
        out
    }

    fn add_rows(&self, stock: &LibraryStock, item: &TreeItem, depth: usize, out: &mut Vec<Row>) {
        let needs = needs_in(stock, item, self.parts_only());
        let unread = stock.unread.contains(&item.path);
        // Nothing in it can go into a checklist.
        if needs.is_empty() && !unread {
            return;
        }
        let list = stock.list(&item.path);
        let opens = !item.children.is_empty() || list.is_some_and(|list| !list.groups.is_empty());
        out.push(Row {
            depth,
            label: item.name.clone(),
            needs,
            opens: opens.then(|| item.path.clone()),
            unread,
        });
        if !self.open.contains(&item.path) {
            return;
        }
        for child in &item.children {
            self.add_rows(stock, child, depth + 1, out);
        }
        for group in list.iter().flat_map(|list| &list.groups) {
            let steps = group.steps.iter().map(|step| part(&item.path, &step.id));
            out.push(Row {
                depth: depth + 1,
                label: group.title.clone(),
                needs: std::iter::once(part(&item.path, &group.id))
                    .chain(steps)
                    .collect(),
                opens: None,
                unread: false,
            });
            out.extend(group.steps.iter().map(|step| Row {
                depth: depth + 2,
                label: format!("{} {}", step.code, step.text).trim().to_owned(),
                needs: vec![part(&item.path, &step.id)],
                opens: None,
                unread: false,
            }));
        }
    }

    fn tick(&mut self, needs: &[Need], on: bool) {
        let Some(Ok(stock)) = &self.stock else {
            return;
        };
        for need in needs {
            if on {
                self.pick.add(stock, need);
            } else {
                self.pick.remove(stock, need);
            }
        }
    }

    /// Ticks what the rules in `cuts` miss, and looks again.
    fn add(&mut self, cuts: &[CutRule]) {
        let parts_only = self.parts_only();
        let Some(Ok(stock)) = &self.stock else {
            return;
        };
        arke_project::add_missing(stock, &mut self.pick, cuts, parts_only);
        let left = arke_project::cut_rules(stock, &self.pick, parts_only);
        // Nothing is cut any more: back to the tree, to see what is ticked now.
        self.cuts = (!left.is_empty()).then_some(left);
    }

    fn can_add(&self, cut: &CutRule) -> bool {
        let mut missing = cut.missing.iter();
        missing.any(|need| need.part.is_some() || !self.parts_only())
    }
}

/// What `need` is called.
fn need_name(stock: &LibraryStock, need: &Need) -> String {
    let file = item_name(&need.path);
    let part = need.part.as_ref().and_then(|id| {
        let list = stock.list(&need.path)?;
        let step = list
            .step(id)
            .map(|step| format!("{} {}", step.code, step.text));
        step.or_else(|| {
            let group = list.groups.iter().find(|group| group.id == *id)?;
            Some(group.title.clone())
        })
    });
    match part {
        Some(part) => format!("{file} / {}", part.trim()),
        None => file,
    }
}

impl ProjectPane {
    /// Opens the box that adds groups and steps of a library to the open checklist.
    pub(in crate::workspace::project) fn open_import_steps(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_use_library(cx) || !self.may_author(ChecklistRight::EditSteps, cx) {
            self.error = Some(t!("project.library_locked").to_string());
            cx.notify();
            return;
        }
        if let Some(list) = self.checklist_path.clone() {
            self.open_import(Some(list), PathBuf::new(), window, cx);
        }
    }

    /// Opens the box that brings items of a library into the selected folder.
    pub(in crate::workspace::project) fn open_import_items(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_use_library(cx) || !self.may_edit(cx) {
            self.error = Some(t!("project.library_locked").to_string());
            cx.notify();
            return;
        }
        if let Some(folder) = self.destination() {
            self.open_import(None, folder, window, cx);
        }
    }

    fn open_import(
        &mut self,
        list: Option<PathBuf>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.box_busy() {
            return;
        }
        // A field saves when it loses the focus.
        window.focus(&self.focus, cx);
        let page = ImportPage {
            list,
            folder,
            held: None,
            chosen: None,
            stock: None,
            pick: Pick::default(),
            open: BTreeSet::new(),
            cuts: None,
        };
        let shows = LibraryBox::Import(Box::new(page));
        self.library_box = Some(OpenBox::new(shows, window, cx));
        let libraries = PathBuf::from(libraries_folder(cx));
        let own = self.project_folder();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { arke_project::libraries(&libraries) })
                .await;
            let found = found.map(|mut held| {
                held.retain(|library| Some(&library.root) != own.as_ref());
                held
            });
            let _ = this.update(cx, |pane, cx| {
                pane.change_import(cx, |page| {
                    page.held = Some(found.map_err(|error| error_text(&error)));
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn change_import(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut ImportPage)) {
        if let Some(LibraryBox::Import(page)) =
            self.library_box.as_mut().map(|open| &mut open.shows)
        {
            change(page);
            cx.notify();
        }
    }

    fn choose_library(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.change_import(cx, |page| {
            page.chosen = Some(root.clone());
            page.stock = None;
            page.pick = Pick::default();
            page.open.clear();
        });
        cx.spawn(async move |this, cx| {
            let from = root.clone();
            let read = cx
                .background_spawn(async move {
                    arke_project::read_library(&from).map_err(|error| error_text(&error))
                })
                .await;
            let _ = this.update(cx, |pane, cx| {
                pane.change_import(cx, |page| {
                    if page.chosen.as_ref() == Some(&root) {
                        page.stock = Some(read);
                    }
                });
            });
        })
        .detach();
    }

    /// Takes what is ticked. Rules that would be cut are shown first, unless `anyway`.
    fn import_ticked(&mut self, anyway: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.project_folder() else {
            return;
        };
        let Some(open) = self.library_box.as_mut().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Import(page) = &mut open.shows else {
            return;
        };
        let Some(Ok(stock)) = &page.stock else {
            return;
        };
        if !anyway {
            let cuts = arke_project::cut_rules(stock, &page.pick, page.parts_only());
            if !cuts.is_empty() {
                page.cuts = Some(cuts);
                cx.notify();
                return;
            }
        }
        let (library, pick) = (stock.root.clone(), page.pick.clone());
        let (list, folder) = (page.list.clone(), page.folder.clone());
        open.busy = true;
        open.error = None;
        let who = actor(cx);
        // What comes into the open checklist can be taken back there.
        let is_open = list.is_some() && list == self.checklist_path;
        let saving = if is_open { self.begin_change() } else { None };
        cx.spawn_in(window, async move |this, cx| {
            let dest = list.clone();
            let (done, change) = cx
                .background_spawn(async move {
                    let into = dest
                        .as_deref()
                        .map_or(ImportInto::Folder(&folder), ImportInto::Checklist);
                    arke_project::recorded(dest.as_deref().unwrap_or(&folder), || {
                        arke_project::import_items(&root, &library, &pick, into, &who)
                    })
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.end_change(saving.as_ref(), change, ChecklistRight::EditSteps);
                let mut failed = None;
                let done = done.map(|done| {
                    if let (Some(path), Some(list)) = (list, done.list) {
                        pane.show_edited(path, list, window, cx);
                    }
                    failed = done.failed;
                });
                pane.box_done(done, window, cx);
                if let Some(error) = failed {
                    pane.error = Some(error_text(&error));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// What the box shows, and what can be done in it.
    pub(super) fn import_rows(
        page: &ImportPage,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Button>) {
        let Some(chosen) = &page.chosen else {
            return (Self::import_libraries(page, cx), Vec::new());
        };
        let stock = match &page.stock {
            None => return (vec![muted(t!("info.loading").to_string())], Vec::new()),
            Some(Err(error)) => return (vec![failed(error)], Vec::new()),
            Some(Ok(stock)) => stock,
        };
        if let Some(cuts) = &page.cuts {
            return Self::import_cuts(page, stock, cuts, busy, cx);
        }
        let mut rows = vec![
            div().child(item_name(chosen)).into_any_element(),
            muted(t!("library.import_desc").to_string()),
        ];
        if page.parts_only() {
            rows.push(muted(t!("library.import_not_here").to_string()));
        }
        for (ix, row) in page.rows(stock).into_iter().enumerate() {
            rows.push(Self::import_row(page, ix, row, cx));
        }
        let acts = vec![
            Button::new("import-now", t!("library.import_now").to_string())
                .disabled(busy || page.pick.is_empty())
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.import_ticked(false, window, cx);
                })),
            Button::new("import-libraries", t!("nav.back").to_string())
                .disabled(busy)
                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                    pane.change_import(cx, |page| page.chosen = None);
                })),
        ];
        (rows, acts)
    }

    fn import_libraries(page: &ImportPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if libraries_folder(cx).is_empty() {
            return vec![muted(t!("project.library_unset").to_string())];
        }
        let held = match &page.held {
            None => return vec![muted(t!("info.loading").to_string())],
            Some(Err(error)) => return vec![failed(error)],
            Some(Ok(held)) => held,
        };
        if held.is_empty() {
            return vec![muted(t!("library.none").to_string())];
        }
        let line = |(ix, library): (usize, &LibrarySummary)| {
            let root = library.root.clone();
            let id = format!("import-lib-{ix}");
            let version = library.is_set_up().then(|| muted(version_text(library)));
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s_8())
                .child(
                    Button::new(SharedString::from(id), library.name.clone())
                        .max_w_full()
                        .key_stop()
                        .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                            pane.choose_library(root.clone(), cx);
                        })),
                )
                .children(version.map(|version| div().min_w_0().child(version)))
                .into_any_element()
        };
        held.iter().enumerate().map(line).collect()
    }

    fn import_row(page: &ImportPage, ix: usize, row: Row, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let state = page.state(&row.needs);
        let needs = row.needs;
        let id = SharedString::from(format!("import-row-{ix}"));
        let name = row.label.clone();
        let boxed = Checkbox::new(id, row.label, state)
            .key_stop()
            .disabled(needs.is_empty())
            .on_toggle(move |on, _, cx| {
                let _ = this.update(cx, |pane, cx| {
                    pane.change_import(cx, |page| page.tick(&needs, on));
                });
            });
        let chevron = row.opens.map(|path| {
            let open = page.open.contains(&path);
            let folds = path.clone();
            let id = format!("import-open-{ix}");
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .a11y_button(name)
                .a11y_open_close(open, cx.entity().downgrade(), move |pane, _, cx| {
                    pane.change_import(cx, |page| page.fold(&folds));
                })
                .cursor_pointer()
                .child(
                    gpui::svg()
                        .path(Icon::ChevronRight.path())
                        .size(theme::scaled_px(12.))
                        .text_color(theme::text_subtle())
                        .when(open, |chevron| {
                            let turned = gpui::Transformation::rotate(gpui::percentage(0.25));
                            chevron.with_transformation(turned)
                        }),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                    pane.change_import(cx, |page| page.fold(&path));
                }))
        });
        let indent = theme::s_16() * row.depth;
        div()
            .flex()
            .items_center()
            .gap(theme::s_4())
            .pl(indent)
            .child(div().flex_none().w(theme::s_16()).children(chevron))
            .child(div().flex_1().min_w_0().child(boxed))
            .children(
                row.unread
                    .then(|| muted(t!("library.import_unread").to_string())),
            )
            .into_any_element()
    }

    fn import_cuts(
        page: &ImportPage,
        stock: &LibraryStock,
        cuts: &[CutRule],
        busy: bool,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Button>) {
        let mut rows = vec![
            div()
                .debug_selector(|| "import-cuts".to_owned())
                .text_color(theme::danger())
                .child(t!("library.import_cuts").to_string())
                .into_any_element(),
        ];
        let steps = arke_project::steps_in(&stock.lists);
        for (ix, cut) in cuts.iter().enumerate() {
            let Some(list) = stock.list(&cut.path) else {
                continue;
            };
            let source = Need {
                path: cut.path.clone(),
                part: Some(cut.source.clone()),
            };
            let source = need_name(stock, &source);
            let rule = rule_line_with(
                &cut.rule,
                list,
                Some(&cut.path),
                &steps,
                &stock.lists,
                &stock.tags,
                &arke_project::NumberStyle::default(),
            );
            let names: Vec<String> = cut
                .missing
                .iter()
                .map(|need| need_name(stock, need))
                .collect();
            let why = match cut.cut {
                Cut::NoSource => t!("library.import_no_source", name = source),
                _ if names.is_empty() => t!("library.import_no_carrier"),
                Cut::NoTargets => t!("library.import_no_targets"),
                Cut::SomeTargets => t!("library.import_some_targets"),
            };
            let missing = (!names.is_empty() && cut.cut != Cut::NoSource).then(|| {
                muted(t!("library.import_missing", names = names.join(", ")).into_owned())
            });
            let add = page.can_add(cut).then(|| {
                let one = cut.clone();
                let id = SharedString::from(format!("import-add-{ix}"));
                Button::new(id, t!("library.import_add").to_string())
                    .key_stop()
                    .size(ButtonSize::Small)
                    .variant(ButtonVariant::Quiet)
                    .disabled(busy)
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        pane.change_import(cx, |page| page.add(std::slice::from_ref(&one)));
                    }))
            });
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::s_4())
                    .child(format!("{source}: {rule}"))
                    .child(muted(why.into_owned()))
                    .children(missing)
                    .children(add.map(|add| div().flex().child(add)))
                    .into_any_element(),
            );
        }
        let mut acts = Vec::new();
        if cuts.iter().any(|cut| page.can_add(cut)) {
            acts.push(
                Button::new("import-add-all", t!("library.import_add_all").to_string())
                    .disabled(busy)
                    .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                        pane.change_import(cx, |page| {
                            let cuts = page.cuts.take().unwrap_or_default();
                            page.add(&cuts);
                        });
                    })),
            );
        }
        acts.push(
            Button::new("import-anyway", t!("library.import_anyway").to_string())
                .disabled(busy)
                .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                    pane.import_ticked(true, window, cx);
                })),
        );
        acts.push(
            Button::new("import-back", t!("nav.back").to_string())
                .disabled(busy)
                .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                    pane.change_import(cx, |page| page.cuts = None);
                })),
        );
        (rows, acts)
    }
}

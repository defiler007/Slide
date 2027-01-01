// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A project without a mouse: the keys while one of its menus is open, those that open a menu, and
//! the questions that take the keyboard until they are answered.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable as _,
    KeyDownEvent, Keystroke, Pixels, Point, Subscription, Window, prelude::*,
};

use super::{BarMenu, GroupMenu, ProjectPane, StepMenu, TreeMenu, is_group_path, measure_bounds};
use crate::components::{MenuKeys, MenuPress, RowRun};
use crate::text_input::TextInput;
use crate::theme;

/// A button that opens a menu.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum MenuButton {
    Bar(BarMenu),
    Visibility,
    /// The answer type of this step.
    StepType(String),
}

impl MenuButton {
    /// What its place goes by.
    fn key(&self) -> String {
        match self {
            Self::Bar(BarMenu::New) => "bar-new".into(),
            Self::Bar(BarMenu::Add) => "bar-add".into(),
            Self::Bar(BarMenu::Select) => "bar-select".into(),
            Self::Visibility => "bar-step-visibility".into(),
            Self::StepType(step) => format!("step-type-{step}"),
        }
    }
}

/// What the page knows of its menus and questions for the keyboard.
pub(super) struct PageKeys {
    pub(super) rows: MenuKeys,
    /// What is open now was chosen in a menu by key.
    by_key: bool,
    /// The button whose menu the last press of the mouse closed. That press does not open it again.
    shut: Option<MenuButton>,
    /// Where the buttons that open a menu and the headings of the groups were drawn.
    places: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// The card of an open question: Tab stays in it.
    pub(super) card: FocusHandle,
    /// The control of the card that gets the keyboard first. It is one that changes nothing.
    pub(super) first: FocusHandle,
    /// What had the keyboard before the question.
    back: Option<FocusHandle>,
    asking: bool,
    windows: Windows,
}

/// What the page knows of the windows over it for the keyboard.
struct Windows {
    /// What they are in: Tab stays in it.
    over: FocusHandle,
    /// Whether one was open when the page was last drawn.
    covered: bool,
    /// What had the keyboard before it was opened.
    opener: Option<FocusHandle>,
    /// Nothing in it can have the keyboard now, such as while it works on something.
    bare: bool,
}

impl PageKeys {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            rows: MenuKeys::default(),
            by_key: false,
            shut: None,
            places: Rc::default(),
            card: cx.focus_handle(),
            first: cx.focus_handle(),
            back: None,
            asking: false,
            windows: Windows {
                over: cx.focus_handle(),
                covered: false,
                opener: None,
                bare: false,
            },
        }
    }

    /// No menu is open any more.
    pub(super) fn closed(&mut self) {
        self.rows.reset();
        self.by_key = false;
    }

    /// The question was answered with yes, and what had the keyboard before may be gone.
    pub(super) fn answered(&mut self) {
        self.back = None;
    }
}

/// What becomes of a key while a menu is open.
enum Taken {
    /// It goes where it would without the menu.
    No,
    /// It was for the menu, or is for nothing.
    Yes,
    /// It runs this row.
    Run(RowRun),
}

/// Whether it is the key for menus: Menu, or Shift+F10.
fn is_menu_key(event: &KeyDownEvent) -> bool {
    let mods = event.keystroke.modifiers;
    let other = mods.control || mods.alt || mods.platform;
    match event.keystroke.key.as_str() {
        "menu" => !other && !mods.shift,
        "f10" => !other && mods.shift,
        _ => false,
    }
}

/// Whether `key` goes from one of several choices to another.
pub(super) fn is_arrow(key: &str) -> bool {
    matches!(key, "up" | "down" | "left" | "right" | "home" | "end")
}

/// Where the menu of what is drawn at `place` opens: under its first line, in the part of the page
/// that shows it.
fn under(place: Bounds<Pixels>, view: Bounds<Pixels>) -> Point<Pixels> {
    let y = (place.top() + theme::h_row()).min(place.bottom());
    Point {
        x: place.left() + theme::s_16(),
        y: y.min(view.bottom()).max(view.top()),
    }
}

impl ProjectPane {
    /// Gives the keys to the open menu, as long as what this returns is kept. It sees them before
    /// anything else does, so that none reaches what is behind the menu.
    pub(super) fn hold_menu_keys(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let pane = cx.weak_entity();
        let own = window.window_handle();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != own {
                return;
            }
            let taken = pane.update(cx, |pane, cx| pane.menu_takes(&event.keystroke, window, cx));
            match taken {
                Ok(Taken::Yes) => cx.stop_propagation(),
                Ok(Taken::Run(run)) => {
                    run(&ClickEvent::default(), window, cx);
                    cx.stop_propagation();
                }
                Ok(Taken::No) | Err(_) => {}
            }
        })
    }

    fn menu_takes(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Taken {
        let name = key.key.as_str();
        // The system's own: closing the window, and its window menu.
        let system = key.modifiers.alt && matches!(name, "f4" | "space");
        if !self.menu_open()
            || !self.focus.contains_focused(window, cx)
            || key.is_modifier_key()
            || system
        {
            return Taken::No;
        }
        let plain = !key.modifiers.modified();
        if self.tables.sizes() {
            let event = KeyDownEvent {
                keystroke: key.clone(),
                is_held: window.key_event_is_held(),
                prefer_character_input: false,
            };
            if plain && name == "escape" {
                self.close_menus(cx);
            } else if plain && self.size_key(&event, window, cx) {
                cx.notify();
            }
            return Taken::Yes;
        }
        if self.menu_keys.asking && self.menu_keys.card.contains_focused(window, cx) {
            if plain && name == "escape" {
                self.close_menus(cx);
                return Taken::Yes;
            }
            return match name {
                "tab" | "enter" | "space" => Taken::No,
                name if is_arrow(name) && self.tables.styles() => Taken::No,
                _ => Taken::Yes,
            };
        }
        if self.menu_keys.rows.is_empty() {
            return Taken::No;
        }
        // A key that is held down would run what it has just opened.
        let again = window.key_event_is_held() && matches!(name, "enter" | "space");
        if !plain || again {
            return Taken::Yes;
        }
        cx.notify();
        match self.menu_keys.rows.press(name) {
            MenuPress::Stay { leaves } => {
                if leaves {
                    self.close_submenu();
                }
            }
            MenuPress::CloseSubmenu => self.close_submenu(),
            MenuPress::Close => self.close_menus(cx),
            MenuPress::Run(run) => {
                self.menu_keys.by_key = true;
                return Taken::Run(run);
            }
        }
        Taken::Yes
    }

    fn close_submenu(&mut self) {
        self.column_sub = None;
        self.tree_sub = None;
        self.tree_sub_at = None;
        self.tables.close_submenu();
    }

    /// The button whose menu is open.
    fn open_button(&self) -> Option<MenuButton> {
        if let Some((_, kind)) = self.bar_menu {
            return Some(MenuButton::Bar(kind));
        }
        if self.visibility_menu.is_some() {
            return Some(MenuButton::Visibility);
        }
        let (_, step) = self.step_type_menu.as_ref()?;
        Some(MenuButton::StepType(step.clone()))
    }

    /// The mouse was pressed beside the open menu, if there is one.
    pub(super) fn press_beside_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_keys.shut = self.open_button();
        if self.menu_open() {
            self.close_menus(cx);
        }
    }

    /// Notes where a button that opens a menu is drawn. It is put in that button.
    pub(super) fn measure_opener(&self, button: &MenuButton) -> impl IntoElement + use<> {
        measure_bounds(Rc::clone(&self.menu_keys.places), button.key())
    }

    /// A button that opens a menu was pressed, with the mouse or by key. The menu opens under it,
    /// so that it can be pressed again.
    pub(super) fn press_menu_button(
        &mut self,
        button: MenuButton,
        by_key: bool,
        cx: &mut Context<Self>,
    ) {
        let shut = self.menu_keys.shut.take();
        if !by_key && shut.as_ref() == Some(&button) {
            return;
        }
        let place = self.menu_keys.places.borrow().get(&button.key()).copied();
        let Some(at) = place.map(|place| place.bottom_left()) else {
            return;
        };
        self.close_menus(cx);
        match button {
            MenuButton::Bar(kind) => self.bar_menu = Some((at, kind)),
            MenuButton::Visibility => self.visibility_menu = Some(at),
            MenuButton::StepType(step) => self.step_type_menu = Some((at, step)),
        }
        if by_key {
            self.menu_keys.rows.open();
        }
        cx.notify();
    }

    /// The Menu key or Shift+F10: the menu of the selected step, or else of what is selected in the
    /// tree. Whether it was one of them.
    pub(super) fn item_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A field has a menu of its own.
        if !is_menu_key(event) || self.editing_text(window, cx) {
            return false;
        }
        let in_steps = !self.in_tree(window) && !self.steps_covered(cx);
        if let Some(step) = self.menu_step().filter(|_| in_steps) {
            self.open_step_menu_by_key(step, cx);
        } else if !self.alone {
            self.open_tree_menu_by_key(cx);
        }
        true
    }

    /// The selected step that a menu opened by key is for: the last one that was gone to.
    fn menu_step(&self) -> Option<String> {
        let selected = |id: &String| self.selected_steps.contains(id);
        let last = self.step_cursor.clone().filter(selected);
        last.or_else(|| self.step_order().into_iter().find(selected))
    }

    /// The Menu key or Shift+F10 on a step that Tab went to.
    pub(super) fn step_menu_key(
        &mut self,
        step: &str,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !is_menu_key(event) || self.editing_text(window, cx) {
            return;
        }
        cx.stop_propagation();
        if !self.selected_steps.contains(step) {
            self.select_step_click(step.to_owned(), false, false);
        }
        self.open_step_menu_by_key(step.to_owned(), cx);
    }

    fn open_step_menu_by_key(&mut self, step_id: String, cx: &mut Context<Self>) {
        let place = self.step_bounds.borrow().get(&step_id).copied();
        let Some(mut place) = place else {
            return;
        };
        let view = self.body_scroll.bounds();
        if !place.intersects(&view) {
            let before = self.body_scroll.offset().y;
            self.scroll_step_into_view(&step_id);
            place.origin.y += self.body_scroll.offset().y - before;
        }
        self.close_menus(cx);
        self.step_menu = Some(StepMenu {
            at: under(place, view),
            step_id,
        });
        self.menu_keys.rows.open();
        cx.notify();
    }

    /// Notes where the heading of a group or a column is drawn, for its menu.
    pub(super) fn measure_group(&self, id: &str) -> impl IntoElement + use<> {
        measure_bounds(Rc::clone(&self.menu_keys.places), id.to_owned())
    }

    /// The Menu key or Shift+F10 on the heading of a group that Tab went to.
    pub(super) fn group_menu_key(
        &mut self,
        group: &str,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !is_menu_key(event) || self.editing_text(window, cx) || !self.authoring(cx) {
            return;
        }
        cx.stop_propagation();
        let place = self.menu_keys.places.borrow().get(group).copied();
        if let Some(place) = place {
            self.close_menus(cx);
            self.group_menu = Some(GroupMenu {
                at: under(place, self.body_scroll.bounds()),
                group_id: group.to_owned(),
            });
            self.menu_keys.rows.open();
            cx.notify();
        }
    }

    fn open_tree_menu_by_key(&mut self, cx: &mut Context<Self>) {
        let root = self.project.as_ref();
        let root = root.map(|project| arke_project::docs_dir(&project.root));
        let Some(path) = self.selected.clone().or(root) else {
            return;
        };
        // A heading of the grouped tree has no menu.
        if is_group_path(&path) {
            return;
        }
        if !self.tree_row_shown(&path) {
            self.reveal_tree_path(&path);
            self.scroll_tree_to(&path);
        }
        let rows = self.visible_tree_rows();
        let row = rows
            .iter()
            .position(|(row, _, _)| arke_core::path::same(row, &path));
        let view = self.tree_scroll.bounds();
        // What is not listed, such as the project's own folder, has it where the rows begin.
        let top = row.map_or_else(Pixels::default, |ix| {
            let rows_above = (theme::h_row_list() + theme::s_2()) * ix as f32;
            self.tree_scroll.offset().y + theme::s_8() + rows_above
        });
        let mut place = view;
        place.origin.y += top;
        place.size.height = theme::h_row_list();
        self.close_menus(cx);
        self.menu = Some(TreeMenu {
            at: under(place, view),
            is_dir: self.path_is_dir(&path),
            target: Some(path),
        });
        self.menu_keys.rows.open();
        cx.notify();
    }

    /// Enter and Space on the head of a column sort by it, and the Menu key opens the menu of the
    /// columns.
    pub(super) fn column_key(
        &mut self,
        column: &str,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if is_menu_key(event) {
            let places = self.menu_keys.places.borrow();
            let place = places.get(&format!("project-col-{column}")).copied();
            drop(places);
            if let Some(place) = place {
                self.close_menus(cx);
                self.column_menu = Some(under(place, place));
                self.menu_keys.rows.open();
                cx.notify();
            }
        } else if matches!(key, "enter" | "space") && !event.keystroke.modifiers.modified() {
            self.sort_by_column(column, cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }

    /// The arrow keys go through the steps or the tree: from there on the keyboard is with the
    /// page, not on the button or the step that Tab or a click had left it on.
    pub(super) fn keys_to_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
    }

    /// Whether something on the page waits for an answer, and has the keyboard until then.
    fn asks(&self) -> bool {
        self.confirm_archive
            || self.leaving
            || !self.other_numbers.is_empty()
            || self.confirm_delete.is_some()
            || (self.step_type_menu.is_some() && self.tables.converts())
            || (self.menu_keys.by_key && self.tables.styles())
    }

    /// Whether the card for the look of cells was opened by key, and so has the keyboard.
    pub(super) const fn chosen_by_key(&self) -> bool {
        self.menu_keys.by_key
    }

    /// Gives the keyboard to a question when it comes up, and back when it is gone. Called while
    /// the page is drawn.
    pub(super) fn sync_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = self.asks();
        if asks == self.menu_keys.asking {
            return;
        }
        self.menu_keys.asking = asks;
        if asks {
            // A field may be closed as soon as the keyboard leaves it.
            let stays = self.focus.contains_focused(window, cx) && !self.editing_text(window, cx);
            self.menu_keys.back = window.focused(cx).filter(|_| stays);
            window.focus(&self.menu_keys.first, cx);
        } else {
            let back = self.menu_keys.back.take();
            if self.menu_keys.card.contains_focused(window, cx) || window.focused(cx).is_none() {
                window.focus(&back.unwrap_or_else(|| self.focus.clone()), cx);
            }
        }
    }

    /// Whether a window is open over the page.
    fn has_window(&self) -> bool {
        self.tag_dialog.is_some()
            || self.rule_edit.is_some()
            || self.tables.builds()
            || self.library_box.is_some()
            || self.sign_pick.is_some()
            || self.circles_open
    }

    /// Whether `focus` is what the windows over the page are in, or the tree, where a name was
    /// written.
    pub(in crate::workspace) fn is_over(&self, focus: &FocusHandle) -> bool {
        self.menu_keys.windows.over == *focus || self.areas.tree == *focus
    }

    /// The windows over the page, in what keeps the keyboard while one is open.
    pub(super) fn over_page(
        &self,
        windows: impl IntoIterator<Item = AnyElement>,
    ) -> Option<gpui::Div> {
        let mut windows = windows.into_iter().peekable();
        windows.peek()?;
        let over = gpui::div().absolute().inset_0();
        Some(
            over.track_focus(&self.menu_keys.windows.over)
                .children(windows),
        )
    }

    /// Keeps the keyboard in a window over the page, and gives it back to what had it when the
    /// window is gone. Called while the page is drawn.
    pub(super) fn sync_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        let open = self.has_window();
        let was = std::mem::replace(&mut self.menu_keys.windows.covered, open);
        if self.tables.builds() {
            // From there it goes to the cell that the formula is for.
            self.menu_keys.windows.opener = None;
        } else if !open && !was {
            let has = window.focused(cx);
            self.menu_keys.windows.opener =
                has.filter(|has| *has != self.focus && self.focus.contains(has, window));
        }
        if open || was {
            // What is drawn now can have the keyboard only then.
            cx.defer_in(window, Self::settle_window);
        }
    }

    fn settle_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Not when the person is elsewhere, such as in the search box above the page.
        if window.focused(cx).is_some() && !self.focus.contains_focused(window, cx) {
            return;
        }
        let over = &self.menu_keys.windows.over;
        if self.has_window() {
            // Also when the control that had it went away, such as a rule that was removed.
            let inside = over.contains_focused(window, cx) && !over.is_focused(window);
            let waits = self.menu_keys.windows.bare && over.is_focused(window);
            if over.is_rendered(window) && !inside && !waits {
                window.focus(over, cx);
                crate::keynav::next_within(over, window, cx);
                self.menu_keys.windows.bare = over.is_focused(window);
            }
        } else if let Some(opener) = self.menu_keys.windows.opener.take()
            && self.focus.is_focused(window)
            && self.focus.contains(&opener, window)
        {
            window.focus(&opener, cx);
        }
    }

    /// Tab in the name of an item or a group: it is written, and the keyboard is with the page
    /// again. Anywhere else the field would stay open behind the person.
    pub(super) fn tab_in_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let has = |input: &Entity<TextInput>, window: &Window, cx: &App| {
            input.read(cx).focus_handle(cx).is_focused(window)
        };
        let item = self.renaming.as_ref();
        let group = self.renaming_group.as_ref();
        if item.is_some_and(|(_, input)| has(input, window, cx)) {
            self.finish_rename(window, cx);
        } else if group.is_some_and(|(_, input)| has(input, window, cx)) {
            self.finish_group_rename(window, cx);
        } else {
            return false;
        }
        window.focus(&self.focus, cx);
        true
    }

    /// Tab or Shift+Tab while a question or a window is open: to its next control. Whether one is.
    pub(super) fn tab_in_question(
        &self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let over = &self.menu_keys.windows.over;
        let card = if self.menu_keys.asking {
            &self.menu_keys.card
        } else if self.has_window() && over.is_rendered(window) {
            over
        } else {
            return false;
        };
        if forward {
            crate::keynav::next_within(card, window, cx);
        } else {
            crate::keynav::prev_within(card, window, cx);
        }
        true
    }
}

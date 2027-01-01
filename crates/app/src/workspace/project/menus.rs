// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What the menus of a project have in common: where they are drawn, and what closes them.

use std::rc::Rc;

use gpui::{
    Anchored, AnyElement, Context, DispatchPhase, IntoElement, MouseDownEvent, Window, canvas,
    deferred, div, prelude::*,
};

use super::ProjectPane;

impl ProjectPane {
    /// Whether a menu, or a card that takes the place of one, is open.
    pub(super) fn menu_open(&self) -> bool {
        self.menu.is_some()
            || self.step_menu.is_some()
            || self.step_type_menu.is_some()
            || self.group_menu.is_some()
            || self.column_menu.is_some()
            || self.visibility_menu.is_some()
            || self.bar_menu.is_some()
            || self.people.menu_open()
            || self.tables.menu_open()
    }

    /// Closes every menu, with what hangs on it.
    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) {
        if self.menu_open() {
            cx.notify();
        }
        self.menu = None;
        self.step_menu = None;
        self.step_type_menu = None;
        self.group_menu = None;
        self.column_menu = None;
        self.column_sub = None;
        self.visibility_menu = None;
        self.bar_menu = None;
        self.people.close_menu();
        self.tree_sub = None;
        self.tree_sub_at = None;
        self.tables.close_menus();
        self.menu_keys.closed();
    }

    /// Draws the panel of a menu over the page, and takes note of the room it has there.
    pub(super) fn menu_panel(
        &self,
        place: Anchored,
        panel: impl IntoElement,
        priority: usize,
    ) -> AnyElement {
        let zones = Rc::clone(&self.menu_zones);
        let zone = canvas(
            move |bounds, _, _| zones.borrow_mut().push(bounds),
            |_, (), _, _| {},
        );
        let panel = div()
            .relative()
            .child(zone.absolute().top_0().left_0().size_full())
            .child(self.menu_keys.rows.level(priority, panel));
        deferred(place.child(panel))
            .with_priority(priority)
            .into_any_element()
    }

    /// Closes the menus when the mouse is pressed anywhere else in the window, with any button.
    /// It sees the press before what is pressed does, which may keep it from the page. They also
    /// close when another window comes in front, as those of the file list do, and when the
    /// keyboard goes elsewhere, such as to another tab.
    pub(super) fn menu_watch(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // Each panel tells its place again when it is drawn.
        self.menu_zones.borrow_mut().clear();
        self.menu_keys.rows.begin();
        if !self.menu_open() {
            self.menu_subs.clear();
            self.menu_keys.closed();
        } else if self.menu_subs.is_empty() {
            self.menu_subs = arke_ui::popup::close_with_window(window, cx, |pane, _, cx| {
                pane.close_menus(cx);
            });
            let away = cx.on_focus_out(&self.focus, window, |pane, _, window, cx| {
                // Nothing has it for a moment when a field in the page goes away.
                if window.focused(cx).is_some() && !pane.focus.contains_focused(window, cx) {
                    pane.close_menus(cx);
                }
            });
            self.menu_subs.push(away);
            self.menu_subs.push(Self::hold_menu_keys(window, cx));
            // It was opened with the mouse while something beside the page had the keyboard.
            if !self.focus.contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
        }
        self.sync_question(window, cx);
        self.sync_window(window, cx);
        let pane = cx.entity().downgrade();
        let zones = Rc::clone(&self.menu_zones);
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    let inside = || {
                        let zones = zones.borrow();
                        zones.iter().any(|zone| zone.contains(&event.position))
                    };
                    if phase == DispatchPhase::Capture && !inside() {
                        let _ = pane.update(cx, Self::press_beside_menu);
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
}

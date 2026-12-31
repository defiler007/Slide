// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The keyboard in menus that are drawn in the page itself.
//!
//! What draws a menu puts each of its panels in a [`MenuKeys::level`]: every [`MenuRow`] drawn in
//! there is known from then on, with what it runs, and the one that the arrow keys are on is
//! highlighted. The page gives the keys pressed while the menu is open to [`MenuKeys::press`], and
//! does what that says. So a menu needs nothing else for its rows to be used by key.
//!
//! [`MenuRow`]: super::MenuRow

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Window,
};

use super::ClickHandler;
use super::menu_row::HoverHandler;
use crate::keynav::step_around;

/// What a row runs, shared with who presses it by key.
pub type RowRun = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

thread_local! {
    /// The menu whose panel is being laid out, and which one of its panels that is.
    static DRAWING: RefCell<Option<(MenuKeys, usize)>> = const { RefCell::new(None) };
}

/// A row, by the panel it is in: 0 is the menu itself, 1 a submenu.
type Place = (usize, ElementId);

/// A row as it was drawn last.
struct Row {
    place: Place,
    enabled: bool,
    /// It opens a submenu.
    opens: bool,
    run: Option<RowRun>,
}

#[derive(Default)]
struct Rows {
    drawn: Vec<Row>,
    /// The row that the arrow keys are on.
    at: Option<Place>,
    /// The row that the pointer came to last, where the arrow keys begin.
    over: Option<Place>,
    /// The rows that the open submenus belong to.
    openers: Vec<Place>,
    /// The panel whose first row is highlighted as soon as it is drawn.
    first: Option<usize>,
}

/// What a key does in an open menu.
pub enum MenuPress {
    /// Nothing, or another row is highlighted. `leaves`: that one is not in the submenu that is
    /// open, which closes.
    Stay {
        /// Whether the open submenu closes.
        leaves: bool,
    },
    /// Runs a row, or opens its submenu.
    Run(RowRun),
    /// Closes the submenu.
    CloseSubmenu,
    /// Closes the menu.
    Close,
}

/// The rows of an open menu, and which one the arrow keys are on.
#[derive(Clone, Default)]
pub struct MenuKeys(Rc<RefCell<Rows>>);

impl MenuKeys {
    /// The page begins to be drawn: each panel tells its rows again.
    pub fn begin(&self) {
        self.0.borrow_mut().drawn.clear();
    }

    /// The menu is closed.
    pub fn reset(&self) {
        self.0.take();
    }

    /// A menu is being opened by key: its first row is highlighted.
    pub fn open(&self) {
        self.0.replace(Rows {
            first: Some(0),
            ..Rows::default()
        });
    }

    /// Whether no row is drawn: what is open is no menu.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.borrow().drawn.is_empty()
    }

    /// `panel` with the rows of a menu (`level` 0) or of its submenu (1).
    pub fn level(&self, level: usize, panel: impl IntoElement) -> AnyElement {
        MenuLevel {
            keys: self.clone(),
            level,
            panel: panel.into_any_element(),
        }
        .into_any_element()
    }

    /// What `key`, pressed without another one, does.
    #[must_use]
    pub fn press(&self, key: &str) -> MenuPress {
        let mut rows = self.0.borrow_mut();
        rows.first = None;
        let stay = MenuPress::Stay { leaves: false };
        match key {
            "up" => rows.step(false),
            "down" => rows.step(true),
            "home" => rows.edge(true),
            "end" => rows.edge(false),
            "enter" | "space" => rows.enter(false).unwrap_or(stay),
            "right" => rows.enter(true).unwrap_or(stay),
            "left" | "escape" if rows.last_level() > 0 => rows.leave(),
            "escape" => MenuPress::Close,
            _ => stay,
        }
    }

    /// The pointer came to a row: that one has the look of it, not the one of the arrow keys.
    fn hover(&self, place: &Place, opens: bool, window: &mut Window) {
        let mut rows = self.0.borrow_mut();
        rows.over = Some(place.clone());
        if opens {
            rows.openers.truncate(place.0);
            rows.openers.push(place.clone());
        }
        if rows.at.take().is_some() {
            window.refresh();
        }
    }
}

impl Rows {
    /// The innermost panel that is open.
    fn last_level(&self) -> usize {
        self.drawn.iter().map(|row| row.place.0).max().unwrap_or(0)
    }

    /// Highlights the row that `pick` chooses among those that can be, given where the arrow keys
    /// are.
    fn highlight(&mut self, pick: impl FnOnce(Option<usize>, usize) -> usize) -> MenuPress {
        let from = self.at.as_ref().or(self.over.as_ref());
        let from = from.filter(|from| self.drawn.iter().any(|row| row.place == **from));
        let level = from.map_or(0, |from| from.0);
        let rows: Vec<&Place> = self
            .drawn
            .iter()
            .filter(|row| row.place.0 == level && row.enabled)
            .map(|row| &row.place)
            .collect();
        let at = from.and_then(|from| rows.iter().position(|place| *place == from));
        let to = rows.get(pick(at, rows.len())).map(|place| (*place).clone());
        if let Some(to) = to {
            self.at = Some(to);
            self.over = None;
            self.openers.truncate(level);
        }
        MenuPress::Stay {
            leaves: self.last_level() > level,
        }
    }

    fn step(&mut self, forward: bool) -> MenuPress {
        self.highlight(|at, count| step_around(at, count, forward))
    }

    fn edge(&mut self, first: bool) -> MenuPress {
        self.highlight(|_, count| if first { 0 } else { count.saturating_sub(1) })
    }

    /// Runs the highlighted row, or goes into its submenu. With `only_opens` just the latter.
    fn enter(&mut self, only_opens: bool) -> Option<MenuPress> {
        let at = self.at.clone()?;
        let row = self.drawn.iter().find(|row| row.place == at)?;
        let (opens, run) = (row.opens, row.run.clone().filter(|_| row.enabled)?);
        if opens {
            self.openers.truncate(at.0);
            self.first = Some(at.0 + 1);
            self.openers.push(at);
        } else if only_opens {
            return None;
        }
        Some(MenuPress::Run(run))
    }

    /// Back from the submenu to its row.
    fn leave(&mut self) -> MenuPress {
        self.openers.truncate(self.last_level());
        self.at = self.openers.pop();
        self.over = None;
        MenuPress::CloseSubmenu
    }
}

/// How a row of the menu being laid out is drawn and what it runs, once it is known to the keys.
pub(super) struct KeyRow {
    pub(super) highlighted: bool,
    pub(super) on_click: Option<ClickHandler>,
    pub(super) on_hover: HoverHandler,
}

/// Makes a row known to the keys of the menu it is drawn in. One in no such menu gets its handler
/// back as the error.
pub(super) fn drawn(
    id: &ElementId,
    enabled: bool,
    opens: bool,
    on_click: Option<ClickHandler>,
) -> Result<KeyRow, Option<ClickHandler>> {
    let Some((keys, level)) = DRAWING.with_borrow(Clone::clone) else {
        return Err(on_click);
    };
    let place = (level, id.clone());
    let run: Option<RowRun> = on_click.map(Rc::from);
    let mut rows = keys.0.borrow_mut();
    if rows.first == Some(level) && enabled {
        rows.first = None;
        rows.at = Some(place.clone());
    }
    let highlighted = rows.at.as_ref() == Some(&place);
    rows.drawn.push(Row {
        place: place.clone(),
        enabled,
        opens,
        run: run.clone(),
    });
    drop(rows);
    Ok(KeyRow {
        highlighted,
        on_click: run.map(|run| -> ClickHandler {
            Box::new(move |event, window, cx| run(event, window, cx))
        }),
        on_hover: Box::new(move |hovered, window, _| {
            if *hovered {
                keys.hover(&place, opens, window);
            }
        }),
    })
}

/// A panel of a menu: tells the rows in it, which are made as it is laid out, whose they are.
struct MenuLevel {
    keys: MenuKeys,
    level: usize,
    panel: AnyElement,
}

impl Element for MenuLevel {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mine = Some((self.keys.clone(), self.level));
        let before = DRAWING.replace(mine);
        let layout = self.panel.request_layout(window, cx);
        DRAWING.set(before);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.panel.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.panel.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{ParentElement as _, TestAppContext, div};

    use super::*;
    use crate::components::MenuRow;
    use crate::components::testing::{Count, open, redraw};

    /// A menu of `one`, `two`, which cannot be used, `three`, which opens `four`, and `five`.
    fn menu(keys: &MenuKeys, ran: &Count, submenu: bool) -> AnyElement {
        keys.begin();
        let row = |id: &'static str| {
            let ran = ran.clone();
            MenuRow::new(id, id).on_click(move |_, _, _| ran.hit())
        };
        let main = div()
            .child(row("one"))
            .child(row("two").disabled(true))
            .child(row("three").submenu(false))
            .child(row("five"));
        div()
            .child(keys.level(0, main))
            .children(submenu.then(|| keys.level(1, div().child(row("four")))))
            .into_any_element()
    }

    fn at(keys: &MenuKeys) -> Option<String> {
        let rows = keys.0.borrow();
        rows.at.as_ref().map(|(_, id)| id.to_string())
    }

    #[gpui::test]
    fn the_arrows_pass_by_what_cannot_be_used(cx: &mut TestAppContext) {
        let (keys, ran) = (MenuKeys::default(), Count::default());
        keys.open();
        let drawn = keys.clone();
        let _cx = open(cx, move || menu(&drawn, &ran, false));
        assert_eq!(at(&keys).as_deref(), Some("one"));
        for (key, row) in [
            ("down", "three"),
            ("down", "five"),
            ("down", "one"),
            ("up", "five"),
            ("home", "one"),
            ("end", "five"),
            ("x", "five"),
        ] {
            assert!(matches!(keys.press(key), MenuPress::Stay { leaves: false }));
            assert_eq!(at(&keys).as_deref(), Some(row), "after {key}");
        }
        assert!(matches!(keys.press("left"), MenuPress::Stay { .. }));
        assert!(matches!(keys.press("right"), MenuPress::Stay { .. }));
        assert!(matches!(keys.press("escape"), MenuPress::Close));
    }

    #[gpui::test]
    fn enter_runs_a_row_and_right_goes_into_a_submenu(cx: &mut TestAppContext) {
        let (keys, ran) = (MenuKeys::default(), Count::default());
        let shown = Rc::new(std::cell::Cell::new(false));
        keys.open();
        let (drawn, counted, submenu) = (keys.clone(), ran.clone(), Rc::clone(&shown));
        let cx = open(cx, move || menu(&drawn, &counted, submenu.get()));
        let press = |cx: &mut gpui::VisualTestContext, key: &str| {
            let MenuPress::Run(run) = keys.press(key) else {
                panic!("{key} runs nothing")
            };
            cx.update(|window, cx| run(&ClickEvent::default(), window, cx));
        };
        press(cx, "enter");
        assert_eq!(ran.get(), 1);
        let _ = keys.press("down");
        press(cx, "right");
        shown.set(true);
        redraw(cx);
        assert_eq!(at(&keys).as_deref(), Some("four"));
        press(cx, "space");
        assert_eq!(ran.get(), 3);
        for key in ["left", "escape"] {
            keys.0.borrow_mut().openers = vec![(0, "three".into())];
            assert!(matches!(keys.press(key), MenuPress::CloseSubmenu));
            assert_eq!(at(&keys).as_deref(), Some("three"));
        }
        assert!(matches!(
            keys.press("down"),
            MenuPress::Stay { leaves: true }
        ));
    }
}

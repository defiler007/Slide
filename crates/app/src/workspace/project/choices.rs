// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Many small things to choose from, such as emojis and colors, as one stop for Tab: the arrow keys
//! go from one to the next, and Enter or Space chooses it. Also the parts of a project's page that
//! scroll to what Tab goes to.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, FocusHandle, KeyDownEvent, Pixels, ScrollHandle,
    Stateful, Window, canvas, prelude::*,
};

use crate::keynav::{self, KeyStop as _};

type Div = Stateful<gpui::Div>;

/// `around` with things to choose from in it, put there with [`Self::choice`].
#[derive(IntoElement)]
pub(super) struct Choices {
    around: Div,
    parts: Vec<Part>,
    /// Which of them is chosen.
    chosen: Option<usize>,
    count: usize,
    first: Option<FocusHandle>,
    one_line: bool,
    table: bool,
    scrolls: bool,
    scroll: Option<ScrollHandle>,
}

enum Part {
    Choice(Div),
    Other(AnyElement),
    Line(Line),
}

/// One line of a table of things to choose from.
pub(super) struct Line {
    around: gpui::Div,
    parts: Vec<Part>,
}

impl Line {
    pub(super) const fn new(around: gpui::Div) -> Self {
        Self {
            around,
            parts: Vec::new(),
        }
    }

    /// Adds one, in `around`.
    pub(super) fn choice_in(mut self, around: gpui::Div, choice: Div) -> Self {
        let parts = vec![Part::Choice(choice)];
        self.parts.push(Part::Line(Self { around, parts }));
        self
    }

    /// Adds something in the line that cannot be chosen.
    pub(super) fn other(mut self, other: impl IntoElement) -> Self {
        self.parts.push(Part::Other(other.into_any_element()));
        self
    }

    fn count(&self) -> usize {
        let count = |part: &Part| match part {
            Part::Choice(_) => 1,
            Part::Other(_) => 0,
            Part::Line(line) => line.count(),
        };
        self.parts.iter().map(count).sum()
    }
}

/// What stays from one frame to the next.
#[derive(Default)]
struct Kept {
    stops: Vec<FocusHandle>,
    places: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// The one that had the keyboard last.
    last: usize,
    scroll: ScrollHandle,
}

impl Choices {
    /// `around` needs an id.
    pub(super) const fn new(around: Div) -> Self {
        Self {
            around,
            parts: Vec::new(),
            chosen: None,
            count: 0,
            first: None,
            one_line: false,
            table: false,
            scrolls: false,
            scroll: None,
        }
    }

    /// Adds a line of a table. Left and Right then stay in the line, and Up and Down in the column.
    pub(super) fn line(mut self, line: Line) -> Self {
        self.table = true;
        self.count += line.count();
        self.parts.push(Part::Line(line));
        self
    }

    /// Adds one. Tab comes to the one that is `on`, if any is.
    pub(super) fn choice(mut self, choice: Div, on: bool) -> Self {
        if on && self.chosen.is_none() {
            self.chosen = Some(self.count);
        }
        self.count += 1;
        self.parts.push(Part::Choice(choice));
        self
    }

    /// Adds something between them that cannot be chosen.
    pub(super) fn other(mut self, other: impl IntoElement) -> Self {
        self.parts.push(Part::Other(other.into_any_element()));
        self
    }

    /// The first one has the keyboard when `first` has it.
    pub(super) fn starts_at(mut self, first: &FocusHandle) -> Self {
        self.first = Some(first.clone());
        self
    }

    /// They are always beside each other: Up and Down are for what is around them.
    pub(super) const fn in_one_line(mut self) -> Self {
        self.one_line = true;
        self
    }

    /// They scroll in `around`, with this.
    pub(super) fn scrolls_with(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self.scrolls()
    }

    /// They scroll in `around`.
    pub(super) const fn scrolls(mut self) -> Self {
        self.scrolls = true;
        self
    }
}

/// Where `key` goes from choice `at`: to its neighbors, to the nearest one in the next line, or to
/// the ends. `None` if it is not for that.
fn step(key: &gpui::Keystroke, at: usize, places: &[Bounds<Pixels>], table: bool) -> Option<usize> {
    if key.modifiers.modified() {
        return None;
    }
    let last = places.len().checked_sub(1)?;
    let from = places.get(at)?;
    // Of the lines above or below, the one that is nearest, and in it what is nearest across.
    let line = |down: bool| {
        let away = |place: &Bounds<Pixels>| {
            let by = f32::from(place.center().y - from.center().y);
            if down { by } else { -by }
        };
        let beyond = places.iter().map(away).filter(|by| *by > 4.);
        let near = beyond.min_by(f32::total_cmp)?;
        let in_line = places.iter().enumerate();
        let in_line = in_line.filter(|(_, place)| (away(place) - near).abs() <= 4.);
        let across = |place: &Bounds<Pixels>| f32::from(place.center().x - from.center().x).abs();
        let nearest = in_line.min_by(|(_, a), (_, b)| across(a).total_cmp(&across(b)));
        nearest.map(|(ix, _)| ix)
    };
    Some(match key.key.as_str() {
        name if table => return step_in_table(name, at, places),
        "right" => (at + 1).min(last),
        "left" => at.saturating_sub(1),
        "down" => line(true).unwrap_or(at),
        "up" => line(false).unwrap_or(at),
        "home" => 0,
        "end" => last,
        _ => return None,
    })
}

/// [`step`] in a table, where each line has its columns. At its edge it stays.
fn step_in_table(key: &str, at: usize, places: &[Bounds<Pixels>]) -> Option<usize> {
    let from = places.get(at)?.center();
    let across = |ix: &usize| f32::from(places[*ix].center().x - from.x);
    let down = |ix: &usize| f32::from(places[*ix].center().y - from.y);
    let all = || 0..places.len();
    let line = || all().filter(|ix| down(ix).abs() <= 4.);
    let column = || all().filter(|ix| across(ix).abs() <= 4.);
    let to = match key {
        "right" => line().find(|ix| across(ix) > 4.),
        "left" => line().rfind(|ix| across(ix) < -4.),
        "down" => column().find(|ix| down(ix) > 4.),
        "up" => column().rfind(|ix| down(ix) < -4.),
        "home" => line().next(),
        "end" => line().next_back(),
        _ => return None,
    };
    Some(to.unwrap_or(at))
}

impl RenderOnce for Choices {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id: ElementId = Element::id(&self.around).unwrap_or_else(|| "choices".into());
        let kept = window.use_keyed_state(id, cx, |_, _| Kept::default());
        let count = self.count;
        let (stops, places, scroll) = kept.update(cx, |kept, cx| {
            // There are fewer now, and it was on one of the others.
            let gone = kept.stops.get(count..).unwrap_or_default();
            if count > 0 && gone.iter().any(|stop| stop.is_focused(window)) {
                window.focus(&kept.stops[0], cx);
            }
            kept.stops.truncate(count);
            while kept.stops.len() < count {
                kept.stops.push(cx.focus_handle());
            }
            if let Some((first, held)) = self.first.zip(kept.stops.first_mut()) {
                *held = first;
            }
            kept.places.borrow_mut().resize_with(count, Bounds::default);
            let focused = kept.stops.iter();
            let focused = focused
                .clone()
                .position(|stop| stop.contains_focused(window, cx));
            kept.last = focused.unwrap_or(kept.last).min(count.saturating_sub(1));
            let at = focused.or(self.chosen).unwrap_or(kept.last);
            let stops = kept.stops.iter().enumerate();
            let stops: Rc<[FocusHandle]> = stops
                .map(|(ix, stop)| stop.clone().tab_stop(ix == at))
                .collect();
            (stops, Rc::clone(&kept.places), kept.scroll.clone())
        });
        let (one_line, table) = (self.one_line, self.table);
        let mut next = 0;
        let mut draw = |choice: Div| {
            let at = next;
            next += 1;
            let (stops, places, drawn) =
                (Rc::clone(&stops), Rc::clone(&places), Rc::clone(&places));
            let note = move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| {
                if let Some(place) = drawn.borrow_mut().get_mut(at) {
                    *place = bounds;
                }
            };
            choice
                .track_focus(&stops[at])
                .key_stop()
                .relative()
                .child(canvas(note, |_, (), _, _| {}).absolute().inset_0())
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    let passes = one_line && matches!(key, "up" | "down");
                    if passes || !stops[at].is_focused(window) {
                        return;
                    }
                    let to = step(&event.keystroke, at, &places.borrow(), table);
                    if let Some(stop) = to.and_then(|to| stops.get(to)) {
                        keynav::focus(stop, window, cx);
                        cx.stop_propagation();
                    }
                })
                .into_any_element()
        };
        let parts = self.parts.into_iter();
        let parts: Vec<AnyElement> = parts.map(|part| drawn(part, &mut draw)).collect();
        let around = self.around;
        if !self.scrolls {
            return around.children(parts);
        }
        let scroll = self.scroll.unwrap_or(scroll);
        let around = around.track_scroll(&scroll);
        shown_by(around, &scroll, parts)
    }
}

fn drawn(part: Part, draw: &mut dyn FnMut(Div) -> AnyElement) -> AnyElement {
    match part {
        Part::Choice(choice) => draw(choice),
        Part::Other(other) => other,
        Part::Line(line) => {
            let parts = line.parts.into_iter();
            let parts: Vec<AnyElement> = parts.map(|part| drawn(part, draw)).collect();
            line.around.children(parts).into_any_element()
        }
    }
}

/// Puts `parts` in `area`, which scrolls with `scroll`: what Tab or an arrow key goes to in it is
/// brought into view.
pub(super) fn shown_by<E: ParentElement>(
    area: E,
    scroll: &ScrollHandle,
    parts: impl IntoIterator<Item = AnyElement>,
) -> E {
    let before: Rc<RefCell<Option<ScrollHandle>>> = Rc::default();
    let after = Rc::clone(&before);
    let scroll = scroll.clone();
    let mark = |run: Box<dyn FnOnce()>| canvas(move |_, _, _| run(), |_, (), _, _| {}).absolute();
    area.child(
        mark(Box::new(move || {
            *before.borrow_mut() = keynav::swap_view(Some(scroll));
        }))
        .size_0(),
    )
    .children(parts)
    .child(
        mark(Box::new(move || {
            keynav::set_view(after.borrow_mut().take());
        }))
        .size_0(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Keystroke, point, px, size};

    #[test]
    fn the_arrows_go_along_the_lines_and_between_them() {
        // Two lines of three and one of two.
        let places: Vec<_> = (0..8_u8)
            .map(|ix| {
                let at = point(px(f32::from(ix % 3) * 20.), px(f32::from(ix / 3) * 20.));
                Bounds::new(at, size(px(16.), px(16.)))
            })
            .collect();
        let go = |key: &'static str, at, table| {
            step(&Keystroke::parse(key).unwrap(), at, &places, table)
        };
        let to = |key, at| go(key, at, false);
        assert_eq!(to("right", 2), Some(3), "on in the next line");
        assert_eq!(to("left", 3), Some(2));
        assert_eq!(to("left", 0), Some(0));
        assert_eq!(to("right", 7), Some(7));
        assert_eq!(to("down", 1), Some(4));
        assert_eq!(to("down", 5), Some(7), "the nearest of a shorter line");
        assert_eq!(to("down", 7), Some(7), "the last line stays");
        assert_eq!(to("up", 7), Some(4));
        assert_eq!(to("up", 1), Some(1));
        assert_eq!((to("home", 4), to("end", 4)), (Some(0), Some(7)));
        assert_eq!(to("ctrl-right", 1), None);
        assert_eq!(to("a", 1), None);
        assert_eq!(
            step(&Keystroke::parse("down").unwrap(), 0, &[], false),
            None
        );

        // In a table they stay in the line and in the column.
        let to = |key, at| go(key, at, true);
        assert_eq!((to("right", 2), to("left", 3)), (Some(2), Some(3)));
        assert_eq!((to("right", 3), to("left", 5)), (Some(4), Some(4)));
        assert_eq!((to("down", 1), to("up", 7)), (Some(4), Some(4)));
        assert_eq!(to("down", 5), Some(5), "nothing is below it in its column");
        assert_eq!((to("home", 4), to("end", 4)), (Some(3), Some(5)));
        assert_eq!(to("a", 4), None);
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The windows over a project's page: as large as what is in them, or as they were made the last
//! time, resized by any of their edges, moved by their head, and scrolled between a head and a
//! foot that stay in sight.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollHandle, Stateful, Window, canvas, div, prelude::*, px, svg,
};

use super::ProjectPane;
use super::choices::shown_by;
use crate::assets::Icon;
use crate::settings::SettingsStore;
use crate::theme;

/// The least a window can be made, before scaling.
const LEAST: (f32, f32) = (360., 260.);

/// Which of the windows.
#[derive(Clone, Copy)]
pub(super) enum FrameOf {
    Rules,
    Tags,
    Builder,
    Details,
}

impl FrameOf {
    /// What its place goes by in the settings.
    const fn key(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Tags => "tags",
            Self::Builder => "builder",
            Self::Details => "details",
        }
    }
}

/// How a window was left by hand, before scaling.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Kept {
    /// `None` where it still goes by what is in it.
    width: Option<f32>,
    /// With how high it was before that.
    height: Option<(f32, f32)>,
    /// How far its middle is from that of the page.
    off: (f32, f32),
}

impl Kept {
    /// From `rules:720:500:460:10:-20`, where a size of 0 is not set.
    fn read(entry: &str, key: &str) -> Option<Self> {
        let rest = entry.strip_prefix(key)?.strip_prefix(':')?;
        let parts: Vec<f32> = rest
            .split(':')
            .map_while(|part| part.parse().ok())
            .collect();
        let [width, height, opened, x, y] = parts.try_into().ok()?;
        let set = |size: f32| (size.is_finite() && size > 0.).then_some(size);
        let near = |off: f32| if off.is_finite() { off } else { 0. };
        Some(Self {
            width: set(width).map(|width| width.max(LEAST.0)),
            height: set(height).map(|height| (height.max(LEAST.1), near(opened))),
            off: (near(x), near(y)),
        })
    }

    fn entry(self, key: &str) -> String {
        let (height, opened) = self.height.unwrap_or_default();
        let width = self.width.unwrap_or_default();
        let (x, y) = self.off;
        format!("{key}:{width:.0}:{height:.0}:{opened:.0}:{x:.0}:{y:.0}")
    }
}

/// The size and the place of a window, and where it is scrolled to.
#[derive(Default)]
pub(super) struct Frame {
    /// How wide it opened, before scaling.
    width: f32,
    kept: Kept,
    drawn: Rc<Cell<Bounds<Pixels>>>,
    /// The page that it stays in.
    page: Rc<Cell<Bounds<Pixels>>>,
    pull: Option<Pull>,
    scroll: ScrollHandle,
    bar: crate::scrollbar::ScrollbarDrag,
}

/// An edge, a corner or the head that is being dragged.
#[derive(Clone, Copy)]
struct Pull {
    from: Point<Pixels>,
    size: (f32, f32),
    /// How high it would be for all that is in it.
    opened: f32,
    kept: Kept,
    /// How each direction changes the size: 1, 0 or -1. Neither does: it is moved.
    side: (f32, f32),
}

impl Frame {
    /// How much higher it was made than it opened, before scaling.
    pub(super) fn grown(&self) -> f32 {
        self.kept
            .height
            .map_or(0., |(height, opened)| height - opened)
    }

    /// How far its middle may be from that of the page, so that all of it is seen.
    fn room(&self) -> (f32, f32) {
        let (page, own) = (self.page.get().size, self.drawn.get().size);
        if page.width <= px(0.) {
            // Not drawn yet: where it was left is the best guess.
            return (f32::MAX, f32::MAX);
        }
        let scale = one();
        let half = |page: Pixels, own: Pixels| (f32::from(page - own) / scale / 2.).max(0.);
        (half(page.width, own.width), half(page.height, own.height))
    }

    fn off(&self) -> (f32, f32) {
        let (x, y) = self.room();
        let off = self.kept.off;
        (off.0.clamp(-x, x), off.1.clamp(-y, y))
    }

    fn pull_to(&mut self, at: Point<Pixels>) {
        let Some(pull) = self.pull else {
            return;
        };
        let scale = one();
        let by = |now: Pixels, from: Pixels| f32::from(now - from) / scale;
        let by = (by(at.x, pull.from.x), by(at.y, pull.from.y));
        if pull.side == (0., 0.) {
            let (x, y) = self.room();
            self.kept.off = (
                (pull.kept.off.0 + by.0).clamp(-x, x),
                (pull.kept.off.1 + by.1).clamp(-y, y),
            );
            return;
        }
        // The other edge stays: the middle goes half as far as this one, which stops at the end
        // of the page.
        let page = self.page.get().size;
        let sized = |size: f32, by: f32, side: f32, least: f32, page: Pixels, off: f32| {
            let most = side.mul_add(-off, f32::midpoint(f32::from(page) / scale, size));
            (size + by * side).clamp(least, most.max(least))
        };
        if pull.side.0 != 0. {
            let off = pull.kept.off.0;
            let width = sized(pull.size.0, by.0, pull.side.0, LEAST.0, page.width, off);
            self.kept.width = Some(width);
            self.kept.off.0 = (width - pull.size.0).mul_add(pull.side.0 / 2., pull.kept.off.0);
        }
        if pull.side.1 != 0. {
            let off = pull.kept.off.1;
            let height = sized(pull.size.1, by.1, pull.side.1, LEAST.1, page.height, off);
            let opened = pull.kept.height.map_or(pull.opened, |(_, opened)| opened);
            self.kept.height = Some((height, opened));
            self.kept.off.1 = (height - pull.size.1).mul_add(pull.side.1 / 2., pull.kept.off.1);
        }
    }
}

/// What a length of 1 is on the screen.
fn one() -> f32 {
    f32::from(theme::scaled_px(1.)).max(0.1)
}

/// Notes where something is drawn, and draws once more if its size is new: the place of the
/// window goes by it.
fn noted(bounds: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement + use<> {
    let held = Rc::clone(bounds);
    let note = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
        if held.replace(bounds).size != bounds.size {
            crate::redraw::after_this_frame(window);
        }
    };
    canvas(note, |_, (), _, _| {}).absolute().inset_0()
}

impl ProjectPane {
    /// Opens a window as it was left, or for something this wide, before scaling.
    pub(super) fn open_frame(&mut self, of: FrameOf, width: f32, cx: &gpui::App) {
        let kept = SettingsStore::try_global(cx).and_then(|store| {
            let entries = &store.read(cx).settings.project_windows;
            entries.iter().find_map(|entry| Kept::read(entry, of.key()))
        });
        *self.frame(of) = Frame {
            width: width.max(LEAST.0),
            kept: kept.unwrap_or_default(),
            ..Frame::default()
        };
    }

    fn pull_frame(
        &mut self,
        of: FrameOf,
        from: Point<Pixels>,
        side: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        let frame = self.frame(of);
        let drawn = frame.drawn.get().size;
        let scale = one();
        let hidden = frame.scroll.max_offset().y;
        frame.kept.off = frame.off();
        frame.pull = Some(Pull {
            from,
            size: (
                f32::from(drawn.width) / scale,
                f32::from(drawn.height) / scale,
            ),
            opened: f32::from(drawn.height + hidden) / scale,
            kept: frame.kept,
            side,
        });
        cx.notify();
    }

    /// The button is up: the window is left as it is, also for the next time.
    fn leave_frame(&mut self, of: FrameOf, cx: &mut Context<Self>) {
        let frame = self.frame(of);
        let kept = frame.kept;
        let changed = frame.pull.take().is_some_and(|pull| pull.kept != kept);
        cx.notify();
        if changed {
            Self::keep_frame(of, kept, cx);
        }
    }

    fn keep_frame(of: FrameOf, kept: Kept, cx: &mut Context<Self>) {
        let Some(store) = SettingsStore::try_global(cx) else {
            return;
        };
        store.update(cx, |store, cx| {
            store.update(
                |settings| {
                    let windows = &mut settings.project_windows;
                    windows.retain(|entry| Kept::read(entry, of.key()).is_none());
                    windows.push(kept.entry(of.key()));
                },
                cx,
            );
        });
    }

    /// Makes a part of a window move it.
    pub(super) fn frame_grip(of: FrameOf, grip: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        grip.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if event.click_count == 2 {
                    // As it opened at first, by what is in it.
                    let frame = pane.frame(of);
                    frame.kept = Kept::default();
                    frame.pull = None;
                    frame.drawn.take();
                    Self::keep_frame(of, Kept::default(), cx);
                    cx.notify();
                    return;
                }
                pane.pull_frame(of, event.position, (0., 0.), cx);
            }),
        )
    }

    const fn frame(&mut self, of: FrameOf) -> &mut Frame {
        match of {
            FrameOf::Rules => &mut self.rule_frame,
            FrameOf::Tags => &mut self.tag_frame,
            FrameOf::Builder => &mut self.tables.builder_frame,
            FrameOf::Details => &mut self.details_frame,
        }
    }

    /// A window over the page with `body` between `head` and `foot`. `name` begins the ids of its
    /// parts.
    pub(super) fn framed(
        of: FrameOf,
        frame: &Frame,
        name: &'static str,
        parts: [AnyElement; 3],
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let [head, body, foot] = parts;
        let line = || div().flex_none().h(px(1.)).bg(theme::line());
        let as_opened = Some(frame.drawn.get().size.height).filter(|height| *height > px(0.));
        let placed = as_opened.is_some();
        // As high as the page it was only cut off: a page that gets higher has room for more.
        let as_opened = as_opened.filter(|height| *height + px(1.) < frame.page.get().size.height);
        // The details get higher with the text that is typed.
        let as_opened = as_opened.filter(|_| !matches!(of, FrameOf::Details));
        let height = frame
            .kept
            .height
            .map(|(height, _)| theme::scaled_px(height));
        let height = height.or(as_opened);
        let off = frame.off();
        // Where it can be is known once it was drawn: it is not seen anywhere else before.
        let unplaced = off != (0., 0.) && !placed;
        let head = div()
            .flex_none()
            .px(theme::s_16())
            .py(theme::s_12())
            .debug_selector(move || format!("{name}-head"))
            .child(head);
        let head = match of {
            FrameOf::Rules | FrameOf::Tags | FrameOf::Details => Self::frame_grip(of, head, cx),
            // There is more in it than its title, which moves it.
            FrameOf::Builder => head,
        };
        let card = div()
            .id(name)
            .debug_selector(move || name.to_owned())
            .occlude()
            .relative()
            .when(unplaced, |card| card.opacity(0.))
            .left(theme::scaled_px(off.0))
            .top(theme::scaled_px(off.1))
            .w(theme::scaled_px(frame.kept.width.unwrap_or(frame.width)))
            .when_some(height, Styled::h)
            .max_w_full()
            .max_h_full()
            .rounded(theme::r_8())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(noted(&frame.drawn))
            .child(head)
            .child(line())
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex_grow(1.)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("frame-body")
                            .debug_selector(move || format!("{name}-body"))
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&frame.scroll)
                            .px(theme::s_16())
                            .py(theme::s_12())
                            .map(|area| shown_by(area, &frame.scroll, [body])),
                    )
                    .child(crate::scrollbar::scrollbar(
                        frame.scroll.clone(),
                        Rc::clone(&frame.bar),
                    )),
            )
            .child(line())
            .child(
                div()
                    .flex_none()
                    .px(theme::s_16())
                    .py(theme::s_12())
                    .child(foot),
            )
            .children(Self::frame_edges(of, name, cx));
        div()
            .id("frame-around")
            .absolute()
            .inset_0()
            .occlude()
            .p(theme::s_12())
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p(theme::s_12())
                    .child(div().relative().size_full().child(noted(&frame.page))),
            )
            .child(card)
            .children(frame.pull.map(|_| Self::frame_pull(of, cx)))
    }

    /// Follows the pointer wherever it goes while an edge is dragged.
    fn frame_pull(of: FrameOf, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pane = cx.entity().downgrade();
        let paint = move |_: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
            let moved = pane.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                let _ = moved.update(cx, |pane, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        pane.frame(of).pull_to(event.position);
                        cx.notify();
                    } else {
                        pane.leave_frame(of, cx);
                    }
                });
            });
            window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                let _ = pane.update(cx, |pane, cx| pane.leave_frame(of, cx));
            });
        };
        canvas(|_, _, _| (), paint).absolute().size_0()
    }

    /// What is dragged to resize the window: its edges, and its corners over them.
    fn frame_edges(
        of: FrameOf,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> impl Iterator<Item = AnyElement> + use<> {
        let edges: [(&'static str, f32, f32); 8] = [
            ("left", -1., 0.),
            ("right", 1., 0.),
            ("top", 0., -1.),
            ("bottom", 0., 1.),
            ("top-left", -1., -1.),
            ("top-right", 1., -1.),
            ("bottom-left", -1., 1.),
            ("bottom-right", 1., 1.),
        ];
        let grip = theme::s_6();
        let edges = edges.map(|(side, x, y)| {
            let corner = x != 0. && y != 0.;
            let cursor = match (corner, x == 0.) {
                (true, _) if (x > 0.) == (y > 0.) => CursorStyle::ResizeUpLeftDownRight,
                (true, _) => CursorStyle::ResizeUpRightDownLeft,
                (false, true) => CursorStyle::ResizeUpDown,
                (false, false) => CursorStyle::ResizeLeftRight,
            };
            let id = format!("{name}-resize-{side}");
            div()
                .id(gpui::SharedString::from(id.clone()))
                .debug_selector(move || id)
                .absolute()
                .cursor(cursor)
                .when(x <= 0., Styled::left_0)
                .when(x >= 0., Styled::right_0)
                .when(y <= 0., Styled::top_0)
                .when(y >= 0., Styled::bottom_0)
                .when(x != 0., |d| d.w(if corner { grip * 2. } else { grip }))
                .when(y != 0., |d| d.h(if corner { grip * 2. } else { grip }))
                .when(side == "bottom-right", |d| {
                    // The one that shows that all of this can be done.
                    d.child(
                        svg()
                            .path(Icon::Corner.path())
                            .size_full()
                            .text_color(theme::text_muted()),
                    )
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        pane.pull_frame(of, event.position, (x, y), cx);
                    }),
                )
                .into_any_element()
        });
        edges.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_of_a_window_is_written_and_read() {
        for kept in [
            Kept::default(),
            Kept {
                width: Some(720.),
                height: Some((500., 460.)),
                off: (10., -20.),
            },
            Kept {
                off: (-300., 0.),
                ..Kept::default()
            },
        ] {
            let entry = kept.entry("rules");
            assert_eq!(Kept::read(&entry, "rules"), Some(kept), "{entry}");
            assert_eq!(Kept::read(&entry, "tags"), None);
        }
        for broken in [
            "rules",
            "rules:",
            "rules:1:2",
            "rules:a:b:c:d:e",
            "rules:1:2:3:4:5:6",
        ] {
            assert_eq!(Kept::read(broken, "rules"), None, "{broken}");
        }
        let odd = Kept::read("rules:NaN:5:0:inf:3", "rules").unwrap();
        assert_eq!((odd.width, odd.off), (None, (0., 3.)));
        assert_eq!(odd.height, Some((LEAST.1, 0.)));
    }
}

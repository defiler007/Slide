// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The windows over a project's page: as large as what is in them when they open, resized by any
//! of their edges, and scrolled between a head and a foot that stay in sight.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollHandle, Stateful, Window, canvas, div, prelude::*, px, svg,
};

use super::ProjectPane;
use crate::assets::Icon;
use crate::theme;

/// The least a window can be made, before scaling.
const LEAST: (f32, f32) = (360., 260.);

/// Which of the windows.
#[derive(Clone, Copy)]
pub(super) enum FrameOf {
    Rules,
    Tags,
    Builder,
}

/// The size of a window and where it is scrolled to.
#[derive(Default)]
pub(super) struct Frame {
    /// Before scaling, as is the height.
    width: f32,
    /// `None` until an edge is dragged: as high as what was in it when it opened.
    height: Option<f32>,
    /// How high it was before an edge was dragged for the first time.
    opened: Option<f32>,
    drawn: Rc<Cell<Bounds<Pixels>>>,
    pull: Option<Pull>,
    scroll: ScrollHandle,
    bar: crate::scrollbar::ScrollbarDrag,
}

/// An edge or a corner that is being dragged.
#[derive(Clone, Copy)]
struct Pull {
    from: Point<Pixels>,
    size: (f32, f32),
    /// How each direction changes the size: 1, 0 or -1.
    side: (f32, f32),
}

impl Frame {
    /// Opens the window again for something this wide, before scaling.
    pub(super) fn open(&mut self, width: f32) {
        *self = Self {
            width: width.max(LEAST.0),
            ..Self::default()
        };
    }

    /// How much higher it was made than it opened, before scaling.
    pub(super) fn grown(&self) -> f32 {
        let opened = self.opened.unwrap_or_default();
        self.height.map_or(0., |height| height - opened)
    }

    fn pull_to(&mut self, at: Point<Pixels>) {
        let Some(pull) = self.pull else {
            return;
        };
        // It stays in the middle, so each edge goes half as far as the size changes.
        let scale = f32::from(theme::scaled_px(1.)).max(0.1) / 2.;
        let by = |now: Pixels, from: Pixels, side: f32| f32::from(now - from) * side / scale;
        self.width = (pull.size.0 + by(at.x, pull.from.x, pull.side.0)).max(LEAST.0);
        if pull.side.1 != 0. {
            let height = pull.size.1 + by(at.y, pull.from.y, pull.side.1);
            self.height = Some(height.max(LEAST.1));
        }
    }
}

impl ProjectPane {
    const fn frame(&mut self, of: FrameOf) -> &mut Frame {
        match of {
            FrameOf::Rules => &mut self.rule_frame,
            FrameOf::Tags => &mut self.tag_frame,
            FrameOf::Builder => &mut self.tables.builder_frame,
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
        let drawn = Rc::clone(&frame.drawn);
        let as_opened = Some(frame.drawn.get().size.height).filter(|height| *height > px(0.));
        let height = frame.height.map(theme::scaled_px).or(as_opened);
        let card = div()
            .id(name)
            .debug_selector(move || name.to_owned())
            .occlude()
            .relative()
            .w(theme::scaled_px(frame.width))
            .when_some(height, Styled::h)
            .max_w_full()
            .max_h_full()
            .rounded(theme::r_8())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                canvas(move |bounds, _, _| drawn.set(bounds), |_, (), _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(
                div()
                    .flex_none()
                    .px(theme::s_16())
                    .py(theme::s_12())
                    .child(head),
            )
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
                            .child(body),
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
                    let frame = pane.frame(of);
                    if event.pressed_button == Some(MouseButton::Left) {
                        frame.pull_to(event.position);
                    } else {
                        frame.pull = None;
                    }
                    cx.notify();
                });
            });
            window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                let _ = pane.update(cx, |pane, cx| {
                    pane.frame(of).pull = None;
                    cx.notify();
                });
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
                        let frame = pane.frame(of);
                        let scale = f32::from(theme::scaled_px(1.)).max(0.1);
                        let drawn = frame.drawn.get().size;
                        let size = (
                            f32::from(drawn.width) / scale,
                            f32::from(drawn.height) / scale,
                        );
                        frame.opened.get_or_insert(size.1);
                        frame.pull = Some(Pull {
                            from: event.position,
                            size,
                            side: (x, y),
                        });
                        cx.notify();
                    }),
                )
                .into_any_element()
        });
        edges.into_iter()
    }
}

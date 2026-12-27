// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A modern color picker for a custom selection tint or outline: a saturation/value square, a
//! hue bar, a preview and a hex field. Cancel puts the color back to what it was when the dialog
//! opened; Done keeps the live choice.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, DispatchPhase, FocusHandle, KeyBinding,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window, actions,
    canvas, div, point, prelude::*, px, size,
};
use rust_i18n::t;

use super::SettingsPanel;
use super::rows::set;
use crate::a11y::A11yExt as _;
use crate::components::{Button, Dialog, DialogButtons, DialogWidth};
use crate::keynav::KeyStop as _;
use crate::settings::{Accent, SelectionColor, Settings, SettingsStore};
use crate::theme;

actions!(workspace, [CancelColorPicker]);

/// The picker's key context: Esc cancels it.
const CONTEXT: &str = "SettingsColorPicker";

/// Saturation/value square, in unscaled pixels.
const SV: f32 = 188.;
/// Hue bar thickness.
const HUE: f32 = 14.;
/// Gap between the square and the hue bar, and between the picker rows.
const GAP: f32 = 8.;
/// Cells along each side of the square, and along the hue bar.
const SV_CELLS: usize = 64;
const HUE_CELLS: usize = 72;

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CancelColorPicker, Some(CONTEXT))]);
}

/// Which custom color the picker is editing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PickerTarget {
    Tint,
    Outline,
}

/// Open picker: the color being edited, and what Cancel restores.
pub(super) struct ColorPicker {
    pub(super) target: PickerTarget,
    spectrum: Spectrum,
    original: SelectionColor,
    focus: FocusHandle,
    needs_focus: Cell<bool>,
}

/// The settings panel applies changes live; the tag editor keeps them in its draft.
#[derive(Default)]
pub(crate) struct Spectrum {
    hue: f32,
    sat: f32,
    val: f32,
    sv_drag: Rc<Cell<bool>>,
    hue_drag: Rc<Cell<bool>>,
}

pub(crate) enum ColorChange {
    Hue(f32),
    SaturationValue(f32, f32),
}

impl Spectrum {
    pub(crate) fn new(rgb: u32) -> Self {
        let mut spectrum = Self::default();
        spectrum.adopt(rgb);
        spectrum
    }

    fn rgb(&self) -> u32 {
        theme::hsv_rgb(self.hue, self.sat, self.val)
    }

    pub(crate) fn apply(&mut self, change: ColorChange) -> u32 {
        match change {
            ColorChange::Hue(hue) => self.hue = hue.rem_euclid(360.),
            ColorChange::SaturationValue(sat, val) => {
                self.sat = sat.clamp(0., 1.);
                self.val = val.clamp(0., 1.);
            }
        }
        self.rgb()
    }

    pub(crate) fn adopt(&mut self, color: u32) {
        let (hue, sat, val) = theme::hsv_of(color);
        if sat > 0.001 {
            self.hue = hue;
        }
        self.sat = sat;
        self.val = val;
    }
}

impl SettingsPanel {
    /// Opens the picker on `target`'s current custom color (or the accent, if it still follows
    /// the theme).
    pub(super) fn open_color_picker(&mut self, target: PickerTarget, cx: &mut Context<Self>) {
        self.close_dropdown(cx);
        let settings = SettingsStore::global(cx).read(cx).settings.clone();
        let original = match target {
            PickerTarget::Tint => settings.selection_tint_color,
            PickerTarget::Outline => settings.selection_outline_color,
        };
        let rgb = original
            .rgb()
            .unwrap_or_else(|| super::appearance::accent_color(settings.accent));
        if original.rgb().is_none() {
            apply_target(target, SelectionColor::Color(rgb), cx);
        }
        let picker = ColorPicker {
            target,
            spectrum: Spectrum::new(rgb),
            original,
            focus: cx.focus_handle(),
            needs_focus: Cell::new(true),
        };
        let hex = Accent::hex(rgb);
        self.picker_input(target).update(cx, |input, cx| {
            input.set_text(hex, cx);
        });
        self.color_picker = Some(picker);
        cx.notify();
    }

    /// Closes the picker and keeps the current setting (used when the color goes back to Theme).
    pub(super) fn dismiss_color_picker(&mut self, target: PickerTarget, cx: &mut Context<Self>) {
        if self
            .color_picker
            .as_ref()
            .is_some_and(|picker| picker.target == target)
        {
            self.color_picker = None;
            cx.notify();
        }
    }

    /// Esc, Cancel or a press outside: the color goes back, the dialog closes.
    pub(super) fn cancel_color_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.color_picker.take() else {
            return;
        };
        apply_target(picker.target, picker.original, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn confirm_color_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.color_picker.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn on_cancel_color_picker(
        &mut self,
        _: &CancelColorPicker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_color_picker(window, cx);
    }

    /// After a hex field applies a complete code, the square and hue bar follow it.
    pub(super) fn sync_picker_from_hex(&mut self, target: PickerTarget, color: u32) {
        if let Some(picker) = self.color_picker.as_mut()
            && picker.target == target
        {
            picker.spectrum.adopt(color);
        }
    }

    fn picker_input(&self, target: PickerTarget) -> gpui::Entity<crate::text_input::TextInput> {
        match target {
            PickerTarget::Tint => self.selection_tint_input.clone(),
            PickerTarget::Outline => self.selection_outline_input.clone(),
        }
    }

    fn set_picker_color(&mut self, change: ColorChange, cx: &mut Context<Self>) {
        let Some(picker) = self.color_picker.as_mut() else {
            return;
        };
        let rgb = picker.spectrum.apply(change);
        apply_target(picker.target, SelectionColor::Color(rgb), cx);
        cx.notify();
    }

    /// The picker over the page, or `None` when closed.
    pub(super) fn color_picker_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(picker) = self.color_picker.as_ref() {
            let settings = SettingsStore::global(cx).read(cx).settings.clone();
            let color = match picker.target {
                PickerTarget::Tint => settings.selection_tint_color,
                PickerTarget::Outline => settings.selection_outline_color,
            };
            if color.rgb().is_none() {
                self.color_picker = None;
                return None;
            }
        }
        let picker = self.color_picker.as_ref()?;
        if picker.needs_focus.replace(false) {
            window.focus(&picker.focus, cx);
        }
        let target = picker.target;
        let focus = picker.focus.clone();
        let input = self.picker_input(target);
        let selector = match target {
            PickerTarget::Tint => "selection-tint-code",
            PickerTarget::Outline => "selection-outline-code",
        };
        let body = picker
            .spectrum
            .controls(&input, selector, window, cx, Self::set_picker_color);
        let dialog = Dialog::new(
            "settings-color-picker",
            t!("settings.selection_picker").into_owned(),
        )
        .width(DialogWidth::Message)
        .w(Spectrum::dialog_width())
        .key_context(CONTEXT)
        .focus_scope(&focus)
        .on_action(cx.listener(Self::on_cancel_color_picker))
        .on_dismiss(cx.listener(|this, _: &MouseDownEvent, window, cx| {
            this.cancel_color_picker(window, cx);
        }))
        .child(body)
        .buttons(DialogButtons::new(
            Button::new("settings-color-cancel", t!("confirm.cancel").into_owned()).on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.cancel_color_picker(window, cx);
                }),
            ),
            Button::new(
                "settings-color-done",
                t!("settings.selection_done").into_owned(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.confirm_color_picker(window, cx);
            })),
        ));
        Some(dialog.into_any_element())
    }
}

fn apply_target(target: PickerTarget, color: SelectionColor, cx: &mut App) {
    set(cx, move |s: &mut Settings| match target {
        PickerTarget::Tint => s.selection_tint_color = color,
        PickerTarget::Outline => s.selection_outline_color = color,
    });
}

/// The custom color on the settings row: a swatch and its hex, opening the picker.
pub(super) fn color_box(
    target: PickerTarget,
    color: u32,
    cx: &mut Context<SettingsPanel>,
) -> AnyElement {
    let id = match target {
        PickerTarget::Tint => "selection-tint-box",
        PickerTarget::Outline => "selection-outline-box",
    };
    let hex = Accent::hex(color);
    let label = format!("{} {hex}", t!("settings.custom"));
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .a11y(gpui::Role::Button, label)
        .key_stop()
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .items_center()
        .gap(theme::s_8())
        .rounded(theme::r_8())
        .border_1()
        .border_color(theme::line())
        .bg(theme::wash())
        .cursor_pointer()
        .hover(|d| d.bg(theme::wash_strong()))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.open_color_picker(target, cx);
        }))
        .child(
            div()
                .size(theme::scaled_px(16.))
                .flex_none()
                .rounded(theme::r_4())
                .border_1()
                .border_color(theme::line_strong())
                .bg(theme::rgb_color(color)),
        )
        .child(
            div()
                .text_size(theme::fs_12())
                .text_color(theme::text())
                .child(hex),
        )
        .into_any_element()
}

impl Spectrum {
    pub(crate) fn dialog_width() -> Pixels {
        theme::scaled_px(SV + HUE + GAP) + theme::dialog_pad() + theme::dialog_pad()
    }

    pub(crate) fn controls<T: 'static>(
        &self,
        input: &gpui::Entity<crate::text_input::TextInput>,
        selector: &'static str,
        window: &Window,
        cx: &mut Context<T>,
        change: fn(&mut T, ColorChange, &mut Context<T>),
    ) -> gpui::Div {
        let hex = crate::components::field(input, window, cx)
            .debug_selector(move || selector.to_owned())
            .w(theme::scaled_px(88.))
            .h(theme::h_ctl_sm())
            .text_size(theme::fs_12());
        div()
            .flex()
            .flex_col()
            .gap(theme::scaled_px(GAP))
            .child(
                div()
                    .flex()
                    .gap(theme::scaled_px(GAP))
                    .child(sv_square(self, cx, change))
                    .child(hue_bar(self, cx, change)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::scaled_px(GAP))
                    .child(
                        div()
                            .size(theme::scaled_px(24.))
                            .flex_none()
                            .rounded(theme::r_8())
                            .border_1()
                            .border_color(theme::line_strong())
                            .bg(theme::rgb_color(self.rgb())),
                    )
                    .child(hex),
            )
    }
}

fn sv_square<T: 'static>(
    spectrum: &Spectrum,
    cx: &mut Context<T>,
    change: fn(&mut T, ColorChange, &mut Context<T>),
) -> AnyElement {
    let (hue, sat, val) = (spectrum.hue, spectrum.sat, spectrum.val);
    let dragging = Rc::clone(&spectrum.sv_drag);
    let panel = cx.entity().downgrade();
    canvas(
        |bounds, _, _| bounds,
        move |_, bounds: Bounds<Pixels>, window, _| {
            let cw = bounds.size.width / SV_CELLS as f32;
            let ch = bounds.size.height / SV_CELLS as f32;
            for y in 0..SV_CELLS {
                for x in 0..SV_CELLS {
                    let s = (x as f32 + 0.5) / SV_CELLS as f32;
                    let v = 1. - (y as f32 + 0.5) / SV_CELLS as f32;
                    let cell = Bounds::new(
                        point(
                            bounds.origin.x + cw * x as f32,
                            bounds.origin.y + ch * y as f32,
                        ),
                        size(cw + px(0.5), ch + px(0.5)),
                    );
                    window.paint_quad(gpui::fill(cell, theme::hsv(hue, s, v)));
                }
            }
            let knob = point(
                bounds.origin.x + bounds.size.width * sat,
                bounds.origin.y + bounds.size.height * (1. - val),
            );
            paint_knob(window, knob);

            let at = move |pos: Point<Pixels>| {
                let s = ((pos.x - bounds.origin.x) / bounds.size.width).clamp(0., 1.);
                let v = 1. - ((pos.y - bounds.origin.y) / bounds.size.height).clamp(0., 1.);
                (s, v)
            };
            let (d, panel_down) = (Rc::clone(&dragging), panel.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || e.button != MouseButton::Left
                    || !bounds.contains(&e.position)
                {
                    return;
                }
                cx.stop_propagation();
                d.set(true);
                let (s, v) = at(e.position);
                let _ = panel_down.update(cx, |this, cx| {
                    change(this, ColorChange::SaturationValue(s, v), cx);
                });
                window.refresh();
            });
            let (d, panel_move) = (Rc::clone(&dragging), panel.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !d.get() {
                    return;
                }
                if e.pressed_button == Some(MouseButton::Left) {
                    cx.stop_propagation();
                    let (s, v) = at(e.position);
                    let _ = panel_move.update(cx, |this, cx| {
                        change(this, ColorChange::SaturationValue(s, v), cx);
                    });
                } else {
                    d.set(false);
                }
                window.refresh();
            });
            let d = dragging;
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && d.replace(false) {
                    cx.stop_propagation();
                    window.refresh();
                }
            });
        },
    )
    .w(theme::scaled_px(SV))
    .h(theme::scaled_px(SV))
    .rounded(theme::r_8())
    .overflow_hidden()
    .cursor_pointer()
    .into_any_element()
}

fn hue_bar<T: 'static>(
    spectrum: &Spectrum,
    cx: &mut Context<T>,
    change: fn(&mut T, ColorChange, &mut Context<T>),
) -> AnyElement {
    let hue = spectrum.hue;
    let dragging = Rc::clone(&spectrum.hue_drag);
    let panel = cx.entity().downgrade();
    canvas(
        |bounds, _, _| bounds,
        move |_, bounds: Bounds<Pixels>, window, _| {
            let ch = bounds.size.height / HUE_CELLS as f32;
            for y in 0..HUE_CELLS {
                let h = (y as f32 + 0.5) / HUE_CELLS as f32 * 360.;
                let cell = Bounds::new(
                    point(bounds.origin.x, bounds.origin.y + ch * y as f32),
                    size(bounds.size.width, ch + px(0.5)),
                );
                window.paint_quad(gpui::fill(cell, theme::hsv(h, 1., 1.)));
            }
            let y = bounds.origin.y + bounds.size.height * (hue / 360.);
            let marker = Bounds::new(
                point(bounds.origin.x - px(1.), y - px(2.)),
                size(bounds.size.width + px(2.), px(4.)),
            );
            window.paint_quad(
                gpui::fill(marker, theme::overlay())
                    .border_widths(px(1.))
                    .border_color(theme::text()),
            );

            let at = move |pos: Point<Pixels>| {
                ((pos.y - bounds.origin.y) / bounds.size.height).clamp(0., 1.) * 360.
            };
            let (d, panel_down) = (Rc::clone(&dragging), panel.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || e.button != MouseButton::Left
                    || !bounds.contains(&e.position)
                {
                    return;
                }
                cx.stop_propagation();
                d.set(true);
                let hue = at(e.position);
                let _ = panel_down.update(cx, |this, cx| change(this, ColorChange::Hue(hue), cx));
                window.refresh();
            });
            let (d, panel_move) = (Rc::clone(&dragging), panel.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !d.get() {
                    return;
                }
                if e.pressed_button == Some(MouseButton::Left) {
                    cx.stop_propagation();
                    let hue = at(e.position);
                    let _ =
                        panel_move.update(cx, |this, cx| change(this, ColorChange::Hue(hue), cx));
                } else {
                    d.set(false);
                }
                window.refresh();
            });
            let d = dragging;
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && d.replace(false) {
                    cx.stop_propagation();
                    window.refresh();
                }
            });
        },
    )
    .w(theme::scaled_px(HUE))
    .h(theme::scaled_px(SV))
    .rounded(theme::r_8())
    .overflow_hidden()
    .cursor_pointer()
    .into_any_element()
}

fn paint_knob(window: &mut Window, center: Point<Pixels>) {
    let outer = px(12.);
    let inner = px(8.);
    window.paint_quad(
        gpui::fill(
            Bounds::new(
                point(center.x - outer / 2., center.y - outer / 2.),
                size(outer, outer),
            ),
            theme::overlay(),
        )
        .corner_radii(outer / 2.)
        .border_widths(px(1.))
        .border_color(theme::text()),
    );
    window.paint_quad(
        gpui::fill(
            Bounds::new(
                point(center.x - inner / 2., center.y - inner / 2.),
                size(inner, inner),
            ),
            theme::clear(),
        )
        .corner_radii(inner / 2.)
        .border_widths(px(1.))
        .border_color(theme::overlay()),
    );
}

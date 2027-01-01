// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How a cell is to look while a condition holds: one of a few colors, or a style of one's own.

use craft::color_ui::ui::{ColorPickerDialog, ColorPickerResult, ColorPickerTab};
use craft::theme::Srgba;
use craft::ui::runtime::env::Label;
use egui::{Color32, RichText, Ui};
use reports_cells::Look;
use wordcraft_doc::Rgb;
use wordcraft_ui_egui::colors::{
    AutoFace, ColorFieldEmpty, Palette, color_field, more_colors, parse,
};
use wordcraft_ui_egui::theme::semibold;

use crate::looks::COLORS;

pub(super) const CUSTOM: &str = "Custom…";
const BLACK: &str = "000000";

/// A color of a style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Text,
    Fill,
}

/// Whether it is none of those with a button.
pub(super) fn is_custom(look: Look) -> bool {
    COLORS.iter().all(|(_, color)| look != Look::of(*color))
}

/// The buttons for a look. `is_open` is whether one of one's own is being chosen.
pub(super) fn chips(ui: &mut Ui, look: &mut Look, is_open: &mut bool) {
    for (name, color) in COLORS {
        let [r, g, b] = color;
        // White on the color is read in a light and in a dark window.
        let is_on = !*is_open && *look == Look::of(color);
        let ring = if is_on {
            egui::Stroke::new(2., ui.visuals().strong_text_color())
        } else {
            egui::Stroke::NONE
        };
        let chip = egui::Button::new(RichText::new(name).color(Color32::WHITE))
            .fill(Color32::from_rgb(r, g, b))
            .stroke(ring)
            .selected(is_on);
        if ui.add(chip).clicked() {
            *look = Look::of(color);
            *is_open = false;
        }
    }
    let custom = egui::Button::new(CUSTOM).selected(*is_open);
    if ui.add(custom).clicked() {
        *is_open = true;
    }
}

/// What a style of one's own is made of. Returns the color that any other is wanted for.
pub(super) fn custom(ui: &mut Ui, look: &mut Look, palette: &Palette) -> Option<Part> {
    let mut wanted = None;
    let hex = |[r, g, b]: [u8; 3]| Rgb(r, g, b).hex();
    let read = |text: &str| parse(text).map(|Rgb(r, g, b)| [r, g, b]);
    ui.label("Text:");
    let mut color = hex(look.color);
    let black = ColorFieldEmpty::Automatic {
        label: Label::from("Black"),
        value: BLACK,
        face: AutoFace::One(Srgba::rgb(0., 0., 0.)),
    };
    let field = color_field(ui, &Label::from("Text color"), &mut color, &black, palette);
    if field.more_colors {
        wanted = Some(Part::Text);
    }
    look.color = read(&color).unwrap_or(look.color);
    ui.label("Fill:");
    let mut fill = look.fill.map_or_default(hex);
    let none = ColorFieldEmpty::NoColor;
    let field = color_field(ui, &Label::from("Fill color"), &mut fill, &none, palette);
    if field.more_colors {
        wanted = Some(Part::Fill);
    }
    look.fill = read(&fill);
    ui.checkbox(&mut look.bold, "Bold");
    ui.checkbox(&mut look.italic, "Italic");
    ui.checkbox(&mut look.underline, "Underline");
    ui.checkbox(&mut look.strike, "Strikethrough");
    wanted
}

/// The dialog with all colors, for this part of `look`.
pub(super) fn all_colors(look: &Look, part: Part) -> ColorPickerDialog {
    let now = match part {
        Part::Text => Some(look.color),
        Part::Fill => look.fill,
    };
    let now = now.map(|[r, g, b]| Rgb(r, g, b));
    more_colors(now, "slide.condition".into(), ColorPickerTab::Standard)
}

/// Gives a part of `look` the color that was chosen there.
pub(super) fn picked(look: &mut Look, part: Part, result: &ColorPickerResult) -> [u8; 3] {
    let color = result.picked.color.to_rgb_array().map(|share| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it is from 0 to 255 then"
        )]
        let share = (share * 255.).round().clamp(0., 255.) as u8;
        share
    });
    match part {
        Part::Text => look.color = color,
        Part::Fill => look.fill = Some(color),
    }
    color
}

/// Shows `text` as it looks on the page, which is white.
pub(super) fn preview(ui: &mut Ui, text: String, look: Option<Look>) {
    let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    let size = ui.text_style_height(&egui::TextStyle::Body).min(14.);
    let mut out = RichText::new(text).size(size);
    if look.is_some_and(|look| look.bold) {
        out = out.font(semibold(size));
    }
    if look.is_some_and(|look| look.italic) {
        out = out.italics();
    }
    if look.is_some_and(|look| look.underline) {
        out = out.underline();
    }
    if look.is_some_and(|look| look.strike) {
        out = out.strikethrough();
    }
    let out = out.color(color(look.map_or([0; 3], |look| look.color)));
    let fill = look.and_then(|look| look.fill);
    egui::Frame::new()
        .fill(fill.map_or(Color32::WHITE, color))
        .corner_radius(2)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| ui.label(out));
}

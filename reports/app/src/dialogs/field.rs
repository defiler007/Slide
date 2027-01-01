// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The field that a formula is typed in: cells of checklists, cells of the report and tags have a
//! color of their own there, and clicks elsewhere put something where its caret is.

use std::ops::Range;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::text_edit::TextEditState;
use egui::{Color32, Context, FontId, Id, Response, TextEdit, TextStyle, Ui};
use reports_cells::Named;

/// What a part of a formula is about, by which it gets its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stands {
    Checklist,
    Report,
    Tag,
}

impl From<&Named> for Stands {
    fn from(names: &Named) -> Self {
        match names {
            Named::Checklist(_) => Self::Checklist,
            Named::Report(_) => Self::Report,
            Named::Tag(..) => Self::Tag,
        }
    }
}

impl Stands {
    /// Read well on the window, light or dark.
    pub(super) const fn color(self, is_dark: bool) -> Color32 {
        match (self, is_dark) {
            (Self::Checklist, false) => Color32::from_rgb(20, 88, 184),
            (Self::Checklist, true) => Color32::from_rgb(125, 180, 255),
            (Self::Report, false) => Color32::from_rgb(142, 45, 150),
            (Self::Report, true) => Color32::from_rgb(222, 155, 240),
            (Self::Tag, false) => Color32::from_rgb(20, 110, 60),
            (Self::Tag, true) => Color32::from_rgb(120, 210, 150),
        }
    }
}

/// The first and the last character of what is selected in a field, or where its caret is.
pub(super) fn marked(ctx: &Context, field: Id, text: &str) -> (usize, usize) {
    let count = text.chars().count();
    let state = TextEdit::load_state(ctx, field).unwrap_or_default();
    state.cursor.char_range().map_or((count, count), |range| {
        let ends = [range.primary.index, range.secondary.index].map(usize::from);
        let ends = ends.map(|end| end.min(count));
        (ends[0].min(ends[1]), ends[0].max(ends[1]))
    })
}

/// Forgets where the caret was in the fields of the window before, and what was typed there: it
/// would count in the same field of the next one, and could be brought back with Undo.
pub(super) fn begin_anew(ctx: &Context) {
    ctx.data_mut(egui::util::IdTypeMap::remove_by_type::<TextEditState>);
}

/// Puts the caret of a field behind this many characters.
pub(super) fn set_caret(ctx: &Context, field: Id, at: usize) {
    let mut state = TextEdit::load_state(ctx, field).unwrap_or_default();
    let range = CCursorRange::one(CCursor::new(at));
    state.cursor.set_char_range(Some(range));
    state.store(ctx, field);
}

/// Selects all in a field.
pub(super) fn select_all(ctx: &Context, field: Id, text: &str) {
    let mut state = TextEdit::load_state(ctx, field).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(all));
    state.store(ctx, field);
}

/// The text with `new` in place of some of its characters.
pub(super) fn put_over(text: &str, at: Range<usize>, new: &str) -> String {
    let head: String = text.chars().take(at.start).collect();
    let tail: String = text.chars().skip(at.end).collect();
    format!("{head}{new}{tail}")
}

/// The formula with colors. `parts` are those of `was`, which it may no longer be: they are worked
/// out after it was typed.
fn colored(
    text: &str,
    (was, parts): (&str, &[(Range<usize>, Stands)]),
    font: &FontId,
    plain: Color32,
    is_dark: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut from = 0;
    for (at, stands) in parts {
        if at.start < from || text.get(at.clone()) != was.get(at.clone()) {
            continue;
        }
        let of = |color| TextFormat::simple(font.clone(), color);
        job.append(&text[from..at.start], 0., of(plain));
        job.append(&text[at.clone()], 0., of(stands.color(is_dark)));
        from = at.end;
    }
    if from < text.len() || text.is_empty() {
        job.append(&text[from..], 0., TextFormat::simple(font.clone(), plain));
    }
    job
}

/// Shows the field.
pub(super) fn show(
    ui: &mut Ui,
    id: Id,
    text: &mut String,
    parts: (&str, &[(Range<usize>, Stands)]),
) -> Response {
    let font = TextStyle::Monospace.resolve(ui.style());
    let look = ui.visuals();
    let (plain, is_dark) = (look.text_color(), look.dark_mode);
    let under = look.widgets.inactive.bg_fill;
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
        let mut job = colored(text.as_str(), parts, &font, plain, is_dark);
        job.wrap.max_width = f32::INFINITY;
        job.break_on_newline = false;
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let edit = TextEdit::singleline(text)
        .id(id)
        .desired_width(f32::INFINITY)
        .background_color(under)
        .layouter(&mut layouter);
    ui.add(edit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_goes_over_what_is_chosen_by_characters() {
        assert_eq!(put_over("=Ω+1", 1..2, "R1"), "=R1+1");
        assert_eq!(put_over("=SUM()", 5..5, "R1"), "=SUM(R1)");
        assert_eq!(put_over("", 0..0, "="), "=");
    }

    #[test]
    fn each_part_has_its_color_also_while_it_is_typed() {
        let font = FontId::monospace(12.);
        let was = "=R1+LOA!B1";
        let parts = [(1..3, Stands::Report), (4..10, Stands::Checklist)];
        let look = |text: &str| {
            let job = colored(text, (was, &parts), &font, Color32::BLACK, false);
            assert_eq!(job.text, text);
            let sections = job.sections.iter().map(|section| section.format.color);
            sections.collect::<Vec<_>>()
        };
        let [cell, own] = [Stands::Checklist, Stands::Report].map(|stands| stands.color(false));
        let plain = Color32::BLACK;
        assert_eq!(look(was), [plain, own, plain, cell]);
        assert_eq!(look("=R1+LOA!B1*2"), [plain, own, plain, cell, plain]);
        // The rest is not where it was.
        assert_eq!(look("=R1*2+LOA!B1"), [plain, own, plain]);
        assert_eq!(look("Ω"), [plain]);
    }

    #[test]
    fn the_colors_are_read_on_light_and_on_dark() {
        let light = |color: Color32| {
            let part = |of: u8| {
                let of = f32::from(of) / 255.;
                if of <= 0.040_45 {
                    of / 12.92
                } else {
                    ((of + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(color.r()) + 0.7152 * part(color.g()) + 0.0722 * part(color.b())
        };
        for stands in [Stands::Checklist, Stands::Report, Stands::Tag] {
            let on_white = 1.05 / (light(stands.color(false)) + 0.05);
            let gray = light(Color32::from_gray(60)) + 0.05;
            let on_dark = (light(stands.color(true)) + 0.05) / gray;
            assert!(on_white > 4.5 && on_dark > 4.5, "{on_white} {on_dark}");
        }
    }
}

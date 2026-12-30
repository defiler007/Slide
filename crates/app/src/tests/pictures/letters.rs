// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The text of the pictures: no font of the machine is in it, so it is the same everywhere.
//!
//! Letters are as wide as Segoe UI's, so lines break and are cut off about where they are on a
//! real screen, in every language. English is drawn with the letters of an 8 × 8 screen font (in
//! the public domain, by Daniel Hepper), so a picture can be read; others are drawn as boxes.

use std::borrow::Cow;

use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, FontWeight, GlyphId, LineLayout,
    Pixels, PlatformTextSystem, RenderGlyphParams, Result, ShapedGlyph, ShapedRun, Size,
    TextRenderingMode, point, px, size,
};

const REGULAR: FontId = FontId(1);
const BOLD: FontId = FontId(2);

/// Widths in hundredths of the font size, from the character that begins each run.
const WIDTHS: [(u32, &[u8]); 4] = [
    (
        0x20,
        &[
            27, 28, 39, 59, 54, 82, 80, 23, 30, 30, 42, 68, 22, 40, 22, 39, 54, 54, 54, 54, 54, 54,
            54, 54, 54, 54, 22, 22, 68, 68, 68, 45, 96, 65, 57, 62, 70, 51, 49, 69, 71, 27, 36, 58,
            47, 90, 75, 75, 56, 75, 60, 53, 52, 69, 62, 93, 59, 55, 57, 30, 38, 30, 68, 42, 27, 51,
            59, 46, 59, 52, 31, 59, 57, 24, 24, 50, 24, 86, 57, 59, 59, 59, 35, 42, 34, 57, 48, 72,
            46, 48, 45, 30, 24, 30, 68,
        ],
    ),
    (
        0xA0,
        &[
            27, 28, 54, 54, 56, 54, 24, 45, 41, 89, 39, 51, 68, 40, 89, 42, 38, 68, 37, 37, 28, 58,
            46, 22, 21, 35, 43, 51, 91, 93, 95, 45, 65, 65, 65, 65, 65, 65, 86, 62, 51, 51, 51, 51,
            27, 27, 27, 27, 70, 75, 75, 75, 75, 75, 75, 68, 75, 69, 69, 69, 69, 55, 56, 54, 51, 51,
            51, 51, 51, 51, 83, 46, 52, 52, 52, 52, 24, 24, 24, 24, 56, 57, 59, 59, 59, 59, 59, 68,
            59, 57, 57, 57, 57, 48, 59, 48, 65, 51, 65, 51, 65, 51, 62, 46, 62, 46, 62, 46, 62, 46,
            70, 67, 70, 59, 51, 52, 51, 52, 51, 52, 51, 52, 51, 52, 69, 59, 69, 59, 69, 59, 69, 59,
            71, 57, 71, 57, 27, 24, 27, 24, 27, 24, 27, 24, 27, 24, 62, 50, 36, 24, 58, 50, 50, 47,
            24, 47, 24, 47, 31, 47, 31, 47, 27, 75, 57, 75, 57, 75, 57, 61, 75, 57, 75, 59, 75, 59,
            75, 59, 93, 93, 60, 35, 60, 35, 60, 35, 53, 42, 53, 42, 53, 42, 53, 42, 52, 34, 52, 44,
            52, 34, 69, 57, 69, 57, 69, 57, 69, 57, 69, 57, 69, 57, 93, 72, 55, 48, 55, 57, 45, 57,
            45, 57, 45, 24,
        ],
    ),
    (
        0x370,
        &[
            52, 40, 56, 53, 23, 23, 75, 58, 60, 60, 59, 48, 46, 48, 22, 36, 60, 60, 60, 60, 27, 27,
            65, 22, 57, 77, 38, 60, 80, 60, 67, 83, 27, 65, 57, 47, 64, 51, 57, 71, 75, 27, 58, 63,
            90, 75, 51, 75, 71, 56, 60, 52, 52, 55, 75, 59, 78, 75, 27, 55, 61, 44, 58, 27, 55, 61,
            55, 52, 58, 44, 44, 58, 59, 27, 52, 50, 58, 53, 44, 59, 63, 59, 46, 57, 49, 55, 70, 54,
            75, 81, 27, 55, 59, 55, 81, 58, 55, 59, 56, 68, 56, 64, 80, 57, 70, 59, 58, 46, 50, 45,
            60, 50, 61, 49, 89, 86, 60, 51, 64, 53, 61, 46, 60, 49, 66, 59, 56, 41, 57, 58, 46, 24,
            75, 47, 47, 56, 59, 53, 82, 70, 59, 62, 62, 62,
        ],
    ),
    (
        0x400,
        &[
            51, 51, 70, 47, 62, 53, 27, 27, 36, 98, 98, 72, 58, 75, 57, 71, 65, 57, 57, 47, 69, 51,
            87, 54, 75, 75, 58, 67, 90, 71, 75, 71, 56, 62, 52, 57, 73, 59, 74, 66, 95, 98, 71, 78,
            58, 62, 102, 59, 51, 58, 53, 38, 55, 52, 75, 45, 58, 58, 50, 53, 70, 58, 59, 58, 59,
            46, 41, 48, 69, 46, 60, 56, 80, 82, 59, 71, 50, 46, 81, 50, 52, 52, 58, 38, 46, 42, 24,
            24, 24, 79, 81, 57, 50, 58, 48, 58,
        ],
    ),
];

/// The letters from the space to `~`, a byte for each of eight rows, the left column in its lowest
/// bit.
const LETTERS: [u64; 95] = [
    0x0000_0000_0000_0000,
    0x183C_3C18_1800_1800,
    0x3636_0000_0000_0000,
    0x3636_7F36_7F36_3600,
    0x0C3E_031E_301F_0C00,
    0x0063_3318_0C66_6300,
    0x1C36_1C6E_3B33_6E00,
    0x0606_0300_0000_0000,
    0x180C_0606_060C_1800,
    0x060C_1818_180C_0600,
    0x0066_3CFF_3C66_0000,
    0x000C_0C3F_0C0C_0000,
    0x0000_0000_000C_0C06,
    0x0000_003F_0000_0000,
    0x0000_0000_000C_0C00,
    0x6030_180C_0603_0100,
    0x3E63_737B_6F67_3E00,
    0x0C0E_0C0C_0C0C_3F00,
    0x1E33_301C_0633_3F00,
    0x1E33_301C_3033_1E00,
    0x383C_3633_7F30_7800,
    0x3F03_1F30_3033_1E00,
    0x1C06_031F_3333_1E00,
    0x3F33_3018_0C0C_0C00,
    0x1E33_331E_3333_1E00,
    0x1E33_333E_3018_0E00,
    0x000C_0C00_000C_0C00,
    0x000C_0C00_000C_0C06,
    0x180C_0603_060C_1800,
    0x0000_3F00_003F_0000,
    0x060C_1830_180C_0600,
    0x1E33_3018_0C00_0C00,
    0x3E63_7B7B_7B03_1E00,
    0x0C1E_3333_3F33_3300,
    0x3F66_663E_6666_3F00,
    0x3C66_0303_0366_3C00,
    0x1F36_6666_6636_1F00,
    0x7F46_161E_1646_7F00,
    0x7F46_161E_1606_0F00,
    0x3C66_0303_7366_7C00,
    0x3333_333F_3333_3300,
    0x1E0C_0C0C_0C0C_1E00,
    0x7830_3030_3333_1E00,
    0x6766_361E_3666_6700,
    0x0F06_0606_4666_7F00,
    0x6377_7F7F_6B63_6300,
    0x6367_6F7B_7363_6300,
    0x1C36_6363_6336_1C00,
    0x3F66_663E_0606_0F00,
    0x1E33_3333_3B1E_3800,
    0x3F66_663E_3666_6700,
    0x1E33_070E_3833_1E00,
    0x3F2D_0C0C_0C0C_1E00,
    0x3333_3333_3333_3F00,
    0x3333_3333_331E_0C00,
    0x6363_636B_7F77_6300,
    0x6363_361C_1C36_6300,
    0x3333_331E_0C0C_1E00,
    0x7F63_3118_4C66_7F00,
    0x1E06_0606_0606_1E00,
    0x0306_0C18_3060_4000,
    0x1E18_1818_1818_1E00,
    0x081C_3663_0000_0000,
    0x0000_0000_0000_00FF,
    0x0C0C_1800_0000_0000,
    0x0000_1E30_3E33_6E00,
    0x0706_063E_6666_3B00,
    0x0000_1E33_0333_1E00,
    0x3830_303E_3333_6E00,
    0x0000_1E33_3F03_1E00,
    0x1C36_060F_0606_0F00,
    0x0000_6E33_333E_301F,
    0x0706_366E_6666_6700,
    0x0C00_0E0C_0C0C_1E00,
    0x3000_3030_3033_331E,
    0x0706_6636_1E36_6700,
    0x0E0C_0C0C_0C0C_1E00,
    0x0000_337F_7F6B_6300,
    0x0000_1F33_3333_3300,
    0x0000_1E33_3333_1E00,
    0x0000_3B66_663E_060F,
    0x0000_6E33_333E_3078,
    0x0000_3B6E_6606_0F00,
    0x0000_3E03_1E30_1F00,
    0x080C_3E0C_0C2C_1800,
    0x0000_3333_3333_6E00,
    0x0000_3333_331E_0C00,
    0x0000_636B_7F7F_3600,
    0x0000_6336_1C36_6300,
    0x0000_3333_333E_301F,
    0x0000_3F19_0C26_3F00,
    0x380C_0C07_0C0C_3800,
    0x1818_1800_1818_1800,
    0x070C_0C38_0C0C_0700,
    0x6E3B_0000_0000_0000,
];

/// How far above the baseline the letters go, and below it, in parts of the font size.
const ABOVE: f32 = 0.72;
const BELOW: f32 = 0.2;

/// How wide `c` is, in parts of the font size.
fn width(c: char, font: FontId) -> f32 {
    let code = u32::from(c);
    let known = WIDTHS.iter().find_map(|(first, widths)| {
        let at = code.checked_sub(*first)? as usize;
        widths.get(at).map(|width| f32::from(*width) / 100.)
    });
    let width = known.unwrap_or(match code {
        // Marks above, below or on the letter before them, and what picks a look of an emoji.
        0x300..=0x36F | 0xE31 | 0xE34..=0xE3A | 0xE47..=0xE4E | 0x200B..=0x200D | 0xFE0F => 0.,
        0x1E00..=0x1FFF => 0.55,
        0xE00..=0xE7F => 0.5,
        // Chinese, Japanese and Korean.
        0x2E80..=0xD7FF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF => 1.,
        0x1F000.. => 1.2,
        _ => 0.6,
    });
    if font == BOLD { width * 1.04 } else { width }
}

/// The columns of an English letter that something is drawn in: the first, and how many.
fn columns(rows: [u8; 8]) -> (u32, u32) {
    let all = rows.iter().fold(0, |all, row| all | row);
    (
        all.trailing_zeros(),
        8 - all.leading_zeros() - all.trailing_zeros(),
    )
}

/// Whether `c` is drawn at this place, in parts of its width and of the font size below its top.
fn drawn(c: char, x: f32, y: f32) -> bool {
    if !(0.0..1.).contains(&x) || y < 0. {
        return false;
    }
    let letter = u32::from(c)
        .checked_sub(0x20)
        .and_then(|at| LETTERS.get(at as usize));
    if let Some(letter) = letter {
        let rows = letter.to_be_bytes();
        // Seven rows stand on the baseline; the eighth is under it, twice as high.
        let row = (y / ABOVE * 7.) as usize;
        let row = if row >= 7 { 7 } else { row };
        let (first, count) = columns(rows);
        let column = first + (x * count as f32) as u32;
        return y < ABOVE + BELOW && (rows[row] >> column.min(7)) & 1 == 1;
    }
    // A box with a hole, as high as the letter.
    let top = if c.is_lowercase() { ABOVE - 0.5 } else { 0. };
    let edge = |at: f32, from: f32, to: f32, thick: f32| at < from + thick || at > to - thick;
    (top..ABOVE).contains(&y) && (edge(x, 0., 1., 0.2) || edge(y, top, ABOVE, 0.09))
}

/// The letters of the pictures, for a test's windows.
pub(super) struct Letters;

fn letter_of(glyph: GlyphId) -> char {
    char::from_u32(glyph.0).unwrap_or('?')
}

impl PlatformTextSystem for Letters {
    fn add_fonts(&self, _: Vec<Cow<'static, [u8]>>) -> Result<()> {
        Ok(())
    }

    fn all_font_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn font_id(&self, font: &Font) -> Result<FontId> {
        let bold = font.weight.0 >= FontWeight::MEDIUM.0;
        Ok(if bold { BOLD } else { REGULAR })
    }

    fn font_metrics(&self, _: FontId) -> FontMetrics {
        FontMetrics {
            units_per_em: 100,
            ascent: 108.,
            descent: -25.,
            line_gap: 0.,
            underline_position: -9.,
            underline_thickness: 6.,
            cap_height: 70.,
            x_height: 50.,
            bounding_box: Bounds::new(point(0., -25.), size(120., 133.)),
        }
    }

    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> Result<Bounds<f32>> {
        let wide = width(letter_of(glyph), font) * 100.;
        Ok(Bounds::new(point(0., 0.), size(wide, 70.)))
    }

    fn advance(&self, font: FontId, glyph: GlyphId) -> Result<Size<f32>> {
        Ok(size(width(letter_of(glyph), font) * 100., 0.))
    }

    fn glyph_for_char(&self, _: FontId, c: char) -> Option<GlyphId> {
        Some(GlyphId(u32::from(c)))
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let c = letter_of(params.glyph_id);
        let em = f32::from(params.font_size) * params.scale_factor;
        let wide = width(c, params.font_id) * em;
        if c.is_whitespace() || c.is_control() || wide <= 0. {
            return Ok(Bounds::default());
        }
        let (top, bottom) = ((ABOVE * em).ceil() as i32, (BELOW * em).ceil() as i32);
        Ok(Bounds::new(
            point(DevicePixels(0), DevicePixels(-top)),
            // One more, for where between two pixels it begins.
            size(
                DevicePixels(wide.ceil() as i32 + 1),
                DevicePixels(top + bottom),
            ),
        ))
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        const PARTS: i32 = 4;
        let c = letter_of(params.glyph_id);
        let em = f32::from(params.font_size) * params.scale_factor;
        let gap = 0.1 * em;
        let wide = width(c, params.font_id).mul_add(em, -gap).max(1.);
        let from = f32::from(params.subpixel_variant.x) / 4. + gap / 2.;
        let part = |at: i32, part: i32| at as f32 + (part as f32 + 0.5) / PARTS as f32;
        let mut alpha = Vec::new();
        for y in 0..bounds.size.height.0 {
            for x in 0..bounds.size.width.0 {
                let hit = (0..PARTS * PARTS).filter(|at| {
                    let below = part(bounds.origin.y.0 + y, at / PARTS) / em + ABOVE;
                    drawn(c, (part(x, at % PARTS) - from) / wide, below)
                });
                alpha.push((hit.count() * 255 / (PARTS * PARTS) as usize) as u8);
            }
        }
        Ok((bounds.size, alpha))
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut at = px(0.);
        let mut shaped = Vec::new();
        let mut from = 0;
        for run in runs {
            let to = (from + run.len).min(text.len());
            let mut glyphs = Vec::new();
            for (ix, c) in text[from..to].char_indices() {
                glyphs.push(ShapedGlyph {
                    id: GlyphId(u32::from(c)),
                    position: point(at, px(0.)),
                    index: from + ix,
                    is_emoji: false,
                });
                at += font_size * width(c, run.font_id);
            }
            if !glyphs.is_empty() {
                shaped.push(ShapedRun {
                    font_id: run.font_id,
                    glyphs,
                });
            }
            from = to;
        }
        LineLayout {
            font_size,
            width: at,
            ascent: font_size * 1.08,
            descent: font_size * 0.25,
            runs: shaped,
            len: text.len(),
        }
    }

    fn recommended_rendering_mode(&self, _: FontId, _: Pixels) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}

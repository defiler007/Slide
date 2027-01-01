// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Draws what a test's window painted, without a graphics card: the boxes, edges, shadows, icons
//! and letters GPUI hands its renderers, in the order it does.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AtlasKey, AtlasTextureId, AtlasTile, Background, Bounds, Corners, DevicePixels, Hsla,
    PlatformAtlas, PlatformHeadlessRenderer, PrimitiveBatch, Quad, Result, Rgba, ScaledPixels,
    Scene, Shadow, SharedString, Size, TileId, TransformationMatrix, point,
};
use image::RgbaImage;
use parking_lot::Mutex;

use super::Area;

/// A part of what a window painted.
#[derive(Clone, Debug)]
pub(in crate::tests) enum What {
    /// The shape that throws a shadow.
    Shadow,
    /// A box: how far what is behind it is hidden (1: wholly), and whether its corners are round.
    Fill {
        hides: f32,
        round: bool,
    },
    /// The edge of a box that is not filled.
    Edge {
        round: bool,
    },
    Letter(char),
    /// An icon, by its file.
    Icon(SharedString),
    Picture,
    Line,
    Drawing,
}

#[derive(Clone, Debug)]
pub(in crate::tests) struct Painted {
    pub(in crate::tests) what: What,
    /// All of it, and what is left of it in what it scrolls or is cut off in.
    pub(in crate::tests) whole: Area,
    pub(in crate::tests) seen: Area,
}

/// A letter or an icon, with its color on what is behind it.
#[derive(Clone, Debug)]
pub(in crate::tests) struct Ink {
    pub(in crate::tests) what: What,
    pub(in crate::tests) whole: Area,
    pub(in crate::tests) color: [f32; 3],
    pub(in crate::tests) behind: [f32; 3],
}

/// What the windows of a test paint, for the test to look at.
#[derive(Default)]
pub(super) struct Seen {
    /// What of the window to draw; nothing when only [`Self::painted`] is wanted.
    pub(super) clip: Option<Area>,
    /// In the order it was painted.
    pub(super) painted: Vec<Painted>,
    /// The letters and icons in the part that is drawn.
    pub(super) inks: Vec<Ink>,
}

pub(super) struct Painter {
    pub(super) seen: Arc<Mutex<Seen>>,
    tiles: Arc<Tiles>,
}

impl Painter {
    pub(super) fn new(seen: Arc<Mutex<Seen>>) -> Self {
        Self {
            seen,
            tiles: Arc::default(),
        }
    }
}

struct Tile {
    key: AtlasKey,
    wide: usize,
    high: usize,
    bytes: Vec<u8>,
}

/// The icons and letters that were painted so far.
#[derive(Default)]
struct Tiles {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    at: HashMap<AtlasKey, AtlasTile>,
    tiles: HashMap<u32, Arc<Tile>>,
    next: u32,
}

impl Tiles {
    fn tile(&self, id: AtlasTextureId) -> Option<Arc<Tile>> {
        self.held.lock().tiles.get(&id.index).cloned()
    }
}

impl PlatformAtlas for Tiles {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        if let Some(tile) = self.held.lock().at.get(&key) {
            return Ok(Some(*tile));
        }
        let Some((dimensions, bytes)) = build()? else {
            return Ok(None);
        };
        let mut held = self.held.lock();
        held.next += 1;
        let index = held.next;
        let tile = AtlasTile {
            texture_id: AtlasTextureId {
                index,
                kind: key.texture_kind(),
            },
            tile_id: TileId(index),
            padding: 0,
            bounds: Bounds::new(point(DevicePixels(0), DevicePixels(0)), dimensions),
        };
        let kept = Tile {
            key: key.clone(),
            wide: dimensions.width.0.max(0) as usize,
            high: dimensions.height.0.max(0) as usize,
            bytes: bytes.into_owned(),
        };
        held.tiles.insert(index, Arc::new(kept));
        held.at.insert(key, tile);
        drop(held);
        Ok(Some(tile))
    }

    fn remove(&self, key: &AtlasKey) {
        self.remove_where(&mut |held| held == key);
    }

    fn remove_where(&self, gone: &mut dyn FnMut(&AtlasKey) -> bool) {
        let mut held = self.held.lock();
        let Held { at, tiles, .. } = &mut *held;
        at.retain(|key, tile| {
            let stays = !gone(key);
            if !stays {
                tiles.remove(&tile.texture_id.index);
            }
            stays
        });
        drop(held);
    }

    fn texture_bytes(&self, id: AtlasTextureId) -> usize {
        self.tile(id).map_or(0, |tile| tile.bytes.len())
    }
}

impl PlatformHeadlessRenderer for Painter {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        window: Size<DevicePixels>,
    ) -> Result<RgbaImage> {
        let mut seen = self.seen.lock();
        let window = Area::new(0., 0., window.width.0 as f32, window.height.0 as f32);
        let clip = seen
            .clip
            .map_or_else(Area::default, |clip| clip.and(window).whole());
        let mut canvas = Canvas::new(clip);
        seen.painted.clear();
        seen.inks.clear();
        let Seen { painted, inks, .. } = &mut *seen;
        for batch in scene.batches() {
            self.batch(scene, batch, &mut canvas, (&mut *painted, &mut *inks));
        }
        drop(seen);
        Ok(canvas.image)
    }

    fn render_scene(&mut self, _: &Scene, _: Size<DevicePixels>) -> Result<()> {
        Ok(())
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        Arc::clone(&self.tiles) as Arc<dyn PlatformAtlas>
    }
}

impl Painter {
    fn batch(
        &self,
        scene: &Scene,
        batch: PrimitiveBatch,
        canvas: &mut Canvas,
        (painted, inks): (&mut Vec<Painted>, &mut Vec<Ink>),
    ) {
        let note = |painted: &mut Vec<Painted>, what, whole: Area, mask: Area| {
            let seen = whole.and(mask);
            painted.push(Painted { what, whole, seen });
        };
        match batch {
            PrimitiveBatch::Shadows(range) => {
                for shadow in &scene.shadows[range] {
                    let mask = Area::of(shadow.content_mask.bounds);
                    if !shadow.inset.as_bool() && shadow.color.a > 0. {
                        note(painted, What::Shadow, Area::of(shadow.shape_bounds), mask);
                    }
                    canvas.shadow(shadow, mask);
                }
            }
            PrimitiveBatch::Quads(range) => {
                let from = painted.len();
                for quad in &scene.quads[range] {
                    let mask = Area::of(quad.content_mask.bounds);
                    let round = quad.corner_radii.top_left.0 > 0.;
                    let hides = quad.background.as_solid().map_or(0.5, |color| color.a);
                    let widths = quad.border_widths;
                    let edged = quad.border_color.a > 0.
                        && [widths.left, widths.right, widths.top, widths.bottom]
                            .iter()
                            .any(|width| width.0 > 0.);
                    let part = if hides > 0. {
                        What::Fill { hides, round }
                    } else {
                        What::Edge { round }
                    };
                    if hides > 0. || edged {
                        note_quad(painted, from, part, Area::of(quad.bounds), mask);
                    }
                    canvas.quad(quad, mask);
                }
            }
            PrimitiveBatch::Underlines(range) => {
                for line in &scene.underlines[range] {
                    let mask = Area::of(line.content_mask.bounds);
                    let mut area = Area::of(line.bounds);
                    area.bottom = area.bottom.min(area.top + line.thickness.0.max(1.));
                    note(painted, What::Line, area, mask);
                    canvas.fill(area.and(mask), Rgba::from(line.color), |_, _| 1.);
                }
            }
            PrimitiveBatch::Paths(range) => {
                let mut paths = gpui::PathBuffers::default();
                paths.fill(&scene.paths[range]);
                for path in &paths.paints {
                    // Where it is, not what it looks like.
                    let (area, mask) = (Area::of(path.bounds), Area::of(path.content_mask.bounds));
                    note(painted, What::Drawing, area, mask);
                    let mut color = flat(&path.color);
                    color.a *= 0.5;
                    canvas.fill(area.and(mask), color, |_, _| 1.);
                }
            }
            PrimitiveBatch::MonochromeSprites { range, .. } => {
                for sprite in &scene.monochrome_sprites[range] {
                    let Some(tile) = self.tiles.tile(sprite.tile.texture_id) else {
                        continue;
                    };
                    let mask = Area::of(sprite.content_mask.bounds);
                    let what = match &tile.key {
                        AtlasKey::Glyph(glyph) => {
                            What::Letter(char::from_u32(glyph.glyph_id.0).unwrap_or('?'))
                        }
                        AtlasKey::Svg(icon) => What::Icon(icon.path.clone()),
                        AtlasKey::Image(_) => What::Picture,
                    };
                    let area = Area::of(sprite.bounds);
                    let color = Rgba::from(sprite.color);
                    inks.extend(canvas.ink(what.clone(), area, mask, color));
                    note(painted, what, area, mask);
                    canvas.sprite(area, mask, &sprite.transformation, |x, y| {
                        let alpha = tile.sample(x, y, 1)[0];
                        [color.r, color.g, color.b, color.a * alpha]
                    });
                }
            }
            PrimitiveBatch::PolychromeSprites { range, .. } => {
                for sprite in &scene.polychrome_sprites[range] {
                    let Some(tile) = self.tiles.tile(sprite.tile.texture_id) else {
                        continue;
                    };
                    let (area, mask) = (
                        Area::of(sprite.bounds),
                        Area::of(sprite.content_mask.bounds),
                    );
                    note(painted, What::Picture, area, mask);
                    canvas.sprite(area, mask, &TransformationMatrix::unit(), |x, y| {
                        let [b, g, r, a] = tile.sample(x, y, 4);
                        [r, g, b, a * sprite.opacity]
                    });
                }
            }
            // No letters for each of a screen's three colors here, no videos and no web pages.
            PrimitiveBatch::SubpixelSprites { .. }
            | PrimitiveBatch::Surfaces(_)
            | PrimitiveBatch::NativeViews(_) => {}
        }
    }
}

/// Takes note of a box. GPUI hands over one with an edge or round corners in pieces: its middle,
/// and strips around that. They are put together again, from `from` on.
fn note_quad(painted: &mut Vec<Painted>, from: usize, what: What, whole: Area, mask: Area) {
    let seen = whole.and(mask);
    let piece = painted[from..].iter_mut().find(|part| part.whole == whole);
    let Some(piece) = piece else {
        painted.push(Painted { what, whole, seen });
        return;
    };
    piece.seen = piece.seen.with(seen);
    let is_round = |what: &What| {
        matches!(
            what,
            What::Fill { round: true, .. } | What::Edge { round: true }
        )
    };
    let round = is_round(&piece.what) || is_round(&what);
    let hides = |what: &What| match what {
        What::Fill { hides, .. } => *hides,
        _ => 0.,
    };
    let hides = hides(&piece.what).max(hides(&what));
    piece.what = if hides > 0. {
        What::Fill { hides, round }
    } else {
        What::Edge { round }
    };
}

impl Tile {
    /// The color at this place, in parts of its size, of a tile with `bytes` for each pixel.
    fn sample(&self, x: f32, y: f32, bytes: usize) -> [f32; 4] {
        let column = ((x * self.wide as f32) as usize).min(self.wide.saturating_sub(1));
        let row = ((y * self.high as f32) as usize).min(self.high.saturating_sub(1));
        let from = (row * self.wide + column) * bytes;
        let mut color = [0.; 4];
        for (part, at) in color.iter_mut().zip(from..from + bytes) {
            *part = self
                .bytes
                .get(at)
                .map_or(0., |byte| f32::from(*byte) / 255.);
        }
        color
    }
}

/// The one color of a background; a gray for one with several.
fn flat(background: &Background) -> Rgba {
    let gray = Hsla {
        h: 0.,
        s: 0.,
        l: 0.5,
        a: 0.5,
    };
    Rgba::from(background.as_solid().unwrap_or(gray))
}

/// How far `x`, `y` is outside of a box with round corners; below 0 inside.
fn outside(x: f32, y: f32, area: Area, radii: [f32; 4]) -> f32 {
    let (middle_x, middle_y) = area.middle();
    let (x, y) = (x - middle_x, y - middle_y);
    let radius = match (x < 0., y < 0.) {
        (true, true) => radii[0],
        (false, true) => radii[1],
        (false, false) => radii[2],
        (true, false) => radii[3],
    };
    let beyond_x = x.abs() - area.wide() / 2. + radius;
    let beyond_y = y.abs() - area.high() / 2. + radius;
    beyond_x.max(0.).hypot(beyond_y.max(0.)) + beyond_x.max(beyond_y).min(0.) - radius
}

fn covers(outside: f32) -> f32 {
    (0.5 - outside).clamp(0., 1.)
}

fn radii(corners: Corners<ScaledPixels>) -> [f32; 4] {
    [
        corners.top_left.0,
        corners.top_right.0,
        corners.bottom_right.0,
        corners.bottom_left.0,
    ]
}

/// The error function, as closely as a picture needs it.
fn erf(x: f32) -> f32 {
    let t = 1. / 0.3275911_f32.mul_add(x.abs(), 1.);
    let sum = [
        1.061_405_4,
        -1.453_152_1,
        1.421_413_8,
        -0.284_496_72,
        0.254_829_6,
    ]
    .into_iter()
    .fold(0., |sum: f32, part| sum.mul_add(t, part));
    (sum * t).mul_add(-(-x * x).exp(), 1.).copysign(x)
}

struct Canvas {
    /// The part of the window that is drawn.
    clip: Area,
    image: RgbaImage,
}

impl Canvas {
    fn new(clip: Area) -> Self {
        Self {
            clip,
            image: RgbaImage::new(clip.wide() as u32, clip.high() as u32),
        }
    }

    /// A letter or an icon that is about to be drawn; `None` outside of what is drawn.
    fn ink(&self, what: What, whole: Area, mask: Area, color: Rgba) -> Option<Ink> {
        let behind = self.most(whole.and(mask))?;
        let parts = [color.r, color.g, color.b];
        Some(Ink {
            what,
            whole,
            color: std::array::from_fn(|ix| (parts[ix] - behind[ix]).mul_add(color.a, behind[ix])),
            behind,
        })
    }

    /// The color that most of `area` has now; `None` outside of what is drawn.
    fn most(&self, area: Area) -> Option<[f32; 3]> {
        let area = area.and(self.clip).whole();
        let mut counts: HashMap<[u8; 4], usize> = HashMap::new();
        for y in area.top as u32..area.bottom as u32 {
            for x in area.left as u32..area.right as u32 {
                let at = (x - self.clip.left as u32, y - self.clip.top as u32);
                if let Some(pixel) = self.image.get_pixel_checked(at.0, at.1) {
                    *counts.entry(pixel.0).or_default() += 1;
                }
            }
        }
        let (most, _) = counts
            .into_iter()
            .max_by_key(|(color, count)| (*count, *color))?;
        Some([most[0], most[1], most[2]].map(|part| f32::from(part) / 255.))
    }

    /// Puts what `color` says over each pixel in `area`, by the middle of the pixel.
    fn each(&mut self, area: Area, color: impl Fn(f32, f32) -> [f32; 4]) {
        let area = area.and(self.clip);
        if area.size() <= 0. {
            return;
        }
        // A pixel is in what has its middle, so what is cut in two shows no seam.
        let [left, top, right, bottom] =
            [area.left, area.top, area.right, area.bottom].map(|edge| (edge - 0.5).ceil() as i32);
        for y in top..bottom {
            for x in left..right {
                let [r, g, b, alpha] = color(x as f32 + 0.5, y as f32 + 0.5);
                if alpha <= 0. {
                    continue;
                }
                let at = (x - self.clip.left as i32, y - self.clip.top as i32);
                let pixel = self.image.get_pixel_mut(at.0 as u32, at.1 as u32);
                let alpha = alpha.min(1.);
                for (held, new) in pixel.0.iter_mut().zip([r, g, b, 1.]) {
                    let old = f32::from(*held) / 255.;
                    *held = ((new - old).mul_add(alpha, old) * 255.).round() as u8;
                }
            }
        }
    }

    fn fill(&mut self, area: Area, color: Rgba, alpha: impl Fn(f32, f32) -> f32) {
        if color.a > 0. {
            self.each(area, |x, y| {
                [color.r, color.g, color.b, color.a * alpha(x, y)]
            });
        }
    }

    fn quad(&mut self, quad: &Quad, mask: Area) {
        let area = Area::of(quad.bounds);
        let corners = radii(quad.corner_radii);
        let around = area.wider(1.).and(mask);
        self.fill(around, flat(&quad.background), |x, y| {
            covers(outside(x, y, area, corners))
        });
        let widths = quad.border_widths;
        let widths = [widths.left, widths.top, widths.right, widths.bottom].map(|width| width.0);
        let most = widths.into_iter().fold(0., f32::max);
        if most <= 0. {
            return;
        }
        let inner = Area::new(
            area.left + widths[0],
            area.top + widths[1],
            area.right - widths[2],
            area.bottom - widths[3],
        );
        let inside = corners.map(|radius| (radius - most).max(0.));
        self.fill(around, Rgba::from(quad.border_color), |x, y| {
            covers(outside(x, y, area, corners)) * (1. - covers(outside(x, y, inner, inside)))
        });
    }

    fn shadow(&mut self, shadow: &Shadow, mask: Area) {
        let shape = Area::of(shadow.shape_bounds);
        let corners = radii(shadow.shape_corner_radii);
        let own = Area::of(shadow.bounds);
        let own_corners = radii(shadow.corner_radii);
        let blur = shadow.blur_radius.0;
        let inset = shadow.inset.as_bool();
        let spread = blur.max(0.01) * std::f32::consts::SQRT_2;
        let between = |at: f32, from: f32, to: f32| {
            (erf((at - from) / spread) - erf((at - to) / spread)) / 2.
        };
        self.fill(own.wider(1.).and(mask), Rgba::from(shadow.color), |x, y| {
            let dark = if blur <= 0. {
                covers(outside(x, y, shape, corners))
            } else {
                between(x, shape.left, shape.right) * between(y, shape.top, shape.bottom)
            };
            if inset {
                (1. - dark) * covers(outside(x, y, own, own_corners))
            } else {
                dark
            }
        });
    }

    fn sprite(
        &mut self,
        area: Area,
        mask: Area,
        turned: &TransformationMatrix,
        color: impl Fn(f32, f32) -> [f32; 4],
    ) {
        let [[a, b], [c, d]] = turned.rotation_scale;
        let [right, down] = turned.translation;
        let grown = a.mul_add(d, -(b * c));
        if grown == 0. || area.wide() <= 0. || area.high() <= 0. {
            return;
        }
        let around = if *turned == TransformationMatrix::unit() {
            area
        } else {
            // It turns about its middle.
            area.wider(area.wide().max(area.high()))
        };
        self.each(around.and(mask), |x, y| {
            // Four places in each pixel: icons come twice as large as they are drawn.
            let mut sum = [0.; 4];
            for (over, under) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                let (x, y) = (x + over - right, y + under - down);
                let (x, y) = (
                    d.mul_add(x, -(b * y)) / grown,
                    a.mul_add(y, -(c * x)) / grown,
                );
                let x = (x - area.left) / area.wide();
                let y = (y - area.top) / area.high();
                if (0.0..1.).contains(&x) && (0.0..1.).contains(&y) {
                    let [r, g, b, alpha] = color(x, y);
                    for (sum, part) in sum.iter_mut().zip([r * alpha, g * alpha, b * alpha, alpha])
                    {
                        *sum += part;
                    }
                }
            }
            if sum[3] <= 0. {
                return [0.; 4];
            }
            [
                sum[0] / sum[3],
                sum[1] / sum[3],
                sum[2] / sum[3],
                sum[3] / 4.,
            ]
        });
    }
}

#[test]
fn the_error_function_is_close() {
    for (x, want) in [
        (0., 0.),
        (0.5, 0.520_5),
        (1., 0.842_7),
        (-1., -0.842_7),
        (3., 1.),
    ] {
        assert!((erf(x) - want).abs() < 0.001, "{x}");
    }
    let round = outside(0.5, 0.5, Area::new(0., 0., 20., 20.), [8.; 4]);
    assert!(round > 1., "the corner is cut: {round}");
    assert!(outside(10., 10., Area::new(0., 0., 20., 20.), [8.; 4]) < -9.);
}

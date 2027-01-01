// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Pictures of a test's window, compared with the ones in `pictures/`.
//!
//! No screen, graphics card or font of the machine has a part in them: [`paint`] draws what GPUI
//! hands its renderers and [`letters`] is the text, so every machine draws the same picture.
//!
//! When a dialog changes on purpose, its pictures are drawn anew by running its test with
//! `SLIDE_RENEW_PICTURES=1`; look at them before they are committed:
//!
//! ```text
//! SLIDE_RENEW_PICTURES=1 cargo nextest run -p arke-app project_pictures
//! ```
//!
//! They are compared on Windows only, where Slide's tests run: menus and keys are not the same
//! elsewhere.
//!
//! A picture that differs is written to `slide-pictures` in the folder for temporary files, with
//! one that shows where in red.
//!
//! [`Eye::faults`] looks at a dialog without a picture to compare it with, so it can do so in
//! every language.

mod letters;
mod paint;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{Bounds, Pixels, ScaledPixels, TestAppContext, VisualTestContext};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{Rgba, RgbaImage};
use parking_lot::Mutex;

use self::letters::Letters;
pub(super) use self::paint::{Ink, What};
use self::paint::{Painted, Painter, Seen};

/// Set to draw the pictures anew instead of comparing with them.
const RENEW: &str = "SLIDE_RENEW_PICTURES";

/// How far apart a color may be before it is another one, of 255: icons are drawn with fractions
/// that may round another way on another processor.
const NEAR: u8 = 8;

/// How many pixels may be another color all the same: less than the edge of a small button.
const FEW: usize = 40;

/// How much of what is around a dialog is in its picture: its shadow, and that it is over the page.
const AROUND: f32 = 28.;

/// A part of a window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Area {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) right: f32,
    pub(super) bottom: f32,
}

impl Area {
    pub(super) const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    fn of(bounds: Bounds<ScaledPixels>) -> Self {
        Self::new(
            bounds.left().0,
            bounds.top().0,
            bounds.right().0,
            bounds.bottom().0,
        )
    }

    fn at(bounds: Bounds<Pixels>) -> Self {
        let [left, top, right, bottom] =
            [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(f32::from);
        Self::new(left, top, right, bottom)
    }

    /// Where both are.
    fn and(self, other: Self) -> Self {
        let (left, top) = (self.left.max(other.left), self.top.max(other.top));
        Self::new(
            left,
            top,
            self.right.min(other.right).max(left),
            self.bottom.min(other.bottom).max(top),
        )
    }

    /// All of both; one that is empty adds nothing.
    fn with(self, other: Self) -> Self {
        if self.size() <= 0. {
            return other;
        }
        if other.size() <= 0. {
            return self;
        }
        Self::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }

    fn wider(self, by: f32) -> Self {
        Self::new(
            self.left - by,
            self.top - by,
            self.right + by,
            self.bottom + by,
        )
    }

    /// With all of the pixels it begins.
    fn whole(self) -> Self {
        Self::new(
            self.left.floor(),
            self.top.floor(),
            self.right.ceil(),
            self.bottom.ceil(),
        )
    }

    fn wide(self) -> f32 {
        self.right - self.left
    }

    fn high(self) -> f32 {
        self.bottom - self.top
    }

    fn middle(self) -> (f32, f32) {
        (
            f32::midpoint(self.left, self.right),
            f32::midpoint(self.top, self.bottom),
        )
    }

    fn size(self) -> f32 {
        self.wide() * self.high()
    }

    /// Whether `other` is in it, but for `by` on each side.
    fn holds(self, other: Self, by: f32) -> bool {
        other.left >= self.left - by
            && other.top >= self.top - by
            && other.right <= self.right + by
            && other.bottom <= self.bottom + by
    }
}

/// Looks at the windows of a test that [`Eye::open`] gave it. They must have a pixel for each
/// length of 1, which keeps the pictures small.
#[derive(Clone)]
pub(super) struct Eye {
    seen: Arc<Mutex<Seen>>,
}

impl Eye {
    /// Runs `test` with windows that can be looked at.
    pub(super) fn open(cx: &TestAppContext, test: impl FnOnce(&Self, &mut TestAppContext)) {
        let eye = Self {
            seen: Arc::default(),
        };
        let seen = Arc::clone(&eye.seen);
        let mut own = TestAppContext::build_with_renderer(
            cx.dispatcher.clone(),
            cx.test_function_name(),
            Arc::new(Letters),
            Arc::new(crate::assets::Assets),
            move || Ok(Some(Box::new(Painter::new(Arc::clone(&seen))))),
        );
        test(&eye, &mut own);
        own.run_until_parked();
        own.update(|cx| {
            cx.background_executor().forbid_parking();
            cx.quit();
        });
        own.run_until_parked();
    }

    /// Draws `area` of the window as it is now.
    fn draw(&self, cx: &mut VisualTestContext, area: Option<Area>) -> RgbaImage {
        super::kit::refresh(cx);
        self.seen.lock().clip = area;
        cx.update(|window, _| window.render_to_image()).unwrap()
    }

    /// Compares what is drawn at `selector`, and a little around it, with the picture `name`.
    pub(super) fn compare(
        &self,
        cx: &mut VisualTestContext,
        name: &str,
        dialog: Area,
    ) -> Result<(), String> {
        if !cfg!(windows) {
            return Ok(());
        }
        let got = self.draw(cx, Some(dialog.wider(AROUND)));
        let kept = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("src/tests/pictures")
            .join(format!("{name}.png"));
        if std::env::var_os(RENEW).is_some() {
            save(&got, &kept);
            return Ok(());
        }
        let found = image::open(&kept).map(|kept| kept.to_rgba8());
        let differs = match &found {
            Ok(want) => difference(want, &got).map(|(text, marked)| (text, Some(marked))),
            Err(error) => Some((format!("there is no picture of it yet ({error})"), None)),
        };
        let Some((text, marked)) = differs else {
            return Ok(());
        };
        let mut looks = format!("now {}", keep(&got, name, "got"));
        if let Some(marked) = marked {
            looks = format!("{looks}, where {}", keep(&marked, name, "differs"));
        }
        Err(format!(
            "{name}: {text}\n  before {}\n  {looks}\n  if this is meant to be: {RENEW}=1",
            kept.display()
        ))
    }

    /// Where `card` is drawn. When it is not, a picture of the whole window says what is.
    pub(super) fn find(&self, cx: &mut VisualTestContext, name: &str, card: &str) -> Area {
        if super::kit::drawn(cx, card) {
            return Area::at(super::kit::bounds(cx, card));
        }
        let all = Area::new(0., 0., f32::MAX, f32::MAX);
        let window = self.draw(cx, Some(all));
        panic!("{card} is not drawn: {}", keep(&window, name, "window"));
    }

    /// The letters and icons of the whole window, each with its color on what is behind it.
    pub(super) fn inks(&self, cx: &mut VisualTestContext) -> Vec<Ink> {
        self.draw(cx, Some(Area::new(0., 0., f32::MAX, f32::MAX)));
        std::mem::take(&mut self.seen.lock().inks)
    }

    /// What is wrong with the dialog at `dialog` that can be told without knowing how it should
    /// look: it has no background or shadow, something runs over its edge, texts are on top of
    /// each other or boxes run into each other.
    pub(super) fn faults(&self, cx: &mut VisualTestContext, dialog: Area) -> Vec<String> {
        self.draw(cx, None);
        let seen = self.seen.lock();
        faults(&seen.painted, dialog)
    }
}

/// Writes a picture for whoever looks into why a test failed, and says where.
fn keep(picture: &RgbaImage, name: &str, what: &str) -> String {
    let folder = std::env::temp_dir().join("slide-pictures");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{name}.{what}.png"));
    save(picture, &file);
    file.display().to_string()
}

/// As small as it gets, for the pictures are kept with the source.
fn save(picture: &RgbaImage, file: &std::path::Path) {
    let to = std::io::BufWriter::new(std::fs::File::create(file).unwrap());
    let (quality, filter) = (CompressionType::Best, FilterType::Adaptive);
    let to = PngEncoder::new_with_quality(to, quality, filter);
    let opaque = image::DynamicImage::ImageRgba8(picture.clone()).to_rgb8();
    opaque.write_with_encoder(to).unwrap();
}

/// How the pictures differ, with where they do in red over the new one; `None` if they are the
/// same.
fn difference(want: &RgbaImage, got: &RgbaImage) -> Option<(String, RgbaImage)> {
    let (from, to) = (want.dimensions(), got.dimensions());
    let mut marked = RgbaImage::new(from.0.max(to.0), from.1.max(to.1));
    let mut count = 0;
    let mut around: Option<(u32, u32, u32, u32)> = None;
    for (x, y, pixel) in marked.enumerate_pixels_mut() {
        if let (Some(old), Some(new)) = (want.get_pixel_checked(x, y), got.get_pixel_checked(x, y))
            && old
                .0
                .iter()
                .zip(new.0)
                .all(|(old, new)| old.abs_diff(new) <= NEAR)
        {
            // Pale, so what is marked stands out.
            let [r, g, b] = [new[0], new[1], new[2]].map(|part| 192 + part / 4);
            *pixel = Rgba([r, g, b, 255]);
            continue;
        }
        *pixel = Rgba([220, 0, 0, 255]);
        count += 1;
        let (left, top, right, bottom) = around.unwrap_or((x, y, x, y));
        around = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
    }
    let (left, top, right, bottom) = around.filter(|_| count > FEW || from != to)?;
    let size = if from == to {
        String::new()
    } else {
        format!(
            "it is {} × {} now, not {} × {}; ",
            to.0, to.1, from.0, from.1
        )
    };
    let text = format!(
        "{size}{count} of {} pixels are another color, from {left}, {top} to {right}, {bottom} \
         of the picture",
        marked.pixels().len()
    );
    Some((text, marked))
}

fn faults(painted: &[Painted], dialog: Area) -> Vec<String> {
    let mut found = Vec::new();
    let is_card = |area: Area| area.holds(dialog, 1.) && dialog.holds(area, 1.);
    // What hides the page behind it: a dialog without it is read together with the page.
    let card = painted.iter().position(|part| {
        matches!(part.what, What::Fill { hides, round: true } if hides > 0.9) && is_card(part.whole)
    });
    if card.is_none() {
        found.push("it has no background".to_owned());
    }
    let shadow = painted
        .iter()
        .take(card.unwrap_or(painted.len()))
        .any(|part| matches!(part.what, What::Shadow) && dialog.wider(40.).holds(part.whole, 0.));
    if !shadow {
        found.push("it has no shadow".to_owned());
    }
    // Where it ends cannot be told without it: the page behind it is all around its texts.
    let ends = card.is_some();
    let card = card.unwrap_or(0);
    let mut outside = String::new();
    let mut letters: Vec<(char, Area)> = Vec::new();
    let mut boxes: Vec<Area> = Vec::new();
    for (ix, part) in painted.iter().enumerate() {
        let seen = part.seen;
        if seen.size() <= 0. || dialog.and(seen).size() <= 0. {
            continue;
        }
        if ix == card {
            letters.clear();
            boxes.clear();
        } else if let What::Fill { hides, .. } = part.what
            && hides > 0.9
        {
            letters.retain(|(_, letter)| !seen.holds(*letter, 1.));
            boxes.retain(|behind| !seen.holds(*behind, 1.) || is_same(seen, *behind));
        }
        if ends
            && ix > card
            && !matches!(part.what, What::Shadow)
            && !dialog.holds(seen, 1.5)
            // The frame of the whole window.
            && !seen.holds(dialog, 0.)
        {
            match part.what {
                What::Letter(letter) => outside.push(letter),
                What::Icon(ref file) => found.push(format!("{file} runs over its edge: {seen:?}")),
                _ => found.push(format!("{:?} runs over its edge: {seen:?}", part.what)),
            }
        }
        match part.what {
            What::Letter(letter) => letters.push((letter, seen)),
            What::Fill { round: true, .. } | What::Edge { round: true }
                if ix > card && (14.0..48.).contains(&seen.high()) =>
            {
                for other in &boxes {
                    let both = other.and(seen);
                    let one_holds = other.holds(seen, 1.) || seen.holds(*other, 1.);
                    if both.wide() > 2. && both.high() > 2. && !one_holds {
                        found.push(format!("boxes run into each other: {other:?} and {seen:?}"));
                    }
                }
                boxes.push(seen);
            }
            _ => {}
        }
    }
    let mut over = String::new();
    for (at, (letter, area)) in letters.iter().enumerate() {
        // Letters side by side may share the pixels at their edges.
        let covered = letters[at + 1..].iter().any(|(_, other)| {
            let both = area.and(*other);
            both.wide() > 3. && both.high() > 3.
        });
        if covered {
            over.push(*letter);
        }
    }
    if !outside.is_empty() {
        found.push(format!("text runs over its edge: {outside:?}"));
    }
    if !over.is_empty() {
        found.push(format!("something is written over {over:?}"));
    }
    found
}

fn is_same(one: Area, other: Area) -> bool {
    one.holds(other, 0.5) && other.holds(one, 0.5)
}

/// A picture tells of a lost edge, and not of a color that is a little off.
#[test]
fn pictures_differ_by_what_can_be_seen() {
    let paper = Rgba([250, 250, 250, 255]);
    let want = RgbaImage::from_pixel(100, 60, paper);
    let mut got = want.clone();
    for pixel in got.pixels_mut() {
        pixel.0[0] -= NEAR;
    }
    assert!(difference(&want, &got).is_none());
    for x in 20..80 {
        got.put_pixel(x, 30, Rgba([200, 200, 200, 255]));
    }
    let (text, marked) = difference(&want, &got).unwrap();
    assert!(text.contains("60 of 6000"), "{text}");
    assert!(text.contains("from 20, 30 to 79, 30"), "{text}");
    assert_eq!(marked.get_pixel(20, 30).0, [220, 0, 0, 255]);
    let (text, _) = difference(&want, &RgbaImage::new(100, 61)).unwrap();
    assert!(text.contains("100 × 61 now"), "{text}");
}

/// Each fault is found, and a dialog without any has none.
#[test]
fn faults_of_a_dialog_are_found() {
    let dialog = Area::new(100., 100., 400., 300.);
    let part = |what: What, area: Area| Painted {
        what,
        whole: area,
        seen: area,
    };
    let fill = What::Fill {
        hides: 1.,
        round: true,
    };
    let behind = part(What::Letter('p'), Area::new(150., 150., 156., 160.));
    let title = part(What::Letter('t'), Area::new(152., 151., 158., 161.));
    let shadow = part(What::Shadow, dialog);
    let card = part(fill.clone(), dialog);
    let button = |left: f32, right: f32| part(fill.clone(), Area::new(left, 260., right, 284.));
    let whole = [
        behind.clone(),
        shadow.clone(),
        card.clone(),
        title.clone(),
        button(120., 180.),
        button(190., 250.),
    ];
    assert_eq!(faults(&whole, dialog), [""; 0]);
    let bare = [behind, title.clone()];
    let found = faults(&bare, dialog).join("; ");
    for fault in ["no background", "no shadow", "written over \"p\""] {
        assert!(found.contains(fault), "{fault}: {found}");
    }
    let over = [shadow, card, title, button(120., 200.), button(190., 420.)];
    let found = faults(&over, dialog).join("; ");
    for fault in ["runs over its edge", "run into each other"] {
        assert!(found.contains(fault), "{fault}: {found}");
    }
}

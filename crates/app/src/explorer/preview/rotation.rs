// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Quarter turns belong to the view, not the file, its metadata, or the shared PDF cache.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use arke_core::filetype::{FileKind, known_kind};
use gpui::{App, ClickEvent, Context, ImageId, RenderImage, SharedString, div, prelude::*};
use rust_i18n::t;

use super::{Preview, PreviewBody, PreviewPane};
use crate::assets::Icon;
use crate::components::{IconButton, IconButtonSize};
use crate::workspace::TooltipBelowExt as _;

impl Preview {
    fn rotatable(&self) -> bool {
        // Video posters and album covers also arrive as Image.
        match self.body {
            PreviewBody::Pdf(_) => true,
            PreviewBody::Image { .. } => known_kind(&self.path, &self.entry) == FileKind::Image,
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Rotation {
    /// Clockwise quarter turns from the decoded (already EXIF-oriented) picture.
    turns: u8,
    /// Only the current orientation, evicted with each source image. The pane's PDF list can
    /// show several pages, and an image can have both a preview and a full-resolution copy.
    frames: RefCell<HashMap<ImageId, Frame>>,
}

enum Frame {
    Pending { _task: gpui::Task<()> },
    Ready(Arc<RenderImage>),
}

impl Rotation {
    pub(super) fn sideways(&self) -> bool {
        self.turns % 2 == 1
    }

    pub(super) fn turned(&self) -> bool {
        self.turns != 0
    }

    /// Source dimensions to display dimensions, or a display box back to a PDF render target.
    pub(super) fn size(&self, width: u32, height: u32) -> (u32, u32) {
        if self.sideways() {
            (height, width)
        } else {
            (width, height)
        }
    }

    pub(super) fn reset(&mut self, cx: &mut App) {
        self.clear_frames(cx);
        self.turns = 0;
    }

    pub(super) fn clear_frames(&mut self, cx: &mut App) {
        for (_, frame) in self.frames.get_mut().drain() {
            if let Frame::Ready(image) = frame {
                crate::media::drop_image_later(image, cx);
            }
        }
    }

    /// Quick Look briefly retains the outgoing picture while the next file loads. Keep its
    /// already rotated pixels so it doesn't visibly flip back when we reset the orientation.
    pub(super) fn freeze(&mut self, previous: &mut Preview, cx: &mut App) {
        if let PreviewBody::Image {
            image,
            width,
            height,
            ..
        } = &mut previous.body
            && let Some(Frame::Ready(shown)) = self.frames.get_mut().remove(&image.id)
        {
            (*width, *height) = self.size(*width, *height);
            crate::media::drop_image_later(std::mem::replace(image, shown), cx);
        }
    }

    /// Drop the derived pixels (or cancel the job) along with the original's GPU copy.
    pub(super) fn release(&mut self, source: Arc<RenderImage>, cx: &mut App) {
        if let Some(Frame::Ready(image)) = self.frames.get_mut().remove(&source.id) {
            crate::media::drop_image_later(image, cx);
        }
        crate::media::drop_image_later(source, cx);
    }

    /// GPUI's raster images have no paint transform. Build a display copy off the UI thread,
    /// once per source, and only when it is drawn. Removing the entry cancels its completion.
    pub(super) fn image(
        &self,
        source: &Arc<RenderImage>,
        cx: &mut Context<PreviewPane>,
    ) -> Option<Arc<RenderImage>> {
        let turns = self.turns;
        if turns == 0 {
            return Some(Arc::clone(source));
        }
        let id = source.id;
        let mut frames = self.frames.borrow_mut();
        let frame = frames.entry(id).or_insert_with(|| {
            let source = Arc::clone(source);
            let rotated = cx.background_spawn(async move { rotate_pixels(&source, turns) });
            let task = cx.spawn(async move |this, cx| {
                let Some(image) = rotated.await else { return };
                let _ = this.update(cx, |this, cx| {
                    let rotation = &mut this.previewer.rotation;
                    rotation.frames.get_mut().insert(id, Frame::Ready(image));
                    cx.notify();
                });
            });
            Frame::Pending { _task: task }
        });
        match frame {
            Frame::Ready(image) => Some(Arc::clone(image)),
            Frame::Pending { .. } => None,
        }
    }
}

fn rotate_pixels(source: &RenderImage, turns: u8) -> Option<Arc<RenderImage>> {
    let size = source.size(0);
    // Both input and output are BGRA. Move whole pixels; no color conversion or source copy.
    let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
        size.width.0 as u32,
        size.height.0 as u32,
        source.as_bytes(0)?,
    )?;
    let rotated = match turns {
        1 => image::imageops::rotate90(&pixels),
        2 => image::imageops::rotate180(&pixels),
        3 => image::imageops::rotate270(&pixels),
        _ => return None,
    };
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(rotated)])))
}

impl PreviewPane {
    pub(super) fn rotate(&mut self, right: bool, cx: &mut Context<Self>) -> bool {
        let Some(preview) = self.preview.as_ref().filter(|p| p.rotatable()) else {
            return false;
        };
        let rotation = &mut self.previewer.rotation;
        rotation.clear_frames(cx);
        rotation.turns = (rotation.turns + if right { 1 } else { 3 }) % 4;
        match &preview.body {
            PreviewBody::Image { width, height, .. } => {
                let (w, h) = rotation.size(*width, *height);
                self.previewer.zoom.rotate(w, h, right, self.props.screen.1);
            }
            PreviewBody::Pdf(view) => {
                self.previewer
                    .look_scroll
                    .set_offset(gpui::Point::default());
                view.pane.keep_place();
                // Preserve a turn in flight. An earlier render with the old target may still
                // populate the shared cache, but cannot replace this request.
                let target = self.pdf_target();
                if let Some((page, pending)) = view.pending {
                    if target != pending {
                        self.request_pdf_page(page, cx);
                    }
                } else if self.props.look_open || view.render.pages == 1 {
                    self.sync_same_item(target, false, cx);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn rotation_buttons(
        preview: &Preview,
        look: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !preview.rotatable() {
            return None;
        }
        let ids = if look {
            ["ql-rotate-left", "ql-rotate-right"]
        } else {
            ["pane-rotate-left", "pane-rotate-right"]
        };
        let buttons = [
            (
                ids[0],
                false,
                Icon::RotateLeft,
                t!("pdf.rotate_left"),
                "Ctrl+Shift+-",
            ),
            (
                ids[1],
                true,
                Icon::RotateRight,
                t!("pdf.rotate_right"),
                "Ctrl+Shift++",
            ),
        ]
        .map(|(id, right, icon, label, keys)| {
            let tip = SharedString::from(format!("{label} ({keys})"));
            let button = IconButton::new(id, icon, label.into_owned());
            let button = if look {
                button
            } else {
                button.size(IconButtonSize::Medium).quiet()
            };
            button
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.rotate(right, cx);
                    cx.stop_propagation();
                }))
                .into_div()
                .aria_keyshortcuts(keys)
                .tooltip_below(tip)
        });
        Some(
            div()
                .flex()
                .flex_none()
                .gap(crate::theme::s_2())
                .children(buttons),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_keep_the_source_and_all_four_channels() {
        let bytes: Vec<_> = (1..=6).flat_map(|x| [x, 7, 19, 101]).collect();
        let pixels = image::RgbaImage::from_raw(3, 2, bytes.clone()).unwrap();
        let source = RenderImage::new(vec![image::Frame::new(pixels)]);
        for (turns, order) in [
            (1, [4, 1, 5, 2, 6, 3]),
            (2, [6, 5, 4, 3, 2, 1]),
            (3, [3, 6, 2, 5, 1, 4]),
        ] {
            let rotation = Rotation {
                turns,
                ..Rotation::default()
            };
            let display = rotate_pixels(&source, turns).unwrap();
            let size = display.size(0);
            assert_eq!(
                (size.width.0 as u32, size.height.0 as u32),
                rotation.size(3, 2)
            );
            let expected: Vec<u8> = order.into_iter().flat_map(|x| [x, 7, 19, 101]).collect();
            assert_eq!(display.as_bytes(0).unwrap(), expected);
            assert_eq!(source.as_bytes(0).unwrap(), bytes);
        }
    }
}

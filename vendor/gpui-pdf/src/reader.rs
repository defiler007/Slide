//! Host-provided toolbars and view-only changes. Document coordinates stay in
//! their original orientation, including cached text and annotation rectangles.
use super::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SearchOptions {
    pub match_case: bool,
    pub whole_words: bool,
    /// Zero-based page captured when the user limits the search.
    pub page: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderState {
    pub page: usize,
    pub pages: usize,
    pub input: Option<String>,
    pub zoom_percent: i32,
    pub fit: Option<FitMode>,
    pub outline_open: bool,
    pub has_outline: bool,
    pub rotation: u8,
    pub options: SearchOptions,
    pub searching: bool,
    pub current_match: usize,
    pub matches: usize,
    pub selecting: bool,
    pub area: bool,
    pub can_undo: bool,
    pub has_selection: bool,
}

fn rotated(mut rect: (f32, f32, f32, f32), turns: u8) -> (f32, f32, f32, f32) {
    for _ in 0..turns % 4 {
        let (x, y, w, h) = rect;
        rect = (1. - y - h, x, h, w);
    }
    rect
}

impl PdfView {
    /// The embedding application owns the ribbon and text input.
    pub fn use_host_controls(&mut self) {
        self.host_controls = true;
    }

    pub fn edit_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page_input = Some(String::new());
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn open_external(&self, window: &mut Window, cx: &mut App) {
        if let Some(open) = &self.on_open_external {
            open(window, cx);
        }
    }

    #[cfg(feature = "search")]
    pub fn reader_state(&self) -> ReaderState {
        ReaderState {
            page: self.current_page_index(),
            pages: self.dims.len(),
            input: self.page_input.clone(),
            zoom_percent: (self.zoom * 100.).round() as i32,
            fit: self.fit,
            has_outline: self.has_outline(),
            outline_open: self.toc_open,
            rotation: self.rotation,
            options: self.search_options,
            searching: self.search_open
                && self
                    .page_text
                    .values()
                    .any(|s| matches!(s, TextSlot::Loading)),
            current_match: self.current_match.map_or(0, |i| i + 1),
            matches: self.matches.len(),
            selecting: self.selecting,
            area: self.area_mode,
            can_undo: !self.local_marks.is_empty(),
            has_selection: self.text_sel.is_some_and(|(pg, _, _)| {
                matches!(self.page_text.get(&pg), Some(TextSlot::Ready(_)))
            }),
        }
    }

    #[cfg(feature = "search")]
    pub fn set_search_options(&mut self, options: SearchOptions, cx: &mut Context<Self>) {
        self.search_options = options;
        if self.search_open {
            self.on_search_query_changed(cx);
        }
        cx.notify();
    }

    #[cfg(feature = "markup")]
    pub fn selected_text(&self) -> Option<String> {
        let (pg, a, b) = self.text_sel?;
        let TextSlot::Ready(pt) = self.page_text.get(&pg)? else {
            return None;
        };
        pt.selected_text(a, b)
    }

    #[cfg(feature = "markup")]
    pub fn undo_mark(&mut self, cx: &mut Context<Self>) {
        self.local_marks.pop();
        cx.notify();
    }

    #[cfg(feature = "markup")]
    pub(super) fn mark(
        &mut self,
        page: usize,
        quote: String,
        occurrence: usize,
        region: Option<NormRect>,
    ) {
        self.local_marks.push(Highlight {
            id: u64::MAX - self.local_marks.len() as u64,
            page,
            quote,
            occurrence,
            color: self.active_color_hsla(),
            region,
        });
    }

    /// A quarter turn of the entire view. Retire old atlas entries and let
    /// normal viewport virtualization render only the newly visible pages.
    pub fn rotate(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        let page = self.current_page_index();
        self.rotation = (self.rotation + if clockwise { 1 } else { 3 }) % 4;
        for (w, h) in &mut self.dims {
            std::mem::swap(w, h);
        }
        self.generation = self.generation.wrapping_add(1);
        for slot in &mut self.pages {
            if let Some(image) = slot.image.take() {
                self.pending_drops.push(image);
            }
        }
        self.go_to_page(page, cx);
        self.apply_fit(cx);
        self.go_to_page(page, cx);
        cx.notify();
    }

    pub(super) fn display_rect(&self, rect: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        rotated(rect, self.rotation)
    }

    #[cfg(feature = "forms")]
    pub(super) fn source_dims(&self, page: usize) -> Option<(f32, f32)> {
        let &(w, h) = self.dims.get(page)?;
        Some(if self.rotation % 2 == 0 {
            (w, h)
        } else {
            (h, w)
        })
    }

    #[cfg(feature = "markup")]
    pub(super) fn display_mark(&self, r: NormRect) -> NormRect {
        let (x, y, w, h) = self.display_rect((r.x, r.y, r.w, r.h));
        NormRect { x, y, w, h }
    }

    #[cfg(feature = "markup")]
    pub(super) fn source_point(&self, p: NormPoint) -> NormPoint {
        let (x, y, _, _) = rotated((p.x, p.y, 0., 0.), 4 - self.rotation);
        NormPoint { x, y }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_preserves_rectangles_and_hit_targets() {
        let rect = (0.125, 0.25, 0.5, 0.125);
        assert_eq!(rotated(rect, 1), (0.625, 0.125, 0.125, 0.5));
        for turns in 0..4 {
            assert_eq!(rotated(rotated(rect, turns), 4 - turns), rect);
        }
    }
}

//! The window's title row when the tab strip is placed in the title bar (tabs on top,
//! `Settings::tab_strip_place`).
//!
//! Tabs in the title bar, the row reads, left to right: the Workspaces button, the tabs, "All tabs" once they don't fit, "+" right after them, the
//! empty drag area (what the tabs at their own widths leave, never narrower than
//! [`tabstrip::drag_min`]), the button that moves the tabs to the sidebar, the operations button
//! and the window buttons. The tab strip's own row goes away, and the search moves into each
//! pane's path box (`explorer/top_bar.rs`). The command palette (Ctrl+Shift+P) is in a tab's menu
//! instead of on the row.
//!
//! - Too narrow for the tabs: they shrink to their icon ([`tabstrip::TITLE_TAB_MIN_W`]), then
//!   the "All tabs" button lists them all. Narrower still, the Workspaces button and then "+"
//!   go into that list too ([`tabstrip::title_fold`]), so the drag area keeps its room.
//! - Every empty part of the row drags the window, and a double click there maximizes it (the
//!   system's title bar, through the drag areas); right click opens the window menu.
//!
//! The navigation group (back, forward, refresh) stays in the sidebar's top row or the panes'
//! bars (`Settings::nav_place`): in the title bar it would take the tabs' room.

use gpui::{AnyElement, App, ClickEvent, Context, Pixels, Window, div, prelude::*, px};
use rust_i18n::t;

use super::sidebar::SidebarAction;
use super::{OpenPalette, TitleSearchReveal, Workspace, drag_area, drag_area_opening, tabstrip};
use crate::assets::Icon;
use crate::theme;
use crate::workspace::TooltipBelowExt as _;

impl Workspace {
    /// The tab strip is in the title row (tabs on top). Search stays on that row unless the
    /// strip is placed in the title bar, where it moves into the path box.
    pub(super) fn tabs_in_title(cx: &App) -> bool {
        Self::horizontal_tabs(cx)
    }

    /// Search is on the title row with the tabs (tabs on top, not placed in the title bar).
    pub(super) fn search_on_title_row(cx: &App) -> bool {
        Self::horizontal_tabs(cx) && !crate::explorer::tabs_in_title_bar(cx)
    }

    /// The tabs are on top in a row of their own, under the title row. Horizontal tabs now share
    /// the title row with search, so this is off.
    pub(super) fn strip_own_row(_cx: &App) -> bool {
        false
    }

    /// How tall the rows above the panes (or the page) are: the title row, which holds the tabs
    /// when they are on top.
    pub(super) fn top_rows_height(_cx: &App) -> gpui::Pixels {
        theme::h_bar()
    }

    /// The window buttons at the end of a page's own title row; none with the tabs in the title
    /// bar, whose row has them.
    pub(super) fn page_caption(window: &Window, cx: &App) -> Option<AnyElement> {
        (!Self::tabs_in_title(cx))
            .then(|| crate::explorer::caption_buttons(window).into_any_element())
    }

    /// The start of a page's own title row (tabs on top in a row of their own): the mark and
    /// Settings while the sidebar's column isn't drawn ([`Self::window_lead`]), as a folder
    /// tab's title row has them.
    pub(super) fn page_lead(cx: &mut Context<Self>) -> Option<AnyElement> {
        theme::sidebar_gone().then(|| Self::window_lead(cx))
    }

    /// The middle of a page's own title row (the tabs not in the title bar): the page's `name`
    /// with its `icon`, then its `search` box where a folder tab's search box is (as far into the
    /// row and as wide, `explorer::title_search_place`), the room around them the window's drag
    /// area (`drag`: the ids of the two parts). Switching between a folder tab and the page
    /// leaves the box in place. Before a folder's title row was drawn, the box takes its share of
    /// the row in the middle of what is left.
    pub(super) fn page_title_middle(
        name: String,
        icon: Icon,
        search: Option<AnyElement>,
        drag: [&'static str; 2],
        ws: &gpui::WeakEntity<Self>,
        window: &Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let place = crate::explorer::title_search_place(window, cx);
        // The name's room: its padding, the icon, the gap and the text.
        let name_w =
            theme::s_8() * 3. + theme::icon() + crate::explorer::title_name_width(&name, window);
        let label = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_8())
            .px(theme::s_8())
            .child(
                gpui::svg()
                    .path(icon.path())
                    .size(theme::icon())
                    .text_color(theme::text_muted()),
            )
            .child(div().font_weight(theme::FW_STRONG).child(name))
            .into_any_element();
        let lead = super::drag_area_of(drag[0], ws.clone()).h_full();
        let trail = super::drag_area_of(drag[1], ws.clone()).flex_1().h_full();
        let Some(search) = search else {
            return vec![label, lead.flex_1().into_any_element()];
        };
        let gaps = if theme::sidebar_gone() { 3. } else { 2. };
        match place {
            Some((inset, width)) => vec![
                label,
                // Less the row's gaps before and after it, and after the mark and Settings
                // ([`Self::page_lead`]), which a folder's title row has outside its own.
                lead.flex_none()
                    .w((inset - name_w - theme::s_2() * gaps).max(theme::s_2()))
                    .into_any_element(),
                div()
                    .flex_shrink(1.)
                    .w(width)
                    .min_w(theme::h_ctl() * 3.)
                    .child(search)
                    .into_any_element(),
                trail.into_any_element(),
            ],
            None => vec![
                label,
                lead.flex_1().into_any_element(),
                crate::page_filter::title_slot(search),
                trail.into_any_element(),
            ],
        }
    }

    /// Which of the title row's buttons stay on it, from where the row was laid out last.
    /// Settings and PDFs have no alternative search slot. Reserve their minimum first.
    fn title_fold(&self, window: &Window, cx: &App) -> tabstrip::TitleFold {
        let cells = &self.strip.title;
        let mut fixed = cells.tail.get() + tabstrip::title_chrome();
        if self.title_search_wanted(cx)
            && (self.settings_open()
                || self.pdf_open()
                || self.project_open()
                || self.title_search_reveal != TitleSearchReveal::Off)
        {
            fixed += self.title_search_floor(window) + title_search_gap();
        }
        tabstrip::title_fold(
            cells.row.get(),
            fixed,
            theme::h_ctl_xs(),
            theme::h_ctl(),
            theme::h_ctl(),
            self.title_drag_min(cx),
        )
    }

    /// The tabs at their own widths, with the gaps between them.
    fn natural_tabs_width(&self, window: &Window, cx: &App) -> Pixels {
        let gap = theme::s_4();
        (0..self.tabs.len())
            .map(|ix| self.strip_tab_width(ix, window, cx))
            .fold(gap, |sum, w| sum + w + gap)
    }

    /// The title row's parts besides the tabs and the search: tail, chrome, the list button,
    /// Workspaces, "+", and the drag area's minimum.
    fn title_other_width(&self, fold: tabstrip::TitleFold, cx: &App) -> Pixels {
        let cells = &self.strip.title;
        let mut other =
            cells.tail.get() + tabstrip::title_chrome() + theme::h_ctl() + self.title_drag_min(cx);
        if fold.workspaces {
            other += theme::h_ctl_xs();
        }
        if fold.new_tab {
            other += theme::h_ctl();
        }
        other
    }

    /// How wide the tab strip is drawn in the title bar: the tabs at their own widths and no
    /// more, or what the row leaves them once its other parts and the drag area's minimum have
    /// theirs, whichever is less. So the tabs take their normal width first and shrink only when
    /// the row is full, and the drag area is what is left over. `None` before the row was laid
    /// out (the strip then takes its content's width).
    pub(super) fn title_strip_width(&self, window: &Window, cx: &App) -> Option<gpui::Pixels> {
        let cells = &self.strip.title;
        let row = cells.row.get();
        if row <= gpui::Pixels::ZERO {
            return None;
        }
        let fold = self.title_fold(window, cx);
        let mut other = self.title_other_width(fold, cx);
        if let Some(search) = self.title_search_width(window, cx) {
            other += search + title_search_gap();
        } else if self.title_search_wanted(cx)
            && (self.settings_open()
                || self.pdf_open()
                || self.project_open()
                || self.title_search_reveal != TitleSearchReveal::Off)
        {
            other += self.title_search_floor(window) + title_search_gap();
        }
        Some(
            self.natural_tabs_width(window, cx)
                .min((row - other).max(gpui::Pixels::ZERO)),
        )
    }

    /// The window's title row with the tab strip in it (see the module docs), over the panes or
    /// the page the active tab shows.
    pub(super) fn render_title_tabs(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let cells = self.strip.title.clone();
        let fold = self.title_fold(window, cx);
        let edges = tabstrip::StripEdges::of(&self.strip.scroll, self.strip.width.get());
        // The list shows the tabs that don't fit, and what the row had no room for. One tab
        // needs no list of its own.
        let list = (self.tabs.len() > 1 && edges.overflow) || !fold.workspaces || !fold.new_tab;
        let ops = self
            .active_view()
            .clone()
            .update(cx, |e, cx| e.render_title_ops(window, cx));
        // The window buttons and the space after them, which the bands above and below the
        // controls leave alone (maximized, the buttons reach up to the screen edge).
        let caption_w = theme::h_ctl() * 3. + theme::s_2() * 2. + theme::s_8() * 2.;
        div()
            .id("title-row")
            .debug_selector(|| "title-row".to_owned())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(theme::h_bar())
            .child(tabstrip::measure_width(&cells.row))
            .children(Self::title_bands(caption_w, cx))
            // Dropping a tab on the row past the tabs moves it to the end, as on the strip.
            .on_drop(cx.listener(Self::drop_tab_at_end))
            // Without the sidebar's column, what its top row had first: the mark and Settings.
            .when(theme::sidebar_gone(), |d| d.child(Self::window_lead(cx)))
            .child(drag_area("title-start", cx).flex_none().w(theme::s_8()).h_full())
            .when(fold.workspaces, |d| {
                d.child(Self::workspaces_button(cx.entity().downgrade(), cx))
                    .child(drag_area("title-ws-end", cx).flex_none().w(theme::s_4()).h_full())
            })
            .child(self.render_tab_strip(crate::explorer::tabs_in_title_bar(cx), window, cx))
            .when(list, |d| d.child(Self::all_tabs_list(fold, cx)))
            .when(fold.new_tab, |d| d.child(Self::title_new_tab(cx)))
            // The empty title bar: the window's drag area, never narrower than its minimum.
            .child(
                drag_area_opening(
                    "title-drag",
                    cx.entity().downgrade(),
                    Self::open_strip_menu,
                )
                .debug_selector(|| "title-drag".to_owned())
                .flex_1()
                .min_w(self.title_drag_min(cx))
                .h_full(),
            )
            .children(
                (!self.title_search_centered(window, cx))
                    .then(|| self.render_title_search(window, cx))
                    .flatten(),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h_full()
                    .child(tabstrip::measure_width(&cells.tail))
                    // Back to the sidebar, as at the end of the strip's own row.
                    .child(super::sidebar::tab_layout_button(true))
                    .children(ops)
                    .child(crate::explorer::caption_buttons(window))
                    .child(
                        drag_area("title-end", cx)
                            .debug_selector(|| "title-end".to_owned())
                            .w(theme::s_8())
                            .h_full(),
                    ),
            )
            .children(
                self.title_search_centered(window, cx)
                    .then(|| self.render_title_search(window, cx))
                    .flatten()
                    .map(|search| {
                        let width = self
                            .title_search_width(window, cx)
                            .unwrap_or_else(title_search_min);
                        let row = self.strip.title.row.get();
                        div()
                            .absolute()
                            .top((theme::h_bar() - theme::h_ctl()) / 2.)
                            .left((row - width) / 2.)
                            .child(search)
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    /// Empty title bar above and below the controls (they're shorter than the row), as drag
    /// areas, stopping `right` short of the row's end where the window buttons sit. First in the
    /// row, so the controls are on top of them.
    fn title_bands(right: gpui::Pixels, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let band = (theme::h_bar() - theme::h_ctl()) / 2.;
        [
            drag_area("title-band-top", cx)
                .absolute()
                .top_0()
                .left_0()
                .right(right)
                .h(band)
                .into_any_element(),
            drag_area("title-band-bottom", cx)
                .absolute()
                .bottom_0()
                .left_0()
                .right(right)
                .h(band)
                .into_any_element(),
        ]
    }

    /// The start of the title row while the sidebar's column isn't drawn (`theme::sidebar_gone`,
    /// every section hidden with the tabs on top): the Arke mark and Settings, which its top row
    /// and its foot had.
    pub(super) fn window_lead(cx: &mut Context<Self>) -> AnyElement {
        Self::window_lead_of(cx.entity().downgrade(), cx)
    }

    /// [`Self::window_lead`] for a view of the window other than the workspace (Settings).
    pub(super) fn window_lead_of(ws: gpui::WeakEntity<Self>, cx: &gpui::App) -> AnyElement {
        div()
            .debug_selector(|| "window-lead".to_owned())
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_4())
            // After the window's gap before the paper (`theme::sidebar_width`).
            .pl(theme::s_8())
            .child(crate::brand::sidebar_mark())
            .child(
                crate::components::IconButton::new(
                    "title-settings",
                    Icon::Settings,
                    t!("settings.title"),
                )
                .into_div()
                .when_some(crate::commands::key_now("open_settings", cx), |d, key| {
                    d.aria_keyshortcuts(key)
                })
                .tooltip_below(t!("settings.title").into_owned())
                .on_click(move |_: &ClickEvent, window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.open_settings(&super::OpenSettings, window, cx);
                    });
                }),
            )
            .into_any_element()
    }

    /// "+" right after the last tab: a new tab, as Ctrl+T.
    fn title_new_tab(cx: &mut Context<Self>) -> AnyElement {
        crate::components::IconButton::new("strip-new-tab", Icon::Plus, t!("sidebar.new_tab"))
            .into_div()
            .when_some(crate::commands::key_now("go_to_folder", cx), |d, key| {
                d.aria_keyshortcuts(key)
            })
            .tooltip_below(crate::commands::with_key(
                t!("sidebar.new_tab"),
                "go_to_folder",
                cx,
            ))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_palette(&OpenPalette, window, cx);
            }))
            .into_any_element()
    }

    /// "All tabs": lists every tab to switch to, with what the row had no room for (`fold`).
    pub(super) fn all_tabs_list(fold: tabstrip::TitleFold, cx: &mut Context<Self>) -> AnyElement {
        crate::components::IconButton::new("all-tabs", Icon::ChevronRight, t!("tabs.all"))
            .turn(std::f32::consts::FRAC_PI_2)
            .into_div()
            .tooltip_below(t!("tabs.all").into_owned())
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                let items = this.all_tabs_menu(fold, cx);
                this.open_sidebar_menu(e.position(), items, cx);
            }))
            .into_any_element()
    }

    /// The rows of the "All tabs" list: each tab by its title, then a new tab and the workspaces
    /// when the row had no room for their buttons.
    pub(super) fn all_tabs_menu(
        &self,
        fold: tabstrip::TitleFold,
        cx: &App,
    ) -> Vec<(gpui::SharedString, SidebarAction)> {
        let rows = &self.sidebar.read(cx).props.tabs.rows;
        let mut items: Vec<(gpui::SharedString, SidebarAction)> = rows
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                // Both sides of a split tab, as its drag card names them.
                let titles: Vec<&str> = row.titles.iter().map(gpui::SharedString::as_ref).collect();
                (titles.join(" | ").into(), SidebarAction::SwitchToTab(ix))
            })
            .collect();
        if !fold.new_tab {
            items.push((
                t!("sidebar.new_tab").into_owned().into(),
                SidebarAction::NewTab,
            ));
        }
        if !fold.workspaces {
            items.push((
                t!("workspaces.title").into_owned().into(),
                SidebarAction::OpenWorkspaces,
            ));
        }
        items
    }

    /// Search sits on the title row with the tabs, except when the strip is placed in the title
    /// bar and a folder's path box holds it. A PDF tab has no path box, so its search stays here.
    fn title_search_wanted(&self, cx: &App) -> bool {
        Self::search_on_title_row(cx)
            || (Self::tabs_in_title(cx) && (self.pdf_open() || self.project_open()))
    }

    /// Width for the title search: leftover after the tabs, or none when even the minimum
    /// doesn't fit.
    fn title_search_width(&self, window: &Window, cx: &App) -> Option<Pixels> {
        if !self.title_search_wanted(cx) {
            return None;
        }
        let row = self.strip.title.row.get();
        if row <= px(0.) {
            return Some(theme::scaled_px(280.));
        }
        let fold = self.title_fold(window, cx);
        let other = self.title_other_width(fold, cx);
        let floor = self.title_search_floor(window);
        // Tabs keep their own widths first. Search takes what they leave, and hides when even
        // the minimum no longer fits. Settings and PDFs keep a box wide enough for the placeholder.
        let leftover =
            (row - other - self.natural_tabs_width(window, cx) - title_search_gap()).max(px(0.));
        if leftover >= floor {
            Some(leftover.min(title_search_max()))
        } else if self.settings_open()
            || self.pdf_open()
            || self.project_open()
            || self.title_search_reveal != TitleSearchReveal::Off
        {
            Some(floor)
        } else if leftover >= title_search_min() {
            Some(leftover.min(title_search_max()))
        } else {
            None
        }
    }

    /// Whether the title search is wanted and the tabs have left it no room.
    pub(super) fn title_search_hidden(&self, window: &Window, cx: &App) -> bool {
        self.title_search_wanted(cx) && self.title_search_width(window, cx).is_none()
    }

    /// Puts the keyboard in the active tab's search, after a hidden box has been drawn again.
    pub(super) fn focus_active_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pdf_find_key(window, cx) || self.focus_page_search(window, cx) {
            return;
        }
        let view = self.active_view().clone();
        view.update(cx, |e, cx| {
            // The box is drawn this frame; the last frame's flag was cleared before that.
            e.filter_drawn.set(true);
            e.enter_search_box(false, window, cx);
        });
    }

    /// Ctrl+F: show the title search even when the tabs have taken the row.
    pub(super) fn reveal_title_search(&mut self, cx: &mut Context<Self>) {
        if !self.title_search_wanted(cx) || self.title_search_reveal != TitleSearchReveal::Off {
            return;
        }
        self.title_search_reveal = TitleSearchReveal::Shown { seen: false };
        cx.notify();
    }

    /// Drop the forced title search once it has been used and the keyboard has left it.
    pub(super) fn settle_title_search_reveal(&mut self, window: &Window, cx: &App) {
        let TitleSearchReveal::Shown { seen } = self.title_search_reveal else {
            return;
        };
        if self.title_search_focused(window, cx) {
            self.title_search_reveal = TitleSearchReveal::Shown { seen: true };
        } else if seen {
            self.title_search_reveal = TitleSearchReveal::Off;
        }
    }

    /// Whether the active tab's title search has the keyboard.
    fn title_search_focused(&self, window: &Window, cx: &App) -> bool {
        if self.pdf_open() {
            return self.pdf_search_focused(window, cx);
        }
        if self.project_open() {
            return self.project_search_focused(window, cx);
        }
        if self.settings_open() {
            return self
                .pages
                .settings
                .as_ref()
                .is_some_and(|page| page.panel.read(cx).title_search_focused(window, cx));
        }
        if let Some(search) = self.shown_page_search(cx) {
            return search.read(cx).is_focused(window, cx);
        }
        self.active_view().read(cx).filter_focused(window, cx)
    }

    /// Narrowest the title search may be: 160 px, or the room its placeholder needs.
    fn title_search_floor(&self, window: &Window) -> Pixels {
        let placeholder = if self.pdf_open() {
            t!("pdf.search").into_owned()
        } else if self.project_open() {
            t!("project.search").into_owned()
        } else if self.settings_open() {
            t!("settings.find_setting").into_owned()
        } else {
            String::new()
        };
        if placeholder.is_empty() {
            return title_search_min();
        }
        // Padding, border, magnifier, the gap before the text, and a little room after it.
        let chrome =
            theme::s_12() + theme::s_4() + px(2.) + theme::icon() + theme::s_6() + theme::s_12();
        (chrome + placeholder_width(&placeholder, window))
            .max(title_search_min())
            .min(title_search_max())
    }

    /// With the search on the row, the drag area can be shorter: the tabs come up close to the box.
    fn title_drag_min(&self, cx: &App) -> Pixels {
        if self.title_search_wanted(cx) {
            theme::scaled_px(16.)
        } else {
            tabstrip::drag_min()
        }
    }

    /// Center the title search while the tabs leave at least 20 px before a centered box.
    /// Closer tabs move it to the right, ahead of the window buttons.
    fn title_search_centered(&self, window: &Window, cx: &App) -> bool {
        let Some(width) = self.title_search_width(window, cx) else {
            return false;
        };
        let row = self.strip.title.row.get();
        if row <= px(0.) {
            return false;
        }
        let centered_left = (row - width) / 2.;
        let gap = centered_left - self.title_tabs_end(window, cx);
        let tail = self.strip.title.tail.get();
        gap >= title_search_center_gap() && centered_left + width + title_search_gap() <= row - tail
    }

    /// Where the tab cluster ends: lead, tabs, the overflow list and "+".
    fn title_tabs_end(&self, window: &Window, cx: &App) -> Pixels {
        let fold = self.title_fold(window, cx);
        let mut end = theme::s_8();
        if theme::sidebar_gone() {
            end += theme::s_8() + theme::icon() + theme::s_4() + theme::h_ctl();
        }
        if fold.workspaces {
            end += theme::h_ctl_xs() + theme::s_4();
        }
        end += self.natural_tabs_width(window, cx);
        let edges = tabstrip::StripEdges::of(&self.strip.scroll, self.strip.width.get());
        if (self.tabs.len() > 1 && edges.overflow) || !fold.workspaces || !fold.new_tab {
            end += theme::h_ctl();
        }
        if fold.new_tab {
            end += theme::h_ctl();
        }
        end
    }

    /// The search box on the title row, when there is room for it.
    fn render_title_search(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let width = self.title_search_width(window, cx)?;
        let search = self.active_title_search(width, window, cx)?;
        let centered = self.title_search_centered(window, cx);
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .when(!centered, |d| {
                    d.child(
                        drag_area("title-search-gap", cx)
                            .debug_selector(|| "title-search-gap".to_owned())
                            .flex_none()
                            .w(title_search_gap())
                            .h_full(),
                    )
                })
                .child(
                    div()
                        .id("title-search-slot")
                        .debug_selector(|| "title-search-slot".to_owned())
                        .flex_none()
                        .w(width)
                        .min_w(title_search_min())
                        .max_w(title_search_max())
                        .h(theme::h_ctl())
                        .child(search),
                )
                .into_any_element(),
        )
    }

    /// The search box of whatever the active tab shows.
    fn active_title_search(
        &self,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.pdf_open() {
            return self.pdf_search_box(window, cx);
        }
        if self.project_open() {
            return self.project_search_box(window, cx);
        }
        if self.settings_open() {
            let panel = self.pages.settings.as_ref()?.panel.clone();
            return Some(panel.update(cx, |panel, cx| panel.title_search_box(window, cx)));
        }
        if let Some(search) = self.shown_page_search(cx) {
            return Some(search.into_any_element());
        }
        if self.page_shown() {
            return None;
        }
        let view = self.active_view().clone();
        Some(view.update(cx, |e, cx| e.render_title_search_box(width, window, cx)))
    }
}

/// Narrowest the title search rests at before it hides.
fn title_search_min() -> Pixels {
    theme::scaled_px(160.)
}

/// Widest the title search grows.
fn title_search_max() -> Pixels {
    theme::scaled_px(350.)
}

/// Room kept between the tabs and the search box.
fn title_search_gap() -> Pixels {
    theme::scaled_px(8.)
}

/// Width of `text` in the UI font at the search box's size.
fn placeholder_width(text: &str, window: &Window) -> Pixels {
    let run = gpui::TextRun {
        len: text.len(),
        font: theme::ui_font_at(gpui::FontWeight::NORMAL),
        color: gpui::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(
            gpui::SharedString::from(text.to_owned()),
            theme::fs_14(),
            &[run],
            None,
        )
        .width
}

/// Tabs must leave this much room before a centered search; closer than that, it sits right.
fn title_search_center_gap() -> Pixels {
    theme::scaled_px(20.)
}

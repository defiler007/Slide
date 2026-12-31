// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The lists, the table and the signs by key. Each of them is one stop for Tab, and the arrows go on
//! inside it: a list may have thousands of lines, and Tab still gets to what comes after it.

use egui::{EventFilter, Id, Key, Modifiers, Rect, Response, Role, Sense, Ui, WidgetInfo};

use super::super::ring;

/// How many lines Page Up and Page Down go over.
pub(super) const PAGE: usize = 10;

/// What the keys go through.
#[derive(Clone, Copy)]
pub(super) struct Walk {
    id: Id,
    rect: Rect,
    /// Whether they do now.
    pub(super) has_keys: bool,
}

/// What a list keeps from egui, whose arrows would go to whatever is beside it. Escape is the list's
/// own if there is something to go back to.
const fn keeps(escape: bool) -> EventFilter {
    EventFilter {
        tab: false,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape,
    }
}

/// Moves the keys to a list.
pub(super) fn go_to(ui: &Ui, id: Id) {
    ui.memory_mut(|memory| memory.request_focus_with_filter(id, keeps(false)));
}

/// Whether a key is pressed, which does nothing more then.
pub(super) fn pressed(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}

impl Walk {
    /// What a line of it senses: clicks, but it is no stop for Tab.
    pub(super) const SENSE: Sense = Sense::CLICK;

    /// Makes what is at `rect` a stop for Tab.
    pub(super) fn new(ui: &Ui, id: Id, rect: Rect, (role, name): (Role, &str)) -> Self {
        let all = ui.interact(rect, id, Sense::focusable_noninteractive());
        all.widget_info(|| WidgetInfo::labeled(role, true, name));
        let has_keys = all.has_focus();
        if has_keys {
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, keeps(false)));
        } else {
            ui.data_mut(|data| data.remove::<String>(id));
        }
        Self { id, rect, has_keys }
    }

    /// Whether Escape is pressed. It goes back from here then, and does not close the window.
    pub(super) fn goes_back(self, ui: &Ui) -> bool {
        if !self.has_keys {
            return false;
        }
        ui.memory_mut(|memory| memory.set_focus_lock_filter(self.id, keeps(true)));
        pressed(ui, Key::Escape)
    }

    /// Whether Enter or Space is pressed.
    pub(super) fn takes(self, ui: &Ui) -> bool {
        self.has_keys && [Key::Enter, Key::Space].map(|key| pressed(ui, key)) != [false; 2]
    }

    /// Whether the keys were elsewhere until now. What they are at has to be seen then.
    pub(super) fn came(self, ui: &Ui, place: &str) -> bool {
        self.has_keys
            && ui.data_mut(|data| {
                let last = data.get_temp_mut_or_default::<String>(self.id);
                let came = last != place;
                place.clone_into(last);
                came
            })
    }

    /// Goes among `lines` by their ids, with `arrows` for the one before and the one after. `at` is
    /// where the keys are: at the first, if they are at none of these. Whether they came there now.
    pub(super) fn among<'a>(
        self,
        ui: &Ui,
        lines: impl Iterator<Item = &'a str>,
        at: &mut String,
        arrows: [Key; 2],
    ) -> bool {
        if !self.has_keys {
            return false;
        }
        let lines: Vec<&str> = lines.collect();
        let last = lines.len().saturating_sub(1);
        let now = lines.iter().position(|line| line == at).unwrap_or(0);
        let ways = [
            (arrows[0], now.saturating_sub(1)),
            (arrows[1], now + 1),
            (Key::PageUp, now.saturating_sub(PAGE)),
            (Key::PageDown, now + PAGE),
            (Key::Home, 0),
            (Key::End, last),
        ];
        let way = ways.into_iter().find(|(key, _)| pressed(ui, *key));
        let Some(line) = lines.get(way.map_or(now, |(_, to)| to.min(last))) else {
            // Nothing is in it.
            ring(ui.painter(), ui.visuals(), self.rect);
            return false;
        };
        (*line).clone_into(at);
        self.came(ui, line)
    }

    /// Shows that the keys are at this line.
    pub(super) fn mark(self, ui: &Ui, line: &Response) {
        ring(ui.painter(), ui.visuals(), line.rect);
        self.tell(line);
    }

    /// Has who hears the screen hear this line.
    pub(super) fn tell(self, line: &Response) {
        line.ctx.accesskit_node_builder(self.id, |all| {
            all.set_active_descendant(line.id.accesskit_id());
        });
    }
}

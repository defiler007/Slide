// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! How the project writes numbers and dates: for everyone in it the same, or as on the computer of
//! each. An administrator chooses it on the page of the setup.

use arke_project::{DateOrder, NumberStyle, OtherNumber};
use gpui::{AnyElement, ClickEvent, Context, SharedString, div, prelude::*};

use super::choices::Choices;
use super::{ProjectPane, shown_title, spoken};
use crate::components::{Button, ButtonVariant};
use crate::theme;

/// The signs for decimals and thousands to choose from.
const NUMBERS: [(char, char); 4] = [(',', '.'), ('.', ','), (',', '\u{a0}'), ('.', '’')];
const DATES: [(DateOrder, char); 5] = [
    (DateOrder::DayMonthYear, '/'),
    (DateOrder::DayMonthYear, '.'),
    (DateOrder::DayMonthYear, '-'),
    (DateOrder::MonthDayYear, '/'),
    (DateOrder::YearMonthDay, '-'),
];
/// How many answers are named before the format changes. The rest is counted.
const NAMED: usize = 12;

/// `one` and the others like it that can be chosen, with `one` among them in any case.
fn offered<T>(
    all: impl Iterator<Item = NumberStyle>,
    one: Option<NumberStyle>,
    look: impl Fn(&NumberStyle) -> T,
) -> Vec<NumberStyle>
where
    T: PartialEq,
{
    let mut all: Vec<_> = all.collect();
    if let Some(one) = one {
        match all.iter_mut().find(|style| look(style) == look(&one)) {
            Some(same) => *same = one,
            None => all.push(one),
        }
    }
    all
}

impl ProjectPane {
    /// Writes numbers as the project does by now. Not while something is typed that was begun in
    /// the other way: that is read as it was begun.
    pub(super) fn sync_numbers(&mut self) {
        if self.rule_edit.is_none() {
            let style = self.project.as_ref().and_then(|held| held.state.numbers);
            self.tables.write_in(style);
        }
    }

    pub(super) fn number_format_rows(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let project = self.project.as_ref()?;
        if project.state.library.is_some() {
            return None;
        }
        let [_, now] = self.setup_numbers;
        let base = now.unwrap_or_else(|| self.tables.sheet());
        let muted = |text: String| div().text_color(theme::text_muted()).child(text);
        let own = now.is_none();
        let row = div().flex().flex_wrap().gap(theme::s_4());
        let name = t!("project.setup_numbers");
        let row = spoken::one_of("setup-numbers", row, name.clone());
        let label = t!("project.setup_numbers_own").into_owned();
        let own_chip = Self::format_chip("setup-numbers-own".into(), label, own, None, cx);
        let mut numbers = Choices::new(row).choice(own_chip, own);
        let all = NUMBERS.into_iter().map(|(decimal, group)| NumberStyle {
            decimal,
            group,
            ..base
        });
        for (ix, style) in offered(all, now, number_look).into_iter().enumerate() {
            let on = now.is_some_and(|now| number_look(&now) == number_look(&style));
            let id = format!("setup-numbers-{ix}");
            let chip = Self::format_chip(id, style.sample_number(), on, Some(style), cx);
            numbers = numbers.choice(chip, on);
        }
        let mut form = div()
            .debug_selector(|| "setup-number-format".to_owned())
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(muted(name.into_owned()))
            .child(numbers);
        if now.is_some() {
            let row = div().flex().flex_wrap().gap(theme::s_4());
            let name = t!("project.setup_dates");
            let mut dates = Choices::new(spoken::one_of("setup-dates", row, name.clone()));
            let all = DATES.into_iter();
            let all = all.map(|(order, date)| NumberStyle {
                order,
                date,
                ..base
            });
            let all = offered(all, now, NumberStyle::sample_date);
            for (ix, style) in all.into_iter().enumerate() {
                let on = style.sample_date() == base.sample_date();
                let id = format!("setup-dates-{ix}");
                let chip = Self::format_chip(id, style.sample_date(), on, Some(style), cx);
                dates = dates.choice(chip, on);
            }
            form = form.child(muted(name.into_owned())).child(dates);
        }
        let about = t!("project.setup_numbers_desc").to_string();
        let about = div().text_color(theme::text_subtle()).child(about);
        Some(form.child(about).into_any_element())
    }

    fn format_chip(
        id: String,
        label: String,
        on: bool,
        style: Option<NumberStyle>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(SharedString::from(id.clone()))
            .map(|chip| spoken::choice(chip, on, || label.clone()))
            .debug_selector(move || id)
            .px(theme::s_8())
            .py(theme::s_4())
            .rounded(theme::r_8())
            .border_1()
            .border_color(theme::line_strong())
            .cursor_pointer()
            .hover(|d| d.bg(theme::wash()))
            .when(on, |d| {
                d.bg(theme::signal_wash()).border_color(theme::signal())
            })
            .child(label)
            .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                pane.setup_numbers[1] = style;
                cx.notify();
            }))
    }

    /// Before the setup is saved: whether it has to be asked first, as formulas will take some
    /// answers for other numbers.
    pub(super) fn ask_numbers(&mut self, cx: &mut Context<Self>) -> bool {
        let [was, now] = self.setup_numbers;
        if was == now {
            return false;
        }
        let others = arke_project::other_numbers(&self.lists, now.as_ref());
        if others.is_empty() {
            return false;
        }
        self.other_numbers = others;
        cx.notify();
        true
    }

    pub(super) fn render_other_numbers(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.other_numbers.is_empty() {
            return None;
        }
        let asked = t!("project.setup_numbers_ask").to_string();
        let line = |other: &OtherNumber| {
            let list = self.lists.iter().find(|(path, _)| *path == other.path);
            let title = list.map_or_default(|(path, list)| shown_title(path, list));
            div().child(format!("{title} · {}: {}", other.code, other.text))
        };
        let more = self.other_numbers.len().saturating_sub(NAMED);
        let more = (more > 0).then(|| {
            let said = t!("project.setup_numbers_more", count = more).to_string();
            div().text_color(theme::text_muted()).child(said)
        });
        let yes = Button::new(
            "setup-numbers-yes",
            t!("project.setup_numbers_yes").to_string(),
        )
        .key_stop()
        .variant(ButtonVariant::Primary)
        .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
            pane.menu_keys.answered();
            pane.other_numbers.clear();
            pane.save_setup(window, cx);
        }));
        let no = Button::new("setup-numbers-no", t!("project.cancel").to_string())
            .key_stop()
            .track_focus(&self.menu_keys.first)
            .on_click(cx.listener(|pane, _: &ClickEvent, _, cx| {
                pane.other_numbers.clear();
                cx.notify();
            }));
        let card = spoken::dialog(div().id("setup-numbers-card"), asked.clone())
            .debug_selector(|| "setup-numbers-card".to_owned())
            .track_focus(&self.menu_keys.card)
            .occlude()
            .w(theme::scaled_px(420.))
            .max_w_full()
            .p(theme::s_16())
            .rounded(theme::r_8())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .child(asked)
            .children(self.other_numbers.iter().take(NAMED).map(line))
            .children(more)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::s_8())
                    .child(yes)
                    .child(no),
            );
        let over = div().id("setup-numbers-over").absolute().inset_0();
        let over = over.flex().items_center().justify_center().child(card);
        Some(over.into_any_element())
    }
}

/// What the numbers of a style look like, whichever kind of space it has in them.
fn number_look(style: &NumberStyle) -> String {
    let sample = style.sample_number();
    let plain = |sign: char| if sign.is_whitespace() { ' ' } else { sign };
    sample.chars().map(plain).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_in_use_is_always_among_those_to_choose_from() {
        let all = || {
            NUMBERS.into_iter().map(|(decimal, group)| NumberStyle {
                decimal,
                group,
                ..NumberStyle::default()
            })
        };
        let french = NumberStyle {
            decimal: ',',
            group: '\u{202f}',
            ..NumberStyle::default()
        };
        let offer = offered(all(), Some(french), number_look);
        assert_eq!(offer.len(), NUMBERS.len(), "it is the one with spaces");
        assert_eq!(offer[2], french);
        let rare = NumberStyle {
            decimal: '.',
            group: '\u{a0}',
            ..NumberStyle::default()
        };
        assert_eq!(offered(all(), Some(rare), number_look).last(), Some(&rare));
        assert_eq!(offered(all(), None, number_look).len(), NUMBERS.len());
        assert!(all().all(|style| style.is_sound()));
    }
}

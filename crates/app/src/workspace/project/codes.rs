// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The box that gives the steps of the open checklist other codes, once it was seen which.

use arke_project::{Checklist, ChecklistRight, NewCode, Renumber};
use gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, Focusable as _, Window, div,
    prelude::*,
};

use super::library::{LibraryBox, OpenBox, failed, muted, row_of};
use super::{ProjectPane, Unsaved, actor, grown_project_field, shown_title};
use crate::a11y::A11yExt as _;
use crate::components::{Button, Segmented, segment};
use crate::keynav::KeyStop as _;
use crate::text_input::TextInput;
use crate::theme;

/// What is chosen in the box.
pub(super) struct CodesPage {
    /// What the codes begin with.
    pub(super) begin: Entity<TextInput>,
    /// `None` until one is chosen: only the steps that need another code, if there are any.
    which: Option<Renumber>,
}

impl CodesPage {
    fn which(&self, list: &Checklist) -> Renumber {
        self.which.unwrap_or_else(|| {
            let begin = arke_project::code_begin(list);
            if arke_project::new_codes(list, &begin, Renumber::Gaps).is_empty() {
                Renumber::All
            } else {
                Renumber::Gaps
            }
        })
    }
}

impl ProjectPane {
    /// Opens the box, with only the steps that need another code if there are any.
    pub(super) fn open_codes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.box_busy()
            || self.author_refused(ChecklistRight::EditSteps, cx)
            || !self.finish_cell(cx)
        {
            return;
        }
        // A field saves when it loses the focus.
        window.focus(&self.focus, cx);
        let Some(list) = &self.checklist else {
            return;
        };
        let begin = if list.code_begin.is_empty() {
            self.recommended_code(list)
        } else {
            list.code_begin.clone()
        };
        let begin = cx.new(|cx| {
            let mut input = TextInput::new(t!("project.codes_begin").to_string(), cx).key_stop();
            input.set_text(begin, cx);
            input
        });
        window.focus(&begin.focus_handle(cx), cx);
        let shows = LibraryBox::Codes(CodesPage { begin, which: None });
        self.library_box = Some(OpenBox::new(shows, window, cx));
        cx.notify();
    }

    /// What the codes of a checklist best begin with: what its title does.
    fn recommended_code(&self, list: &Checklist) -> String {
        let title = self
            .checklist_path
            .as_ref()
            .map_or_else(|| list.title.clone(), |path| shown_title(path, list));
        arke_project::recommended_code(&title)
    }

    /// What the box would do now: nothing yet if no code can begin with what is typed.
    fn codes_to_give(&self, page: &CodesPage, cx: &gpui::App) -> Option<Vec<NewCode>> {
        let begin = arke_project::clean_code_begin(page.begin.read(cx).text())?;
        let list = self.checklist.as_ref()?;
        Some(arke_project::new_codes(list, &begin, page.which(list)))
    }

    pub(super) fn give_codes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.author_refused(ChecklistRight::EditSteps, cx) {
            return;
        }
        // A code that is still being saved would come back over the new one.
        let (Some(path), Some(list), 0) = (
            self.checklist_path.clone(),
            &self.checklist,
            self.wording_saves,
        ) else {
            return;
        };
        let Some(open) = self.library_box.as_ref().filter(|open| !open.busy) else {
            return;
        };
        let LibraryBox::Codes(page) = &open.shows else {
            return;
        };
        if self
            .codes_to_give(page, cx)
            .is_none_or(|codes| codes.is_empty())
        {
            return;
        }
        let (begin, which) = (page.begin.read(cx).text().to_owned(), page.which(list));
        // What was typed before goes first: it would overwrite the new codes.
        let unsaved = self.unsaved(cx);
        let saves = unsaved.is_some();
        if let Some(open) = &mut self.library_box {
            open.busy = true;
            open.error = None;
        }
        let who = actor(cx);
        let saving = self.begin_change();
        cx.spawn_in(window, async move |this, cx| {
            let (done, refused, change) = cx
                .background_spawn({
                    let path = path.clone();
                    async move {
                        let mut change = None;
                        let (done, refused) = Unsaved::save_first(unsaved, || {
                            let done;
                            (done, change) = arke_project::recorded(&path, || {
                                arke_project::renumber_steps(&path, &begin, which, &who)
                            });
                            done
                        });
                        (done, refused, change)
                    }
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.end_change(saving.as_ref(), change, ChecklistRight::EditSteps);
                pane.keep_refused(refused, cx);
                if saves && done.is_err() {
                    pane.reload(window, cx);
                }
                let done = done.map(|list| {
                    if pane.checklist_path.as_ref() == Some(&path) {
                        // They show the codes from before.
                        pane.step_codes.clear();
                        pane.show_edited(path, list, window, cx);
                    }
                });
                pane.box_done(done, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn codes_rows(
        &self,
        page: &CodesPage,
        busy: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Button>) {
        let Some(list) = &self.checklist else {
            return (Vec::new(), Vec::new());
        };
        let typed = page.begin.read(cx).text().trim().to_owned();
        let focused = page.begin.focus_handle(cx).is_focused(window);
        let mut rows = vec![
            Self::codes_choice(page.which(list), busy, cx),
            muted(t!("project.codes_begin").into_owned()),
            grown_project_field(&page.begin, focused, 120., 280., window, cx)
                .debug_selector(|| "codes-begin".to_owned())
                .into_any_element(),
        ];
        let recommended = self.recommended_code(list);
        if typed == recommended {
            rows.push(muted(t!("project.codes_is_recommended").into_owned()));
        } else {
            let input = page.begin.clone();
            let label = t!("project.codes_recommended", code = recommended).into_owned();
            rows.push(row_of(vec![
                Button::new("codes-recommended", label)
                    .key_stop()
                    .disabled(busy)
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        input.update(cx, |input, cx| input.set_text(recommended.clone(), cx));
                        cx.notify();
                    })),
            ]));
        }
        let codes = self.codes_to_give(page, cx);
        match &codes {
            None => rows.push(failed(&t!("project.codes_wrong"))),
            Some(codes) if codes.is_empty() => {
                rows.push(muted(t!("project.codes_none").into_owned()));
            }
            Some(codes) => {
                rows.push(muted(
                    t!("project.codes_count", count = codes.len()).into_owned(),
                ));
                rows.extend(codes.iter().map(|new| Self::code_row(list, new)));
                rows.push(muted(t!("project.codes_follow").into_owned()));
                if !self.is_library() && (list.library.is_some() || !list.taken.is_empty()) {
                    rows.push(muted(t!("project.codes_library").into_owned()));
                }
            }
        }
        let none = codes.is_none_or(|codes| codes.is_empty());
        let give = Button::new("codes-give", t!("project.codes_give").to_string())
            .disabled(busy || none || self.wording_saves > 0)
            .on_click(cx.listener(|pane, _: &ClickEvent, window, cx| {
                pane.give_codes(window, cx);
            }));
        (rows, vec![give])
    }

    /// Which steps get another code.
    fn codes_choice(now: Renumber, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let choices = [
            ("codes-gaps", t!("project.codes_gaps"), Renumber::Gaps),
            ("codes-all", t!("project.codes_all"), Renumber::All),
        ];
        let choices = choices.map(|(id, label, which)| {
            let on = which == now;
            let choice = div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .a11y(gpui::Role::RadioButton, label.clone().into_owned())
                .aria_toggled(crate::a11y::toggled(on))
                .a11y_disabled(busy)
                .key_stop()
                .px(theme::s_12())
                .py(theme::s_4())
                .child(label.into_owned());
            segment(choice, on, theme::text_muted()).when(!on && !busy, |choice| {
                choice
                    .cursor_pointer()
                    .on_click(cx.listener(move |pane, _: &ClickEvent, _, cx| {
                        if let Some(LibraryBox::Codes(page)) =
                            pane.library_box.as_mut().map(|open| &mut open.shows)
                        {
                            page.which = Some(which);
                            cx.notify();
                        }
                    }))
            })
        });
        let row = div()
            .flex()
            .child(Segmented::new().flex_wrap().children(choices));
        super::spoken::one_of("codes-which", row, t!("project.codes_title")).into_any_element()
    }

    /// The code a step has and the one it gets, with what it says.
    fn code_row(list: &Checklist, new: &NewCode) -> AnyElement {
        let was = if new.was.trim().is_empty() {
            t!("project.codes_blank").into_owned()
        } else {
            new.was.clone()
        };
        let text = list.step(&new.step_id).map_or("", |step| &step.text);
        let id = format!("codes-new-{}", new.step_id);
        div()
            .debug_selector(move || id)
            .flex()
            .gap(theme::s_8())
            .child(
                div()
                    .flex_none()
                    .max_w(gpui::relative(0.6))
                    .child(format!("{was} → {}", new.code)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme::text_muted())
                    .child(text.lines().next().unwrap_or_default().to_owned()),
            )
            .into_any_element()
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The name and the icon of this program, where WordCraft would show its own.
//!
//! WordCraft has its name in its code, so what it says is changed afterwards. Its About page is
//! kept as it is but for the first tab, which says what this program is and what it is built on.

use std::collections::HashMap;

use craft::ui::patterns::form_dialogs::{
    AboutAppTab, AboutInfo, AboutLayout, AboutLicense, AboutLink, AboutTab, HostedAbout,
};
use egui::{ViewportCommand, ViewportId};
use wordcraft_ui_egui::{WordApp, credits};

pub(crate) const NAME: &str = "Slide Reports";

/// The version of the Slide it was built with for release (`cargo xtask build`).
pub(crate) const VERSION: &str = match option_env!("SLIDE_VERSION") {
    Some(version) => version,
    None => "development build",
};
/// WordCraft's name of the tab about its dictionaries.
const LANGUAGE_DATA: &str = "languageData";

/// The icon of the windows.
pub(crate) fn icon() -> Option<egui::IconData> {
    let png = include_bytes!(concat!(env!("OUT_DIR"), "/icon.png"));
    eframe::icon_data::from_png_bytes(png)
        .inspect_err(|why| log::warn!("icon: {why}"))
        .ok()
}

/// The title of a window with this program's name, if it has WordCraft's.
fn retitled(title: &str) -> Option<String> {
    let document = title.strip_suffix("WordCraft")?;
    (document.is_empty() || document.ends_with(" - ")).then(|| format!("{document}{NAME}"))
}

/// Puts the right name on all windows. WordCraft says a title once each time it changes.
///
/// X11 does not tell what the titles are, so there they stay WordCraft's.
pub(crate) fn name_windows(ctx: &egui::Context) {
    let wrong: Vec<(ViewportId, String)> = ctx.input(|input| {
        let windows = input.raw.viewports.iter();
        let wrong = windows.filter_map(|(id, window)| {
            let title = window.title.as_deref()?;
            Some((*id, retitled(title)?))
        });
        wrong.collect()
    });
    for (window, title) in wrong {
        ctx.send_viewport_cmd_to(window, ViewportCommand::Title(title));
    }
}

/// The About page of this program, in the place of WordCraft's.
#[derive(Default)]
pub(crate) struct About {
    /// The opening that is ours, in each window.
    ours: HashMap<ViewportId, u64>,
}

impl About {
    pub(crate) fn step(&mut self, app: &mut WordApp) {
        let window = app.active_viewport();
        let host = app.dialog_host_mut();
        let mut open = host.open_dialogs().into_iter();
        let about = open.rfind(|dialog| host.get_by_id::<HostedAbout>(dialog.id).is_some());
        let Some(about) = about else {
            self.ours.remove(&window);
            return;
        };
        let Some(serial) = host.open_serial(about.id) else {
            return;
        };
        if self.ours.insert(window, serial) == Some(serial) {
            return;
        }
        let asked = about.fields.as_ref().and_then(|fields| fields.get("tab"));
        let asked = asked.and_then(|tab| tab.as_str());
        if let Some(page) = host.get_mut::<HostedAbout>() {
            *page = ours(tab(asked));
        }
    }
}

/// The tab of a name that WordCraft gives it.
fn tab(name: Option<&str>) -> AboutTab {
    match name {
        Some("contributors") => AboutTab::Contributors,
        Some("models") => AboutTab::Models,
        Some(LANGUAGE_DATA) => AboutTab::App(0),
        _ => AboutTab::About,
    }
}

fn ours(tab: AboutTab) -> HostedAbout {
    HostedAbout::new(info(), credits::credits())
        .licenses(licenses())
        .app_tab(language_data())
        .layout(AboutLayout::Listed)
        .tab(tab)
}

fn info() -> AboutInfo {
    let what = "Documents that show what is in Slide's checklists.\n\
                Built on WordCraft, the word processor of the ArtCraft team.";
    AboutInfo::new(NAME, what, VERSION)
        .links([
            AboutLink::new("igtoolbox.com", "https://igtoolbox.com"),
            AboutLink::new(
                "Slide: github.com/defiler007/Slide",
                "https://github.com/defiler007/Slide",
            ),
            AboutLink::new(
                "WordCraft: github.com/storytold/wordcraft",
                "https://github.com/storytold/wordcraft",
            ),
        ])
        .built_with(
            "Slide Reports: AGPL-3.0-only. Copyright (C) 2026 Slide contributors.\n\
             WordCraft: MIT OR Apache-2.0. Copyright (c) 2026 ArtCraft Team and the WordCraft \
             contributors."
                .to_owned(),
        )
}

fn licenses() -> Vec<AboutLicense> {
    let texts = [
        ("Slide Reports: AGPL-3.0", include_str!("../../../LICENSE")),
        ("Slide Reports: notices", include_str!("../../../NOTICE")),
        (
            "WordCraft: MIT",
            include_str!("../../LICENSES/WordCraft-MIT.txt"),
        ),
        (
            "WordCraft: Apache-2.0",
            include_str!("../../LICENSES/WordCraft-Apache-2.0.txt"),
        ),
        (
            "WordCraft: notices",
            include_str!("../../LICENSES/WordCraft-NOTICE.txt"),
        ),
        (
            "craft-libs: notices",
            include_str!("../../LICENSES/craft-libs-NOTICE.txt"),
        ),
        ("Font: Hack", include_str!("../../LICENSES/Font-Hack.txt")),
        ("Font: Inter", include_str!("../../LICENSES/Font-Inter.txt")),
        (
            "Font: JetBrains Mono",
            include_str!("../../LICENSES/Font-JetBrainsMono.txt"),
        ),
        (
            "Font: Noto Emoji",
            include_str!("../../LICENSES/Font-NotoEmoji.txt"),
        ),
        (
            "Font: Source Sans 3",
            include_str!("../../LICENSES/Font-SourceSans3.txt"),
        ),
        (
            "Font: Source Serif 4",
            include_str!("../../LICENSES/Font-SourceSerif4.txt"),
        ),
        (
            "Font: Ubuntu",
            include_str!("../../LICENSES/Font-Ubuntu.txt"),
        ),
        (
            "Theme: Gruvbox",
            include_str!("../../LICENSES/Theme-Gruvbox.txt"),
        ),
        ("Theme: Nord", include_str!("../../LICENSES/Theme-Nord.txt")),
        (
            "Theme: One Dark (syntax)",
            include_str!("../../LICENSES/Theme-OneDark-syntax.txt"),
        ),
        (
            "Theme: One Dark (user interface)",
            include_str!("../../LICENSES/Theme-OneDark-ui.txt"),
        ),
        (
            "Theme: Solarized",
            include_str!("../../LICENSES/Theme-Solarized.txt"),
        ),
        (
            "Theme: Tokyo Night",
            include_str!("../../LICENSES/Theme-TokyoNight.txt"),
        ),
    ];
    texts
        .map(|(name, text)| AboutLicense::new(name, text))
        .into()
}

/// What WordCraft's own page says of its dictionaries, which has to be said here too.
fn language_data() -> AboutAppTab {
    let texts = wordcraft_engine::packs::licence_texts();
    AboutAppTab::new(LANGUAGE_DATA, "Language data", move |ui| {
        ui.label("The spelling and hyphenation data, and their licences.");
        for (title, text) in &texts {
            ui.strong(title);
            ui.label(text);
        }
    })
}

/// The name of the person at this computer, without the name of the computer.
pub(crate) fn person() -> String {
    let account = reports_cells::account_name();
    account.rsplit('\\').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;

    #[test]
    fn titles_get_the_name_of_this_program() {
        let titled = |title: &str| retitled(title);
        assert_eq!(titled("WordCraft").unwrap(), "Slide Reports");
        assert_eq!(
            titled("Letter • - WordCraft").unwrap(),
            "Letter • - Slide Reports"
        );
        assert_eq!(titled("Letter - Slide Reports"), None);
        // A document may have that name itself.
        assert_eq!(titled("About WordCraft"), None);
        assert_eq!(
            titled("WordCraft - WordCraft").unwrap(),
            "WordCraft - Slide Reports"
        );
    }

    #[test]
    fn the_page_opens_on_the_tab_that_was_asked_for() {
        for name in ["about", "contributors", "models", LANGUAGE_DATA] {
            let mut host = craft::ui::dialog::DialogHost::default();
            host.open(ours(tab(Some(name))));
            let open = host.open_dialogs();
            assert_eq!(open[0].fields.as_ref().unwrap()["tab"], name);
        }
    }

    #[test]
    fn the_icon_is_whole() {
        let icon = icon().unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}

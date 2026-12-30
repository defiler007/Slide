// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Backups keep the flat settings format. Presence, not a second manifest or a value's
//! difference from its default, tells us what a file can restore.

use std::collections::BTreeSet;
use std::mem::swap;
use std::path::PathBuf;

use serde_json::{Map, Value};

use super::file::decode_noting;
use super::{OLD_TAB_SWITCH, OLD_THIS_PC_COLLAPSED, Settings, downgrade_material};
use crate::slide_tags as tags;

/// Why exporting or importing a settings backup failed. Display is the reason shown in the
/// Backup card.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BackupError {
    /// Settings could not be serialized.
    #[error("{0}")]
    Serialize(#[source] serde_json::Error),
    /// The file to import does not exist.
    #[error("{}", t!("backup.missing"))]
    Missing {
        /// The file that was asked for.
        path: PathBuf,
    },
    /// The file to import could not be read.
    #[error("{source}")]
    Read {
        /// The file being read.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The export could not be written.
    #[error("{source}")]
    Write {
        /// The file being written.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not JSON.
    #[error("{}", t!("backup.not_json"))]
    NotJson(#[source] serde_json::Error),
    /// The file is JSON but not Arke settings.
    #[error("{}", t!("backup.not_arke"))]
    NotArke,
    /// The file looks like Arke settings but a field does not fit.
    #[error("{}", t!("backup.broken", error = .0))]
    Broken(#[source] serde_json::Error),
    #[error("{}", t!("backup.invalid_tags"))]
    InvalidTags,
    #[error("{}", t!("backup.not_ready"))]
    NotReady,
}

/// Marker in exported files so import only accepts Arke settings, not arbitrary JSON.
pub(super) const EXPORT_MARK: &str = "arke_settings_export";

pub(super) const TAGS_KEY: &str = "slide_file_tags";
pub(crate) type Selection = BTreeSet<Section>;

pub(crate) struct Backup {
    settings: Settings,
    present: BTreeSet<String>,
    pub(crate) tags: Option<tags::Snapshot>,
}

/// One list for writing, offering checkboxes and moving values in both directions. Like
/// `settings/read.rs`, destructure exhaustively: a new setting needs an explicit privacy choice.
macro_rules! sections {
    ($($section:ident: [$($key:ident)*],)* ; local: ($($local:ident)*)) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum Section {
            $($section,)*
            Other,
            Tags,
        }

        impl Section {
            pub(crate) fn for_export(settings: &Settings) -> Selection {
                let mut all = Selection::from([$(Self::$section,)* Self::Tags]);
                if !settings.other.is_empty() {
                    all.insert(Self::Other);
                }
                all
            }
        }

        impl Backup {
            pub(crate) fn available(&self) -> Selection {
                let mut available = Selection::new();
                $(
                    if [$(stringify!($key)),*].iter().any(|k| self.present.contains(*k)) {
                        available.insert(Section::$section);
                    }
                )*
                if !self.settings.other.is_empty() {
                    available.insert(Section::Other);
                }
                if self.tags.is_some() {
                    available.insert(Section::Tags);
                }
                available
            }

            /// The same operation undoes the import. An unrelated edit, even to an absent
            /// field of a selected section in a sparse or older backup, stays untouched.
            pub(crate) fn exchange_settings(&mut self, current: &mut Settings, selected: &Selection) {
                let Settings {
                    version: _, other: _, kept: _, $($($key: _,)*)* $($local: _,)*
                } = current;
                $(
                    if selected.contains(&Section::$section) {
                        $(
                            if self.present.contains(stringify!($key)) {
                                swap(&mut current.$key, &mut self.settings.$key);
                                swap_kept(stringify!($key), &mut current.kept, &mut self.settings.kept);
                            }
                        )*
                    }
                )*
                if selected.contains(&Section::Other) {
                    swap(&mut current.other, &mut self.settings.other);
                    swap(&mut current.version, &mut self.settings.version);
                }
            }
        }

        // Never serialize excluded paths, even to a temporary value. A non-UTF-8 path
        // in a session or another section must not prevent exporting e.g. shortcuts.
        fn selected_fields(settings: &Settings, selected: &Selection) -> serde_json::Result<Map<String, Value>> {
            let mut object = if selected.contains(&Section::Other) {
                settings.other.clone()
            } else {
                Map::new()
            };
            object.insert("version".into(), settings.version.into());
            $(
                if selected.contains(&Section::$section) {
                    $(
                        object.insert(stringify!($key).into(), serde_json::to_value(&settings.$key)?);
                    )*
                }
            )*
            // The entries of the lists that this version can't read, as in the settings file.
            for (key, kept) in &settings.kept {
                if let Some(Value::Array(list)) = object.get_mut(key) {
                    for (at, entry) in kept {
                        list.insert((*at).min(list.len()), entry.clone());
                    }
                }
            }
            Ok(object)
        }
    };
}

/// List entries kept unread, as in [`Settings::kept`].
type Kept = std::collections::BTreeMap<String, Vec<(usize, Value)>>;

/// The unread entries of the list `key` go with the list.
fn swap_kept(key: &str, a: &mut Kept, b: &mut Kept) {
    let (of_a, of_b) = (a.remove(key), b.remove(key));
    a.extend(of_b.map(|kept| (key.to_owned(), kept)));
    b.extend(of_a.map(|kept| (key.to_owned(), kept)));
}

sections! {
    General: [language start_location start_folder start_workspace keep_running tray_icon update_channel_choice update_auto
        whats_new_auto remember_folders remember_commands],
    Appearance: [theme dark_shade density accent tint selection_tint selection_tint_color
        selection_outline selection_outline_width selection_outline_color material font font_weight text_size
        background_image background_opacity file_icons ui_scale pane_bar_order pane_bar_hidden
        nav_hidden nav_sidebar_top nav_pane_bar],
    Browsing: [preview_pane nav_scope swipe_nav show_hidden show_extensions show_thumbnails
        system_icons_tabs network_thumbnails status_marks sort_by sort_descending folders default_view default_icon_size
        remember_folder_views double_click_up folder_sizes hide_dotfiles show_protected
        single_click pdf_in_app archives_as_folders point_to_select show_checkboxes status_chip
        project_user_name project_initials project_libraries project_open_here project_checklist_open
        project_tree_width project_tree_columns project_tree_sort project_tree_sort_desc
        project_tree_group project_tree_column_widths project_tree_sized_columns project_windows project_recent_colors
        project_sign_admin project_sign_author project_sign_preparer project_sign_reviewer project_sign_viewer
        project_tick_admin project_tick_author project_tick_preparer project_tick_reviewer project_tick_viewer
        group_rows group_by group_folders_own details_tree full_dates show_modified show_created
        column_widths preview_width preview_room preview_split preview_info_hidden look_width
        look_height video_volume video_muted column_view_widths show_type show_size show_tags
        show_extension show_attributes show_link_target show_dimensions show_length show_bitrate column_order
        decimal_sizes kb_sizes],
    Tabs: [tab_layout tab_strip_place one_tab_per_folder double_click_closes_tab new_tab new_tab_folder last_tab
        single_window],
    Sidebar: [home_recent_files home_hidden home_folded sidebar_collapsed sidebar_peek sidebar_peek_edge sidebar_follow
        collapsed_sections hidden_sections hidden_places place_order sidebar_order sidebar_foot sidebar_width sidebar_split],
    Operations: [fast_recycle fast_copy drag_default confirm_recycle warn_extension_change
        queue_same_drive verify_copies],
    Search: [search_default global_search search_skip_build_dirs search_history search_network
        search_network_auto search_network_excluded search_skipped_drives search_excluded
        search_defaults_added_back],
    Menus: [menu_hidden menu_order menu_layout menu_pinned menu_pin_owners menu_pin_verbs menu_pin_types
        menu_pin_seen expand_more_options copy_path_style],
    Shortcuts: [shortcuts],
    Favorites: [pinned favorite_files favorites recycle_pinned favorite_names
        favorite_groups favorite_icons],
    Network: [remote_places place_names],
    Programs: [external_preview external_preview_switch external_copy open_with_extra commands],
    Integration: [open_folders_in_arke win_e_opens_arke autostart start_menu project_file_type],
    ; local: (recent_commands quick_access_seen net_places_removed insecure_http dav_redirects
        update_route redirection_guard_by_policy taskbar_pins_id mft_list more_options_rows
        layout_tip_seen pin_hint_seen update_checked update_dismissed whats_new_seen
        whats_new_previewed start_menu_offered onboarding_done onboarding_offered own_sign_ins
        tags tags_on tag_names)
}

pub(crate) fn export_json(
    settings: &Settings,
    selected: &Selection,
    tags: Option<&tags::Snapshot>,
) -> Result<Vec<u8>, BackupError> {
    let mut object = selected_fields(settings, selected).map_err(BackupError::Serialize)?;
    if selected.contains(&Section::Tags) {
        let tags = tags.ok_or(BackupError::NotReady)?;
        object.insert(
            TAGS_KEY.into(),
            tags.json().map_err(BackupError::Serialize)?,
        );
    }
    if object.len() <= 1 {
        return Err(BackupError::NotArke);
    }
    object.insert(EXPORT_MARK.into(), 1.into());
    let mut value = Value::Object(object);
    downgrade_material(&mut value);
    serde_json::to_vec_pretty(&value).map_err(BackupError::Serialize)
}

impl Backup {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, BackupError> {
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        let Value::Object(mut object) =
            serde_json::from_slice(bytes).map_err(BackupError::NotJson)?
        else {
            return Err(BackupError::NotArke);
        };
        // Accept both marked exports and an ordinary settings.json from before exports.
        match object.get(EXPORT_MARK) {
            Some(mark) if mark.as_u64() == Some(1) => {}
            None if object.contains_key("tab_layout") && object.contains_key("density") => {}
            _ => return Err(BackupError::NotArke),
        }
        let tags = object
            .remove(TAGS_KEY)
            .map(|v| tags::Snapshot::parse(v).ok_or(BackupError::InvalidTags))
            .transpose()?;
        let version = object.get("version").and_then(Value::as_u64).unwrap_or(0);
        let mut present: BTreeSet<_> = object.into_iter().map(|(key, _)| key).collect();
        // Migrations can introduce a field under a different name. Do not treat the defaults
        // filled by the settings decoder as evidence that a field was in the file.
        if version == 0 {
            for (old, new) in [
                (OLD_TAB_SWITCH, "single_window"),
                (OLD_THIS_PC_COLLAPSED, "collapsed_sections"),
                ("menu_pinned", "menu_pin_owners"),
                #[cfg(windows)]
                ("use_teracopy", "external_copy"),
                #[cfg(windows)]
                ("space_quicklook", "external_preview"),
            ] {
                if present.contains(old) {
                    present.insert(new.into());
                }
            }
        }
        if version < 3 && present.contains("menu_order") {
            present.insert("menu_layout".into());
        }
        let (settings, unread) = decode_noting(bytes).map_err(BackupError::Broken)?;
        // What can't be read has its default there, which nobody chose.
        for key in &unread {
            present.remove(key);
        }
        let backup = Self {
            settings,
            present,
            tags,
        };
        if backup.available().is_empty() {
            return Err(BackupError::NotArke);
        }
        Ok(backup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Density, ThemeMode};

    #[test]
    fn selected_export_omits_private_data_and_unselected_sections() {
        let settings = Settings {
            pinned: vec!["private".into()],
            recent_commands: vec!["private".into()],
            insecure_http: vec!["private".into()],
            net_places_removed: vec!["private".into()],
            external_copy: "private".into(),
            ..Settings::default()
        };
        let selected = Selection::from([Section::Appearance]);
        let bytes = export_json(&settings, &selected, None).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(value.get("theme").is_some());
        assert!(!value.to_string().contains("private"));
        assert_eq!(Backup::parse(&bytes).unwrap().available(), selected);
        let mut all = Section::for_export(&settings);
        all.remove(&Section::Tags);
        let bytes = export_json(&settings, &all, None).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        for k in [
            "recent_commands",
            "net_places",
            "insecure_http",
            "dav_redirects",
            "properties_window",
            "update_route",
            "quick_access_seen",
            TAGS_KEY,
        ] {
            assert!(value.get(k).is_none(), "{k}");
        }
        assert_eq!(Backup::parse(&bytes).unwrap().available(), all);
    }

    #[test]
    fn legacy_files_restore_only_selected_present_keys_and_undo_the_same_keys() {
        let mut backup = Backup::parse(b"\xef\xbb\xbf{\"tab_layout\":\"top\",\"density\":\"compact\",\"show_hidden\":true,\"recent_commands\":[\"secret\"]}").unwrap();
        assert!(!backup.available().contains(&Section::Tags));
        let mut current = Settings {
            density: Density::Comfortable,
            theme: ThemeMode::Dark,
            show_hidden: false,
            ..Settings::default()
        };
        let selected = Selection::from([Section::Appearance]);
        backup.exchange_settings(&mut current, &selected);
        assert_eq!(current.density, Density::Compact);
        assert_eq!(current.theme, ThemeMode::Dark);
        assert!(!current.show_hidden);
        assert!(current.recent_commands.is_empty());
        current.show_hidden = true;
        backup.exchange_settings(&mut current, &selected);
        assert_eq!(current.density, Density::Comfortable);
        assert!(current.show_hidden);
    }

    /// What runs programs, the user's own commands too, comes with its own section only.
    #[test]
    fn commands_are_taken_over_only_with_their_section() {
        let theirs = Settings {
            commands: vec![crate::custom_commands::CustomCommand {
                name: "Theirs".into(),
                run: "b {file}".into(),
                ..Default::default()
            }],
            external_copy: "copy.exe {sources}".into(),
            show_hidden: true,
            ..Settings::default()
        };
        let mut all = Section::for_export(&theirs);
        all.remove(&Section::Tags);
        let mut backup = Backup::parse(&export_json(&theirs, &all, None).unwrap()).unwrap();
        let mut current = Settings::default();
        let mut without = all.clone();
        without.remove(&Section::Programs);
        backup.exchange_settings(&mut current, &without);
        assert!(current.show_hidden && current.commands.is_empty());
        assert!(current.external_copy.is_empty());
        backup.exchange_settings(&mut current, &Selection::from([Section::Programs]));
        // It is given an id as it is read.
        assert_eq!(current.commands[0].name, "Theirs");
        assert_eq!(current.commands[0].run, "b {file}");
        assert_eq!(current.external_copy, theirs.external_copy);
    }

    #[test]
    fn invalid_or_empty_backups_are_not_offered() {
        for json in [
            r#"{"arke_settings_export":1}"#,
            r#"{"arke_settings_export":null,"density":"compact"}"#,
            r#"{"arke_settings_export":1,"show_hidden":"yes"}"#,
            r#"{"arke_settings_export":1,"show_hidden":true,"slide_file_tags":{}}"#,
        ] {
            assert!(Backup::parse(json.as_bytes()).is_err(), "{json}");
        }
    }
}

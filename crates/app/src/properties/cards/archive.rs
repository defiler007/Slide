// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Compression details for a single archive file, not a selection of its members.

use arke_core::archive::ArchiveProperties;
use gpui::{div, prelude::*, relative};
use rust_i18n::t;

use super::{CardRow, ROW_H, field, text_value};
use crate::properties::{Properties, count_usize};
use crate::theme;

/// Dictionary sizes describe the codec, independent of the user's decimal disk-size setting.
fn dictionary_size(bytes: u64) -> String {
    for (unit, suffix) in [(1 << 30, "GiB"), (1 << 20, "MiB"), (1 << 10, "KiB")] {
        if bytes >= unit && bytes.is_multiple_of(unit) {
            return format!("{} {suffix}", bytes / unit);
        }
    }
    format!("{bytes} B")
}

fn method_tip(info: &ArchiveProperties) -> String {
    let mut lines = vec![t!("props_tip.method").into_owned()];
    if info.dictionary_sizes.is_empty() {
        lines.push(t!("props_tip.dictionary_unknown").into_owned());
    } else {
        // A mixed archive can carry a different dictionary for every block.
        let mut sizes = info
            .dictionary_sizes
            .iter()
            .take(6)
            .copied()
            .map(dictionary_size)
            .collect::<Vec<_>>();
        if info.dictionary_sizes.len() > sizes.len() {
            sizes.push("…".into());
        }
        lines.push(format!(
            "{}: {}",
            t!("compression.dictionary"),
            sizes.join(", ")
        ));
    }
    if let Some(count) = info.blocks {
        lines.push(t!("props_tip.blocks", count = count).into_owned());
    }
    lines.join("\n")
}

pub(super) fn archive_rows(info: &ArchiveProperties, packed: u64) -> Vec<CardRow> {
    let mut rows = vec![field(
        t!("compression.format").into_owned(),
        text_value("props-archive-format", info.format.clone()),
        ROW_H,
        t!("props_tip.format"),
    )];
    if !info.methods.is_empty() {
        rows.push(field(
            t!("props.method").into_owned(),
            text_value("props-archive-method", info.methods.join(", ")),
            ROW_H,
            method_tip(info),
        ));
    }
    let counts = match (info.files, info.folders) {
        (Some(files), Some(folders)) => Some(Properties::item_counts(files, folders)),
        (Some(files), None) => Some(tn!("props.n_files", count_usize(files)).into_owned()),
        (None, Some(folders)) => Some(tn!("props.n_folders", count_usize(folders)).into_owned()),
        (None, None) => None,
    };
    if let Some(counts) = counts {
        rows.push(field(
            t!("props.contains_label").into_owned(),
            text_value("props-archive-contains", counts),
            ROW_H,
            t!("props_tip.archive_contains"),
        ));
    }
    if let Some(original) = info.unpacked_size {
        add_size_rows(&mut rows, original, packed);
    }
    for (id, label, enabled, tip) in [
        (
            "props-archive-encryption",
            t!("props.encryption"),
            info.encrypted,
            t!("props_tip.encryption"),
        ),
        (
            "props-archive-solid",
            t!("compression.solid"),
            info.solid,
            t!("props_tip.solid"),
        ),
    ] {
        if let Some(enabled) = enabled {
            let state = if enabled {
                t!("onboarding.on")
            } else {
                t!("onboarding.off")
            };
            rows.push(field(label.into_owned(), text_value(id, state), ROW_H, tip));
        }
    }
    rows
}

fn add_size_rows(rows: &mut Vec<CardRow>, original: u64, packed: u64) {
    // Include headers in the cost of the archive. Small inputs can grow, so scale
    // both bars to the larger size instead of silently clipping the packed one.
    let scale = original.max(packed).max(1) as f32;
    for (id, bar_id, label, bytes, color, tip) in [
        (
            "props-original",
            "props-original-bar",
            t!("preview.gzip_size"),
            original,
            theme::text_subtle(),
            t!("props_tip.original"),
        ),
        (
            "props-compressed",
            "props-compressed-bar",
            t!("col.packed"),
            packed,
            theme::signal(),
            t!("props_tip.compressed"),
        ),
    ] {
        let bar = div()
            .w_full()
            .h(theme::s_6())
            .rounded(theme::R_FULL)
            .bg(theme::wash_strong())
            .child(
                div()
                    .debug_selector(move || bar_id.to_owned())
                    .h_full()
                    .w(relative(bytes as f32 / scale))
                    .rounded(theme::R_FULL)
                    .bg(color),
            );
        let value = div()
            .flex()
            .flex_col()
            .gap(theme::s_4())
            .child(text_value(id, Properties::size_text(bytes)))
            .child(bar);
        rows.push(field(
            label.into_owned(),
            value.into_any_element(),
            ROW_H + 6.,
            tip,
        ));
    }
    if let Some(ratio) = ratio_text(original, packed) {
        rows.push(field(
            t!("col.ratio").into_owned(),
            text_value("props-archive-ratio", ratio),
            ROW_H,
            t!("props_tip.ratio"),
        ));
    }
}

fn ratio_text(original: u64, packed: u64) -> Option<String> {
    if original == 0 || packed == 0 {
        return None;
    }
    let change = 100. * original.abs_diff(packed) as f64 / original as f64;
    let percent = format!("{change:.1}%");
    let ratio = original as f64 / packed as f64;
    if packed > original {
        let larger = t!("props.larger", percent = percent);
        Some(format!("1:{:.2} · {larger}", ratio.recip()))
    } else {
        let saved = t!("props.saved", percent = percent);
        Some(format!("{ratio:.2}:1 · {saved}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{ArchiveProperties, method_tip, ratio_text};

    #[test]
    fn method_help_reports_recorded_dictionaries_and_blocks() {
        rust_i18n::set_locale("en");
        let info = ArchiveProperties {
            dictionary_sizes: vec![1 << 16, 3 << 20],
            blocks: Some(13),
            ..ArchiveProperties::default()
        };
        let tip = method_tip(&info);
        assert!(tip.contains("64 KiB, 3 MiB"));
        assert!(tip.contains("13"));
        let missing = method_tip(&ArchiveProperties::default());
        assert!(missing.contains(&*rust_i18n::t!("props_tip.dictionary_unknown")));
    }

    #[test]
    fn ratio_accounts_for_overhead_and_empty_archives() {
        rust_i18n::set_locale("en");
        assert_eq!(
            ratio_text(400, 100).as_deref(),
            Some("4.00:1 · 75.0% saved")
        );
        assert_eq!(
            ratio_text(100, 150).as_deref(),
            Some("1:1.50 · 50.0% larger")
        );
        assert_eq!(ratio_text(0, 22), None);
        assert_eq!(ratio_text(100, 0), None);
    }
}

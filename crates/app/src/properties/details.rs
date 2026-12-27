// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Type-specific facts for one file. Readers run on the Properties loading thread, after
//! the window has received the ordinary file facts.

use std::path::Path;

use arke_core::signature::DocumentSignature;

use super::Row;

mod binary;
mod office;
mod pdf;
pub(super) mod signatures;

type DocumentFields = (Vec<Detail>, Vec<DocumentSignature>);

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Archive,
    Pdf,
    Binary,
    Office,
}

pub(super) enum FileInfo {
    Loading(Kind),
    Archive(Result<arke_core::archive::ArchiveProperties, String>),
    Fields(Vec<Detail>),
}

pub(super) struct Detail {
    pub id: &'static str,
    pub label: String,
    pub value: String,
    pub tip: String,
}

impl Detail {
    fn new(
        id: &'static str,
        label: impl Into<String>,
        value: impl Into<String>,
        tip: impl Into<String>,
    ) -> Self {
        // A metadata string is untrusted text, not layout. Keep even a very long
        // comment or copyright notice from taking over the window.
        let value = value.into();
        let mut chars = value.trim().chars().filter(|c| !c.is_control());
        let mut text: String = chars.by_ref().take(512).collect();
        if chars.next().is_some() {
            text.push('…');
        }
        Self {
            id,
            label: label.into(),
            value: text,
            tip: tip.into(),
        }
    }
}

pub(super) fn can_inspect(row: &Row) -> bool {
    !row.entry.is_dir_like()
        && !row.entry.is_link()
        && !row.entry.is_cloud_placeholder()
        && !arke_core::site::off_disk(&row.path)
}

impl Kind {
    pub(super) fn for_item(row: &Row) -> Option<Self> {
        let entry = &row.entry;
        if !can_inspect(row) {
            return None;
        }
        match entry.extension() {
            "pdf" => Some(Self::Pdf),
            "exe" | "dll" => Some(Self::Binary),
            ext if office::supports(ext) => Some(Self::Office),
            _ if arke_core::archive::archive_kind(&entry.name).is_some() => Some(Self::Archive),
            _ => None,
        }
    }

    pub(super) fn read(self, path: &Path) -> (FileInfo, Vec<DocumentSignature>) {
        let (mut fields, signatures) = match self {
            Self::Archive => {
                let result = arke_core::archive::archive_properties(path);
                return (
                    FileInfo::Archive(result.map_err(|err| err.to_string())),
                    Vec::new(),
                );
            }
            Self::Pdf => pdf::read(path),
            Self::Binary => (binary::read(path), Vec::new()),
            Self::Office => office::read(path),
        };
        fields.retain(|field| !field.value.is_empty());
        (FileInfo::Fields(fields), signatures)
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Document metadata, distinct from the dates and owner of the file on disk.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use arke_core::{office, office_properties};
use rust_i18n::t;

use super::Detail;

pub(super) fn supports(extension: &str) -> bool {
    office::office_kind(&format!(".{extension}")).is_some()
        || matches!(extension, "xlsb" | "xlam" | "ppam")
        || (cfg!(windows) && legacy(extension))
}

fn legacy(extension: &str) -> bool {
    matches!(
        extension,
        "doc" | "dot" | "xls" | "xlt" | "ppt" | "pps" | "pot"
    )
}

fn metadata(path: &Path) -> Option<office_properties::OfficeProperties> {
    #[cfg(windows)]
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| legacy(&ext.to_ascii_lowercase()))
    {
        return crate::platform::sys::read_legacy_office_details(path);
    }
    office_properties::read(BufReader::new(File::open(path).ok()?))
}

pub(super) fn read(path: &Path) -> super::DocumentFields {
    let Some(props) = metadata(path) else {
        return super::DocumentFields::default();
    };
    let mut fields = Vec::new();
    if let Some(title) = props.title {
        fields.push(Detail::new(
            "props-office-title",
            t!("props.office_title"),
            title,
            t!("props.office_title_tip"),
        ));
    }
    if let Some(authors) = props.authors {
        fields.push(Detail::new(
            "props-office-authors",
            t!("props.office_authors"),
            authors,
            t!("props.office_authors_tip"),
        ));
    }
    if let Some(subject) = props.subject {
        fields.push(Detail::new(
            "props-office-subject",
            t!("props.office_subject"),
            subject,
            t!("props.office_subject_tip"),
        ));
    }
    if let Some(application) = props.application {
        fields.push(Detail::new(
            "props-office-application",
            t!("props.office_application"),
            application,
            t!("props.office_application_tip"),
        ));
    }
    if let Some(user) = props.last_saved_by {
        fields.push(Detail::new(
            "props-office-last-saved-by",
            t!("props.office_last_saved_by"),
            user,
            t!("props.office_last_saved_by_tip"),
        ));
    }
    if let Some(created) = props.created {
        fields.push(Detail::new(
            "props-office-created",
            t!("props.office_created"),
            created,
            t!("props.office_created_tip"),
        ));
    }
    if let Some(modified) = props.modified {
        fields.push(Detail::new(
            "props-office-modified",
            t!("props.office_modified"),
            modified,
            t!("props.office_modified_tip"),
        ));
    }
    if let Some(pages) = props.pages {
        fields.push(Detail::new(
            "props-office-pages",
            t!("props.office_pages"),
            pages.to_string(),
            t!("props.office_pages_tip"),
        ));
    }
    if let Some(words) = props.words {
        fields.push(Detail::new(
            "props-office-words",
            t!("props.office_words"),
            words.to_string(),
            t!("props.office_words_tip"),
        ));
    }
    if let Some(sheets) = props.sheets {
        fields.push(Detail::new(
            "props-office-sheets",
            t!("props.office_sheets"),
            sheets.to_string(),
            t!("props.office_sheets_tip"),
        ));
    }
    if let Some(slides) = props.slides {
        fields.push(Detail::new(
            "props-office-slides",
            t!("props.office_slides"),
            slides.to_string(),
            t!("props.office_slides_tip"),
        ));
    }
    fields.extend(props.library.iter().flat_map(super::library_fields));
    (fields, props.signatures)
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Read-only PDF declarations, shown separately from file-system properties.

use rust_i18n::t;

use super::Detail;

pub(super) fn read(path: &std::path::Path) -> super::DocumentFields {
    let Some(pdf) = arke_core::pdf_properties::read(path) else {
        return super::DocumentFields::default();
    };
    // As with the other detail readers, the caller drops rows with empty values.
    let mut fields = vec![
        Detail::new(
            "props-pdf-version",
            t!("props.pdf_version"),
            format!("PDF {}", pdf.version),
            t!("props.pdf_version_tip"),
        ),
        Detail::new(
            "props-pdf-standard",
            t!("props.pdf_standard"),
            pdf.standards.join(", "),
            t!("props.pdf_standard_tip"),
        ),
        Detail::new(
            "props-pdf-pages",
            t!("props.pdf_pages"),
            pdf.pages.map_or_default(|n| n.to_string()),
            t!("props.pdf_pages_tip"),
        ),
        Detail::new(
            "props-pdf-size",
            t!("props.pdf_size"),
            pdf.size_mm
                .map_or_default(|(w, h)| format!("{w:.1} × {h:.1} mm")),
            t!("props.pdf_size_tip"),
        ),
        Detail::new(
            "props-pdf-encryption",
            t!("props.pdf_encryption"),
            if pdf.encrypted {
                t!("props.pdf_encrypted")
            } else {
                t!("props.pdf_unencrypted")
            },
            t!("props.pdf_encryption_tip"),
        ),
        Detail::new(
            "props-pdf-title",
            t!("props.pdf_title"),
            pdf.title.unwrap_or_default(),
            t!("props.pdf_title_tip"),
        ),
        Detail::new(
            "props-pdf-author",
            t!("props.pdf_author"),
            pdf.author.unwrap_or_default(),
            t!("props.pdf_author_tip"),
        ),
        Detail::new(
            "props-pdf-subject",
            t!("props.pdf_subject"),
            pdf.subject.unwrap_or_default(),
            t!("props.pdf_subject_tip"),
        ),
        Detail::new(
            "props-pdf-created",
            t!("props.pdf_created"),
            pdf.created.unwrap_or_default(),
            t!("props.pdf_created_tip"),
        ),
        Detail::new(
            "props-pdf-modified",
            t!("props.pdf_modified"),
            pdf.modified.unwrap_or_default(),
            t!("props.pdf_modified_tip"),
        ),
        Detail::new(
            "props-pdf-creator",
            t!("props.pdf_creator"),
            pdf.creator.unwrap_or_default(),
            t!("props.pdf_creator_tip"),
        ),
        Detail::new(
            "props-pdf-producer",
            t!("props.pdf_producer"),
            pdf.producer.unwrap_or_default(),
            t!("props.pdf_producer_tip"),
        ),
    ];
    fields.extend(pdf.library.iter().flat_map(super::library_fields));
    (fields, pdf.signatures)
}

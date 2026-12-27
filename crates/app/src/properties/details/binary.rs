// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Executable and library details. Only show fields the file actually provides.

use super::Detail;

#[cfg(not(windows))]
pub(super) fn read(_: &std::path::Path) -> Vec<Detail> {
    Vec::new()
}

#[cfg(windows)]
pub(super) fn read(path: &std::path::Path) -> Vec<Detail> {
    use rust_i18n::t;

    let info = crate::platform::sys::read_binary_details(path);
    let mut rows = Vec::new();
    if let Some(value) = info.description {
        rows.push(Detail::new(
            "props-binary-description",
            t!("props.binary_description"),
            value,
            t!("props.binary_description_tip"),
        ));
    }
    if let Some(value) = info.file_version {
        rows.push(Detail::new(
            "props-binary-file-version",
            t!("props.binary_file_version"),
            value,
            t!("props.binary_file_version_tip"),
        ));
    }
    if let Some(value) = info.product {
        rows.push(Detail::new(
            "props-binary-product",
            t!("props.binary_product"),
            value,
            t!("props.binary_product_tip"),
        ));
    }
    if let Some(value) = info.product_version {
        rows.push(Detail::new(
            "props-binary-product-version",
            t!("props.binary_product_version"),
            value,
            t!("props.binary_product_version_tip"),
        ));
    }
    if let Some(value) = info.company {
        rows.push(Detail::new(
            "props-binary-company",
            t!("props.binary_company"),
            value,
            t!("props.binary_company_tip"),
        ));
    }
    if let Some(value) = info.copyright {
        rows.push(Detail::new(
            "props-binary-copyright",
            t!("props.binary_copyright"),
            value,
            t!("props.binary_copyright_tip"),
        ));
    }
    if let Some(value) = info.original_filename {
        rows.push(Detail::new(
            "props-binary-original-filename",
            t!("props.binary_original_filename"),
            value,
            t!("props.binary_original_filename_tip"),
        ));
    }
    if let Some(value) = info.architecture {
        rows.push(Detail::new(
            "props-binary-architecture",
            t!("props.binary_architecture"),
            value.to_owned(),
            t!("props.binary_architecture_tip"),
        ));
    }
    rows
}

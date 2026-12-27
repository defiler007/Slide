// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keep each signature's identity, status and supporting details together. Document
//! declarations never go through the Windows code-signing trust policy.

use arke_core::signature::DocumentSignature;
use rust_i18n::t;

use super::Detail;

pub(in crate::properties) type Signatures = Vec<SignatureGroup>;

pub(in crate::properties) struct SignatureGroup {
    pub rows: Vec<Detail>,
    pub digest_mismatch: bool,
}

fn signer(name: Option<String>) -> Detail {
    let mut detail = Detail::new(
        "props-signature-signer",
        t!("signature.signer"),
        name.unwrap_or_default(),
        t!("signature_tip.signer"),
    );
    if detail.value.is_empty() {
        detail.value = t!("signature.missing_signer").into_owned();
    }
    detail
}

// Show familiar names for standard XMLDSig URIs. Keep unrecognized identifiers
// intact rather than interpreting a suffix from an arbitrary namespace.
fn method_name(method: String) -> String {
    match method.as_str() {
        "http://www.w3.org/2000/09/xmldsig#rsa-sha1" => "RSA / SHA-1".into(),
        "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256" => "RSA / SHA-256".into(),
        "http://www.w3.org/2001/04/xmldsig-more#rsa-sha384" => "RSA / SHA-384".into(),
        "http://www.w3.org/2001/04/xmldsig-more#rsa-sha512" => "RSA / SHA-512".into(),
        "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha256" => "ECDSA / SHA-256".into(),
        "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha384" => "ECDSA / SHA-384".into(),
        "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha512" => "ECDSA / SHA-512".into(),
        _ => method,
    }
}

pub(in crate::properties) fn document(signature: DocumentSignature) -> SignatureGroup {
    let mut rows = vec![
        signer(signature.signer),
        Detail::new(
            "props-signature-status",
            t!("signature.status"),
            t!("signature.unchecked"),
            t!("signature_tip.unchecked"),
        ),
        Detail::new(
            "props-signature-method",
            t!("signature.method"),
            signature.method.map_or_default(method_name),
            t!("signature_tip.method"),
        ),
        Detail::new(
            "props-signature-signed-at",
            t!("signature.signed_at"),
            signature.signed_at.unwrap_or_default(),
            t!("signature_tip.signed_at"),
        ),
        Detail::new(
            "props-signature-reason",
            t!("signature.reason"),
            signature.reason.unwrap_or_default(),
            t!("signature_tip.reason"),
        ),
    ];
    rows.retain(|row| !row.value.is_empty());
    SignatureGroup {
        rows,
        digest_mismatch: false,
    }
}

#[cfg(windows)]
pub(in crate::properties) fn supports(row: &super::Row) -> bool {
    matches!(
        row.entry.extension(),
        "exe"
            | "dll"
            | "sys"
            | "ocx"
            | "scr"
            | "cpl"
            | "drv"
            | "efi"
            | "mui"
            | "ax"
            | "msi"
            | "msp"
            | "msm"
            | "cab"
            | "cat"
            | "appx"
            | "appxbundle"
            | "msix"
            | "msixbundle"
            | "ps1"
            | "psm1"
            | "psd1"
            | "ps1xml"
            | "vbs"
            | "js"
            | "wsf"
    ) && super::can_inspect(row)
}

#[cfg(windows)]
pub(in crate::properties) fn windows(
    path: &std::path::Path,
    format_date: impl Fn(std::time::SystemTime) -> String,
) -> Signatures {
    use crate::platform::sys::authenticode::{Trust, read};

    read(path)
        .into_iter()
        .map(|signature| {
            let mut rows = vec![
                signer(signature.signer),
                Detail::new(
                    "props-signature-status",
                    t!("signature.status"),
                    match signature.trust {
                        Trust::Verified => t!("signature.trusted"),
                        Trust::DigestMismatch => t!("signature.changed"),
                        Trust::Failed => t!("signature.failed"),
                    },
                    t!("signature_tip.status"),
                ),
                Detail::new(
                    "props-signature-issuer",
                    t!("signature.issuer"),
                    signature.issuer.unwrap_or_default(),
                    t!("signature_tip.issuer"),
                ),
                Detail::new(
                    "props-signature-digest",
                    t!("signature.digest"),
                    signature.digest.unwrap_or_default(),
                    t!("signature_tip.digest"),
                ),
                Detail::new(
                    "props-signature-timestamp",
                    t!("signature.timestamp"),
                    signature.timestamp.map_or_default(&format_date),
                    t!("signature_tip.timestamp"),
                ),
                Detail::new(
                    "props-signature-valid-from",
                    t!("signature.valid_from"),
                    signature.valid_from.map_or_default(&format_date),
                    t!("signature_tip.valid_from"),
                ),
                Detail::new(
                    "props-signature-valid-until",
                    t!("signature.valid_until"),
                    signature.valid_until.map_or_default(&format_date),
                    t!("signature_tip.valid_until"),
                ),
            ];
            rows.retain(|row| !row.value.is_empty());
            SignatureGroup {
                rows,
                digest_mismatch: signature.trust == Trust::DigestMismatch,
            }
        })
        .collect()
}

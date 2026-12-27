// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Signature metadata declared by a document. Not a certificate or trust check.

/// Descriptive fields from a populated document signature, all optional.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentSignature {
    /// Signer named by the document, if any.
    pub signer: Option<String>,
    /// Signing time claimed by the document.
    pub signed_at: Option<String>,
    /// Signer's stated purpose.
    pub reason: Option<String>,
    /// Signature format or algorithm identifier.
    pub method: Option<String>,
}

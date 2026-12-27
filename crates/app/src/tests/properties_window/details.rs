// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The native Properties view, backed by real files for metadata reads.

use super::*;
use gpui::{point, px, size};

pub(super) fn check_tips(cx: &mut VisualTestContext, targets: &[&'static str]) {
    cx.simulate_resize(size(px(1200.), px(1300.)));
    cx.run_until_parked();
    for &id in targets {
        cx.simulate_mouse_move(point(px(6.), px(6.)), None, Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("tooltip-card").is_none());
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
        cx.executor().advance_clock(Duration::from_millis(800));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("tooltip-card").is_some(),
            "no tooltip on {id}"
        );
    }
}

fn details_for<'a>(cx: &'a mut TestAppContext, path: &Path) -> &'a mut VisualTestContext {
    let fs = FakeFs::new();
    let name = path.file_name().unwrap().to_str().unwrap();
    fs.insert_dir(
        path.parent().unwrap(),
        vec![file(name, path.metadata().unwrap().len())],
    );
    let shell = Arc::new(FakeShell::default());
    let (view, cx) = props(cx, &fs, &shell, &[(path.to_str().unwrap(), false)]);
    ready(cx, &view);
    wait_screen(cx, "file details", |cx| {
        cx.debug_bounds("props-size").is_some()
            && cx.debug_bounds("props-details-loading").is_none()
    });
    assert!(shell.opened.lock().is_empty());
    cx
}

#[gpui::test]
fn properties_explain_fields_and_controls(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, b"notes").unwrap();
    let cx = details_for(cx, &path);
    check_tips(
        cx,
        &[
            "props-name",
            "props-act-open",
            "props-act-with",
            "props-act-copy",
            "props-act-show",
            "props-location",
            "props-size",
            "props-ondisk",
            "props-app",
            "props-change-app",
            "props-readonly",
            "props-hidden",
            "props-hash",
            "props-close",
        ],
    );
}

fn pdf_with_catalog(path: &Path, catalog: &str) {
    use std::fmt::Write as _;
    let mut pdf = String::from("%PDF-1.7\n");
    let mut xref = String::from("xref\n0 5\n0000000000 65535 f \n");
    for (ix, object) in [
        catalog,
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        "<< /Author (Alice) /GTS_PDFXVersion (PDF/X-4) >>",
    ]
    .iter()
    .enumerate()
    {
        writeln!(xref, "{:010} 00000 n ", pdf.len()).unwrap();
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", ix + 1).unwrap();
    }
    let start = pdf.len();
    writeln!(
        pdf,
        "{xref}trailer\n<< /Size 5 /Root 1 0 R /Info 4 0 R >>\nstartxref\n{start}\n%%EOF"
    )
    .unwrap();
    std::fs::write(path, pdf).unwrap();
}

#[gpui::test]
fn pdf_properties_show_declared_standard_and_page_count(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.PDF");
    pdf_with_catalog(&path, "<< /Type /Catalog /Pages 2 0 R >>");
    let cx = details_for(cx, &path);
    assert_eq!(info(cx, "PDF version").as_deref(), Some("PDF 1.7"));
    assert_eq!(info(cx, "Declared standard").as_deref(), Some("PDF/X-4"));
    assert_eq!(info(cx, "Pages").as_deref(), Some("1"));
    assert_eq!(info(cx, "Author").as_deref(), Some("Alice"));
    assert!(cx.debug_bounds("props-signature-signer").is_none());
    check_tips(
        cx,
        &[
            "props-pdf-version",
            "props-pdf-standard",
            "props-pdf-pages",
            "props-pdf-size",
            "props-pdf-author",
        ],
    );
}

#[gpui::test]
fn pdf_signature_displays_declared_metadata_and_explanations(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("signed.pdf");
    pdf_with_catalog(
        &path,
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [
            << /FT /Sig /T (Signature1) /V << /Type /Sig /Name (Bob) /Contents <300102>
               /ByteRange [0 100 108 120] /M (D:20261219110000Z) /Reason (Approved)
               /SubFilter /ETSI.CAdES.detached >> >> ] >> >>",
    );
    let cx = details_for(cx, &path);
    wait_screen(cx, "PDF signature", |cx| {
        cx.debug_bounds("props-signature-signer").is_some()
    });
    assert_eq!(info(cx, "Signer").as_deref(), Some("Bob"));
    assert_eq!(info(cx, "Verification").as_deref(), Some("Not checked"));
    assert_eq!(info(cx, "Reason").as_deref(), Some("Approved"));
    check_tips(cx, &["props-signature-signed-at", "props-signature-reason"]);
}

#[gpui::test]
fn document_signatures_are_separate_from_authors_and_not_verified(cx: &mut TestAppContext) {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("signed.docx");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, body) in [
        (
            "docProps/core.xml",
            "<coreProperties><creator>Alice</creator></coreProperties>",
        ),
        (
            "_xmlsignatures/sig1.xml",
            r#"<Signature>
            <SignedInfo><SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"/></SignedInfo>
            <SignatureValue>YWJj</SignatureValue>
            <KeyInfo><X509Data><X509SubjectName>CN=Bob</X509SubjectName></X509Data></KeyInfo>
            </Signature>"#,
        ),
        (
            "_xmlsignatures/sig2.xml",
            "<Signature><SignatureValue>ZA==</SignatureValue></Signature>",
        ),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let cx = details_for(cx, &path);
    wait_screen(cx, "second signature", |cx| {
        cx.debug_bounds("props-signature-signer-1").is_some()
    });
    assert_eq!(info(cx, "Authors").as_deref(), Some("Alice"));
    assert_eq!(info(cx, "Signer 1").as_deref(), Some("CN=Bob"));
    assert!(cx.debug_bounds("props-signature-warning").is_none());
    assert_eq!(
        info(cx, "Signer 2").as_deref(),
        Some("Signer not specified")
    );
    assert_eq!(info(cx, "Verification").as_deref(), Some("Not checked"));
    assert_eq!(
        info(cx, "Signature method").as_deref(),
        Some("RSA / SHA-256")
    );
    check_tips(
        cx,
        &[
            "props-signature-signer",
            "props-signature-status",
            "props-signature-method",
            "props-signature-status-1",
        ],
    );
}

#[cfg(windows)]
fn signed_component() -> PathBuf {
    let system = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("System32");
    ["ntoskrnl.exe", "ntdll.dll", "wintrust.dll", "winload.efi"]
        .iter()
        .map(|name| system.join(name))
        .find(|path| !crate::platform::sys::authenticode::read(path).is_empty())
        .unwrap()
}

#[cfg(windows)]
#[gpui::test]
fn modified_signed_file_shows_one_integrity_alert(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("damaged.exe");
    // Simulate one bit of corruption in a temporary copy, leaving the signature intact.
    let mut bytes = std::fs::read(signed_component()).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    let cx = details_for(cx, &path);
    wait_screen(cx, "signature warning", |cx| {
        cx.debug_bounds("props-signature-warning").is_some()
    });
    assert_eq!(
        info(cx, "Verification").as_deref(),
        Some("File digest mismatch")
    );
    assert_eq!(
        errors(cx),
        ["Warning: This file may have been modified after signing."]
    );
}

#[cfg(windows)]
#[gpui::test]
fn embedded_signatures_have_a_distinct_verification_row(cx: &mut TestAppContext) {
    let path = signed_component();
    let cx = details_for(cx, &path);
    wait_screen(cx, "Windows signature", |cx| {
        cx.debug_bounds("props-signature-status").is_some()
    });
    assert!(matches!(
        info(cx, "Verification").as_deref(),
        Some("Verified by Windows" | "Not verified by Windows")
    ));
    assert!(info(cx, "Issued by").is_some());
    assert!(info(cx, "Digest algorithm").is_some());
    assert!(cx.debug_bounds("props-signature-warning").is_none());
    check_tips(
        cx,
        &[
            "props-signature-signer",
            "props-signature-status",
            "props-signature-issuer",
            "props-signature-digest",
            "props-signature-valid-from",
            "props-signature-valid-until",
        ],
    );
}

#[gpui::test]
fn office_properties_show_saved_details(cx: &mut TestAppContext) {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.docx");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, body) in [
        (
            "docProps/core.xml",
            "<coreProperties><title>Annual report</title><creator>Alice</creator></coreProperties>",
        ),
        (
            "docProps/app.xml",
            "<Properties><Pages>7</Pages><Words>2026</Words></Properties>",
        ),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let cx = details_for(cx, &path);
    assert_eq!(info(cx, "Title").as_deref(), Some("Annual report"));
    assert_eq!(info(cx, "Authors").as_deref(), Some("Alice"));
    assert_eq!(info(cx, "Words").as_deref(), Some("2026"));
    check_tips(
        cx,
        &[
            "props-office-title",
            "props-office-authors",
            "props-office-words",
        ],
    );
}

#[cfg(windows)]
#[gpui::test]
fn library_properties_show_file_version_without_opening_it(cx: &mut TestAppContext) {
    let path = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join(r"System32\kernel32.dll");
    let cx = details_for(cx, &path);
    assert!(info(cx, "File version").is_some());
    assert!(info(cx, "Architecture").is_some());
    check_tips(
        cx,
        &["props-binary-file-version", "props-binary-architecture"],
    );
}

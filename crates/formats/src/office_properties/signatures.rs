// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! OPC signature parts only. Never follow relationships, XML references or key URLs.

use std::io::{Read, Seek};

use zip::ZipArchive;

use super::{MAX_VALUE, part_at, visit_with_start};
use crate::office::attr;
use crate::signature::DocumentSignature;

// Bound work even when every candidate is malformed or highly compressed.
const MAX_SIGNATURE_PARTS: usize = 16;

pub(super) fn read(zip: &mut ZipArchive<impl Read + Seek>) -> Vec<DocumentSignature> {
    let indices: Vec<_> = zip
        .file_names()
        .enumerate()
        .filter_map(|(index, name)| {
            let name = name.ok()?;
            let (dir, file) = name.split_once('/')?;
            let (stem, ext) = file.rsplit_once('.')?;
            (dir.eq_ignore_ascii_case("_xmlsignatures")
                && !stem.is_empty()
                && !stem.contains(['/', '\\'])
                && ext.eq_ignore_ascii_case("xml"))
            .then_some(index)
        })
        .take(MAX_SIGNATURE_PARTS)
        .collect();
    indices
        .into_iter()
        .filter_map(|index| parse(&part_at(zip, index)?))
        .collect()
}

fn parse(xml: &[u8]) -> Option<DocumentSignature> {
    let mut signature = DocumentSignature::default();
    let mut populated = false;
    let mut signature_text = None;
    let mut xades_time = None;
    visit_with_start(
        xml,
        "Signature",
        |path, element| {
            if path == ["SignedInfo", "SignatureMethod"] {
                signature.method = attr(element, "Algorithm")
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().take(MAX_VALUE).collect());
            }
        },
        |path, text| {
            if text.is_empty() {
                return;
            }
            let value = || Some(text.chars().take(MAX_VALUE).collect::<String>());
            if path == ["SignatureValue"] {
                populated = true;
            } else if path == ["KeyInfo", "X509Data", "X509SubjectName"] {
                signature.signer = value();
            } else if path.len() == 5
                && path[..3] == ["Object", "SignatureProperties", "SignatureProperty"]
            {
                match (path[3].as_str(), path[4].as_str()) {
                    ("SignatureTime", "Value") => signature.signed_at = value(),
                    ("SignatureInfoV1", "SignatureText") => signature_text = value(),
                    ("SignatureInfoV1", "SignatureComments") => signature.reason = value(),
                    _ => {}
                }
            } else if path
                == [
                    "Object",
                    "QualifyingProperties",
                    "SignedProperties",
                    "SignedSignatureProperties",
                    "SigningTime",
                ]
            {
                xades_time = value();
            }
        },
    )?;
    signature.signer = signature.signer.or(signature_text);
    signature.signed_at = signature.signed_at.or(xades_time);
    populated.then_some(signature)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::office::fixtures::package;
    use crate::office_properties::{MAX_PART, read as properties};

    const POPULATED: &[u8] = b"<Signature><SignatureValue>YWJj</SignatureValue></Signature>";

    #[test]
    fn reads_opc_office_and_xades_declarations_in_separate_parts() {
        let first = br#"<ds:Signature xmlns:ds="http://www.w3.org/2000/09/xmldsig#">
            <ds:SignedInfo>
                <ds:SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"/>
                <ds:Reference URI="https://example.invalid/"><ds:DigestMethod Algorithm="other"/></ds:Reference>
            </ds:SignedInfo>
            <ds:SignatureValue> YWJj </ds:SignatureValue>
            <ds:KeyInfo><ds:X509Data>
                <ds:X509SubjectName> CN=Ada &amp; Co </ds:X509SubjectName>
            </ds:X509Data></ds:KeyInfo>
            <ds:Object><ds:SignatureProperties><ds:SignatureProperty>
                <mdssi:SignatureTime xmlns:mdssi="http://schemas.openxmlformats.org/package/2006/digital-signature">
                    <mdssi:Value>2026-01-02T03:04:05Z</mdssi:Value>
                </mdssi:SignatureTime>
            </ds:SignatureProperty></ds:SignatureProperties></ds:Object>
            <ds:Object><ds:SignatureProperties><ds:SignatureProperty>
                <SignatureInfoV1 xmlns="http://schemas.microsoft.com/office/2006/digsig">
                    <SignatureText>Ada</SignatureText>
                    <SignatureComments><![CDATA[For approval]]></SignatureComments>
                </SignatureInfoV1>
            </ds:SignatureProperty></ds:SignatureProperties></ds:Object>
        </ds:Signature>"#;
        let second = br#"<Signature xmlns="http://www.w3.org/2000/09/xmldsig#">
            <SignatureValue>ZA==</SignatureValue>
            <Object><QualifyingProperties xmlns="http://uri.etsi.org/01903/v1.3.2#">
                <SignedProperties><SignedSignatureProperties>
                    <SigningTime>2026-02-03T12:00:00+01:00</SigningTime>
                </SignedSignatureProperties></SignedProperties>
            </QualifyingProperties></Object>
            <Object><SignatureProperties><SignatureProperty>
                <SignatureInfoV1><SignatureText>Lin</SignatureText></SignatureInfoV1>
            </SignatureProperty></SignatureProperties></Object>
        </Signature>"#;
        let bytes = package(&[
            ("_xmlsignatures/sig1.xml", first),
            ("_XMLSIGNATURES/second.XML", second),
        ]);
        let props = properties(Cursor::new(bytes)).unwrap();
        assert_eq!(
            props.signatures,
            [
                DocumentSignature {
                    signer: Some("CN=Ada & Co".into()),
                    signed_at: Some("2026-01-02T03:04:05Z".into()),
                    reason: Some("For approval".into()),
                    method: Some("http://www.w3.org/2001/04/xmldsig-more#rsa-sha256".into()),
                },
                DocumentSignature {
                    signer: Some("Lin".into()),
                    signed_at: Some("2026-02-03T12:00:00+01:00".into()),
                    ..DocumentSignature::default()
                },
            ]
        );
    }

    #[test]
    fn does_not_attribute_signatures_to_authors_issuers_or_suggested_signers() {
        let xml = b"<Signature><SignatureValue>YWJj</SignatureValue>
            <KeyInfo><X509Data><X509IssuerSerial><X509IssuerName>CA</X509IssuerName>
            </X509IssuerSerial></X509Data></KeyInfo>
            <Object><SignatureProperties><SignatureProperty><SignatureInfoV1>
                <SuggestedSigner>Proposed</SuggestedSigner>
            </SignatureInfoV1></SignatureProperty></SignatureProperties></Object>
        </Signature>";
        let bytes = package(&[
            ("_xmlsignatures/sig1.xml", xml),
            (
                "docProps/core.xml",
                b"<coreProperties><creator>Author</creator></coreProperties>",
            ),
        ]);
        let props = properties(Cursor::new(bytes)).unwrap();
        assert_eq!(props.authors.as_deref(), Some("Author"));
        assert_eq!(props.signatures, [DocumentSignature::default()]);
    }

    #[test]
    fn ignores_non_signature_parts_empty_values_and_malformed_xml() {
        let bytes = package(&[
            ("word/sig1.xml", POPULATED),
            ("_xmlsignatures/origin.sigs", POPULATED),
            ("_xmlsignatures/_rels/sig1.xml", POPULATED),
            ("_xmlsignatures/sig1.xml", b"<Signature/>"),
            (
                "_xmlsignatures/sig2.xml",
                b"<Signature><SignatureValue> &#10; </SignatureValue></Signature>",
            ),
            (
                "_xmlsignatures/sig3.xml",
                b"<Signature><Object><SignatureValue>YWJj</SignatureValue></Object></Signature>",
            ),
            (
                "_xmlsignatures/sig4.xml",
                b"<Signature><SignatureValue>YWJj</SignatureValue>",
            ),
            (
                "_xmlsignatures/sig5.xml",
                b"<!DOCTYPE x><Signature><SignatureValue>YWJj</SignatureValue></Signature>",
            ),
        ]);
        assert_eq!(properties(Cursor::new(bytes)), None);
    }

    #[test]
    fn caps_candidates_before_parsing_and_bounds_each_part_and_field() {
        let oversized = format!(
            "<Signature><SignatureValue>{}</SignatureValue></Signature>",
            "a".repeat(MAX_PART as usize)
        );
        let long = format!(
            "<Signature><SignatureValue>YWJj</SignatureValue><KeyInfo><X509Data>\
             <X509SubjectName>{}</X509SubjectName></X509Data></KeyInfo></Signature>",
            "é".repeat(MAX_VALUE + 1)
        );
        let names: Vec<_> = (0..MAX_SIGNATURE_PARTS)
            .map(|i| format!("_xmlsignatures/sig{i}.xml"))
            .collect();
        let mut parts = vec![
            ("_xmlsignatures/large.xml", oversized.as_bytes()),
            ("_xmlsignatures/long.xml", long.as_bytes()),
        ];
        parts.extend(names.iter().map(|name| (name.as_str(), POPULATED)));
        let props = properties(Cursor::new(package(&parts))).unwrap();
        assert_eq!(props.signatures.len(), MAX_SIGNATURE_PARTS - 1);
        assert_eq!(props.signatures[0].signer, Some("é".repeat(MAX_VALUE)));
    }
}

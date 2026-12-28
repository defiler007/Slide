// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use std::io::Write as _;

use lopdf::{Object, StringFormat, dictionary, text_string};

use super::super::{LibraryMark, MarkError, PdfProperties, mark, read};
use super::fixture;

fn saved(mut doc: lopdf::Document) -> Vec<u8> {
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn inspect(bytes: &[u8]) -> PdfProperties {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(bytes).unwrap();
    read(file.path()).unwrap()
}

fn version(version: &str) -> LibraryMark {
    LibraryMark {
        name: "Έλεγχος ISA".into(),
        library: "lib".into(),
        item: "item".into(),
        version: version.into(),
    }
}

#[test]
fn a_pdf_says_which_version_it_is_and_keeps_its_own_bytes() {
    let mut titled = fixture();
    let info = titled.add_object(dictionary! { "Title" => text_string("Letter") });
    titled.trailer.set("Info", info);
    for (doc, title) in [(fixture(), None), (titled, Some("Letter"))] {
        let bytes = saved(doc);
        assert_eq!(inspect(&bytes).library, None);
        let one = mark(bytes.clone(), &version("1")).unwrap();
        assert!(one.starts_with(&bytes));
        let two = mark(one, &version("2")).unwrap();
        let now = inspect(&two);
        assert_eq!(now.library, Some(version("2")));
        assert_eq!((now.title.as_deref(), now.pages), (title, Some(1)));
    }
}

#[test]
fn a_signed_pdf_is_left_alone() {
    let mut doc = fixture();
    let contents = Object::String(vec![0x30, 1, 2, 0], StringFormat::Hexadecimal);
    let value = doc.add_object(dictionary! {
        "Type" => "Sig", "Contents" => contents, "ByteRange" => vec![0.into(), 1.into()]
    });
    let field = doc.add_object(dictionary! { "FT" => "Sig", "V" => value });
    let form = doc.add_object(dictionary! { "Fields" => vec![field.into()] });
    doc.catalog_mut().unwrap().set("AcroForm", form);
    let signed = mark(saved(doc), &version("1"));
    assert!(matches!(signed, Err(MarkError::Signed)));
    assert!(mark(b"no pdf".to_vec(), &version("1")).is_err());
    let after = [b"\r\n".to_vec(), saved(fixture())].concat();
    assert!(mark(after, &version("1")).is_err());
}

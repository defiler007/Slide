// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use arke_formats::signature::DocumentSignature;
use lopdf::{Object, StringFormat, dictionary, text_string};

use super::{fixture, inspect};

#[test]
fn reads_nested_signatures_in_form_order_once_per_value() {
    let mut doc = fixture();
    let signer = doc.add_object(text_string("  Zoë\n東京 "));
    let contents = doc.add_object(Object::String(
        vec![0x30, 1, 2, 0],
        StringFormat::Hexadecimal,
    ));
    let method = doc.add_object("ETSI.CAdES.detached");
    let value = doc.add_object(dictionary! {
        "Type" => "Sig", "Contents" => contents, "Name" => signer,
        "M" => text_string("D:20261218123456+02'00'"),
        "Reason" => text_string("Review\ncomplete"), "SubFilter" => method
    });
    let child = doc.add_object(dictionary! { "T" => text_string("Signature1"), "V" => value });
    let other_widget = doc.add_object(dictionary! { "V" => value });
    let parent = doc.new_object_id();
    let kids = doc.add_object(vec![parent.into(), child.into(), other_widget.into()]);
    let kind = doc.add_object("Sig");
    doc.objects
        .insert(parent, dictionary! { "FT" => kind, "Kids" => kids }.into());
    let second = dictionary! {
        "FT" => "Sig", "T" => text_string("Approver"),
        "V" => dictionary! { "Contents" => Object::string_literal("payload") }
    };
    let fields = doc.add_object(vec![parent.into(), child.into(), second.into()]);
    let form = doc.add_object(dictionary! { "Fields" => fields });
    doc.catalog_mut().unwrap().set("AcroForm", form);

    assert_eq!(
        inspect(doc).signatures,
        [
            DocumentSignature {
                signer: Some("Zoë 東京".into()),
                signed_at: Some("2026-12-18 12:34:56 +02:00".into()),
                reason: Some("Review complete".into()),
                method: Some("ETSI.CAdES.detached".into()),
            },
            DocumentSignature::default()
        ]
    );
}

#[test]
fn ignores_orphans_unrelated_fields_and_unsigned_reservations() {
    let mut doc = fixture();
    let payload = Object::string_literal("payload");
    let orphan = doc.add_object(dictionary! { "Type" => "Sig", "Contents" => payload.clone() });
    doc.add_object(dictionary! { "FT" => "Sig", "V" => orphan });
    let kids = vec![
        Object::Null,
        dictionary! { "FT" => "Tx", "V" => dictionary! { "Contents" => payload.clone() } }.into(),
        dictionary! { "V" => Object::Null }.into(),
        dictionary! { "V" => dictionary! { "Type" => "Sig", "Name" => text_string("Ada") } }.into(),
        dictionary! { "V" => dictionary! { "Contents" => Object::string_literal("") } }.into(),
        dictionary! { "V" => dictionary! { "Contents" => Object::string_literal(vec![0; 1024]) } }
            .into(),
        dictionary! { "V" => dictionary! { "Type" => "Other", "Contents" => payload } }.into(),
    ];
    let fields = vec![Object::from(dictionary! { "FT" => "Sig", "Kids" => kids })];
    doc.catalog_mut().unwrap().set(
        "AcroForm",
        dictionary! { "SigFlags" => 3, "Fields" => fields },
    );
    let p = inspect(doc);
    assert!(p.signatures.is_empty());
    assert_eq!(p.pages, Some(1));
}

#[test]
fn stops_deep_field_chains_without_losing_later_siblings() {
    let mut doc = fixture();
    let signed = doc.add_object(dictionary! {
        "FT" => "Sig", "V" => dictionary! { "Contents" => Object::string_literal("payload") }
    });
    let mut nested = signed;
    for _ in 0..100 {
        nested = doc.add_object(dictionary! { "Kids" => vec![Object::from(nested)] });
    }
    let fields = vec![
        nested.into(),
        Object::from(dictionary! {
            "FT" => "Sig", "V" => dictionary! {
                "Contents" => Object::string_literal("other"), "Name" => text_string("Bob")
            }
        }),
    ];
    doc.catalog_mut()
        .unwrap()
        .set("AcroForm", dictionary! { "Fields" => fields });
    let p = inspect(doc);
    assert_eq!(p.signatures.len(), 1);
    assert_eq!(p.signatures[0].signer.as_deref(), Some("Bob"));
}

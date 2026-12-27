// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Summary information in legacy Word, Excel and PowerPoint compound files.
//! Read the property streams directly, without starting Office or a shell property handler.

use std::path::Path;

use arke_core::{office_properties::OfficeProperties, wide};
use windows::Win32::System::Com::StructuredStorage::{
    IPropertySetStorage, IPropertyStorage, PIDDSI_SLIDECOUNT, PIDSI_APPNAME, PIDSI_AUTHOR,
    PIDSI_CREATE_DTM, PIDSI_LASTAUTHOR, PIDSI_LASTSAVE_DTM, PIDSI_PAGECOUNT, PIDSI_SUBJECT,
    PIDSI_TITLE, PIDSI_WORDCOUNT, PROPSPEC, PROPSPEC_0, PROPVARIANT, PRSPEC_PROPID, StgOpenStorage,
};
use windows::Win32::System::Com::{STGM_READ, STGM_SHARE_DENY_WRITE, STGM_SHARE_EXCLUSIVE};
use windows::core::{GUID, Interface, PCWSTR};

use super::fileops::Com;

// [MS-OLEPS] SummaryInformation and DocumentSummaryInformation property sets.
const SUMMARY: GUID = GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9);
const DOCUMENT: GUID = GUID::from_u128(0xd5cdd502_2e9c_101b_9397_08002b2cf9ae);

fn spec(id: u32) -> PROPSPEC {
    PROPSPEC {
        ulKind: PRSPEC_PROPID,
        Anonymous: PROPSPEC_0 { propid: id },
    }
}

fn property(set: &IPropertyStorage, id: u32) -> Option<String> {
    let mut value = PROPVARIANT::default();
    // SAFETY: one numeric property ID and one initialized output slot. The wrapper clears
    // the variant on drop, including for a property with an unexpected type.
    unsafe { set.ReadMultiple(1, &spec(id), &raw mut value) }.ok()?;
    let text = value.to_string();
    (!text.trim().is_empty()).then_some(text)
}

/// Reads only the properties of a local compound document, on a background thread.
pub fn read(path: &Path) -> Option<OfficeProperties> {
    let _com = Com::init().ok()?;
    let name = wide(path.as_os_str());
    // SAFETY: `name` is NUL-terminated and lives through the call. No priority storage,
    // exclusion list or writable access is requested.
    let storage = unsafe {
        StgOpenStorage(
            PCWSTR(name.as_ptr()),
            None,
            STGM_READ | STGM_SHARE_DENY_WRITE,
            None,
            0,
        )
    }
    .ok()?;
    let sets: IPropertySetStorage = storage.cast().ok()?;
    let open = |id: &GUID| {
        // SAFETY: the set identifier and its container outlive this read-only call.
        unsafe { sets.Open(id, (STGM_READ | STGM_SHARE_EXCLUSIVE).0) }.ok()
    };
    let summary = open(&SUMMARY);
    let get = |id| property(summary.as_ref()?, u32::try_from(id).ok()?);
    let props = OfficeProperties {
        title: get(PIDSI_TITLE),
        authors: get(PIDSI_AUTHOR),
        subject: get(PIDSI_SUBJECT),
        application: get(PIDSI_APPNAME),
        last_saved_by: get(PIDSI_LASTAUTHOR),
        created: get(PIDSI_CREATE_DTM),
        modified: get(PIDSI_LASTSAVE_DTM),
        pages: get(PIDSI_PAGECOUNT).and_then(|s| s.parse().ok()),
        words: get(PIDSI_WORDCOUNT).and_then(|s| s.parse().ok()),
        slides: open(&DOCUMENT)
            .and_then(|set| property(&set, PIDDSI_SLIDECOUNT))
            .and_then(|s| s.parse().ok()),
        ..OfficeProperties::default()
    };
    (props != OfficeProperties::default()).then_some(props)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::StructuredStorage::StgCreateDocfile;
    use windows::Win32::System::Com::{STGM_CREATE, STGM_READWRITE};

    #[test]
    fn reads_saved_summary_from_a_compound_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.doc");
        let name = wide(path.as_os_str());
        {
            let _com = Com::init().unwrap();
            let mode = STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE;
            // SAFETY: name is the live, terminated path of a fresh temp file.
            let storage = unsafe { StgCreateDocfile(PCWSTR(name.as_ptr()), mode, None) }.unwrap();
            let sets: IPropertySetStorage = storage.cast().unwrap();
            // SAFETY: the summary GUID is valid and the optional class ID may be null.
            let summary = unsafe { sets.Create(&SUMMARY, std::ptr::null(), 0, mode.0) }.unwrap();
            let title = PROPVARIANT::from("Field notes");
            let key = spec(PIDSI_TITLE as u32);
            // SAFETY: the single property spec and value are live for the entire write.
            unsafe { summary.WriteMultiple(1, &raw const key, &raw const title, 2) }.unwrap();
        }
        let info = read(&path).unwrap();
        assert_eq!(info.title.as_deref(), Some("Field notes"));
        assert_eq!(info.pages, None);
    }
}

// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Stable ids for projects, libraries, checklists and steps.

use std::hash::{BuildHasher as _, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest as _, Sha256};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A new GUID. Two computers that make one at the same moment get different ones: beside the time,
/// the process and a counter it is made from a random number of the system.
pub(crate) fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut from = Sha256::new();
    from.update(nanos.to_le_bytes());
    from.update(std::process::id().to_le_bytes());
    from.update(n.to_le_bytes());
    for part in 0..2_u8 {
        from.update(RandomState::new().hash_one(part).to_le_bytes());
    }
    let made = from.finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&made[..16]);
    let mut id = u128::from_be_bytes(bytes);
    // RFC 9562, version 8: made in a way of its own.
    id = (id & !(0xF << 76)) | (0x8 << 76);
    id = (id & !(0x3 << 62)) | (0x2 << 62);
    let hex = format!("{id:032x}");
    [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-")
}

/// Whether `text` is an id as [`new_id`] makes them.
pub(crate) fn is_made(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let hex = |part: &&str| part.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
        && parts.iter().all(hex)
        && parts[2].starts_with('8')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_guids_and_differ() {
        let made: std::collections::HashSet<String> = (0..1000).map(|_| new_id()).collect();
        assert_eq!(made.len(), 1000);
        for id in made {
            let lengths: Vec<usize> = id.split('-').map(str::len).collect();
            assert!(is_made(&id), "{id}");
            assert_eq!(lengths, [8, 4, 4, 4, 12], "{id}");
            assert_eq!(&id[14..15], "8", "{id}");
            assert!(id.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
        }
        for other in [
            "",
            "a",
            "8-4-4-4-12",
            "d41d8cd9-8f00-3204-a980-0998ecf8427e",
        ] {
            assert!(!is_made(other), "{other}");
        }
    }
}

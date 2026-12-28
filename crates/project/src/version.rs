// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The version numbers of libraries and what is in them, such as `1.2.0.3`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// The version of a library, or the one something in it last changed in. The default, `0.0.0.0`,
/// stands for one that was not published yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version([u32; 4]);

impl Version {
    /// The version with these four numbers, the weightiest first.
    #[must_use]
    pub const fn new(parts: [u32; 4]) -> Self {
        Self(parts)
    }

    /// Whether anything was published in it.
    #[must_use]
    pub fn is_published(self) -> bool {
        self != Self::default()
    }

    /// The one that comes after it if nobody says otherwise: its last number is one higher. The
    /// first of all is `1.0.0.0`.
    #[must_use]
    pub fn next(self) -> Self {
        if !self.is_published() {
            return Self([1, 0, 0, 0]);
        }
        let mut parts = self.0;
        for part in parts.iter_mut().rev() {
            if let Some(more) = part.checked_add(1) {
                *part = more;
                return Self(parts);
            }
            *part = 0;
        }
        self
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a}.{b}.{c}.{d}")
    }
}

/// Text that is no version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a version is up to four numbers with dots between them")]
pub struct NotVersion;

impl FromStr for Version {
    type Err = NotVersion;

    /// Numbers that are left out are zero: `2.1` is `2.1.0.0`.
    fn from_str(text: &str) -> Result<Self, NotVersion> {
        let mut parts = [0; 4];
        let mut places = parts.iter_mut();
        for number in text.trim().split('.') {
            let digits = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
            let place = places.next().filter(|_| digits).ok_or(NotVersion)?;
            *place = number.parse().map_err(|_error| NotVersion)?;
        }
        Ok(Self(parts))
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    /// Libraries were counted 1, 2, 3 before they had versions of four numbers.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl de::Visitor<'_> for Read {
            type Value = Version;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a version such as 1.0.0.0")
            }

            fn visit_u64<E: de::Error>(self, number: u64) -> Result<Version, E> {
                let number = u32::try_from(number).map_err(E::custom)?;
                Ok(Version([number, 0, 0, 0]))
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Version, E> {
                text.parse().map_err(E::custom)
            }
        }
        deserializer.deserialize_any(Read)
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failing test should stop right there")]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_compared_and_counted_on() {
        let read = |text: &str| text.parse::<Version>();
        assert_eq!(read(" 2.1 ").unwrap().to_string(), "2.1.0.0");
        assert!(read("1.10").unwrap() > read("1.9.9.9").unwrap());
        for wrong in ["", "1.", "1.2.3.4.5", "1.x", "+1", "-1", "99999999999"] {
            assert_eq!(read(wrong), Err(NotVersion), "{wrong}");
        }
        assert_eq!(Version::default().next().to_string(), "1.0.0.0");
        assert_eq!(read("1.0.0.9").unwrap().next().to_string(), "1.0.0.10");
        let full = Version::new([1, 0, 0, u32::MAX]);
        assert_eq!(full.next().to_string(), "1.0.1.0");
    }

    #[test]
    fn a_whole_number_of_before_is_a_version() {
        assert_eq!(
            serde_json::from_str::<Version>("3").unwrap(),
            Version::new([3, 0, 0, 0])
        );
        assert!(!serde_json::from_str::<Version>("0").unwrap().is_published());
        let text = serde_json::to_string(&Version::new([1, 2, 3, 4])).unwrap();
        assert_eq!(text, "\"1.2.3.4\"");
        assert_eq!(
            serde_json::from_str::<Version>(&text).unwrap().to_string(),
            "1.2.3.4"
        );
    }
}

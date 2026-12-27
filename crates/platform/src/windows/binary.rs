// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Properties of a Windows executable or library. Read the PE header and ask Windows for
//! version data only; never load the file as a module or call its entry point.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use arke_core::wide;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FFI_SIGNATURE, VS_FIXEDFILEINFO,
    VerQueryValueW,
};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM, IMAGE_FILE_MACHINE_ARM64,
    IMAGE_FILE_MACHINE_ARMNT, IMAGE_FILE_MACHINE_I386, IMAGE_FILE_MACHINE_IA64,
};
use windows::core::PCWSTR;

/// Descriptive metadata supplied by the file, not evidence of its origin or authenticity.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BinaryDetails {
    /// What this particular component does.
    pub description: Option<String>,
    /// The component's version, which may differ from the product's.
    pub file_version: Option<String>,
    /// The product this component belongs to.
    pub product: Option<String>,
    /// Version of that product.
    pub product_version: Option<String>,
    /// The company named in the resource, not a verified signer.
    pub company: Option<String>,
    /// The copyright notice as provided.
    pub copyright: Option<String>,
    /// Name before any local renaming.
    pub original_filename: Option<String>,
    /// Machine type from the PE header, independent of version resources.
    pub architecture: Option<&'static str>,
}

/// Best-effort details for a local file. Call on a worker thread. Missing fields stay absent.
pub fn read(path: &Path) -> BinaryDetails {
    // Never let the version APIs search for a bare file name elsewhere.
    let Ok(path) = std::path::absolute(path) else {
        return BinaryDetails::default();
    };
    let architecture = architecture(&path);
    let Some(resource) = VersionResource::open(&path) else {
        return BinaryDetails {
            architecture,
            ..BinaryDetails::default()
        };
    };
    // SAFETY: no arguments; reads the user's Windows display language.
    let language = unsafe { GetUserDefaultUILanguage() };
    let mut tables: Vec<_> = resource.translations().collect();
    prefer_language(&mut tables, language);
    // Some translations are incomplete. Fall back separately for each missing string.
    let text = |key| tables.iter().find_map(|&table| resource.string(table, key));
    let (file_version, product_version) = resource.query(r"\", 1).and_then(fixed_versions).unzip();
    BinaryDetails {
        description: text("FileDescription"),
        file_version: text("FileVersion").or(file_version),
        product: text("ProductName"),
        product_version: text("ProductVersion").or(product_version),
        company: text("CompanyName"),
        copyright: text("LegalCopyright"),
        original_filename: text("OriginalFilename"),
        architecture,
    }
}

/// The language and code page naming a string table in `StringFileInfo`.
type Translation = (u16, u16);

fn prefer_language(tables: &mut [Translation], language: u16) {
    // The low ten bits of a LANGID are its primary language. Keep file order within each tier.
    tables.sort_by_key(|&(id, _)| (id != language, id & 0x3ff != language & 0x3ff));
}

/// Owns the buffer that `VerQueryValueW` returns pointers into. Also used by system reports.
pub(super) struct VersionResource(Vec<u8>);

impl VersionResource {
    pub(super) fn open(path: &Path) -> Option<Self> {
        let name = wide(path);
        if name[..name.len() - 1].contains(&0) {
            return None;
        }
        // SAFETY: name is NUL-terminated and lives through both calls.
        let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(name.as_ptr()), None) };
        // The resource length is a WORD. Leave room for Windows' expanded data and MUI strings,
        // but don't allocate an arbitrary amount on the strength of an untrusted file.
        if !(1..=1024 * 1024).contains(&size) {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: name is valid and data is writable for the requested number of bytes.
        unsafe { GetFileVersionInfoW(PCWSTR(name.as_ptr()), None, size, data.as_mut_ptr().cast()) }
            .ok()?;
        Some(Self(data))
    }

    // Lengths are bytes for the root and translation table, UTF-16 units for strings.
    fn query(&self, key: &str, unit_size: usize) -> Option<&[u8]> {
        let key = wide(key);
        let mut value = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: the buffer came from GetFileVersionInfoW, the key is NUL-terminated and the
        // out parameters are valid. Check the returned range before reading any bytes.
        let found = unsafe {
            VerQueryValueW(
                self.0.as_ptr().cast(),
                PCWSTR(key.as_ptr()),
                &raw mut value,
                &raw mut len,
            )
        };
        if !found.as_bool() || len == 0 {
            return None;
        }
        let offset = value.addr().checked_sub(self.0.as_ptr().addr())?;
        self.0
            .get(offset..)?
            .get(..(len as usize).checked_mul(unit_size)?)
    }

    pub(super) fn translations(&self) -> impl Iterator<Item = Translation> + '_ {
        let bytes = self
            .query(r"\VarFileInfo\Translation", 1)
            .unwrap_or_default();
        // Bound repeated queries even for a corrupt table containing thousands of duplicates.
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .take(256)
            .map(|&[a, b, c, d]| (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])))
    }

    pub(super) fn string(&self, (lang, page): Translation, key: &str) -> Option<String> {
        let key = format!(r"\StringFileInfo\{lang:04X}{page:04X}\{key}");
        let bytes = self.query(&key, 2)?;
        let units: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .take_while(|&unit| unit != 0)
            .collect();
        let text = String::from_utf16_lossy(&units);
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// When a localized version string is missing, use the four numeric components in the root.
fn fixed_versions(bytes: &[u8]) -> Option<(String, String)> {
    let words = bytes
        .get(..size_of::<VS_FIXEDFILEINFO>())?
        .as_chunks::<4>()
        .0;
    let word = |i| u32::from_le_bytes(words[i]);
    if word(0) != VS_FFI_SIGNATURE.cast_unsigned() {
        return None;
    }
    let version =
        |ms: u32, ls: u32| format!("{}.{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff);
    Some((version(word(2), word(3)), version(word(4), word(5))))
}

fn architecture(path: &Path) -> Option<&'static str> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut dos = [0; 64];
    file.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    // e_lfanew points to the PE signature followed by the COFF header. Seek, don't allocate
    // or read the space between them, however large the offset in the file.
    let offset = u32::from_le_bytes(dos[60..].try_into().ok()?);
    if offset < 64 {
        return None;
    }
    file.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    let mut header = [0; 24];
    file.read_exact(&mut header).ok()?;
    if &header[..4] != b"PE\0\0" {
        return None;
    }
    match IMAGE_FILE_MACHINE(u16::from_le_bytes([header[4], header[5]])) {
        IMAGE_FILE_MACHINE_I386 => Some("x86"),
        IMAGE_FILE_MACHINE_AMD64 => Some("x64"),
        IMAGE_FILE_MACHINE_ARM | IMAGE_FILE_MACHINE_ARMNT => Some("ARM"),
        IMAGE_FILE_MACHINE_ARM64 => Some("ARM64"),
        IMAGE_FILE_MACHINE(0xa641) => Some("ARM64EC"),
        IMAGE_FILE_MACHINE(0xa64e) => Some("ARM64X"),
        IMAGE_FILE_MACHINE_IA64 => Some("IA-64"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_files_have_version_strings_and_a_machine_type() {
        let root = std::env::var_os("SystemRoot").unwrap();
        for name in ["kernel32.dll", "cmd.exe"] {
            let path = Path::new(&root).join("System32").join(name);
            let info = read(&path);
            assert!(info.architecture.is_some(), "{info:?}");
            assert!(info.file_version.is_some(), "{info:?}");
            assert!(info.product_version.is_some(), "{info:?}");
            assert!(info.description.is_some(), "{info:?}");
            assert!(info.product.is_some(), "{info:?}");
            assert!(info.company.is_some(), "{info:?}");
            assert!(info.copyright.is_some(), "{info:?}");
            assert!(info.original_filename.is_some(), "{info:?}");
        }
    }

    #[test]
    fn language_preference_keeps_code_pages_and_fallback_order() {
        let mut tables = [(0x411, 932), (0x80c, 1252), (0x40c, 1200), (0x40c, 1252)];
        prefer_language(&mut tables, 0x40c);
        assert_eq!(
            tables,
            [(0x40c, 1200), (0x40c, 1252), (0x80c, 1252), (0x411, 932)]
        );
    }

    #[test]
    fn numeric_versions_require_a_complete_signed_root() {
        let mut root = [0u8; size_of::<VS_FIXEDFILEINFO>()];
        assert!(fixed_versions(&root).is_none());
        root[..4].copy_from_slice(&VS_FFI_SIGNATURE.to_le_bytes());
        root[8..24].copy_from_slice(&[2, 0, 1, 0, 4, 0, 3, 0, 6, 0, 5, 0, 8, 0, 7, 0]);
        assert!(fixed_versions(&root[..23]).is_none());
        assert_eq!(
            fixed_versions(&root),
            Some(("1.2.3.4".into(), "5.6.7.8".into()))
        );
    }

    #[test]
    fn missing_invalid_and_resource_free_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("renamed.dll");
        assert_eq!(read(&path), BinaryDetails::default());
        let mut bytes = [0u8; 88];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(read(&path), BinaryDetails::default());
        bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
        bytes[68..70].copy_from_slice(&IMAGE_FILE_MACHINE_ARM64.0.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(read(&path), BinaryDetails::default());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(
            read(&path),
            BinaryDetails {
                architecture: Some("ARM64"),
                ..BinaryDetails::default()
            }
        );
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

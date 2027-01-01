// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The icon: in the program file on Windows, and as a picture for its windows.

use std::error::Error;
use std::path::Path;

const ICON: &str = "../../Icons/ico/Slide Reports app icon.ico";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    let out = std::env::var("OUT_DIR")?;
    let icon = std::fs::read(ICON)?;
    std::fs::write(Path::new(&out).join("icon.png"), largest(&icon)?)?;
    // Slide's, whose setup it comes with (`cargo xtask build`).
    println!("cargo:rerun-if-env-changed=SLIDE_VERSION");
    // DLLs of Windows come from System32 only, as in `crates/app/build.rs`.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        if let Ok(version) = std::env::var("SLIDE_VERSION") {
            let number = packed(&version);
            resource
                .set("ProductVersion", &version)
                .set("FileVersion", &version)
                .set_version_info(winresource::VersionInfo::PRODUCTVERSION, number)
                .set_version_info(winresource::VersionInfo::FILEVERSION, number);
        }
        resource
            .set_icon(ICON)
            .set("ProductName", "Slide Reports")
            .set("FileDescription", "Slide Reports")
            .set("CompanyName", "Slide contributors")
            .set(
                "LegalCopyright",
                "Copyright (C) 2026 Slide contributors. AGPL-3.0-only.",
            )
            .set("OriginalFilename", "slide-reports.exe")
            .set("InternalName", "slide-reports")
            .compile()?;
    }
    Ok(())
}

/// The numbers of a version like `0.21.0-rc.1`, as Windows packs them: sixteen bits each, the
/// fourth zero.
fn packed(version: &str) -> u64 {
    let numbers = version.split(['-', '+']).next().unwrap_or_default();
    let part = |at| {
        let part = numbers.split('.').nth(at);
        part.and_then(|part| part.parse::<u16>().ok())
            .map_or(0, u64::from)
    };
    part(0) << 48 | part(1) << 32 | part(2) << 16
}

/// The picture of 256 pixels in an icon file, which is a PNG.
fn largest(icon: &[u8]) -> Result<&[u8], &'static str> {
    let number = |bytes: &[u8]| {
        let bytes = bytes.try_into().ok().map(u32::from_le_bytes)?;
        usize::try_from(bytes).ok()
    };
    // After six bytes comes an entry of sixteen for each picture, where a width of 256 is a zero.
    let entries = icon.get(6..).unwrap_or_default().as_chunks::<16>().0;
    let count = icon.get(4).copied().unwrap_or_default();
    entries
        .iter()
        .take(usize::from(count))
        .filter(|entry| entry[0] == 0)
        .find_map(|entry| {
            let (size, at) = (number(&entry[8..12])?, number(&entry[12..16])?);
            icon.get(at..at + size)
        })
        .filter(|picture| picture.starts_with(b"\x89PNG"))
        .ok_or("the icon has no PNG of 256 pixels")
}

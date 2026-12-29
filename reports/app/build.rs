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
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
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

// From WordCraft (https://github.com/storytold/wordcraft), MIT OR Apache-2.0: see LICENSES.
// Changed for Slide Reports.

//! GPU memory hints for the wgpu device: small allocation blocks on Windows and macOS.

use eframe::egui_wgpu::WgpuSetupCreateNew;
use eframe::wgpu::{DeviceDescriptor, MemoryHints};

/// Switches a device descriptor to small GPU memory blocks; its other fields stay.
pub(crate) fn with_small_memory_blocks(
    descriptor: DeviceDescriptor<'static>,
) -> DeviceDescriptor<'static> {
    DeviceDescriptor {
        memory_hints: MemoryHints::MemoryUsage,
        ..descriptor
    }
}

/// Wraps the device descriptor eframe builds, so its limits stay as they are.
/// Call after the craft GPU setup, which may replace the descriptor.
#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
pub(crate) fn configure_memory_hints(create: &mut WgpuSetupCreateNew) {
    let describe = std::sync::Arc::clone(&create.device_descriptor);
    create.device_descriptor =
        std::sync::Arc::new(move |adapter| with_small_memory_blocks(describe(adapter)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphics_memory_is_taken_in_small_blocks() {
        let asked = DeviceDescriptor {
            label: Some("kept"),
            ..DeviceDescriptor::default()
        };
        let got = with_small_memory_blocks(asked);
        assert!(matches!(got.memory_hints, MemoryHints::MemoryUsage));
        assert_eq!(got.label, Some("kept"));
    }
}

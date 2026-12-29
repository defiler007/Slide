// From WordCraft (https://github.com/storytold/wordcraft), MIT OR Apache-2.0: see LICENSES.
// Changed for Slide Reports.

//! The wgpu device asks for no more than its GPU has, so a small one starts too.

use eframe::egui_wgpu::WgpuSetupCreateNew;
use eframe::wgpu::{DeviceDescriptor, Limits};

/// `descriptor` with each limit the adapter can't give lowered to what it has. wgpu refuses the whole device over one
/// limit, and eframe asks for fixed ones: 16 values between shader stages and textures of 8,192 pixels, where a
/// Raspberry Pi 5 has 15 on Vulkan and 4,096 on OpenGL (#3565). Limits the adapter meets stay as asked for.
fn within(descriptor: DeviceDescriptor<'static>, adapter: &Limits) -> DeviceDescriptor<'static> {
    DeviceDescriptor {
        required_limits: descriptor
            .required_limits
            .clone()
            .or_worse_values_from(adapter),
        ..descriptor
    }
}

/// Wraps the device descriptor eframe builds. Call after the craft GPU setup, which may replace the descriptor.
pub(crate) fn keep_within_adapter(create: &mut WgpuSetupCreateNew) {
    let describe = std::sync::Arc::clone(&create.device_descriptor);
    create.device_descriptor =
        std::sync::Arc::new(move |adapter| within(describe(adapter), &adapter.limits()));
}

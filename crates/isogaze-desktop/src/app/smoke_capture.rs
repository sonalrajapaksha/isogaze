use std::{path::PathBuf, sync::Arc};

use super::DesktopApp;
use eframe::{egui, wgpu};

pub(super) fn software_adapter_selector() -> Option<eframe::egui_wgpu::NativeAdapterSelectorMethod>
{
    if !crate::render::gpu::requests_software_adapter() {
        return None;
    }
    Some(Arc::new(|adapters, surface| {
        adapters
            .iter()
            .find(|adapter| {
                adapter.get_info().device_type == wgpu::DeviceType::Cpu
                    && surface.is_none_or(|surface| adapter.is_surface_supported(surface))
            })
            .cloned()
            .ok_or_else(|| "no software graphics adapter can display this window".into())
    }))
}

impl DesktopApp {
    pub(super) fn capture_smoke_picture(&self, ctx: &egui::Context) -> bool {
        let Some(output) = std::env::var_os("ISOGAZE_SMOKE_PICTURE").map(PathBuf::from) else {
            return false;
        };
        let failure = self.smoke_failure.clone();
        let viewport = ctx.clone();
        ctx.request_screenshot(move |image| {
            let picture = isogaze_render::Picture {
                size: image.resolution(),
                rgba: image
                    .pixels()
                    .iter()
                    .flat_map(|pixel| pixel.to_srgba_unmultiplied())
                    .collect(),
            };
            let result = isogaze_render::png_bytes(&picture)
                .map_err(|error| error.to_string())
                .and_then(|bytes| std::fs::write(output, bytes).map_err(|error| error.to_string()));
            if let Err(reason) = result
                && let Some(failure) = failure
                && let Ok(mut slot) = failure.lock()
            {
                *slot = Some(format!(
                    "could not write the desktop smoke picture: {reason}"
                ));
            }
            viewport.send_viewport_cmd(egui::ViewportCommand::Close);
        });
        true
    }
}

//! Workaround for an Intel DirectX 12 texture-upload driver bug affecting `egui` textures.
//!
//! Under `wgpu-hal` 30.x on DirectX 12, `egui-wgpu` allocates each texture as
//! `Rgba8Unorm` with `TEXTURE_BINDING | COPY_DST` and fills it with a single full
//! `queue.write_texture` call, so `wgpu-core` skips zero-initialization. On affected
//! Intel DX12 drivers, both placed suballocations and committed textures created with
//! `D3D12_HEAP_FLAG_CREATE_NOT_ZEROED` can leave aligned blocks whose uploaded texels
//! are all `(0, 0, 0, 0)` containing stale recycled GPU memory.
//!
//! Rewriting exact `Color32::TRANSPARENT` texels to premultiplied `(0, 0, 0, 1)` once
//! per texture upload prevents any block from being all zero while changing composited
//! output by less than one 8-bit level.

use std::sync::Arc;

use eframe::egui_wgpu::RenderState;
use eframe::wgpu::{AdapterInfo, Backend, DeviceType};
use egui::Color32;

/// Environment variable that forces the DX12 transparent-texel guard on (`1`/`true`/`yes`/`on`)
/// or off (`0`/`false`/`no`/`off`).
pub const TEXEL_GUARD_ENV_VAR: &str = "PAPERCRAFT_TEXEL_GUARD";

/// PCI vendor ID for Intel graphics adapters.
const INTEL_PCI_VENDOR_ID: u32 = 0x8086;

/// Replacement texel for exact `(0, 0, 0, 0)` pixels on affected Intel DX12 drivers.
pub const GUARD_TRANSPARENT_TEXEL: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 1);

/// Parses an optional environment-variable override into `Some(true)`, `Some(false)`, or `None`.
#[must_use]
pub fn parse_env_override(raw: Option<&str>) -> Option<bool> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn is_intel_adapter_fields(vendor: u32, name: &str) -> bool {
    vendor == INTEL_PCI_VENDOR_ID || name.to_ascii_lowercase().contains("intel")
}

/// Returns `true` when `info` identifies an Intel graphics adapter.
#[must_use]
pub fn is_intel_adapter(info: &AdapterInfo) -> bool {
    is_intel_adapter_fields(info.vendor, &info.name)
}

fn should_enable_for_adapter_fields(
    backend: Backend,
    device_type: DeviceType,
    vendor: u32,
    name: &str,
    env_override: Option<bool>,
) -> bool {
    if let Some(forced) = env_override {
        return forced;
    }
    backend == Backend::Dx12
        && device_type != DeviceType::Cpu
        && is_intel_adapter_fields(vendor, name)
}

/// Returns `true` when the DX12 transparent-texel guard should be active for `info`.
#[must_use]
pub fn should_enable_for_adapter(info: &AdapterInfo, env_override: Option<bool>) -> bool {
    should_enable_for_adapter_fields(
        info.backend,
        info.device_type,
        info.vendor,
        &info.name,
        env_override,
    )
}

/// Rewrites every exact `Color32::TRANSPARENT` texel inside `delta` to
/// [`GUARD_TRANSPARENT_TEXEL`].
///
/// Images with no exact transparent texels are left untouched without cloning.
/// Shared `Arc<ColorImage>` buffers are updated via copy-on-write (`Arc::make_mut`).
pub fn rewrite_transparent_texels_in_delta(delta: &mut epaint::ImageDelta) -> bool {
    let epaint::ImageData::Color(arc_image) = &mut delta.image;
    if !arc_image.pixels.contains(&Color32::TRANSPARENT) {
        return false;
    }
    let image = Arc::make_mut(arc_image);
    for px in &mut image.pixels {
        if *px == Color32::TRANSPARENT {
            *px = GUARD_TRANSPARENT_TEXEL;
        }
    }
    true
}

/// Sanitizes every image upload queued inside `delta`, returning how many deltas were rewritten.
pub fn sanitize_textures_delta(delta: &mut epaint::textures::TexturesDelta) -> usize {
    let mut rewritten = 0usize;
    for deltas in delta.set.values_mut() {
        for image_delta in deltas.iter_mut() {
            if rewrite_transparent_texels_in_delta(image_delta) {
                rewritten = rewritten.saturating_add(1);
            }
        }
    }
    rewritten
}

/// `egui` plugin that sanitizes transparent texels in outgoing texture uploads before rendering.
#[derive(Default)]
pub struct Dx12TransparentTexelGuardPlugin;

impl egui::Plugin for Dx12TransparentTexelGuardPlugin {
    fn debug_name(&self) -> &'static str {
        "papercraft_dx12_texel_guard"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        if !output.textures_delta.set.is_empty() {
            let _ = sanitize_textures_delta(&mut output.textures_delta);
        }
    }
}

/// Outcome returned by [`install_if_needed`] for diagnostics and logging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TexelGuardActivation {
    pub enabled: bool,
    pub reason: &'static str,
    pub adapter_summary: Option<String>,
}

fn format_adapter_summary(info: &AdapterInfo) -> String {
    if info.driver.is_empty() {
        format!(
            "{} (backend={:?}, vendor=0x{:04X}, device_type={:?})",
            info.name, info.backend, info.vendor, info.device_type
        )
    } else {
        format!(
            "{} (backend={:?}, vendor=0x{:04X}, device_type={:?}, driver={})",
            info.name, info.backend, info.vendor, info.device_type, info.driver
        )
    }
}

fn read_env_override() -> Option<bool> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let raw = std::env::var(TEXEL_GUARD_ENV_VAR).ok();
        parse_env_override(raw.as_deref())
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// Installs [`Dx12TransparentTexelGuardPlugin`] on `ctx` when running on an affected
/// Intel DirectX 12 adapter or when forced via `PAPERCRAFT_TEXEL_GUARD`.
pub fn install_if_needed(
    ctx: &egui::Context,
    render_state: Option<&RenderState>,
) -> TexelGuardActivation {
    let env_override = read_env_override();
    let adapter_info = render_state.map(|rs| rs.adapter.get_info());
    let adapter_summary = adapter_info.as_ref().map(format_adapter_summary);

    let (enabled, reason) = match env_override {
        Some(true) => (true, "env_override"),
        Some(false) => (false, "env_disabled"),
        None => match adapter_info.as_ref() {
            Some(info) if should_enable_for_adapter(info, None) => (true, "intel_dx12"),
            _ => (false, "not_needed"),
        },
    };

    if enabled {
        ctx.add_plugin(Dx12TransparentTexelGuardPlugin);
    }

    TexelGuardActivation {
        enabled,
        reason,
        adapter_summary,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::icons::{Icon, paint_icon};
    use egui::{RawInput, Rect, pos2};

    #[test]
    fn parse_env_override_handles_truthy_falsy_and_invalid_values() {
        for raw in ["1", "true", "TRUE", " yes ", "On"] {
            assert_eq!(parse_env_override(Some(raw)), Some(true), "{raw:?}");
        }
        for raw in ["0", "false", "FALSE", " no ", "Off"] {
            assert_eq!(parse_env_override(Some(raw)), Some(false), "{raw:?}");
        }
        for raw in [None, Some(""), Some("   "), Some("auto"), Some("2")] {
            assert_eq!(parse_env_override(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn should_enable_for_adapter_targets_intel_dx12_and_honors_override() {
        assert!(should_enable_for_adapter_fields(
            Backend::Dx12,
            DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) Iris(R) Xe Graphics",
            None,
        ));
        assert!(should_enable_for_adapter_fields(
            Backend::Dx12,
            DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) UHD Graphics 630",
            None,
        ));
        assert!(should_enable_for_adapter_fields(
            Backend::Dx12,
            DeviceType::DiscreteGpu,
            0,
            "Intel(R) Arc(TM) A770 Graphics",
            None,
        ));
        assert!(!should_enable_for_adapter_fields(
            Backend::Vulkan,
            DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) Iris(R) Xe Graphics",
            None,
        ));
        assert!(!should_enable_for_adapter_fields(
            Backend::Gl,
            DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) UHD Graphics 630",
            None,
        ));
        assert!(!should_enable_for_adapter_fields(
            Backend::Dx12,
            DeviceType::DiscreteGpu,
            0x10DE,
            "NVIDIA GeForce GTX 1660 Ti",
            None,
        ));
        assert!(!should_enable_for_adapter_fields(
            Backend::Dx12,
            DeviceType::DiscreteGpu,
            0x1002,
            "AMD Radeon RX 7800 XT",
            None,
        ));
        assert!(!should_enable_for_adapter_fields(
            Backend::Dx12,
            DeviceType::Cpu,
            0x1414,
            "Microsoft Basic Render Driver",
            None,
        ));
        assert!(should_enable_for_adapter_fields(
            Backend::Vulkan,
            DeviceType::DiscreteGpu,
            0x10DE,
            "NVIDIA GeForce GTX 1660 Ti",
            Some(true),
        ));
        assert!(!should_enable_for_adapter_fields(
            Backend::Dx12,
            DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) Iris(R) Xe Graphics",
            Some(false),
        ));
    }

    #[test]
    fn rewrite_transparent_texels_preserves_opaque_images_without_cloning() {
        let img = Arc::new(epaint::ColorImage::new(
            [2, 2],
            vec![
                Color32::WHITE,
                Color32::from_rgba_premultiplied(10, 20, 30, 128),
                Color32::from_rgba_premultiplied(0, 0, 0, 1),
                Color32::BLACK,
            ],
        ));
        let original_ptr = Arc::clone(&img);
        let mut delta =
            epaint::ImageDelta::full(epaint::ImageData::Color(img), egui::TextureOptions::LINEAR);

        assert!(!rewrite_transparent_texels_in_delta(&mut delta));
        let epaint::ImageData::Color(after) = &delta.image;
        assert!(Arc::ptr_eq(&original_ptr, after));
    }

    #[test]
    fn rewrite_transparent_texels_guards_zero_pixels_and_preserves_other_pixels() {
        let opaque = Color32::from_rgb(36, 95, 124);
        let semi = Color32::from_rgba_premultiplied(10, 20, 30, 128);
        let black_opaque = Color32::BLACK;
        let nonzero_rgb_zero_alpha = Color32::from_rgba_premultiplied(1, 0, 0, 0);
        let shared = Arc::new(epaint::ColorImage::new(
            [3, 2],
            vec![
                Color32::TRANSPARENT,
                opaque,
                semi,
                black_opaque,
                nonzero_rgb_zero_alpha,
                Color32::TRANSPARENT,
            ],
        ));
        let external_holder = Arc::clone(&shared);
        let mut delta = epaint::ImageDelta::full(
            epaint::ImageData::Color(shared),
            egui::TextureOptions::LINEAR,
        );

        assert!(rewrite_transparent_texels_in_delta(&mut delta));
        let epaint::ImageData::Color(after) = &delta.image;
        assert!(!Arc::ptr_eq(&external_holder, after));
        assert_eq!(external_holder.pixels[0], Color32::TRANSPARENT);
        assert_eq!(external_holder.pixels[5], Color32::TRANSPARENT);
        assert_eq!(
            after.pixels,
            vec![
                GUARD_TRANSPARENT_TEXEL,
                opaque,
                semi,
                black_opaque,
                nonzero_rgb_zero_alpha,
                GUARD_TRANSPARENT_TEXEL,
            ]
        );
        assert_eq!(GUARD_TRANSPARENT_TEXEL.to_array(), [0, 0, 0, 1]);
    }

    #[test]
    fn plugin_output_hook_guards_icon_textures_and_partial_deltas_end_to_end() {
        let ctx = egui::Context::default();
        ctx.add_plugin(Dx12TransparentTexelGuardPlugin);

        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let p = ui.painter();
            for (idx, icon) in [Icon::BallPen, Icon::BrushPen, Icon::PageLock]
                .into_iter()
                .enumerate()
            {
                let x = idx as f32 * 40.0;
                paint_icon(
                    p,
                    Rect::from_min_size(pos2(x, 0.0), egui::vec2(25.0, 25.0)),
                    icon,
                    Color32::WHITE,
                );
            }
        });

        let partial_img = epaint::ColorImage::new(
            [2, 1],
            vec![Color32::TRANSPARENT, Color32::from_rgb(10, 20, 30)],
        );
        let mut partial_delta = epaint::ImageDelta::partial(
            [0, 0],
            epaint::ImageData::Color(Arc::new(partial_img)),
            egui::TextureOptions::LINEAR,
        );
        assert!(rewrite_transparent_texels_in_delta(&mut partial_delta));
        let epaint::ImageData::Color(partial_after) = &partial_delta.image;
        assert_eq!(partial_after.pixels[0], GUARD_TRANSPARENT_TEXEL);
        assert_eq!(partial_after.pixels[1], Color32::from_rgb(10, 20, 30));

        assert!(!output.textures_delta.set.is_empty());
        let mut saw_guarded = false;
        let mut saw_opaque_stroke = false;
        for deltas in output.textures_delta.set.values() {
            for image_delta in deltas {
                let epaint::ImageData::Color(img) = &image_delta.image;
                assert!(
                    !img.pixels.contains(&Color32::TRANSPARENT),
                    "uploaded texture delta still contains exact (0,0,0,0) transparent texel"
                );
                if img.pixels.contains(&GUARD_TRANSPARENT_TEXEL) {
                    saw_guarded = true;
                }
                if img.pixels.iter().any(|px| px.a() == 255) {
                    saw_opaque_stroke = true;
                }
            }
        }
        assert!(saw_guarded);
        assert!(saw_opaque_stroke);

        output.textures_delta.clear();
    }
}

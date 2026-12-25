//! Low-end-safe `wgpu` backend ordering, device limits, and startup diagnostics for PaperCraft Server.

use std::fmt::Write as _;
use std::sync::Arc;

use eframe::egui_wgpu::{NativeAdapterSelectorMethod, WgpuConfiguration, WgpuSetup};
use eframe::wgpu;

const GRAPHICS_ARG_PREFIX: &str = "--graphics=";
const GRAPHICS_ARG_FLAG: &str = "--graphics";
const SOFTWARE_ARG_FLAG: &str = "--software";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphicsProfile {
    Dx12Hardware,
    VulkanHardware,
    Dx12Software,
    OpenGl,
    Auto,
    SoftwareFallback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdapterMode {
    HardwareOnly,
    SoftwareOnly,
    Any,
}

impl GraphicsProfile {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Dx12Hardware => "dx12-hw",
            Self::VulkanHardware => "vulkan-hw",
            Self::Dx12Software => "dx12-warp",
            Self::OpenGl => "gl",
            Self::Auto => "auto",
            Self::SoftwareFallback => "software",
        }
    }

    pub(crate) const fn display_name(self) -> &'static str {
        match self {
            Self::Dx12Hardware => "DirectX 12 (Hardware)",
            Self::VulkanHardware => "Vulkan (Hardware)",
            Self::Dx12Software => "DirectX 12 WARP (Software)",
            Self::OpenGl => "OpenGL",
            Self::Auto => "Auto (Environment Override)",
            Self::SoftwareFallback => "Software Fallback",
        }
    }

    fn from_user_flag(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "dx12" | "d3d12" | "dx12-hw" => Some(Self::Dx12Hardware),
            "vulkan" | "vk" | "vulkan-hw" => Some(Self::VulkanHardware),
            "gl" | "opengl" => Some(Self::OpenGl),
            "warp" | "dx12-warp" => Some(Self::Dx12Software),
            "software" | "cpu" => Some(default_software_profile()),
            _ => None,
        }
    }

    fn backends(self) -> wgpu::Backends {
        match self {
            Self::Dx12Hardware | Self::Dx12Software => wgpu::Backends::DX12,
            Self::VulkanHardware => wgpu::Backends::VULKAN,
            Self::OpenGl => wgpu::Backends::GL,
            Self::Auto | Self::SoftwareFallback => {
                wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY | wgpu::Backends::GL)
            }
        }
    }

    const fn adapter_mode(self) -> AdapterMode {
        match self {
            Self::Dx12Hardware | Self::VulkanHardware => AdapterMode::HardwareOnly,
            Self::Dx12Software | Self::SoftwareFallback => AdapterMode::SoftwareOnly,
            Self::OpenGl | Self::Auto => AdapterMode::Any,
        }
    }
}

const fn default_software_profile() -> GraphicsProfile {
    if cfg!(target_os = "windows") {
        GraphicsProfile::Dx12Software
    } else {
        GraphicsProfile::SoftwareFallback
    }
}

fn is_truthy_env(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub(crate) fn candidate_profiles_for_launch<I, S>(
    args: I,
    env_get: impl Fn(&str) -> Option<String>,
) -> Vec<GraphicsProfile>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut forced: Option<GraphicsProfile> = None;
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        let text = arg.as_ref();
        if text == SOFTWARE_ARG_FLAG {
            forced = Some(default_software_profile());
        } else if let Some(val) = text.strip_prefix(GRAPHICS_ARG_PREFIX) {
            forced = GraphicsProfile::from_user_flag(val);
        } else if text == GRAPHICS_ARG_FLAG
            && let Some(next) = iter.next()
        {
            forced = GraphicsProfile::from_user_flag(next.as_ref());
        }
    }

    if let Some(profile) = forced
        && profile != GraphicsProfile::Auto
    {
        return vec![profile];
    }
    if forced.is_none() {
        if env_get("PAPERCRAFT_SOFTWARE").is_some_and(|v| is_truthy_env(&v)) {
            return vec![default_software_profile()];
        }
        if let Some(raw) = env_get("PAPERCRAFT_GRAPHICS")
            && let Some(profile) = GraphicsProfile::from_user_flag(&raw)
            && profile != GraphicsProfile::Auto
        {
            return vec![profile];
        }
        if env_get("WGPU_BACKEND").is_some_and(|v| !v.trim().is_empty())
            || env_get("WGPU_ADAPTER_NAME").is_some_and(|v| !v.trim().is_empty())
        {
            return if cfg!(target_os = "windows") {
                vec![GraphicsProfile::Auto, GraphicsProfile::Dx12Software]
            } else {
                vec![GraphicsProfile::Auto]
            };
        }
    }

    if cfg!(target_os = "windows") {
        vec![
            GraphicsProfile::Dx12Hardware,
            GraphicsProfile::VulkanHardware,
            GraphicsProfile::Dx12Software,
            GraphicsProfile::OpenGl,
        ]
    } else {
        vec![GraphicsProfile::Auto, GraphicsProfile::SoftwareFallback]
    }
}

pub(crate) fn compatible_wgpu_limits(adapter_limits: &wgpu::Limits) -> wgpu::Limits {
    let base = wgpu::Limits::downlevel_webgl2_defaults();
    wgpu::Limits {
        max_texture_dimension_1d: adapter_limits.max_texture_dimension_1d.min(8192),
        max_texture_dimension_2d: adapter_limits.max_texture_dimension_2d.min(8192),
        max_texture_dimension_3d: adapter_limits.max_texture_dimension_3d.min(256),
        max_texture_array_layers: base
            .max_texture_array_layers
            .min(adapter_limits.max_texture_array_layers),
        max_bind_groups: base.max_bind_groups.min(adapter_limits.max_bind_groups),
        max_bind_groups_plus_vertex_buffers: base
            .max_bind_groups_plus_vertex_buffers
            .min(adapter_limits.max_bind_groups_plus_vertex_buffers),
        max_bindings_per_bind_group: base
            .max_bindings_per_bind_group
            .min(adapter_limits.max_bindings_per_bind_group),
        max_dynamic_uniform_buffers_per_pipeline_layout: base
            .max_dynamic_uniform_buffers_per_pipeline_layout
            .min(adapter_limits.max_dynamic_uniform_buffers_per_pipeline_layout),
        max_sampled_textures_per_shader_stage: base
            .max_sampled_textures_per_shader_stage
            .min(adapter_limits.max_sampled_textures_per_shader_stage),
        max_samplers_per_shader_stage: base
            .max_samplers_per_shader_stage
            .min(adapter_limits.max_samplers_per_shader_stage),
        max_uniform_buffers_per_shader_stage: base
            .max_uniform_buffers_per_shader_stage
            .min(adapter_limits.max_uniform_buffers_per_shader_stage),
        max_uniform_buffer_binding_size: base
            .max_uniform_buffer_binding_size
            .min(adapter_limits.max_uniform_buffer_binding_size),
        max_vertex_buffers: base
            .max_vertex_buffers
            .min(adapter_limits.max_vertex_buffers),
        max_vertex_attributes: base
            .max_vertex_attributes
            .min(adapter_limits.max_vertex_attributes),
        max_vertex_buffer_array_stride: base
            .max_vertex_buffer_array_stride
            .min(adapter_limits.max_vertex_buffer_array_stride),
        max_inter_stage_shader_variables: base
            .max_inter_stage_shader_variables
            .min(adapter_limits.max_inter_stage_shader_variables),
        min_uniform_buffer_offset_alignment: base
            .min_uniform_buffer_offset_alignment
            .max(adapter_limits.min_uniform_buffer_offset_alignment),
        min_storage_buffer_offset_alignment: base
            .min_storage_buffer_offset_alignment
            .max(adapter_limits.min_storage_buffer_offset_alignment),
        max_color_attachments: base
            .max_color_attachments
            .min(adapter_limits.max_color_attachments),
        max_color_attachment_bytes_per_sample: base
            .max_color_attachment_bytes_per_sample
            .min(adapter_limits.max_color_attachment_bytes_per_sample),
        max_buffer_size: base.max_buffer_size.min(adapter_limits.max_buffer_size),
        max_non_sampler_bindings: base
            .max_non_sampler_bindings
            .min(adapter_limits.max_non_sampler_bindings),
        max_buffers_and_acceleration_structures_per_shader_stage: base
            .max_buffers_and_acceleration_structures_per_shader_stage
            .min(adapter_limits.max_buffers_and_acceleration_structures_per_shader_stage),
        ..base
    }
}

fn compatible_device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor {
        label: Some("papercraft-server wgpu device"),
        required_features: wgpu::Features::empty(),
        required_limits: compatible_wgpu_limits(&adapter.limits()),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    }
}

fn default_backend_options() -> wgpu::BackendOptions {
    #[cfg(target_os = "windows")]
    {
        let mut opts = wgpu::BackendOptions::from_env_or_default();
        if std::env::var_os("WGPU_DX12_COMPILER").is_none() {
            opts.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
        }
        opts
    }
    #[cfg(not(target_os = "windows"))]
    {
        wgpu::BackendOptions::from_env_or_default()
    }
}

fn hardware_device_rank(device_type: wgpu::DeviceType, power_pref: wgpu::PowerPreference) -> u8 {
    match power_pref {
        wgpu::PowerPreference::LowPower => match device_type {
            wgpu::DeviceType::IntegratedGpu => 1,
            wgpu::DeviceType::DiscreteGpu => 2,
            wgpu::DeviceType::Other => 3,
            wgpu::DeviceType::VirtualGpu => 4,
            wgpu::DeviceType::Cpu => 5,
        },
        wgpu::PowerPreference::HighPerformance => match device_type {
            wgpu::DeviceType::DiscreteGpu => 1,
            wgpu::DeviceType::IntegratedGpu => 2,
            wgpu::DeviceType::Other => 3,
            wgpu::DeviceType::VirtualGpu => 4,
            wgpu::DeviceType::Cpu => 5,
        },
        wgpu::PowerPreference::None => 0,
    }
}

fn software_adapter_rank(name: &str) -> u8 {
    let lower = name.to_ascii_lowercase();
    if lower.contains("microsoft basic render driver") || lower.contains("warp") {
        0
    } else {
        1
    }
}

fn build_adapter_selector(
    profile: GraphicsProfile,
    power_pref: wgpu::PowerPreference,
) -> NativeAdapterSelectorMethod {
    let mode = profile.adapter_mode();
    let name_filter = std::env::var("WGPU_ADAPTER_NAME")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    Arc::new(move |adapters, surface| {
        let mut eligible: Vec<usize> = adapters
            .iter()
            .enumerate()
            .filter(|(_, adapter)| surface.is_none_or(|s| adapter.is_surface_supported(s)))
            .filter(|(_, adapter)| {
                let info = adapter.get_info();
                let mode_ok = match mode {
                    AdapterMode::HardwareOnly => info.device_type != wgpu::DeviceType::Cpu,
                    AdapterMode::SoftwareOnly => info.device_type == wgpu::DeviceType::Cpu,
                    AdapterMode::Any => true,
                };
                let name_ok = name_filter
                    .as_ref()
                    .is_none_or(|f| info.name.to_ascii_lowercase().contains(f));
                mode_ok && name_ok
            })
            .map(|(idx, _)| idx)
            .collect();

        eligible.sort_by_key(|&idx| {
            let info = adapters[idx].get_info();
            match mode {
                AdapterMode::SoftwareOnly => (software_adapter_rank(&info.name), idx),
                AdapterMode::HardwareOnly | AdapterMode::Any => {
                    (hardware_device_rank(info.device_type, power_pref), idx)
                }
            }
        });

        let Some(best_idx) = eligible.into_iter().next() else {
            return Err(format!(
                "No compatible adapter found for {}",
                profile.display_name()
            ));
        };
        Ok(adapters[best_idx].clone())
    })
}

pub(crate) fn build_wgpu_configuration(profile: GraphicsProfile) -> WgpuConfiguration {
    let power_preference =
        wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
    let mut config = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(ref mut create_new) = config.wgpu_setup {
        create_new.instance_descriptor = wgpu::InstanceDescriptor {
            backends: profile.backends(),
            flags: wgpu::InstanceFlags::from_build_config().with_env(),
            backend_options: default_backend_options(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        };
        create_new.power_preference = power_preference;
        create_new.native_adapter_selector =
            Some(build_adapter_selector(profile, power_preference));
        create_new.device_descriptor = Arc::new(compatible_device_descriptor);
    }
    config
}

pub(crate) fn format_startup_failure_message(attempts: &[(String, String)]) -> String {
    let mut msg = String::from(
        "PaperCraft Server could not initialize a compatible graphics device on this computer.\n\n",
    );
    if !attempts.is_empty() {
        msg.push_str("Graphics backends tried:\n");
        for (label, detail) in attempts {
            let _ = writeln!(msg, "- {label}: {detail}");
        }
        msg.push('\n');
    }
    msg.push_str(
        "What you can try:\n\
- Update your graphics drivers and restart Windows.\n\
- Launch with --software to force software rendering.\n\
- Or run the headless CLI server (`papercraft-server-cli`) without a GUI.",
    );
    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_profiles_honor_flags_and_env() {
        let none = |_: &str| None;
        let default_list = candidate_profiles_for_launch(["papercraft-server.exe"], none);
        if cfg!(target_os = "windows") {
            assert_eq!(default_list[0], GraphicsProfile::Dx12Hardware);
            assert!(default_list.contains(&GraphicsProfile::Dx12Software));
        } else {
            assert_eq!(default_list[0], GraphicsProfile::Auto);
        }

        assert_eq!(
            candidate_profiles_for_launch(["papercraft-server.exe", "--software"], none),
            vec![default_software_profile()]
        );
        assert_eq!(
            candidate_profiles_for_launch(["papercraft-server.exe", "--graphics=vulkan"], none),
            vec![GraphicsProfile::VulkanHardware]
        );
        assert_eq!(
            candidate_profiles_for_launch(["papercraft-server.exe"], |k| {
                (k == "WGPU_BACKEND").then(|| "gl".to_string())
            })[0],
            GraphicsProfile::Auto
        );
    }

    #[test]
    fn compatible_wgpu_limits_clamps_weak_adapters() {
        let weak = wgpu::Limits {
            max_texture_dimension_2d: 2048,
            max_buffer_size: 64 << 20,
            min_uniform_buffer_offset_alignment: 512,
            max_uniform_buffers_per_shader_stage: 8,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        };
        let clamped = compatible_wgpu_limits(&weak);
        assert_eq!(clamped.max_texture_dimension_2d, 2048);
        assert_eq!(clamped.max_buffer_size, 64 << 20);
        assert_eq!(clamped.min_uniform_buffer_offset_alignment, 512);
        assert_eq!(clamped.max_uniform_buffers_per_shader_stage, 8);
    }

    #[test]
    fn failure_message_lists_attempts_and_workarounds() {
        let msg = format_startup_failure_message(&[(
            "DirectX 12 (Hardware)".to_string(),
            "no adapter".to_string(),
        )]);
        assert!(msg.contains("DirectX 12 (Hardware): no adapter"));
        assert!(msg.contains("--software"));
        assert!(msg.contains("papercraft-server-cli"));
    }
}

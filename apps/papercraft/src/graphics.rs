//! Crash-isolated graphics backend probing, fallback ordering, and startup diagnostics.

use std::fmt::Write as _;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
#[cfg(target_os = "windows")]
use std::process::{Command, Stdio};
use std::sync::Arc;
#[cfg(target_os = "windows")]
use std::sync::mpsc;
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{self, NativeAdapterSelectorMethod, WgpuConfiguration, WgpuSetup};
use eframe::wgpu;

const GRAPHICS_CACHE_FILE: &str = ".graphics_profile";
const GRAPHICS_GUARD_FILE: &str = ".graphics_startup_guard";
const PROBE_ARG_PREFIX: &str = "--probe-graphics=";
const PROBE_ARG_FLAG: &str = "--probe-graphics";
const GRAPHICS_ARG_PREFIX: &str = "--graphics=";
const GRAPHICS_ARG_FLAG: &str = "--graphics";
const SOFTWARE_ARG_FLAG: &str = "--software";
#[cfg(target_os = "windows")]
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(target_os = "windows")]
const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(25);
#[cfg(target_os = "windows")]
const PROBE_PIPE_DRAIN_TIMEOUT: Duration = Duration::from_millis(250);
#[cfg(any(target_os = "windows", test))]
const MAX_PROBE_OUTPUT_BYTES: usize = 4096;
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

    pub(crate) fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dx12-hw" => Some(Self::Dx12Hardware),
            "vulkan-hw" => Some(Self::VulkanHardware),
            "dx12-warp" => Some(Self::Dx12Software),
            "gl" | "opengl" => Some(Self::OpenGl),
            "auto" => Some(Self::Auto),
            "software" => Some(Self::SoftwareFallback),
            _ => None,
        }
    }

    pub(crate) fn from_user_flag(raw: &str) -> Option<Self> {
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

    pub(crate) fn backends(self) -> wgpu::Backends {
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

pub(crate) const fn default_software_profile() -> GraphicsProfile {
    if cfg!(target_os = "windows") {
        GraphicsProfile::Dx12Software
    } else {
        GraphicsProfile::SoftwareFallback
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphicsPreference {
    Auto,
    Forced(GraphicsProfile),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchGraphicsAction {
    Probe(GraphicsProfile),
    Run(GraphicsPreference),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProbeRecord {
    pub(crate) profile: GraphicsProfile,
    pub(crate) ok: bool,
    pub(crate) detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AttemptSummary {
    pub(crate) label: String,
    pub(crate) detail: String,
}

#[derive(Clone, Copy, Debug)]
struct AdapterCandidate<'a> {
    name: &'a str,
    device_type: wgpu::DeviceType,
    surface_compatible: bool,
}

fn is_truthy_env(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub(crate) fn parse_launch_graphics_action<I, S>(
    args: I,
    env_get: impl Fn(&str) -> Option<String>,
) -> LaunchGraphicsAction
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut forced: Option<GraphicsProfile> = None;
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        let text = arg.as_ref();
        if let Some(val) = text.strip_prefix(PROBE_ARG_PREFIX) {
            if let Some(profile) = GraphicsProfile::from_id(val) {
                return LaunchGraphicsAction::Probe(profile);
            }
        } else if text == PROBE_ARG_FLAG {
            if let Some(next) = iter.next()
                && let Some(profile) = GraphicsProfile::from_id(next.as_ref())
            {
                return LaunchGraphicsAction::Probe(profile);
            }
        } else if text == SOFTWARE_ARG_FLAG {
            forced = Some(default_software_profile());
        } else if let Some(val) = text.strip_prefix(GRAPHICS_ARG_PREFIX) {
            forced = GraphicsProfile::from_user_flag(val);
        } else if text == GRAPHICS_ARG_FLAG
            && let Some(next) = iter.next()
        {
            forced = GraphicsProfile::from_user_flag(next.as_ref());
        }
    }

    if let Some(profile) = forced {
        return if profile == GraphicsProfile::Auto {
            LaunchGraphicsAction::Run(GraphicsPreference::Auto)
        } else {
            LaunchGraphicsAction::Run(GraphicsPreference::Forced(profile))
        };
    }

    if env_get("PAPERCRAFT_SOFTWARE").is_some_and(|v| is_truthy_env(&v)) {
        return LaunchGraphicsAction::Run(GraphicsPreference::Forced(default_software_profile()));
    }
    if let Some(raw) = env_get("PAPERCRAFT_GRAPHICS")
        && let Some(profile) = GraphicsProfile::from_user_flag(&raw)
    {
        return if profile == GraphicsProfile::Auto {
            LaunchGraphicsAction::Run(GraphicsPreference::Auto)
        } else {
            LaunchGraphicsAction::Run(GraphicsPreference::Forced(profile))
        };
    }
    if env_get("WGPU_BACKEND").is_some_and(|v| !v.trim().is_empty())
        || env_get("WGPU_ADAPTER_NAME").is_some_and(|v| !v.trim().is_empty())
    {
        return LaunchGraphicsAction::Run(GraphicsPreference::Forced(GraphicsProfile::Auto));
    }

    LaunchGraphicsAction::Run(GraphicsPreference::Auto)
}

fn default_backend_options() -> wgpu::BackendOptions {
    #[cfg(target_os = "windows")]
    {
        let mut opts = wgpu::BackendOptions::from_env_or_default();
        if std::env::var_os("WGPU_DX12_COMPILER").is_none() {
            // Prefer Windows' built-in d3dcompiler_47.dll over stray dxcompiler.dll binaries on PATH.
            opts.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
        }
        opts
    }
    #[cfg(not(target_os = "windows"))]
    {
        wgpu::BackendOptions::from_env_or_default()
    }
}

fn default_power_preference() -> wgpu::PowerPreference {
    wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower)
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

fn select_adapter_index(
    candidates: &[AdapterCandidate<'_>],
    mode: AdapterMode,
    power_pref: wgpu::PowerPreference,
    adapter_name_filter: Option<&str>,
) -> Option<usize> {
    let filter_lower = adapter_name_filter
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut eligible: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.surface_compatible)
        .filter(|(_, c)| match mode {
            AdapterMode::HardwareOnly => c.device_type != wgpu::DeviceType::Cpu,
            AdapterMode::SoftwareOnly => c.device_type == wgpu::DeviceType::Cpu,
            AdapterMode::Any => true,
        })
        .filter(|(_, c)| {
            filter_lower
                .as_ref()
                .is_none_or(|f| c.name.to_ascii_lowercase().contains(f))
        })
        .map(|(idx, _)| idx)
        .collect();

    if eligible.is_empty() {
        return None;
    }

    eligible.sort_by_key(|&idx| {
        let c = candidates[idx];
        match mode {
            AdapterMode::SoftwareOnly => (software_adapter_rank(c.name), idx),
            AdapterMode::HardwareOnly | AdapterMode::Any => {
                (hardware_device_rank(c.device_type, power_pref), idx)
            }
        }
    });
    eligible.into_iter().next()
}

fn describe_adapters(adapters: &[wgpu::Adapter]) -> String {
    if adapters.is_empty() {
        return "none".to_string();
    }
    adapters
        .iter()
        .map(|a| {
            let info = a.get_info();
            format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn build_adapter_selector(
    profile: GraphicsProfile,
    power_pref: wgpu::PowerPreference,
) -> NativeAdapterSelectorMethod {
    let mode = profile.adapter_mode();
    let name_filter = std::env::var("WGPU_ADAPTER_NAME").ok();
    Arc::new(move |adapters, surface| {
        let infos: Vec<wgpu::AdapterInfo> = adapters.iter().map(wgpu::Adapter::get_info).collect();
        let candidates: Vec<AdapterCandidate<'_>> = adapters
            .iter()
            .zip(infos.iter())
            .map(|(adapter, info)| AdapterCandidate {
                name: &info.name,
                device_type: info.device_type,
                surface_compatible: surface.is_none_or(|s| adapter.is_surface_supported(s)),
            })
            .collect();
        let Some(idx) = select_adapter_index(&candidates, mode, power_pref, name_filter.as_deref())
        else {
            return Err(format!(
                "No compatible adapter found for {} (available: {})",
                profile.display_name(),
                describe_adapters(adapters)
            ));
        };
        Ok(adapters[idx].clone())
    })
}

pub(crate) fn build_wgpu_configuration(profile: GraphicsProfile) -> WgpuConfiguration {
    let power_preference = default_power_preference();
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
        create_new.device_descriptor =
            Arc::new(papercraft_ui_egui::compatible_wgpu_device_descriptor);
    }
    config
}

fn poll_future_sync<F: std::future::Future>(fut: F) -> Option<F::Output> {
    let mut fut = std::pin::pin!(fut);
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    for _ in 0..128 {
        match fut.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(out) => return Some(out),
            std::task::Poll::Pending => std::thread::yield_now(),
        }
    }
    None
}

fn pop_scope_err(scope: wgpu::ErrorScopeGuard, label: &str) -> Option<String> {
    match poll_future_sync(scope.pop()) {
        Some(Some(err)) => Some(format!("{label}: {err}")),
        Some(None) => None,
        None => Some(format!("{label}: error scope did not resolve")),
    }
}

pub(crate) fn run_probe_mode(profile: GraphicsProfile) -> ExitCode {
    #[cfg(target_os = "windows")]
    papercraft_tablet::windows::suppress_crash_dialogs_for_probe();

    if let Err(err) = probe_profile_in_process(profile) {
        eprintln!("{err}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}

fn probe_profile_in_process(profile: GraphicsProfile) -> Result<(), String> {
    let desc = wgpu::InstanceDescriptor {
        backends: profile.backends(),
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        backend_options: default_backend_options(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: None,
    };
    let instance = wgpu::Instance::new(desc);
    let adapters = poll_future_sync(instance.enumerate_adapters(profile.backends()))
        .ok_or_else(|| "adapter enumeration did not finish".to_string())?;
    let infos: Vec<wgpu::AdapterInfo> = adapters.iter().map(wgpu::Adapter::get_info).collect();
    let candidates: Vec<AdapterCandidate<'_>> = infos
        .iter()
        .map(|info| AdapterCandidate {
            name: &info.name,
            device_type: info.device_type,
            surface_compatible: true,
        })
        .collect();
    let name_filter = std::env::var("WGPU_ADAPTER_NAME").ok();
    let Some(idx) = select_adapter_index(
        &candidates,
        profile.adapter_mode(),
        default_power_preference(),
        name_filter.as_deref(),
    ) else {
        return Err(format!(
            "no compatible adapter for {} (available: {})",
            profile.id(),
            describe_adapters(&adapters)
        ));
    };
    let adapter = &adapters[idx];
    let info = &infos[idx];
    if let Some(reason) = legacy_intel_dx12_driver_reason(info) {
        return Err(reason);
    }
    let dev_desc = papercraft_ui_egui::compatible_wgpu_device_descriptor(adapter);
    let (device, _queue) = poll_future_sync(adapter.request_device(&dev_desc))
        .ok_or_else(|| "request_device did not finish".to_string())?
        .map_err(|err| format!("request_device failed: {err}"))?;

    device.on_uncaptured_error(Arc::new(|err| {
        eprintln!("uncaptured wgpu error: {err}");
    }));

    let validation_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal_scope = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let _renderer = egui_wgpu::Renderer::new(
        &device,
        wgpu::TextureFormat::Bgra8Unorm,
        egui_wgpu::RendererOptions::default(),
    );
    let internal_err = pop_scope_err(internal_scope, "internal");
    let oom_err = pop_scope_err(oom_scope, "out-of-memory");
    let validation_err = pop_scope_err(validation_scope, "validation");
    if let Some(err) = internal_err.or(oom_err).or(validation_err) {
        return Err(format!("egui renderer init failed ({err})"));
    }

    papercraft_ui_egui::probe_gpu_ink_pipelines(&device, wgpu::TextureFormat::Bgra8Unorm)
        .map_err(|err| format!("gpu ink pipeline init failed ({err})"))?;

    let max_tex_2d = device.limits().max_texture_dimension_2d;
    println!(
        "ok: {} ({:?}, {:?}, max_tex_2d={max_tex_2d})",
        info.name, info.backend, info.device_type
    );
    Ok(())
}

const INTEL_PCI_VENDOR_ID: u32 = 0x8086;
const MIN_STABLE_INTEL_DX12_DRIVER_MAJOR: u32 = 27;

fn parse_driver_major_version(driver: &str) -> Option<u32> {
    let trimmed = driver.trim();
    let major_str = trimmed.split('.').next()?.trim();
    if major_str.is_empty() {
        return None;
    }
    major_str.parse::<u32>().ok()
}

fn is_legacy_intel_dx12_driver_fields(
    backend: wgpu::Backend,
    device_type: wgpu::DeviceType,
    vendor: u32,
    name: &str,
    driver: &str,
) -> bool {
    if backend != wgpu::Backend::Dx12 || device_type == wgpu::DeviceType::Cpu {
        return false;
    }
    let is_intel = vendor == INTEL_PCI_VENDOR_ID || name.to_ascii_lowercase().contains("intel");
    if !is_intel {
        return false;
    }
    parse_driver_major_version(driver)
        .is_some_and(|major| major > 0 && major < MIN_STABLE_INTEL_DX12_DRIVER_MAJOR)
}

fn legacy_intel_dx12_driver_reason(info: &wgpu::AdapterInfo) -> Option<String> {
    if is_legacy_intel_dx12_driver_fields(
        info.backend,
        info.device_type,
        info.vendor,
        &info.name,
        &info.driver,
    ) {
        Some(format!(
            "skipping legacy Intel DX12 driver {} on {} (WDDM <= 2.6 drivers can hang swapchain presentation; update Intel graphics driver or pass --graphics=dx12 to override)",
            info.driver.trim(),
            info.name
        ))
    } else {
        None
    }
}

fn cache_path(dir: &Path) -> PathBuf {
    dir.join(GRAPHICS_CACHE_FILE)
}

fn guard_path(dir: &Path) -> PathBuf {
    dir.join(GRAPHICS_GUARD_FILE)
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn read_cached_profile(dir: &Path, current_version: &str) -> Option<GraphicsProfile> {
    let raw = std::fs::read_to_string(cache_path(dir)).ok()?;
    let mut version: Option<&str> = None;
    let mut profile: Option<GraphicsProfile> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(v) = trimmed.strip_prefix("version=") {
            version = Some(v.trim());
        } else if let Some(p) = trimmed.strip_prefix("profile=") {
            profile = GraphicsProfile::from_id(p);
        }
    }
    if version == Some(current_version.trim()) {
        profile
    } else {
        None
    }
}

pub(crate) fn write_cached_profile(dir: &Path, current_version: &str, profile: GraphicsProfile) {
    let _ = std::fs::create_dir_all(dir);
    let body = format!(
        "version={}\nprofile={}\n",
        current_version.trim(),
        profile.id()
    );
    let _ = std::fs::write(cache_path(dir), body);
}

pub(crate) fn remove_cached_profile(dir: &Path) {
    let _ = std::fs::remove_file(cache_path(dir));
}

pub(crate) fn consume_startup_guard(dir: &Path) -> Option<GraphicsProfile> {
    let path = guard_path(dir);
    let raw = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    GraphicsProfile::from_id(&raw)
}

pub(crate) fn write_startup_guard(dir: &Path, profile: GraphicsProfile) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(guard_path(dir), format!("{}\n", profile.id()));
}

pub(crate) fn clear_startup_guard(dir: &Path) {
    let _ = std::fs::remove_file(guard_path(dir));
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn humanize_exit_code(code: u32) -> String {
    let label = match code {
        0xC000_0005 => "Access Violation",
        0xC000_00FD => "Stack Overflow",
        0xC000_001D => "Illegal Instruction",
        0xC000_0135 => "DLL Not Found",
        0xC000_0142 => "DLL Initialization Failed",
        _ if code >= 0x8000_0000 => "Native Crash / NTSTATUS",
        _ => "Exit Code",
    };
    if code >= 0x8000_0000 {
        format!("{label} (0x{code:08X})")
    } else {
        format!("{label} ({code})")
    }
}

#[cfg(any(target_os = "windows", test))]
fn drain_pipe_bounded(mut reader: impl std::io::Read) -> String {
    let mut kept = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let remaining = MAX_PROBE_OUTPUT_BYTES.saturating_sub(kept.len());
                if remaining > 0 {
                    kept.extend_from_slice(&chunk[..n.min(remaining)]);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&kept)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

#[cfg(target_os = "windows")]
fn spawn_pipe_drainer(
    pipe: Option<impl std::io::Read + Send + 'static>,
) -> Option<mpsc::Receiver<String>> {
    let reader = pipe?;
    let (tx, rx) = mpsc::channel();
    match std::thread::Builder::new()
        .name("papercraft-gfx-probe-pipe".to_string())
        .spawn(move || {
            let text = drain_pipe_bounded(reader);
            let _ = tx.send(text);
        }) {
        Ok(_) => Some(rx),
        Err(_) => None,
    }
}

#[cfg(target_os = "windows")]
fn collect_pipe_output(rx: Option<mpsc::Receiver<String>>) -> String {
    rx.and_then(|r| r.recv_timeout(PROBE_PIPE_DRAIN_TIMEOUT).ok())
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn run_child_probe(exe: &Path, profile: GraphicsProfile) -> ProbeRecord {
    let mut cmd = Command::new(exe);
    cmd.arg(format!("{PROBE_ARG_PREFIX}{}", profile.id()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    let spawned = cmd.spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(err) => {
            return ProbeRecord {
                profile,
                ok: false,
                detail: format!("failed to launch probe: {err}"),
            };
        }
    };

    // Drain stdout/stderr concurrently so verbose GPU drivers never deadlock on Windows' 4 KiB
    // anonymous pipe buffer, and bound post-exit collection so inherited handles cannot hang startup.
    let stdout_rx = spawn_pipe_drainer(child.stdout.take());
    let stderr_rx = spawn_pipe_drainer(child.stderr.take());

    let deadline = Instant::now() + PROBE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let stderr = collect_pipe_output(stderr_rx);
                    let detail = if stderr.is_empty() {
                        format!("timed out after {}s", PROBE_TIMEOUT.as_secs())
                    } else {
                        format!("timed out after {}s: {stderr}", PROBE_TIMEOUT.as_secs())
                    };
                    return ProbeRecord {
                        profile,
                        ok: false,
                        detail,
                    };
                }
                std::thread::sleep(PROBE_POLL_INTERVAL);
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return ProbeRecord {
                    profile,
                    ok: false,
                    detail: format!("probe wait failed: {err}"),
                };
            }
        }
    };

    let stdout = collect_pipe_output(stdout_rx);
    let stderr = collect_pipe_output(stderr_rx);
    let Some(st) = status else {
        return ProbeRecord {
            profile,
            ok: false,
            detail: "probe exited without status".to_string(),
        };
    };
    if st.success() {
        let detail = if stdout.is_empty() {
            "ok".to_string()
        } else {
            stdout
        };
        ProbeRecord {
            profile,
            ok: true,
            detail,
        }
    } else {
        let code_text = st
            .code()
            .map(|c| humanize_exit_code(c as u32))
            .unwrap_or_else(|| "terminated by signal".to_string());
        let detail = if stderr.is_empty() {
            code_text
        } else {
            format!("{code_text}: {stderr}")
        };
        ProbeRecord {
            profile,
            ok: false,
            detail,
        }
    }
}

#[cfg(target_os = "windows")]
fn reorder_with_fallback(
    first: GraphicsProfile,
    base: &[GraphicsProfile],
    skip: Option<GraphicsProfile>,
) -> Vec<GraphicsProfile> {
    let mut out = vec![first];
    if first != GraphicsProfile::Dx12Software && skip != Some(GraphicsProfile::Dx12Software) {
        out.push(GraphicsProfile::Dx12Software);
    }
    for &candidate in base {
        if candidate != first && skip != Some(candidate) && !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out
}

pub(crate) fn resolve_candidate_profiles(
    library_dir: Option<&Path>,
    preference: GraphicsPreference,
    current_version: &str,
) -> (Vec<GraphicsProfile>, Vec<ProbeRecord>) {
    let mut records = Vec::new();
    let crashed = library_dir.and_then(consume_startup_guard);
    if let Some(crashed_profile) = crashed {
        if let Some(dir) = library_dir {
            remove_cached_profile(dir);
        }
        records.push(ProbeRecord {
            profile: crashed_profile,
            ok: false,
            detail: "previous launch terminated during startup on this profile".to_string(),
        });
    }

    if let GraphicsPreference::Forced(profile) = preference {
        let list = if profile == GraphicsProfile::Auto {
            let mut out = vec![GraphicsProfile::Auto];
            if cfg!(target_os = "windows") && crashed != Some(GraphicsProfile::Dx12Software) {
                out.push(GraphicsProfile::Dx12Software);
            }
            out
        } else {
            vec![profile]
        };
        return (list, records);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let base = [GraphicsProfile::Auto, GraphicsProfile::SoftwareFallback];
        let filtered: Vec<GraphicsProfile> =
            base.into_iter().filter(|&p| crashed != Some(p)).collect();
        let list = if filtered.is_empty() {
            base.to_vec()
        } else {
            filtered
        };
        let _ = current_version;
        (list, records)
    }

    #[cfg(target_os = "windows")]
    {
        let base = [
            GraphicsProfile::Dx12Hardware,
            GraphicsProfile::VulkanHardware,
            GraphicsProfile::Dx12Software,
            GraphicsProfile::OpenGl,
        ];
        if crashed.is_none()
            && let Some(dir) = library_dir
            && let Some(cached) = read_cached_profile(dir, current_version)
        {
            records.push(ProbeRecord {
                profile: cached,
                ok: true,
                detail: "cached graphics profile".to_string(),
            });
            return (reorder_with_fallback(cached, &base, None), records);
        }

        let candidates: Vec<GraphicsProfile> =
            base.into_iter().filter(|&p| crashed != Some(p)).collect();
        let Ok(exe) = std::env::current_exe() else {
            let fallback = candidates
                .first()
                .copied()
                .unwrap_or(GraphicsProfile::Dx12Software);
            return (reorder_with_fallback(fallback, &base, crashed), records);
        };

        for (pos, &profile) in candidates.iter().enumerate() {
            let rec = run_child_probe(&exe, profile);
            let ok = rec.ok;
            records.push(rec);
            if ok {
                let remaining = &candidates[(pos + 1)..];
                return (reorder_with_fallback(profile, remaining, crashed), records);
            }
        }

        (Vec::new(), records)
    }
}

pub(crate) fn format_startup_failure_message(
    attempts: &[AttemptSummary],
    log_path: Option<&Path>,
) -> String {
    let mut msg = String::from(
        "PaperCraft could not initialize a compatible graphics device on this computer.\n\n",
    );
    if !attempts.is_empty() {
        msg.push_str("Graphics backends tried:\n");
        for attempt in attempts {
            let _ = writeln!(msg, "- {}: {}", attempt.label, attempt.detail);
        }
        msg.push('\n');
    }
    msg.push_str("What you can try:\n");
    msg.push_str("- Update your graphics drivers and restart Windows.\n");
    msg.push_str("- Launch PaperCraft with the --software flag to force software rendering.\n");
    msg.push_str("- Try the browser version at https://web.papercraft.ink/\n");
    if let Some(path) = log_path {
        let _ = writeln!(msg, "- Inspect the diagnostic log at: {}", path.display());
    }
    msg.push_str(
        "\nMinimum Desktop requirements: Windows 10 64-bit, 2-core CPU, 4 GB RAM (8 GB recommended), \
and DirectX 12 (or WARP software rendering), Vulkan, or OpenGL 3.3.",
    );
    msg
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> (PathBuf, impl Drop) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "papercraft_gfx_test_{tag}_{}_{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        (dir.clone(), Guard(dir))
    }

    #[test]
    fn cli_and_env_parsing_respects_precedence() {
        let none = |_: &str| None;
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe"], none),
            LaunchGraphicsAction::Run(GraphicsPreference::Auto)
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe", "--probe-graphics=dx12-warp"], none),
            LaunchGraphicsAction::Probe(GraphicsProfile::Dx12Software)
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe", "--probe-graphics", "vulkan-hw"], none),
            LaunchGraphicsAction::Probe(GraphicsProfile::VulkanHardware)
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe", "--software"], none),
            LaunchGraphicsAction::Run(GraphicsPreference::Forced(default_software_profile()))
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe", "--graphics=vulkan"], none),
            LaunchGraphicsAction::Run(GraphicsPreference::Forced(GraphicsProfile::VulkanHardware))
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe", "--graphics", "gl"], none),
            LaunchGraphicsAction::Run(GraphicsPreference::Forced(GraphicsProfile::OpenGl))
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe", "--graphics=auto"], |k| {
                (k == "WGPU_BACKEND").then(|| "dx12".to_string())
            }),
            LaunchGraphicsAction::Run(GraphicsPreference::Auto)
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe"], |k| {
                (k == "WGPU_BACKEND").then(|| "vulkan".to_string())
            }),
            LaunchGraphicsAction::Run(GraphicsPreference::Forced(GraphicsProfile::Auto))
        );
        assert_eq!(
            parse_launch_graphics_action(["papercraft.exe"], |k| {
                (k == "PAPERCRAFT_SOFTWARE").then(|| "true".to_string())
            }),
            LaunchGraphicsAction::Run(GraphicsPreference::Forced(default_software_profile()))
        );
    }

    #[test]
    fn cache_roundtrip_and_version_mismatch_invalidates() {
        let (dir, _guard) = temp_dir("cache");
        assert_eq!(read_cached_profile(&dir, "0.15.0"), None);

        write_cached_profile(&dir, "0.15.0", GraphicsProfile::Dx12Hardware);
        assert_eq!(
            read_cached_profile(&dir, "0.15.0"),
            Some(GraphicsProfile::Dx12Hardware)
        );
        assert_eq!(read_cached_profile(&dir, "0.16.0"), None);

        remove_cached_profile(&dir);
        assert_eq!(read_cached_profile(&dir, "0.15.0"), None);
    }

    #[test]
    fn startup_guard_detects_previous_crash_and_invalidates_cache() {
        let (dir, _guard) = temp_dir("guard");
        write_cached_profile(&dir, "0.15.0", GraphicsProfile::Dx12Hardware);
        write_startup_guard(&dir, GraphicsProfile::Dx12Hardware);

        let (profiles, records) = resolve_candidate_profiles(
            Some(&dir),
            GraphicsPreference::Forced(GraphicsProfile::Auto),
            "0.15.0",
        );
        assert!(
            records
                .iter()
                .any(|r| { r.profile == GraphicsProfile::Dx12Hardware && !r.ok })
        );
        assert_eq!(read_cached_profile(&dir, "0.15.0"), None);
        assert_eq!(consume_startup_guard(&dir), None);
        assert!(!profiles.is_empty());

        clear_startup_guard(&dir);
    }

    #[test]
    fn adapter_selection_filters_hardware_software_and_name() {
        let adapters = [
            AdapterCandidate {
                name: "Microsoft Basic Render Driver",
                device_type: wgpu::DeviceType::Cpu,
                surface_compatible: true,
            },
            AdapterCandidate {
                name: "Discrete GPU",
                device_type: wgpu::DeviceType::DiscreteGpu,
                surface_compatible: true,
            },
            AdapterCandidate {
                name: "Integrated GPU",
                device_type: wgpu::DeviceType::IntegratedGpu,
                surface_compatible: true,
            },
            AdapterCandidate {
                name: "Incompatible GPU",
                device_type: wgpu::DeviceType::DiscreteGpu,
                surface_compatible: false,
            },
        ];

        assert_eq!(
            select_adapter_index(
                &adapters,
                AdapterMode::HardwareOnly,
                wgpu::PowerPreference::LowPower,
                None
            ),
            Some(2)
        );
        assert_eq!(
            select_adapter_index(
                &adapters,
                AdapterMode::HardwareOnly,
                wgpu::PowerPreference::HighPerformance,
                None
            ),
            Some(1)
        );
        assert_eq!(
            select_adapter_index(
                &adapters,
                AdapterMode::SoftwareOnly,
                wgpu::PowerPreference::LowPower,
                None
            ),
            Some(0)
        );
        assert_eq!(
            select_adapter_index(
                &adapters,
                AdapterMode::Any,
                wgpu::PowerPreference::LowPower,
                Some("discrete")
            ),
            Some(1)
        );
        assert_eq!(
            select_adapter_index(
                &adapters,
                AdapterMode::HardwareOnly,
                wgpu::PowerPreference::LowPower,
                Some("basic render")
            ),
            None
        );
    }

    #[test]
    fn failure_message_and_ntstatus_formatting_are_readable() {
        assert_eq!(
            humanize_exit_code(0xC000_0005),
            "Access Violation (0xC0000005)"
        );
        assert_eq!(
            humanize_exit_code(0xC000_00FD),
            "Stack Overflow (0xC00000FD)"
        );
        assert_eq!(
            humanize_exit_code(0xC000_001D),
            "Illegal Instruction (0xC000001D)"
        );
        assert_eq!(humanize_exit_code(2), "Exit Code (2)");

        let attempts = [AttemptSummary {
            label: "DirectX 12 (Hardware)".to_string(),
            detail: "Access Violation (0xC0000005)".to_string(),
        }];
        let msg =
            format_startup_failure_message(&attempts, Some(Path::new("library/papercraft.log")));
        assert!(msg.contains("DirectX 12 (Hardware): Access Violation (0xC0000005)"));
        assert!(msg.contains("--software"));
        assert!(msg.contains("https://web.papercraft.ink/"));
        assert!(msg.contains("library/papercraft.log"));
        assert!(msg.contains("4 GB RAM"));
    }

    #[test]
    fn drain_pipe_bounded_drains_large_streams_without_exceeding_cap() {
        let mut payload = b"  line one \n\n line two \n".to_vec();
        payload.resize(MAX_PROBE_OUTPUT_BYTES * 4, b'x');
        let mut cursor = std::io::Cursor::new(payload);
        let text = drain_pipe_bounded(&mut cursor);
        assert_eq!(cursor.position() as usize, MAX_PROBE_OUTPUT_BYTES * 4);
        assert!(text.starts_with("line one | line two | "));
        assert!(text.len() <= MAX_PROBE_OUTPUT_BYTES + 16);
    }

    #[test]
    fn legacy_intel_dx12_driver_guard_flags_old_wddm_26_and_allows_modern() {
        assert!(is_legacy_intel_dx12_driver_fields(
            wgpu::Backend::Dx12,
            wgpu::DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) UHD Graphics 630",
            "26.20.100.7262",
        ));
        assert!(!is_legacy_intel_dx12_driver_fields(
            wgpu::Backend::Dx12,
            wgpu::DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) UHD Graphics 630",
            "31.0.101.2134",
        ));
        assert!(!is_legacy_intel_dx12_driver_fields(
            wgpu::Backend::Dx12,
            wgpu::DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) Iris(R) Xe Graphics",
            "27.20.100.8681",
        ));
        assert!(!is_legacy_intel_dx12_driver_fields(
            wgpu::Backend::Dx12,
            wgpu::DeviceType::Cpu,
            0x1414,
            "Microsoft Basic Render Driver",
            "10.0.26100.10248",
        ));
        assert!(!is_legacy_intel_dx12_driver_fields(
            wgpu::Backend::Vulkan,
            wgpu::DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) UHD Graphics 630",
            "26.20.100.7262",
        ));
        assert!(!is_legacy_intel_dx12_driver_fields(
            wgpu::Backend::Dx12,
            wgpu::DeviceType::DiscreteGpu,
            0x10DE,
            "NVIDIA GeForce RTX 3060",
            "26.21.14.4250",
        ));
        assert!(!is_legacy_intel_dx12_driver_fields(
            wgpu::Backend::Dx12,
            wgpu::DeviceType::IntegratedGpu,
            INTEL_PCI_VENDOR_ID,
            "Intel(R) UHD Graphics 630",
            "",
        ));
    }
}

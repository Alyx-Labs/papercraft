//! Local-only desktop window geometry, state, and monitor restoration for Windows and macOS.
//!
//! Window placement is persisted strictly to `<desktop_root>/desktop_window_state.json`,
//! outside synced notebook folders and completely separate from logical session state
//! (`local_session_state.json`) and studio preferences (`studio_prefs.json`).

use std::path::Path;
#[cfg(any(target_os = "windows", target_os = "macos", test))]
use std::path::PathBuf;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::sync::{Arc, Weak};
#[cfg(any(target_os = "windows", target_os = "macos", test))]
use std::time::{Duration, Instant};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::time::{SystemTime, UNIX_EPOCH};

use papercraft_sync::{DEFAULT_WINDOW_INNER_HEIGHT, DEFAULT_WINDOW_INNER_WIDTH};
#[cfg(any(target_os = "windows", target_os = "macos", test))]
use papercraft_sync::{
    DesktopDisplayRect, DesktopMonitorSnapshot, DesktopWindowGeometry, DesktopWindowMode,
    DesktopWindowState, WindowCoordinateSpace,
};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use papercraft_sync::{
    MonitorMatchReason, StoreLoadOutcome, is_desktop_window_persistence_supported,
    load_desktop_window_state_checked, resolve_window_placement, save_desktop_window_state,
};
use papercraft_ui_egui::PlatformHooks;

#[cfg(any(target_os = "windows", target_os = "macos"))]
const SAMPLE_INTERVAL: Duration = Duration::from_millis(250);
#[cfg(any(target_os = "windows", target_os = "macos", test))]
const PERSIST_DEBOUNCE: Duration = Duration::from_millis(900);
#[cfg(any(target_os = "windows", target_os = "macos", test))]
const STARTUP_SETTLE_GRACE: Duration = Duration::from_millis(350);
#[cfg(any(target_os = "windows", target_os = "macos", test))]
const MIN_VALID_SAMPLE_DIM: f64 = 120.0;
#[cfg(any(target_os = "windows", target_os = "macos", test))]
const MINIMIZED_COORD_SENTINEL: f64 = -20_000.0;

/// Pre-launch desktop window plan loaded from local app-private storage.
#[derive(Clone, Debug)]
pub(crate) struct StartupWindowPlan {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    desktop_root: Option<PathBuf>,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    saved_state: Option<DesktopWindowState>,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    file_locked: bool,
    initial_inner_size: [f32; 2],
}

impl StartupWindowPlan {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub(crate) fn load(library_dir: Option<&Path>) -> Self {
        let default_size = [
            DEFAULT_WINDOW_INNER_WIDTH as f32,
            DEFAULT_WINDOW_INNER_HEIGHT as f32,
        ];
        if !is_desktop_window_persistence_supported() {
            return Self {
                desktop_root: None,
                saved_state: None,
                file_locked: false,
                initial_inner_size: default_size,
            };
        }
        let Some(dir) = library_dir else {
            return Self {
                desktop_root: None,
                saved_state: None,
                file_locked: false,
                initial_inner_size: default_size,
            };
        };

        let (saved_state, file_locked) = match load_desktop_window_state_checked(dir) {
            StoreLoadOutcome::Loaded(state) => (Some(state), false),
            StoreLoadOutcome::Missing => (None, false),
            StoreLoadOutcome::Corrupt(err) => {
                log::warn!(
                    "Desktop window state is corrupt and will be preserved untouched: {err}"
                );
                (None, true)
            }
            StoreLoadOutcome::NewerSchema { found, supported } => {
                log::warn!(
                    "Desktop window state uses newer schema v{found} (supported v{supported}); \
                     preserving file untouched"
                );
                (None, true)
            }
            StoreLoadOutcome::Encrypted { .. } => {
                log::warn!("Desktop window state is unexpectedly encrypted; preserving untouched");
                (None, true)
            }
        };

        let initial_inner_size = saved_state
            .as_ref()
            .and_then(|saved| {
                let monitors = query_live_monitors(None);
                resolve_window_placement(saved, &monitors)
            })
            .map_or(default_size, |resolved| {
                [resolved.inner_width as f32, resolved.inner_height as f32]
            });

        Self {
            desktop_root: Some(dir.to_path_buf()),
            saved_state,
            file_locked,
            initial_inner_size,
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    pub(crate) fn load(_library_dir: Option<&Path>) -> Self {
        Self {
            initial_inner_size: [
                DEFAULT_WINDOW_INNER_WIDTH as f32,
                DEFAULT_WINDOW_INNER_HEIGHT as f32,
            ],
        }
    }

    pub(crate) const fn initial_inner_size(&self) -> [f32; 2] {
        self.initial_inner_size
    }
}

/// Restores saved window geometry/monitor/maximize state before the first presented frame
/// and wires the local-only persistence tracker into `hooks.sync_window_state`.
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) fn restore_and_attach_window_tracker(
    cc: &eframe::CreationContext<'_>,
    plan: &StartupWindowPlan,
    hooks: &mut PlatformHooks,
) {
    if !is_desktop_window_persistence_supported() {
        return;
    }
    let Some(window) = cc.winit_window() else {
        return;
    };
    let (restored_state, defer_startup_maximize) = apply_startup_placement(window, plan);
    let Some(ref desktop_root) = plan.desktop_root else {
        return;
    };

    let mut tracker = DesktopWindowTracker {
        window: Arc::downgrade(window),
        egui_ctx: cc.egui_ctx.clone(),
        desktop_root: desktop_root.clone(),
        core: WindowTrackerCore::new(plan.saved_state.clone(), restored_state, plan.file_locked),
        last_sample_at: None,
        last_observed_key: None,
        cached_monitor: None,
        pending_startup_maximize: defer_startup_maximize,
    };
    hooks.sync_window_state = Some(Box::new(move |flush_now| {
        tracker.sync(flush_now);
    }));
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub(crate) fn restore_and_attach_window_tracker(
    _cc: &eframe::CreationContext<'_>,
    _plan: &StartupWindowPlan,
    _hooks: &mut PlatformHooks,
) {
}

#[cfg(any(target_os = "windows", target_os = "macos", test))]
fn monitor_snapshot_from_tablet(
    info: &papercraft_tablet::DisplayMonitorInfo,
) -> DesktopMonitorSnapshot {
    DesktopMonitorSnapshot {
        id: info.id.clone(),
        name: info.name.clone(),
        bounds: DesktopDisplayRect::new(
            info.bounds.x,
            info.bounds.y,
            info.bounds.width,
            info.bounds.height,
        ),
        work_area: DesktopDisplayRect::new(
            info.work_area.x,
            info.work_area.y,
            info.work_area.width,
            info.work_area.height,
        ),
        scale_factor: info.scale_factor,
        is_primary: info.is_primary,
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn fallback_winit_monitors(window: &winit::window::Window) -> Vec<DesktopMonitorSnapshot> {
    let primary = window.primary_monitor();
    let space = WindowCoordinateSpace::native();
    window
        .available_monitors()
        .enumerate()
        .map(|(idx, monitor)| {
            let scale = monitor.scale_factor();
            let scale = if scale.is_finite() && scale >= 0.5 {
                scale
            } else {
                1.0
            };
            let pos = monitor.position();
            let size = monitor.size();
            let (x, y, width, height) = match space {
                WindowCoordinateSpace::PhysicalPixels => (
                    f64::from(pos.x),
                    f64::from(pos.y),
                    f64::from(size.width),
                    f64::from(size.height),
                ),
                WindowCoordinateSpace::LogicalPoints => (
                    f64::from(pos.x) / scale,
                    f64::from(pos.y) / scale,
                    f64::from(size.width) / scale,
                    f64::from(size.height) / scale,
                ),
            };
            let bounds = DesktopDisplayRect::new(x, y, width, height);
            let is_primary = primary.as_ref().is_some_and(|p| p == &monitor) || idx == 0;
            DesktopMonitorSnapshot {
                id: format!("winit-monitor:{idx}:{x:.0},{y:.0},{width:.0}x{height:.0}"),
                name: format!("Display {}", idx + 1),
                bounds,
                work_area: bounds,
                scale_factor: scale,
                is_primary,
            }
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn query_live_monitors(window: Option<&winit::window::Window>) -> Vec<DesktopMonitorSnapshot> {
    let native: Vec<DesktopMonitorSnapshot> =
        papercraft_tablet::windows::connected_display_monitors()
            .iter()
            .map(monitor_snapshot_from_tablet)
            .collect();
    if !native.is_empty() {
        return native;
    }
    window.map_or_else(Vec::new, fallback_winit_monitors)
}

#[cfg(target_os = "macos")]
fn query_live_monitors(window: Option<&winit::window::Window>) -> Vec<DesktopMonitorSnapshot> {
    let native: Vec<DesktopMonitorSnapshot> =
        papercraft_tablet::macos::connected_display_monitors()
            .iter()
            .map(monitor_snapshot_from_tablet)
            .collect();
    if !native.is_empty() {
        return native;
    }
    window.map_or_else(Vec::new, fallback_winit_monitors)
}

#[cfg(target_os = "windows")]
fn extract_win32_hwnd(window: &winit::window::Window) -> Option<isize> {
    use winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn query_current_window_monitor(window: &winit::window::Window) -> Option<DesktopMonitorSnapshot> {
    use winit::platform::windows::MonitorHandleExtWindows as _;
    if let Some(hwnd) = extract_win32_hwnd(window)
        && let Some(info) = papercraft_tablet::windows::display_monitor_info_for_hwnd(hwnd)
    {
        return Some(monitor_snapshot_from_tablet(&info));
    }
    if let Some(monitor) = window.current_monitor()
        && let Some(info) =
            papercraft_tablet::windows::display_monitor_info_for_hmonitor(monitor.hmonitor())
    {
        return Some(monitor_snapshot_from_tablet(&info));
    }
    None
}

#[cfg(target_os = "macos")]
fn query_current_window_monitor(window: &winit::window::Window) -> Option<DesktopMonitorSnapshot> {
    use winit::platform::macos::MonitorHandleExtMacOS as _;
    let monitor = window.current_monitor()?;
    let info = papercraft_tablet::macos::display_monitor_info_for_display_id(monitor.native_id())?;
    Some(monitor_snapshot_from_tablet(&info))
}

#[cfg(target_os = "windows")]
fn current_window_monitor_key(window: &winit::window::Window) -> isize {
    use winit::platform::windows::MonitorHandleExtWindows as _;
    if let Some(hwnd) = extract_win32_hwnd(window) {
        let hm = papercraft_tablet::windows::monitor_handle_for_hwnd(hwnd);
        if hm != 0 {
            return hm;
        }
    }
    window.current_monitor().map_or(0, |m| m.hmonitor())
}

#[cfg(target_os = "macos")]
fn current_window_monitor_key(window: &winit::window::Window) -> isize {
    use winit::platform::macos::MonitorHandleExtMacOS as _;
    window
        .current_monitor()
        .map_or(0, |m| m.native_id() as isize)
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn apply_startup_placement(
    window: &winit::window::Window,
    plan: &StartupWindowPlan,
) -> (Option<DesktopWindowState>, bool) {
    let Some(saved) = plan.saved_state.as_ref() else {
        return (None, false);
    };
    let monitors = query_live_monitors(Some(window));
    let Some(resolved) = resolve_window_placement(saved, &monitors) else {
        return (None, false);
    };

    if resolved.match_reason == MonitorMatchReason::DisconnectedFallback {
        log::info!(
            "Previously used desktop monitor is disconnected; restoring window onto available monitor `{}`",
            resolved.target_monitor.name
        );
    }

    #[cfg(target_os = "windows")]
    let defer_startup_maximize = {
        let pos = winit::dpi::PhysicalPosition::new(
            resolved.outer_x.round() as i32,
            resolved.outer_y.round() as i32,
        );
        let phys_w = (resolved.inner_width * resolved.target_scale_factor)
            .round()
            .max(1.0) as u32;
        let phys_h = (resolved.inner_height * resolved.target_scale_factor)
            .round()
            .max(1.0) as u32;
        // Move to the target monitor first so per-monitor DPI updates before sizing.
        window.set_outer_position(pos);
        let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(phys_w, phys_h));
        window.set_outer_position(pos);

        // Defer `set_maximized(true)` until the first visible frame when `eframe`'s event loop
        // is attached: calling `ShowWindow(SW_MAXIMIZE)` on a hidden Win32 window inside
        // `app_creator` fires `WM_SETFOCUS` before `egui_winit` is listening, leaving
        // `egui::InputState::focused` stuck at `false`.
        if resolved.mode == DesktopWindowMode::Maximized {
            if window.is_visible() == Some(false) {
                true
            } else {
                window.set_maximized(true);
                false
            }
        } else {
            false
        }
    };

    #[cfg(target_os = "macos")]
    let defer_startup_maximize = {
        let pos = winit::dpi::LogicalPosition::new(resolved.outer_x, resolved.outer_y);
        let size = winit::dpi::LogicalSize::new(resolved.inner_width, resolved.inner_height);
        window.set_outer_position(pos);
        let _ = window.request_inner_size(size);
        window.set_outer_position(pos);
        if resolved.mode == DesktopWindowMode::Maximized {
            window.set_maximized(true);
        }
        false
    };

    (
        Some(DesktopWindowState {
            coordinate_space: resolved.coordinate_space,
            mode: resolved.mode,
            normal_geometry: DesktopWindowGeometry {
                outer_x: resolved.outer_x,
                outer_y: resolved.outer_y,
                inner_width: resolved.inner_width,
                inner_height: resolved.inner_height,
                scale_factor: resolved.target_scale_factor,
            },
            last_monitor: Some(resolved.target_monitor),
            frame_chrome_size: saved.frame_chrome_size,
            updated_at_ms: saved.updated_at_ms,
            ..DesktopWindowState::default()
        }),
        defer_startup_maximize,
    )
}

#[cfg(any(target_os = "windows", target_os = "macos", test))]
#[derive(Clone, Debug, PartialEq)]
struct WindowSample {
    visible: bool,
    minimized: bool,
    fullscreen: bool,
    maximized: bool,
    coordinate_space: WindowCoordinateSpace,
    outer_x: f64,
    outer_y: f64,
    inner_width: f64,
    inner_height: f64,
    scale_factor: f64,
    frame_chrome_size: Option<[f64; 2]>,
    monitor: Option<DesktopMonitorSnapshot>,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ObservedWindowKey {
    visible: bool,
    minimized: bool,
    fullscreen: bool,
    maximized: bool,
    outer_x_px: i32,
    outer_y_px: i32,
    inner_w_px: u32,
    inner_h_px: u32,
    outer_w_px: u32,
    outer_h_px: u32,
    scale_bits: u64,
    monitor_key: isize,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn read_observed_window_key(window: &winit::window::Window) -> Option<ObservedWindowKey> {
    let visible = window.is_visible().unwrap_or(true);
    let minimized = window.is_minimized().unwrap_or(false);
    let fullscreen = window.fullscreen().is_some();
    let maximized = window.is_maximized();
    let raw_scale = window.scale_factor();
    let scale_factor = if raw_scale.is_finite() && (0.5..=16.0).contains(&raw_scale) {
        raw_scale
    } else {
        1.0
    };
    let inner_px = window.inner_size();
    let outer_px = window.outer_size();
    let outer_pos_px = window.outer_position().ok()?;
    let monitor_key = current_window_monitor_key(window);
    Some(ObservedWindowKey {
        visible,
        minimized,
        fullscreen,
        maximized,
        outer_x_px: outer_pos_px.x,
        outer_y_px: outer_pos_px.y,
        inner_w_px: inner_px.width,
        inner_h_px: inner_px.height,
        outer_w_px: outer_px.width,
        outer_h_px: outer_px.height,
        scale_bits: scale_factor.to_bits(),
        monitor_key,
    })
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn sample_live_window_from_key(
    window: &winit::window::Window,
    key: ObservedWindowKey,
    cached_monitor: &mut Option<(isize, u64, DesktopMonitorSnapshot)>,
) -> WindowSample {
    let scale_factor = f64::from_bits(key.scale_bits);
    let space = WindowCoordinateSpace::native();

    let (outer_x, outer_y, frame_chrome_size) = match space {
        WindowCoordinateSpace::PhysicalPixels => {
            let dw = (f64::from(key.outer_w_px) - f64::from(key.inner_w_px)).max(0.0);
            let dh = (f64::from(key.outer_h_px) - f64::from(key.inner_h_px)).max(0.0);
            (
                f64::from(key.outer_x_px),
                f64::from(key.outer_y_px),
                Some([dw, dh]),
            )
        }
        WindowCoordinateSpace::LogicalPoints => {
            let dw =
                ((f64::from(key.outer_w_px) - f64::from(key.inner_w_px)) / scale_factor).max(0.0);
            let dh =
                ((f64::from(key.outer_h_px) - f64::from(key.inner_h_px)) / scale_factor).max(0.0);
            (
                f64::from(key.outer_x_px) / scale_factor,
                f64::from(key.outer_y_px) / scale_factor,
                Some([dw, dh]),
            )
        }
    };

    let monitor = if key.monitor_key != 0
        && let Some((cached_key, cached_scale, ref snap)) = *cached_monitor
        && cached_key == key.monitor_key
        && cached_scale == key.scale_bits
    {
        Some(snap.clone())
    } else {
        let queried = query_current_window_monitor(window);
        if let Some(ref snap) = queried
            && key.monitor_key != 0
        {
            *cached_monitor = Some((key.monitor_key, key.scale_bits, snap.clone()));
        }
        queried
    };

    WindowSample {
        visible: key.visible,
        minimized: key.minimized,
        fullscreen: key.fullscreen,
        maximized: key.maximized,
        coordinate_space: space,
        outer_x,
        outer_y,
        inner_width: f64::from(key.inner_w_px) / scale_factor,
        inner_height: f64::from(key.inner_h_px) / scale_factor,
        scale_factor,
        frame_chrome_size,
        monitor,
    }
}

/// Pure desktop window persistence state machine (tested cross-platform without an OS window).
#[cfg(any(target_os = "windows", target_os = "macos", test))]
struct WindowTrackerCore {
    current: Option<DesktopWindowState>,
    last_persisted: Option<DesktopWindowState>,
    had_restored_state: bool,
    saw_visible_at: Option<Instant>,
    dirty_since: Option<Instant>,
    file_locked: bool,
}

#[cfg(any(target_os = "windows", target_os = "macos", test))]
impl WindowTrackerCore {
    fn new(
        last_persisted: Option<DesktopWindowState>,
        restored_state: Option<DesktopWindowState>,
        file_locked: bool,
    ) -> Self {
        let had_restored_state = restored_state.is_some();
        let current = restored_state.or_else(|| last_persisted.clone());
        Self {
            current,
            last_persisted,
            had_restored_state,
            saw_visible_at: None,
            dirty_since: None,
            file_locked,
        }
    }

    fn observe(&mut self, sample: WindowSample, now: Instant, now_ms: i64) {
        if !sample.visible {
            return;
        }
        let first_visible = *self.saw_visible_at.get_or_insert(now);
        if self.had_restored_state
            && now.saturating_duration_since(first_visible) < STARTUP_SETTLE_GRACE
        {
            return;
        }
        if sample.minimized
            || !sample.inner_width.is_finite()
            || !sample.inner_height.is_finite()
            || sample.inner_width < MIN_VALID_SAMPLE_DIM
            || sample.inner_height < MIN_VALID_SAMPLE_DIM
            || !sample.outer_x.is_finite()
            || !sample.outer_y.is_finite()
            || sample.outer_x <= MINIMIZED_COORD_SENTINEL
            || sample.outer_y <= MINIMIZED_COORD_SENTINEL
        {
            return;
        }

        let candidate = if sample.fullscreen {
            let Some(mut prev) = self.current.clone() else {
                return;
            };
            if let Some(mon) = sample.monitor {
                prev.last_monitor = Some(mon);
            }
            prev.updated_at_ms = now_ms;
            prev.sanitized()
        } else if sample.maximized {
            let mut next = self.current.clone().unwrap_or_else(|| DesktopWindowState {
                coordinate_space: sample.coordinate_space,
                mode: DesktopWindowMode::Maximized,
                normal_geometry: DesktopWindowGeometry {
                    outer_x: sample.outer_x,
                    outer_y: sample.outer_y,
                    inner_width: DEFAULT_WINDOW_INNER_WIDTH,
                    inner_height: DEFAULT_WINDOW_INNER_HEIGHT,
                    scale_factor: sample.scale_factor,
                },
                last_monitor: sample.monitor.clone(),
                frame_chrome_size: sample.frame_chrome_size,
                updated_at_ms: now_ms,
                ..DesktopWindowState::default()
            });
            next.coordinate_space = sample.coordinate_space;
            next.mode = DesktopWindowMode::Maximized;
            if let Some(mon) = sample.monitor {
                next.last_monitor = Some(mon);
            }
            next.updated_at_ms = now_ms;
            next.sanitized()
        } else {
            let monitor = sample
                .monitor
                .or_else(|| self.current.as_ref().and_then(|s| s.last_monitor.clone()));
            DesktopWindowState {
                coordinate_space: sample.coordinate_space,
                mode: DesktopWindowMode::Normal,
                normal_geometry: DesktopWindowGeometry {
                    outer_x: sample.outer_x,
                    outer_y: sample.outer_y,
                    inner_width: sample.inner_width,
                    inner_height: sample.inner_height,
                    scale_factor: sample.scale_factor,
                },
                last_monitor: monitor,
                frame_chrome_size: sample.frame_chrome_size,
                updated_at_ms: now_ms,
                ..DesktopWindowState::default()
            }
            .sanitized()
        };

        let unchanged = self
            .last_persisted
            .as_ref()
            .is_some_and(|saved| saved.same_placement(&candidate));
        self.current = Some(candidate);
        if unchanged {
            self.dirty_since = None;
        } else {
            self.dirty_since.get_or_insert(now);
        }
    }

    fn take_state_to_persist(&self, now: Instant, force_flush: bool) -> Option<DesktopWindowState> {
        if self.file_locked {
            return None;
        }
        let dirty_since = self.dirty_since?;
        if !force_flush && now.saturating_duration_since(dirty_since) < PERSIST_DEBOUNCE {
            return None;
        }
        self.current.clone()
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn is_in_startup_settle(&self, now: Instant) -> bool {
        self.had_restored_state
            && self
                .saw_visible_at
                .is_none_or(|first| now.saturating_duration_since(first) < STARTUP_SETTLE_GRACE)
    }

    fn mark_persisted(&mut self, state: DesktopWindowState) {
        self.last_persisted = Some(state);
        self.dirty_since = None;
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
struct DesktopWindowTracker {
    window: Weak<winit::window::Window>,
    egui_ctx: egui::Context,
    desktop_root: PathBuf,
    core: WindowTrackerCore,
    last_sample_at: Option<Instant>,
    last_observed_key: Option<ObservedWindowKey>,
    cached_monitor: Option<(isize, u64, DesktopMonitorSnapshot)>,
    pending_startup_maximize: bool,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
impl DesktopWindowTracker {
    fn sync(&mut self, force_flush: bool) {
        let now = Instant::now();
        if !force_flush
            && self.pending_startup_maximize
            && let Some(window) = self.window.upgrade()
        {
            if window.is_visible() == Some(false) {
                self.egui_ctx.request_repaint();
            } else {
                self.pending_startup_maximize = false;
                window.set_maximized(true);
                self.core.saw_visible_at = Some(now);
                self.last_observed_key = None;
            }
        }

        let should_sample = force_flush
            || self
                .last_sample_at
                .is_none_or(|prev| now.saturating_duration_since(prev) >= SAMPLE_INTERVAL);
        if should_sample {
            self.last_sample_at = Some(now);
            if let Some(window) = self.window.upgrade()
                && let Some(key) = read_observed_window_key(&window)
            {
                let settling = self.core.is_in_startup_settle(now);
                let unchanged_key =
                    !force_flush && !settling && self.last_observed_key == Some(key);
                if !unchanged_key {
                    let sample =
                        sample_live_window_from_key(&window, key, &mut self.cached_monitor);
                    let now_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
                    self.core.observe(sample, now, now_ms);
                    if !self.core.is_in_startup_settle(now) {
                        self.last_observed_key = Some(key);
                    }
                }
            }
        }

        if let Some(state) = self.core.take_state_to_persist(now, force_flush) {
            match save_desktop_window_state(&self.desktop_root, &state) {
                Ok(()) => self.core.mark_persisted(state),
                Err(err) => {
                    log::warn!("Failed persisting local desktop window state: {err}");
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use papercraft_sync::{
        DESKTOP_WINDOW_STATE_FILE, LOCAL_SESSION_STATE_FILE, MonitorMatchReason,
        desktop_window_state_path, load_desktop_window_state_checked, resolve_window_placement,
        save_desktop_window_state,
    };

    fn sample_monitor(
        id: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        primary: bool,
    ) -> DesktopMonitorSnapshot {
        DesktopMonitorSnapshot {
            id: id.to_string(),
            name: format!("Monitor {id}"),
            bounds: DesktopDisplayRect::new(x, y, w, h),
            work_area: DesktopDisplayRect::new(x, y, w, h - 40.0),
            scale_factor: 1.0,
            is_primary: primary,
        }
    }

    #[test]
    fn tracker_preserves_normal_geometry_across_maximize_minimize_and_fullscreen() {
        let primary = sample_monitor("MON-1", 0.0, 0.0, 1920.0, 1080.0, true);
        let secondary = sample_monitor("MON-2", 1920.0, 0.0, 2560.0, 1440.0, false);

        let mut core = WindowTrackerCore::new(None, None, false);
        let t0 = Instant::now();

        // Hidden initial frame is ignored.
        core.observe(
            WindowSample {
                visible: false,
                minimized: false,
                fullscreen: false,
                maximized: false,
                coordinate_space: WindowCoordinateSpace::PhysicalPixels,
                outer_x: 0.0,
                outer_y: 0.0,
                inner_width: 800.0,
                inner_height: 600.0,
                scale_factor: 1.0,
                frame_chrome_size: Some([16.0, 39.0]),
                monitor: Some(primary.clone()),
            },
            t0,
            1000,
        );
        assert!(core.take_state_to_persist(t0, true).is_none());

        // Normal window moved onto secondary monitor.
        core.observe(
            WindowSample {
                visible: true,
                minimized: false,
                fullscreen: false,
                maximized: false,
                coordinate_space: WindowCoordinateSpace::PhysicalPixels,
                outer_x: 2100.0,
                outer_y: 120.0,
                inner_width: 1320.0,
                inner_height: 840.0,
                scale_factor: 1.0,
                frame_chrome_size: Some([16.0, 39.0]),
                monitor: Some(secondary.clone()),
            },
            t0,
            1100,
        );
        // Debounced before PERSIST_DEBOUNCE unless force-flushed.
        assert!(core.take_state_to_persist(t0, false).is_none());
        let saved_normal = core
            .take_state_to_persist(t0 + PERSIST_DEBOUNCE, false)
            .expect("normal placement should be ready after debounce");
        assert_eq!(saved_normal.mode, DesktopWindowMode::Normal);
        assert_eq!(saved_normal.normal_geometry.outer_x, 2100.0);
        assert_eq!(saved_normal.normal_geometry.inner_width, 1320.0);
        core.mark_persisted(saved_normal);

        // User maximizes on secondary monitor: normal geometry MUST be preserved!
        let t1 = t0 + Duration::from_secs(2);
        core.observe(
            WindowSample {
                visible: true,
                minimized: false,
                fullscreen: false,
                maximized: true,
                coordinate_space: WindowCoordinateSpace::PhysicalPixels,
                outer_x: 1912.0,
                outer_y: -8.0,
                inner_width: 2560.0,
                inner_height: 1400.0,
                scale_factor: 1.0,
                frame_chrome_size: Some([16.0, 39.0]),
                monitor: Some(secondary.clone()),
            },
            t1,
            2000,
        );
        // User minimizes (Windows -32000 sentinel) and enters fullscreen: neither corrupts saved state!
        core.observe(
            WindowSample {
                visible: true,
                minimized: true,
                fullscreen: false,
                maximized: false,
                coordinate_space: WindowCoordinateSpace::PhysicalPixels,
                outer_x: -32_000.0,
                outer_y: -32_000.0,
                inner_width: 0.0,
                inner_height: 0.0,
                scale_factor: 1.0,
                frame_chrome_size: None,
                monitor: None,
            },
            t1 + Duration::from_millis(200),
            2200,
        );
        core.observe(
            WindowSample {
                visible: true,
                minimized: false,
                fullscreen: true,
                maximized: false,
                coordinate_space: WindowCoordinateSpace::PhysicalPixels,
                outer_x: 1920.0,
                outer_y: 0.0,
                inner_width: 2560.0,
                inner_height: 1440.0,
                scale_factor: 1.0,
                frame_chrome_size: Some([0.0, 0.0]),
                monitor: Some(secondary.clone()),
            },
            t1 + Duration::from_millis(400),
            2400,
        );

        let saved_max = core
            .take_state_to_persist(t1 + Duration::from_millis(500), true)
            .expect("maximized transition should flush on exit");
        assert_eq!(saved_max.mode, DesktopWindowMode::Maximized);
        assert_eq!(saved_max.normal_geometry.outer_x, 2100.0);
        assert_eq!(saved_max.normal_geometry.outer_y, 120.0);
        assert_eq!(saved_max.normal_geometry.inner_width, 1320.0);
        assert_eq!(saved_max.normal_geometry.inner_height, 840.0);
        assert_eq!(
            saved_max.last_monitor.as_ref().map(|m| m.id.as_str()),
            Some("MON-2")
        );

        // Next launch with secondary disconnected falls back onto primary while keeping Maximized!
        let resolved = resolve_window_placement(&saved_max, std::slice::from_ref(&primary))
            .expect("disconnected secondary monitor must fall back to primary");
        assert_eq!(
            resolved.match_reason,
            MonitorMatchReason::DisconnectedFallback
        );
        assert_eq!(resolved.target_monitor.id, primary.id);
        assert_eq!(resolved.mode, DesktopWindowMode::Maximized);
        assert!(resolved.outer_x >= 0.0 && resolved.outer_x < primary.work_area.width);
    }

    #[test]
    fn tracker_respects_startup_settle_grace_and_corrupt_file_lock() {
        let primary = sample_monitor("MON-1", 0.0, 0.0, 1920.0, 1080.0, true);
        let restored = DesktopWindowState {
            coordinate_space: WindowCoordinateSpace::LogicalPoints,
            mode: DesktopWindowMode::Maximized,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 100.0,
                outer_y: 80.0,
                inner_width: 1200.0,
                inner_height: 780.0,
                scale_factor: 2.0,
            },
            last_monitor: Some(primary.clone()),
            ..DesktopWindowState::default()
        };

        let mut core = WindowTrackerCore::new(Some(restored.clone()), Some(restored), false);
        let t0 = Instant::now();
        // Immediate transient Normal sample during startup settle grace must NOT clobber Maximized!
        core.observe(
            WindowSample {
                visible: true,
                minimized: false,
                fullscreen: false,
                maximized: false,
                coordinate_space: WindowCoordinateSpace::LogicalPoints,
                outer_x: 100.0,
                outer_y: 80.0,
                inner_width: 1200.0,
                inner_height: 780.0,
                scale_factor: 2.0,
                frame_chrome_size: Some([0.0, 28.0]),
                monitor: Some(primary.clone()),
            },
            t0,
            1000,
        );
        assert!(core.take_state_to_persist(t0, true).is_none());

        // Locked corrupt file must never emit a write even after settle grace.
        let mut locked = WindowTrackerCore::new(None, None, true);
        locked.observe(
            WindowSample {
                visible: true,
                minimized: false,
                fullscreen: false,
                maximized: false,
                coordinate_space: WindowCoordinateSpace::LogicalPoints,
                outer_x: 120.0,
                outer_y: 90.0,
                inner_width: 1200.0,
                inner_height: 780.0,
                scale_factor: 2.0,
                frame_chrome_size: Some([0.0, 28.0]),
                monitor: Some(primary),
            },
            t0 + Duration::from_secs(2),
            2000,
        );
        assert!(
            locked
                .take_state_to_persist(t0 + Duration::from_secs(5), true)
                .is_none()
        );
    }

    #[test]
    fn desktop_window_file_stays_separate_from_local_session_file() {
        assert_ne!(DESKTOP_WINDOW_STATE_FILE, LOCAL_SESSION_STATE_FILE);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "papercraft_desktop_win_plan_{}_{nanos}",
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
        let _guard = Guard(dir.clone());

        let state = DesktopWindowState {
            coordinate_space: WindowCoordinateSpace::native(),
            mode: DesktopWindowMode::Normal,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 160.0,
                outer_y: 90.0,
                inner_width: 1180.0,
                inner_height: 760.0,
                scale_factor: 1.0,
            },
            last_monitor: Some(sample_monitor("MON-A", 0.0, 0.0, 1920.0, 1080.0, true)),
            frame_chrome_size: Some([16.0, 39.0]),
            updated_at_ms: 42,
            ..DesktopWindowState::default()
        };
        save_desktop_window_state(&dir, &state).unwrap();

        assert!(desktop_window_state_path(&dir).is_file());
        assert!(!dir.join(LOCAL_SESSION_STATE_FILE).exists());
        assert!(matches!(
            load_desktop_window_state_checked(&dir),
            papercraft_sync::StoreLoadOutcome::Loaded(_)
        ));
        let plan = StartupWindowPlan::load(Some(&dir));
        assert!(plan.initial_inner_size()[0] > 0.0);
        assert!(plan.initial_inner_size()[1] > 0.0);

        let tablet_info = papercraft_tablet::DisplayMonitorInfo {
            id: "display-1".to_string(),
            name: "Main".to_string(),
            bounds: papercraft_tablet::DisplayRect::new(0.0, 0.0, 1920.0, 1080.0),
            work_area: papercraft_tablet::DisplayRect::new(0.0, 0.0, 1920.0, 1040.0),
            scale_factor: 1.25,
            is_primary: true,
        };
        let converted = monitor_snapshot_from_tablet(&tablet_info);
        assert_eq!(converted.id, "display-1");
        assert_eq!(converted.scale_factor, 1.25);
        assert!(converted.is_primary);
    }
}

//! Desktop-only, strictly local window geometry, state, and monitor persistence.
//!
//! Persists [`DesktopWindowState`] into `<desktop_root>/desktop_window_state.json` via atomic
//! writes. This store is intentionally isolated from:
//! - Logical session state (`local_session_state.json`) — so enabling future session sync
//!   never syncs or exposes desktop window geometry, maximize state, or monitor metadata.
//! - Workspace studio preferences (`studio_prefs.json`).
//! - Sync manifests (`sync_manifest.json`) and user-selected synced notebook folders.
//! - Mobile/Web targets (Windows and macOS desktop hosts only).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::store::{StoreLoadOutcome, write_bytes_atomic};
use crate::types::SyncError;

/// Filename of the desktop-only local window state store inside `desktop_root`.
pub const DESKTOP_WINDOW_STATE_FILE: &str = "desktop_window_state.json";
/// Current schema version for [`DesktopWindowState`].
pub const DESKTOP_WINDOW_STATE_SCHEMA_VERSION: u32 = 1;
/// Upper bound in bytes when reading [`DESKTOP_WINDOW_STATE_FILE`] to guard hostile inputs.
pub const MAX_DESKTOP_WINDOW_FILE_BYTES: u64 = 256 * 1024;

/// Default initial inner window width in logical points.
pub const DEFAULT_WINDOW_INNER_WIDTH: f64 = 1440.0;
/// Default initial inner window height in logical points.
pub const DEFAULT_WINDOW_INNER_HEIGHT: f64 = 900.0;
/// Minimum normal inner window width in logical points.
pub const MIN_WINDOW_INNER_WIDTH: f64 = 840.0;
/// Minimum normal inner window height in logical points.
pub const MIN_WINDOW_INNER_HEIGHT: f64 = 560.0;
/// Upper bound for sanitized window dimensions in logical points.
pub const MAX_WINDOW_DIMENSION: f64 = 16_384.0;
/// Upper absolute bound for sanitized virtual desktop coordinates.
pub const MAX_WINDOW_COORD_ABS: f64 = 1_000_000.0;
const MIN_MONITOR_SCALE_FACTOR: f64 = 0.5;
const MAX_MONITOR_SCALE_FACTOR: f64 = 16.0;
const MAX_MONITOR_ID_LEN: usize = 512;
const MAX_MONITOR_NAME_LEN: usize = 256;
const MAX_FRAME_CHROME_EXTENT: f64 = 256.0;

fn default_schema_version() -> u32 {
    DESKTOP_WINDOW_STATE_SCHEMA_VERSION
}

fn default_window_inner_width() -> f64 {
    DEFAULT_WINDOW_INNER_WIDTH
}

fn default_window_inner_height() -> f64 {
    DEFAULT_WINDOW_INNER_HEIGHT
}

fn default_scale_factor() -> f64 {
    1.0
}

fn sanitize_string(raw: &str, max_chars: usize) -> String {
    raw.trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

fn sanitize_coord(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-MAX_WINDOW_COORD_ABS, MAX_WINDOW_COORD_ABS)
    } else {
        0.0
    }
}

fn sanitize_dimension(v: f64, fallback: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v.clamp(1.0, MAX_WINDOW_DIMENSION)
    } else {
        fallback
    }
}

fn sanitize_scale(v: f64) -> f64 {
    if v.is_finite() && (MIN_MONITOR_SCALE_FACTOR..=MAX_MONITOR_SCALE_FACTOR).contains(&v) {
        v
    } else {
        1.0
    }
}

/// Returns `true` for desktop OS targets that persist native window geometry (Windows & macOS).
#[must_use]
pub fn is_desktop_window_os(target_os: &str) -> bool {
    matches!(target_os, "windows" | "macos")
}

/// Returns `true` when compiled for a desktop target supporting local window restoration.
#[must_use]
pub const fn is_desktop_window_persistence_supported() -> bool {
    cfg!(any(target_os = "windows", target_os = "macos"))
}

/// Coordinate system used by [`DesktopWindowGeometry`] and [`DesktopMonitorSnapshot`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowCoordinateSpace {
    /// Physical virtual-desktop pixels (Windows).
    #[default]
    PhysicalPixels,
    /// OS logical desktop points with top-left primary-screen origin (macOS).
    LogicalPoints,
}

impl WindowCoordinateSpace {
    /// Returns the native coordinate space for the current target OS.
    #[must_use]
    pub const fn native() -> Self {
        if cfg!(target_os = "macos") {
            Self::LogicalPoints
        } else {
            Self::PhysicalPixels
        }
    }

    /// Number of coordinate-space units per 1 logical point on a monitor with `scale_factor`.
    #[must_use]
    pub fn units_per_point(self, scale_factor: f64) -> f64 {
        match self {
            Self::PhysicalPixels => sanitize_scale(scale_factor),
            Self::LogicalPoints => 1.0,
        }
    }
}

/// Persisted presentation mode of the desktop window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopWindowMode {
    #[default]
    Normal,
    Maximized,
}

/// Rectangular display bounds in virtual-desktop coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopDisplayRect {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub width: f64,
    #[serde(default)]
    pub height: f64,
}

impl DesktopDisplayRect {
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    #[must_use]
    pub fn sanitized(&self) -> Self {
        let width = if self.width.is_finite() && self.width > 0.0 {
            self.width.clamp(0.0, MAX_WINDOW_DIMENSION * 4.0)
        } else {
            0.0
        };
        let height = if self.height.is_finite() && self.height > 0.0 {
            self.height.clamp(0.0, MAX_WINDOW_DIMENSION * 4.0)
        } else {
            0.0
        };
        Self {
            x: sanitize_coord(self.x),
            y: sanitize_coord(self.y),
            width,
            height,
        }
    }

    #[must_use]
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    #[must_use]
    pub fn intersection_area(&self, other: &Self) -> f64 {
        if !self.is_valid() || !other.is_valid() {
            return 0.0;
        }
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        let w = (right - left).max(0.0);
        let h = (bottom - top).max(0.0);
        w * h
    }

    #[must_use]
    pub fn contains_point(&self, px: f64, py: f64, margin: f64) -> bool {
        self.is_valid()
            && px.is_finite()
            && py.is_finite()
            && px >= self.x - margin
            && px <= self.right() + margin
            && py >= self.y - margin
            && py <= self.bottom() + margin
    }

    #[must_use]
    pub fn approximately_eq(&self, other: &Self, eps: f64) -> bool {
        (self.x - other.x).abs() <= eps
            && (self.y - other.y).abs() <= eps
            && (self.width - other.width).abs() <= eps
            && (self.height - other.height).abs() <= eps
    }
}

/// Snapshot of a connected desktop monitor.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopMonitorSnapshot {
    /// Stable OS monitor identifier (Windows PnP monitor/adapter ID; macOS CGDisplay UUID).
    #[serde(default)]
    pub id: String,
    /// Human-readable display or OS adapter name.
    #[serde(default)]
    pub name: String,
    /// Full monitor rectangle in platform coordinate space.
    #[serde(default)]
    pub bounds: DesktopDisplayRect,
    /// Usable work area excluding taskbar / menu bar / dock.
    #[serde(default)]
    pub work_area: DesktopDisplayRect,
    /// Native scale factor (`>= 0.5`).
    #[serde(default = "default_scale_factor")]
    pub scale_factor: f64,
    /// Whether this monitor was flagged as primary by the OS.
    #[serde(default)]
    pub is_primary: bool,
}

impl DesktopMonitorSnapshot {
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let bounds = self.bounds.sanitized();
        let raw_work = self.work_area.sanitized();
        let work_area = if raw_work.is_valid() {
            raw_work
        } else {
            bounds
        };
        Self {
            id: sanitize_string(&self.id, MAX_MONITOR_ID_LEN),
            name: sanitize_string(&self.name, MAX_MONITOR_NAME_LEN),
            bounds,
            work_area,
            scale_factor: sanitize_scale(self.scale_factor),
            is_primary: self.is_primary,
        }
    }

    /// Returns `work_area` if valid, otherwise `bounds`.
    #[must_use]
    pub fn effective_work_area(&self) -> DesktopDisplayRect {
        if self.work_area.is_valid() {
            self.work_area
        } else {
            self.bounds
        }
    }

    #[must_use]
    pub fn is_usable(&self) -> bool {
        self.effective_work_area().is_valid()
    }

    #[must_use]
    pub fn approximately_eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.is_primary == other.is_primary
            && (self.scale_factor - other.scale_factor).abs() <= 0.01
            && self.bounds.approximately_eq(&other.bounds, 1.0)
            && self.work_area.approximately_eq(&other.work_area, 1.0)
    }
}

/// Normal/restored window position and logical inner size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopWindowGeometry {
    /// Outer top-left X coordinate in [`DesktopWindowState::coordinate_space`].
    #[serde(default)]
    pub outer_x: f64,
    /// Outer top-left Y coordinate in [`DesktopWindowState::coordinate_space`].
    #[serde(default)]
    pub outer_y: f64,
    /// Normal inner (client) width in OS logical points.
    #[serde(default = "default_window_inner_width")]
    pub inner_width: f64,
    /// Normal inner (client) height in OS logical points.
    #[serde(default = "default_window_inner_height")]
    pub inner_height: f64,
    /// Native display scale factor at the time this geometry was captured.
    #[serde(default = "default_scale_factor")]
    pub scale_factor: f64,
}

impl Default for DesktopWindowGeometry {
    fn default() -> Self {
        Self {
            outer_x: 0.0,
            outer_y: 0.0,
            inner_width: DEFAULT_WINDOW_INNER_WIDTH,
            inner_height: DEFAULT_WINDOW_INNER_HEIGHT,
            scale_factor: 1.0,
        }
    }
}

impl DesktopWindowGeometry {
    #[must_use]
    pub fn sanitized(&self) -> Self {
        Self {
            outer_x: sanitize_coord(self.outer_x),
            outer_y: sanitize_coord(self.outer_y),
            inner_width: sanitize_dimension(self.inner_width, DEFAULT_WINDOW_INNER_WIDTH),
            inner_height: sanitize_dimension(self.inner_height, DEFAULT_WINDOW_INNER_HEIGHT),
            scale_factor: sanitize_scale(self.scale_factor),
        }
    }

    #[must_use]
    pub fn approximately_eq(&self, other: &Self) -> bool {
        (self.outer_x - other.outer_x).abs() <= 1.0
            && (self.outer_y - other.outer_y).abs() <= 1.0
            && (self.inner_width - other.inner_width).abs() <= 1.0
            && (self.inner_height - other.inner_height).abs() <= 1.0
            && (self.scale_factor - other.scale_factor).abs() <= 0.01
    }
}

/// Persisted local-only desktop window state (`<desktop_root>/desktop_window_state.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopWindowState {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub coordinate_space: WindowCoordinateSpace,
    #[serde(default)]
    pub mode: DesktopWindowMode,
    #[serde(default)]
    pub normal_geometry: DesktopWindowGeometry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_monitor: Option<DesktopMonitorSnapshot>,
    /// Measured outer-minus-inner frame chrome `(dw, dh)` in `coordinate_space` units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_chrome_size: Option<[f64; 2]>,
    #[serde(default)]
    pub updated_at_ms: i64,
}

impl Default for DesktopWindowState {
    fn default() -> Self {
        Self {
            schema_version: DESKTOP_WINDOW_STATE_SCHEMA_VERSION,
            coordinate_space: WindowCoordinateSpace::native(),
            mode: DesktopWindowMode::Normal,
            normal_geometry: DesktopWindowGeometry::default(),
            last_monitor: None,
            frame_chrome_size: None,
            updated_at_ms: 0,
        }
    }
}

impl DesktopWindowState {
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let frame_chrome_size = self.frame_chrome_size.and_then(|[dw, dh]| {
            if dw.is_finite() && dh.is_finite() && dw >= 0.0 && dh >= 0.0 {
                Some([
                    dw.clamp(0.0, MAX_FRAME_CHROME_EXTENT * 4.0),
                    dh.clamp(0.0, MAX_FRAME_CHROME_EXTENT * 4.0),
                ])
            } else {
                None
            }
        });
        let last_monitor = self
            .last_monitor
            .as_ref()
            .map(DesktopMonitorSnapshot::sanitized);
        Self {
            schema_version: self.schema_version.max(1),
            coordinate_space: self.coordinate_space,
            mode: self.mode,
            normal_geometry: self.normal_geometry.sanitized(),
            last_monitor,
            frame_chrome_size,
            updated_at_ms: self.updated_at_ms.max(0),
        }
    }

    /// Compares persisted window state ignoring `updated_at_ms` and sub-pixel jitter.
    #[must_use]
    pub fn same_placement(&self, other: &Self) -> bool {
        let monitors_same = match (&self.last_monitor, &other.last_monitor) {
            (Some(a), Some(b)) => a.approximately_eq(b),
            (None, None) => true,
            _ => false,
        };
        let chrome_same = match (self.frame_chrome_size, other.frame_chrome_size) {
            (Some([ax, ay]), Some([bx, by])) => (ax - bx).abs() <= 1.0 && (ay - by).abs() <= 1.0,
            (None, None) => true,
            _ => false,
        };
        self.coordinate_space == other.coordinate_space
            && self.mode == other.mode
            && self
                .normal_geometry
                .approximately_eq(&other.normal_geometry)
            && monitors_same
            && chrome_same
    }
}

/// How [`resolve_window_placement`] selected the target monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorMatchReason {
    /// Previously used monitor is still connected (matched by stable OS identifier).
    ExactMonitorId,
    /// Matched by display name and bounds when no stable monitor identifier was present.
    MonitorNameAndBounds,
    /// Matched the monitor with maximum overlap when no saved monitor metadata was present.
    GeometryOverlap,
    /// Previously used monitor is no longer connected; restored onto an available fallback monitor.
    DisconnectedFallback,
}

/// Clamped, ready-to-apply desktop window placement for startup restoration.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedWindowPlacement {
    pub coordinate_space: WindowCoordinateSpace,
    pub mode: DesktopWindowMode,
    /// Clamped normal outer X position in `coordinate_space` units.
    pub outer_x: f64,
    /// Clamped normal outer Y position in `coordinate_space` units.
    pub outer_y: f64,
    /// Clamped normal inner width in logical points.
    pub inner_width: f64,
    /// Clamped normal inner height in logical points.
    pub inner_height: f64,
    /// Target monitor native DPI scale factor.
    pub target_scale_factor: f64,
    /// Selected destination monitor.
    pub target_monitor: DesktopMonitorSnapshot,
    /// Reason this monitor was chosen (exact match vs disconnected fallback).
    pub match_reason: MonitorMatchReason,
}

fn default_chrome_extents(space: WindowCoordinateSpace, target_scale: f64) -> (f64, f64) {
    match space {
        WindowCoordinateSpace::PhysicalPixels => (16.0 * target_scale, 39.0 * target_scale),
        WindowCoordinateSpace::LogicalPoints => (0.0, 28.0),
    }
}

fn effective_chrome_extents(
    saved: &DesktopWindowState,
    target_scale: f64,
    work: &DesktopDisplayRect,
) -> (f64, f64) {
    let (raw_w, raw_h) = match saved.frame_chrome_size {
        Some([dw, dh]) => match saved.coordinate_space {
            WindowCoordinateSpace::PhysicalPixels => {
                let ratio = target_scale / sanitize_scale(saved.normal_geometry.scale_factor);
                (dw * ratio, dh * ratio)
            }
            WindowCoordinateSpace::LogicalPoints => (dw, dh),
        },
        None => default_chrome_extents(saved.coordinate_space, target_scale),
    };
    let cap_w = (work.width * 0.25).max(0.0);
    let cap_h = (work.height * 0.25).max(0.0);
    (raw_w.clamp(0.0, cap_w), raw_h.clamp(0.0, cap_h))
}

fn select_fallback_monitor(monitors: &[DesktopMonitorSnapshot]) -> Option<DesktopMonitorSnapshot> {
    monitors
        .iter()
        .find(|m| m.is_primary && m.is_usable())
        .or_else(|| monitors.iter().find(|m| m.is_usable()))
        .cloned()
}

fn select_target_monitor(
    saved: &DesktopWindowState,
    monitors: &[DesktopMonitorSnapshot],
) -> Option<(DesktopMonitorSnapshot, MonitorMatchReason)> {
    let fallback = select_fallback_monitor(monitors)?;
    if let Some(saved_mon) = saved.last_monitor.as_ref() {
        if !saved_mon.id.is_empty() {
            if let Some(matched) = monitors
                .iter()
                .find(|m| m.is_usable() && !m.id.is_empty() && m.id == saved_mon.id)
            {
                return Some((matched.clone(), MonitorMatchReason::ExactMonitorId));
            }
            // A non-empty stable monitor ID was saved, and no connected monitor matches it:
            // that monitor is disconnected — fall back cleanly onto an available monitor.
            return Some((fallback, MonitorMatchReason::DisconnectedFallback));
        }

        if !saved_mon.name.is_empty()
            && saved_mon.bounds.is_valid()
            && let Some(matched) = monitors.iter().find(|m| {
                m.is_usable()
                    && m.name == saved_mon.name
                    && m.bounds.approximately_eq(&saved_mon.bounds, 4.0)
            })
        {
            return Some((matched.clone(), MonitorMatchReason::MonitorNameAndBounds));
        }

        return Some((fallback, MonitorMatchReason::DisconnectedFallback));
    }

    // No saved monitor metadata: pick the available monitor overlapping the saved normal rect most.
    let saved_units = saved
        .coordinate_space
        .units_per_point(saved.normal_geometry.scale_factor);
    let saved_rect = DesktopDisplayRect::new(
        saved.normal_geometry.outer_x,
        saved.normal_geometry.outer_y,
        saved.normal_geometry.inner_width * saved_units,
        saved.normal_geometry.inner_height * saved_units,
    );
    let mut best: Option<(&DesktopMonitorSnapshot, f64)> = None;
    for mon in monitors.iter().filter(|m| m.is_usable()) {
        let overlap = saved_rect.intersection_area(&mon.effective_work_area());
        if overlap > best.map_or(0.0, |(_, area)| area) {
            best = Some((mon, overlap));
        }
    }
    if let Some((matched, _)) = best {
        Some((matched.clone(), MonitorMatchReason::GeometryOverlap))
    } else {
        Some((fallback, MonitorMatchReason::DisconnectedFallback))
    }
}

fn centered_position_in_work_area(
    work: &DesktopDisplayRect,
    outer_w: f64,
    outer_h: f64,
) -> (f64, f64) {
    let x = work.x + ((work.width - outer_w).max(0.0) * 0.5).round();
    let y = work.y + ((work.height - outer_h).max(0.0) * 0.5).round();
    (x, y)
}

/// Resolves a saved [`DesktopWindowState`] against the currently connected monitors, handling
/// multi-DPI clamping, OS work-area bounds, display rearrangements, and disconnected monitor
/// fallbacks.
///
/// Returns `None` only when `available_monitors` contains no usable monitor.
#[must_use]
pub fn resolve_window_placement(
    saved: &DesktopWindowState,
    available_monitors: &[DesktopMonitorSnapshot],
) -> Option<ResolvedWindowPlacement> {
    let saved = saved.sanitized();
    let clean_monitors: Vec<DesktopMonitorSnapshot> = available_monitors
        .iter()
        .map(DesktopMonitorSnapshot::sanitized)
        .filter(DesktopMonitorSnapshot::is_usable)
        .collect();
    let (target_monitor, match_reason) = select_target_monitor(&saved, &clean_monitors)?;

    let work = target_monitor.effective_work_area();
    let target_scale = sanitize_scale(target_monitor.scale_factor);
    let unit_scale = saved.coordinate_space.units_per_point(target_scale);
    let (chrome_w, chrome_h) = effective_chrome_extents(&saved, target_scale, &work);

    let max_inner_w = ((work.width - chrome_w) / unit_scale).max(240.0);
    let max_inner_h = ((work.height - chrome_h) / unit_scale).max(180.0);
    let min_inner_w = MIN_WINDOW_INNER_WIDTH.min(max_inner_w);
    let min_inner_h = MIN_WINDOW_INNER_HEIGHT.min(max_inner_h);

    let inner_width = saved
        .normal_geometry
        .inner_width
        .clamp(min_inner_w, max_inner_w);
    let inner_height = saved
        .normal_geometry
        .inner_height
        .clamp(min_inner_h, max_inner_h);

    let outer_w = inner_width * unit_scale + chrome_w;
    let outer_h = inner_height * unit_scale + chrome_h;

    let (outer_x, outer_y) = if match_reason == MonitorMatchReason::DisconnectedFallback {
        centered_position_in_work_area(&work, outer_w, outer_h)
    } else {
        // Check whether the saved normal geometry actually belonged to the matched monitor.
        // If the window was dragged while maximized from another monitor, `last_monitor` holds
        // the new monitor while `normal_geometry` may still refer to the old monitor — center
        // cleanly onto `target_monitor` in that case.
        let saved_units = saved
            .coordinate_space
            .units_per_point(saved.normal_geometry.scale_factor);
        let saved_center_x =
            saved.normal_geometry.outer_x + (saved.normal_geometry.inner_width * saved_units) * 0.5;
        let saved_center_y = saved.normal_geometry.outer_y
            + (saved.normal_geometry.inner_height * saved_units) * 0.5;

        let reference_mon = saved.last_monitor.as_ref().unwrap_or(&target_monitor);
        let ref_bounds = if reference_mon.bounds.is_valid() {
            reference_mon.bounds
        } else {
            target_monitor.bounds
        };
        let normal_was_on_same_monitor = ref_bounds.contains_point(
            saved_center_x,
            saved_center_y,
            (outer_w.max(outer_h) * 0.25).max(64.0),
        );

        if !normal_was_on_same_monitor {
            centered_position_in_work_area(&work, outer_w, outer_h)
        } else {
            let ref_work = reference_mon.effective_work_area();
            let origin_shifted = ref_work.is_valid()
                && ((ref_work.x - work.x).abs() > 1.0 || (ref_work.y - work.y).abs() > 1.0);
            let scale_ratio = if saved.coordinate_space == WindowCoordinateSpace::PhysicalPixels {
                unit_scale / saved_units
            } else {
                1.0
            };
            let (raw_x, raw_y) = if origin_shifted || (scale_ratio - 1.0).abs() > 0.01 {
                let rel_x = (saved.normal_geometry.outer_x - ref_work.x) * scale_ratio;
                let rel_y = (saved.normal_geometry.outer_y - ref_work.y) * scale_ratio;
                (work.x + rel_x, work.y + rel_y)
            } else {
                (saved.normal_geometry.outer_x, saved.normal_geometry.outer_y)
            };

            // Windows 10/11 windows carry a ~7px invisible DWM resize shadow on left/right/bottom.
            // Allow preserving flush-edge positions without shifting 7px inward on every launch,
            // while keeping `outer_y >= work.y` strictly so the title bar is always accessible.
            let border_slack = match saved.coordinate_space {
                WindowCoordinateSpace::PhysicalPixels => (8.0 * target_scale).min(outer_w * 0.1),
                WindowCoordinateSpace::LogicalPoints => 0.0,
            };
            let min_x = work.x - border_slack;
            let max_x = (work.right() - outer_w + border_slack).max(min_x);
            let min_y = work.y;
            let max_y = (work.bottom() - outer_h + border_slack).max(min_y);
            (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
        }
    };

    Some(ResolvedWindowPlacement {
        coordinate_space: saved.coordinate_space,
        mode: saved.mode,
        outer_x,
        outer_y,
        inner_width,
        inner_height,
        target_scale_factor: target_scale,
        target_monitor,
        match_reason,
    })
}

/// Returns the device-local path `<desktop_root>/desktop_window_state.json`.
#[must_use]
pub fn desktop_window_state_path(desktop_root: &Path) -> PathBuf {
    desktop_root.join(DESKTOP_WINDOW_STATE_FILE)
}

/// Loads [`DesktopWindowState`] from `<desktop_root>/desktop_window_state.json`, preserving
/// original disk bytes untouched on malformed JSON or newer schema versions.
#[must_use]
pub fn load_desktop_window_state_checked(
    desktop_root: &Path,
) -> StoreLoadOutcome<DesktopWindowState> {
    let path = desktop_window_state_path(desktop_root);
    match fs::metadata(&path) {
        Ok(meta) => {
            if meta.len() > MAX_DESKTOP_WINDOW_FILE_BYTES {
                return StoreLoadOutcome::Corrupt(format!(
                    "`{DESKTOP_WINDOW_STATE_FILE}` exceeds the {MAX_DESKTOP_WINDOW_FILE_BYTES} byte limit"
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return StoreLoadOutcome::Missing;
        }
        Err(err) => {
            return StoreLoadOutcome::Corrupt(format!(
                "failed to stat `{DESKTOP_WINDOW_STATE_FILE}`: {err}"
            ));
        }
    }
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return StoreLoadOutcome::Missing;
        }
        Err(err) => {
            return StoreLoadOutcome::Corrupt(format!(
                "failed to read `{DESKTOP_WINDOW_STATE_FILE}`: {err}"
            ));
        }
    };
    let parsed = match serde_json::from_str::<DesktopWindowState>(&raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            log::warn!(
                "Preserving malformed desktop window state `{}`: {err}",
                path.display()
            );
            return StoreLoadOutcome::Corrupt(format!(
                "malformed `{DESKTOP_WINDOW_STATE_FILE}`: {err}"
            ));
        }
    };
    if parsed.schema_version > DESKTOP_WINDOW_STATE_SCHEMA_VERSION {
        return StoreLoadOutcome::NewerSchema {
            found: parsed.schema_version,
            supported: DESKTOP_WINDOW_STATE_SCHEMA_VERSION,
        };
    }
    StoreLoadOutcome::Loaded(parsed.sanitized())
}

/// Atomically persists [`DesktopWindowState`] to `<desktop_root>/desktop_window_state.json`.
pub fn save_desktop_window_state(
    desktop_root: &Path,
    state: &DesktopWindowState,
) -> Result<(), SyncError> {
    let mut clean = state.sanitized();
    clean.schema_version = DESKTOP_WINDOW_STATE_SCHEMA_VERSION;
    let json = serde_json::to_vec_pretty(&clean)
        .map_err(|err| SyncError::Io(format!("failed serializing desktop window state: {err}")))?;
    write_bytes_atomic(&desktop_window_state_path(desktop_root), &json)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::repository::{RepositoryArea, is_secret_or_lock_filename, is_workspace_owned_file};

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(label: &str) -> TempDirGuard {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "papercraft_local_window_{label}_{}_{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDirGuard(dir)
    }

    fn win_primary() -> DesktopMonitorSnapshot {
        DesktopMonitorSnapshot {
            id: "win-monitor:PRIMARY-LAPTOP".to_string(),
            name: "Internal Display".to_string(),
            bounds: DesktopDisplayRect::new(0.0, 0.0, 1920.0, 1080.0),
            work_area: DesktopDisplayRect::new(0.0, 0.0, 1920.0, 1040.0),
            scale_factor: 1.0,
            is_primary: true,
        }
    }

    fn win_secondary_hidpi() -> DesktopMonitorSnapshot {
        DesktopMonitorSnapshot {
            id: "win-monitor:EXTERNAL-4K".to_string(),
            name: "External 4K".to_string(),
            bounds: DesktopDisplayRect::new(1920.0, 0.0, 3840.0, 2160.0),
            work_area: DesktopDisplayRect::new(1920.0, 0.0, 3840.0, 2100.0),
            scale_factor: 1.5,
            is_primary: false,
        }
    }

    fn mac_builtin() -> DesktopMonitorSnapshot {
        DesktopMonitorSnapshot {
            id: "cg-uuid:11111111-1111-1111-1111-111111111111".to_string(),
            name: "Built-in Retina Display".to_string(),
            bounds: DesktopDisplayRect::new(0.0, 0.0, 1440.0, 900.0),
            work_area: DesktopDisplayRect::new(0.0, 25.0, 1440.0, 815.0),
            scale_factor: 2.0,
            is_primary: true,
        }
    }

    fn mac_external() -> DesktopMonitorSnapshot {
        DesktopMonitorSnapshot {
            id: "cg-uuid:22222222-2222-2222-2222-222222222222".to_string(),
            name: "Studio Display".to_string(),
            bounds: DesktopDisplayRect::new(1440.0, -300.0, 2560.0, 1440.0),
            work_area: DesktopDisplayRect::new(1440.0, -275.0, 2560.0, 1415.0),
            scale_factor: 2.0,
            is_primary: false,
        }
    }

    #[test]
    fn roundtrip_persistence_preserves_geometry_mode_and_monitor_and_guards_corrupt_or_newer() {
        let dir = temp_dir("roundtrip");
        assert!(matches!(
            load_desktop_window_state_checked(&dir.0),
            StoreLoadOutcome::Missing
        ));

        let saved = DesktopWindowState {
            schema_version: DESKTOP_WINDOW_STATE_SCHEMA_VERSION,
            coordinate_space: WindowCoordinateSpace::PhysicalPixels,
            mode: DesktopWindowMode::Maximized,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 2150.0,
                outer_y: 120.0,
                inner_width: 1320.0,
                inner_height: 860.0,
                scale_factor: 1.5,
            },
            last_monitor: Some(win_secondary_hidpi()),
            frame_chrome_size: Some([24.0, 58.0]),
            updated_at_ms: 1_700_000_123,
        };
        save_desktop_window_state(&dir.0, &saved).unwrap();

        let StoreLoadOutcome::Loaded(loaded) = load_desktop_window_state_checked(&dir.0) else {
            panic!("expected saved desktop window state to load cleanly");
        };
        assert!(loaded.same_placement(&saved));
        assert_eq!(loaded.mode, DesktopWindowMode::Maximized);
        assert_eq!(
            loaded.last_monitor.as_ref().map(|m| m.id.as_str()),
            Some("win-monitor:EXTERNAL-4K")
        );

        // Newer schema version must return NewerSchema without mutating disk bytes.
        let path = desktop_window_state_path(&dir.0);
        let newer_bytes = br#"{"schema_version":99,"mode":"maximized","future_field":true}"#;
        fs::write(&path, newer_bytes).unwrap();
        assert!(matches!(
            load_desktop_window_state_checked(&dir.0),
            StoreLoadOutcome::NewerSchema {
                found: 99,
                supported: 1
            }
        ));
        assert_eq!(fs::read(&path).unwrap(), newer_bytes);

        // Corrupt JSON must return Corrupt and preserve raw bytes on disk untouched.
        let corrupt_bytes = b"{not-valid-json";
        fs::write(&path, corrupt_bytes).unwrap();
        assert!(matches!(
            load_desktop_window_state_checked(&dir.0),
            StoreLoadOutcome::Corrupt(_)
        ));
        assert_eq!(fs::read(&path).unwrap(), corrupt_bytes);
    }

    #[test]
    fn windows_restores_exact_secondary_monitor_position_size_and_maximized_state() {
        let primary = win_primary();
        let secondary = win_secondary_hidpi();
        let saved = DesktopWindowState {
            coordinate_space: WindowCoordinateSpace::PhysicalPixels,
            mode: DesktopWindowMode::Maximized,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 2200.0,
                outer_y: 180.0,
                inner_width: 1400.0,
                inner_height: 880.0,
                scale_factor: 1.5,
            },
            last_monitor: Some(secondary.clone()),
            frame_chrome_size: Some([24.0, 58.0]),
            ..DesktopWindowState::default()
        };

        let resolved = resolve_window_placement(&saved, &[primary, secondary.clone()])
            .expect("should resolve against connected secondary monitor");
        assert_eq!(resolved.match_reason, MonitorMatchReason::ExactMonitorId);
        assert_eq!(resolved.target_monitor.id, secondary.id);
        assert_eq!(resolved.mode, DesktopWindowMode::Maximized);
        assert_eq!(resolved.outer_x, 2200.0);
        assert_eq!(resolved.outer_y, 180.0);
        assert_eq!(resolved.inner_width, 1400.0);
        assert_eq!(resolved.inner_height, 880.0);
        assert_eq!(resolved.target_scale_factor, 1.5);
    }

    #[test]
    fn monitor_disconnect_fallback_moves_windows_window_onto_available_primary_and_clamps_size() {
        let primary = win_primary();
        let disconnected_external = win_secondary_hidpi();
        let saved = DesktopWindowState {
            coordinate_space: WindowCoordinateSpace::PhysicalPixels,
            mode: DesktopWindowMode::Normal,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 2400.0,
                outer_y: 260.0,
                // Larger than the 1920x1040 fallback laptop work area!
                inner_width: 2200.0,
                inner_height: 1200.0,
                scale_factor: 1.5,
            },
            last_monitor: Some(disconnected_external),
            frame_chrome_size: Some([24.0, 58.0]),
            ..DesktopWindowState::default()
        };

        // External monitor is disconnected — only primary remains.
        let resolved = resolve_window_placement(&saved, std::slice::from_ref(&primary))
            .expect("should fall back to available primary monitor");
        assert_eq!(
            resolved.match_reason,
            MonitorMatchReason::DisconnectedFallback
        );
        assert_eq!(resolved.target_monitor.id, primary.id);
        assert_eq!(resolved.mode, DesktopWindowMode::Normal);
        assert!(resolved.outer_x >= primary.work_area.x);
        assert!(resolved.outer_y >= primary.work_area.y);
        assert!(resolved.inner_width <= primary.work_area.width);
        assert!(resolved.inner_height <= primary.work_area.height);
        assert_eq!(resolved.target_scale_factor, 1.0);
    }

    #[test]
    fn monitor_disconnect_fallback_on_macos_respects_menu_bar_and_dock_visible_frame() {
        let builtin = mac_builtin();
        let disconnected_studio = mac_external();
        let saved = DesktopWindowState {
            coordinate_space: WindowCoordinateSpace::LogicalPoints,
            mode: DesktopWindowMode::Maximized,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 1600.0,
                outer_y: -200.0,
                inner_width: 1800.0,
                inner_height: 1100.0,
                scale_factor: 2.0,
            },
            last_monitor: Some(disconnected_studio),
            frame_chrome_size: Some([0.0, 28.0]),
            ..DesktopWindowState::default()
        };

        // External monitor disconnected — only Built-in Retina (visibleFrame y=25..840) remains.
        let resolved = resolve_window_placement(&saved, std::slice::from_ref(&builtin))
            .expect("should fall back onto built-in Retina display");
        assert_eq!(
            resolved.match_reason,
            MonitorMatchReason::DisconnectedFallback
        );
        assert_eq!(resolved.target_monitor.id, builtin.id);
        assert_eq!(resolved.mode, DesktopWindowMode::Maximized);
        // Must clear the 25pt macOS menu bar and stay above the 60pt Dock!
        assert!(resolved.outer_y >= 25.0);
        assert!(resolved.outer_y + resolved.inner_height + 28.0 <= 25.0 + 815.0 + 1.0);
        assert!(resolved.inner_width <= 1440.0);
    }

    #[test]
    fn monitor_disconnect_fallback_uses_any_available_monitor_when_none_marked_primary() {
        let remaining_secondary = DesktopMonitorSnapshot {
            id: "win-monitor:REMAINING-SIDE".to_string(),
            name: "Side Display".to_string(),
            bounds: DesktopDisplayRect::new(-1920.0, 0.0, 1920.0, 1080.0),
            work_area: DesktopDisplayRect::new(-1920.0, 0.0, 1920.0, 1040.0),
            scale_factor: 1.0,
            is_primary: false,
        };
        let saved = DesktopWindowState {
            coordinate_space: WindowCoordinateSpace::PhysicalPixels,
            mode: DesktopWindowMode::Normal,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 100.0,
                outer_y: 100.0,
                inner_width: 1200.0,
                inner_height: 800.0,
                scale_factor: 1.0,
            },
            last_monitor: Some(win_primary()),
            ..DesktopWindowState::default()
        };

        let resolved = resolve_window_placement(&saved, std::slice::from_ref(&remaining_secondary))
            .expect("should fall back onto remaining non-primary monitor");
        assert_eq!(
            resolved.match_reason,
            MonitorMatchReason::DisconnectedFallback
        );
        assert_eq!(resolved.target_monitor.id, remaining_secondary.id);
        assert!(resolved.outer_x >= -1920.0 && resolved.outer_x < 0.0);
        assert!(resolved.outer_y >= 0.0);
        assert!(resolve_window_placement(&saved, &[]).is_none());
    }

    #[test]
    fn connected_monitor_shifted_virtual_origin_reanchors_window_proportionally() {
        let old_secondary = win_secondary_hidpi();
        // User rearranged the same secondary monitor to the LEFT of primary in OS display settings.
        let moved_secondary = DesktopMonitorSnapshot {
            bounds: DesktopDisplayRect::new(-3840.0, 0.0, 3840.0, 2160.0),
            work_area: DesktopDisplayRect::new(-3840.0, 0.0, 3840.0, 2100.0),
            ..old_secondary.clone()
        };
        let saved = DesktopWindowState {
            coordinate_space: WindowCoordinateSpace::PhysicalPixels,
            mode: DesktopWindowMode::Normal,
            normal_geometry: DesktopWindowGeometry {
                outer_x: 1920.0 + 300.0,
                outer_y: 200.0,
                inner_width: 1280.0,
                inner_height: 820.0,
                scale_factor: 1.5,
            },
            last_monitor: Some(old_secondary),
            frame_chrome_size: Some([24.0, 58.0]),
            ..DesktopWindowState::default()
        };

        let resolved = resolve_window_placement(&saved, &[win_primary(), moved_secondary.clone()])
            .expect("should match moved secondary monitor by stable ID");
        assert_eq!(resolved.match_reason, MonitorMatchReason::ExactMonitorId);
        assert_eq!(resolved.target_monitor.id, moved_secondary.id);
        assert_eq!(resolved.outer_x, -3840.0 + 300.0);
        assert_eq!(resolved.outer_y, 200.0);
    }

    #[test]
    fn hostile_inputs_and_desktop_only_isolation_invariants_hold() {
        let hostile = DesktopWindowState {
            schema_version: 0,
            coordinate_space: WindowCoordinateSpace::PhysicalPixels,
            mode: DesktopWindowMode::Normal,
            normal_geometry: DesktopWindowGeometry {
                outer_x: f64::NAN,
                outer_y: f64::INFINITY,
                inner_width: -50.0,
                inner_height: f64::NAN,
                scale_factor: 0.0,
            },
            last_monitor: Some(DesktopMonitorSnapshot {
                id: "bad\n\tcontrol".to_string(),
                name: "Display\0Name".to_string(),
                bounds: DesktopDisplayRect::new(f64::NAN, 0.0, -10.0, f64::INFINITY),
                work_area: DesktopDisplayRect::default(),
                scale_factor: f64::NEG_INFINITY,
                is_primary: true,
            }),
            frame_chrome_size: Some([f64::NAN, -12.0]),
            updated_at_ms: -999,
        }
        .sanitized();

        assert_eq!(hostile.schema_version, 1);
        assert!(hostile.normal_geometry.outer_x.is_finite());
        assert!(hostile.normal_geometry.outer_y.is_finite());
        assert_eq!(
            hostile.normal_geometry.inner_width,
            DEFAULT_WINDOW_INNER_WIDTH
        );
        assert_eq!(
            hostile.normal_geometry.inner_height,
            DEFAULT_WINDOW_INNER_HEIGHT
        );
        assert_eq!(hostile.normal_geometry.scale_factor, 1.0);
        assert_eq!(hostile.frame_chrome_size, None);
        assert_eq!(hostile.updated_at_ms, 0);

        // Desktop-only OS guard: only Windows and macOS opt into native desktop window restore.
        assert!(is_desktop_window_os("windows"));
        assert!(is_desktop_window_os("macos"));
        assert!(!is_desktop_window_os("android"));
        assert!(!is_desktop_window_os("ios"));
        assert!(!is_desktop_window_os("linux"));
        assert!(!is_desktop_window_os("wasm32"));

        // Strictly excluded from workspace ownership, migrations, and sync repositories.
        assert!(is_secret_or_lock_filename(DESKTOP_WINDOW_STATE_FILE));
        assert!(!is_workspace_owned_file(
            RepositoryArea::Root,
            DESKTOP_WINDOW_STATE_FILE
        ));
        assert!(!is_workspace_owned_file(
            RepositoryArea::Trash,
            DESKTOP_WINDOW_STATE_FILE
        ));
    }
}

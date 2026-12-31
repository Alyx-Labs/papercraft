//! Pure safe normalization and state machine for Android `MotionEvent`, window insets,
//! connected digitizer metadata, and Storage Access Framework file events.

use std::collections::VecDeque;

use crate::input::{ButtonSignal, PressureNormalizer, StylusButtonId};
use crate::{ConnectedPenDevice, PenDeviceKind, Sample};

pub const TOOL_TYPE_UNKNOWN: i32 = 0;
pub const TOOL_TYPE_FINGER: i32 = 1;
pub const TOOL_TYPE_STYLUS: i32 = 2;
pub const TOOL_TYPE_MOUSE: i32 = 3;
pub const TOOL_TYPE_ERASER: i32 = 4;
pub const TOOL_TYPE_PALM: i32 = 5;

pub const ACTION_HISTORICAL_MOVE: i32 = -2;
pub const ACTION_DOWN: i32 = 0;
pub const ACTION_UP: i32 = 1;
pub const ACTION_MOVE: i32 = 2;
pub const ACTION_CANCEL: i32 = 3;
pub const ACTION_POINTER_DOWN: i32 = 5;
pub const ACTION_POINTER_UP: i32 = 6;
pub const ACTION_HOVER_MOVE: i32 = 7;
pub const ACTION_HOVER_ENTER: i32 = 9;
pub const ACTION_HOVER_EXIT: i32 = 10;
pub const ACTION_BUTTON_PRESS: i32 = 11;
pub const ACTION_BUTTON_RELEASE: i32 = 12;

pub const MOTION_FLAG_CANCELED: i32 = 0x20;
/// App-internal upper flag bits encoded by `MainActivity.kt` to preserve Android `InputDevice`
/// touchpad/trackpoint source provenance across the existing JNI ABI without breaking signatures.
pub const MOTION_FLAG_SOURCE_TOUCHPAD: i32 = 0x4000_0000;
pub const MOTION_FLAG_SOURCE_TRACKPOINT: i32 = 0x2000_0000;
pub const POST_LIFT_PROXIMITY_GRACE_MS: i64 = 150;
pub const STALE_HOVER_PROXIMITY_MS: i64 = 500;
pub const HOVER_PHANTOM_MAX_PRESSURE: f32 = 0.005;

pub const BUTTON_PRIMARY: i32 = 1;
pub const BUTTON_SECONDARY: i32 = 2;
pub const BUTTON_TERTIARY: i32 = 4;
pub const BUTTON_BACK: i32 = 8;
pub const BUTTON_FORWARD: i32 = 16;
pub const BUTTON_STYLUS_PRIMARY: i32 = 32;
pub const BUTTON_STYLUS_SECONDARY: i32 = 64;

const COMPAT_PRIMARY_BUTTON_MASK: i32 = BUTTON_SECONDARY | BUTTON_BACK;
const COMPAT_SECONDARY_BUTTON_MASK: i32 = BUTTON_TERTIARY | BUTTON_FORWARD;
const EXPLICIT_STYLUS_BUTTON_MASK: i32 = BUTTON_STYLUS_PRIMARY | BUTTON_STYLUS_SECONDARY;

pub const KEY_ACTION_DOWN: i32 = 0;
pub const KEY_ACTION_UP: i32 = 1;

pub const KEYCODE_UNKNOWN: i32 = 0;
pub const KEYCODE_CAMERA: i32 = 27;
pub const KEYCODE_MEDIA_PLAY_PAUSE: i32 = 85;
pub const KEYCODE_MEDIA_NEXT: i32 = 87;
pub const KEYCODE_MEDIA_PREVIOUS: i32 = 88;
pub const KEYCODE_PAGE_UP: i32 = 92;
pub const KEYCODE_PAGE_DOWN: i32 = 93;
pub const KEYCODE_BUTTON_A: i32 = 96;
pub const KEYCODE_BUTTON_B: i32 = 97;
pub const KEYCODE_BUTTON_C: i32 = 98;
pub const KEYCODE_BUTTON_X: i32 = 99;
pub const KEYCODE_BUTTON_Y: i32 = 100;
pub const KEYCODE_BUTTON_Z: i32 = 101;
pub const KEYCODE_FORWARD: i32 = 125;
pub const KEYCODE_F1: i32 = 131;
pub const KEYCODE_F2: i32 = 132;
pub const KEYCODE_F3: i32 = 133;
pub const KEYCODE_F4: i32 = 134;
pub const KEYCODE_F5: i32 = 135;
pub const KEYCODE_F6: i32 = 136;
pub const KEYCODE_F7: i32 = 137;
pub const KEYCODE_F8: i32 = 138;
pub const KEYCODE_F9: i32 = 139;
pub const KEYCODE_F10: i32 = 140;
pub const KEYCODE_F11: i32 = 141;
pub const KEYCODE_F12: i32 = 142;
pub const KEYCODE_PROG_RED: i32 = 183;
pub const KEYCODE_PROG_GREEN: i32 = 184;
pub const KEYCODE_PROG_YELLOW: i32 = 185;
pub const KEYCODE_PROG_BLUE: i32 = 186;
pub const KEYCODE_BUTTON_1: i32 = 188;
pub const KEYCODE_BUTTON_2: i32 = 189;
pub const KEYCODE_BUTTON_16: i32 = 203;
pub const KEYCODE_ASSIST: i32 = 219;
pub const KEYCODE_TV_SATELLITE_SERVICE: i32 = 240;
pub const KEYCODE_STEM_PRIMARY: i32 = 264;
pub const KEYCODE_STEM_1: i32 = 265;
pub const KEYCODE_STEM_2: i32 = 266;
pub const KEYCODE_STEM_3: i32 = 267;
pub const KEYCODE_STYLUS_BUTTON_PRIMARY: i32 = 308;
pub const KEYCODE_STYLUS_BUTTON_SECONDARY: i32 = 309;
pub const KEYCODE_STYLUS_BUTTON_TERTIARY: i32 = 310;
pub const KEYCODE_STYLUS_BUTTON_TAIL: i32 = 311;
pub const KEYCODE_F13: i32 = 326;
pub const KEYCODE_F14: i32 = 327;
pub const KEYCODE_F15: i32 = 328;
pub const KEYCODE_F16: i32 = 329;
pub const KEYCODE_F17: i32 = 330;
pub const KEYCODE_F18: i32 = 331;
pub const KEYCODE_F19: i32 = 332;
pub const KEYCODE_F20: i32 = 333;
pub const KEYCODE_F21: i32 = 334;
pub const KEYCODE_F22: i32 = 335;
pub const KEYCODE_F23: i32 = 336;
pub const KEYCODE_F24: i32 = 337;
pub const KEYCODE_OEM_STYLUS_DOUBLE_TAP: i32 = 718;

pub const SCAN_BTN_SIDE: i32 = 0x113;
pub const SCAN_BTN_EXTRA: i32 = 0x114;
pub const SCAN_BTN_TOOL_RUBBER: i32 = 0x141;
pub const SCAN_BTN_STYLUS3: i32 = 0x149;
pub const SCAN_BTN_STYLUS: i32 = 0x14b;
pub const SCAN_BTN_STYLUS2: i32 = 0x14c;
pub const SCAN_OEM_STYLUS_DOUBLE_TAP: i32 = 718;

const SCAN_LINUX_DIGI_TOOL_MIN: i32 = 0x140;
const SCAN_LINUX_DIGI_TOOL_MAX: i32 = 0x14f;

pub const SYNTHETIC_KEY_PULSE_MAX_MS: i64 = 60;
pub const OEM_DOUBLE_TAP_DEBOUNCE_MS: i64 = 120;

pub const MAX_SAMPLE_QUEUE: usize = 256;
const MAX_FILE_EVENT_QUEUE: usize = 256;
const MAX_CONNECTED_DEVICES: usize = 16;

/// Android `smallestScreenWidthDp` threshold below which a device is classified as a compact phone.
pub const COMPACT_PHONE_MAX_SMALLEST_WIDTH_DP: u32 = 600;

/// Sanitizes an Android `Configuration.smallestScreenWidthDp` reading (`0` when undefined or negative).
#[must_use]
pub fn sanitize_smallest_screen_width_dp(raw: i32) -> u32 {
    if raw > 0 { raw as u32 } else { 0 }
}

/// Returns `true` when `smallest_width_dp` is a positive phone width below `600dp`.
#[must_use]
pub fn is_compact_phone_width_dp(smallest_width_dp: u32) -> bool {
    smallest_width_dp > 0 && smallest_width_dp < COMPACT_PHONE_MAX_SMALLEST_WIDTH_DP
}

/// Pointer tool category inferred from Android `MotionEvent.getToolType` and `InputDevice` source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AndroidPointerKind {
    #[default]
    Unknown,
    Mouse,
    Pen,
    Touch,
    Touchpad,
    Trackpoint,
}

/// Classification of an Android touch contact transition captured before `GameActivity` dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidTouchClass {
    Pen,
    NonPen,
    HoverPhantom,
}

/// Lifecycle phase of a captured Android touch contact transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidTouchPhase {
    Start,
    End,
    Cancel,
}

/// Ordered per-contact transition captured synchronously from `MainActivity.dispatchTouchEvent`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AndroidTouchTransition {
    pub pointer_id: u64,
    pub phase: AndroidTouchPhase,
    pub class: AndroidTouchClass,
    pub x_px: Option<f32>,
    pub y_px: Option<f32>,
}

/// Safe-area insets (system bars, cutouts, and IME) in logical pixels (dp).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AndroidInsets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
    pub ime_bottom: f32,
}

impl AndroidInsets {
    /// Replaces non-finite or negative values with `0.0`.
    #[must_use]
    pub fn sanitized(self) -> Self {
        let clean = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let ime_bottom = clean(self.ime_bottom);
        Self {
            top: clean(self.top),
            bottom: clean(self.bottom).max(ime_bottom),
            left: clean(self.left),
            right: clean(self.right),
            ime_bottom,
        }
    }
}

pub const MAX_ANDROID_IMPORT_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_ANDROID_PACKAGE_IMPORT_BYTES: usize = 512 * 1024 * 1024;

/// Selects the bounded import size limit for an Android staged file (512 MiB for `.pcraftpkg` /
/// `.ncraftpkg` archives, 128 MiB for other documents).
#[must_use]
pub fn android_import_size_limit(name: &str, head: &[u8]) -> usize {
    let lower_name = name.trim().to_ascii_lowercase();
    let is_pkg_ext = lower_name.ends_with(".pcraftpkg") || lower_name.ends_with(".ncraftpkg");
    let is_pkg_magic = head.len() >= 4 && (&head[..4] == b"PCPK" || &head[..4] == b"NCPK");
    if is_pkg_ext || is_pkg_magic {
        MAX_ANDROID_PACKAGE_IMPORT_BYTES
    } else {
        MAX_ANDROID_IMPORT_BYTES
    }
}

struct StagedFileGuard<'a>(&'a std::path::Path);

impl Drop for StagedFileGuard<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

/// Reads an Android staged import file with size bounds and always removes it before returning.
pub fn read_staged_import_file(path: &std::path::Path, name: &str) -> Result<Vec<u8>, String> {
    use std::io::Read as _;

    let _cleanup = StagedFileGuard(path);
    let meta = std::fs::metadata(path)
        .map_err(|err| format!("Could not read staged import file: {err}"))?;
    let file_len = meta.len();
    if file_len == 0 {
        return Err("Selected file is empty (0 bytes).".to_string());
    }

    let mut file = std::fs::File::open(path)
        .map_err(|err| format!("Could not open staged import file: {err}"))?;
    let mut head = [0u8; 8];
    let head_len = file
        .read(&mut head)
        .map_err(|err| format!("Could not read staged import header: {err}"))?;
    let limit = android_import_size_limit(name, &head[..head_len]);
    if file_len > limit as u64 {
        let limit_mib = limit / (1024 * 1024);
        return Err(format!("Selected file exceeds the {limit_mib} MiB limit."));
    }

    let expected_cap = usize::try_from(file_len).unwrap_or(0).min(limit);
    let mut out = Vec::with_capacity(expected_cap);
    out.extend_from_slice(&head[..head_len]);
    let remaining_limit = limit.saturating_sub(head_len);
    file.take(remaining_limit.saturating_add(1) as u64)
        .read_to_end(&mut out)
        .map_err(|err| format!("Could not read staged import bytes: {err}"))?;
    if out.len() > limit {
        let limit_mib = limit / (1024 * 1024);
        return Err(format!("Selected file exceeds the {limit_mib} MiB limit."));
    }
    if out.is_empty() {
        return Err("Selected file is empty (0 bytes).".to_string());
    }
    Ok(out)
}

/// Asynchronous file picker, SAF export, or external intent open event queued from the Android Activity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AndroidFileEvent {
    Opened { name: String, bytes: Vec<u8> },
    OpenBatchStarted { count: usize },
    OpenBatchFinished,
    ExternalOpened { name: String, bytes: Vec<u8> },
    Saved { message: String },
    Cancelled,
    Error(String),
}

/// Asynchronous Storage Access Framework folder selection event queued from `MainActivity`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AndroidFolderEvent {
    Selected {
        tree_uri: String,
        display_label: String,
    },
    Cancelled,
    Error(String),
}

/// One file or directory entry returned from an Android SAF document tree listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidSafEntry {
    pub name: String,
    pub size: u64,
    pub modified_ms: i64,
    pub is_dir: bool,
}

/// Parses tab-separated SAF directory listing lines (`<is_dir>\t<size>\t<modified_ms>\t<name>`).
#[must_use]
pub fn parse_saf_entries_tsv(raw: &str) -> Vec<AndroidSafEntry> {
    let mut out = Vec::new();
    for line in raw.lines() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(4, '\t');
        let Some(kind) = parts.next() else {
            continue;
        };
        let Some(size_str) = parts.next() else {
            continue;
        };
        let Some(mod_str) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let is_dir = match kind {
            "1" | "d" | "D" => true,
            "0" | "f" | "F" => false,
            _ => continue,
        };
        let name = name_raw.trim();
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains('\t') {
            continue;
        }
        let size = size_str.parse::<u64>().unwrap_or(0);
        let modified_ms = mod_str.parse::<i64>().unwrap_or(0).max(0);
        out.push(AndroidSafEntry {
            name: name.to_string(),
            size,
            modified_ms,
            is_dir,
        });
    }
    out
}

/// Parses a `size\tmodified_ms` stamp returned by Android SAF atomic write helpers.
#[must_use]
pub fn parse_saf_stamp_tsv(raw: &str) -> Option<(u64, i64)> {
    let (size_str, mod_str) = raw.trim().split_once('\t')?;
    let size = size_str.trim().parse::<u64>().ok()?;
    let modified_ms = mod_str.trim().parse::<i64>().ok()?.max(0);
    Some((size, modified_ms))
}

/// High-frequency stylus geometry or hover events captured from Android `MotionEvent`
/// that `winit` does not forward natively (sub-frame historical points and hover moves).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AndroidStylusPointEvent {
    HistoricalMove {
        pointer_id: u64,
        x_px: f32,
        y_px: f32,
        pressure: f32,
    },
    MoveCommit {
        pointer_id: u64,
    },
    HoverMove {
        x_px: f32,
        y_px: f32,
    },
    HoverExit,
}

/// Raw pointer/stylus sample forwarded from Android `MotionEvent`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawAndroidSample {
    pub x_px: f32,
    pub y_px: f32,
    pub pressure: f32,
    pub tilt_rad: f32,
    pub orientation_rad: f32,
    pub distance: f32,
    pub pointer_id: i32,
    pub action: i32,
    pub tool_type: i32,
    pub button_state: i32,
    pub action_button: i32,
    pub flags: i32,
    pub pointer_count: i32,
    pub event_time_ms: i64,
}

impl Default for RawAndroidSample {
    fn default() -> Self {
        Self {
            x_px: 0.0,
            y_px: 0.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            distance: 0.0,
            pointer_id: 0,
            action: 0,
            tool_type: 0,
            button_state: 0,
            action_button: 0,
            flags: 0,
            pointer_count: 1,
            event_time_ms: 0,
        }
    }
}

/// Raw hardware key event forwarded from Android `MainActivity.dispatchKeyEvent`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawAndroidKeyEvent {
    pub key_code: i32,
    pub scan_code: i32,
    pub action: i32,
    pub repeat_count: i32,
    pub canceled: bool,
    pub from_stylus_source: bool,
    pub down_time_ms: i64,
    pub event_time_ms: i64,
}

/// Logical stylus control target mapped from an Android `KeyEvent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AndroidStylusKeyTarget {
    Primary,
    Secondary,
    TailEraser,
    PrimaryTapGesture,
}

/// Dispatch result returned to Android `dispatchKeyEvent`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AndroidKeyDispatchResult {
    pub handled: bool,
    pub needs_repaint: bool,
}

/// Converts Android spherical `(AXIS_TILT, AXIS_ORIENTATION)` in radians into W3C `(tilt_x, tilt_y)` degrees.
#[must_use]
pub fn tilt_orientation_to_xy_deg(tilt_rad: f32, orientation_rad: f32) -> (f32, f32) {
    if !tilt_rad.is_finite() || !orientation_rad.is_finite() {
        return (0.0, 0.0);
    }
    let clamped_tilt = tilt_rad.clamp(0.0, std::f32::consts::FRAC_PI_2);
    let sin_tilt = clamped_tilt.sin();
    let tilt_x = (sin_tilt * orientation_rad.sin())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    let tilt_y = (-sin_tilt * orientation_rad.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    (tilt_x.clamp(-90.0, 90.0), tilt_y.clamp(-90.0, 90.0))
}

#[must_use]
pub fn is_stylus_tool(tool_type: i32) -> bool {
    matches!(tool_type, TOOL_TYPE_STYLUS | TOOL_TYPE_ERASER)
}

#[must_use]
pub fn is_stylus_sample(raw: &RawAndroidSample) -> bool {
    if is_stylus_tool(raw.tool_type) {
        return true;
    }
    !matches!(raw.tool_type, TOOL_TYPE_FINGER | TOOL_TYPE_PALM)
        && ((raw.button_state | raw.action_button) & EXPLICIT_STYLUS_BUTTON_MASK) != 0
}

fn classify_stylus_scan_code(scan_code: i32) -> Option<AndroidStylusKeyTarget> {
    match scan_code {
        SCAN_BTN_STYLUS => Some(AndroidStylusKeyTarget::Primary),
        SCAN_BTN_STYLUS2 | SCAN_BTN_STYLUS3 => Some(AndroidStylusKeyTarget::Secondary),
        SCAN_BTN_TOOL_RUBBER => Some(AndroidStylusKeyTarget::TailEraser),
        SCAN_OEM_STYLUS_DOUBLE_TAP => Some(AndroidStylusKeyTarget::PrimaryTapGesture),
        _ => None,
    }
}

fn classify_stylus_source_scan_code(scan_code: i32) -> Option<AndroidStylusKeyTarget> {
    match scan_code {
        SCAN_BTN_SIDE => Some(AndroidStylusKeyTarget::Primary),
        SCAN_BTN_EXTRA => Some(AndroidStylusKeyTarget::Secondary),
        _ => None,
    }
}

fn is_linux_digi_non_button_tool_scan_code(scan_code: i32) -> bool {
    (SCAN_LINUX_DIGI_TOOL_MIN..=SCAN_LINUX_DIGI_TOOL_MAX).contains(&scan_code)
        && !matches!(
            scan_code,
            SCAN_BTN_TOOL_RUBBER | SCAN_BTN_STYLUS3 | SCAN_BTN_STYLUS | SCAN_BTN_STYLUS2
        )
}

fn classify_stylus_source_fallback_key(key_code: i32) -> Option<AndroidStylusKeyTarget> {
    match key_code {
        KEYCODE_CAMERA
        | KEYCODE_MEDIA_PLAY_PAUSE
        | KEYCODE_MEDIA_NEXT
        | KEYCODE_PAGE_UP
        | KEYCODE_BUTTON_A
        | KEYCODE_BUTTON_C
        | KEYCODE_BUTTON_X
        | KEYCODE_F1
        | KEYCODE_F3
        | KEYCODE_F5
        | KEYCODE_F7
        | KEYCODE_F9
        | KEYCODE_F11
        | KEYCODE_PROG_RED
        | KEYCODE_PROG_YELLOW
        | KEYCODE_BUTTON_1
        | KEYCODE_ASSIST
        | KEYCODE_TV_SATELLITE_SERVICE
        | KEYCODE_STEM_PRIMARY
        | KEYCODE_STEM_1
        | KEYCODE_F13
        | KEYCODE_F15
        | KEYCODE_F17
        | KEYCODE_F18
        | KEYCODE_F20 => Some(AndroidStylusKeyTarget::Primary),
        KEYCODE_MEDIA_PREVIOUS
        | KEYCODE_PAGE_DOWN
        | KEYCODE_BUTTON_B
        | KEYCODE_BUTTON_Y
        | KEYCODE_BUTTON_Z
        | KEYCODE_FORWARD
        | KEYCODE_F2
        | KEYCODE_F4
        | KEYCODE_F6
        | KEYCODE_F8
        | KEYCODE_F10
        | KEYCODE_F12
        | KEYCODE_PROG_GREEN
        | KEYCODE_PROG_BLUE
        | KEYCODE_BUTTON_2..=KEYCODE_BUTTON_16
        | KEYCODE_STEM_2
        | KEYCODE_STEM_3
        | KEYCODE_F14
        | KEYCODE_F16
        | KEYCODE_F19
        | KEYCODE_F21..=KEYCODE_F24 => Some(AndroidStylusKeyTarget::Secondary),
        k if k > KEYCODE_F24 => Some(AndroidStylusKeyTarget::Primary),
        _ => None,
    }
}

/// Classifies an Android `KeyEvent` into a stylus button, tail eraser, or tap gesture target.
#[must_use]
pub fn classify_stylus_key_event(
    key_code: i32,
    scan_code: i32,
    from_stylus_source: bool,
) -> Option<AndroidStylusKeyTarget> {
    let direct = match key_code {
        KEYCODE_STYLUS_BUTTON_PRIMARY => Some(AndroidStylusKeyTarget::Primary),
        KEYCODE_STYLUS_BUTTON_SECONDARY | KEYCODE_STYLUS_BUTTON_TERTIARY => {
            Some(AndroidStylusKeyTarget::Secondary)
        }
        KEYCODE_STYLUS_BUTTON_TAIL => Some(AndroidStylusKeyTarget::TailEraser),
        KEYCODE_OEM_STYLUS_DOUBLE_TAP => Some(AndroidStylusKeyTarget::PrimaryTapGesture),
        _ => None,
    };
    if direct.is_some() {
        return direct;
    }
    // Unambiguous Linux evdev digitizer button scan codes (`BTN_STYLUS`, `BTN_STYLUS2`,
    // `BTN_STYLUS3`, `BTN_TOOL_RUBBER`) never originate from standard keyboards, so check
    // them unconditionally for Bluetooth/OEM styluses with custom key-layout mappings.
    if matches!(
        scan_code,
        SCAN_BTN_STYLUS | SCAN_BTN_STYLUS2 | SCAN_BTN_STYLUS3 | SCAN_BTN_TOOL_RUBBER
    ) {
        return classify_stylus_scan_code(scan_code);
    }
    if key_code == KEYCODE_UNKNOWN || from_stylus_source {
        let by_scan = classify_stylus_scan_code(scan_code);
        if by_scan.is_some() {
            return by_scan;
        }
    }
    if !from_stylus_source {
        return None;
    }
    if let Some(target) = classify_stylus_source_scan_code(scan_code) {
        return Some(target);
    }
    if let Some(target) = classify_stylus_source_fallback_key(key_code) {
        return Some(target);
    }
    if key_code == KEYCODE_UNKNOWN
        && scan_code > 0
        && !is_linux_digi_non_button_tool_scan_code(scan_code)
    {
        return Some(AndroidStylusKeyTarget::Primary);
    }
    None
}

/// Returns `true` when an Android input device name contains an unambiguous stylus token.
#[must_use]
pub fn is_strong_stylus_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const SUBSTRINGS: [&str; 23] = [
        "stylus",
        "pencil",
        "ts_pen",
        "spen",
        "s-pen",
        "mpen",
        "m-pen",
        "magicpen",
        "magic-pen",
        "magic_pen",
        "honorpen",
        "honor-pen",
        "honor_pen",
        "hn_pen",
        "hw_pen",
        "ble_pen",
        "bt_pen",
        "smartpen",
        "smart-pen",
        "smart_pen",
        "activepen",
        "active-pen",
        "active_pen",
    ];
    SUBSTRINGS.iter().any(|token| lower.contains(token))
}

/// Returns `true` when an Android input device name identifies a stylus or pen digitizer.
#[must_use]
pub fn is_stylus_device_name(name: &str) -> bool {
    if is_strong_stylus_device_name(name) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == "pen")
}

fn is_within_tap_debounce(last_ms: Option<i64>, event_time_ms: i64) -> bool {
    event_time_ms >= 0
        && last_ms.is_some_and(|prev| {
            event_time_ms >= prev
                && event_time_ms.saturating_sub(prev) <= OEM_DOUBLE_TAP_DEBOUNCE_MS
        })
}

fn is_synthetic_tap_pulse(
    start_ms: Option<i64>,
    event_time_ms: Option<i64>,
    last_tap_ms: Option<i64>,
) -> bool {
    let (Some(start), Some(end)) = (start_ms, event_time_ms) else {
        return false;
    };
    end >= start
        && end.saturating_sub(start) <= SYNTHETIC_KEY_PULSE_MAX_MS
        && !is_within_tap_debounce(last_tap_ms, end)
}

fn update_motion_button_latch(
    action: i32,
    state_down: bool,
    act_down: bool,
    motion_down: &mut bool,
    action_down: &mut bool,
    motion_stream_seen: &mut bool,
) {
    match action {
        ACTION_BUTTON_PRESS => {
            *motion_down = state_down;
            if act_down {
                *action_down = true;
                *motion_stream_seen = false;
            }
        }
        ACTION_BUTTON_RELEASE => {
            *motion_down = state_down && !act_down;
            if act_down {
                *action_down = false;
                *motion_stream_seen = false;
            }
        }
        _ => {
            *motion_down = state_down;
            if state_down {
                *motion_stream_seen = true;
            } else if *action_down && *motion_stream_seen {
                *action_down = false;
                *motion_stream_seen = false;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct BarrelEdgeTiming {
    press_start_ms: Option<i64>,
    event_time_ms: Option<i64>,
    allow_tap_on_release: bool,
}

#[derive(Clone, Copy)]
struct BarrelEdgeArgs {
    prev: bool,
    next: bool,
    in_contact: bool,
    timing: BarrelEdgeTiming,
}

#[must_use]
pub fn classify_pointer_kind_with_flags(tool_type: i32, flags: i32) -> AndroidPointerKind {
    match tool_type {
        TOOL_TYPE_STYLUS | TOOL_TYPE_ERASER => AndroidPointerKind::Pen,
        TOOL_TYPE_FINGER => {
            if (flags & MOTION_FLAG_SOURCE_TOUCHPAD) != 0 {
                AndroidPointerKind::Touchpad
            } else {
                AndroidPointerKind::Touch
            }
        }
        TOOL_TYPE_MOUSE => {
            if (flags & MOTION_FLAG_SOURCE_TRACKPOINT) != 0 {
                AndroidPointerKind::Trackpoint
            } else if (flags & MOTION_FLAG_SOURCE_TOUCHPAD) != 0 {
                AndroidPointerKind::Touchpad
            } else {
                AndroidPointerKind::Mouse
            }
        }
        _ => {
            if (flags & MOTION_FLAG_SOURCE_TRACKPOINT) != 0 {
                AndroidPointerKind::Trackpoint
            } else if (flags & MOTION_FLAG_SOURCE_TOUCHPAD) != 0 {
                AndroidPointerKind::Touchpad
            } else {
                AndroidPointerKind::Unknown
            }
        }
    }
}

#[must_use]
pub fn classify_pointer_kind(tool_type: i32) -> AndroidPointerKind {
    classify_pointer_kind_with_flags(tool_type, 0)
}

/// Parses encoded `"Name|external"` / `"Name|integrated"` lines into bounded device descriptors.
#[must_use]
pub fn parse_connected_devices_summary(summary: &str) -> Vec<ConnectedPenDevice> {
    let mut out = Vec::new();
    for line in summary.lines() {
        if out.len() >= MAX_CONNECTED_DEVICES {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (name_raw, kind_raw) = trimmed.rsplit_once('|').unwrap_or((trimmed, "integrated"));
        let name = name_raw.trim();
        if name.is_empty() {
            continue;
        }
        let kind = if kind_raw.trim().eq_ignore_ascii_case("external") {
            PenDeviceKind::External
        } else {
            PenDeviceKind::Integrated
        };
        out.push(ConnectedPenDevice {
            name: name.to_string(),
            kind,
        });
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PenProximityState {
    #[default]
    None,
    Contact,
    Hovering {
        last_event_ms: i64,
    },
    PostLift {
        lifted_at_ms: i64,
    },
}

/// Pure-Rust stylus state accumulator shared by JNI callbacks and unit tests.
#[derive(Debug, Default)]
pub struct AndroidMotionState {
    samples: VecDeque<Sample>,
    point_events: VecDeque<AndroidStylusPointEvent>,
    touch_transitions: VecDeque<AndroidTouchTransition>,
    pen_pointer_id: Option<u64>,
    phantom_pen_pointer_id: Option<u64>,
    proximity: PenProximityState,
    motion_pen_end_eraser: Option<bool>,
    key_pen_end_eraser: bool,
    motion_barrel_down: bool,
    motion_secondary_barrel_down: bool,
    action_button_barrel_down: bool,
    action_button_secondary_barrel_down: bool,
    motion_stream_primary_seen: bool,
    motion_stream_secondary_seen: bool,
    key_barrel_down: bool,
    key_secondary_barrel_down: bool,
    barrel_press_start_ms: Option<i64>,
    barrel_press_had_contact: bool,
    secondary_press_start_ms: Option<i64>,
    secondary_press_had_contact: bool,
    barrel_press_count: u32,
    secondary_barrel_press_count: u32,
    barrel_tap_gesture_count: u32,
    secondary_barrel_tap_gesture_count: u32,
    last_primary_tap_ms: Option<i64>,
    last_secondary_tap_ms: Option<i64>,
    last_explicit_primary_tap_ms: Option<i64>,
    last_explicit_secondary_tap_ms: Option<i64>,
    last_contact_pressure: f32,
    last_contact_tilt_x: f32,
    last_contact_tilt_y: f32,
    pressure_norm: PressureNormalizer,
    priority_button: Option<StylusButtonId>,
    had_contact_in_frame: bool,
    pointer_kind: AndroidPointerKind,
    file_events: VecDeque<AndroidFileEvent>,
    folder_events: VecDeque<AndroidFolderEvent>,
}

impl AndroidMotionState {
    fn push_sample_bounded(&mut self, sample: Sample) {
        if self.samples.len() >= MAX_SAMPLE_QUEUE {
            self.samples.pop_front();
        }
        self.samples.push_back(sample.sanitized());
    }

    fn push_synced_button_sample(&mut self, event_time_ms: Option<i64>) {
        let in_contact = self.pen_in_contact();
        let sample = Sample {
            x_px: None,
            y_px: None,
            pressure: if in_contact {
                self.last_contact_pressure
            } else {
                0.0
            },
            tilt_x: if in_contact {
                self.last_contact_tilt_x
            } else {
                0.0
            },
            tilt_y: if in_contact {
                self.last_contact_tilt_y
            } else {
                0.0
            },
            rotation: 0.0,
            eraser: self.pen_end().unwrap_or(false),
            barrel: self.barrel_down(),
            barrel_secondary: self.secondary_barrel_down(),
            time_ms: event_time_ms.filter(|&t| t >= 0).map(|t| t as f64),
        };
        self.push_sample_bounded(sample);
    }

    fn clear_key_state(&mut self) {
        self.key_barrel_down = false;
        self.key_secondary_barrel_down = false;
        self.key_pen_end_eraser = false;
        self.barrel_press_start_ms = None;
        self.barrel_press_had_contact = false;
        self.secondary_press_start_ms = None;
        self.secondary_press_had_contact = false;
        self.last_primary_tap_ms = None;
        self.last_secondary_tap_ms = None;
        self.last_explicit_primary_tap_ms = None;
        self.last_explicit_secondary_tap_ms = None;
    }

    fn push_touch_transition(&mut self, ev: AndroidTouchTransition) {
        if self.touch_transitions.len() >= MAX_SAMPLE_QUEUE {
            self.touch_transitions.pop_front();
        }
        self.touch_transitions.push_back(ev);
    }

    fn push_point_event(&mut self, ev: AndroidStylusPointEvent) {
        if matches!(ev, AndroidStylusPointEvent::HoverMove { .. })
            && matches!(
                self.point_events.back(),
                Some(AndroidStylusPointEvent::HoverMove { .. })
            )
        {
            if let Some(back) = self.point_events.back_mut() {
                *back = ev;
            }
            return;
        }
        if self.point_events.len() >= MAX_SAMPLE_QUEUE {
            self.point_events.pop_front();
        }
        self.point_events.push_back(ev);
    }

    fn clear_trailing_hover_events(&mut self) {
        self.point_events.retain(|ev| {
            !matches!(
                ev,
                AndroidStylusPointEvent::HoverMove { .. } | AndroidStylusPointEvent::HoverExit
            )
        });
    }

    fn clear_motion_proximity_and_buttons(&mut self) -> bool {
        let prev_barrel = self.barrel_down();
        let prev_secondary = self.secondary_barrel_down();
        let prev_eraser = self.pen_end() == Some(true);
        self.proximity = PenProximityState::None;
        self.pen_pointer_id = None;
        self.phantom_pen_pointer_id = None;
        self.motion_barrel_down = false;
        self.motion_secondary_barrel_down = false;
        self.action_button_barrel_down = false;
        self.action_button_secondary_barrel_down = false;
        self.motion_stream_primary_seen = false;
        self.motion_stream_secondary_seen = false;
        if !self.barrel_down() {
            self.barrel_press_start_ms = None;
            self.barrel_press_had_contact = false;
        }
        if !self.secondary_barrel_down() {
            self.secondary_press_start_ms = None;
            self.secondary_press_had_contact = false;
        }
        if self.motion_pen_end_eraser == Some(true) {
            self.motion_pen_end_eraser = Some(false);
        }
        if self.pointer_kind == AndroidPointerKind::Pen {
            self.pointer_kind = AndroidPointerKind::Unknown;
        }
        self.pressure_norm.on_proximity_exit();
        self.refresh_priority_button(None);
        prev_barrel != self.barrel_down()
            || prev_secondary != self.secondary_barrel_down()
            || prev_eraser != (self.pen_end() == Some(true))
    }

    fn refresh_priority_button(&mut self, transition: Option<(StylusButtonId, bool)>) {
        if self.pen_end() == Some(true) {
            self.priority_button = Some(StylusButtonId::EraserEnd);
            return;
        }
        if let Some((btn, true)) = transition {
            match btn {
                StylusButtonId::SecondaryBarrel if self.secondary_barrel_down() => {
                    self.priority_button = Some(btn);
                    return;
                }
                StylusButtonId::PrimaryBarrel if self.barrel_down() => {
                    self.priority_button = Some(btn);
                    return;
                }
                _ => {}
            }
        }
        if let Some(prev) = self.priority_button {
            match prev {
                StylusButtonId::PrimaryBarrel if self.barrel_down() => return,
                StylusButtonId::SecondaryBarrel if self.secondary_barrel_down() => return,
                _ => {}
            }
        }
        self.priority_button = if self.secondary_barrel_down() {
            Some(StylusButtonId::SecondaryBarrel)
        } else if self.barrel_down() {
            Some(StylusButtonId::PrimaryBarrel)
        } else {
            None
        };
    }

    fn maybe_expire_proximity(&mut self, event_time_ms: i64, multi_finger: bool) {
        let should_expire = match self.proximity {
            PenProximityState::None | PenProximityState::Contact => false,
            PenProximityState::PostLift { lifted_at_ms } => {
                multi_finger
                    || event_time_ms < lifted_at_ms
                    || event_time_ms.saturating_sub(lifted_at_ms) > POST_LIFT_PROXIMITY_GRACE_MS
            }
            PenProximityState::Hovering { last_event_ms } => {
                event_time_ms < last_event_ms
                    || event_time_ms.saturating_sub(last_event_ms) > STALE_HOVER_PROXIMITY_MS
                    || (multi_finger
                        && event_time_ms.saturating_sub(last_event_ms)
                            > POST_LIFT_PROXIMITY_GRACE_MS)
            }
        };
        if should_expire && self.clear_motion_proximity_and_buttons() {
            self.push_synced_button_sample(None);
        }
    }

    /// Expires post-lift (`POST_LIFT_PROXIMITY_GRACE_MS`) or stale hover
    /// (`STALE_HOVER_PROXIMITY_MS`) proximity when wall-clock time has elapsed.
    pub fn expire_post_lift_if_elapsed(&mut self, elapsed_ms: i64) {
        let should_expire = match self.proximity {
            PenProximityState::None | PenProximityState::Contact => false,
            PenProximityState::PostLift { .. } => {
                !(0..=POST_LIFT_PROXIMITY_GRACE_MS).contains(&elapsed_ms)
            }
            PenProximityState::Hovering { .. } => {
                !(0..=STALE_HOVER_PROXIMITY_MS).contains(&elapsed_ms)
            }
        };
        if should_expire && self.clear_motion_proximity_and_buttons() {
            self.push_synced_button_sample(None);
        }
    }

    /// Resets transient proximity, contact, and barrel button state (for pause or focus loss).
    pub fn reset_input_state(&mut self) -> bool {
        let had_buttons_or_eraser =
            self.barrel_down() || self.secondary_barrel_down() || self.pen_end() == Some(true);
        let was_active = self.pen_in_proximity()
            || self.pen_pointer_id.is_some()
            || self.phantom_pen_pointer_id.is_some()
            || had_buttons_or_eraser;
        if self.pen_in_proximity() {
            self.push_point_event(AndroidStylusPointEvent::HoverExit);
        }
        let _ = self.clear_motion_proximity_and_buttons();
        self.clear_key_state();
        self.motion_pen_end_eraser = None;
        self.last_contact_pressure = 0.0;
        self.last_contact_tilt_x = 0.0;
        self.last_contact_tilt_y = 0.0;
        self.pointer_kind = AndroidPointerKind::Unknown;
        if had_buttons_or_eraser {
            self.push_synced_button_sample(None);
        }
        was_active
    }

    fn handle_non_pen_sample(&mut self, raw: &RawAndroidSample, kind: AndroidPointerKind) {
        self.maybe_expire_proximity(raw.event_time_ms, raw.pointer_count >= 2);
        if !self.pen_in_proximity() && self.pen_pointer_id.is_none() {
            self.pointer_kind = kind;
        }
        let Some(pid) = (raw.pointer_id >= 0).then_some(raw.pointer_id as u64) else {
            return;
        };
        let phase = match raw.action {
            ACTION_DOWN | ACTION_POINTER_DOWN => Some(AndroidTouchPhase::Start),
            ACTION_UP | ACTION_POINTER_UP => Some(
                if (raw.flags & MOTION_FLAG_CANCELED) != 0 || raw.tool_type == TOOL_TYPE_PALM {
                    AndroidTouchPhase::Cancel
                } else {
                    AndroidTouchPhase::End
                },
            ),
            ACTION_CANCEL => Some(AndroidTouchPhase::Cancel),
            _ => None,
        };
        if let Some(phase) = phase {
            self.push_touch_transition(AndroidTouchTransition {
                pointer_id: pid,
                phase,
                class: AndroidTouchClass::NonPen,
                x_px: raw.x_px.is_finite().then_some(raw.x_px),
                y_px: raw.y_px.is_finite().then_some(raw.y_px),
            });
        }
    }

    fn sync_single_barrel_edge(&mut self, is_primary: bool, args: BarrelEdgeArgs) -> bool {
        let (start_ms, had_contact, press_count, tap_count, last_tap_ms, last_explicit_ms) =
            if is_primary {
                (
                    &mut self.barrel_press_start_ms,
                    &mut self.barrel_press_had_contact,
                    &mut self.barrel_press_count,
                    &mut self.barrel_tap_gesture_count,
                    &mut self.last_primary_tap_ms,
                    &mut self.last_explicit_primary_tap_ms,
                )
            } else {
                (
                    &mut self.secondary_press_start_ms,
                    &mut self.secondary_press_had_contact,
                    &mut self.secondary_barrel_press_count,
                    &mut self.secondary_barrel_tap_gesture_count,
                    &mut self.last_secondary_tap_ms,
                    &mut self.last_explicit_secondary_tap_ms,
                )
            };
        if !args.prev && args.next {
            *start_ms = args.timing.press_start_ms;
            *had_contact = args.in_contact;
            let suppressed_by_explicit_tap = args
                .timing
                .event_time_ms
                .is_some_and(|t| is_within_tap_debounce(*last_explicit_ms, t));
            if !suppressed_by_explicit_tap {
                *press_count = press_count.saturating_add(1);
            }
            return false;
        }
        if args.prev && !args.next {
            let emit_tap = args.timing.allow_tap_on_release
                && !*had_contact
                && !args.in_contact
                && is_synthetic_tap_pulse(*start_ms, args.timing.event_time_ms, *last_tap_ms);
            *start_ms = None;
            *had_contact = false;
            if emit_tap {
                *last_tap_ms = args.timing.event_time_ms.filter(|&t| t >= 0);
                *tap_count = tap_count.saturating_add(1);
                return true;
            }
        }
        false
    }

    fn sync_barrel_edges(
        &mut self,
        prev_primary: bool,
        prev_secondary: bool,
        timing: BarrelEdgeTiming,
    ) -> (bool, bool) {
        let in_contact = self.pen_in_contact();
        let next_primary = self.barrel_down();
        let next_secondary = self.secondary_barrel_down();
        let tap_primary = self.sync_single_barrel_edge(
            true,
            BarrelEdgeArgs {
                prev: prev_primary,
                next: next_primary,
                in_contact,
                timing,
            },
        );
        let tap_secondary = self.sync_single_barrel_edge(
            false,
            BarrelEdgeArgs {
                prev: prev_secondary,
                next: next_secondary,
                in_contact,
                timing,
            },
        );
        (
            next_primary != prev_primary || next_secondary != prev_secondary,
            tap_primary || tap_secondary,
        )
    }

    fn update_pen_buttons(
        &mut self,
        action: i32,
        button_state: i32,
        action_button: i32,
        event_time_ms: i64,
    ) -> (bool, bool) {
        let prev_primary = self.barrel_down();
        let prev_secondary = self.secondary_barrel_down();

        let state_resolved = ButtonSignal {
            explicit_primary: (button_state & BUTTON_STYLUS_PRIMARY) != 0,
            explicit_secondary: (button_state & BUTTON_STYLUS_SECONDARY) != 0,
            explicit_eraser: false,
            compat_primary: (button_state & COMPAT_PRIMARY_BUTTON_MASK) != 0,
            compat_secondary: (button_state & COMPAT_SECONDARY_BUTTON_MASK) != 0,
            transition: None,
        }
        .resolve();
        let act_resolved = ButtonSignal {
            explicit_primary: (action_button & BUTTON_STYLUS_PRIMARY) != 0,
            explicit_secondary: (action_button & BUTTON_STYLUS_SECONDARY) != 0,
            explicit_eraser: false,
            compat_primary: (action_button & COMPAT_PRIMARY_BUTTON_MASK) != 0,
            compat_secondary: (action_button & COMPAT_SECONDARY_BUTTON_MASK) != 0,
            transition: None,
        }
        .resolve();

        update_motion_button_latch(
            action,
            state_resolved.primary,
            act_resolved.primary,
            &mut self.motion_barrel_down,
            &mut self.action_button_barrel_down,
            &mut self.motion_stream_primary_seen,
        );
        update_motion_button_latch(
            action,
            state_resolved.secondary,
            act_resolved.secondary,
            &mut self.motion_secondary_barrel_down,
            &mut self.action_button_secondary_barrel_down,
            &mut self.motion_stream_secondary_seen,
        );

        let transition = match action {
            ACTION_BUTTON_PRESS if act_resolved.secondary => {
                Some((StylusButtonId::SecondaryBarrel, true))
            }
            ACTION_BUTTON_PRESS if act_resolved.primary => {
                Some((StylusButtonId::PrimaryBarrel, true))
            }
            ACTION_BUTTON_RELEASE if act_resolved.secondary => {
                Some((StylusButtonId::SecondaryBarrel, false))
            }
            ACTION_BUTTON_RELEASE if act_resolved.primary => {
                Some((StylusButtonId::PrimaryBarrel, false))
            }
            _ if !prev_secondary && self.secondary_barrel_down() => {
                Some((StylusButtonId::SecondaryBarrel, true))
            }
            _ if !prev_primary && self.barrel_down() => Some((StylusButtonId::PrimaryBarrel, true)),
            _ => None,
        };
        self.refresh_priority_button(transition);

        let event_ms = (event_time_ms >= 0).then_some(event_time_ms);
        let allow_tap = !matches!(
            action,
            ACTION_HOVER_EXIT | ACTION_CANCEL | ACTION_DOWN | ACTION_POINTER_DOWN
        );
        self.sync_barrel_edges(
            prev_primary,
            prev_secondary,
            BarrelEdgeTiming {
                press_start_ms: event_ms,
                event_time_ms: event_ms,
                allow_tap_on_release: allow_tap,
            },
        )
    }

    /// Records a discrete OEM stylus tap/double-tap gesture (for example from a system broadcast).
    pub fn push_tap_gesture(&mut self, is_primary: bool, event_time_ms: i64) -> bool {
        let (last_tap, last_explicit, press_count, tap_count) = if is_primary {
            (
                &mut self.last_primary_tap_ms,
                &mut self.last_explicit_primary_tap_ms,
                &mut self.barrel_press_count,
                &mut self.barrel_tap_gesture_count,
            )
        } else {
            (
                &mut self.last_secondary_tap_ms,
                &mut self.last_explicit_secondary_tap_ms,
                &mut self.secondary_barrel_press_count,
                &mut self.secondary_barrel_tap_gesture_count,
            )
        };
        if is_within_tap_debounce(*last_tap, event_time_ms) {
            return false;
        }
        if event_time_ms >= 0 {
            *last_tap = Some(event_time_ms);
            *last_explicit = Some(event_time_ms);
        }
        *press_count = press_count.saturating_add(1);
        *tap_count = tap_count.saturating_add(1);
        true
    }

    fn handle_primary_tap_gesture(&mut self, ev: RawAndroidKeyEvent) -> AndroidKeyDispatchResult {
        if ev.action != KEY_ACTION_DOWN || ev.canceled {
            return AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: false,
            };
        }
        let needs_repaint = self.push_tap_gesture(true, ev.event_time_ms);
        AndroidKeyDispatchResult {
            handled: true,
            needs_repaint,
        }
    }

    /// Processes an Android `KeyEvent` for stylus barrel buttons, tail eraser, or tap gestures.
    pub fn push_key_event(&mut self, ev: RawAndroidKeyEvent) -> AndroidKeyDispatchResult {
        if !matches!(ev.action, KEY_ACTION_DOWN | KEY_ACTION_UP) {
            return AndroidKeyDispatchResult::default();
        }
        let Some(target) =
            classify_stylus_key_event(ev.key_code, ev.scan_code, ev.from_stylus_source)
        else {
            return AndroidKeyDispatchResult::default();
        };
        if ev.action == KEY_ACTION_DOWN && ev.repeat_count > 0 {
            return AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: false,
            };
        }
        if target == AndroidStylusKeyTarget::PrimaryTapGesture {
            return self.handle_primary_tap_gesture(ev);
        }

        let prev_barrel = self.barrel_down();
        let prev_secondary = self.secondary_barrel_down();
        let prev_eraser = self.pen_end() == Some(true);
        let pressed = ev.action == KEY_ACTION_DOWN && !ev.canceled;
        match target {
            AndroidStylusKeyTarget::Primary => {
                self.key_barrel_down = pressed;
                self.refresh_priority_button(Some((StylusButtonId::PrimaryBarrel, pressed)));
            }
            AndroidStylusKeyTarget::Secondary => {
                self.key_secondary_barrel_down = pressed;
                self.refresh_priority_button(Some((StylusButtonId::SecondaryBarrel, pressed)));
            }
            AndroidStylusKeyTarget::TailEraser => {
                self.key_pen_end_eraser = pressed;
                self.refresh_priority_button(Some((StylusButtonId::EraserEnd, pressed)));
            }
            AndroidStylusKeyTarget::PrimaryTapGesture => {}
        }
        let press_start_ms = if ev.down_time_ms >= 0 {
            Some(ev.down_time_ms)
        } else if ev.event_time_ms >= 0 {
            Some(ev.event_time_ms)
        } else {
            None
        };
        let event_ms = (ev.event_time_ms >= 0).then_some(ev.event_time_ms);
        let (buttons_changed, tap_gesture_emitted) = self.sync_barrel_edges(
            prev_barrel,
            prev_secondary,
            BarrelEdgeTiming {
                press_start_ms,
                event_time_ms: event_ms,
                allow_tap_on_release: !ev.canceled,
            },
        );
        let eraser_changed = (self.pen_end() == Some(true)) != prev_eraser;
        let state_changed = buttons_changed || eraser_changed;
        if state_changed {
            self.push_synced_button_sample(event_ms);
        }
        AndroidKeyDispatchResult {
            handled: true,
            needs_repaint: state_changed || tap_gesture_emitted,
        }
    }

    fn emit_pen_transition(
        &mut self,
        pointer_id: Option<u64>,
        phase: AndroidTouchPhase,
        class: AndroidTouchClass,
        raw: &RawAndroidSample,
    ) {
        if let Some(pid) = pointer_id {
            self.push_touch_transition(AndroidTouchTransition {
                pointer_id: pid,
                phase,
                class,
                x_px: raw.x_px.is_finite().then_some(raw.x_px),
                y_px: raw.y_px.is_finite().then_some(raw.y_px),
            });
        }
    }

    fn handle_pen_down(
        &mut self,
        raw: &RawAndroidSample,
        pointer_id: Option<u64>,
        is_hover_phantom: bool,
    ) -> bool {
        if is_hover_phantom {
            self.pen_pointer_id = None;
            self.phantom_pen_pointer_id = pointer_id;
            self.proximity = PenProximityState::Hovering {
                last_event_ms: raw.event_time_ms,
            };
            self.emit_pen_transition(
                pointer_id,
                AndroidTouchPhase::Start,
                AndroidTouchClass::HoverPhantom,
                raw,
            );
            return true;
        }
        self.phantom_pen_pointer_id = None;
        self.pen_pointer_id = pointer_id;
        self.proximity = PenProximityState::Contact;
        self.had_contact_in_frame = true;
        self.emit_pen_transition(
            pointer_id,
            AndroidTouchPhase::Start,
            AndroidTouchClass::Pen,
            raw,
        );
        false
    }

    fn handle_pen_up(&mut self, raw: &RawAndroidSample, pointer_id: Option<u64>) {
        let phase = if raw.action == ACTION_POINTER_UP && (raw.flags & MOTION_FLAG_CANCELED) != 0 {
            AndroidTouchPhase::Cancel
        } else {
            AndroidTouchPhase::End
        };
        if self.phantom_pen_pointer_id.is_some() && self.phantom_pen_pointer_id == pointer_id {
            self.phantom_pen_pointer_id = None;
            self.proximity = PenProximityState::Hovering {
                last_event_ms: raw.event_time_ms,
            };
            self.emit_pen_transition(pointer_id, phase, AndroidTouchClass::HoverPhantom, raw);
            return;
        }
        if self.pen_pointer_id == pointer_id || pointer_id.is_none() {
            self.pen_pointer_id = None;
        }
        if self.pen_pointer_id.is_none() {
            self.proximity = PenProximityState::PostLift {
                lifted_at_ms: raw.event_time_ms,
            };
            self.pressure_norm.on_contact_end();
        }
        self.had_contact_in_frame = true;
        self.emit_pen_transition(pointer_id, phase, AndroidTouchClass::Pen, raw);
    }

    fn handle_pen_move(
        &mut self,
        raw: &RawAndroidSample,
        pointer_id: Option<u64>,
        is_hover_phantom: bool,
    ) -> bool {
        if self.phantom_pen_pointer_id.is_none() || self.phantom_pen_pointer_id != pointer_id {
            return false;
        }
        if is_hover_phantom {
            self.proximity = PenProximityState::Hovering {
                last_event_ms: raw.event_time_ms,
            };
            return true;
        }
        self.phantom_pen_pointer_id = None;
        self.pen_pointer_id = pointer_id;
        self.proximity = PenProximityState::Contact;
        self.emit_pen_transition(
            pointer_id,
            AndroidTouchPhase::Start,
            AndroidTouchClass::Pen,
            raw,
        );
        false
    }

    fn apply_pen_action(&mut self, raw: &RawAndroidSample, pointer_id: Option<u64>) -> bool {
        let is_hover_phantom = raw.distance.is_finite()
            && raw.distance > 0.0
            && (!raw.pressure.is_finite() || raw.pressure <= HOVER_PHANTOM_MAX_PRESSURE);

        match raw.action {
            ACTION_HOVER_EXIT => {
                let _ = self.clear_motion_proximity_and_buttons();
                false
            }
            ACTION_CANCEL => {
                let class = if pointer_id.is_some() && self.phantom_pen_pointer_id == pointer_id {
                    AndroidTouchClass::HoverPhantom
                } else {
                    AndroidTouchClass::Pen
                };
                self.emit_pen_transition(pointer_id, AndroidTouchPhase::Cancel, class, raw);
                let _ = self.clear_motion_proximity_and_buttons();
                false
            }
            ACTION_HOVER_ENTER | ACTION_HOVER_MOVE => {
                self.pen_pointer_id = None;
                self.phantom_pen_pointer_id = None;
                self.proximity = PenProximityState::Hovering {
                    last_event_ms: raw.event_time_ms,
                };
                false
            }
            ACTION_BUTTON_PRESS | ACTION_BUTTON_RELEASE => {
                if self.pen_pointer_id.is_none() {
                    self.proximity = PenProximityState::Hovering {
                        last_event_ms: raw.event_time_ms,
                    };
                }
                false
            }
            ACTION_DOWN | ACTION_POINTER_DOWN => {
                self.handle_pen_down(raw, pointer_id, is_hover_phantom)
            }
            ACTION_UP | ACTION_POINTER_UP => {
                self.handle_pen_up(raw, pointer_id);
                false
            }
            ACTION_MOVE | ACTION_HISTORICAL_MOVE => {
                self.handle_pen_move(raw, pointer_id, is_hover_phantom)
            }
            _ => false,
        }
    }

    fn record_point_event(
        &mut self,
        raw: &RawAndroidSample,
        pointer_id: Option<u64>,
        emit_phantom_hover: bool,
    ) {
        let clean_pressure = if raw.pressure.is_finite() {
            raw.pressure.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let valid_xy = raw.x_px.is_finite() && raw.y_px.is_finite();
        if emit_phantom_hover {
            if valid_xy {
                self.push_point_event(AndroidStylusPointEvent::HoverMove {
                    x_px: raw.x_px,
                    y_px: raw.y_px,
                });
            }
            return;
        }
        match raw.action {
            ACTION_HISTORICAL_MOVE => {
                self.clear_trailing_hover_events();
                if let Some(pid) = pointer_id
                    && valid_xy
                {
                    self.push_point_event(AndroidStylusPointEvent::HistoricalMove {
                        pointer_id: pid,
                        x_px: raw.x_px,
                        y_px: raw.y_px,
                        pressure: clean_pressure,
                    });
                }
            }
            ACTION_MOVE => {
                self.clear_trailing_hover_events();
                if let Some(pid) = pointer_id {
                    self.push_point_event(AndroidStylusPointEvent::MoveCommit { pointer_id: pid });
                }
            }
            ACTION_DOWN | ACTION_POINTER_DOWN | ACTION_UP | ACTION_POINTER_UP | ACTION_CANCEL => {
                self.clear_trailing_hover_events();
            }
            ACTION_HOVER_ENTER | ACTION_HOVER_MOVE => {
                if valid_xy {
                    self.push_point_event(AndroidStylusPointEvent::HoverMove {
                        x_px: raw.x_px,
                        y_px: raw.y_px,
                    });
                }
            }
            ACTION_HOVER_EXIT => {
                self.push_point_event(AndroidStylusPointEvent::HoverExit);
            }
            _ => {}
        }
    }

    /// Decodes a raw Android `MotionEvent` sample, updating pen proximity, buttons, and queued telemetry.
    ///
    /// Returns `true` when the caller should wake the UI loop (for example on hover updates or
    /// barrel-button transitions that `winit` does not natively report).
    pub fn push_raw_sample(&mut self, raw: RawAndroidSample) -> bool {
        let kind = classify_pointer_kind_with_flags(raw.tool_type, raw.flags);
        let pen_sample = is_stylus_sample(&raw);
        let is_hover = matches!(
            raw.action,
            ACTION_HOVER_MOVE | ACTION_HOVER_ENTER | ACTION_HOVER_EXIT
        );
        let is_button_action = matches!(raw.action, ACTION_BUTTON_PRESS | ACTION_BUTTON_RELEASE);

        if !pen_sample {
            self.handle_non_pen_sample(&raw, kind);
            return false;
        }

        self.pointer_kind = AndroidPointerKind::Pen;
        let pointer_id = (raw.pointer_id >= 0).then_some(raw.pointer_id as u64);
        let prev_eraser = self.pen_end() == Some(true);
        let tool_eraser = raw.tool_type == TOOL_TYPE_ERASER;
        let (buttons_changed, tap_emitted) = self.update_pen_buttons(
            raw.action,
            raw.button_state,
            raw.action_button,
            raw.event_time_ms,
        );
        self.motion_pen_end_eraser = Some(tool_eraser);

        let emit_phantom_hover = self.apply_pen_action(&raw, pointer_id);
        let in_contact = self.pen_pointer_id.is_some();
        let effective_eraser = self.pen_end().unwrap_or(false);
        let eraser_changed = effective_eraser != prev_eraser;

        // Only actual contact may contribute sub-frame drawing points. Hover and button actions
        // remain a separate pointer-only stream and cannot inject historical touches or move commits.
        let contact_pointer_id = if is_hover || is_button_action {
            None
        } else {
            self.pen_pointer_id
        };
        self.record_point_event(&raw, contact_pointer_id, emit_phantom_hover);

        let (tilt_x, tilt_y) = tilt_orientation_to_xy_deg(raw.tilt_rad, raw.orientation_rad);
        let pressure = if is_hover || is_button_action || !in_contact {
            0.0
        } else {
            let is_initial = matches!(raw.action, ACTION_DOWN | ACTION_POINTER_DOWN);
            self.pressure_norm.set_advertises_pressure(true);
            let raw_opt = raw.pressure.is_finite().then_some(raw.pressure);
            self.pressure_norm.normalize_contact(raw_opt, is_initial)
        };
        if in_contact {
            self.had_contact_in_frame = true;
            self.last_contact_pressure = if pressure.is_finite() {
                pressure.clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.last_contact_tilt_x = tilt_x;
            self.last_contact_tilt_y = tilt_y;
            if self.barrel_down() {
                self.barrel_press_had_contact = true;
            }
            if self.secondary_barrel_down() {
                self.secondary_press_had_contact = true;
            }
        }
        let sample = Sample {
            x_px: raw
                .x_px
                .is_finite()
                .then_some(raw.x_px.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32),
            y_px: raw
                .y_px
                .is_finite()
                .then_some(raw.y_px.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32),
            pressure,
            tilt_x,
            tilt_y,
            rotation: 0.0,
            eraser: effective_eraser,
            barrel: self.barrel_down(),
            barrel_secondary: self.secondary_barrel_down(),
            time_ms: (raw.event_time_ms >= 0).then_some(raw.event_time_ms as f64),
        };
        self.push_sample_bounded(sample);

        is_hover || emit_phantom_hover || buttons_changed || tap_emitted || eraser_changed
    }

    pub fn drain_samples(&mut self) -> Vec<Sample> {
        self.samples.drain(..).collect()
    }

    pub fn drain_point_events(&mut self) -> Vec<AndroidStylusPointEvent> {
        self.point_events.drain(..).collect()
    }

    pub fn drain_touch_transitions(&mut self) -> Vec<AndroidTouchTransition> {
        self.touch_transitions.drain(..).collect()
    }

    #[must_use]
    pub fn pen_pointer_id(&self) -> Option<u64> {
        self.pen_pointer_id
    }

    #[must_use]
    pub fn pen_in_proximity(&self) -> bool {
        self.proximity != PenProximityState::None
    }

    #[must_use]
    pub fn pen_in_contact(&self) -> bool {
        self.pen_pointer_id.is_some()
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> AndroidPointerKind {
        self.pointer_kind
    }

    #[must_use]
    pub fn pen_end(&self) -> Option<bool> {
        if self.key_pen_end_eraser {
            Some(true)
        } else {
            self.motion_pen_end_eraser
        }
    }

    #[must_use]
    pub fn barrel_down(&self) -> bool {
        self.motion_barrel_down || self.action_button_barrel_down || self.key_barrel_down
    }

    #[must_use]
    pub fn secondary_barrel_down(&self) -> bool {
        self.motion_secondary_barrel_down
            || self.action_button_secondary_barrel_down
            || self.key_secondary_barrel_down
    }

    #[must_use]
    pub fn priority_button(&self) -> Option<StylusButtonId> {
        self.priority_button
    }

    pub fn take_had_contact_in_frame(&mut self) -> bool {
        std::mem::take(&mut self.had_contact_in_frame)
    }

    pub fn take_barrel_press_count(&mut self) -> u32 {
        std::mem::take(&mut self.barrel_press_count)
    }

    pub fn take_secondary_barrel_press_count(&mut self) -> u32 {
        std::mem::take(&mut self.secondary_barrel_press_count)
    }

    pub fn take_barrel_tap_gesture_count(&mut self) -> u32 {
        std::mem::take(&mut self.barrel_tap_gesture_count)
    }

    pub fn take_secondary_barrel_tap_gesture_count(&mut self) -> u32 {
        std::mem::take(&mut self.secondary_barrel_tap_gesture_count)
    }

    pub fn push_file_event(&mut self, event: AndroidFileEvent) {
        if self.file_events.len() >= MAX_FILE_EVENT_QUEUE {
            self.file_events.pop_front();
        }
        self.file_events.push_back(event);
    }

    pub fn drain_file_events(&mut self) -> Vec<AndroidFileEvent> {
        self.file_events.drain(..).collect()
    }

    pub fn push_folder_event(&mut self, event: AndroidFolderEvent) {
        if self.folder_events.len() >= MAX_FILE_EVENT_QUEUE {
            self.folder_events.pop_front();
        }
        self.folder_events.push_back(event);
    }

    pub fn drain_folder_events(&mut self) -> Vec<AndroidFolderEvent> {
        self.folder_events.drain(..).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};

    #[test]
    fn spherical_tilt_and_orientation_decode_accurately() {
        let (tx0, ty0) = tilt_orientation_to_xy_deg(0.0, 0.0);
        assert!(tx0.abs() < 1e-4 && ty0.abs() < 1e-4);

        // Tilted 30 degrees toward +X (orientation = PI/2).
        let (tx_r, ty_r) = tilt_orientation_to_xy_deg(FRAC_PI_6, FRAC_PI_2);
        assert!((tx_r - 30.0).abs() < 0.05);
        assert!(ty_r.abs() < 0.05);

        // Tilted 30 degrees toward +Y / down (orientation = PI).
        let (tx_d, ty_d) = tilt_orientation_to_xy_deg(FRAC_PI_6, PI);
        assert!(tx_d.abs() < 0.05);
        assert!((ty_d - 30.0).abs() < 0.05);

        // Hostile NaN/Inf inputs sanitize safely.
        assert_eq!(tilt_orientation_to_xy_deg(f32::NAN, 1.0), (0.0, 0.0));
        assert_eq!(tilt_orientation_to_xy_deg(1.0, f32::INFINITY), (0.0, 0.0));
    }

    #[test]
    fn stylus_motion_tracks_proximity_eraser_barrel_and_palm_isolation() {
        let mut state = AndroidMotionState::default();

        // Hover enter sets proximity but must not claim an active contact pointer ID.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.4,
            y_px: 240.6,
            pressure: 0.25,
            tilt_rad: FRAC_PI_6,
            orientation_rad: 0.0,
            pointer_id: 7,
            action: ACTION_HOVER_ENTER,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Pen);
        assert_eq!(state.pen_end(), Some(false));

        // Finger resting while pen hovers must NOT steal pointer kind or clear pen_in_proximity.
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 300.0,
            pressure: 1.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 1,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            button_state: 0,
            event_time_ms: 105,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Pen);

        // Eraser end touching down with barrel buttons triggers rising-edge press counts.
        state.push_raw_sample(RawAndroidSample {
            x_px: 130.0,
            y_px: 250.0,
            pressure: 0.62,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 7,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_ERASER,
            button_state: BUTTON_STYLUS_PRIMARY | BUTTON_STYLUS_SECONDARY,
            pointer_count: 2,
            event_time_ms: 112,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.pen_end(), Some(true));
        assert!(state.barrel_down());
        assert!(state.secondary_barrel_down());
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_secondary_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_press_count(), 0);

        // Hover exit clears proximity and buttons.
        state.push_raw_sample(RawAndroidSample {
            x_px: 130.0,
            y_px: 250.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 7,
            action: ACTION_HOVER_EXIT,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 120,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        assert!(!state.barrel_down());

        let drained = state.drain_samples();
        assert_eq!(drained.len(), 3);
        assert_eq!(drained[0].pressure, 0.0); // Hover sample forced to 0 pressure.
        assert!((drained[1].pressure - 0.62).abs() < 1e-4);
        assert!(drained[1].eraser);
    }

    #[test]
    fn hover_and_mixed_zero_pressure_motion_never_become_pen_contact() {
        let mut state = AndroidMotionState::default();
        let raw = |action, pressure| RawAndroidSample {
            x_px: 120.0,
            y_px: 240.0,
            pressure,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 7,
            action,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        };

        state.push_raw_sample(raw(ACTION_HOVER_ENTER, 0.0));
        assert!(state.pen_in_proximity());
        assert_eq!(state.pen_pointer_id(), None);
        let _ = state.drain_point_events();

        // Samsung-style mixed touch batches can contain a hovering stylus while fingers move.
        // Neither current nor historical zero-pressure motion may acquire its pointer ID.
        state.push_raw_sample(raw(ACTION_HISTORICAL_MOVE, 0.0));
        state.push_raw_sample(raw(ACTION_MOVE, 0.0));
        assert_eq!(state.pen_pointer_id(), None);
        assert!(state.drain_point_events().is_empty());

        // A real DOWN still supports hardware whose first contact reports zero pressure, and its
        // historical samples remain eligible until the matching UP.
        state.push_raw_sample(raw(ACTION_DOWN, 0.0));
        assert_eq!(state.pen_pointer_id(), Some(7));
        state.push_raw_sample(raw(ACTION_HISTORICAL_MOVE, 0.0));
        state.push_raw_sample(raw(ACTION_MOVE, 0.0));
        assert_eq!(state.pen_pointer_id(), Some(7));
        assert_eq!(
            state.drain_point_events(),
            vec![
                AndroidStylusPointEvent::HistoricalMove {
                    pointer_id: 7,
                    x_px: 120.0,
                    y_px: 240.0,
                    pressure: 0.0,
                },
                AndroidStylusPointEvent::MoveCommit { pointer_id: 7 },
            ]
        );

        state.push_raw_sample(raw(ACTION_UP, 0.0));
        assert_eq!(state.pen_pointer_id(), None);
        assert!(state.pen_in_proximity());
        state.push_raw_sample(raw(ACTION_HOVER_MOVE, 0.0));
        assert_eq!(state.pen_pointer_id(), None);
        state.push_raw_sample(raw(ACTION_HOVER_EXIT, 0.0));
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);
    }

    #[test]
    fn sample_and_file_queues_stay_bounded_and_parse_devices() {
        let mut state = AndroidMotionState::default();
        for i in 0..(MAX_SAMPLE_QUEUE + 32) {
            state.push_raw_sample(RawAndroidSample {
                x_px: i as f32,
                y_px: 10.0,
                pressure: 0.5,
                tilt_rad: 0.0,
                orientation_rad: 0.0,
                pointer_id: 1,
                action: ACTION_MOVE,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: 0,
                event_time_ms: i as i64,
                ..RawAndroidSample::default()
            });
        }
        assert_eq!(state.drain_samples().len(), MAX_SAMPLE_QUEUE);

        let devices =
            parse_connected_devices_summary("S Pen|integrated\nWacom Intuos|external\n|invalid\n");
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].kind, PenDeviceKind::Integrated);
        assert_eq!(devices[1].kind, PenDeviceKind::External);
    }

    #[test]
    fn historical_move_and_hover_events_queue_and_wake_correctly() {
        let mut state = AndroidMotionState::default();

        // Consecutive hover moves coalesce cleanly and signal UI repaint wake.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 200.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_ENTER,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 10,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 210.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 14,
            ..RawAndroidSample::default()
        }));
        assert_eq!(
            state.drain_point_events(),
            vec![AndroidStylusPointEvent::HoverMove {
                x_px: 120.0,
                y_px: 210.0,
            }]
        );

        // Pre-contact hover in the same frame as DOWN + MOVE is cleared before stroke moves.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 150.0,
            y_px: 220.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 18,
            ..RawAndroidSample::default()
        }));
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 150.0,
            y_px: 220.0,
            pressure: 0.4,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 20,
            ..RawAndroidSample::default()
        }));

        // Historical sub-frame moves followed by the final ACTION_MOVE emit ordered geometry.
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 155.0,
            y_px: 225.0,
            pressure: 0.45,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HISTORICAL_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 22,
            ..RawAndroidSample::default()
        }));
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 160.0,
            y_px: 230.0,
            pressure: 0.5,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 24,
            ..RawAndroidSample::default()
        }));
        assert_eq!(
            state.drain_point_events(),
            vec![
                AndroidStylusPointEvent::HistoricalMove {
                    pointer_id: 5,
                    x_px: 155.0,
                    y_px: 225.0,
                    pressure: 0.45,
                },
                AndroidStylusPointEvent::MoveCommit { pointer_id: 5 },
            ]
        );
        assert_eq!(state.drain_samples().len(), 6);

        // Post-lift hover + hover exit remain intact, and NaN coordinates are dropped.
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 160.0,
            y_px: 230.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 28,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: f32::NAN,
            y_px: 240.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 30,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 170.0,
            y_px: 240.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 32,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 170.0,
            y_px: 240.0,
            pressure: 0.0,
            tilt_rad: 0.0,
            orientation_rad: 0.0,
            pointer_id: 5,
            action: ACTION_HOVER_EXIT,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 36,
            ..RawAndroidSample::default()
        }));
        assert_eq!(
            state.drain_point_events(),
            vec![
                AndroidStylusPointEvent::HoverMove {
                    x_px: 170.0,
                    y_px: 240.0,
                },
                AndroidStylusPointEvent::HoverExit,
            ]
        );
    }

    #[test]
    fn point_events_queue_stays_bounded() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 0.0,
            y_px: 10.0,
            pressure: 0.5,
            pointer_id: 3,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 0,
            ..RawAndroidSample::default()
        });
        for i in 0..(MAX_SAMPLE_QUEUE + 40) {
            state.push_raw_sample(RawAndroidSample {
                x_px: i as f32,
                y_px: 10.0,
                pressure: 0.5,
                tilt_rad: 0.0,
                orientation_rad: 0.0,
                pointer_id: 3,
                action: ACTION_HISTORICAL_MOVE,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: 0,
                event_time_ms: (i + 1) as i64,
                ..RawAndroidSample::default()
            });
        }
        assert_eq!(state.drain_point_events().len(), MAX_SAMPLE_QUEUE);
    }

    #[test]
    fn compact_phone_dp_classification_respects_600dp_boundary() {
        assert_eq!(sanitize_smallest_screen_width_dp(-1), 0);
        assert_eq!(sanitize_smallest_screen_width_dp(0), 0);
        assert_eq!(sanitize_smallest_screen_width_dp(390), 390);

        assert!(!is_compact_phone_width_dp(0));
        assert!(is_compact_phone_width_dp(360));
        assert!(is_compact_phone_width_dp(390));
        assert!(is_compact_phone_width_dp(412));
        assert!(is_compact_phone_width_dp(599));
        assert!(!is_compact_phone_width_dp(600));
        assert!(!is_compact_phone_width_dp(768));
        assert!(!is_compact_phone_width_dp(1024));
    }

    #[test]
    fn file_events_preserve_external_open_payloads_within_queue_bound() {
        let mut state = AndroidMotionState::default();
        state.push_file_event(AndroidFileEvent::OpenBatchStarted { count: 2 });
        state.push_file_event(AndroidFileEvent::ExternalOpened {
            name: "Backup.pcraftpkg".into(),
            bytes: b"PCPK".to_vec(),
        });
        state.push_file_event(AndroidFileEvent::Opened {
            name: "Local.pcraft".into(),
            bytes: b"PCFT".to_vec(),
        });
        state.push_file_event(AndroidFileEvent::OpenBatchFinished);
        assert_eq!(
            state.drain_file_events(),
            vec![
                AndroidFileEvent::OpenBatchStarted { count: 2 },
                AndroidFileEvent::ExternalOpened {
                    name: "Backup.pcraftpkg".into(),
                    bytes: b"PCPK".to_vec(),
                },
                AndroidFileEvent::Opened {
                    name: "Local.pcraft".into(),
                    bytes: b"PCFT".to_vec(),
                },
                AndroidFileEvent::OpenBatchFinished,
            ]
        );
    }

    #[test]
    fn post_lift_and_stale_hover_proximity_expire_cleanly() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.5,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        assert!(state.pen_in_contact());

        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.0,
            pointer_id: 0,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1010,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_contact());
        assert!(state.pen_in_proximity());

        // Single finger within POST_LIFT_PROXIMITY_GRACE_MS keeps brief post-lift proximity.
        state.push_raw_sample(RawAndroidSample {
            x_px: 200.0,
            y_px: 200.0,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 1,
            event_time_ms: 1050,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Second finger arriving (multi-finger zoom) expires post-lift proximity immediately.
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 200.0,
            pointer_id: 1,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 2,
            event_time_ms: 1060,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Touch);

        // Post-lift also expires on wall-clock / timestamp timeout.
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.4,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.0,
            pointer_id: 0,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2010,
            ..RawAndroidSample::default()
        });
        state.expire_post_lift_if_elapsed(POST_LIFT_PROXIMITY_GRACE_MS + 1);
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);

        // Stale hover expires after STALE_HOVER_PROXIMITY_MS when finger touches.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 120.0,
            distance: 5.0,
            pointer_id: 0,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 3000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());
        state.push_raw_sample(RawAndroidSample {
            x_px: 400.0,
            y_px: 400.0,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 1,
            event_time_ms: 3000 + STALE_HOVER_PROXIMITY_MS + 10,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Touch);
    }

    #[test]
    fn hover_phantom_down_stays_hover_until_real_contact_and_zero_pressure_on_glass_draws() {
        let mut state = AndroidMotionState::default();

        // Phantom ACTION_DOWN while hovering above glass (`distance > 0`, `pressure <= 0.005`)
        // must NOT claim pen_pointer_id or emit non-zero pressure, and emits HoverPhantom + HoverMove.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 150.0,
            y_px: 260.0,
            pressure: 0.002,
            distance: 3.5,
            pointer_id: 4,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        }));
        assert!(!state.pen_in_contact());
        assert_eq!(state.pen_pointer_id(), None);
        assert!(state.pen_in_proximity());
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 4,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::HoverPhantom,
                x_px: Some(150.0),
                y_px: Some(260.0),
            }]
        );
        assert_eq!(
            state.drain_point_events(),
            vec![AndroidStylusPointEvent::HoverMove {
                x_px: 150.0,
                y_px: 260.0,
            }]
        );

        // Once distance drops to 0.0 / pressure rises above threshold, it seamlessly promotes to contact.
        state.push_raw_sample(RawAndroidSample {
            x_px: 155.0,
            y_px: 265.0,
            pressure: 0.15,
            distance: 0.0,
            pointer_id: 4,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 108,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_contact());
        assert_eq!(state.pen_pointer_id(), Some(4));
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 4,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::Pen,
                x_px: Some(155.0),
                y_px: Some(265.0),
            }]
        );
        state.push_raw_sample(RawAndroidSample {
            x_px: 155.0,
            y_px: 265.0,
            pressure: 0.0,
            distance: 0.0,
            pointer_id: 4,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 120,
            ..RawAndroidSample::default()
        });
        let _ = state.drain_touch_transitions();

        // Zero-pressure pen WITHOUT hover distance (`distance == 0.0`) still acquires contact on DOWN.
        state.push_raw_sample(RawAndroidSample {
            x_px: 180.0,
            y_px: 280.0,
            pressure: 0.0,
            distance: 0.0,
            pointer_id: 4,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 140,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_contact());
        assert_eq!(state.pen_pointer_id(), Some(4));
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 4,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::Pen,
                x_px: Some(180.0),
                y_px: Some(280.0),
            }]
        );
    }

    #[test]
    fn mixed_batch_residual_move_button_actions_cancel_flag_and_reset_work_safely() {
        let mut state = AndroidMotionState::default();

        // Residual pressure on ACTION_MOVE without ACTION_DOWN must NEVER acquire contact.
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            pressure: 0.08,
            pointer_id: 9,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 10,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.pen_pointer_id(), None);
        assert!(!state.pen_in_contact());
        let samples = state.drain_samples();
        assert_eq!(samples[0].pressure, 0.0);

        // Hovering button press/release updates barrel state without acquiring contact or pressure.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 105.0,
            y_px: 105.0,
            pressure: 0.25,
            distance: 4.0,
            pointer_id: 9,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 20,
            ..RawAndroidSample::default()
        }));
        assert!(!state.pen_in_contact());
        assert!(state.pen_in_proximity());
        assert!(state.barrel_down());
        assert_eq!(state.drain_samples()[0].pressure, 0.0);

        // Non-pen ACTION_POINTER_UP with MOTION_FLAG_CANCELED emits Cancel transition.
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 300.0,
            pointer_id: 2,
            action: ACTION_POINTER_UP,
            tool_type: TOOL_TYPE_FINGER,
            flags: MOTION_FLAG_CANCELED,
            event_time_ms: 30,
            ..RawAndroidSample::default()
        });
        assert_eq!(
            state.drain_touch_transitions(),
            vec![AndroidTouchTransition {
                pointer_id: 2,
                phase: AndroidTouchPhase::Cancel,
                class: AndroidTouchClass::NonPen,
                x_px: Some(300.0),
                y_px: Some(300.0),
            }]
        );

        // reset_input_state clears proximity, buttons, and emits HoverExit.
        assert!(state.reset_input_state());
        assert!(!state.pen_in_proximity());
        assert!(!state.barrel_down());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);
        assert_eq!(
            state.drain_point_events().last(),
            Some(&AndroidStylusPointEvent::HoverExit)
        );
    }

    #[test]
    fn hover_proximity_expires_faster_on_multitouch_and_palm_lift_emits_cancel() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 1,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Single finger keeps hover alive below STALE_HOVER_PROXIMITY_MS (500ms).
        state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 300.0,
            pointer_id: 2,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 1,
            event_time_ms: 1200,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Multi-finger within POST_LIFT_PROXIMITY_GRACE_MS (150ms) preserves active hover.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 1,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 350.0,
            y_px: 300.0,
            pointer_id: 3,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 2,
            event_time_ms: 2000 + POST_LIFT_PROXIMITY_GRACE_MS,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        // Multi-finger past POST_LIFT_PROXIMITY_GRACE_MS expires stale hover immediately.
        state.push_raw_sample(RawAndroidSample {
            x_px: 360.0,
            y_px: 300.0,
            pointer_id: 3,
            action: ACTION_POINTER_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            pointer_count: 2,
            event_time_ms: 2000 + POST_LIFT_PROXIMITY_GRACE_MS + 1,
            ..RawAndroidSample::default()
        });
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Touch);

        // TOOL_TYPE_PALM on ACTION_UP / ACTION_POINTER_UP maps to AndroidTouchPhase::Cancel.
        let _ = state.drain_touch_transitions();
        state.push_raw_sample(RawAndroidSample {
            x_px: 400.0,
            y_px: 400.0,
            pointer_id: 8,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_PALM,
            event_time_ms: 2500,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 410.0,
            y_px: 410.0,
            pointer_id: 9,
            action: ACTION_POINTER_UP,
            tool_type: TOOL_TYPE_PALM,
            event_time_ms: 2505,
            ..RawAndroidSample::default()
        });
        assert_eq!(
            state.drain_touch_transitions(),
            vec![
                AndroidTouchTransition {
                    pointer_id: 8,
                    phase: AndroidTouchPhase::Cancel,
                    class: AndroidTouchClass::NonPen,
                    x_px: Some(400.0),
                    y_px: Some(400.0),
                },
                AndroidTouchTransition {
                    pointer_id: 9,
                    phase: AndroidTouchPhase::Cancel,
                    class: AndroidTouchClass::NonPen,
                    x_px: Some(410.0),
                    y_px: Some(410.0),
                },
            ]
        );
    }

    #[test]
    fn expire_post_lift_if_elapsed_expires_stale_hover_too() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 140.0,
            distance: 6.0,
            pointer_id: 0,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        assert!(state.pen_in_proximity());

        state.expire_post_lift_if_elapsed(STALE_HOVER_PROXIMITY_MS);
        assert!(state.pen_in_proximity());

        state.expire_post_lift_if_elapsed(STALE_HOVER_PROXIMITY_MS + 1);
        assert!(!state.pen_in_proximity());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Unknown);

        // Contact state must not expire via hover/post-lift wall timeout.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 140.0,
            pressure: 0.5,
            pointer_id: 0,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        state.expire_post_lift_if_elapsed(STALE_HOVER_PROXIMITY_MS + 1000);
        assert!(state.pen_in_contact());
        assert!(state.pen_in_proximity());
    }

    #[test]
    fn motion_secondary_and_tertiary_buttons_map_for_stylus_not_mouse() {
        let mut state = AndroidMotionState::default();

        // Stylus reporting BUTTON_SECONDARY / BUTTON_TERTIARY maps to barrel / secondary barrel.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 80.0,
            y_px: 90.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_SECONDARY,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        }));
        assert!(state.barrel_down());
        assert!(!state.secondary_barrel_down());
        assert_eq!(state.take_barrel_press_count(), 1);

        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 82.0,
            y_px: 92.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_TERTIARY,
            event_time_ms: 120,
            ..RawAndroidSample::default()
        }));
        assert!(!state.barrel_down());
        assert!(state.secondary_barrel_down());
        assert_eq!(state.take_secondary_barrel_press_count(), 1);

        // Clearing stylus buttons on hover move releases both.
        state.push_raw_sample(RawAndroidSample {
            x_px: 82.0,
            y_px: 92.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 140,
            ..RawAndroidSample::default()
        });
        assert!(!state.barrel_down());
        assert!(!state.secondary_barrel_down());
        let _ = state.drain_samples();

        // Bluetooth mouse right/middle clicks must NEVER activate stylus barrel buttons.
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 200.0,
            y_px: 200.0,
            pointer_id: 5,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_MOUSE,
            button_state: BUTTON_SECONDARY | BUTTON_TERTIARY,
            action_button: BUTTON_SECONDARY,
            event_time_ms: 140 + STALE_HOVER_PROXIMITY_MS + 10,
            ..RawAndroidSample::default()
        }));
        assert!(!state.barrel_down());
        assert!(!state.secondary_barrel_down());
        assert_eq!(state.take_barrel_press_count(), 0);
        assert_eq!(state.take_secondary_barrel_press_count(), 0);
        assert!(state.drain_samples().is_empty());
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Mouse);
    }

    #[test]
    fn motion_action_button_press_and_release_work_even_when_button_state_is_zero() {
        let mut state = AndroidMotionState::default();

        // Explicit stylus button bit on TOOL_TYPE_UNKNOWN promotes to stylus and latches press.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            distance: 3.0,
            pointer_id: 4,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_UNKNOWN,
            button_state: 0,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        }));
        assert!(state.barrel_down());
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.pointer_device_kind(), AndroidPointerKind::Pen);

        // Subsequent hover/move events with button_state == 0 keep the latched button active.
        state.push_raw_sample(RawAndroidSample {
            x_px: 105.0,
            y_px: 125.0,
            distance: 3.0,
            pointer_id: 4,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 110,
            ..RawAndroidSample::default()
        });
        assert!(state.barrel_down());
        assert!(state.drain_samples().last().is_some_and(|s| s.barrel));

        // ACTION_BUTTON_RELEASE clears the latched action_button bit cleanly.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 105.0,
            y_px: 125.0,
            distance: 3.0,
            pointer_id: 4,
            action: ACTION_BUTTON_RELEASE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 150,
            ..RawAndroidSample::default()
        }));
        assert!(!state.barrel_down());
        assert!(state.drain_samples().last().is_some_and(|s| !s.barrel));

        // Same check for secondary button when button_state lags behind action_button on release.
        state.push_raw_sample(RawAndroidSample {
            x_px: 110.0,
            y_px: 130.0,
            distance: 2.0,
            pointer_id: 4,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            action_button: BUTTON_STYLUS_SECONDARY,
            event_time_ms: 200,
            ..RawAndroidSample::default()
        });
        assert!(state.secondary_barrel_down());
        state.push_raw_sample(RawAndroidSample {
            x_px: 110.0,
            y_px: 130.0,
            distance: 2.0,
            pointer_id: 4,
            action: ACTION_BUTTON_RELEASE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_SECONDARY,
            action_button: BUTTON_STYLUS_SECONDARY,
            event_time_ms: 240,
            ..RawAndroidSample::default()
        });
        assert!(!state.secondary_barrel_down());

        // TOOL_TYPE_FINGER must never be promoted even if a hostile event carries stylus bits.
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 300.0,
            y_px: 300.0,
            pointer_id: 9,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_FINGER,
            button_state: BUTTON_STYLUS_PRIMARY | BUTTON_STYLUS_SECONDARY,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 300,
            ..RawAndroidSample::default()
        }));
        assert!(!state.barrel_down());
        assert!(!state.secondary_barrel_down());
        assert_eq!(state.take_barrel_press_count(), 0);
    }

    #[test]
    fn classify_stylus_key_event_maps_keycodes_scan_codes_and_sources() {
        // Standard Android 14+ stylus button keycodes and raw evdev scanCodes.
        assert_eq!(
            classify_stylus_key_event(KEYCODE_STYLUS_BUTTON_PRIMARY, 0, false),
            Some(AndroidStylusKeyTarget::Primary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_STYLUS_BUTTON_SECONDARY, 0, false),
            Some(AndroidStylusKeyTarget::Secondary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_STYLUS_BUTTON_TERTIARY, 0, false),
            Some(AndroidStylusKeyTarget::Secondary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_STYLUS_BUTTON_TAIL, 0, false),
            Some(AndroidStylusKeyTarget::TailEraser)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_UNKNOWN, SCAN_BTN_STYLUS, false),
            Some(AndroidStylusKeyTarget::Primary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_UNKNOWN, SCAN_BTN_STYLUS2, false),
            Some(AndroidStylusKeyTarget::Secondary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_UNKNOWN, SCAN_BTN_STYLUS3, false),
            Some(AndroidStylusKeyTarget::Secondary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_UNKNOWN, SCAN_BTN_TOOL_RUBBER, false),
            Some(AndroidStylusKeyTarget::TailEraser)
        );

        // Fallback keys require from_stylus_source == true so physical keyboards are untouched.
        assert_eq!(
            classify_stylus_key_event(KEYCODE_PAGE_UP, 0, true),
            Some(AndroidStylusKeyTarget::Primary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_PAGE_DOWN, 0, true),
            Some(AndroidStylusKeyTarget::Secondary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_F20, 0, true),
            Some(AndroidStylusKeyTarget::Primary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_F19, 0, true),
            Some(AndroidStylusKeyTarget::Secondary)
        );
        assert_eq!(classify_stylus_key_event(KEYCODE_PAGE_UP, 0, false), None);
        assert_eq!(classify_stylus_key_event(KEYCODE_PAGE_DOWN, 0, false), None);
        assert_eq!(classify_stylus_key_event(KEYCODE_F20, 0, false), None);
        assert_eq!(classify_stylus_key_event(KEYCODE_F19, 0, false), None);
    }

    #[test]
    fn key_events_handle_android14_stylus_buttons_scan_codes_and_deduplicate_with_motion() {
        let mut state = AndroidMotionState::default();

        // Press primary key, repeat is handled without repaint, dual MotionEvent does not double count.
        let down = RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 1000,
            event_time_ms: 1000,
            ..RawAndroidKeyEvent::default()
        };
        assert_eq!(
            state.push_key_event(down),
            AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: true,
            }
        );
        assert!(state.barrel_down());
        assert_eq!(state.take_barrel_press_count(), 1);

        let repeat = RawAndroidKeyEvent {
            repeat_count: 1,
            event_time_ms: 1200,
            ..down
        };
        assert_eq!(
            state.push_key_event(repeat),
            AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: false,
            }
        );
        assert_eq!(state.take_barrel_press_count(), 0);

        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            distance: 3.0,
            pointer_id: 1,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1002,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.take_barrel_press_count(), 0);

        // MotionEvent with button_state == 0 and ACTION_HOVER_EXIT must NOT wipe a held Bluetooth key.
        state.push_raw_sample(RawAndroidSample {
            x_px: 110.0,
            y_px: 110.0,
            distance: 3.0,
            pointer_id: 1,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 1010,
            ..RawAndroidSample::default()
        });
        assert!(state.barrel_down());
        state.push_raw_sample(RawAndroidSample {
            x_px: 110.0,
            y_px: 110.0,
            distance: 0.0,
            pointer_id: 1,
            action: ACTION_HOVER_EXIT,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 1020,
            ..RawAndroidSample::default()
        });
        assert!(state.barrel_down());

        // Tail eraser key overrides pen_end and resets cleanly on reset_input_state with synced sample.
        assert_eq!(
            state.push_key_event(RawAndroidKeyEvent {
                key_code: KEYCODE_STYLUS_BUTTON_TAIL,
                action: KEY_ACTION_DOWN,
                down_time_ms: 1030,
                event_time_ms: 1030,
                ..RawAndroidKeyEvent::default()
            }),
            AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: true,
            }
        );
        assert_eq!(state.pen_end(), Some(true));
        let _ = state.drain_samples();

        assert!(state.reset_input_state());
        assert!(!state.barrel_down());
        assert!(!state.secondary_barrel_down());
        assert_eq!(state.pen_end(), None);
        assert!(
            state
                .drain_samples()
                .last()
                .is_some_and(|s| !s.barrel && !s.barrel_secondary && !s.eraser)
        );
    }

    #[test]
    fn synthetic_key_pulse_and_oem_double_tap_emit_tap_gestures_without_false_positives() {
        let mut state = AndroidMotionState::default();

        // OEM discrete double-tap (718) emits 1 press + 1 tap gesture and debounces duplicates within 120ms.
        let tap_718 = |t| RawAndroidKeyEvent {
            key_code: KEYCODE_OEM_STYLUS_DOUBLE_TAP,
            action: KEY_ACTION_DOWN,
            down_time_ms: t,
            event_time_ms: t,
            ..RawAndroidKeyEvent::default()
        };
        assert_eq!(
            state.push_key_event(tap_718(1000)),
            AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: true,
            }
        );
        assert!(!state.barrel_down());
        assert_eq!(
            state.push_key_event(tap_718(1000 + OEM_DOUBLE_TAP_DEBOUNCE_MS)),
            AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: false,
            }
        );
        assert_eq!(
            state.push_key_event(RawAndroidKeyEvent {
                action: KEY_ACTION_UP,
                event_time_ms: 1010,
                ..tap_718(1000)
            }),
            AndroidKeyDispatchResult {
                handled: true,
                needs_repaint: false,
            }
        );
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);

        // Next tap after debounce window emits again.
        assert!(
            state
                .push_key_event(tap_718(1000 + OEM_DOUBLE_TAP_DEBOUNCE_MS + 1))
                .needs_repaint
        );
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);

        // 0..=25ms no-contact KeyEvent DOWN+UP pulse emits a tap gesture.
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 2000,
            event_time_ms: 2000,
            ..RawAndroidKeyEvent::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_UP,
            down_time_ms: 2000,
            event_time_ms: 2000 + SYNTHETIC_KEY_PULSE_MAX_MS,
            ..RawAndroidKeyEvent::default()
        });
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);

        // Hold longer than SYNTHETIC_KEY_PULSE_MAX_MS does NOT emit a tap gesture.
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 3000,
            event_time_ms: 3000,
            ..RawAndroidKeyEvent::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_UP,
            down_time_ms: 3000,
            event_time_ms: 3000 + SYNTHETIC_KEY_PULSE_MAX_MS + 1,
            ..RawAndroidKeyEvent::default()
        });
        assert_eq!(state.take_barrel_tap_gesture_count(), 0);

        // Brief press with screen contact during the hold does NOT emit a tap gesture.
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_SECONDARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 4000,
            event_time_ms: 4000,
            ..RawAndroidKeyEvent::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 50.0,
            y_px: 50.0,
            pressure: 0.4,
            pointer_id: 1,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            event_time_ms: 4004,
            ..RawAndroidSample::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_SECONDARY,
            action: KEY_ACTION_UP,
            down_time_ms: 4000,
            event_time_ms: 4010,
            ..RawAndroidKeyEvent::default()
        });
        assert_eq!(state.take_secondary_barrel_tap_gesture_count(), 0);

        // Hostile backward / negative timestamps never panic or emit spurious taps.
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: -5,
            event_time_ms: 5000,
            ..RawAndroidKeyEvent::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_UP,
            down_time_ms: 5000,
            event_time_ms: 4990,
            ..RawAndroidKeyEvent::default()
        });
        assert_eq!(state.take_barrel_tap_gesture_count(), 0);
        assert!(state.push_key_event(tap_718(-10)).handled);
    }

    #[test]
    fn eraser_end_clears_on_hover_exit_and_pushes_synced_sample_on_timeout() {
        let mut state = AndroidMotionState::default();
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 140.0,
            distance: 4.0,
            pointer_id: 3,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_ERASER,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.pen_end(), Some(true));
        let _ = state.drain_samples();

        // ACTION_HOVER_EXIT with TOOL_TYPE_ERASER clears pen_end to Some(false) and emits cleared sample.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 140.0,
            distance: 0.0,
            pointer_id: 3,
            action: ACTION_HOVER_EXIT,
            tool_type: TOOL_TYPE_ERASER,
            event_time_ms: 1020,
            ..RawAndroidSample::default()
        }));
        assert_eq!(state.pen_end(), Some(false));
        assert!(state.drain_samples().last().is_some_and(|s| !s.eraser));

        // Stale hover timeout clears eraser/barrel and pushes a synced cleared sample.
        state.push_raw_sample(RawAndroidSample {
            x_px: 120.0,
            y_px: 140.0,
            distance: 4.0,
            pointer_id: 3,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_ERASER,
            button_state: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        assert!(state.barrel_down());
        assert_eq!(state.pen_end(), Some(true));
        let _ = state.drain_samples();

        state.expire_post_lift_if_elapsed(STALE_HOVER_PROXIMITY_MS + 1);
        assert!(!state.barrel_down());
        assert_eq!(state.pen_end(), Some(false));
        assert!(
            state
                .drain_samples()
                .last()
                .is_some_and(|s| !s.barrel && !s.barrel_secondary && !s.eraser)
        );
    }

    #[test]
    fn stylus_device_name_matcher_avoids_false_positives() {
        assert!(is_stylus_device_name("honor,ts_pen"));
        assert!(is_stylus_device_name("HONOR Magic-Pencil 4s"));
        assert!(is_stylus_device_name("Smart Pen"));
        assert!(is_stylus_device_name("S-Pen"));
        assert!(is_stylus_device_name("Stylus Digitizer"));
        assert!(is_stylus_device_name("M-Pen Pro"));
        assert!(!is_stylus_device_name("Open Keyboard"));
        assert!(!is_stylus_device_name("Bluetooth Keyboard"));
        assert!(!is_stylus_device_name("Independent Mouse"));
        assert!(is_strong_stylus_device_name("honor,ts_pen"));
        assert!(is_strong_stylus_device_name("HONOR Magic-Pencil 4s"));
        assert!(!is_strong_stylus_device_name("Smart Pen"));
    }

    #[test]
    fn push_tap_gesture_broadcast_debounces_duplicates_and_dual_streams() {
        let mut state = AndroidMotionState::default();

        // Broadcast emits 1 press + 1 tap gesture and debounces duplicate broadcast and 718 key.
        assert!(state.push_tap_gesture(true, 1000));
        assert!(!state.push_tap_gesture(true, 1050));
        assert!(
            !state
                .push_key_event(RawAndroidKeyEvent {
                    key_code: KEYCODE_OEM_STYLUS_DOUBLE_TAP,
                    action: KEY_ACTION_DOWN,
                    down_time_ms: 1080,
                    event_time_ms: 1080,
                    ..RawAndroidKeyEvent::default()
                })
                .needs_repaint
        );

        // Dual broadcast -> synthetic KeyEvent pulse within debounce suppresses both press & tap.
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 1090,
            event_time_ms: 1090,
            ..RawAndroidKeyEvent::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_UP,
            down_time_ms: 1090,
            event_time_ms: 1105,
            ..RawAndroidKeyEvent::default()
        });
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);

        // Next broadcast after debounce window succeeds.
        assert!(state.push_tap_gesture(true, 1000 + OEM_DOUBLE_TAP_DEBOUNCE_MS + 1));
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);

        // Reverse order: synthetic KeyEvent pulse first, broadcast second within debounce.
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 2000,
            event_time_ms: 2000,
            ..RawAndroidKeyEvent::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_UP,
            down_time_ms: 2000,
            event_time_ms: 2020,
            ..RawAndroidKeyEvent::default()
        });
        assert!(!state.push_tap_gesture(true, 2040));
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);

        // Secondary broadcast works independently.
        assert!(state.push_tap_gesture(false, 2040));
        assert_eq!(state.take_secondary_barrel_press_count(), 1);
        assert_eq!(state.take_secondary_barrel_tap_gesture_count(), 1);
    }

    #[test]
    fn motion_button_pulse_emits_tap_only_for_short_hover_clicks() {
        let mut state = AndroidMotionState::default();

        // Short ACTION_BUTTON_PRESS -> ACTION_BUTTON_RELEASE emits 1 press + 1 tap and wakes UI.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        }));
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_BUTTON_RELEASE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1000 + SYNTHETIC_KEY_PULSE_MAX_MS,
            ..RawAndroidSample::default()
        }));
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);

        // Hold longer than SYNTHETIC_KEY_PULSE_MAX_MS emits press only (preserves EraserHold).
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 2000,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_BUTTON_RELEASE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 2000 + SYNTHETIC_KEY_PULSE_MAX_MS + 1,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_tap_gesture_count(), 0);

        // Short press with screen contact emits 0 tap gestures.
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            pressure: 0.4,
            pointer_id: 2,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 3000,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            pressure: 0.4,
            pointer_id: 2,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 3010,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            pressure: 0.0,
            pointer_id: 2,
            action: ACTION_UP,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 3020,
            ..RawAndroidSample::default()
        });
        assert_eq!(state.take_barrel_press_count(), 1);
        assert_eq!(state.take_barrel_tap_gesture_count(), 0);

        // Release via ACTION_HOVER_EXIT or ACTION_CANCEL never emits a tap gesture.
        for (idx, release_action) in [ACTION_HOVER_EXIT, ACTION_CANCEL].into_iter().enumerate() {
            let base = 4000 + (idx as i64) * 500;
            state.push_raw_sample(RawAndroidSample {
                x_px: 100.0,
                y_px: 120.0,
                distance: 4.0,
                pointer_id: 2,
                action: ACTION_BUTTON_PRESS,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: BUTTON_STYLUS_PRIMARY,
                action_button: BUTTON_STYLUS_PRIMARY,
                event_time_ms: base,
                ..RawAndroidSample::default()
            });
            state.push_raw_sample(RawAndroidSample {
                x_px: 100.0,
                y_px: 120.0,
                distance: 0.0,
                pointer_id: 2,
                action: release_action,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: 0,
                event_time_ms: base + 10,
                ..RawAndroidSample::default()
            });
            assert_eq!(state.take_barrel_tap_gesture_count(), 0);
        }
    }

    #[test]
    fn dual_key_and_motion_streams_emit_one_press_and_one_tap_in_both_release_orders() {
        for key_releases_first in [true, false] {
            let mut state = AndroidMotionState::default();
            state.push_key_event(RawAndroidKeyEvent {
                key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
                action: KEY_ACTION_DOWN,
                down_time_ms: 1000,
                event_time_ms: 1000,
                ..RawAndroidKeyEvent::default()
            });
            state.push_raw_sample(RawAndroidSample {
                x_px: 100.0,
                y_px: 100.0,
                distance: 3.0,
                pointer_id: 1,
                action: ACTION_BUTTON_PRESS,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: BUTTON_STYLUS_PRIMARY,
                action_button: BUTTON_STYLUS_PRIMARY,
                event_time_ms: 1002,
                ..RawAndroidSample::default()
            });
            if key_releases_first {
                state.push_key_event(RawAndroidKeyEvent {
                    key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
                    action: KEY_ACTION_UP,
                    down_time_ms: 1000,
                    event_time_ms: 1020,
                    ..RawAndroidKeyEvent::default()
                });
                state.push_raw_sample(RawAndroidSample {
                    x_px: 100.0,
                    y_px: 100.0,
                    distance: 3.0,
                    pointer_id: 1,
                    action: ACTION_BUTTON_RELEASE,
                    tool_type: TOOL_TYPE_STYLUS,
                    button_state: 0,
                    action_button: BUTTON_STYLUS_PRIMARY,
                    event_time_ms: 1021,
                    ..RawAndroidSample::default()
                });
            } else {
                state.push_raw_sample(RawAndroidSample {
                    x_px: 100.0,
                    y_px: 100.0,
                    distance: 3.0,
                    pointer_id: 1,
                    action: ACTION_BUTTON_RELEASE,
                    tool_type: TOOL_TYPE_STYLUS,
                    button_state: 0,
                    action_button: BUTTON_STYLUS_PRIMARY,
                    event_time_ms: 1020,
                    ..RawAndroidSample::default()
                });
                state.push_key_event(RawAndroidKeyEvent {
                    key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
                    action: KEY_ACTION_UP,
                    down_time_ms: 1000,
                    event_time_ms: 1021,
                    ..RawAndroidKeyEvent::default()
                });
            }
            assert_eq!(state.take_barrel_press_count(), 1);
            assert_eq!(state.take_barrel_tap_gesture_count(), 1);
        }
    }

    #[test]
    fn rapid_intentional_clicks_without_explicit_oem_tap_count_every_press() {
        let mut state = AndroidMotionState::default();
        // Click 1: 40ms hold at 1000..=1040
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 1000,
            event_time_ms: 1000,
            ..RawAndroidKeyEvent::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_UP,
            down_time_ms: 1000,
            event_time_ms: 1040,
            ..RawAndroidKeyEvent::default()
        });
        // Click 2: 40ms hold at 1090..=1130 (only 50ms gap)
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_DOWN,
            down_time_ms: 1090,
            event_time_ms: 1090,
            ..RawAndroidKeyEvent::default()
        });
        state.push_key_event(RawAndroidKeyEvent {
            key_code: KEYCODE_STYLUS_BUTTON_PRIMARY,
            action: KEY_ACTION_UP,
            down_time_ms: 1090,
            event_time_ms: 1130,
            ..RawAndroidKeyEvent::default()
        });
        assert_eq!(state.take_barrel_press_count(), 2);
        assert_eq!(state.take_barrel_tap_gesture_count(), 1);
    }

    #[test]
    fn extended_vendor_and_bluetooth_stylus_keys_require_stylus_source_and_ignore_tool_codes() {
        // Raw OEM scan code 718 with KEYCODE_UNKNOWN maps unconditionally.
        assert_eq!(
            classify_stylus_key_event(KEYCODE_UNKNOWN, SCAN_OEM_STYLUS_DOUBLE_TAP, false),
            Some(AndroidStylusKeyTarget::PrimaryTapGesture)
        );

        // Extended keys map only when from_stylus_source == true.
        for (key, scan, expected) in [
            (
                KEYCODE_TV_SATELLITE_SERVICE,
                0,
                AndroidStylusKeyTarget::Primary,
            ),
            (KEYCODE_BUTTON_1, 0, AndroidStylusKeyTarget::Primary),
            (KEYCODE_BUTTON_2, 0, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_F13, 0, AndroidStylusKeyTarget::Primary),
            (KEYCODE_F14, 0, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_F15, 0, AndroidStylusKeyTarget::Primary),
            (KEYCODE_F16, 0, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_F17, 0, AndroidStylusKeyTarget::Primary),
            (KEYCODE_F24 + 10, 0, AndroidStylusKeyTarget::Primary),
            (
                KEYCODE_UNKNOWN,
                SCAN_BTN_SIDE,
                AndroidStylusKeyTarget::Primary,
            ),
            (
                KEYCODE_UNKNOWN,
                SCAN_BTN_EXTRA,
                AndroidStylusKeyTarget::Secondary,
            ),
            (KEYCODE_UNKNOWN, 599, AndroidStylusKeyTarget::Primary),
        ] {
            assert_eq!(classify_stylus_key_event(key, scan, true), Some(expected));
            assert_eq!(classify_stylus_key_event(key, scan, false), None);
        }

        // Non-button Linux evdev digitizer tool scan codes never trigger buttons.
        for tool_scan in [0x140, 0x145, 0x14a, 0x14d] {
            assert_eq!(
                classify_stylus_key_event(KEYCODE_UNKNOWN, tool_scan, true),
                None
            );
        }
    }

    #[test]
    fn split_channel_action_button_press_holds_across_zero_button_state_frames() {
        let mut state = AndroidMotionState::default();

        // Split-channel stylus sends ACTION_BUTTON_PRESS with both button_state and action_button set.
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 100.0,
            distance: 4.0,
            pointer_id: 1,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        }));
        assert!(state.barrel_down());
        assert_eq!(state.take_barrel_press_count(), 1);

        // Digitizer frames carrying button_state == 0 must NOT drop the hold before ACTION_BUTTON_RELEASE.
        for (action, pressure, distance, t) in [
            (ACTION_HOVER_MOVE, 0.0, 4.0, 1004),
            (ACTION_DOWN, 0.45, 0.0, 1012),
            (ACTION_MOVE, 0.55, 0.0, 1020),
            (ACTION_UP, 0.0, 0.0, 1028),
        ] {
            state.push_raw_sample(RawAndroidSample {
                x_px: 110.0,
                y_px: 120.0,
                pressure,
                distance,
                pointer_id: 1,
                action,
                tool_type: TOOL_TYPE_STYLUS,
                button_state: 0,
                event_time_ms: t,
                ..RawAndroidSample::default()
            });
            assert!(
                state.barrel_down(),
                "hold dropped on action={action} at t={t}"
            );
        }

        // ACTION_BUTTON_RELEASE ends the hold cleanly and emits no tap gesture (had contact).
        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 110.0,
            y_px: 120.0,
            distance: 4.0,
            pointer_id: 1,
            action: ACTION_BUTTON_RELEASE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1040,
            ..RawAndroidSample::default()
        }));
        assert!(!state.barrel_down());
        assert_eq!(state.take_barrel_tap_gesture_count(), 0);
    }

    #[test]
    fn integrated_digitizer_releases_when_motion_stream_button_state_clears() {
        let mut state = AndroidMotionState::default();

        state.push_raw_sample(RawAndroidSample {
            x_px: 80.0,
            y_px: 80.0,
            distance: 4.0,
            pointer_id: 3,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            action_button: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1000,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 82.0,
            y_px: 82.0,
            distance: 4.0,
            pointer_id: 3,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1008,
            ..RawAndroidSample::default()
        });
        state.push_raw_sample(RawAndroidSample {
            x_px: 85.0,
            y_px: 85.0,
            pressure: 0.4,
            distance: 0.0,
            pointer_id: 3,
            action: ACTION_DOWN,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_PRIMARY,
            event_time_ms: 1016,
            ..RawAndroidSample::default()
        });
        assert!(state.barrel_down());

        // Integrated digitizer clears button_state without sending ACTION_BUTTON_RELEASE.
        state.push_raw_sample(RawAndroidSample {
            x_px: 90.0,
            y_px: 90.0,
            pressure: 0.4,
            distance: 0.0,
            pointer_id: 3,
            action: ACTION_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 1024,
            ..RawAndroidSample::default()
        });
        assert!(!state.barrel_down());
    }

    #[test]
    fn back_and_forward_buttons_map_only_for_stylus_not_mouse() {
        let mut state = AndroidMotionState::default();

        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 60.0,
            y_px: 70.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_BACK,
            event_time_ms: 100,
            ..RawAndroidSample::default()
        }));
        assert!(state.barrel_down());
        assert!(!state.secondary_barrel_down());

        assert!(state.push_raw_sample(RawAndroidSample {
            x_px: 62.0,
            y_px: 72.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_FORWARD,
            event_time_ms: 120,
            ..RawAndroidSample::default()
        }));
        assert!(!state.barrel_down());
        assert!(state.secondary_barrel_down());

        state.push_raw_sample(RawAndroidSample {
            x_px: 62.0,
            y_px: 72.0,
            distance: 4.0,
            pointer_id: 2,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: 0,
            event_time_ms: 140,
            ..RawAndroidSample::default()
        });
        assert!(!state.barrel_down());
        assert!(!state.secondary_barrel_down());

        // Mouse Back/Forward must never promote to stylus or activate barrel buttons.
        assert!(!is_stylus_sample(&RawAndroidSample {
            tool_type: TOOL_TYPE_MOUSE,
            button_state: BUTTON_BACK | BUTTON_FORWARD,
            action_button: BUTTON_BACK,
            ..RawAndroidSample::default()
        }));
        assert!(!state.push_raw_sample(RawAndroidSample {
            x_px: 200.0,
            y_px: 200.0,
            pointer_id: 5,
            action: ACTION_BUTTON_PRESS,
            tool_type: TOOL_TYPE_MOUSE,
            button_state: BUTTON_BACK | BUTTON_FORWARD,
            action_button: BUTTON_BACK,
            event_time_ms: 140 + STALE_HOVER_PROXIMITY_MS + 10,
            ..RawAndroidSample::default()
        }));
        assert!(!state.barrel_down());
        assert!(!state.secondary_barrel_down());
    }

    #[test]
    fn remote_function_and_button_fallback_keys_require_stylus_source_and_skip_nav() {
        for (key, expected) in [
            (KEYCODE_CAMERA, AndroidStylusKeyTarget::Primary),
            (KEYCODE_MEDIA_PLAY_PAUSE, AndroidStylusKeyTarget::Primary),
            (KEYCODE_MEDIA_NEXT, AndroidStylusKeyTarget::Primary),
            (KEYCODE_MEDIA_PREVIOUS, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_BUTTON_A, AndroidStylusKeyTarget::Primary),
            (KEYCODE_BUTTON_B, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_BUTTON_C, AndroidStylusKeyTarget::Primary),
            (KEYCODE_BUTTON_X, AndroidStylusKeyTarget::Primary),
            (KEYCODE_BUTTON_Y, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_BUTTON_Z, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_FORWARD, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_F1, AndroidStylusKeyTarget::Primary),
            (KEYCODE_F2, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_F11, AndroidStylusKeyTarget::Primary),
            (KEYCODE_F12, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_PROG_RED, AndroidStylusKeyTarget::Primary),
            (KEYCODE_PROG_GREEN, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_PROG_YELLOW, AndroidStylusKeyTarget::Primary),
            (KEYCODE_PROG_BLUE, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_BUTTON_1, AndroidStylusKeyTarget::Primary),
            (KEYCODE_BUTTON_2, AndroidStylusKeyTarget::Secondary),
            (190, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_BUTTON_16, AndroidStylusKeyTarget::Secondary),
            (KEYCODE_ASSIST, AndroidStylusKeyTarget::Primary),
        ] {
            assert_eq!(classify_stylus_key_event(key, 0, true), Some(expected));
            assert_eq!(classify_stylus_key_event(key, 0, false), None);
        }

        // Navigation, volume, power, editing, DPAD, and alphanumeric keys stay unmapped even on stylus source.
        for ignored in [
            4,  // BACK
            3,  // HOME
            24, // VOLUME_UP
            25, // VOLUME_DOWN
            26, // POWER
            66, // ENTER
            67, // DEL
            19, // DPAD_UP
            22, // DPAD_RIGHT
            29, // A
            54, // Z
            7,  // 0
        ] {
            assert_eq!(classify_stylus_key_event(ignored, 0, true), None);
        }

        // Expanded strong stylus device names match while non-stylus names stay rejected.
        for name in [
            "MagicPen",
            "honor-pen-bt",
            "hn_pen",
            "hw_pen",
            "BLE_PEN",
            "bt_pen",
            "Smart-Pen",
            "ActivePen 2",
        ] {
            assert!(
                is_strong_stylus_device_name(name),
                "expected match for {name}"
            );
        }
        for name in ["Bluetooth Keyboard", "Independent Mouse", "OpenPad Touch"] {
            assert!(
                !is_strong_stylus_device_name(name),
                "unexpected match for {name}"
            );
        }
    }

    struct TempDirGuard(std::path::PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn android_import_size_limit_distinguishes_packages_from_regular_files() {
        assert_eq!(
            android_import_size_limit("backup.pcraftpkg", b""),
            MAX_ANDROID_PACKAGE_IMPORT_BYTES
        );
        assert_eq!(
            android_import_size_limit("OLD.NCRAFTPKG", b""),
            MAX_ANDROID_PACKAGE_IMPORT_BYTES
        );
        assert_eq!(
            android_import_size_limit("document", b"PCPK\x01\x00\x00\x00"),
            MAX_ANDROID_PACKAGE_IMPORT_BYTES
        );
        assert_eq!(
            android_import_size_limit("document", b"NCPK\x01\x00\x00\x00"),
            MAX_ANDROID_PACKAGE_IMPORT_BYTES
        );
        assert_eq!(
            android_import_size_limit("notes.pdf", b"%PDF-1.7"),
            MAX_ANDROID_IMPORT_BYTES
        );
        assert_eq!(
            android_import_size_limit("notes.pcraft", b"PCFT\x02\x00\x00\x00"),
            MAX_ANDROID_IMPORT_BYTES
        );
    }

    #[test]
    fn read_staged_import_file_reads_bytes_rejects_empty_and_cleans_up() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = TempDirGuard(std::env::temp_dir().join(format!(
            "papercraft_android_stage_import_{}_{}",
            std::process::id(),
            nanos
        )));
        std::fs::create_dir_all(&dir.0).unwrap();

        let valid_path = dir.0.join("valid.bin");
        let payload = b"PCPK\x01\x00\x00\x00hello-world";
        std::fs::write(&valid_path, payload).unwrap();
        let bytes = read_staged_import_file(&valid_path, "document").unwrap();
        assert_eq!(bytes, payload);
        assert!(!valid_path.exists(), "staged file must be deleted on ok");

        let empty_path = dir.0.join("empty.bin");
        std::fs::write(&empty_path, b"").unwrap();
        let err = read_staged_import_file(&empty_path, "backup.pcraftpkg").unwrap_err();
        assert!(err.contains("empty"), "{err}");
        assert!(!empty_path.exists(), "staged file must be deleted on error");

        let missing_path = dir.0.join("missing.bin");
        assert!(read_staged_import_file(&missing_path, "notes.pdf").is_err());
    }

    #[test]
    fn secondary_stylus_button_suppresses_legacy_button_secondary_collision_and_classifies_touchpad()
     {
        let mut st = AndroidMotionState::default();

        // Android OEM ROM reports BUTTON_STYLUS_SECONDARY | BUTTON_SECONDARY on Side Button 2.
        st.push_raw_sample(RawAndroidSample {
            x_px: 100.0,
            y_px: 120.0,
            pressure: 0.0,
            pointer_id: 3,
            action: ACTION_HOVER_MOVE,
            tool_type: TOOL_TYPE_STYLUS,
            button_state: BUTTON_STYLUS_SECONDARY | BUTTON_SECONDARY,
            action_button: BUTTON_STYLUS_SECONDARY,
            event_time_ms: 100,
            ..Default::default()
        });
        assert!(!st.barrel_down());
        assert!(st.secondary_barrel_down());
        assert_eq!(st.priority_button(), Some(StylusButtonId::SecondaryBarrel));
        assert_eq!(st.take_barrel_press_count(), 0);
        assert_eq!(st.take_secondary_barrel_press_count(), 1);

        // Unconditional evdev scan code BTN_STYLUS2 works even if OEM keymap hides stylus source.
        assert_eq!(
            classify_stylus_key_event(KEYCODE_F1, SCAN_BTN_STYLUS2, false),
            Some(AndroidStylusKeyTarget::Secondary)
        );
        assert_eq!(
            classify_stylus_key_event(KEYCODE_F2, SCAN_BTN_STYLUS, false),
            Some(AndroidStylusKeyTarget::Primary)
        );

        // Touchpad and trackpoint flag bits classify cleanly.
        assert_eq!(
            classify_pointer_kind_with_flags(TOOL_TYPE_FINGER, MOTION_FLAG_SOURCE_TOUCHPAD),
            AndroidPointerKind::Touchpad
        );
        assert_eq!(
            classify_pointer_kind_with_flags(TOOL_TYPE_MOUSE, MOTION_FLAG_SOURCE_TRACKPOINT),
            AndroidPointerKind::Trackpoint
        );
    }

    #[test]
    fn zero_pressure_android_contact_engages_contingency_fallback_after_streak() {
        let mut st = AndroidMotionState::default();
        for i in 0..3 {
            st.push_raw_sample(RawAndroidSample {
                x_px: 50.0 + i as f32 * 4.0,
                y_px: 80.0,
                pressure: 0.0,
                distance: 0.0,
                pointer_id: 5,
                action: if i == 0 { ACTION_DOWN } else { ACTION_MOVE },
                tool_type: TOOL_TYPE_STYLUS,
                event_time_ms: 100 + i * 16,
                ..Default::default()
            });
        }
        let samples = st.drain_samples();
        assert_eq!(samples.len(), 3);
        assert!(samples[0].pressure > 0.0);
        assert_eq!(
            samples[2].pressure,
            crate::input::FALLBACK_CONTINGENCY_PRESSURE
        );
        assert!(st.take_had_contact_in_frame());
    }

    #[test]
    fn parse_saf_entries_tsv_and_stamp_match_android_kotlin_format() {
        let raw = concat!(
            "0\t48210\t1730000000123\tnb_1730000000_0001.pcraft\n",
            "0\t1024\t1730000000456\tstudio_prefs.json\n",
            "1\t0\t1730000000789\ttrash\n",
            "0\t910\t-5\tMy Notes (1).pcraft\n",
            // Malformed legacy swapped columns (`<name>\t<size>\t<mod>\t<is_dir>\t0`) must be rejected.
            "nb_bad.pcraft\t512\t1730000000000\t0\t0\n",
            // Path traversal names must be rejected.
            "0\t10\t100\t../escape.pcraft\n",
            "0\t10\t100\tsub\\escape.pcraft\n",
        );
        let entries = parse_saf_entries_tsv(raw);
        assert_eq!(
            entries,
            vec![
                AndroidSafEntry {
                    name: "nb_1730000000_0001.pcraft".to_string(),
                    size: 48_210,
                    modified_ms: 1_730_000_000_123,
                    is_dir: false,
                },
                AndroidSafEntry {
                    name: "studio_prefs.json".to_string(),
                    size: 1_024,
                    modified_ms: 1_730_000_000_456,
                    is_dir: false,
                },
                AndroidSafEntry {
                    name: "trash".to_string(),
                    size: 0,
                    modified_ms: 1_730_000_000_789,
                    is_dir: true,
                },
                AndroidSafEntry {
                    name: "My Notes (1).pcraft".to_string(),
                    size: 910,
                    modified_ms: 0,
                    is_dir: false,
                },
            ]
        );
        assert_eq!(
            parse_saf_stamp_tsv("48210\t1730000000123"),
            Some((48_210, 1_730_000_000_123))
        );
        assert_eq!(parse_saf_stamp_tsv("42\t-10"), Some((42, 0)));
        assert_eq!(parse_saf_stamp_tsv("invalid"), None);
    }

    #[test]
    fn parse_saf_entries_tsv_rejects_hostile_and_misaligned_rows() {
        let raw = concat!(
            "\n",
            "f\t128\t1730000000000\tCaderno Português.pcraft\r\n",
            "D\t0\t1730000000000\ttrash\r\n",
            // Missing columns.
            "0\t128\t1730000000000\n",
            // Whitespace-only filename.
            "0\t128\t1730000000000\t   \n",
            // Embedded tab in filename (such as a 5-column payload misaligned into 4 columns).
            "0\t128\t1730000000000\t0\t0\n",
            // Unknown kind token.
            "X\t128\t1730000000000\tnb_unknown_kind.pcraft\n",
            // Non-numeric size/timestamp still parses name safely when kind is valid.
            "0\tnotanumber\tbadts\tnb_fallback_meta.pcraft\n",
        );
        let entries = parse_saf_entries_tsv(raw);
        assert_eq!(
            entries,
            vec![
                AndroidSafEntry {
                    name: "Caderno Português.pcraft".to_string(),
                    size: 128,
                    modified_ms: 1_730_000_000_000,
                    is_dir: false,
                },
                AndroidSafEntry {
                    name: "trash".to_string(),
                    size: 0,
                    modified_ms: 1_730_000_000_000,
                    is_dir: true,
                },
                AndroidSafEntry {
                    name: "nb_fallback_meta.pcraft".to_string(),
                    size: 0,
                    modified_ms: 0,
                    is_dir: false,
                },
            ]
        );
    }
}

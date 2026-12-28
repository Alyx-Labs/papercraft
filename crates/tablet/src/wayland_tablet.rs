//! Pure Linux Wayland `zwp_tablet_v2` protocol state machine (cross-platform unit tested).
//!
//! Normalizes tablet tool discovery, proximity, surface ownership, pressure/tilt/rotation,
//! barrel buttons, inverted eraser tools, and per-frame event commits without depending on
//! `wayland-client` or any `unsafe` code.

use std::collections::VecDeque;

use crate::input::{ButtonSignal, PressureNormalizer, StylusButtonId};
use crate::{ConnectedPenDevice, PenDeviceKind, Sample};

pub const MAX_QUEUED_SAMPLES: usize = 2048;
pub const MAX_QUEUED_EVENTS: usize = 2048;
pub const MAX_TRACKED_TABLETS: usize = 32;
pub const MAX_TRACKED_TOOLS: usize = 32;
pub const MIN_CONTACT_PRESSURE: f32 = crate::input::MIN_NATIVE_CONTACT_PRESSURE;

const MAX_DEVICE_NAME_CHARS: usize = 96;
const PRESSURE_MAX_RAW: f32 = 65535.0;

// Linux evdev button codes from <linux/input-event-codes.h>.
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;
pub const BTN_SIDE: u32 = 0x113;
pub const BTN_EXTRA: u32 = 0x114;
pub const BTN_TOOL_RUBBER: u32 = 0x141;
pub const BTN_STYLUS3: u32 = 0x149;
pub const BTN_STYLUS: u32 = 0x14b;
pub const BTN_STYLUS2: u32 = 0x14c;

/// Physical tool type defined by `zwp_tablet_tool_v2::type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WaylandToolType {
    Pen,
    Eraser,
    Brush,
    Pencil,
    Airbrush,
    Finger,
    Mouse,
    Lens,
    Unknown(u32),
}

impl WaylandToolType {
    #[must_use]
    pub fn from_raw(raw: u32) -> Self {
        match raw {
            0x140 => Self::Pen,
            0x141 => Self::Eraser,
            0x142 => Self::Brush,
            0x143 => Self::Pencil,
            0x144 => Self::Airbrush,
            0x145 => Self::Finger,
            0x146 => Self::Mouse,
            0x147 => Self::Lens,
            other => Self::Unknown(other),
        }
    }

    #[must_use]
    pub fn is_stylus(self) -> bool {
        matches!(
            self,
            Self::Pen | Self::Eraser | Self::Brush | Self::Pencil | Self::Airbrush
        )
    }

    #[must_use]
    pub fn is_eraser(self) -> bool {
        self == Self::Eraser
    }
}

/// Bus type defined by `zwp_tablet_v2::bustype` (protocol v2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WaylandBusType {
    Usb,
    Bluetooth,
    Virtual,
    Serial,
    I2c,
    Unknown(u32),
}

impl WaylandBusType {
    #[must_use]
    pub fn from_raw(raw: u32) -> Self {
        match raw {
            3 => Self::Usb,
            5 => Self::Bluetooth,
            6 => Self::Virtual,
            17 => Self::Serial,
            24 => Self::I2c,
            other => Self::Unknown(other),
        }
    }

    #[must_use]
    pub fn to_device_kind(self) -> PenDeviceKind {
        match self {
            Self::Usb | Self::Bluetooth => PenDeviceKind::External,
            Self::Virtual | Self::Serial | Self::I2c | Self::Unknown(_) => {
                PenDeviceKind::Integrated
            }
        }
    }
}

/// Active pointer class inferred from the Wayland tablet backend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WaylandPointerKind {
    #[default]
    Unknown,
    Mouse,
    Pen,
    Touch,
    Touchpad,
    Trackpoint,
}

/// Logical surface-local stylus event emitted on `zwp_tablet_tool_v2::frame`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaylandPenEvent {
    HoverMove { x: f32, y: f32 },
    Down { x: f32, y: f32 },
    Move { x: f32, y: f32 },
    Up { x: f32, y: f32 },
    Cancel { x: f32, y: f32 },
    HoverExit,
}

/// Cursor icon shape mirrored onto the active `zwp_tablet_tool_v2`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WaylandCursorShape {
    None,
    #[default]
    Default,
    Pointer,
    Text,
    Crosshair,
    Grab,
    Grabbing,
    Move,
    EwResize,
    NsResize,
    NwseResize,
    NeswResize,
    NotAllowed,
}

/// Result returned when committing a `zwp_tablet_tool_v2::frame`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameCommitOutcome {
    pub needs_repaint: bool,
    pub entered_proximity_serial: Option<u32>,
}

#[derive(Clone, Debug)]
struct TrackedTablet {
    id: u32,
    name: String,
    bustype: Option<WaylandBusType>,
    done: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct PendingToolFrame {
    proximity_in: bool,
    proximity_out: bool,
    motion: bool,
    down: bool,
    up: bool,
    axis_changed: bool,
    button_changed: bool,
}

#[derive(Clone, Copy, Debug)]
struct TrackedTool {
    id: u32,
    tool_type: WaylandToolType,
    pressure_norm: PressureNormalizer,
    in_proximity: bool,
    surface_matches: bool,
    proximity_serial: Option<u32>,
    in_contact: bool,
    contact_emitted: bool,
    has_pos: bool,
    x: f32,
    y: f32,
    raw_pressure: Option<f32>,
    tilt_x: f32,
    tilt_y: f32,
    rotation: f32,
    explicit_primary_mask: u8,
    explicit_secondary_mask: u8,
    compat_primary_mask: u8,
    compat_secondary_mask: u8,
    eraser_button: bool,
    last_transition: Option<(StylusButtonId, bool)>,
    barrel: bool,
    barrel_secondary: bool,
    prev_barrel: bool,
    prev_barrel_secondary: bool,
    priority_button: Option<StylusButtonId>,
    pending: PendingToolFrame,
}

impl TrackedTool {
    fn new(id: u32) -> Self {
        Self {
            id,
            tool_type: WaylandToolType::Pen,
            pressure_norm: PressureNormalizer::new(false),
            in_proximity: false,
            surface_matches: false,
            proximity_serial: None,
            in_contact: false,
            contact_emitted: false,
            has_pos: false,
            x: 0.0,
            y: 0.0,
            raw_pressure: None,
            tilt_x: 0.0,
            tilt_y: 0.0,
            rotation: 0.0,
            explicit_primary_mask: 0,
            explicit_secondary_mask: 0,
            compat_primary_mask: 0,
            compat_secondary_mask: 0,
            eraser_button: false,
            last_transition: None,
            barrel: false,
            barrel_secondary: false,
            prev_barrel: false,
            prev_barrel_secondary: false,
            priority_button: None,
            pending: PendingToolFrame::default(),
        }
    }

    fn effective_eraser(&self) -> bool {
        self.tool_type.is_eraser() || self.eraser_button
    }

    fn recompute_buttons(&mut self) {
        let resolved = ButtonSignal {
            explicit_primary: self.explicit_primary_mask != 0,
            explicit_secondary: self.explicit_secondary_mask != 0,
            explicit_eraser: self.effective_eraser(),
            compat_primary: self.compat_primary_mask != 0,
            compat_secondary: self.compat_secondary_mask != 0,
            transition: self.last_transition,
        }
        .resolve();
        self.barrel = resolved.primary;
        self.barrel_secondary = resolved.secondary;
        self.priority_button = if resolved.eraser {
            Some(StylusButtonId::EraserEnd)
        } else if let Some((btn, true)) = resolved.transition {
            match btn {
                StylusButtonId::SecondaryBarrel if resolved.secondary => Some(btn),
                StylusButtonId::PrimaryBarrel if resolved.primary => Some(btn),
                StylusButtonId::EraserEnd if resolved.eraser => Some(btn),
                _ => self.fallback_priority(resolved.primary, resolved.secondary),
            }
        } else {
            self.fallback_priority(resolved.primary, resolved.secondary)
        };
    }

    fn fallback_priority(&self, primary: bool, secondary: bool) -> Option<StylusButtonId> {
        if let Some(prev) = self.priority_button {
            match prev {
                StylusButtonId::PrimaryBarrel if primary => return Some(prev),
                StylusButtonId::SecondaryBarrel if secondary => return Some(prev),
                _ => {}
            }
        }
        if secondary {
            Some(StylusButtonId::SecondaryBarrel)
        } else if primary {
            Some(StylusButtonId::PrimaryBarrel)
        } else {
            None
        }
    }

    fn build_sample(&mut self, time_ms: f64, is_initial_down: bool) -> Sample {
        let pressure = self
            .pressure_norm
            .normalize_contact(self.raw_pressure, is_initial_down);
        Sample {
            x_px: None,
            y_px: None,
            pressure,
            tilt_x: self.tilt_x,
            tilt_y: self.tilt_y,
            rotation: self.rotation,
            eraser: self.effective_eraser(),
            barrel: self.barrel,
            barrel_secondary: self.barrel_secondary,
            time_ms: Some(time_ms),
        }
        .sanitized()
    }

    fn clear_active_state(&mut self) {
        self.in_proximity = false;
        self.surface_matches = false;
        self.proximity_serial = None;
        self.in_contact = false;
        self.contact_emitted = false;
        self.explicit_primary_mask = 0;
        self.explicit_secondary_mask = 0;
        self.compat_primary_mask = 0;
        self.compat_secondary_mask = 0;
        self.eraser_button = false;
        self.last_transition = None;
        self.barrel = false;
        self.barrel_secondary = false;
        self.prev_barrel = false;
        self.prev_barrel_secondary = false;
        self.priority_button = None;
        self.raw_pressure = None;
        self.pressure_norm.on_proximity_exit();
        self.pending = PendingToolFrame::default();
    }
}

fn sanitize_tablet_name(raw: &str) -> String {
    let mut cleaned = String::new();
    let mut prev_space = false;
    let mut count = 0usize;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !cleaned.is_empty() {
                prev_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if prev_space {
            if count >= MAX_DEVICE_NAME_CHARS {
                break;
            }
            cleaned.push(' ');
            count += 1;
            prev_space = false;
        }
        if count >= MAX_DEVICE_NAME_CHARS {
            break;
        }
        cleaned.push(ch);
        count += 1;
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Wayland Pen Tablet".to_string()
    } else {
        trimmed.to_string()
    }
}

fn clamp_finite_f32(val: f64, lo: f32, hi: f32) -> Option<f32> {
    if !val.is_finite() {
        return None;
    }
    let v = val as f32;
    v.is_finite().then(|| v.clamp(lo, hi))
}

fn normalize_rotation_f32(val: f64) -> Option<f32> {
    if !val.is_finite() {
        return None;
    }
    let r = (val as f32).rem_euclid(360.0);
    if !r.is_finite() {
        return None;
    }
    Some(if r >= 360.0 { 0.0 } else { r })
}

/// Pure safe state machine tracking Wayland `zwp_tablet_v2` tablets and stylus tools.
#[derive(Clone, Debug, Default)]
pub struct WaylandTabletState {
    tablets: Vec<TrackedTablet>,
    tools: Vec<TrackedTool>,
    active_tool_id: Option<u32>,
    samples: VecDeque<Sample>,
    events: VecDeque<WaylandPenEvent>,
    barrel_press_count: u32,
    secondary_barrel_press_count: u32,
    had_contact_in_frame: bool,
    devices_dirty: bool,
    non_pen_pointer_kind: WaylandPointerKind,
    default_non_pen_pointer_kind: WaylandPointerKind,
    last_raw_time_ms: Option<u32>,
    monotonic_time_ms: f64,
}

impl WaylandTabletState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_tablet_added(&mut self, id: u32) {
        if self.tablets.iter().any(|t| t.id == id) {
            return;
        }
        if self.tablets.len() >= MAX_TRACKED_TABLETS {
            self.tablets.remove(0);
        }
        self.tablets.push(TrackedTablet {
            id,
            name: "Wayland Pen Tablet".to_string(),
            bustype: None,
            done: false,
        });
    }

    pub fn on_tablet_name(&mut self, id: u32, name: &str) {
        if let Some(tab) = self.tablets.iter_mut().find(|t| t.id == id) {
            tab.name = sanitize_tablet_name(name);
        }
    }

    pub fn on_tablet_bustype(&mut self, id: u32, bustype: WaylandBusType) {
        if let Some(tab) = self.tablets.iter_mut().find(|t| t.id == id) {
            tab.bustype = Some(bustype);
        }
    }

    pub fn on_tablet_done(&mut self, id: u32) {
        if let Some(tab) = self.tablets.iter_mut().find(|t| t.id == id) {
            tab.done = true;
            self.devices_dirty = true;
        }
    }

    pub fn on_tablet_removed(&mut self, id: u32) {
        let prev_len = self.tablets.len();
        self.tablets.retain(|t| t.id != id);
        if self.tablets.len() != prev_len {
            self.devices_dirty = true;
        }
    }

    pub fn on_tool_added(&mut self, id: u32) {
        if self.tools.iter().any(|t| t.id == id) {
            return;
        }
        if self.tools.len() >= MAX_TRACKED_TOOLS {
            let remove_idx = self
                .tools
                .iter()
                .position(|t| Some(t.id) != self.active_tool_id)
                .unwrap_or(0);
            let removed = self.tools.remove(remove_idx);
            if self.active_tool_id == Some(removed.id) {
                self.active_tool_id = None;
            }
        }
        self.tools.push(TrackedTool::new(id));
    }

    pub fn on_tool_type(&mut self, id: u32, tool_type: WaylandToolType) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id) {
            tool.tool_type = tool_type;
            if !tool_type.is_stylus() && self.active_tool_id == Some(id) {
                let cancel_pos = (tool.contact_emitted && tool.has_pos).then_some((tool.x, tool.y));
                tool.clear_active_state();
                self.active_tool_id = None;
                if let Some((x, y)) = cancel_pos {
                    self.push_event(WaylandPenEvent::Cancel { x, y });
                }
                self.push_event(WaylandPenEvent::HoverExit);
            }
        }
    }

    pub fn on_tool_has_pressure_capability(&mut self, id: u32) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id) {
            tool.pressure_norm.set_advertises_pressure(true);
        }
    }

    pub fn on_tool_proximity_in(&mut self, id: u32, serial: u32, surface_matches: bool) -> bool {
        let Some(idx) = self.tools.iter().position(|t| t.id == id) else {
            return false;
        };
        if !self.tools[idx].tool_type.is_stylus() {
            return false;
        }
        if !surface_matches {
            let was_active = self.active_tool_id == Some(id);
            let cancel_pos = {
                let tool = &mut self.tools[idx];
                let pos = (tool.contact_emitted && tool.has_pos).then_some((tool.x, tool.y));
                tool.clear_active_state();
                pos
            };
            if was_active {
                self.active_tool_id = None;
                if let Some((x, y)) = cancel_pos {
                    self.push_event(WaylandPenEvent::Cancel { x, y });
                }
                self.push_event(WaylandPenEvent::HoverExit);
                return true;
            }
            return false;
        }

        if let Some(prev_id) = self.active_tool_id
            && prev_id != id
        {
            self.deactivate_tool(prev_id);
        }
        let tool = &mut self.tools[idx];
        tool.in_proximity = true;
        tool.surface_matches = true;
        tool.proximity_serial = Some(serial);
        tool.pending.proximity_in = true;
        tool.pending.proximity_out = false;
        self.active_tool_id = Some(id);
        false
    }

    pub fn on_tool_proximity_out(&mut self, id: u32) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id) {
            tool.pending.proximity_out = true;
        }
    }

    pub fn on_tool_motion(&mut self, id: u32, x: f64, y: f64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let (xf, yf) = (x as f32, y as f32);
        if !xf.is_finite() || !yf.is_finite() {
            return;
        }
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id)
            && tool.tool_type.is_stylus()
        {
            tool.x = xf;
            tool.y = yf;
            tool.has_pos = true;
            tool.pending.motion = true;
        }
    }

    pub fn on_tool_down(&mut self, id: u32) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id)
            && tool.tool_type.is_stylus()
        {
            tool.in_contact = true;
            tool.pending.down = true;
            tool.pending.up = false;
        }
    }

    pub fn on_tool_up(&mut self, id: u32) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id)
            && tool.tool_type.is_stylus()
        {
            tool.pending.up = true;
        }
    }

    pub fn on_tool_pressure(&mut self, id: u32, raw_pressure: u32) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id)
            && tool.tool_type.is_stylus()
        {
            let norm = (raw_pressure.min(65535) as f32 / PRESSURE_MAX_RAW).clamp(0.0, 1.0);
            tool.raw_pressure = Some(norm);
            tool.pending.axis_changed = true;
        }
    }

    pub fn on_tool_tilt(&mut self, id: u32, tilt_x: f64, tilt_y: f64) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id)
            && tool.tool_type.is_stylus()
        {
            let mut changed = false;
            if let Some(tx) = clamp_finite_f32(tilt_x, -90.0, 90.0) {
                tool.tilt_x = tx;
                changed = true;
            }
            if let Some(ty) = clamp_finite_f32(tilt_y, -90.0, 90.0) {
                tool.tilt_y = ty;
                changed = true;
            }
            if changed {
                tool.pending.axis_changed = true;
            }
        }
    }

    pub fn on_tool_rotation(&mut self, id: u32, degrees: f64) {
        if let Some(tool) = self.tools.iter_mut().find(|t| t.id == id)
            && tool.tool_type.is_stylus()
            && let Some(rot) = normalize_rotation_f32(degrees)
        {
            tool.rotation = rot;
            tool.pending.axis_changed = true;
        }
    }

    pub fn on_tool_button(&mut self, id: u32, button: u32, pressed: bool) {
        let Some(tool) = self.tools.iter_mut().find(|t| t.id == id) else {
            return;
        };
        if !tool.tool_type.is_stylus() {
            return;
        }
        let apply_bit = |mask: &mut u8, bit: u8| {
            if pressed {
                *mask |= bit;
            } else {
                *mask &= !bit;
            }
        };
        match button {
            BTN_STYLUS => {
                apply_bit(&mut tool.explicit_primary_mask, 1);
                tool.last_transition = Some((StylusButtonId::PrimaryBarrel, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            BTN_RIGHT => {
                apply_bit(&mut tool.compat_primary_mask, 1);
                if !pressed {
                    tool.explicit_primary_mask = 0;
                }
                tool.last_transition = Some((StylusButtonId::PrimaryBarrel, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            BTN_SIDE => {
                apply_bit(&mut tool.compat_primary_mask, 2);
                tool.last_transition = Some((StylusButtonId::PrimaryBarrel, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            BTN_STYLUS2 => {
                apply_bit(&mut tool.explicit_secondary_mask, 1);
                tool.last_transition = Some((StylusButtonId::SecondaryBarrel, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            BTN_STYLUS3 => {
                apply_bit(&mut tool.explicit_secondary_mask, 2);
                if !pressed {
                    tool.explicit_secondary_mask = 0;
                    tool.compat_secondary_mask = 0;
                }
                tool.last_transition = Some((StylusButtonId::SecondaryBarrel, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            BTN_MIDDLE => {
                apply_bit(&mut tool.compat_secondary_mask, 1);
                if !pressed {
                    tool.explicit_secondary_mask = 0;
                }
                tool.last_transition = Some((StylusButtonId::SecondaryBarrel, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            BTN_EXTRA => {
                apply_bit(&mut tool.compat_secondary_mask, 2);
                tool.last_transition = Some((StylusButtonId::SecondaryBarrel, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            BTN_TOOL_RUBBER => {
                tool.eraser_button = pressed;
                tool.last_transition = Some((StylusButtonId::EraserEnd, pressed));
                tool.recompute_buttons();
                tool.pending.button_changed = true;
            }
            _ => {}
        }
    }

    pub fn on_tool_frame(&mut self, id: u32, raw_time_ms: u32) -> FrameCommitOutcome {
        let time_ms = self.advance_time_ms(raw_time_ms);
        let Some(idx) = self.tools.iter().position(|t| t.id == id) else {
            return FrameCommitOutcome::default();
        };
        let pending = std::mem::take(&mut self.tools[idx].pending);
        let tool_type = self.tools[idx].tool_type;
        let surface_matches = self.tools[idx].surface_matches;
        let is_active = self.active_tool_id == Some(id);
        if !tool_type.is_stylus() || (!surface_matches && !(pending.proximity_out && is_active)) {
            if pending.proximity_out {
                self.tools[idx].clear_active_state();
            }
            return FrameCommitOutcome::default();
        }

        let mut outcome = FrameCommitOutcome::default();
        if pending.proximity_in && !pending.proximity_out {
            outcome.entered_proximity_serial = self.tools[idx].proximity_serial;
            outcome.needs_repaint = true;
        }
        if pending.button_changed {
            let (barrel_edge, sec_edge) = {
                let tool = &mut self.tools[idx];
                let b = !tool.prev_barrel && tool.barrel;
                let s = !tool.prev_barrel_secondary && tool.barrel_secondary;
                tool.prev_barrel = tool.barrel;
                tool.prev_barrel_secondary = tool.barrel_secondary;
                (b, s)
            };
            if barrel_edge {
                self.barrel_press_count = self.barrel_press_count.saturating_add(1);
            }
            if sec_edge {
                self.secondary_barrel_press_count =
                    self.secondary_barrel_press_count.saturating_add(1);
            }
            outcome.needs_repaint = true;
        }

        outcome.needs_repaint |= self.emit_frame_events(idx, pending, time_ms);

        if pending.proximity_out {
            let cancel_pos = {
                let tool = &mut self.tools[idx];
                let pos = (tool.contact_emitted && tool.has_pos).then_some((tool.x, tool.y));
                tool.clear_active_state();
                pos
            };
            if let Some((x, y)) = cancel_pos {
                self.push_event(WaylandPenEvent::Cancel { x, y });
            }
            if self.active_tool_id == Some(id) {
                self.active_tool_id = None;
                self.push_event(WaylandPenEvent::HoverExit);
            }
            outcome.needs_repaint = true;
        }

        outcome
    }

    pub fn on_tool_removed(&mut self, id: u32) -> bool {
        let mut changed = false;
        if self.active_tool_id == Some(id) {
            self.deactivate_tool(id);
            changed = true;
        }
        self.tools.retain(|t| t.id != id);
        changed
    }

    pub fn on_window_focus_lost(&mut self) -> bool {
        let Some(active_id) = self.active_tool_id else {
            return false;
        };
        self.deactivate_tool(active_id);
        true
    }

    pub fn drain_samples(&mut self) -> Vec<Sample> {
        self.samples.drain(..).collect()
    }

    pub fn drain_events(&mut self) -> Vec<WaylandPenEvent> {
        self.events.drain(..).collect()
    }

    #[must_use]
    pub fn pen_in_proximity(&self) -> bool {
        self.active_tool().is_some_and(|t| t.in_proximity)
    }

    #[must_use]
    pub fn pen_in_contact(&self) -> bool {
        self.active_tool()
            .is_some_and(|t| t.in_contact || t.contact_emitted)
    }

    pub fn set_default_non_pen_pointer_kind(&mut self, kind: WaylandPointerKind) {
        if kind != WaylandPointerKind::Pen {
            self.default_non_pen_pointer_kind = kind;
        }
    }

    pub fn on_pointer_device_hint(&mut self, kind: WaylandPointerKind) {
        if kind != WaylandPointerKind::Pen {
            self.non_pen_pointer_kind = kind;
        }
    }

    pub fn on_pointer_motion_or_button(&mut self) {
        if matches!(
            self.non_pen_pointer_kind,
            WaylandPointerKind::Unknown | WaylandPointerKind::Touch
        ) && self.default_non_pen_pointer_kind != WaylandPointerKind::Unknown
        {
            self.non_pen_pointer_kind = self.default_non_pen_pointer_kind;
        }
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> WaylandPointerKind {
        if self.pen_in_proximity() {
            WaylandPointerKind::Pen
        } else {
            self.non_pen_pointer_kind
        }
    }

    #[must_use]
    pub fn pen_end(&self) -> Option<bool> {
        self.active_tool().map(TrackedTool::effective_eraser)
    }

    #[must_use]
    pub fn is_barrel_button_down(&self) -> bool {
        self.active_tool().is_some_and(|t| t.barrel)
    }

    #[must_use]
    pub fn is_secondary_barrel_button_down(&self) -> bool {
        self.active_tool().is_some_and(|t| t.barrel_secondary)
    }

    #[must_use]
    pub fn priority_button(&self) -> Option<StylusButtonId> {
        self.active_tool().and_then(|t| t.priority_button)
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

    pub fn take_pen_devices_dirty(&mut self) -> bool {
        std::mem::take(&mut self.devices_dirty)
    }

    #[must_use]
    pub fn active_tool_proximity_serial(&self) -> Option<(u32, u32)> {
        let tool = self.active_tool()?;
        if !tool.in_proximity || !tool.surface_matches {
            return None;
        }
        tool.proximity_serial.map(|serial| (tool.id, serial))
    }

    #[must_use]
    pub fn connected_pen_devices(&self) -> Vec<ConnectedPenDevice> {
        let mut out = Vec::new();
        for tab in &self.tablets {
            if !tab.done {
                continue;
            }
            if out
                .iter()
                .any(|existing: &ConnectedPenDevice| existing.name == tab.name)
            {
                continue;
            }
            let kind = tab
                .bustype
                .map_or(PenDeviceKind::Integrated, WaylandBusType::to_device_kind);
            out.push(ConnectedPenDevice {
                name: tab.name.clone(),
                kind,
            });
        }
        out
    }

    fn active_tool(&self) -> Option<&TrackedTool> {
        let id = self.active_tool_id?;
        self.tools.iter().find(|t| t.id == id)
    }

    fn advance_time_ms(&mut self, raw_time_ms: u32) -> f64 {
        match self.last_raw_time_ms {
            None => {
                self.last_raw_time_ms = Some(raw_time_ms);
                self.monotonic_time_ms = f64::from(raw_time_ms);
            }
            Some(prev) => {
                let delta = raw_time_ms.wrapping_sub(prev);
                self.last_raw_time_ms = Some(raw_time_ms);
                if delta < 0x8000_0000 {
                    self.monotonic_time_ms += f64::from(delta);
                }
            }
        }
        self.monotonic_time_ms
    }

    fn deactivate_tool(&mut self, id: u32) {
        let cancel_pos = self.tools.iter_mut().find(|t| t.id == id).and_then(|tool| {
            let pos = (tool.contact_emitted && tool.has_pos).then_some((tool.x, tool.y));
            tool.clear_active_state();
            pos
        });
        if self.active_tool_id == Some(id) {
            self.active_tool_id = None;
        }
        if let Some((x, y)) = cancel_pos {
            self.push_event(WaylandPenEvent::Cancel { x, y });
        }
        self.push_event(WaylandPenEvent::HoverExit);
    }

    fn emit_frame_events(&mut self, idx: usize, pending: PendingToolFrame, time_ms: f64) -> bool {
        let mut emitted = false;
        if pending.down && self.tools[idx].has_pos {
            let (x, y, sample) = {
                let tool = &mut self.tools[idx];
                tool.in_contact = true;
                tool.contact_emitted = true;
                (tool.x, tool.y, tool.build_sample(time_ms, true))
            };
            self.had_contact_in_frame = true;
            self.push_event(WaylandPenEvent::Down { x, y });
            self.push_sample(sample);
            emitted = true;
        }
        if pending.up {
            let up_pos = {
                let tool = &mut self.tools[idx];
                let pos = (tool.contact_emitted && tool.has_pos).then_some((tool.x, tool.y));
                tool.in_contact = false;
                tool.contact_emitted = false;
                tool.raw_pressure = None;
                tool.pressure_norm.on_contact_end();
                pos
            };
            if let Some((x, y)) = up_pos {
                self.had_contact_in_frame = true;
                self.push_event(WaylandPenEvent::Up { x, y });
                emitted = true;
            }
        } else if !pending.down && self.tools[idx].in_contact {
            let (ev, sample) = {
                let tool = &mut self.tools[idx];
                if !tool.contact_emitted && tool.has_pos {
                    tool.contact_emitted = true;
                    (
                        Some(WaylandPenEvent::Down {
                            x: tool.x,
                            y: tool.y,
                        }),
                        Some(tool.build_sample(time_ms, true)),
                    )
                } else if pending.motion && tool.has_pos {
                    (
                        Some(WaylandPenEvent::Move {
                            x: tool.x,
                            y: tool.y,
                        }),
                        Some(tool.build_sample(time_ms, false)),
                    )
                } else if pending.axis_changed {
                    (None, Some(tool.build_sample(time_ms, false)))
                } else {
                    (None, None)
                }
            };
            if let Some(ev) = ev {
                self.had_contact_in_frame = true;
                self.push_event(ev);
                emitted = true;
            }
            if let Some(sample) = sample {
                self.push_sample(sample);
                emitted = true;
            }
        } else if !pending.down
            && self.tools[idx].in_proximity
            && !pending.proximity_out
            && (pending.proximity_in || pending.motion)
            && self.tools[idx].has_pos
        {
            let (x, y) = (self.tools[idx].x, self.tools[idx].y);
            self.push_event(WaylandPenEvent::HoverMove { x, y });
            emitted = true;
        }
        emitted
    }

    fn push_sample(&mut self, sample: Sample) {
        if self.samples.len() >= MAX_QUEUED_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(sample.sanitized());
    }

    fn push_event(&mut self, event: WaylandPenEvent) {
        if matches!(event, WaylandPenEvent::HoverMove { .. })
            && let Some(last @ WaylandPenEvent::HoverMove { .. }) = self.events.back_mut()
        {
            *last = event;
            return;
        }
        if self.events.len() >= MAX_QUEUED_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn tablet_discovery_hotplug_and_linux_merge_fallback() {
        let mut st = WaylandTabletState::new();
        st.on_tablet_added(1);
        st.on_tablet_name(1, "  Wacom quicki2c-hid\n056A:53F5 Pen  ");
        st.on_tablet_bustype(1, WaylandBusType::I2c);
        // Not visible until `done`.
        assert!(st.connected_pen_devices().is_empty());
        assert!(!st.take_pen_devices_dirty());

        st.on_tablet_done(1);
        assert!(st.take_pen_devices_dirty());
        let wl = st.connected_pen_devices();
        assert_eq!(wl.len(), 1);
        assert_eq!(wl[0].name, "Wacom quicki2c-hid 056A:53F5 Pen");
        assert_eq!(wl[0].kind, PenDeviceKind::Integrated);

        let sysfs = vec![ConnectedPenDevice {
            name: "Sysfs Fallback Pen".to_string(),
            kind: PenDeviceKind::Integrated,
        }];
        assert_eq!(
            crate::linux::merge_pen_devices(wl.clone(), sysfs.clone()),
            wl
        );

        // Unplug falls back to sysfs cleanly and sets dirty flag.
        st.on_tablet_removed(1);
        assert!(st.take_pen_devices_dirty());
        assert!(st.connected_pen_devices().is_empty());
        assert_eq!(
            crate::linux::merge_pen_devices(Vec::new(), sysfs.clone()),
            sysfs
        );

        // USB/Bluetooth tablets report External.
        st.on_tablet_added(2);
        st.on_tablet_name(2, "External Drawing Tablet");
        st.on_tablet_bustype(2, WaylandBusType::Usb);
        st.on_tablet_done(2);
        assert_eq!(st.connected_pen_devices()[0].kind, PenDeviceKind::External);
    }

    #[test]
    fn hover_down_move_up_proximity_out_omits_zero_pressure_samples() {
        let mut st = WaylandTabletState::new();
        st.on_tool_added(10);
        st.on_tool_type(10, WaylandToolType::Pen);
        st.on_tool_has_pressure_capability(10);

        // Hover frame emits HoverMove and no pressure sample.
        st.on_tool_proximity_in(10, 42, true);
        st.on_tool_motion(10, 120.5, 80.25);
        st.on_tool_pressure(10, 0);
        let enter = st.on_tool_frame(10, 100);
        assert!(enter.needs_repaint);
        assert_eq!(enter.entered_proximity_serial, Some(42));
        assert!(st.pen_in_proximity());
        assert!(!st.pen_in_contact());
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Pen);
        assert_eq!(
            st.drain_events(),
            vec![WaylandPenEvent::HoverMove { x: 120.5, y: 80.25 }]
        );
        assert!(st.drain_samples().is_empty());

        // Down with 0 raw pressure applies MIN_CONTACT_PRESSURE floor.
        st.on_tool_down(10);
        st.on_tool_motion(10, 122.0, 82.0);
        st.on_tool_pressure(10, 0);
        st.on_tool_frame(10, 108);
        assert!(st.pen_in_contact());
        let samples = st.drain_samples();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].pressure, MIN_CONTACT_PRESSURE);
        assert_eq!(
            st.drain_events(),
            vec![WaylandPenEvent::Down { x: 122.0, y: 82.0 }]
        );

        // Move with pressure/tilt/rotation updates.
        st.on_tool_motion(10, 150.0, 95.0);
        st.on_tool_pressure(10, 32768);
        st.on_tool_tilt(10, -22.5, 18.0);
        st.on_tool_rotation(10, 90.0);
        st.on_tool_frame(10, 116);
        let samples = st.drain_samples();
        assert_eq!(samples.len(), 1);
        assert!((samples[0].pressure - 0.5).abs() < 1e-3);
        assert_eq!(samples[0].tilt_x, -22.5);
        assert_eq!(samples[0].tilt_y, 18.0);
        assert_eq!(samples[0].rotation, 90.0);
        assert_eq!(
            st.drain_events(),
            vec![WaylandPenEvent::Move { x: 150.0, y: 95.0 }]
        );

        // Up emits Up and NO 0.0 pressure sample.
        st.on_tool_pressure(10, 0);
        st.on_tool_up(10);
        st.on_tool_frame(10, 124);
        assert!(!st.pen_in_contact());
        assert!(st.pen_in_proximity());
        assert!(st.drain_samples().is_empty());
        assert_eq!(
            st.drain_events(),
            vec![WaylandPenEvent::Up { x: 150.0, y: 95.0 }]
        );

        // Proximity out exits cleanly.
        st.on_tool_proximity_out(10);
        st.on_tool_frame(10, 132);
        assert!(!st.pen_in_proximity());
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Unknown);
        assert_eq!(st.drain_events(), vec![WaylandPenEvent::HoverExit]);
    }

    #[test]
    fn same_frame_fast_tap_emits_down_sample_and_up() {
        let mut st = WaylandTabletState::new();
        st.on_tool_added(1);
        st.on_tool_type(1, WaylandToolType::Pen);
        st.on_tool_proximity_in(1, 7, true);
        st.on_tool_motion(1, 200.0, 100.0);
        st.on_tool_down(1);
        st.on_tool_pressure(1, 16384);
        st.on_tool_up(1);
        let outcome = st.on_tool_frame(1, 50);
        assert!(outcome.needs_repaint);
        assert_eq!(
            st.drain_events(),
            vec![
                WaylandPenEvent::Down { x: 200.0, y: 100.0 },
                WaylandPenEvent::Up { x: 200.0, y: 100.0 },
            ]
        );
        let samples = st.drain_samples();
        assert_eq!(samples.len(), 1);
        assert!((samples[0].pressure - 0.25).abs() < 1e-3);
        assert!(!st.pen_in_contact());
    }

    #[test]
    fn proximity_out_during_contact_emits_cancel_and_hover_exit() {
        let mut st = WaylandTabletState::new();
        st.on_tool_added(1);
        st.on_tool_type(1, WaylandToolType::Pen);
        st.on_tool_proximity_in(1, 1, true);
        st.on_tool_motion(1, 40.0, 50.0);
        st.on_tool_down(1);
        st.on_tool_button(1, BTN_STYLUS, true);
        st.on_tool_frame(1, 10);
        let _ = st.drain_events();

        st.on_tool_proximity_out(1);
        st.on_tool_frame(1, 20);
        assert!(!st.pen_in_proximity());
        assert!(!st.pen_in_contact());
        assert!(!st.is_barrel_button_down());
        assert_eq!(
            st.drain_events(),
            vec![
                WaylandPenEvent::Cancel { x: 40.0, y: 50.0 },
                WaylandPenEvent::HoverExit,
            ]
        );
    }

    #[test]
    fn surface_mismatch_ignores_other_surfaces_and_cancels_active_tool() {
        let mut st = WaylandTabletState::new();
        st.on_tool_added(1);
        st.on_tool_type(1, WaylandToolType::Pen);

        // Entering CSD/other surface emits nothing.
        assert!(!st.on_tool_proximity_in(1, 1, false));
        st.on_tool_motion(1, 10.0, 10.0);
        st.on_tool_down(1);
        st.on_tool_frame(1, 10);
        assert!(!st.pen_in_proximity());
        assert!(st.drain_events().is_empty());

        // Enter our surface, start contact, then switch to another surface without proximity_out.
        st.on_tool_proximity_in(1, 2, true);
        st.on_tool_motion(1, 50.0, 60.0);
        st.on_tool_down(1);
        st.on_tool_frame(1, 20);
        let _ = st.drain_events();

        assert!(st.on_tool_proximity_in(1, 3, false));
        assert!(!st.pen_in_proximity());
        assert!(!st.pen_in_contact());
        assert_eq!(
            st.drain_events(),
            vec![
                WaylandPenEvent::Cancel { x: 50.0, y: 60.0 },
                WaylandPenEvent::HoverExit,
            ]
        );
    }

    #[test]
    fn non_stylus_tools_cannot_hijack_state() {
        let mut st = WaylandTabletState::new();
        for (id, kind) in [
            (1, WaylandToolType::Finger),
            (2, WaylandToolType::Mouse),
            (3, WaylandToolType::Lens),
            (4, WaylandToolType::Unknown(0x1ff)),
        ] {
            st.on_tool_added(id);
            st.on_tool_type(id, kind);
            st.on_tool_proximity_in(id, id, true);
            st.on_tool_motion(id, 25.0, 25.0);
            st.on_tool_down(id);
            st.on_tool_button(id, BTN_STYLUS, true);
            st.on_tool_frame(id, 10 + id);
            assert!(!st.pen_in_proximity());
            assert!(!st.pen_in_contact());
            assert!(!st.is_barrel_button_down());
            assert!(st.drain_events().is_empty());
        }
    }

    #[test]
    fn eraser_tool_and_barrel_buttons_track_edges_and_reset() {
        let mut st = WaylandTabletState::new();
        st.on_tool_added(1);
        st.on_tool_type(1, WaylandToolType::Eraser);
        st.on_tool_proximity_in(1, 1, true);
        st.on_tool_motion(1, 10.0, 20.0);
        st.on_tool_down(1);
        st.on_tool_frame(1, 10);
        assert_eq!(st.pen_end(), Some(true));
        assert!(st.drain_samples()[0].eraser);

        st.on_tool_proximity_out(1);
        st.on_tool_frame(1, 20);
        let _ = st.drain_events();

        // Switch to Pen and press primary + secondary barrel buttons (including aliases).
        st.on_tool_added(2);
        st.on_tool_type(2, WaylandToolType::Pen);
        st.on_tool_proximity_in(2, 2, true);
        st.on_tool_motion(2, 10.0, 20.0);
        st.on_tool_button(2, BTN_STYLUS, true);
        st.on_tool_button(2, BTN_STYLUS2, true);
        st.on_tool_frame(2, 30);
        assert_eq!(st.pen_end(), Some(false));
        assert!(st.is_barrel_button_down());
        assert!(st.is_secondary_barrel_button_down());
        assert_eq!(st.take_barrel_press_count(), 1);
        assert_eq!(st.take_secondary_barrel_press_count(), 1);

        // Release and press via alternate evdev codes.
        st.on_tool_button(2, BTN_RIGHT, false);
        st.on_tool_button(2, BTN_MIDDLE, false);
        st.on_tool_frame(2, 40);
        assert!(!st.is_barrel_button_down());
        assert!(!st.is_secondary_barrel_button_down());

        st.on_tool_button(2, BTN_SIDE, true);
        st.on_tool_button(2, BTN_EXTRA, true);
        st.on_tool_frame(2, 50);
        assert_eq!(st.take_barrel_press_count(), 1);
        assert_eq!(st.take_secondary_barrel_press_count(), 1);
        st.on_tool_button(2, BTN_STYLUS3, false);
        st.on_tool_frame(2, 60);
        assert!(!st.is_secondary_barrel_button_down());
    }

    #[test]
    fn focus_lost_and_hostile_inputs_stay_bounded_and_safe() {
        let mut st = WaylandTabletState::new();
        st.on_tool_added(1);
        st.on_tool_type(1, WaylandToolType::Pen);
        st.on_tool_proximity_in(1, 1, true);
        st.on_tool_motion(1, f64::NAN, f64::INFINITY);
        st.on_tool_tilt(1, f64::NAN, 999.0);
        st.on_tool_rotation(1, -90.0);
        st.on_tool_pressure(1, u32::MAX);
        st.on_tool_motion(1, 30.0, 40.0);
        st.on_tool_down(1);
        st.on_tool_frame(1, u32::MAX - 5);
        let sample = st.drain_samples().pop().unwrap();
        assert_eq!(sample.pressure, 1.0);
        assert_eq!(sample.tilt_x, 0.0);
        assert_eq!(sample.tilt_y, 90.0);
        assert_eq!(sample.rotation, 270.0);

        // Timestamp wraparound remains monotonic.
        st.on_tool_motion(1, 35.0, 45.0);
        st.on_tool_frame(1, 10);
        let wrapped = st.drain_samples().pop().unwrap();
        assert!(wrapped.time_ms.unwrap() > sample.time_ms.unwrap());

        // Focus loss cancels contact cleanly.
        assert!(st.on_window_focus_lost());
        assert!(!st.pen_in_proximity());
        assert!(!st.pen_in_contact());
        assert_eq!(
            st.drain_events()
                .drain(..)
                .rev()
                .take(2)
                .collect::<Vec<_>>(),
            vec![
                WaylandPenEvent::HoverExit,
                WaylandPenEvent::Cancel { x: 35.0, y: 45.0 },
            ]
        );

        // Queue flooding stays capped at MAX_QUEUED_SAMPLES / MAX_QUEUED_EVENTS.
        st.on_tool_proximity_in(1, 2, true);
        st.on_tool_motion(1, 1.0, 1.0);
        st.on_tool_down(1);
        st.on_tool_frame(1, 20);
        for i in 0..(MAX_QUEUED_SAMPLES + 128) {
            st.on_tool_motion(1, i as f64, 2.0);
            st.on_tool_frame(1, 21 + i as u32);
        }
        assert_eq!(st.drain_samples().len(), MAX_QUEUED_SAMPLES);
        assert_eq!(st.drain_events().len(), MAX_QUEUED_EVENTS);
    }

    #[test]
    fn secondary_stylus_button_suppresses_mirrored_btn_right_and_zero_pressure_uses_contingency() {
        let mut st = WaylandTabletState::new();
        st.on_tool_added(3);
        st.on_tool_type(3, WaylandToolType::Pen);
        st.on_tool_has_pressure_capability(3);
        st.on_tool_proximity_in(3, 1, true);
        st.on_tool_motion(3, 60.0, 70.0);

        // Compositor/driver sends BTN_STYLUS2 together with mirrored compat BTN_RIGHT.
        st.on_tool_button(3, BTN_RIGHT, true);
        st.on_tool_button(3, BTN_STYLUS2, true);
        st.on_tool_frame(3, 100);
        assert!(!st.is_barrel_button_down());
        assert!(st.is_secondary_barrel_button_down());
        assert_eq!(st.priority_button(), Some(StylusButtonId::SecondaryBarrel));
        assert_eq!(st.take_barrel_press_count(), 0);
        assert_eq!(st.take_secondary_barrel_press_count(), 1);

        // Persistent 0 pressure across contact frames activates contingency fallback (1.0).
        st.on_tool_down(3);
        st.on_tool_pressure(3, 0);
        st.on_tool_frame(3, 110);
        st.on_tool_motion(3, 65.0, 70.0);
        st.on_tool_pressure(3, 0);
        st.on_tool_frame(3, 120);
        st.on_tool_motion(3, 70.0, 70.0);
        st.on_tool_pressure(3, 0);
        st.on_tool_frame(3, 130);
        let samples = st.drain_samples();
        assert_eq!(samples.len(), 3);
        assert_eq!(samples[0].pressure, MIN_CONTACT_PRESSURE);
        assert_eq!(
            samples[2].pressure,
            crate::input::FALLBACK_CONTINGENCY_PRESSURE
        );
        assert!(st.take_had_contact_in_frame());
    }

    #[test]
    fn wayland_pointer_isolation_tracks_touchpad_trackpoint_touch_mouse_and_pen() {
        let mut st = WaylandTabletState::new();
        st.set_default_non_pen_pointer_kind(WaylandPointerKind::Touchpad);

        // Laptop without external mouse defaults wl_pointer clicks/motion to Touchpad.
        st.on_pointer_motion_or_button();
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Touchpad);

        // TrackPoint continuous scroll isolates as Trackpoint.
        st.on_pointer_device_hint(WaylandPointerKind::Trackpoint);
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Trackpoint);

        // Touchscreen tap isolates as Touch; moving pointer afterwards returns to default Touchpad.
        st.on_pointer_device_hint(WaylandPointerKind::Touch);
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Touch);
        st.on_pointer_motion_or_button();
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Touchpad);

        // External mouse wheel switches cleanly to Mouse and sticks across pointer motion.
        st.on_pointer_device_hint(WaylandPointerKind::Mouse);
        st.on_pointer_motion_or_button();
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Mouse);

        // Stylus proximity always supersedes non-pen pointer classification until proximity exit.
        st.on_tool_added(7);
        st.on_tool_type(7, WaylandToolType::Pen);
        st.on_tool_proximity_in(7, 1, true);
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Pen);
        st.on_tool_proximity_out(7);
        st.on_tool_frame(7, 50);
        assert_eq!(st.pointer_device_kind(), WaylandPointerKind::Mouse);
    }
}

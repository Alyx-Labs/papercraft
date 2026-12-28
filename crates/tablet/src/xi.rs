//! Pure Linux X11 XInput2 tablet, button, and device-origin normalizer (cross-platform tested).
//!
//! Classifies every XInput2 slave pointer (`Stylus`, `Touch`, `Touchpad`, `Trackpoint`, `Mouse`),
//! normalizes pressure/tilt/rotation with zero-pressure contingency, and maps independent X11
//! lateral stylus buttons (`Button 2` / `BTN_STYLUS` vs `Button 3` / `BTN_STYLUS2`) without collision.

use std::collections::{HashMap, VecDeque};

use crate::input::{ButtonSignal, InputDeviceClass, PressureNormalizer, StylusButtonId};
use crate::{ConnectedPenDevice, PenDeviceKind, Sample, Update};

pub const MAX_DEVICES: usize = 256;
pub const MAX_QUEUED_SAMPLES: usize = 2048;

/// Standard X11 button indices reported by `xf86-input-libinput`, `xf86-input-wacom`, and XWayland.
pub const X11_BTN_TIP: u32 = 1;
pub const X11_BTN_STYLUS_PRIMARY: u32 = 2;
pub const X11_BTN_STYLUS_SECONDARY: u32 = 3;
pub const X11_BTN_SIDE: u32 = 8;
pub const X11_BTN_EXTRA: u32 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisKind {
    Pressure,
    TiltX,
    TiltY,
    Rotation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisSpec {
    pub kind: AxisKind,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub id: u16,
    pub name: String,
    pub class: InputDeviceClass,
    pub eraser: bool,
    pub axes: HashMap<u16, AxisSpec>,
    last: [f64; 4],
    raw_pressure: Option<f32>,
    pressure_norm: PressureNormalizer,
    in_contact: bool,
    explicit_primary: bool,
    explicit_secondary: bool,
    compat_primary: bool,
    compat_secondary: bool,
    last_transition: Option<(StylusButtonId, bool)>,
    barrel: bool,
    barrel_secondary: bool,
    priority_button: Option<StylusButtonId>,
}

impl Device {
    pub fn new(
        id: u16,
        name: &str,
        valuators: impl IntoIterator<Item = (u16, String, f64, f64)>,
    ) -> Self {
        let lower = name.to_ascii_lowercase();
        let class = InputDeviceClass::classify_device_name(name);
        let is_explicit_stylus = class == InputDeviceClass::Stylus;
        let is_non_pen_device = !is_explicit_stylus
            && matches!(
                class,
                InputDeviceClass::Touch | InputDeviceClass::Touchpad | InputDeviceClass::Trackpoint
            );
        let is_pad = lower.contains("pad") && !is_explicit_stylus;
        let eraser = lower.contains("eraser");
        let mut axes = HashMap::new();
        if !is_pad && !is_non_pen_device {
            for (num, label, min, max) in valuators {
                if num > 256 || !min.is_finite() || !max.is_finite() || (max - min).abs() <= 1e-9 {
                    continue;
                }
                let kind = match label.to_ascii_lowercase().as_str() {
                    s if s.contains("pressure") => Some(AxisKind::Pressure),
                    s if s.contains("tilt x") => Some(AxisKind::TiltX),
                    s if s.contains("tilt y") => Some(AxisKind::TiltY),
                    s if s.contains("rotary z") || s.contains("rotation") => {
                        Some(AxisKind::Rotation)
                    }
                    _ => None,
                };
                if let Some(kind) = kind {
                    axes.insert(num, AxisSpec { kind, min, max });
                }
            }
        }
        let has_pressure_axis = axes.values().any(|a| a.kind == AxisKind::Pressure);
        let effective_class = if has_pressure_axis {
            InputDeviceClass::Stylus
        } else if class == InputDeviceClass::Unknown {
            InputDeviceClass::Mouse
        } else {
            class
        };
        Self {
            id,
            name: name.trim().to_string(),
            class: effective_class,
            eraser,
            axes,
            last: [0.0; 4],
            raw_pressure: None,
            pressure_norm: PressureNormalizer::new(has_pressure_axis),
            in_contact: false,
            explicit_primary: false,
            explicit_secondary: false,
            compat_primary: false,
            compat_secondary: false,
            last_transition: None,
            barrel: false,
            barrel_secondary: false,
            priority_button: None,
        }
    }

    #[must_use]
    pub fn is_tablet(&self) -> bool {
        self.class == InputDeviceClass::Stylus
            || self.axes.values().any(|a| a.kind == AxisKind::Pressure)
    }

    fn apply_valuators(&mut self, valuators: impl IntoIterator<Item = (u16, f64)>) {
        for (axis_idx, val) in valuators {
            if !val.is_finite() {
                continue;
            }
            if let Some(spec) = self.axes.get(&axis_idx) {
                let norm = ((val - spec.min) / (spec.max - spec.min)).clamp(0.0, 1.0);
                let slot = match spec.kind {
                    AxisKind::Pressure => 0,
                    AxisKind::TiltX => 1,
                    AxisKind::TiltY => 2,
                    AxisKind::Rotation => 3,
                };
                if let Some(target) = self.last.get_mut(slot) {
                    *target = match spec.kind {
                        AxisKind::Pressure => {
                            self.raw_pressure = Some(norm as f32);
                            norm
                        }
                        AxisKind::TiltX | AxisKind::TiltY => (norm * 2.0 - 1.0) * 60.0,
                        AxisKind::Rotation => norm * 360.0,
                    };
                }
            }
        }
    }

    fn recompute_buttons(&mut self) {
        let resolved = ButtonSignal {
            explicit_primary: self.explicit_primary,
            explicit_secondary: self.explicit_secondary,
            explicit_eraser: self.eraser,
            compat_primary: self.compat_primary,
            compat_secondary: self.compat_secondary,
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

    fn build_contact_sample(&mut self, is_initial_down: bool, time_ms: Option<f64>) -> Sample {
        let pressure = self
            .pressure_norm
            .normalize_contact(self.raw_pressure, is_initial_down);
        Sample {
            pressure,
            tilt_x: self.last[1] as f32,
            tilt_y: self.last[2] as f32,
            rotation: self.last[3] as f32,
            eraser: self.eraser,
            barrel: self.barrel,
            barrel_secondary: self.barrel_secondary,
            time_ms,
            ..Default::default()
        }
        .sanitized()
    }

    fn clear_active(&mut self) {
        self.in_contact = false;
        self.explicit_primary = false;
        self.explicit_secondary = false;
        self.compat_primary = false;
        self.compat_secondary = false;
        self.last_transition = None;
        self.barrel = false;
        self.barrel_secondary = false;
        self.priority_button = None;
        self.raw_pressure = None;
        self.pressure_norm.on_proximity_exit();
    }
}

#[derive(Clone, Debug, Default)]
pub struct State {
    devices: HashMap<u16, Device>,
    active_pen_device_id: Option<u16>,
    active_device_class: InputDeviceClass,
    samples: VecDeque<Sample>,
    barrel_press_count: u32,
    secondary_barrel_press_count: u32,
    had_contact_in_frame: bool,
    devices_dirty: bool,
}

impl State {
    pub fn set_devices(&mut self, list: impl IntoIterator<Item = Device>) {
        self.devices.clear();
        for d in list.into_iter().take(MAX_DEVICES) {
            self.devices.insert(d.id, d);
        }
        if let Some(active) = self.active_pen_device_id
            && !self.devices.contains_key(&active)
        {
            self.active_pen_device_id = None;
        }
        self.devices_dirty = true;
    }

    /// Legacy stateless valuator handler preserved for backward compatibility.
    pub fn handle(
        &mut self,
        device_id: u16,
        valuators: impl IntoIterator<Item = (u16, f64)>,
    ) -> Update {
        let Some(dev) = self.devices.get_mut(&device_id) else {
            return Update::Keep;
        };
        if !dev.is_tablet() {
            self.active_device_class = dev.class;
            if self.active_pen_device_id.is_some() {
                self.clear_active_pen();
            }
            return Update::Set(None);
        }
        dev.apply_valuators(valuators);
        self.active_pen_device_id = Some(device_id);
        self.active_device_class = InputDeviceClass::Stylus;
        Update::Set(Some(
            Sample {
                pressure: dev.last[0] as f32,
                tilt_x: dev.last[1] as f32,
                tilt_y: dev.last[2] as f32,
                rotation: dev.last[3] as f32,
                eraser: dev.eraser,
                barrel: dev.barrel,
                barrel_secondary: dev.barrel_secondary,
                ..Default::default()
            }
            .sanitized(),
        ))
    }

    /// Processes an XInput2 `XI_RawMotion` / `XI_Motion` event from slave device `device_id`.
    /// Returns `true` if the UI should repaint.
    pub fn on_motion(
        &mut self,
        device_id: u16,
        valuators: impl IntoIterator<Item = (u16, f64)>,
        time_ms: Option<f64>,
    ) -> bool {
        let Some(class) = self.devices.get(&device_id).map(|d| d.class) else {
            return false;
        };
        if class != InputDeviceClass::Stylus {
            if self.active_pen_device_id.is_none() {
                self.active_device_class = class;
            }
            return false;
        }
        if self.active_pen_device_id != Some(device_id) {
            self.clear_active_pen();
            self.active_pen_device_id = Some(device_id);
        }
        self.active_device_class = InputDeviceClass::Stylus;
        let sample = if let Some(dev) = self.devices.get_mut(&device_id) {
            dev.apply_valuators(valuators);
            if dev.in_contact {
                Some(dev.build_contact_sample(false, time_ms))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(s) = sample {
            self.push_sample(s);
            return true;
        }
        false
    }

    /// Processes an XInput2 `XI_RawButtonPress` / `XI_RawButtonRelease` event.
    /// Returns `true` if pen button or contact state changed.
    pub fn on_button(
        &mut self,
        device_id: u16,
        button: u32,
        pressed: bool,
        valuators: impl IntoIterator<Item = (u16, f64)>,
        time_ms: Option<f64>,
    ) -> bool {
        let Some(class) = self.devices.get(&device_id).map(|d| d.class) else {
            return false;
        };
        if class != InputDeviceClass::Stylus {
            if pressed && !self.pen_in_contact() {
                self.clear_active_pen();
                self.active_device_class = class;
            }
            return false;
        }
        if self.active_pen_device_id != Some(device_id) {
            self.clear_active_pen();
            self.active_pen_device_id = Some(device_id);
        }
        self.active_device_class = InputDeviceClass::Stylus;
        let Some(dev) = self.devices.get_mut(&device_id) else {
            return false;
        };
        dev.apply_valuators(valuators);
        let prev_primary = dev.barrel;
        let prev_secondary = dev.barrel_secondary;
        let mut emit_sample = None;

        match button {
            X11_BTN_TIP => {
                dev.in_contact = pressed;
                if pressed {
                    self.had_contact_in_frame = true;
                    emit_sample = Some(dev.build_contact_sample(true, time_ms));
                } else {
                    self.had_contact_in_frame = true;
                    dev.raw_pressure = None;
                    dev.pressure_norm.on_contact_end();
                }
            }
            X11_BTN_STYLUS_PRIMARY => {
                dev.explicit_primary = pressed;
                dev.last_transition = Some((StylusButtonId::PrimaryBarrel, pressed));
                dev.recompute_buttons();
            }
            X11_BTN_STYLUS_SECONDARY => {
                dev.explicit_secondary = pressed;
                dev.last_transition = Some((StylusButtonId::SecondaryBarrel, pressed));
                dev.recompute_buttons();
            }
            X11_BTN_SIDE => {
                dev.compat_primary = pressed;
                dev.last_transition = Some((StylusButtonId::PrimaryBarrel, pressed));
                dev.recompute_buttons();
            }
            X11_BTN_EXTRA => {
                dev.compat_secondary = pressed;
                dev.last_transition = Some((StylusButtonId::SecondaryBarrel, pressed));
                dev.recompute_buttons();
            }
            _ => return false,
        }

        let primary_edge = !prev_primary && dev.barrel;
        let secondary_edge = !prev_secondary && dev.barrel_secondary;
        if primary_edge {
            self.barrel_press_count = self.barrel_press_count.saturating_add(1);
        }
        if secondary_edge {
            self.secondary_barrel_press_count = self.secondary_barrel_press_count.saturating_add(1);
        }
        if let Some(s) = emit_sample {
            self.push_sample(s);
        }
        true
    }

    /// Records a touchscreen begin/end event so touch contacts are classified explicitly.
    pub fn on_touch(&mut self, device_id: u16, started: bool) {
        let is_stylus = self.devices.get(&device_id).is_some_and(Device::is_tablet);
        if !is_stylus && started && !self.pen_in_contact() {
            self.clear_active_pen();
            self.active_device_class = InputDeviceClass::Touch;
        }
    }

    pub fn on_window_focus_lost(&mut self) {
        self.clear_active_pen();
        self.active_device_class = InputDeviceClass::Unknown;
    }

    fn clear_active_pen(&mut self) {
        if let Some(id) = self.active_pen_device_id.take()
            && let Some(dev) = self.devices.get_mut(&id)
        {
            dev.clear_active();
        }
    }

    fn push_sample(&mut self, sample: Sample) {
        if self.samples.len() >= MAX_QUEUED_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(sample.sanitized());
    }

    fn active_pen(&self) -> Option<&Device> {
        self.active_pen_device_id
            .and_then(|id| self.devices.get(&id))
    }

    pub fn drain_samples(&mut self) -> Vec<Sample> {
        self.samples.drain(..).collect()
    }

    #[must_use]
    pub fn pen_in_proximity(&self) -> bool {
        self.active_pen().is_some()
    }

    #[must_use]
    pub fn pen_in_contact(&self) -> bool {
        self.active_pen().is_some_and(|d| d.in_contact)
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> InputDeviceClass {
        if self.pen_in_proximity() {
            InputDeviceClass::Stylus
        } else {
            self.active_device_class
        }
    }

    #[must_use]
    pub fn pen_end(&self) -> Option<bool> {
        self.active_pen().map(|d| d.eraser)
    }

    #[must_use]
    pub fn is_barrel_button_down(&self) -> bool {
        self.active_pen().is_some_and(|d| d.barrel)
    }

    #[must_use]
    pub fn is_secondary_barrel_button_down(&self) -> bool {
        self.active_pen().is_some_and(|d| d.barrel_secondary)
    }

    #[must_use]
    pub fn priority_button(&self) -> Option<StylusButtonId> {
        self.active_pen().and_then(|d| d.priority_button)
    }

    pub fn take_barrel_press_count(&mut self) -> u32 {
        std::mem::take(&mut self.barrel_press_count)
    }

    pub fn take_secondary_barrel_press_count(&mut self) -> u32 {
        std::mem::take(&mut self.secondary_barrel_press_count)
    }

    pub fn take_had_contact_in_frame(&mut self) -> bool {
        std::mem::take(&mut self.had_contact_in_frame)
    }

    pub fn take_pen_devices_dirty(&mut self) -> bool {
        std::mem::take(&mut self.devices_dirty)
    }

    #[must_use]
    pub fn connected_pen_devices(&self) -> Vec<ConnectedPenDevice> {
        let mut out = Vec::new();
        for dev in self.devices.values() {
            if !dev.is_tablet() || dev.eraser {
                continue;
            }
            let name = if dev.name.is_empty() {
                "X11 Hardware Stylus".to_string()
            } else {
                dev.name.clone()
            };
            if out.iter().any(|d: &ConnectedPenDevice| d.name == name) {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let kind = if lower.contains("usb") || lower.contains("bluetooth") {
                PenDeviceKind::External
            } else {
                PenDeviceKind::Integrated
            };
            out.push(ConnectedPenDevice { name, kind });
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn xinput2_valuators_normalize_and_resist_hostile_ranges() {
        let mut st = State::default();
        let pen = Device::new(
            9,
            "Wacom Pen stylus",
            [
                (2, "Abs Pressure".into(), 0.0, 65535.0),
                (3, "Abs Tilt X".into(), -60.0, 60.0),
                (4, "Abs Tilt Y".into(), -60.0, 60.0),
                (5, "Abs Rotary Z".into(), 0.0, 360.0),
            ],
        );
        let eraser = Device::new(
            10,
            "Wacom Pen eraser",
            [(2, "Abs Pressure".into(), 0.0, 65535.0)],
        );
        let mouse = Device::new(12, "USB Mouse", [(0, "Rel X".into(), -1.0, 1.0)]);
        st.set_devices([pen, eraser, mouse]);

        let u = st.handle(9, [(2, 32767.5), (3, -30.0), (4, 60.0), (5, 180.0)]);
        assert!(
            matches!(u, Update::Set(Some(s)) if (s.pressure - 0.5).abs() < 1e-4 && !s.eraser && (s.tilt_x - -30.0).abs() < 1e-3)
        );

        let u_eraser = st.handle(10, [(2, 65535.0)]);
        assert!(matches!(u_eraser, Update::Set(Some(s)) if s.eraser && s.pressure == 1.0));

        assert_eq!(st.handle(12, [(0, 5.0)]), Update::Set(None));
        assert_eq!(st.handle(999, [(2, 1.0)]), Update::Keep);
    }

    #[test]
    fn finger_touchpad_trackpoint_and_touchscreen_are_isolated_from_stylus() {
        let mut st = State::default();
        let finger = Device::new(
            20,
            "Wacom HID 524F Finger",
            [(2, "Abs Pressure".into(), 0.0, 255.0)],
        );
        let touchscreen = Device::new(
            21,
            "ELAN Touchscreen",
            [(2, "Abs Pressure".into(), 0.0, 255.0)],
        );
        let touchpad = Device::new(
            22,
            "SynPS/2 Synaptics TouchPad",
            [(2, "Abs Pressure".into(), 0.0, 255.0)],
        );
        let trackpoint = Device::new(
            24,
            "TPPS/2 Elan TrackPoint",
            [(0, "Rel X".into(), -1.0, 1.0)],
        );
        let pen = Device::new(
            23,
            "Wacom quicki2c-hid 056A:53F5 Pen stylus",
            [(2, "Abs Pressure".into(), 0.0, 4095.0)],
        );
        st.set_devices([finger, touchscreen, touchpad, trackpoint, pen]);

        assert_eq!(st.handle(20, [(2, 128.0)]), Update::Set(None));
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Touch);
        assert_eq!(st.handle(21, [(2, 128.0)]), Update::Set(None));
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Touch);
        assert_eq!(st.handle(22, [(2, 128.0)]), Update::Set(None));
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Touchpad);
        assert_eq!(st.handle(24, [(0, 1.0)]), Update::Set(None));
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Trackpoint);
        assert!(matches!(
            st.handle(23, [(2, 2048.0)]),
            Update::Set(Some(s)) if (s.pressure - 0.5).abs() < 1e-3
        ));
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Stylus);
    }

    #[test]
    fn x11_primary_and_secondary_stylus_buttons_stay_independent_with_zero_pressure_contingency() {
        let mut st = State::default();
        let pen = Device::new(7, "Generic Active Pen stylus", []);
        st.set_devices([pen]);

        // Secondary barrel button (X11 Button 3 = BTN_STYLUS2) never triggers primary barrel.
        st.on_button(7, X11_BTN_STYLUS_SECONDARY, true, [], Some(10.0));
        assert!(!st.is_barrel_button_down());
        assert!(st.is_secondary_barrel_button_down());
        assert_eq!(st.priority_button(), Some(StylusButtonId::SecondaryBarrel));
        assert_eq!(st.take_barrel_press_count(), 0);
        assert_eq!(st.take_secondary_barrel_press_count(), 1);

        // Tip contact on no-pressure stylus synthesizes full predictable fallback pressure (1.0).
        st.on_button(7, X11_BTN_TIP, true, [], Some(15.0));
        let samples = st.drain_samples();
        assert_eq!(samples.len(), 1);
        assert_eq!(
            samples[0].pressure,
            crate::input::FALLBACK_CONTINGENCY_PRESSURE
        );
        assert!(!samples[0].barrel && samples[0].barrel_secondary);

        // Primary barrel button (X11 Button 2 = BTN_STYLUS) works independently.
        st.on_button(7, X11_BTN_STYLUS_SECONDARY, false, [], Some(20.0));
        st.on_button(7, X11_BTN_STYLUS_PRIMARY, true, [], Some(25.0));
        assert!(st.is_barrel_button_down());
        assert!(!st.is_secondary_barrel_button_down());
        assert_eq!(st.priority_button(), Some(StylusButtonId::PrimaryBarrel));
        assert_eq!(st.take_barrel_press_count(), 1);
    }
}

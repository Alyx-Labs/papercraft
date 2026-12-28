//! Pure iOS / iPadOS UIKit (`UITouch`, `UIHoverGestureRecognizer`, `UIPencilInteraction`)
//! input adapter built on the platform-agnostic L0 input core (cross-platform unit tested).

use std::collections::VecDeque;

use crate::Sample;
use crate::input::{
    InputDeviceClass, PressureNormalizer, altitude_azimuth_to_xy_deg, sanitize_rotation_deg,
};

pub const MAX_QUEUED_SAMPLES: usize = 512;

/// Native `UITouch.TouchType` discriminator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UiTouchType {
    /// Direct capacitive finger or palm touch (`UITouchTypeDirect`).
    #[default]
    Direct,
    /// Indirect remote / mouse pointer (`UITouchTypeIndirect`).
    Indirect,
    /// Active stylus (`UITouchTypePencil`).
    Pencil,
    /// Trackpad / indirect pointer cursor (`UITouchTypeIndirectPointer`).
    IndirectPointer,
}

impl UiTouchType {
    #[must_use]
    pub const fn to_device_class(self) -> InputDeviceClass {
        match self {
            Self::Pencil => InputDeviceClass::Stylus,
            Self::Direct => InputDeviceClass::Touch,
            Self::IndirectPointer => InputDeviceClass::Touchpad,
            Self::Indirect => InputDeviceClass::Mouse,
        }
    }
}

/// Native `UITouch.Phase` lifecycle phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiTouchPhase {
    Began,
    Moved,
    Stationary,
    Ended,
    Cancelled,
}

/// Discrete stylus body gesture delivered by `UIPencilInteraction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiPencilGesture {
    /// Double-tap on stylus barrel (`UIPencilInteractionDelegate` tap -> Side Button 1 tap).
    DoubleTap,
    /// Squeeze gesture on stylus body (Side Button 2 tap/action).
    Squeeze,
}

/// Raw `UITouch` packet forwarded from a thin UIKit bridge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawUiTouch {
    pub touch_id: u64,
    pub touch_type: UiTouchType,
    pub phase: UiTouchPhase,
    pub x_pt: f32,
    pub y_pt: f32,
    pub force: f32,
    pub max_force: f32,
    pub altitude_rad: f32,
    pub azimuth_rad: f32,
    pub roll_rad: Option<f32>,
    pub time_ms: Option<f64>,
}

impl Default for RawUiTouch {
    fn default() -> Self {
        Self {
            touch_id: 0,
            touch_type: UiTouchType::Direct,
            phase: UiTouchPhase::Moved,
            x_pt: 0.0,
            y_pt: 0.0,
            force: 0.0,
            max_force: 0.0,
            altitude_rad: std::f32::consts::FRAC_PI_2,
            azimuth_rad: 0.0,
            roll_rad: None,
            time_ms: None,
        }
    }
}

/// Pure safe state machine for iOS/iPadOS UIKit stylus, hover, gesture, and palm isolation.
#[derive(Clone, Debug, Default)]
pub struct UiKitInputState {
    samples: VecDeque<Sample>,
    active_pencil_id: Option<u64>,
    hovering: bool,
    pointer_kind: InputDeviceClass,
    pressure_norm: PressureNormalizer,
    barrel_tap_count: u32,
    secondary_tap_count: u32,
    had_contact_in_frame: bool,
}

impl UiKitInputState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles a `UIHoverGestureRecognizer` proximity update for a hovering active stylus.
    pub fn on_pencil_hover(&mut self, hovering: bool) {
        self.hovering = hovering;
        if hovering {
            self.pointer_kind = InputDeviceClass::Stylus;
        } else if self.active_pencil_id.is_none() {
            self.pressure_norm.on_proximity_exit();
            if self.pointer_kind == InputDeviceClass::Stylus {
                self.pointer_kind = InputDeviceClass::Unknown;
            }
        }
    }

    /// Handles a discrete `UIPencilInteraction` double-tap (Side Button 1) or squeeze (Side Button 2).
    pub fn on_pencil_gesture(&mut self, gesture: UiPencilGesture) {
        match gesture {
            UiPencilGesture::DoubleTap => {
                self.barrel_tap_count = self.barrel_tap_count.saturating_add(1);
            }
            UiPencilGesture::Squeeze => {
                self.secondary_tap_count = self.secondary_tap_count.saturating_add(1);
            }
        }
    }

    /// Processes a raw `UITouch` event. Returns `true` when the touch belongs to the active stylus
    /// and should be routed directly to drawing/UI, or `false` when it is a non-pen contact.
    pub fn on_touch(&mut self, raw: RawUiTouch) -> bool {
        let class = raw.touch_type.to_device_class();
        if class != InputDeviceClass::Stylus {
            if !self.pen_in_proximity() {
                self.pointer_kind = class;
            }
            return false;
        }

        self.pointer_kind = InputDeviceClass::Stylus;
        let has_pressure = raw.max_force.is_finite() && raw.max_force > 0.0;
        self.pressure_norm.set_advertises_pressure(has_pressure);
        let normalized_raw = if has_pressure && raw.force.is_finite() {
            Some((raw.force / raw.max_force).clamp(0.0, 1.0))
        } else {
            None
        };

        match raw.phase {
            UiTouchPhase::Began => {
                self.active_pencil_id = Some(raw.touch_id);
                self.had_contact_in_frame = true;
                let p = self.pressure_norm.normalize_contact(normalized_raw, true);
                self.push_sample_from_touch(&raw, p);
            }
            UiTouchPhase::Moved | UiTouchPhase::Stationary => {
                self.active_pencil_id = Some(raw.touch_id);
                self.had_contact_in_frame = true;
                let p = self.pressure_norm.normalize_contact(normalized_raw, false);
                self.push_sample_from_touch(&raw, p);
            }
            UiTouchPhase::Ended => {
                if self.active_pencil_id == Some(raw.touch_id) {
                    self.active_pencil_id = None;
                }
                self.had_contact_in_frame = true;
                self.pressure_norm.on_contact_end();
            }
            UiTouchPhase::Cancelled => {
                if self.active_pencil_id == Some(raw.touch_id) {
                    self.active_pencil_id = None;
                }
                self.hovering = false;
                self.pressure_norm.on_proximity_exit();
                self.pointer_kind = InputDeviceClass::Unknown;
            }
        }
        true
    }

    pub fn on_app_backgrounded(&mut self) {
        self.active_pencil_id = None;
        self.hovering = false;
        self.pressure_norm.on_proximity_exit();
        self.pointer_kind = InputDeviceClass::Unknown;
    }

    fn push_sample_from_touch(&mut self, raw: &RawUiTouch, pressure: f32) {
        let (tilt_x, tilt_y) = altitude_azimuth_to_xy_deg(raw.altitude_rad, raw.azimuth_rad);
        let rotation = raw
            .roll_rad
            .filter(|r| r.is_finite())
            .map_or(0.0, |r| sanitize_rotation_deg(r.to_degrees()));
        let sample = Sample {
            x_px: raw
                .x_pt
                .is_finite()
                .then_some(raw.x_pt.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32),
            y_px: raw
                .y_pt
                .is_finite()
                .then_some(raw.y_pt.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32),
            pressure,
            tilt_x,
            tilt_y,
            rotation,
            eraser: false,
            barrel: false,
            barrel_secondary: false,
            time_ms: raw.time_ms.filter(|t| t.is_finite() && *t >= 0.0),
        }
        .sanitized();
        if self.samples.len() >= MAX_QUEUED_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn drain_samples(&mut self) -> Vec<Sample> {
        self.samples.drain(..).collect()
    }

    #[must_use]
    pub const fn pen_pointer_id(&self) -> Option<u64> {
        self.active_pencil_id
    }

    #[must_use]
    pub const fn pen_in_proximity(&self) -> bool {
        self.hovering || self.active_pencil_id.is_some()
    }

    #[must_use]
    pub const fn pen_in_contact(&self) -> bool {
        self.active_pencil_id.is_some()
    }

    #[must_use]
    pub const fn pointer_device_kind(&self) -> InputDeviceClass {
        self.pointer_kind
    }

    pub fn take_barrel_tap_gesture_count(&mut self) -> u32 {
        std::mem::take(&mut self.barrel_tap_count)
    }

    pub fn take_secondary_barrel_tap_gesture_count(&mut self) -> u32 {
        std::mem::take(&mut self.secondary_tap_count)
    }

    pub fn take_had_contact_in_frame(&mut self) -> bool {
        std::mem::take(&mut self.had_contact_in_frame)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_3};

    #[test]
    fn uikit_pencil_isolates_palm_trackpad_and_maps_independent_gestures() {
        let mut st = UiKitInputState::new();

        // Trackpad pointer is classified as Touchpad.
        assert!(!st.on_touch(RawUiTouch {
            touch_id: 1,
            touch_type: UiTouchType::IndirectPointer,
            phase: UiTouchPhase::Began,
            ..Default::default()
        }));
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Touchpad);

        // Pencil hover sets Stylus proximity; palm touch cannot steal device class.
        st.on_pencil_hover(true);
        assert!(st.pen_in_proximity());
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Stylus);
        assert!(!st.on_touch(RawUiTouch {
            touch_id: 2,
            touch_type: UiTouchType::Direct,
            phase: UiTouchPhase::Began,
            ..Default::default()
        }));
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Stylus);

        // Native pressure & altitude/azimuth tilt decode cleanly.
        assert!(st.on_touch(RawUiTouch {
            touch_id: 9,
            touch_type: UiTouchType::Pencil,
            phase: UiTouchPhase::Began,
            x_pt: 120.0,
            y_pt: 240.0,
            force: 2.0,
            max_force: 4.0,
            altitude_rad: FRAC_PI_3,
            azimuth_rad: 0.0,
            roll_rad: Some(FRAC_PI_2),
            time_ms: Some(50.0),
        }));
        let s = st.drain_samples().pop().unwrap();
        assert!((s.pressure - 0.5).abs() < 1e-4);
        assert!((s.tilt_x - 30.0).abs() < 0.1);
        assert!((s.rotation - 90.0).abs() < 0.1);

        // DoubleTap -> Side Button 1 tap; Squeeze -> Side Button 2 tap (independent).
        st.on_pencil_gesture(UiPencilGesture::DoubleTap);
        st.on_pencil_gesture(UiPencilGesture::Squeeze);
        assert_eq!(st.take_barrel_tap_gesture_count(), 1);
        assert_eq!(st.take_secondary_barrel_tap_gesture_count(), 1);
    }

    #[test]
    fn uikit_non_pressure_stylus_uses_fallback_contingency_pressure() {
        let mut st = UiKitInputState::new();
        st.on_touch(RawUiTouch {
            touch_id: 3,
            touch_type: UiTouchType::Pencil,
            phase: UiTouchPhase::Began,
            force: 0.0,
            max_force: 0.0,
            ..Default::default()
        });
        let s = st.drain_samples().pop().unwrap();
        assert_eq!(s.pressure, crate::input::FALLBACK_CONTINGENCY_PRESSURE);
    }
}

//! Pure macOS AppKit `NSEvent` tablet, button, and pointer-isolation adapter (cross-platform tested).
//!
//! Normalizes `NSTabletProximity` / `NSTabletPoint` payloads, independent lateral stylus buttons
//! (`buttonMask` bits and `buttonNumber`), zero-pressure contingency, and `Stylus` vs `Touchpad`
//! vs `Mouse` device isolation without requiring Objective-C runtime calls.

use crate::input::{ButtonSignal, InputDeviceClass, PressureNormalizer, StylusButtonId};
use crate::{Sample, Update};

/// AppKit tablet button-mask bits (`NSEvent.buttonMask`).
pub const APPKIT_BTN_TIP_MASK: u32 = 1 << 0;
pub const APPKIT_BTN_PRIMARY_BARREL_MASK: u32 = 1 << 1;
pub const APPKIT_BTN_SECONDARY_BARREL_MASK: u32 = 1 << 2;
pub const APPKIT_BTN_TERTIARY_BARREL_MASK: u32 = 1 << 3;

/// Subset of macOS `NSEvent` tablet fields mapped safely without Objective-C runtime calls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppKitEvent {
    pub is_tablet_point: bool,
    pub is_tablet_proximity: bool,
    pub entering_proximity: bool,
    pub is_eraser_device: bool,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub rotation: f32,
    pub is_mouse_event: bool,
}

/// Extended macOS `NSEvent` snapshot carrying lateral button mask, button number, contact flag,
/// and trackpad subtype provenance for full device isolation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AppKitInputEvent {
    pub is_tablet_point: bool,
    pub is_tablet_proximity: bool,
    pub entering_proximity: bool,
    pub is_eraser_device: bool,
    pub is_mouse_event: bool,
    pub is_touchpad_gesture: bool,
    pub in_contact: bool,
    pub advertises_pressure: bool,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub rotation: f32,
    pub button_mask: u32,
    pub button_number: Option<i32>,
    pub button_pressed: Option<bool>,
    pub time_ms: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    eraser: bool,
    in_proximity: bool,
    in_contact: bool,
    barrel: bool,
    barrel_secondary: bool,
    priority_button: Option<StylusButtonId>,
    barrel_press_count: u32,
    secondary_barrel_press_count: u32,
    had_contact_in_frame: bool,
    pointer_kind: InputDeviceClass,
    pressure_norm: PressureNormalizer,
}

impl State {
    /// Legacy stateless point/proximity handler preserved for backward compatibility.
    pub fn handle(&mut self, ev: AppKitEvent) -> Update {
        if ev.is_tablet_proximity {
            self.in_proximity = ev.entering_proximity;
            self.eraser = ev.entering_proximity && ev.is_eraser_device;
            self.pointer_kind = if ev.entering_proximity {
                InputDeviceClass::Stylus
            } else {
                self.clear_active_buttons();
                InputDeviceClass::Unknown
            };
            if !ev.entering_proximity {
                self.in_contact = false;
                self.pressure_norm.on_proximity_exit();
                return Update::Set(None);
            }
            return Update::Keep;
        }
        if ev.is_tablet_point || (self.in_proximity && ev.is_mouse_event) {
            self.pointer_kind = InputDeviceClass::Stylus;
            return Update::Set(Some(
                Sample {
                    pressure: ev.pressure,
                    tilt_x: ev.tilt_x * 60.0,
                    tilt_y: -ev.tilt_y * 60.0,
                    rotation: ev.rotation,
                    eraser: self.eraser,
                    barrel: self.barrel,
                    barrel_secondary: self.barrel_secondary,
                    ..Default::default()
                }
                .sanitized(),
            ));
        }
        if ev.is_mouse_event {
            self.eraser = false;
            self.in_contact = false;
            self.clear_active_buttons();
            self.pointer_kind = InputDeviceClass::Mouse;
            return Update::Set(None);
        }
        Update::Keep
    }

    /// Processes an extended AppKit `NSEvent` snapshot with independent Side Button 1 / Side
    /// Button 2 decoding, zero-pressure contingency, and touchpad/mouse/stylus isolation.
    pub fn handle_extended(&mut self, ev: AppKitInputEvent) -> Update {
        if ev.is_tablet_proximity {
            self.in_proximity = ev.entering_proximity;
            self.eraser = ev.entering_proximity && ev.is_eraser_device;
            if ev.entering_proximity {
                self.pointer_kind = InputDeviceClass::Stylus;
                self.pressure_norm
                    .set_advertises_pressure(ev.advertises_pressure);
                return Update::Keep;
            }
            self.in_contact = false;
            self.clear_active_buttons();
            self.pressure_norm.on_proximity_exit();
            self.pointer_kind = InputDeviceClass::Unknown;
            return Update::Set(None);
        }

        if ev.is_touchpad_gesture && !self.in_proximity {
            self.pointer_kind = InputDeviceClass::Touchpad;
            return Update::Set(None);
        }

        if ev.is_tablet_point || (self.in_proximity && ev.is_mouse_event) {
            self.pointer_kind = InputDeviceClass::Stylus;
            let prev_primary = self.barrel;
            let prev_secondary = self.barrel_secondary;
            self.update_buttons(&ev);
            if !prev_primary && self.barrel {
                self.barrel_press_count = self.barrel_press_count.saturating_add(1);
            }
            if !prev_secondary && self.barrel_secondary {
                self.secondary_barrel_press_count =
                    self.secondary_barrel_press_count.saturating_add(1);
            }

            let tip_down = ev.in_contact || (ev.button_mask & APPKIT_BTN_TIP_MASK) != 0;
            let was_in_contact = self.in_contact;
            self.in_contact = tip_down;
            if !tip_down {
                if was_in_contact {
                    self.had_contact_in_frame = true;
                    self.pressure_norm.on_contact_end();
                }
                return Update::Keep;
            }

            self.had_contact_in_frame = true;
            self.pressure_norm
                .set_advertises_pressure(ev.advertises_pressure);
            let raw_p = ev.pressure.is_finite().then_some(ev.pressure);
            let norm_p = self.pressure_norm.normalize_contact(raw_p, !was_in_contact);
            return Update::Set(Some(
                Sample {
                    x_px: None,
                    y_px: None,
                    pressure: norm_p,
                    tilt_x: ev.tilt_x * 60.0,
                    tilt_y: -ev.tilt_y * 60.0,
                    rotation: ev.rotation,
                    eraser: self.eraser,
                    barrel: self.barrel,
                    barrel_secondary: self.barrel_secondary,
                    time_ms: ev.time_ms,
                }
                .sanitized(),
            ));
        }

        if ev.is_mouse_event {
            self.eraser = false;
            self.in_contact = false;
            self.clear_active_buttons();
            self.pointer_kind = InputDeviceClass::Mouse;
            return Update::Set(None);
        }
        Update::Keep
    }

    pub fn on_window_focus_lost(&mut self) {
        self.in_proximity = false;
        self.in_contact = false;
        self.eraser = false;
        self.clear_active_buttons();
        self.pressure_norm.on_proximity_exit();
        self.pointer_kind = InputDeviceClass::Unknown;
    }

    fn clear_active_buttons(&mut self) {
        self.barrel = false;
        self.barrel_secondary = false;
        self.priority_button = None;
    }

    fn update_buttons(&mut self, ev: &AppKitInputEvent) {
        let transition = match (ev.button_number, ev.button_pressed) {
            (Some(1), Some(down)) => Some((StylusButtonId::PrimaryBarrel, down)),
            (Some(2..=4), Some(down)) => Some((StylusButtonId::SecondaryBarrel, down)),
            _ => None,
        };
        let explicit_secondary = (ev.button_mask
            & (APPKIT_BTN_SECONDARY_BARREL_MASK | APPKIT_BTN_TERTIARY_BARREL_MASK))
            != 0
            || matches!(transition, Some((StylusButtonId::SecondaryBarrel, true)));
        let explicit_primary = matches!(transition, Some((StylusButtonId::PrimaryBarrel, true)));
        let compat_primary = (ev.button_mask & APPKIT_BTN_PRIMARY_BARREL_MASK) != 0;

        let resolved = ButtonSignal {
            explicit_primary,
            explicit_secondary,
            explicit_eraser: self.eraser,
            compat_primary,
            compat_secondary: false,
            transition,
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

    #[must_use]
    pub const fn pen_in_proximity(&self) -> bool {
        self.in_proximity
    }

    #[must_use]
    pub const fn pen_in_contact(&self) -> bool {
        self.in_contact
    }

    #[must_use]
    pub const fn pointer_device_kind(&self) -> InputDeviceClass {
        self.pointer_kind
    }

    #[must_use]
    pub const fn pen_end(&self) -> Option<bool> {
        if self.in_proximity {
            Some(self.eraser)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn is_barrel_button_down(&self) -> bool {
        self.barrel
    }

    #[must_use]
    pub const fn is_secondary_barrel_button_down(&self) -> bool {
        self.barrel_secondary
    }

    #[must_use]
    pub const fn priority_button(&self) -> Option<StylusButtonId> {
        self.priority_button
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
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn appkit_proximity_and_point_normalize() {
        let mut st = State::default();
        assert_eq!(
            st.handle(AppKitEvent {
                is_tablet_point: false,
                is_tablet_proximity: true,
                entering_proximity: true,
                is_eraser_device: true,
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                rotation: 0.0,
                is_mouse_event: false,
            }),
            Update::Keep
        );
        let u = st.handle(AppKitEvent {
            is_tablet_point: true,
            is_tablet_proximity: false,
            entering_proximity: false,
            is_eraser_device: false,
            pressure: 0.75,
            tilt_x: 0.5,
            tilt_y: -0.5,
            rotation: 45.0,
            is_mouse_event: false,
        });
        assert!(
            matches!(u, Update::Set(Some(s)) if (s.pressure - 0.75).abs() < 1e-6 && s.eraser && (s.tilt_x - 30.0).abs() < 1e-6)
        );
    }

    #[test]
    fn appkit_extended_separates_side_buttons_touchpad_and_zero_pressure_fallback() {
        let mut st = State::default();
        st.handle_extended(AppKitInputEvent {
            is_touchpad_gesture: true,
            ..Default::default()
        });
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Touchpad);

        st.handle_extended(AppKitInputEvent {
            is_tablet_proximity: true,
            entering_proximity: true,
            advertises_pressure: false,
            ..Default::default()
        });
        assert_eq!(st.pointer_device_kind(), InputDeviceClass::Stylus);

        // Secondary barrel pressed with mirrored primary barrel bit -> only Secondary fires!
        let u = st.handle_extended(AppKitInputEvent {
            is_tablet_point: true,
            in_contact: true,
            advertises_pressure: false,
            pressure: 0.0,
            button_mask: APPKIT_BTN_TIP_MASK
                | APPKIT_BTN_PRIMARY_BARREL_MASK
                | APPKIT_BTN_SECONDARY_BARREL_MASK,
            button_number: Some(2),
            button_pressed: Some(true),
            time_ms: Some(120.0),
            ..Default::default()
        });
        let Update::Set(Some(s)) = u else {
            panic!("expected stylus sample");
        };
        assert_eq!(s.pressure, crate::input::FALLBACK_CONTINGENCY_PRESSURE);
        assert!(!st.is_barrel_button_down());
        assert!(st.is_secondary_barrel_button_down());
        assert_eq!(st.priority_button(), Some(StylusButtonId::SecondaryBarrel));
        assert_eq!(st.take_barrel_press_count(), 0);
        assert_eq!(st.take_secondary_barrel_press_count(), 1);
    }
}

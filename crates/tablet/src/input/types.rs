//! Core cross-platform input types, device origin classification, and button signal decoding.

/// Authoritative physical origin class of an input event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InputDeviceClass {
    #[default]
    Unknown,
    /// Active or passive stylus / pen digitizer (including inverted eraser end).
    Stylus,
    /// Capacitive direct touchscreen finger or resting palm contact.
    Touch,
    /// Discrete pointing mouse.
    Mouse,
    /// Integrated or external multi-touch trackpad / touchpad.
    Touchpad,
    /// Isometric pointing stick / trackpoint.
    Trackpoint,
}

impl InputDeviceClass {
    #[must_use]
    pub const fn is_stylus(self) -> bool {
        matches!(self, Self::Stylus)
    }

    #[must_use]
    pub const fn is_touch(self) -> bool {
        matches!(self, Self::Touch)
    }

    #[must_use]
    pub const fn is_mouse(self) -> bool {
        matches!(self, Self::Mouse)
    }

    #[must_use]
    pub const fn is_indirect_non_mouse_pointer(self) -> bool {
        matches!(self, Self::Touchpad | Self::Trackpoint)
    }

    /// True when this device class must not trigger pen-exclusive canvas tools while
    /// stylus-only / palm-rejection isolation is active.
    ///
    /// Discrete `Mouse` remains allowed so desktop mouse workflows never regress.
    #[must_use]
    pub const fn is_blocked_for_stylus_only_drawing(self) -> bool {
        matches!(self, Self::Touch | Self::Touchpad | Self::Trackpoint)
    }

    /// Classifies an OS hardware device name (Linux sysfs, XInput2, HID product strings)
    /// into a deterministic [`InputDeviceClass`].
    #[must_use]
    pub fn classify_device_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let has_word = |needle: &str| {
            lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|tok| tok == needle)
        };

        if lower.contains("stylus")
            || lower.contains("eraser")
            || lower.contains("pencil")
            || has_word("pen")
            || lower.contains("digitizer pen")
        {
            return Self::Stylus;
        }
        if lower.contains("trackpoint")
            || lower.contains("pointing stick")
            || lower.contains("pointstick")
            || lower.contains("dualpoint stick")
        {
            return Self::Trackpoint;
        }
        if lower.contains("touchpad")
            || lower.contains("trackpad")
            || lower.contains("clickpad")
            || lower.contains("synaptics")
            || (lower.contains("glidepoint") && !lower.contains("stylus"))
            || (lower.contains("elan") && lower.contains("pad") && !lower.contains("stylus"))
        {
            return Self::Touchpad;
        }
        if lower.contains("touchscreen")
            || lower.contains("touch screen")
            || lower.contains("multitouch")
            || lower.contains("finger")
            || (lower.contains("touch") && !lower.contains("mouse"))
        {
            return Self::Touch;
        }
        if lower.contains("mouse") || lower.contains("trackball") {
            return Self::Mouse;
        }
        Self::Unknown
    }
}

/// Physical end of a stylus interacting with the digitizer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StylusTipKind {
    #[default]
    Pen,
    Eraser,
}

/// Independent physical control on a stylus body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StylusButtonId {
    /// Side Button 1 (`Primary Barrel`).
    PrimaryBarrel,
    /// Side Button 2 (`Secondary Barrel`).
    SecondaryBarrel,
    /// Inverted eraser end or dedicated tail eraser switch (`Inverted Tip`).
    EraserEnd,
}

/// Lifecycle phase of a pointer or stylus contact stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ContactPhase {
    HoverEnter,
    #[default]
    HoverMove,
    HoverExit,
    Down,
    Move,
    Up,
    Cancel,
}

impl ContactPhase {
    #[must_use]
    pub const fn is_contact(self) -> bool {
        matches!(self, Self::Down | Self::Move)
    }

    #[must_use]
    pub const fn is_hover(self) -> bool {
        matches!(self, Self::HoverEnter | Self::HoverMove)
    }

    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Up | Self::Cancel | Self::HoverExit)
    }
}

/// Raw button evidence extracted by a platform adapter from bitmasks, transition indices,
/// and native OS key/evdev/HID codes.
///
/// Separating explicit stylus signals from compatibility mouse-button aliases guarantees
/// that Side Button 2 (`Secondary Barrel`) never falls back into Side Button 1 (`Primary Barrel`)
/// when a driver mirrors legacy right-click or generic barrel flags alongside a secondary bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonSignal {
    /// Unambiguous primary side button signal (`BTN_STYLUS`, `BUTTON_STYLUS_PRIMARY`,
    /// `KEYCODE_STYLUS_BUTTON_PRIMARY`, Win32 `POINTER_CHANGE_SECONDBUTTON_DOWN`, etc.).
    pub explicit_primary: bool,
    /// Unambiguous secondary side button signal (`BTN_STYLUS2`, `BTN_STYLUS3`,
    /// `BUTTON_STYLUS_SECONDARY`, `KEYCODE_STYLUS_BUTTON_SECONDARY`, Win32
    /// `POINTER_FLAG_THIRDBUTTON | FOURTHBUTTON | FIFTHBUTTON`, W3C `buttons & (4|8|16)`).
    pub explicit_secondary: bool,
    /// Inverted eraser end or tail eraser switch (`BTN_TOOL_RUBBER`, `TOOL_TYPE_ERASER`,
    /// `PEN_FLAG_INVERTED | PEN_FLAG_ERASER`, W3C `buttons & 32`).
    pub explicit_eraser: bool,
    /// Compatibility primary alias that some drivers assert even during secondary presses
    /// (`BTN_RIGHT`, `BTN_SIDE`, `BUTTON_SECONDARY`, `BUTTON_BACK`, `PEN_FLAG_BARREL`,
    /// `POINTER_FLAG_SECONDBUTTON`, W3C `buttons & 2`).
    pub compat_primary: bool,
    /// Compatibility secondary alias (`BTN_MIDDLE`, `BTN_EXTRA`, `BUTTON_TERTIARY`,
    /// `BUTTON_FORWARD`).
    pub compat_secondary: bool,
    /// Exact single-button transition reported by the platform (`actionButton`, `button`,
    /// `button_change_type`, evdev `button` event, or `buttonNumber`), when available.
    pub transition: Option<(StylusButtonId, bool)>,
}

/// Disambiguated physical button state produced by [`ButtonSignal::resolve`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolvedButtons {
    pub primary: bool,
    pub secondary: bool,
    pub eraser: bool,
    pub transition: Option<(StylusButtonId, bool)>,
}

impl ButtonSignal {
    /// Resolves raw bitmasks, transition indices, and compatibility aliases without letting
    /// Side Button 2 collide into Side Button 1.
    #[must_use]
    pub const fn resolve(self) -> ResolvedButtons {
        let primary_up_tr = matches!(
            self.transition,
            Some((StylusButtonId::PrimaryBarrel, false))
        );
        let secondary_up_tr = matches!(
            self.transition,
            Some((StylusButtonId::SecondaryBarrel, false))
        );
        let eraser_down_tr = matches!(self.transition, Some((StylusButtonId::EraserEnd, true)));
        let eraser_up_tr = matches!(self.transition, Some((StylusButtonId::EraserEnd, false)));

        let secondary = if secondary_up_tr && !self.explicit_secondary && !self.compat_secondary {
            false
        } else {
            self.explicit_secondary || (!self.explicit_primary && self.compat_secondary)
        };

        let primary = if primary_up_tr && !self.explicit_primary && !self.compat_primary {
            false
        } else {
            self.explicit_primary || (!self.explicit_secondary && self.compat_primary)
        };

        let eraser = if eraser_up_tr && !self.explicit_eraser {
            false
        } else {
            self.explicit_eraser || eraser_down_tr
        };

        ResolvedButtons {
            primary,
            secondary,
            eraser,
            transition: self.transition,
        }
    }
}

/// Platform-agnostic routing decision produced by device isolation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputRouteDecision {
    /// Event may draw on the canvas and interact with UI widgets normally.
    AllowCanvasAndUi,
    /// Event may interact with UI widgets and canvas navigation (pan/zoom/gestures)
    /// without firing pen-exclusive drawing tools.
    UiAndNavigationOnly,
    /// Event is suppressed (resting palm or foreign pointer interference during active stylus).
    Suppressed,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn device_name_classification_isolates_pen_touchpad_trackpoint_touch_and_mouse() {
        assert_eq!(
            InputDeviceClass::classify_device_name("Wacom quicki2c-hid 056A:53F5 Pen"),
            InputDeviceClass::Stylus
        );
        assert_eq!(
            InputDeviceClass::classify_device_name("Wacom HID 524F Eraser"),
            InputDeviceClass::Stylus
        );
        assert_eq!(
            InputDeviceClass::classify_device_name("TPPS/2 Elan TrackPoint"),
            InputDeviceClass::Trackpoint
        );
        assert_eq!(
            InputDeviceClass::classify_device_name("SYNA8016:00 06CB:CEB3 Touchpad"),
            InputDeviceClass::Touchpad
        );
        assert_eq!(
            InputDeviceClass::classify_device_name("Wacom HID 524F Finger"),
            InputDeviceClass::Touch
        );
        assert_eq!(
            InputDeviceClass::classify_device_name("ELAN9008:00 04F3:2D4B Touchscreen"),
            InputDeviceClass::Touch
        );
        assert_eq!(
            InputDeviceClass::classify_device_name("Logitech USB Optical Mouse"),
            InputDeviceClass::Mouse
        );
    }

    #[test]
    fn secondary_barrel_suppresses_compat_primary_collision() {
        // Real driver scenario: BTN_STYLUS2 / BUTTON_STYLUS_SECONDARY / THIRDBUTTON reported
        // alongside mirrored compat BTN_RIGHT / BUTTON_SECONDARY / PEN_FLAG_BARREL.
        let resolved = ButtonSignal {
            explicit_secondary: true,
            compat_primary: true,
            transition: Some((StylusButtonId::SecondaryBarrel, true)),
            ..Default::default()
        }
        .resolve();
        assert!(!resolved.primary);
        assert!(resolved.secondary);
        assert!(!resolved.eraser);
    }

    #[test]
    fn legacy_compat_primary_still_works_when_no_secondary_is_present() {
        let resolved = ButtonSignal {
            compat_primary: true,
            ..Default::default()
        }
        .resolve();
        assert!(resolved.primary);
        assert!(!resolved.secondary);
    }

    #[test]
    fn simultaneous_explicit_primary_and_secondary_stay_independent() {
        let resolved = ButtonSignal {
            explicit_primary: true,
            explicit_secondary: true,
            transition: Some((StylusButtonId::SecondaryBarrel, true)),
            ..Default::default()
        }
        .resolve();
        assert!(resolved.primary);
        assert!(resolved.secondary);
        assert_eq!(
            resolved.transition,
            Some((StylusButtonId::SecondaryBarrel, true))
        );
    }
}

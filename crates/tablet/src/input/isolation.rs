//! Strict device-origin isolation arbitrator separating Stylus, Touch, Mouse, Touchpad, and Trackpoint.

use super::types::{ContactPhase, InputDeviceClass, InputRouteDecision};

/// Post-lift palm rejection grace window (milliseconds) for capacitive touch contacts.
pub const POST_STYLUS_TOUCH_GRACE_MS: f64 = 150.0;

/// Post-pen suppression grace window (milliseconds) for stray mouse/touchpad/trackpoint movement.
pub const POST_STYLUS_POINTER_GRACE_MS: f64 = 80.0;

/// Maximum hover silence before a stale proximity flag expires automatically.
pub const STALE_STYLUS_HOVER_MS: f64 = 1500.0;

/// Policy governing how non-pen devices are routed when the stylus is idle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceIsolationPolicy {
    pub stylus_only_drawing: bool,
}

/// Pure device-isolation arbitrator shared across all platform adapters and UI shells.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeviceIsolationRouter {
    stylus_in_proximity: bool,
    stylus_in_contact: bool,
    last_stylus_activity_ms: Option<f64>,
    last_stylus_lift_ms: Option<f64>,
    active_device: InputDeviceClass,
}

impl DeviceIsolationRouter {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stylus_in_proximity: false,
            stylus_in_contact: false,
            last_stylus_activity_ms: None,
            last_stylus_lift_ms: None,
            active_device: InputDeviceClass::Unknown,
        }
    }

    #[must_use]
    pub const fn active_device(&self) -> InputDeviceClass {
        self.active_device
    }

    #[must_use]
    pub const fn stylus_in_proximity(&self) -> bool {
        self.stylus_in_proximity || self.stylus_in_contact
    }

    #[must_use]
    pub const fn stylus_in_contact(&self) -> bool {
        self.stylus_in_contact
    }

    /// Resets transient proximity/contact state on window blur or lifecycle pause.
    pub fn on_focus_lost(&mut self) {
        self.stylus_in_proximity = false;
        self.stylus_in_contact = false;
        self.last_stylus_activity_ms = None;
        self.last_stylus_lift_ms = None;
        self.active_device = InputDeviceClass::Unknown;
    }

    fn expire_stale_hover(&mut self, now_ms: Option<f64>) {
        if self.stylus_in_contact || !self.stylus_in_proximity {
            return;
        }
        let Some(now) = now_ms.filter(|t| t.is_finite() && *t >= 0.0) else {
            return;
        };
        let stale = self
            .last_stylus_activity_ms
            .is_some_and(|last| now < last || (now - last) > STALE_STYLUS_HOVER_MS);
        if stale {
            self.stylus_in_proximity = false;
            if self.active_device == InputDeviceClass::Stylus {
                self.active_device = InputDeviceClass::Unknown;
            }
        }
    }

    fn within_grace(since_ms: Option<f64>, now_ms: Option<f64>, window_ms: f64) -> bool {
        match (
            since_ms.filter(|t| t.is_finite()),
            now_ms.filter(|t| t.is_finite()),
        ) {
            (Some(since), Some(now)) => now >= since && (now - since) <= window_ms,
            _ => false,
        }
    }

    /// Evaluates one classified platform input event and returns its strict routing decision.
    pub fn route(
        &mut self,
        device: InputDeviceClass,
        phase: ContactPhase,
        time_ms: Option<f64>,
        policy: DeviceIsolationPolicy,
    ) -> InputRouteDecision {
        let clean_time = time_ms.filter(|t| t.is_finite() && *t >= 0.0);
        self.expire_stale_hover(clean_time);

        if device == InputDeviceClass::Stylus {
            return self.route_stylus(phase, clean_time);
        }

        // While the stylus is actively hovering or touching the digitizer, suppress all foreign
        // touch, touchpad, trackpoint, and stray pointer events so palm/wrist bumps never misfire.
        if self.stylus_in_proximity() {
            return InputRouteDecision::Suppressed;
        }

        if device == InputDeviceClass::Touch {
            if Self::within_grace(
                self.last_stylus_lift_ms,
                clean_time,
                POST_STYLUS_TOUCH_GRACE_MS,
            ) {
                return InputRouteDecision::Suppressed;
            }
            self.active_device = InputDeviceClass::Touch;
            return if policy.stylus_only_drawing {
                InputRouteDecision::UiAndNavigationOnly
            } else {
                InputRouteDecision::AllowCanvasAndUi
            };
        }

        // Indirect pointers (Touchpad, Trackpoint) and discrete Mouse:
        // Suppress post-pen promoted/stray hover moves within the brief grace window, while
        // letting explicit clicks transition cleanly once stylus proximity has ended.
        let is_explicit_click = matches!(phase, ContactPhase::Down | ContactPhase::Up);
        if !is_explicit_click
            && Self::within_grace(
                self.last_stylus_activity_ms,
                clean_time,
                POST_STYLUS_POINTER_GRACE_MS,
            )
        {
            return InputRouteDecision::Suppressed;
        }

        self.active_device = device;
        if policy.stylus_only_drawing && device.is_blocked_for_stylus_only_drawing() {
            InputRouteDecision::UiAndNavigationOnly
        } else {
            InputRouteDecision::AllowCanvasAndUi
        }
    }

    fn route_stylus(&mut self, phase: ContactPhase, time_ms: Option<f64>) -> InputRouteDecision {
        self.active_device = InputDeviceClass::Stylus;
        if let Some(t) = time_ms {
            self.last_stylus_activity_ms = Some(t);
        }
        match phase {
            ContactPhase::HoverEnter | ContactPhase::HoverMove => {
                self.stylus_in_proximity = true;
            }
            ContactPhase::Down | ContactPhase::Move => {
                self.stylus_in_proximity = true;
                self.stylus_in_contact = true;
            }
            ContactPhase::Up => {
                self.stylus_in_contact = false;
                self.last_stylus_lift_ms = time_ms;
            }
            ContactPhase::Cancel => {
                self.stylus_in_contact = false;
                self.stylus_in_proximity = false;
                self.last_stylus_lift_ms = time_ms;
                self.active_device = InputDeviceClass::Unknown;
            }
            ContactPhase::HoverExit => {
                self.stylus_in_contact = false;
                self.stylus_in_proximity = false;
                self.active_device = InputDeviceClass::Unknown;
            }
        }
        // Stylus is never downgraded to generic pointer and always interacts with both canvas & UI.
        InputRouteDecision::AllowCanvasAndUi
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn stylus_is_never_downgraded_and_suppresses_palm_touchpad_and_trackpoint() {
        let mut router = DeviceIsolationRouter::new();
        let stylus_only = DeviceIsolationPolicy {
            stylus_only_drawing: true,
        };

        assert_eq!(
            router.route(
                InputDeviceClass::Stylus,
                ContactPhase::HoverEnter,
                Some(100.0),
                stylus_only,
            ),
            InputRouteDecision::AllowCanvasAndUi
        );
        assert!(router.stylus_in_proximity());

        // Touch palm, touchpad brush, and trackpoint bump are strictly suppressed while pen hovers.
        for foreign in [
            InputDeviceClass::Touch,
            InputDeviceClass::Touchpad,
            InputDeviceClass::Trackpoint,
        ] {
            assert_eq!(
                router.route(foreign, ContactPhase::Down, Some(120.0), stylus_only),
                InputRouteDecision::Suppressed
            );
        }

        // Stylus lifts and exits proximity.
        router.route(
            InputDeviceClass::Stylus,
            ContactPhase::Down,
            Some(130.0),
            stylus_only,
        );
        router.route(
            InputDeviceClass::Stylus,
            ContactPhase::Up,
            Some(140.0),
            stylus_only,
        );
        router.route(
            InputDeviceClass::Stylus,
            ContactPhase::HoverExit,
            Some(145.0),
            stylus_only,
        );

        // Immediately after lift, palm touch is still suppressed by the 150ms grace window.
        assert_eq!(
            router.route(
                InputDeviceClass::Touch,
                ContactPhase::Down,
                Some(200.0),
                stylus_only,
            ),
            InputRouteDecision::Suppressed
        );

        // After grace expires: Touch, Touchpad, and Trackpoint stay UI/navigation-only in
        // stylus-only mode, while a discrete Mouse remains able to draw and click normally.
        assert_eq!(
            router.route(
                InputDeviceClass::Touch,
                ContactPhase::Down,
                Some(400.0),
                stylus_only,
            ),
            InputRouteDecision::UiAndNavigationOnly
        );
        assert_eq!(
            router.route(
                InputDeviceClass::Touchpad,
                ContactPhase::Down,
                Some(420.0),
                stylus_only,
            ),
            InputRouteDecision::UiAndNavigationOnly
        );
        assert_eq!(
            router.route(
                InputDeviceClass::Trackpoint,
                ContactPhase::Down,
                Some(440.0),
                stylus_only,
            ),
            InputRouteDecision::UiAndNavigationOnly
        );
        assert_eq!(
            router.route(
                InputDeviceClass::Mouse,
                ContactPhase::Down,
                Some(460.0),
                stylus_only,
            ),
            InputRouteDecision::AllowCanvasAndUi
        );
    }

    #[test]
    fn non_stylus_only_mode_preserves_full_touchpad_touch_and_mouse_drawing() {
        let mut router = DeviceIsolationRouter::new();
        let open_policy = DeviceIsolationPolicy {
            stylus_only_drawing: false,
        };
        for dev in [
            InputDeviceClass::Touch,
            InputDeviceClass::Touchpad,
            InputDeviceClass::Trackpoint,
            InputDeviceClass::Mouse,
        ] {
            assert_eq!(
                router.route(dev, ContactPhase::Down, Some(500.0), open_policy),
                InputRouteDecision::AllowCanvasAndUi
            );
        }
    }
}

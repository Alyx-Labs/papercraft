//! Platform-agnostic Input Abstraction Layer (IAL) core.
//!
//! Provides deterministic device-origin isolation, pressure normalization with zero-pressure
//! contingency, and independent side-button / contact-contingency state machines shared across
//! Android, iOS/iPadOS, Linux (Wayland/X11), Windows, macOS, and WebAssembly.

pub mod buttons;
pub mod isolation;
pub mod pressure;
pub mod types;

pub use buttons::{
    ButtonContingencyPhase, ButtonStepInput, ButtonStepOutput, CONTACT_ONSET_GRACE_MS,
    CONTACT_ONSET_MAX_TRAVEL_PX, StylusButtonStateMachine,
};
pub use isolation::{
    DeviceIsolationPolicy, DeviceIsolationRouter, POST_STYLUS_POINTER_GRACE_MS,
    POST_STYLUS_TOUCH_GRACE_MS, STALE_STYLUS_HOVER_MS,
};
pub use pressure::{
    FALLBACK_CONTINGENCY_PRESSURE, MIN_NATIVE_CONTACT_PRESSURE, PressureNormalizer,
    ZERO_PRESSURE_CONTINGENCY_STREAK, altitude_azimuth_to_xy_deg, sanitize_rotation_deg,
    sanitize_tilt_deg, spherical_tilt_to_xy_deg,
};
pub use types::{
    ButtonSignal, ContactPhase, InputDeviceClass, InputRouteDecision, ResolvedButtons,
    StylusButtonId, StylusTipKind,
};

use crate::Sample;

/// Normalized input event produced by any platform adapter for consumption by [`InputPipeline`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RawPlatformEvent {
    pub device: InputDeviceClass,
    pub phase: ContactPhase,
    pub pos: Option<[f32; 2]>,
    pub raw_pressure: Option<f32>,
    pub tilt_x_deg: f32,
    pub tilt_y_deg: f32,
    pub rotation_deg: f32,
    pub buttons: ButtonSignal,
    pub time_ms: Option<f64>,
    pub gesture_in_progress: bool,
}

/// Deterministic output frame emitted by [`InputPipeline::process`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProcessedInputEvent {
    pub device: InputDeviceClass,
    pub route: InputRouteDecision,
    pub tip_down: bool,
    pub sample: Option<Sample>,
    pub buttons: ButtonStepOutput,
}

/// Unified platform-agnostic input pipeline combining isolation, pressure normalization,
/// and independent stylus button state tracking.
#[derive(Clone, Copy, Debug, Default)]
pub struct InputPipeline {
    pub isolation: DeviceIsolationRouter,
    pub pressure: PressureNormalizer,
    pub buttons: StylusButtonStateMachine,
}

impl InputPipeline {
    #[must_use]
    pub const fn new(advertises_pressure: bool) -> Self {
        Self {
            isolation: DeviceIsolationRouter::new(),
            pressure: PressureNormalizer::new(advertises_pressure),
            buttons: StylusButtonStateMachine::new(),
        }
    }

    pub fn on_focus_lost(&mut self) {
        self.isolation.on_focus_lost();
        self.pressure.on_proximity_exit();
        self.buttons.reset();
    }

    pub fn process(
        &mut self,
        event: RawPlatformEvent,
        policy: DeviceIsolationPolicy,
    ) -> ProcessedInputEvent {
        let route = self
            .isolation
            .route(event.device, event.phase, event.time_ms, policy);

        if event.device != InputDeviceClass::Stylus {
            if !self.isolation.stylus_in_proximity() {
                self.buttons.reset();
            }
            return ProcessedInputEvent {
                device: event.device,
                route,
                tip_down: event.phase.is_contact(),
                sample: None,
                buttons: ButtonStepOutput::default(),
            };
        }

        let resolved = event.buttons.resolve();
        let in_contact = event.phase.is_contact();
        let in_proximity = self.isolation.stylus_in_proximity();

        match event.phase {
            ContactPhase::Up => self.pressure.on_contact_end(),
            ContactPhase::Cancel | ContactPhase::HoverExit => self.pressure.on_proximity_exit(),
            _ => {}
        }

        let button_out = self.buttons.step(ButtonStepInput {
            buttons: resolved,
            in_proximity,
            in_contact,
            gesture_in_progress: event.gesture_in_progress,
            pos: event.pos,
            time_ms: event.time_ms,
        });

        let sample = if in_contact {
            let p = self
                .pressure
                .normalize_contact(event.raw_pressure, event.phase == ContactPhase::Down);
            let x_px = event
                .pos
                .filter(|xy| xy[0].is_finite())
                .map(|xy| xy[0].round().clamp(i32::MIN as f32, i32::MAX as f32) as i32);
            let y_px = event
                .pos
                .filter(|xy| xy[1].is_finite())
                .map(|xy| xy[1].round().clamp(i32::MIN as f32, i32::MAX as f32) as i32);
            Some(
                Sample {
                    x_px,
                    y_px,
                    pressure: p,
                    tilt_x: sanitize_tilt_deg(event.tilt_x_deg),
                    tilt_y: sanitize_tilt_deg(event.tilt_y_deg),
                    rotation: sanitize_rotation_deg(event.rotation_deg),
                    eraser: button_out.eraser_held,
                    barrel: button_out.primary_held,
                    barrel_secondary: button_out.secondary_held,
                    time_ms: event.time_ms.filter(|t| t.is_finite() && *t >= 0.0),
                }
                .sanitized(),
            )
        } else {
            None
        };

        ProcessedInputEvent {
            device: InputDeviceClass::Stylus,
            route,
            tip_down: in_contact,
            sample,
            buttons: button_out,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_handles_zero_pressure_stylus_and_secondary_button_without_collision() {
        let mut pipe = InputPipeline::new(false);
        let policy = DeviceIsolationPolicy {
            stylus_only_drawing: true,
        };

        // Secondary barrel pressed during contact with 0.0 raw pressure and mirrored compat_primary.
        let out = pipe.process(
            RawPlatformEvent {
                device: InputDeviceClass::Stylus,
                phase: ContactPhase::Down,
                pos: Some([200.0, 150.0]),
                raw_pressure: Some(0.0),
                buttons: ButtonSignal {
                    explicit_secondary: true,
                    compat_primary: true,
                    transition: Some((StylusButtonId::SecondaryBarrel, true)),
                    ..Default::default()
                },
                time_ms: Some(100.0),
                ..Default::default()
            },
            policy,
        );

        assert_eq!(out.route, InputRouteDecision::AllowCanvasAndUi);
        assert!(out.tip_down);
        assert!(!out.buttons.primary_held);
        assert!(out.buttons.secondary_held);
        assert_eq!(
            out.buttons.active_hold_button,
            Some(StylusButtonId::SecondaryBarrel)
        );
        let sample = out.sample.unwrap();
        assert_eq!(sample.pressure, FALLBACK_CONTINGENCY_PRESSURE);
        assert!(!sample.barrel && sample.barrel_secondary);

        // Leaving proximity clears held buttons cleanly.
        let exit = pipe.process(
            RawPlatformEvent {
                device: InputDeviceClass::Stylus,
                phase: ContactPhase::HoverExit,
                time_ms: Some(120.0),
                ..Default::default()
            },
            policy,
        );
        assert!(!exit.buttons.secondary_held);
        assert_eq!(exit.buttons.active_hold_button, None);
    }
}

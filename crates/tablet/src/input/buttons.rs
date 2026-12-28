//! Independent stylus button state machine with contact/proximity-only contingency mode.
//!
//! Guarantees:
//! 1. Side Button 1 (`PrimaryBarrel`), Side Button 2 (`SecondaryBarrel`), and Eraser End
//!    (`EraserEnd`) remain completely independent and never cross-trigger.
//! 2. Hardware/drivers that only transmit barrel state during hover or tip contact activate
//!    temporary hold actions (such as `Eraser (Hold)` or `Pan Canvas (Hold)`) predictably —
//!    including rescuing newborn micro-strokes when the barrel bit arrives slightly after tip-down.
//! 3. Temporary hold states never lock or stay stuck: tip lift (after mid-stroke release),
//!    proximity exit, cancellation, focus loss, and device switch deterministically return to `Idle`.

use super::types::{ResolvedButtons, StylusButtonId};

/// Grace window after tip-down during which a delayed contact-only barrel press can cancel a
/// newborn micro-stroke and engage the button's hold tool cleanly.
pub const CONTACT_ONSET_GRACE_MS: f64 = 65.0;

/// Maximum tip displacement (logical pixels) allowed for newborn micro-stroke rescue.
pub const CONTACT_ONSET_MAX_TRAVEL_PX: f32 = 10.0;

/// Contingency lifecycle phase for hold-style stylus buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonContingencyPhase {
    #[default]
    Idle,
    /// Button is held while hovering in proximity before tip contact.
    HoverHeld { button: StylusButtonId },
    /// Button is held during active tip contact (including contact-only drivers).
    ContactHeld { button: StylusButtonId },
    /// Button released while tip stayed in contact; hold remains stable until lift/cancel.
    DeferredReleaseUntilLift { button: StylusButtonId },
}

impl ButtonContingencyPhase {
    #[must_use]
    pub const fn held_button(self) -> Option<StylusButtonId> {
        match self {
            Self::Idle => None,
            Self::HoverHeld { button }
            | Self::ContactHeld { button }
            | Self::DeferredReleaseUntilLift { button } => Some(button),
        }
    }
}

/// Per-frame context fed into [`StylusButtonStateMachine::step`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ButtonStepInput {
    pub buttons: ResolvedButtons,
    pub in_proximity: bool,
    pub in_contact: bool,
    pub gesture_in_progress: bool,
    pub pos: Option<[f32; 2]>,
    pub time_ms: Option<f64>,
}

/// Authoritative button output consumed by the tool/shortcut coordinator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonStepOutput {
    pub primary_held: bool,
    pub secondary_held: bool,
    pub eraser_held: bool,
    /// Currently prioritized physical button (most recently pressed / transitioned).
    pub priority_button: Option<StylusButtonId>,
    /// Effective button holding a temporary tool/pan action (including deferred release).
    pub active_hold_button: Option<StylusButtonId>,
    /// True on the frame a contact-only button asserted within the newborn-stroke grace window.
    pub rescue_newborn_stroke: bool,
    pub primary_rising_edge: bool,
    pub secondary_rising_edge: bool,
    pub phase: ButtonContingencyPhase,
}

/// Pure, platform-agnostic state machine for stylus lateral buttons and inverted eraser end.
#[derive(Clone, Copy, Debug, Default)]
pub struct StylusButtonStateMachine {
    prev_primary: bool,
    prev_secondary: bool,
    prev_eraser: bool,
    was_in_contact: bool,
    priority_button: Option<StylusButtonId>,
    phase: ButtonContingencyPhase,
    contact_down_ms: Option<f64>,
    contact_down_pos: Option<[f32; 2]>,
    contact_max_travel_px: f32,
}

impl StylusButtonStateMachine {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            prev_primary: false,
            prev_secondary: false,
            prev_eraser: false,
            was_in_contact: false,
            priority_button: None,
            phase: ButtonContingencyPhase::Idle,
            contact_down_ms: None,
            contact_down_pos: None,
            contact_max_travel_px: 0.0,
        }
    }

    #[must_use]
    pub const fn phase(&self) -> ButtonContingencyPhase {
        self.phase
    }

    #[must_use]
    pub const fn priority_button(&self) -> Option<StylusButtonId> {
        self.priority_button
    }

    /// Deterministically releases every held button and resets contingency state
    /// (called on focus loss, cancel, proximity exit, or device switch).
    pub fn reset(&mut self) {
        self.prev_primary = false;
        self.prev_secondary = false;
        self.prev_eraser = false;
        self.was_in_contact = false;
        self.priority_button = None;
        self.phase = ButtonContingencyPhase::Idle;
        self.clear_contact_onset();
    }

    fn clear_contact_onset(&mut self) {
        self.contact_down_ms = None;
        self.contact_down_pos = None;
        self.contact_max_travel_px = 0.0;
    }

    fn update_contact_onset(
        &mut self,
        in_contact: bool,
        pos: Option<[f32; 2]>,
        time_ms: Option<f64>,
    ) {
        if !in_contact {
            self.clear_contact_onset();
            return;
        }
        let clean_pos = pos.filter(|p| p[0].is_finite() && p[1].is_finite());
        let clean_time = time_ms.filter(|t| t.is_finite() && *t >= 0.0);
        if !self.was_in_contact {
            self.contact_down_ms = clean_time;
            self.contact_down_pos = clean_pos;
            self.contact_max_travel_px = 0.0;
        } else if let (Some(start), Some(cur)) = (self.contact_down_pos, clean_pos) {
            let dist = (cur[0] - start[0]).hypot(cur[1] - start[1]);
            if dist.is_finite() && dist > self.contact_max_travel_px {
                self.contact_max_travel_px = dist;
            }
        }
    }

    fn is_within_contact_onset_grace(&self, time_ms: Option<f64>) -> bool {
        if self.contact_max_travel_px > CONTACT_ONSET_MAX_TRAVEL_PX {
            return false;
        }
        match (self.contact_down_ms, time_ms.filter(|t| t.is_finite())) {
            (Some(start), Some(now)) => now >= start && (now - start) <= CONTACT_ONSET_GRACE_MS,
            _ => true,
        }
    }

    fn update_priority_button(
        &mut self,
        buttons: ResolvedButtons,
        primary_edge: bool,
        secondary_edge: bool,
        eraser_edge: bool,
    ) {
        if buttons.eraser
            && (eraser_edge || self.priority_button == Some(StylusButtonId::EraserEnd))
        {
            self.priority_button = Some(StylusButtonId::EraserEnd);
            return;
        }
        if let Some((btn, true)) = buttons.transition
            && is_button_down(buttons, btn)
        {
            self.priority_button = Some(btn);
            return;
        }
        if secondary_edge && buttons.secondary {
            self.priority_button = Some(StylusButtonId::SecondaryBarrel);
            return;
        }
        if primary_edge && buttons.primary {
            self.priority_button = Some(StylusButtonId::PrimaryBarrel);
            return;
        }
        if let Some(cur) = self.priority_button
            && is_button_down(buttons, cur)
        {
            return;
        }
        self.priority_button = if buttons.eraser {
            Some(StylusButtonId::EraserEnd)
        } else if buttons.secondary {
            Some(StylusButtonId::SecondaryBarrel)
        } else if buttons.primary {
            Some(StylusButtonId::PrimaryBarrel)
        } else {
            None
        };
    }

    /// Advances the button and contingency state machine by one normalized input step.
    pub fn step(&mut self, input: ButtonStepInput) -> ButtonStepOutput {
        let buttons = if !input.in_proximity && !input.in_contact {
            ResolvedButtons::default()
        } else {
            input.buttons
        };

        let primary_edge = !self.prev_primary && buttons.primary;
        let secondary_edge = !self.prev_secondary && buttons.secondary;
        let eraser_edge = !self.prev_eraser && buttons.eraser;

        self.update_contact_onset(input.in_contact, input.pos, input.time_ms);
        self.update_priority_button(buttons, primary_edge, secondary_edge, eraser_edge);

        let mut rescue_newborn_stroke = false;
        let active_physical = self.priority_button;

        if !input.in_proximity && !input.in_contact {
            self.phase = ButtonContingencyPhase::Idle;
        } else {
            match self.phase {
                ButtonContingencyPhase::Idle => {
                    if let Some(btn) = active_physical {
                        if input.in_contact {
                            if input.gesture_in_progress {
                                if (primary_edge || secondary_edge || eraser_edge)
                                    && self.is_within_contact_onset_grace(input.time_ms)
                                {
                                    rescue_newborn_stroke = true;
                                    self.phase =
                                        ButtonContingencyPhase::ContactHeld { button: btn };
                                }
                            } else {
                                self.phase = ButtonContingencyPhase::ContactHeld { button: btn };
                            }
                        } else {
                            self.phase = ButtonContingencyPhase::HoverHeld { button: btn };
                        }
                    }
                }
                ButtonContingencyPhase::HoverHeld { button } => {
                    if let Some(btn) = active_physical {
                        self.phase = if input.in_contact {
                            ButtonContingencyPhase::ContactHeld { button: btn }
                        } else {
                            ButtonContingencyPhase::HoverHeld { button: btn }
                        };
                    } else if input.in_contact && input.gesture_in_progress {
                        // Proximity-only hardware dropped the barrel signal right as contact
                        // started: keep the active hold tool steady until the stroke lifts.
                        self.phase = ButtonContingencyPhase::DeferredReleaseUntilLift { button };
                    } else {
                        self.phase = ButtonContingencyPhase::Idle;
                    }
                }
                ButtonContingencyPhase::ContactHeld { button } => {
                    if let Some(btn) = active_physical {
                        if input.in_contact {
                            if !input.gesture_in_progress || btn == button {
                                self.phase = ButtonContingencyPhase::ContactHeld { button: btn };
                            }
                        } else {
                            self.phase = ButtonContingencyPhase::HoverHeld { button: btn };
                        }
                    } else if input.in_contact && input.gesture_in_progress {
                        self.phase = ButtonContingencyPhase::DeferredReleaseUntilLift { button };
                    } else {
                        self.phase = ButtonContingencyPhase::Idle;
                    }
                }
                ButtonContingencyPhase::DeferredReleaseUntilLift { button } => {
                    if !input.in_contact && !input.gesture_in_progress {
                        self.phase = if let Some(btn) = active_physical {
                            ButtonContingencyPhase::HoverHeld { button: btn }
                        } else {
                            ButtonContingencyPhase::Idle
                        };
                    } else if let Some(btn) = active_physical
                        && btn == button
                        && input.in_contact
                    {
                        self.phase = ButtonContingencyPhase::ContactHeld { button };
                    }
                }
            }
        }

        self.prev_primary = buttons.primary;
        self.prev_secondary = buttons.secondary;
        self.prev_eraser = buttons.eraser;
        self.was_in_contact = input.in_contact;

        ButtonStepOutput {
            primary_held: buttons.primary,
            secondary_held: buttons.secondary,
            eraser_held: buttons.eraser,
            priority_button: self.priority_button,
            active_hold_button: self.phase.held_button(),
            rescue_newborn_stroke,
            primary_rising_edge: primary_edge,
            secondary_rising_edge: secondary_edge,
            phase: self.phase,
        }
    }
}

const fn is_button_down(buttons: ResolvedButtons, btn: StylusButtonId) -> bool {
    match btn {
        StylusButtonId::PrimaryBarrel => buttons.primary,
        StylusButtonId::SecondaryBarrel => buttons.secondary,
        StylusButtonId::EraserEnd => buttons.eraser,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn independent_primary_and_secondary_buttons_preserve_transition_priority() {
        let mut sm = StylusButtonStateMachine::new();

        // Press Side Button 1 while hovering.
        let out1 = sm.step(ButtonStepInput {
            buttons: ResolvedButtons {
                primary: true,
                secondary: false,
                eraser: false,
                transition: Some((StylusButtonId::PrimaryBarrel, true)),
            },
            in_proximity: true,
            in_contact: false,
            ..Default::default()
        });
        assert_eq!(out1.active_hold_button, Some(StylusButtonId::PrimaryBarrel));
        assert!(out1.primary_rising_edge && !out1.secondary_rising_edge);

        // Press Side Button 2 while Side Button 1 stays held -> Side Button 2 wins priority!
        let out2 = sm.step(ButtonStepInput {
            buttons: ResolvedButtons {
                primary: true,
                secondary: true,
                eraser: false,
                transition: Some((StylusButtonId::SecondaryBarrel, true)),
            },
            in_proximity: true,
            in_contact: false,
            ..Default::default()
        });
        assert_eq!(
            out2.active_hold_button,
            Some(StylusButtonId::SecondaryBarrel)
        );
        assert!(out2.secondary_rising_edge && !out2.primary_rising_edge);

        // Release Side Button 2 -> cleanly returns to Side Button 1.
        let out3 = sm.step(ButtonStepInput {
            buttons: ResolvedButtons {
                primary: true,
                secondary: false,
                eraser: false,
                transition: Some((StylusButtonId::SecondaryBarrel, false)),
            },
            in_proximity: true,
            in_contact: false,
            ..Default::default()
        });
        assert_eq!(out3.active_hold_button, Some(StylusButtonId::PrimaryBarrel));

        // Leave proximity without explicit release -> deterministically returns to Idle!
        let out4 = sm.step(ButtonStepInput {
            buttons: ResolvedButtons {
                primary: true,
                ..Default::default()
            },
            in_proximity: false,
            in_contact: false,
            ..Default::default()
        });
        assert_eq!(out4.active_hold_button, None);
        assert_eq!(out4.phase, ButtonContingencyPhase::Idle);
    }

    #[test]
    fn contact_only_barrel_button_rescues_newborn_stroke_and_releases_on_lift() {
        let mut sm = StylusButtonStateMachine::new();

        // Tip touches down; driver has not asserted contact-only barrel bit yet.
        let down = sm.step(ButtonStepInput {
            buttons: ResolvedButtons::default(),
            in_proximity: true,
            in_contact: true,
            gesture_in_progress: true,
            pos: Some([100.0, 100.0]),
            time_ms: Some(1000.0),
        });
        assert_eq!(down.active_hold_button, None);
        assert!(!down.rescue_newborn_stroke);

        // 16ms later (within 65ms grace, 2px travel), Secondary Barrel arrives!
        let rescued = sm.step(ButtonStepInput {
            buttons: ResolvedButtons {
                secondary: true,
                transition: Some((StylusButtonId::SecondaryBarrel, true)),
                ..Default::default()
            },
            in_proximity: true,
            in_contact: true,
            gesture_in_progress: true,
            pos: Some([102.0, 100.0]),
            time_ms: Some(1016.0),
        });
        assert!(rescued.rescue_newborn_stroke);
        assert_eq!(
            rescued.active_hold_button,
            Some(StylusButtonId::SecondaryBarrel)
        );
        assert_eq!(
            rescued.phase,
            ButtonContingencyPhase::ContactHeld {
                button: StylusButtonId::SecondaryBarrel
            }
        );

        // Button drops mid-stroke while tip stays down -> deferred release keeps tool steady.
        let mid_drop = sm.step(ButtonStepInput {
            buttons: ResolvedButtons::default(),
            in_proximity: true,
            in_contact: true,
            gesture_in_progress: true,
            pos: Some([160.0, 100.0]),
            time_ms: Some(1150.0),
        });
        assert_eq!(
            mid_drop.active_hold_button,
            Some(StylusButtonId::SecondaryBarrel)
        );
        assert_eq!(
            mid_drop.phase,
            ButtonContingencyPhase::DeferredReleaseUntilLift {
                button: StylusButtonId::SecondaryBarrel
            }
        );

        // Tip lifts -> immediately returns to Idle with zero stuck tool!
        let lifted = sm.step(ButtonStepInput {
            buttons: ResolvedButtons::default(),
            in_proximity: true,
            in_contact: false,
            gesture_in_progress: false,
            pos: Some([160.0, 100.0]),
            time_ms: Some(1180.0),
        });
        assert_eq!(lifted.active_hold_button, None);
        assert_eq!(lifted.phase, ButtonContingencyPhase::Idle);
    }

    #[test]
    fn mid_stroke_accidental_button_bump_does_not_abort_established_stroke() {
        let mut sm = StylusButtonStateMachine::new();
        sm.step(ButtonStepInput {
            buttons: ResolvedButtons::default(),
            in_proximity: true,
            in_contact: true,
            gesture_in_progress: true,
            pos: Some([100.0, 100.0]),
            time_ms: Some(1000.0),
        });
        // Stroke travels 40px over 120ms -> well past onset grace.
        let bump = sm.step(ButtonStepInput {
            buttons: ResolvedButtons {
                primary: true,
                ..Default::default()
            },
            in_proximity: true,
            in_contact: true,
            gesture_in_progress: true,
            pos: Some([140.0, 100.0]),
            time_ms: Some(1120.0),
        });
        assert!(!bump.rescue_newborn_stroke);
        assert_eq!(bump.active_hold_button, None);
    }
}

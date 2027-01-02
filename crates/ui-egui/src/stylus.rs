//! Stylus input feed, sub-frame sample interpolation, eraser-end & barrel auto-switch,
//! and real-time hardware telemetry.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use papercraft_doc::{PenKind, StylusButtonAction, StylusButtonConfig};
use papercraft_engine::{Session, ToolKind};
use papercraft_tablet::input::{ButtonStepInput, ResolvedButtons, StylusButtonStateMachine};

pub use papercraft_tablet::input::StylusButtonId;

const FEED_QUEUE_CAP: usize = 2048;
const MIN_CONTACT_PRESSURE: f32 = 0.02;

/// Normalized pen reading consumed by the UI shell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenSample {
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub rotation: f32,
    pub eraser: bool,
    pub barrel: bool,
    pub barrel_secondary: bool,
    pub time_ms: Option<f64>,
}

/// Kind of platform-reported pen contact event used as a fallback when a browser
/// omits compatibility mouse events (for example, inverted eraser tip `button == 5`
/// or barrel-button contact where `mousedown` is suppressed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenContactKind {
    Down,
    Move,
    Up,
    Cancel,
}

/// Canvas-local pen contact event emitted by platform pointer listeners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenContactEvent {
    pub kind: PenContactKind,
    pub pos: egui::Pos2,
    pub modifiers: egui::Modifiers,
}

/// High-frequency stylus points or hover transitions supplied by platforms whose
/// windowing backend drops historical motion samples or hover events (such as Android).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlatformStylusPointEvent {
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

/// Direct surface-local stylus event emitted by a native tablet protocol (such as Wayland
/// `zwp_tablet_v2`) when the windowing backend does not forward stylus input as pointer events.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlatformDirectPenEvent {
    HoverMove { x: f32, y: f32 },
    Down { x: f32, y: f32 },
    Move { x: f32, y: f32 },
    Up { x: f32, y: f32 },
    Cancel { x: f32, y: f32 },
    HoverExit,
}

/// Per-frame platform context passed to [`Stylus::sanitize_raw_input_for_platform`].
#[derive(Clone, Copy, Debug, Default)]
pub struct RawInputSanitizeOptions {
    pub os_pen_id: Option<u64>,
    pub pen_in_proximity: bool,
    pub has_pen_hook: bool,
    pub suppress_foreign_pointer: bool,
}

/// Per-contact input classification emitted by a platform backend ahead of windowing translation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformTouchClass {
    Pen,
    NonPen,
    HoverPhantom,
    SyntheticTouch,
}

/// Contact lifecycle phase emitted by a platform backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformTouchTransitionKind {
    Start,
    Move,
    End,
    Cancel,
}

/// Ordered touch contact transition queued synchronously by a platform backend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformTouchTransition {
    pub pointer_id: u64,
    pub kind: PlatformTouchTransitionKind,
    pub class: PlatformTouchClass,
    pub pos_px: Option<[f32; 2]>,
}

impl Default for PenSample {
    fn default() -> Self {
        Self {
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            rotation: 0.0,
            eraser: false,
            barrel: false,
            barrel_secondary: false,
            time_ms: None,
        }
    }
}

impl PenSample {
    pub fn sanitized(self) -> Self {
        let clamp = |v: f32, lo: f32, hi: f32, d: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { d }
        };
        let rot = if self.rotation.is_finite() {
            let r = self.rotation.rem_euclid(360.0);
            if r >= 360.0 { 0.0 } else { r }
        } else {
            0.0
        };
        Self {
            pressure: clamp(self.pressure, 0.0, 1.0, 1.0),
            tilt_x: clamp(self.tilt_x, -90.0, 90.0, 0.0),
            tilt_y: clamp(self.tilt_y, -90.0, 90.0, 0.0),
            rotation: rot,
            eraser: self.eraser,
            barrel: self.barrel,
            barrel_secondary: self.barrel_secondary,
            time_ms: self.time_ms.filter(|t| t.is_finite() && *t >= 0.0),
        }
    }
}

#[derive(Debug, Default)]
struct FeedState {
    latest: Option<PenSample>,
    queue: VecDeque<PenSample>,
}

/// Thread-safe shared queue written by OS tablet hooks and drained by the UI frame loop.
#[derive(Clone, Debug, Default)]
pub struct StylusFeed(Arc<Mutex<FeedState>>);

impl StylusFeed {
    pub fn push(&self, sample: Option<PenSample>) {
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let s = sample.map(PenSample::sanitized);
        g.latest = s;
        if let Some(val) = s {
            if g.queue.len() >= FEED_QUEUE_CAP {
                g.queue.pop_front();
            }
            g.queue.push_back(val);
        }
    }

    pub fn push_batch(&self, samples: impl IntoIterator<Item = PenSample>) {
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for raw in samples {
            let s = raw.sanitized();
            g.latest = Some(s);
            if g.queue.len() >= FEED_QUEUE_CAP {
                g.queue.pop_front();
            }
            g.queue.push_back(s);
        }
    }

    pub fn get(&self) -> Option<PenSample> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).latest
    }

    pub fn clear_latest(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).latest = None;
    }

    /// Synchronizes physical button flags on the cached latest sample to authoritative
    /// platform button state, preventing stale contact samples from locking hold tools.
    pub fn sync_latest_button_flags(&self, eraser: bool, barrel: bool, barrel_secondary: bool) {
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ref mut s) = g.latest {
            s.eraser = eraser;
            s.barrel = barrel;
            s.barrel_secondary = barrel_secondary;
        }
    }

    pub fn drain(&self) -> Vec<PenSample> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .queue
            .drain(..)
            .collect()
    }
}

/// Connected hardware pen digitizer reported by the platform or session input stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedStylusInfo {
    pub name: String,
    pub is_external: bool,
}

/// Input device class reported by the active platform pointer stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerDeviceKind {
    #[default]
    Unknown,
    Mouse,
    Pen,
    Touch,
    Touchpad,
    Trackpoint,
}

/// Live stylus readout displayed in the Pen & Stylus Inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StylusTelemetry {
    pub hardware_active: bool,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub rotation: f32,
    pub eraser_inverted: bool,
    pub barrel_held: bool,
    pub secondary_barrel_held: bool,
    pub velocity_px_ms: f32,
}

/// Snapshot of physical stylus buttons and UI interaction state evaluated each frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct StylusButtonInput {
    pub platform_end: Option<bool>,
    pub platform_barrel: bool,
    pub platform_secondary_barrel: bool,
    pub has_platform_buttons: bool,
    pub platform_priority_button: Option<StylusButtonId>,
    pub platform_proximity_known: bool,
    pub platform_in_proximity: bool,
    pub platform_in_contact: bool,
    pub contact_pos: Option<[f32; 2]>,
    pub time_ms: Option<f64>,
    pub barrel_presses: u32,
    pub secondary_barrel_presses: u32,
    pub barrel_tap_gestures: u32,
    pub secondary_barrel_tap_gestures: u32,
    pub allow_shortcuts: bool,
    pub allow_instant_actions: bool,
    pub selection_drag_active: bool,
}

/// Mutations requested by the stylus shortcut state machine for the app shell to execute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StylusShortcutOutcome {
    pub switch_tool: Option<ToolKind>,
    pub restore_last_pen_kind: Option<PenKind>,
    pub set_freeform_lasso: Option<bool>,
    pub execute_command: Option<&'static str>,
    pub cancel_modes: bool,
    pub clear_selection: bool,
    pub cancel_newborn_stroke: bool,
    pub pan_override_changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HoldToolState {
    target_tool: ToolKind,
    saved_tool: ToolKind,
    saved_last_pen_kind: PenKind,
    saved_freeform_lasso: bool,
}

#[derive(Clone, Copy)]
struct ToggleSpec {
    target_tool: ToolKind,
    fallback_pen: PenKind,
    enable_lasso: bool,
}

fn hold_tool_for_action(action: StylusButtonAction) -> Option<ToolKind> {
    match action {
        StylusButtonAction::EraserHold => Some(ToolKind::Eraser),
        StylusButtonAction::LassoSelectHold => Some(ToolKind::Select),
        StylusButtonAction::HighlighterHold => Some(ToolKind::Pen(PenKind::Highlighter)),
        _ => None,
    }
}

fn action_for_button(cfg: StylusButtonConfig, btn: StylusButtonId) -> StylusButtonAction {
    match btn {
        StylusButtonId::EraserEnd => cfg.eraser_end,
        StylusButtonId::PrimaryBarrel => cfg.barrel_button,
        StylusButtonId::SecondaryBarrel => cfg.secondary_barrel_button,
    }
}

fn resolve_desired_hold_action(
    cfg: StylusButtonConfig,
    eraser_inverted: bool,
    barrel_held: bool,
    secondary_barrel_held: bool,
    preferred_button: Option<StylusButtonId>,
) -> Option<StylusButtonAction> {
    if let Some(preferred) = preferred_button {
        let action = action_for_button(cfg, preferred);
        if action.is_hold_action() {
            return Some(action);
        }
    }
    let candidates = [
        (eraser_inverted, cfg.eraser_end),
        (barrel_held, cfg.barrel_button),
        (secondary_barrel_held, cfg.secondary_barrel_button),
    ];
    for (active, action) in candidates {
        if active && action.is_hold_action() {
            return Some(action);
        }
    }
    None
}

fn hold_action_to_toggle_fallback(action: StylusButtonAction) -> Option<StylusButtonAction> {
    match action {
        StylusButtonAction::EraserHold => Some(StylusButtonAction::ToggleEraser),
        StylusButtonAction::LassoSelectHold => Some(StylusButtonAction::ToggleSelect),
        StylusButtonAction::HighlighterHold => Some(StylusButtonAction::ToggleHighlighter),
        _ => None,
    }
}

fn pick_discrete_tap_fallback_action(
    cfg: StylusButtonConfig,
    barrel_taps: u32,
    secondary_taps: u32,
    preferred_button: Option<StylusButtonId>,
) -> Option<StylusButtonAction> {
    if preferred_button == Some(StylusButtonId::SecondaryBarrel)
        && secondary_taps > 0
        && let Some(action) = hold_action_to_toggle_fallback(cfg.secondary_barrel_button)
    {
        return Some(action);
    }
    if barrel_taps > 0
        && let Some(action) = hold_action_to_toggle_fallback(cfg.barrel_button)
    {
        return Some(action);
    }
    if secondary_taps > 0 {
        return hold_action_to_toggle_fallback(cfg.secondary_barrel_button);
    }
    None
}

fn pick_instant_action(
    cfg: StylusButtonConfig,
    barrel_triggered: bool,
    secondary_triggered: bool,
    preferred_button: Option<StylusButtonId>,
) -> Option<StylusButtonAction> {
    let is_instant = |a: StylusButtonAction| !a.is_hold_action() && a != StylusButtonAction::None;
    if preferred_button == Some(StylusButtonId::SecondaryBarrel)
        && secondary_triggered
        && is_instant(cfg.secondary_barrel_button)
    {
        return Some(cfg.secondary_barrel_button);
    }
    if preferred_button == Some(StylusButtonId::PrimaryBarrel)
        && barrel_triggered
        && is_instant(cfg.barrel_button)
    {
        return Some(cfg.barrel_button);
    }
    if secondary_triggered && !barrel_triggered && is_instant(cfg.secondary_barrel_button) {
        return Some(cfg.secondary_barrel_button);
    }
    if barrel_triggered && is_instant(cfg.barrel_button) {
        return Some(cfg.barrel_button);
    }
    if secondary_triggered && is_instant(cfg.secondary_barrel_button) {
        return Some(cfg.secondary_barrel_button);
    }
    None
}

/// Per-application stylus coordinator.
#[derive(Clone, Debug, Default)]
pub struct Stylus {
    pub feed: StylusFeed,
    pub connected_devices: Vec<ConnectedStylusInfo>,
    pub hardware_seen_in_session: bool,
    had_os_pen_devices: bool,
    updated_frame: Option<u64>,
    touch_force: Option<f32>,
    last_active_pressure: Option<f32>,
    contacts: Vec<egui::TouchId>,
    touch_pen: bool,
    lifted: bool,
    hardware_feed_this_frame: bool,
    frame_samples: Vec<PenSample>,
    prev_sample: Option<PenSample>,
    selected_sample: Option<PenSample>,
    active_hold_tool: Option<HoldToolState>,
    tool_before_toggle: Option<(ToolKind, PenKind, bool)>,
    pan_override_active: bool,
    suppress_middle_pan_active: bool,
    prev_barrel_down: bool,
    prev_secondary_barrel_down: bool,
    button_sm: StylusButtonStateMachine,
    platform_had_contact_in_frame: bool,
    os_pen_id: Option<u64>,
    last_pen_touch_id: Option<egui::TouchId>,
    last_pen_touch_device_id: Option<egui::TouchDeviceId>,
    last_injected_pen_pos: Option<(egui::TouchId, egui::Pos2)>,
    last_pen_pos: Option<egui::Pos2>,
    last_pen_activity_s: Option<f64>,
    ignored_touch_ids: Vec<egui::TouchId>,
    ended_ignored_touch_ids: Vec<egui::TouchId>,
    emulated_primary_down_by_touch: Option<egui::TouchId>,
    promoted_barrel_button: Option<egui::PointerButton>,
    synthetic_contact_active: bool,
    direct_pen_contact_active: bool,
    direct_pen_contact_in_frame: bool,
    direct_pen_active_in_frame: bool,
    suppressed_foreign_buttons: u8,
    pen_in_proximity: bool,
    pen_in_contact: bool,
    platform_pen_contact_available: bool,
    hover_pen_id: Option<u64>,
    active_pointer_kind: PointerDeviceKind,
    platform_pen_identity_available: bool,
    forwarded_non_pen_touches: Vec<(egui::TouchDeviceId, egui::TouchId, egui::Pos2)>,
    active_pen_touch_ids: Vec<egui::TouchId>,
    ended_pen_touch_ids: Vec<egui::TouchId>,
    active_non_pen_touch_ids: Vec<egui::TouchId>,
    ended_non_pen_touch_ids: Vec<egui::TouchId>,
    active_non_pen_contacts: Vec<NonPenContactTrack>,
    phantom_hover_touch_ids: Vec<egui::TouchId>,
    ended_phantom_hover_touch_ids: Vec<egui::TouchId>,
    next_contact_seq: u64,
    frame_start_contact_seq: u64,
    next_transition_seq: u64,
    pending_touch_starts: VecDeque<(u64, egui::TouchId, PlatformTouchClass, Option<egui::Pos2>)>,
    pending_touch_releases: VecDeque<(u64, egui::TouchId, PlatformTouchTransitionKind)>,
    pending_synthetic_touches: VecDeque<(egui::TouchId, egui::TouchPhase, egui::Pos2)>,
    suppressed_proximity_touches: Vec<SuppressedProximityTouch>,
    frame_emulated_non_pen_press_positions: Vec<egui::Pos2>,
    platform_eraser_end_active: bool,
    platform_barrel_active: bool,
    platform_secondary_barrel_active: bool,
    pub telemetry: StylusTelemetry,
    pub clock_ms: f64,
}

impl Stylus {
    pub fn set_pointer_device_kind(&mut self, kind: PointerDeviceKind) {
        self.active_pointer_kind = kind;
    }

    pub fn set_platform_contact_state(
        &mut self,
        pen_in_contact: bool,
        hover_pen_id: Option<u64>,
        has_contact_hook: bool,
    ) {
        self.set_platform_contact_state_with_frame(
            pen_in_contact,
            hover_pen_id,
            has_contact_hook,
            false,
        );
    }

    pub fn set_platform_contact_state_with_frame(
        &mut self,
        pen_in_contact: bool,
        hover_pen_id: Option<u64>,
        has_contact_hook: bool,
        had_contact_in_frame: bool,
    ) {
        self.pen_in_contact = pen_in_contact;
        self.hover_pen_id = hover_pen_id;
        self.platform_pen_contact_available = has_contact_hook;
        self.platform_had_contact_in_frame = had_contact_in_frame;
    }

    /// Resets transient button and contingency latches when the window loses focus so
    /// held tools never stick across window switches (`release_hold_tool` runs on the
    /// same frame's `evaluate_button_shortcuts` pass to restore the saved tool).
    pub fn on_window_focus_lost(&mut self) {
        self.button_sm.reset();
        self.feed.sync_latest_button_flags(false, false, false);
        self.platform_eraser_end_active = false;
        self.platform_barrel_active = false;
        self.platform_secondary_barrel_active = false;
        self.platform_had_contact_in_frame = false;
        self.prev_barrel_down = false;
        self.prev_secondary_barrel_down = false;
    }

    pub fn push_touch_transitions(
        &mut self,
        transitions: &[PlatformTouchTransition],
        pixels_per_point: f32,
    ) {
        let ppp = clean_pixels_per_point(pixels_per_point);
        for tr in transitions {
            let id = egui::TouchId(tr.pointer_id);
            if tr.class == PlatformTouchClass::SyntheticTouch {
                if let Some(pos) = tr.pos_px.and_then(|[x, y]| px_to_logical_pos(x, y, ppp)) {
                    let phase = match tr.kind {
                        PlatformTouchTransitionKind::Start => egui::TouchPhase::Start,
                        PlatformTouchTransitionKind::Move => egui::TouchPhase::Move,
                        PlatformTouchTransitionKind::End => egui::TouchPhase::End,
                        PlatformTouchTransitionKind::Cancel => egui::TouchPhase::Cancel,
                    };
                    if self.pending_synthetic_touches.len() >= 128 {
                        self.pending_synthetic_touches.pop_front();
                    }
                    self.pending_synthetic_touches.push_back((id, phase, pos));
                }
                continue;
            }
            let seq = self.next_transition_seq;
            self.next_transition_seq = self.next_transition_seq.saturating_add(1);
            match tr.kind {
                PlatformTouchTransitionKind::Start => {
                    let pos = tr.pos_px.and_then(|[x, y]| px_to_logical_pos(x, y, ppp));
                    if self.pending_touch_starts.len() >= 64 {
                        self.pending_touch_starts.pop_front();
                    }
                    self.pending_touch_starts
                        .push_back((seq, id, tr.class, pos));
                }
                PlatformTouchTransitionKind::End | PlatformTouchTransitionKind::Cancel => {
                    if self.pending_touch_releases.len() >= 64 {
                        self.pending_touch_releases.pop_front();
                    }
                    self.pending_touch_releases.push_back((seq, id, tr.kind));
                    if tr.kind == PlatformTouchTransitionKind::Cancel
                        && tr.class == PlatformTouchClass::NonPen
                        && let Some(contact) = self
                            .active_non_pen_contacts
                            .iter_mut()
                            .find(|c| c.id == id && !c.ended)
                    {
                        contact.ended = true;
                        contact.canceled_by_platform = true;
                    }
                }
                PlatformTouchTransitionKind::Move => {}
            }
        }
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> PointerDeviceKind {
        self.active_pointer_kind
    }

    #[must_use]
    pub fn is_pen_in_proximity(&self) -> bool {
        self.pen_in_proximity || self.os_pen_id.is_some()
    }

    #[must_use]
    pub fn last_pen_pos(&self) -> Option<egui::Pos2> {
        self.last_pen_pos
            .filter(|pos| pos.x.is_finite() && pos.y.is_finite())
    }

    fn is_live_pen_touch(&self, id: egui::TouchId) -> bool {
        self.active_pen_touch_ids.contains(&id) && !self.ended_pen_touch_ids.contains(&id)
    }

    fn has_live_pen_touch(&self) -> bool {
        self.active_pen_touch_ids
            .iter()
            .any(|id| !self.ended_pen_touch_ids.contains(id))
    }

    #[must_use]
    pub fn is_pen_in_contact(&self) -> bool {
        self.pen_in_contact
            || self.os_pen_id.is_some()
            || self.has_live_pen_touch()
            || self.synthetic_contact_active
            || self.direct_pen_contact_active
    }

    /// Returns `(pressure, is_active)` for live UI pressure telemetry.
    ///
    /// Returns `(0.0, false)` whenever no stylus contact pressure is active (idle, mouse input,
    /// hover-only proximity, or after pen lift) so indicators show a calm idle state rather than
    /// the stroke-fallback pressure `1.0`.
    #[must_use]
    pub fn live_pressure_telemetry(&self) -> (f32, bool) {
        if self.lifted || !self.telemetry.hardware_active || self.is_pen_hovering_without_contact()
        {
            return (0.0, false);
        }
        let contact_active = if self.platform_pen_contact_available {
            self.is_pen_in_contact()
                || self.platform_had_contact_in_frame
                || self.touch_force.is_some()
        } else {
            true
        };
        if !contact_active {
            return (0.0, false);
        }
        let raw = self.telemetry.pressure;
        let clean = if raw.is_finite() {
            raw.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if clean > 0.0 {
            (clean, true)
        } else {
            (0.0, false)
        }
    }

    #[must_use]
    pub fn is_pen_hovering_without_contact(&self) -> bool {
        (self.platform_pen_contact_available || self.platform_pen_identity_available)
            && self.is_pen_in_proximity()
            && !self.is_pen_in_contact()
            && !self.platform_had_contact_in_frame
            && !self.direct_pen_contact_in_frame
            && self.active_pen_touch_ids.is_empty()
    }

    #[must_use]
    pub fn has_synthetic_contact(&self) -> bool {
        self.synthetic_contact_active
            || self.direct_pen_contact_active
            || self.direct_pen_contact_in_frame
    }

    #[must_use]
    pub fn has_direct_pen_contact(&self) -> bool {
        self.direct_pen_contact_active
    }

    #[must_use]
    pub fn is_pen_pointer_event(&self) -> bool {
        self.is_pen_in_proximity()
            || self.direct_pen_contact_active
            || self.direct_pen_contact_in_frame
    }

    #[must_use]
    pub fn is_non_pen_touch(&self, id: egui::TouchId) -> bool {
        self.active_non_pen_touch_ids.contains(&id) || self.phantom_hover_touch_ids.contains(&id)
    }

    #[must_use]
    pub fn has_emulated_non_pen_press_near(&self, pos: egui::Pos2) -> bool {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return false;
        }
        const MATCH_RADIUS_SQ: f32 = 24.0 * 24.0;
        self.frame_emulated_non_pen_press_positions.iter().any(|p| {
            p.x.is_finite() && p.y.is_finite() && (*p - pos).length_sq() <= MATCH_RADIUS_SQ
        })
    }

    /// Force is a pen hint only on platforms without explicit pen contact IDs. `Pen` describes
    /// the latest device (including hover), so an explicit-ID platform must never promote an
    /// arbitrary pressure-bearing finger contact without a matching platform pen ID.
    #[must_use]
    pub fn is_pen_touch(&self, id: egui::TouchId, force: Option<f32>) -> bool {
        if self.is_non_pen_touch(id) {
            return false;
        }
        self.os_pen_id == Some(id.0)
            || self.active_pen_touch_ids.contains(&id)
            || (!self.platform_pen_identity_available
                && self.os_pen_id.is_none()
                && !matches!(
                    self.active_pointer_kind,
                    PointerDeviceKind::Touch
                        | PointerDeviceKind::Touchpad
                        | PointerDeviceKind::Trackpoint
                )
                && force.is_some_and(|f| f.is_finite() && f > 0.0))
    }

    /// True when `id` is verified as a stylus by explicit OS/platform identity rather than
    /// solely by a non-zero touch force fallback.
    #[must_use]
    pub fn has_explicit_pen_contact(&self, id: egui::TouchId) -> bool {
        if self.is_non_pen_touch(id) {
            return false;
        }
        if self.platform_pen_identity_available {
            self.os_pen_id == Some(id.0) || self.active_pen_touch_ids.contains(&id)
        } else {
            self.os_pen_id == Some(id.0) || self.active_pointer_kind == PointerDeviceKind::Pen
        }
    }

    #[must_use]
    pub fn is_touch_pointer_blocked_for_drawing(&self) -> bool {
        matches!(
            self.active_pointer_kind,
            PointerDeviceKind::Touch | PointerDeviceKind::Touchpad | PointerDeviceKind::Trackpoint
        )
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        !self.connected_devices.is_empty()
            || self.hardware_seen_in_session
            || self.telemetry.hardware_active
    }

    #[must_use]
    pub fn connected_device_label(&self) -> String {
        match self.connected_devices.as_slice() {
            [] => "Hardware Stylus".to_string(),
            [single] => single.name.clone(),
            [first, rest @ ..] => format!("{} (+{})", first.name, rest.len()),
        }
    }

    pub fn set_connected_devices(&mut self, devices: Vec<ConnectedStylusInfo>) {
        if !devices.is_empty() {
            self.had_os_pen_devices = true;
        } else if self.had_os_pen_devices {
            self.had_os_pen_devices = false;
            self.hardware_seen_in_session = false;
        }
        self.connected_devices = devices;
    }

    #[must_use]
    pub fn pan_held(&self) -> bool {
        self.pan_override_active
    }

    #[must_use]
    pub fn suppress_middle_pan(&self) -> bool {
        self.suppress_middle_pan_active
    }

    pub fn update_for_frame(&mut self, frame: u64, events: &[egui::Event], now_ms: f64) {
        if self.updated_frame.replace(frame) != Some(frame) {
            self.clock_ms = now_ms;
            self.update(events, now_ms);
        }
    }

    fn handle_touch_event(
        &mut self,
        id: egui::TouchId,
        phase: egui::TouchPhase,
        force: Option<f32>,
        hardware_from_feed: bool,
        now_ms: f64,
    ) {
        let clean_force = force.filter(|f| f.is_finite()).map(|f| f.clamp(0.0, 1.0));
        match phase {
            egui::TouchPhase::Start | egui::TouchPhase::Move => {
                let start = phase == egui::TouchPhase::Start;
                if start {
                    self.lifted = false;
                    if !self.contacts.contains(&id) {
                        if self.contacts.len() >= 16 {
                            self.contacts.remove(0);
                        }
                        if self.contacts.is_empty() {
                            self.prev_sample = None;
                            self.touch_force = None;
                            self.last_active_pressure = None;
                        }
                        self.contacts.push(id);
                    }
                }
                let down = start || self.contacts.contains(&id);
                let pen_eligible = self.is_pen_touch(id, force)
                    || (!self.platform_pen_identity_available
                        && !matches!(
                            self.active_pointer_kind,
                            PointerDeviceKind::Touch
                                | PointerDeviceKind::Touchpad
                                | PointerDeviceKind::Trackpoint
                        )
                        && !self.is_non_pen_touch(id));
                if clean_force.is_some() && pen_eligible {
                    self.touch_pen = true;
                }
                if !down {
                    // Hovering moves (!down) must not inject 0.0 contact samples or overwrite pressure.
                    return;
                }
                if let Some(raw_f) = clean_force
                    && pen_eligible
                {
                    let p = if raw_f > 0.0 {
                        raw_f.max(MIN_CONTACT_PRESSURE)
                    } else {
                        self.last_active_pressure.unwrap_or(MIN_CONTACT_PRESSURE)
                    };
                    self.last_active_pressure = Some(p);
                    self.touch_force = Some(p);
                    if !hardware_from_feed {
                        self.frame_samples.push(PenSample {
                            pressure: p,
                            time_ms: Some(now_ms),
                            ..Default::default()
                        });
                    }
                } else if !hardware_from_feed && pen_eligible {
                    self.touch_force = None;
                }
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                self.contacts.retain(|c| *c != id);
                if self.contacts.is_empty() {
                    self.lifted = true;
                }
            }
        }
    }

    pub fn update(&mut self, events: &[egui::Event], now_ms: f64) {
        let was_lifted = std::mem::take(&mut self.lifted);
        if was_lifted {
            self.prev_sample = None;
            self.touch_force = None;
            self.last_active_pressure = None;
        } else if let Some(last) = self.frame_samples.last() {
            self.prev_sample = Some(*last);
        }
        self.frame_samples = self.feed.drain();
        let hardware_from_feed = !self.frame_samples.is_empty();
        self.hardware_feed_this_frame = hardware_from_feed;
        if was_lifted && !hardware_from_feed {
            self.feed.clear_latest();
        }
        self.selected_sample = None;

        let mut saw_touch = false;
        let mut saw_mouse_press = false;
        let mut saw_primary_press = false;
        for ev in events {
            match ev {
                egui::Event::Touch {
                    id, phase, force, ..
                } => {
                    saw_touch = true;
                    self.handle_touch_event(*id, *phase, *force, hardware_from_feed, now_ms);
                }
                egui::Event::PointerButton {
                    button,
                    pressed: true,
                    ..
                } => {
                    saw_mouse_press = true;
                    if *button == egui::PointerButton::Primary {
                        saw_primary_press = true;
                    }
                }
                _ => {}
            }
        }

        // A primary press with no active contacts begins a fresh stroke without inheriting
        // ending pressure from the prior stroke.
        if !saw_touch && saw_primary_press && self.contacts.is_empty() {
            self.prev_sample = None;
            self.touch_force = None;
            self.last_active_pressure = None;
        }

        // Pure mouse/non-touch clicks must not inherit stale stylus hover/contact samples.
        if !saw_touch
            && saw_mouse_press
            && !hardware_from_feed
            && !self.direct_pen_contact_in_frame
            && !self.direct_pen_contact_active
            && self.contacts.is_empty()
        {
            self.prev_sample = None;
            self.feed.clear_latest();
            self.touch_force = None;
            self.last_active_pressure = None;
            self.touch_pen = false;
        }

        if self.frame_samples.iter().any(|s| s.pressure > 0.0) {
            self.frame_samples.retain(|s| s.pressure > 0.0);
        }

        if hardware_from_feed || self.touch_pen {
            self.hardware_seen_in_session = true;
        }

        if let Some(s) = self.sample() {
            self.telemetry.hardware_active = true;
            self.telemetry.pressure = s.pressure;
            self.telemetry.tilt_x = s.tilt_x;
            self.telemetry.tilt_y = s.tilt_y;
            self.telemetry.rotation = s.rotation;
            self.telemetry.eraser_inverted = s.eraser || self.platform_eraser_end_active;
            self.telemetry.barrel_held = s.barrel || self.platform_barrel_active;
            self.telemetry.secondary_barrel_held =
                s.barrel_secondary || self.platform_secondary_barrel_active;
        } else {
            self.telemetry.hardware_active = false;
            self.telemetry.pressure = 1.0;
            self.telemetry.eraser_inverted = self.platform_eraser_end_active;
            self.telemetry.barrel_held = self.platform_barrel_active;
            self.telemetry.secondary_barrel_held = self.platform_secondary_barrel_active;
        }
    }

    pub fn sample(&self) -> Option<PenSample> {
        if let Some(s) = self.selected_sample {
            return Some(s);
        }
        let feed = self.feed.get();
        let latest = match self.frame_samples.last() {
            Some(s) if s.pressure > 0.0 && feed.is_none_or(|f| f.pressure <= 0.0) => Some(*s),
            _ => feed,
        };
        latest.or_else(|| {
            self.touch_force.map(|pressure| PenSample {
                pressure,
                time_ms: Some(self.clock_ms),
                ..Default::default()
            })
        })
    }

    /// Interpolates the pen reading for pointer move `k` out of `n` moves within a frame.
    pub fn has_hardware_samples(&self) -> bool {
        self.hardware_feed_this_frame
    }

    pub fn select(&mut self, k: usize, n: usize) {
        self.selected_sample = None;
        if n == 0 || self.frame_samples.is_empty() {
            return;
        }
        let m = self.frame_samples.len();
        let start = self
            .prev_sample
            .or_else(|| self.frame_samples.first().copied())
            .unwrap_or_default();
        let at = |idx: usize| -> PenSample {
            if idx == 0 {
                start
            } else {
                self.frame_samples.get(idx - 1).copied().unwrap_or(start)
            }
        };
        let pos = ((k + 1).min(n) as f32 / n as f32) * (m as f32);
        let i = pos.floor() as usize;
        let t = pos - pos.floor();
        let a = at(i);
        let b = at((i + 1).min(m));
        let lerp = |x: f32, y: f32| x + (y - x) * t;
        let dr = (b.rotation - a.rotation + 540.0).rem_euclid(360.0) - 180.0;
        self.selected_sample = Some(
            PenSample {
                pressure: lerp(a.pressure, b.pressure),
                tilt_x: lerp(a.tilt_x, b.tilt_x),
                tilt_y: lerp(a.tilt_y, b.tilt_y),
                rotation: a.rotation + dr * t,
                eraser: b.eraser,
                barrel: b.barrel,
                barrel_secondary: b.barrel_secondary,
                time_ms: b.time_ms.or(a.time_ms),
            }
            .sanitized(),
        );
    }

    pub fn clear_selection(&mut self) {
        self.selected_sample = None;
    }

    fn apply_hold_tool(
        &mut self,
        session: &Session,
        current_freeform_lasso: bool,
        desired_tool: Option<ToolKind>,
        outcome: &mut StylusShortcutOutcome,
    ) {
        match desired_tool {
            Some(target_tool) => match self.active_hold_tool.as_mut() {
                None => {
                    self.active_hold_tool = Some(HoldToolState {
                        target_tool,
                        saved_tool: session.active_tool,
                        saved_last_pen_kind: session.last_pen_kind,
                        saved_freeform_lasso: current_freeform_lasso,
                    });
                    if session.active_tool != target_tool {
                        outcome.switch_tool = Some(target_tool);
                        outcome.cancel_modes = true;
                        if target_tool != ToolKind::Select {
                            outcome.clear_selection = true;
                        }
                    }
                    if target_tool == ToolKind::Select && !current_freeform_lasso {
                        outcome.set_freeform_lasso = Some(true);
                    }
                }
                Some(state) if state.target_tool != target_tool => {
                    let saved_lasso = state.saved_freeform_lasso;
                    state.target_tool = target_tool;
                    if session.active_tool != target_tool {
                        outcome.switch_tool = Some(target_tool);
                        outcome.cancel_modes = true;
                        if target_tool != ToolKind::Select {
                            outcome.clear_selection = true;
                        }
                    }
                    outcome.set_freeform_lasso = if target_tool == ToolKind::Select {
                        Some(true)
                    } else {
                        Some(saved_lasso)
                    };
                }
                Some(_) => {}
            },
            None => self.release_hold_tool(session, outcome),
        }
    }

    fn release_hold_tool(&mut self, session: &Session, outcome: &mut StylusShortcutOutcome) {
        let Some(saved) = self.active_hold_tool.take() else {
            return;
        };
        if session.active_tool != saved.target_tool {
            return;
        }
        if saved.saved_tool != saved.target_tool {
            outcome.switch_tool = Some(saved.saved_tool);
            outcome.cancel_modes = true;
            if saved.saved_tool != ToolKind::Select {
                outcome.clear_selection = true;
            }
        }
        outcome.restore_last_pen_kind = Some(saved.saved_last_pen_kind);
        outcome.set_freeform_lasso = Some(saved.saved_freeform_lasso);
    }

    fn apply_toggle_action_state(
        &mut self,
        active_tool: ToolKind,
        last_pen_kind: PenKind,
        current_freeform_lasso: bool,
        spec: ToggleSpec,
        outcome: &mut StylusShortcutOutcome,
    ) {
        if active_tool != spec.target_tool {
            self.tool_before_toggle = Some((active_tool, last_pen_kind, current_freeform_lasso));
            outcome.switch_tool = Some(spec.target_tool);
            outcome.cancel_modes = true;
            if spec.enable_lasso {
                outcome.set_freeform_lasso = Some(true);
            } else {
                outcome.clear_selection = true;
            }
            return;
        }

        if let Some((prev_tool, prev_pen, prev_lasso)) = self.tool_before_toggle.take() {
            let target = if prev_tool == spec.target_tool {
                ToolKind::Pen(spec.fallback_pen)
            } else {
                prev_tool
            };
            let restored_pen = if spec.target_tool == ToolKind::Pen(PenKind::Highlighter)
                && prev_pen == PenKind::Highlighter
                && target != ToolKind::Pen(PenKind::Highlighter)
            {
                spec.fallback_pen
            } else {
                prev_pen
            };
            outcome.switch_tool = Some(target);
            outcome.restore_last_pen_kind = Some(restored_pen);
            outcome.set_freeform_lasso = Some(prev_lasso);
            outcome.cancel_modes = true;
            if target != ToolKind::Select {
                outcome.clear_selection = true;
            }
        } else {
            let fallback_pen = if spec.target_tool == ToolKind::Pen(last_pen_kind) {
                spec.fallback_pen
            } else {
                last_pen_kind
            };
            outcome.switch_tool = Some(ToolKind::Pen(fallback_pen));
            outcome.cancel_modes = true;
            outcome.clear_selection = true;
        }
    }

    fn apply_instant_action_state(
        &mut self,
        active_tool: ToolKind,
        last_pen_kind: PenKind,
        current_freeform_lasso: bool,
        action: StylusButtonAction,
        outcome: &mut StylusShortcutOutcome,
    ) {
        match action {
            StylusButtonAction::Undo => outcome.execute_command = Some("edit.undo"),
            StylusButtonAction::Redo => outcome.execute_command = Some("edit.redo"),
            StylusButtonAction::ToggleEraser => self.apply_toggle_action_state(
                active_tool,
                last_pen_kind,
                current_freeform_lasso,
                ToggleSpec {
                    target_tool: ToolKind::Eraser,
                    fallback_pen: last_pen_kind,
                    enable_lasso: false,
                },
                outcome,
            ),
            StylusButtonAction::ToggleSelect => self.apply_toggle_action_state(
                active_tool,
                last_pen_kind,
                current_freeform_lasso,
                ToggleSpec {
                    target_tool: ToolKind::Select,
                    fallback_pen: last_pen_kind,
                    enable_lasso: true,
                },
                outcome,
            ),
            StylusButtonAction::ToggleHighlighter => self.apply_toggle_action_state(
                active_tool,
                last_pen_kind,
                current_freeform_lasso,
                ToggleSpec {
                    target_tool: ToolKind::Pen(PenKind::Highlighter),
                    fallback_pen: PenKind::FountainPen,
                    enable_lasso: false,
                },
                outcome,
            ),
            StylusButtonAction::None
            | StylusButtonAction::EraserHold
            | StylusButtonAction::LassoSelectHold
            | StylusButtonAction::PanCanvasHold
            | StylusButtonAction::HighlighterHold => {}
        }
    }

    /// Evaluates physical stylus buttons and inverted eraser state against user preferences,
    /// returning tool, pan, and command transitions without touching UI widgets directly.
    pub fn evaluate_button_shortcuts(
        &mut self,
        session: &Session,
        current_freeform_lasso: bool,
        input: StylusButtonInput,
    ) -> StylusShortcutOutcome {
        let mut outcome = StylusShortcutOutcome::default();
        let sample = self.feed.get();
        let (eraser_inverted, barrel_held, secondary_barrel_held) = if input.has_platform_buttons {
            let e = input.platform_end.unwrap_or(false);
            let b = input.platform_barrel;
            let s = input.platform_secondary_barrel;
            self.feed.sync_latest_button_flags(e, b, s);
            (e, b, s)
        } else {
            (
                sample.is_some_and(|s| s.eraser) || input.platform_end.unwrap_or(false),
                sample.is_some_and(|s| s.barrel) || input.platform_barrel,
                sample.is_some_and(|s| s.barrel_secondary) || input.platform_secondary_barrel,
            )
        };

        self.platform_eraser_end_active = input.platform_end.unwrap_or(false);
        self.platform_barrel_active = input.platform_barrel;
        self.platform_secondary_barrel_active = input.platform_secondary_barrel;

        self.telemetry.eraser_inverted = eraser_inverted;
        self.telemetry.barrel_held = barrel_held;
        self.telemetry.secondary_barrel_held = secondary_barrel_held;
        if eraser_inverted
            || barrel_held
            || secondary_barrel_held
            || input.barrel_presses > 0
            || input.secondary_barrel_presses > 0
            || input.barrel_tap_gestures > 0
            || input.secondary_barrel_tap_gestures > 0
        {
            self.hardware_seen_in_session = true;
        }

        let gesture_in_progress = session.live_stroke.is_some()
            || session.live_eraser.is_some()
            || input.selection_drag_active;

        let in_proximity = if input.platform_proximity_known {
            input.platform_in_proximity || eraser_inverted || barrel_held || secondary_barrel_held
        } else {
            eraser_inverted || barrel_held || secondary_barrel_held || gesture_in_progress
        };
        let in_contact = if input.platform_proximity_known {
            input.platform_in_contact || gesture_in_progress
        } else {
            gesture_in_progress
        };
        let transition = input.platform_priority_button.and_then(|btn| {
            let is_down = match btn {
                StylusButtonId::PrimaryBarrel => barrel_held,
                StylusButtonId::SecondaryBarrel => secondary_barrel_held,
                StylusButtonId::EraserEnd => eraser_inverted,
            };
            is_down.then_some((btn, true))
        });

        let sm_out = self.button_sm.step(ButtonStepInput {
            buttons: ResolvedButtons {
                primary: barrel_held,
                secondary: secondary_barrel_held,
                eraser: eraser_inverted,
                transition,
            },
            in_proximity,
            in_contact,
            gesture_in_progress,
            pos: input.contact_pos,
            time_ms: input.time_ms,
        });

        let barrel_triggered = input.barrel_presses > 0
            || sm_out.primary_rising_edge
            || (!self.prev_barrel_down && barrel_held);
        let secondary_triggered = input.secondary_barrel_presses > 0
            || sm_out.secondary_rising_edge
            || (!self.prev_secondary_barrel_down && secondary_barrel_held);
        self.prev_barrel_down = barrel_held;
        self.prev_secondary_barrel_down = secondary_barrel_held;

        let cfg = session.prefs.stylus_buttons.sanitized();
        self.suppress_middle_pan_active = secondary_barrel_held
            && cfg.secondary_barrel_button != StylusButtonAction::PanCanvasHold;

        let preferred_button = sm_out
            .active_hold_button
            .or(sm_out.priority_button)
            .or(input.platform_priority_button);

        let desired_hold = if input.allow_shortcuts {
            resolve_desired_hold_action(
                cfg,
                eraser_inverted,
                barrel_held,
                secondary_barrel_held,
                preferred_button,
            )
        } else {
            None
        };
        let wants_pan = desired_hold == Some(StylusButtonAction::PanCanvasHold);
        if self.pan_override_active != wants_pan {
            self.pan_override_active = wants_pan;
            outcome.pan_override_changed = true;
        }

        let rescue_stroke = gesture_in_progress
            && sm_out.rescue_newborn_stroke
            && session.live_stroke.is_some()
            && !input.selection_drag_active
            && desired_hold.is_some();

        if gesture_in_progress && !rescue_stroke {
            return outcome;
        }

        if rescue_stroke {
            outcome.cancel_newborn_stroke = true;
        }

        let desired_tool = desired_hold.and_then(hold_tool_for_action);
        self.apply_hold_tool(session, current_freeform_lasso, desired_tool, &mut outcome);

        if !rescue_stroke
            && self.active_hold_tool.is_none()
            && !self.pan_override_active
            && input.allow_instant_actions
            && let Some(action) =
                pick_instant_action(cfg, barrel_triggered, secondary_triggered, preferred_button)
                    .or_else(|| {
                        pick_discrete_tap_fallback_action(
                            cfg,
                            input.barrel_tap_gestures,
                            input.secondary_barrel_tap_gestures,
                            preferred_button,
                        )
                    })
        {
            let effective_tool = outcome.switch_tool.unwrap_or(session.active_tool);
            let effective_last_pen = outcome
                .restore_last_pen_kind
                .unwrap_or(session.last_pen_kind);
            let effective_lasso = outcome.set_freeform_lasso.unwrap_or(current_freeform_lasso);
            self.apply_instant_action_state(
                effective_tool,
                effective_last_pen,
                effective_lasso,
                action,
                &mut outcome,
            );
        }

        outcome
    }

    /// Promotes pen barrel contact presses (`Secondary` for Primary Barrel, `Middle` for
    /// Secondary Barrel) into `Primary` presses while a hold tool (such as Eraser, Lasso,
    /// or Highlighter hold) is active. Pure mouse clicks remain untouched.
    pub fn remap_barrel_contact_events(&mut self, raw_input: &mut egui::RawInput) {
        let can_promote = self.active_hold_tool.is_some()
            && !self.pan_override_active
            && !(self.platform_pen_contact_available && self.is_pen_hovering_without_contact());
        for ev in &mut raw_input.events {
            match ev {
                egui::Event::PointerButton {
                    button,
                    pressed: true,
                    ..
                } if can_promote => {
                    let is_primary_barrel =
                        *button == egui::PointerButton::Secondary && self.telemetry.barrel_held;
                    let is_secondary_barrel = *button == egui::PointerButton::Middle
                        && self.telemetry.secondary_barrel_held;
                    if is_primary_barrel || is_secondary_barrel {
                        self.promoted_barrel_button = Some(*button);
                        *button = egui::PointerButton::Primary;
                    }
                }
                egui::Event::PointerButton {
                    button,
                    pressed: false,
                    ..
                } if self.promoted_barrel_button == Some(*button) => {
                    *button = egui::PointerButton::Primary;
                    self.promoted_barrel_button = None;
                }
                egui::Event::PointerGone => {
                    self.promoted_barrel_button = None;
                }
                _ => {}
            }
        }
    }

    /// Injects synthetic `Primary` pointer events from platform `PointerEvent` pen
    /// contact when a browser omits compatibility mouse events (such as inverted eraser
    /// tip `button == 5` or suppressed barrel `mousedown`), without duplicating native
    /// `Primary` events.
    pub fn apply_pen_contact_events(
        &mut self,
        raw_input: &mut egui::RawInput,
        contacts: &[PenContactEvent],
    ) {
        if contacts.is_empty() {
            if self.synthetic_contact_active
                && raw_input
                    .events
                    .iter()
                    .any(|ev| matches!(ev, egui::Event::PointerGone))
            {
                self.synthetic_contact_active = false;
            }
            return;
        }

        let has_native_primary_down = raw_input.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        });
        let has_native_primary_up = raw_input.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        });
        let hold_tool_ready = self.active_hold_tool.is_some() && !self.pan_override_active;

        for contact in contacts {
            if !contact.pos.x.is_finite() || !contact.pos.y.is_finite() {
                continue;
            }
            match contact.kind {
                PenContactKind::Down => {
                    if hold_tool_ready && !has_native_primary_down && !self.synthetic_contact_active
                    {
                        self.synthetic_contact_active = true;
                        raw_input
                            .events
                            .push(egui::Event::PointerMoved(contact.pos));
                        raw_input.events.push(egui::Event::PointerButton {
                            pos: contact.pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: contact.modifiers,
                        });
                    }
                }
                PenContactKind::Move => {
                    if self.synthetic_contact_active {
                        raw_input
                            .events
                            .push(egui::Event::PointerMoved(contact.pos));
                    }
                }
                PenContactKind::Up | PenContactKind::Cancel => {
                    if self.synthetic_contact_active {
                        self.synthetic_contact_active = false;
                        if !has_native_primary_up {
                            raw_input
                                .events
                                .push(egui::Event::PointerMoved(contact.pos));
                            raw_input.events.push(egui::Event::PointerButton {
                                pos: contact.pos,
                                button: egui::PointerButton::Primary,
                                pressed: false,
                                modifiers: contact.modifiers,
                            });
                        }
                    }
                }
            }
        }
    }

    /// Injects sub-frame historical stylus moves and stylus hover pointer events ahead
    /// of `egui`'s frame processing so drawing and hover reticles track full digitizer rate.
    pub fn apply_platform_stylus_point_events(
        &mut self,
        raw_input: &mut egui::RawInput,
        pixels_per_point: f32,
        events: &[PlatformStylusPointEvent],
    ) {
        if events.is_empty() {
            return;
        }
        let mut batch = parse_platform_stylus_point_events(events, pixels_per_point);
        if batch.has_historical_moves {
            self.inject_historical_stylus_moves(raw_input, &mut batch.per_id);
        }
        if !self.has_live_pen_touch()
            && let Some(hover) = batch.hover
        {
            match hover {
                PendingHoverAction::Move(pos) => {
                    self.pen_in_proximity = true;
                    if pos.x.is_finite() && pos.y.is_finite() {
                        self.last_pen_pos = Some(pos);
                    }
                    raw_input.events.push(egui::Event::PointerMoved(pos));
                }
                PendingHoverAction::Exit => {
                    self.last_pen_pos = None;
                    if !self.pen_in_contact && self.os_pen_id.is_none() {
                        self.pen_in_proximity = false;
                    }
                    let already_gone =
                        matches!(raw_input.events.last(), Some(egui::Event::PointerGone));
                    if !already_gone {
                        raw_input.events.push(egui::Event::PointerGone);
                    }
                }
            }
        }
    }

    fn inject_historical_stylus_moves(
        &mut self,
        raw_input: &mut egui::RawInput,
        per_id: &mut [(egui::TouchId, VecDeque<BufferedHistoricalMove>)],
    ) {
        let mut last_pos_by_id: Vec<(egui::TouchId, egui::Pos2)> = Vec::new();
        if let Some((prev_id, prev_pos)) = self.last_injected_pen_pos
            && self.is_live_pen_touch(prev_id)
        {
            last_pos_by_id.push((prev_id, prev_pos));
        }
        let mut ended_ids: Vec<egui::TouchId> = Vec::new();
        let old = std::mem::take(&mut raw_input.events);
        let mut out = Vec::with_capacity(old.len().saturating_add(16));

        for ev in old {
            let egui::Event::Touch {
                device_id,
                id,
                phase,
                pos,
                ..
            } = ev
            else {
                out.push(ev);
                continue;
            };
            if self.is_pen_touch(id, None) || queue_for_touch_opt_mut(per_id, id).is_some() {
                self.last_pen_touch_device_id = Some(device_id);
            }
            match phase {
                egui::TouchPhase::Start => {
                    set_last_pos(&mut last_pos_by_id, id, pos);
                }
                egui::TouchPhase::Move => {
                    if let Some(q) = queue_for_touch_opt_mut(per_id, id) {
                        drain_moves_until_commit(
                            q,
                            &mut out,
                            &mut last_pos_by_id,
                            (device_id, id, Some(pos)),
                        );
                    }
                    set_last_pos(&mut last_pos_by_id, id, pos);
                }
                egui::TouchPhase::End => {
                    if let Some(q) = queue_for_touch_opt_mut(per_id, id) {
                        drain_remaining_moves(
                            q,
                            &mut out,
                            &mut last_pos_by_id,
                            (device_id, id, Some(pos)),
                        );
                    }
                    clear_last_pos(&mut last_pos_by_id, id);
                    ended_ids.push(id);
                }
                egui::TouchPhase::Cancel => {
                    if let Some(q) = queue_for_touch_opt_mut(per_id, id) {
                        q.clear();
                    }
                    clear_last_pos(&mut last_pos_by_id, id);
                    ended_ids.push(id);
                }
            }
            out.push(ev);
        }

        let fallback_dev = self
            .last_pen_touch_device_id
            .unwrap_or(egui::TouchDeviceId(0));
        for (id, q) in per_id.iter_mut() {
            if !ended_ids.contains(id) && self.is_live_pen_touch(*id) {
                drain_remaining_moves(q, &mut out, &mut last_pos_by_id, (fallback_dev, *id, None));
            }
        }

        self.last_injected_pen_pos = last_pos_by_id
            .into_iter()
            .rev()
            .find(|(id, _)| self.is_live_pen_touch(*id));
        raw_input.events = out;
    }
}

const MIN_HISTORICAL_POINT_DIST_SQ: f32 = 0.25 * 0.25;

#[derive(Clone, Copy, Debug)]
enum BufferedHistoricalMove {
    Point { pos: egui::Pos2, pressure: f32 },
    Commit,
}

#[derive(Clone, Copy, Debug)]
enum PendingHoverAction {
    Move(egui::Pos2),
    Exit,
}

#[derive(Default)]
struct PlatformStylusPointBatch {
    per_id: Vec<(egui::TouchId, VecDeque<BufferedHistoricalMove>)>,
    has_historical_moves: bool,
    hover: Option<PendingHoverAction>,
}

fn drain_moves_until_commit(
    q: &mut VecDeque<BufferedHistoricalMove>,
    out: &mut Vec<egui::Event>,
    last_pos_by_id: &mut Vec<(egui::TouchId, egui::Pos2)>,
    meta: (egui::TouchDeviceId, egui::TouchId, Option<egui::Pos2>),
) {
    let (device_id, id, next_anchor) = meta;
    let mut last_pos = get_last_pos(last_pos_by_id, id);
    while let Some(front) = q.pop_front() {
        match front {
            BufferedHistoricalMove::Commit => break,
            BufferedHistoricalMove::Point { pos, pressure } => {
                push_historical_move(
                    out,
                    &mut last_pos,
                    (device_id, id, pos, pressure),
                    next_anchor,
                );
            }
        }
    }
    if let Some(pos) = last_pos {
        set_last_pos(last_pos_by_id, id, pos);
    }
}

fn drain_remaining_moves(
    q: &mut VecDeque<BufferedHistoricalMove>,
    out: &mut Vec<egui::Event>,
    last_pos_by_id: &mut Vec<(egui::TouchId, egui::Pos2)>,
    meta: (egui::TouchDeviceId, egui::TouchId, Option<egui::Pos2>),
) {
    let (device_id, id, next_anchor) = meta;
    let mut last_pos = get_last_pos(last_pos_by_id, id);
    while let Some(front) = q.pop_front() {
        if let BufferedHistoricalMove::Point { pos, pressure } = front {
            push_historical_move(
                out,
                &mut last_pos,
                (device_id, id, pos, pressure),
                next_anchor,
            );
        }
    }
    if let Some(pos) = last_pos {
        set_last_pos(last_pos_by_id, id, pos);
    }
}

fn clean_pixels_per_point(pixels_per_point: f32) -> f32 {
    if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    }
}

fn px_to_logical_pos(x_px: f32, y_px: f32, ppp: f32) -> Option<egui::Pos2> {
    if !x_px.is_finite() || !y_px.is_finite() {
        return None;
    }
    let pos = egui::pos2(x_px / ppp, y_px / ppp);
    (pos.x.is_finite() && pos.y.is_finite()).then_some(pos)
}

fn queue_for_touch_mut(
    per_id: &mut Vec<(egui::TouchId, VecDeque<BufferedHistoricalMove>)>,
    id: egui::TouchId,
) -> &mut VecDeque<BufferedHistoricalMove> {
    if !per_id.iter().any(|(tid, _)| *tid == id) {
        if per_id.len() >= MAX_IGNORED_TOUCHES {
            per_id.remove(0);
        }
        per_id.push((id, VecDeque::new()));
    }
    let idx = per_id
        .iter()
        .position(|(tid, _)| *tid == id)
        .unwrap_or_else(|| per_id.len().saturating_sub(1));
    &mut per_id[idx].1
}

fn queue_for_touch_opt_mut(
    per_id: &mut [(egui::TouchId, VecDeque<BufferedHistoricalMove>)],
    id: egui::TouchId,
) -> Option<&mut VecDeque<BufferedHistoricalMove>> {
    per_id
        .iter_mut()
        .find_map(|(tid, q)| (*tid == id).then_some(q))
}

fn get_last_pos(
    last_pos_by_id: &[(egui::TouchId, egui::Pos2)],
    id: egui::TouchId,
) -> Option<egui::Pos2> {
    last_pos_by_id
        .iter()
        .find_map(|(tid, pos)| (*tid == id).then_some(*pos))
}

fn set_last_pos(
    last_pos_by_id: &mut Vec<(egui::TouchId, egui::Pos2)>,
    id: egui::TouchId,
    pos: egui::Pos2,
) {
    if let Some((_, existing)) = last_pos_by_id.iter_mut().find(|(tid, _)| *tid == id) {
        *existing = pos;
    } else if last_pos_by_id.len() < MAX_IGNORED_TOUCHES {
        last_pos_by_id.push((id, pos));
    }
}

fn clear_last_pos(last_pos_by_id: &mut Vec<(egui::TouchId, egui::Pos2)>, id: egui::TouchId) {
    last_pos_by_id.retain(|(tid, _)| *tid != id);
}

fn point_distinct(pos: egui::Pos2, prev: Option<egui::Pos2>, next: Option<egui::Pos2>) -> bool {
    prev.is_none_or(|p| (pos - p).length_sq() >= MIN_HISTORICAL_POINT_DIST_SQ)
        && next.is_none_or(|n| (pos - n).length_sq() >= MIN_HISTORICAL_POINT_DIST_SQ)
}

fn push_historical_move(
    out: &mut Vec<egui::Event>,
    last_pos: &mut Option<egui::Pos2>,
    meta: (egui::TouchDeviceId, egui::TouchId, egui::Pos2, f32),
    next_anchor: Option<egui::Pos2>,
) {
    let (device_id, id, pos, pressure) = meta;
    if point_distinct(pos, *last_pos, next_anchor) {
        out.push(egui::Event::Touch {
            device_id,
            id,
            phase: egui::TouchPhase::Move,
            pos,
            force: Some(pressure),
        });
        *last_pos = Some(pos);
    }
}

fn parse_platform_stylus_point_events(
    events: &[PlatformStylusPointEvent],
    pixels_per_point: f32,
) -> PlatformStylusPointBatch {
    let ppp = clean_pixels_per_point(pixels_per_point);
    let mut batch = PlatformStylusPointBatch::default();
    for ev in events {
        match *ev {
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id,
                x_px,
                y_px,
                pressure,
            } => {
                if let Some(pos) = px_to_logical_pos(x_px, y_px, ppp) {
                    let clean_p = if pressure.is_finite() {
                        pressure.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    queue_for_touch_mut(&mut batch.per_id, egui::TouchId(pointer_id)).push_back(
                        BufferedHistoricalMove::Point {
                            pos,
                            pressure: clean_p,
                        },
                    );
                    batch.has_historical_moves = true;
                }
            }
            PlatformStylusPointEvent::MoveCommit { pointer_id } => {
                queue_for_touch_mut(&mut batch.per_id, egui::TouchId(pointer_id))
                    .push_back(BufferedHistoricalMove::Commit);
            }
            PlatformStylusPointEvent::HoverMove { x_px, y_px } => {
                if let Some(pos) = px_to_logical_pos(x_px, y_px, ppp) {
                    batch.hover = Some(PendingHoverAction::Move(pos));
                }
            }
            PlatformStylusPointEvent::HoverExit => {
                batch.hover = Some(PendingHoverAction::Exit);
            }
        }
    }
    batch
}

const MAX_IGNORED_TOUCHES: usize = 32;
const POST_PEN_MOUSE_GRACE_S: f64 = 0.08;
const SUPPRESSED_TOUCH_RESCUE_MAX_AGE_S: f64 = 0.20;

#[derive(Clone, Copy, Debug)]
struct SuppressedProximityTouch {
    device_id: egui::TouchDeviceId,
    id: egui::TouchId,
    start_pos: egui::Pos2,
    current_pos: egui::Pos2,
    start_time_s: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct NonPenContactTrack {
    id: egui::TouchId,
    pos: egui::Pos2,
    start_seq: u64,
    ended: bool,
    canceled_by_platform: bool,
}

fn pointer_pos_matches_touch(pointer_pos: egui::Pos2, touch_pos: egui::Pos2) -> bool {
    pointer_pos.x.is_finite()
        && pointer_pos.y.is_finite()
        && touch_pos.x.is_finite()
        && touch_pos.y.is_finite()
        && (pointer_pos - touch_pos).length_sq() <= 4.0
}

fn is_touch_paired_pointer_event(
    ev: &egui::Event,
    pos: egui::Pos2,
    phase: egui::TouchPhase,
) -> bool {
    match ev {
        egui::Event::PointerMoved(p) => pointer_pos_matches_touch(*p, pos),
        egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            ..
        } => {
            pointer_pos_matches_touch(*p, pos)
                && ((phase == egui::TouchPhase::Start && *pressed)
                    || (matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
                        && !*pressed))
        }
        egui::Event::PointerGone => {
            matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
        }
        _ => false,
    }
}

fn is_candidate_touch_pointer_event(ev: &egui::Event) -> bool {
    matches!(
        ev,
        egui::Event::PointerMoved(_)
            | egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                ..
            }
            | egui::Event::PointerGone
    )
}

/// Detects web-ordered (`eframe`) touch emulation where up to 3 paired pointer events
/// (`PointerMoved`, `PointerButton::Primary`, `PointerGone`) immediately precede their
/// corresponding `Event::Touch`. Returns the index of that `Event::Touch` when every
/// intervening event in `start_idx..touch_idx` belongs to it.
fn touch_prefix_index(events: &[egui::Event], start_idx: usize) -> Option<usize> {
    if !events
        .get(start_idx)
        .is_some_and(is_candidate_touch_pointer_event)
    {
        return None;
    }
    let max_offset = (events.len().saturating_sub(start_idx + 1)).min(3);
    for offset in 1..=max_offset {
        let idx = start_idx + offset;
        match &events[idx] {
            egui::Event::Touch { pos, phase, .. } => {
                let all_paired = events[start_idx..idx]
                    .iter()
                    .all(|ev| is_touch_paired_pointer_event(ev, *pos, *phase));
                return all_paired.then_some(idx);
            }
            ev if is_candidate_touch_pointer_event(ev) => {}
            _ => return None,
        }
    }
    None
}

fn touch_tail_count(
    events: &[egui::Event],
    touch_idx: usize,
    pos: egui::Pos2,
    phase: egui::TouchPhase,
) -> usize {
    events.get(touch_idx + 1..).map_or(0, |rest| {
        rest.iter()
            .take(3)
            .take_while(|ev| is_touch_paired_pointer_event(ev, pos, phase))
            .count()
    })
}

fn pointer_button_mask(button: egui::PointerButton) -> u8 {
    match button {
        egui::PointerButton::Primary => 1,
        egui::PointerButton::Secondary => 2,
        egui::PointerButton::Middle => 4,
        egui::PointerButton::Extra1 => 8,
        egui::PointerButton::Extra2 => 16,
    }
}

/// Infers `Touch` or `Mouse` from a raw event batch when no direct pen stream is active,
/// ignoring touch-paired synthetic pointer events.
#[must_use]
pub fn infer_non_pen_pointer_kind(
    events: &[egui::Event],
    prev: PointerDeviceKind,
) -> PointerDeviceKind {
    if events.iter().any(|ev| {
        matches!(
            ev,
            egui::Event::Touch {
                phase: egui::TouchPhase::Start | egui::TouchPhase::Move,
                ..
            }
        )
    }) {
        return PointerDeviceKind::Touch;
    }
    let mut i = 0;
    while i < events.len() {
        if let Some(touch_idx) = touch_prefix_index(events, i) {
            i = touch_idx + 1;
            continue;
        }
        match &events[i] {
            egui::Event::Touch { pos, phase, .. } => {
                i += 1 + touch_tail_count(events, i, *pos, *phase);
            }
            egui::Event::PointerMoved(_)
            | egui::Event::PointerButton { .. }
            | egui::Event::MouseWheel { .. } => return PointerDeviceKind::Mouse,
            _ => i += 1,
        }
    }
    if prev == PointerDeviceKind::Pen {
        PointerDeviceKind::Unknown
    } else {
        prev
    }
}

fn direct_pen_logical_pos(x: f32, y: f32, clean_zoom: f32) -> Option<egui::Pos2> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let pos = egui::pos2(x / clean_zoom, y / clean_zoom);
    (pos.x.is_finite() && pos.y.is_finite()).then_some(pos)
}

fn batch_has_explicit_mouse_action(events: &[egui::Event]) -> bool {
    let mut i = 0;
    while i < events.len() {
        if let Some(touch_idx) = touch_prefix_index(events, i) {
            i = touch_idx + 1;
            continue;
        }
        match &events[i] {
            egui::Event::Touch { pos, phase, .. } => {
                i += 1 + touch_tail_count(events, i, *pos, *phase);
            }
            egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. } => return true,
            _ => i += 1,
        }
    }
    false
}

fn batch_has_touch_id(events: &[egui::Event], target: egui::TouchId) -> bool {
    events
        .iter()
        .any(|ev| matches!(ev, egui::Event::Touch { id, .. } if *id == target))
}

fn push_bounded_touch_id(list: &mut Vec<egui::TouchId>, id: egui::TouchId) {
    if !list.contains(&id) {
        if list.len() >= MAX_IGNORED_TOUCHES {
            list.remove(0);
        }
        list.push(id);
    }
}

fn batch_has_multi_force_touches(events: &[egui::Event]) -> bool {
    let mut first: Option<egui::TouchId> = None;
    for ev in events {
        if let egui::Event::Touch {
            id, force: Some(f), ..
        } = *ev
            && f.is_finite()
            && f > 0.0
        {
            match first {
                None => first = Some(id),
                Some(prev) if prev != id => return true,
                Some(_) => {}
            }
        }
    }
    false
}

fn has_later_touch_start(events: &[egui::Event], id: egui::TouchId) -> bool {
    events.iter().any(|ev| {
        matches!(
            ev,
            egui::Event::Touch {
                id: tid,
                phase: egui::TouchPhase::Start,
                ..
            } if *tid == id
        )
    })
}

fn find_pending_touch_start_index(
    pending: &VecDeque<(u64, egui::TouchId, PlatformTouchClass, Option<egui::Pos2>)>,
    id: egui::TouchId,
    pos: egui::Pos2,
) -> Option<usize> {
    const MATCH_RADIUS_SQ: f32 = 24.0 * 24.0;
    let mut best_idx = None;
    let mut best_dist_sq = f32::INFINITY;
    for (idx, (_, tid, _, opt_pos)) in pending.iter().enumerate() {
        if *tid != id {
            continue;
        }
        match opt_pos {
            Some(p) if p.x.is_finite() && p.y.is_finite() => {
                let d2 = (*p - pos).length_sq();
                if d2 <= MATCH_RADIUS_SQ && d2 < best_dist_sq {
                    best_dist_sq = d2;
                    best_idx = Some(idx);
                }
            }
            _ if best_idx.is_none() => {
                best_idx = Some(idx);
            }
            _ => {}
        }
    }
    best_idx
}

#[derive(Clone, Copy)]
struct SanitizeFrameFlags {
    os_pen_id: Option<u64>,
    has_pen_hook: bool,
    multi_force_touches_in_batch: bool,
    pen_active_now: bool,
    batch_has_pen: bool,
    now_s: Option<f64>,
}

impl Stylus {
    /// True when `id` belongs to a palm/non-pen contact rejected while the stylus is active.
    #[must_use]
    pub fn is_ignored_touch(&self, id: egui::TouchId) -> bool {
        self.ignored_touch_ids.contains(&id)
    }

    /// Monotonic contact sequence watermark captured at the start of the current frame.
    #[must_use]
    pub fn frame_start_contact_seq(&self) -> u64 {
        self.frame_start_contact_seq
    }

    /// Monotonic contact sequence watermark after all touches seen so far in this frame.
    #[must_use]
    pub fn current_contact_seq(&self) -> u64 {
        self.next_contact_seq
    }

    /// True when a non-pen touch (distinct from `primary_touch_id` and not OS-canceled)
    /// landed at or after `armed_since_seq` and remains physically down right now.
    #[must_use]
    pub fn has_secondary_modifier_touch(
        &self,
        primary_touch_id: Option<egui::TouchId>,
        armed_since_seq: u64,
    ) -> bool {
        self.active_non_pen_contacts.iter().any(|c| {
            !c.ended
                && !c.canceled_by_platform
                && Some(c.id) != primary_touch_id
                && c.start_seq >= armed_since_seq
        })
    }

    /// Isolates stylus pointer updates from resting palm touches, premature hover-end `PointerGone`,
    /// and spurious OS mouse-promotion `PointerMoved` events before `egui` processes `raw_input`.
    pub fn sanitize_raw_input(
        &mut self,
        raw_input: &mut egui::RawInput,
        os_pen_id: Option<u64>,
        has_pen_hook: bool,
    ) {
        self.sanitize_raw_input_with_proximity(
            raw_input,
            os_pen_id,
            os_pen_id.is_some(),
            has_pen_hook,
        );
    }

    /// Isolates stylus pointer updates with explicit platform hover proximity in addition to `os_pen_id`.
    pub fn sanitize_raw_input_with_proximity(
        &mut self,
        raw_input: &mut egui::RawInput,
        os_pen_id: Option<u64>,
        pen_in_proximity: bool,
        has_pen_hook: bool,
    ) {
        self.sanitize_raw_input_for_platform(
            raw_input,
            RawInputSanitizeOptions {
                os_pen_id,
                pen_in_proximity,
                has_pen_hook,
                suppress_foreign_pointer: false,
            },
        );
    }

    /// Isolates stylus updates from resting palm touches and optionally suppresses foreign
    /// `wl_pointer` events (touchpad, trackpoint, or compositor fallback) while a direct pen
    /// protocol owns the stylus.
    pub fn sanitize_raw_input_for_platform(
        &mut self,
        raw_input: &mut egui::RawInput,
        opts: RawInputSanitizeOptions,
    ) {
        let RawInputSanitizeOptions {
            os_pen_id,
            pen_in_proximity,
            has_pen_hook,
            suppress_foreign_pointer,
        } = opts;
        self.prune_ended_touches();
        self.frame_start_contact_seq = self.next_contact_seq;
        self.inject_synthetic_touches(raw_input);
        self.frame_emulated_non_pen_press_positions.clear();
        self.direct_pen_contact_in_frame = false;
        self.direct_pen_active_in_frame = false;
        let prev_os_pen_id = self.os_pen_id;
        let prev_pen_proximity = self.pen_in_proximity;
        self.platform_pen_identity_available = has_pen_hook;
        self.os_pen_id = os_pen_id;
        if os_pen_id.is_none() && self.active_pen_touch_ids.is_empty() && !self.pen_in_contact {
            self.last_pen_touch_id = None;
        }
        self.pen_in_proximity = pen_in_proximity || os_pen_id.is_some();
        if self.pen_in_proximity || suppress_foreign_pointer {
            self.hardware_seen_in_session = true;
        }

        let now_s = raw_input.time.filter(|t| t.is_finite() && *t >= 0.0);
        let explicit_mouse = batch_has_explicit_mouse_action(&raw_input.events);
        let multi_force_touches_in_batch = batch_has_multi_force_touches(&raw_input.events);
        let batch_pen_touch_id = self.find_batch_pen_touch_id(
            &raw_input.events,
            os_pen_id,
            has_pen_hook,
            multi_force_touches_in_batch,
        );
        let batch_has_pen = batch_pen_touch_id.is_some();
        if self.is_pen_in_contact() || batch_has_pen {
            self.suppressed_proximity_touches.clear();
        }

        if os_pen_id.is_none() && explicit_mouse && !suppress_foreign_pointer {
            self.last_pen_activity_s = None;
            if !batch_has_pen {
                self.last_pen_touch_id = None;
            }
        }
        if (os_pen_id.is_some() || batch_has_pen || suppress_foreign_pointer)
            && let Some(t) = now_s
        {
            self.last_pen_activity_s = Some(t);
        }

        let within_grace = !explicit_mouse
            && !self.pen_in_proximity
            && os_pen_id.is_none()
            && matches!(
                (now_s, self.last_pen_activity_s),
                (Some(now), Some(last)) if now >= last && (now - last) <= POST_PEN_MOUSE_GRACE_S
            );
        let suppress_mouse_moves =
            os_pen_id.is_some() || batch_has_pen || within_grace || suppress_foreign_pointer;
        let pen_active_now = self.pen_in_proximity
            || self.has_live_pen_touch()
            || batch_has_pen
            || suppress_foreign_pointer;
        let flags = SanitizeFrameFlags {
            os_pen_id,
            has_pen_hook,
            multi_force_touches_in_batch,
            pen_active_now,
            batch_has_pen,
            now_s,
        };

        let old = std::mem::take(&mut raw_input.events);
        let mut out = Vec::with_capacity(old.len().saturating_add(4));
        if pen_active_now && !self.forwarded_non_pen_touches.is_empty() {
            let keep_pen = batch_pen_touch_id.or_else(|| os_pen_id.map(egui::TouchId));
            self.cancel_forwarded_non_pen_touches(keep_pen, &mut out);
        }
        if !pen_active_now && !self.suppressed_proximity_touches.is_empty() {
            self.maybe_rescue_suppressed_proximity_touches(&old, now_s, &mut out);
        }
        let mut last_pointer_move_was_phantom_hover = false;
        let mut i = 0;
        while i < old.len() {
            if let Some(touch_idx) = touch_prefix_index(&old, i) {
                let paired = &old[i..touch_idx];
                let has_later_start = match old[touch_idx] {
                    egui::Event::Touch { id, .. } => {
                        has_later_touch_start(&old[touch_idx + 1..], id)
                    }
                    _ => false,
                };
                if let Some(is_phantom) = self.emit_sanitized_touch(
                    &old[touch_idx],
                    paired,
                    flags,
                    has_later_start,
                    &mut out,
                ) {
                    last_pointer_move_was_phantom_hover = is_phantom;
                }
                i = touch_idx + 1;
                continue;
            }
            match &old[i] {
                egui::Event::Touch { id, phase, pos, .. } => {
                    let tail_len = touch_tail_count(&old, i, *pos, *phase);
                    let tail = &old[i + 1..i + 1 + tail_len];
                    let has_later_start = has_later_touch_start(&old[i + 1 + tail_len..], *id);
                    if let Some(is_phantom) =
                        self.emit_sanitized_touch(&old[i], tail, flags, has_later_start, &mut out)
                    {
                        last_pointer_move_was_phantom_hover = is_phantom;
                    }
                    i += 1 + tail_len;
                }
                other => {
                    if let Some(is_phantom) = self.emit_sanitized_non_touch_event(
                        other,
                        suppress_mouse_moves,
                        suppress_foreign_pointer,
                        &mut out,
                    ) {
                        last_pointer_move_was_phantom_hover = is_phantom;
                    }
                    i += 1;
                }
            }
        }

        if (prev_os_pen_id.is_some() || prev_pen_proximity)
            && !self.pen_in_proximity
            && !suppress_foreign_pointer
            && !out.iter().any(|ev| matches!(ev, egui::Event::PointerGone))
            && (last_pointer_move_was_phantom_hover
                || !out
                    .iter()
                    .any(|ev| matches!(ev, egui::Event::PointerMoved(_))))
        {
            out.push(egui::Event::PointerGone);
        }

        self.finalize_pen_frame_state(os_pen_id, has_pen_hook, &out);
        raw_input.events = out;
    }

    fn emit_sanitized_non_touch_event(
        &mut self,
        event: &egui::Event,
        suppress_mouse_moves: bool,
        suppress_foreign_pointer: bool,
        out: &mut Vec<egui::Event>,
    ) -> Option<bool> {
        match event {
            egui::Event::PointerMoved(_) => {
                if suppress_mouse_moves {
                    None
                } else {
                    out.push(event.clone());
                    Some(false)
                }
            }
            egui::Event::PointerGone => {
                if !self.pen_in_proximity && !suppress_foreign_pointer {
                    out.push(event.clone());
                }
                None
            }
            egui::Event::PointerButton {
                button, pressed, ..
            } => {
                let bit = pointer_button_mask(*button);
                if *pressed && suppress_foreign_pointer {
                    self.suppressed_foreign_buttons |= bit;
                    return None;
                }
                if !*pressed && (self.suppressed_foreign_buttons & bit) != 0 {
                    self.suppressed_foreign_buttons &= !bit;
                    return None;
                }
                if !*pressed
                    && *button == egui::PointerButton::Primary
                    && self.direct_pen_contact_active
                {
                    return None;
                }
                if !*pressed && *button == egui::PointerButton::Primary {
                    self.emulated_primary_down_by_touch = None;
                }
                out.push(event.clone());
                None
            }
            egui::Event::WindowFocused(false) => {
                self.suppressed_foreign_buttons = 0;
                out.push(event.clone());
                None
            }
            other => {
                out.push(other.clone());
                None
            }
        }
    }

    /// Injects surface-local events from a direct native tablet protocol (such as Wayland
    /// `zwp_tablet_v2`) as authoritative `egui` pointer updates and primary button contacts.
    pub fn apply_direct_pen_events(
        &mut self,
        raw_input: &mut egui::RawInput,
        zoom_factor: f32,
        base_modifiers: egui::Modifiers,
        events: &[PlatformDirectPenEvent],
    ) {
        let clean_zoom = if zoom_factor.is_finite() && zoom_factor > 0.0 {
            zoom_factor
        } else {
            1.0
        };
        let modifiers = raw_input
            .events
            .iter()
            .rev()
            .find_map(|ev| match ev {
                egui::Event::ModifiersChanged(m) => Some(*m),
                _ => None,
            })
            .unwrap_or(base_modifiers);
        let has_terminal_event = events.iter().any(|ev| {
            matches!(
                ev,
                PlatformDirectPenEvent::Up { .. }
                    | PlatformDirectPenEvent::Cancel { .. }
                    | PlatformDirectPenEvent::HoverExit
            )
        });
        if self.direct_pen_contact_active
            && !has_terminal_event
            && raw_input
                .events
                .iter()
                .any(|ev| matches!(ev, egui::Event::WindowFocused(false)))
        {
            let pos = self.last_pen_pos.unwrap_or(egui::Pos2::ZERO);
            self.direct_pen_contact_active = false;
            raw_input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            });
        }
        if events.is_empty() {
            return;
        }
        for ev in events {
            self.apply_one_direct_pen_event(raw_input, clean_zoom, modifiers, *ev);
        }
    }

    fn apply_one_direct_pen_event(
        &mut self,
        raw_input: &mut egui::RawInput,
        clean_zoom: f32,
        modifiers: egui::Modifiers,
        ev: PlatformDirectPenEvent,
    ) {
        match ev {
            PlatformDirectPenEvent::HoverMove { x, y } => {
                let Some(pos) = direct_pen_logical_pos(x, y, clean_zoom) else {
                    return;
                };
                self.last_pen_pos = Some(pos);
                self.direct_pen_active_in_frame = true;
                self.pen_in_proximity = true;
                if !self.direct_pen_contact_active {
                    raw_input.events.push(egui::Event::PointerMoved(pos));
                }
            }
            PlatformDirectPenEvent::Down { x, y } => {
                let Some(pos) = direct_pen_logical_pos(x, y, clean_zoom) else {
                    return;
                };
                self.last_pen_pos = Some(pos);
                self.direct_pen_active_in_frame = true;
                self.direct_pen_contact_in_frame = true;
                self.pen_in_proximity = true;
                if self.direct_pen_contact_active {
                    raw_input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    });
                }
                self.direct_pen_contact_active = true;
                raw_input.events.push(egui::Event::PointerMoved(pos));
                raw_input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                });
            }
            PlatformDirectPenEvent::Move { x, y } => {
                let Some(pos) = direct_pen_logical_pos(x, y, clean_zoom) else {
                    return;
                };
                self.last_pen_pos = Some(pos);
                self.direct_pen_active_in_frame = true;
                if self.direct_pen_contact_active {
                    self.direct_pen_contact_in_frame = true;
                }
                raw_input.events.push(egui::Event::PointerMoved(pos));
            }
            PlatformDirectPenEvent::Up { x, y } => {
                let Some(pos) = direct_pen_logical_pos(x, y, clean_zoom) else {
                    return;
                };
                self.last_pen_pos = Some(pos);
                self.direct_pen_active_in_frame = true;
                if self.direct_pen_contact_active {
                    self.direct_pen_contact_in_frame = true;
                    self.direct_pen_contact_active = false;
                    raw_input.events.push(egui::Event::PointerMoved(pos));
                    raw_input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    });
                }
            }
            PlatformDirectPenEvent::Cancel { x, y } => {
                let pos = direct_pen_logical_pos(x, y, clean_zoom)
                    .or(self.last_pen_pos)
                    .unwrap_or(egui::Pos2::ZERO);
                self.direct_pen_active_in_frame = true;
                if self.direct_pen_contact_active {
                    self.direct_pen_contact_active = false;
                    raw_input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    });
                }
            }
            PlatformDirectPenEvent::HoverExit => {
                if self.direct_pen_contact_active {
                    let pos = self.last_pen_pos.unwrap_or(egui::Pos2::ZERO);
                    self.direct_pen_contact_active = false;
                    raw_input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    });
                }
                self.last_pen_pos = None;
                if !self.pen_in_contact && self.os_pen_id.is_none() {
                    self.pen_in_proximity = false;
                }
                let has_non_pen_move = raw_input
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerMoved(_)));
                let already_gone =
                    matches!(raw_input.events.last(), Some(egui::Event::PointerGone));
                if !already_gone && (!has_non_pen_move || self.direct_pen_active_in_frame) {
                    raw_input.events.push(egui::Event::PointerGone);
                }
            }
        }
    }

    fn finalize_pen_frame_state(
        &mut self,
        os_pen_id: Option<u64>,
        has_pen_hook: bool,
        out: &[egui::Event],
    ) {
        if has_pen_hook && os_pen_id.is_none() && !self.pen_in_contact && !self.pen_in_proximity {
            self.active_pen_touch_ids
                .retain(|id| batch_has_touch_id(out, *id));
            if self.hover_pen_id.is_none() {
                self.phantom_hover_touch_ids
                    .retain(|id| batch_has_touch_id(out, *id));
            }
        }
        if os_pen_id.is_none() && !self.has_live_pen_touch() && !self.pen_in_contact {
            self.last_pen_touch_id = None;
        }
        if !self.pen_in_proximity
            && !self.has_live_pen_touch()
            && self.emulated_primary_down_by_touch.is_none()
        {
            self.last_pen_pos = None;
        }
    }

    fn inject_synthetic_touches(&mut self, raw_input: &mut egui::RawInput) {
        if self.pending_synthetic_touches.is_empty() {
            return;
        }
        let drained: Vec<_> = self.pending_synthetic_touches.drain(..).collect();
        let has_native_touch = raw_input
            .events
            .iter()
            .any(|ev| matches!(ev, egui::Event::Touch { .. }));
        if has_native_touch {
            return;
        }
        for (id, phase, pos) in drained {
            if phase == egui::TouchPhase::Start {
                let seq = self.next_transition_seq;
                self.next_transition_seq = self.next_transition_seq.saturating_add(1);
                if self.pending_touch_starts.len() >= 64 {
                    self.pending_touch_starts.pop_front();
                }
                self.pending_touch_starts.push_back((
                    seq,
                    id,
                    PlatformTouchClass::NonPen,
                    Some(pos),
                ));
            }
            raw_input.events.push(egui::Event::Touch {
                device_id: egui::TouchDeviceId(0),
                id,
                phase,
                pos,
                force: None,
            });
        }
    }

    fn maybe_rescue_suppressed_proximity_touches(
        &mut self,
        old: &[egui::Event],
        now_s: Option<f64>,
        out: &mut Vec<egui::Event>,
    ) {
        let ignored = &self.ignored_touch_ids;
        self.suppressed_proximity_touches.retain(|s| {
            ignored.contains(&s.id)
                && matches!(
                    (s.start_time_s, now_s),
                    (Some(start), Some(now))
                        if now.is_finite()
                            && start.is_finite()
                            && now >= start
                            && (now - start) <= SUPPRESSED_TOUCH_RESCUE_MAX_AGE_S
                )
        });
        if self.suppressed_proximity_touches.is_empty() {
            return;
        }
        let has_other_non_pen_start = old.iter().any(|ev| {
            let egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                ..
            } = *ev
            else {
                return false;
            };
            if self.suppressed_proximity_touches.iter().any(|s| s.id == id)
                || self.os_pen_id == Some(id.0)
                || self.hover_pen_id == Some(id.0)
            {
                return false;
            }
            let pending_cls = find_pending_touch_start_index(&self.pending_touch_starts, id, pos)
                .and_then(|idx| self.pending_touch_starts.get(idx).map(|(_, _, c, _)| *c));
            !matches!(
                pending_cls,
                Some(PlatformTouchClass::Pen | PlatformTouchClass::HoverPhantom)
            )
        });
        if !has_other_non_pen_start {
            return;
        }
        let rescued = std::mem::take(&mut self.suppressed_proximity_touches);
        for s in rescued {
            self.ignored_touch_ids.retain(|x| *x != s.id);
            self.ended_ignored_touch_ids.retain(|x| *x != s.id);
            self.ended_non_pen_touch_ids.retain(|x| *x != s.id);
            push_bounded_touch_id(&mut self.active_non_pen_touch_ids, s.id);
            self.track_forwarded_non_pen_touch(
                s.device_id,
                s.id,
                egui::TouchPhase::Start,
                s.current_pos,
            );
            out.push(egui::Event::Touch {
                device_id: s.device_id,
                id: s.id,
                phase: egui::TouchPhase::Start,
                pos: s.start_pos,
                force: None,
            });
            if s.current_pos != s.start_pos {
                out.push(egui::Event::Touch {
                    device_id: s.device_id,
                    id: s.id,
                    phase: egui::TouchPhase::Move,
                    pos: s.current_pos,
                    force: None,
                });
            }
        }
    }

    fn record_suppressed_proximity_touch(
        &mut self,
        device_id: egui::TouchDeviceId,
        id: egui::TouchId,
        pos: egui::Pos2,
        now_s: Option<f64>,
    ) {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return;
        }
        if let Some(existing) = self
            .suppressed_proximity_touches
            .iter_mut()
            .find(|s| s.id == id)
        {
            existing.device_id = device_id;
            existing.start_pos = pos;
            existing.current_pos = pos;
            existing.start_time_s = now_s;
            return;
        }
        if self.suppressed_proximity_touches.len() >= MAX_IGNORED_TOUCHES {
            self.suppressed_proximity_touches.remove(0);
        }
        self.suppressed_proximity_touches
            .push(SuppressedProximityTouch {
                device_id,
                id,
                start_pos: pos,
                current_pos: pos,
                start_time_s: now_s,
            });
    }

    fn take_pending_touch_start(
        &mut self,
        id: egui::TouchId,
        pos: egui::Pos2,
    ) -> Option<PlatformTouchClass> {
        let idx = find_pending_touch_start_index(&self.pending_touch_starts, id, pos)?;
        let (start_seq, _, class, _) = self.pending_touch_starts.remove(idx)?;
        let mut scan = 0usize;
        self.pending_touch_starts.retain(|(_, tid, _, _)| {
            let keep = scan >= idx || *tid != id;
            scan += 1;
            keep
        });
        self.pending_touch_releases
            .retain(|(rel_seq, tid, _)| *tid != id || *rel_seq >= start_seq);
        Some(class)
    }

    fn take_pending_touch_start_for_class(
        &mut self,
        id: egui::TouchId,
        target_class: PlatformTouchClass,
    ) -> bool {
        let Some(idx) = self
            .pending_touch_starts
            .iter()
            .position(|(_, tid, class, _)| *tid == id && *class == target_class)
        else {
            return false;
        };
        let Some((start_seq, _, _, _)) = self.pending_touch_starts.remove(idx) else {
            return false;
        };
        let mut scan = 0usize;
        self.pending_touch_starts.retain(|(_, tid, _, _)| {
            let keep = scan >= idx || *tid != id;
            scan += 1;
            keep
        });
        self.pending_touch_releases
            .retain(|(rel_seq, tid, _)| *tid != id || *rel_seq >= start_seq);
        true
    }

    fn take_pending_touch_release(
        &mut self,
        id: egui::TouchId,
    ) -> Option<PlatformTouchTransitionKind> {
        let idx = self
            .pending_touch_releases
            .iter()
            .position(|(_, tid, _)| *tid == id)?;
        self.pending_touch_releases
            .remove(idx)
            .map(|(_, _, kind)| kind)
    }

    fn is_hover_pen_id(&self, id: egui::TouchId, os_pen_id: Option<u64>) -> bool {
        self.hover_pen_id == Some(id.0) && os_pen_id != Some(id.0)
    }

    fn find_batch_pen_touch_id(
        &self,
        events: &[egui::Event],
        os_pen_id: Option<u64>,
        has_pen_hook: bool,
        multi_force_touches_in_batch: bool,
    ) -> Option<egui::TouchId> {
        let mut non_pen_started_in_batch: Vec<egui::TouchId> = Vec::new();
        for (idx, ev) in events.iter().enumerate() {
            let egui::Event::Touch {
                id,
                phase,
                pos,
                force,
                ..
            } = *ev
            else {
                continue;
            };
            let rest = &events[idx + 1..];
            let is_pen = match phase {
                egui::TouchPhase::Start => {
                    let cls = find_pending_touch_start_index(&self.pending_touch_starts, id, pos)
                        .and_then(|idx| self.pending_touch_starts.get(idx).map(|(_, _, c, _)| *c));
                    let started_pen = match cls {
                        Some(PlatformTouchClass::Pen) => true,
                        Some(
                            PlatformTouchClass::NonPen
                            | PlatformTouchClass::HoverPhantom
                            | PlatformTouchClass::SyntheticTouch,
                        ) => false,
                        None => {
                            os_pen_id == Some(id.0)
                                || (!has_pen_hook
                                    && self.active_pointer_kind != PointerDeviceKind::Touch
                                    && !multi_force_touches_in_batch
                                    && force.is_some_and(|f| f.is_finite() && f > 0.0))
                        }
                    };
                    if !started_pen {
                        push_bounded_touch_id(&mut non_pen_started_in_batch, id);
                    } else {
                        non_pen_started_in_batch.retain(|x| *x != id);
                    }
                    started_pen
                }
                egui::TouchPhase::Move => {
                    if non_pen_started_in_batch.contains(&id) {
                        false
                    } else if self.phantom_hover_touch_ids.contains(&id) {
                        !has_later_touch_start(rest, id)
                            && (self
                                .pending_touch_starts
                                .iter()
                                .any(|(_, tid, c, _)| *tid == id && *c == PlatformTouchClass::Pen)
                                || os_pen_id == Some(id.0))
                    } else if self.is_live_pen_touch(id) {
                        true
                    } else if self.is_hover_pen_id(id, os_pen_id)
                        || self.active_non_pen_touch_ids.contains(&id)
                    {
                        false
                    } else {
                        (os_pen_id == Some(id.0)
                            && (self.active_pen_touch_ids.contains(&id)
                                || !has_later_touch_start(rest, id)))
                            || self.active_pen_touch_ids.contains(&id)
                            || (!has_pen_hook
                                && self.active_pointer_kind != PointerDeviceKind::Touch
                                && !self.is_ignored_touch(id)
                                && !multi_force_touches_in_batch
                                && force.is_some_and(|f| f.is_finite() && f > 0.0))
                    }
                }
                egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                    if non_pen_started_in_batch.contains(&id)
                        || self.phantom_hover_touch_ids.contains(&id)
                        || self.active_non_pen_touch_ids.contains(&id)
                    {
                        false
                    } else {
                        self.active_pen_touch_ids.contains(&id)
                            || os_pen_id == Some(id.0)
                            || (self.last_pen_touch_id == Some(id)
                                && !self.is_ignored_touch(id)
                                && !self
                                    .forwarded_non_pen_touches
                                    .iter()
                                    .any(|(_, tid, _)| *tid == id))
                    }
                }
            };
            if is_pen {
                return Some(id);
            }
        }
        None
    }

    fn emit_sanitized_touch(
        &mut self,
        touch_ev: &egui::Event,
        paired: &[egui::Event],
        flags: SanitizeFrameFlags,
        has_later_start_in_batch: bool,
        out: &mut Vec<egui::Event>,
    ) -> Option<bool> {
        let egui::Event::Touch {
            device_id,
            id,
            phase,
            pos,
            force,
        } = *touch_ev
        else {
            return None;
        };
        let fallback_pen_by_force = !flags.has_pen_hook
            && self.active_pointer_kind != PointerDeviceKind::Touch
            && !flags.multi_force_touches_in_batch
            && force.is_some_and(|f| f.is_finite() && f > 0.0);
        let prev_len = out.len();

        let emitted_phantom_move = match phase {
            egui::TouchPhase::Start => {
                let class = match self.take_pending_touch_start(id, pos) {
                    Some(c) => c,
                    None if self.is_hover_pen_id(id, flags.os_pen_id) => {
                        PlatformTouchClass::HoverPhantom
                    }
                    None if flags.os_pen_id == Some(id.0) || fallback_pen_by_force => {
                        PlatformTouchClass::Pen
                    }
                    None => PlatformTouchClass::NonPen,
                };
                match class {
                    PlatformTouchClass::HoverPhantom => {
                        self.emit_phantom_hover_touch(id, phase, pos, out)
                    }
                    PlatformTouchClass::Pen => {
                        self.emit_pen_touch(touch_ev, paired, (id, phase, pos), out);
                        false
                    }
                    PlatformTouchClass::NonPen | PlatformTouchClass::SyntheticTouch => {
                        self.emit_non_pen_touch(
                            touch_ev,
                            paired,
                            (device_id, id, phase, pos),
                            flags,
                            out,
                        );
                        false
                    }
                }
            }
            egui::TouchPhase::Move => self.emit_sanitized_touch_move(
                touch_ev,
                paired,
                flags,
                fallback_pen_by_force,
                has_later_start_in_batch,
                out,
            ),
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                let effective_phase = if phase == egui::TouchPhase::End {
                    match self.take_pending_touch_release(id) {
                        Some(PlatformTouchTransitionKind::Cancel) => egui::TouchPhase::Cancel,
                        _ => egui::TouchPhase::End,
                    }
                } else {
                    let _ = self.take_pending_touch_release(id);
                    egui::TouchPhase::Cancel
                };
                let effective_ev = if effective_phase != phase {
                    egui::Event::Touch {
                        device_id,
                        id,
                        phase: effective_phase,
                        pos,
                        force,
                    }
                } else {
                    touch_ev.clone()
                };
                if self.phantom_hover_touch_ids.contains(&id) {
                    self.emit_phantom_hover_touch(id, effective_phase, pos, out)
                } else if self.active_non_pen_touch_ids.contains(&id) {
                    self.emit_non_pen_touch(
                        &effective_ev,
                        paired,
                        (device_id, id, effective_phase, pos),
                        flags,
                        out,
                    );
                    false
                } else if self.active_pen_touch_ids.contains(&id)
                    || flags.os_pen_id == Some(id.0)
                    || (self.last_pen_touch_id == Some(id)
                        && !self.is_ignored_touch(id)
                        && !self
                            .forwarded_non_pen_touches
                            .iter()
                            .any(|(_, tid, _)| *tid == id))
                {
                    self.emit_pen_touch(&effective_ev, paired, (id, effective_phase, pos), out);
                    false
                } else if self.is_hover_pen_id(id, flags.os_pen_id) {
                    self.emit_phantom_hover_touch(id, effective_phase, pos, out)
                } else {
                    self.emit_non_pen_touch(
                        &effective_ev,
                        paired,
                        (device_id, id, effective_phase, pos),
                        flags,
                        out,
                    );
                    false
                }
            }
        };

        if emitted_phantom_move {
            Some(true)
        } else if out[prev_len..]
            .iter()
            .any(|ev| matches!(ev, egui::Event::PointerMoved(_)))
        {
            Some(false)
        } else {
            None
        }
    }

    fn emit_sanitized_touch_move(
        &mut self,
        touch_ev: &egui::Event,
        paired: &[egui::Event],
        flags: SanitizeFrameFlags,
        fallback_pen_by_force: bool,
        has_later_start_in_batch: bool,
        out: &mut Vec<egui::Event>,
    ) -> bool {
        let egui::Event::Touch {
            device_id,
            id,
            phase,
            pos,
            force,
        } = *touch_ev
        else {
            return false;
        };

        if self.phantom_hover_touch_ids.contains(&id) {
            let promoted = !has_later_start_in_batch
                && (self.take_pending_touch_start_for_class(id, PlatformTouchClass::Pen)
                    || flags.os_pen_id == Some(id.0));
            if promoted {
                let promoted_touch = egui::Event::Touch {
                    device_id,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos,
                    force,
                };
                self.emit_pen_touch(
                    &promoted_touch,
                    paired,
                    (id, egui::TouchPhase::Start, pos),
                    out,
                );
                let has_primary_down = paired.iter().any(|ev| {
                    matches!(
                        ev,
                        egui::Event::PointerButton {
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            ..
                        }
                    )
                });
                if !has_primary_down && self.emulated_primary_down_by_touch != Some(id) {
                    out.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    });
                    self.track_emulated_primary(id, true);
                }
                return false;
            }
            return self.emit_phantom_hover_touch(id, phase, pos, out);
        }

        if self.is_live_pen_touch(id) {
            self.emit_pen_touch(touch_ev, paired, (id, phase, pos), out);
            return false;
        }

        // Trailing hover move arriving in the same frame after `Touch(id, End)`: keep
        // `active_pen_touch_ids` intact for the stroke in this frame while updating hover.
        if self.is_hover_pen_id(id, flags.os_pen_id) && self.ended_pen_touch_ids.contains(&id) {
            self.last_pen_pos = Some(pos);
            if pos.x.is_finite() && pos.y.is_finite() {
                out.push(egui::Event::PointerMoved(pos));
                return true;
            }
            return false;
        }

        if self.is_hover_pen_id(id, flags.os_pen_id) {
            return self.emit_phantom_hover_touch(id, phase, pos, out);
        }

        if self.active_non_pen_touch_ids.contains(&id) {
            self.emit_non_pen_touch(touch_ev, paired, (device_id, id, phase, pos), flags, out);
            return false;
        }

        if flags.os_pen_id == Some(id.0)
            && !self.active_pen_touch_ids.contains(&id)
            && has_later_start_in_batch
        {
            return self.emit_phantom_hover_touch(id, phase, pos, out);
        }

        if flags.os_pen_id == Some(id.0)
            || self.active_pen_touch_ids.contains(&id)
            || (!self.is_ignored_touch(id) && fallback_pen_by_force)
        {
            self.emit_pen_touch(touch_ev, paired, (id, phase, pos), out);
            return false;
        }

        match self.take_pending_touch_start(id, pos) {
            Some(PlatformTouchClass::HoverPhantom) => {
                self.emit_phantom_hover_touch(id, phase, pos, out)
            }
            Some(PlatformTouchClass::Pen) => {
                self.emit_pen_touch(touch_ev, paired, (id, phase, pos), out);
                false
            }
            Some(PlatformTouchClass::NonPen | PlatformTouchClass::SyntheticTouch) | None => {
                self.emit_non_pen_touch(touch_ev, paired, (device_id, id, phase, pos), flags, out);
                false
            }
        }
    }

    fn emit_phantom_hover_touch(
        &mut self,
        id: egui::TouchId,
        phase: egui::TouchPhase,
        pos: egui::Pos2,
        out: &mut Vec<egui::Event>,
    ) -> bool {
        self.last_pen_pos = Some(pos);
        match phase {
            egui::TouchPhase::Start | egui::TouchPhase::Move => {
                self.ended_phantom_hover_touch_ids.retain(|x| *x != id);
                push_bounded_touch_id(&mut self.phantom_hover_touch_ids, id);
                self.active_pen_touch_ids.retain(|x| *x != id);
                self.ended_pen_touch_ids.retain(|x| *x != id);
                self.active_non_pen_touch_ids.retain(|x| *x != id);
                self.ended_non_pen_touch_ids.retain(|x| *x != id);
                self.ignored_touch_ids.retain(|x| *x != id);
                self.ended_ignored_touch_ids.retain(|x| *x != id);
                if self.emulated_primary_down_by_touch == Some(id) {
                    out.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                    self.emulated_primary_down_by_touch = None;
                }
                if pos.x.is_finite() && pos.y.is_finite() {
                    out.push(egui::Event::PointerMoved(pos));
                    return true;
                }
                false
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                push_bounded_touch_id(&mut self.ended_phantom_hover_touch_ids, id);
                if self.emulated_primary_down_by_touch == Some(id) {
                    out.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                    self.emulated_primary_down_by_touch = None;
                }
                if self.pen_in_proximity {
                    if pos.x.is_finite() && pos.y.is_finite() {
                        out.push(egui::Event::PointerMoved(pos));
                        return true;
                    }
                } else if phase == egui::TouchPhase::Cancel {
                    out.push(egui::Event::PointerGone);
                }
                false
            }
        }
    }

    fn emit_pen_touch(
        &mut self,
        touch_ev: &egui::Event,
        paired: &[egui::Event],
        touch: (egui::TouchId, egui::TouchPhase, egui::Pos2),
        out: &mut Vec<egui::Event>,
    ) {
        let (id, phase, pos) = touch;
        if phase == egui::TouchPhase::Start {
            self.active_non_pen_touch_ids.retain(|x| *x != id);
            self.ended_non_pen_touch_ids.retain(|x| *x != id);
            self.ignored_touch_ids.retain(|x| *x != id);
            self.ended_ignored_touch_ids.retain(|x| *x != id);
            self.phantom_hover_touch_ids.retain(|x| *x != id);
            self.ended_phantom_hover_touch_ids.retain(|x| *x != id);
        }
        self.track_active_pen_touch(id, phase);
        out.push(touch_ev.clone());
        self.process_pen_touch(paired, (id, phase, pos), out);
    }

    fn emit_non_pen_touch(
        &mut self,
        touch_ev: &egui::Event,
        paired: &[egui::Event],
        meta: (
            egui::TouchDeviceId,
            egui::TouchId,
            egui::TouchPhase,
            egui::Pos2,
        ),
        flags: SanitizeFrameFlags,
        out: &mut Vec<egui::Event>,
    ) {
        let (device_id, id, phase, pos) = meta;
        match phase {
            egui::TouchPhase::Start => {
                let stale_ignored_palm =
                    flags.pen_active_now && self.ignored_touch_ids.contains(&id);
                self.ended_non_pen_touch_ids.retain(|x| *x != id);
                push_bounded_touch_id(&mut self.active_non_pen_touch_ids, id);
                self.active_pen_touch_ids.retain(|x| *x != id);
                self.ended_pen_touch_ids.retain(|x| *x != id);
                self.phantom_hover_touch_ids.retain(|x| *x != id);
                self.ended_phantom_hover_touch_ids.retain(|x| *x != id);
                if !flags.pen_active_now {
                    self.ignored_touch_ids.retain(|x| *x != id);
                }
                if !stale_ignored_palm {
                    if let Some(existing) = self
                        .active_non_pen_contacts
                        .iter_mut()
                        .find(|c| c.id == id && !c.ended)
                    {
                        if pos.x.is_finite() && pos.y.is_finite() {
                            existing.pos = pos;
                        }
                    } else if pos.x.is_finite() && pos.y.is_finite() {
                        self.active_non_pen_contacts.retain(|c| c.id != id);
                        if self.active_non_pen_contacts.len() >= MAX_IGNORED_TOUCHES {
                            self.active_non_pen_contacts.remove(0);
                        }
                        let start_seq = self.next_contact_seq;
                        self.next_contact_seq = self.next_contact_seq.wrapping_add(1);
                        self.active_non_pen_contacts.push(NonPenContactTrack {
                            id,
                            pos,
                            start_seq,
                            ended: false,
                            canceled_by_platform: false,
                        });
                    }
                }
            }
            egui::TouchPhase::Move => {
                self.ended_non_pen_touch_ids.retain(|x| *x != id);
                push_bounded_touch_id(&mut self.active_non_pen_touch_ids, id);
                if pos.x.is_finite()
                    && pos.y.is_finite()
                    && let Some(contact) = self
                        .active_non_pen_contacts
                        .iter_mut()
                        .find(|c| c.id == id && !c.ended)
                {
                    contact.pos = pos;
                }
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                if self.active_non_pen_touch_ids.contains(&id) {
                    push_bounded_touch_id(&mut self.ended_non_pen_touch_ids, id);
                }
                if let Some(contact) = self
                    .active_non_pen_contacts
                    .iter_mut()
                    .find(|c| c.id == id && !c.ended)
                {
                    contact.ended = true;
                    if phase == egui::TouchPhase::Cancel {
                        contact.canceled_by_platform = true;
                    }
                }
            }
        }
        if flags.pen_active_now || self.is_ignored_touch(id) {
            match phase {
                egui::TouchPhase::Start
                    if flags.pen_active_now
                        && !self.is_pen_in_contact()
                        && !flags.batch_has_pen =>
                {
                    self.record_suppressed_proximity_touch(device_id, id, pos, flags.now_s);
                }
                egui::TouchPhase::Move if pos.x.is_finite() && pos.y.is_finite() => {
                    if let Some(s) = self
                        .suppressed_proximity_touches
                        .iter_mut()
                        .find(|s| s.id == id)
                    {
                        s.current_pos = pos;
                    }
                }
                egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                    self.suppressed_proximity_touches.retain(|s| s.id != id);
                }
                _ => {}
            }
            if let Some((stale_dev, _, stale_pos)) = self.take_forwarded_non_pen_touch(id) {
                out.push(egui::Event::Touch {
                    device_id: stale_dev,
                    id,
                    phase: egui::TouchPhase::Cancel,
                    pos: stale_pos,
                    force: None,
                });
            }
            self.process_ignored_touch(paired, (id, phase, pos), out);
        } else {
            self.track_forwarded_non_pen_touch(device_id, id, phase, pos);
            out.push(touch_ev.clone());
            self.forward_touch_tail(paired, (id, phase, pos), out);
        }
    }

    fn track_active_pen_touch(&mut self, id: egui::TouchId, phase: egui::TouchPhase) {
        match phase {
            egui::TouchPhase::Start | egui::TouchPhase::Move => {
                self.ended_pen_touch_ids.retain(|x| *x != id);
                push_bounded_touch_id(&mut self.active_pen_touch_ids, id);
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                if self.active_pen_touch_ids.contains(&id) {
                    push_bounded_touch_id(&mut self.ended_pen_touch_ids, id);
                }
            }
        }
    }

    fn track_forwarded_non_pen_touch(
        &mut self,
        device_id: egui::TouchDeviceId,
        id: egui::TouchId,
        phase: egui::TouchPhase,
        pos: egui::Pos2,
    ) {
        match phase {
            egui::TouchPhase::Start | egui::TouchPhase::Move => {
                if let Some(entry) = self
                    .forwarded_non_pen_touches
                    .iter_mut()
                    .find(|(_, tid, _)| *tid == id)
                {
                    entry.2 = pos;
                } else {
                    if self.forwarded_non_pen_touches.len() >= MAX_IGNORED_TOUCHES {
                        self.forwarded_non_pen_touches.remove(0);
                    }
                    self.forwarded_non_pen_touches.push((device_id, id, pos));
                }
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                self.forwarded_non_pen_touches
                    .retain(|(_, tid, _)| *tid != id);
            }
        }
    }

    fn take_forwarded_non_pen_touch(
        &mut self,
        id: egui::TouchId,
    ) -> Option<(egui::TouchDeviceId, egui::TouchId, egui::Pos2)> {
        let idx = self
            .forwarded_non_pen_touches
            .iter()
            .position(|(_, tid, _)| *tid == id)?;
        Some(self.forwarded_non_pen_touches.remove(idx))
    }

    fn cancel_forwarded_non_pen_touches(
        &mut self,
        pen_touch_id: Option<egui::TouchId>,
        out: &mut Vec<egui::Event>,
    ) {
        let active = std::mem::take(&mut self.forwarded_non_pen_touches);
        for (dev, stale_id, stale_pos) in active {
            if Some(stale_id) == pen_touch_id {
                continue;
            }
            out.push(egui::Event::Touch {
                device_id: dev,
                id: stale_id,
                phase: egui::TouchPhase::Cancel,
                pos: stale_pos,
                force: None,
            });
            self.record_ignored_touch(stale_id, egui::TouchPhase::Start);
            if let Some(contact) = self
                .active_non_pen_contacts
                .iter_mut()
                .find(|c| c.id == stale_id)
            {
                contact.canceled_by_platform = true;
            }
            if self.emulated_primary_down_by_touch == Some(stale_id) {
                out.push(egui::Event::PointerButton {
                    pos: self.last_pen_pos.unwrap_or(stale_pos),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                self.emulated_primary_down_by_touch = None;
            }
        }
    }

    fn prune_ended_touches(&mut self) {
        for ended in self.ended_ignored_touch_ids.drain(..) {
            self.ignored_touch_ids.retain(|id| *id != ended);
        }
        for ended in self.ended_pen_touch_ids.drain(..) {
            self.active_pen_touch_ids.retain(|id| *id != ended);
        }
        for ended in self.ended_non_pen_touch_ids.drain(..) {
            self.active_non_pen_touch_ids.retain(|id| *id != ended);
        }
        self.active_non_pen_contacts.retain(|c| !c.ended);
        for ended in self.ended_phantom_hover_touch_ids.drain(..) {
            self.phantom_hover_touch_ids.retain(|id| *id != ended);
        }
    }

    fn record_ignored_touch(&mut self, id: egui::TouchId, phase: egui::TouchPhase) {
        if !self.ignored_touch_ids.contains(&id) {
            if self.ignored_touch_ids.len() >= MAX_IGNORED_TOUCHES {
                self.ignored_touch_ids.remove(0);
            }
            self.ignored_touch_ids.push(id);
        }
        if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
            && !self.ended_ignored_touch_ids.contains(&id)
        {
            self.ended_ignored_touch_ids.push(id);
        }
    }

    fn process_pen_touch(
        &mut self,
        tail: &[egui::Event],
        touch: (egui::TouchId, egui::TouchPhase, egui::Pos2),
        out: &mut Vec<egui::Event>,
    ) {
        let (id, phase, pos) = touch;
        self.last_pen_touch_id = Some(id);
        self.last_pen_pos = Some(pos);
        let pen_still_hovering = self.pen_in_proximity;

        let mut saw_moved = false;
        let mut saw_gone = false;
        let mut saw_primary_release = false;
        for ev in tail {
            match ev {
                egui::Event::PointerMoved(_) => {
                    saw_moved = true;
                    out.push(ev.clone());
                }
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } => {
                    if !saw_moved && *pressed {
                        out.push(egui::Event::PointerMoved(pos));
                        saw_moved = true;
                    }
                    if !*pressed {
                        saw_primary_release = true;
                    }
                    self.track_emulated_primary(id, *pressed);
                    out.push(ev.clone());
                }
                egui::Event::PointerGone => {
                    saw_gone = true;
                    if !pen_still_hovering {
                        out.push(egui::Event::PointerGone);
                    }
                }
                _ => out.push(ev.clone()),
            }
        }

        if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
            && !saw_primary_release
            && self.emulated_primary_down_by_touch == Some(id)
        {
            out.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            self.emulated_primary_down_by_touch = None;
        }

        let ensure_hover_pos = (matches!(phase, egui::TouchPhase::Start | egui::TouchPhase::Move)
            && !saw_moved)
            || (matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
                && pen_still_hovering);
        if ensure_hover_pos {
            out.push(egui::Event::PointerMoved(pos));
        } else if phase == egui::TouchPhase::Cancel && !pen_still_hovering && !saw_gone {
            out.push(egui::Event::PointerGone);
        }
    }

    fn process_ignored_touch(
        &mut self,
        tail: &[egui::Event],
        touch: (egui::TouchId, egui::TouchPhase, egui::Pos2),
        out: &mut Vec<egui::Event>,
    ) {
        let (id, phase, pos) = touch;
        self.record_ignored_touch(id, phase);
        if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
            && self.emulated_primary_down_by_touch == Some(id)
        {
            let modifiers = tail
                .iter()
                .find_map(|ev| match ev {
                    egui::Event::PointerButton { modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or(egui::Modifiers::NONE);
            out.push(egui::Event::PointerButton {
                pos: self.last_pen_pos.unwrap_or(pos),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            });
            self.emulated_primary_down_by_touch = None;
        }
    }

    fn forward_touch_tail(
        &mut self,
        tail: &[egui::Event],
        touch: (egui::TouchId, egui::TouchPhase, egui::Pos2),
        out: &mut Vec<egui::Event>,
    ) {
        let (id, phase, pos) = touch;
        let mut saw_primary_release = false;
        for ev in tail {
            if let egui::Event::PointerButton {
                pos: btn_pos,
                button: egui::PointerButton::Primary,
                pressed,
                ..
            } = ev
            {
                if *pressed {
                    if btn_pos.x.is_finite() && btn_pos.y.is_finite() {
                        self.frame_emulated_non_pen_press_positions.push(*btn_pos);
                    }
                } else {
                    saw_primary_release = true;
                }
                self.track_emulated_primary(id, *pressed);
            }
            out.push(ev.clone());
        }
        if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel)
            && !saw_primary_release
            && self.emulated_primary_down_by_touch == Some(id)
        {
            out.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            self.emulated_primary_down_by_touch = None;
        }
    }

    fn track_emulated_primary(&mut self, id: egui::TouchId, pressed: bool) {
        if pressed {
            self.emulated_primary_down_by_touch = Some(id);
        } else if self.emulated_primary_down_by_touch == Some(id) {
            self.emulated_primary_down_by_touch = None;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn hover_zero_force_and_stale_feed_never_poison_touch_or_mouse() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let id = egui::TouchId(10);

        // Hover Move (no Start / not in contacts) with force 0.0 must not overwrite sample with 0.0.
        stylus.update(
            &[egui::Event::Touch {
                device_id: dev,
                id,
                phase: egui::TouchPhase::Move,
                pos: egui::pos2(10.0, 10.0),
                force: Some(0.0),
            }],
            10.0,
        );
        assert_eq!(stylus.sample(), None);

        // Active Start with 0.0 light touch gets contact pressure floor, never 0.0.
        stylus.update(
            &[egui::Event::Touch {
                device_id: dev,
                id,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(10.0, 10.0),
                force: Some(0.0),
            }],
            20.0,
        );
        let s = stylus.sample().unwrap();
        assert!(s.pressure >= MIN_CONTACT_PRESSURE);

        // Lift then click mouse -> clears stale pen feed/touch pressure completely.
        stylus.update(
            &[egui::Event::Touch {
                device_id: dev,
                id,
                phase: egui::TouchPhase::End,
                pos: egui::pos2(10.0, 10.0),
                force: None,
            }],
            30.0,
        );
        stylus.feed.push(Some(PenSample {
            pressure: 0.4,
            ..Default::default()
        }));
        stylus.update(&[], 35.0);
        stylus.update(
            &[egui::Event::PointerButton {
                pos: egui::pos2(50.0, 50.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            40.0,
        );
        assert_eq!(stylus.sample(), None);
    }

    #[test]
    fn pen_hover_ignores_palm_moves_stale_mouse_and_premature_pointer_gone() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let pen = egui::TouchId(9);
        let palm = egui::TouchId(1);

        // Contact end while pen remains in OS proximity keeps hover alive (no PointerGone)
        // and strips palm & stale mouse events even when palm previously touched.
        let mut raw = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(525.0, 312.0),
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: egui::pos2(525.0, 312.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: palm,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(240.0, 480.0),
                    force: None,
                },
                egui::Event::PointerMoved(egui::pos2(240.0, 480.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(240.0, 480.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(egui::pos2(80.0, 80.0)),
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input(&mut raw, Some(9), true);
        assert!(stylus.is_ignored_touch(palm));
        assert!(
            !raw.events
                .iter()
                .any(|ev| matches!(ev, egui::Event::PointerGone))
        );
        assert!(!raw.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerMoved(p) if *p != egui::pos2(525.0, 312.0)
        )));
        assert!(!raw.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerButton { pos, .. } if *pos != egui::pos2(525.0, 312.0)
        )));

        // Pen hover move without paired PointerMoved still drives PointerMoved; palm lift cleans up.
        let mut raw_hover = egui::RawInput {
            time: Some(1.016),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Move,
                    pos: egui::pos2(540.0, 325.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: palm,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(240.0, 480.0),
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: egui::pos2(240.0, 480.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input(&mut raw_hover, Some(9), true);
        assert!(stylus.is_ignored_touch(palm));
        assert!(raw_hover.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerMoved(p) if *p == egui::pos2(540.0, 325.0)
        )));
        assert!(
            !raw_hover
                .events
                .iter()
                .any(|ev| matches!(ev, egui::Event::PointerGone))
        );

        // Pen exits digitizer proximity -> PointerGone emitted cleanly & ignored palm pruned.
        let mut raw_leave = egui::RawInput {
            time: Some(1.032),
            events: Vec::new(),
            ..Default::default()
        };
        stylus.sanitize_raw_input(&mut raw_leave, None, true);
        assert!(!stylus.is_ignored_touch(palm));
        assert!(
            raw_leave
                .events
                .iter()
                .any(|ev| matches!(ev, egui::Event::PointerGone))
        );

        // Within 80ms post-leave grace, stale mouse move is suppressed; after grace, mouse resumes.
        let mut raw_stale_mouse = egui::RawInput {
            time: Some(1.06),
            events: vec![egui::Event::PointerMoved(egui::pos2(90.0, 90.0))],
            ..Default::default()
        };
        stylus.sanitize_raw_input(&mut raw_stale_mouse, None, true);
        assert!(raw_stale_mouse.events.is_empty());

        let mut raw_real_mouse = egui::RawInput {
            time: Some(1.20),
            events: vec![egui::Event::PointerMoved(egui::pos2(600.0, 350.0))],
            ..Default::default()
        };
        stylus.sanitize_raw_input(&mut raw_real_mouse, None, true);
        assert!(raw_real_mouse.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerMoved(p) if *p == egui::pos2(600.0, 350.0)
        )));
    }

    #[test]
    fn finite_and_nan_time_never_panics_during_sanitize() {
        let mut stylus = Stylus::default();
        for t in [
            None,
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(-5.0),
            Some(2.0),
            Some(1.0),
        ] {
            let mut raw = egui::RawInput {
                time: t,
                events: vec![egui::Event::PointerMoved(egui::pos2(10.0, 20.0))],
                ..Default::default()
            };
            stylus.sanitize_raw_input(&mut raw, Some(5), true);
            assert!(raw.events.is_empty());
        }
    }

    #[test]
    fn high_pressure_before_lift_does_not_leak_into_subsequent_light_stroke() {
        let mut stylus = Stylus::default();
        let feed = stylus.feed.clone();
        let pen = egui::TouchId::from(11_u64);

        // Stroke 1 ends firmly at 0.90 pressure.
        feed.push(Some(PenSample {
            pressure: 0.90,
            time_ms: Some(10.0),
            ..Default::default()
        }));
        stylus.update(
            &[
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: pen,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 100.0),
                    force: Some(0.90),
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: pen,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(120.0, 100.0),
                    force: Some(0.90),
                },
            ],
            10.0,
        );

        // Stroke 2 starts very lightly at 0.04 pressure and must not blend up from 0.90.
        feed.push(Some(PenSample {
            pressure: 0.04,
            time_ms: Some(32.0),
            ..Default::default()
        }));
        stylus.update(
            &[egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: pen,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(160.0, 100.0),
                force: Some(0.04),
            }],
            32.0,
        );

        stylus.select(0, 1);
        let sample = stylus.sample().expect("light stroke sample");
        assert!(
            sample.pressure <= 0.05,
            "expected light start pressure <= 0.05 without leak from 0.90, got {}",
            sample.pressure
        );
    }

    fn apply_outcome_to_session(
        session: &mut Session,
        lasso: &mut bool,
        outcome: StylusShortcutOutcome,
    ) {
        if let Some(tool) = outcome.switch_tool {
            session.set_active_tool(tool);
        }
        if let Some(pen) = outcome.restore_last_pen_kind {
            session.last_pen_kind = pen;
        }
        if let Some(next_lasso) = outcome.set_freeform_lasso {
            *lasso = next_lasso;
        }
    }

    #[test]
    fn stylus_connection_tracks_hotplug_unplug_and_device_labels() {
        let mut stylus = Stylus::default();
        assert!(!stylus.is_connected());
        assert_eq!(stylus.connected_device_label(), "Hardware Stylus");

        // Reporting an external pen tablet marks connected and renders its name.
        stylus.set_connected_devices(vec![ConnectedStylusInfo {
            name: "External Pen Tablet".to_string(),
            is_external: true,
        }]);
        assert!(stylus.is_connected());
        assert_eq!(stylus.connected_device_label(), "External Pen Tablet");

        // Stylus input during session marks hardware_seen_in_session too.
        stylus.hardware_seen_in_session = true;

        // Multiple connected devices summarize cleanly.
        stylus.set_connected_devices(vec![
            ConnectedStylusInfo {
                name: "Primary Tablet".to_string(),
                is_external: true,
            },
            ConnectedStylusInfo {
                name: "Integrated Stylus".to_string(),
                is_external: false,
            },
        ]);
        assert_eq!(stylus.connected_device_label(), "Primary Tablet (+1)");

        // Hot-unplugging (OS list drops from non-empty to empty) clears session visibility cleanly.
        stylus.set_connected_devices(Vec::new());
        assert!(!stylus.is_connected());
    }

    #[test]
    fn stylus_button_hold_actions_priority_deferral_and_restore_work_cleanly() {
        let mut stylus = Stylus::default();
        let mut session = Session::default();
        session.set_active_tool(ToolKind::Pen(PenKind::BallPen));
        let mut lasso = false;

        // 1. Hold LassoSelectHold on secondary barrel button (switches to Select + enables lasso),
        // then release restores BallPen and lasso=false.
        session.prefs.stylus_buttons = StylusButtonConfig {
            barrel_button: StylusButtonAction::HighlighterHold,
            secondary_barrel_button: StylusButtonAction::LassoSelectHold,
            eraser_end: StylusButtonAction::EraserHold,
        };
        let out = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_secondary_barrel: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out.switch_tool, Some(ToolKind::Select));
        assert_eq!(out.set_freeform_lasso, Some(true));
        assert!(stylus.suppress_middle_pan());
        apply_outcome_to_session(&mut session, &mut lasso, out);

        // Priority: barrel_button (HighlighterHold) preempts secondary (LassoSelectHold),
        // and eraser_end (EraserHold) preempts both.
        let out_barrel = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: true,
                platform_secondary_barrel: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_barrel.switch_tool,
            Some(ToolKind::Pen(PenKind::Highlighter))
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_barrel);

        let out_eraser = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_end: Some(true),
                platform_barrel: true,
                platform_secondary_barrel: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_eraser.switch_tool, Some(ToolKind::Eraser));
        apply_outcome_to_session(&mut session, &mut lasso, out_eraser);

        // Mid-stroke deferral: while a live eraser/stroke is active, releasing everything must not switch tools yet.
        session.begin_live_eraser(papercraft_geom::Point::new(10.0, 10.0));
        let out_deferred = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_deferred.switch_tool, None);
        session.cancel_live_eraser();

        // Once gesture finishes, original BallPen + last_pen_kind + lasso=false are restored cleanly.
        let out_restore = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_restore.switch_tool,
            Some(ToolKind::Pen(PenKind::BallPen))
        );
        assert_eq!(out_restore.restore_last_pen_kind, Some(PenKind::BallPen));
        assert_eq!(out_restore.set_freeform_lasso, Some(false));
        apply_outcome_to_session(&mut session, &mut lasso, out_restore);
        assert_eq!(session.active_tool, ToolKind::Pen(PenKind::BallPen));
        assert_eq!(session.last_pen_kind, PenKind::BallPen);
        assert!(!lasso);
    }

    #[test]
    fn stylus_button_instant_toggles_undo_redo_pan_and_fast_clicks_work_cleanly() {
        let mut stylus = Stylus::default();
        let mut session = Session::default();
        session.set_active_tool(ToolKind::Pen(PenKind::BrushPen));
        let mut lasso = false;

        // 1. Fast between-frame click (`barrel_presses = 1` with `platform_barrel = false`) triggers Undo.
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::Undo;
        let out_undo = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_undo.execute_command, Some("edit.undo"));

        // 2. Secondary barrel configured to Redo triggers Redo and suppresses middle-pan.
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::None;
        session.prefs.stylus_buttons.secondary_barrel_button = StylusButtonAction::Redo;
        let out_redo = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_secondary_barrel: true,
                secondary_barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_redo.execute_command, Some("edit.redo"));
        assert!(stylus.suppress_middle_pan());

        // Holding into next frame does NOT re-trigger Redo.
        let out_held = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_secondary_barrel: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_held.execute_command, None);

        // Release.
        let _ = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );

        // 3. ToggleSelect switches BrushPen <-> Select (lasso=true) and restores BrushPen + lasso=false.
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::ToggleSelect;
        let out_sel_on = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: true,
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_sel_on.switch_tool, Some(ToolKind::Select));
        assert_eq!(out_sel_on.set_freeform_lasso, Some(true));
        apply_outcome_to_session(&mut session, &mut lasso, out_sel_on);

        let _ = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );

        let out_sel_off = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: true,
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_sel_off.switch_tool,
            Some(ToolKind::Pen(PenKind::BrushPen))
        );
        assert_eq!(out_sel_off.set_freeform_lasso, Some(false));
        apply_outcome_to_session(&mut session, &mut lasso, out_sel_off);

        let _ = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );

        // 4. ToggleHighlighter & ToggleEraser restore previous pen cleanly.
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::ToggleHighlighter;
        let out_hl = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_hl.switch_tool,
            Some(ToolKind::Pen(PenKind::Highlighter))
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_hl);
        let out_hl_back = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_hl_back.switch_tool,
            Some(ToolKind::Pen(PenKind::BrushPen))
        );
        assert_eq!(out_hl_back.restore_last_pen_kind, Some(PenKind::BrushPen));
        apply_outcome_to_session(&mut session, &mut lasso, out_hl_back);

        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::ToggleEraser;
        let out_er = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_er.switch_tool, Some(ToolKind::Eraser));
        apply_outcome_to_session(&mut session, &mut lasso, out_er);
        let out_er_back = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_er_back.switch_tool,
            Some(ToolKind::Pen(PenKind::BrushPen))
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_er_back);

        // 5. PanCanvasHold sets pan_held() and does NOT suppress middle pan.
        session.prefs.stylus_buttons.secondary_barrel_button = StylusButtonAction::PanCanvasHold;
        let out_pan = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_secondary_barrel: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert!(out_pan.pan_override_changed);
        assert!(stylus.pan_held());
        assert!(!stylus.suppress_middle_pan());
    }

    #[test]
    fn discrete_tap_gesture_toggles_hold_tools_and_respects_instant_and_disabled_bindings() {
        let mut session = Session::default();
        session.active_tool = ToolKind::Pen(PenKind::FountainPen);
        session.last_pen_kind = PenKind::FountainPen;
        let mut lasso = false;
        let mut stylus = Stylus::default();

        // 1. Default EraserHold + same-frame discrete tap toggles Pen -> Eraser -> Pen.
        session.prefs.stylus_buttons = StylusButtonConfig::default();
        let out_on = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_on.switch_tool, Some(ToolKind::Eraser));
        assert!(stylus.is_connected());
        apply_outcome_to_session(&mut session, &mut lasso, out_on);

        let out_off = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_off.switch_tool,
            Some(ToolKind::Pen(PenKind::FountainPen))
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_off);

        // 2. Cross-frame brief hold (Frame N press -> Frame N+1 release with tap gesture) toggles cleanly.
        let out_down = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: true,
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_down.switch_tool, Some(ToolKind::Eraser));
        apply_outcome_to_session(&mut session, &mut lasso, out_down);

        let out_up_tap = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: false,
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_up_tap.switch_tool, Some(ToolKind::Eraser));
        apply_outcome_to_session(&mut session, &mut lasso, out_up_tap);

        // Second cross-frame tap returns to FountainPen.
        let out_down2 = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: true,
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_down2);
        let out_up_tap2 = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: false,
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_up_tap2.switch_tool,
            Some(ToolKind::Pen(PenKind::FountainPen))
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_up_tap2);

        // 3. LassoSelectHold enables freeform lasso, HighlighterHold toggles Highlighter.
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::LassoSelectHold;
        let out_sel = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_sel.switch_tool, Some(ToolKind::Select));
        assert_eq!(out_sel.set_freeform_lasso, Some(true));
        apply_outcome_to_session(&mut session, &mut lasso, out_sel);
        let out_sel_back = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_sel_back.switch_tool,
            Some(ToolKind::Pen(PenKind::FountainPen))
        );
        assert_eq!(out_sel_back.set_freeform_lasso, Some(false));
        apply_outcome_to_session(&mut session, &mut lasso, out_sel_back);

        session.prefs.stylus_buttons.secondary_barrel_button = StylusButtonAction::HighlighterHold;
        let out_hl = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                secondary_barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_hl.switch_tool,
            Some(ToolKind::Pen(PenKind::Highlighter))
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_hl);
        let out_hl_back = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                secondary_barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(
            out_hl_back.switch_tool,
            Some(ToolKind::Pen(PenKind::FountainPen))
        );
        apply_outcome_to_session(&mut session, &mut lasso, out_hl_back);

        // 4. PanCanvasHold and None are no-ops for discrete tap gestures.
        for action in [StylusButtonAction::PanCanvasHold, StylusButtonAction::None] {
            session.prefs.stylus_buttons.barrel_button = action;
            let out_noop = stylus.evaluate_button_shortcuts(
                &session,
                lasso,
                StylusButtonInput {
                    barrel_tap_gestures: 1,
                    allow_shortcuts: true,
                    allow_instant_actions: true,
                    ..Default::default()
                },
            );
            assert_eq!(out_noop, StylusShortcutOutcome::default());
        }

        // 5. Instant bindings (ToggleEraser, Undo) fire once on Frame N and never double-fire on Frame N+1.
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::ToggleEraser;
        let out_toggle = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_toggle.switch_tool, Some(ToolKind::Eraser));
        apply_outcome_to_session(&mut session, &mut lasso, out_toggle);
        let out_followup = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_followup.switch_tool, None);

        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::Undo;
        let out_undo = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_undo.execute_command, Some("edit.undo"));
        let out_undo_followup = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                barrel_tap_gestures: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_undo_followup.execute_command, None);
    }

    #[test]
    fn web_ordered_pointer_before_touch_normalizes_and_filters_palm() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(0);
        let pen = egui::TouchId(3);
        let palm = egui::TouchId(4);
        let p0 = egui::pos2(500.0, 300.0);
        let p1 = egui::pos2(540.0, 320.0);
        let palm_pos = egui::pos2(240.0, 480.0);

        // Web runner emits PointerMoved + PointerButton(Primary, true) before Touch(Start).
        let mut raw_start = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: Some(0.35),
                },
            ],
            ..Default::default()
        };
        assert!(!batch_has_explicit_mouse_action(&raw_start.events));
        stylus.sanitize_raw_input(&mut raw_start, None, false);
        assert!(matches!(
            raw_start.events.first(),
            Some(egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                ..
            }) if *id == pen
        ));
        assert!(matches!(
            raw_start.events.get(1),
            Some(egui::Event::PointerMoved(p)) if *p == p0
        ));
        assert!(matches!(
            raw_start.events.get(2),
            Some(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            }) if *pos == p0
        ));

        // Resting palm in web order while pen is moving must have its paired pointer press stripped.
        let mut raw_move = egui::RawInput {
            time: Some(1.016),
            events: vec![
                egui::Event::PointerMoved(palm_pos),
                egui::Event::PointerButton {
                    pos: palm_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: palm,
                    phase: egui::TouchPhase::Start,
                    pos: palm_pos,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(p1),
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Move,
                    pos: p1,
                    force: Some(0.55),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input(&mut raw_move, None, false);
        assert!(stylus.is_ignored_touch(palm));
        assert!(!raw_move.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerButton { pos, .. } if *pos == palm_pos
        )));
        assert!(raw_move.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerMoved(p) if *p == p1
        )));

        // Web touchend emits PointerButton(false) + PointerGone before Touch(End).
        let mut raw_end = egui::RawInput {
            time: Some(1.032),
            events: vec![
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::End,
                    pos: p1,
                    force: Some(0.0),
                },
            ],
            ..Default::default()
        };
        assert!(!batch_has_explicit_mouse_action(&raw_end.events));
        stylus.sanitize_raw_input(&mut raw_end, None, false);
        assert!(matches!(
            raw_end.events.first(),
            Some(egui::Event::Touch {
                id,
                phase: egui::TouchPhase::End,
                ..
            }) if *id == pen
        ));
        assert!(
            raw_end
                .events
                .iter()
                .any(|ev| matches!(ev, egui::Event::PointerGone))
        );
    }

    #[test]
    fn barrel_eraser_hold_remaps_secondary_button_to_primary_without_affecting_mouse() {
        let mut session = Session::default();
        session.active_tool = ToolKind::Pen(PenKind::FountainPen);
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::EraserHold;
        let mut stylus = Stylus::default();
        let mut lasso = false;
        let pos = egui::pos2(320.0, 240.0);

        // Pure mouse right-click without barrel held must stay Secondary.
        let mut mouse_raw = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        stylus.remap_barrel_contact_events(&mut mouse_raw);
        assert!(matches!(
            mouse_raw.events.first(),
            Some(egui::Event::PointerButton {
                button: egui::PointerButton::Secondary,
                pressed: true,
                ..
            })
        ));

        // Pen holding Side Button 1 switches to Eraser and remaps Secondary press to Primary.
        let out_down = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: true,
                barrel_presses: 1,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out_down.switch_tool, Some(ToolKind::Eraser));
        apply_outcome_to_session(&mut session, &mut lasso, out_down);

        let mut pen_down = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        stylus.remap_barrel_contact_events(&mut pen_down);
        assert!(matches!(
            pen_down.events.first(),
            Some(egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            })
        ));

        // Even if the barrel button is released before the pen lifts, the matching Secondary
        // release must still remap to Primary so the live eraser stroke terminates cleanly.
        let _ = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_barrel: false,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        let mut pen_up = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        stylus.remap_barrel_contact_events(&mut pen_up);
        assert!(matches!(
            pen_up.events.first(),
            Some(egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            })
        ));
    }

    #[test]
    fn barrel_pan_hold_does_not_remap_middle_button() {
        let mut session = Session::default();
        session.prefs.stylus_buttons.secondary_barrel_button = StylusButtonAction::PanCanvasHold;
        let mut stylus = Stylus::default();
        let _ = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_secondary_barrel: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert!(stylus.pan_held());
        let mut raw = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos: egui::pos2(200.0, 200.0),
                button: egui::PointerButton::Middle,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        stylus.remap_barrel_contact_events(&mut raw);
        assert!(matches!(
            raw.events.first(),
            Some(egui::Event::PointerButton {
                button: egui::PointerButton::Middle,
                pressed: true,
                ..
            })
        ));
    }

    #[test]
    fn synthetic_pen_contact_drives_inverted_eraser_and_avoids_native_duplicates() {
        let mut session = Session::default();
        session.active_tool = ToolKind::Pen(PenKind::FountainPen);
        let mut stylus = Stylus::default();
        let mut lasso = false;

        let out = stylus.evaluate_button_shortcuts(
            &session,
            lasso,
            StylusButtonInput {
                platform_end: Some(true),
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(out.switch_tool, Some(ToolKind::Eraser));
        apply_outcome_to_session(&mut session, &mut lasso, out);

        // When browser omits mousedown (e.g. button == 5), fallback injects Primary press/move/up.
        let p0 = egui::pos2(100.0, 120.0);
        let p1 = egui::pos2(140.0, 160.0);
        let mut raw_down = egui::RawInput::default();
        stylus.apply_pen_contact_events(
            &mut raw_down,
            &[PenContactEvent {
                kind: PenContactKind::Down,
                pos: p0,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(raw_down.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } if *pos == p0
        )));

        let mut raw_move_up = egui::RawInput::default();
        stylus.apply_pen_contact_events(
            &mut raw_move_up,
            &[
                PenContactEvent {
                    kind: PenContactKind::Move,
                    pos: p1,
                    modifiers: egui::Modifiers::NONE,
                },
                PenContactEvent {
                    kind: PenContactKind::Up,
                    pos: p1,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(raw_move_up.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } if *pos == p1
        )));

        // When native Primary press is already present, synthetic Down must NOT duplicate it.
        let mut raw_native = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos: p0,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        stylus.apply_pen_contact_events(
            &mut raw_native,
            &[PenContactEvent {
                kind: PenContactKind::Down,
                pos: p0,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let primary_down_count = raw_native
            .events
            .iter()
            .filter(|ev| {
                matches!(
                    ev,
                    egui::Event::PointerButton {
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(primary_down_count, 1);
    }

    #[test]
    fn hover_proximity_cancels_resting_palm_drops_new_palm_and_preserves_pointer_moves() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(0);
        let palm_a = egui::TouchId(7);
        let palm_b = egui::TouchId(8);
        let palm_pos = egui::pos2(210.0, 420.0);
        let pen_hover_pos = egui::pos2(400.0, 220.0);

        // 1. Resting palm arrives before the pen enters hover proximity.
        let mut raw_palm = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::PointerMoved(palm_pos),
                egui::Event::PointerButton {
                    pos: palm_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_a,
                    phase: egui::TouchPhase::Start,
                    pos: palm_pos,
                    force: Some(0.0),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_palm, None, false, true);
        assert!(!stylus.is_ignored_touch(palm_a));
        assert!(raw_palm.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch { id, phase: egui::TouchPhase::Start, .. } if *id == palm_a
        )));

        // 2. Pen enters hover proximity (`pen_in_proximity = true`, `os_pen_id = None` like desktop
        // browser hover) while palm_a moves and palm_b starts.
        let mut raw_hover = egui::RawInput {
            time: Some(1.016),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_a,
                    phase: egui::TouchPhase::Move,
                    pos: palm_pos,
                    force: Some(0.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_b,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(260.0, 460.0),
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(pen_hover_pos),
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_hover, None, true, true);
        assert!(stylus.is_connected());
        assert!(stylus.is_pen_in_proximity());
        assert!(stylus.is_ignored_touch(palm_a));
        assert!(stylus.is_ignored_touch(palm_b));
        assert!(raw_hover.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch { id, phase: egui::TouchPhase::Cancel, .. } if *id == palm_a
        )));
        assert!(raw_hover.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            }
        )));
        assert!(!raw_hover.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch { id, .. } if *id == palm_b
        )));
        assert!(raw_hover.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerMoved(pos) if *pos == pen_hover_pos
        )));
    }

    #[test]
    fn matched_zero_force_pen_touch_recognizes_pen_and_drops_concurrent_palm() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(0);
        let pen = egui::TouchId(42);
        let palm = egui::TouchId(99);

        let mut raw = egui::RawInput {
            time: Some(2.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(500.0, 300.0),
                    force: Some(0.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: palm,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(220.0, 440.0),
                    force: None,
                },
            ],
            ..Default::default()
        };
        stylus.set_pointer_device_kind(PointerDeviceKind::Pen);
        stylus.sanitize_raw_input_with_proximity(&mut raw, Some(42), true, true);

        assert!(stylus.is_pen_touch(pen, Some(0.0)));
        assert!(!stylus.is_pen_touch(palm, None));
        assert!(stylus.is_ignored_touch(palm));
        assert!(raw.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch { id, phase: egui::TouchPhase::Start, .. } if *id == pen
        )));
        assert!(!raw.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch { id, .. } if *id == palm
        )));
    }

    #[test]
    fn pointer_device_kind_blocks_only_touch_for_drawing() {
        let mut stylus = Stylus::default();
        assert!(!stylus.is_touch_pointer_blocked_for_drawing());

        stylus.set_pointer_device_kind(PointerDeviceKind::Touch);
        assert!(stylus.is_touch_pointer_blocked_for_drawing());
        assert!(!stylus.is_pen_touch(egui::TouchId(1), Some(0.5)));

        stylus.set_pointer_device_kind(PointerDeviceKind::Pen);
        assert!(!stylus.is_touch_pointer_blocked_for_drawing());
        assert!(
            stylus.is_pen_touch(egui::TouchId(1), Some(0.5)),
            "pressure remains a compatibility fallback when no pen-ID hook exists"
        );

        stylus.set_pointer_device_kind(PointerDeviceKind::Mouse);
        assert!(!stylus.is_touch_pointer_blocked_for_drawing());

        // With an explicit platform pen-ID hook, neither a stale `Pen` nor a reset `Unknown`
        // latest-device value may promote a pressure-bearing finger without a matching ID.
        for latest_kind in [PointerDeviceKind::Pen, PointerDeviceKind::Unknown] {
            stylus.set_pointer_device_kind(latest_kind);
            let mut raw = egui::RawInput::default();
            stylus.sanitize_raw_input_with_proximity(&mut raw, None, false, true);
            assert!(
                !stylus.is_pen_touch(egui::TouchId(1), Some(0.5)),
                "explicit pen identity must disable pressure-only promotion for {latest_kind:?}"
            );
        }
    }

    #[test]
    fn platform_historical_moves_interleave_in_order_and_deduplicate() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(9);
        let pen = egui::TouchId(7);
        let ppp = 2.5_f32;

        // Start a stroke at logical (100, 100) then receive two native Move batches in one frame.
        let mut raw = egui::RawInput {
            time: Some(3.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 100.0),
                    force: Some(0.3),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Move,
                    pos: egui::pos2(130.0, 100.0),
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Move,
                    pos: egui::pos2(160.0, 100.0),
                    force: Some(0.6),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw, Some(7), true, true);

        let point_events = vec![
            // Duplicate of Start (100, 100) should be skipped; 110 and 120 should be inserted before 130.
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 7,
                x_px: 100.0 * ppp,
                y_px: 100.0 * ppp,
                pressure: 0.31,
            },
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 7,
                x_px: 110.0 * ppp,
                y_px: 100.0 * ppp,
                pressure: 0.38,
            },
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 7,
                x_px: 120.0 * ppp,
                y_px: 100.0 * ppp,
                pressure: 0.44,
            },
            PlatformStylusPointEvent::MoveCommit { pointer_id: 7 },
            // Between 130 and 160: 145 inserted, near-duplicate of 160 skipped.
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 7,
                x_px: 145.0 * ppp,
                y_px: 100.0 * ppp,
                pressure: 0.55,
            },
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 7,
                x_px: 160.1 * ppp,
                y_px: 100.0 * ppp,
                pressure: 0.60,
            },
            PlatformStylusPointEvent::MoveCommit { pointer_id: 7 },
            // Non-finite inputs must be ignored cleanly.
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 7,
                x_px: f32::NAN,
                y_px: 100.0 * ppp,
                pressure: 0.5,
            },
        ];
        stylus.apply_platform_stylus_point_events(&mut raw, ppp, &point_events);

        let touch_points: Vec<(
            egui::TouchPhase,
            egui::Pos2,
            Option<f32>,
            egui::TouchDeviceId,
        )> = raw
            .events
            .iter()
            .filter_map(|ev| match ev {
                egui::Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    force,
                } if *id == pen => Some((*phase, *pos, *force, *device_id)),
                _ => None,
            })
            .collect();

        assert_eq!(touch_points.len(), 6);
        assert_eq!(touch_points[0].0, egui::TouchPhase::Start);
        assert_eq!(touch_points[0].1, egui::pos2(100.0, 100.0));
        assert_eq!(touch_points[1].0, egui::TouchPhase::Move);
        assert_eq!(touch_points[1].1, egui::pos2(110.0, 100.0));
        assert_eq!(touch_points[1].2, Some(0.38));
        assert_eq!(touch_points[1].3, dev);
        assert_eq!(touch_points[2].1, egui::pos2(120.0, 100.0));
        assert_eq!(touch_points[3].1, egui::pos2(130.0, 100.0));
        assert_eq!(touch_points[4].1, egui::pos2(145.0, 100.0));
        assert_eq!(touch_points[5].1, egui::pos2(160.0, 100.0));

        // End of stroke discards stray historical moves after End and still stays valid under bad ppp.
        let mut raw_end = egui::RawInput {
            time: Some(3.016),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: pen,
                phase: egui::TouchPhase::End,
                pos: egui::pos2(170.0, 100.0),
                force: Some(0.0),
            }],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_end, None, true, true);
        stylus.apply_platform_stylus_point_events(
            &mut raw_end,
            0.0,
            &[PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 7,
                x_px: 165.0,
                y_px: 100.0,
                pressure: 0.2,
            }],
        );
        let end_touches: Vec<egui::Pos2> = raw_end
            .events
            .iter()
            .filter_map(|ev| match ev {
                egui::Event::Touch { pos, .. } => Some(*pos),
                _ => None,
            })
            .collect();
        assert_eq!(
            end_touches,
            vec![egui::pos2(165.0, 100.0), egui::pos2(170.0, 100.0)]
        );
    }

    #[test]
    fn platform_hover_injects_pointer_moved_when_idle_and_suppresses_during_contact() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(4);
        let pen = egui::TouchId(12);

        // Idle hover injects scaled PointerMoved.
        let mut raw_idle = egui::RawInput::default();
        stylus.apply_platform_stylus_point_events(
            &mut raw_idle,
            2.0,
            &[PlatformStylusPointEvent::HoverMove {
                x_px: 400.0,
                y_px: 300.0,
            }],
        );
        assert!(matches!(
            raw_idle.events.as_slice(),
            [egui::Event::PointerMoved(p)] if *p == egui::pos2(200.0, 150.0)
        ));

        // While stylus touch contact is active, HoverMove is suppressed.
        let mut raw_down = egui::RawInput {
            time: Some(4.0),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: pen,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(200.0, 150.0),
                force: Some(0.5),
            }],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_down, Some(12), true, true);
        let count_before = raw_down.events.len();
        stylus.apply_platform_stylus_point_events(
            &mut raw_down,
            2.0,
            &[PlatformStylusPointEvent::HoverMove {
                x_px: 420.0,
                y_px: 320.0,
            }],
        );
        assert_eq!(raw_down.events.len(), count_before);

        // Lift pen, then HoverExit appends PointerGone without crashing.
        let mut raw_up = egui::RawInput {
            time: Some(4.016),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: pen,
                phase: egui::TouchPhase::End,
                pos: egui::pos2(210.0, 160.0),
                force: Some(0.0),
            }],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_up, None, false, true);
        stylus.apply_platform_stylus_point_events(
            &mut raw_up,
            2.0,
            &[PlatformStylusPointEvent::HoverExit],
        );
        assert!(matches!(
            raw_up.events.last(),
            Some(egui::Event::PointerGone)
        ));
    }

    #[test]
    fn pointer_id_reuse_between_pen_and_finger_never_promotes_finger() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let reused_id = egui::TouchId(0);

        // Frame 1: pen tap starts and ends on pointer ID 0.
        stylus.set_platform_contact_state(false, None, true);
        stylus.push_touch_transitions(
            &[
                PlatformTouchTransition {
                    pointer_id: 0,
                    kind: PlatformTouchTransitionKind::Start,
                    class: PlatformTouchClass::Pen,
                    pos_px: Some([200.0, 200.0]),
                },
                PlatformTouchTransition {
                    pointer_id: 0,
                    kind: PlatformTouchTransitionKind::End,
                    class: PlatformTouchClass::Pen,
                    pos_px: Some([200.0, 200.0]),
                },
            ],
            2.0,
        );
        let mut raw_pen = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: reused_id,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 100.0),
                    force: Some(0.4),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: reused_id,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(100.0, 100.0),
                    force: Some(0.0),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_pen, None, false, true);
        assert!(stylus.is_pen_touch(reused_id, Some(0.4)));
        assert!(!stylus.is_pen_in_contact());

        // Frame 2: finger reuses pointer ID 0 with NonPen transition and residual force.
        stylus.set_platform_contact_state(false, None, true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 0,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::NonPen,
                pos_px: Some([600.0, 600.0]),
            }],
            2.0,
        );
        let mut raw_finger = egui::RawInput {
            time: Some(1.05),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: reused_id,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(300.0, 300.0),
                    force: Some(0.5),
                },
                egui::Event::PointerButton {
                    pos: egui::pos2(300.0, 300.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_finger, None, false, true);
        assert!(!stylus.is_pen_touch(reused_id, Some(0.5)));
        assert!(stylus.is_non_pen_touch(reused_id));
        assert!(stylus.has_emulated_non_pen_press_near(egui::pos2(300.0, 300.0)));
        // Finger pressure must not poison Stylus hardware sample telemetry.
        stylus.update(&raw_finger.events, 1050.0);
        assert_eq!(stylus.sample(), None);
    }

    #[test]
    fn hover_phantom_strips_bogus_touch_and_promotes_seamlessly_on_glass_contact() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(2);
        let id = egui::TouchId(5);
        let p0 = egui::pos2(120.0, 160.0);
        let p1 = egui::pos2(124.0, 164.0);

        // Frame 1: phantom hover arrives as Touch(Start) + paired Primary press.
        stylus.set_platform_contact_state(false, Some(5), true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 5,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::HoverPhantom,
                pos_px: Some([120.0, 160.0]),
            }],
            1.0,
        );
        let mut raw_phantom = egui::RawInput {
            time: Some(2.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_phantom, None, true, true);
        assert!(stylus.is_pen_hovering_without_contact());
        assert!(!stylus.is_pen_in_contact());
        assert!(!stylus.is_pen_touch(id, Some(0.0)));
        assert!(!raw_phantom.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch { .. } | egui::Event::PointerButton { .. }
        )));
        assert!(
            raw_phantom
                .events
                .iter()
                .any(|ev| matches!(ev, egui::Event::PointerMoved(p) if *p == p0))
        );

        // Frame 2: physical contact begins on the same pointer ID -> Move promotes into Touch(Start).
        stylus.set_platform_contact_state(true, None, true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 5,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::Pen,
                pos_px: Some([124.0, 164.0]),
            }],
            1.0,
        );
        let mut raw_promote = egui::RawInput {
            time: Some(2.016),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id,
                phase: egui::TouchPhase::Move,
                pos: p1,
                force: Some(0.25),
            }],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_promote, Some(5), true, true);
        assert!(stylus.is_pen_in_contact());
        assert!(!stylus.is_pen_hovering_without_contact());
        assert!(stylus.is_pen_touch(id, Some(0.25)));
        assert!(raw_promote.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch {
                id: tid,
                phase: egui::TouchPhase::Start,
                pos,
                ..
            } if *tid == id && *pos == p1
        )));
    }

    #[test]
    fn touch_cancel_while_hovering_releases_emulated_primary_button() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let pen = egui::TouchId(11);
        let p0 = egui::pos2(200.0, 200.0);

        stylus.set_platform_contact_state(true, None, true);
        let mut raw_down = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: Some(0.3),
                },
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_down, Some(11), true, true);

        // Cancel arrives with PointerGone (no PointerButton release) while pen remains hovering.
        stylus.set_platform_contact_state(false, Some(11), true);
        let mut raw_cancel = egui::RawInput {
            time: Some(1.02),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Cancel,
                    pos: p0,
                    force: None,
                },
                egui::Event::PointerGone,
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_cancel, None, true, true);
        assert!(raw_cancel.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            }
        )));
        assert!(
            !raw_cancel
                .events
                .iter()
                .any(|ev| matches!(ev, egui::Event::PointerGone))
        );
    }

    #[test]
    fn multi_force_guard_blocks_two_fingers_without_blocking_palm_plus_pen() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(0);

        // Two distinct force-bearing touches without pen-ID hook must not promote either to pen.
        let mut raw_two_fingers = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 100.0),
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(200.0, 200.0),
                    force: Some(0.6),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_two_fingers, None, false, false);
        assert!(!stylus.is_pen_touch(egui::TouchId(1), Some(0.5)));
        assert!(!stylus.is_pen_touch(egui::TouchId(2), Some(0.6)));

        // One non-force palm + one force-bearing pen still detects the pen cleanly.
        let mut raw_palm_pen = egui::RawInput {
            time: Some(2.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(3),
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 100.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(250.0, 250.0),
                    force: Some(0.5),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_palm_pen, None, false, false);
        assert!(!stylus.is_pen_touch(egui::TouchId(3), None));
        assert!(stylus.is_pen_touch(egui::TouchId(4), Some(0.5)));
    }

    #[test]
    fn single_frame_finger_reusing_pen_id_after_os_pen_end_forwards_all_finger_events() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let id = egui::TouchId(0);

        // Frame 1: pen tap ends while os_pen_id is still Some(0) during that frame's hook.
        stylus.set_platform_contact_state(true, None, true);
        stylus.push_touch_transitions(
            &[
                PlatformTouchTransition {
                    pointer_id: 0,
                    kind: PlatformTouchTransitionKind::Start,
                    class: PlatformTouchClass::Pen,
                    pos_px: Some([100.0, 100.0]),
                },
                PlatformTouchTransition {
                    pointer_id: 0,
                    kind: PlatformTouchTransitionKind::End,
                    class: PlatformTouchClass::Pen,
                    pos_px: Some([100.0, 100.0]),
                },
            ],
            1.0,
        );
        let mut raw_pen = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 100.0),
                    force: Some(0.4),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(100.0, 100.0),
                    force: Some(0.0),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_pen, Some(0), true, true);
        assert!(stylus.is_pen_touch(id, Some(0.4)));

        // Frame 2: finger reuses ID 0 with Start+Move+End in one batch and NonPen transition.
        stylus.set_platform_contact_state(false, None, true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 0,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::NonPen,
                pos_px: Some([200.0, 200.0]),
            }],
            1.0,
        );
        let mut raw_finger = egui::RawInput {
            time: Some(1.05),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(200.0, 200.0),
                    force: Some(0.45),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Move,
                    pos: egui::pos2(260.0, 240.0),
                    force: Some(0.45),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(260.0, 240.0),
                    force: Some(0.0),
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_finger, None, false, true);
        assert!(!stylus.is_ignored_touch(id));
        assert!(!stylus.is_pen_touch(id, Some(0.45)));
        let touch_phases: Vec<egui::TouchPhase> = raw_finger
            .events
            .iter()
            .filter_map(|ev| match ev {
                egui::Event::Touch { phase, .. } => Some(*phase),
                _ => None,
            })
            .collect();
        assert_eq!(
            touch_phases,
            vec![
                egui::TouchPhase::Start,
                egui::TouchPhase::Move,
                egui::TouchPhase::End,
            ]
        );
    }

    #[test]
    fn platform_cancel_rewrites_touch_end_and_prunes_stale_prior_cancels() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let id = egui::TouchId(4);

        // Stale Cancel from an earlier contact reusing ID 4 arrives before new Start.
        stylus.push_touch_transitions(
            &[
                PlatformTouchTransition {
                    pointer_id: 4,
                    kind: PlatformTouchTransitionKind::Cancel,
                    class: PlatformTouchClass::NonPen,
                    pos_px: None,
                },
                PlatformTouchTransition {
                    pointer_id: 4,
                    kind: PlatformTouchTransitionKind::Start,
                    class: PlatformTouchClass::NonPen,
                    pos_px: Some([100.0, 100.0]),
                },
                PlatformTouchTransition {
                    pointer_id: 4,
                    kind: PlatformTouchTransitionKind::End,
                    class: PlatformTouchClass::NonPen,
                    pos_px: Some([100.0, 100.0]),
                },
            ],
            1.0,
        );
        let mut raw_end = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 100.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(100.0, 100.0),
                    force: None,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_end, None, false, true);
        let phases_end: Vec<egui::TouchPhase> = raw_end
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Touch { phase, .. } => Some(*phase),
                _ => None,
            })
            .collect();
        assert_eq!(
            phases_end,
            vec![egui::TouchPhase::Start, egui::TouchPhase::End]
        );

        // Current contact receives PlatformTouchTransitionKind::Cancel while winit emitted TouchPhase::End.
        stylus.push_touch_transitions(
            &[
                PlatformTouchTransition {
                    pointer_id: 4,
                    kind: PlatformTouchTransitionKind::Start,
                    class: PlatformTouchClass::NonPen,
                    pos_px: Some([120.0, 120.0]),
                },
                PlatformTouchTransition {
                    pointer_id: 4,
                    kind: PlatformTouchTransitionKind::Cancel,
                    class: PlatformTouchClass::NonPen,
                    pos_px: Some([120.0, 120.0]),
                },
            ],
            1.0,
        );
        let mut raw_cancel = egui::RawInput {
            time: Some(1.1),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(120.0, 120.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(120.0, 120.0),
                    force: None,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_cancel, None, false, true);
        let phases_cancel: Vec<egui::TouchPhase> = raw_cancel
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Touch { phase, .. } => Some(*phase),
                _ => None,
            })
            .collect();
        assert_eq!(
            phases_cancel,
            vec![egui::TouchPhase::Start, egui::TouchPhase::Cancel]
        );
    }

    #[test]
    fn post_lift_suppressed_finger_one_rescues_for_multitouch_and_never_during_pen_contact() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let f1 = egui::TouchId(10);
        let f2 = egui::TouchId(11);

        // Frame 1: Non-contact pen_in_proximity suppresses Finger 1, preserving drift in current_pos.
        stylus.set_platform_contact_state(false, None, true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 10,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::NonPen,
                pos_px: Some([300.0, 300.0]),
            }],
            1.0,
        );
        let mut frame1 = egui::RawInput {
            time: Some(1.00),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: f1,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(300.0, 300.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: f1,
                    phase: egui::TouchPhase::Move,
                    pos: egui::pos2(303.0, 301.0),
                    force: None,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame1, None, true, true);
        assert!(frame1.events.is_empty());

        // Frame 2 (+0.03s): Finger 2 starts and expires PostLift -> Finger 1 rescues cleanly without PointerButton!
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 11,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::NonPen,
                pos_px: Some([360.0, 300.0]),
            }],
            1.0,
        );
        let mut frame2 = egui::RawInput {
            time: Some(1.03),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: f2,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(360.0, 300.0),
                force: None,
            }],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame2, None, false, true);
        assert!(
            !frame2
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::PointerButton { .. }))
        );
        assert_eq!(
            frame2.events,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: f1,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(300.0, 300.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: f1,
                    phase: egui::TouchPhase::Move,
                    pos: egui::pos2(303.0, 301.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: f2,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(360.0, 300.0),
                    force: None,
                },
                egui::Event::PointerGone,
            ]
        );

        // Single-finger lift without Finger 2 never rescues.
        let f3 = egui::TouchId(12);
        let mut s2 = Stylus::default();
        s2.set_platform_contact_state(false, None, true);
        let mut a = egui::RawInput {
            time: Some(2.00),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: f3,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(200.0, 200.0),
                force: None,
            }],
            ..Default::default()
        };
        s2.sanitize_raw_input_with_proximity(&mut a, None, true, true);
        assert!(a.events.is_empty());
        let mut b = egui::RawInput {
            time: Some(2.04),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: f3,
                phase: egui::TouchPhase::End,
                pos: egui::pos2(200.0, 200.0),
                force: None,
            }],
            ..Default::default()
        };
        s2.sanitize_raw_input_with_proximity(&mut b, None, false, true);
        assert_eq!(b.events, vec![egui::Event::PointerGone]);

        // Real pen contact clears suppressed touches and never rescues palms; > 0.20s also never rescues.
        let mut s3 = Stylus::default();
        s3.set_platform_contact_state(false, None, true);
        let mut c1 = egui::RawInput {
            time: Some(3.00),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: f1,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(200.0, 200.0),
                force: None,
            }],
            ..Default::default()
        };
        s3.sanitize_raw_input_with_proximity(&mut c1, None, true, true);
        // Too old (> 0.20s):
        let mut c2 = egui::RawInput {
            time: Some(3.25),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: f2,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(260.0, 200.0),
                force: None,
            }],
            ..Default::default()
        };
        s3.sanitize_raw_input_with_proximity(&mut c2, None, false, true);
        assert_eq!(
            c2.events,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: f2,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(260.0, 200.0),
                    force: None,
                },
                egui::Event::PointerGone,
            ]
        );

        // Pen contact:
        let mut s4 = Stylus::default();
        s4.set_platform_contact_state(true, None, true);
        let mut d1 = egui::RawInput {
            time: Some(4.00),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: f1,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(200.0, 200.0),
                force: None,
            }],
            ..Default::default()
        };
        s4.sanitize_raw_input_with_proximity(&mut d1, Some(99), true, true);
        s4.set_platform_contact_state(false, None, true);
        let mut d2 = egui::RawInput {
            time: Some(4.05),
            events: vec![egui::Event::Touch {
                device_id: dev,
                id: f2,
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(260.0, 200.0),
                force: None,
            }],
            ..Default::default()
        };
        s4.sanitize_raw_input_with_proximity(&mut d2, None, false, true);
        assert_eq!(
            d2.events,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: f2,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(260.0, 200.0),
                    force: None,
                },
                egui::Event::PointerGone,
            ]
        );
    }

    #[test]
    fn synthetic_touch_injects_when_native_absent_and_drops_when_native_present() {
        let mut stylus = Stylus::default();
        stylus.push_touch_transitions(
            &[
                PlatformTouchTransition {
                    pointer_id: 5,
                    kind: PlatformTouchTransitionKind::Start,
                    class: PlatformTouchClass::SyntheticTouch,
                    pos_px: Some([200.0, 300.0]),
                },
                PlatformTouchTransition {
                    pointer_id: 5,
                    kind: PlatformTouchTransitionKind::End,
                    class: PlatformTouchClass::SyntheticTouch,
                    pos_px: Some([200.0, 300.0]),
                },
            ],
            2.0,
        );
        let mut raw = egui::RawInput {
            time: Some(1.0),
            events: Vec::new(),
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw, None, false, true);
        assert_eq!(
            raw.events,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(100.0, 150.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::End,
                    pos: egui::pos2(100.0, 150.0),
                    force: None,
                },
            ]
        );

        // When native Event::Touch is present, pending SyntheticTouch transitions are discarded.
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 8,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::SyntheticTouch,
                pos_px: Some([400.0, 400.0]),
            }],
            2.0,
        );
        let mut raw_native = egui::RawInput {
            time: Some(1.1),
            events: vec![egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(9),
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(50.0, 60.0),
                force: None,
            }],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw_native, None, false, true);
        assert_eq!(raw_native.events.len(), 1);
        assert!(matches!(
            raw_native.events[0],
            egui::Event::Touch {
                id: egui::TouchId(9),
                ..
            }
        ));
    }

    #[test]
    fn windows_post_lift_hover_touch_moves_update_pointer_without_palm_rejection() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let pen_id = egui::TouchId(9);
        let palm_id = egui::TouchId(10);
        let p_down = egui::pos2(120.0, 140.0);
        let p_lift = egui::pos2(150.0, 160.0);
        let p_hover = egui::pos2(240.0, 210.0);
        let p_hover_next = egui::pos2(265.0, 225.0);

        // Frame 1: Pen contact starts (Windows VM_POINTERDOWN).
        stylus.set_platform_contact_state(true, None, true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 9,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::Pen,
                pos_px: None,
            }],
            1.0,
        );
        let mut frame1 = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Start,
                    pos: p_down,
                    force: Some(0.5),
                },
                egui::Event::PointerMoved(p_down),
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame1, Some(9), true, true);
        assert!(stylus.is_pen_touch(pen_id, Some(0.5)));

        // Frame 2: Pen lifts into air hover (os_pen_id = None, hover_pen_id = Some(9)).
        stylus.set_platform_contact_state(false, Some(9), true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 9,
                kind: PlatformTouchTransitionKind::End,
                class: PlatformTouchClass::Pen,
                pos_px: None,
            }],
            1.0,
        );
        let mut frame2 = egui::RawInput {
            time: Some(1.016),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::End,
                    pos: p_lift,
                    force: Some(0.0),
                },
                egui::Event::PointerButton {
                    pos: p_lift,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame2, None, true, true);
        assert!(frame2.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerMoved(p) if *p == p_lift
        )));

        // Frame 3: Hovering pen moves in air + concurrent resting palm arrives.
        let mut frame3 = egui::RawInput {
            time: Some(1.032),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: p_hover,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(p_hover),
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_id,
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(300.0, 320.0),
                    force: None,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame3, None, true, true);
        assert!(frame3.events.iter().any(|ev| matches!(
            ev,
            egui::Event::PointerMoved(p) if *p == p_hover
        )));
        assert!(!frame3.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch { id, .. } if *id == pen_id || *id == palm_id
        )));
        assert!(!stylus.is_ignored_touch(pen_id));
        assert!(stylus.is_ignored_touch(palm_id));

        // Frame 4: Pre-contact hover move followed by real Touch(Start) in the same frame.
        stylus.set_platform_contact_state(true, None, true);
        stylus.push_touch_transitions(
            &[PlatformTouchTransition {
                pointer_id: 9,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::Pen,
                pos_px: None,
            }],
            1.0,
        );
        let mut frame4 = egui::RawInput {
            time: Some(1.048),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: p_hover_next,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(p_hover_next),
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Start,
                    pos: p_down,
                    force: Some(0.6),
                },
                egui::Event::PointerMoved(p_down),
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame4, Some(9), true, true);
        assert_eq!(
            frame4
                .events
                .iter()
                .filter(|ev| matches!(
                    ev,
                    egui::Event::Touch {
                        id,
                        phase: egui::TouchPhase::Start,
                        ..
                    } if *id == pen_id
                ))
                .count(),
            1
        );
        assert!(frame4.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                ..
            } if *id == pen_id && *pos == p_down
        )));
    }

    #[test]
    fn same_frame_pen_stroke_and_trailing_hover_preserves_pen_identity_and_updates_pointer() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let pen_id = egui::TouchId(9);
        let p0 = egui::pos2(100.0, 100.0);
        let p1 = egui::pos2(112.0, 108.0);
        let p_hover = egui::pos2(140.0, 125.0);

        stylus.set_platform_contact_state(false, Some(9), true);
        stylus.push_touch_transitions(
            &[
                PlatformTouchTransition {
                    pointer_id: 9,
                    kind: PlatformTouchTransitionKind::Start,
                    class: PlatformTouchClass::Pen,
                    pos_px: None,
                },
                PlatformTouchTransition {
                    pointer_id: 9,
                    kind: PlatformTouchTransitionKind::End,
                    class: PlatformTouchClass::Pen,
                    pos_px: None,
                },
            ],
            1.0,
        );
        let mut raw = egui::RawInput {
            time: Some(2.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: Some(0.4),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: p1,
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::End,
                    pos: p1,
                    force: Some(0.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: p_hover,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(p_hover),
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut raw, None, true, true);

        assert!(stylus.is_pen_touch(pen_id, Some(0.0)));
        assert!(raw.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                ..
            } if *id == pen_id && *pos == p0
        )));
        assert!(raw.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Move,
                pos,
                ..
            } if *id == pen_id && *pos == p1
        )));
        assert!(raw.events.iter().any(|ev| matches!(
            ev,
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::End,
                pos,
                ..
            } if *id == pen_id && *pos == p1
        )));
        let last_moved = raw.events.iter().rev().find_map(|ev| match ev {
            egui::Event::PointerMoved(p) => Some(*p),
            _ => None,
        });
        assert_eq!(last_moved, Some(p_hover));
    }

    #[test]
    fn same_frame_phantom_hover_move_and_proximity_leave_emits_pointer_gone() {
        let mut stylus = Stylus::default();
        let dev = egui::TouchDeviceId(1);
        let pen_id = egui::TouchId(9);
        let p_hover = egui::pos2(180.0, 200.0);
        let p_exit = egui::pos2(195.0, 205.0);

        stylus.set_platform_contact_state(false, Some(9), true);
        let mut frame1 = egui::RawInput {
            time: Some(3.0),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: p_hover,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(p_hover),
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame1, None, true, true);
        assert!(stylus.is_pen_hovering_without_contact());

        // Next frame has a buffered hover Move in the same frame that proximity ended.
        stylus.set_platform_contact_state(false, None, true);
        let mut frame2 = egui::RawInput {
            time: Some(3.016),
            events: vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: p_exit,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(p_exit),
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_with_proximity(&mut frame2, None, false, true);
        assert_eq!(frame2.events.last(), Some(&egui::Event::PointerGone));
    }

    #[test]
    fn post_lift_frame_update_preserves_active_platform_button_telemetry() {
        let mut stylus = Stylus::default();
        let session = Session::default();
        let dev = egui::TouchDeviceId(1);
        let pen_id = egui::TouchId(7);
        let pos = egui::pos2(120.0, 140.0);

        // Frame 1: Button is held while pen lifts (TouchPhase::End).
        let _ = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_barrel: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        stylus.update_for_frame(
            1,
            &[egui::Event::Touch {
                device_id: dev,
                id: pen_id,
                phase: egui::TouchPhase::End,
                pos,
                force: Some(0.0),
            }],
            1000.0,
        );
        assert!(stylus.telemetry.barrel_held);

        // Frame 2: Post-lift update clears feed.latest, but active platform_barrel keeps telemetry alive.
        stylus.update_for_frame(2, &[], 1016.0);
        assert!(stylus.telemetry.barrel_held);

        // Once platform_barrel releases, telemetry clears cleanly on the next update.
        let _ = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_barrel: false,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        stylus.update_for_frame(3, &[], 1032.0);
        assert!(!stylus.telemetry.barrel_held);
    }

    #[test]
    fn direct_pen_events_scale_by_zoom_factor_and_preserve_modifiers() {
        let mut stylus = Stylus::default();
        let mods = egui::Modifiers {
            shift: true,
            ..Default::default()
        };
        let mut raw = egui::RawInput {
            time: Some(1.0),
            events: vec![egui::Event::ModifiersChanged(mods)],
            ..Default::default()
        };
        stylus.apply_direct_pen_events(
            &mut raw,
            1.5,
            egui::Modifiers::NONE,
            &[
                PlatformDirectPenEvent::HoverMove { x: 150.0, y: 300.0 },
                PlatformDirectPenEvent::Down { x: 150.0, y: 300.0 },
                PlatformDirectPenEvent::Move { x: 225.0, y: 375.0 },
                PlatformDirectPenEvent::Up { x: 225.0, y: 375.0 },
                PlatformDirectPenEvent::HoverExit,
            ],
        );
        assert_eq!(
            raw.events,
            vec![
                egui::Event::ModifiersChanged(mods),
                egui::Event::PointerMoved(egui::pos2(100.0, 200.0)),
                egui::Event::PointerMoved(egui::pos2(100.0, 200.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(100.0, 200.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: mods,
                },
                egui::Event::PointerMoved(egui::pos2(150.0, 250.0)),
                egui::Event::PointerMoved(egui::pos2(150.0, 250.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(150.0, 250.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: mods,
                },
                egui::Event::PointerGone,
            ]
        );
        assert!(stylus.has_synthetic_contact());
        assert!(stylus.is_pen_pointer_event());
        assert!(!stylus.has_direct_pen_contact());

        // Hostile non-finite / invalid zoom falls back safely without panicking.
        let mut raw_bad = egui::RawInput::default();
        stylus.apply_direct_pen_events(
            &mut raw_bad,
            f32::NAN,
            egui::Modifiers::NONE,
            &[PlatformDirectPenEvent::HoverMove {
                x: f32::INFINITY,
                y: 10.0,
            }],
        );
        assert!(raw_bad.events.is_empty());
    }

    #[test]
    fn foreign_pointer_and_touch_are_suppressed_while_direct_pen_active_without_orphan_release() {
        let mut stylus = Stylus::default();

        // Touchpad/trackpoint press while direct pen is active is suppressed.
        let mut raw1 = egui::RawInput {
            time: Some(1.0),
            events: vec![
                egui::Event::PointerMoved(egui::pos2(50.0, 50.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(50.0, 50.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(2),
                    id: egui::TouchId(99),
                    phase: egui::TouchPhase::Start,
                    pos: egui::pos2(60.0, 60.0),
                    force: Some(0.5),
                },
                egui::Event::PointerGone,
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_for_platform(
            &mut raw1,
            RawInputSanitizeOptions {
                os_pen_id: None,
                pen_in_proximity: true,
                has_pen_hook: true,
                suppress_foreign_pointer: true,
            },
        );
        assert!(raw1.events.is_empty());

        // After direct pen leaves proximity, the matching release of the suppressed touchpad click
        // is swallowed so no orphan release leaks, while a fresh mouse click passes through.
        let mut raw2 = egui::RawInput {
            time: Some(1.5),
            events: vec![
                egui::Event::PointerButton {
                    pos: egui::pos2(50.0, 50.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(egui::pos2(80.0, 80.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(80.0, 80.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        stylus.sanitize_raw_input_for_platform(
            &mut raw2,
            RawInputSanitizeOptions {
                os_pen_id: None,
                pen_in_proximity: false,
                has_pen_hook: true,
                suppress_foreign_pointer: false,
            },
        );
        assert_eq!(
            raw2.events,
            vec![
                egui::Event::PointerMoved(egui::pos2(80.0, 80.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(80.0, 80.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        );

        // Pre-existing mouse button release passes through when pen only enters hover (no contact).
        let mut raw3 = egui::RawInput {
            time: Some(2.0),
            events: vec![egui::Event::PointerButton {
                pos: egui::pos2(80.0, 80.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        stylus.sanitize_raw_input_for_platform(
            &mut raw3,
            RawInputSanitizeOptions {
                os_pen_id: None,
                pen_in_proximity: true,
                has_pen_hook: true,
                suppress_foreign_pointer: true,
            },
        );
        assert_eq!(raw3.events.len(), 1);
    }

    #[test]
    fn infer_non_pen_pointer_kind_transitions_cleanly() {
        let touch_ev = egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(5),
            phase: egui::TouchPhase::Start,
            pos: egui::pos2(20.0, 20.0),
            force: None,
        };
        let paired_move = egui::Event::PointerMoved(egui::pos2(20.0, 20.0));
        let paired_press = egui::Event::PointerButton {
            pos: egui::pos2(20.0, 20.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(
            infer_non_pen_pointer_kind(
                &[touch_ev, paired_move, paired_press],
                PointerDeviceKind::Pen
            ),
            PointerDeviceKind::Touch
        );
        assert_eq!(
            infer_non_pen_pointer_kind(
                &[egui::Event::PointerMoved(egui::pos2(40.0, 40.0))],
                PointerDeviceKind::Touch
            ),
            PointerDeviceKind::Mouse
        );
        assert_eq!(
            infer_non_pen_pointer_kind(&[], PointerDeviceKind::Pen),
            PointerDeviceKind::Unknown
        );
        assert_eq!(
            infer_non_pen_pointer_kind(&[], PointerDeviceKind::Mouse),
            PointerDeviceKind::Mouse
        );
    }

    #[test]
    fn direct_pen_fast_tap_keeps_pressure_sample_alive() {
        let mut stylus = Stylus::default();
        let mut raw = egui::RawInput {
            time: Some(0.5),
            ..Default::default()
        };
        stylus.sanitize_raw_input_for_platform(
            &mut raw,
            RawInputSanitizeOptions {
                os_pen_id: None,
                pen_in_proximity: true,
                has_pen_hook: true,
                suppress_foreign_pointer: true,
            },
        );
        stylus.feed.push(Some(PenSample {
            pressure: 0.42,
            ..Default::default()
        }));
        stylus.apply_direct_pen_events(
            &mut raw,
            1.0,
            egui::Modifiers::NONE,
            &[
                PlatformDirectPenEvent::Down { x: 100.0, y: 120.0 },
                PlatformDirectPenEvent::Up { x: 100.0, y: 120.0 },
            ],
        );
        // Simulate a frame update where hardware_from_feed happened to be empty (e.g. non-pressure tool).
        let _ = stylus.feed.drain();
        stylus.update(&raw.events, 500.0);
        let sample = stylus.sample().expect("direct pen tap must retain sample");
        assert!((sample.pressure - 0.42).abs() < 1e-4);
    }

    #[test]
    fn authoritative_platform_buttons_never_stick_from_stale_feed_sample() {
        let mut stylus = Stylus::default();
        let mut session = Session::default();
        session.set_active_tool(ToolKind::Pen(PenKind::FountainPen));
        session.prefs.stylus_buttons.barrel_button = StylusButtonAction::EraserHold;

        // Seed feed with a contact sample carrying barrel=true (typical Wayland/Windows stream).
        stylus.feed.push(Some(PenSample {
            pressure: 0.6,
            barrel: true,
            ..Default::default()
        }));

        let down = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_barrel: true,
                has_platform_buttons: true,
                platform_proximity_known: true,
                platform_in_proximity: true,
                platform_in_contact: false,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(down.switch_tool, Some(ToolKind::Eraser));
        let mut lasso = false;
        apply_outcome_to_session(&mut session, &mut lasso, down);

        // Pen lifts & leaves proximity without emitting a 0-pressure sample into feed.
        // Authoritative platform hooks report platform_barrel=false -> hold tool MUST release!
        let up = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_barrel: false,
                has_platform_buttons: true,
                platform_proximity_known: true,
                platform_in_proximity: false,
                platform_in_contact: false,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(up.switch_tool, Some(ToolKind::Pen(PenKind::FountainPen)));
        assert!(!stylus.telemetry.barrel_held);
        assert!(!stylus.feed.get().is_some_and(|s| s.barrel));
    }

    #[test]
    fn secondary_barrel_priority_never_collides_into_primary_barrel() {
        let mut stylus = Stylus::default();
        let mut session = Session::default();
        session.set_active_tool(ToolKind::Pen(PenKind::BallPen));
        session.prefs.stylus_buttons = StylusButtonConfig {
            barrel_button: StylusButtonAction::EraserHold,
            secondary_barrel_button: StylusButtonAction::PanCanvasHold,
            eraser_end: StylusButtonAction::EraserHold,
        };

        // Even if a buggy driver also holds primary, SecondaryBarrel priority wins cleanly.
        let out = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_barrel: true,
                platform_secondary_barrel: true,
                has_platform_buttons: true,
                platform_priority_button: Some(StylusButtonId::SecondaryBarrel),
                platform_proximity_known: true,
                platform_in_proximity: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert!(stylus.pan_held());
        assert_eq!(out.switch_tool, None);

        // When SecondaryBarrel is disabled (None) and pressed alone, it must NOT fall back to Primary.
        session.prefs.stylus_buttons.secondary_barrel_button = StylusButtonAction::None;
        let out_none = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_barrel: false,
                platform_secondary_barrel: true,
                has_platform_buttons: true,
                platform_priority_button: Some(StylusButtonId::SecondaryBarrel),
                platform_proximity_known: true,
                platform_in_proximity: true,
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert!(!stylus.pan_held());
        assert_eq!(out_none.switch_tool, None);
    }

    #[test]
    fn contact_only_contingency_rescues_newborn_stroke_and_restores_on_lift() {
        let mut stylus = Stylus::default();
        let mut session = Session::default();
        session.set_active_tool(ToolKind::Pen(PenKind::FountainPen));
        session.prefs.stylus_buttons.secondary_barrel_button = StylusButtonAction::EraserHold;

        // Frame 1: Tip touches down and begins a newborn stroke before the contact-only button arrives.
        session.begin_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
            100.0, 100.0, 0.5,
        ));
        let f1 = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                has_platform_buttons: true,
                platform_proximity_known: true,
                platform_in_proximity: true,
                platform_in_contact: true,
                contact_pos: Some([100.0, 100.0]),
                time_ms: Some(1000.0),
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert!(!f1.cancel_newborn_stroke);
        assert_eq!(f1.switch_tool, None);

        // Frame 2 (16ms later, 2px travel): contact-only Secondary Barrel arrives -> rescues newborn stroke!
        let f2 = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_secondary_barrel: true,
                has_platform_buttons: true,
                platform_priority_button: Some(StylusButtonId::SecondaryBarrel),
                platform_proximity_known: true,
                platform_in_proximity: true,
                platform_in_contact: true,
                contact_pos: Some([102.0, 100.0]),
                time_ms: Some(1016.0),
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert!(f2.cancel_newborn_stroke);
        assert_eq!(f2.switch_tool, Some(ToolKind::Eraser));
        session.cancel_live_stroke();
        let mut lasso = false;
        apply_outcome_to_session(&mut session, &mut lasso, f2);

        // Frame 3: Mid-erase button release while still erasing defers restore until tip lifts.
        session.begin_live_eraser(papercraft_geom::Point::new(120.0, 100.0));
        let f3 = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_secondary_barrel: false,
                has_platform_buttons: true,
                platform_proximity_known: true,
                platform_in_proximity: true,
                platform_in_contact: true,
                contact_pos: Some([140.0, 100.0]),
                time_ms: Some(1120.0),
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(f3.switch_tool, None);
        session.cancel_live_eraser();

        // Frame 4: Tip lifts -> immediately restores FountainPen with zero stuck state.
        let f4 = stylus.evaluate_button_shortcuts(
            &session,
            false,
            StylusButtonInput {
                platform_secondary_barrel: false,
                has_platform_buttons: true,
                platform_proximity_known: true,
                platform_in_proximity: true,
                platform_in_contact: false,
                contact_pos: Some([140.0, 100.0]),
                time_ms: Some(1150.0),
                allow_shortcuts: true,
                allow_instant_actions: true,
                ..Default::default()
            },
        );
        assert_eq!(f4.switch_tool, Some(ToolKind::Pen(PenKind::FountainPen)));
    }

    #[test]
    fn fast_same_frame_pen_tap_and_touchpad_trackpoint_isolation_behave_cleanly() {
        let mut stylus = Stylus {
            pen_in_proximity: true,
            ..Default::default()
        };
        stylus.set_platform_contact_state_with_frame(false, None, true, true);
        // Fast tap that went down+up within this frame must NOT be rejected as hover phantom.
        assert!(!stylus.is_pen_hovering_without_contact());

        // Subsequent pure hover frame restores hover detection.
        stylus.set_platform_contact_state_with_frame(false, None, true, false);
        assert!(stylus.is_pen_hovering_without_contact());

        // Touch, Touchpad, and Trackpoint are blocked from stylus-only canvas drawing; Mouse/Pen stay allowed.
        for blocked in [
            PointerDeviceKind::Touch,
            PointerDeviceKind::Touchpad,
            PointerDeviceKind::Trackpoint,
        ] {
            stylus.set_pointer_device_kind(blocked);
            assert!(stylus.is_touch_pointer_blocked_for_drawing());
        }
        for allowed in [
            PointerDeviceKind::Mouse,
            PointerDeviceKind::Pen,
            PointerDeviceKind::Unknown,
        ] {
            stylus.set_pointer_device_kind(allowed);
            assert!(!stylus.is_touch_pointer_blocked_for_drawing());
        }
    }

    #[test]
    fn live_pressure_telemetry_tracks_active_contact_and_idle_cleanly() {
        let mut stylus = Stylus::default();
        // Idle state must report 0% inactive rather than fallback stroke pressure 1.0.
        assert_eq!(stylus.live_pressure_telemetry(), (0.0, false));

        // Hardware feed sample without platform contact hook reports active pressure.
        stylus.feed.push(Some(PenSample {
            pressure: 0.62,
            ..Default::default()
        }));
        stylus.update_for_frame(1, &[], 1000.0);
        let (p, active) = stylus.live_pressure_telemetry();
        assert!(active);
        assert!((p - 0.62).abs() < 1e-5);

        // When platform contact hook is available, hover without contact must stay calm idle.
        stylus.pen_in_proximity = true;
        stylus.set_platform_contact_state_with_frame(false, Some(7), true, false);
        assert_eq!(stylus.live_pressure_telemetry(), (0.0, false));

        // Active contact reports live pressure; lifting drops immediately back to idle.
        stylus.feed.push(Some(PenSample {
            pressure: 0.74,
            ..Default::default()
        }));
        stylus.set_platform_contact_state_with_frame(true, None, true, true);
        stylus.update_for_frame(2, &[], 1016.0);
        let (p_contact, active_contact) = stylus.live_pressure_telemetry();
        assert!(active_contact);
        assert!((p_contact - 0.74).abs() < 1e-5);

        stylus.set_platform_contact_state_with_frame(false, None, true, false);
        assert_eq!(stylus.live_pressure_telemetry(), (0.0, false));

        // Touch pen lift clears telemetry on the exact lift frame.
        let mut touch_stylus = Stylus::default();
        touch_stylus.update_for_frame(
            1,
            &[egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(9),
                phase: egui::TouchPhase::Start,
                pos: egui::pos2(100.0, 100.0),
                force: Some(0.55),
            }],
            2000.0,
        );
        let (p_touch, active_touch) = touch_stylus.live_pressure_telemetry();
        assert!(active_touch);
        assert!((p_touch - 0.55).abs() < 1e-5);

        touch_stylus.update_for_frame(
            2,
            &[egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(9),
                phase: egui::TouchPhase::End,
                pos: egui::pos2(100.0, 100.0),
                force: Some(0.0),
            }],
            2016.0,
        );
        assert_eq!(touch_stylus.live_pressure_telemetry(), (0.0, false));

        // Hostile NaN telemetry is sanitized safely to idle 0%.
        touch_stylus.telemetry.hardware_active = true;
        touch_stylus.telemetry.pressure = f32::NAN;
        touch_stylus.lifted = false;
        assert_eq!(touch_stylus.live_pressure_telemetry(), (0.0, false));
    }
}

//! Pure browser `PointerEvent` and `TouchEvent` state machine shared by `web_stylus`
//! and unit-tested natively without `web-sys` / DOM dependencies.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use papercraft_tablet::input::{ButtonSignal, PressureNormalizer, StylusButtonId};
use papercraft_ui_egui::stylus::{
    PenContactEvent, PenContactKind, PenSample, PlatformStylusPointEvent, PlatformTouchClass,
    PlatformTouchTransition, PlatformTouchTransitionKind, PointerDeviceKind,
};

const MAX_QUEUED_SAMPLES: usize = 2048;
const MAX_QUEUED_CONTACTS: usize = 512;
const MAX_QUEUED_TRANSITIONS: usize = 256;
const MAX_QUEUED_POINT_EVENTS: usize = 256;
const MAX_TRACKED_TOUCH_POINTERS: usize = 32;
const MAX_TRACKED_NON_PEN_TOUCHES: usize = 32;
const CONTEXTMENU_SUPPRESS_GRACE_MS: f64 = 750.0;
const STALE_PEN_HOVER_TIMEOUT_MS: f64 = 1500.0;
const PEN_LEAVE_HOVER_GRACE_MS: f64 = 120.0;
const POST_LIFT_PEN_GRACE_MS: f64 = 150.0;
const MULTI_TOUCH_PEN_HOVER_STALE_MS: f64 = 180.0;
const PEN_TOUCH_MATCH_RADIUS_PX: f64 = 28.0;
const PEN_TOUCH_MATCH_WINDOW_MS: f64 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WebPointerPhase {
    Enter,
    Down,
    Move,
    Up,
    Cancel,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WebTouchPhase {
    Start,
    Move,
    End,
    Cancel,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WebPointerSampleInput {
    pub button: i16,
    pub buttons: u16,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub twist: f32,
    pub time_ms: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct WebPointerEventInput<'a> {
    pub pointer_type: &'a str,
    pub pointer_id: i32,
    pub is_primary: bool,
    pub phase: WebPointerPhase,
    pub client_x: f64,
    pub client_y: f64,
    pub inside_canvas: bool,
    pub modifiers: egui::Modifiers,
    pub sample: WebPointerSampleInput,
    pub coalesced: Vec<WebPointerSampleInput>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WebPointerDispatch {
    pub needs_repaint: bool,
    pub stop_propagation: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WebTouchContactInput<'a> {
    pub identifier: i32,
    pub touch_type: Option<&'a str>,
    pub client_x: f64,
    pub client_y: f64,
}

pub(crate) struct WebStylusCore {
    samples: Vec<PenSample>,
    contact_events: Vec<PenContactEvent>,
    touch_transitions: Vec<PlatformTouchTransition>,
    point_events: Vec<PlatformStylusPointEvent>,
    pen_active: bool,
    pen_down: bool,
    pen_hover_left: bool,
    pen_hover_left_ms: Option<f64>,
    pen_post_lift: bool,
    active_pen_pointer_id: Option<i32>,
    active_pen_touch_id: Option<u64>,
    active_non_pen_touch_ids: Vec<u64>,
    last_pen_client_pos: Option<(f64, f64)>,
    last_pen_event_ms: Option<f64>,
    last_pen_contact_client_pos: Option<(f64, f64)>,
    last_pen_contact_ms: Option<f64>,
    cached_canvas_origin: Option<(f64, f64)>,
    device_pixel_ratio: f64,
    touch_events_supported: bool,
    active_touch_pointer_ids: Vec<i32>,
    multi_touch_pointer_session: bool,
    last_multi_touch_time_ms: Option<f64>,
    pointer_device_kind: PointerDeviceKind,
    pen_end_eraser: Option<bool>,
    barrel_down: bool,
    secondary_barrel_down: bool,
    priority_button: Option<StylusButtonId>,
    barrel_press_count: u32,
    secondary_barrel_press_count: u32,
    had_contact_in_frame: bool,
    pressure_norm: PressureNormalizer,
    tracked_contact_pointer_id: Option<i32>,
    last_pen_barrel_time_ms: Option<f64>,
}

impl Default for WebStylusCore {
    fn default() -> Self {
        Self::new(true)
    }
}

impl WebStylusCore {
    #[must_use]
    pub fn new(touch_events_supported: bool) -> Self {
        Self {
            samples: Vec::new(),
            contact_events: Vec::new(),
            touch_transitions: Vec::new(),
            point_events: Vec::new(),
            pen_active: false,
            pen_down: false,
            pen_hover_left: false,
            pen_hover_left_ms: None,
            pen_post_lift: false,
            active_pen_pointer_id: None,
            active_pen_touch_id: None,
            active_non_pen_touch_ids: Vec::new(),
            last_pen_client_pos: None,
            last_pen_event_ms: None,
            last_pen_contact_client_pos: None,
            last_pen_contact_ms: None,
            cached_canvas_origin: None,
            device_pixel_ratio: 1.0,
            touch_events_supported,
            active_touch_pointer_ids: Vec::new(),
            multi_touch_pointer_session: false,
            last_multi_touch_time_ms: None,
            pointer_device_kind: PointerDeviceKind::Unknown,
            pen_end_eraser: None,
            barrel_down: false,
            secondary_barrel_down: false,
            priority_button: None,
            barrel_press_count: 0,
            secondary_barrel_press_count: 0,
            had_contact_in_frame: false,
            pressure_norm: PressureNormalizer::new(true),
            tracked_contact_pointer_id: None,
            last_pen_barrel_time_ms: None,
        }
    }

    #[must_use]
    pub fn touch_events_supported(&self) -> bool {
        self.touch_events_supported
    }

    pub fn set_device_pixel_ratio(&mut self, dpr: f64) {
        if dpr.is_finite() && dpr > 0.0 {
            self.device_pixel_ratio = dpr.clamp(0.25, 16.0);
        }
    }
    pub fn drain_samples(&mut self) -> Vec<PenSample> {
        std::mem::take(&mut self.samples)
    }

    pub fn drain_contact_events(&mut self) -> Vec<PenContactEvent> {
        std::mem::take(&mut self.contact_events)
    }

    pub fn drain_touch_transitions(&mut self) -> Vec<PlatformTouchTransition> {
        std::mem::take(&mut self.touch_transitions)
    }

    pub fn drain_point_events(&mut self) -> Vec<PlatformStylusPointEvent> {
        std::mem::take(&mut self.point_events)
    }

    #[cfg(test)]
    pub fn expire_stale_hover_at(&mut self, now_ms: f64) -> bool {
        self.expire_stale_pen_hover(now_ms, false, false)
    }

    pub fn expire_stale_hover_elapsed(&mut self, elapsed_ms: f64) -> bool {
        if self.pen_down || self.active_pen_touch_id.is_some() || !self.pen_active {
            return false;
        }
        let sane_elapsed = if elapsed_ms.is_finite() && (-100.0..0.0).contains(&elapsed_ms) {
            0.0
        } else {
            elapsed_ms
        };
        let timeout_ms = if self.pen_hover_left {
            PEN_LEAVE_HOVER_GRACE_MS
        } else if self.pen_post_lift {
            POST_LIFT_PEN_GRACE_MS
        } else {
            STALE_PEN_HOVER_TIMEOUT_MS
        };
        let expired = !sane_elapsed.is_finite() || sane_elapsed < 0.0 || sane_elapsed > timeout_ms;
        if expired {
            self.clear_pen_state()
        } else {
            false
        }
    }

    #[must_use]
    pub fn pen_pointer_id(&self) -> Option<u64> {
        self.active_pen_touch_id
    }

    #[must_use]
    pub fn pen_in_proximity(&self) -> bool {
        self.pen_active || self.pen_down || self.active_pen_touch_id.is_some()
    }

    #[must_use]
    pub fn pen_in_contact(&self) -> bool {
        self.pen_down || self.active_pen_touch_id.is_some()
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> PointerDeviceKind {
        self.pointer_device_kind
    }

    #[must_use]
    pub fn pen_end(&self) -> Option<bool> {
        self.pen_end_eraser
    }

    #[must_use]
    pub fn barrel_down(&self) -> bool {
        self.barrel_down
    }

    #[must_use]
    pub fn secondary_barrel_down(&self) -> bool {
        self.secondary_barrel_down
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

    #[must_use]
    pub fn has_cached_canvas_origin(&self) -> bool {
        self.cached_canvas_origin.is_some()
    }

    pub fn set_canvas_origin(&mut self, left: f64, top: f64) {
        if left.is_finite() && top.is_finite() {
            self.cached_canvas_origin = Some((left, top));
        }
    }

    pub fn invalidate_canvas_origin(&mut self) {
        self.cached_canvas_origin = None;
    }

    pub fn handle_window_blur(&mut self) {
        if self.clear_pen_state() {
            self.push_hover_exit();
        }
        self.active_touch_pointer_ids.clear();
        self.active_non_pen_touch_ids.clear();
        self.multi_touch_pointer_session = false;
        self.pointer_device_kind = PointerDeviceKind::Unknown;
        self.cached_canvas_origin = None;
    }

    #[must_use]
    pub fn should_suppress_contextmenu(&self, now_ms: f64) -> bool {
        let recent_within_grace = |ts: Option<f64>| {
            ts.is_some_and(|t| {
                now_ms.is_finite()
                    && t.is_finite()
                    && now_ms >= t
                    && (now_ms - t) <= CONTEXTMENU_SUPPRESS_GRACE_MS
            })
        };
        self.pen_active
            || self.barrel_down
            || self.secondary_barrel_down
            || self.pen_end_eraser == Some(true)
            || recent_within_grace(self.last_pen_barrel_time_ms)
            || self.multi_touch_pointer_session
            || self.active_touch_pointer_ids.len() >= 2
            || self.active_non_pen_touch_ids.len() >= 2
            || recent_within_grace(self.last_multi_touch_time_ms)
    }

    pub fn handle_touch_batch(
        &mut self,
        changed: &[WebTouchContactInput<'_>],
        active_touch_count: usize,
        phase: WebTouchPhase,
        now_ms: f64,
    ) -> bool {
        if !self.touch_events_supported {
            self.touch_events_supported = true;
            self.touch_transitions
                .retain(|t| t.class != PlatformTouchClass::SyntheticTouch);
        }
        if active_touch_count >= 2 {
            self.multi_touch_pointer_session = true;
            if now_ms.is_finite() {
                self.last_multi_touch_time_ms = Some(now_ms);
            }
        }
        let multi_touch_active =
            active_touch_count >= 2 || self.active_touch_pointer_ids.len() >= 2;
        let mut needs_repaint = false;
        for touch in changed {
            needs_repaint |= self.apply_touch_contact(*touch, phase, now_ms, multi_touch_active);
        }
        if matches!(phase, WebTouchPhase::End | WebTouchPhase::Cancel) && active_touch_count == 0 {
            self.active_non_pen_touch_ids.clear();
            if self.active_touch_pointer_ids.is_empty() {
                self.multi_touch_pointer_session = false;
            }
        }
        needs_repaint
    }

    #[cfg(test)]
    pub fn handle_pointer_event(&mut self, ev: &WebPointerEventInput<'_>) -> bool {
        self.handle_pointer_event_with_dispatch(ev).needs_repaint
    }

    pub fn handle_pointer_event_with_dispatch(
        &mut self,
        ev: &WebPointerEventInput<'_>,
    ) -> WebPointerDispatch {
        let now_ms = ev.sample.time_ms;
        if ev.pointer_type != "pen" {
            return self.handle_non_pen_pointer(ev, now_ms);
        }
        WebPointerDispatch {
            needs_repaint: self.handle_pen_pointer_event(ev, now_ms),
            stop_propagation: false,
        }
    }

    fn handle_pen_pointer_event(&mut self, ev: &WebPointerEventInput<'_>, now_ms: f64) -> bool {
        // A browser can emit pointerleave immediately after pointerup when the pen leaves
        // digitizer range, even though its last position is still inside the canvas. Preserve
        // hover in that case so compatibility mouseleave/PointerGone cannot erase the reticle,
        // while flagging the leave so incoming finger touches are not rejected for 1.5 seconds.
        if ev.phase == WebPointerPhase::Leave && !self.pen_down && ev.inside_canvas {
            let needs_repaint =
                self.barrel_down || self.secondary_barrel_down || self.pen_end_eraser == Some(true);
            self.pen_hover_left = true;
            self.pen_hover_left_ms = now_ms.is_finite().then_some(now_ms);
            self.barrel_down = false;
            self.secondary_barrel_down = false;
            self.priority_button = None;
            self.pen_end_eraser = Some(false);
            self.pressure_norm.on_proximity_exit();
            push_bounded_sample(
                &mut self.samples,
                PenSample {
                    pressure: 0.0,
                    time_ms: now_ms.is_finite().then_some(now_ms),
                    ..Default::default()
                },
            );
            return needs_repaint;
        }

        if matches!(ev.phase, WebPointerPhase::Cancel | WebPointerPhase::Leave) {
            let had_tracked = self.tracked_contact_pointer_id == Some(ev.pointer_id);
            let mut needs_repaint = self.clear_pen_state();
            if ev.phase == WebPointerPhase::Leave {
                self.push_hover_exit();
                needs_repaint = true;
            }
            if ev.phase == WebPointerPhase::Cancel && had_tracked {
                let pos = self.canvas_local_pos(ev.client_x, ev.client_y);
                push_bounded_contact(
                    &mut self.contact_events,
                    PenContactEvent {
                        kind: PenContactKind::Cancel,
                        pos,
                        modifiers: ev.modifiers,
                    },
                );
                needs_repaint = true;
            }
            push_bounded_sample(
                &mut self.samples,
                PenSample {
                    pressure: 0.0,
                    time_ms: now_ms.is_finite().then_some(now_ms),
                    ..Default::default()
                },
            );
            return needs_repaint;
        }

        let (barrel, secondary, eraser, transition) =
            decode_pen_flags(ev.phase, ev.sample.button, ev.sample.buttons);
        let prev_active = self.pen_active;
        let prev_barrel = self.barrel_down;
        let prev_secondary = self.secondary_barrel_down;
        let prev_eraser = self.pen_end_eraser;

        self.pen_active = true;
        self.pen_hover_left = false;
        self.pen_hover_left_ms = None;
        self.active_pen_pointer_id = Some(ev.pointer_id);
        self.pointer_device_kind = PointerDeviceKind::Pen;
        if ev.client_x.is_finite() && ev.client_y.is_finite() {
            self.last_pen_client_pos = Some((ev.client_x, ev.client_y));
        }
        if now_ms.is_finite() {
            self.last_pen_event_ms = Some(now_ms);
        }

        let in_contact = is_pen_contact_event(
            ev.phase,
            ev.sample.button,
            ev.sample.buttons,
            ev.sample.pressure,
        );
        let mut hover_queued = false;
        match ev.phase {
            WebPointerPhase::Down => {
                self.pen_down = in_contact;
                self.pen_post_lift = false;
                if in_contact {
                    self.had_contact_in_frame = true;
                }
                self.clear_trailing_hover_moves();
            }
            WebPointerPhase::Up => {
                if self.pen_down {
                    self.had_contact_in_frame = true;
                }
                self.pen_down = false;
                self.pen_post_lift = true;
                self.active_pen_touch_id = None;
                self.pressure_norm.on_contact_end();
                self.clear_trailing_hover_moves();
            }
            WebPointerPhase::Move => {
                self.pen_down = in_contact;
                self.pen_post_lift = false;
                if in_contact {
                    self.had_contact_in_frame = true;
                    self.clear_trailing_hover_moves();
                } else {
                    hover_queued = self.push_hover_move(ev.client_x, ev.client_y);
                }
            }
            WebPointerPhase::Enter => {
                self.pen_post_lift = false;
                if !in_contact {
                    hover_queued = self.push_hover_move(ev.client_x, ev.client_y);
                }
            }
            WebPointerPhase::Cancel | WebPointerPhase::Leave => {}
        }
        if self.pen_down {
            if ev.client_x.is_finite() && ev.client_y.is_finite() {
                self.last_pen_contact_client_pos = Some((ev.client_x, ev.client_y));
            }
            if now_ms.is_finite() {
                self.last_pen_contact_ms = Some(now_ms);
            }
        }

        self.barrel_down = barrel;
        self.secondary_barrel_down = secondary;
        self.pen_end_eraser = Some(eraser);
        self.refresh_priority_button(eraser, barrel, secondary, transition);

        if barrel && !prev_barrel {
            self.barrel_press_count = self.barrel_press_count.saturating_add(1);
        }
        if secondary && !prev_secondary {
            self.secondary_barrel_press_count = self.secondary_barrel_press_count.saturating_add(1);
        }
        if (barrel || secondary || eraser) && now_ms.is_finite() {
            self.last_pen_barrel_time_ms = Some(now_ms);
        }

        if ev.coalesced.is_empty() {
            self.push_sample_from_input(&ev.sample, ev.phase, (barrel, secondary, eraser));
        } else {
            for sub in &ev.coalesced {
                let (sb, ss, se, _) = decode_pen_flags(ev.phase, sub.button, sub.buttons);
                self.push_sample_from_input(sub, ev.phase, (sb, ss, se));
            }
        }

        let contact_queued = self.record_fallback_contact(ev, ev.sample.button, eraser);
        contact_queued
            || hover_queued
            || !prev_active
            || prev_barrel != barrel
            || prev_secondary != secondary
            || prev_eraser != Some(eraser)
    }

    #[cfg(test)]
    pub fn handle_window_release(&mut self, ev: &WebPointerEventInput<'_>) -> bool {
        self.handle_window_release_with_dispatch(ev).needs_repaint
    }

    pub fn handle_window_release_with_dispatch(
        &mut self,
        ev: &WebPointerEventInput<'_>,
    ) -> WebPointerDispatch {
        if ev.pointer_type == "touch" {
            return self.process_touch_pointer_window_release(ev);
        }
        if ev.pointer_type != "pen" {
            return WebPointerDispatch::default();
        }
        WebPointerDispatch {
            needs_repaint: self.handle_pen_window_release(ev),
            stop_propagation: false,
        }
    }

    fn handle_pen_window_release(&mut self, ev: &WebPointerEventInput<'_>) -> bool {
        let pointer_id = ev.pointer_id;
        if ev.phase == WebPointerPhase::Cancel {
            let had_tracked = self.tracked_contact_pointer_id == Some(pointer_id);
            let mut needs_repaint = self.clear_pen_state();
            if had_tracked {
                let pos = self.canvas_local_pos(ev.client_x, ev.client_y);
                push_bounded_contact(
                    &mut self.contact_events,
                    PenContactEvent {
                        kind: PenContactKind::Cancel,
                        pos,
                        modifiers: ev.modifiers,
                    },
                );
                needs_repaint = true;
            }
            return needs_repaint;
        }

        self.pen_down = false;
        self.pen_post_lift = true;
        self.active_pen_touch_id = None;
        self.clear_trailing_hover_moves();
        if ev.sample.time_ms.is_finite() {
            self.last_pen_event_ms = Some(ev.sample.time_ms);
        }
        let had_contact = self.tracked_contact_pointer_id == Some(pointer_id);
        let had_buttons =
            self.barrel_down || self.secondary_barrel_down || self.pen_end_eraser == Some(true);
        if !had_contact && !had_buttons {
            return false;
        }
        let (barrel, secondary, eraser, transition) =
            decode_pen_flags(ev.phase, ev.sample.button, ev.sample.buttons);
        self.barrel_down = barrel;
        self.secondary_barrel_down = secondary;
        self.pen_end_eraser = Some(eraser);
        self.pressure_norm.on_contact_end();
        self.refresh_priority_button(eraser, barrel, secondary, transition);
        if had_contact {
            self.tracked_contact_pointer_id = None;
            let pos = self.canvas_local_pos(ev.client_x, ev.client_y);
            push_bounded_contact(
                &mut self.contact_events,
                PenContactEvent {
                    kind: PenContactKind::Up,
                    pos,
                    modifiers: ev.modifiers,
                },
            );
        }
        push_bounded_sample(
            &mut self.samples,
            PenSample {
                pressure: 0.0,
                eraser,
                barrel,
                barrel_secondary: secondary,
                time_ms: ev.sample.time_ms.is_finite().then_some(ev.sample.time_ms),
                ..Default::default()
            },
        );
        true
    }

    fn refresh_priority_button(
        &mut self,
        eraser: bool,
        barrel: bool,
        secondary: bool,
        transition: Option<(StylusButtonId, bool)>,
    ) {
        if eraser {
            self.priority_button = Some(StylusButtonId::EraserEnd);
            return;
        }
        if let Some((btn, true)) = transition {
            match btn {
                StylusButtonId::SecondaryBarrel if secondary => {
                    self.priority_button = Some(btn);
                    return;
                }
                StylusButtonId::PrimaryBarrel if barrel => {
                    self.priority_button = Some(btn);
                    return;
                }
                _ => {}
            }
        }
        if let Some(prev) = self.priority_button {
            match prev {
                StylusButtonId::PrimaryBarrel if barrel => return,
                StylusButtonId::SecondaryBarrel if secondary => return,
                _ => {}
            }
        }
        self.priority_button = if secondary {
            Some(StylusButtonId::SecondaryBarrel)
        } else if barrel {
            Some(StylusButtonId::PrimaryBarrel)
        } else {
            None
        };
    }

    fn canvas_local_pos(&self, client_x: f64, client_y: f64) -> egui::Pos2 {
        let (left, top) = self.cached_canvas_origin.unwrap_or((0.0, 0.0));
        let x = client_x - left;
        let y = client_y - top;
        let x_f32 = if x.is_finite() { x as f32 } else { 0.0 };
        let y_f32 = if y.is_finite() { y as f32 } else { 0.0 };
        egui::pos2(x_f32, y_f32)
    }

    fn clear_pen_state(&mut self) -> bool {
        let changed = self.pen_active
            || self.pen_down
            || self.pen_hover_left
            || self.pen_post_lift
            || self.active_pen_pointer_id.is_some()
            || self.active_pen_touch_id.is_some()
            || self.barrel_down
            || self.secondary_barrel_down
            || self.pen_end_eraser.is_some();
        self.pen_active = false;
        self.pen_down = false;
        self.pen_hover_left = false;
        self.pen_hover_left_ms = None;
        self.pen_post_lift = false;
        self.active_pen_pointer_id = None;
        self.active_pen_touch_id = None;
        self.last_pen_client_pos = None;
        self.last_pen_event_ms = None;
        self.last_pen_contact_client_pos = None;
        self.last_pen_contact_ms = None;
        self.pen_end_eraser = None;
        self.barrel_down = false;
        self.secondary_barrel_down = false;
        self.priority_button = None;
        self.pressure_norm.on_proximity_exit();
        self.tracked_contact_pointer_id = None;
        self.clear_trailing_hover_moves();
        changed
    }

    fn clear_trailing_hover_moves(&mut self) {
        while matches!(
            self.point_events.last(),
            Some(PlatformStylusPointEvent::HoverMove { .. })
        ) {
            self.point_events.pop();
        }
    }

    fn push_hover_move(&mut self, client_x: f64, client_y: f64) -> bool {
        if !client_x.is_finite() || !client_y.is_finite() {
            return false;
        }
        let pos = self.canvas_local_pos(client_x, client_y);
        let dpr = self.device_pixel_ratio as f32;
        let x_px = pos.x * dpr;
        let y_px = pos.y * dpr;
        if !x_px.is_finite() || !y_px.is_finite() {
            return false;
        }
        let ev = PlatformStylusPointEvent::HoverMove { x_px, y_px };
        if let Some(last @ PlatformStylusPointEvent::HoverMove { .. }) =
            self.point_events.last_mut()
        {
            *last = ev;
            return true;
        }
        if self.point_events.len() >= MAX_QUEUED_POINT_EVENTS {
            self.point_events.remove(0);
        }
        self.point_events.push(ev);
        true
    }

    fn push_hover_exit(&mut self) {
        self.clear_trailing_hover_moves();
        if !matches!(
            self.point_events.last(),
            Some(PlatformStylusPointEvent::HoverExit)
        ) {
            if self.point_events.len() >= MAX_QUEUED_POINT_EVENTS {
                self.point_events.remove(0);
            }
            self.point_events.push(PlatformStylusPointEvent::HoverExit);
        }
    }

    fn expire_stale_pen_hover(
        &mut self,
        now_ms: f64,
        clear_left_hover: bool,
        multi_touch: bool,
    ) -> bool {
        if self.pen_down || self.active_pen_touch_id.is_some() {
            return false;
        }
        if self.pen_hover_left {
            let leave_expired = clear_left_hover
                || self
                    .pen_hover_left_ms
                    .or(self.last_pen_event_ms)
                    .is_none_or(|t| {
                        !now_ms.is_finite()
                            || !t.is_finite()
                            || now_ms < t
                            || (now_ms - t) > PEN_LEAVE_HOVER_GRACE_MS
                    });
            if leave_expired {
                return self.clear_pen_state();
            }
        }
        if self.pen_post_lift {
            let post_lift_expired = multi_touch
                || self.last_pen_event_ms.is_none_or(|t| {
                    !now_ms.is_finite()
                        || !t.is_finite()
                        || now_ms < t
                        || (now_ms - t) > POST_LIFT_PEN_GRACE_MS
                });
            if post_lift_expired {
                return self.clear_pen_state();
            }
            return false;
        }
        let timeout_ms = if multi_touch {
            MULTI_TOUCH_PEN_HOVER_STALE_MS
        } else {
            STALE_PEN_HOVER_TIMEOUT_MS
        };
        let stale = self.last_pen_event_ms.is_none_or(|t| {
            !now_ms.is_finite() || !t.is_finite() || now_ms < t || (now_ms - t) > timeout_ms
        });
        if stale { self.clear_pen_state() } else { false }
    }

    fn touch_matches_active_pen(&self, client_x: f64, client_y: f64, now_ms: f64) -> bool {
        if !self.pen_down && self.pen_hover_left {
            return false;
        }
        let recent_pen_contact = self.last_pen_contact_ms.is_some_and(|t| {
            now_ms.is_finite()
                && t.is_finite()
                && now_ms >= t
                && (now_ms - t) <= PEN_TOUCH_MATCH_WINDOW_MS
        });
        if !self.pen_down && !recent_pen_contact {
            return false;
        }
        if let Some((px, py)) = self.last_pen_contact_client_pos
            && client_x.is_finite()
            && client_y.is_finite()
        {
            let dx = client_x - px;
            let dy = client_y - py;
            if dx.hypot(dy) <= PEN_TOUCH_MATCH_RADIUS_PX {
                return true;
            }
        }
        self.pen_down
            && self.active_pen_touch_id.is_none()
            && self.active_touch_pointer_ids.is_empty()
    }

    fn apply_touch_contact(
        &mut self,
        touch: WebTouchContactInput<'_>,
        phase: WebTouchPhase,
        now_ms: f64,
        multi_touch_active: bool,
    ) -> bool {
        let tid = egui::TouchId::from(touch.identifier).0;
        match phase {
            WebTouchPhase::End | WebTouchPhase::Cancel => {
                let kind = if phase == WebTouchPhase::Cancel {
                    PlatformTouchTransitionKind::Cancel
                } else {
                    PlatformTouchTransitionKind::End
                };
                if self.active_pen_touch_id == Some(tid) {
                    self.active_pen_touch_id = None;
                    self.pen_down = false;
                    if phase == WebTouchPhase::End {
                        self.pen_post_lift = true;
                        if now_ms.is_finite() {
                            self.last_pen_event_ms = Some(now_ms);
                        }
                    }
                    self.push_touch_transition(PlatformTouchTransition {
                        pointer_id: tid,
                        kind,
                        class: PlatformTouchClass::Pen,
                        pos_px: None,
                    });
                    return true;
                }
                self.active_non_pen_touch_ids.retain(|x| *x != tid);
                self.push_touch_transition(PlatformTouchTransition {
                    pointer_id: tid,
                    kind,
                    class: PlatformTouchClass::NonPen,
                    pos_px: None,
                });
                false
            }
            WebTouchPhase::Start => {
                let is_stylus = match touch.touch_type {
                    Some("stylus") => true,
                    Some("direct") => false,
                    _ => {
                        !self.active_non_pen_touch_ids.contains(&tid)
                            && self.touch_matches_active_pen(touch.client_x, touch.client_y, now_ms)
                    }
                };
                if is_stylus {
                    self.active_non_pen_touch_ids.retain(|x| *x != tid);
                    let changed = self.active_pen_touch_id != Some(tid) || !self.pen_active;
                    self.active_pen_touch_id = Some(tid);
                    self.pen_active = true;
                    self.pen_down = true;
                    self.pen_hover_left = false;
                    self.pen_hover_left_ms = None;
                    self.pen_post_lift = false;
                    self.pointer_device_kind = PointerDeviceKind::Pen;
                    if touch.client_x.is_finite() && touch.client_y.is_finite() {
                        let pos = (touch.client_x, touch.client_y);
                        self.last_pen_client_pos = Some(pos);
                        self.last_pen_contact_client_pos = Some(pos);
                    }
                    if now_ms.is_finite() {
                        self.last_pen_event_ms = Some(now_ms);
                        self.last_pen_contact_ms = Some(now_ms);
                    }
                    self.push_touch_transition(PlatformTouchTransition {
                        pointer_id: tid,
                        kind: PlatformTouchTransitionKind::Start,
                        class: PlatformTouchClass::Pen,
                        pos_px: None,
                    });
                    changed
                } else {
                    self.track_non_pen_touch_id(tid);
                    self.push_touch_transition(PlatformTouchTransition {
                        pointer_id: tid,
                        kind: PlatformTouchTransitionKind::Start,
                        class: PlatformTouchClass::NonPen,
                        pos_px: None,
                    });
                    let is_multi = multi_touch_active || self.active_non_pen_touch_ids.len() >= 2;
                    let expired = self.expire_stale_pen_hover(now_ms, true, is_multi);
                    if !self.pen_down && self.active_pen_touch_id.is_none() {
                        self.pointer_device_kind = PointerDeviceKind::Touch;
                    }
                    expired
                }
            }
            WebTouchPhase::Move => {
                let is_stylus = match touch.touch_type {
                    Some("stylus") => true,
                    Some("direct") => false,
                    _ => {
                        !self.active_non_pen_touch_ids.contains(&tid)
                            && self.active_pen_touch_id == Some(tid)
                    }
                };
                if is_stylus {
                    self.active_non_pen_touch_ids.retain(|x| *x != tid);
                    let changed = self.active_pen_touch_id != Some(tid) || !self.pen_active;
                    self.active_pen_touch_id = Some(tid);
                    self.pen_active = true;
                    self.pen_down = true;
                    self.pen_hover_left = false;
                    self.pen_hover_left_ms = None;
                    self.pen_post_lift = false;
                    self.pointer_device_kind = PointerDeviceKind::Pen;
                    if touch.client_x.is_finite() && touch.client_y.is_finite() {
                        let pos = (touch.client_x, touch.client_y);
                        self.last_pen_client_pos = Some(pos);
                        self.last_pen_contact_client_pos = Some(pos);
                    }
                    if now_ms.is_finite() {
                        self.last_pen_event_ms = Some(now_ms);
                        self.last_pen_contact_ms = Some(now_ms);
                    }
                    changed
                } else {
                    self.track_non_pen_touch_id(tid);
                    let is_multi = multi_touch_active || self.active_non_pen_touch_ids.len() >= 2;
                    let expired = self.expire_stale_pen_hover(now_ms, multi_touch_active, is_multi);
                    if !self.pen_down && self.active_pen_touch_id.is_none() {
                        self.pointer_device_kind = PointerDeviceKind::Touch;
                    }
                    expired
                }
            }
        }
    }

    fn track_non_pen_touch_id(&mut self, tid: u64) {
        if !self.active_non_pen_touch_ids.contains(&tid) {
            if self.active_non_pen_touch_ids.len() >= MAX_TRACKED_NON_PEN_TOUCHES {
                self.active_non_pen_touch_ids.remove(0);
            }
            self.active_non_pen_touch_ids.push(tid);
        }
    }

    fn push_touch_transition(&mut self, transition: PlatformTouchTransition) {
        if self.touch_transitions.len() >= MAX_QUEUED_TRANSITIONS {
            self.touch_transitions.remove(0);
        }
        self.touch_transitions.push(transition);
    }

    fn push_synthetic_touch(
        &mut self,
        pointer_id: i32,
        kind: PlatformTouchTransitionKind,
        client_x: f64,
        client_y: f64,
    ) -> bool {
        let pos = self.canvas_local_pos(client_x, client_y);
        let dpr = self.device_pixel_ratio as f32;
        let x_px = pos.x * dpr;
        let y_px = pos.y * dpr;
        if !x_px.is_finite() || !y_px.is_finite() {
            return false;
        }
        self.push_touch_transition(PlatformTouchTransition {
            pointer_id: egui::TouchId::from(pointer_id).0,
            kind,
            class: PlatformTouchClass::SyntheticTouch,
            pos_px: Some([x_px, y_px]),
        });
        true
    }

    fn emit_synthetic_touch_for_pointer(
        &mut self,
        ev: &WebPointerEventInput<'_>,
        was_tracked: bool,
    ) -> bool {
        let kind = match ev.phase {
            WebPointerPhase::Down => Some(PlatformTouchTransitionKind::Start),
            WebPointerPhase::Move if was_tracked => Some(PlatformTouchTransitionKind::Move),
            WebPointerPhase::Up | WebPointerPhase::Cancel | WebPointerPhase::Leave
                if was_tracked =>
            {
                Some(if ev.phase == WebPointerPhase::Up {
                    PlatformTouchTransitionKind::End
                } else {
                    PlatformTouchTransitionKind::Cancel
                })
            }
            _ => None,
        };
        kind.is_some_and(|k| self.push_synthetic_touch(ev.pointer_id, k, ev.client_x, ev.client_y))
    }

    fn process_touch_pointer_event(
        &mut self,
        ev: &WebPointerEventInput<'_>,
        now_ms: f64,
    ) -> WebPointerDispatch {
        let was_multi_session = self.multi_touch_pointer_session;
        let was_tracked = self.active_touch_pointer_ids.contains(&ev.pointer_id);
        if ev.phase == WebPointerPhase::Down
            && ev.is_primary
            && self.active_touch_pointer_ids.is_empty()
            && self.active_non_pen_touch_ids.is_empty()
        {
            self.multi_touch_pointer_session = false;
        }
        track_touch_pointer(&mut self.active_touch_pointer_ids, ev.pointer_id, ev.phase);
        if matches!(ev.phase, WebPointerPhase::Down | WebPointerPhase::Move)
            && (!ev.is_primary
                || self.active_touch_pointer_ids.len() >= 2
                || self.active_non_pen_touch_ids.len() >= 2)
        {
            self.multi_touch_pointer_session = true;
            if now_ms.is_finite() {
                self.last_multi_touch_time_ms = Some(now_ms);
            }
        }
        let mut needs_repaint = if !self.touch_events_supported {
            self.emit_synthetic_touch_for_pointer(ev, was_tracked)
        } else {
            false
        };
        let multi_touch =
            self.active_touch_pointer_ids.len() >= 2 || self.active_non_pen_touch_ids.len() >= 2;
        let clear_left_hover = ev.phase == WebPointerPhase::Down || multi_touch;
        if matches!(
            ev.phase,
            WebPointerPhase::Enter | WebPointerPhase::Down | WebPointerPhase::Move
        ) {
            needs_repaint |= self.expire_stale_pen_hover(now_ms, clear_left_hover, multi_touch);
        }
        if !self.pen_down && self.active_pen_touch_id.is_none() {
            self.pointer_device_kind = PointerDeviceKind::Touch;
        }
        let stop_propagation = match ev.phase {
            WebPointerPhase::Down => {
                !ev.is_primary || was_multi_session || self.multi_touch_pointer_session
            }
            WebPointerPhase::Up | WebPointerPhase::Cancel => {
                !ev.is_primary
                    || was_multi_session
                    || self.multi_touch_pointer_session
                    || !self.active_touch_pointer_ids.is_empty()
            }
            WebPointerPhase::Enter | WebPointerPhase::Move | WebPointerPhase::Leave => false,
        };
        if matches!(ev.phase, WebPointerPhase::Up | WebPointerPhase::Cancel) {
            if was_multi_session && now_ms.is_finite() {
                self.last_multi_touch_time_ms = Some(now_ms);
            }
            if self.active_touch_pointer_ids.is_empty() && self.active_non_pen_touch_ids.is_empty()
            {
                self.multi_touch_pointer_session = false;
            }
        }
        WebPointerDispatch {
            needs_repaint,
            stop_propagation,
        }
    }

    fn process_touch_pointer_window_release(
        &mut self,
        ev: &WebPointerEventInput<'_>,
    ) -> WebPointerDispatch {
        let now_ms = ev.sample.time_ms;
        let was_multi_session = self.multi_touch_pointer_session;
        let was_tracked = self.active_touch_pointer_ids.contains(&ev.pointer_id);
        let needs_repaint = if !self.touch_events_supported {
            self.emit_synthetic_touch_for_pointer(ev, was_tracked)
        } else {
            false
        };
        track_touch_pointer(&mut self.active_touch_pointer_ids, ev.pointer_id, ev.phase);
        let stop_propagation = if self.touch_events_supported {
            !ev.is_primary
                || was_multi_session
                || self.multi_touch_pointer_session
                || !self.active_touch_pointer_ids.is_empty()
        } else {
            !ev.is_primary
        };
        if was_multi_session && now_ms.is_finite() {
            self.last_multi_touch_time_ms = Some(now_ms);
        }
        if self.active_touch_pointer_ids.is_empty() && self.active_non_pen_touch_ids.is_empty() {
            self.multi_touch_pointer_session = false;
        }
        WebPointerDispatch {
            needs_repaint,
            stop_propagation,
        }
    }

    fn handle_non_pen_pointer(
        &mut self,
        ev: &WebPointerEventInput<'_>,
        now_ms: f64,
    ) -> WebPointerDispatch {
        if ev.pointer_type == "mouse" {
            self.active_touch_pointer_ids.clear();
            self.multi_touch_pointer_session = false;
            self.pointer_device_kind = PointerDeviceKind::Mouse;
            return WebPointerDispatch {
                needs_repaint: self.clear_pen_state(),
                stop_propagation: false,
            };
        }
        if ev.pointer_type == "touch" {
            return self.process_touch_pointer_event(ev, now_ms);
        }
        WebPointerDispatch::default()
    }

    fn push_sample_from_input(
        &mut self,
        input: &WebPointerSampleInput,
        phase: WebPointerPhase,
        flags: (bool, bool, bool),
    ) {
        let (barrel, secondary, eraser) = flags;
        let in_contact = is_pen_contact_event(phase, input.button, input.buttons, input.pressure);
        let pressure = if in_contact {
            let clean = input.pressure.is_finite().then_some(input.pressure);
            self.pressure_norm
                .normalize_contact(clean, phase == WebPointerPhase::Down)
        } else {
            0.0
        };
        let sample = PenSample {
            pressure,
            tilt_x: input.tilt_x,
            tilt_y: input.tilt_y,
            rotation: input.twist,
            eraser,
            barrel,
            barrel_secondary: secondary,
            time_ms: input.time_ms.is_finite().then_some(input.time_ms),
        };
        push_bounded_sample(&mut self.samples, sample);
    }

    fn record_fallback_contact(
        &mut self,
        ev: &WebPointerEventInput<'_>,
        button: i16,
        eraser: bool,
    ) -> bool {
        let pointer_id = ev.pointer_id;
        let is_special_contact = matches!(button, 1..=5) || eraser;
        match ev.phase {
            WebPointerPhase::Down if is_special_contact => {
                self.tracked_contact_pointer_id = Some(pointer_id);
                let pos = self.canvas_local_pos(ev.client_x, ev.client_y);
                push_bounded_contact(
                    &mut self.contact_events,
                    PenContactEvent {
                        kind: PenContactKind::Down,
                        pos,
                        modifiers: ev.modifiers,
                    },
                );
                true
            }
            WebPointerPhase::Move if self.tracked_contact_pointer_id == Some(pointer_id) => {
                let pos = self.canvas_local_pos(ev.client_x, ev.client_y);
                push_bounded_contact(
                    &mut self.contact_events,
                    PenContactEvent {
                        kind: PenContactKind::Move,
                        pos,
                        modifiers: ev.modifiers,
                    },
                );
                true
            }
            WebPointerPhase::Up if self.tracked_contact_pointer_id == Some(pointer_id) => {
                self.tracked_contact_pointer_id = None;
                let pos = self.canvas_local_pos(ev.client_x, ev.client_y);
                push_bounded_contact(
                    &mut self.contact_events,
                    PenContactEvent {
                        kind: PenContactKind::Up,
                        pos,
                        modifiers: ev.modifiers,
                    },
                );
                true
            }
            _ => false,
        }
    }
}

fn track_touch_pointer(ids: &mut Vec<i32>, pointer_id: i32, phase: WebPointerPhase) {
    match phase {
        WebPointerPhase::Down | WebPointerPhase::Move => {
            if !ids.contains(&pointer_id) {
                if ids.len() >= MAX_TRACKED_TOUCH_POINTERS {
                    ids.remove(0);
                }
                ids.push(pointer_id);
            }
        }
        WebPointerPhase::Up | WebPointerPhase::Cancel | WebPointerPhase::Leave => {
            ids.retain(|id| *id != pointer_id);
        }
        WebPointerPhase::Enter => {}
    }
}

fn decode_pen_flags(
    phase: WebPointerPhase,
    button: i16,
    buttons: u16,
) -> (bool, bool, bool, Option<(StylusButtonId, bool)>) {
    let is_down = phase == WebPointerPhase::Down;
    let is_release = matches!(
        phase,
        WebPointerPhase::Up | WebPointerPhase::Cancel | WebPointerPhase::Leave
    );
    let transition = if is_down {
        match button {
            2 => Some((StylusButtonId::PrimaryBarrel, true)),
            1 | 3 | 4 => Some((StylusButtonId::SecondaryBarrel, true)),
            5 => Some((StylusButtonId::EraserEnd, true)),
            _ => None,
        }
    } else if is_release {
        match button {
            2 => Some((StylusButtonId::PrimaryBarrel, false)),
            1 | 3 | 4 => Some((StylusButtonId::SecondaryBarrel, false)),
            5 => Some((StylusButtonId::EraserEnd, false)),
            _ => None,
        }
    } else {
        None
    };

    const SECONDARY_MASK: u16 = 4 | 8 | 16;
    let sec_bit = (buttons & SECONDARY_MASK) != 0;
    let pri_bit = (buttons & 2) != 0;
    let era_bit = (buttons & 32) != 0;

    let explicit_secondary =
        (sec_bit || (is_down && matches!(button, 1 | 3 | 4))) && !(is_release && !sec_bit);
    let explicit_primary = is_down && button == 2 && !explicit_secondary;
    let compat_primary = (pri_bit || (is_down && button == 2)) && !(is_release && !pri_bit);
    let explicit_eraser = (era_bit || (is_down && button == 5)) && !(is_release && !era_bit);

    let resolved = ButtonSignal {
        explicit_primary,
        explicit_secondary,
        explicit_eraser,
        compat_primary,
        compat_secondary: false,
        transition,
    }
    .resolve();
    (
        resolved.primary,
        resolved.secondary,
        resolved.eraser,
        resolved.transition,
    )
}

fn is_pen_contact_event(phase: WebPointerPhase, button: i16, buttons: u16, pressure: f32) -> bool {
    match phase {
        WebPointerPhase::Down => {
            (buttons & 1) != 0
                || (buttons & 32) != 0
                || button == 0
                || button == 5
                || (pressure.is_finite() && pressure > 0.0)
        }
        WebPointerPhase::Move => (buttons & 1) != 0 || (buttons & 32) != 0,
        WebPointerPhase::Enter
        | WebPointerPhase::Up
        | WebPointerPhase::Cancel
        | WebPointerPhase::Leave => false,
    }
}

fn push_bounded_sample(samples: &mut Vec<PenSample>, sample: PenSample) {
    if samples.len() >= MAX_QUEUED_SAMPLES {
        samples.remove(0);
    }
    samples.push(sample.sanitized());
}

fn push_bounded_contact(contacts: &mut Vec<PenContactEvent>, event: PenContactEvent) {
    if contacts.len() >= MAX_QUEUED_CONTACTS {
        contacts.remove(0);
    }
    contacts.push(event);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn pen_pointer(
        phase: WebPointerPhase,
        client_x: f64,
        client_y: f64,
        button: i16,
        buttons: u16,
        pressure: f32,
        time_ms: f64,
    ) -> WebPointerEventInput<'static> {
        WebPointerEventInput {
            pointer_type: "pen",
            pointer_id: 7,
            is_primary: true,
            phase,
            client_x,
            client_y,
            inside_canvas: true,
            modifiers: egui::Modifiers::NONE,
            sample: WebPointerSampleInput {
                button,
                buttons,
                pressure,
                tilt_x: 0.0,
                tilt_y: 0.0,
                twist: 0.0,
                time_ms,
            },
            coalesced: Vec::new(),
        }
    }

    #[test]
    fn hovering_pen_never_hijacks_incoming_finger_touch() {
        let mut core = WebStylusCore::default();
        // Stylus hovers near (200, 200) with stray driver pressure 0.01 and no contact buttons.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Move,
            200.0,
            200.0,
            -1,
            0,
            0.01,
            100.0,
        ));
        assert!(core.pen_in_proximity());
        assert!(!core.pen_in_contact());
        assert_eq!(core.drain_samples()[0].pressure, 0.0);

        // Finger touches exact hover position without touchType ("Chrome/Android").
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 3,
                touch_type: None,
                client_x: 202.0,
                client_y: 202.0,
            }],
            1,
            WebTouchPhase::Start,
            105.0,
        );
        assert_eq!(core.pen_pointer_id(), None);
        assert!(!core.pen_in_contact());
        assert_eq!(
            core.drain_touch_transitions(),
            vec![PlatformTouchTransition {
                pointer_id: 3,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::NonPen,
                pos_px: None,
            }]
        );
    }

    #[test]
    fn moving_finger_crossing_active_pen_position_never_hijacks() {
        let mut core = WebStylusCore::default();
        // Finger starts far away from pen.
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 10,
                touch_type: None,
                client_x: 50.0,
                client_y: 50.0,
            }],
            1,
            WebTouchPhase::Start,
            100.0,
        );
        let _ = core.drain_touch_transitions();

        // Pen touches down at (300, 300).
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            300.0,
            300.0,
            0,
            1,
            0.5,
            110.0,
        ));
        assert!(core.pen_in_contact());

        // Finger moves right over (300, 300) without touchType -> stays NonPen!
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 10,
                touch_type: None,
                client_x: 300.0,
                client_y: 300.0,
            }],
            2,
            WebTouchPhase::Move,
            115.0,
        );
        assert_eq!(core.pen_pointer_id(), None);

        // Stylus touch with touchType == "stylus" acquires active_pen_touch_id.
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 11,
                touch_type: Some("stylus"),
                client_x: 300.0,
                client_y: 300.0,
            }],
            2,
            WebTouchPhase::Start,
            116.0,
        );
        assert_eq!(core.pen_pointer_id(), Some(egui::TouchId::from(11_i32).0));
        assert_eq!(
            core.drain_touch_transitions(),
            vec![PlatformTouchTransition {
                pointer_id: egui::TouchId::from(11_i32).0,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::Pen,
                pos_px: None,
            }]
        );
    }

    #[test]
    fn pointer_up_clears_touch_id_and_window_cancel_emits_contact_cancel() {
        let mut core = WebStylusCore::default();
        core.set_canvas_origin(10.0, 20.0);

        // Inverted eraser contact (button == 5, buttons == 32) queues fallback Down contact.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            110.0,
            220.0,
            5,
            32,
            0.4,
            200.0,
        ));
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 1,
                touch_type: Some("stylus"),
                client_x: 110.0,
                client_y: 220.0,
            }],
            1,
            WebTouchPhase::Start,
            201.0,
        );
        assert!(core.pen_in_contact());
        assert_eq!(core.drain_contact_events().len(), 1);

        // PointerUp clears pen_down AND active_pen_touch_id even if touchend was lost.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Up,
            112.0,
            224.0,
            5,
            0,
            0.0,
            210.0,
        ));
        assert!(!core.pen_in_contact());
        assert_eq!(core.pen_pointer_id(), None);
        let _ = core.drain_contact_events();

        // Start a fresh eraser contact and cancel it via window pointercancel.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            150.0,
            260.0,
            5,
            32,
            0.5,
            300.0,
        ));
        let _ = core.drain_contact_events();
        assert!(core.handle_window_release(&pen_pointer(
            WebPointerPhase::Cancel,
            155.0,
            265.0,
            5,
            0,
            0.0,
            310.0,
        )));
        assert!(!core.pen_in_contact());
        assert!(!core.pen_in_proximity());
        assert_eq!(
            core.drain_contact_events(),
            vec![PenContactEvent {
                kind: PenContactKind::Cancel,
                pos: egui::pos2(145.0, 245.0),
                modifiers: egui::Modifiers::NONE,
            }]
        );
    }

    #[test]
    fn non_contact_barrel_pointer_down_and_hover_leave_grace_behave_cleanly() {
        let mut core = WebStylusCore::default();
        // Hovering barrel press (`button == 2`, `buttons == 2`, `pressure == 0.0`) must not set pen_in_contact.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            100.0,
            100.0,
            2,
            2,
            0.0,
            50.0,
        ));
        assert!(core.pen_in_proximity());
        assert!(!core.pen_in_contact());
        assert!(core.barrel_down());
        assert_eq!(core.drain_samples()[0].pressure, 0.0);

        // Hover leave inside canvas sets pen_hover_left, which immediately expires on incoming finger touch.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Up,
            100.0,
            100.0,
            2,
            0,
            0.0,
            60.0,
        ));
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Leave,
            100.0,
            100.0,
            -1,
            0,
            0.0,
            70.0,
        ));
        assert!(core.pen_in_proximity());

        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 9,
                touch_type: Some("direct"),
                client_x: 100.0,
                client_y: 100.0,
            }],
            1,
            WebTouchPhase::Start,
            80.0,
        );
        assert!(!core.pen_in_proximity());
        assert_eq!(core.pointer_device_kind(), PointerDeviceKind::Touch);
    }

    fn touch_pointer(
        pointer_id: i32,
        is_primary: bool,
        phase: WebPointerPhase,
        client_x: f64,
        client_y: f64,
        time_ms: f64,
    ) -> WebPointerEventInput<'static> {
        WebPointerEventInput {
            pointer_type: "touch",
            pointer_id,
            is_primary,
            phase,
            client_x,
            client_y,
            inside_canvas: true,
            modifiers: egui::Modifiers::NONE,
            sample: WebPointerSampleInput {
                button: if phase == WebPointerPhase::Move {
                    -1
                } else {
                    0
                },
                buttons: if matches!(phase, WebPointerPhase::Up | WebPointerPhase::Cancel) {
                    0
                } else {
                    1
                },
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                twist: 0.0,
                time_ms,
            },
            coalesced: Vec::new(),
        }
    }

    #[test]
    fn post_lift_pen_proximity_expires_quickly_on_single_and_immediately_on_multitouch() {
        let mut core = WebStylusCore::default();
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            200.0,
            200.0,
            0,
            1,
            0.5,
            100.0,
        ));
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Up,
            200.0,
            200.0,
            0,
            0,
            0.0,
            110.0,
        ));
        assert!(core.pen_in_proximity());
        assert!(!core.pen_in_contact());

        // Single finger at +40ms keeps brief post-lift palm protection.
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 1,
                touch_type: Some("direct"),
                client_x: 320.0,
                client_y: 300.0,
            }],
            1,
            WebTouchPhase::Start,
            150.0,
        );
        assert!(core.pen_in_proximity());

        // Second finger arriving immediately expires post-lift proximity.
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 2,
                touch_type: Some("direct"),
                client_x: 380.0,
                client_y: 300.0,
            }],
            2,
            WebTouchPhase::Start,
            155.0,
        );
        assert!(!core.pen_in_proximity());

        // Single finger beyond 150ms post-lift window also expires proximity.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            200.0,
            200.0,
            0,
            1,
            0.5,
            300.0,
        ));
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Up,
            200.0,
            200.0,
            0,
            0,
            0.0,
            310.0,
        ));
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 3,
                touch_type: Some("direct"),
                client_x: 320.0,
                client_y: 300.0,
            }],
            1,
            WebTouchPhase::Start,
            470.0,
        );
        assert!(!core.pen_in_proximity());
    }

    #[test]
    fn stale_hover_without_leave_uses_shorter_timeout_for_multitouch() {
        let mut core = WebStylusCore::default();
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Move,
            150.0,
            150.0,
            -1,
            0,
            0.0,
            100.0,
        ));
        assert!(core.pen_in_proximity());

        // Single-finger idle keeps 1500ms hover timeout (still active at +300ms).
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 1,
                touch_type: Some("direct"),
                client_x: 400.0,
                client_y: 300.0,
            }],
            1,
            WebTouchPhase::Start,
            400.0,
        );
        assert!(core.pen_in_proximity());

        // Two-finger tap at +100ms stays protected against accidental active hover palm.
        let mut core2 = WebStylusCore::default();
        core2.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Move,
            150.0,
            150.0,
            -1,
            0,
            0.0,
            100.0,
        ));
        core2.handle_touch_batch(
            &[
                WebTouchContactInput {
                    identifier: 1,
                    touch_type: Some("direct"),
                    client_x: 400.0,
                    client_y: 300.0,
                },
                WebTouchContactInput {
                    identifier: 2,
                    touch_type: Some("direct"),
                    client_x: 460.0,
                    client_y: 300.0,
                },
            ],
            2,
            WebTouchPhase::Start,
            200.0,
        );
        assert!(core2.pen_in_proximity());

        // After 180ms without hover events, two-finger touch expires stale hover cleanly.
        core2.handle_touch_batch(
            &[
                WebTouchContactInput {
                    identifier: 1,
                    touch_type: Some("direct"),
                    client_x: 400.0,
                    client_y: 300.0,
                },
                WebTouchContactInput {
                    identifier: 2,
                    touch_type: Some("direct"),
                    client_x: 460.0,
                    client_y: 300.0,
                },
            ],
            2,
            WebTouchPhase::Move,
            290.0,
        );
        assert!(!core2.pen_in_proximity());
    }

    #[test]
    fn multitouch_pointer_propagation_and_contextmenu_suppression_behave_accurately() {
        let mut core = WebStylusCore::default();

        // Single primary finger click does not suppress propagation (preserves user activation).
        let d1 = core.handle_pointer_event_with_dispatch(&touch_pointer(
            10,
            true,
            WebPointerPhase::Down,
            100.0,
            100.0,
            100.0,
        ));
        assert!(!d1.stop_propagation);
        let u1 = core.handle_window_release_with_dispatch(&touch_pointer(
            10,
            true,
            WebPointerPhase::Up,
            100.0,
            100.0,
            140.0,
        ));
        assert!(!u1.stop_propagation);
        assert!(!core.should_suppress_contextmenu(150.0));

        // Two-finger session: Finger 2 (is_primary=false) and BOTH releases stop propagation
        // even if Finger 2 lifts before Finger 1!
        let f1_down = core.handle_pointer_event_with_dispatch(&touch_pointer(
            20,
            true,
            WebPointerPhase::Down,
            200.0,
            200.0,
            500.0,
        ));
        assert!(!f1_down.stop_propagation);
        let f2_down = core.handle_pointer_event_with_dispatch(&touch_pointer(
            21,
            false,
            WebPointerPhase::Down,
            260.0,
            200.0,
            510.0,
        ));
        assert!(f2_down.stop_propagation);
        assert!(core.should_suppress_contextmenu(520.0));

        // Finger 2 lifts first.
        let f2_up = core.handle_window_release_with_dispatch(&touch_pointer(
            21,
            false,
            WebPointerPhase::Up,
            260.0,
            200.0,
            540.0,
        ));
        assert!(f2_up.stop_propagation);
        // Finger 1 (is_primary=true) lifts second: MUST still stop propagation!
        let f1_up = core.handle_window_release_with_dispatch(&touch_pointer(
            20,
            true,
            WebPointerPhase::Up,
            200.0,
            200.0,
            550.0,
        ));
        assert!(f1_up.stop_propagation);

        // Context menu stays suppressed within 750ms grace and clears afterwards.
        assert!(core.should_suppress_contextmenu(900.0));
        assert!(!core.should_suppress_contextmenu(1350.0));

        // Next single-finger click works cleanly again with stop_propagation=false.
        let next_down = core.handle_pointer_event_with_dispatch(&touch_pointer(
            30,
            true,
            WebPointerPhase::Down,
            120.0,
            120.0,
            1400.0,
        ));
        assert!(!next_down.stop_propagation);
        let next_up = core.handle_window_release_with_dispatch(&touch_pointer(
            30,
            true,
            WebPointerPhase::Up,
            120.0,
            120.0,
            1430.0,
        ));
        assert!(!next_up.stop_propagation);
    }

    #[test]
    fn pointer_only_touch_fallback_emits_scaled_synthetic_touches_and_yields_to_native() {
        let mut core = WebStylusCore::new(false);
        assert!(!core.touch_events_supported());
        core.set_canvas_origin(10.0, 20.0);
        core.set_device_pixel_ratio(2.0);

        let d1 = core.handle_pointer_event_with_dispatch(&touch_pointer(
            5,
            true,
            WebPointerPhase::Down,
            110.0,
            120.0,
            100.0,
        ));
        assert!(d1.needs_repaint);
        let m1 = core.handle_pointer_event_with_dispatch(&touch_pointer(
            5,
            true,
            WebPointerPhase::Move,
            115.0,
            125.0,
            110.0,
        ));
        assert!(m1.needs_repaint);
        // Window release emits End once; subsequent canvas capture release does not duplicate.
        let win_up = core.handle_window_release_with_dispatch(&touch_pointer(
            5,
            true,
            WebPointerPhase::Up,
            115.0,
            125.0,
            120.0,
        ));
        assert!(win_up.needs_repaint);
        let canvas_up = core.handle_pointer_event_with_dispatch(&touch_pointer(
            5,
            true,
            WebPointerPhase::Up,
            115.0,
            125.0,
            120.0,
        ));
        assert!(!canvas_up.needs_repaint);

        let transitions = core.drain_touch_transitions();
        assert_eq!(
            transitions,
            vec![
                PlatformTouchTransition {
                    pointer_id: egui::TouchId::from(5_i32).0,
                    kind: PlatformTouchTransitionKind::Start,
                    class: PlatformTouchClass::SyntheticTouch,
                    pos_px: Some([200.0, 200.0]),
                },
                PlatformTouchTransition {
                    pointer_id: egui::TouchId::from(5_i32).0,
                    kind: PlatformTouchTransitionKind::Move,
                    class: PlatformTouchClass::SyntheticTouch,
                    pos_px: Some([210.0, 210.0]),
                },
                PlatformTouchTransition {
                    pointer_id: egui::TouchId::from(5_i32).0,
                    kind: PlatformTouchTransitionKind::End,
                    class: PlatformTouchClass::SyntheticTouch,
                    pos_px: Some([210.0, 210.0]),
                },
            ]
        );

        // If native TouchEvent later arrives, queued SyntheticTouch transitions are discarded
        // and touch_events_supported switches to true.
        core.handle_pointer_event_with_dispatch(&touch_pointer(
            6,
            true,
            WebPointerPhase::Down,
            110.0,
            120.0,
            200.0,
        ));
        core.handle_touch_batch(
            &[WebTouchContactInput {
                identifier: 6,
                touch_type: Some("direct"),
                client_x: 110.0,
                client_y: 120.0,
            }],
            1,
            WebTouchPhase::Start,
            201.0,
        );
        assert!(core.touch_events_supported());
        let drained = core.drain_touch_transitions();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].class, PlatformTouchClass::NonPen);
    }

    #[test]
    fn hover_pointer_moves_queue_point_events_and_poll_expiry_clears_proximity() {
        let mut core = WebStylusCore::default();
        core.set_canvas_origin(10.0, 20.0);
        core.set_device_pixel_ratio(2.0);

        // Lift pen cleanly, then send consecutive hover pointermoves (coalesced).
        assert!(core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            60.0,
            80.0,
            0,
            1,
            0.5,
            100.0,
        )));
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Up,
            60.0,
            80.0,
            0,
            0,
            0.0,
            110.0,
        ));
        assert!(core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Move,
            70.0,
            90.0,
            -1,
            0,
            0.0,
            120.0,
        )));
        assert!(core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Move,
            85.0,
            95.0,
            -1,
            0,
            0.0,
            125.0,
        )));
        assert_eq!(
            core.drain_point_events(),
            vec![PlatformStylusPointEvent::HoverMove {
                x_px: 150.0,
                y_px: 150.0,
            }]
        );

        // New Down clears trailing queued HoverMove before the contact starts.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Move,
            90.0,
            100.0,
            -1,
            0,
            0.0,
            130.0,
        ));
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            90.0,
            100.0,
            0,
            1,
            0.4,
            135.0,
        ));
        assert!(core.drain_point_events().is_empty());

        // Off-canvas Leave clears proximity and queues HoverExit.
        let mut off_canvas_leave =
            pen_pointer(WebPointerPhase::Leave, -10.0, 100.0, -1, 0, 0.0, 140.0);
        off_canvas_leave.inside_canvas = false;
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Up,
            90.0,
            100.0,
            0,
            0,
            0.0,
            138.0,
        ));
        assert!(core.handle_pointer_event(&off_canvas_leave));
        assert!(!core.pen_in_proximity());
        assert_eq!(
            core.drain_point_events(),
            vec![PlatformStylusPointEvent::HoverExit]
        );

        // Post-lift grace expires via poll check after POST_LIFT_PEN_GRACE_MS.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Down,
            90.0,
            100.0,
            0,
            1,
            0.4,
            200.0,
        ));
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Up,
            90.0,
            100.0,
            0,
            0,
            0.0,
            210.0,
        ));
        assert!(core.pen_in_proximity());
        assert!(!core.expire_stale_hover_elapsed(POST_LIFT_PEN_GRACE_MS));
        assert!(core.pen_in_proximity());
        assert!(core.expire_stale_hover_elapsed(POST_LIFT_PEN_GRACE_MS + 1.0));
        assert!(!core.pen_in_proximity());

        // Inside-canvas pointerleave expires via poll check after PEN_LEAVE_HOVER_GRACE_MS.
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Move,
            110.0,
            120.0,
            -1,
            0,
            0.0,
            300.0,
        ));
        core.handle_pointer_event(&pen_pointer(
            WebPointerPhase::Leave,
            110.0,
            120.0,
            -1,
            0,
            0.0,
            310.0,
        ));
        assert!(core.pen_in_proximity());
        assert!(!core.expire_stale_hover_at(310.0 + PEN_LEAVE_HOVER_GRACE_MS));
        assert!(core.pen_in_proximity());
        assert!(core.expire_stale_hover_at(310.0 + PEN_LEAVE_HOVER_GRACE_MS + 1.0));
        assert!(!core.pen_in_proximity());
    }

    #[test]
    fn synthetic_touch_fallback_propagates_primary_window_release_after_multitouch() {
        let mut core = WebStylusCore::new(false);
        assert!(!core.touch_events_supported());

        core.handle_pointer_event_with_dispatch(&touch_pointer(
            10,
            true,
            WebPointerPhase::Down,
            100.0,
            200.0,
            10.0,
        ));
        core.handle_pointer_event_with_dispatch(&touch_pointer(
            11,
            false,
            WebPointerPhase::Down,
            160.0,
            200.0,
            15.0,
        ));
        core.handle_pointer_event_with_dispatch(&touch_pointer(
            12,
            false,
            WebPointerPhase::Down,
            220.0,
            210.0,
            20.0,
        ));

        let primary_release = core.handle_window_release_with_dispatch(&touch_pointer(
            10,
            true,
            WebPointerPhase::Up,
            100.0,
            200.0,
            50.0,
        ));
        assert!(primary_release.needs_repaint);
        assert!(!primary_release.stop_propagation);

        let secondary_release = core.handle_window_release_with_dispatch(&touch_pointer(
            11,
            false,
            WebPointerPhase::Up,
            160.0,
            200.0,
            55.0,
        ));
        assert!(secondary_release.needs_repaint);
        assert!(secondary_release.stop_propagation);

        let third_release = core.handle_window_release_with_dispatch(&touch_pointer(
            12,
            false,
            WebPointerPhase::Up,
            220.0,
            210.0,
            60.0,
        ));
        assert!(third_release.needs_repaint);
        assert!(third_release.stop_propagation);
    }

    #[test]
    fn web_secondary_barrel_xbuttons_and_zero_pressure_contingency_avoid_collisions() {
        let mut core = WebStylusCore::new(true);
        let make_pen = |phase, button, buttons, pressure, time_ms| WebPointerEventInput {
            pointer_type: "pen",
            pointer_id: 7,
            is_primary: true,
            phase,
            client_x: 120.0,
            client_y: 80.0,
            inside_canvas: true,
            modifiers: egui::Modifiers::NONE,
            sample: WebPointerSampleInput {
                button,
                buttons,
                pressure,
                tilt_x: 0.0,
                tilt_y: 0.0,
                twist: 0.0,
                time_ms,
            },
            coalesced: Vec::new(),
        };

        // Browser emits X1/X2 button (button=3, buttons=8) with mirrored right-button bit (2).
        core.handle_pointer_event(&make_pen(WebPointerPhase::Move, 3, 2 | 8, 0.0, 100.0));
        assert!(!core.barrel_down());
        assert!(core.secondary_barrel_down());
        assert_eq!(
            core.priority_button(),
            Some(StylusButtonId::SecondaryBarrel)
        );
        assert_eq!(core.take_barrel_press_count(), 0);
        assert_eq!(core.take_secondary_barrel_press_count(), 1);

        // Persistent 0.0 contact pressure promotes cleanly to contingency fallback (1.0) without blocking.
        core.handle_pointer_event(&make_pen(WebPointerPhase::Down, 0, 1, 0.0, 110.0));
        core.handle_pointer_event(&make_pen(WebPointerPhase::Move, -1, 1, 0.0, 120.0));
        core.handle_pointer_event(&make_pen(WebPointerPhase::Move, -1, 1, 0.0, 130.0));
        assert!(core.take_had_contact_in_frame());
        let samples = core.drain_samples();
        let last = samples.last().copied().unwrap();
        assert_eq!(
            last.pressure,
            papercraft_tablet::input::FALLBACK_CONTINGENCY_PRESSURE
        );
    }
}

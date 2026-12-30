//! Pure layout, hit-testing, camera clamping, and boundary clipping helpers for
//! Infinite Flow continuous-scroll mode.

use std::ops::Range;

use egui::{Pos2, Rect, pos2};
use papercraft_doc::{Document, GeometricShape, StrokeSample};
use papercraft_geom::{Affine2, Point};

/// Vertical spacing in page points between stacked pages in Infinite Flow mode.
pub(crate) const PAGE_STACK_GAP_PT: f64 = 36.0;

/// Returns viewport margins `(pad_x, pad_y)` reserved around the stacked document in Infinite Flow.
#[must_use]
pub(crate) fn viewport_padding(avail: Rect) -> (f64, f64) {
    let w = if avail.width().is_finite() {
        avail.width()
    } else {
        0.0
    };
    let h = if avail.height().is_finite() {
        avail.height()
    } else {
        0.0
    };
    let pad_x = f64::from((w * 0.04).clamp(8.0, 32.0));
    let pad_y = f64::from((h * 0.04).clamp(12.0, 28.0));
    (pad_x, pad_y)
}

/// Resting camera pan limits (in active-page `pan` coordinates) for an Infinite Flow stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StackPanBounds {
    pub(crate) x_min: f64,
    pub(crate) x_max: f64,
    pub(crate) y_min: f64,
    pub(crate) y_max: f64,
}

impl StackPanBounds {
    #[inline]
    pub(crate) fn x_scrollable(&self) -> bool {
        self.x_max - self.x_min > 0.5
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn y_scrollable(&self) -> bool {
        self.y_max - self.y_min > 0.5
    }

    #[must_use]
    pub(crate) fn clamp(&self, pan: [f64; 2]) -> [f64; 2] {
        let mid_x = (self.x_min + self.x_max) * 0.5;
        let mid_y = (self.y_min + self.y_max) * 0.5;
        let x = if pan[0].is_finite() {
            pan[0].clamp(self.x_min, self.x_max)
        } else {
            mid_x
        };
        let y = if pan[1].is_finite() {
            pan[1].clamp(self.y_min, self.y_max)
        } else {
            mid_y
        };
        [x, y]
    }

    /// Returns signed displacement outside `[min, max]` per axis (`0.0` when inside resting bounds).
    #[must_use]
    pub(crate) fn overscroll(&self, pan: [f64; 2]) -> [f64; 2] {
        let ox = if !pan[0].is_finite() {
            0.0
        } else if pan[0] < self.x_min {
            pan[0] - self.x_min
        } else if pan[0] > self.x_max {
            pan[0] - self.x_max
        } else {
            0.0
        };
        let oy = if !pan[1].is_finite() {
            0.0
        } else if pan[1] < self.y_min {
            pan[1] - self.y_min
        } else if pan[1] > self.y_max {
            pan[1] - self.y_max
        } else {
            0.0
        };
        [ox, oy]
    }
}

/// Returns the maximum rubber-band overscroll distance `[max_x, max_y]` in logical pixels.
#[must_use]
pub(crate) fn max_rubber_band_overscroll(avail: Rect) -> [f64; 2] {
    let w = if avail.width().is_finite() {
        avail.width()
    } else {
        0.0
    };
    let h = if avail.height().is_finite() {
        avail.height()
    } else {
        0.0
    };
    [
        f64::from((w * 0.12).clamp(36.0, 96.0)),
        f64::from((h * 0.16).clamp(48.0, 128.0)),
    ]
}

fn drag_axis_with_rubber_band(pos: f64, delta: f64, lo: f64, hi: f64, max_over: f64) -> f64 {
    let safe_max = if max_over.is_finite() && max_over > 1.0 {
        max_over
    } else {
        64.0
    };
    let safe_pos = if pos.is_finite() {
        pos
    } else {
        (lo + hi) * 0.5
    };
    let safe_delta = if delta.is_finite() { delta } else { 0.0 };
    let over = if safe_pos < lo {
        safe_pos - lo
    } else if safe_pos > hi {
        safe_pos - hi
    } else {
        0.0
    };
    let next = if over == 0.0 && (safe_pos + safe_delta) > hi {
        let in_bounds = (hi - safe_pos).max(0.0);
        let excess = safe_delta - in_bounds;
        hi + excess * 0.55
    } else if over == 0.0 && (safe_pos + safe_delta) < lo {
        let in_bounds = (lo - safe_pos).min(0.0);
        let excess = safe_delta - in_bounds;
        lo + excess * 0.55
    } else if (over < 0.0 && safe_delta < 0.0) || (over > 0.0 && safe_delta > 0.0) {
        let ratio = (over.abs() / safe_max).clamp(0.0, 1.0);
        let resist = (0.55 * (1.0 - ratio).powi(2)).max(0.06);
        safe_pos + safe_delta * resist
    } else {
        safe_pos + safe_delta
    };
    next.clamp(lo - safe_max, hi + safe_max)
}

/// Applies a touch drag delta with horizontal locking at fit-width and quadratic edge damping.
#[must_use]
pub(crate) fn apply_rubber_band_drag(
    pan: [f64; 2],
    delta: [f64; 2],
    bounds: StackPanBounds,
    max_over: [f64; 2],
) -> [f64; 2] {
    let next_x = if bounds.x_scrollable() {
        drag_axis_with_rubber_band(pan[0], delta[0], bounds.x_min, bounds.x_max, max_over[0])
    } else {
        bounds.x_min
    };
    let next_y =
        drag_axis_with_rubber_band(pan[1], delta[1], bounds.y_min, bounds.y_max, max_over[1]);
    [next_x, next_y]
}

const TOUCH_SAMPLE_CAP: usize = 8;
const TOUCH_VELOCITY_WINDOW_S: f64 = 0.095;
const TOUCH_LIFT_PAUSE_S: f64 = 0.075;
const TOUCH_MIN_FLING_SPEED: f64 = 55.0;
const TOUCH_MAX_FLING_SPEED: f64 = 6_800.0;
const TOUCH_MIN_DT_S: f64 = 0.016;
const WHEEL_MAX_ACCUM_PX: f64 = 12_000.0;
const WHEEL_GLIDE_RATE: f64 = 14.0;
const KINETIC_DECEL_RATE: f64 = 2.6;
const SPRING_OMEGA: f64 = 14.0;
const BOUNDS_SETTLE_RATE: f64 = 18.0;
const BOUNDS_SETTLE_SNAP_PX: f64 = 0.25;

fn settle_axis_toward(cur: f64, target: f64, alpha: f64) -> (f64, bool) {
    if !cur.is_finite() {
        return (target, false);
    }
    let diff = target - cur;
    if diff.abs() <= BOUNDS_SETTLE_SNAP_PX {
        return (target, false);
    }
    if alpha <= 0.0 {
        return (cur, true);
    }
    let next = cur + diff * alpha;
    if (target - next).abs() <= BOUNDS_SETTLE_SNAP_PX {
        (target, false)
    } else {
        (next, true)
    }
}

/// Smoothly eases `pan` back inside `bounds` without overshoot or sudden jumps.
/// Returns `true` while motion remains active and another repaint is needed.
pub(crate) fn settle_pan_to_bounds(pan: &mut [f64; 2], bounds: StackPanBounds, dt: f32) -> bool {
    let dt_s = if dt.is_finite() && dt > 0.0 {
        f64::from(dt).min(0.05)
    } else {
        0.0
    };
    let alpha = if dt_s > 0.0 {
        1.0 - (-BOUNDS_SETTLE_RATE * dt_s).exp()
    } else {
        0.0
    };
    let target = bounds.clamp(*pan);
    let (nx, ax) = settle_axis_toward(pan[0], target[0], alpha);
    let (ny, ay) = settle_axis_toward(pan[1], target[1], alpha);
    pan[0] = nx;
    pan[1] = ny;
    ax || ay
}

#[inline]
fn rect_changed(a: Rect, b: Rect) -> bool {
    (a.left() - b.left()).abs() > 1e-4
        || (a.right() - b.right()).abs() > 1e-4
        || (a.top() - b.top()).abs() > 1e-4
        || (a.bottom() - b.bottom()).abs() > 1e-4
}

#[inline]
fn camera_changed(prev: (f32, [f64; 2]), zoom: f32, pan: [f64; 2]) -> bool {
    let (prev_zoom, prev_pan) = prev;
    !zoom.is_finite()
        || !pan[0].is_finite()
        || !pan[1].is_finite()
        || !prev_zoom.is_finite()
        || !prev_pan[0].is_finite()
        || !prev_pan[1].is_finite()
        || (prev_zoom - zoom).abs() > 1e-4
        || (prev_pan[0] - pan[0]).abs() > 1e-3
        || (prev_pan[1] - pan[1]).abs() > 1e-3
}

#[inline]
fn viewport_pushed_out_of_bounds(prev_over: [f64; 2], cur_over: [f64; 2]) -> bool {
    let x_pushed =
        cur_over[0].abs() > BOUNDS_SETTLE_SNAP_PX && cur_over[0].abs() > prev_over[0].abs() + 1e-4;
    let y_pushed =
        cur_over[1].abs() > BOUNDS_SETTLE_SNAP_PX && cur_over[1].abs() > prev_over[1].abs() + 1e-4;
    x_pushed || y_pushed
}

/// Page-switch-invariant momentum, smooth wheel glide, and rubber-band spring state for
/// Infinite Flow continuous document scrolling.
#[derive(Clone, Debug)]
pub(crate) struct FlowScrollPhysics {
    velocity: [f64; 2],
    wheel_remaining: [f64; 2],
    spring_back_active: bool,
    viewport_settle_active: bool,
    last_avail: Option<Rect>,
    last_settled_camera: Option<(f32, [f64; 2])>,
    samples: [(f64, f64, f64); TOUCH_SAMPLE_CAP],
    sample_len: usize,
    sample_head: usize,
    gesture_start_s: Option<f64>,
    pub(crate) last_pinch_zoom_s: f64,
    pub(crate) prev_multi_touch_pan_engaged: bool,
    pub(crate) last_context_key: Option<(usize, papercraft_doc::CanvasPageMode)>,
    pub(crate) last_tracked_page: Option<usize>,
}

impl Default for FlowScrollPhysics {
    fn default() -> Self {
        Self {
            velocity: [0.0, 0.0],
            wheel_remaining: [0.0, 0.0],
            spring_back_active: false,
            viewport_settle_active: false,
            last_avail: None,
            last_settled_camera: None,
            samples: [(0.0, 0.0, 0.0); TOUCH_SAMPLE_CAP],
            sample_len: 0,
            sample_head: 0,
            gesture_start_s: None,
            last_pinch_zoom_s: -10.0,
            prev_multi_touch_pan_engaged: false,
            last_context_key: None,
            last_tracked_page: None,
        }
    }
}

impl FlowScrollPhysics {
    pub(crate) const WHEEL_LINE_PX: f64 = 48.0;

    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.spring_back_active
            || self.velocity[0].hypot(self.velocity[1]) > 0.5
            || self.wheel_remaining[0].hypot(self.wheel_remaining[1]) > 0.05
    }

    pub(crate) fn reset_motion(&mut self) {
        self.velocity = [0.0, 0.0];
        self.wheel_remaining = [0.0, 0.0];
        self.spring_back_active = false;
        self.viewport_settle_active = false;
    }

    #[inline]
    pub(crate) fn clear_viewport_settle(&mut self) {
        self.viewport_settle_active = false;
    }

    /// Records the latest observed viewport and camera state without arming a viewport settle.
    pub(crate) fn sync_viewport_observation(&mut self, avail: Rect, zoom: f32, pan: [f64; 2]) {
        if avail.is_finite() && avail.is_positive() {
            self.last_avail = Some(avail);
        }
        self.last_settled_camera = Some((zoom, pan));
    }

    /// Shifts the observed camera pan after an in-place Infinite Flow page switch so the
    /// coordinate rebasing is not treated as an external pan edit.
    pub(crate) fn shift_observed_pan(&mut self, dx: f64, dy: f64) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        if let Some((_, pan)) = self.last_settled_camera.as_mut() {
            pan[0] += dx;
            pan[1] += dy;
        }
    }

    /// Updates viewport-change tracking for Infinite Flow and returns whether a viewport-triggered
    /// bounds settle is currently pending.
    ///
    /// A settle is armed only when `avail` shifts resting bounds further away from `pan`
    /// (for example when a sidebar toggles or the window resizes), and is disarmed if the
    /// camera was repositioned externally or once `settle_pan_to_bounds` converges.
    pub(crate) fn update_viewport_settle(
        &mut self,
        layout: &StackedPageLayout,
        avail: Rect,
        zoom: f32,
        pan: [f64; 2],
    ) -> bool {
        if !(avail.is_finite() && avail.is_positive()) {
            self.viewport_settle_active = false;
            return false;
        }
        if self
            .last_settled_camera
            .is_some_and(|prev| camera_changed(prev, zoom, pan))
        {
            self.viewport_settle_active = false;
        }
        if let Some(prev_avail) = self.last_avail
            && prev_avail.is_finite()
            && prev_avail.is_positive()
            && rect_changed(prev_avail, avail)
        {
            let prev_over = layout.rest_pan_bounds(prev_avail, zoom).overscroll(pan);
            let cur_over = layout.rest_pan_bounds(avail, zoom).overscroll(pan);
            if viewport_pushed_out_of_bounds(prev_over, cur_over) {
                self.viewport_settle_active = true;
            }
        }
        self.viewport_settle_active
    }

    pub(crate) fn clear_samples(&mut self) {
        self.sample_len = 0;
        self.sample_head = 0;
        self.gesture_start_s = None;
    }

    pub(crate) fn begin_touch_gesture(&mut self, now_s: f64) {
        self.reset_motion();
        self.clear_samples();
        self.gesture_start_s = now_s.is_finite().then_some(now_s);
    }

    pub(crate) fn record_touch_delta(&mut self, now_s: f64, dx: f64, dy: f64) {
        if !(now_s.is_finite() && dx.is_finite() && dy.is_finite()) {
            return;
        }
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        self.samples[self.sample_head] = (now_s, dx, dy);
        self.sample_head = (self.sample_head + 1) % TOUCH_SAMPLE_CAP;
        self.sample_len = (self.sample_len + 1).min(TOUCH_SAMPLE_CAP);
    }

    fn compute_release_velocity(&self, now_s: f64, bounds: StackPanBounds) -> [f64; 2] {
        if !now_s.is_finite() || self.sample_len == 0 {
            return [0.0, 0.0];
        }
        let start = (self.sample_head + TOUCH_SAMPLE_CAP - self.sample_len) % TOUCH_SAMPLE_CAP;
        let last = self.samples[(start + self.sample_len - 1) % TOUCH_SAMPLE_CAP];
        if !last.0.is_finite() || now_s - last.0 > TOUCH_LIFT_PAUSE_S {
            return [0.0, 0.0];
        }

        let mut first_in_window: Option<usize> = None;
        let mut sum_dx = 0.0_f64;
        let mut sum_dy = 0.0_f64;
        for k in 0..self.sample_len {
            let s = self.samples[(start + k) % TOUCH_SAMPLE_CAP];
            if s.0.is_finite() && now_s - s.0 <= TOUCH_VELOCITY_WINDOW_S {
                if first_in_window.is_none() {
                    first_in_window = Some(k);
                }
                sum_dx += s.1;
                sum_dy += s.2;
            }
        }
        let Some(first_k) = first_in_window else {
            return [0.0, 0.0];
        };
        let first_t = self.samples[(start + first_k) % TOUCH_SAMPLE_CAP].0;
        let anchor_t = if first_k > 0 {
            self.samples[(start + first_k - 1) % TOUCH_SAMPLE_CAP].0
        } else {
            self.gesture_start_s
                .filter(|&t| t.is_finite() && t <= first_t)
                .unwrap_or(first_t - TOUCH_MIN_DT_S)
        };
        let dt = (last.0 - anchor_t).max(TOUCH_MIN_DT_S);
        let mut vx = if bounds.x_scrollable() {
            sum_dx / dt
        } else {
            0.0
        };
        let mut vy = sum_dy / dt;
        let speed = vx.hypot(vy);
        if !speed.is_finite() || speed < TOUCH_MIN_FLING_SPEED {
            return [0.0, 0.0];
        }
        if speed > TOUCH_MAX_FLING_SPEED {
            let scale = TOUCH_MAX_FLING_SPEED / speed;
            vx *= scale;
            vy *= scale;
        }
        [vx, vy]
    }

    pub(crate) fn finish_touch_gesture(
        &mut self,
        now_s: f64,
        pan: [f64; 2],
        bounds: StackPanBounds,
        suppress_fling: bool,
    ) {
        let mut vel = if suppress_fling {
            [0.0, 0.0]
        } else {
            self.compute_release_velocity(now_s, bounds)
        };
        let over = bounds.overscroll(pan);
        let over_x = over[0].abs() > 0.25;
        let over_y = over[1].abs() > 0.25;
        if over_x || over_y {
            self.spring_back_active = true;
            if over_x && vel[0] * over[0] > 0.0 {
                vel[0] *= 0.25;
            }
            if over_y && vel[1] * over[1] > 0.0 {
                vel[1] *= 0.25;
            }
        } else {
            self.spring_back_active = false;
        }
        if !bounds.x_scrollable() && !over_x {
            vel[0] = 0.0;
        }
        self.velocity = vel;
        self.wheel_remaining = [0.0, 0.0];
        self.clear_samples();
    }

    pub(crate) fn add_wheel_delta(&mut self, dx: f64, dy: f64, bounds: StackPanBounds) {
        self.velocity = [0.0, 0.0];
        self.spring_back_active = false;
        let clean = [
            if bounds.x_scrollable() && dx.is_finite() {
                dx
            } else {
                0.0
            },
            if dy.is_finite() { dy } else { 0.0 },
        ];
        if !bounds.x_scrollable() {
            self.wheel_remaining[0] = 0.0;
        }
        for (ax, &d) in clean.iter().enumerate() {
            if d == 0.0 {
                continue;
            }
            if d * self.wheel_remaining[ax] < 0.0 {
                self.wheel_remaining[ax] = 0.0;
            }
            self.wheel_remaining[ax] =
                (self.wheel_remaining[ax] + d).clamp(-WHEEL_MAX_ACCUM_PX, WHEEL_MAX_ACCUM_PX);
        }
    }

    /// Advances smooth wheel glide, kinetic inertia, and critically-damped edge spring-back.
    /// Returns `true` while motion remains active and another repaint is needed.
    pub(crate) fn step(
        &mut self,
        pan: &mut [f64; 2],
        bounds: StackPanBounds,
        max_over: [f64; 2],
        dt: f32,
    ) -> bool {
        let dt_s = if dt.is_finite() && dt > 0.0 {
            f64::from(dt).min(0.05)
        } else {
            0.0
        };
        if dt_s <= 0.0 {
            return self.is_active();
        }

        let wheel_factor = 1.0 - (-WHEEL_GLIDE_RATE * dt_s).exp();
        for (ax, pan_ax) in pan.iter_mut().enumerate() {
            let rem = self.wheel_remaining[ax];
            if rem == 0.0 {
                continue;
            }
            let (lo, hi) = if ax == 0 {
                (bounds.x_min, bounds.x_max)
            } else {
                (bounds.y_min, bounds.y_max)
            };
            if ax == 0 && !bounds.x_scrollable() {
                self.wheel_remaining[0] = 0.0;
                continue;
            }
            let cur = if pan_ax.is_finite() {
                *pan_ax
            } else {
                (lo + hi) * 0.5
            };
            let move_d = if rem.abs() < 0.35 {
                rem
            } else {
                rem * wheel_factor
            };
            self.wheel_remaining[ax] = if (rem - move_d).abs() < 0.35 {
                0.0
            } else {
                rem - move_d
            };
            let next = cur + move_d;
            let clamped = next.clamp(lo, hi);
            if (clamped - next).abs() > 1e-6 {
                self.wheel_remaining[ax] = 0.0;
            }
            *pan_ax = clamped;
        }

        for ax in 0..2 {
            let (lo, hi) = if ax == 0 {
                (bounds.x_min, bounds.x_max)
            } else {
                (bounds.y_min, bounds.y_max)
            };
            let scrollable = hi - lo > 0.5;
            let max_o = if max_over[ax].is_finite() && max_over[ax] > 1.0 {
                max_over[ax]
            } else {
                64.0
            };
            let cur = if pan[ax].is_finite() {
                pan[ax]
            } else {
                (lo + hi) * 0.5
            };
            let v = if self.velocity[ax].is_finite() {
                self.velocity[ax]
            } else {
                0.0
            };

            if ax == 0 && !scrollable {
                if self.spring_back_active
                    || v != 0.0
                    || !cur.is_finite()
                    || (lo - cur).abs() > BOUNDS_SETTLE_SNAP_PX
                {
                    let alpha = 1.0 - (-BOUNDS_SETTLE_RATE * dt_s).exp();
                    let (next_x, _) = settle_axis_toward(cur, lo, alpha);
                    pan[0] = next_x;
                    self.velocity[0] = 0.0;
                }
                continue;
            }

            let over = if cur < lo {
                cur - lo
            } else if cur > hi {
                cur - hi
            } else {
                0.0
            };
            if over.abs() > 0.01 {
                let e = (-SPRING_OMEGA * dt_s).exp();
                let c1 = over;
                let c2 = v + SPRING_OMEGA * over;
                let next_over = ((c1 + c2 * dt_s) * e).clamp(-max_o, max_o);
                let next_v = (c2 - SPRING_OMEGA * (c1 + c2 * dt_s)) * e;
                let target = cur.clamp(lo, hi);
                if next_over.abs() < 0.25 && next_v.abs() < 8.0 {
                    pan[ax] = target;
                    self.velocity[ax] = 0.0;
                } else {
                    pan[ax] = target + next_over;
                    self.velocity[ax] = next_v;
                }
            } else if v.abs() > 0.0 {
                let decay = (-KINETIC_DECEL_RATE * dt_s).exp();
                let dp = v * (1.0 - decay) / KINETIC_DECEL_RATE;
                let next_pos = cur + dp;
                let mut next_v = v * decay;
                if next_pos < lo || next_pos > hi {
                    pan[ax] = next_pos.clamp(lo - max_o * 0.5, hi + max_o * 0.5);
                    self.spring_back_active = true;
                    next_v *= 0.35;
                } else {
                    pan[ax] = next_pos;
                }
                if next_v.abs() < 8.0 {
                    next_v = 0.0;
                }
                self.velocity[ax] = next_v;
            }
        }

        let over_after = bounds.overscroll(*pan);
        self.spring_back_active = over_after[0].abs() >= 0.25 || over_after[1].abs() >= 0.25;
        self.is_active()
    }
}

/// Single page positioned along the shared vertical center spine of a notebook stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StackedPageSlot {
    pub(crate) index: usize,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) stack_x: f64,
    pub(crate) stack_y: f64,
}

impl StackedPageSlot {
    #[inline]
    pub(crate) fn stack_bottom(&self) -> f64 {
        self.stack_y + self.height
    }

    #[inline]
    pub(crate) fn center_y(&self) -> f64 {
        self.stack_y + self.height * 0.5
    }
}

/// Precomputed vertical stack geometry for all pages in a document.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StackedPageLayout {
    pub(crate) active_index: usize,
    pub(crate) total_height: f64,
    pub(crate) max_width: f64,
    pub(crate) slots: Vec<StackedPageSlot>,
}

impl StackedPageLayout {
    #[must_use]
    pub(crate) fn from_doc(doc: &Document) -> Self {
        let count = doc.page_count().max(1);
        let active_index = doc.active_page_index().min(count - 1);
        let mut slots = Vec::with_capacity(count);
        let mut y = 0.0_f64;
        let mut max_width = 64.0_f64;

        for idx in 0..count {
            let (raw_w, raw_h) = doc.page_dimensions(idx).unwrap_or((doc.width, doc.height));
            let width = f64::from(raw_w.clamp(64, 8192));
            let height = f64::from(raw_h.clamp(64, 8192));
            let stack_x = -0.5 * width;
            slots.push(StackedPageSlot {
                index: idx,
                width,
                height,
                stack_x,
                stack_y: y,
            });
            max_width = max_width.max(width);
            y += height;
            if idx + 1 < count {
                y += PAGE_STACK_GAP_PT;
            }
        }

        Self {
            active_index,
            total_height: y.max(64.0),
            max_width,
            slots,
        }
    }

    #[inline]
    fn active_slot(&self) -> StackedPageSlot {
        self.slots
            .get(self.active_index)
            .copied()
            .unwrap_or(StackedPageSlot {
                index: 0,
                width: 1200.0,
                height: 1600.0,
                stack_x: -600.0,
                stack_y: 0.0,
            })
    }

    #[must_use]
    pub(crate) fn page_affine(
        &self,
        page_idx: usize,
        active_zoom: f32,
        active_pan: [f64; 2],
    ) -> Affine2 {
        let scale = f64::from(sanitize_zoom(active_zoom));
        let active = self.active_slot();
        let Some(slot) = self.slots.get(page_idx).copied() else {
            return Affine2::new(scale, active_pan[0], active_pan[1]);
        };
        let dx = slot.stack_x - active.stack_x;
        let dy = slot.stack_y - active.stack_y;
        Affine2::new(
            scale,
            active_pan[0] + dx * scale,
            active_pan[1] + dy * scale,
        )
    }

    #[must_use]
    pub(crate) fn page_screen_rect(
        &self,
        page_idx: usize,
        active_zoom: f32,
        active_pan: [f64; 2],
    ) -> Rect {
        let Some(slot) = self.slots.get(page_idx).copied() else {
            return Rect::NOTHING;
        };
        let xf = self.page_affine(page_idx, active_zoom, active_pan);
        let tl = xf.to_screen(Point::ZERO);
        let br = xf.to_screen(Point::new(slot.width, slot.height));
        Rect::from_min_max(
            pos2(tl.x as f32, tl.y as f32),
            pos2(br.x as f32, br.y as f32),
        )
    }

    /// Computes the camera `pan` for `to_idx` that preserves every visible page at the
    /// exact same screen coordinates it had while `from_idx` was active.
    #[must_use]
    pub(crate) fn pan_for_page_switch(
        &self,
        from_idx: usize,
        to_idx: usize,
        zoom: f32,
        pan: [f64; 2],
    ) -> [f64; 2] {
        let (Some(from), Some(to)) = (self.slots.get(from_idx), self.slots.get(to_idx)) else {
            return pan;
        };
        let scale = f64::from(sanitize_zoom(zoom));
        [
            pan[0] + (to.stack_x - from.stack_x) * scale,
            pan[1] + (to.stack_y - from.stack_y) * scale,
        ]
    }

    #[inline]
    fn screen_y_to_stack_y(&self, screen_y: f64, zoom: f32, pan: [f64; 2]) -> f64 {
        let scale = f64::from(sanitize_zoom(zoom));
        self.active_slot().stack_y + (screen_y - pan[1]) / scale
    }

    /// Returns the half-open page index range intersecting `avail` expanded vertically by `margin_px`.
    #[must_use]
    pub(crate) fn visible_page_range(
        &self,
        avail: Rect,
        zoom: f32,
        pan: [f64; 2],
        margin_px: f32,
    ) -> Range<usize> {
        if self.slots.is_empty() || !avail.is_positive() {
            return 0..0;
        }
        let m = if margin_px.is_finite() {
            f64::from(margin_px.max(0.0))
        } else {
            0.0
        };
        let stack_top = self.screen_y_to_stack_y(f64::from(avail.top()) - m, zoom, pan);
        let stack_bot = self.screen_y_to_stack_y(f64::from(avail.bottom()) + m, zoom, pan);
        if !stack_top.is_finite() || !stack_bot.is_finite() {
            return 0..0;
        }

        let start = self
            .slots
            .partition_point(|slot| slot.stack_bottom() < stack_top);
        let end = self.slots.partition_point(|slot| slot.stack_y <= stack_bot);
        start..end.max(start)
    }

    /// Returns the page index whose rectangle contains `screen_pos`, if any.
    #[must_use]
    pub(crate) fn hit_page_at_screen_pos(
        &self,
        screen_pos: Pos2,
        zoom: f32,
        pan: [f64; 2],
    ) -> Option<usize> {
        if !screen_pos.x.is_finite() || !screen_pos.y.is_finite() || self.slots.is_empty() {
            return None;
        }
        let stack_y = self.screen_y_to_stack_y(f64::from(screen_pos.y), zoom, pan);
        if !stack_y.is_finite() {
            return None;
        }
        let idx = self
            .slots
            .partition_point(|slot| slot.stack_bottom() < stack_y);
        let slot = self.slots.get(idx)?;
        if stack_y < slot.stack_y || stack_y > slot.stack_bottom() {
            return None;
        }
        let rect = self.page_screen_rect(idx, zoom, pan);
        rect.contains(screen_pos).then_some(idx)
    }

    /// Returns the page covering the viewport's vertical center, or the nearest page across a gap.
    #[must_use]
    pub(crate) fn dominant_page_for_viewport(
        &self,
        avail: Rect,
        zoom: f32,
        pan: [f64; 2],
    ) -> usize {
        if self.slots.is_empty() {
            return 0;
        }
        if !avail.is_positive() {
            return self.active_index.min(self.slots.len() - 1);
        }
        let mid_y = self.screen_y_to_stack_y(f64::from(avail.center().y), zoom, pan);
        if !mid_y.is_finite() {
            return self.active_index.min(self.slots.len() - 1);
        }
        let idx = self
            .slots
            .partition_point(|slot| slot.stack_bottom() < mid_y);
        if idx >= self.slots.len() {
            return self.slots.len() - 1;
        }
        let curr = self.slots[idx];
        if mid_y >= curr.stack_y || idx == 0 {
            return curr.index;
        }
        let prev = self.slots[idx - 1];
        if (mid_y - prev.center_y()).abs() <= (curr.center_y() - mid_y).abs() {
            prev.index
        } else {
            curr.index
        }
    }

    /// Returns the resting PDF-style camera pan limits for the stacked document inside `avail`.
    #[must_use]
    pub(crate) fn rest_pan_bounds(&self, avail: Rect, zoom: f32) -> StackPanBounds {
        if self.slots.is_empty() || !avail.is_positive() {
            return StackPanBounds {
                x_min: 0.0,
                x_max: 0.0,
                y_min: 0.0,
                y_max: 0.0,
            };
        }
        let scale = f64::from(sanitize_zoom(zoom));
        let active = self.active_slot();
        let (pad_x, pad_y) = viewport_padding(avail);

        let stack_h_px = self.total_height * scale;
        let max_origin_y = f64::from(avail.top()) + pad_y;
        let min_origin_y = f64::from(avail.bottom()) - pad_y - stack_h_px;
        let (y_lo, y_hi) = if min_origin_y <= max_origin_y {
            (min_origin_y, max_origin_y)
        } else {
            let center_y = f64::from(avail.center().y) - stack_h_px * 0.5;
            (center_y, center_y)
        };

        let half_max_w_px = self.max_width * 0.5 * scale;
        let max_spine_x = f64::from(avail.left()) + pad_x + half_max_w_px;
        let min_spine_x = f64::from(avail.right()) - pad_x - half_max_w_px;
        let (x_lo, x_hi) = if min_spine_x <= max_spine_x {
            (min_spine_x, max_spine_x)
        } else {
            let center_x = f64::from(avail.center().x);
            (center_x, center_x)
        };

        StackPanBounds {
            x_min: x_lo + active.stack_x * scale,
            x_max: x_hi + active.stack_x * scale,
            y_min: y_lo + active.stack_y * scale,
            y_max: y_hi + active.stack_y * scale,
        }
    }

    /// Clamps `pan` to the resting PDF-style document boundaries inside `avail`.
    #[must_use]
    pub(crate) fn clamp_pan_to_stack(&self, avail: Rect, zoom: f32, pan: [f64; 2]) -> [f64; 2] {
        if self.slots.is_empty() || !avail.is_positive() {
            return pan;
        }
        self.rest_pan_bounds(avail, zoom).clamp(pan)
    }
}

#[inline]
fn sanitize_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() && zoom > 0.01 {
        zoom
    } else {
        1.0
    }
}

#[inline]
fn page_dims_f64(width: u32, height: u32) -> (f64, f64) {
    (f64::from(width.max(1)), f64::from(height.max(1)))
}

#[inline]
pub(crate) fn point_inside_page(pt: Point, width: u32, height: u32) -> bool {
    let (w, h) = page_dims_f64(width, height);
    pt.is_finite() && pt.x >= 0.0 && pt.y >= 0.0 && pt.x <= w && pt.y <= h
}

#[inline]
pub(crate) fn clamp_point_to_page(pt: Point, width: u32, height: u32) -> Point {
    let (w, h) = page_dims_f64(width, height);
    let x = if pt.x.is_finite() {
        pt.x.clamp(0.0, w)
    } else {
        0.0
    };
    let y = if pt.y.is_finite() {
        pt.y.clamp(0.0, h)
    } else {
        0.0
    };
    Point::new(x, y)
}

/// Computes where the directed segment `inside -> outside` exits `[0..width, 0..height]`.
#[must_use]
pub(crate) fn clip_segment_exit_to_page(
    inside: Point,
    outside: Point,
    width: u32,
    height: u32,
) -> Point {
    let (w, h) = page_dims_f64(width, height);
    let a = clamp_point_to_page(inside, width, height);
    if !outside.is_finite() {
        return a;
    }
    let dx = outside.x - a.x;
    let dy = outside.y - a.y;
    let mut t_exit = 1.0_f64;

    if dx > 1e-12 {
        t_exit = t_exit.min((w - a.x) / dx);
    } else if dx < -1e-12 {
        t_exit = t_exit.min((0.0 - a.x) / dx);
    }
    if dy > 1e-12 {
        t_exit = t_exit.min((h - a.y) / dy);
    } else if dy < -1e-12 {
        t_exit = t_exit.min((0.0 - a.y) / dy);
    }

    let t = if t_exit.is_finite() {
        t_exit.clamp(0.0, 1.0)
    } else {
        0.0
    };
    clamp_point_to_page(Point::new(a.x + dx * t, a.y + dy * t), width, height)
}

/// Clamps a drag translation so `start_bounds` stays inside `[0..width, 0..height]` when it fits,
/// or cannot be dragged further outside any side it already overhangs.
#[must_use]
pub(crate) fn clamp_translation_to_page(
    start_bounds: [f64; 4],
    raw_delta: [f64; 2],
    width: u32,
    height: u32,
) -> [f64; 2] {
    let (w, h) = page_dims_f64(width, height);
    let [bx, by, bw, bh] = start_bounds;
    if !(bx.is_finite() && by.is_finite() && bw.is_finite() && bh.is_finite()) {
        return [0.0, 0.0];
    }
    let raw_dx = if raw_delta[0].is_finite() {
        raw_delta[0]
    } else {
        0.0
    };
    let raw_dy = if raw_delta[1].is_finite() {
        raw_delta[1]
    } else {
        0.0
    };
    let dx = clamp_axis_translation(bx, bw.max(0.0), raw_dx, w);
    let dy = clamp_axis_translation(by, bh.max(0.0), raw_dy, h);
    [dx, dy]
}

fn clamp_axis_translation(start: f64, extent: f64, delta: f64, limit: f64) -> f64 {
    if extent <= limit {
        let min_d = -start;
        let max_d = limit - (start + extent);
        delta.clamp(min_d, max_d)
    } else {
        let start_over_lo = (-start).max(0.0);
        let start_over_hi = ((start + extent) - limit).max(0.0);
        let min_d = if start_over_lo > 0.0 {
            -start_over_hi
        } else {
            limit - (start + extent)
        };
        let max_d = if start_over_hi > 0.0 {
            start_over_lo
        } else {
            -start
        };
        if min_d <= max_d {
            delta.clamp(min_d, max_d)
        } else {
            delta.clamp(max_d, min_d)
        }
    }
}

/// Clamps shape endpoints and polygon vertices into `[0..width, 0..height]`.
#[allow(dead_code)]
pub(crate) fn clamp_shape_to_page(shape: &mut GeometricShape, width: u32, height: u32) {
    let p1 = clamp_point_to_page(Point::new(shape.x1, shape.y1), width, height);
    let p2 = clamp_point_to_page(Point::new(shape.x2, shape.y2), width, height);
    shape.x1 = p1.x;
    shape.y1 = p1.y;
    shape.x2 = p2.x;
    shape.y2 = p2.y;
    for pt in &mut shape.points {
        *pt = clamp_point_to_page(*pt, width, height);
    }
}

/// Clamps stroke samples into `[0..width, 0..height]`.
#[allow(dead_code)]
pub(crate) fn clamp_stroke_samples_to_page(samples: &mut [StrokeSample], width: u32, height: u32) {
    for sample in samples {
        let clamped = clamp_point_to_page(sample.point(), width, height);
        sample.x = clamped.x;
        sample.y = clamped.y;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn mixed_size_stack_centers_pages_and_switches_active_page_without_jump() {
        let mut doc = Document::new(800, 1000);
        doc.add_page(None, None).expect("add page 2");
        doc.add_page(None, None).expect("add page 3");
        assert!(doc.select_page(0));
        doc.pages[1].width = 1200;
        doc.pages[1].height = 600;
        doc.pages[2].width = 600;
        doc.pages[2].height = 900;

        let layout = StackedPageLayout::from_doc(&doc);
        assert_eq!(layout.slots.len(), 3);
        assert_eq!(layout.max_width, 1200.0);
        assert_eq!(layout.slots[0].stack_x, -400.0);
        assert_eq!(layout.slots[1].stack_x, -600.0);
        assert_eq!(layout.slots[2].stack_x, -300.0);
        assert_eq!(layout.slots[0].stack_y, 0.0);
        assert_eq!(layout.slots[1].stack_y, 1000.0 + PAGE_STACK_GAP_PT);
        assert_eq!(
            layout.slots[2].stack_y,
            1000.0 + PAGE_STACK_GAP_PT + 600.0 + PAGE_STACK_GAP_PT
        );

        let zoom = 0.5_f32;
        let pan0 = [300.0, 120.0];
        let rects_before: Vec<Rect> = (0..3)
            .map(|i| layout.page_screen_rect(i, zoom, pan0))
            .collect();

        let pan1 = layout.pan_for_page_switch(0, 1, zoom, pan0);
        let mut layout1 = layout.clone();
        layout1.active_index = 1;
        for (i, before) in rects_before.iter().enumerate() {
            let after = layout1.page_screen_rect(i, zoom, pan1);
            assert!((before.left() - after.left()).abs() < 1e-4);
            assert!((before.top() - after.top()).abs() < 1e-4);
            assert!((before.width() - after.width()).abs() < 1e-4);
            assert!((before.height() - after.height()).abs() < 1e-4);
        }
    }

    #[test]
    fn visible_range_hit_test_and_dominant_page_use_exact_stack_bounds() {
        let mut doc = Document::new(800, 1000);
        for _ in 0..49 {
            doc.add_page(None, None).expect("add page");
        }
        assert!(doc.select_page(0));
        let layout = StackedPageLayout::from_doc(&doc);
        let avail = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 800.0));
        let zoom = 1.0_f32;
        let pan = [100.0, 20.0];

        let vis = layout.visible_page_range(avail, zoom, pan, 0.0);
        assert_eq!(vis, 0..1);
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(500.0, 100.0), zoom, pan),
            Some(0)
        );
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(50.0, 100.0), zoom, pan),
            None
        );
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(500.0, 1030.0), zoom, pan),
            None
        );
        assert_eq!(
            layout.hit_page_at_screen_pos(pos2(500.0, 1060.0), zoom, pan),
            Some(1)
        );

        let pan_page5 = [100.0, -(5.0 * (1000.0 + PAGE_STACK_GAP_PT)) + 20.0];
        let vis5 = layout.visible_page_range(avail, zoom, pan_page5, 0.0);
        assert_eq!(vis5, 5..6);
        assert_eq!(layout.dominant_page_for_viewport(avail, zoom, pan_page5), 5);
    }

    #[test]
    fn pan_clamp_keeps_stack_reachable_without_drifting_away() {
        let mut doc = Document::new(800, 1000);
        doc.add_page(None, None).expect("add page");
        assert!(doc.select_page(0));
        let layout = StackedPageLayout::from_doc(&doc);
        let avail = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 800.0));
        let far_up = layout.clamp_pan_to_stack(avail, 1.0, [100.0, -50_000.0]);
        assert!(far_up[1] > -5000.0);
        let far_down = layout.clamp_pan_to_stack(avail, 1.0, [100.0, 50_000.0]);
        assert!(far_down[1] <= 401.0);
    }

    #[test]
    fn clip_segment_exit_hits_exact_page_border() {
        let right =
            clip_segment_exit_to_page(Point::new(700.0, 100.0), Point::new(900.0, 200.0), 800, 600);
        assert!((right.x - 800.0).abs() < 1e-6);
        assert!((right.y - 150.0).abs() < 1e-6);

        let top =
            clip_segment_exit_to_page(Point::new(100.0, 50.0), Point::new(200.0, -50.0), 800, 600);
        assert!((top.x - 150.0).abs() < 1e-6);
        assert!((top.y - 0.0).abs() < 1e-6);

        let nan_safe = clip_segment_exit_to_page(
            Point::new(100.0, 50.0),
            Point::new(f64::NAN, f64::INFINITY),
            800,
            600,
        );
        assert_eq!(nan_safe, Point::new(100.0, 50.0));
    }

    #[test]
    fn clamp_translation_keeps_fitting_selection_inside_page() {
        let clamped =
            clamp_translation_to_page([100.0, 100.0, 200.0, 150.0], [900.0, -300.0], 800, 600);
        assert!((clamped[0] - 500.0).abs() < 1e-6);
        assert!((clamped[1] - (-100.0)).abs() < 1e-6);
    }

    #[test]
    fn rest_pan_bounds_locks_fit_width_centers_single_page_and_unlocks_when_zoomed() {
        let mut single = Document::new(800, 600);
        assert!(single.select_page(0));
        let single_layout = StackedPageLayout::from_doc(&single);
        let avail = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 800.0));

        // Single page fitting inside viewport centers vertically and locks horizontally.
        let fit_bounds = single_layout.rest_pan_bounds(avail, 1.0);
        assert!(!fit_bounds.x_scrollable());
        assert!(!fit_bounds.y_scrollable());
        assert!((fit_bounds.x_min - 100.0).abs() < 1e-6);
        assert!((fit_bounds.y_min - 100.0).abs() < 1e-6);

        // Zoomed-in page unlocks both horizontal and vertical scrolling.
        let zoomed_bounds = single_layout.rest_pan_bounds(avail, 2.0);
        assert!(zoomed_bounds.x_scrollable());
        assert!(zoomed_bounds.y_scrollable());
        assert!(zoomed_bounds.x_max > zoomed_bounds.x_min);
        assert!(zoomed_bounds.y_max > zoomed_bounds.y_min);

        // Multi-page stack at fit-width locks X on spine center and scrolls Y from top padding to bottom padding.
        let mut multi = Document::new(800, 1000);
        multi.add_page(None, None).expect("add page");
        assert!(multi.select_page(0));
        let multi_layout = StackedPageLayout::from_doc(&multi);
        let m_bounds = multi_layout.rest_pan_bounds(avail, 1.0);
        let (_, pad_y) = viewport_padding(avail);
        assert!(!m_bounds.x_scrollable());
        assert!(m_bounds.y_scrollable());
        assert!((m_bounds.y_max - pad_y).abs() < 1e-6);
        assert!(
            (m_bounds.y_min - (800.0 - pad_y - multi_layout.total_height)).abs() < 1e-6,
            "unexpected y_min: {}",
            m_bounds.y_min
        );
    }

    #[test]
    fn rubber_band_drag_locks_x_and_damps_edge_overscroll() {
        let bounds = StackPanBounds {
            x_min: 100.0,
            x_max: 100.0,
            y_min: -500.0,
            y_max: 28.0,
        };
        let max_over = [80.0, 100.0];

        let locked = apply_rubber_band_drag([100.0, 0.0], [120.0, -40.0], bounds, max_over);
        assert!((locked[0] - 100.0).abs() < 1e-6);
        assert!((locked[1] - (-40.0)).abs() < 1e-6);

        let stretched = apply_rubber_band_drag([100.0, 28.0], [0.0, 80.0], bounds, max_over);
        assert!(stretched[1] > 28.0 && stretched[1] < 28.0 + 80.0);

        let hard_cap = apply_rubber_band_drag([100.0, 128.0], [0.0, 500.0], bounds, max_over);
        assert!((hard_cap[1] - 128.0).abs() < 1e-6);

        let nan_safe = apply_rubber_band_drag(
            [f64::NAN, f64::INFINITY],
            [f64::NAN, f64::NEG_INFINITY],
            bounds,
            max_over,
        );
        assert!(nan_safe[0].is_finite() && nan_safe[1].is_finite());
    }

    #[test]
    fn flow_scroll_physics_handles_fling_pause_pinch_suppress_spring_and_wheel_reversal() {
        let bounds = StackPanBounds {
            x_min: 100.0,
            x_max: 100.0,
            y_min: -1200.0,
            y_max: 28.0,
        };
        let max_over = [80.0, 100.0];

        // 1. Clean flick coasts smoothly to a stop in the swipe direction.
        let mut physics = FlowScrollPhysics::default();
        physics.begin_touch_gesture(0.0);
        physics.record_touch_delta(0.016, 40.0, -24.0);
        physics.record_touch_delta(0.032, 35.0, -28.0);
        physics.record_touch_delta(0.048, 30.0, -26.0);
        let mut pan = [100.0, -200.0];
        physics.finish_touch_gesture(0.052, pan, bounds, false);
        assert!(physics.is_active());
        assert_eq!(physics.velocity[0], 0.0);
        assert!(physics.velocity[1] < -500.0);
        let start_y = pan[1];
        for _ in 0..180 {
            if !physics.step(&mut pan, bounds, max_over, 1.0 / 60.0) {
                break;
            }
        }
        assert!(pan[1] < start_y - 100.0);
        assert!(!physics.is_active());

        // 2. Pausing before lift cancels fling velocity.
        physics.begin_touch_gesture(1.0);
        physics.record_touch_delta(1.016, 0.0, -40.0);
        physics.finish_touch_gesture(1.20, pan, bounds, false);
        assert!(!physics.is_active());

        // 3. Pinch suppression prevents launching velocity.
        physics.begin_touch_gesture(2.0);
        physics.record_touch_delta(2.016, 0.0, -40.0);
        physics.finish_touch_gesture(2.02, pan, bounds, true);
        assert!(!physics.is_active());

        // 4. Overscrolled release springs smoothly back to resting boundary.
        let mut over_pan = [100.0, 96.0];
        physics.begin_touch_gesture(3.0);
        physics.finish_touch_gesture(3.02, over_pan, bounds, true);
        assert!(physics.is_active());
        for _ in 0..120 {
            if !physics.step(&mut over_pan, bounds, max_over, 1.0 / 60.0) {
                break;
            }
        }
        assert!((over_pan[1] - bounds.y_max).abs() < 0.5);
        assert!(!physics.is_active());

        // 5. Wheel reversal immediately cancels opposite pending glide and clamps accumulation.
        physics.add_wheel_delta(50.0, -1000.0, bounds);
        assert_eq!(physics.wheel_remaining[0], 0.0);
        assert_eq!(physics.wheel_remaining[1], -1000.0);
        physics.add_wheel_delta(0.0, 120.0, bounds);
        assert_eq!(physics.wheel_remaining[1], 120.0);
        physics.add_wheel_delta(0.0, 99_999.0, bounds);
        assert_eq!(physics.wheel_remaining[1], WHEEL_MAX_ACCUM_PX);
    }

    #[test]
    fn settle_pan_to_bounds_glides_smoothly_preserves_in_bounds_and_handles_non_finite() {
        let locked_bounds = StackPanBounds {
            x_min: 100.0,
            x_max: 100.0,
            y_min: -400.0,
            y_max: 28.0,
        };
        // Off-center after closing a sidebar: glides smoothly without overshoot or snap.
        let mut pan = [224.0, -100.0];
        assert!(settle_pan_to_bounds(&mut pan, locked_bounds, 1.0 / 60.0));
        assert!(pan[0] < 224.0 && pan[0] > 100.0, "got {}", pan[0]);
        assert!((pan[1] - (-100.0)).abs() < 1e-6);
        let mut prev_x = pan[0];
        for _ in 0..60 {
            let active = settle_pan_to_bounds(&mut pan, locked_bounds, 1.0 / 60.0);
            assert!(pan[0] <= prev_x + 1e-9 && pan[0] >= 100.0);
            prev_x = pan[0];
            if !active {
                break;
            }
        }
        assert!((pan[0] - 100.0).abs() <= BOUNDS_SETTLE_SNAP_PX);
        assert!(!settle_pan_to_bounds(&mut pan, locked_bounds, 1.0 / 60.0));

        // Zoomed-in pan strictly inside bounds stays completely stationary.
        let wide_bounds = StackPanBounds {
            x_min: -200.0,
            x_max: 200.0,
            y_min: -400.0,
            y_max: 28.0,
        };
        let mut inside = [42.0, -150.0];
        assert!(!settle_pan_to_bounds(&mut inside, wide_bounds, 1.0 / 60.0));
        assert_eq!(inside, [42.0, -150.0]);

        // Non-finite camera coordinates recover safely to the midpoint of resting bounds.
        let mut broken = [f64::NAN, f64::INFINITY];
        assert!(!settle_pan_to_bounds(
            &mut broken,
            locked_bounds,
            1.0 / 60.0
        ));
        assert_eq!(broken, [100.0, -186.0]);

        // Active vertical wheel scroll also eases off-center X instead of snapping on frame 1.
        let mut physics = FlowScrollPhysics::default();
        let mut scroll_pan = [224.0, -100.0];
        physics.add_wheel_delta(0.0, -120.0, locked_bounds);
        assert!(physics.step(&mut scroll_pan, locked_bounds, [80.0, 100.0], 1.0 / 60.0));
        assert!(scroll_pan[0] < 224.0 && scroll_pan[0] > 100.0);
        assert!(scroll_pan[1] < -100.0);
        for _ in 0..60 {
            if !physics.step(&mut scroll_pan, locked_bounds, [80.0, 100.0], 1.0 / 60.0) {
                break;
            }
        }
        assert!((scroll_pan[0] - 100.0).abs() <= BOUNDS_SETTLE_SNAP_PX);
    }

    #[test]
    fn viewport_settle_arms_only_when_avail_pushes_camera_out_of_bounds() {
        let doc = Document::new(1200, 1600);
        let layout = StackedPageLayout::from_doc(&doc);
        let full_avail = Rect::from_min_max(pos2(0.0, 80.0), pos2(1280.0, 800.0));
        let sidebar_avail = Rect::from_min_max(pos2(240.0, 80.0), pos2(1280.0, 800.0));

        // 1. Steady viewport with an externally set off-bounds pan never arms viewport settle.
        let mut physics = FlowScrollPhysics::default();
        let fit_bounds = layout.rest_pan_bounds(full_avail, 0.4);
        let fit_pan = [fit_bounds.x_min, fit_bounds.y_max];
        physics.sync_viewport_observation(full_avail, 0.4, fit_pan);
        assert!(!physics.update_viewport_settle(&layout, full_avail, 3.0, [490.0, 220.0]));

        // 2. Opening a sidebar shifts resting bounds away from a centered camera -> arms settle.
        physics.sync_viewport_observation(full_avail, 0.4, fit_pan);
        assert!(physics.update_viewport_settle(&layout, sidebar_avail, 0.4, fit_pan));
        // Pending settle stays armed across subsequent idle frames until cleared or moved.
        physics.sync_viewport_observation(sidebar_avail, 0.4, fit_pan);
        assert!(physics.update_viewport_settle(&layout, sidebar_avail, 0.4, fit_pan));
        // External camera edit disarms pending viewport settle.
        assert!(!physics.update_viewport_settle(&layout, sidebar_avail, 1.0, [40.0, 24.0]));

        // 3. Animating left sidebar further does not arm settle when pan[0] only violates the
        // unchanged right-side x_min bound.
        let mid_sidebar = Rect::from_min_max(pos2(180.0, 80.0), pos2(1280.0, 800.0));
        physics.sync_viewport_observation(mid_sidebar, 1.0, [40.0, 24.0]);
        assert!(!physics.update_viewport_settle(&layout, sidebar_avail, 1.0, [40.0, 24.0]));
    }
}

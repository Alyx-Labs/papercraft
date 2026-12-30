//! Tactile, smoothly animated overlay scrollbars for PaperCraft sidebars, views, and canvas.
//!
//! Renders modern rounded-capsule scrollbars that start comfortably visible and easy to target
//! at rest, gently breathe during active scrolling, expand smoothly on mouse hover or stylus
//! hover/proximity, and bloom with subtle accent feedback when pressed or dragged.

use std::time::Duration;

use egui::{
    Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2,
};

use crate::PaperCraftApp;
use crate::motion::{clamp01, ease_out_cubic, lerp_color, lerp_f32};
use crate::stylus::PointerDeviceKind;
use crate::theme::Tokens;

/// Resting capsule thickness on desktop mouse input (logical points).
pub(crate) const REST_WIDTH_DESKTOP: f32 = 6.0;
/// Gently enlarged capsule thickness while scroll offset is actively changing.
pub(crate) const SCROLL_ACTIVE_WIDTH_DESKTOP: f32 = 8.0;
/// Expanded capsule thickness on mouse hover over the scrollbar rail.
pub(crate) const HOVER_WIDTH_DESKTOP: f32 = 10.5;
/// Tactile expanded capsule thickness while clicking or dragging the scrollbar.
pub(crate) const DRAG_WIDTH_DESKTOP: f32 = 13.0;
/// Minimum thumb length on desktop mouse input (logical points).
pub(crate) const MIN_THUMB_LEN_DESKTOP: f32 = 46.0;
/// Generous invisible hit-test strip thickness on desktop mouse input.
pub(crate) const HIT_THICKNESS_DESKTOP: f32 = 18.0;

/// Resting capsule thickness when pen/stylus or touch ergonomics are active.
pub(crate) const REST_WIDTH_PEN_TOUCH: f32 = 7.0;
/// Gently enlarged capsule thickness while scrolling in pen/touch mode.
pub(crate) const SCROLL_ACTIVE_WIDTH_PEN_TOUCH: f32 = 9.0;
/// Expanded capsule thickness on pen hover over the scrollbar rail.
pub(crate) const HOVER_WIDTH_PEN_TOUCH: f32 = 11.5;
/// Tactile expanded capsule thickness while pressing or dragging in pen/touch mode.
pub(crate) const DRAG_WIDTH_PEN_TOUCH: f32 = 14.5;
/// Minimum thumb length in pen/touch mode (logical points).
pub(crate) const MIN_THUMB_LEN_PEN_TOUCH: f32 = 54.0;
/// Extra-wide invisible hit-test strip for effortless pen and fingertip targeting.
pub(crate) const HIT_THICKNESS_PEN_TOUCH: f32 = 22.0;

/// Baseline resting width for fallback global `egui::ScrollStyle` bars.
pub(crate) const GLOBAL_REST_WIDTH: f32 = 4.5;
/// Expanded active width for fallback global `egui::ScrollStyle` bars (never bulky or layout-shifting).
pub(crate) const GLOBAL_BAR_WIDTH: f32 = 7.5;
/// Baseline resting handle opacity applied to the global `egui::ScrollStyle`.
pub(crate) const DORMANT_HANDLE_OPACITY: f32 = 0.22;
/// Active handle opacity when hovering the enclosing `ScrollArea` in global `egui::ScrollStyle`.
pub(crate) const ACTIVE_HANDLE_OPACITY: f32 = 0.38;
/// Handle opacity when hovering or dragging a global `egui::ScrollStyle` scrollbar.
pub(crate) const INTERACT_HANDLE_OPACITY: f32 = 0.58;

/// How long (seconds) the scrollbar remains gently awake after scroll offset stops moving.
const SCROLL_HOLD_DURATION_S: f32 = 0.42;
/// Duration (seconds) to expand toward hover or drag width.
const EXPAND_DURATION_S: f32 = 0.13;
/// Duration (seconds) to relax cleanly back toward rest or scroll-active width.
const SETTLE_DURATION_S: f32 = 0.18;
/// First-frame step cap when waking from an idle settled state (prevents hover-exit jumps).
const WAKEUP_STEP_CAP_S: f32 = 1.0 / 60.0;
/// Step cap while already animating continuously across brief frame drops.
const CONTINUOUS_STEP_CAP_S: f32 = 0.05;
/// Minimum proportional duration scale for short partial transitions and mid-flight reversals.
const MIN_RAMP_SPAN_SCALE: f32 = 0.45;
/// Minimum cross-axis clearance between scrollbar pills and container edges.
const TRACK_EDGE_PADDING: f32 = 2.0;
/// Minimum scrollable track span (logical points) required before displaying a scrollbar.
pub(crate) const MIN_TRACK_LEN: f32 = 36.0;

/// Axis along which a scrollbar travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollAxis {
    Vertical,
    Horizontal,
}

impl ScrollAxis {
    #[inline]
    const fn index(self) -> usize {
        match self {
            Self::Horizontal => 0,
            Self::Vertical => 1,
        }
    }

    #[inline]
    const fn cross_index(self) -> usize {
        1 - self.index()
    }
}

/// Resolved size metrics for either desktop mouse or pen/touch ergonomics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollBarMetrics {
    pub(crate) rest_width: f32,
    pub(crate) scroll_active_width: f32,
    pub(crate) hover_width: f32,
    pub(crate) drag_width: f32,
    pub(crate) min_thumb_len: f32,
    pub(crate) hit_thickness: f32,
}

/// Visual sizing and color surface preset for a tactile scrollbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScrollBarVariant {
    /// Full tactile capsule using soft UI chrome theme tokens (`panel_bg` / `field_bg` / `toolbar_bg`).
    #[default]
    Standard,
    /// Compact capsule for tight popovers, dropdowns, and floating docks using UI chrome theme tokens.
    Slim,
    /// Compact capsule for scroll strips rendered directly over `header_bg` using soft `header_fg` tint.
    HeaderSlim,
}

impl ScrollBarMetrics {
    #[inline]
    #[must_use]
    pub(crate) const fn for_input(pen_or_touch: bool) -> Self {
        if pen_or_touch {
            Self {
                rest_width: REST_WIDTH_PEN_TOUCH,
                scroll_active_width: SCROLL_ACTIVE_WIDTH_PEN_TOUCH,
                hover_width: HOVER_WIDTH_PEN_TOUCH,
                drag_width: DRAG_WIDTH_PEN_TOUCH,
                min_thumb_len: MIN_THUMB_LEN_PEN_TOUCH,
                hit_thickness: HIT_THICKNESS_PEN_TOUCH,
            }
        } else {
            Self {
                rest_width: REST_WIDTH_DESKTOP,
                scroll_active_width: SCROLL_ACTIVE_WIDTH_DESKTOP,
                hover_width: HOVER_WIDTH_DESKTOP,
                drag_width: DRAG_WIDTH_DESKTOP,
                min_thumb_len: MIN_THUMB_LEN_DESKTOP,
                hit_thickness: HIT_THICKNESS_DESKTOP,
            }
        }
    }

    #[inline]
    #[must_use]
    pub(crate) const fn for_variant(variant: ScrollBarVariant, pen_or_touch: bool) -> Self {
        match variant {
            ScrollBarVariant::Standard => Self::for_input(pen_or_touch),
            ScrollBarVariant::Slim | ScrollBarVariant::HeaderSlim => Self {
                rest_width: 3.5,
                scroll_active_width: 4.5,
                hover_width: 5.5,
                drag_width: 6.5,
                min_thumb_len: 28.0,
                hit_thickness: if pen_or_touch { 14.0 } else { 12.0 },
            },
        }
    }
}

/// Input specification describing one scrollbar track and its live scroll state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollBarSpec {
    pub(crate) id: Id,
    pub(crate) axis: ScrollAxis,
    /// Bounding rail rect: `max[cross]` is the outer anchored edge, and `[min[axis], max[axis]]`
    /// is the track travel span.
    pub(crate) rail_rect: Rect,
    pub(crate) viewport_size: f32,
    pub(crate) content_size: f32,
    /// Current scroll offset (may sit slightly outside `[0, max_offset]` during overscroll).
    pub(crate) current_offset: f32,
    pub(crate) interactive: bool,
    pub(crate) pen_mode: bool,
    pub(crate) touch_mode: bool,
    /// Live pen position while hovering in proximity (`None` when pen is away).
    pub(crate) pen_hover_pos: Option<Pos2>,
    /// `true` while the stylus tip is pressing down (prevents accidental hover bloom mid-stroke).
    pub(crate) pen_in_contact: bool,
    /// Draws a whisper-subtle contrast stroke so the thumb stays clear over light paper and dark backdrops.
    pub(crate) contrast_halo: bool,
    /// Margin (logical points) between the thumb's outer edge and `rail_rect.max[cross]`.
    pub(crate) edge_inset: f32,
    /// Optional cap on the invisible hit-test strip thickness so tight modal gutters never steal
    /// taps or drags from adjacent interactive controls.
    pub(crate) max_hit_thickness: Option<f32>,
    /// Sizing and surface-tint preset.
    pub(crate) variant: ScrollBarVariant,
}

/// Result returned from rendering a single tactile scrollbar.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScrollBarOutcome {
    /// Updated clamped scroll offset when the user clicked or dragged the scrollbar this frame.
    pub(crate) new_offset: Option<f32>,
    /// Invisible hit-test rectangle registered for pointer/pen/touch targeting.
    pub(crate) hit_rect: Option<Rect>,
    /// Rendered capsule thumb rectangle (used by automated tests).
    #[cfg(test)]
    pub(crate) thumb_rect: Option<Rect>,
    #[cfg(test)]
    pub(crate) hovered: bool,
    #[cfg(test)]
    pub(crate) dragging: bool,
    #[cfg(test)]
    pub(crate) width_px: f32,
}

#[derive(Clone, Copy, Debug)]
struct RampChannel {
    start: f32,
    current: f32,
    target: f32,
    progress: f32,
    duration_s: f32,
}

impl RampChannel {
    #[inline]
    const fn settled(value: f32) -> Self {
        Self {
            start: value,
            current: value,
            target: value,
            progress: 1.0,
            duration_s: SETTLE_DURATION_S,
        }
    }

    #[inline]
    fn is_finite(self) -> bool {
        self.start.is_finite()
            && self.current.is_finite()
            && self.target.is_finite()
            && self.progress.is_finite()
            && self.duration_s.is_finite()
            && self.duration_s > 0.0
    }

    #[inline]
    fn is_animating(self) -> bool {
        self.progress < 1.0
    }

    fn step(&mut self, target: f32, base_duration_s: f32, dt: f32, full_span: f32, eps: f32) {
        let safe_target = sanitize_finite(target, self.current);
        let safe_dur = if base_duration_s.is_finite() && base_duration_s > 1e-3 {
            base_duration_s
        } else {
            SETTLE_DURATION_S
        };

        if (self.target - safe_target).abs() > eps {
            if (self.current - safe_target).abs() <= eps {
                self.start = safe_target;
                self.current = safe_target;
                self.target = safe_target;
                self.progress = 1.0;
                self.duration_s = safe_dur;
            } else {
                let span = (safe_target - self.current).abs();
                let span_scale = if full_span > 1e-4 {
                    clamp01(span / full_span)
                        .sqrt()
                        .clamp(MIN_RAMP_SPAN_SCALE, 1.0)
                } else {
                    1.0
                };
                self.start = self.current;
                self.target = safe_target;
                self.progress = 0.0;
                self.duration_s = (safe_dur * span_scale).max(1e-3);
            }
        }

        if dt > 0.0 && self.progress < 1.0 {
            self.progress = clamp01(self.progress + dt / self.duration_s);
            self.current = if self.progress >= 1.0 {
                self.target
            } else {
                lerp_f32(self.start, self.target, ease_out_cubic(self.progress))
            };
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ScrollBarAnimState {
    width: RampChannel,
    hover_t: RampChannel,
    active_t: RampChannel,
    scroll_t: RampChannel,
    last_offset: f32,
    scroll_hold_until_s: Option<f64>,
    grab_offset: Option<f32>,
    last_time_s: f64,
}

impl ScrollBarAnimState {
    #[inline]
    fn is_finite(&self) -> bool {
        self.width.is_finite()
            && self.hover_t.is_finite()
            && self.active_t.is_finite()
            && self.scroll_t.is_finite()
            && self.last_offset.is_finite()
            && self.last_time_s.is_finite()
            && self.scroll_hold_until_s.is_none_or(f64::is_finite)
    }

    #[inline]
    fn is_animating(&self) -> bool {
        self.width.is_animating()
            || self.hover_t.is_animating()
            || self.active_t.is_animating()
            || self.scroll_t.is_animating()
    }
}

#[derive(Clone, Copy, Debug)]
struct ScrollBarAnimInput {
    now_s: f64,
    display_offset: f32,
    is_hovered: bool,
    is_dragging: bool,
    metrics: ScrollBarMetrics,
}

#[derive(Clone, Copy, Debug)]
struct PendingOffset(f32);

/// Applies PaperCraft's soft floating scrollbar defaults to `egui`'s global `Style`
/// so any fallback `ScrollArea` stays slim, non-shifting, and calm.
pub(crate) fn apply_global_scroll_style(style: &mut egui::Style) {
    let mut s = egui::style::ScrollStyle::floating();
    s.bar_width = GLOBAL_BAR_WIDTH;
    s.floating_width = GLOBAL_REST_WIDTH;
    s.handle_min_length = MIN_THUMB_LEN_DESKTOP;
    s.bar_inner_margin = 2.0;
    s.bar_outer_margin = 2.0;
    s.floating_allocated_width = 0.0;
    s.foreground_color = true;
    s.dormant_background_opacity = 0.0;
    s.active_background_opacity = 0.04;
    s.interact_background_opacity = 0.08;
    s.dormant_handle_opacity = DORMANT_HANDLE_OPACITY;
    s.active_handle_opacity = ACTIVE_HANDLE_OPACITY;
    s.interact_handle_opacity = INTERACT_HANDLE_OPACITY;
    style.spacing.scroll = s;
}

/// Returns `true` when `scroll` differs from PaperCraft's soft global scrollbar baseline.
pub(crate) fn needs_global_scroll_style(scroll: &egui::style::ScrollStyle) -> bool {
    !scroll.floating
        || scroll.floating_allocated_width.abs() > 1e-2
        || (scroll.floating_width - GLOBAL_REST_WIDTH).abs() > 1e-2
        || (scroll.bar_width - GLOBAL_BAR_WIDTH).abs() > 1e-2
        || (scroll.handle_min_length - MIN_THUMB_LEN_DESKTOP).abs() > 1e-2
        || (scroll.dormant_handle_opacity - DORMANT_HANDLE_OPACITY).abs() > 1e-2
        || (scroll.active_handle_opacity - ACTIVE_HANDLE_OPACITY).abs() > 1e-2
        || (scroll.interact_handle_opacity - INTERACT_HANDLE_OPACITY).abs() > 1e-2
}

/// Returns `true` when `pos` falls inside an active Editor canvas scrollbar hit strip,
/// blocking ink strokes, erasers, selection, and finger-pan underneath.
#[must_use]
pub(crate) fn blocks_canvas_at(app: &PaperCraftApp, pos: Pos2) -> bool {
    pos.x.is_finite()
        && pos.y.is_finite()
        && app
            .view
            .last_canvas_scrollbar_rects
            .iter()
            .flatten()
            .any(|r| r.is_positive() && r.contains(pos))
}

#[inline]
fn anim_state_id(id: Id) -> Id {
    id.with("papercraft_tactile_scrollbar_anim")
}

#[inline]
fn pending_offset_id(scroll_id: Id) -> Id {
    scroll_id.with("papercraft_tactile_scrollbar_pending")
}

/// Stores a scroll offset to apply on the next frame before `ScrollArea` lays out its content.
pub(crate) fn set_pending_offset(ctx: &egui::Context, scroll_id: Id, offset: f32) {
    if offset.is_finite() {
        ctx.data_mut(|d| {
            d.insert_temp(pending_offset_id(scroll_id), PendingOffset(offset.max(0.0)))
        });
    }
}

/// Retrieves and clears any queued scrollbar-drag offset for `scroll_id`.
pub(crate) fn take_pending_offset(ctx: &egui::Context, scroll_id: Id) -> Option<f32> {
    let key = pending_offset_id(scroll_id);
    let val = ctx.data(|d| d.get_temp::<PendingOffset>(key))?;
    ctx.data_mut(|d| d.remove::<PendingOffset>(key));
    val.0.is_finite().then_some(val.0.max(0.0))
}

/// Drops any queued scrollbar-drag offset for `scroll_id` (e.g., on notebook jump reset).
pub(crate) fn clear_pending_offset(ctx: &egui::Context, scroll_id: Id) {
    let key = pending_offset_id(scroll_id);
    ctx.data_mut(|d| d.remove::<PendingOffset>(key));
}

/// Extracts current `(pen_mode, touch_mode, pen_hover_pos, pen_in_contact)` from `app`.
#[must_use]
pub(crate) fn input_context(app: &PaperCraftApp) -> (bool, bool, Option<Pos2>, bool) {
    let pen_in_proximity = app.stylus.is_pen_in_proximity();
    let pen_mode = pen_in_proximity || app.stylus.pointer_device_kind() == PointerDeviceKind::Pen;
    let touch_mode = app.view.touch_ergonomics_active
        || app.stylus.pointer_device_kind() == PointerDeviceKind::Touch;
    let pen_hover_pos = if pen_in_proximity {
        app.stylus.last_pen_pos()
    } else {
        None
    };
    let pen_in_contact = app.stylus.is_pen_in_contact();
    (pen_mode, touch_mode, pen_hover_pos, pen_in_contact)
}

#[inline]
fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn sanitize_finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Builds a rect from scrolling-axis and cross-axis intervals.
#[inline]
fn rect_from_axis_ranges(
    axis: ScrollAxis,
    main_min: f32,
    main_max: f32,
    cross_min: f32,
    cross_max: f32,
) -> Rect {
    match axis {
        ScrollAxis::Vertical => {
            Rect::from_min_max(pos2(cross_min, main_min), pos2(cross_max, main_max))
        }
        ScrollAxis::Horizontal => {
            Rect::from_min_max(pos2(main_min, cross_min), pos2(main_max, cross_max))
        }
    }
}

/// Computes `(thumb_start, thumb_len, travel)` along the scrolling axis, clamped safely
/// against tiny tracks, zero max offsets, and non-finite inputs.
#[must_use]
pub(crate) fn compute_thumb_span(
    track_min: f32,
    track_max: f32,
    viewport_size: f32,
    content_size: f32,
    current_offset: f32,
    min_thumb_len: f32,
) -> (f32, f32, f32) {
    let t_min = sanitize_finite(track_min, 0.0);
    let t_max = sanitize_finite(track_max, t_min);
    let track_len = (t_max - t_min).max(0.0);
    if track_len <= 1e-4 {
        return (t_min, 0.0, 0.0);
    }
    let vp = sanitize_non_neg(viewport_size);
    let content = sanitize_non_neg(content_size).max(vp);
    let max_offset = (content - vp).max(0.0);
    let ratio = if content > 1e-4 {
        (vp / content).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let min_len = sanitize_non_neg(min_thumb_len).min(track_len);
    let thumb_len = (ratio * track_len).clamp(min_len, track_len);
    let travel = (track_len - thumb_len).max(0.0);
    let norm = if max_offset > 1e-4 && current_offset.is_finite() {
        (current_offset / max_offset).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let start = t_min + norm * travel;
    (start, thumb_len, travel)
}

/// Maps a pointer coordinate along the scrolling axis to a clamped scroll offset.
#[must_use]
pub(crate) fn offset_from_thumb_pointer(
    pointer_main: f32,
    grab_offset: f32,
    track_min: f32,
    travel: f32,
    max_offset: f32,
) -> f32 {
    if !pointer_main.is_finite()
        || !grab_offset.is_finite()
        || !track_min.is_finite()
        || !travel.is_finite()
        || !max_offset.is_finite()
        || travel <= 1e-4
        || max_offset <= 1e-4
    {
        return 0.0;
    }
    let new_start = (pointer_main - grab_offset).clamp(track_min, track_min + travel);
    let norm = ((new_start - track_min) / travel).clamp(0.0, 1.0);
    (norm * max_offset).clamp(0.0, max_offset)
}

fn load_or_init_anim_state(
    ctx: &egui::Context,
    id: Id,
    rest_width: f32,
    current_offset: f32,
    now_s: f64,
) -> ScrollBarAnimState {
    ctx.data(|d| d.get_temp::<ScrollBarAnimState>(anim_state_id(id)))
        .filter(ScrollBarAnimState::is_finite)
        .unwrap_or(ScrollBarAnimState {
            width: RampChannel::settled(rest_width),
            hover_t: RampChannel::settled(0.0),
            active_t: RampChannel::settled(0.0),
            scroll_t: RampChannel::settled(0.0),
            last_offset: current_offset,
            scroll_hold_until_s: None,
            grab_offset: None,
            last_time_s: now_s,
        })
}

fn advance_anim_state(anim: &mut ScrollBarAnimState, input: ScrollBarAnimInput) -> (bool, f64) {
    let now_s = if input.now_s.is_finite() {
        input.now_s
    } else {
        anim.last_time_s
    };
    let was_animating = anim.is_animating();
    let raw_dt = if now_s > anim.last_time_s {
        (now_s - anim.last_time_s) as f32
    } else {
        0.0
    };
    let step_cap = if was_animating {
        CONTINUOUS_STEP_CAP_S
    } else {
        WAKEUP_STEP_CAP_S
    };
    let dt = if raw_dt.is_finite() && raw_dt > 0.0 {
        raw_dt.min(step_cap)
    } else {
        0.0
    };

    let hold_s = f64::from(SCROLL_HOLD_DURATION_S);
    let offset_moved = (input.display_offset - anim.last_offset).abs() > 0.5;
    if offset_moved {
        anim.scroll_hold_until_s = Some(now_s + hold_s);
    } else if let Some(until_s) = anim.scroll_hold_until_s {
        if now_s >= until_s {
            anim.scroll_hold_until_s = None;
        } else if until_s - now_s > hold_s + 0.05 {
            anim.scroll_hold_until_s = Some(now_s + hold_s);
        }
    }
    anim.last_offset = input.display_offset;
    anim.last_time_s = now_s;

    let remaining_hold_s = anim
        .scroll_hold_until_s
        .map_or(0.0, |until_s| (until_s - now_s).max(0.0));
    let scroll_awake = remaining_hold_s > 0.0;

    let target_width = if input.is_dragging {
        input.metrics.drag_width
    } else if input.is_hovered {
        input.metrics.hover_width
    } else if scroll_awake {
        input.metrics.scroll_active_width
    } else {
        input.metrics.rest_width
    };
    let target_hover_t = if input.is_hovered { 1.0 } else { 0.0 };
    let target_active_t = if input.is_dragging { 1.0 } else { 0.0 };
    let target_scroll_t = if scroll_awake { 1.0 } else { 0.0 };

    let width_dur = if target_width > anim.width.current {
        EXPAND_DURATION_S
    } else {
        SETTLE_DURATION_S
    };
    let hover_dur = if target_hover_t > anim.hover_t.current {
        EXPAND_DURATION_S
    } else {
        SETTLE_DURATION_S
    };
    let active_dur = if target_active_t > anim.active_t.current {
        EXPAND_DURATION_S
    } else {
        SETTLE_DURATION_S
    };
    let scroll_dur = if target_scroll_t > anim.scroll_t.current {
        EXPAND_DURATION_S
    } else {
        SETTLE_DURATION_S
    };

    let width_span = (input.metrics.hover_width - input.metrics.rest_width).max(1.0);
    anim.width
        .step(target_width, width_dur, dt, width_span, 1e-3);
    anim.hover_t.step(target_hover_t, hover_dur, dt, 1.0, 1e-4);
    anim.active_t
        .step(target_active_t, active_dur, dt, 1.0, 1e-4);
    anim.scroll_t
        .step(target_scroll_t, scroll_dur, dt, 1.0, 1e-4);

    (offset_moved || anim.is_animating(), remaining_hold_s)
}

/// Ceiling capsule corner radius so `epaint` clamps smoothly to exact `0.5 * cross_size` in `f32`
/// instead of stepping between flat and semicircular caps during width animations.
#[inline]
fn capsule_corner_radius(cross_size: f32) -> CornerRadius {
    let r = (cross_size * 0.5).ceil().clamp(2.0, 24.0) as u8;
    CornerRadius::same(r)
}

fn paint_scrollbar_shapes(
    painter: &egui::Painter,
    spec: ScrollBarSpec,
    anim: ScrollBarAnimState,
    thumb_start: f32,
    thumb_len: f32,
    t: &Tokens,
) -> Rect {
    let axis = spec.axis;
    let rail_cross_max = spec.rail_rect.max[axis.cross_index()];
    let cross_edge = rail_cross_max - sanitize_non_neg(spec.edge_inset);
    let width = anim.width.current.max(1.0);
    let thumb_cross_min = cross_edge - width;
    let thumb_rect = rect_from_axis_ranges(
        axis,
        thumb_start,
        thumb_start + thumb_len,
        thumb_cross_min,
        cross_edge,
    );

    let main_min = spec.rail_rect.min[axis.index()];
    let main_max = spec.rail_rect.max[axis.index()];
    let hover_t = clamp01(anim.hover_t.current);
    let active_t = clamp01(anim.active_t.current);
    let scroll_t = clamp01(anim.scroll_t.current);

    let on_header = spec.variant == ScrollBarVariant::HeaderSlim;

    // Whisper-subtle theme-tinted rail fades in on hover/drag so the track reads harmoniously.
    let track_alpha = if on_header {
        hover_t * 0.08 + active_t * 0.05
    } else if t.is_dark {
        hover_t * 0.10 + active_t * 0.06
    } else {
        hover_t * 0.06 + active_t * 0.04
    };
    if track_alpha > 0.001 {
        let track_pad = TRACK_EDGE_PADDING * hover_t.max(active_t);
        let track_cross_max = (cross_edge + track_pad).min(rail_cross_max);
        let track_rect = rect_from_axis_ranges(
            axis,
            main_min - track_pad * 0.5,
            main_max + track_pad * 0.5,
            thumb_cross_min - track_pad,
            track_cross_max,
        );
        let track_radius = capsule_corner_radius(track_rect.size()[axis.cross_index()]);
        let track_base = if on_header {
            t.header_fg
        } else {
            t.scrollbar_track()
        };
        painter.add(Shape::Rect(
            egui::epaint::RectShape::filled(
                track_rect,
                track_radius,
                track_base.gamma_multiply(track_alpha),
            )
            .with_round_to_pixels(false),
        ));
    }

    let (thumb_rgb, rest_alpha, scroll_boost, hover_alpha, active_alpha) = if on_header {
        (t.header_fg, 0.26_f32, 0.18_f32, 0.56_f32, 0.72_f32)
    } else {
        let calm = lerp_color(
            t.scrollbar_thumb_rest(),
            t.scrollbar_thumb_scroll(),
            scroll_t,
        );
        let hovered = lerp_color(calm, t.scrollbar_thumb_hover(), hover_t);
        let rgb = lerp_color(hovered, t.scrollbar_thumb_active(), active_t);
        if t.is_dark {
            (rgb, 0.32_f32, 0.16_f32, 0.66_f32, 0.84_f32)
        } else {
            (rgb, 0.30_f32, 0.16_f32, 0.64_f32, 0.82_f32)
        }
    };
    let calm_alpha = (rest_alpha + scroll_boost * scroll_t).clamp(0.0, 1.0);
    let hover_mix = lerp_f32(calm_alpha, hover_alpha, hover_t);
    let thumb_alpha = lerp_f32(hover_mix, active_alpha, active_t);

    let thumb_radius = capsule_corner_radius(width);
    let thumb_fill = thumb_rgb.gamma_multiply(thumb_alpha);
    painter.add(Shape::Rect(
        egui::epaint::RectShape::filled(thumb_rect, thumb_radius, thumb_fill)
            .with_round_to_pixels(false),
    ));
    if spec.contrast_halo {
        let halo_base = if t.is_dark {
            t.canvas_bg
        } else {
            Color32::WHITE
        };
        let halo_alpha = lerp_f32(0.26, 0.36, hover_t.max(active_t));
        painter.add(Shape::Rect(
            egui::epaint::RectShape::stroke(
                thumb_rect,
                thumb_radius,
                Stroke::new(0.9, halo_base.gamma_multiply(halo_alpha)),
                StrokeKind::Outside,
            )
            .with_round_to_pixels(false),
        ));
    }

    thumb_rect
}

/// Renders and processes pointer/pen/touch interaction for one tactile scrollbar.
pub(crate) fn render_scrollbar(
    ui: &mut egui::Ui,
    spec: ScrollBarSpec,
    t: &Tokens,
) -> ScrollBarOutcome {
    if !spec.rail_rect.is_finite() || !spec.rail_rect.is_positive() {
        return ScrollBarOutcome::default();
    }
    let axis = spec.axis;
    let main_idx = axis.index();
    let cross_idx = axis.cross_index();
    let track_min = spec.rail_rect.min[main_idx];
    let track_max = spec.rail_rect.max[main_idx];
    let track_len = track_max - track_min;
    let viewport_size = sanitize_non_neg(spec.viewport_size);
    let content_size = sanitize_non_neg(spec.content_size).max(viewport_size);
    let max_offset = (content_size - viewport_size).max(0.0);
    if !track_len.is_finite() || track_len < MIN_TRACK_LEN || max_offset <= 0.5 {
        return ScrollBarOutcome::default();
    }

    let current_offset = sanitize_finite(spec.current_offset, 0.0);
    let metrics = ScrollBarMetrics::for_variant(spec.variant, spec.pen_mode || spec.touch_mode);

    let cross_outer = spec.rail_rect.max[cross_idx];
    let hit_cross_min = match spec.max_hit_thickness.filter(|v| v.is_finite() && *v > 0.0) {
        Some(cap) => cross_outer - cap.min(metrics.hit_thickness),
        None => (cross_outer - metrics.hit_thickness).min(spec.rail_rect.min[cross_idx]),
    };
    let hit_rect = rect_from_axis_ranges(axis, track_min, track_max, hit_cross_min, cross_outer);

    let interactive = spec.interactive && ui.is_enabled();
    let sense = if interactive {
        Sense::CLICK | Sense::DRAG
    } else {
        Sense::hover()
    };
    let bar_bounds = hit_rect.union(spec.rail_rect);
    let bar_clip = ui.clip_rect().union(bar_bounds);
    let mut bar_ui = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(spec.id.with("rail_ui"))
            .max_rect(bar_bounds),
    );
    bar_ui.set_clip_rect(bar_clip);
    let response = bar_ui.interact(hit_rect, spec.id.with("rail_hit"), sense);
    response.widget_info(|| egui::WidgetInfo::new(egui::Role::ScrollBar));

    let ctx = ui.ctx();
    let raw_time_s = ctx.input(|i| i.time);
    let now_s = if raw_time_s.is_finite() {
        raw_time_s
    } else {
        0.0
    };
    let mut anim = load_or_init_anim_state(ctx, spec.id, metrics.rest_width, current_offset, now_s);

    let (thumb_start_prev, thumb_len, travel) = compute_thumb_span(
        track_min,
        track_max,
        viewport_size,
        content_size,
        current_offset,
        metrics.min_thumb_len,
    );

    let mut new_offset: Option<f32> = None;
    let mut is_dragging = false;
    if interactive {
        if let Some(pointer_pos) = response.interact_pointer_pos()
            && pointer_pos.x.is_finite()
            && pointer_pos.y.is_finite()
        {
            is_dragging = true;
            let pointer_main = pointer_pos[main_idx];
            let thumb_hit_rect = rect_from_axis_ranges(
                axis,
                thumb_start_prev - 2.0,
                thumb_start_prev + thumb_len + 2.0,
                hit_cross_min,
                cross_outer,
            );
            let grab = *anim.grab_offset.get_or_insert_with(|| {
                if thumb_hit_rect.contains(pointer_pos) {
                    pointer_main - thumb_start_prev
                } else {
                    let centered_start =
                        (pointer_main - thumb_len * 0.5).clamp(track_min, track_min + travel);
                    pointer_main - centered_start
                }
            });
            let next = offset_from_thumb_pointer(pointer_main, grab, track_min, travel, max_offset);
            new_offset = Some(next);
        } else {
            anim.grab_offset = None;
        }
    } else {
        anim.grab_offset = None;
    }

    let display_offset = new_offset.unwrap_or(current_offset);
    let pen_hovering = interactive
        && !spec.pen_in_contact
        && spec
            .pen_hover_pos
            .is_some_and(|p| p.x.is_finite() && p.y.is_finite() && hit_rect.contains(p));
    let mouse_hovering = interactive && !spec.pen_in_contact && response.hovered();
    let is_hovered = is_dragging || mouse_hovering || pen_hovering;

    if interactive {
        if is_dragging {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        } else if is_hovered {
            ctx.set_cursor_icon(CursorIcon::Grab);
        }
    }

    let (needs_repaint, remaining_hold_s) = advance_anim_state(
        &mut anim,
        ScrollBarAnimInput {
            now_s,
            display_offset,
            is_hovered,
            is_dragging,
            metrics,
        },
    );
    if needs_repaint {
        ctx.request_repaint();
    } else if remaining_hold_s > 0.0 {
        let wait_s = remaining_hold_s.clamp(0.016, f64::from(SCROLL_HOLD_DURATION_S));
        ctx.request_repaint_after(Duration::from_secs_f64(wait_s));
    }

    ctx.data_mut(|d| d.insert_temp(anim_state_id(spec.id), anim));

    let (thumb_start, final_thumb_len, _) = compute_thumb_span(
        track_min,
        track_max,
        viewport_size,
        content_size,
        display_offset,
        metrics.min_thumb_len,
    );
    let paint_clip = bar_clip.expand(TRACK_EDGE_PADDING);
    let painter = ui.painter().with_clip_rect(paint_clip);
    let _thumb_rect = paint_scrollbar_shapes(&painter, spec, anim, thumb_start, final_thumb_len, t);

    ScrollBarOutcome {
        new_offset,
        hit_rect: Some(hit_rect),
        #[cfg(test)]
        thumb_rect: Some(_thumb_rect),
        #[cfg(test)]
        hovered: is_hovered,
        #[cfg(test)]
        dragging: is_dragging,
        #[cfg(test)]
        width_px: anim.width.current,
    }
}

/// Attaches a tactile animated vertical scrollbar to an `egui::ScrollArea` whose built-in
/// scrollbar is hidden (`ScrollBarVisibility::AlwaysHidden`).
/// Returns the passive drag/rail widget IDs belonging to a vertical `ScrollArea` attached via
/// `attach_vertical_to_scroll_area`, so interaction gates can allow scrolling without triggering.
pub(crate) fn vertical_scroll_passive_ids(scroll_id: Id) -> [Id; 2] {
    [
        scroll_id.with("area"),
        scroll_id.with("papercraft_vbar").with("rail_hit"),
    ]
}

pub(crate) fn attach_vertical_to_scroll_area<R>(
    ui: &mut egui::Ui,
    app: &PaperCraftApp,
    scroll_out: &egui::scroll_area::ScrollAreaOutput<R>,
    rail_rect: Rect,
    edge_inset: f32,
    interactive: bool,
    t: &Tokens,
) -> ScrollBarOutcome {
    attach_vertical_with_options(
        ui,
        app,
        scroll_out,
        rail_rect,
        edge_inset,
        None,
        ScrollBarVariant::Standard,
        interactive,
        t,
    )
}

/// Attaches a tactile vertical scrollbar whose hit strip is clamped to `max_hit_thickness`
/// so tight modal or popover gutters never steal taps from adjacent interactive controls.
#[allow(clippy::too_many_arguments)]
pub(crate) fn attach_vertical_in_gutter<R>(
    ui: &mut egui::Ui,
    app: &PaperCraftApp,
    scroll_out: &egui::scroll_area::ScrollAreaOutput<R>,
    rail_rect: Rect,
    edge_inset: f32,
    max_hit_thickness: f32,
    interactive: bool,
    t: &Tokens,
) -> ScrollBarOutcome {
    attach_vertical_with_options(
        ui,
        app,
        scroll_out,
        rail_rect,
        edge_inset,
        Some(max_hit_thickness),
        ScrollBarVariant::Standard,
        interactive,
        t,
    )
}

/// Attaches a slim theme-harmonious vertical scrollbar for compact floating docks and popovers.
#[allow(clippy::too_many_arguments)]
pub(crate) fn attach_vertical_slim<R>(
    ui: &mut egui::Ui,
    app: &PaperCraftApp,
    scroll_out: &egui::scroll_area::ScrollAreaOutput<R>,
    rail_rect: Rect,
    edge_inset: f32,
    interactive: bool,
    t: &Tokens,
) -> ScrollBarOutcome {
    attach_vertical_with_options(
        ui,
        app,
        scroll_out,
        rail_rect,
        edge_inset,
        Some(12.0),
        ScrollBarVariant::Slim,
        interactive,
        t,
    )
}

#[allow(clippy::too_many_arguments)]
fn attach_vertical_with_options<R>(
    ui: &mut egui::Ui,
    app: &PaperCraftApp,
    scroll_out: &egui::scroll_area::ScrollAreaOutput<R>,
    rail_rect: Rect,
    edge_inset: f32,
    max_hit_thickness: Option<f32>,
    variant: ScrollBarVariant,
    interactive: bool,
    t: &Tokens,
) -> ScrollBarOutcome {
    let (pen_mode, touch_mode, pen_hover_pos, pen_in_contact) = input_context(app);
    let outcome = render_scrollbar(
        ui,
        ScrollBarSpec {
            id: scroll_out.id.with("papercraft_vbar"),
            axis: ScrollAxis::Vertical,
            rail_rect,
            viewport_size: scroll_out.inner_rect.height(),
            content_size: scroll_out.content_size.y,
            current_offset: scroll_out.state.clamped_offset().y,
            interactive,
            pen_mode,
            touch_mode,
            pen_hover_pos,
            pen_in_contact,
            contrast_halo: false,
            edge_inset,
            max_hit_thickness,
            variant,
        },
        t,
    );
    if let Some(next_y) = outcome.new_offset {
        set_pending_offset(ui.ctx(), scroll_out.id, next_y);
        ui.ctx().request_repaint();
    }
    outcome
}

/// Attaches a slim theme-harmonious vertical scrollbar when `PaperCraftApp` is not in scope
/// (such as context menus and small layout helpers).
pub(crate) fn attach_vertical_simple<R>(
    ui: &mut egui::Ui,
    scroll_out: &egui::scroll_area::ScrollAreaOutput<R>,
    rail_rect: Rect,
    edge_inset: f32,
    variant: ScrollBarVariant,
    t: &Tokens,
) -> ScrollBarOutcome {
    let touch_mode = ui.ctx().input(|i| i.any_touches());
    let outcome = render_scrollbar(
        ui,
        ScrollBarSpec {
            id: scroll_out.id.with("papercraft_vbar"),
            axis: ScrollAxis::Vertical,
            rail_rect,
            viewport_size: scroll_out.inner_rect.height(),
            content_size: scroll_out.content_size.y,
            current_offset: scroll_out.state.clamped_offset().y,
            interactive: ui.is_enabled(),
            pen_mode: false,
            touch_mode,
            pen_hover_pos: None,
            pen_in_contact: false,
            contrast_halo: false,
            edge_inset,
            max_hit_thickness: Some(12.0),
            variant,
        },
        t,
    );
    if let Some(next_y) = outcome.new_offset {
        set_pending_offset(ui.ctx(), scroll_out.id, next_y);
        ui.ctx().request_repaint();
    }
    outcome
}

/// Stores a horizontal scroll offset to apply on the next frame before `ScrollArea` lays out.
pub(crate) fn set_pending_offset_x(ctx: &egui::Context, scroll_id: Id, offset: f32) {
    if offset.is_finite() {
        ctx.data_mut(|d| {
            d.insert_temp(
                scroll_id.with("papercraft_tactile_scrollbar_pending_x"),
                PendingOffset(offset.max(0.0)),
            )
        });
    }
}

/// Retrieves and clears any queued horizontal scrollbar-drag offset for `scroll_id`.
pub(crate) fn take_pending_offset_x(ctx: &egui::Context, scroll_id: Id) -> Option<f32> {
    let key = scroll_id.with("papercraft_tactile_scrollbar_pending_x");
    let val = ctx.data(|d| d.get_temp::<PendingOffset>(key))?;
    ctx.data_mut(|d| d.remove::<PendingOffset>(key));
    val.0.is_finite().then_some(val.0.max(0.0))
}

/// Attaches a slim horizontal scrollbar to a horizontal `ScrollArea` rendered over `header_bg`
/// (such as the mobile tool dock or compact horizontal toolbar).
pub(crate) fn attach_horizontal_on_header<R>(
    ui: &mut egui::Ui,
    app: &PaperCraftApp,
    scroll_out: &egui::scroll_area::ScrollAreaOutput<R>,
    rail_rect: Rect,
    edge_inset: f32,
    t: &Tokens,
) -> ScrollBarOutcome {
    let (pen_mode, touch_mode, pen_hover_pos, pen_in_contact) = input_context(app);
    let outcome = render_scrollbar(
        ui,
        ScrollBarSpec {
            id: scroll_out.id.with("papercraft_hbar"),
            axis: ScrollAxis::Horizontal,
            rail_rect,
            viewport_size: scroll_out.inner_rect.width(),
            content_size: scroll_out.content_size.x,
            current_offset: scroll_out.state.clamped_offset().x,
            interactive: ui.is_enabled() && app.view.active_modal.is_none(),
            pen_mode,
            touch_mode,
            pen_hover_pos,
            pen_in_contact,
            contrast_halo: false,
            edge_inset,
            max_hit_thickness: Some(8.0),
            variant: ScrollBarVariant::HeaderSlim,
        },
        t,
    );
    if let Some(next_x) = outcome.new_offset {
        set_pending_offset_x(ui.ctx(), scroll_out.id, next_x);
        ui.ctx().request_repaint();
    }
    outcome
}

/// Returns `true` when the custom vertical scrollbar attached to `scroll_id` is currently
/// being dragged (useful to pause auto-scroll-to-selection while the user scrubs).
#[must_use]
pub(crate) fn is_scroll_area_bar_dragging(ctx: &egui::Context, scroll_id: Id) -> bool {
    ctx.data(|d| d.get_temp::<ScrollBarAnimState>(anim_state_id(scroll_id.with("papercraft_vbar"))))
        .is_some_and(|st| st.grab_offset.is_some())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use egui::{RawInput, Vec2};

    fn make_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::apply_visuals(&ctx, papercraft_doc::UiTheme::Dark);
        ctx
    }

    fn run_scrollbar_frame(
        ctx: &egui::Context,
        raw_input: RawInput,
        spec: ScrollBarSpec,
        t: &Tokens,
    ) -> ScrollBarOutcome {
        let mut out = ScrollBarOutcome::default();
        let full = ctx.run_ui(raw_input, |ui| {
            out = render_scrollbar(ui, spec, t);
        });
        full.drop_without_applying_deltas();
        out
    }

    #[test]
    fn thumb_span_enforces_tactile_minimum_and_sanitizes_hostile_inputs() {
        let (start, len, travel) = compute_thumb_span(0.0, 400.0, 200.0, 20_000.0, 0.0, 46.0);
        assert_eq!(start, 0.0);
        assert!((len - MIN_THUMB_LEN_DESKTOP).abs() < 1e-4);
        assert!((travel - (400.0 - 46.0)).abs() < 1e-4);

        let (start_end, _, _) = compute_thumb_span(10.0, 410.0, 200.0, 20_000.0, 999_999.0, 46.0);
        assert!((start_end - (410.0 - 46.0)).abs() < 1e-4);

        // NaN / Infinity / inverted track must never produce NaN.
        let (s_nan, l_nan, tr_nan) = compute_thumb_span(
            f32::NAN,
            f32::INFINITY,
            f32::NAN,
            -10.0,
            f32::INFINITY,
            46.0,
        );
        assert!(s_nan.is_finite() && l_nan.is_finite() && tr_nan.is_finite());
        assert_eq!(
            offset_from_thumb_pointer(f32::NAN, 10.0, 0.0, 100.0, 500.0),
            0.0
        );
        assert_eq!(offset_from_thumb_pointer(50.0, 10.0, 0.0, 0.0, 500.0), 0.0);
    }

    #[test]
    fn scrollbar_starts_tactile_and_expands_smoothly_on_mouse_hover_pen_hover_and_drag() {
        let ctx = make_ctx();
        let t = Tokens::dark();
        let id = Id::unique("test_tactile_bar");
        let rail = Rect::from_min_max(pos2(300.0, 0.0), pos2(320.0, 400.0));
        let make_spec =
            |pen_mode: bool, pen_hover_pos: Option<Pos2>, pen_in_contact: bool| ScrollBarSpec {
                id,
                axis: ScrollAxis::Vertical,
                rail_rect: rail,
                viewport_size: 400.0,
                content_size: 2000.0,
                current_offset: 0.0,
                interactive: true,
                pen_mode,
                touch_mode: false,
                pen_hover_pos,
                pen_in_contact,
                contrast_halo: false,
                edge_inset: 2.0,
                max_hit_thickness: None,
                variant: ScrollBarVariant::Standard,
            };

        // 1. Starts already tactile at rest (never 2px!).
        let rest = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                time: Some(0.0),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            },
            make_spec(false, None, false),
            &t,
        );
        assert!(
            (rest.width_px - REST_WIDTH_DESKTOP).abs() < 1e-3,
            "expected resting width {REST_WIDTH_DESKTOP}, got {}",
            rest.width_px
        );
        let rest_thumb = rest.thumb_rect.expect("resting thumb rect");
        assert!(
            (rest_thumb.width() - REST_WIDTH_DESKTOP).abs() < 1e-3,
            "rendered resting thumb width must match {REST_WIDTH_DESKTOP}, got {}",
            rest_thumb.width()
        );
        assert!(!rest.hovered && !rest.dragging);

        // 2. Mouse hover smoothly expands width strictly between rest and hover target, then settles.
        let mut prev_w = rest.width_px;
        let mut mid_w = rest.width_px;
        for step in 1..=25 {
            let out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                    time: Some(step as f64 * 0.016),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(314.0, 120.0))],
                    ..Default::default()
                },
                make_spec(false, None, false),
                &t,
            );
            assert!(
                out.width_px >= prev_w - 1e-4,
                "hover width must expand monotonically"
            );
            if step == 3 {
                mid_w = out.width_px;
            }
            prev_w = out.width_px;
        }
        assert!(
            mid_w > REST_WIDTH_DESKTOP + 0.5 && mid_w < HOVER_WIDTH_DESKTOP - 0.1,
            "expected smooth intermediate expansion, got {mid_w}"
        );
        assert!(
            (prev_w - HOVER_WIDTH_DESKTOP).abs() < 0.05,
            "expected settled hover width {HOVER_WIDTH_DESKTOP}, got {prev_w}"
        );

        // 3. Pen hover via last_pen_pos expands even without mouse PointerMoved,
        // and expands cleanly past mouse hover to pen hover width.
        let mut pen_w = prev_w;
        for step in 26..=55 {
            let out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                    time: Some(step as f64 * 0.016),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(40.0, 40.0))],
                    ..Default::default()
                },
                make_spec(true, Some(pos2(312.0, 140.0)), false),
                &t,
            );
            pen_w = out.width_px;
        }
        assert!(
            (pen_w - HOVER_WIDTH_PEN_TOUCH).abs() < 0.05,
            "expected settled pen hover width {HOVER_WIDTH_PEN_TOUCH}, got {pen_w}"
        );

        // 4. Pen in contact passing over the rail without grabbing does NOT bloom.
        let mut contact_w = pen_w;
        for step in 56..=95 {
            let out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                    time: Some(step as f64 * 0.016),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(40.0, 40.0))],
                    ..Default::default()
                },
                make_spec(true, Some(pos2(312.0, 140.0)), true),
                &t,
            );
            contact_w = out.width_px;
        }
        assert!(
            (contact_w - REST_WIDTH_PEN_TOUCH).abs() < 0.1,
            "expected pen contact pass-over to settle to {REST_WIDTH_PEN_TOUCH}, got {contact_w}"
        );

        // 5. Clicking and dragging expands to drag width and returns accurate scrolled offset.
        let mut drag_out = ScrollBarOutcome::default();
        let down_out = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                time: Some(96.0 * 0.016),
                predicted_dt: 0.016,
                events: vec![
                    egui::Event::PointerMoved(pos2(314.0, 200.0)),
                    egui::Event::PointerButton {
                        pos: pos2(314.0, 200.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            make_spec(false, None, false),
            &t,
        );
        assert!(down_out.dragging);
        let jumped_offset = down_out.new_offset.expect("track click must jump offset");
        assert!(
            jumped_offset > 400.0 && jumped_offset < 1200.0,
            "got {jumped_offset}"
        );

        for step in 97..=125 {
            drag_out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                    time: Some(step as f64 * 0.016),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(314.0, 380.0))],
                    ..Default::default()
                },
                make_spec(false, None, false),
                &t,
            );
        }
        assert!(drag_out.dragging);
        assert!(
            (drag_out.width_px - DRAG_WIDTH_DESKTOP).abs() < 0.05,
            "expected drag width {DRAG_WIDTH_DESKTOP}, got {}",
            drag_out.width_px
        );
        assert!(
            drag_out.new_offset.unwrap_or(0.0) > 1400.0,
            "expected dragging near bottom to approach max_offset 1600, got {:?}",
            drag_out.new_offset
        );
    }

    #[test]
    fn global_scroll_style_matches_tactile_baseline() {
        let ctx = make_ctx();
        let style = ctx.style_of(egui::Theme::Dark);
        assert!(style.spacing.scroll.floating);
        assert!(style.spacing.scroll.floating_allocated_width.abs() < 1e-4);
        assert!(!needs_global_scroll_style(&style.spacing.scroll));
        assert!((style.spacing.scroll.floating_width - GLOBAL_REST_WIDTH).abs() < 1e-3);
        assert!((style.spacing.scroll.bar_width - GLOBAL_BAR_WIDTH).abs() < 1e-3);
        assert!((style.spacing.scroll.handle_min_length - MIN_THUMB_LEN_DESKTOP).abs() < 1e-3);
        assert!(
            (style.spacing.scroll.dormant_handle_opacity - DORMANT_HANDLE_OPACITY).abs() < 1e-3
        );
        assert!(style.spacing.scroll.dormant_handle_opacity < 0.3);
    }

    #[test]
    fn gutter_hit_cap_and_soft_theme_paint_apply_across_variants() {
        use papercraft_color::Color;
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};

        let ctx = make_ctx();
        let t = Tokens::for_theme_with_infinite(
            UiTheme::Light,
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#B81A6B").unwrap()),
                tint_intensity: 85.0,
                ..InfiniteThemeConfig::default()
            },
        );
        let rail = Rect::from_min_max(pos2(300.0, 0.0), pos2(318.0, 400.0));
        let capped = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                time: Some(0.0),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            },
            ScrollBarSpec {
                id: Id::unique("test_capped_gutter_bar"),
                axis: ScrollAxis::Vertical,
                rail_rect: rail,
                viewport_size: 400.0,
                content_size: 1600.0,
                current_offset: 0.0,
                interactive: true,
                pen_mode: false,
                touch_mode: true,
                pen_hover_pos: None,
                pen_in_contact: false,
                contrast_halo: false,
                edge_inset: 2.0,
                max_hit_thickness: Some(11.0),
                variant: ScrollBarVariant::Standard,
            },
            &t,
        );
        let hit = capped.hit_rect.expect("capped hit rect");
        assert!(
            (hit.width() - 11.0).abs() < 1e-3,
            "expected hit width capped to 11.0, got {}",
            hit.width()
        );

        let mut header_rect_fills = Vec::new();
        let full = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0))),
                time: Some(0.016),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            },
            |ui| {
                let _ = render_scrollbar(
                    ui,
                    ScrollBarSpec {
                        id: Id::unique("test_header_slim_hbar"),
                        axis: ScrollAxis::Horizontal,
                        rail_rect: Rect::from_min_max(pos2(0.0, 42.0), pos2(240.0, 50.0)),
                        viewport_size: 240.0,
                        content_size: 640.0,
                        current_offset: 0.0,
                        interactive: true,
                        pen_mode: false,
                        touch_mode: true,
                        pen_hover_pos: None,
                        pen_in_contact: false,
                        contrast_halo: false,
                        edge_inset: 1.0,
                        max_hit_thickness: Some(8.0),
                        variant: ScrollBarVariant::HeaderSlim,
                    },
                    &t,
                );
            },
        );
        for clipped in &full.shapes {
            if let egui::Shape::Rect(r) = &clipped.shape {
                header_rect_fills.push(r.fill);
            }
        }
        full.drop_without_applying_deltas();
        assert!(
            header_rect_fills.contains(&t.header_fg.gamma_multiply(0.26)),
            "HeaderSlim scrollbar must paint softly from header_fg, got {header_rect_fills:?}"
        );
    }

    fn run_scrollbar_frame_with_repaint(
        ctx: &egui::Context,
        raw_input: RawInput,
        spec: ScrollBarSpec,
        t: &Tokens,
    ) -> (ScrollBarOutcome, Option<Duration>) {
        let mut out = ScrollBarOutcome::default();
        let full = ctx.run_ui(raw_input, |ui| {
            out = render_scrollbar(ui, spec, t);
        });
        let repaint_delay = full
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|o| o.repaint_delay);
        full.drop_without_applying_deltas();
        (out, repaint_delay)
    }

    #[test]
    fn scrollbar_relaxes_smoothly_on_hover_exit_after_idle_and_reverses_without_jumping() {
        let ctx = make_ctx();
        let t = Tokens::dark();
        let id = Id::unique("test_hover_exit_bar");
        let rail = Rect::from_min_max(pos2(300.0, 0.0), pos2(320.0, 400.0));
        let spec = ScrollBarSpec {
            id,
            axis: ScrollAxis::Vertical,
            rail_rect: rail,
            viewport_size: 400.0,
            content_size: 2000.0,
            current_offset: 0.0,
            interactive: true,
            pen_mode: false,
            touch_mode: false,
            pen_hover_pos: None,
            pen_in_contact: false,
            contrast_halo: true,
            edge_inset: 2.0,
            max_hit_thickness: None,
            variant: ScrollBarVariant::Standard,
        };
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0)));

        // Initialize at rest, then hover until settled.
        let _ = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: screen,
                time: Some(0.0),
                predicted_dt: 0.016,
                ..Default::default()
            },
            spec,
            &t,
        );
        let mut hovered_w = REST_WIDTH_DESKTOP;
        for step in 1..=15 {
            let out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: screen,
                    time: Some(f64::from(step) * 0.016),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(314.0, 120.0))],
                    ..Default::default()
                },
                spec,
                &t,
            );
            hovered_w = out.width_px;
        }
        assert!(
            (hovered_w - HOVER_WIDTH_DESKTOP).abs() < 1e-3,
            "expected settled hover width {HOVER_WIDTH_DESKTOP}, got {hovered_w}"
        );

        // Sit idle for 3 seconds while hovered, then move pointer off the scrollbar.
        let exit_start_t = 3.24;
        let (exit_first, first_delay) = run_scrollbar_frame_with_repaint(
            &ctx,
            RawInput {
                screen_rect: screen,
                time: Some(exit_start_t),
                predicted_dt: 0.016,
                events: vec![egui::Event::PointerMoved(pos2(40.0, 120.0))],
                ..Default::default()
            },
            spec,
            &t,
        );
        assert!(!exit_first.hovered);
        assert_eq!(first_delay, Some(Duration::ZERO));
        assert!(
            exit_first.width_px > REST_WIDTH_DESKTOP + 2.0
                && exit_first.width_px < HOVER_WIDTH_DESKTOP - 0.1,
            "idle hover-exit must ease without jumping, got {}",
            exit_first.width_px
        );

        // Continue relaxing monotonically until settled at rest width.
        let mut prev_w = exit_first.width_px;
        for step in 1..=16 {
            let out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: screen,
                    time: Some(exit_start_t + f64::from(step) * 0.016),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(40.0, 120.0))],
                    ..Default::default()
                },
                spec,
                &t,
            );
            assert!(
                out.width_px <= prev_w + 1e-4,
                "hover-exit width must shrink monotonically: prev={prev_w}, next={}",
                out.width_px
            );
            prev_w = out.width_px;
        }
        assert!(
            (prev_w - REST_WIDTH_DESKTOP).abs() < 1e-3,
            "expected settled rest width {REST_WIDTH_DESKTOP}, got {prev_w}"
        );

        // Re-hover until settled, partially exit, then immediately re-enter hover.
        let mut t_cursor = exit_start_t + 0.5;
        for _ in 0..14 {
            t_cursor += 0.016;
            let _ = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: screen,
                    time: Some(t_cursor),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(314.0, 120.0))],
                    ..Default::default()
                },
                spec,
                &t,
            );
        }
        let mut mid_exit_w = HOVER_WIDTH_DESKTOP;
        for _ in 0..3 {
            t_cursor += 0.016;
            let out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: screen,
                    time: Some(t_cursor),
                    predicted_dt: 0.016,
                    events: vec![egui::Event::PointerMoved(pos2(40.0, 120.0))],
                    ..Default::default()
                },
                spec,
                &t,
            );
            mid_exit_w = out.width_px;
        }
        assert!(mid_exit_w > REST_WIDTH_DESKTOP + 0.5 && mid_exit_w < HOVER_WIDTH_DESKTOP - 0.5);

        t_cursor += 0.016;
        let reenter = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: screen,
                time: Some(t_cursor),
                predicted_dt: 0.016,
                events: vec![egui::Event::PointerMoved(pos2(314.0, 120.0))],
                ..Default::default()
            },
            spec,
            &t,
        );
        assert!(
            reenter.width_px > mid_exit_w && reenter.width_px < HOVER_WIDTH_DESKTOP,
            "mid-exit reversal must resume smoothly from {mid_exit_w}, got {}",
            reenter.width_px
        );
    }

    #[test]
    fn scrollbar_scroll_hold_expires_on_wall_clock_wakeup_and_ignores_duplicate_same_time_passes() {
        let ctx = make_ctx();
        let t = Tokens::dark();
        let id = Id::unique("test_scroll_hold_wall_clock_bar");
        let rail = Rect::from_min_max(pos2(300.0, 0.0), pos2(320.0, 400.0));
        let make_spec = |offset: f32| ScrollBarSpec {
            id,
            axis: ScrollAxis::Vertical,
            rail_rect: rail,
            viewport_size: 400.0,
            content_size: 2000.0,
            current_offset: offset,
            interactive: true,
            pen_mode: false,
            touch_mode: false,
            pen_hover_pos: None,
            pen_in_contact: false,
            contrast_halo: false,
            edge_inset: 2.0,
            max_hit_thickness: None,
            variant: ScrollBarVariant::Standard,
        };
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 500.0)));

        let _ = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: screen,
                time: Some(0.0),
                predicted_dt: 0.016,
                ..Default::default()
            },
            make_spec(0.0),
            &t,
        );

        // Trigger a scroll offset jump at t = 0.05s, then verify duplicate pass at same timestamp.
        let scroll_t = 0.05;
        let first_pass = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: screen,
                time: Some(scroll_t),
                predicted_dt: 0.016,
                ..Default::default()
            },
            make_spec(240.0),
            &t,
        );
        let duplicate_pass = run_scrollbar_frame(
            &ctx,
            RawInput {
                screen_rect: screen,
                time: Some(scroll_t),
                predicted_dt: 0.016,
                ..Default::default()
            },
            make_spec(240.0),
            &t,
        );
        assert!(
            (duplicate_pass.width_px - first_pass.width_px).abs() < 1e-5,
            "duplicate pass with same timestamp must not double-step animation"
        );

        // Settle to scroll-active width while still inside SCROLL_HOLD_DURATION_S.
        let mut hold_delay = None;
        let mut active_w = first_pass.width_px;
        for step in 1..=12 {
            let (out, delay) = run_scrollbar_frame_with_repaint(
                &ctx,
                RawInput {
                    screen_rect: screen,
                    time: Some(scroll_t + f64::from(step) * 0.016),
                    predicted_dt: 0.016,
                    ..Default::default()
                },
                make_spec(240.0),
                &t,
            );
            active_w = out.width_px;
            hold_delay = delay;
        }
        assert!(
            (active_w - SCROLL_ACTIVE_WIDTH_DESKTOP).abs() < 1e-3,
            "expected scroll-active width {SCROLL_ACTIVE_WIDTH_DESKTOP}, got {active_w}"
        );
        assert!(
            hold_delay.is_some_and(|d| {
                d > Duration::ZERO && d <= Duration::from_secs_f32(SCROLL_HOLD_DURATION_S)
            }),
            "expected scheduled wall-clock hold wakeup, got {hold_delay:?}"
        );

        // Single wakeup after wall-clock hold deadline expires immediately (no multi-second stall).
        let wakeup_t = scroll_t + f64::from(SCROLL_HOLD_DURATION_S) + 0.02;
        let (wakeup_out, wakeup_delay) = run_scrollbar_frame_with_repaint(
            &ctx,
            RawInput {
                screen_rect: screen,
                time: Some(wakeup_t),
                predicted_dt: 0.016,
                ..Default::default()
            },
            make_spec(240.0),
            &t,
        );
        assert_eq!(wakeup_delay, Some(Duration::ZERO));
        assert!(
            wakeup_out.width_px < SCROLL_ACTIVE_WIDTH_DESKTOP - 0.1
                && wakeup_out.width_px > REST_WIDTH_DESKTOP + 0.5,
            "hold expiry wakeup must immediately start smooth relaxation, got {}",
            wakeup_out.width_px
        );

        let mut settled_w = wakeup_out.width_px;
        for step in 1..=14 {
            let out = run_scrollbar_frame(
                &ctx,
                RawInput {
                    screen_rect: screen,
                    time: Some(wakeup_t + f64::from(step) * 0.016),
                    predicted_dt: 0.016,
                    ..Default::default()
                },
                make_spec(240.0),
                &t,
            );
            settled_w = out.width_px;
        }
        assert!(
            (settled_w - REST_WIDTH_DESKTOP).abs() < 1e-3,
            "expected settled rest width {REST_WIDTH_DESKTOP} after hold expiry, got {settled_w}"
        );
    }
}

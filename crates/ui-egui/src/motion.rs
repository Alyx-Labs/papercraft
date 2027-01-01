//! Calm, standardized UI motion tokens, easing curves, and transition state machines
//! for PaperCraft (`papercraft-ui-egui`).
//!
//! Every screen switch, sidebar slide, modal fade/settle, tab cross-fade, page-turn
//! reveal, camera glide, and interactive hover highlight uses these shared constants
//! and helpers so transitions bring visual comfort without abrupt cuts or aggressive motion.

use egui::emath::GuiRounding as _;
use egui::{Color32, Context, Id, Rangef, Style, Ui, style::ScrollAnimation};
use papercraft_doc::{LibrarySortBy, LibraryViewMode};

use crate::AppScreen;
use crate::SettingsTab;
use crate::modal::ActiveModal;

/// Fast micro-interaction duration (hover states, selection highlights, tabs, page reveal).
pub const MICRO_DURATION_S: f32 = 0.14;

/// Standard button hover/focus/enabled transition duration (200ms).
pub const BUTTON_DURATION_S: f32 = 0.20;

/// Standard option switch, toggle, pill, and radio/checkbox selection duration (220ms).
pub const SWITCH_DURATION_S: f32 = 0.22;

/// Standard UI transition duration (sidebars, modals, global `egui` animation clock).
pub const STANDARD_DURATION_S: f32 = 0.20;

/// Slightly crisper modal dismissal duration so returning to the canvas feels immediate.
pub const MODAL_EXIT_DURATION_S: f32 = 0.16;

/// Crisp exit duration when transitioning directly from one modal dialog to another.
pub const MODAL_SWAP_EXIT_DURATION_S: f32 = 0.11;

/// Smooth step/tab/sub-flow transition duration inside modals.
pub const MODAL_FLOW_DURATION_S: f32 = 0.16;

/// Subtle horizontal glide (in logical points) when transitioning between modal flows.
pub const MODAL_FLOW_SLIDE_PX: f32 = 16.0;

/// Outgoing screen gentle fade into the studio surface before switching screens.
pub const SCREEN_EXIT_DURATION_S: f32 = 0.085;

/// Incoming screen soft reveal after switching screens.
pub const SCREEN_ENTER_DURATION_S: f32 = 0.145;

/// Smooth camera glide duration for discrete toolbar Fit and Zoom button actions.
pub const CAMERA_GLIDE_DURATION_S: f32 = 0.18;

/// Subtle page-switch sheet veil duration (visual softness without shifting coordinates).
pub const PAGE_FADE_DURATION_S: f32 = 0.14;

/// Smooth, lightweight reveal duration when a text block closes and renders LaTeX/`mhchem`.
pub const MATH_RENDER_REVEAL_DURATION_S: f32 = 0.28;

/// Crisp tactile press/release feedback duration (buttons, tiles, segments, toggles).
pub const PRESS_DURATION_S: f32 = 0.12;

/// Subtle vertical travel (in logical points) as a modal fades in or out.
pub const MODAL_SETTLE_OFFSET_Y: f32 = 10.0;

/// Subtle vertical travel (in logical points) as a floating popover fades in or out.
pub const POPOVER_SETTLE_OFFSET_Y: f32 = 6.0;

/// Subtle vertical travel (in logical points) as a status banner or toast fades in or out.
pub const BANNER_SETTLE_OFFSET_Y: f32 = -6.0;

/// Peak alpha of the modal backdrop dim overlay (Light theme).
pub const MODAL_BACKDROP_MAX_ALPHA: f32 = 92.0;

/// Peak alpha of the modal backdrop dim overlay (Dark theme).
pub const MODAL_BACKDROP_MAX_ALPHA_DARK: f32 = 145.0;

/// Calm delay before tooltips appear on hover.
pub const TOOLTIP_DELAY_S: f32 = 0.40;

/// Grace window keeping tooltips responsive while moving across adjacent controls.
pub const TOOLTIP_GRACE_S: f32 = 0.16;

/// Fade-out duration for erased-stroke ghost trails on the canvas.
pub const ERASE_GHOST_DURATION_S: f32 = 0.15;

/// Lifetime of fading laser pointer ribbon trails on the canvas.
pub const LASER_TRAIL_LIFETIME_S: f32 = 2.2;

/// One-shot settle duration for shape-snap recognition feedback on the canvas.
pub const SNAP_FEEDBACK_DURATION_S: f32 = 0.22;

/// Upper bound on a single frame's delta-time so hitches or wakeups never snap transitions.
pub const MAX_FRAME_DT_S: f32 = 0.10;

/// Returns the shared modal backdrop peak alpha for the active Light or Dark theme.
#[inline]
pub const fn backdrop_max_alpha(is_dark: bool) -> u8 {
    if is_dark {
        MODAL_BACKDROP_MAX_ALPHA_DARK as u8
    } else {
        MODAL_BACKDROP_MAX_ALPHA as u8
    }
}

/// Clamps `x` to `[0.0, 1.0]`, replacing `NaN` or `Infinity` with `0.0`.
#[inline]
pub fn clamp01(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Sanitizes a frame delta-time in seconds against negative, non-finite, or spiked values.
#[inline]
pub fn sanitize_dt(dt: f32) -> f32 {
    if dt.is_finite() && dt > 0.0 {
        dt.min(MAX_FRAME_DT_S)
    } else {
        0.0
    }
}

/// Calm cubic ease-out: responsive initial movement that settles softly with zero overshoot.
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

/// Standard UI button & option-switch easing (`cubic-bezier(0.4, 0.0, 0.2, 1.0)`).
///
/// Starts gently instead of jumping on frame 1, accelerates cleanly through the middle,
/// and settles softly with zero overshoot.
#[inline]
pub fn ease_standard(t: f32) -> f32 {
    let t = clamp01(t);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    // x(u) = 1.2u - 1.8u^2 + 1.6u^3 is strictly increasing on [0, 1] (x'(u) >= 0.525).
    // y(u) = 3u^2 - 2u^3.
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut u = t;
    for _ in 0..6 {
        let x = ((1.6 * u - 1.8) * u + 1.2) * u;
        let err = x - t;
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        if err.abs() <= 1e-6 {
            break;
        }
        let dx = (4.8 * u - 3.6) * u + 1.2;
        let next = u - err / dx.max(0.5);
        u = if next > lo && next < hi {
            next
        } else {
            0.5 * (lo + hi)
        };
    }
    smoothstep(u)
}

/// Symmetric smoothstep curve for gentle cross-dissolves.
#[inline]
pub fn smoothstep(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * (3.0 - 2.0 * t)
}

/// Linearly interpolates between `a` and `b` using `t` clamped to `[0.0, 1.0]`.
#[inline]
pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    let u = clamp01(t);
    a + (b - a) * u
}

/// Linearly interpolates between `a` and `b` (`f64`) using `t` clamped to `[0.0, 1.0]`.
#[inline]
pub fn lerp_f64(a: f64, b: f64, t: f64) -> f64 {
    let u = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    a + (b - a) * u
}

/// Smoothly interpolates two premultiplied `Color32` values without dark alpha halos.
#[inline]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, clamp01(t))
}

/// Advances `current` linearly toward `target` over `duration_s`, sanitized for hostile `dt`.
pub fn step_towards(current: f32, target: f32, dt: f32, duration_s: f32) -> f32 {
    let cur = clamp01(current);
    let tgt = clamp01(target);
    let dt = sanitize_dt(dt);
    if !duration_s.is_finite() || duration_s <= 0.0 {
        return tgt;
    }
    let step = dt / duration_s;
    if cur < tgt {
        (cur + step).min(tgt)
    } else if cur > tgt {
        (cur - step).max(tgt)
    } else {
        tgt
    }
}

/// Duration in seconds of horizontal rejection shake + error-tint feedback.
pub const REJECT_SHAKE_DURATION_S: f32 = 0.36;
/// Number of full horizontal oscillation cycles during a rejection shake.
pub const REJECT_SHAKE_CYCLES: f32 = 3.0;
/// Peak horizontal pixel displacement at the start of a rejection shake.
pub const REJECT_SHAKE_AMPLITUDE_PX: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
struct RejectShakeState {
    elapsed_s: f32,
    trigger_pass_nr: u64,
    last_step_pass_nr: u64,
}

fn reject_shake_storage_id(id: Id) -> Id {
    id.with("papercraft_reject_shake")
}

/// Samples a damped horizontal rejection shake at `elapsed_s` seconds.
///
/// Returns `Some((offset_px, tint_intensity))` while active, or `None` once finished.
pub fn reject_shake_sample(elapsed_s: f32) -> Option<(f32, f32)> {
    if !elapsed_s.is_finite() || elapsed_s < 0.0 || elapsed_s >= REJECT_SHAKE_DURATION_S {
        return None;
    }
    let p = clamp01(elapsed_s / REJECT_SHAKE_DURATION_S);
    let decay = 1.0 - p;
    let offset_px =
        (p * REJECT_SHAKE_CYCLES * std::f32::consts::TAU).sin() * REJECT_SHAKE_AMPLITUDE_PX * decay;
    Some((offset_px, decay))
}

/// Starts (or restarts) a horizontal rejection shake keyed by `id` in `ctx` temp state.
pub fn trigger_reject_shake(ctx: &Context, id: Id) {
    let key = reject_shake_storage_id(id);
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        d.insert_temp(
            key,
            RejectShakeState {
                elapsed_s: 0.0,
                trigger_pass_nr: pass,
                last_step_pass_nr: pass,
            },
        );
    });
    ctx.request_repaint();
}

/// Clears any active rejection shake for `id`.
pub fn clear_reject_shake(ctx: &Context, id: Id) {
    let key = reject_shake_storage_id(id);
    ctx.data_mut(|d| {
        d.remove::<RejectShakeState>(key);
    });
}

/// Returns `true` if `id` currently has an active rejection shake.
pub fn is_reject_shaking(ctx: &Context, id: Id) -> bool {
    let key = reject_shake_storage_id(id);
    ctx.data(|d| d.get_temp::<RejectShakeState>(key))
        .is_some_and(|st| st.elapsed_s.is_finite() && st.elapsed_s < REJECT_SHAKE_DURATION_S)
}

/// Advances and samples an active rejection shake for `id`, returning `(offset_px, tint)`.
///
/// Calling this multiple times within the same `egui` pass advances elapsed time at most once.
pub fn step_reject_shake(ctx: &Context, id: Id) -> Option<(f32, f32)> {
    let key = reject_shake_storage_id(id);
    let state = ctx.data(|d| d.get_temp::<RejectShakeState>(key))?;
    let pass = ctx.cumulative_pass_nr();
    let dt = sanitize_dt(ctx.input(|i| i.stable_dt));
    let elapsed_s = if pass == state.last_step_pass_nr || pass == state.trigger_pass_nr {
        state.elapsed_s
    } else {
        state.elapsed_s + dt
    };
    let Some(sample) = reject_shake_sample(elapsed_s) else {
        clear_reject_shake(ctx, id);
        return None;
    };
    ctx.data_mut(|d| {
        d.insert_temp(
            key,
            RejectShakeState {
                elapsed_s,
                trigger_pass_nr: state.trigger_pass_nr,
                last_step_pass_nr: pass,
            },
        );
    });
    ctx.request_repaint();
    Some(sample)
}

/// Tints `(fill, border, foreground)` colors toward the theme's danger palette.
pub fn lerp_reject_colors(
    fill: Color32,
    border: Color32,
    fg: Color32,
    t: &crate::theme::Tokens,
    intensity: f32,
) -> (Color32, Color32, Color32) {
    let k = clamp01(intensity);
    if k <= 0.001 {
        return (fill, border, fg);
    }
    (
        lerp_color(fill, t.danger_bg, k),
        lerp_color(border, t.danger_border, k),
        lerp_color(fg, t.danger_fg, k),
    )
}

/// Applies PaperCraft's calm motion timing to `egui`'s global `Style`.
pub fn apply_motion_style(style: &mut Style) {
    style.animation_time = STANDARD_DURATION_S;
    style.scroll_animation = ScrollAnimation::new(1100.0, Rangef::new(0.10, 0.24));
    style.interaction.tooltip_delay = TOOLTIP_DELAY_S;
    style.interaction.tooltip_grace_time = TOOLTIP_GRACE_S;
    crate::scrollbar::apply_global_scroll_style(style);
}

/// Returns a smooth `[0.0, 1.0]` factor for hover and focus states using standard button easing.
#[inline]
pub fn hover_factor(ctx: &Context, id: Id, active: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, active, BUTTON_DURATION_S, ease_standard)
}

/// Returns a smooth `[0.0, 1.0]` factor for button state transitions using standard easing.
#[inline]
pub fn button_factor(ctx: &Context, id: Id, active: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, active, BUTTON_DURATION_S, ease_standard)
}

/// Returns a smooth `[0.0, 1.0]` factor for option switches, toggles, checkboxes, and selections.
#[inline]
pub fn select_factor(ctx: &Context, id: Id, selected: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, selected, SWITCH_DURATION_S, ease_standard)
}

/// Returns a grounded `[0.0, 1.0]` factor for tactile pointer-down press feedback.
#[inline]
pub fn press_factor(ctx: &Context, id: Id, pressed: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, pressed, PRESS_DURATION_S, ease_standard)
}

/// Returns a smooth `[0.0, 1.0]` factor for enabled/disabled visual transitions.
#[inline]
pub fn enabled_factor(ctx: &Context, id: Id, enabled: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, enabled, BUTTON_DURATION_S, ease_standard)
}

/// Returns the previous frame's hover flag for `id`, records `hovered_now`, and schedules
/// a repaint whenever hover state flips so 1-frame-lagged hover callers never go stale.
pub fn update_hover_flag(ctx: &Context, id: Id, hovered_now: bool) -> bool {
    let stored = ctx.data(|d| d.get_temp::<bool>(id));
    let prev = stored.unwrap_or(hovered_now);
    if stored != Some(hovered_now) {
        ctx.data_mut(|d| d.insert_temp(id, hovered_now));
        if stored.is_some() {
            ctx.request_repaint();
        }
    }
    prev
}

/// Returns a frame-rate-independent exponential smoothing step toward `target`.
pub fn smooth_damp_f32(current: f32, target: f32, rate: f32, dt: f32) -> f32 {
    if !target.is_finite() {
        return if current.is_finite() { current } else { 0.0 };
    }
    if !current.is_finite() || !rate.is_finite() || rate <= 0.0 {
        return target;
    }
    let dt = sanitize_dt(dt);
    if dt <= 0.0 {
        return current;
    }
    let k = 1.0 - (-rate * dt).exp();
    current + (target - current) * clamp01(k)
}

#[derive(Clone, Copy, Debug)]
struct EasedScalarState {
    start: f32,
    current: f32,
    target: f32,
    progress: f32,
    last_pass_nr: u64,
}

/// Smoothly interpolates a scalar value toward `target` over `duration_s` using
/// [`ease_out_cubic`], deduplicating steps within a single `egui` pass.
///
/// Initializes immediately to `target` on first observation so controls never fly in from `0.0`.
pub fn eased_value(ctx: &Context, id: Id, target: f32, duration_s: f32) -> f32 {
    eased_value_with_easing(ctx, id, target, duration_s, ease_out_cubic)
}

/// Smoothly interpolates a scalar value toward `target` over `duration_s` using a caller-supplied
/// easing curve, deduplicating steps within a single `egui` pass.
///
/// Initializes immediately to `target` on first observation so controls never fly in from `0.0`.
pub fn eased_value_with_easing(
    ctx: &Context,
    id: Id,
    target: f32,
    duration_s: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    if !target.is_finite() {
        return 0.0;
    }
    if !duration_s.is_finite() || duration_s <= 0.0 {
        reset_eased_value(ctx, id, target);
        return target;
    }
    let pass = ctx.cumulative_pass_nr();
    let dt = sanitize_dt(ctx.input(|i| i.stable_dt));
    let next = match ctx.data(|d| d.get_temp::<EasedScalarState>(id)) {
        None => EasedScalarState {
            start: target,
            current: target,
            target,
            progress: 1.0,
            last_pass_nr: pass,
        },
        Some(mut st) => {
            if !st.current.is_finite() || !st.target.is_finite() {
                st = EasedScalarState {
                    start: target,
                    current: target,
                    target,
                    progress: 1.0,
                    last_pass_nr: pass,
                };
            } else if (st.target - target).abs() > 1e-4 {
                if (st.current - target).abs() <= 1e-4 {
                    st.start = target;
                    st.current = target;
                    st.target = target;
                    st.progress = 1.0;
                    st.last_pass_nr = pass;
                } else {
                    st.start = st.current;
                    st.target = target;
                    st.progress = 0.0;
                    st.last_pass_nr = pass;
                }
            } else if st.progress < 1.0 && st.last_pass_nr != pass {
                st.progress = step_towards(st.progress, 1.0, dt, duration_s);
                let eased = clamp01(easing(st.progress));
                st.current = if st.progress >= 1.0 {
                    st.target
                } else {
                    lerp_f32(st.start, st.target, eased)
                };
                st.last_pass_nr = pass;
            }
            st
        }
    };
    ctx.data_mut(|d| d.insert_temp(id, next));
    if next.progress < 1.0 {
        ctx.request_repaint();
    }
    next.current
}

/// Immediately sets the stored state for [`eased_value`] without animating from stale history.
pub fn reset_eased_value(ctx: &Context, id: Id, value: f32) {
    let v = if value.is_finite() { value } else { 0.0 };
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            EasedScalarState {
                start: v,
                current: v,
                target: v,
                progress: 1.0,
                last_pass_nr: pass,
            },
        );
    });
}

/// Computes a smooth border `Stroke` for single-line text inputs on hover and focus.
pub fn focus_stroke(
    ctx: &Context,
    id: Id,
    hovered: bool,
    focused: bool,
    t: &crate::theme::Tokens,
) -> egui::Stroke {
    let hover_t = hover_factor(ctx, id.with("hov"), hovered && !focused);
    let focus_t = hover_factor(ctx, id.with("foc"), focused);
    let hover_border = lerp_color(t.border, t.text_muted.gamma_multiply(0.65), 0.7);
    let rest_c = lerp_color(t.border, hover_border, hover_t);
    let color = lerp_color(rest_c, t.accent, focus_t);
    egui::Stroke::new(lerp_f32(1.0, 1.5, focus_t), color)
}

#[derive(Clone, Copy, Debug)]
struct PopoverAnimState {
    reveal: f32,
    sizing_pending: bool,
    was_open: bool,
    last_pass_nr: u64,
}

/// Frame parameters emitted by [`step_popover_transition`] for floating `egui::Area` popovers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverFrame {
    /// True while the popover should still be drawn (open, sizing, or fading out).
    pub visible: bool,
    /// True only while logically open (blocks stray clicks while fading shut).
    pub interactive: bool,
    /// True on the very first open frame so callers can measure natural height at zero opacity.
    pub sizing_pass: bool,
    /// Eased `[0.0, 1.0]` opacity factor.
    pub opacity: f32,
    /// Normalized `[0.0, 1.0]` progress toward open (`0.0` closed, `1.0` settled open).
    pub progress: f32,
}

impl PopoverFrame {
    /// Returns a subtle anchor-relative settle offset in logical points.
    ///
    /// Pass `direction = 1.0` when the popover sits below its anchor (slides up into place),
    /// or `-1.0` when above its anchor (slides down into place).
    #[inline]
    pub fn settle_offset_y(self, direction: f32) -> f32 {
        let dir = if direction.is_finite() {
            direction.signum()
        } else {
            1.0
        };
        dir * POPOVER_SETTLE_OFFSET_Y * (1.0 - self.opacity)
    }
}

/// Drives smooth enter/exit fade, subtle settle, and frame-1 sizing stability for any popover.
///
/// Always pair with `.fade_in(false)` on the popover's `egui::Area`.
pub fn step_popover_transition(ctx: &Context, id: Id, open: bool) -> PopoverFrame {
    let key = id.with("papercraft_popover_anim");
    let pass = ctx.cumulative_pass_nr();
    let dt = sanitize_dt(ctx.input(|i| i.stable_dt));
    let mut st = ctx
        .data(|d| d.get_temp::<PopoverAnimState>(key))
        .unwrap_or(PopoverAnimState {
            reveal: 0.0,
            sizing_pending: false,
            was_open: false,
            last_pass_nr: pass,
        });

    let same_pass = st.last_pass_nr == pass;
    let mut sizing_pass = false;

    if open {
        if !st.was_open && st.reveal <= 0.001 {
            st.sizing_pending = true;
            st.reveal = 0.0;
            sizing_pass = true;
        } else if st.sizing_pending {
            if same_pass {
                sizing_pass = true;
            } else {
                st.sizing_pending = false;
                st.reveal = step_towards(st.reveal, 1.0, dt, MICRO_DURATION_S);
            }
        } else if !same_pass {
            st.reveal = step_towards(st.reveal, 1.0, dt, MICRO_DURATION_S);
        }
        st.was_open = true;
    } else {
        st.sizing_pending = false;
        st.was_open = false;
        if !same_pass && st.reveal > 0.0 {
            st.reveal = step_towards(st.reveal, 0.0, dt, MICRO_DURATION_S);
        }
    }
    st.last_pass_nr = pass;

    if !open && st.reveal <= 0.001 {
        ctx.data_mut(|d| d.remove::<PopoverAnimState>(key));
        return PopoverFrame {
            visible: false,
            interactive: false,
            sizing_pass: false,
            opacity: 0.0,
            progress: 0.0,
        };
    }

    ctx.data_mut(|d| d.insert_temp(key, st));
    if st.sizing_pending || (open && st.reveal < 1.0) || (!open && st.reveal > 0.0) {
        ctx.request_repaint();
    }
    let opacity = if sizing_pass {
        0.0
    } else {
        ease_out_cubic(st.reveal)
    };
    PopoverFrame {
        visible: true,
        interactive: open && !sizing_pass,
        sizing_pass,
        opacity,
        progress: clamp01(st.reveal),
    }
}

/// Immediately clears any cached popover exit animation for `id`.
pub fn clear_popover_transition(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.remove::<PopoverAnimState>(id.with("papercraft_popover_anim")));
}

#[derive(Clone, Debug)]
struct BannerSlotState<T> {
    rendered: Option<T>,
    progress: f32,
    last_pass_nr: u64,
}

/// Frame payload emitted by [`step_banner_slot`] for smooth enter/exit status banners.
#[derive(Clone, Debug)]
pub struct BannerFrame<T> {
    pub value: T,
    pub interactive: bool,
    pub opacity: f32,
    pub offset_y: f32,
    pub progress: f32,
}

/// Smoothly fades a transient banner payload in and out, retaining the last `T` value
/// during exit so dismissing an alert or finishing an import never vanishes in 1 frame.
pub fn step_banner_slot<T: Clone + PartialEq + Send + Sync + 'static>(
    ctx: &Context,
    id: Id,
    target: Option<T>,
) -> Option<BannerFrame<T>> {
    let key = id.with("papercraft_banner_slot");
    let pass = ctx.cumulative_pass_nr();
    let dt = sanitize_dt(ctx.input(|i| i.stable_dt));
    let had_state = ctx
        .data(|d| d.get_temp::<BannerSlotState<T>>(key))
        .is_some();
    let mut st = ctx
        .data(|d| d.get_temp::<BannerSlotState<T>>(key))
        .unwrap_or(BannerSlotState {
            rendered: None,
            progress: 0.0,
            last_pass_nr: pass,
        });
    let same_pass = had_state && st.last_pass_nr == pass;
    let interactive = target.is_some();

    match target {
        Some(next) => {
            if st.rendered.as_ref() != Some(&next) {
                st.rendered = Some(next);
            }
            if !same_pass {
                st.progress = step_towards(st.progress, 1.0, dt, MICRO_DURATION_S);
            }
        }
        None => {
            if st.rendered.is_some() && !same_pass {
                st.progress = step_towards(st.progress, 0.0, dt, MODAL_EXIT_DURATION_S);
                if st.progress <= 0.0 {
                    st.rendered = None;
                }
            }
        }
    }
    st.last_pass_nr = pass;

    if st.rendered.is_none() || (!interactive && st.progress <= 0.001) {
        ctx.data_mut(|d| d.remove::<BannerSlotState<T>>(key));
        return None;
    }

    let still_animating = (interactive && st.progress < 1.0) || (!interactive && st.progress > 0.0);
    if still_animating {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(key, st.clone()));
    let value = st.rendered?;
    let eased = if interactive {
        ease_out_cubic(st.progress)
    } else {
        smoothstep(st.progress)
    };
    Some(BannerFrame {
        value,
        interactive,
        opacity: eased,
        offset_y: BANNER_SETTLE_OFFSET_Y * (1.0 - eased),
        progress: clamp01(st.progress),
    })
}

#[derive(Clone, Debug)]
struct RevealKeyState<K> {
    last_key: K,
    progress: f32,
    last_pass_nr: u64,
}

/// Lightweight `ctx`-backed opacity reveal (`0.86 -> 1.0`) whenever `key` changes after
/// initial observation, avoiding extra fields on `ViewState`.
pub fn step_reveal_key<K: Clone + PartialEq + Send + Sync + 'static>(
    ctx: &Context,
    id: Id,
    key: K,
    duration_s: f32,
) -> f32 {
    let storage_id = id.with("papercraft_reveal_key");
    let pass = ctx.cumulative_pass_nr();
    let dt = sanitize_dt(ctx.input(|i| i.stable_dt));
    let next = match ctx.data(|d| d.get_temp::<RevealKeyState<K>>(storage_id)) {
        None => RevealKeyState {
            last_key: key,
            progress: 1.0,
            last_pass_nr: pass,
        },
        Some(mut st) => {
            if st.last_key != key {
                st.last_key = key;
                st.progress = 0.0;
                st.last_pass_nr = pass;
            } else if st.progress < 1.0 && st.last_pass_nr != pass {
                st.progress = step_towards(st.progress, 1.0, dt, duration_s);
                st.last_pass_nr = pass;
            }
            st
        }
    };
    let animating = next.progress < 1.0;
    let p = next.progress;
    ctx.data_mut(|d| d.insert_temp(storage_id, next));
    if animating {
        ctx.request_repaint();
    }
    reveal_opacity(p)
}

/// Returns a smooth `[0.0, 1.0]` factor synchronized with collapsible sidebars.
#[inline]
pub fn panel_reveal_factor(ctx: &Context, id: Id, open: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, open, STANDARD_DURATION_S, ease_out_cubic)
}

/// Computes soft content opacity during sidebar slide transitions without harsh clipping.
#[inline]
pub fn panel_content_opacity(reveal: f32) -> f32 {
    lerp_f32(0.30, 1.0, clamp01(reveal))
}

/// Paints a soft full-viewport studio-surface dissolve veil during screen switches.
///
/// Renders on a foreground layer when no modal is open so floating Editor chrome
/// (`context_tray`, `bottom_hud`, `color_dock`, `selection_popup`) dissolves uniformly
/// with the workspace instead of popping harshly above the veil.
pub fn paint_screen_veil_with_modal_guard(
    ui: &Ui,
    veil_alpha: f32,
    color: Color32,
    modal_visible: bool,
) {
    let alpha = clamp01(veil_alpha);
    if alpha <= 0.001 {
        return;
    }
    let ctx = ui.ctx();
    let viewport = crate::context_safe_viewport(ctx);
    let painter = if modal_visible {
        ui.painter().with_clip_rect(viewport)
    } else {
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("papercraft_screen_veil"),
        ))
        .with_clip_rect(ctx.content_rect())
    };
    let rect = if modal_visible {
        viewport
    } else {
        ctx.content_rect()
    };
    painter.rect_filled(rect, 0.0, color.gamma_multiply(alpha));
}

/// Paints a soft full-viewport studio-surface dissolve veil during screen switches.
pub fn paint_screen_veil(ui: &Ui, veil_alpha: f32, color: Color32) {
    paint_screen_veil_with_modal_guard(ui, veil_alpha, color, false);
}

/// Current stage of a top-level `Home` <-> `Editor` transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScreenPhase {
    Steady,
    Exiting { from: AppScreen, progress: f32 },
    Entering { progress: f32 },
}

/// Coordinates smooth, layout-conflict-free transitions between `Home` and `Editor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenTransition {
    pub rendered: AppScreen,
    pub phase: ScreenPhase,
}

impl Default for ScreenTransition {
    fn default() -> Self {
        Self::new(AppScreen::Home)
    }
}

impl ScreenTransition {
    pub const fn new(initial: AppScreen) -> Self {
        Self {
            rendered: initial,
            phase: ScreenPhase::Steady,
        }
    }

    /// Advances the screen transition toward `target` and returns `true` while animating.
    pub fn tick(&mut self, target: AppScreen, dt: f32) -> bool {
        let dt = sanitize_dt(dt);
        match self.phase {
            ScreenPhase::Steady => {
                if target != self.rendered {
                    self.phase = ScreenPhase::Exiting {
                        from: self.rendered,
                        progress: step_towards(0.0, 1.0, dt, SCREEN_EXIT_DURATION_S),
                    };
                    self.complete_exit_if_ready(target);
                }
            }
            ScreenPhase::Exiting { from, progress } => {
                if target == from {
                    let reversed = (1.0 - clamp01(progress)).clamp(0.0, 1.0);
                    self.rendered = from;
                    self.phase = ScreenPhase::Entering {
                        progress: step_towards(reversed, 1.0, dt, SCREEN_ENTER_DURATION_S),
                    };
                    self.complete_enter_if_ready();
                } else {
                    let next = step_towards(progress, 1.0, dt, SCREEN_EXIT_DURATION_S);
                    self.phase = ScreenPhase::Exiting {
                        from,
                        progress: next,
                    };
                    self.complete_exit_if_ready(target);
                }
            }
            ScreenPhase::Entering { progress } => {
                if target != self.rendered {
                    let veil = 1.0 - ease_out_cubic(progress);
                    self.phase = ScreenPhase::Exiting {
                        from: self.rendered,
                        progress: clamp01(veil),
                    };
                    self.complete_exit_if_ready(target);
                } else {
                    let next = step_towards(progress, 1.0, dt, SCREEN_ENTER_DURATION_S);
                    self.phase = ScreenPhase::Entering { progress: next };
                    self.complete_enter_if_ready();
                }
            }
        }
        self.is_animating()
    }

    fn complete_exit_if_ready(&mut self, target: AppScreen) {
        if let ScreenPhase::Exiting { progress, .. } = self.phase
            && progress >= 1.0
        {
            self.rendered = target;
            self.phase = ScreenPhase::Entering { progress: 0.0 };
        }
    }

    fn complete_enter_if_ready(&mut self) {
        if let ScreenPhase::Entering { progress } = self.phase
            && progress >= 1.0
        {
            self.phase = ScreenPhase::Steady;
        }
    }

    /// Opacity `[0.0, 1.0]` of the soft dissolve veil painted over the active screen.
    pub fn veil_alpha(&self) -> f32 {
        match self.phase {
            ScreenPhase::Steady => 0.0,
            ScreenPhase::Exiting { progress, .. } => smoothstep(progress),
            ScreenPhase::Entering { progress } => 1.0 - ease_out_cubic(progress),
        }
    }

    /// True during the brief outgoing fade so duplicate clicks are ignored cleanly.
    #[inline]
    pub fn is_exiting(&self) -> bool {
        matches!(self.phase, ScreenPhase::Exiting { .. })
    }

    #[inline]
    pub fn is_animating(&self) -> bool {
        !matches!(self.phase, ScreenPhase::Steady)
    }
}

/// Coordinates smooth fade-in and fade-out for optional overlays such as modals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotTransition<T: Copy + Eq> {
    pub rendered: Option<T>,
    pub progress: f32,
}

impl<T: Copy + Eq> Default for SlotTransition<T> {
    fn default() -> Self {
        Self {
            rendered: None,
            progress: 0.0,
        }
    }
}

impl<T: Copy + Eq> SlotTransition<T> {
    /// Advances toward `target`. When `sizing_pass` is true on first open, keeps progress at `0.0`
    /// so backdrop and modal fade in together on the first visible frame.
    pub fn advance(&mut self, target: Option<T>, dt: f32, sizing_pass: bool) -> bool {
        let step_dt = if sizing_pass { 0.0 } else { sanitize_dt(dt) };
        match (self.rendered, target) {
            (None, None) => {
                self.progress = 0.0;
                false
            }
            (None, Some(next)) => {
                self.rendered = Some(next);
                self.progress = step_towards(0.0, 1.0, step_dt, STANDARD_DURATION_S);
                true
            }
            (Some(cur), Some(next)) if cur == next => {
                self.progress = step_towards(self.progress, 1.0, step_dt, STANDARD_DURATION_S);
                self.progress < 1.0
            }
            (Some(_), next_target) => {
                let exit_duration = if next_target.is_some() {
                    MODAL_SWAP_EXIT_DURATION_S
                } else {
                    MODAL_EXIT_DURATION_S
                };
                self.progress = step_towards(self.progress, 0.0, sanitize_dt(dt), exit_duration);
                if self.progress <= 0.0 {
                    self.rendered = next_target;
                    self.progress = 0.0;
                    self.rendered.is_some()
                } else {
                    true
                }
            }
        }
    }
}

/// Tracks modal backdrop dimming independently of dialog-to-dialog content swaps
/// so transitioning `Modal A -> Modal B` keeps a continuous calm dim without flashing bright.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BackdropTransition {
    pub progress: f32,
}

impl BackdropTransition {
    /// Advances backdrop dimming toward `1.0` while any modal is visible (including across swaps),
    /// or smoothly back toward `0.0` when all modals are dismissed.
    pub fn advance(&mut self, any_modal_visible: bool, dt: f32, sizing_pass: bool) -> bool {
        let target = if any_modal_visible { 1.0 } else { 0.0 };
        let step_dt = if sizing_pass && any_modal_visible {
            0.0
        } else {
            sanitize_dt(dt)
        };
        let duration = if any_modal_visible {
            STANDARD_DURATION_S
        } else {
            MODAL_EXIT_DURATION_S
        };
        self.progress = step_towards(self.progress, target, step_dt, duration);
        (self.progress - target).abs() > f32::EPSILON
    }

    #[inline]
    pub fn eased(&self) -> f32 {
        ease_out_cubic(self.progress)
    }
}

/// Directional horizontal slide + opacity reveal for modal step, tab, and sub-flow changes.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowTransition<K> {
    pub last_key: Option<K>,
    pub last_order: Option<isize>,
    pub progress: f32,
    pub direction: f32,
}

impl<K> Default for FlowTransition<K> {
    fn default() -> Self {
        Self {
            last_key: None,
            last_order: None,
            progress: 1.0,
            direction: 0.0,
        }
    }
}

impl<K: PartialEq> FlowTransition<K> {
    /// Clears tracked flow state (typically when a modal closes).
    pub fn reset(&mut self) {
        self.last_key = None;
        self.last_order = None;
        self.progress = 1.0;
        self.direction = 0.0;
    }

    /// Synchronizes immediately to `key` without starting a slide or fade.
    pub fn sync(&mut self, key: K, order: isize) {
        self.last_key = Some(key);
        self.last_order = Some(order);
        self.progress = 1.0;
        self.direction = 0.0;
    }

    /// Advances toward settled state (`1.0`), restarting cleanly whenever `key` changes after
    /// an initial observation. Forward order changes glide in from the right; backward from the left.
    pub fn advance(&mut self, key: K, order: isize, dt: f32) -> bool {
        if self.last_key.as_ref().is_some_and(|prev| prev != &key) {
            let dir = match self.last_order {
                Some(prev_order) if order > prev_order => 1.0,
                Some(prev_order) if order < prev_order => -1.0,
                _ => 1.0,
            };
            self.progress = 0.0;
            self.direction = dir;
        }
        self.last_key = Some(key);
        self.last_order = Some(order);
        self.progress = step_towards(self.progress, 1.0, dt, MODAL_FLOW_DURATION_S);
        if self.progress >= 1.0 {
            self.direction = 0.0;
            false
        } else {
            true
        }
    }

    #[inline]
    pub fn opacity(&self) -> f32 {
        lerp_f32(0.78, 1.0, ease_out_cubic(self.progress))
    }

    #[inline]
    pub fn offset_x(&self) -> f32 {
        let settled = ease_out_cubic(self.progress);
        self.direction * MODAL_FLOW_SLIDE_PX * (1.0 - settled)
    }
}

/// Smoothly expands or collapses inline secondary UI using an animated height slot,
/// opacity crossfade, and child clipping so drawers inside modals open and close smoothly.
pub fn animated_collapse(
    ui: &mut Ui,
    id: Id,
    open: bool,
    fallback_h: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    animated_collapse_with_duration(ui, id, open, fallback_h, STANDARD_DURATION_S, add_contents);
}

/// Smoothly expands or collapses inline secondary UI over `duration_s` using an animated height
/// slot, opacity crossfade, and child clipping.
pub fn animated_collapse_with_duration(
    ui: &mut Ui,
    id: Id,
    open: bool,
    fallback_h: f32,
    duration_s: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let reveal = ui
        .ctx()
        .animate_bool_with_time_and_easing(id, open, duration_s, ease_out_cubic);
    if !open && reveal <= 0.001 {
        return;
    }

    let height_id = id.with("collapse_h");
    let cached_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(height_id))
        .filter(|h| h.is_finite() && *h > 1.0);

    let content_scope_id = id.with("collapse_content");

    // When settled open (including frame 1 if initially open), lay out directly at natural
    // height so tests and parent cards always measure exact unclipped bounds.
    if open && reveal >= 0.999 {
        let resp = ui.scope_builder(egui::UiBuilder::new().scope_id(content_scope_id), |ui| {
            add_contents(ui);
        });
        let natural_h = resp.response.rect.height();
        if natural_h.is_finite() && natural_h > 1.0 {
            ui.ctx().data_mut(|d| d.insert_temp(height_id, natural_h));
        }
        return;
    }

    let avail_w = ui.available_width().max(1.0).floor_ui();
    let eased_h = smoothstep(reveal);
    let known_h = cached_h.unwrap_or_else(|| fallback_h.max(1.0));
    let target_h = (known_h * eased_h).max(0.0).round_ui();
    if target_h <= 0.5 {
        return;
    }

    let (slot_rect, _) =
        ui.allocate_exact_size(egui::vec2(avail_w, target_h), egui::Sense::hover());
    let clip_rect = ui.clip_rect().intersect(slot_rect);
    let child_max = egui::Rect::from_min_size(
        slot_rect.min,
        egui::vec2(
            avail_w,
            (known_h.max(fallback_h) + 64.0).max(200.0).round_ui(),
        ),
    )
    .round_ui();
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(content_scope_id)
            .max_rect(child_max)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(clip_rect);
    child.set_width(avail_w);
    child.multiply_opacity(lerp_f32(0.08, 1.0, ease_out_cubic(reveal)));
    if !open {
        // Prevent stray clicks on controls inside a collapsing drawer while fading shut.
        child.disable();
    }
    add_contents(&mut child);
    let measured_h = child.min_rect().height();
    if measured_h.is_finite() && measured_h > 1.0 {
        ui.ctx().data_mut(|d| d.insert_temp(height_id, measured_h));
    }
}

/// Renders `add_contents` inside a smoothly cross-fading and horizontally gliding container
/// without introducing wrapper layout overhead once settled.
pub fn show_flow_content<R>(
    ui: &mut Ui,
    opacity: f32,
    offset_x: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let opacity = clamp01(opacity);
    let offset_x = if offset_x.is_finite() { offset_x } else { 0.0 };
    let flow_scope_id = ui.make_persistent_id("papercraft_flow_content");
    if opacity >= 0.999 && offset_x.abs() <= 0.05 {
        return ui
            .scope_builder(egui::UiBuilder::new().scope_id(flow_scope_id), add_contents)
            .inner;
    }

    let clip = ui.clip_rect();
    let avail_w = ui.available_width().max(1.0).floor_ui();
    let avail_h = ui.available_height().max(400.0).round_ui();
    let origin = ui.cursor().min;
    let shifted_max = egui::Rect::from_min_size(
        origin + egui::vec2(offset_x.round_ui(), 0.0),
        egui::vec2(avail_w, avail_h),
    )
    .round_ui();
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(flow_scope_id)
            .max_rect(shifted_max)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(clip);
    child.set_width(avail_w);
    child.multiply_opacity(opacity);
    let out = add_contents(&mut child);
    let measured_h = child.min_rect().height().max(0.0).round_ui();
    let _ = ui.allocate_exact_size(egui::vec2(avail_w, measured_h), egui::Sense::hover());
    out
}

#[inline]
fn reveal_opacity(progress: f32) -> f32 {
    lerp_f32(0.86, 1.0, ease_out_cubic(progress))
}

/// Key identifying the Home Library's active layout, sort order, and empty-state status.
pub type HomeViewKey = (LibraryViewMode, LibrarySortBy, bool, bool);

/// Soft opacity reveal when switching Library views, folders, or display modes
/// without shifting layout coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct RevealFade<K> {
    pub last_key: Option<K>,
    pub progress: f32,
}

impl<K> Default for RevealFade<K> {
    fn default() -> Self {
        Self {
            last_key: None,
            progress: 1.0,
        }
    }
}

impl<K: PartialEq> RevealFade<K> {
    /// Clears tracked key state so the next observed key renders immediately without fading.
    pub fn reset(&mut self) {
        self.last_key = None;
        self.progress = 1.0;
    }

    /// Synchronizes the tracked key immediately without starting a fade.
    pub fn sync(&mut self, key: K) {
        self.last_key = Some(key);
        self.progress = 1.0;
    }

    /// Advances toward full opacity (`1.0`), restarting from `0.0` when `key` changes
    /// after an initial observation. Returns `true` while animating.
    pub fn advance(&mut self, key: K, dt: f32) -> bool {
        if self.last_key.as_ref().is_some_and(|prev| prev != &key) {
            self.progress = 0.0;
        }
        self.last_key = Some(key);
        self.progress = step_towards(self.progress, 1.0, dt, MICRO_DURATION_S);
        self.progress < 1.0
    }

    #[inline]
    pub fn opacity(&self) -> f32 {
        reveal_opacity(self.progress)
    }
}

/// Soft opacity reveal when switching tabs inside the Settings drawer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabFadeTransition {
    pub last_tab: SettingsTab,
    pub progress: f32,
}

impl Default for TabFadeTransition {
    fn default() -> Self {
        Self {
            last_tab: SettingsTab::Pen,
            progress: 1.0,
        }
    }
}

impl TabFadeTransition {
    pub fn advance(&mut self, tab: SettingsTab, dt: f32) -> bool {
        if tab != self.last_tab {
            self.last_tab = tab;
            self.progress = 0.0;
        }
        self.progress = step_towards(self.progress, 1.0, dt, MICRO_DURATION_S);
        self.progress < 1.0
    }

    #[inline]
    pub fn opacity(&self) -> f32 {
        reveal_opacity(self.progress)
    }
}

/// Subtle non-displacing veil fade when turning pages inside the same notebook.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageFadeTransition {
    pub last_key: Option<(usize, usize)>,
    pub progress: f32,
}

impl Default for PageFadeTransition {
    fn default() -> Self {
        Self {
            last_key: None,
            progress: 1.0,
        }
    }
}

impl PageFadeTransition {
    pub fn advance(&mut self, key: (usize, usize), dt: f32) -> bool {
        if let Some(prev) = self.last_key {
            if prev.0 != key.0 {
                self.progress = 1.0;
            } else if prev.1 != key.1 {
                self.progress = 0.0;
            }
        }
        self.last_key = Some(key);
        self.progress = step_towards(self.progress, 1.0, dt, PAGE_FADE_DURATION_S);
        self.progress < 1.0
    }

    #[inline]
    pub fn veil_alpha(&self) -> f32 {
        (1.0 - ease_out_cubic(self.progress)) * 0.45
    }

    /// Synchronizes the tracked `(notebook, page)` key without triggering a fade veil.
    pub fn sync_without_fade(&mut self, key: (usize, usize)) {
        self.last_key = Some(key);
        self.progress = 1.0;
    }
}

/// Smooth log-zoom and straight-line anchor glide for discrete Fit and Zoom actions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraGlide {
    pub start_zoom: f32,
    pub start_pan: [f64; 2],
    pub target_zoom: f32,
    pub target_pan: [f64; 2],
    pub anchor_screen: [f64; 2],
    pub progress: f32,
}

impl CameraGlide {
    pub fn new(
        start_zoom: f32,
        start_pan: [f64; 2],
        target_zoom: f32,
        target_pan: [f64; 2],
        anchor_screen: [f64; 2],
    ) -> Self {
        let safe_zoom = |z: f32| {
            if z.is_finite() {
                z.clamp(0.15, 6.0)
            } else {
                1.0
            }
        };
        let safe_pair = |p: [f64; 2]| {
            [
                if p[0].is_finite() { p[0] } else { 0.0 },
                if p[1].is_finite() { p[1] } else { 0.0 },
            ]
        };
        Self {
            start_zoom: safe_zoom(start_zoom),
            start_pan: safe_pair(start_pan),
            target_zoom: safe_zoom(target_zoom),
            target_pan: safe_pair(target_pan),
            anchor_screen: safe_pair(anchor_screen),
            progress: 0.0,
        }
    }

    /// Advances the glide by `dt`, returning `(zoom, pan, finished)`.
    pub fn step(&mut self, dt: f32) -> (f32, [f64; 2], bool) {
        self.progress = step_towards(self.progress, 1.0, dt, CAMERA_GLIDE_DURATION_S);
        let u = f64::from(ease_out_cubic(self.progress));
        let s0 = f64::from(self.start_zoom).max(0.05);
        let s1 = f64::from(self.target_zoom).max(0.05);
        let scale = s0 * (s1 / s0).powf(u);

        let ax = self.anchor_screen[0];
        let ay = self.anchor_screen[1];
        let p0x = (ax - self.start_pan[0]) / s0;
        let p0y = (ay - self.start_pan[1]) / s0;
        let p1x = (ax - self.target_pan[0]) / s1;
        let p1y = (ay - self.target_pan[1]) / s1;

        let px = lerp_f64(p0x, p1x, u);
        let py = lerp_f64(p0y, p1y, u);
        let pan = [ax - px * scale, ay - py * scale];
        let finished = self.progress >= 1.0;
        (scale as f32, pan, finished)
    }
}

/// Coordinates smooth slide/fade auto-hide and edge reveal for the Editor toolbar and tab strip.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarAutoHideState {
    pub reveal: f32,
    pub hover_open: bool,
    pub activated_by_stylus: bool,
    pub pinned_by_click: bool,
    pub was_hovered_in_toolbar: bool,
    pub position_menu_open: bool,
    pub tab_strip_hold: bool,
    pub linger_remaining_s: f32,
    pub last_full_size: Option<f32>,
    pub last_position: Option<papercraft_doc::ToolbarPosition>,
    pub last_avail_rect: egui::Rect,
    pub last_toolbar_rect: egui::Rect,
    pub last_secondary_toolbar_rect: egui::Rect,
    pub last_handle_rect: egui::Rect,
    pub last_edge_click_rects: [egui::Rect; 3],
    pub suppress_edge_hover_pos: Option<egui::Pos2>,
    pub last_target_visible: bool,
    pub last_step_time_s: Option<f64>,
    pub resize_settle_s: f32,
    pub resize_settle_visible: bool,
    pub prev_enabled: bool,
    pub initialized: bool,
}

impl Default for ToolbarAutoHideState {
    fn default() -> Self {
        Self {
            reveal: 1.0,
            hover_open: false,
            activated_by_stylus: false,
            pinned_by_click: false,
            was_hovered_in_toolbar: false,
            position_menu_open: false,
            tab_strip_hold: false,
            linger_remaining_s: 0.0,
            last_full_size: None,
            last_position: None,
            last_avail_rect: egui::Rect::NOTHING,
            last_toolbar_rect: egui::Rect::NOTHING,
            last_secondary_toolbar_rect: egui::Rect::NOTHING,
            last_handle_rect: egui::Rect::NOTHING,
            last_edge_click_rects: [egui::Rect::NOTHING; 3],
            suppress_edge_hover_pos: None,
            last_target_visible: true,
            last_step_time_s: None,
            resize_settle_s: 0.0,
            resize_settle_visible: true,
            prev_enabled: false,
            initialized: false,
        }
    }
}

/// Lightweight one-shot reveal when closing a text block turns LaTeX/`mhchem` into rendered formulas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathRenderReveal {
    pub page_key: (usize, usize),
    pub text_ptr: usize,
    pub progress: f32,
    pub last_step_pass_nr: u64,
}

impl MathRenderReveal {
    pub const fn start(page_key: (usize, usize), text_ptr: usize) -> Self {
        Self {
            page_key,
            text_ptr,
            progress: 0.0,
            last_step_pass_nr: u64::MAX,
        }
    }

    /// Advances the reveal once per `egui` pass, returning `true` while still animating.
    pub fn advance(&mut self, dt: f32, pass_nr: u64) -> bool {
        if self.last_step_pass_nr == pass_nr {
            return self.progress < 1.0;
        }
        self.last_step_pass_nr = pass_nr;
        self.progress = step_towards(self.progress, 1.0, dt, MATH_RENDER_REVEAL_DURATION_S);
        self.progress < 1.0
    }

    #[inline]
    pub fn quad_alpha(&self) -> f32 {
        lerp_f32(0.18, 1.0, ease_out_cubic(self.progress))
    }

    #[inline]
    pub fn quad_scale(&self) -> f32 {
        lerp_f32(0.96, 1.0, ease_out_cubic(self.progress))
    }

    #[inline]
    pub fn quad_offset_y_px(&self) -> f32 {
        lerp_f32(2.5, 0.0, ease_out_cubic(self.progress))
    }

    #[inline]
    pub fn glow_alpha(&self) -> f32 {
        (clamp01(self.progress) * std::f32::consts::PI)
            .sin()
            .max(0.0)
            * 0.14
    }
}

/// Hold duration (seconds) on the Fullscreen button before toggling Auto-hide toolbar.
pub const FULLSCREEN_HOLD_DURATION_S: f32 = 0.50;
/// Short grace delay (seconds) before drawing the radial hold progress ring so quick taps stay crisp.
pub const FULLSCREEN_HOLD_RING_DELAY_S: f32 = 0.08;
/// Smooth fade-out duration (seconds) for the radial progress ring after trigger or cancel.
pub const FULLSCREEN_HOLD_RING_FADE_S: f32 = MICRO_DURATION_S;
/// Pointer drift tolerance (logical points) while holding the Fullscreen button.
pub const FULLSCREEN_HOLD_SLOP_PX: f32 = 14.0;
/// Total visibility duration (seconds) for the Auto-hide confirmation pill.
pub const AUTO_HIDE_TOAST_DURATION_S: f32 = 2.0;
/// Fade-in duration (seconds) for the Auto-hide confirmation pill.
pub const AUTO_HIDE_TOAST_FADE_IN_S: f32 = MICRO_DURATION_S;
/// Fade-out duration (seconds) for the Auto-hide confirmation pill.
pub const AUTO_HIDE_TOAST_FADE_OUT_S: f32 = 0.28;

/// Discrete action emitted by [`FullscreenHoldState::step`] for a single frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullscreenHoldAction {
    None,
    ToggleFullscreen,
    ToggleAutoHide,
}

/// Frame pointer/touch snapshot consumed by [`FullscreenHoldState::step`].
#[derive(Clone, Copy, Debug)]
pub struct FullscreenHoldInput {
    pub now_s: f64,
    pub dt_s: f32,
    pub pass_nr: u64,
    pub button_rect: egui::Rect,
    pub is_pointer_down_on: bool,
    pub primary_down: bool,
    pub secondary_down: bool,
    pub middle_down: bool,
    pub primary_clicked: bool,
    pub secondary_clicked: bool,
    pub pointer_pos: Option<egui::Pos2>,
    pub press_origin: Option<egui::Pos2>,
    pub press_start_s: Option<f64>,
    pub multi_touch_active: bool,
    pub touch_cancelled: bool,
    pub escape_pressed: bool,
    pub fullscreen_supported: bool,
}

/// Press-and-hold state machine for the toolbar Fullscreen button's secondary Auto-hide action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullscreenHoldState {
    pub holding: bool,
    pub triggered: bool,
    pub suppress_next_click: bool,
    pub press_consumed: bool,
    pub elapsed_s: f32,
    pub press_origin: Option<egui::Pos2>,
    pub press_start_s: Option<f64>,
    pub last_step_pass_nr: u64,
    pub last_action_time_s: Option<f64>,
    pub ring_fade_progress: f32,
    pub ring_fade_alpha: f32,
    pub ring_fade_activating: Option<bool>,
    pub ring_fade_pass_nr: u64,
}

impl Default for FullscreenHoldState {
    fn default() -> Self {
        Self {
            holding: false,
            triggered: false,
            suppress_next_click: false,
            press_consumed: false,
            elapsed_s: 0.0,
            press_origin: None,
            press_start_s: None,
            last_step_pass_nr: u64::MAX,
            last_action_time_s: None,
            ring_fade_progress: 0.0,
            ring_fade_alpha: 0.0,
            ring_fade_activating: None,
            ring_fade_pass_nr: u64::MAX,
        }
    }
}

impl FullscreenHoldState {
    /// Clears all active hold progress, fade-out visuals, and release-suppression flags.
    pub fn reset(&mut self) {
        self.clear_active_hold();
        self.press_consumed = false;
        self.clear_ring_fade();
    }

    /// Synchronizes pointer engagement before toolbar auto-hide evaluation so dragging off the
    /// button or toolbar (or lifting the pointer) right after a hold trigger disengages cleanly
    /// without holding the toolbar open for an extra frame or causing collapse flicker.
    pub fn sync_auto_hide_engagement(
        &mut self,
        primary_down: bool,
        pointer_pos: Option<egui::Pos2>,
        toolbar_rect: egui::Rect,
    ) {
        if !self.holding || !self.triggered {
            return;
        }
        if !primary_down {
            self.holding = false;
            self.suppress_next_click = true;
            return;
        }
        let drifted = match pointer_pos {
            None => true,
            Some(pos) if !pos.x.is_finite() || !pos.y.is_finite() => true,
            Some(pos) => {
                let moved_past_slop = self
                    .press_origin
                    .is_some_and(|origin| pos.distance(origin) > FULLSCREEN_HOLD_SLOP_PX);
                let outside_toolbar = toolbar_rect.is_finite()
                    && toolbar_rect.is_positive()
                    && !toolbar_rect.contains(pos);
                moved_past_slop || outside_toolbar
            }
        };
        if drifted {
            self.holding = false;
            self.press_consumed = true;
        }
    }

    fn clear_active_hold(&mut self) {
        self.holding = false;
        self.triggered = false;
        self.suppress_next_click = false;
        self.elapsed_s = 0.0;
        self.press_origin = None;
        self.press_start_s = None;
    }

    fn clear_ring_fade(&mut self) {
        self.ring_fade_progress = 0.0;
        self.ring_fade_alpha = 0.0;
        self.ring_fade_activating = None;
    }

    /// Starts a calm ring fade-out from `progress` while keeping its color locked to `activating`.
    pub fn start_ring_fade(&mut self, progress: f32, activating: Option<bool>, pass_nr: u64) {
        let p = clamp01(progress);
        if p <= 0.01 {
            self.clear_ring_fade();
            return;
        }
        self.ring_fade_progress = p;
        self.ring_fade_alpha = 1.0;
        self.ring_fade_activating = activating;
        self.ring_fade_pass_nr = pass_nr;
    }

    /// Returns `true` while the user is actively pressing and charging the hold ring.
    #[must_use]
    pub const fn is_holding(&self) -> bool {
        self.holding && !self.triggered
    }

    /// Returns `true` while the hold ring is smoothly fading out after trigger or cancel.
    #[must_use]
    pub fn is_ring_fading(&self) -> bool {
        !self.is_holding() && self.ring_fade_alpha > 0.001 && self.ring_fade_progress > 0.01
    }

    /// Returns `true` while the primary pointer remains pressed on the Fullscreen button,
    /// including right after the hold threshold triggers until the user lifts their pointer.
    #[must_use]
    pub const fn is_pointer_engaged(&self) -> bool {
        self.holding
    }

    /// Normalized `[0.0, 1.0]` progress of the circular hold ring around the button.
    #[must_use]
    pub fn ring_progress(&self) -> f32 {
        if !self.holding || self.triggered || !self.elapsed_s.is_finite() {
            return 0.0;
        }
        let span = (FULLSCREEN_HOLD_DURATION_S - FULLSCREEN_HOLD_RING_DELAY_S).max(0.05);
        clamp01((self.elapsed_s - FULLSCREEN_HOLD_RING_DELAY_S) / span)
    }

    /// Returns `(ring_progress, ring_alpha, locked_activating)` for painting the hold ring,
    /// including its smooth fade-out after trigger or cancel.
    #[must_use]
    pub fn ring_visual(&self) -> (f32, f32, Option<bool>) {
        let active_p = self.ring_progress();
        if active_p > 0.001 {
            return (active_p, 1.0, None);
        }
        if self.ring_fade_alpha > 0.001 && self.ring_fade_progress > 0.01 {
            return (
                clamp01(self.ring_fade_progress),
                smoothstep(self.ring_fade_alpha),
                self.ring_fade_activating,
            );
        }
        (0.0, 0.0, None)
    }

    fn advance_ring_fade(&mut self, dt_s: f32, pass_nr: u64) {
        if self.ring_fade_alpha <= 0.001 {
            self.clear_ring_fade();
            return;
        }
        if self.ring_fade_pass_nr == pass_nr {
            return;
        }
        self.ring_fade_pass_nr = pass_nr;
        self.ring_fade_alpha =
            step_towards(self.ring_fade_alpha, 0.0, dt_s, FULLSCREEN_HOLD_RING_FADE_S);
        if self.ring_fade_alpha <= 0.001 {
            self.clear_ring_fade();
        }
    }

    /// Evaluates one frame of mouse/touch interaction on the Fullscreen button.
    pub fn step(&mut self, input: FullscreenHoldInput) -> FullscreenHoldAction {
        if !self.is_holding() {
            self.advance_ring_fade(input.dt_s, input.pass_nr);
        }
        if input.touch_cancelled || input.escape_pressed || input.multi_touch_active {
            let prev_ring = self.ring_progress();
            let suppress = self.holding || self.triggered;
            self.clear_active_hold();
            if prev_ring > 0.01 {
                self.start_ring_fade(prev_ring, None, input.pass_nr);
            }
            self.suppress_next_click = suppress && input.primary_down;
            self.press_consumed = input.primary_down;
            return FullscreenHoldAction::None;
        }
        if input.secondary_clicked && !self.triggered {
            self.reset();
            if self.same_frame_action(input.now_s) {
                return FullscreenHoldAction::None;
            }
            self.record_action_time(input.now_s);
            return FullscreenHoldAction::ToggleAutoHide;
        }
        if input.primary_down && !input.secondary_down && !input.middle_down {
            if self.holding {
                return self.step_active_hold(input);
            }
            if !self.press_consumed && input.is_pointer_down_on {
                return self.begin_hold(input);
            }
            return FullscreenHoldAction::None;
        }
        self.finish_release(input)
    }

    fn same_frame_action(&self, now_s: f64) -> bool {
        self.last_action_time_s.is_some_and(|prev| {
            prev.is_finite() && now_s.is_finite() && (now_s - prev).abs() <= 1e-9
        })
    }

    fn record_action_time(&mut self, now_s: f64) {
        if now_s.is_finite() {
            self.last_action_time_s = Some(now_s);
        }
    }

    fn begin_hold(&mut self, input: FullscreenHoldInput) -> FullscreenHoldAction {
        self.clear_ring_fade();
        self.holding = true;
        self.triggered = false;
        self.suppress_next_click = false;
        self.press_origin = input.press_origin.or(input.pointer_pos);
        self.press_start_s = input
            .press_start_s
            .filter(|t| t.is_finite())
            .or_else(|| input.now_s.is_finite().then_some(input.now_s));
        self.last_step_pass_nr = input.pass_nr;
        self.elapsed_s = self.wall_elapsed_s(input.now_s).unwrap_or(0.0);
        if self.elapsed_s >= FULLSCREEN_HOLD_DURATION_S {
            self.triggered = true;
            self.suppress_next_click = true;
            if self.same_frame_action(input.now_s) {
                return FullscreenHoldAction::None;
            }
            self.record_action_time(input.now_s);
            return FullscreenHoldAction::ToggleAutoHide;
        }
        FullscreenHoldAction::None
    }

    fn step_active_hold(&mut self, input: FullscreenHoldInput) -> FullscreenHoldAction {
        if self.triggered {
            if !input.is_pointer_down_on || self.pointer_drifted_away(input) {
                self.holding = false;
                self.press_consumed = true;
            }
            return FullscreenHoldAction::None;
        }
        if !input.is_pointer_down_on || self.pointer_drifted_away(input) {
            let prev_ring = self.ring_progress();
            let suppress = self.elapsed_s >= FULLSCREEN_HOLD_RING_DELAY_S;
            self.clear_active_hold();
            if prev_ring > 0.01 {
                self.start_ring_fade(prev_ring, None, input.pass_nr);
            }
            self.suppress_next_click = suppress;
            self.press_consumed = true;
            return FullscreenHoldAction::None;
        }
        if input.pass_nr != self.last_step_pass_nr {
            self.last_step_pass_nr = input.pass_nr;
            let dt_elapsed = self.elapsed_s + sanitize_dt(input.dt_s);
            let wall_elapsed = self.wall_elapsed_s(input.now_s).unwrap_or(dt_elapsed);
            self.elapsed_s = wall_elapsed.max(dt_elapsed);
        }
        if self.elapsed_s >= FULLSCREEN_HOLD_DURATION_S {
            self.triggered = true;
            self.suppress_next_click = true;
            if self.same_frame_action(input.now_s) {
                return FullscreenHoldAction::None;
            }
            self.record_action_time(input.now_s);
            return FullscreenHoldAction::ToggleAutoHide;
        }
        FullscreenHoldAction::None
    }

    fn finish_release(&mut self, input: FullscreenHoldInput) -> FullscreenHoldAction {
        let prev_ring = self.ring_progress();
        let suppressed = self.triggered || self.suppress_next_click;
        self.clear_active_hold();
        self.press_consumed = false;
        if prev_ring > 0.01 {
            self.start_ring_fade(prev_ring, None, input.pass_nr);
        }
        if input.primary_clicked
            && !suppressed
            && input.fullscreen_supported
            && !self.same_frame_action(input.now_s)
        {
            self.record_action_time(input.now_s);
            FullscreenHoldAction::ToggleFullscreen
        } else {
            FullscreenHoldAction::None
        }
    }

    fn wall_elapsed_s(&self, now_s: f64) -> Option<f32> {
        let start = self.press_start_s?;
        if !now_s.is_finite() || !start.is_finite() || now_s < start {
            return None;
        }
        let delta = (now_s - start) as f32;
        delta.is_finite().then_some(delta.max(0.0))
    }

    fn pointer_drifted_away(&self, input: FullscreenHoldInput) -> bool {
        let Some(pos) = input.pointer_pos else {
            return false;
        };
        let outside_button =
            input.button_rect.is_positive() && !input.button_rect.expand(10.0).contains(pos);
        let moved_past_slop = self
            .press_origin
            .is_some_and(|origin| pos.distance(origin) > FULLSCREEN_HOLD_SLOP_PX);
        outside_button || moved_past_slop
    }
}

/// Which chrome/canvas mode toggle or batch action a transient confirmation pill reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusToastKind {
    AutoHide,
    Blueprint,
    PdfBatchImported { count: usize, inserted: bool },
}

/// Transient confirmation pill shown after toggling Auto-hide toolbar, Blueprint mode, or bulk PDF import.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoHideToastState {
    pub kind: StatusToastKind,
    pub enabled: bool,
    pub custom_label: Option<String>,
    pub elapsed_s: f32,
    pub last_step_pass_nr: u64,
}

impl AutoHideToastState {
    #[must_use]
    pub fn start(enabled: bool) -> Self {
        Self::start_kind(StatusToastKind::AutoHide, enabled)
    }

    #[must_use]
    pub fn start_kind(kind: StatusToastKind, enabled: bool) -> Self {
        let custom_label = match kind {
            StatusToastKind::PdfBatchImported { count, inserted } => Some(format!(
                "{} {count} {}",
                if inserted { "Inserted" } else { "Imported" },
                if count == 1 { "PDF" } else { "PDFs" }
            )),
            StatusToastKind::AutoHide | StatusToastKind::Blueprint => None,
        };
        Self {
            kind,
            enabled,
            custom_label,
            elapsed_s: 0.0,
            last_step_pass_nr: u64::MAX,
        }
    }

    /// Advances the toast once per `egui` pass, returning `true` while it remains visible.
    pub fn advance(&mut self, dt: f32, pass_nr: u64) -> bool {
        if self.last_step_pass_nr != pass_nr {
            self.last_step_pass_nr = pass_nr;
            self.elapsed_s += sanitize_dt(dt);
        }
        self.elapsed_s.is_finite() && self.elapsed_s < AUTO_HIDE_TOAST_DURATION_S
    }

    /// Smooth opacity `[0.0, 1.0]` with calm fade-in and fade-out ramps.
    #[must_use]
    pub fn alpha(&self) -> f32 {
        if !self.elapsed_s.is_finite()
            || self.elapsed_s < 0.0
            || self.elapsed_s >= AUTO_HIDE_TOAST_DURATION_S
        {
            return 0.0;
        }
        let fade_in = ease_out_cubic(self.elapsed_s / AUTO_HIDE_TOAST_FADE_IN_S);
        let fade_out_start = (AUTO_HIDE_TOAST_DURATION_S - AUTO_HIDE_TOAST_FADE_OUT_S).max(0.0);
        let fade_out = if self.elapsed_s <= fade_out_start {
            1.0
        } else {
            1.0 - smoothstep((self.elapsed_s - fade_out_start) / AUTO_HIDE_TOAST_FADE_OUT_S)
        };
        clamp01(fade_in.min(fade_out))
    }

    /// Subtle downward entrance settle offset (in logical points).
    #[must_use]
    pub fn offset_y(&self) -> f32 {
        let enter = ease_out_cubic(self.elapsed_s / AUTO_HIDE_TOAST_FADE_IN_S);
        lerp_f32(-6.0, 0.0, enter)
    }

    /// Concise English confirmation label rendered inside the floating pill.
    #[must_use]
    pub fn label(&self) -> &str {
        if let Some(ref custom) = self.custom_label {
            return custom.as_str();
        }
        match (self.kind, self.enabled) {
            (StatusToastKind::AutoHide, true) => "Auto-hide: On",
            (StatusToastKind::AutoHide, false) => "Auto-hide: Off",
            (StatusToastKind::Blueprint, true) => "Blueprint: On",
            (StatusToastKind::Blueprint, false) => "Blueprint: Off",
            (StatusToastKind::PdfBatchImported { .. }, _) => "Imported PDFs",
        }
    }

    /// Returns `true` during fade-in or fade-out when high-cadence repaints are needed.
    #[must_use]
    pub fn is_fading(&self) -> bool {
        let fade_out_start = (AUTO_HIDE_TOAST_DURATION_S - AUTO_HIDE_TOAST_FADE_OUT_S).max(0.0);
        self.elapsed_s < AUTO_HIDE_TOAST_FADE_IN_S || self.elapsed_s >= fade_out_start
    }
}

/// Consolidated UI transition state owned by [`crate::ViewState`].
#[derive(Clone, Debug, Default)]
pub struct MotionState {
    pub screen: ScreenTransition,
    pub modal: SlotTransition<ActiveModal>,
    pub modal_backdrop: BackdropTransition,
    pub modal_flow: FlowTransition<(u64, u8, usize)>,
    pub modal_subflow: FlowTransition<(u64, u8, u8)>,
    pub profile_section: FlowTransition<(bool, u8)>,
    pub auth_flow: FlowTransition<u8>,
    pub profile_identity: RevealFade<String>,
    pub account_banner: RevealFade<String>,
    pub settings_tab: TabFadeTransition,
    pub side_drawer_fade: RevealFade<crate::SideDrawerKind>,
    pub page_fade: PageFadeTransition,
    pub home_scope: RevealFade<String>,
    pub home_view: RevealFade<HomeViewKey>,
    pub camera_glide: Option<CameraGlide>,
    pub fit_glide_requested: bool,
    pub toolbar_auto_hide: ToolbarAutoHideState,
    pub fullscreen_hold: FullscreenHoldState,
    pub auto_hide_toast: Option<AutoHideToastState>,
    pub math_render_reveal: Option<MathRenderReveal>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_and_step_resist_hostile_inputs() {
        assert_eq!(clamp01(f32::NAN), 0.0);
        assert_eq!(clamp01(f32::INFINITY), 0.0);
        assert_eq!(clamp01(-2.0), 0.0);
        assert_eq!(clamp01(3.0), 1.0);

        assert_eq!(sanitize_dt(f32::NAN), 0.0);
        assert_eq!(sanitize_dt(-1.0), 0.0);
        assert_eq!(sanitize_dt(5.0), MAX_FRAME_DT_S);

        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);

        assert_eq!(ease_standard(f32::NAN), 0.0);
        assert_eq!(ease_standard(-1.0), 0.0);
        assert_eq!(ease_standard(0.0), 0.0);
        assert_eq!(ease_standard(1.0), 1.0);
        assert_eq!(ease_standard(2.0), 1.0);
        // Starts gentler than ease_out_cubic and remains strictly monotonic.
        assert!(ease_standard(0.25) < ease_out_cubic(0.25));
        let mut prev = 0.0;
        for step in 1..=20 {
            let v = ease_standard(step as f32 / 20.0);
            assert!(
                v >= prev && v <= 1.0,
                "non-monotonic at step {step}: {v} < {prev}"
            );
            prev = v;
        }
        assert!((prev - 1.0).abs() < 1e-6);

        assert_eq!(step_towards(0.2, 0.8, f32::NAN, 0.2), 0.2);
        assert_eq!(step_towards(0.2, 0.8, 0.05, 0.0), 0.8);
        assert_eq!(step_towards(0.2, 0.8, 0.05, -1.0), 0.8);
    }

    #[test]
    fn math_render_reveal_steps_once_per_pass_and_resists_hostile_dt() {
        let mut rev = MathRenderReveal::start((1, 2), 0xABCD);
        assert_eq!(rev.progress, 0.0);
        assert!((rev.quad_alpha() - 0.18).abs() < 1e-4);
        assert!((rev.quad_scale() - 0.96).abs() < 1e-4);
        assert!((rev.quad_offset_y_px() - 2.5).abs() < 1e-4);
        assert_eq!(rev.glow_alpha(), 0.0);

        // Hostile dt keeps progress finite and active.
        assert!(rev.advance(f32::NAN, 1));
        assert_eq!(rev.progress, 0.0);
        // Duplicate call on the same pass number does not advance twice.
        assert!(rev.advance(0.09, 2));
        let p_after_pass2 = rev.progress;
        assert!(p_after_pass2 > 0.25 && p_after_pass2 < 0.40);
        assert!(rev.advance(0.09, 2));
        assert_eq!(rev.progress, p_after_pass2);
        assert!(rev.glow_alpha() > 0.10);

        // Advances to completion smoothly across capped MAX_FRAME_DT_S passes.
        assert!(rev.advance(0.10, 3));
        assert!(!rev.advance(0.10, 4));
        assert_eq!(rev.progress, 1.0);
        assert!((rev.quad_alpha() - 1.0).abs() < 1e-4);
        assert!((rev.quad_scale() - 1.0).abs() < 1e-4);
        assert!(rev.quad_offset_y_px().abs() < 1e-4);
        assert!(rev.glow_alpha() < 1e-4);
    }

    fn base_hold_input(now_s: f64, pass_nr: u64) -> FullscreenHoldInput {
        let rect = egui::Rect::from_min_size(egui::pos2(100.0, 10.0), egui::vec2(36.0, 36.0));
        FullscreenHoldInput {
            now_s,
            dt_s: 0.08,
            pass_nr,
            button_rect: rect,
            is_pointer_down_on: false,
            primary_down: false,
            secondary_down: false,
            middle_down: false,
            primary_clicked: false,
            secondary_clicked: false,
            pointer_pos: Some(rect.center()),
            press_origin: Some(rect.center()),
            press_start_s: None,
            multi_touch_active: false,
            touch_cancelled: false,
            escape_pressed: false,
            fullscreen_supported: true,
        }
    }

    #[test]
    fn fullscreen_hold_distinguishes_quick_click_hold_cancel_and_right_click() {
        let mut hold = FullscreenHoldState::default();

        // 1. Quick press + release (< 0.5s) toggles fullscreen without charging the ring.
        let mut p1 = base_hold_input(1.0, 1);
        p1.primary_down = true;
        p1.is_pointer_down_on = true;
        p1.press_start_s = Some(1.0);
        assert_eq!(hold.step(p1), FullscreenHoldAction::None);
        assert!(hold.is_holding());
        assert_eq!(hold.ring_progress(), 0.0);

        let mut p2 = base_hold_input(1.04, 2);
        p2.primary_clicked = true;
        assert_eq!(hold.step(p2), FullscreenHoldAction::ToggleFullscreen);
        assert!(!hold.is_holding());

        // 2. Holding for 0.5s charges the ring and toggles Auto-hide once, suppressing release click.
        let mut t = 2.0;
        let mut triggered = false;
        let mut saw_mid_ring = false;
        for step in 0..8_u64 {
            let mut inp = base_hold_input(t, 10 + step);
            inp.primary_down = true;
            inp.is_pointer_down_on = true;
            inp.press_start_s = Some(2.0);
            let act = hold.step(inp);
            if act == FullscreenHoldAction::ToggleAutoHide {
                assert!(!triggered, "hold must toggle auto-hide at most once");
                triggered = true;
            }
            if hold.ring_progress() > 0.2 && hold.ring_progress() < 0.9 {
                saw_mid_ring = true;
            }
            t += 0.08;
        }
        assert!(
            saw_mid_ring,
            "radial progress ring must charge while holding"
        );
        assert!(triggered, "0.5s hold must trigger ToggleAutoHide");
        assert!(
            hold.is_pointer_engaged() && !hold.is_holding(),
            "pointer engagement must stay active after hold trigger until release"
        );

        let mut release = base_hold_input(t, 30);
        release.primary_clicked = true;
        assert_eq!(
            hold.step(release),
            FullscreenHoldAction::None,
            "lifting pointer after hold trigger must not toggle fullscreen"
        );
        assert!(!hold.is_pointer_engaged());

        // 3. Drifting pointer off the button cancels the hold cleanly.
        let mut d1 = base_hold_input(5.0, 40);
        d1.primary_down = true;
        d1.is_pointer_down_on = true;
        d1.press_start_s = Some(5.0);
        assert_eq!(hold.step(d1), FullscreenHoldAction::None);
        let mut d2 = base_hold_input(5.20, 41);
        d2.primary_down = true;
        d2.is_pointer_down_on = true;
        d2.pointer_pos = Some(egui::pos2(160.0, 100.0));
        assert_eq!(hold.step(d2), FullscreenHoldAction::None);
        assert!(!hold.is_holding());
        assert_eq!(hold.ring_progress(), 0.0);

        // 4. Desktop right-click toggles Auto-hide once and ignores same-frame discard re-passes.
        let mut rc = base_hold_input(6.0, 50);
        rc.secondary_clicked = true;
        assert_eq!(hold.step(rc), FullscreenHoldAction::ToggleAutoHide);
        let mut rc_discard = base_hold_input(6.0, 51);
        rc_discard.secondary_clicked = true;
        assert_eq!(
            hold.step(rc_discard),
            FullscreenHoldAction::None,
            "same-frame egui discard pass must never double-toggle Auto-hide"
        );

        // 5. Unsupported fullscreen ignores quick click but still allows right-click / hold.
        let mut unsup = base_hold_input(7.0, 60);
        unsup.primary_clicked = true;
        unsup.fullscreen_supported = false;
        assert_eq!(hold.step(unsup), FullscreenHoldAction::None);
    }

    #[test]
    fn fullscreen_hold_ring_fades_out_smoothly_after_trigger_and_cancel() {
        let mut hold = FullscreenHoldState::default();

        // 1. Complete a 0.5s hold and start ring fade-out locked to activating = true.
        let mut t = 1.0_f64;
        let mut trigger_pass = 0_u64;
        for step in 0..8_u64 {
            let pass = 10 + step;
            let mut inp = base_hold_input(t, pass);
            inp.primary_down = true;
            inp.is_pointer_down_on = true;
            inp.press_start_s = Some(1.0);
            if hold.step(inp) == FullscreenHoldAction::ToggleAutoHide {
                trigger_pass = pass;
                hold.start_ring_fade(1.0, Some(true), pass);
                break;
            }
            t += 0.08;
        }
        assert!(trigger_pass > 0);
        assert!(hold.is_ring_fading());
        let (p0, a0, act0) = hold.ring_visual();
        assert!((p0 - 1.0).abs() < 1e-4);
        assert!((a0 - 1.0).abs() < 1e-4);
        assert_eq!(act0, Some(true));

        // Subsequent passes decay ring_alpha monotonically while keeping activating locked.
        let mut prev_a = a0;
        let mut saw_mid_alpha = false;
        for step in 1..=6_u64 {
            t += 0.04;
            let mut inp = base_hold_input(t, trigger_pass + step);
            inp.dt_s = 0.04;
            inp.primary_down = true;
            inp.is_pointer_down_on = true;
            assert_eq!(hold.step(inp), FullscreenHoldAction::None);
            let (_, alpha, act) = hold.ring_visual();
            assert!(alpha <= prev_a + 1e-4, "ring fade alpha must not jump up");
            if alpha > 0.05 && alpha < 0.95 {
                saw_mid_alpha = true;
                assert_eq!(act, Some(true));
            }
            prev_a = alpha;
        }
        assert!(saw_mid_alpha, "completed hold ring must fade out smoothly");
        assert!(!hold.is_ring_fading());
        assert_eq!(hold.ring_visual(), (0.0, 0.0, None));

        // Release pointer after trigger cleanly.
        let rel = base_hold_input(t + 0.04, trigger_pass + 10);
        assert_eq!(hold.step(rel), FullscreenHoldAction::None);

        // 2. Partial hold cancelled by early release also starts a smooth fade-out.
        let mut c1 = base_hold_input(5.0, 100);
        c1.primary_down = true;
        c1.is_pointer_down_on = true;
        c1.press_start_s = Some(5.0);
        assert_eq!(hold.step(c1), FullscreenHoldAction::None);

        let mut c2 = base_hold_input(5.26, 101);
        c2.primary_down = true;
        c2.is_pointer_down_on = true;
        c2.press_start_s = Some(5.0);
        assert_eq!(hold.step(c2), FullscreenHoldAction::None);
        let mid_p = hold.ring_progress();
        assert!(mid_p > 0.15 && mid_p < 0.85);

        let c3 = base_hold_input(5.30, 102);
        assert_eq!(hold.step(c3), FullscreenHoldAction::None);
        assert!(hold.is_ring_fading());
        let (fade_p, fade_a, _) = hold.ring_visual();
        assert!((fade_p - mid_p).abs() < 1e-4);
        assert!((fade_a - 1.0).abs() < 1e-4);
    }

    #[test]
    fn fullscreen_hold_drag_out_disengages_without_rearming_or_toggling_fullscreen() {
        let mut hold = FullscreenHoldState::default();

        // 1. Trigger Auto-hide via 0.5s hold, then drag pointer off the button while still pressed.
        let mut t = 1.0_f64;
        let mut triggered = false;
        for step in 0..8_u64 {
            let mut inp = base_hold_input(t, 10 + step);
            inp.primary_down = true;
            inp.is_pointer_down_on = true;
            inp.press_start_s = Some(1.0);
            if hold.step(inp) == FullscreenHoldAction::ToggleAutoHide {
                triggered = true;
                break;
            }
            t += 0.08;
        }
        assert!(triggered);
        assert!(hold.is_pointer_engaged());

        // Dragging away disengages immediately and never re-arms while egui still reports
        // `is_pointer_down_on == true` for the active press.
        for step in 0..4_u64 {
            t += 0.04;
            let mut drag = base_hold_input(t, 30 + step);
            drag.primary_down = true;
            drag.is_pointer_down_on = true;
            drag.press_start_s = Some(1.0);
            drag.pointer_pos = Some(egui::pos2(120.0, 140.0 + step as f32 * 8.0));
            assert_eq!(hold.step(drag), FullscreenHoldAction::None);
            assert!(
                !hold.is_pointer_engaged(),
                "dragging away after hold trigger must disengage toolbar hold"
            );
        }

        // Releasing after drag-out must never toggle fullscreen, and clears press_consumed.
        let mut rel = base_hold_input(t + 0.04, 40);
        rel.primary_clicked = true;
        assert_eq!(hold.step(rel), FullscreenHoldAction::None);
        assert!(!hold.press_consumed);

        // 2. Drifting off the button before 0.5s cancels and must not re-arm or spuriously
        //    trigger ToggleAutoHide while the same press remains held.
        let mut d1 = base_hold_input(5.0, 50);
        d1.primary_down = true;
        d1.is_pointer_down_on = true;
        d1.press_start_s = Some(5.0);
        assert_eq!(hold.step(d1), FullscreenHoldAction::None);

        for step in 1..=8_u64 {
            let mut drag = base_hold_input(5.0 + step as f64 * 0.08, 50 + step);
            drag.primary_down = true;
            drag.is_pointer_down_on = true;
            drag.press_start_s = Some(5.0);
            drag.pointer_pos = Some(egui::pos2(160.0, 120.0));
            assert_eq!(
                hold.step(drag),
                FullscreenHoldAction::None,
                "cancelled hold must never re-arm or toggle Auto-hide while pressed"
            );
            assert!(!hold.is_pointer_engaged());
        }
    }

    #[test]
    fn auto_hide_toast_fades_in_holds_and_expires_cleanly() {
        let mut toast = AutoHideToastState::start(true);
        assert_eq!(toast.label(), "Auto-hide: On");
        assert_eq!(toast.alpha(), 0.0);
        assert!(toast.advance(f32::NAN, 1));
        assert!(toast.advance(0.10, 2));
        assert!(toast.alpha() > 0.5);
        // Same pass number does not double-advance.
        let e = toast.elapsed_s;
        assert!(toast.advance(0.10, 2));
        assert_eq!(toast.elapsed_s, e);
        // Steady middle hold reaches full opacity.
        for p in 3..12_u64 {
            assert!(toast.advance(0.10, p));
        }
        assert!((toast.alpha() - 1.0).abs() < 0.001);
        // Continues until expiry.
        let mut pass = 12_u64;
        while toast.advance(0.10, pass) {
            pass += 1;
            assert!(pass < 100, "toast must expire deterministically");
        }
        assert_eq!(toast.alpha(), 0.0);
        assert_eq!(AutoHideToastState::start(false).label(), "Auto-hide: Off");
        assert_eq!(
            AutoHideToastState::start_kind(StatusToastKind::Blueprint, true).label(),
            "Blueprint: On"
        );
        assert_eq!(
            AutoHideToastState::start_kind(StatusToastKind::Blueprint, false).label(),
            "Blueprint: Off"
        );
        assert_eq!(
            AutoHideToastState::start_kind(
                StatusToastKind::PdfBatchImported {
                    count: 3,
                    inserted: false,
                },
                true,
            )
            .label(),
            "Imported 3 PDFs"
        );
        assert_eq!(
            AutoHideToastState::start_kind(
                StatusToastKind::PdfBatchImported {
                    count: 2,
                    inserted: true,
                },
                true,
            )
            .label(),
            "Inserted 2 PDFs"
        );
    }

    #[test]
    fn screen_transition_dissolves_out_switches_and_reveals_calmly() {
        let mut st = ScreenTransition::new(AppScreen::Home);
        assert!(!st.is_animating());
        assert_eq!(st.veil_alpha(), 0.0);

        // Start Home -> Editor
        assert!(st.tick(AppScreen::Editor, 0.04));
        assert_eq!(st.rendered, AppScreen::Home);
        assert!(st.is_exiting());
        assert!(st.veil_alpha() > 0.0 && st.veil_alpha() < 1.0);

        // Complete exit phase -> switches rendered screen and starts Entering
        assert!(st.tick(AppScreen::Editor, 0.06));
        assert_eq!(st.rendered, AppScreen::Editor);
        assert!(!st.is_exiting());
        assert_eq!(st.veil_alpha(), 1.0);

        // Advance entering phase to steady state
        for _ in 0..5 {
            st.tick(AppScreen::Editor, 0.05);
        }
        assert!(!st.is_animating());
        assert_eq!(st.rendered, AppScreen::Editor);
        assert_eq!(st.veil_alpha(), 0.0);
    }

    #[test]
    fn screen_transition_reverses_cleanly_if_cancelled_mid_exit() {
        let mut st = ScreenTransition::new(AppScreen::Home);
        st.tick(AppScreen::Editor, 0.04);
        assert!(st.is_exiting());

        // User immediately goes back to Home before exit finishes
        st.tick(AppScreen::Home, 0.02);
        assert_eq!(st.rendered, AppScreen::Home);
        assert!(!st.is_exiting());

        for _ in 0..5 {
            st.tick(AppScreen::Home, 0.05);
        }
        assert!(!st.is_animating());
        assert_eq!(st.veil_alpha(), 0.0);
    }

    #[test]
    fn modal_slot_transition_opens_and_closes_smoothly() {
        let mut slot = SlotTransition::default();
        assert!(!slot.advance(None, 0.02, false));

        // Sizing frame keeps progress at 0.0 while allocating rendered slot.
        assert!(slot.advance(Some(ActiveModal::Export), 0.02, true));
        assert_eq!(slot.rendered, Some(ActiveModal::Export));
        assert_eq!(slot.progress, 0.0);

        // Subsequent frames fade smoothly to 1.0.
        assert!(slot.advance(Some(ActiveModal::Export), 0.05, false));
        assert!(slot.progress > 0.0 && slot.progress < 1.0);
        for _ in 0..5 {
            slot.advance(Some(ActiveModal::Export), 0.05, false);
        }
        assert!(!slot.advance(Some(ActiveModal::Export), 0.05, false));
        assert_eq!(slot.progress, 1.0);

        // Closing retains rendered modal while fading out smoothly to 0.0.
        assert!(slot.advance(None, 0.05, false));
        assert_eq!(slot.rendered, Some(ActiveModal::Export));
        assert!(slot.progress > 0.0 && slot.progress < 1.0);

        for _ in 0..5 {
            slot.advance(None, 0.05, false);
        }
        assert!(!slot.advance(None, 0.05, false));
        assert_eq!(slot.rendered, None);
        assert_eq!(slot.progress, 0.0);
    }

    #[test]
    fn camera_glide_preserves_anchor_and_reaches_target() {
        let mut glide = CameraGlide::new(1.0, [100.0, 50.0], 2.0, [-200.0, -150.0], [400.0, 250.0]);
        let (z_mid, pan_mid, done_mid) = glide.step(0.09);
        assert!(!done_mid);
        assert!(z_mid > 1.0 && z_mid < 2.0);
        assert!(pan_mid[0] < 100.0 && pan_mid[0] > -200.0);

        let mut final_res = (0.0, [0.0, 0.0], false);
        for _ in 0..5 {
            final_res = glide.step(0.05);
        }
        assert!(final_res.2);
        assert!((final_res.0 - 2.0).abs() < 1e-4);
        assert!((final_res.1[0] - (-200.0)).abs() < 1e-3);
        assert!((final_res.1[1] - (-150.0)).abs() < 1e-3);
    }

    #[test]
    fn page_fade_only_triggers_when_page_changes_in_same_notebook() {
        let mut pf = PageFadeTransition::default();
        assert!(!pf.advance((0, 0), 0.02));
        assert_eq!(pf.veil_alpha(), 0.0);

        // Page turn within notebook 0 triggers fade.
        assert!(pf.advance((0, 1), 0.02));
        assert!(pf.veil_alpha() > 0.0);
        for _ in 0..5 {
            pf.advance((0, 1), 0.05);
        }
        assert_eq!(pf.veil_alpha(), 0.0);

        // Switching to notebook 1 does NOT trigger page-turn veil.
        assert!(!pf.advance((1, 0), 0.02));
        assert_eq!(pf.veil_alpha(), 0.0);
    }

    #[test]
    fn reveal_fade_stays_steady_on_first_frame_and_fades_on_key_change() {
        let mut fade = RevealFade::default();
        assert!(!fade.advance("all".to_string(), 0.0));
        assert_eq!(fade.opacity(), 1.0);

        assert!(fade.advance("folder:test/mk".to_string(), 0.0));
        assert!(fade.opacity() < 1.0 && fade.opacity() >= 0.80);

        for _ in 0..4 {
            fade.advance("folder:test/mk".to_string(), 0.04);
        }
        assert!(!fade.advance("folder:test/mk".to_string(), 0.04));
        assert_eq!(fade.opacity(), 1.0);
    }

    #[test]
    fn modal_swap_keeps_backdrop_continuous_and_uses_crisp_exit() {
        let mut slot = SlotTransition::default();
        let mut backdrop = BackdropTransition::default();

        // Settle NotebookSettings open.
        slot.advance(Some(ActiveModal::NotebookSettings), 0.02, true);
        backdrop.advance(true, 0.02, true);
        for _ in 0..8 {
            slot.advance(Some(ActiveModal::NotebookSettings), 0.05, false);
            backdrop.advance(true, 0.05, false);
        }
        assert_eq!(slot.rendered, Some(ActiveModal::NotebookSettings));
        assert_eq!(slot.progress, 1.0);
        assert_eq!(backdrop.progress, 1.0);

        // Swap NotebookSettings -> ConfirmDeleteNotebook: slot exits over MODAL_SWAP_EXIT_DURATION_S
        // while backdrop remains steadily dimmed at 1.0.
        assert!(slot.advance(Some(ActiveModal::ConfirmDeleteNotebook), 0.055, false));
        assert!(!backdrop.advance(true, 0.055, false));
        assert_eq!(slot.rendered, Some(ActiveModal::NotebookSettings));
        assert!((slot.progress - 0.5).abs() < 1e-4);
        assert_eq!(backdrop.progress, 1.0);

        // Complete exit phase -> swaps immediately to ConfirmDeleteNotebook and retains dim backdrop.
        assert!(slot.advance(Some(ActiveModal::ConfirmDeleteNotebook), 0.06, false));
        assert_eq!(slot.rendered, Some(ActiveModal::ConfirmDeleteNotebook));
        assert_eq!(slot.progress, 0.0);
        assert_eq!(backdrop.progress, 1.0);

        // New modal settles in smoothly.
        for _ in 0..6 {
            slot.advance(Some(ActiveModal::ConfirmDeleteNotebook), 0.05, false);
        }
        assert_eq!(slot.progress, 1.0);
    }

    #[test]
    fn flow_transition_glides_directionally_between_steps_and_syncs_cleanly() {
        let mut flow = FlowTransition::default();
        flow.sync((0, 1, 0), 0);
        assert_eq!(flow.opacity(), 1.0);
        assert_eq!(flow.offset_x(), 0.0);

        // Forward step 0 -> 1 glides in from the right (+offset_x).
        assert!(flow.advance((0, 1, 1), 1, 0.02));
        assert!(flow.opacity() < 1.0);
        assert!(flow.offset_x() > 0.0);

        for _ in 0..6 {
            flow.advance((0, 1, 1), 1, 0.05);
        }
        assert_eq!(flow.opacity(), 1.0);
        assert_eq!(flow.offset_x(), 0.0);

        // Backward step 1 -> 0 glides in from the left (-offset_x).
        assert!(flow.advance((0, 1, 0), 0, 0.02));
        assert!(flow.offset_x() < 0.0);

        flow.reset();
        assert_eq!(flow.last_key, None);
        assert_eq!(flow.offset_x(), 0.0);
    }

    #[test]
    fn animated_collapse_interpolates_height_smoothly_between_open_and_closed() {
        let ctx = Context::default();
        let id = Id::unique("test_animated_collapse");
        let run = |open: bool, time: f64| -> f32 {
            let mut allocated_h = 0.0;
            let raw = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                let start_y = ui.cursor().top();
                animated_collapse(ui, id, open, 120.0, |ui| {
                    ui.allocate_exact_size(egui::vec2(180.0, 120.0), egui::Sense::hover());
                });
                allocated_h = (ui.cursor().top() - start_y).max(0.0);
            });
            out.drop_without_applying_deltas();
            allocated_h
        };

        // Frame 1 closed -> 0 height allocated.
        assert_eq!(run(false, 0.0), 0.0);
        // Frame 2 open -> intermediate partial height, then settles near 120px.
        let mid_open = run(true, 0.05);
        assert!(mid_open > 0.0 && mid_open < 119.0, "mid_open={mid_open}");
        let settled_open = run(true, 0.35);
        assert!(
            (settled_open - 120.0).abs() < 6.0,
            "settled_open={settled_open}"
        );
        // Closing shrinks smoothly without jumping immediately to 0.
        let mid_close = run(false, 0.42);
        assert!(
            mid_close > 0.0 && mid_close < settled_open,
            "mid_close={mid_close}"
        );
        let settled_close = run(false, 0.75);
        assert_eq!(settled_close, 0.0);
    }

    #[test]
    fn reject_shake_oscillates_and_settles_cleanly() {
        assert!(reject_shake_sample(-0.1).is_none());
        assert!(reject_shake_sample(f32::NAN).is_none());
        assert!(reject_shake_sample(REJECT_SHAKE_DURATION_S).is_none());
        let (dx0, tint0) = reject_shake_sample(0.0).expect("t=0 sample");
        assert!((dx0 - 0.0).abs() < 1e-4);
        assert!((tint0 - 1.0).abs() < 1e-4);
        let (dx_peak, tint_peak) =
            reject_shake_sample(REJECT_SHAKE_DURATION_S / 12.0).expect("first quarter-cycle peak");
        assert!(dx_peak > 2.5, "dx_peak={dx_peak}");
        assert!(tint_peak > 0.8 && tint_peak < 1.0);

        let ctx = Context::default();
        let btn_id = Id::unique("reject_shake_test_btn");
        trigger_reject_shake(&ctx, btn_id);
        assert!(is_reject_shaking(&ctx, btn_id));

        let mut mid_sample = None;
        for (idx, time) in [0.02, 0.05, 0.08].into_iter().enumerate() {
            let out = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    predicted_dt: 0.03,
                    ..Default::default()
                },
                |_| {
                    let s = step_reject_shake(&ctx, btn_id);
                    if idx == 1 {
                        mid_sample = s;
                    }
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(mid_sample.is_some());

        for step in 0..20 {
            let out = ctx.run_ui(
                egui::RawInput {
                    time: Some(0.12 + f64::from(step) * 0.03),
                    predicted_dt: 0.03,
                    ..Default::default()
                },
                |_| {
                    let _ = step_reject_shake(&ctx, btn_id);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(!is_reject_shaking(&ctx, btn_id));

        let t = crate::theme::Tokens::light();
        let (fill, border, fg) = lerp_reject_colors(t.accent, t.border, t.on_accent, &t, 1.0);
        assert_eq!(fill, t.danger_bg);
        assert_eq!(border, t.danger_border);
        assert_eq!(fg, t.danger_fg);
    }

    #[test]
    fn eased_value_and_smooth_damp_handle_first_sighting_and_hostile_inputs() {
        assert_eq!(backdrop_max_alpha(false), 92);
        assert_eq!(backdrop_max_alpha(true), 145);
        assert_eq!(smooth_damp_f32(10.0, f32::NAN, 18.0, 0.016), 10.0);
        assert_eq!(smooth_damp_f32(f32::NAN, 5.0, 18.0, 0.016), 5.0);
        let d = smooth_damp_f32(0.0, 100.0, 18.0, 0.05);
        assert!(d > 0.0 && d < 100.0);

        let ctx = Context::default();
        let id = Id::unique("eased_value_test");
        let run_step = |time: f64, target: f32| -> f32 {
            let mut val = 0.0;
            let out = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |_| {
                    val = eased_value(&ctx, id, target, MICRO_DURATION_S);
                },
            );
            out.drop_without_applying_deltas();
            val
        };

        // First observation initializes immediately to target (no fly-in from 0).
        assert_eq!(run_step(0.0, 40.0), 40.0);
        // Changing target begins easing smoothly toward new target.
        let v_start = run_step(0.05, 140.0);
        assert!((v_start - 40.0).abs() < 1e-3);
        let v_mid = run_step(0.10, 140.0);
        assert!(v_mid > 40.0 && v_mid < 140.0, "v_mid={v_mid}");
        let mut v_end = v_mid;
        for i in 0..6 {
            v_end = run_step(0.15 + f64::from(i) * 0.05, 140.0);
        }
        assert!((v_end - 140.0).abs() < 1e-3);
    }

    #[test]
    fn popover_transition_holds_frame_one_for_sizing_and_fades_out_cleanly() {
        let ctx = Context::default();
        let id = Id::unique("popover_transition_test");
        let run = |time: f64, open: bool| -> PopoverFrame {
            let mut frame = PopoverFrame {
                visible: false,
                interactive: false,
                sizing_pass: false,
                opacity: 0.0,
                progress: 0.0,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |_| {
                    frame = step_popover_transition(&ctx, id, open);
                },
            );
            out.drop_without_applying_deltas();
            frame
        };

        assert!(!run(0.0, false).visible);

        // First open frame measures at zero opacity without interaction.
        let f1 = run(0.05, true);
        assert!(f1.visible && f1.sizing_pass && !f1.interactive && f1.opacity == 0.0);

        // Subsequent frames become interactive and begin fading in.
        let f2 = run(0.10, true);
        assert!(f2.visible && !f2.sizing_pass && f2.interactive);
        assert!(f2.opacity > 0.0 && f2.opacity < 1.0);
        let f3 = run(0.15, true);
        assert!(f3.visible && f3.opacity > f2.opacity);

        // Closing keeps popover visible while non-interactive until settled.
        let fc1 = run(0.20, false);
        assert!(fc1.visible && !fc1.interactive && fc1.opacity > 0.0);
        let mut final_f = fc1;
        for i in 0..8 {
            final_f = run(0.25 + f64::from(i) * 0.05, false);
        }
        assert!(!final_f.visible && final_f.opacity == 0.0);
    }

    #[test]
    fn banner_slot_retains_payload_while_fading_out() {
        let ctx = Context::default();
        let id = Id::unique("banner_slot_test");
        let run = |time: f64, target: Option<&str>| -> Option<BannerFrame<String>> {
            let mut res = None;
            let out = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |_| {
                    res = step_banner_slot(&ctx, id, target.map(str::to_string));
                },
            );
            out.drop_without_applying_deltas();
            res
        };

        assert!(run(0.0, None).is_none());
        let b1 = run(0.05, Some("Saved")).expect("banner active");
        assert!(b1.interactive && b1.value == "Saved" && b1.opacity > 0.0);
        for i in 0..4 {
            let _ = run(0.10 + f64::from(i) * 0.05, Some("Saved"));
        }
        let closing = run(0.35, None).expect("banner retained during fade-out");
        assert!(!closing.interactive && closing.value == "Saved" && closing.opacity > 0.0);
        let mut after = Some(closing);
        for i in 0..8 {
            after = run(0.40 + f64::from(i) * 0.05, None);
        }
        assert!(after.is_none());
    }

    #[test]
    fn reveal_key_stays_steady_on_first_frame_and_fades_on_change() {
        let ctx = Context::default();
        let id = Id::unique("reveal_key_test");
        let run = |time: f64, key: u8| -> f32 {
            let mut op = 0.0;
            let out = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |_| {
                    op = step_reveal_key(&ctx, id, key, MICRO_DURATION_S);
                },
            );
            out.drop_without_applying_deltas();
            op
        };

        assert!((run(0.0, 0) - 1.0).abs() < 1e-4);
        let changed = run(0.05, 1);
        assert!((0.85..1.0).contains(&changed), "changed={changed}");
        let mid = run(0.10, 1);
        assert!(mid > changed && mid < 1.0, "mid={mid}");
        let mut settled = mid;
        for i in 0..6 {
            settled = run(0.15 + f64::from(i) * 0.05, 1);
        }
        assert!((settled - 1.0).abs() < 1e-4);
    }

    #[test]
    fn update_hover_flag_returns_previous_and_tracks_transitions() {
        let ctx = Context::default();
        let id = Id::unique("hover_flag_test");
        let mut first = false;
        let out = ctx.run_ui(egui::RawInput::default(), |_| {
            first = update_hover_flag(&ctx, id, false);
        });
        out.drop_without_applying_deltas();
        assert!(!first);
        let mut second = true;
        let out = ctx.run_ui(egui::RawInput::default(), |_| {
            second = update_hover_flag(&ctx, id, true);
        });
        out.drop_without_applying_deltas();
        assert!(!second);
        let mut third = false;
        let out = ctx.run_ui(egui::RawInput::default(), |_| {
            third = update_hover_flag(&ctx, id, true);
        });
        out.drop_without_applying_deltas();
        assert!(third);
    }
}

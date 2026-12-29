//! Clean Light and Dark studio design tokens matching PaperCraft.

use egui::Color32;
use papercraft_doc::UiTheme;

pub const MICRO_DURATION_S: f32 = 0.14;
pub const BUTTON_DURATION_S: f32 = 0.20;
pub const SWITCH_DURATION_S: f32 = 0.22;
pub const STANDARD_DURATION_S: f32 = 0.20;
pub const PRESS_DURATION_S: f32 = 0.12;
pub const TOOLTIP_DELAY_S: f32 = 0.40;
pub const TOOLTIP_GRACE_S: f32 = 0.16;
pub const MAX_FRAME_DT_S: f32 = 0.10;

/// Color tokens for the Paper Craft Sync control window.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub is_dark: bool,
    pub toolbar_bg: Color32,
    pub panel_bg: Color32,
    pub canvas_bg: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub field_bg: Color32,
    pub header_bg: Color32,
    pub header_border: Color32,
    pub header_fg: Color32,
    pub header_fg_muted: Color32,
    pub header_control_hover: Color32,
    pub header_active_bg: Color32,
    pub header_active_fg: Color32,
    pub danger_fg: Color32,
    pub danger_border: Color32,
    pub danger_bg: Color32,
    pub success_fg: Color32,
    pub success_border: Color32,
    pub success_bg: Color32,
    pub warning_fg: Color32,
    pub warning_border: Color32,
    pub warning_bg: Color32,
}

impl Tokens {
    pub fn for_theme(theme: UiTheme) -> Self {
        match theme {
            UiTheme::Light => Self::light(),
            UiTheme::Dark => Self::dark(),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            toolbar_bg: Color32::from_rgb(0xEE, 0xF6, 0xFA),
            panel_bg: Color32::from_rgb(0xF8, 0xFB, 0xFD),
            canvas_bg: Color32::from_rgb(0xE3, 0xED, 0xF4),
            border: Color32::from_rgb(0xCE, 0xE0, 0xEB),
            text: Color32::from_rgb(0x13, 0x20, 0x2B),
            text_muted: Color32::from_rgb(0x51, 0x67, 0x79),
            accent: Color32::from_rgb(0x0C, 0x6F, 0xA6),
            accent_hover: Color32::from_rgb(0x09, 0x59, 0x85),
            accent_soft: Color32::from_rgb(0xDF, 0xF1, 0xFC),
            on_accent: Color32::WHITE,
            field_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            header_bg: Color32::from_rgb(0x13, 0x5A, 0x84),
            header_border: Color32::from_rgb(0x26, 0x72, 0x9E),
            header_fg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            header_fg_muted: Color32::from_rgb(0xCB, 0xE8, 0xF8),
            header_control_hover: Color32::from_rgb(0x1B, 0x6E, 0x9E),
            header_active_bg: Color32::from_rgb(0x82, 0xCA, 0xF2),
            header_active_fg: Color32::from_rgb(0x09, 0x32, 0x4A),
            danger_fg: Color32::from_rgb(0xB4, 0x28, 0x28),
            danger_border: Color32::from_rgb(0xE4, 0xBE, 0xBE),
            danger_bg: Color32::from_rgb(0xFD, 0xF5, 0xF5),
            success_fg: Color32::from_rgb(0x15, 0x80, 0x3D),
            success_border: Color32::from_rgb(0x9E, 0xDE, 0xB8),
            success_bg: Color32::from_rgb(0xEC, 0xFD, 0xF3),
            warning_fg: Color32::from_rgb(0xB4, 0x53, 0x09),
            warning_border: Color32::from_rgb(0xE8, 0xC5, 0x9B),
            warning_bg: Color32::from_rgb(0xFE, 0xF7, 0xEC),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            toolbar_bg: Color32::from_rgb(0x27, 0x2B, 0x32),
            panel_bg: Color32::from_rgb(0x20, 0x23, 0x29),
            canvas_bg: Color32::from_rgb(0x19, 0x1B, 0x20),
            border: Color32::from_rgb(0x3E, 0x45, 0x52),
            text: Color32::from_rgb(0xEF, 0xF2, 0xF7),
            text_muted: Color32::from_rgb(0xA3, 0xAC, 0xB9),
            accent: Color32::from_rgb(0x82, 0xCA, 0xF2),
            accent_hover: Color32::from_rgb(0x9F, 0xD7, 0xF7),
            accent_soft: Color32::from_rgb(0x1F, 0x3A, 0x4A),
            on_accent: Color32::from_rgb(0x09, 0x24, 0x34),
            field_bg: Color32::from_rgb(0x2F, 0x34, 0x3D),
            header_bg: Color32::from_rgb(0x27, 0x2B, 0x32),
            header_border: Color32::from_rgb(0x3E, 0x45, 0x52),
            header_fg: Color32::from_rgb(0xEF, 0xF2, 0xF7),
            header_fg_muted: Color32::from_rgb(0xA3, 0xAC, 0xB9),
            header_control_hover: Color32::from_rgb(0x33, 0x38, 0x42),
            header_active_bg: Color32::from_rgb(0x1F, 0x3A, 0x4A),
            header_active_fg: Color32::from_rgb(0x82, 0xCA, 0xF2),
            danger_fg: Color32::from_rgb(0xF0, 0x7A, 0x7A),
            danger_border: Color32::from_rgb(0x5E, 0x31, 0x36),
            danger_bg: Color32::from_rgb(0x2D, 0x1C, 0x20),
            success_fg: Color32::from_rgb(0x3E, 0xD0, 0x76),
            success_border: Color32::from_rgb(0x23, 0x5B, 0x3B),
            success_bg: Color32::from_rgb(0x14, 0x2B, 0x1E),
            warning_fg: Color32::from_rgb(0xF5, 0x9E, 0x0B),
            warning_border: Color32::from_rgb(0x61, 0x44, 0x17),
            warning_bg: Color32::from_rgb(0x2B, 0x22, 0x14),
        }
    }
}

/// Applies the selected studio palette to standard `egui` widgets.
pub fn apply_visuals(ctx: &egui::Context, theme: UiTheme) {
    let t = Tokens::for_theme(theme);
    let egui_theme = match theme {
        UiTheme::Light => egui::Theme::Light,
        UiTheme::Dark => egui::Theme::Dark,
    };
    let active_style = ctx.style_of(egui_theme);
    let needs_apply = ctx.theme() != egui_theme
        || active_style.visuals.dark_mode != t.is_dark
        || active_style.visuals.panel_fill != t.panel_bg
        || active_style.visuals.extreme_bg_color != t.field_bg
        || active_style.interaction.selectable_labels
        || (active_style.animation_time - STANDARD_DURATION_S).abs() > 1e-4;
    if !needs_apply {
        return;
    }

    ctx.set_theme(egui_theme);
    let mut visuals = if t.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.override_text_color = Some(t.text);
    visuals.panel_fill = t.panel_bg;
    visuals.window_fill = t.field_bg;
    visuals.window_stroke = egui::Stroke::new(1.0, t.border);
    visuals.faint_bg_color = t.toolbar_bg;
    visuals.extreme_bg_color = t.field_bg;
    visuals.selection.bg_fill = t.accent_soft;
    visuals.selection.stroke = egui::Stroke::new(1.5, t.accent);

    let control_radius = egui::CornerRadius::same(7);
    visuals.widgets.noninteractive.bg_fill = t.panel_bg;
    visuals.widgets.noninteractive.weak_bg_fill = t.toolbar_bg;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, t.border);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.noninteractive.corner_radius = control_radius;

    visuals.widgets.inactive.bg_fill = t.field_bg;
    visuals.widgets.inactive.weak_bg_fill = t.field_bg;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, t.border);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.inactive.corner_radius = control_radius;

    visuals.widgets.hovered.bg_fill = t.accent_soft;
    visuals.widgets.hovered.weak_bg_fill = t.accent_soft;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, t.accent);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.hovered.corner_radius = control_radius;

    visuals.widgets.active.bg_fill = t.accent;
    visuals.widgets.active.weak_bg_fill = t.accent;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, t.accent);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, t.on_accent);
    visuals.widgets.active.corner_radius = control_radius;

    visuals.widgets.open.bg_fill = t.accent_soft;
    visuals.widgets.open.weak_bg_fill = t.accent_soft;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, t.accent);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.open.corner_radius = control_radius;

    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.animation_time = STANDARD_DURATION_S;
        style.scroll_animation =
            egui::style::ScrollAnimation::new(1100.0, egui::Rangef::new(0.10, 0.24));
        style.interaction.tooltip_delay = TOOLTIP_DELAY_S;
        style.interaction.tooltip_grace_time = TOOLTIP_GRACE_S;
        style.interaction.selectable_labels = false;
    });
}

#[inline]
pub fn clamp01(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
pub fn sanitize_dt(dt: f32) -> f32 {
    if dt.is_finite() && dt > 0.0 {
        dt.min(MAX_FRAME_DT_S)
    } else {
        0.0
    }
}

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

#[inline]
pub fn smoothstep(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * (3.0 - 2.0 * t)
}

/// Standard UI button & option-switch easing (`cubic-bezier(0.4, 0.0, 0.2, 1.0)`).
#[inline]
pub fn ease_standard(t: f32) -> f32 {
    let t = clamp01(t);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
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

#[inline]
pub fn hover_factor(ctx: &egui::Context, id: egui::Id, active: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, active, BUTTON_DURATION_S, ease_standard)
}

#[inline]
pub fn select_factor(ctx: &egui::Context, id: egui::Id, selected: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, selected, SWITCH_DURATION_S, ease_standard)
}

#[inline]
pub fn press_factor(ctx: &egui::Context, id: egui::Id, pressed: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, pressed, PRESS_DURATION_S, ease_standard)
}

#[inline]
pub fn enabled_factor(ctx: &egui::Context, id: egui::Id, enabled: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, enabled, BUTTON_DURATION_S, ease_standard)
}

#[inline]
pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    let u = clamp01(t);
    a + (b - a) * u
}

#[inline]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, clamp01(t))
}

#[derive(Clone, Copy, Debug)]
struct EasedScalarState {
    start: f32,
    current: f32,
    target: f32,
    progress: f32,
    last_pass_nr: u64,
}

pub fn eased_value(ctx: &egui::Context, id: egui::Id, target: f32, duration_s: f32) -> f32 {
    eased_value_with_easing(ctx, id, target, duration_s, ease_out_cubic)
}

pub fn eased_value_with_easing(
    ctx: &egui::Context,
    id: egui::Id,
    target: f32,
    duration_s: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    if !target.is_finite() {
        return 0.0;
    }
    if !duration_s.is_finite() || duration_s <= 0.0 {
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
                st.start = st.current;
                st.target = target;
                st.progress = 0.0;
                st.last_pass_nr = pass;
            } else if st.progress < 1.0 && st.last_pass_nr != pass {
                st.progress = (st.progress + dt / duration_s).min(1.0);
                st.current = if st.progress >= 1.0 {
                    st.target
                } else {
                    lerp_f32(st.start, st.target, clamp01(easing(st.progress)))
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

#[derive(Clone, Debug)]
struct RevealKeyState<K> {
    last_key: K,
    progress: f32,
    last_pass_nr: u64,
}

pub fn step_reveal_key<K: Clone + PartialEq + Send + Sync + 'static>(
    ctx: &egui::Context,
    id: egui::Id,
    key: K,
    duration_s: f32,
) -> f32 {
    let storage_id = id.with("papercraft_srv_reveal_key");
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
                st.progress = (st.progress + dt / duration_s.max(0.001)).min(1.0);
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
    lerp_f32(0.86, 1.0, ease_out_cubic(p))
}

pub fn animated_collapse(
    ui: &mut egui::Ui,
    id: egui::Id,
    open: bool,
    fallback_h: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let reveal =
        ui.ctx()
            .animate_bool_with_time_and_easing(id, open, MICRO_DURATION_S, ease_out_cubic);
    if !open && reveal <= 0.001 {
        return;
    }
    let height_id = id.with("collapse_h");
    let cached_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(height_id))
        .filter(|h| h.is_finite() && *h > 1.0);
    let content_scope_id = id.with("collapse_content");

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

    let avail_w = ui.available_width().max(1.0);
    let known_h = cached_h.unwrap_or_else(|| fallback_h.max(1.0));
    let target_h = (known_h * smoothstep(reveal)).max(0.0);
    if target_h <= 0.5 {
        return;
    }
    let (slot_rect, _) =
        ui.allocate_exact_size(egui::vec2(avail_w, target_h), egui::Sense::hover());
    let clip_rect = ui.clip_rect().intersect(slot_rect);
    let child_max = egui::Rect::from_min_size(
        slot_rect.min,
        egui::vec2(avail_w, (known_h.max(fallback_h) + 64.0).max(200.0)),
    );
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
        child.disable();
    }
    add_contents(&mut child);
    let measured_h = child.min_rect().height();
    if measured_h.is_finite() && measured_h > 1.0 {
        ui.ctx().data_mut(|d| d.insert_temp(height_id, measured_h));
    }
}

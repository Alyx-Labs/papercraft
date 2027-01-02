//! Shared low-noise UI primitives matching PaperCraft's modern squircle cards, tactile buttons,
//! form inputs, pills, and typography.

use egui::{Color32, CornerRadius, Margin, Sense, Stroke, Vec2};

use crate::controller::{NoticeBanner, NoticeTone, ServerStatus};
use crate::icons::{Icon, icon_button, paint_icon};
use crate::squircle::{
    SquircleFrame, SquircleSurface, paint_squircle_stroke, paint_squircle_surface,
};
use crate::theme::{
    Tokens, layout_button_label, lerp_color, lerp_f32, ui_caption, ui_heading, ui_label,
    ui_label_strong, ui_subtitle,
};

pub const CARD_RADIUS: u8 = 12;
pub const WELL_RADIUS: u8 = 10;
pub const CONTROL_RADIUS: u8 = 9;
pub const INPUT_HEIGHT: f32 = 34.0;
pub const ACTION_BUTTON_HEIGHT: f32 = 32.0;
pub const COMPACT_HEADER_BREAKPOINT: f32 = 600.0;

/// Elevated surface card matching PaperCraft's inspector/modal `card_frame`.
pub fn card_frame(t: &Tokens) -> SquircleFrame {
    SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.surface_rim()))
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::symmetric(18, 16))
}

/// Soft recessed inner container matching PaperCraft's `recessed_well_frame`.
pub fn recessed_well_frame(t: &Tokens) -> SquircleFrame {
    SquircleFrame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.hairline()))
        .corner_radius(WELL_RADIUS)
        .inner_margin(Margin::symmetric(12, 10))
}

pub fn draw_section_panel(ui: &mut egui::Ui, t: &Tokens, body: impl FnOnce(&mut egui::Ui)) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        body(ui);
    });
}

pub fn draw_soft_strip(
    ui: &mut egui::Ui,
    fill: Color32,
    stroke: Stroke,
    margin: Margin,
    body: impl FnOnce(&mut egui::Ui),
) {
    SquircleFrame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(WELL_RADIUS)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui);
        });
}

pub struct PageHeaderBadge<'a> {
    pub label: &'a str,
    pub fill: Color32,
    pub border: Color32,
    pub fg: Color32,
}

pub fn draw_page_header(
    ui: &mut egui::Ui,
    title: &str,
    badge: Option<PageHeaderBadge<'_>>,
    subtitle: &str,
    t: &Tokens,
    right_content: impl FnOnce(&mut egui::Ui),
) {
    let avail_w = ui.available_width();
    if avail_w >= COMPACT_HEADER_BREAKPOINT {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(ui_heading(title, 20.0, t.text));
            if let Some(b) = badge {
                draw_compact_pill(ui, None, b.label, b.fill, b.border, b.fg);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                right_content(ui);
            });
        });
        if !subtitle.is_empty() {
            ui.add_space(4.0);
            ui.add(egui::Label::new(ui_subtitle(subtitle, t.text_muted)).wrap());
        }
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(ui_heading(title, 18.5, t.text));
            if let Some(b) = badge {
                draw_compact_pill(ui, None, b.label, b.fill, b.border, b.fg);
            }
        });
        if !subtitle.is_empty() {
            ui.add_space(3.0);
            ui.add(egui::Label::new(ui_caption(subtitle, t.text_muted)).wrap());
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.spacing_mut().item_spacing.y = 6.0;
            right_content(ui);
        });
    }
}

/// Renders a card section header matching PaperCraft's `section_card_header` (`18px` icon tinted
/// with `t.accent_icon_fg()`, bold heading, and muted plain-English subtitle).
pub fn draw_section_header(ui: &mut egui::Ui, icon: Icon, title: &str, subtitle: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        paint_icon(ui.painter(), ir, icon, t.accent_icon_fg());
        ui.add(egui::Label::new(ui_heading(title, 15.5, t.text)).wrap());
    });
    if !subtitle.is_empty() {
        ui.add_space(3.0);
        ui.add(egui::Label::new(ui_subtitle(subtitle, t.text_muted)).wrap());
    }
}

pub fn draw_status_pill(ui: &mut egui::Ui, status: &ServerStatus, on_header: bool, t: &Tokens) {
    let (fill, border, fg, icon, label) = match status {
        ServerStatus::Running => (
            t.success_bg,
            t.success_border,
            t.success_fg,
            Icon::CheckCircle,
            "Running",
        ),
        ServerStatus::Stopped => {
            if on_header {
                (
                    t.header_track_bg,
                    t.surface_rim(),
                    t.text_muted,
                    Icon::Server,
                    "Stopped",
                )
            } else {
                (
                    t.toolbar_bg,
                    t.surface_rim(),
                    t.text_muted,
                    Icon::Server,
                    "Stopped",
                )
            }
        }
        ServerStatus::Error(_) => (
            t.danger_bg,
            t.danger_border,
            t.danger_fg,
            Icon::AlertCircle,
            "Needs attention",
        ),
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                paint_icon(ui.painter(), ir, icon, fg);
                ui.label(ui_label_strong(label, 12.0, fg));
            });
        });
}

pub fn draw_banner(
    ui: &mut egui::Ui,
    banner: &NoticeBanner,
    dismissible: bool,
    t: &Tokens,
) -> bool {
    let mut dismissed = false;
    let (bg, border, fg, icon_fg, icon) = match banner.tone {
        NoticeTone::Info => (
            t.accent_soft,
            t.accent,
            t.text,
            t.accent_icon_fg(),
            Icon::Info,
        ),
        NoticeTone::Success => (
            t.success_bg,
            t.success_border,
            t.success_fg,
            t.success_fg,
            Icon::CheckCircle,
        ),
        NoticeTone::Warning => (
            t.warning_bg,
            t.warning_border,
            t.warning_fg,
            t.warning_fg,
            Icon::AlertCircle,
        ),
        NoticeTone::Error => (
            t.danger_bg,
            t.danger_border,
            t.danger_fg,
            t.danger_fg,
            Icon::AlertCircle,
        ),
    };
    SquircleFrame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(WELL_RADIUS)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let close_reserve = if dismissible { 38.0 } else { 0.0 };
            let text_w = (ui.available_width() - 22.0 - close_reserve).max(80.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                paint_icon(ui.painter(), ir, icon, icon_fg);
                ui.allocate_ui_with_layout(
                    Vec2::new(text_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add(egui::Label::new(ui_label(&banner.text, 12.0, fg)).wrap());
                    },
                );
                if dismissible {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, None, false, true, t)
                            .on_hover_text("Dismiss message")
                            .clicked()
                        {
                            dismissed = true;
                        }
                    });
                }
            });
        });
    dismissed
}

/// Paints PaperCraft's canonical outlined input shell with smooth hover lift and accent focus ring.
pub fn paint_input_shell(
    ui: &egui::Ui,
    box_rect: egui::Rect,
    edit_id: egui::Id,
    border_override: Option<Color32>,
    t: &Tokens,
) {
    let enabled = ui.is_enabled();
    let has_focus = enabled && ui.ctx().memory(|m| m.has_focus(edit_id));
    let is_hovered = enabled && !has_focus && ui.rect_contains_pointer(box_rect);
    let focus_t = crate::theme::hover_factor(ui.ctx(), edit_id.with("focus_t"), has_focus);
    let hover_t = crate::theme::hover_factor(ui.ctx(), edit_id.with("hover_t"), is_hovered);

    let rest_fill = if enabled {
        t.field_bg
    } else {
        lerp_color(t.field_bg, t.panel_bg, 0.5)
    };
    let hover_fill = lerp_color(rest_fill, t.accent_soft, 0.24);
    let fill = lerp_color(rest_fill, hover_fill, hover_t);

    let stroke = if let Some(semantic) = border_override {
        Stroke::new(
            lerp_f32(1.2, 1.5, focus_t),
            lerp_color(semantic, t.accent, focus_t),
        )
    } else if focus_t > 0.01 {
        Stroke::new(
            lerp_f32(1.0, 1.5, focus_t),
            lerp_color(t.control_border(), t.accent, focus_t),
        )
    } else {
        let hover_border = lerp_color(t.control_border(), t.text_muted, 0.35);
        Stroke::new(1.0, lerp_color(t.control_border(), hover_border, hover_t))
    };

    paint_squircle_surface(
        ui.painter(),
        box_rect,
        SquircleSurface {
            fill,
            stroke,
            corner_radius: CONTROL_RADIUS,
            shadow: None,
        },
    );
}

pub fn draw_singleline_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
    hint: &str,
    value: &mut String,
    t: &Tokens,
) {
    let input_w = width.max(60.0).min(ui.available_width().max(60.0));
    let (box_rect, _) = ui.allocate_exact_size(Vec2::new(input_w, INPUT_HEIGHT), Sense::hover());
    let edit_id = ui.make_persistent_id(id_salt);
    paint_input_shell(ui, box_rect, edit_id, None, t);

    let inner_rect = box_rect.shrink2(Vec2::new(10.0, 2.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.add_sized(
        inner_rect.size(),
        egui::TextEdit::singleline(value)
            .id(edit_id)
            .desired_width(inner_rect.width())
            .hint_text(ui_label(hint, 12.5, t.text_muted))
            .margin(Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .frame(egui::Frame::NONE)
            .font(crate::theme::ui_regular_font(12.5))
            .text_color(t.text),
    );
}

/// Recessed metric tile used inside Overview's Activity & Storage card.
pub fn draw_metric_tile(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    label: &str,
    value: &str,
    value_size: f32,
    t: &Tokens,
) {
    recessed_well_frame(t)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if let Some(ic) = icon {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                    paint_icon(ui.painter(), ir, ic, t.icon_fg_muted);
                }
                ui.add(egui::Label::new(ui_label(label, 11.5, t.text_muted)).wrap());
            });
            ui.label(ui_heading(value, value_size, t.text));
        });
}

pub fn draw_hairline(ui: &mut egui::Ui, t: &Tokens) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, t.hairline()),
    );
}

pub fn draw_compact_pill(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    label: &str,
    fill: Color32,
    border: Color32,
    fg: Color32,
) {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if let Some(ic) = icon {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(12.5), Sense::hover());
                    paint_icon(ui.painter(), ir, ic, fg);
                }
                ui.label(ui_label_strong(label, 11.5, fg));
            });
        });
}

pub fn draw_interactive_pill(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    label: &str,
    fill: Color32,
    border: Color32,
    fg: Color32,
    tooltip: &str,
) -> egui::Response {
    let galley = layout_button_label(ui.painter(), label, 11.5, fg);
    let icon_dim = 12.5_f32;
    let pad_x = 10.0_f32;
    let icon_gap = 5.0_f32;
    let icon_w = if icon.is_some() {
        icon_dim + icon_gap
    } else {
        0.0
    };
    let width = pad_x * 2.0 + icon_w + galley.size().x;
    let height = 26.0_f32;
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov_t = crate::theme::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let active_border = lerp_color(border, fg, hov_t);
        p.rect_filled(rect, CornerRadius::same(13), fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(13),
            Stroke::new(1.0, active_border),
            egui::StrokeKind::Inside,
        );
        let text_x = match icon {
            Some(ic) => {
                let ir = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + pad_x + icon_dim * 0.5, rect.center().y),
                    Vec2::splat(icon_dim),
                );
                paint_icon(p, ir, ic, fg);
                ir.right() + icon_gap
            }
            None => rect.left() + pad_x,
        };
        let text_pos = egui::pos2(text_x, rect.center().y - galley.size().y * 0.5);
        p.galley(text_pos, galley, fg);
    }
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if !tooltip.is_empty() {
        resp = resp.on_hover_text(tooltip);
    }
    resp
}

pub fn measure_compact_pill_width(ui: &egui::Ui, has_icon: bool, label: &str) -> f32 {
    let galley = layout_button_label(ui.painter(), label, 11.5, Color32::WHITE);
    let icon_w = if has_icon { 12.5 + 5.0 } else { 0.0 };
    16.0 + icon_w + galley.size().x + 2.0
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillButtonVariant {
    Primary,
    Secondary,
    Danger,
}

#[derive(Clone, Copy)]
struct TactilePillSpec<'a> {
    icon: Option<Icon>,
    label: &'a str,
    variant: PillButtonVariant,
    min_width: f32,
    height: f32,
    enabled: bool,
}

fn draw_tactile_pill_button(
    ui: &mut egui::Ui,
    spec: TactilePillSpec<'_>,
    t: &Tokens,
) -> egui::Response {
    let TactilePillSpec {
        icon,
        label,
        variant,
        min_width,
        height,
        enabled,
    } = spec;
    let is_primary = variant == PillButtonVariant::Primary;
    let is_danger = variant == PillButtonVariant::Danger;
    let rest_fg = match variant {
        PillButtonVariant::Primary => t.primary_btn_fg,
        PillButtonVariant::Secondary => t.text,
        PillButtonVariant::Danger => t.danger_fg,
    };
    let disabled_fg = if is_primary {
        t.text_muted.gamma_multiply(0.8)
    } else {
        t.text_muted.gamma_multiply(0.68)
    };
    let galley = layout_button_label(
        ui.painter(),
        label,
        12.5,
        if enabled { rest_fg } else { disabled_fg },
    );
    let pad_x = 13.0_f32;
    let icon_dim = 14.0_f32;
    let gap = 6.0_f32;
    let icon_w = if icon.is_some() { icon_dim + gap } else { 0.0 };
    let width = (pad_x * 2.0 + icon_w + galley.size().x).max(min_width);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));

    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let hover_t = crate::theme::hover_factor(ui.ctx(), resp.id.with("hov"), hovered);
        let press_t = crate::theme::press_factor(ui.ctx(), resp.id.with("prs"), pressed);
        let enabled_t = crate::theme::enabled_factor(ui.ctx(), resp.id.with("en"), enabled);

        let (off_fill, on_fill, hov_fill, off_border, on_border, hov_border) = match variant {
            PillButtonVariant::Primary => (
                t.primary_btn_disabled_bg(),
                t.primary_btn_bg,
                t.primary_btn_hover,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
            ),
            PillButtonVariant::Secondary => (
                t.secondary_btn_disabled_bg(),
                t.secondary_btn_bg(),
                t.secondary_btn_hover_bg(),
                t.hairline(),
                t.control_border(),
                lerp_color(t.border, t.text_muted, 0.35),
            ),
            PillButtonVariant::Danger => (
                t.secondary_btn_disabled_bg(),
                t.danger_bg,
                lerp_color(t.danger_bg, t.danger_fg, 0.14),
                t.hairline(),
                t.danger_border,
                t.danger_fg,
            ),
        };
        let on_hover_fill = lerp_color(on_fill, hov_fill, hover_t);
        let mut fill = lerp_color(off_fill, on_hover_fill, enabled_t);
        if press_t > 0.001 {
            let press_tint = if is_primary {
                Color32::from_black_alpha(if t.is_dark { 60 } else { 44 })
            } else if is_danger {
                t.danger_fg.gamma_multiply(0.18)
            } else {
                t.text.gamma_multiply(0.10)
            };
            fill = lerp_color(fill, press_tint, press_t * 0.45);
        }
        let on_hover_border = lerp_color(on_border, hov_border, hover_t);
        let border = lerp_color(off_border, on_hover_border, enabled_t);
        let fg = lerp_color(disabled_fg, rest_fg, enabled_t);
        let stroke = if is_primary {
            if enabled_t > 0.01 {
                Stroke::new(0.75, t.button_inner_rim(true).gamma_multiply(enabled_t))
            } else {
                Stroke::NONE
            }
        } else {
            Stroke::new(1.0, border)
        };
        let elev = enabled_t * (1.0 - press_t * 0.85);
        let shadow = (elev > 0.02).then(|| {
            if is_primary {
                t.primary_button_shadow(elev)
            } else {
                t.button_shadow(elev)
            }
        });
        let paint_rect = rect.shrink(0.5 * press_t);
        paint_squircle_surface(
            ui.painter(),
            paint_rect,
            SquircleSurface {
                fill,
                stroke,
                corner_radius: CONTROL_RADIUS,
                shadow,
            },
        );
        if enabled && resp.has_focus() {
            paint_squircle_stroke(
                ui.painter(),
                paint_rect.expand(1.5),
                f32::from(CONTROL_RADIUS + 1),
                Stroke::new(2.0, t.focus_ring_color()),
            );
        }

        let content_w = icon_w + galley.size().x;
        let start_x = paint_rect.center().x - content_w * 0.5;
        let text_x = match icon {
            Some(ic) => {
                let ir = egui::Rect::from_center_size(
                    egui::pos2(start_x + icon_dim * 0.5, paint_rect.center().y),
                    Vec2::splat(icon_dim),
                );
                paint_icon(ui.painter(), ir, ic, fg);
                ir.right() + gap
            }
            None => start_x,
        };
        let text_pos = egui::pos2(text_x, paint_rect.center().y - galley.size().y * 0.5);
        ui.painter()
            .galley_with_override_text_color(text_pos, galley, fg);
    }

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn primary_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    draw_tactile_pill_button(
        ui,
        TactilePillSpec {
            icon: Some(icon),
            label,
            variant: PillButtonVariant::Primary,
            min_width: 82.0,
            height: ACTION_BUTTON_HEIGHT,
            enabled,
        },
        t,
    )
}

pub fn header_primary_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    draw_tactile_pill_button(
        ui,
        TactilePillSpec {
            icon: Some(icon),
            label,
            variant: PillButtonVariant::Primary,
            min_width: 82.0,
            height: ACTION_BUTTON_HEIGHT,
            enabled,
        },
        t,
    )
}

pub fn secondary_button(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    draw_tactile_pill_button(
        ui,
        TactilePillSpec {
            icon: None,
            label,
            variant: PillButtonVariant::Secondary,
            min_width: 74.0,
            height: ACTION_BUTTON_HEIGHT,
            enabled,
        },
        t,
    )
}

pub fn fixed_secondary_button(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    draw_tactile_pill_button(
        ui,
        TactilePillSpec {
            icon: None,
            label,
            variant: PillButtonVariant::Secondary,
            min_width: width,
            height: ACTION_BUTTON_HEIGHT,
            enabled,
        },
        t,
    )
}

pub fn danger_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    draw_tactile_pill_button(
        ui,
        TactilePillSpec {
            icon: Some(icon),
            label,
            variant: PillButtonVariant::Danger,
            min_width: 80.0,
            height: ACTION_BUTTON_HEIGHT,
            enabled,
        },
        t,
    )
}

pub fn danger_labeled_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let galley = layout_button_label(ui.painter(), label, 12.5, Color32::WHITE);
    (10.0 + 15.0 + 6.0 + galley.size().x + 11.0).max(30.0)
}

pub fn danger_labeled_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let icon_dim = 15.0_f32;
    let height = 30.0_f32;
    let pad_left = 10.0_f32;
    let gap = 6.0_f32;
    let pad_right = 11.0_f32;
    let galley = layout_button_label(ui.painter(), label, 12.5, t.danger_fg);
    let width = (pad_left + icon_dim + gap + galley.size().x + pad_right).max(30.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov_t = crate::theme::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let sel_t = crate::theme::hover_factor(ui.ctx(), resp.id.with("sel"), selected);
        let press_t = crate::theme::press_factor(
            ui.ctx(),
            resp.id.with("prs"),
            resp.is_pointer_button_down_on(),
        );
        let rest_fill = lerp_color(
            t.danger_bg,
            lerp_color(t.danger_bg, t.danger_fg, 0.14),
            (hov_t + press_t * 0.35).clamp(0.0, 1.0),
        );
        let fill = lerp_color(rest_fill, t.danger_border.gamma_multiply(0.55), sel_t);
        let border = lerp_color(t.danger_border, t.danger_fg, sel_t.max(hov_t));
        let paint_rect = rect.shrink(0.5 * press_t);
        let elev = 1.0 - press_t * 0.85;
        paint_squircle_surface(
            p,
            paint_rect,
            SquircleSurface {
                fill,
                stroke: Stroke::new(lerp_f32(1.0, 1.4, sel_t), border),
                corner_radius: CONTROL_RADIUS,
                shadow: (elev > 0.02).then(|| t.button_shadow(elev)),
            },
        );
        let ir = egui::Rect::from_center_size(
            egui::pos2(
                paint_rect.left() + pad_left + icon_dim * 0.5,
                paint_rect.center().y,
            ),
            Vec2::splat(icon_dim),
        );
        paint_icon(p, ir, icon, t.danger_fg);
        let text_pos = egui::pos2(
            ir.right() + gap,
            paint_rect.center().y - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, t.danger_fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub struct ManualConfirmInputSpec<'a> {
    pub id_salt: &'a str,
    pub width: f32,
    pub hint: &'a str,
    pub border_color: Color32,
    pub matched: bool,
}

pub struct ManualConfirmInputResult {
    pub edit_id: egui::Id,
    pub changed: bool,
    pub enter_pressed: bool,
    pub paste_blocked: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipboardEventAction {
    Keep,
    Drop,
    BlockPaste,
}

fn classify_clipboard_event(
    event: &egui::Event,
    has_focus: bool,
    pointer_inside: bool,
    box_rect: egui::Rect,
    target_accesskit_id: egui::accesskit::NodeId,
) -> ClipboardEventAction {
    match event {
        egui::Event::Paste(_) if has_focus || pointer_inside => ClipboardEventAction::BlockPaste,
        egui::Event::MiddleClickPaste { pos, .. } if has_focus || box_rect.contains(*pos) => {
            ClipboardEventAction::BlockPaste
        }
        egui::Event::Copy | egui::Event::Cut if has_focus => ClipboardEventAction::Drop,
        egui::Event::AccessKitActionRequest(req)
            if req.target_node == target_accesskit_id
                && matches!(
                    req.action,
                    egui::accesskit::Action::ReplaceSelectedText
                        | egui::accesskit::Action::SetValue
                ) =>
        {
            ClipboardEventAction::BlockPaste
        }
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if has_focus => {
            let cmd = modifiers.command || modifiers.ctrl;
            if (cmd && *key == egui::Key::V) || (modifiers.shift && *key == egui::Key::Insert) {
                ClipboardEventAction::BlockPaste
            } else if cmd && matches!(*key, egui::Key::C | egui::Key::X | egui::Key::Insert) {
                ClipboardEventAction::Drop
            } else {
                ClipboardEventAction::Keep
            }
        }
        _ => ClipboardEventAction::Keep,
    }
}

fn suppress_clipboard_events(ui: &egui::Ui, edit_id: egui::Id, box_rect: egui::Rect) -> bool {
    let has_focus = ui.ctx().memory(|m| m.has_focus(edit_id));
    let pointer_inside = ui.rect_contains_pointer(box_rect);
    if !has_focus && !pointer_inside {
        return false;
    }
    let target_accesskit_id = edit_id.accesskit_id();
    let mut paste_blocked = false;
    ui.ctx().input_mut(|i| {
        i.events.retain(|event| {
            match classify_clipboard_event(
                event,
                has_focus,
                pointer_inside,
                box_rect,
                target_accesskit_id,
            ) {
                ClipboardEventAction::Keep => true,
                ClipboardEventAction::Drop => false,
                ClipboardEventAction::BlockPaste => {
                    paste_blocked = true;
                    false
                }
            }
        });
    });
    paste_blocked
}

pub fn draw_manual_confirm_input(
    ui: &mut egui::Ui,
    spec: &ManualConfirmInputSpec<'_>,
    value: &mut String,
    t: &Tokens,
) -> ManualConfirmInputResult {
    let input_width = spec.width.max(0.0).min(ui.available_width().max(0.0));
    let (box_rect, _) =
        ui.allocate_exact_size(Vec2::new(input_width, INPUT_HEIGHT), Sense::hover());
    let edit_id = ui.make_persistent_id(spec.id_salt);
    paint_input_shell(ui, box_rect, edit_id, Some(spec.border_color), t);

    let paste_blocked = suppress_clipboard_events(ui, edit_id, box_rect);
    let inner_rect = box_rect.shrink2(Vec2::new(10.0, 2.0));
    let trailing_w = if spec.matched { 20.0 } else { 0.0 };
    let text_w = (inner_rect.width() - trailing_w).max(40.0);

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 6.0;
    child.set_width(inner_rect.width());

    let resp = child.add_sized(
        Vec2::new(text_w, inner_rect.height()),
        egui::TextEdit::singleline(value)
            .id(edit_id)
            .desired_width(text_w)
            .font(crate::theme::ui_regular_font(12.5))
            .margin(Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .frame(egui::Frame::NONE)
            .text_color(t.text)
            .hint_text(ui_label(spec.hint, 12.5, t.text_muted)),
    );
    let enter_pressed = resp.lost_focus() && child.input(|i| i.key_pressed(egui::Key::Enter));
    if spec.matched {
        let (ir, _) = child.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        paint_icon(child.painter(), ir, Icon::Check, t.success_fg);
    }

    ManualConfirmInputResult {
        edit_id,
        changed: resp.changed(),
        enter_pressed,
        paste_blocked,
    }
}

pub fn user_monogram(display_name: &str, username: &str) -> String {
    display_name
        .chars()
        .chain(username.chars())
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "U".to_string(), |c| c.to_uppercase().collect::<String>())
}

pub fn short_user_id(user_id: &str) -> String {
    let prefix: String = user_id.chars().take(8).collect();
    if user_id.chars().count() > 8 {
        format!("{prefix}...")
    } else {
        prefix
    }
}

pub fn format_utc_date(created_at_ms: i64) -> String {
    if created_at_ms <= 0 {
        return "unknown date".to_string();
    }
    let secs = created_at_ms.div_euclid(1000);
    let days = secs.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

pub fn format_trash_remaining(expires_at_ms: i64, now_ms: i64) -> (String, bool) {
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    let remaining_ms = expires_at_ms.saturating_sub(now_ms).max(0);
    let days_left = if remaining_ms == 0 {
        0
    } else {
        remaining_ms.saturating_add(DAY_MS - 1) / DAY_MS
    };
    if days_left <= 0 {
        ("Expires today".to_string(), true)
    } else if days_left == 1 {
        ("1 day left to restore".to_string(), true)
    } else {
        (format!("{days_left} days left to restore"), days_left <= 3)
    }
}

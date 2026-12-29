//! Quiet, low-profile floating bottom-corner HUD for canvas history, zoom, and shortcuts.
//!
//! Renders subtle frosted capsule pills anchored to the bottom-right corner of the workspace
//! (mirrored to the bottom-left when the main toolbar is docked on the right):
//! - Home screen: the minimalist `?` Keyboard Shortcuts pill.
//! - Editor screen: Undo / Redo (`[↶ ↷]`) and Zoom (`[− 100% +]`) pills.

use egui::{Color32, FontId, Margin, Pos2, Rect, Sense, Stroke, Vec2, pos2};
use papercraft_doc::ToolbarPosition;
use papercraft_geom::{Affine2, Point};

use crate::PaperCraftApp;
use crate::icons::{Icon, paint_icon};
use crate::modal::ActiveModal;
use crate::squircle::{
    SquircleFrame, SquircleSurface, paint_squircle_filled, paint_squircle_surface,
};
use crate::theme::Tokens;

pub(crate) const HUD_MARGIN_X: f32 = 14.0;
pub(crate) const HUD_MARGIN_BOTTOM: f32 = 12.0;
pub(crate) const CAPSULE_HEIGHT_DESKTOP: f32 = 44.0;
pub(crate) const CAPSULE_HEIGHT_TOUCH: f32 = 48.0;
pub(crate) const CAPSULE_PAD_Y: f32 = 6.0;
pub(crate) const HELP_PILL_SIZE_DESKTOP: f32 = CAPSULE_HEIGHT_DESKTOP;

const MIN_WORKSPACE_HEIGHT: f32 = 96.0;
const MIN_HOME_WORKSPACE_WIDTH: f32 = 260.0;
const MIN_EDITOR_WORKSPACE_WIDTH: f32 = 200.0;

const MIN_CANVAS_ZOOM: f64 = 0.15;
const MAX_CANVAS_ZOOM: f64 = 6.0;
const ZOOM_STOPS: &[f64] = &[
    0.15, 0.25, 0.33, 0.50, 0.67, 0.75, 0.85, 1.00, 1.25, 1.50, 1.75, 2.00, 2.50, 3.00, 4.00, 5.00,
    6.00,
];
const ZOOM_MENU_PRESETS: &[f64] = &[0.50, 0.75, 1.00, 1.50, 2.00];

#[derive(Clone, Copy)]
struct HudMetrics {
    pill_h: f32,
    pill_radius: u8,
    pad_x: f32,
    pad_y: f32,
    btn_size: f32,
    btn_radius: u8,
    undo_gap: f32,
    zoom_inner_gap: f32,
    pct_w: f32,
    pct_font: f32,
    undo_icon: f32,
    zoom_icon: f32,
    help_icon: f32,
    group_gap: f32,
}

impl HudMetrics {
    const fn for_touch(touch: bool) -> Self {
        if touch {
            Self {
                pill_h: CAPSULE_HEIGHT_TOUCH,
                pill_radius: 15,
                pad_x: 7.0,
                pad_y: CAPSULE_PAD_Y,
                btn_size: CAPSULE_HEIGHT_TOUCH - CAPSULE_PAD_Y * 2.0,
                btn_radius: 11,
                undo_gap: 2.5,
                zoom_inner_gap: 2.0,
                pct_w: 54.0,
                pct_font: 14.0,
                undo_icon: 19.5,
                zoom_icon: 18.5,
                help_icon: 21.0,
                group_gap: 8.0,
            }
        } else {
            Self {
                pill_h: HELP_PILL_SIZE_DESKTOP,
                pill_radius: 14,
                pad_x: 7.0,
                pad_y: CAPSULE_PAD_Y,
                btn_size: HELP_PILL_SIZE_DESKTOP - CAPSULE_PAD_Y * 2.0,
                btn_radius: 10,
                undo_gap: 2.0,
                zoom_inner_gap: 2.0,
                pct_w: 50.0,
                pct_font: 13.0,
                undo_icon: 17.5,
                zoom_icon: 16.5,
                help_icon: 19.0,
                group_gap: 8.0,
            }
        }
    }

    const fn undo_pill_width(&self) -> f32 {
        self.pad_x * 2.0 + self.btn_size * 2.0 + self.undo_gap
    }

    const fn zoom_pill_width(&self) -> f32 {
        self.pad_x * 2.0 + self.btn_size * 2.0 + self.pct_w + self.zoom_inner_gap * 2.0
    }

    const fn help_pill_width(&self) -> f32 {
        self.pill_h
    }
}

#[cfg(target_os = "macos")]
const UNDO_TOOLTIP: &str = "Undo last edit (Cmd+Z or two-finger tap)";
#[cfg(not(target_os = "macos"))]
const UNDO_TOOLTIP: &str = "Undo last edit (Ctrl+Z or two-finger tap)";

#[cfg(target_os = "macos")]
const REDO_TOOLTIP: &str = "Redo undone edit (Cmd+Y, Cmd+Shift+Z, or three-finger tap)";
#[cfg(not(target_os = "macos"))]
const REDO_TOOLTIP: &str = "Redo undone edit (Ctrl+Y, Ctrl+Shift+Z, or three-finger tap)";

/// Returns `true` when `pos` lies inside the bottom corner HUD, preventing canvas presses
/// from starting strokes underneath even on the first frame an overlay appears.
pub(crate) fn blocks_canvas_at(app: &PaperCraftApp, pos: Pos2) -> bool {
    pos.x.is_finite()
        && pos.y.is_finite()
        && app
            .view
            .last_bottom_hud_rect
            .is_some_and(|r| r.is_positive() && r.contains(pos))
}

/// Renders the calm `?` shortcuts pill in the bottom-right corner of the Home workspace.
pub(crate) fn show_home(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    workspace_rect: Rect,
    t: &Tokens,
) {
    app.view.last_bottom_hud_rect = None;
    let safe_w = crate::safe_viewport_rect(app, ui.ctx()).width();
    if !workspace_rect.is_positive()
        || workspace_rect.width() < MIN_HOME_WORKSPACE_WIDTH
        || workspace_rect.height() < MIN_WORKSPACE_HEIGHT
        || app.view.safe_insets.ime_bottom > 0.5
        || (app.view.touch_ergonomics_active && safe_w < 600.0)
    {
        return;
    }
    let m = HudMetrics::for_touch(app.view.touch_ergonomics_active);
    let size = Vec2::splat(m.help_pill_width());
    let top_left = pos2(
        workspace_rect.right() - HUD_MARGIN_X - size.x,
        workspace_rect.bottom() - HUD_MARGIN_BOTTOM - size.y,
    );
    let interactive =
        ui.is_enabled() && app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
    let area_id = ui.make_persistent_id("papercraft_shortcuts_trigger");
    let help_clicked = egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fixed_pos(top_left)
        .default_size(size)
        .constrain_to(workspace_rect.shrink(4.0))
        .fade_in(false)
        .interactable(interactive)
        .show(ui.ctx(), |ui| draw_help_pill(app, ui, m, interactive, t))
        .inner;
    if help_clicked {
        crate::modal::open(app, ActiveModal::KeyboardShortcuts);
    }
}

/// Renders the quiet bottom-corner HUD (`Undo / Redo` and `Zoom`) over the Editor canvas.
pub(crate) fn show_editor(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    workspace_rect: Rect,
    tray_rect: Option<Rect>,
    t: &Tokens,
) {
    app.view.last_bottom_hud_rect = None;
    let m = HudMetrics::for_touch(app.view.touch_ergonomics_active);
    let show_history = !app.session.is_read_only();
    let history_w = if show_history {
        m.undo_pill_width() + m.group_gap
    } else {
        0.0
    };
    let cluster_w = history_w + m.zoom_pill_width();
    if !workspace_rect.is_positive()
        || workspace_rect.width() < (cluster_w + HUD_MARGIN_X * 2.0).max(MIN_EDITOR_WORKSPACE_WIDTH)
        || workspace_rect.height() < MIN_WORKSPACE_HEIGHT
        || app.view.safe_insets.ime_bottom > 0.5
    {
        return;
    }

    let cluster_size = Vec2::new(cluster_w, m.pill_h);
    let toolbar_pos = app.session.prefs.toolbar_position;
    let mirrored_left = toolbar_pos == ToolbarPosition::Right;
    let default_x = if mirrored_left {
        workspace_rect.left() + HUD_MARGIN_X
    } else {
        workspace_rect.right() - HUD_MARGIN_X - cluster_size.x
    };
    let default_y = workspace_rect.bottom() - HUD_MARGIN_BOTTOM - cluster_size.y;
    let candidate = Rect::from_min_size(pos2(default_x, default_y), cluster_size);
    let y = if toolbar_pos == ToolbarPosition::Bottom
        && let Some(tray) = tray_rect
        && tray.is_positive()
        && tray.expand(8.0).intersects(candidate)
    {
        (tray.top() - 8.0 - cluster_size.y).max(workspace_rect.top() + HUD_MARGIN_BOTTOM)
    } else {
        default_y
    };
    let top_left = pos2(default_x, y);

    let interactive =
        ui.is_enabled() && app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
    let area_id = ui.make_persistent_id("papercraft_bottom_hud");

    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fixed_pos(top_left)
        .default_size(cluster_size)
        .constrain_to(workspace_rect.shrink(4.0))
        .fade_in(false)
        .interactable(interactive)
        .show(ui.ctx(), |ui| {
            ui.allocate_ui_with_layout(
                cluster_size,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(m.group_gap, 0.0);
                    if mirrored_left {
                        draw_zoom_pill(app, ui, m, interactive, t);
                        if show_history {
                            draw_history_pill(app, ui, m, interactive, t);
                        }
                    } else {
                        if show_history {
                            draw_history_pill(app, ui, m, interactive, t);
                        }
                        draw_zoom_pill(app, ui, m, interactive, t);
                    }
                },
            );
        });

    if area_resp.response.rect.is_positive() {
        app.view.last_bottom_hud_rect = Some(area_resp.response.rect);
    }
}

fn pill_surface_style(hover_t: f32, active_t: f32, t: &Tokens) -> (Color32, Color32) {
    let rest_alpha = if t.is_dark { 0.86 } else { 0.91 };
    let rest_fill = t.panel_bg.gamma_multiply(rest_alpha);
    let hover_fill = t.panel_bg.gamma_multiply(0.98);
    let fill = crate::motion::lerp_color(
        crate::motion::lerp_color(rest_fill, hover_fill, hover_t),
        t.accent_soft,
        active_t,
    );

    let rest_border = t.surface_rim();
    let border_c = crate::motion::lerp_color(
        crate::motion::lerp_color(rest_border, t.control_border(), hover_t),
        t.accent.gamma_multiply(0.75),
        active_t,
    );

    (fill, border_c)
}

fn paint_slot_highlight(
    ui: &egui::Ui,
    id: egui::Id,
    rect: Rect,
    radius: u8,
    hover_t: f32,
    pressed: bool,
    t: &Tokens,
) {
    let hover_bg = t.border.gamma_multiply(if t.is_dark { 0.45 } else { 0.42 });
    let press_t = crate::motion::press_factor(ui.ctx(), id.with("prs"), pressed) * 0.38;
    let bg = crate::motion::lerp_color(
        crate::motion::lerp_color(Color32::TRANSPARENT, hover_bg, hover_t),
        t.accent_soft,
        press_t,
    );
    if bg.a() > 0 {
        paint_squircle_filled(ui.painter(), rect, f32::from(radius), bg);
    }
}

struct PillIconSpec<'a> {
    icon: Icon,
    icon_dim: f32,
    enabled: bool,
    tooltip: &'a str,
}

fn frosted_pill_frame(
    ui: &egui::Ui,
    pill_id: egui::Id,
    predicted_rect: Rect,
    m: HudMetrics,
    interactive: bool,
    t: &Tokens,
) -> SquircleFrame {
    let pointer_inside = interactive && ui.rect_contains_pointer(predicted_rect);
    let hover_t = crate::motion::hover_factor(ui.ctx(), pill_id.with("hov"), pointer_inside);
    let (fill, border_c) = pill_surface_style(hover_t, 0.0, t);

    let stroke_w = 1_i8;
    let inner_margin = Margin::symmetric(
        (m.pad_x as i8 - stroke_w).max(0),
        (m.pad_y as i8 - stroke_w).max(0),
    );
    SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border_c))
        .corner_radius(m.pill_radius)
        .shadow(t.floating_shadow())
        .inner_margin(inner_margin)
}

fn draw_pill_icon_button(
    ui: &mut egui::Ui,
    m: HudMetrics,
    spec: PillIconSpec<'_>,
    t: &Tokens,
) -> egui::Response {
    let sense = if spec.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(m.btn_size), sense);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        resp.id.with("hov"),
        spec.enabled && resp.hovered(),
    );
    let enabled_t = crate::motion::enabled_factor(ui.ctx(), resp.id.with("en"), spec.enabled);
    if ui.is_rect_visible(rect) {
        let on_rest_fg = crate::motion::lerp_color(
            t.icon_fg_muted,
            t.icon_fg,
            if t.has_custom_icon_color { 1.0 } else { 0.16 },
        );
        let off_fg = t.icon_fg_muted.gamma_multiply(0.35);
        paint_slot_highlight(
            ui,
            resp.id,
            rect,
            m.btn_radius,
            hover_t,
            spec.enabled && resp.is_pointer_button_down_on(),
            t,
        );
        let on_fg = crate::motion::lerp_color(on_rest_fg, t.icon_fg, hover_t);
        let fg = crate::motion::lerp_color(off_fg, on_fg, enabled_t);
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(spec.icon_dim));
        paint_icon(ui.painter(), icon_rect, spec.icon, fg);
    }
    let resp = resp.on_hover_text(spec.tooltip);
    if spec.enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn draw_history_pill(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    m: HudMetrics,
    interactive: bool,
    t: &Tokens,
) {
    let pill_id = ui.make_persistent_id("papercraft_hud_history_pill");
    let pill_size = Vec2::new(m.undo_pill_width(), m.pill_h);
    let predicted = Rect::from_min_size(ui.cursor().min, pill_size);
    let frame = frosted_pill_frame(ui, pill_id, predicted, m, interactive, t);
    let read_only = app.session.is_read_only();
    let can_undo = interactive && !read_only && app.session.history.can_undo();
    let undo_tip = if read_only {
        "Undo is disabled in Read-Only mode"
    } else if !app.session.history.can_undo() {
        "Nothing to undo"
    } else {
        UNDO_TOOLTIP
    };

    frame.show(ui, |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(m.btn_size * 2.0 + m.undo_gap, m.btn_size),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(m.undo_gap, 0.0);
                if draw_pill_icon_button(
                    ui,
                    m,
                    PillIconSpec {
                        icon: Icon::Undo,
                        icon_dim: m.undo_icon,
                        enabled: can_undo,
                        tooltip: undo_tip,
                    },
                    t,
                )
                .clicked()
                    && app.execute_history_step(false)
                {
                    ui.ctx().request_repaint();
                }
                let can_redo = interactive && !read_only && app.session.history.can_redo();
                let redo_tip = if read_only {
                    "Redo is disabled in Read-Only mode"
                } else if !app.session.history.can_redo() {
                    "Nothing to redo"
                } else {
                    REDO_TOOLTIP
                };
                if draw_pill_icon_button(
                    ui,
                    m,
                    PillIconSpec {
                        icon: Icon::Redo,
                        icon_dim: m.undo_icon,
                        enabled: can_redo,
                        tooltip: redo_tip,
                    },
                    t,
                )
                .clicked()
                    && app.execute_history_step(true)
                {
                    ui.ctx().request_repaint();
                }
            },
        );
    });
}

fn draw_zoom_pill(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    m: HudMetrics,
    interactive: bool,
    t: &Tokens,
) {
    let pill_id = ui.make_persistent_id("papercraft_hud_zoom_pill");
    let pill_size = Vec2::new(m.zoom_pill_width(), m.pill_h);
    let predicted = Rect::from_min_size(ui.cursor().min, pill_size);
    let frame = frosted_pill_frame(ui, pill_id, predicted, m, interactive, t);

    let eff_zoom = effective_zoom(app);
    let can_zoom_out = interactive && eff_zoom > MIN_CANVAS_ZOOM + 0.002;
    let can_zoom_in = interactive && eff_zoom < MAX_CANVAS_ZOOM - 0.002;
    let zoom_out_tip = if eff_zoom <= MIN_CANVAS_ZOOM + 0.002 {
        "Minimum zoom reached (15%)"
    } else {
        "Zoom out"
    };
    let zoom_in_tip = if eff_zoom >= MAX_CANVAS_ZOOM - 0.002 {
        "Maximum zoom reached (600%)"
    } else {
        "Zoom in (or Ctrl + Mouse Wheel)"
    };

    let frame_resp = frame.show(ui, |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(
                m.btn_size * 2.0 + m.pct_w + m.zoom_inner_gap * 2.0,
                m.btn_size,
            ),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(m.zoom_inner_gap, 0.0);

                if draw_pill_icon_button(
                    ui,
                    m,
                    PillIconSpec {
                        icon: Icon::Minus,
                        icon_dim: m.zoom_icon,
                        enabled: can_zoom_out,
                        tooltip: zoom_out_tip,
                    },
                    t,
                )
                .clicked()
                {
                    step_zoom(app, ui.ctx(), false);
                }

                draw_zoom_percent_slot(app, ui, m, interactive, t);

                if draw_pill_icon_button(
                    ui,
                    m,
                    PillIconSpec {
                        icon: Icon::Plus,
                        icon_dim: m.zoom_icon,
                        enabled: can_zoom_in,
                        tooltip: zoom_in_tip,
                    },
                    t,
                )
                .clicked()
                {
                    step_zoom(app, ui.ctx(), true);
                }
            },
        );
    });

    let pill_rect = frame_resp.response.rect;
    if interactive && ui.rect_contains_pointer(pill_rect) {
        let scroll_y = ui.ctx().input(|i| i.smooth_scroll_delta.y);
        if scroll_y.is_finite() && scroll_y.abs() > 0.1 {
            let factor = (1.0 + f64::from(scroll_y) * 0.0025).clamp(0.7, 1.4);
            apply_instant_zoom(app, factor);
            ui.ctx().request_repaint();
        }
    }
}

fn draw_zoom_percent_slot(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    m: HudMetrics,
    interactive: bool,
    t: &Tokens,
) {
    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(m.pct_w, m.btn_size), sense);
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), interactive && resp.hovered());
    if ui.is_rect_visible(rect) {
        paint_slot_highlight(
            ui,
            resp.id,
            rect,
            m.btn_radius,
            hover_t,
            interactive && resp.is_pointer_button_down_on(),
            t,
        );
        let rest_fg = crate::motion::lerp_color(t.text_muted, t.text, 0.22);
        let fg = crate::motion::lerp_color(rest_fg, t.text, hover_t);
        let pct_display = if app.view.zoom.is_finite() {
            (app.view.zoom * 100.0).round()
        } else {
            100.0
        };
        let label = format!("{pct_display:.0}%");
        let galley = ui
            .painter()
            .layout_no_wrap(label, FontId::proportional(m.pct_font), fg);
        let text_pos = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg);
    }

    let fit_view = app
        .view
        .last_canvas_rect
        .filter(|r| r.is_positive())
        .map(|r| crate::canvas::compute_fit_view(app, r));
    let at_fit = fit_view.is_some_and(|(fit_z, fit_p)| {
        (app.view.zoom - fit_z).abs() <= 0.015
            && (app.view.pan[0] - fit_p[0]).abs() <= 6.0
            && (app.view.pan[1] - fit_p[1]).abs() <= 6.0
    });
    let fit_differs_from_100 = fit_view.is_some_and(|(fit_z, _)| (fit_z - 1.0).abs() > 0.02);
    let tip = if at_fit && fit_differs_from_100 {
        "Fitted to page — click for 100%, right-click for presets, or scroll to zoom"
    } else {
        "Current zoom — click to fit page, right-click for presets, or scroll to zoom"
    };

    let resp = resp.on_hover_text(tip);
    let resp = if interactive {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };

    if interactive && resp.clicked() {
        if at_fit && fit_differs_from_100 {
            glide_to_zoom(app, ui.ctx(), 1.0);
        } else {
            app.view.motion.fit_glide_requested = true;
            ui.ctx().request_repaint();
        }
    }

    if interactive {
        egui::Popup::context_menu(&resp).width(156.0).show(|ui| {
            if zoom_menu_item(ui, Some(Icon::FitPage), "Fit Page", at_fit, true, t).clicked() {
                app.view.motion.fit_glide_requested = true;
                ui.ctx().request_repaint();
                ui.close();
            }

            let can_fit_width = app
                .view
                .last_canvas_rect
                .is_some_and(|r| r.is_positive() && r.width() > 32.0);
            if zoom_menu_item(ui, None, "Fit Width", false, can_fit_width, t).clicked() {
                glide_to_fit_width(app, ui.ctx());
                ui.close();
            }

            ui.add_space(3.0);
            let (sep_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(
                sep_rect.x_range(),
                sep_rect.center().y,
                Stroke::new(1.0, t.hairline()),
            );
            ui.add_space(3.0);

            for &preset in ZOOM_MENU_PRESETS {
                let label = format!("{:.0}%", preset * 100.0);
                let selected = (f64::from(app.view.zoom) - preset).abs() < 0.015;
                if zoom_menu_item(ui, None, &label, selected, true, t).clicked() {
                    glide_to_zoom(app, ui.ctx(), preset);
                    ui.close();
                }
            }
        });
    }
}

fn zoom_menu_item(
    ui: &mut egui::Ui,
    leading_icon: Option<Icon>,
    label: &str,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().clamp(60.0, 260.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), hovered);
        let press_t = crate::motion::press_factor(ui.ctx(), resp.id.with("prs"), pressed);
        let sel_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), enabled && selected);
        let enabled_t = crate::motion::enabled_factor(ui.ctx(), resp.id.with("en"), enabled);
        let on_fg = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let fg = crate::motion::lerp_color(t.text_muted.gamma_multiply(0.55), on_fg, enabled_t);
        let on_icon_fg = crate::motion::lerp_color(t.icon_fg, t.accent_icon_fg(), sel_t);
        let icon_fg =
            crate::motion::lerp_color(t.icon_fg_muted.gamma_multiply(0.55), on_icon_fg, enabled_t);
        let fill_t = (hov_t + press_t * 0.35).clamp(0.0, 1.0);
        if fill_t > 0.01 {
            paint_squircle_filled(
                ui.painter(),
                rect,
                8.0,
                t.border.gamma_multiply(0.45 * fill_t),
            );
        }
        let gutter_icon = if selected {
            Some(Icon::Check)
        } else {
            leading_icon
        };
        if let Some(icon) = gutter_icon {
            let icon_rect = Rect::from_center_size(
                pos2(rect.left() + 14.0, rect.center().y),
                Vec2::splat(14.0),
            );
            paint_icon(ui.painter(), icon_rect, icon, icon_fg);
        }
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), FontId::proportional(13.0), fg);
        ui.painter().galley(
            pos2(rect.left() + 30.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn draw_help_pill(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    m: HudMetrics,
    interactive: bool,
    t: &Tokens,
) -> bool {
    let modal_open = app.view.active_modal == Some(ActiveModal::KeyboardShortcuts);
    let size = Vec2::splat(m.help_pill_width());
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if interactive {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if ui.is_rect_visible(rect) {
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            resp.id.with("hov"),
            resp.hovered() && interactive && !modal_open,
        );
        let active_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("act"), modal_open);
        let (fill, border_c) = pill_surface_style(hover_t, active_t, t);
        let rest_fg = crate::motion::lerp_color(
            t.icon_fg_muted,
            t.icon_fg,
            if t.has_custom_icon_color { 1.0 } else { 0.16 },
        );
        let active_fg = if t.has_custom_icon_color {
            t.icon_fg
        } else {
            t.accent
        };
        let fg = crate::motion::lerp_color(
            crate::motion::lerp_color(rest_fg, t.icon_fg, hover_t),
            active_fg,
            active_t,
        );
        paint_squircle_surface(
            ui.painter(),
            rect,
            SquircleSurface {
                fill,
                stroke: Stroke::new(1.0, border_c),
                corner_radius: m.pill_radius,
                shadow: Some(t.floating_shadow()),
            },
        );
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(m.help_icon));
        paint_icon(ui.painter(), icon_rect, Icon::Help, fg);
    }
    let resp = if interactive {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Keyboard Shortcuts (?)")
    } else {
        resp
    };
    interactive && resp.clicked()
}

fn effective_zoom(app: &PaperCraftApp) -> f64 {
    let raw = match app.view.motion.camera_glide {
        Some(glide) => f64::from(glide.target_zoom),
        None => f64::from(app.view.zoom),
    };
    if raw.is_finite() && raw >= 0.05 {
        raw
    } else {
        1.0
    }
}

fn sanitized_doc_size(app: &PaperCraftApp) -> (f64, f64) {
    (
        f64::from(app.session.doc.width).max(64.0),
        f64::from(app.session.doc.height).max(64.0),
    )
}

fn zoom_anchor_screen(app: &PaperCraftApp, xf: Affine2) -> Point {
    let (doc_w, doc_h) = sanitized_doc_size(app);
    let tl = xf.to_screen(Point::ZERO);
    let br = xf.to_screen(Point::new(doc_w, doc_h));
    let page_screen = Rect::from_min_max(
        pos2(tl.x as f32, tl.y as f32),
        pos2(br.x as f32, br.y as f32),
    );
    if let Some(canvas_rect) = app.view.last_canvas_rect
        && canvas_rect.is_positive()
        && page_screen.contains(canvas_rect.center())
    {
        return Point::new(
            f64::from(canvas_rect.center().x),
            f64::from(canvas_rect.center().y),
        );
    }
    xf.to_screen(Point::new(doc_w * 0.5, doc_h * 0.5))
}

fn sanitized_camera_base(app: &PaperCraftApp) -> (f32, [f64; 2]) {
    let (raw_zoom, raw_pan) = match app.view.motion.camera_glide {
        Some(glide) => (glide.target_zoom, glide.target_pan),
        None => (app.view.zoom, app.view.pan),
    };
    let zoom = if raw_zoom.is_finite() && raw_zoom >= 0.05 {
        raw_zoom
    } else {
        1.0
    };
    let pan = [
        if raw_pan[0].is_finite() {
            raw_pan[0]
        } else {
            0.0
        },
        if raw_pan[1].is_finite() {
            raw_pan[1]
        } else {
            0.0
        },
    ];
    (zoom, pan)
}

fn step_zoom(app: &mut PaperCraftApp, ctx: &egui::Context, zoom_in: bool) {
    let (base_zoom, _) = sanitized_camera_base(app);
    let cur = f64::from(base_zoom);
    let target = if zoom_in {
        ZOOM_STOPS
            .iter()
            .copied()
            .find(|&stop| stop >= cur * 1.06)
            .unwrap_or(MAX_CANVAS_ZOOM)
    } else {
        ZOOM_STOPS
            .iter()
            .rev()
            .copied()
            .find(|&stop| stop <= cur / 1.06)
            .unwrap_or(MIN_CANVAS_ZOOM)
    };
    glide_to_zoom(app, ctx, target);
}

fn glide_to_zoom(app: &mut PaperCraftApp, ctx: &egui::Context, target_zoom: f64) {
    let (base_zoom, base_pan) = sanitized_camera_base(app);
    let clamped_target = target_zoom.clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
    let mut xf = Affine2::new(f64::from(base_zoom), base_pan[0], base_pan[1]);
    let anchor = zoom_anchor_screen(app, xf);
    let factor = clamped_target / f64::from(base_zoom).max(0.05);
    xf.zoom_around(anchor, factor, MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
    app.view.motion.fit_glide_requested = false;
    app.view.motion.camera_glide = Some(crate::motion::CameraGlide::new(
        app.view.zoom,
        app.view.pan,
        xf.scale as f32,
        [xf.offset_x, xf.offset_y],
        [anchor.x, anchor.y],
    ));
    ctx.request_repaint();
}

fn glide_to_fit_width(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(canvas_rect) = app.view.last_canvas_rect.filter(|r| r.is_positive()) else {
        return;
    };
    let (doc_w, doc_h) = sanitized_doc_size(app);
    let pad = (f64::from(canvas_rect.width().min(canvas_rect.height())) * 0.06).clamp(8.0, 40.0);
    let avail_w = (f64::from(canvas_rect.width()) - pad * 2.0).max(24.0);
    let target_zoom = (avail_w / doc_w).clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
    let ox = f64::from(canvas_rect.center().x) - doc_w * target_zoom * 0.5;
    let scaled_h = doc_h * target_zoom;
    let oy = if scaled_h <= f64::from(canvas_rect.height()) - pad * 2.0 {
        f64::from(canvas_rect.center().y) - scaled_h * 0.5
    } else {
        f64::from(canvas_rect.top()) + pad
    };
    app.view.motion.fit_glide_requested = false;
    app.view.motion.camera_glide = Some(crate::motion::CameraGlide::new(
        app.view.zoom,
        app.view.pan,
        target_zoom as f32,
        [ox, oy],
        [
            f64::from(canvas_rect.center().x),
            f64::from(canvas_rect.center().y),
        ],
    ));
    ctx.request_repaint();
}

fn apply_instant_zoom(app: &mut PaperCraftApp, factor: f64) {
    let (base_zoom, base_pan) = sanitized_camera_base(app);
    let mut xf = Affine2::new(f64::from(base_zoom), base_pan[0], base_pan[1]);
    let anchor = zoom_anchor_screen(app, xf);
    xf.zoom_around(anchor, factor, MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
    app.view.motion.fit_glide_requested = false;
    app.view.motion.camera_glide = None;
    let zoom = xf.scale as f32;
    app.view.zoom = zoom;
    app.view.pan = [xf.offset_x, xf.offset_y];
    app.session.zoom = zoom;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{AppScreen, motion};
    use egui::RawInput;
    use serde_json::json;

    fn step_app(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        dt: f64,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        *time += dt;
        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(*time),
                predicted_dt: dt as f32,
                events,
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn settle_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        count: usize,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for _ in 0..count {
            shapes = step_app(ctx, app, viewport, time, 0.04, Vec::new());
        }
        shapes
    }

    fn click_pos(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        pos: Pos2,
    ) {
        let _ = step_app(
            ctx,
            app,
            viewport,
            time,
            0.02,
            vec![egui::Event::PointerMoved(pos)],
        );
        for pressed in [true, false] {
            let _ = step_app(
                ctx,
                app,
                viewport,
                time,
                0.03,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }

    fn right_click_pos(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        pos: Pos2,
    ) -> Vec<egui::epaint::ClippedShape> {
        for pressed in [true, false] {
            let _ = step_app(
                ctx,
                app,
                viewport,
                time,
                0.03,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        step_app(ctx, app, viewport, time, 0.03, Vec::new())
    }

    fn find_text_center_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<Pos2> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    fn collect_texts_inside(shapes: &[egui::epaint::ClippedShape], bounds: Rect) -> Vec<String> {
        fn visit(shape: &egui::Shape, bounds: Rect, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => {
                    let r = Rect::from_min_size(t.pos, t.galley.size());
                    if bounds.intersects(r) && !t.galley.text().trim().is_empty() {
                        out.push(t.galley.text().to_string());
                    }
                }
                egui::Shape::Vec(items) => items.iter().for_each(|s| visit(s, bounds, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for c in shapes {
            visit(&c.shape, bounds, &mut out);
        }
        out
    }

    fn setup_editor_app() -> PaperCraftApp {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        app
    }

    fn desktop_hud_centers(hud_rect: Rect) -> (Pos2, Pos2, Pos2, Pos2, Pos2) {
        let m = HudMetrics::for_touch(false);
        let cy = hud_rect.center().y;
        let undo_x = hud_rect.left() + m.pad_x + m.btn_size * 0.5;
        let redo_x = undo_x + m.btn_size + m.undo_gap;
        let zoom_left = hud_rect.left() + m.undo_pill_width() + m.group_gap;
        let zoom_out_x = zoom_left + m.pad_x + m.btn_size * 0.5;
        let zoom_pct_x = zoom_out_x + m.btn_size * 0.5 + m.zoom_inner_gap + m.pct_w * 0.5;
        let zoom_in_x = zoom_pct_x + m.pct_w * 0.5 + m.zoom_inner_gap + m.btn_size * 0.5;
        (
            pos2(undo_x, cy),
            pos2(redo_x, cy),
            pos2(zoom_out_x, cy),
            pos2(zoom_pct_x, cy),
            pos2(zoom_in_x, cy),
        )
    }

    #[test]
    fn bottom_hud_renders_in_light_and_dark_themes_without_header_zoom_duplicates() {
        for theme in ["Light", "Dark"] {
            let mut app = setup_editor_app();
            app.session
                .execute("theme.set", &json!({ "theme": theme }))
                .unwrap();
            app.view.fit_requested = false;
            app.view.zoom = 1.0;

            let ctx = egui::Context::default();
            let viewport = Vec2::new(1280.0, 800.0);
            let mut time = 0.0_f64;
            let shapes = settle_frames(&ctx, &mut app, viewport, &mut time, 4);

            let canvas = app.view.last_canvas_rect.expect("canvas rect");
            let hud = app.view.last_bottom_hud_rect.expect("bottom hud rect");
            assert!(
                hud.center().x > canvas.center().x && hud.center().y > canvas.center().y,
                "{theme}: expected bottom-right HUD inside canvas {canvas:?}, got {hud:?}"
            );
            assert!(
                (hud.height() - HELP_PILL_SIZE_DESKTOP).abs() <= 0.5,
                "{theme}: expected {HELP_PILL_SIZE_DESKTOP}px HUD height, got {hud:?}"
            );

            let hud_texts = collect_texts_inside(&shapes, hud);
            assert!(
                hud_texts.iter().any(|txt| txt == "100%"),
                "{theme}: expected zoom readout inside bottom HUD: {hud_texts:?}"
            );

            let top_header_rect = Rect::from_min_max(Pos2::ZERO, pos2(1280.0, canvas.top()));
            let header_texts = collect_texts_inside(&shapes, top_header_rect);
            assert!(
                !header_texts.iter().any(|txt| txt.ends_with('%')),
                "{theme}: top toolbar must not duplicate zoom percentage: {header_texts:?}"
            );
        }
    }

    #[test]
    fn bottom_hud_undo_and_redo_step_history_without_drawing_canvas_ink() {
        let mut app = setup_editor_app();
        app.session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 140.0, "y": 140.0, "pressure": 0.6 },
                        { "x": 220.0, "y": 210.0, "pressure": 0.6 }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 1);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 4);
        let hud = app.view.last_bottom_hud_rect.expect("bottom hud rect");
        let (undo_pos, redo_pos, _, _, _) = desktop_hud_centers(hud);

        click_pos(&ctx, &mut app, viewport, &mut time, undo_pos);
        assert_eq!(
            app.session.doc.strokes.len(),
            0,
            "Undo pill must undo stroke"
        );
        assert!(app.session.history.can_redo());

        click_pos(&ctx, &mut app, viewport, &mut time, redo_pos);
        assert_eq!(
            app.session.doc.strokes.len(),
            1,
            "Redo pill must restore undone stroke without drawing stray ink (hud={hud:?}, undo={undo_pos:?}, redo={redo_pos:?})"
        );

        // Read-Only removes the history pill entirely instead of leaving disabled buttons.
        app.session
            .execute("editor.setReadOnly", &json!({ "enabled": true }))
            .unwrap();
        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 2);
        let read_only_hud = app.view.last_bottom_hud_rect.expect("read-only bottom hud");
        let m = HudMetrics::for_touch(false);
        let expected_read_only_w = m.zoom_pill_width();
        assert!(
            (read_only_hud.width() - expected_read_only_w).abs() <= 2.0,
            "Read-Only Editor HUD must contain only Zoom (expected ~{expected_read_only_w}, got {read_only_hud:?})"
        );
        assert!(read_only_hud.width() < hud.width() - m.undo_pill_width());
        click_pos(&ctx, &mut app, viewport, &mut time, undo_pos);
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn bottom_hud_zoom_controls_step_fit_scroll_and_preset_menu_cleanly() {
        let mut app = setup_editor_app();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 4);
        let canvas = app.view.last_canvas_rect.expect("canvas rect");
        let (fit_zoom, _) = crate::canvas::compute_fit_view(&app, canvas);
        assert!((app.view.zoom - fit_zoom).abs() < 0.02);

        let hud = app.view.last_bottom_hud_rect.expect("bottom hud rect");
        let (_, _, zoom_out_pos, zoom_pct_pos, zoom_in_pos) = desktop_hud_centers(hud);
        let strokes_before = app.session.doc.strokes.len();

        // Clicking `%` while already at fit (where fit != 100%) glides cleanly to 100%.
        if (fit_zoom - 1.0).abs() > 0.02 {
            click_pos(&ctx, &mut app, viewport, &mut time, zoom_pct_pos);
            let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 10);
            assert!(
                (app.view.zoom - 1.0).abs() < 0.02,
                "expected toggle to 100%, got {}",
                app.view.zoom
            );
        } else {
            app.view.zoom = 1.0;
        }

        // `+` advances cleanly along stops (100% -> 125% -> 150%), `-` steps back (150% -> 125%).
        click_pos(&ctx, &mut app, viewport, &mut time, zoom_in_pos);
        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 10);
        assert!(
            (app.view.zoom - 1.25).abs() < 0.02,
            "expected + from 100% to reach 125%, got {}",
            app.view.zoom
        );

        click_pos(&ctx, &mut app, viewport, &mut time, zoom_in_pos);
        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 10);
        assert!(
            (app.view.zoom - 1.50).abs() < 0.02,
            "expected + from 125% to reach 150%, got {}",
            app.view.zoom
        );

        click_pos(&ctx, &mut app, viewport, &mut time, zoom_out_pos);
        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 10);
        assert!(
            (app.view.zoom - 1.25).abs() < 0.02,
            "expected - from 150% to return to 125%, got {}",
            app.view.zoom
        );

        // Clicking `%` while zoomed resets smoothly to Fit Page.
        click_pos(&ctx, &mut app, viewport, &mut time, zoom_pct_pos);
        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 10);
        assert!(
            (app.view.zoom - fit_zoom).abs() < 0.02,
            "expected % click to restore fit zoom {fit_zoom}, got {}",
            app.view.zoom
        );

        // Mouse wheel over zoom pill adjusts zoom without needing Ctrl.
        let zoom_before_wheel = app.view.zoom;
        let _ = step_app(
            &ctx,
            &mut app,
            viewport,
            &mut time,
            0.03,
            vec![
                egui::Event::PointerMoved(zoom_pct_pos),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, 48.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(
            app.view.zoom > zoom_before_wheel + 0.02,
            "wheel scroll up over zoom pill must zoom in: before={zoom_before_wheel}, after={}",
            app.view.zoom
        );

        // Right-clicking `%` opens zoom preset menu and applies 200%.
        let menu_shapes = right_click_pos(&ctx, &mut app, viewport, &mut time, zoom_pct_pos);
        let preset_200 =
            find_text_center_in_shapes(&menu_shapes, "200%").expect("200% preset in zoom menu");
        click_pos(&ctx, &mut app, viewport, &mut time, preset_200);
        let _ = settle_frames(&ctx, &mut app, viewport, &mut time, 10);
        assert!(
            (app.view.zoom - 2.0).abs() < 0.02,
            "expected 200% menu preset, got {}",
            app.view.zoom
        );

        assert_eq!(
            app.session.doc.strokes.len(),
            strokes_before,
            "interacting with bottom zoom HUD must never draw ink on canvas"
        );
    }

    #[test]
    fn bottom_hud_mirrors_in_right_mode_avoids_bottom_tray_and_adapts_for_touch() {
        let mut app = setup_editor_app();
        let ctx = egui::Context::default();
        let mut time = 0.0_f64;

        // 1. Right toolbar mirrors HUD to bottom-left, clear of right Color Dock.
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Right);
        let _ = settle_frames(&ctx, &mut app, Vec2::new(1280.0, 800.0), &mut time, 6);
        let right_canvas = app.view.last_canvas_rect.expect("right-mode canvas");
        let right_hud = app.view.last_bottom_hud_rect.expect("right-mode hud");
        assert!(
            right_hud.center().x < right_canvas.center().x
                && right_hud.center().y > right_canvas.center().y,
            "Right mode must place bottom HUD at bottom-left: hud={right_hud:?} canvas={right_canvas:?}"
        );
        if app.view.color_dock.last_rect.is_positive() {
            assert!(!right_hud.intersects(app.view.color_dock.last_rect));
        }

        // 2. Bottom toolbar with wide Shape Context Tray avoids overlap on narrow viewports.
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Bottom);
        app.view.shape_insert_mode = true;
        let _ = settle_frames(&ctx, &mut app, Vec2::new(640.0, 480.0), &mut time, 6);
        let bot_hud = app.view.last_bottom_hud_rect.expect("bottom-mode hud");
        let bot_tray = app.view.last_tray_rect.expect("bottom-mode shape tray");
        assert!(
            !bot_hud.intersects(bot_tray),
            "bottom HUD {bot_hud:?} must never overlap bottom context tray {bot_tray:?}"
        );

        // 3. Touch ergonomics enlarges pills cleanly and Editor omits '?' on both desktop and phone.
        app.view.shape_insert_mode = false;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);
        app.view.touch_ergonomics_active = true;
        let _ = settle_frames(&ctx, &mut app, Vec2::new(1280.0, 800.0), &mut time, 4);
        let touch_hud = app.view.last_bottom_hud_rect.expect("touch hud");
        assert!(
            (touch_hud.height() - CAPSULE_HEIGHT_TOUCH).abs() <= 0.5,
            "expected {CAPSULE_HEIGHT_TOUCH}px touch HUD height, got {touch_hud:?}"
        );
        let m_touch = HudMetrics::for_touch(true);
        let expected_no_help_w =
            m_touch.undo_pill_width() + m_touch.group_gap + m_touch.zoom_pill_width();
        assert!(
            (touch_hud.width() - expected_no_help_w).abs() <= 2.0,
            "expected desktop touch Editor HUD width without '?' (~{expected_no_help_w}), got {}",
            touch_hud.width()
        );

        let _ = settle_frames(&ctx, &mut app, Vec2::new(360.0, 640.0), &mut time, 4);
        let phone_hud = app.view.last_bottom_hud_rect.expect("phone hud");
        let phone_canvas = app.view.last_canvas_rect.expect("phone canvas");
        assert!(
            phone_hud.left() >= phone_canvas.left() && phone_hud.right() <= phone_canvas.right(),
            "phone HUD {phone_hud:?} must fit inside compact canvas {phone_canvas:?}"
        );
        assert!(
            (phone_hud.width() - expected_no_help_w).abs() <= 2.0,
            "expected phone HUD width without '?' (~{expected_no_help_w}), got {}",
            phone_hud.width()
        );
    }
}

//! Dedicated minimalist Settings drawer: Pen stylus shortcuts, studio appearance, and system info.

use egui::{
    Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2,
};
use papercraft_doc::{
    PenPointerStyle, StylusButtonAction, StylusButtonConfig, ToolbarPosition, UserStudioConfig,
};
use serde_json::json;

use crate::icons::{
    Icon, SwitchLayout, SwitchOption, compact_icon_button, paint_icon, section_card_header,
    segmented_switch, toggle_switch_row, toggle_switch_row_enabled,
};
use crate::theme::Tokens;
use crate::{PaperCraftApp, SettingsTab};

pub(crate) fn card_frame(t: &Tokens) -> crate::squircle::SquircleFrame {
    crate::squircle::SquircleFrame::new()
        .fill(t.field_bg)
        .corner_radius(12)
        .inner_margin(Margin::same(10))
        .stroke(Stroke::new(1.0, t.surface_rim()))
}

pub(crate) fn recessed_well_frame(t: &Tokens) -> crate::squircle::SquircleFrame {
    crate::squircle::SquircleFrame::new()
        .fill(t.panel_bg)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(10, 8))
        .stroke(Stroke::new(1.0, t.hairline()))
}

struct StylusButtonRowSpec<'a> {
    id_salt: &'a str,
    title: &'a str,
    idle_badge: &'a str,
    active_badge: &'a str,
    active: bool,
    current: StylusButtonAction,
    options: &'a [StylusButtonAction],
}

fn draw_stylus_button_row(
    ui: &mut egui::Ui,
    spec: StylusButtonRowSpec<'_>,
    t: &Tokens,
) -> Option<StylusButtonAction> {
    let act_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id((spec.id_salt, "btn_act")),
        spec.active,
    );
    let fill = crate::motion::lerp_color(t.panel_bg, t.accent_soft, act_t);
    let border = crate::motion::lerp_color(t.surface_rim(), t.accent, act_t);
    let stroke_w = crate::motion::lerp_f32(1.0, 1.5, act_t);
    let title_color = crate::motion::lerp_color(t.text, t.accent, act_t);
    let badge_label = if spec.active {
        spec.active_badge
    } else {
        spec.idle_badge
    };
    let badge_bg = crate::motion::lerp_color(t.field_bg, t.accent.gamma_multiply(0.16), act_t);
    let badge_border =
        crate::motion::lerp_color(t.hairline(), t.accent.gamma_multiply(0.45), act_t);
    let badge_fg = crate::motion::lerp_color(t.text_muted, t.accent, act_t);

    let mut chosen = None;
    crate::squircle::SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(stroke_w, border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let draw_badge = |ui: &mut egui::Ui| {
                Frame::new()
                    .fill(badge_bg)
                    .stroke(Stroke::new(1.0, badge_border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(badge_label).size(10.5).color(badge_fg))
                                .selectable(false),
                        );
                    });
            };
            if ui.available_width() >= 185.0 {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(RichText::new(spec.title).size(13.0).color(title_color))
                            .selectable(false)
                            .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        draw_badge(ui);
                    });
                });
            } else {
                ui.add(
                    egui::Label::new(RichText::new(spec.title).size(13.0).color(title_color))
                        .selectable(false)
                        .wrap(),
                );
                ui.add_space(2.0);
                draw_badge(ui);
            }
            ui.add_space(5.0);
            let combo_w = ui.available_width();
            crate::theme::studio_combo_box(ui, spec.id_salt, spec.current.label(), combo_w, |ui| {
                for &opt in spec.options {
                    if ui
                        .selectable_label(opt == spec.current, opt.label())
                        .on_hover_text(opt.description())
                        .clicked()
                    {
                        chosen = Some(opt);
                    }
                }
            });
        });

    chosen.filter(|&next| next != spec.current)
}

fn draw_touch_and_palm_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::Pencil,
            "Touch & Palm Rejection",
            "Ignore finger and palm marks while writing.",
            t,
        );

        let mut stylus_only = app.session.prefs.stylus_only_drawing;
        let switch_resp = toggle_switch_row(
            ui,
            "settings_stylus_only_switch",
            "Draw with stylus only",
            "Ignore finger and resting palm touches when drawing, erasing, or placing shapes. Drag with one finger to pan, pinch with two fingers to zoom, and quick-tap with two or three fingers to undo/redo; mouse input still draws normally.",
            &mut stylus_only,
            t,
        );
        if switch_resp.changed() {
            let _ = app.session.execute(
                "stylus.setInputMode",
                &json!({ "stylus_only_drawing": stylus_only }),
            );
        }
    });
}

fn draw_scribble_to_erase_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::Eraser,
            "Scribble to Erase",
            "Scribble over strokes to erase them.",
            t,
        );

        let mut scribble_erase = app.session.prefs.scribble_to_erase_enabled;
        let switch_resp = toggle_switch_row(
            ui,
            "settings_scribble_to_erase_switch",
            "Scribble over ink to erase",
            "Scribble quickly back and forth across written strokes or shape borders with a writing pen to erase them on lift. Highlighter stays unaffected; turn off for rapid shading.",
            &mut scribble_erase,
            t,
        );
        if switch_resp.changed() {
            let _ = app.session.execute(
                "pen.setScribbleToErase",
                &json!({ "enabled": scribble_erase }),
            );
        }
    });
}

fn draw_minimal_pressure_telemetry(
    ui: &mut egui::Ui,
    reading: (f32, bool),
    sensitivity_enabled: bool,
    t: &Tokens,
) {
    let (raw_pressure, is_active) = reading;
    let target_level = if is_active && raw_pressure.is_finite() {
        raw_pressure.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let pct = (target_level * 100.0).round().clamp(0.0, 100.0) as u8;
    let bar_id = ui.make_persistent_id("settings_pressure_telemetry_bar");
    let anim_time = if is_active { 0.03 } else { 0.12 };
    let display_level = ui
        .ctx()
        .animate_value_with_time(bar_id, target_level, anim_time)
        .clamp(0.0, 1.0);

    let track_bg = if sensitivity_enabled {
        t.panel_bg
    } else {
        t.panel_bg.gamma_multiply(0.75)
    };
    let track_border = if sensitivity_enabled {
        t.hairline()
    } else {
        t.hairline().gamma_multiply(0.7)
    };
    let fill_color = if !sensitivity_enabled {
        t.text_muted.gamma_multiply(0.40)
    } else if is_active {
        t.accent
    } else {
        t.accent.gamma_multiply(0.45)
    };
    let readout_color = if !sensitivity_enabled {
        t.text_muted.gamma_multiply(0.60)
    } else if is_active {
        t.text
    } else {
        t.text_muted.gamma_multiply(0.75)
    };
    let tooltip = if sensitivity_enabled {
        "Live stylus pressure"
    } else {
        "Live stylus pressure (sensitivity off)"
    };

    let row_w = ui.available_width().max(64.0);
    let readout_w = 34.0;
    let gap = 8.0;
    let bar_w = (row_w - readout_w - gap).max(24.0);
    let row_h = 16.0;

    ui.horizontal(|ui| {
        ui.set_width(row_w);
        ui.spacing_mut().item_spacing.x = gap;

        let (bar_slot, bar_resp) = ui.allocate_exact_size(Vec2::new(bar_w, row_h), Sense::hover());
        let track_h = 5.0;
        let track_rect = Rect::from_min_max(
            pos2(bar_slot.left(), bar_slot.center().y - track_h * 0.5),
            pos2(bar_slot.right(), bar_slot.center().y + track_h * 0.5),
        );
        let corner = CornerRadius::same(3);
        let painter = ui.painter();
        painter.rect_filled(track_rect, corner, track_bg);
        painter.rect_stroke(
            track_rect,
            corner,
            Stroke::new(1.0, track_border),
            StrokeKind::Inside,
        );
        if display_level > 0.005 {
            let fill_w = (track_rect.width() * display_level).clamp(track_h, track_rect.width());
            let fill_rect = Rect::from_min_max(
                track_rect.min,
                pos2(track_rect.left() + fill_w, track_rect.max.y),
            );
            painter.rect_filled(fill_rect, corner, fill_color);
        }
        let _ = bar_resp.on_hover_text(tooltip);

        ui.allocate_ui_with_layout(
            Vec2::new(readout_w, row_h),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let lbl = ui.add(
                    egui::Label::new(
                        RichText::new(format!("{pct}%"))
                            .size(11.0)
                            .monospace()
                            .color(readout_color),
                    )
                    .selectable(false),
                );
                let _ = lbl.on_hover_text(tooltip);
            },
        );
    });
}

fn draw_pressure_sensitivity_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::Pressure,
            "Pressure",
            "Vary stroke width with stylus pressure, or turn off for uniform lines.",
            t,
        );

        let mut pressure_enabled = app.session.prefs.pressure_sensitivity_enabled;
        let switch_resp = toggle_switch_row(
            ui,
            "settings_pressure_sensitivity_switch",
            "Pressure sensitivity",
            "Adjust stroke thickness and shading based on stylus pressure. Turn off for consistent stroke width regardless of pressure.",
            &mut pressure_enabled,
            t,
        );
        if switch_resp.changed() {
            let _ = app.session.execute(
                "pen.setPressureSensitivity",
                &json!({ "enabled": pressure_enabled }),
            );
        }

        ui.add_space(6.0);
        draw_minimal_pressure_telemetry(
            ui,
            app.stylus.live_pressure_telemetry(),
            pressure_enabled,
            t,
        );
    });
}

const POINTER_TILE_CORNER_RADIUS: u8 = 10;
const POINTER_TILE_BORDER_WIDTH: f32 = 1.0;
const POINTER_TILE_STROKE_PAD: i8 = 1;
const POINTER_SLIDER_TRACK_H: f32 = 10.0;
const POINTER_SLIDER_THUMB_W: f32 = crate::icons::TOGGLE_THUMB_WIDTH;
const POINTER_SLIDER_THUMB_H: f32 = crate::icons::TOGGLE_THUMB_HEIGHT;

fn pointer_preview_scale(scale: f32) -> f32 {
    let clean = UserStudioConfig::sanitize_pen_pointer_scale(scale);
    if clean <= 1.0 {
        0.65 + (clean - 0.5) * 0.70
    } else {
        1.0 + (clean - 1.0) * 0.30
    }
}

fn draw_pointer_size_slider(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    current_scale: f32,
    enabled: bool,
    t: &Tokens,
) -> Option<f32> {
    let min_s = UserStudioConfig::MIN_PEN_POINTER_SCALE;
    let max_s = UserStudioConfig::MAX_PEN_POINTER_SCALE;
    let clean_cur = UserStudioConfig::sanitize_pen_pointer_scale(current_scale);
    let interactive = enabled && ui.is_enabled();

    let width = ui.available_width().max(80.0);
    let sense = if interactive {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), sense);
    let track_rect = Rect::from_min_max(
        pos2(
            rect.left() + 2.0,
            rect.center().y - POINTER_SLIDER_TRACK_H * 0.5,
        ),
        pos2(
            rect.right() - 2.0,
            rect.center().y + POINTER_SLIDER_TRACK_H * 0.5,
        ),
    );
    let thumb_half_w = POINTER_SLIDER_THUMB_W * 0.5;
    let travel_min_x = track_rect.left() + thumb_half_w;
    let travel_max_x = (track_rect.right() - thumb_half_w).max(travel_min_x + 1.0);
    let travel_w = (travel_max_x - travel_min_x).max(1.0);

    let slider_id = ui.make_persistent_id(id_salt);
    let pos_to_scale = |pos: egui::Pos2| -> f32 {
        let next_frac = ((pos.x - travel_min_x) / travel_w).clamp(0.0, 1.0);
        let raw = min_s + next_frac * (max_s - min_s);
        UserStudioConfig::sanitize_pen_pointer_scale(raw)
    };
    let pointer_pos = resp
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.interact_pos()));
    let mut next_scale = None;
    if interactive
        && (resp.dragged_by(egui::PointerButton::Primary)
            || resp.clicked_by(egui::PointerButton::Primary))
        && let Some(pos) = pointer_pos
    {
        let candidate = pos_to_scale(pos);
        if (candidate - clean_cur).abs() >= 0.005 {
            next_scale = Some(candidate);
        }
    }

    let is_dragging = interactive && resp.dragged_by(egui::PointerButton::Primary);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        slider_id.with("hov"),
        interactive && resp.hovered() && !is_dragging,
    );
    let drag_t = crate::motion::hover_factor(ui.ctx(), slider_id.with("act"), is_dragging);
    let active_t = hover_t.max(drag_t);
    let display_scale = next_scale.unwrap_or(clean_cur);
    let display_frac = ((display_scale - min_s) / (max_s - min_s)).clamp(0.0, 1.0);
    let frac_id = slider_id.with("frac");
    let anim_frac = if is_dragging {
        crate::motion::reset_eased_value(ui.ctx(), frac_id, display_frac);
        display_frac
    } else {
        crate::motion::eased_value_with_easing(
            ui.ctx(),
            frac_id,
            display_frac,
            crate::motion::BUTTON_DURATION_S,
            crate::motion::ease_standard,
        )
    }
    .clamp(0.0, 1.0);

    let thumb_cx = travel_min_x + anim_frac * travel_w;
    if ui.is_rect_visible(track_rect) {
        let _ = crate::icons::paint_capsule_slider(
            ui.painter(),
            &crate::icons::CapsuleSliderVisuals {
                track_rect,
                thumb_cx,
                thumb_size: Vec2::new(POINTER_SLIDER_THUMB_W, POINTER_SLIDER_THUMB_H),
                thumb_color: None,
                show_fill: true,
                interactive,
                active_t,
                drag_t,
            },
            t,
        );
    }

    if interactive {
        let _ = resp
            .on_hover_cursor(if is_dragging {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::PointingHand
            })
            .on_hover_text(format!(
                "Pointer size: {}% (50%–250%)",
                (display_scale * 100.0).round() as i32
            ));
    } else {
        let _ = resp.on_hover_text("Select a custom pointer style to adjust size");
    }
    next_scale
}

fn draw_pointer_style_tile(
    ui: &mut egui::Ui,
    style: PenPointerStyle,
    preview_scale: f32,
    active: bool,
    t: &Tokens,
) -> bool {
    let tile_id = ui.make_persistent_id(("canvas_pointer_style_tile", style));
    let sel_t = crate::motion::hover_factor(ui.ctx(), tile_id.with("sel"), active);
    let fill = crate::motion::lerp_color(t.panel_bg, t.accent_soft, sel_t);
    let border = crate::motion::lerp_color(t.surface_rim(), t.accent, sel_t);
    let label_color = crate::motion::lerp_color(t.text, t.accent, sel_t);
    let swatch_bg = if t.is_dark {
        t.canvas_bg
    } else {
        Color32::WHITE
    };

    let card = crate::squircle::SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(POINTER_TILE_BORDER_WIDTH, border))
        .corner_radius(POINTER_TILE_CORNER_RADIUS)
        .inner_margin(Margin::symmetric(7, 6))
        .stroke_pad(POINTER_TILE_STROKE_PAD)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let preview_w = ui.available_width().max(48.0);
            // Keep the overall tile square-proportioned so scaled cursors and Nib Ring ticks
            // fit with generous breathing room on all four sides.
            let swatch_h = (preview_w - 22.0).clamp(68.0, 96.0);
            let (swatch_rect, _) =
                ui.allocate_exact_size(Vec2::new(preview_w, swatch_h), Sense::hover());
            if ui.is_rect_visible(swatch_rect) && swatch_rect.is_positive() {
                let p = ui.painter();
                p.rect_filled(swatch_rect, CornerRadius::same(6), swatch_bg);
                let rule_color = t.border.gamma_multiply(0.42);
                for frac in [0.25_f32, 0.50, 0.75] {
                    let y = swatch_rect.top() + swatch_rect.height() * frac;
                    p.hline(
                        (swatch_rect.left() + 8.0)..=(swatch_rect.right() - 8.0),
                        y,
                        Stroke::new(1.0, rule_color),
                    );
                }
                let ring = if active { t.accent } else { t.text };
                let halo = crate::canvas::pointer_contrast_halo(ring, swatch_bg);
                let nib_radius = match style {
                    PenPointerStyle::NibRing => 5.4,
                    PenPointerStyle::HollowRing => 6.6,
                    _ => 5.4,
                };
                let clipped_p = p.with_clip_rect(swatch_rect);
                crate::canvas::paint_pen_pointer_geometry(
                    &clipped_p,
                    swatch_rect.center(),
                    style,
                    nib_radius,
                    preview_scale,
                    false,
                    crate::canvas::PenPointerPalette {
                        ring,
                        halo,
                        accent: t.accent,
                    },
                );
                p.rect_stroke(
                    swatch_rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0, t.hairline()),
                    StrokeKind::Inside,
                );
            }
            ui.add_space(5.0);
            let label = RichText::new(style.label()).size(12.5).color(label_color);
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(label).selectable(false).truncate());
            });
        });

    ui.interact(card.response.rect, tile_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(style.description())
        .clicked()
}

fn draw_canvas_pointer_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let current_style = app.session.prefs.pen_pointer_style;
    let current_scale =
        UserStudioConfig::sanitize_pen_pointer_scale(app.session.prefs.pen_pointer_scale);
    let preview_scale = pointer_preview_scale(current_scale);
    let custom_active = current_style.uses_custom_canvas_pointer();
    let is_customized = current_style != PenPointerStyle::default()
        || (current_scale - UserStudioConfig::DEFAULT_PEN_POINTER_SCALE).abs() > 0.005
        || app.session.prefs.hide_pointer_while_writing;

    let mut next_style: Option<PenPointerStyle> = None;
    let mut next_scale: Option<f32> = None;
    let mut reset_requested = false;

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let reset_w = crate::icons::compact_icon_button_width(ui, "Reset");
            let left_w =
                (ui.available_width() - reset_w - ui.spacing().item_spacing.x).max(24.0);
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 24.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, Icon::PrecisionEraser, t.accent_icon_fg());
                    ui.add(
                        egui::Label::new(crate::theme::ui_heading(
                            "Canvas Pointer",
                            15.5,
                            t.text,
                        ))
                        .truncate(),
                    );
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if compact_icon_button(ui, Icon::Reset, Some("Reset"), false, is_customized, t)
                    .on_hover_text("Restore default pointer style, size (100%), and hover behavior")
                    .clicked()
                {
                    reset_requested = true;
                }
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new("Pen cursor appearance on the page.")
                    .size(12.0)
                    .color(t.text_muted),
            )
            .wrap(),
        );
        ui.add_space(5.0);

        for (row_idx, pair) in PenPointerStyle::CUSTOM_STYLES.chunks(2).enumerate() {
            if row_idx > 0 {
                ui.add_space(5.0);
            }
            ui.columns(2, |columns| {
                for (col, &style) in columns.iter_mut().zip(pair.iter()) {
                    if draw_pointer_style_tile(
                        col,
                        style,
                        preview_scale,
                        style == current_style,
                        t,
                    ) && style != current_style
                    {
                        next_style = Some(style);
                    }
                }
            });
        }

        ui.add_space(5.0);
        let none_active = current_style == PenPointerStyle::None;
        let none_id = ui.make_persistent_id(("canvas_pointer_style_tile", PenPointerStyle::None));
        let sel_t = crate::motion::hover_factor(ui.ctx(), none_id.with("sel"), none_active);
        let fill = crate::motion::lerp_color(t.panel_bg, t.accent_soft, sel_t);
        let border = crate::motion::lerp_color(t.surface_rim(), t.accent, sel_t);
        let title_color = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let icon_color = crate::motion::lerp_color(t.text_muted, t.accent, sel_t);

        let none_card = crate::squircle::SquircleFrame::new()
            .fill(fill)
            .stroke(Stroke::new(POINTER_TILE_BORDER_WIDTH, border))
            .corner_radius(POINTER_TILE_CORNER_RADIUS)
            .inner_margin(Margin::symmetric(8, 5))
            .stroke_pad(POINTER_TILE_STROKE_PAD)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, Icon::EyeOff, icon_color);
                    let title = RichText::new(PenPointerStyle::None.label())
                        .size(13.0)
                        .color(title_color);
                    ui.add(egui::Label::new(title).selectable(false));
                    ui.add(
                        egui::Label::new(
                            RichText::new("System cursor")
                                .size(11.5)
                                .color(t.text_muted),
                        )
                        .selectable(false)
                        .truncate(),
                    );
                });
            });
        if ui
            .interact(none_card.response.rect, none_id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(PenPointerStyle::None.description())
            .clicked()
            && !none_active
        {
            next_style = Some(PenPointerStyle::None);
        }

        ui.add_space(7.0);
        ui.separator();
        ui.add_space(6.0);

        let size_pct = (current_scale * 100.0).round() as i32;
        let label_color = if custom_active { t.text } else { t.text_muted };
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(RichText::new("Pointer size").size(13.0).color(label_color))
                    .selectable(false),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                Frame::new()
                    .fill(t.panel_bg)
                    .stroke(Stroke::new(1.0, t.hairline()))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::symmetric(6, 1))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(crate::theme::ui_label_strong(
                                format!("{size_pct}%"),
                                12.0,
                                label_color,
                            ))
                            .selectable(false),
                        );
                    });
            });
        });
        next_scale = draw_pointer_size_slider(
            ui,
            "settings_pen_pointer_size_slider",
            current_scale,
            custom_active,
            t,
        );

        ui.add_space(6.0);
        let mut hide_while_writing = app.session.prefs.hide_pointer_while_writing;
        let hide_resp = crate::icons::toggle_switch_row_enabled(
            ui,
            "settings_hide_pointer_while_writing_switch",
            "Hide pointer while writing",
            "Hide the custom canvas pointer during active pen strokes so it only appears while hovering.",
            &mut hide_while_writing,
            custom_active,
            t,
        );
        if hide_resp.changed() {
            let _ = app.session.execute(
                "pen.setPointerStyle",
                &json!({ "hide_while_writing": hide_while_writing }),
            );
        }
    });

    if reset_requested {
        let _ = app
            .session
            .execute("pen.setPointerStyle", &json!({ "reset": true }));
    } else if next_style.is_some() || next_scale.is_some() {
        let mut payload = serde_json::Map::new();
        if let Some(style) = next_style {
            payload.insert("style".to_string(), json!(style));
        }
        if let Some(scale) = next_scale {
            payload.insert("size_scale".to_string(), json!(scale));
        }
        let _ = app
            .session
            .execute("pen.setPointerStyle", &serde_json::Value::Object(payload));
    }
}

fn draw_stylus_disconnected_card(ui: &mut egui::Ui, t: &Tokens) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::BallPen,
            "Stylus detection",
            "Connect a stylus to customize buttons.",
            t,
        );

        crate::squircle::SquircleFrame::new()
            .fill(t.panel_bg)
            .stroke(Stroke::new(1.0, t.hairline()))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(9, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 4.0, t.text_muted);
                    ui.label(
                        RichText::new("No stylus detected")
                            .size(12.5)
                            .color(t.text_muted),
                    );
                });
            });
    });
}

fn draw_stylus_shortcuts_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let cfg = app.session.prefs.stylus_buttons.sanitized();
    let is_customized = cfg != StylusButtonConfig::default();
    let tel = app.stylus.telemetry;
    let device_label = app.stylus.connected_device_label();

    let mut reset_requested = false;
    let mut next_barrel = None;
    let mut next_secondary = None;
    let mut next_eraser = None;

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::BallPen,
            "Stylus shortcuts",
            "Actions for connected stylus buttons.",
            t,
        );

        crate::squircle::SquircleFrame::new()
            .fill(t.success_bg)
            .stroke(Stroke::new(1.0, t.success_border))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(9, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let reset_w = crate::icons::compact_icon_button_width(ui, "Reset");
                    let left_w =
                        (ui.available_width() - reset_w - ui.spacing().item_spacing.x).max(16.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                            ui.painter()
                                .circle_filled(dot_rect.center(), 4.0, t.success_fg);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("Connected · {device_label}"))
                                        .size(12.5)
                                        .color(t.success_fg),
                                )
                                .truncate(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if compact_icon_button(
                            ui,
                            Icon::Reset,
                            Some("Reset"),
                            false,
                            is_customized,
                            t,
                        )
                        .on_hover_text("Restore default stylus button shortcuts")
                        .clicked()
                        {
                            reset_requested = true;
                        }
                    });
                });
            });

        ui.add_space(8.0);
        next_barrel = draw_stylus_button_row(
            ui,
            StylusButtonRowSpec {
                id_salt: "stylus_barrel_button_combo",
                title: "Side Button 1",
                idle_badge: "Primary Barrel",
                active_badge: "Pressed",
                active: tel.barrel_held,
                current: cfg.barrel_button,
                options: StylusButtonAction::ALL,
            },
            t,
        );

        ui.add_space(6.0);
        next_secondary = draw_stylus_button_row(
            ui,
            StylusButtonRowSpec {
                id_salt: "stylus_secondary_barrel_combo",
                title: "Side Button 2",
                idle_badge: "Secondary Barrel",
                active_badge: "Pressed",
                active: tel.secondary_barrel_held,
                current: cfg.secondary_barrel_button,
                options: StylusButtonAction::ALL,
            },
            t,
        );

        ui.add_space(6.0);
        next_eraser = draw_stylus_button_row(
            ui,
            StylusButtonRowSpec {
                id_salt: "stylus_eraser_end_combo",
                title: "Eraser End",
                idle_badge: "Inverted Tip",
                active_badge: "Active",
                active: tel.eraser_inverted,
                current: cfg.eraser_end,
                options: StylusButtonAction::ERASER_END_OPTIONS,
            },
            t,
        );
    });

    if reset_requested {
        let _ = app
            .session
            .execute("stylus.setButtons", &json!({ "reset": true }));
    } else if next_barrel.is_some() || next_secondary.is_some() || next_eraser.is_some() {
        let mut payload = serde_json::Map::new();
        if let Some(action) = next_barrel {
            payload.insert("barrel_button".to_string(), json!(action));
        }
        if let Some(action) = next_secondary {
            payload.insert("secondary_barrel_button".to_string(), json!(action));
        }
        if let Some(action) = next_eraser {
            payload.insert("eraser_end".to_string(), json!(action));
        }
        let _ = app
            .session
            .execute("stylus.setButtons", &serde_json::Value::Object(payload));
    }
}

fn draw_appearance_controls(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let summary = crate::theme_picker_modal::active_theme_summary(
        app.session.prefs.theme,
        app.session.prefs.infinite_theme,
        &app.session.prefs.infinite_theme_presets,
    );
    let card_id = ui.make_persistent_id("settings_active_theme_preview_card");
    let prev_hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(card_id.with("hov_state")))
        .unwrap_or(false);
    let hov_t = crate::motion::hover_factor(ui.ctx(), card_id.with("hov"), prev_hovered);
    let fill = crate::motion::lerp_color(t.panel_bg, t.accent_soft, hov_t * 0.45);
    let border = crate::motion::lerp_color(t.surface_rim(), t.accent, hov_t);
    let stroke_w = crate::motion::lerp_f32(1.0, 1.5, hov_t);

    let card = crate::squircle::SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(stroke_w, border))
        .stroke_pad(1)
        .corner_radius(12)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let preview_w = ui.available_width().max(120.0);
            crate::theme_picker_modal::draw_studio_theme_preview(
                ui,
                t,
                preview_w,
                crate::theme_picker_modal::ACTIVE_THEME_PREVIEW_HEIGHT,
                Some("Notebook"),
                None,
            );
            ui.add_space(8.0);

            let btn_size = Vec2::splat(28.0);
            let row_w = ui.available_width().max(80.0);
            let text_w = (row_w - btn_size.x - 8.0).max(40.0);
            let btn_bg = crate::motion::lerp_color(t.secondary_btn_bg(), t.accent_soft, hov_t);
            let btn_fg = crate::motion::lerp_color(t.text_muted, t.accent, hov_t);
            let btn_border = crate::motion::lerp_color(t.control_border(), t.accent, hov_t);

            ui.horizontal(|ui| {
                ui.set_width(row_w);
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(text_w, 34.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(text_w);
                        ui.set_max_width(text_w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let name_color = crate::motion::lerp_color(t.text, t.accent, hov_t);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&summary.name)
                                    .size(13.5)
                                    .strong()
                                    .color(name_color),
                            )
                            .truncate()
                            .selectable(false),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(&summary.meta).size(11.0).color(t.text_muted),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    },
                );
                let (btn_rect, _) = ui.allocate_exact_size(btn_size, Sense::hover());
                let p = ui.painter();
                let radius = CornerRadius::same(8);
                p.rect_filled(btn_rect, radius, btn_bg);
                p.rect_stroke(
                    btn_rect,
                    radius,
                    Stroke::new(1.0, btn_border),
                    StrokeKind::Inside,
                );
                paint_icon(
                    p,
                    Rect::from_center_size(btn_rect.center(), Vec2::splat(14.0)),
                    Icon::NextPage,
                    btn_fg,
                );
            });
        });

    let click_resp = ui
        .interact(card.response.rect, card_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Click to browse theme presets or create a custom theme");
    let now_hovered = click_resp.hovered();
    if now_hovered != prev_hovered {
        ui.ctx()
            .data_mut(|d| d.insert_temp(card_id.with("hov_state"), now_hovered));
        ui.ctx().request_repaint();
    }
    if click_resp.clicked() {
        crate::theme_picker_modal::open(app);
    }

    ui.add_space(6.0);
    let guide_label = if ui.available_width() < 140.0 {
        "Guide"
    } else {
        "How Infinite works"
    };
    if compact_icon_button(ui, Icon::Info, Some(guide_label), false, true, t)
        .on_hover_text(
            "Open the Infinite theme guide explaining how custom theme presets adapt your UI",
        )
        .clicked()
    {
        crate::modal::open(app, crate::modal::ActiveModal::InfiniteTheme);
    }

    ui.add_space(10.0);
    let mut auto_contrast = app.session.prefs.auto_contrast_with_theme;
    let switch_resp = toggle_switch_row(
        ui,
        "settings_auto_contrast_switch",
        "Auto-adapt canvas colors to theme",
        "Invert paper polarity and rebalance ink contrast along its hue when switching themes. Saved files and exports keep their original colors.",
        &mut auto_contrast,
        t,
    );
    if switch_resp.changed() {
        let _ = app.session.execute(
            "theme.set",
            &json!({ "auto_contrast_with_theme": auto_contrast }),
        );
    }

    ui.add_space(8.0);
    draw_preference_sync_switch(
        app,
        ui,
        PreferenceSyncSwitchSpec {
            id_salt: "settings_sync_theme_switch",
            label: "Sync theme across devices",
            enabled_tooltip: "Share your Light/Dark mode, Infinite tint, and auto-adapt canvas colors across signed-in devices. Leave off to keep a different theme on this device.",
            disabled_tooltip: "Sign in to a synced server account in Profile to share your theme across devices.",
            param_key: "sync_theme",
            persisted_enabled: app.session.is_sync_theme_enabled(),
        },
        t,
    );
}

fn preference_sync_controls_enabled(app: &PaperCraftApp) -> bool {
    app.session.is_viewing_cloud()
}

fn preference_sync_switch_state(sync_connected: bool, persisted_enabled: bool) -> (bool, bool) {
    (sync_connected && persisted_enabled, sync_connected)
}

struct PreferenceSyncSwitchSpec<'a> {
    id_salt: &'a str,
    label: &'a str,
    enabled_tooltip: &'a str,
    disabled_tooltip: &'a str,
    param_key: &'a str,
    persisted_enabled: bool,
}

fn draw_preference_sync_switch(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    spec: PreferenceSyncSwitchSpec<'_>,
    t: &Tokens,
) {
    let sync_connected = preference_sync_controls_enabled(app);
    let (mut is_on, enabled) = preference_sync_switch_state(sync_connected, spec.persisted_enabled);
    let tooltip = if enabled {
        spec.enabled_tooltip
    } else {
        spec.disabled_tooltip
    };
    let resp = toggle_switch_row_enabled(
        ui,
        spec.id_salt,
        spec.label,
        tooltip,
        &mut is_on,
        enabled,
        t,
    );
    if enabled && resp.changed() {
        let mut payload = serde_json::Map::new();
        payload.insert(spec.param_key.to_string(), json!(is_on));
        let _ = app.session.execute(
            "sync.setPreferenceSync",
            &serde_json::Value::Object(payload),
        );
    }
}

fn draw_appearance_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let current = app.session.prefs.theme;
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let header_icon = if app.session.prefs.infinite_theme.enabled {
            Icon::Palette
        } else {
            match current {
                papercraft_doc::UiTheme::Light => Icon::Sun,
                papercraft_doc::UiTheme::Dark => Icon::Moon,
            }
        };
        section_card_header(
            ui,
            header_icon,
            "Appearance",
            "Click the preview to change or create a theme. Paper and ink stay unchanged.",
            t,
        );
        draw_appearance_controls(app, ui, t);
    });
}

fn draw_app_scale_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let current_scale = UserStudioConfig::sanitize_ui_scale(app.session.prefs.ui_scale);
    let mut next_scale: Option<f32> = None;

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::ZoomIn,
            "App Scale",
            "Interface size · Ctrl+Plus / Minus / 0.",
            t,
        );

        let presets: &[(f32, &str)] = &[
            (0.80, "80%"),
            (1.00, "100%"),
            (1.25, "125%"),
            (1.50, "150%"),
            (1.75, "175%"),
        ];
        let active_preset = presets
            .iter()
            .position(|(val, _)| (current_scale - *val).abs() <= 0.005);
        let options: Vec<SwitchOption<'_>> = presets
            .iter()
            .map(|(val, label)| {
                let tip = if (*val - 1.0).abs() <= 0.005 {
                    "Default 100% interface scale (Ctrl+0)"
                } else {
                    "Set interface scale"
                };
                SwitchOption::new(None, Some(*label), tip, true)
            })
            .collect();
        let (clicked, _) = segmented_switch(
            ui,
            "inspector_ui_scale_presets",
            &options,
            active_preset,
            SwitchLayout::EqualWidth,
            t,
        );
        if let Some(idx) = clicked
            && let Some((val, _)) = presets.get(idx)
        {
            next_scale = Some(*val);
        }

        ui.add_space(10.0);
        draw_preference_sync_switch(
            app,
            ui,
            PreferenceSyncSwitchSpec {
                id_salt: "settings_sync_ui_scale_switch",
                label: "Sync app scale across devices",
                enabled_tooltip: "Share your interface zoom level across signed-in devices. Leave off to keep a different scale on this device, such as larger controls on phones.",
                disabled_tooltip: "Sign in to a synced server account in Profile to share your app scale across devices.",
                param_key: "sync_ui_scale",
                persisted_enabled: app.session.is_sync_ui_scale_enabled(),
            },
            t,
        );
    });

    if let Some(scale) = next_scale {
        let clean = UserStudioConfig::sanitize_ui_scale(scale);
        let _ = app
            .session
            .execute("theme.set", &json!({ "ui_scale": clean }));
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
fn draw_app_updates_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    use papercraft_updater::{UpdateStatus, format_bytes};

    let current_ver = app.updater.config().map_or_else(
        || env!("CARGO_PKG_VERSION").to_string(),
        |cfg| cfg.current_version.to_string(),
    );
    let is_custom_feed = app.updater.config().is_some_and(|cfg| cfg.is_custom_feed);
    let is_dev_build = papercraft_doc::is_dev_prerelease(&current_ver);
    let status = app.updater.status().clone();
    let is_busy = app.updater.is_busy();

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::MoveDown,
            "App Updates",
            "Check for and install updates.",
            t,
        );

        let draw_accent_pill = |ui: &mut egui::Ui, text: &str| {
            crate::squircle::SquircleFrame::new()
                .fill(t.accent_soft)
                .stroke(Stroke::new(1.0, t.accent))
                .corner_radius(8)
                .inner_margin(Margin::symmetric(7, 3))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(11.5).color(t.accent));
                });
        };
        let draw_version_badges = |ui: &mut egui::Ui| {
            crate::squircle::SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.hairline()))
                .corner_radius(8)
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(crate::theme::ui_label_strong(
                        papercraft_doc::format_release_version(&current_ver),
                        11.5,
                        t.text,
                    ));
                });
            if is_dev_build {
                draw_accent_pill(ui, "Dev build (not public)");
            }
            if is_custom_feed {
                draw_accent_pill(ui, "Dev feed");
            }
        };
        let min_inline_w = 170.0
            + if is_dev_build { 145.0 } else { 0.0 }
            + if is_custom_feed { 65.0 } else { 0.0 };
        if ui.available_width() >= min_inline_w {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Installed version").size(13.0).color(t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_version_badges(ui);
                });
            });
        } else {
            ui.label(RichText::new("Installed version").size(13.0).color(t.text));
            ui.add_space(4.0);
            crate::theme::studio_wrapped_row(ui, Vec2::new(6.0, 4.0), 22.0, |ui| {
                draw_version_badges(ui);
            });
        }

        ui.add_space(8.0);
        let mut auto_check = app.session.prefs.auto_check_updates;
        let toggle_resp = toggle_switch_row(
            ui,
            "settings_auto_check_updates_switch",
            "Check for updates automatically on startup",
            "Quietly check GitHub Releases for new versions when PaperCraft opens.",
            &mut auto_check,
            t,
        );
        if toggle_resp.changed() {
            let _ = app
                .session
                .execute("updates.setAutoCheck", &json!({ "enabled": auto_check }));
        }

        ui.add_space(8.0);
        let mut desktop_shortcut = app.session.prefs.auto_create_desktop_shortcut;
        let shortcut_resp = toggle_switch_row(
            ui,
            "settings_desktop_shortcut_switch",
            "Create Desktop shortcut automatically",
            "Keep a Desktop shortcut pointing to PaperCraft and refresh it automatically after updates.",
            &mut desktop_shortcut,
            t,
        );
        if shortcut_resp.changed() {
            app.set_desktop_shortcut_enabled(desktop_shortcut);
        }
        let install_channel = app.updater.config().map_or_else(
            || papercraft_updater::detect_install_channel(papercraft_updater::AppId::PaperCraft),
            |cfg| cfg.install_channel,
        );
        ui.add(
            egui::Label::new(crate::theme::ui_caption(
                papercraft_updater::shortcut_architecture_hint_for(install_channel),
                t.text_muted,
            ))
            .wrap(),
        );
        if let Some((true, ref msg)) = app.view.desktop_shortcut_feedback {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(msg).size(12.0).color(t.danger_fg)).wrap());
        }

        ui.add_space(8.0);
        let (status_line, status_color) = match &status {
            UpdateStatus::Idle => ("Ready to check for updates.".to_string(), t.text_muted),
            UpdateStatus::Checking { .. } => {
                ("Checking for new releases...".to_string(), t.accent)
            }
            UpdateStatus::UpToDate { latest_version } => (
                papercraft_updater::format_up_to_date_status(
                    None,
                    app.updater.config().map(|cfg| &cfg.current_version),
                    latest_version,
                ),
                t.success_fg,
            ),
            UpdateStatus::Available(u) => (
                format!("Update available: v{}", u.version),
                t.accent,
            ),
            UpdateStatus::Downloading {
                downloaded_bytes,
                total_bytes,
                ..
            } => {
                if *total_bytes > 0 {
                    (
                        format!(
                            "Downloading: {} / {}",
                            format_bytes(*downloaded_bytes),
                            format_bytes(*total_bytes)
                        ),
                        t.accent,
                    )
                } else {
                    (
                        format!("Downloading: {}", format_bytes(*downloaded_bytes)),
                        t.accent,
                    )
                }
            }
            UpdateStatus::ReadyToInstall { update, .. } => (
                format!("v{} verified and ready to install.", update.version),
                t.success_fg,
            ),
            UpdateStatus::NoPlatformAsset { latest_version, .. } => (
                format!("Release v{latest_version} requires manual download."),
                t.warning_fg,
            ),
            UpdateStatus::Error { message, .. } => (message.clone(), t.danger_fg),
        };
        ui.add(egui::Label::new(RichText::new(status_line).size(12.5).color(status_color)).wrap());

        ui.add_space(8.0);
        crate::theme::studio_wrapped_row(ui, Vec2::new(6.0, 6.0), 28.0, |ui| {
            let check_lbl = if matches!(status, UpdateStatus::Checking { .. }) {
                "Checking..."
            } else {
                "Check for Updates"
            };
            if compact_icon_button(ui, Icon::RotateCw, Some(check_lbl), false, !is_busy, t)
                .on_hover_text("Check GitHub Releases for a newer PaperCraft version now")
                .clicked()
            {
                app.trigger_update_check(false, ui.ctx());
            }

            let details_lbl = match &status {
                UpdateStatus::ReadyToInstall { .. } => Some("Install & Restart"),
                UpdateStatus::Available(_) | UpdateStatus::Downloading { .. } => {
                    Some("View Update")
                }
                UpdateStatus::Error { .. } | UpdateStatus::NoPlatformAsset { .. } => {
                    Some("Details")
                }
                _ => None,
            };
            if let Some(lbl) = details_lbl
                && compact_icon_button(ui, Icon::MoveDown, Some(lbl), true, true, t)
                    .on_hover_text("Open the Software Update window")
                    .clicked()
            {
                crate::modal::open(app, crate::modal::ActiveModal::AppUpdate);
            }
        });
    });
}

pub(crate) fn draw_info_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    value_color: Color32,
    tooltip: Option<&str>,
    t: &Tokens,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let max_label_w = (ui.available_width() - 56.0).clamp(28.0, 140.0);
        ui.scope(|ui| {
            ui.set_max_width(max_label_w);
            ui.add(
                egui::Label::new(RichText::new(label).size(12.5).color(t.text_muted)).truncate(),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = crate::theme::ui_label_strong(value, 12.5, value_color);
            let resp = ui.add(egui::Label::new(text).truncate());
            if let Some(tip) = tooltip {
                resp.on_hover_text(tip);
            }
        });
    });
}

fn draw_system_info_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    tooltip: Option<&str>,
    t: &Tokens,
) {
    draw_info_row(ui, label, value, t.text, tooltip, t);
}

fn system_platform_label() -> String {
    #[cfg(target_os = "android")]
    {
        "Android".to_string()
    }
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    {
        papercraft_updater::platform_label_with_channel(papercraft_updater::detect_install_channel(
            papercraft_updater::AppId::PaperCraft,
        ))
    }
    #[cfg(target_arch = "wasm32")]
    {
        "Web (WebAssembly)".to_string()
    }
}

fn system_renderer_label(wgpu_enabled: bool) -> &'static str {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if wgpu_enabled {
            "wgpu (Hardware GPU)"
        } else {
            "Default"
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        if wgpu_enabled {
            "wgpu (Browser GPU)"
        } else {
            "Browser Canvas"
        }
    }
}

pub(crate) fn format_storage_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub(crate) fn web_storage_info_from_status(
    status: &crate::WebStorageStatus,
) -> (String, Option<String>) {
    let mut tip = match status.backend {
        crate::WebStorageBackend::IndexedDb => {
            if status.storage_locked {
                "Browser storage entered read-only recovery mode so existing records are preserved untouched and writes are paused. Export a .pcraftpkg backup or reload after updating."
                    .to_string()
            } else if status.persisted == Some(true) {
                "Browser granted persistent storage so your notebooks are protected from automatic cleanup."
                    .to_string()
            } else {
                "Managed in best-effort mode. Some browsers (such as Safari after 7 days of inactivity, or under low disk space) may automatically clear site data. Sync to a server or export a .pcraftpkg backup regularly."
                    .to_string()
            }
        }
        crate::WebStorageBackend::LocalStorageFallback => {
            "IndexedDB was unavailable in this browser context. Storage is limited to roughly 5 MB."
                .to_string()
        }
        crate::WebStorageBackend::MemoryOnly => {
            "Browser storage is blocked or private mode is active. Notebooks will be lost when this tab closes — export a .pcraftpkg backup."
                .to_string()
        }
    };
    if status.other_tab_active {
        tip.push_str(
            " Another PaperCraft tab is open on this browser — changes stay synchronized automatically.",
        );
    }
    let label = match status.backend {
        crate::WebStorageBackend::IndexedDb => {
            if status.storage_locked {
                "IndexedDB (Read-only recovery)".to_string()
            } else if status.persisted == Some(true) {
                "IndexedDB (Persistent)".to_string()
            } else {
                "IndexedDB (Best-effort)".to_string()
            }
        }
        crate::WebStorageBackend::LocalStorageFallback => {
            "Browser localStorage (Fallback)".to_string()
        }
        crate::WebStorageBackend::MemoryOnly => "Memory-only (Temporary)".to_string(),
    };
    (label, Some(tip))
}

fn system_storage_info(app: &PaperCraftApp) -> (String, Option<String>) {
    if let Some(status) = app.web_storage_status.as_ref() {
        return web_storage_info_from_status(status);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let summary = app.session.account_storage_summary();
        if let Some(dir) = summary.fs_path.as_deref() {
            let full = dir.display().to_string();
            let short = dir
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map_or_else(|| full.clone(), ToString::to_string);
            (short, Some(full))
        } else if summary.is_desktop_or_mobile_fs {
            (summary.display_path.clone(), Some(summary.display_path))
        } else {
            ("In-memory session".to_string(), None)
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        ("IndexedDB (Best-effort)".to_string(), None)
    }
}

/// Returns a plain-English explanation of the browser-enforced local storage limit, if known.
pub(crate) fn web_storage_quota_explanation(status: &crate::WebStorageStatus) -> Option<String> {
    if let Some(quota) = status.quota_bytes.filter(|&q| q > 0) {
        let quota_str = format_storage_bytes(quota);
        return Some(format!(
            "The {quota_str} limit is the maximum space your browser allows for local notebooks when running locally in the browser."
        ));
    }
    if status.backend == crate::WebStorageBackend::LocalStorageFallback {
        return Some(
            "This fallback limit (~5 MB) is the maximum space your browser allows for local notebooks when running locally in the browser."
                .to_string(),
        );
    }
    None
}

pub(crate) fn web_storage_usage_row(
    status: &crate::WebStorageStatus,
) -> Option<(String, Option<String>)> {
    match (status.usage_bytes, status.quota_bytes) {
        (Some(usage), Some(quota)) if quota > 0 => {
            let pct = (usage as f64 / quota as f64 * 100.0).clamp(0.0, 100.0);
            let value = format!(
                "{} / {} ({pct:.1}%)",
                format_storage_bytes(usage),
                format_storage_bytes(quota)
            );
            let mut tip_parts = Vec::new();
            if let Some(rem) = status.remaining_bytes() {
                tip_parts.push(format!(
                    "{} estimated free space remaining.",
                    format_storage_bytes(rem)
                ));
            }
            if let Some(expl) = web_storage_quota_explanation(status) {
                tip_parts.push(expl);
            }
            let tip = (!tip_parts.is_empty()).then(|| tip_parts.join(" "));
            Some((value, tip))
        }
        (Some(usage), _) => Some((format_storage_bytes(usage), None)),
        _ => None,
    }
}

fn system_workspace_info(app: &PaperCraftApp) -> (String, Option<String>) {
    let summary = app.session.sync_status_summary();
    if summary.viewing_cloud {
        let handle = summary
            .username
            .as_deref()
            .map_or_else(|| "Server".to_string(), |u| format!("@{u}"));
        let tip = if summary.server_url.trim().is_empty() {
            None
        } else {
            Some(format!("Connected server: {}", summary.server_url))
        };
        (format!("Server ({handle})"), tip)
    } else {
        let prof = summary
            .active_local_profile_name
            .as_deref()
            .unwrap_or("Personal");
        (format!("Local ({prof})"), None)
    }
}

fn draw_system_info_card(app: &PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let version = crate::display_version_label();
    let platform = system_platform_label();
    let renderer = system_renderer_label(app.wgpu_enabled);
    let (workspace, workspace_tip) = system_workspace_info(app);
    let notebooks = format!(
        "{} active · {} in Trash",
        app.session.notebooks.len(),
        app.session.trashed_notebooks.len()
    );
    let (storage, storage_tip) = system_storage_info(app);

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::Info,
            "System Info",
            "Build, runtime, and storage info.",
            t,
        );

        recessed_well_frame(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            draw_system_info_row(
                ui,
                "Version",
                &version,
                Some(crate::display_version_tooltip()),
                t,
            );
            let channel = if papercraft_doc::is_dev_prerelease(env!("CARGO_PKG_VERSION")) {
                "Dev build (not public)"
            } else {
                match papercraft_doc::release_stage(env!("CARGO_PKG_VERSION")) {
                    papercraft_doc::ReleaseStage::Alpha => "Alpha",
                    papercraft_doc::ReleaseStage::Beta => "Beta",
                    papercraft_doc::ReleaseStage::Stable => "Stable",
                }
            };
            draw_system_info_row(
                ui,
                "Channel",
                channel,
                Some(crate::display_version_tooltip()),
                t,
            );
            draw_system_info_row(ui, "Platform", &platform, None, t);
            draw_system_info_row(ui, "Renderer", renderer, None, t);
            draw_system_info_row(ui, "Workspace", &workspace, workspace_tip.as_deref(), t);
            draw_system_info_row(ui, "Notebooks", &notebooks, None, t);
            draw_system_info_row(ui, "Storage", &storage, storage_tip.as_deref(), t);
            if let Some(status) = app.web_storage_status.as_ref()
                && let Some((usage_text, usage_tip)) = web_storage_usage_row(status)
            {
                draw_system_info_row(ui, "Storage Used", &usage_text, usage_tip.as_deref(), t);
            }
        });
        if let Some(quota_note) = app
            .web_storage_status
            .as_ref()
            .and_then(web_storage_quota_explanation)
        {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(RichText::new(quota_note).size(11.5).color(t.text_muted)).wrap(),
            );
        }
        if let Some(err) = app
            .web_storage_status
            .as_ref()
            .and_then(|s| s.last_error.as_deref())
        {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("Storage error: {err}"))
                        .size(12.0)
                        .color(t.danger_fg),
                )
                .wrap(),
            );
        }
        if let Some(summary) = app
            .web_storage_status
            .as_ref()
            .and_then(|s| s.decode_error_summary.as_deref())
        {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("Preserved unreadable records: {summary}"))
                        .size(11.5)
                        .color(t.warning_fg),
                )
                .wrap(),
            );
        }
    });
}

pub(crate) const fn system_tab_tooltip() -> &'static str {
    if cfg!(any(target_arch = "wasm32", target_os = "android")) {
        "System info and workspace diagnostics"
    } else {
        "System info and app updates"
    }
}

fn draw_toolbar_position_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let current = app.session.prefs.toolbar_position;
    let header_icon = match current {
        ToolbarPosition::Top => Icon::PanelTop,
        ToolbarPosition::Bottom => Icon::PanelBottom,
        ToolbarPosition::Left => Icon::PanelLeft,
        ToolbarPosition::Right => Icon::PanelRight,
    };
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            header_icon,
            "Toolbar Position",
            "Dock edge for toolbar and tabs.",
            t,
        );
        let options = [
            SwitchOption::new(
                Some(Icon::PanelTop),
                Some("Top"),
                "Dock the toolbar and notebook tabs along the top edge (default)",
                true,
            ),
            SwitchOption::new(
                Some(Icon::PanelBottom),
                Some("Bottom"),
                "Dock the toolbar and notebook tabs along the bottom edge",
                true,
            ),
            SwitchOption::new(
                Some(Icon::PanelLeft),
                Some("Left"),
                "Dock the toolbar and notebook tabs vertically along the left edge; sidebars open from the left",
                true,
            ),
            SwitchOption::new(
                Some(Icon::PanelRight),
                Some("Right"),
                "Dock the toolbar and notebook tabs vertically along the right edge; sidebars open from the right",
                true,
            ),
        ];
        let active_idx = ToolbarPosition::ALL.iter().position(|&pos| pos == current);
        let clicked_pos = if ui.available_width() < 240.0 {
            let top_active = match current {
                ToolbarPosition::Top => Some(0),
                ToolbarPosition::Bottom => Some(1),
                _ => None,
            };
            let (top_clicked, _) = segmented_switch(
                ui,
                "inspector_toolbar_position_switch_tb",
                &options[..2],
                top_active,
                SwitchLayout::EqualWidth,
                t,
            );
            ui.add_space(4.0);
            let lr_active = match current {
                ToolbarPosition::Left => Some(0),
                ToolbarPosition::Right => Some(1),
                _ => None,
            };
            let (lr_clicked, _) = segmented_switch(
                ui,
                "inspector_toolbar_position_switch_lr",
                &options[2..],
                lr_active,
                SwitchLayout::EqualWidth,
                t,
            );
            top_clicked.or_else(|| lr_clicked.map(|idx| idx + 2))
        } else {
            let (clicked, _) = segmented_switch(
                ui,
                "inspector_toolbar_position_switch",
                &options,
                active_idx,
                SwitchLayout::EqualWidth,
                t,
            );
            clicked
        };
        if let Some(idx) = clicked_pos
            && let Some(&next) = ToolbarPosition::ALL.get(idx)
            && next != current
        {
            crate::apply_toolbar_position(app, next);
        }

        ui.add_space(10.0);
        let mut auto_hide_toolbar = app.session.prefs.toolbar_auto_hide;
        let auto_hide_resp = toggle_switch_row(
            ui,
            "settings_toolbar_auto_hide_switch",
            "Auto-hide toolbar",
            "Smoothly hide the editor toolbar while you work. Move your mouse, hover your stylus, or click near its edge to bring it back.",
            &mut auto_hide_toolbar,
            t,
        );
        if auto_hide_resp.changed() {
            let _ = app.session.execute(
                "theme.set",
                &json!({ "toolbar_auto_hide": auto_hide_toolbar }),
            );
        }

        ui.add_space(8.0);
        draw_preference_sync_switch(
            app,
            ui,
            PreferenceSyncSwitchSpec {
                id_salt: "settings_sync_toolbar_position_switch",
                label: "Sync toolbar position across devices",
                enabled_tooltip: "Share your chosen toolbar edge (Top, Bottom, Left, Right) across signed-in devices. Leave off to keep a different layout on this device, such as Left on phones.",
                disabled_tooltip: "Sign in to a synced server account in Profile to share your toolbar position across devices.",
                param_key: "sync_toolbar_position",
                persisted_enabled: app.session.is_sync_toolbar_position_enabled(),
            },
            t,
        );
    });
}

pub(crate) fn draw_appearance_tab_contents(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_appearance_card(app, ui, t);
    ui.add_space(8.0);
    draw_toolbar_position_card(app, ui, t);
    ui.add_space(8.0);
    draw_app_scale_card(app, ui, t);
}

fn draw_quiet_text_action(
    ui: &mut egui::Ui,
    label: &str,
    tooltip: &str,
    enabled: bool,
    t: &Tokens,
) -> bool {
    let font_id = crate::theme::ui_regular_font(11.5);
    let id = ui.scope_id().with(("storage_text_action", label));
    let hover_t = if enabled {
        ui.ctx()
            .data(|d| d.get_temp::<f32>(id.with("hov_t")))
            .unwrap_or(0.0)
    } else {
        0.0
    };
    let fg = if !enabled {
        t.text_muted.gamma_multiply(0.45)
    } else {
        crate::motion::lerp_color(t.text_muted, t.accent, hover_t)
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font_id, fg);
    let galley_size = galley.size();
    let size = Vec2::new(galley_size.x, galley_size.y.max(18.0));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let response = if enabled {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tooltip)
    } else {
        response.on_hover_text(tooltip)
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let next_hover_t =
        crate::motion::hover_factor(ui.ctx(), id.with("hov"), enabled && response.hovered());
    ui.ctx()
        .data_mut(|d| d.insert_temp(id.with("hov_t"), next_hover_t));
    if ui.is_rect_visible(rect) {
        let text_pos = pos2(rect.left(), rect.center().y - galley_size.y * 0.5);
        ui.painter().galley(text_pos, galley, fg);
        if next_hover_t > 0.01 {
            ui.painter().hline(
                rect.x_range(),
                text_pos.y + galley_size.y - 0.5,
                Stroke::new(1.0, t.accent.gamma_multiply(next_hover_t)),
            );
        }
        if response.has_focus() {
            crate::squircle::paint_squircle_stroke(
                ui.painter(),
                rect.expand2(Vec2::new(3.0, 1.0)),
                4.0,
                Stroke::new(1.5, t.focus_ring_color()),
            );
        }
    }
    enabled && response.clicked()
}

fn draw_account_storage_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let summary = app.session.account_storage_summary();
    let is_web =
        cfg!(target_arch = "wasm32") || summary.is_web_sandbox || app.web_storage_status.is_some();
    let busy = app.is_blocking_transfer_active();

    let mut trigger_pick = false;
    let mut trigger_restore = false;
    let mut trigger_reload = false;
    let mut open_path: Option<std::path::PathBuf> = None;

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::Folder,
            "Account Storage",
            "Where this account stores its local notebooks.",
            t,
        );

        let (mode_label, mode_accent) = if is_web {
            ("Browser Sandbox", false)
        } else if summary.is_custom {
            ("Custom Folder", true)
        } else {
            ("Default", false)
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Location mode").size(12.5).color(t.text_muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (fill, stroke, fg) = if mode_accent {
                    (t.accent_soft, Stroke::new(1.0, t.accent), t.accent)
                } else {
                    (t.panel_bg, Stroke::new(1.0, t.hairline()), t.text)
                };
                crate::squircle::SquircleFrame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(crate::theme::ui_label_strong(mode_label, 11.5, fg));
                    });
            });
        });

        ui.add_space(6.0);
        if is_web {
            recessed_well_frame(t).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Web notebooks are kept in isolated browser storage (IndexedDB). Selecting a persistent local folder is not available in the browser sandbox.",
                        )
                        .size(12.0)
                        .color(t.text_muted),
                    )
                    .wrap(),
                );
            });
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(crate::theme::ui_caption(
                    "Use Paper Craft Sync or .pcraftpkg backups to move notebooks across devices.",
                    t.text_muted,
                ))
                .wrap(),
            );
            return;
        }

        recessed_well_frame(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let path_resp = ui.add(
                egui::Label::new(crate::theme::ui_label_strong(
                    &summary.display_path,
                    12.0,
                    t.text,
                ))
                .wrap(),
            );
            path_resp.on_hover_text(&summary.display_path);
        });

        if summary.storage_locked
            && let Some(ref reason) = summary.lock_reason
        {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(RichText::new(reason).size(12.0).color(t.warning_fg)).wrap(),
            );
        }

        if let Some((is_err, ref msg)) = app.view.storage_status_feedback {
            ui.add_space(6.0);
            let color = if is_err { t.danger_fg } else { t.success_fg };
            ui.add(egui::Label::new(RichText::new(msg).size(12.0).color(color)).wrap());
        }

        let can_pick = summary.is_desktop_or_mobile_fs
            && !busy
            && (app.hooks.storage_folder_picker_supported || app.hooks.pick_folder.is_some());
        let can_restore = summary.is_desktop_or_mobile_fs && summary.is_custom && !busy;
        let can_reload = summary.is_desktop_or_mobile_fs && !busy;

        ui.add_space(8.0);
        if compact_icon_button(ui, Icon::Folder, Some("Change Folder…"), false, can_pick, t)
            .on_hover_text(
                "Choose a custom local folder for this account's .pcraft notebooks and metadata",
            )
            .clicked()
            && can_pick
        {
            trigger_pick = true;
        }

        let can_open_folder =
            app.hooks.open_folder_in_file_manager.is_some() && summary.fs_path.is_some();
        ui.add_space(6.0);
        crate::theme::studio_wrapped_row(ui, Vec2::new(6.0, 2.0), 18.0, |ui| {
            let draw_sep = |ui: &mut egui::Ui| {
                ui.add(
                    egui::Label::new(crate::theme::ui_label(
                        "·",
                        11.5,
                        t.text_muted.gamma_multiply(0.55),
                    ))
                    .selectable(false),
                );
            };
            let mut need_sep = false;
            if can_open_folder
                && let Some(ref fs_dir) = summary.fs_path
            {
                if draw_quiet_text_action(
                    ui,
                    "Open folder",
                    "Open this folder in your system file manager",
                    !busy,
                    t,
                ) {
                    open_path = Some(fs_dir.clone());
                }
                need_sep = true;
            }
            if need_sep {
                draw_sep(ui);
            }
            if draw_quiet_text_action(
                ui,
                "Reload",
                "Scan this folder for externally added or updated .pcraft files",
                can_reload,
                t,
            ) {
                trigger_reload = true;
            }
            if summary.is_custom {
                draw_sep(ui);
                if draw_quiet_text_action(
                    ui,
                    "Restore default",
                    "Move this account back to the automatic default PaperCraft folder",
                    can_restore,
                    t,
                ) {
                    trigger_restore = true;
                }
            }
        });

        ui.add_space(8.0);
        ui.add(
            egui::Label::new(crate::theme::ui_caption(
                "Syncing this folder with external file-sync tools can cause duplicate copies or conflicts when editing on multiple devices at once. Use Paper Craft Sync for reliable multi-device synchronization.",
                t.text_muted,
            ))
            .wrap(),
        );
    });

    if trigger_pick {
        app.trigger_pick_storage_folder(ui.ctx());
    } else if trigger_restore {
        crate::transfer_overlay::handle_selected_storage_location(
            app,
            papercraft_sync::StorageLocation::Default,
            true,
            ui.ctx(),
        );
    } else if trigger_reload {
        app.rescan_local_library_now(ui.ctx());
    } else if let Some(path) = open_path
        && let Some(open_fn) = app.hooks.open_folder_in_file_manager.as_mut()
    {
        open_fn(&path);
    }
}

fn draw_account_e2ee_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let e2ee = app.session.e2ee_status();
    let mode = app.session.active_encryption_mode();
    let backend = app.session.key_store_backend_name();
    let persistent = app.session.is_key_store_persistent();
    let busy = app.is_blocking_transfer_active();
    let server_url = app
        .session
        .active_account_session()
        .map(|s| s.server_url.clone())
        .unwrap_or_default();

    let is_e2ee_mode = mode.is_end_to_end();
    let (badge, badge_color, badge_icon, desc) = match e2ee {
        papercraft_engine::AccountE2eeStatus::NotApplicableLocal => (
            "Local Only",
            t.text_muted,
            Icon::LockOpen,
            "Local profiles save unencrypted .pcraft v2 files for simple manual transfer.",
        ),
        papercraft_engine::AccountE2eeStatus::Unlocked if mode.is_server_managed() => (
            "Standard Encryption",
            t.accent,
            Icon::Lock,
            "Encrypted Storage & Sync (Server-Managed Recovery). Notebooks, trash, preferences, and synced server blobs are encrypted with XChaCha20-Poly1305. Paper Craft Sync can help reset your password and recover your notebooks.",
        ),
        papercraft_engine::AccountE2eeStatus::Unlocked => (
            "Maximum Privacy (E2EE)",
            t.success_fg,
            Icon::ShieldKey,
            "End-to-End Encrypted (Zero-Knowledge). Only you hold the encryption keys — losing both your password and your Recovery Key permanently locks your notebooks with no server recovery.",
        ),
        papercraft_engine::AccountE2eeStatus::Locked if is_e2ee_mode => (
            "Locked (E2EE)",
            t.warning_fg,
            Icon::ShieldKey,
            "Enter your account password or recovery key to decrypt this End-to-End Encrypted account on this device.",
        ),
        papercraft_engine::AccountE2eeStatus::Locked => (
            "Locked",
            t.warning_fg,
            Icon::Lock,
            "Connect to Paper Craft Sync to unlock your encrypted notebooks on this device.",
        ),
        papercraft_engine::AccountE2eeStatus::UpgradeRequired => (
            "Unencrypted",
            t.warning_fg,
            Icon::LockOpen,
            "This synced account has not yet enabled storage and sync encryption.",
        ),
    };

    let mut open_info = false;
    let mut open_unlock = false;
    let mut open_enable = false;
    let mut open_upgrade_to_e2ee = false;
    let mut open_rotate = false;
    let mut lock_now = false;

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            badge_icon,
            "Encryption & Privacy",
            "How account notebooks are protected at rest and during sync.",
            t,
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new("Status").size(12.5).color(t.text_muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if e2ee != papercraft_engine::AccountE2eeStatus::NotApplicableLocal {
                    if crate::e2ee_modal::draw_encryption_info_button(ui, mode, t).clicked() {
                        open_info = true;
                    }
                    ui.add_space(4.0);
                }
                crate::squircle::SquircleFrame::new()
                    .fill(badge_color.gamma_multiply(0.14))
                    .stroke(Stroke::new(1.0, badge_color.gamma_multiply(0.45)))
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(crate::theme::ui_label_strong(badge, 11.5, badge_color));
                    });
            });
        });
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(desc).size(11.8).color(t.text_muted)).wrap());

        if e2ee != papercraft_engine::AccountE2eeStatus::NotApplicableLocal {
            ui.add_space(6.0);
            let ks_note = if persistent {
                format!("Device key store: {backend} (never stored inside your notebook folder).")
            } else {
                format!("Device key store: {backend} (key requested again on launch).")
            };
            ui.add(egui::Label::new(crate::theme::ui_caption(&ks_note, t.text_muted)).wrap());
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                match e2ee {
                    papercraft_engine::AccountE2eeStatus::Locked => {
                        if compact_icon_button(ui, Icon::LockOpen, Some("Unlock…"), true, !busy, t)
                            .clicked()
                            && !busy
                        {
                            open_unlock = true;
                        }
                    }
                    papercraft_engine::AccountE2eeStatus::UpgradeRequired => {
                        if compact_icon_button(
                            ui,
                            Icon::Lock,
                            Some("Enable Encryption…"),
                            true,
                            !busy,
                            t,
                        )
                        .clicked()
                            && !busy
                        {
                            open_enable = true;
                        }
                    }
                    papercraft_engine::AccountE2eeStatus::Unlocked
                        if mode.is_server_managed() =>
                    {
                        if compact_icon_button(
                            ui,
                            Icon::ShieldKey,
                            Some("Upgrade to Maximum Privacy (E2EE)…"),
                            false,
                            !busy,
                            t,
                        )
                        .on_hover_text(
                            "Switch to client-only End-to-End Encryption without re-encrypting notebooks",
                        )
                        .clicked()
                            && !busy
                        {
                            open_upgrade_to_e2ee = true;
                        }
                    }
                    papercraft_engine::AccountE2eeStatus::Unlocked => {
                        if compact_icon_button(
                            ui,
                            Icon::Duplicate,
                            Some("Rotate Recovery Key…"),
                            false,
                            !busy,
                            t,
                        )
                        .clicked()
                            && !busy
                        {
                            open_rotate = true;
                        }
                        if compact_icon_button(ui, Icon::Lock, Some("Lock Now"), false, !busy, t)
                            .clicked()
                            && !busy
                        {
                            lock_now = true;
                        }
                    }
                    papercraft_engine::AccountE2eeStatus::NotApplicableLocal => {}
                }
            });
        }
    });

    if open_info {
        crate::modal::open(app, crate::modal::ActiveModal::EncryptionInfo);
    } else if open_unlock {
        crate::e2ee_modal::open_unlock_modal(app);
    } else if open_enable {
        crate::e2ee_modal::open_encryption_mode_choice_modal(
            app,
            crate::e2ee_modal::PendingEncryptionChoiceAction::UpgradeExistingAccount { server_url },
        );
    } else if open_upgrade_to_e2ee {
        if let Err(err) = crate::e2ee_modal::open_recovery_key_modal(
            app,
            crate::e2ee_modal::PendingE2eeAction::UpgradeStandardToE2ee { server_url },
        ) {
            app.view.storage_status_feedback = Some((true, err));
        }
    } else if open_rotate {
        if let Err(err) = crate::e2ee_modal::open_recovery_key_modal(
            app,
            crate::e2ee_modal::PendingE2eeAction::RotateRecoveryKey { server_url },
        ) {
            app.view.storage_status_feedback = Some((true, err));
        }
    } else if lock_now {
        app.session.clear_active_account_key_context(false);
        crate::e2ee_modal::open_unlock_modal(app);
    }
}

pub(crate) fn draw_system_tab_contents(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_account_storage_card(app, ui, t);
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    {
        ui.add_space(8.0);
        draw_app_updates_card(app, ui, t);
    }
    ui.add_space(8.0);
    draw_system_info_card(app, ui, t);
    ui.add_space(8.0);
    draw_account_e2ee_card(app, ui, t);
}

fn draw_settings_header(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let show_close = crate::safe_viewport_rect(app, ui.ctx()).width() < 540.0;
    app.view.last_inspector_close_rect = None;
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        paint_icon(ui.painter(), ir, Icon::Settings, t.accent_icon_fg());
        ui.label(crate::theme::ui_heading("Settings", 17.0, t.text));
        if show_close {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close_resp = compact_icon_button(ui, Icon::Close, None, false, true, t)
                    .on_hover_text("Close Settings sidebar");
                app.view.last_inspector_close_rect = Some(close_resp.rect);
                if close_resp.clicked() {
                    app.view.inspector_open = false;
                    if app.view.motion.toolbar_auto_hide.reveal <= 0.05 {
                        app.view.motion.toolbar_auto_hide.suppress_edge_hover_pos = Some(
                            close_resp
                                .interact_pointer_pos()
                                .unwrap_or_else(|| close_resp.rect.center()),
                        );
                    }
                }
            });
        }
    });
    ui.add(
        egui::Label::new(crate::theme::ui_subtitle(
            "Stylus, appearance, and system.",
            t.text_muted,
        ))
        .wrap(),
    );
    ui.add_space(6.0);

    let system_tip = system_tab_tooltip();
    let tabs = [
        (
            SettingsTab::Pen,
            Icon::FountainPen,
            "Pen",
            "Touch palm rejection, scribble to erase, canvas pointer style, and stylus shortcuts",
        ),
        (
            SettingsTab::Appearance,
            Icon::Palette,
            "Appearance",
            "Studio theme, app interface scale, and automatic canvas color contrast",
        ),
        (SettingsTab::System, Icon::Info, "System", system_tip),
    ];
    let active_idx = tabs
        .iter()
        .position(|(tab, _, _, _)| *tab == app.view.settings_tab);
    let options: Vec<SwitchOption<'_>> = tabs
        .iter()
        .map(|(_, icon, label, tip)| SwitchOption::new(Some(*icon), Some(label), tip, true))
        .collect();
    let (clicked, _) = segmented_switch(
        ui,
        "inspector_settings_tab_switch",
        &options,
        active_idx,
        SwitchLayout::EqualWidth,
        t,
    );
    if let Some(idx) = clicked
        && let Some((tab, _, _, _)) = tabs.get(idx)
    {
        app.view.settings_tab = *tab;
    }
}

pub(crate) fn export_target_with_ext(stem: &str, ext: &str) -> String {
    let trimmed = stem.trim();
    let base = trimmed
        .strip_suffix(".pdf")
        .or_else(|| trimmed.strip_suffix(".svg"))
        .or_else(|| trimmed.strip_suffix(".png"))
        .or_else(|| trimmed.strip_suffix(".pcraft"))
        .or_else(|| trimmed.strip_suffix(".ncraft"))
        .unwrap_or(trimmed);
    let clean = if base.trim().is_empty() {
        "exports/Quick_Notes"
    } else {
        base.trim()
    };
    format!("{clean}.{ext}")
}

pub(crate) fn title_to_export_stem(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
        } else if (ch == ' ' || ch == '-' || ch == '_') && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let clean = slug.trim_matches('_');
    if clean.is_empty() {
        "exports/Quick_Notes".to_string()
    } else {
        format!("exports/{clean}")
    }
}

pub(crate) fn title_to_default_filename(title: &str, ext: &str) -> String {
    let stem = title_to_export_stem(title);
    let base = stem.strip_prefix("exports/").unwrap_or(&stem);
    let clean_ext = ext.trim_start_matches('.');
    if clean_ext.is_empty() {
        base.to_string()
    } else {
        format!("{base}.{clean_ext}")
    }
}

pub(crate) const DEFAULT_INSPECTOR_WIDTH: f32 = 372.0;

pub fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let _ = show_inner(app, ui);
}

pub(crate) fn show_on_edge_with_outer_w(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: crate::icons::SidebarEdge,
    workspace_outer_w: f32,
) -> Rect {
    show_inner_with_outer_w(app, ui, edge, workspace_outer_w)
}

pub(crate) fn show_with_outer_w(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    workspace_outer_w: f32,
) -> Rect {
    show_on_edge_with_outer_w(app, ui, crate::icons::SidebarEdge::Right, workspace_outer_w)
}

pub(crate) fn show_inner(app: &mut PaperCraftApp, ui: &mut egui::Ui) -> Rect {
    show_with_outer_w(app, ui, crate::safe_viewport_rect(app, ui.ctx()).width())
}

fn show_inner_with_outer_w(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: crate::icons::SidebarEdge,
    workspace_outer_w: f32,
) -> Rect {
    let t = Tokens::for_prefs(&app.session.prefs);
    let prev_open = app.view.inspector_open;
    let mut panel_open = prev_open;
    let reveal_id = ui.make_persistent_id("papercraft_inspector_reveal");
    let reveal = crate::motion::panel_reveal_factor(ui.ctx(), reveal_id, panel_open);
    let content_opacity = crate::motion::panel_content_opacity(reveal);

    let frame = Frame::new().fill(t.panel_bg).inner_margin(Margin::same(12));

    let base_panel = match edge {
        crate::icons::SidebarEdge::Left => egui::Panel::left("papercraft_inspector_left"),
        crate::icons::SidebarEdge::Right => egui::Panel::right("papercraft_inspector"),
    }
    .drag_to_open(false)
    .show_separator_line(false);

    let rect = crate::fixed_side_panel_with_peer_in(
        ui,
        base_panel,
        DEFAULT_INSPECTOR_WIDTH,
        false,
        workspace_outer_w,
        frame,
    )
    .show_collapsible(ui, &mut panel_open, |ui| {
        ui.set_max_width(ui.available_width());
        ui.multiply_opacity(content_opacity);
        show_contents(app, ui, &t);
    })
    .map_or(Rect::NOTHING, |resp| resp.response.rect);
    crate::paint_sidebar_inner_edge(ui, rect, edge, &t);
    if panel_open != prev_open {
        app.view.inspector_open = panel_open;
    }
    rect
}

/// Renders the Home Profile & Settings drawer as a sliding overlay flush to `edge`
/// over `avail_rect`, so opening or closing it never squeezes or reflows the library
/// cards behind it (on both desktop and mobile viewports).
pub(crate) fn show_home_overlay_on_edge(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: crate::icons::SidebarEdge,
    avail_rect: Rect,
) -> Option<Rect> {
    if !avail_rect.is_finite() || !avail_rect.is_positive() {
        return None;
    }
    let t = Tokens::for_prefs(&app.session.prefs);
    let open = app.view.inspector_open;
    let reveal_id = ui.make_persistent_id("papercraft_inspector_reveal");
    let reveal = crate::motion::panel_reveal_factor(ui.ctx(), reveal_id, open);
    if !open && reveal <= 0.001 {
        return None;
    }
    let content_opacity = crate::motion::panel_content_opacity(reveal);
    let drawer_w = DEFAULT_INSPECTOR_WIDTH.min(avail_rect.width().max(1.0));
    let drawer_x = match edge {
        crate::icons::SidebarEdge::Right => avail_rect.right() - drawer_w * reveal,
        crate::icons::SidebarEdge::Left => avail_rect.left() - drawer_w * (1.0 - reveal),
    };
    let drawer_rect = Rect::from_min_size(
        pos2(drawer_x, avail_rect.top()),
        Vec2::new(drawer_w, avail_rect.height().max(1.0)),
    );

    // Subtle backdrop scrim only on the uncovered portion of `avail_rect` so it never
    // fights with the drawer area's z-order and cleanly closes the drawer on click.
    let scrim_rect = match edge {
        crate::icons::SidebarEdge::Right => Rect::from_min_max(
            avail_rect.min,
            pos2(
                drawer_rect
                    .left()
                    .clamp(avail_rect.left(), avail_rect.right()),
                avail_rect.bottom(),
            ),
        ),
        crate::icons::SidebarEdge::Left => Rect::from_min_max(
            pos2(
                drawer_rect
                    .right()
                    .clamp(avail_rect.left(), avail_rect.right()),
                avail_rect.top(),
            ),
            avail_rect.max,
        ),
    };
    let scrim_alpha = ((if t.is_dark { 84.0 } else { 44.0 }) * reveal).round() as u8;
    if scrim_rect.width() > 0.5 && scrim_rect.height() > 0.5 {
        let scrim_id = ui.make_persistent_id("papercraft_home_drawer_scrim");
        egui::Area::new(scrim_id)
            .order(egui::Order::Middle)
            .constrain(false)
            .fade_in(false)
            .interactable(open && app.view.active_modal.is_none())
            .fixed_pos(scrim_rect.min)
            .show(ui.ctx(), |ui| {
                ui.set_clip_rect(scrim_rect);
                let (rect, resp) = ui.allocate_exact_size(scrim_rect.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(scrim_alpha));
                let edge_shadow = t.drawer_edge_shadow(reveal);
                if edge_shadow.color.a() > 0 {
                    ui.painter().add(egui::Shape::Rect(
                        edge_shadow.as_shape(drawer_rect, CornerRadius::ZERO),
                    ));
                }
                if resp.clicked() {
                    app.view.inspector_open = false;
                }
            });
    }

    let area_id = match edge {
        crate::icons::SidebarEdge::Left => ui.make_persistent_id("papercraft_inspector_left"),
        crate::icons::SidebarEdge::Right => ui.make_persistent_id("papercraft_inspector"),
    };
    let frame = Frame::new().fill(t.panel_bg).inner_margin(Margin::same(12));
    egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .constrain(false)
        .fade_in(false)
        .default_size(drawer_rect.size())
        .interactable(open)
        .fixed_pos(drawer_rect.min)
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(avail_rect);
            let frame_resp = frame.show(ui, |ui| {
                let inner_w = (drawer_w - 24.0).max(1.0);
                let inner_h = (avail_rect.height() - 24.0).max(1.0);
                ui.set_min_size(Vec2::new(inner_w, inner_h));
                ui.set_max_size(Vec2::new(inner_w, inner_h));
                ui.multiply_opacity(content_opacity);
                show_contents(app, ui, &t);
            });
            crate::paint_sidebar_inner_edge(ui, frame_resp.response.rect, edge, &t);
        });

    Some(drawer_rect.intersect(avail_rect))
}

pub(crate) fn show_contents(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    if app.view.screen == crate::AppScreen::Home {
        crate::profile_drawer::show_drawer_contents(app, ui, t);
        return;
    }

    let dt = ui.ctx().input(|i| i.stable_dt);
    draw_settings_header(app, ui, t);
    ui.separator();

    if app
        .view
        .motion
        .settings_tab
        .advance(app.view.settings_tab, dt)
    {
        ui.ctx().request_repaint();
    }
    let tab_opacity = app.view.motion.settings_tab.opacity();

    let settings_scroll_id =
        ui.make_persistent_id(egui::IdSalt::new("papercraft_inspector_settings_scroll"));
    let pending_scroll_y = crate::scrollbar::take_pending_offset(ui.ctx(), settings_scroll_id);
    let mut scroll_area = egui::ScrollArea::vertical()
        .id_salt("papercraft_inspector_settings_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(y) = pending_scroll_y {
        scroll_area = scroll_area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = scroll_area.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width());
            ui.multiply_opacity(tab_opacity);
            match app.view.settings_tab {
                SettingsTab::Pen => {
                    draw_touch_and_palm_card(app, ui, t);
                    ui.add_space(8.0);
                    draw_scribble_to_erase_card(app, ui, t);
                    ui.add_space(8.0);
                    draw_canvas_pointer_card(app, ui, t);
                    ui.add_space(8.0);
                    if app.is_stylus_connected() {
                        draw_stylus_shortcuts_card(app, ui, t);
                    } else {
                        draw_stylus_disconnected_card(ui, t);
                    }
                    ui.add_space(8.0);
                    draw_pressure_sensitivity_card(app, ui, t);
                }
                SettingsTab::Appearance => {
                    draw_appearance_tab_contents(app, ui, t);
                }
                SettingsTab::System => {
                    draw_system_tab_contents(app, ui, t);
                }
            }
        });
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() + 12.0;
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 18.0, scroll_out.inner_rect.top() + 2.0),
            pos2(
                rail_right,
                (scroll_out.inner_rect.bottom() - 2.0).max(scroll_out.inner_rect.top() + 2.0),
            ),
        );
        let interactive = app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
        crate::scrollbar::attach_vertical_to_scroll_area(
            ui,
            app,
            &scroll_out,
            rail_rect,
            2.5,
            interactive,
            t,
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod auto_contrast_ui_tests {
    use super::*;
    use crate::{AppScreen, SettingsTab, motion};
    use egui::{Pos2, RawInput, Rect, Shape, Vec2};
    use papercraft_color::Color;
    use papercraft_doc::{PaperColor, UiTheme};
    use serde_json::json;

    pub(super) fn find_text_rect_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<Rect> {
        fn visit(shape: &Shape, needle: &str) -> Option<Rect> {
            match shape {
                Shape::Text(t) if t.galley.text().contains(needle) => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                Shape::Vec(list) => list.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| visit(&cs.shape, needle))
    }

    pub(super) fn find_exact_text_rect_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<Rect> {
        fn visit(shape: &Shape, needle: &str) -> Option<Rect> {
            match shape {
                Shape::Text(t) if t.galley.text().trim() == needle => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                Shape::Vec(list) => list.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| visit(&cs.shape, needle))
    }

    pub(super) fn run_editor_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        mut input: RawInput,
        time_s: &mut f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        *time_s += 0.5;
        input.time = Some(*time_s);
        let mut out = ctx.run_ui(input, |ui| app.show_ui(ui));
        let shapes = std::mem::take(&mut out.shapes);
        out.drop_without_applying_deltas();
        shapes
    }

    pub(super) fn base_input() -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            ..Default::default()
        }
    }

    pub(super) fn click_at(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        pos: Pos2,
        time_s: &mut f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut down = base_input();
        down.events.push(egui::Event::PointerMoved(pos));
        down.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run_editor_frame(ctx, app, down, time_s);

        let mut up = base_input();
        up.events.push(egui::Event::PointerMoved(pos));
        up.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run_editor_frame(ctx, app, up, time_s);
        run_editor_frame(ctx, app, base_input(), time_s)
    }

    fn sample_opaque_stroke_color(
        app: &PaperCraftApp,
        stroke_id: papercraft_doc::StrokeId,
    ) -> Color {
        let (_, _, ribbon) = app
            .mesh_cache
            .get(&stroke_id)
            .expect("rendered stroke mesh should be cached");
        let v = ribbon
            .vertices
            .iter()
            .max_by(|a, b| a.rgba[3].total_cmp(&b.rgba[3]))
            .expect("mesh should have vertices");
        Color::new(v.rgba[0], v.rgba[1], v.rgba[2], v.rgba[3])
    }

    #[test]
    fn appearance_switch_toggles_auto_contrast_and_recolors_green_ink_in_dark_theme() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;

        // Draw a Forest Green stroke (#1D7A46) on WarmCream paper, then switch to Dark theme.
        let green_hex = "#1D7A46";
        let green = Color::from_hex(green_hex).unwrap();
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        app.session
            .execute(
                "pen.setSettings",
                &json!({ "kind": "FountainPen", "color_hex": green_hex }),
            )
            .unwrap();
        let draw_res = app
            .session
            .execute(
                "stroke.draw",
                &json!({
                    "kind": "FountainPen",
                    "points": [
                        { "x": 120.0, "y": 140.0, "pressure": 1.0, "time_ms": 0.0 },
                        { "x": 200.0, "y": 150.0, "pressure": 1.0, "time_ms": 16.0 },
                        { "x": 280.0, "y": 160.0, "pressure": 1.0, "time_ms": 32.0 }
                    ]
                }),
            )
            .unwrap();
        let stroke_id = papercraft_doc::StrokeId(draw_res["strokeId"].as_u64().unwrap());

        app.session
            .execute("theme.set", &json!({ "theme": "Dark" }))
            .unwrap();
        assert!(!app.session.prefs.auto_contrast_with_theme);

        // With switch default OFF, Dark theme leaves green ink canonical (#1D7A46).
        let mut time_s = 1.0_f64;
        let _ = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        let shapes = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        let check_rect = find_text_rect_in_shapes(&shapes, "Auto-adapt canvas colors to theme")
            .expect("Appearance switch label should be rendered on Appearance settings tab");
        let off_color = sample_opaque_stroke_color(&app, stroke_id);
        assert!(
            (off_color.r - green.r).abs() < 0.02
                && (off_color.g - green.g).abs() < 0.02
                && (off_color.b - green.b).abs() < 0.02,
            "when switch is OFF, ink must remain canonical green, got {:?}",
            off_color
        );

        // Click switch ON -> adapts paper to dark and lifts green ink for high contrast.
        let shapes_on = click_at(&ctx, &mut app, check_rect.center(), &mut time_s);
        assert!(app.session.prefs.auto_contrast_with_theme);
        assert_eq!(app.session.prefs.theme, UiTheme::Dark);

        let dark_bg = PaperColor::WarmCream
            .resolved_colors(UiTheme::Dark, true)
            .background;
        let on_color = sample_opaque_stroke_color(&app, stroke_id);
        assert!(
            on_color.g > on_color.r && on_color.g > on_color.b,
            "adapted ink must stay dominantly green, got {:?}",
            on_color
        );
        assert!(
            papercraft_color::contrast_ratio(on_color, dark_bg) >= 6.49,
            "adapted green contrast ratio on dark paper too low: {:.2}",
            papercraft_color::contrast_ratio(on_color, dark_bg)
        );

        // Click switch OFF again -> immediately invalidates cache and restores canonical ink.
        let check_rect_on =
            find_text_rect_in_shapes(&shapes_on, "Auto-adapt canvas colors to theme")
                .expect("Appearance switch label should remain visible after toggle");
        let _ = click_at(&ctx, &mut app, check_rect_on.center(), &mut time_s);
        assert!(!app.session.prefs.auto_contrast_with_theme);
        let restored = sample_opaque_stroke_color(&app, stroke_id);
        assert!(
            (restored.r - green.r).abs() < 0.02
                && (restored.g - green.g).abs() < 0.02
                && (restored.b - green.b).abs() < 0.02
        );
    }

    #[test]
    fn settings_three_way_tab_switch_cycles_between_pen_appearance_and_system() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;

        let tall_input = || RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1300.0))),
            ..Default::default()
        };
        let click_tall =
            |ctx: &egui::Context, app: &mut PaperCraftApp, pos: Pos2, time_s: &mut f64| {
                let mut down = tall_input();
                down.events.push(egui::Event::PointerMoved(pos));
                down.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = run_editor_frame(ctx, app, down, time_s);
                let mut up = tall_input();
                up.events.push(egui::Event::PointerMoved(pos));
                up.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = run_editor_frame(ctx, app, up, time_s);
                run_editor_frame(ctx, app, tall_input(), time_s)
            };

        let mut time_s = 1.0_f64;
        let _ = run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let shapes_pen = run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_pen, "Canvas Pointer").is_some());
        assert!(find_text_rect_in_shapes(&shapes_pen, "Stylus detection").is_some());
        assert!(find_text_rect_in_shapes(&shapes_pen, "Input stabilization").is_none());

        let appearance_tab = find_text_rect_in_shapes(&shapes_pen, "Appearance")
            .expect("Appearance tab should be rendered in 3-way switch");
        let shapes_app = click_tall(&ctx, &mut app, appearance_tab.center(), &mut time_s);
        assert_eq!(app.view.settings_tab, SettingsTab::Appearance);
        assert!(
            find_text_rect_in_shapes(&shapes_app, "Auto-adapt canvas colors to theme").is_some()
        );
        assert!(find_text_rect_in_shapes(&shapes_app, "App Updates").is_none());

        let system_tab = find_text_rect_in_shapes(&shapes_app, "System")
            .expect("System tab should be rendered in 3-way switch");
        let shapes_sys = click_tall(&ctx, &mut app, system_tab.center(), &mut time_s);
        assert_eq!(app.view.settings_tab, SettingsTab::System);
        assert!(find_text_rect_in_shapes(&shapes_sys, "System Info").is_some());
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        assert!(find_text_rect_in_shapes(&shapes_sys, "App Updates").is_some());

        let pen_tab = find_text_rect_in_shapes(&shapes_sys, "Pen")
            .expect("Pen tab should be rendered in 3-way switch");
        let shapes_back = click_tall(&ctx, &mut app, pen_tab.center(), &mut time_s);
        assert_eq!(app.view.settings_tab, SettingsTab::Pen);
        assert!(find_text_rect_in_shapes(&shapes_back, "Canvas Pointer").is_some());
        assert!(find_text_rect_in_shapes(&shapes_back, "Stylus detection").is_some());
    }

    fn find_all_text_rects_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Vec<Rect> {
        fn visit(shape: &Shape, needle: &str, out: &mut Vec<Rect>) {
            match shape {
                Shape::Text(t) if t.galley.text().contains(needle) => {
                    out.push(t.galley.rect.translate(t.pos.to_vec2()));
                }
                Shape::Vec(list) => {
                    for s in list {
                        visit(s, needle, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            visit(&cs.shape, needle, &mut out);
        }
        out.sort_by(|a, b| {
            a.top()
                .total_cmp(&b.top())
                .then(a.left().total_cmp(&b.left()))
        });
        out
    }

    fn find_modal_swatch_rect(
        shapes: &[egui::epaint::ClippedShape],
        target: egui::Color32,
    ) -> Option<egui::Rect> {
        fn visit(shape: &egui::Shape, target: egui::Color32) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Rect(r) if r.fill == target && r.rect.width() < 40.0 => Some(r.rect),
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, target)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, target))
    }

    fn assert_curated_starter_list_renders(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        shapes_inf: &[egui::epaint::ClippedShape],
        time_s: &mut f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let starter_names: Vec<String> = papercraft_doc::starter_infinite_theme_presets()
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(
            starter_names,
            vec![
                "Asuka",
                "Orange Dark",
                "Discord Dark",
                "Spotify Dark",
                "Nord",
                "Dracula",
                "Solarized Light",
                "Notion Light",
                "Sakura Mist",
                "Honey Latte",
                "Sage Mint",
                "Lilac Cloud",
                "Amber Citrus",
                "Emerald Pop",
                "Solar Cobalt",
                "Magenta Pop",
                "Synthwave",
                "Sunset Ember",
                "Lagoon Teal",
                "Cyber Lime",
            ]
        );
        let orange_row_r = find_text_rect_in_shapes(shapes_inf, "Orange Dark")
            .expect("curated starter preset Orange Dark");
        assert!(find_exact_text_rect_in_shapes(shapes_inf, "Light").is_some());
        assert!(find_exact_text_rect_in_shapes(shapes_inf, "Dark").is_some());
        assert!(find_text_rect_in_shapes(shapes_inf, "Asuka").is_some());
        assert!(find_text_rect_in_shapes(shapes_inf, "Discord Dark").is_some());
        assert!(find_text_rect_in_shapes(shapes_inf, "Spotify Dark").is_some());

        // Scroll the fixed System Themes grid inside the modal to reveal mid and lower palettes.
        let scroll_anchor = orange_row_r.center();
        let mut shapes_scrolled = shapes_inf.to_vec();
        for _ in 0..6 {
            if ["Dracula", "Solarized Light", "Notion Light"]
                .iter()
                .all(|name| find_text_rect_in_shapes(&shapes_scrolled, name).is_some())
            {
                break;
            }
            let mut scroll_in = base_input();
            scroll_in
                .events
                .push(egui::Event::PointerMoved(scroll_anchor));
            scroll_in.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -140.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = run_editor_frame(ctx, app, scroll_in, time_s);
            shapes_scrolled = run_editor_frame(ctx, app, base_input(), time_s);
        }
        for lower in ["Dracula", "Solarized Light", "Notion Light"] {
            assert!(
                find_text_rect_in_shapes(&shapes_scrolled, lower).is_some(),
                "curated starter preset `{lower}` should be visible after scrolling"
            );
        }
        let mut shapes_bottom = shapes_scrolled.clone();
        for _ in 0..10 {
            if find_text_rect_in_shapes(&shapes_bottom, "Cyber Lime").is_some() {
                break;
            }
            let mut scroll_more = base_input();
            scroll_more
                .events
                .push(egui::Event::PointerMoved(scroll_anchor));
            scroll_more.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -240.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = run_editor_frame(ctx, app, scroll_more, time_s);
            shapes_bottom = run_editor_frame(ctx, app, base_input(), time_s);
        }
        for colorful in ["Lagoon Teal", "Cyber Lime"] {
            assert!(
                find_text_rect_in_shapes(&shapes_bottom, colorful).is_some(),
                "colorful starter preset `{colorful}` should be visible after scrolling to bottom"
            );
        }
        // Scroll back to the top so subsequent assertions start from row 0.
        let mut shapes_after = shapes_bottom.clone();
        for _ in 0..12 {
            if find_text_rect_in_shapes(&shapes_after, "Orange Dark").is_some() {
                break;
            }
            let mut scroll_back = base_input();
            scroll_back
                .events
                .push(egui::Event::PointerMoved(scroll_anchor));
            scroll_back.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 240.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = run_editor_frame(ctx, app, scroll_back, time_s);
            shapes_after = run_editor_frame(ctx, app, base_input(), time_s);
        }
        for removed in [
            "GitHub Dark",
            "Catppuccin Mocha",
            "Midnight Violet",
            "Cyber Cyan",
            "Cobalt Sky",
            "Sunset Coral",
            "Aurora Magenta",
            "Ocean Dusk",
            "Rose Paper",
            "Forest Study",
        ] {
            assert!(
                find_text_rect_in_shapes(shapes_inf, removed).is_none()
                    && find_text_rect_in_shapes(&shapes_scrolled, removed).is_none()
                    && find_text_rect_in_shapes(&shapes_bottom, removed).is_none(),
                "removed starter preset `{removed}` must not appear"
            );
        }
        shapes_after
    }

    pub(super) fn find_large_theme_preview_rect(
        shapes: &[egui::epaint::ClippedShape],
        fill: egui::Color32,
    ) -> Option<egui::Rect> {
        fn visit(shape: &egui::Shape, fill: egui::Color32) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Rect(r)
                    if r.fill == fill
                        && (112.0..=120.0).contains(&r.rect.height())
                        && r.rect.width() >= 180.0 =>
                {
                    Some(r.rect)
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, fill)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| visit(&cs.shape, fill))
    }

    fn settle_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        input: impl Fn() -> RawInput,
        time_s: &mut f64,
        count: usize,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut last = Vec::new();
        for _ in 0..count {
            last = run_editor_frame(ctx, app, input(), time_s);
        }
        last
    }

    pub(super) fn find_corner_chevron_button_rect(
        shapes: &[egui::epaint::ClippedShape],
        preview_rect: egui::Rect,
    ) -> Option<egui::Rect> {
        fn visit(shape: &egui::Shape, preview_rect: egui::Rect) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Rect(r)
                    if (27.5..=28.5).contains(&r.rect.width())
                        && (27.5..=28.5).contains(&r.rect.height())
                        && r.rect.top() > preview_rect.bottom()
                        && r.rect.right() <= preview_rect.right() + 1.5
                        && r.rect.left() > preview_rect.center().x =>
                {
                    Some(r.rect)
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, preview_rect)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| visit(&cs.shape, preview_rect))
    }

    fn assert_infinite_sidebar_opens_preset_modal(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time_s: &mut f64,
    ) {
        let _ = run_editor_frame(ctx, app, base_input(), time_s);
        let shapes_off = run_editor_frame(ctx, app, base_input(), time_s);

        let light_tokens = Tokens::light();
        let preview_r = find_large_theme_preview_rect(&shapes_off, light_tokens.canvas_bg)
            .expect("enlarged active theme preview should render directly in Appearance");
        let corner_btn_r = find_corner_chevron_button_rect(&shapes_off, preview_r)
            .expect("icon-only chevron button should sit in the right corner below the preview");
        let auto_adapt_r =
            find_text_rect_in_shapes(&shapes_off, "Auto-adapt canvas colors to theme")
                .expect("Auto-adapt switch should render on Appearance tab");

        assert!(preview_r.bottom() < auto_adapt_r.top());
        assert!(
            corner_btn_r.top() > preview_r.bottom() && corner_btn_r.bottom() < auto_adapt_r.top()
        );
        assert!(
            (corner_btn_r.right() - preview_r.right()).abs() <= 1.5,
            "corner button {corner_btn_r:?} should align flush with preview right edge {}",
            preview_r.right()
        );
        assert!(find_exact_text_rect_in_shapes(&shapes_off, "Change").is_none());
        assert!(find_text_rect_in_shapes(&shapes_off, "Theme Presets").is_none());
        assert!(find_exact_text_rect_in_shapes(&shapes_off, "Infinite").is_none());
        assert!(find_text_rect_in_shapes(&shapes_off, "Built-in · Light studio").is_some());

        // Hovering the card must never shift the preview or controls below it.
        let mut shapes_hov = Vec::new();
        for _ in 0..12 {
            let mut hov_in = base_input();
            hov_in
                .events
                .push(egui::Event::PointerMoved(preview_r.center()));
            shapes_hov = run_editor_frame(ctx, app, hov_in, time_s);
        }
        let auto_adapt_hov_r =
            find_text_rect_in_shapes(&shapes_hov, "Auto-adapt canvas colors to theme")
                .expect("Auto-adapt switch while hovering preview card");
        let corner_btn_hov_r = find_corner_chevron_button_rect(&shapes_hov, preview_r)
            .expect("corner button must not move on hover");
        assert!(
            (auto_adapt_hov_r.top() - auto_adapt_r.top()).abs() <= 0.01,
            "hovering active theme preview shifted Auto-adapt from {} to {}",
            auto_adapt_r.top(),
            auto_adapt_hov_r.top()
        );
        assert!(
            (corner_btn_hov_r.center().y - corner_btn_r.center().y).abs() <= 0.01,
            "hovering active theme preview shifted corner button from {:?} to {:?}",
            corner_btn_r,
            corner_btn_hov_r
        );

        // Clicking the enlarged active theme preview opens the centered Themes modal.
        let _ = click_at(ctx, app, preview_r.center(), time_s);
        let shapes_picker = settle_frames(ctx, app, base_input, time_s, 14);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::ThemePicker)
        );
        assert!(find_exact_text_rect_in_shapes(&shapes_picker, "Themes").is_some());
        assert!(find_text_rect_in_shapes(&shapes_picker, "System Themes").is_some());
        assert!(find_text_rect_in_shapes(&shapes_picker, "New Theme").is_some());
        assert!(find_text_rect_in_shapes(&shapes_picker, "Done").is_some());
        assert_eq!(
            app.view.infinite_presets_tab,
            crate::InfinitePresetTab::Starter
        );
        assert!(app.session.prefs.infinite_theme_presets.is_empty());

        let shapes_after = assert_curated_starter_list_renders(ctx, app, &shapes_picker, time_s);
        let my_presets_tab_r = find_text_rect_in_shapes(&shapes_after, "My Presets")
            .expect("My Presets switch tab inside Themes modal");

        // Switching to My Presets starts empty with guidance and a Create Custom Theme action.
        let _ = click_at(ctx, app, my_presets_tab_r.center(), time_s);
        let shapes_my_empty = settle_frames(ctx, app, base_input, time_s, 10);
        assert_eq!(
            app.view.infinite_presets_tab,
            crate::InfinitePresetTab::Custom
        );
        assert!(find_text_rect_in_shapes(&shapes_my_empty, "No custom themes yet").is_some());

        let new_theme_r = find_exact_text_rect_in_shapes(&shapes_my_empty, "New Theme")
            .expect("New Theme button in Themes modal footer");

        // Clicking New Theme opens the centered InfinitePresetEditor modal.
        let _ = click_at(ctx, app, new_theme_r.center(), time_s);
        let shapes_modal = settle_frames(ctx, app, base_input, time_s, 18);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::InfinitePresetEditor)
        );
        assert!(app.view.infinite_preset_editor.return_to_theme_picker);
        assert_preset_editor_tabs_present(&shapes_modal);
    }

    fn assert_preset_editor_tabs_present(shapes_modal: &[egui::epaint::ClippedShape]) {
        for label in [
            "New Theme Preset",
            "UI Color",
            "Toolbar",
            "Background",
            "Icon Color",
            "Buttons",
            "Canvas",
            "Auto-contrast",
        ] {
            assert!(
                find_text_rect_in_shapes(shapes_modal, label).is_some(),
                "expected `{label}` inside InfinitePresetEditor"
            );
        }
        assert!(find_text_rect_in_shapes(shapes_modal, "Surface tint").is_none());
    }

    fn select_toolbar_tab_and_swatch(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        shapes_before: &[egui::epaint::ClippedShape],
        ui_auto_contrast_y: f32,
        time_s: &mut f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let tb_tab_r = find_all_text_rects_in_shapes(shapes_before, "Toolbar")
            .into_iter()
            .find(|r| r.center().x < 900.0)
            .expect("Toolbar tab in centered modal");
        let shapes_tb_tab = click_at(ctx, app, tb_tab_r.center(), time_s);
        assert_eq!(
            app.view.infinite_preset_editor.active_tab,
            crate::infinite_preset_modal::PresetEditorTab::Toolbar
        );
        assert!(find_text_rect_in_shapes(&shapes_tb_tab, "Hex").is_some());
        let tb_auto_contrast_y = find_exact_text_rect_in_shapes(&shapes_tb_tab, "Auto-contrast")
            .expect("Auto-contrast on Toolbar tab")
            .center()
            .y;
        assert!(
            (tb_auto_contrast_y - ui_auto_contrast_y).abs() <= 0.5,
            "switching UI Color -> Toolbar moved Auto-contrast from {ui_auto_contrast_y} to {tb_auto_contrast_y}"
        );
        let navy_tb = egui::Color32::from_rgb(0x0F, 0x17, 0x2A);
        let navy_swatch_r = find_modal_swatch_rect(&shapes_tb_tab, navy_tb)
            .expect("Midnight toolbar starter swatch");
        let shapes_tb_picked = click_at(ctx, app, navy_swatch_r.center(), time_s);
        assert!(app.view.infinite_preset_editor.toolbar_color_custom);
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .toolbar_color
                .map(papercraft_color::Color::to_hex),
            Some("#0F172A".to_string())
        );
        assert_eq!(Tokens::for_prefs(&app.session.prefs).header_bg, navy_tb);
        assert_ne!(Tokens::for_prefs(&app.session.prefs).tab_strip_bg, navy_tb);
        shapes_tb_picked
    }

    fn assert_modal_saves_custom_canvas_preset(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time_s: &mut f64,
        forest_backdrop: egui::Color32,
    ) -> Vec<egui::epaint::ClippedShape> {
        // Type preset name, toggle Base mode to Light, switch to Icon Color tab (direct picker, no Auto toggle),
        // customize the Canvas backdrop color, turn Auto-contrast off, and click Save Preset.
        let mut type_input = base_input();
        type_input
            .events
            .push(egui::Event::Text("Ocean Daylight".to_string()));
        let _ = run_editor_frame(ctx, app, type_input, time_s);
        let shapes_typed = run_editor_frame(ctx, app, base_input(), time_s);

        let modal_lights = find_all_text_rects_in_shapes(&shapes_typed, "Light");
        let modal_light = modal_lights
            .iter()
            .find(|r| r.center().x < 900.0)
            .expect("Light base mode button inside centered modal");
        let shapes_light_mode = click_at(ctx, app, modal_light.center(), time_s);
        assert_eq!(app.session.prefs.theme, UiTheme::Light);
        let ui_auto_contrast_y =
            find_exact_text_rect_in_shapes(&shapes_light_mode, "Auto-contrast")
                .expect("Auto-contrast on UI Color tab")
                .center()
                .y;

        let shapes_tb_picked =
            select_toolbar_tab_and_swatch(ctx, app, &shapes_light_mode, ui_auto_contrast_y, time_s);

        let bg_tab_r = find_text_rect_in_shapes(&shapes_tb_picked, "Background")
            .expect("Background tab in centered modal");
        let shapes_bg_tab = click_at(ctx, app, bg_tab_r.center(), time_s);
        assert!(find_text_rect_in_shapes(&shapes_bg_tab, "Hex").is_some());
        let bg_auto_contrast_y = find_exact_text_rect_in_shapes(&shapes_bg_tab, "Auto-contrast")
            .expect("Auto-contrast on Background tab")
            .center()
            .y;
        assert!(
            (bg_auto_contrast_y - ui_auto_contrast_y).abs() <= 0.5,
            "switching UI Color -> Background moved Auto-contrast from {ui_auto_contrast_y} to {bg_auto_contrast_y}"
        );
        let warm_cream = egui::Color32::from_rgb(0xFA, 0xF5, 0xEC);
        let cream_swatch_r = find_modal_swatch_rect(&shapes_bg_tab, warm_cream)
            .expect("Warm Cream background starter swatch");
        let shapes_bg_picked = click_at(ctx, app, cream_swatch_r.center(), time_s);
        assert!(app.view.infinite_preset_editor.background_color_custom);
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .background_color
                .map(papercraft_color::Color::to_hex),
            Some("#FAF5EC".to_string())
        );
        assert_eq!(Tokens::for_prefs(&app.session.prefs).panel_bg, warm_cream);

        let icon_tab_r = find_text_rect_in_shapes(&shapes_bg_picked, "Icon Color")
            .expect("Icon Color tab in centered modal");
        let shapes_icon_tab = click_at(ctx, app, icon_tab_r.center(), time_s);
        assert!(find_text_rect_in_shapes(&shapes_icon_tab, "Hex").is_some());
        assert!(find_exact_text_rect_in_shapes(&shapes_icon_tab, "Custom").is_none());
        let icon_auto_contrast_y =
            find_exact_text_rect_in_shapes(&shapes_icon_tab, "Auto-contrast")
                .expect("Auto-contrast on Icon Color tab")
                .center()
                .y;
        assert!(
            (icon_auto_contrast_y - ui_auto_contrast_y).abs() <= 0.5,
            "switching UI Color -> Icon Color moved Auto-contrast from {ui_auto_contrast_y} to {icon_auto_contrast_y}"
        );

        let buttons_tab_r = find_text_rect_in_shapes(&shapes_icon_tab, "Buttons")
            .expect("Buttons tab in centered modal");
        let shapes_buttons_tab = click_at(ctx, app, buttons_tab_r.center(), time_s);
        assert!(find_text_rect_in_shapes(&shapes_buttons_tab, "Hex").is_some());
        let buttons_auto_contrast_y =
            find_exact_text_rect_in_shapes(&shapes_buttons_tab, "Auto-contrast")
                .expect("Auto-contrast on Buttons tab")
                .center()
                .y;
        assert!(
            (buttons_auto_contrast_y - ui_auto_contrast_y).abs() <= 0.5,
            "switching UI Color -> Buttons moved Auto-contrast from {ui_auto_contrast_y} to {buttons_auto_contrast_y}"
        );
        let crimson_btn = egui::Color32::from_rgb(0xCD, 0x09, 0x09);
        let crimson_swatch_r = find_modal_swatch_rect(&shapes_buttons_tab, crimson_btn)
            .expect("Crimson Red button starter swatch");
        let shapes_buttons_picked = click_at(ctx, app, crimson_swatch_r.center(), time_s);
        assert!(app.view.infinite_preset_editor.button_color_custom);
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .button_color
                .map(papercraft_color::Color::to_hex),
            Some("#CD0909".to_string())
        );
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).primary_btn_bg,
            crimson_btn
        );

        let canvas_tab_r = find_text_rect_in_shapes(&shapes_buttons_picked, "Canvas")
            .expect("Canvas tab in centered modal");
        let shapes_canvas_tab = click_at(ctx, app, canvas_tab_r.center(), time_s);
        assert!(find_text_rect_in_shapes(&shapes_canvas_tab, "Hex").is_some());
        let canvas_auto_contrast_y =
            find_exact_text_rect_in_shapes(&shapes_canvas_tab, "Auto-contrast")
                .expect("Auto-contrast on Canvas tab")
                .center()
                .y;
        assert!(
            (canvas_auto_contrast_y - ui_auto_contrast_y).abs() <= 0.5,
            "switching UI Color -> Canvas moved Auto-contrast from {ui_auto_contrast_y} to {canvas_auto_contrast_y}"
        );
        let forest_swatch_r = find_modal_swatch_rect(&shapes_canvas_tab, forest_backdrop)
            .expect("Deep Forest canvas starter swatch");
        let shapes_canvas_picked = click_at(ctx, app, forest_swatch_r.center(), time_s);
        assert!(app.view.infinite_preset_editor.canvas_color_custom);
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#14221C".to_string())
        );
        for removed in [
            "Match UI",
            "Custom backdrop color active",
            "Matching UI theme automatically",
        ] {
            assert!(
                find_text_rect_in_shapes(&shapes_canvas_picked, removed).is_none(),
                "removed Canvas status/action '{removed}' must not render"
            );
        }
        let shapes_canvas_final = shapes_canvas_picked;
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).canvas_bg,
            forest_backdrop
        );

        let ac_r = find_text_rect_in_shapes(&shapes_canvas_final, "Auto-contrast")
            .expect("Auto-contrast checkbox in centered modal");
        let shapes_ac = click_at(ctx, app, ac_r.center(), time_s);
        assert!(!app.session.prefs.infinite_theme.auto_contrast);

        let save_r = find_text_rect_in_shapes(&shapes_ac, "Save Preset")
            .expect("Save Preset CTA in modal footer");
        let _ = click_at(ctx, app, save_r.center(), time_s);
        settle_frames(ctx, app, base_input, time_s, 18)
    }

    fn assert_saved_preset_preserves_ink(
        app: &PaperCraftApp,
        shapes_saved: &[egui::epaint::ClippedShape],
        forest_backdrop: egui::Color32,
        stroke_id: papercraft_doc::StrokeId,
        green: Color,
    ) {
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::ThemePicker)
        );
        assert_eq!(
            app.view.infinite_presets_tab,
            crate::InfinitePresetTab::Custom
        );
        assert_eq!(app.session.prefs.infinite_theme_presets.len(), 1);
        let saved = app.session.prefs.infinite_theme_presets.last().unwrap();
        assert_eq!(saved.name, "Ocean Daylight");
        assert_eq!(saved.base_theme, UiTheme::Light);
        assert!(!saved.auto_contrast);
        assert_eq!(
            saved.toolbar_color.map(papercraft_color::Color::to_hex),
            Some("#0F172A".to_string())
        );
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).header_bg,
            egui::Color32::from_rgb(0x0F, 0x17, 0x2A)
        );
        assert_eq!(
            saved.background_color.map(papercraft_color::Color::to_hex),
            Some("#FAF5EC".to_string())
        );
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).panel_bg,
            egui::Color32::from_rgb(0xFA, 0xF5, 0xEC)
        );
        assert!(saved.icon_color.is_some());
        assert_eq!(
            saved.button_color.map(papercraft_color::Color::to_hex),
            Some("#CD0909".to_string())
        );
        assert_eq!(
            saved.canvas_color.map(papercraft_color::Color::to_hex),
            Some("#14221C".to_string())
        );
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).primary_btn_bg,
            egui::Color32::from_rgb(0xCD, 0x09, 0x09)
        );
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).canvas_bg,
            forest_backdrop
        );
        assert!(find_text_rect_in_shapes(shapes_saved, "Ocean Daylight").is_some());

        // Document ink and paper remain 100% untouched.
        let stroke_col = sample_opaque_stroke_color(app, stroke_id);
        assert!(
            (stroke_col.r - green.r).abs() < 0.02
                && (stroke_col.g - green.g).abs() < 0.02
                && (stroke_col.b - green.b).abs() < 0.02
        );
        assert_eq!(
            app.session
                .doc
                .paper_color
                .resolved_colors(
                    app.session.prefs.theme,
                    app.session.prefs.auto_contrast_with_theme
                )
                .background,
            app.session.doc.paper_color.background_color()
        );
    }

    fn assert_preset_switch_and_cancel_rollback(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        shapes_saved: &[egui::epaint::ClippedShape],
        time_s: &mut f64,
        forest_backdrop: egui::Color32,
    ) {
        // Switch back to System Themes and select "Dracula" (already scrolled into view) or "Orange Dark".
        let starter_tab_r = find_text_rect_in_shapes(shapes_saved, "System Themes")
            .expect("System Themes tab button");
        let shapes_starter_tab = click_at(ctx, app, starter_tab_r.center(), time_s);
        let shapes_scrolled_starter =
            if find_text_rect_in_shapes(&shapes_starter_tab, "Dracula").is_some() {
                shapes_starter_tab
            } else {
                let anchor_r = find_text_rect_in_shapes(&shapes_starter_tab, "Orange Dark")
                    .or_else(|| find_text_rect_in_shapes(&shapes_starter_tab, "Asuka"))
                    .expect("Visible starter preset row before scroll");
                let mut wheel = base_input();
                wheel
                    .events
                    .push(egui::Event::PointerMoved(anchor_r.center()));
                wheel.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -240.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = run_editor_frame(ctx, app, wheel, time_s);
                run_editor_frame(ctx, app, base_input(), time_s)
            };
        let dracula_row_r = find_text_rect_in_shapes(&shapes_scrolled_starter, "Dracula")
            .expect("Dracula fixed starter preset row");
        let shapes_switched = click_at(ctx, app, dracula_row_r.center(), time_s);
        assert_eq!(app.session.prefs.theme, UiTheme::Dark);
        assert!(app.session.prefs.infinite_theme.auto_contrast);
        assert!((app.session.prefs.infinite_theme.tint_intensity - 100.0).abs() < 1e-6);
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .toolbar_color
                .map(papercraft_color::Color::to_hex),
            Some("#272B32".to_string())
        );
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .background_color
                .map(papercraft_color::Color::to_hex),
            Some("#202329".to_string())
        );
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .icon_color
                .map(papercraft_color::Color::to_hex),
            Some("#FF79C6".to_string())
        );
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#282A36".to_string())
        );

        // Open New Theme modal from Dracula (which uses a neutral explicit toolbar_color),
        // verify picking a UI Color updates the toolbar too, test Toolbar/Background/Canvas overrides,
        // and verify Cancel rolls everything cleanly back to Dracula and returns to Themes modal.
        let new_btn2 = find_exact_text_rect_in_shapes(&shapes_switched, "New Theme").unwrap();
        let _ = click_at(ctx, app, new_btn2.center(), time_s);
        let shapes_modal2 = settle_frames(ctx, app, base_input, time_s, 18);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::InfinitePresetEditor)
        );
        let cobalt_ui = egui::Color32::from_rgb(0x25, 0x63, 0xEB);
        let cobalt_ui_swatch_r = find_modal_swatch_rect(&shapes_modal2, cobalt_ui)
            .expect("Cobalt Blue UI starter swatch");
        let shapes_ui_picked = click_at(ctx, app, cobalt_ui_swatch_r.center(), time_s);
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).header_bg,
            cobalt_ui,
            "changing UI Color in a new preset from Dracula must update the toolbar too"
        );
        assert_ne!(
            Tokens::for_prefs(&app.session.prefs).tab_strip_bg,
            cobalt_ui
        );
        let modal_lights2 = find_all_text_rects_in_shapes(&shapes_ui_picked, "Light");
        let modal_light2 = modal_lights2
            .iter()
            .find(|r| r.center().x < 900.0)
            .expect("Light base mode button inside centered modal");
        let shapes_preview_light = click_at(ctx, app, modal_light2.center(), time_s);
        assert_eq!(app.session.prefs.theme, UiTheme::Light);

        let canvas_tab_r2 = find_text_rect_in_shapes(&shapes_preview_light, "Canvas")
            .expect("Canvas tab inside second modal open");
        let shapes_canvas_tab2 = click_at(ctx, app, canvas_tab_r2.center(), time_s);
        let forest_swatch_r3 = find_modal_swatch_rect(&shapes_canvas_tab2, forest_backdrop)
            .expect("Deep Forest canvas swatch on second modal open");
        let shapes_preview_canvas = click_at(ctx, app, forest_swatch_r3.center(), time_s);
        assert!(app.session.prefs.infinite_theme.canvas_color.is_some());

        let bg_tab_r2 = find_text_rect_in_shapes(&shapes_preview_canvas, "Background")
            .expect("Background tab inside second modal open");
        let shapes_bg_tab2 = click_at(ctx, app, bg_tab_r2.center(), time_s);
        let warm_cream2 = egui::Color32::from_rgb(0xFA, 0xF5, 0xEC);
        let cream_swatch_r2 = find_modal_swatch_rect(&shapes_bg_tab2, warm_cream2)
            .expect("Warm Cream background swatch on second modal open");
        let shapes_preview_bg = click_at(ctx, app, cream_swatch_r2.center(), time_s);
        assert!(app.session.prefs.infinite_theme.background_color.is_some());

        let tb_tab_r2 = find_all_text_rects_in_shapes(&shapes_preview_bg, "Toolbar")
            .into_iter()
            .find(|r| r.center().x < 900.0)
            .expect("Toolbar tab inside second modal open");
        let shapes_tb_tab2 = click_at(ctx, app, tb_tab_r2.center(), time_s);
        let navy_tb2 = egui::Color32::from_rgb(0x0F, 0x17, 0x2A);
        let navy_swatch_r2 = find_modal_swatch_rect(&shapes_tb_tab2, navy_tb2)
            .expect("Midnight toolbar swatch on second modal open");
        let shapes_preview_tb = click_at(ctx, app, navy_swatch_r2.center(), time_s);
        assert!(app.session.prefs.infinite_theme.toolbar_color.is_some());

        let cancel_r = find_text_rect_in_shapes(&shapes_preview_tb, "Cancel")
            .expect("Cancel button in modal footer");
        let _ = click_at(ctx, app, cancel_r.center(), time_s);
        let shapes_canceled = settle_frames(ctx, app, base_input, time_s, 18);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::ThemePicker)
        );
        assert_eq!(app.session.prefs.theme, UiTheme::Dark);
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .toolbar_color
                .map(papercraft_color::Color::to_hex),
            Some("#272B32".to_string())
        );
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .background_color
                .map(papercraft_color::Color::to_hex),
            Some("#202329".to_string())
        );
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#282A36".to_string())
        );
        assert_eq!(app.session.prefs.infinite_theme_presets.len(), 1);
        assert_closing_picker_shows_active_dracula(ctx, app, &shapes_canceled, time_s);
    }

    fn assert_closing_picker_shows_active_dracula(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        shapes_canceled: &[egui::epaint::ClippedShape],
        time_s: &mut f64,
    ) {
        // Switch to My Presets and verify custom preset stays available, then close via Done.
        let my_tab_r2 =
            find_text_rect_in_shapes(shapes_canceled, "My Presets").expect("My Presets tab button");
        let _ = click_at(ctx, app, my_tab_r2.center(), time_s);
        let shapes_my_list = settle_frames(ctx, app, base_input, time_s, 10);
        assert!(find_text_rect_in_shapes(&shapes_my_list, "Ocean Daylight").is_some());
        let done_r = find_exact_text_rect_in_shapes(&shapes_my_list, "Done")
            .expect("Done button in Themes modal footer");
        let _ = click_at(ctx, app, done_r.center(), time_s);
        let shapes_closed = settle_frames(ctx, app, base_input, time_s, 14);
        assert_eq!(app.view.active_modal, None);

        // Appearance card now directly shows the active Dracula preview and switches below.
        assert!(find_text_rect_in_shapes(&shapes_closed, "Dracula").is_some());
        assert!(
            find_text_rect_in_shapes(&shapes_closed, "Auto-adapt canvas colors to theme").is_some()
        );
        assert!(find_text_rect_in_shapes(&shapes_closed, "Sync theme across devices").is_some());
    }

    #[test]
    fn infinite_sidebar_stays_clean_and_centered_modal_creates_and_switches_presets() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;

        let green_hex = "#1D7A46";
        let green = Color::from_hex(green_hex).unwrap();
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        app.session
            .execute(
                "pen.setSettings",
                &json!({ "kind": "FountainPen", "color_hex": green_hex }),
            )
            .unwrap();
        let draw_res = app
            .session
            .execute(
                "stroke.draw",
                &json!({
                    "kind": "FountainPen",
                    "points": [
                        { "x": 120.0, "y": 140.0, "pressure": 1.0, "time_ms": 0.0 },
                        { "x": 200.0, "y": 150.0, "pressure": 1.0, "time_ms": 16.0 },
                        { "x": 280.0, "y": 160.0, "pressure": 1.0, "time_ms": 32.0 }
                    ]
                }),
            )
            .unwrap();
        let stroke_id = papercraft_doc::StrokeId(draw_res["strokeId"].as_u64().unwrap());

        let mut time_s = 1.0_f64;
        let forest_backdrop = egui::Color32::from_rgb(0x14, 0x22, 0x1C);
        assert_infinite_sidebar_opens_preset_modal(&ctx, &mut app, &mut time_s);
        let shapes_saved =
            assert_modal_saves_custom_canvas_preset(&ctx, &mut app, &mut time_s, forest_backdrop);
        assert_saved_preset_preserves_ink(&app, &shapes_saved, forest_backdrop, stroke_id, green);
        assert_preset_switch_and_cancel_rollback(
            &ctx,
            &mut app,
            &shapes_saved,
            &mut time_s,
            forest_backdrop,
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use papercraft_color::Color;

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> String {
        let mut out = String::new();
        fn visit(shape: &egui::Shape, buf: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    buf.push_str(text.galley.text());
                    buf.push('\n');
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, buf);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, &mut out);
        }
        out
    }

    fn render_inspector_tab(app: &mut PaperCraftApp, tab: SettingsTab) -> (Rect, String) {
        app.view.screen = crate::AppScreen::Editor;
        app.view.inspector_open = true;
        app.view.settings_tab = tab;
        let ctx = egui::Context::default();
        let mut last_texts = String::new();
        let mut panel_rect = Rect::NOTHING;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 960.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                panel_rect = show_inner(app, ui);
            });
            let has_shapes = !out.shapes.is_empty();
            last_texts = collect_text_shapes(&out.shapes);
            out.drop_without_applying_deltas();
            assert!(has_shapes);
            assert!(
                (panel_rect.width() - DEFAULT_INSPECTOR_WIDTH).abs() <= 0.5
                    && panel_rect.right() <= 1280.5,
                "tab {tab:?} inspector rect {panel_rect:?} overflowed or differed from default {DEFAULT_INSPECTOR_WIDTH}",
            );
        }
        assert!(last_texts.lines().any(|line| line == "Pen"));
        assert!(last_texts.lines().any(|line| line == "Appearance"));
        assert!(last_texts.lines().any(|line| line == "System"));
        assert!(!last_texts.lines().any(|line| line == "Telemetry"));
        assert!(!last_texts.lines().any(|line| line == "Page"));
        assert!(!last_texts.contains("Input stabilization"));
        assert!(!last_texts.contains("Smoothing strength"));
        assert!(!last_texts.contains("Smoothing style"));
        (panel_rect, last_texts)
    }

    #[test]
    fn system_tab_renders_system_info_and_updates_without_shortcuts_or_telemetry() {
        let mut app = PaperCraftApp::default();
        let (_, sys_texts) = render_inspector_tab(&mut app, SettingsTab::System);
        assert!(sys_texts.contains("System Info"));
        assert!(sys_texts.contains("Version"));
        assert!(sys_texts.contains("Channel"));
        assert!(sys_texts.contains(&crate::display_version_label()));
        assert!(sys_texts.contains(env!("CARGO_PKG_VERSION")));
        assert!(sys_texts.contains("Platform"));
        assert!(sys_texts.contains("Renderer"));
        assert!(sys_texts.contains("Workspace"));
        assert!(sys_texts.contains("Notebooks"));
        assert!(sys_texts.contains("Storage"));
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        {
            assert!(sys_texts.contains("App Updates"));
            assert!(sys_texts.contains("Check for updates automatically on startup"));
        }
        assert!(!sys_texts.contains("Keyboard & Canvas Shortcuts"));
        assert!(!sys_texts.contains("Live Stylus Telemetry"));
        assert!(!sys_texts.contains("Hardware Stylus Active"));
        assert!(!sys_texts.contains("Auto-adapt canvas colors to theme"));
        assert!(!sys_texts.contains("Paper Ruling"));
    }

    #[test]
    fn system_tab_renders_web_storage_status_persistence_and_usage() {
        let mut app = PaperCraftApp {
            web_storage_status: Some(crate::WebStorageStatus {
                backend: crate::WebStorageBackend::IndexedDb,
                persisted: Some(false),
                usage_bytes: Some(12 * 1024 * 1024),
                quota_bytes: Some(4 * 1024 * 1024 * 1024),
                in_flight: false,
                has_unsaved_error: false,
                quota_exceeded: false,
                last_error: None,
                other_tab_active: false,
                cross_tab_syncing: false,
                cross_tab_error: None,
                ..crate::WebStorageStatus::default()
            }),
            ..PaperCraftApp::default()
        };
        let (_, sys_texts) = render_inspector_tab(&mut app, SettingsTab::System);
        assert!(sys_texts.contains("IndexedDB (Best-effort)"));
        assert!(sys_texts.contains("Storage Used"));
        assert!(sys_texts.contains("12.0 MB / 4.0 GB"));
        assert!(sys_texts.contains(
            "The 4.0 GB limit is the maximum space your browser allows for local notebooks when running locally in the browser."
        ));

        app.web_storage_status = Some(crate::WebStorageStatus {
            backend: crate::WebStorageBackend::IndexedDb,
            persisted: Some(true),
            usage_bytes: Some(250 * 1024),
            quota_bytes: Some(2 * 1024 * 1024 * 1024),
            in_flight: false,
            has_unsaved_error: true,
            quota_exceeded: true,
            last_error: Some("QuotaExceededError".to_string()),
            other_tab_active: true,
            cross_tab_syncing: false,
            cross_tab_error: None,
            ..crate::WebStorageStatus::default()
        });
        let (_, persisted_texts) = render_inspector_tab(&mut app, SettingsTab::System);
        assert!(persisted_texts.contains("IndexedDB (Persistent)"));
        assert!(persisted_texts.contains("250.0 KB / 2.0 GB"));
        assert!(persisted_texts.contains(
            "The 2.0 GB limit is the maximum space your browser allows for local notebooks when running locally in the browser."
        ));
        assert!(persisted_texts.contains("Storage error: QuotaExceededError"));
    }

    #[test]
    fn web_storage_quota_explanation_and_tooltip_describe_browser_limit() {
        let idb = crate::WebStorageStatus {
            backend: crate::WebStorageBackend::IndexedDb,
            persisted: Some(false),
            usage_bytes: Some(30 * 1024 * 1024),
            quota_bytes: Some(10 * 1024 * 1024 * 1024),
            in_flight: false,
            has_unsaved_error: false,
            quota_exceeded: false,
            last_error: None,
            other_tab_active: false,
            cross_tab_syncing: false,
            cross_tab_error: None,
            ..crate::WebStorageStatus::default()
        };
        let (usage, tip) = web_storage_usage_row(&idb).expect("usage row");
        assert!(usage.contains("10.0 GB"));
        let tip = tip.expect("usage tooltip");
        assert!(tip.contains("estimated free space remaining."));
        assert!(tip.contains("The 10.0 GB limit is the maximum space your browser allows"));

        let fallback = crate::WebStorageStatus {
            backend: crate::WebStorageBackend::LocalStorageFallback,
            quota_bytes: None,
            ..idb.clone()
        };
        assert!(
            web_storage_quota_explanation(&fallback)
                .expect("fallback explanation")
                .contains("~5 MB")
        );

        let memory = crate::WebStorageStatus {
            backend: crate::WebStorageBackend::MemoryOnly,
            usage_bytes: None,
            quota_bytes: None,
            ..idb
        };
        assert!(web_storage_quota_explanation(&memory).is_none());
    }

    #[test]
    fn appearance_tab_renders_theme_switch_and_auto_contrast_without_app_updates() {
        let mut app = PaperCraftApp::default();
        let (_, app_texts) = render_inspector_tab(&mut app, SettingsTab::Appearance);
        assert!(app_texts.contains("Appearance"));
        assert!(app_texts.contains("Light"));
        assert!(app_texts.contains("Built-in · Light studio"));
        assert!(!app_texts.contains("Change"));
        assert!(app_texts.contains("How Infinite works"));
        assert!(!app_texts.contains("Theme Presets"));
        assert!(!app_texts.contains("Hue"));
        assert!(!app_texts.contains("Saturation"));
        assert!(app_texts.contains("Auto-adapt canvas colors to theme"));
        assert!(app_texts.contains("App Scale"));
        assert!(app_texts.contains("100%"));
        assert!(app_texts.contains("80%"));
        assert!(app_texts.contains("125%"));
        assert!(app_texts.contains("150%"));
        assert!(app_texts.contains("175%"));
        assert!(!app_texts.contains("App Updates"));
        assert!(!app_texts.contains("System Info"));
        assert!(!app_texts.contains("Live Stylus Telemetry"));
        assert!(!app_texts.contains("Keyboard & Canvas Shortcuts"));
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    #[test]
    fn app_updates_switch_persists_auto_check_preference() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::System;
        assert!(app.session.prefs.auto_check_updates);

        let mut time_s = 1.0_f64;
        let _ = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        let shapes = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        let check_rect = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes,
            "Check for updates automatically on startup",
        )
        .expect("Auto-check updates switch should render");
        let _ = auto_contrast_ui_tests::click_at(&ctx, &mut app, check_rect.center(), &mut time_s);
        assert!(!app.session.prefs.auto_check_updates);
    }

    fn find_text_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Pos2> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == needle => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    #[test]
    fn settings_header_has_pen_appearance_and_system_tabs_on_single_row() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.inspector_open = true;
        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 960.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let pen_pos = find_text_center(&shapes, "Pen").unwrap();
        let app_pos = find_text_center(&shapes, "Appearance").unwrap();
        let sys_pos = find_text_center(&shapes, "System").unwrap();
        assert!((pen_pos.y - app_pos.y).abs() <= 1.0);
        assert!((pen_pos.y - sys_pos.y).abs() <= 1.0);
        assert!(pen_pos.x < app_pos.x && app_pos.x < sys_pos.x);
        assert!(find_text_center(&shapes, "Telemetry").is_none());
        assert!(find_text_center(&shapes, "Reset Tool").is_none());
        assert!(find_text_center(&shapes, "Page").is_none());
    }

    #[test]
    fn app_scale_presets_and_reset_update_session_scale() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        let ctx = egui::Context::default();

        let render_step =
            |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64, events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 1300.0),
                    )),
                    time: Some(t),
                    events,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(app, ui);
                });
                let shapes = out.shapes.clone();
                out.drop_without_applying_deltas();
                shapes
            };

        let mut shapes = Vec::new();
        for f in 0..4 {
            shapes = render_step(&ctx, &mut app, f as f64 * 0.03, Vec::new());
        }
        let preset_125 = find_text_center(&shapes, "125%").expect("125% preset button");

        for (pressed, t) in [(true, 0.20), (false, 0.24)] {
            let _ = render_step(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(preset_125),
                    egui::Event::PointerButton {
                        pos: preset_125,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!((app.session.prefs.ui_scale - 1.25).abs() < 1e-4);
        shapes = render_step(&ctx, &mut app, 0.28, Vec::new());
        assert!(find_text_center(&shapes, "Current scale").is_none());
        assert!(find_text_center(&shapes, "Reset").is_none());
        let preset_100 = find_text_center(&shapes, "100%").expect("100% preset button");

        for (pressed, t) in [(true, 0.35), (false, 0.39)] {
            let _ = render_step(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(preset_100),
                    egui::Event::PointerButton {
                        pos: preset_100,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!((app.session.prefs.ui_scale - 1.0).abs() < 1e-4);
    }

    #[test]
    fn stylus_shortcuts_card_visibility_hot_unplug_dropdown_and_reset() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let ctx = egui::Context::default();
        let connected = Arc::new(AtomicBool::new(false));
        let connected_hook = Arc::clone(&connected);

        let hooks = crate::PlatformHooks {
            connected_pen_devices: Some(Box::new(move || {
                if connected_hook.load(Ordering::Relaxed) {
                    vec![crate::stylus::ConnectedStylusInfo {
                        name: "Active Pen Digitizer".to_string(),
                        is_external: true,
                    }]
                } else {
                    Vec::new()
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        app.view.screen = crate::AppScreen::Editor;
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;

        let render_step =
            |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64, events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 1300.0),
                    )),
                    time: Some(t),
                    events,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    if app.last_ctx.is_none() {
                        app.last_ctx = Some(ui.ctx().clone());
                    }
                    app.poll_connected_stylus_devices(t);
                    let _ = show_inner(app, ui);
                });
                let texts = collect_text_shapes(&out.shapes);
                let shapes = out.shapes.clone();
                out.drop_without_applying_deltas();
                (texts, shapes)
            };

        // 1. Disconnected: Pen tab shows Stylus detection status and hides Stylus shortcuts.
        let (texts_off, _) = render_step(&ctx, &mut app, 0.02, Vec::new());
        assert!(texts_off.contains("Stylus detection"));
        assert!(texts_off.contains("No stylus detected"));
        assert!(!texts_off.contains("Stylus shortcuts"));
        assert!(!texts_off.contains("Input stabilization"));

        // 2. Connect stylus and re-poll after interval: card appears with device name and 3 rows.
        connected.store(true, Ordering::Relaxed);
        app.stylus.telemetry.barrel_held = true;
        let (texts_on, _) = render_step(&ctx, &mut app, 2.0, Vec::new());
        assert!(texts_on.contains("Stylus shortcuts"));
        assert!(texts_on.contains("Connected · Active Pen Digitizer"));
        assert!(texts_on.contains("Side Button 1"));
        assert!(texts_on.contains("Side Button 2"));
        assert!(texts_on.contains("Eraser End"));
        assert!(texts_on.contains("Pressed"));

        // 3. Open Side Button 1 dropdown ("Eraser (Hold)") and pick "Undo".
        app.stylus.telemetry.barrel_held = false;
        let (_, shapes_idle) = render_step(&ctx, &mut app, 2.05, Vec::new());
        let combo_pos =
            find_text_center(&shapes_idle, "Eraser (Hold)").expect("Side Button 1 combo box");

        for (pressed, t) in [(true, 2.10), (false, 2.14)] {
            let _ = render_step(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(combo_pos),
                    egui::Event::PointerButton {
                        pos: combo_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let (_, shapes_popup) = render_step(&ctx, &mut app, 2.18, Vec::new());
        let undo_pos = find_text_center(&shapes_popup, "Undo").expect("Undo dropdown item");
        for (pressed, t) in [(true, 2.22), (false, 2.26)] {
            let _ = render_step(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(undo_pos),
                    egui::Event::PointerButton {
                        pos: undo_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(
            app.session.prefs.stylus_buttons.barrel_button,
            StylusButtonAction::Undo
        );

        // 4. Click Reset button inside Stylus shortcuts card -> restores default config.
        let (_, shapes_custom) = render_step(&ctx, &mut app, 2.30, Vec::new());
        let shortcuts_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_custom, "Stylus shortcuts")
                .expect("Stylus shortcuts header");
        let reset_pos = {
            fn find_after_y(shape: &egui::Shape, needle: &str, min_y: f32) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == needle => {
                        let rect = t.galley.rect.translate(t.pos.to_vec2());
                        (rect.center().y > min_y).then_some(rect.center())
                    }
                    egui::Shape::Vec(list) => {
                        list.iter().find_map(|s| find_after_y(s, needle, min_y))
                    }
                    _ => None,
                }
            }
            shapes_custom
                .iter()
                .find_map(|cs| find_after_y(&cs.shape, "Reset", shortcuts_rect.top()))
                .expect("Reset shortcuts button")
        };
        for (pressed, t) in [(true, 2.34), (false, 2.38)] {
            let _ = render_step(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(reset_pos),
                    egui::Event::PointerButton {
                        pos: reset_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(
            app.session.prefs.stylus_buttons,
            StylusButtonConfig::default()
        );

        // 5. Hot-unplugging hides Stylus shortcuts and restores detection prompt.
        connected.store(false, Ordering::Relaxed);
        let (texts_unplugged, _) = render_step(&ctx, &mut app, 4.5, Vec::new());
        assert!(!texts_unplugged.contains("Stylus shortcuts"));
        assert!(texts_unplugged.contains("No stylus detected"));
    }

    #[test]
    fn touch_and_palm_card_renders_when_disconnected_and_toggles_stylus_only_drawing() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;
        assert!(!app.is_stylus_connected());
        assert!(!app.session.prefs.stylus_only_drawing);

        let mut time_s = 1.0_f64;
        let _ = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        let shapes = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Touch & Palm Rejection")
                .is_some()
        );
        let check_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Draw with stylus only")
                .expect("Draw with stylus only switch should render on Pen tab");

        let shapes_on =
            auto_contrast_ui_tests::click_at(&ctx, &mut app, check_rect.center(), &mut time_s);
        assert!(app.session.prefs.stylus_only_drawing);

        let check_rect_on =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_on, "Draw with stylus only")
                .expect("Draw with stylus only switch should remain visible when enabled");
        let _ =
            auto_contrast_ui_tests::click_at(&ctx, &mut app, check_rect_on.center(), &mut time_s);
        assert!(!app.session.prefs.stylus_only_drawing);
    }

    #[test]
    fn scribble_to_erase_card_renders_and_toggles_in_pen_settings() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;
        assert!(app.session.prefs.scribble_to_erase_enabled);

        let mut time_s = 1.0_f64;
        let _ = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        let shapes = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Scribble to Erase")
                .is_some()
        );
        let switch_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Scribble over ink to erase")
                .expect("Scribble over ink to erase switch should render on Pen tab");

        let shapes_off =
            auto_contrast_ui_tests::click_at(&ctx, &mut app, switch_rect.center(), &mut time_s);
        assert!(!app.session.prefs.scribble_to_erase_enabled);

        let switch_rect_off = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes_off,
            "Scribble over ink to erase",
        )
        .expect("Scribble over ink to erase switch should stay visible when disabled");
        let _ =
            auto_contrast_ui_tests::click_at(&ctx, &mut app, switch_rect_off.center(), &mut time_s);
        assert!(app.session.prefs.scribble_to_erase_enabled);
    }

    #[test]
    fn pressure_sensitivity_card_renders_at_bottom_toggles_and_shows_live_telemetry() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;
        assert!(app.session.prefs.pressure_sensitivity_enabled);
        assert!(
            app.session
                .pen(papercraft_doc::PenKind::BallPen)
                .pressure_enabled
        );

        let tall_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 1600.0),
            )),
            ..Default::default()
        };
        let click_tall =
            |ctx: &egui::Context, app: &mut PaperCraftApp, pos: egui::Pos2, time_s: &mut f64| {
                let mut down = tall_input();
                down.events.push(egui::Event::PointerMoved(pos));
                down.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, down, time_s);
                let mut up = tall_input();
                up.events.push(egui::Event::PointerMoved(pos));
                up.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, up, time_s);
                auto_contrast_ui_tests::run_editor_frame(ctx, app, tall_input(), time_s)
            };

        let mut time_s = 1.0_f64;
        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let shapes =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);

        let stylus_card_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Stylus detection")
                .expect("Stylus detection card should render above Pressure card");
        let switch_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Pressure sensitivity")
                .expect("Pressure sensitivity switch should render at bottom of Pen tab");
        assert!(
            switch_rect.top() > stylus_card_rect.bottom(),
            "Pressure sensitivity card must render at the bottom below stylus settings"
        );
        // Idle state displays 0%.
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "0%").is_some(),
            "Idle pressure telemetry should render 0%"
        );

        // Live stylus pressure updates the numeric readout.
        app.stylus.feed.push(Some(crate::stylus::PenSample {
            pressure: 0.68,
            ..Default::default()
        }));
        let shapes_active =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_active, "68%").is_some(),
            "Live stylus pressure should render updated percentage readout"
        );

        // Clicking toggle disables pressure sensitivity without mutating underlying pen presets.
        let switch_rect_active = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes_active,
            "Pressure sensitivity",
        )
        .expect("Pressure sensitivity switch should stay visible with connected stylus");
        let shapes_off = click_tall(&ctx, &mut app, switch_rect_active.center(), &mut time_s);
        assert!(!app.session.prefs.pressure_sensitivity_enabled);
        assert!(
            app.session
                .pen(papercraft_doc::PenKind::BallPen)
                .pressure_enabled
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_off, "0%").is_some(),
            "Muted idle readout should render cleanly when pressure sensitivity is off"
        );

        // Clicking again re-enables pressure sensitivity.
        let switch_rect_off =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_off, "Pressure sensitivity")
                .expect("Pressure sensitivity switch should stay visible when off");
        let _ = click_tall(&ctx, &mut app, switch_rect_off.center(), &mut time_s);
        assert!(app.session.prefs.pressure_sensitivity_enabled);
    }

    #[test]
    fn canvas_pointer_card_renders_under_scribble_to_erase_and_updates_prefs() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;
        assert_eq!(
            app.session.prefs.pen_pointer_style,
            PenPointerStyle::NibRing
        );
        assert!(!app.session.prefs.hide_pointer_while_writing);

        let tall_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 1300.0),
            )),
            ..Default::default()
        };
        let click_tall =
            |ctx: &egui::Context, app: &mut PaperCraftApp, pos: egui::Pos2, time_s: &mut f64| {
                let mut down = tall_input();
                down.events.push(egui::Event::PointerMoved(pos));
                down.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, down, time_s);
                let mut up = tall_input();
                up.events.push(egui::Event::PointerMoved(pos));
                up.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, up, time_s);
                auto_contrast_ui_tests::run_editor_frame(ctx, app, tall_input(), time_s)
            };

        let mut time_s = 1.0_f64;
        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let shapes =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);

        let scribble_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Scribble to Erase")
                .expect("Scribble to Erase card should render");
        let pointer_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Canvas Pointer")
                .expect("Canvas Pointer card should render");
        let stylus_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Stylus detection")
                .expect("Stylus detection card should render");
        assert!(scribble_rect.bottom() < pointer_rect.top());
        assert!(pointer_rect.bottom() < stylus_rect.top());

        for label in ["Nib Ring", "Hollow Ring", "Dot", "Crosshair", "None"] {
            assert!(
                auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes, label).is_some(),
                "expected pointer style option `{label}` to render"
            );
        }
        let dot_rect = auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes, "Dot")
            .expect("Dot option");
        let shapes_dot = click_tall(&ctx, &mut app, dot_rect.center(), &mut time_s);
        assert_eq!(app.session.prefs.pen_pointer_style, PenPointerStyle::Dot);

        let hide_rect = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes_dot,
            "Hide pointer while writing",
        )
        .expect("Hide pointer while writing switch");
        let shapes_hide = click_tall(&ctx, &mut app, hide_rect.center(), &mut time_s);
        assert!(app.session.prefs.hide_pointer_while_writing);

        let none_rect =
            auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_hide, "None")
                .expect("None option");
        let shapes_none = click_tall(&ctx, &mut app, none_rect.center(), &mut time_s);
        assert_eq!(app.session.prefs.pen_pointer_style, PenPointerStyle::None);

        // Hide-while-writing toggle is disabled when None is selected.
        let hide_disabled_rect = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes_none,
            "Hide pointer while writing",
        )
        .expect("Hide pointer while writing switch remains visible when None is selected");
        let shapes_still_hidden =
            click_tall(&ctx, &mut app, hide_disabled_rect.center(), &mut time_s);
        assert!(app.session.prefs.hide_pointer_while_writing);

        // Switching back to a custom style re-enables the toggle.
        let crosshair_rect = auto_contrast_ui_tests::find_exact_text_rect_in_shapes(
            &shapes_still_hidden,
            "Crosshair",
        )
        .expect("Crosshair option");
        let shapes_cross = click_tall(&ctx, &mut app, crosshair_rect.center(), &mut time_s);
        assert_eq!(
            app.session.prefs.pen_pointer_style,
            PenPointerStyle::Crosshair
        );
        let hide_reenabled_rect = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes_cross,
            "Hide pointer while writing",
        )
        .expect("Hide pointer while writing switch re-enabled");
        let shapes_unhidden = click_tall(&ctx, &mut app, hide_reenabled_rect.center(), &mut time_s);
        assert!(!app.session.prefs.hide_pointer_while_writing);

        // Pointer size slider renders and updates scale cleanly when a custom style is active.
        let size_label_rect =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_unhidden, "Pointer size")
                .expect("Pointer size label should render");
        assert!(
            auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_unhidden, "100%")
                .is_some()
        );
        let slider_y = size_label_rect.bottom() + 14.0;
        let slider_right_x = size_label_rect.left() + 260.0;
        let shapes_resized =
            click_tall(&ctx, &mut app, pos2(slider_right_x, slider_y), &mut time_s);
        assert!(
            app.session.prefs.pen_pointer_scale > 1.2,
            "clicking right half of pointer size slider should increase scale, got {}",
            app.session.prefs.pen_pointer_scale
        );

        // Reset restores default style (NibRing), size (100%), and hide-while-writing (false).
        let reset_rect =
            auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_resized, "Reset")
                .expect("Reset button inside Canvas Pointer card");
        let _ = click_tall(&ctx, &mut app, reset_rect.center(), &mut time_s);
        assert_eq!(
            app.session.prefs.pen_pointer_style,
            PenPointerStyle::NibRing
        );
        assert!((app.session.prefs.pen_pointer_scale - 1.0).abs() < 1e-6);
        assert!(!app.session.prefs.hide_pointer_while_writing);
    }

    #[test]
    fn canvas_pointer_card_keeps_uniform_border_and_static_layout_across_styles() {
        fn assert_rect_eq(actual: Rect, expected: Rect, label: &str) {
            assert!(
                (actual.min.x - expected.min.x).abs() <= 0.01
                    && (actual.min.y - expected.min.y).abs() <= 0.01
                    && (actual.max.x - expected.max.x).abs() <= 0.01
                    && (actual.max.y - expected.max.y).abs() <= 0.01,
                "{label} shifted: expected {expected:?}, got {actual:?}"
            );
        }

        fn collect_pointer_tile_stroke_widths(
            shapes: &[egui::epaint::ClippedShape],
            card_rect: Rect,
            out: &mut Vec<f32>,
        ) {
            fn visit(shape: &egui::Shape, card_rect: Rect, out: &mut Vec<f32>) {
                match shape {
                    egui::Shape::Path(path) if path.closed && path.stroke.width > 0.0 => {
                        let bounds = path.visual_bounding_rect();
                        if bounds.width() >= 90.0
                            && bounds.height() >= 20.0
                            && bounds.height() <= 160.0
                            && card_rect.expand(4.0).contains_rect(bounds)
                        {
                            out.push(path.stroke.width);
                        }
                    }
                    egui::Shape::Vec(list) => {
                        for item in list {
                            visit(item, card_rect, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in shapes {
                visit(&cs.shape, card_rect, out);
            }
        }

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;

        let tall_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 1300.0),
            )),
            ..Default::default()
        };
        let step_frame = |ctx: &egui::Context,
                          app: &mut PaperCraftApp,
                          time_s: &mut f64,
                          dt: f64,
                          events: Vec<egui::Event>| {
            *time_s += dt;
            let mut input = tall_input();
            input.time = Some(*time_s);
            input.events = events;
            let mut out = ctx.run_ui(input, |ui| app.show_ui(ui));
            let shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
            shapes
        };

        let mut time_s = 1.0_f64;
        let _ = step_frame(&ctx, &mut app, &mut time_s, 0.5, Vec::new());
        let baseline = step_frame(&ctx, &mut app, &mut time_s, 0.5, Vec::new());

        let labels = ["Nib Ring", "Hollow Ring", "Dot", "Crosshair", "None"];
        let base_labels: Vec<Rect> = labels
            .iter()
            .map(|label| {
                auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&baseline, label)
                    .expect("pointer label should exist")
            })
            .collect();
        let base_none_sub =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&baseline, "System cursor")
                .expect("None subtitle should exist");
        let base_hide = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &baseline,
            "Hide pointer while writing",
        )
        .expect("Hide toggle should exist");
        let base_stylus =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&baseline, "Stylus detection")
                .expect("Stylus detection card should exist");
        let base_pointer =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&baseline, "Canvas Pointer")
                .expect("Canvas Pointer header should exist");
        let card_bounds = Rect::from_min_max(
            pos2(base_pointer.left() - 60.0, base_pointer.top()),
            pos2(base_stylus.right() + 260.0, base_stylus.top()),
        );

        for &style in PenPointerStyle::ALL {
            let target_idx = PenPointerStyle::ALL
                .iter()
                .position(|&s| s == style)
                .unwrap();
            let click_pos = base_labels[target_idx].center();
            let _ = step_frame(
                &ctx,
                &mut app,
                &mut time_s,
                0.016,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let mid_shapes = step_frame(
                &ctx,
                &mut app,
                &mut time_s,
                0.016,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert_eq!(app.session.prefs.pen_pointer_style, style);
            let settled_shapes = step_frame(&ctx, &mut app, &mut time_s, 0.5, Vec::new());

            for (phase, shapes) in [("mid-anim", &mid_shapes), ("settled", &settled_shapes)] {
                let mut stroke_widths = Vec::new();
                collect_pointer_tile_stroke_widths(shapes, card_bounds, &mut stroke_widths);
                assert_eq!(
                    stroke_widths.len(),
                    5,
                    "{style:?} ({phase}): expected 5 pointer tile borders, got {stroke_widths:?}"
                );
                for w in stroke_widths {
                    assert!(
                        (w - POINTER_TILE_BORDER_WIDTH).abs() <= 0.01,
                        "{style:?} ({phase}): border width changed to {w}"
                    );
                }
                for (label, &expected_rect) in labels.iter().zip(base_labels.iter()) {
                    let rect =
                        auto_contrast_ui_tests::find_exact_text_rect_in_shapes(shapes, label)
                            .expect("pointer label should remain visible");
                    assert_rect_eq(rect, expected_rect, &format!("{style:?} {phase} `{label}`"));
                }
                let none_sub =
                    auto_contrast_ui_tests::find_text_rect_in_shapes(shapes, "System cursor")
                        .expect("None subtitle should remain visible");
                assert_rect_eq(
                    none_sub,
                    base_none_sub,
                    &format!("{style:?} {phase} None subtitle"),
                );
                let hide = auto_contrast_ui_tests::find_text_rect_in_shapes(
                    shapes,
                    "Hide pointer while writing",
                )
                .expect("Hide toggle should remain visible");
                assert_rect_eq(hide, base_hide, &format!("{style:?} {phase} hide toggle"));
                let stylus =
                    auto_contrast_ui_tests::find_text_rect_in_shapes(shapes, "Stylus detection")
                        .expect("Stylus detection card should remain visible");
                assert_rect_eq(
                    stylus,
                    base_stylus,
                    &format!("{style:?} {phase} Stylus detection"),
                );
            }
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    #[test]
    fn desktop_shortcut_switch_renders_on_system_tab_and_invokes_hook() {
        use std::sync::{Arc, Mutex};

        let calls = Arc::new(Mutex::new(Vec::<bool>::new()));
        let calls_hook = Arc::clone(&calls);

        let ctx = egui::Context::default();
        let hooks = crate::PlatformHooks {
            sync_desktop_shortcut: Some(Box::new(move |enabled| {
                calls_hook
                    .lock()
                    .map_err(|err| err.to_string())?
                    .push(enabled);
                Ok(if enabled {
                    "Desktop shortcut active (mock).".to_string()
                } else {
                    "Desktop shortcut removed (mock).".to_string()
                })
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::System;
        assert!(app.session.prefs.auto_create_desktop_shortcut);

        let mut time_s = 1.0_f64;
        let _ = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        let shapes = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            auto_contrast_ui_tests::base_input(),
            &mut time_s,
        );
        let switch_label = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes,
            "Create Desktop shortcut automatically",
        )
        .expect("Desktop shortcut switch should render in System settings");

        let shapes_off =
            auto_contrast_ui_tests::click_at(&ctx, &mut app, switch_label.center(), &mut time_s);
        assert!(!app.session.prefs.auto_create_desktop_shortcut);
        assert!(app.view.desktop_shortcut_feedback.is_none());
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes_off,
                "Desktop shortcut removed (mock)."
            )
            .is_none()
        );

        let switch_label_off = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes_off,
            "Create Desktop shortcut automatically",
        )
        .expect("Desktop shortcut switch should stay visible when turned off");
        let shapes_on = auto_contrast_ui_tests::click_at(
            &ctx,
            &mut app,
            switch_label_off.center(),
            &mut time_s,
        );
        assert!(app.session.prefs.auto_create_desktop_shortcut);
        assert!(app.view.desktop_shortcut_feedback.is_none());
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes_on,
                "Desktop shortcut active (mock)."
            )
            .is_none()
        );
        assert_eq!(*calls.lock().unwrap(), vec![false, true]);

        // Sync failures still render visibly in Settings.
        app.hooks.sync_desktop_shortcut =
            Some(Box::new(|_| Err("Desktop folder read-only".to_string())));
        let switch_label_err = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes_on,
            "Create Desktop shortcut automatically",
        )
        .expect("Desktop shortcut switch should stay visible");
        let shapes_err = auto_contrast_ui_tests::click_at(
            &ctx,
            &mut app,
            switch_label_err.center(),
            &mut time_s,
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes_err,
                "Desktop folder read-only"
            )
            .is_some()
        );
    }

    #[test]
    fn standardized_and_narrow_inspector_tabs_never_overflow_panel_bounds() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let connected = Arc::new(AtomicBool::new(true));
        fn collect_text_bounds(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((
                            text.galley.text().to_string(),
                            text.galley.rect.translate(text.pos.to_vec2()),
                        ));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        for viewport_w in [1280.0_f32, 360.0_f32] {
            for tab in [
                SettingsTab::Pen,
                SettingsTab::Appearance,
                SettingsTab::System,
            ] {
                let ctx = egui::Context::default();
                let connected_hook = Arc::clone(&connected);
                let hooks = crate::PlatformHooks {
                    connected_pen_devices: Some(Box::new(move || {
                        if connected_hook.load(Ordering::Relaxed) {
                            vec![crate::stylus::ConnectedStylusInfo {
                                name: "Pro Pen Digitizer".to_string(),
                                is_external: true,
                            }]
                        } else {
                            Vec::new()
                        }
                    })),
                    ..crate::PlatformHooks::default()
                };
                let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
                if app.last_ctx.is_none() {
                    app.last_ctx = Some(ctx.clone());
                }
                app.view.screen = crate::AppScreen::Editor;
                app.view.inspector_open = true;
                app.view.settings_tab = tab;

                let mut panel_rect = Rect::NOTHING;
                let mut shapes = Vec::new();
                for f in 0..3 {
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(viewport_w, 800.0),
                        )),
                        time: Some(2.0 + f as f64 * 0.05),
                        ..Default::default()
                    };
                    let out = ctx.run_ui(raw, |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        app.poll_connected_stylus_devices(2.0 + f as f64 * 0.05);
                        panel_rect = show_inner(&mut app, ui);
                    });
                    shapes = out.shapes.clone();
                    out.drop_without_applying_deltas();
                }

                for (txt, r) in collect_text_bounds(&shapes) {
                    assert!(
                        r.left() >= panel_rect.left() - 1.0
                            && r.right() <= panel_rect.right() + 1.0,
                        "viewport {viewport_w} tab {tab:?}: text {txt:?} ({r:?}) overflowed panel {panel_rect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn home_renders_profile_sync_only_and_editor_renders_settings_only() {
        let mut app = PaperCraftApp::default();
        app.view.inspector_open = true;
        let ctx = egui::Context::default();

        let render_once = |ctx: &egui::Context, app: &mut PaperCraftApp, time: f64| -> String {
            let mut texts = String::new();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(time),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(app, ui);
            });
            texts.push_str(&collect_text_shapes(&out.shapes));
            out.drop_without_applying_deltas();
            texts
        };

        // On Home, right drawer shows Profile & Settings (Profile, Appearance, System) without Pen or standalone Sync.
        app.view.screen = crate::AppScreen::Home;
        app.view.account.profile_section = crate::account_modal::ProfileSection::Accounts;
        let _ = render_once(&ctx, &mut app, 0.02);
        let home_texts = render_once(&ctx, &mut app, 0.25);
        assert!(home_texts.contains("Profile & Settings"), "{home_texts}");
        assert!(home_texts.lines().any(|line| line == "Profile"));
        assert!(!home_texts.lines().any(|line| line == "Sync"));
        assert!(home_texts.lines().any(|line| line == "Appearance"));
        assert!(home_texts.lines().any(|line| line == "System"));
        assert!(!home_texts.lines().any(|line| line == "Settings"));
        assert!(!home_texts.lines().any(|line| line == "Pen"));
        assert!(!home_texts.contains("App Scale"));
        assert!(!home_texts.contains("Stylus detection"));

        app.view.account.profile_section = crate::account_modal::ProfileSection::Appearance;
        let _ = render_once(&ctx, &mut app, 0.27);
        let home_appearance_texts = render_once(&ctx, &mut app, 0.30);
        assert!(home_appearance_texts.contains("App Scale"));
        assert!(home_appearance_texts.contains("Infinite"));

        app.view.account.profile_section = crate::account_modal::ProfileSection::System;
        let _ = render_once(&ctx, &mut app, 0.32);
        let home_system_texts = render_once(&ctx, &mut app, 0.35);
        assert!(home_system_texts.contains("System Info"));
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        assert!(home_system_texts.contains("App Updates"));

        // Inside a notebook (Editor), right drawer shows Settings and never Profile & Settings.
        app.view.screen = crate::AppScreen::Editor;
        let _ = render_once(&ctx, &mut app, 0.40);
        let editor_texts = render_once(&ctx, &mut app, 0.60);
        assert!(editor_texts.lines().any(|line| line == "Settings"));
        assert!(editor_texts.lines().any(|line| line == "Pen"));
        assert!(editor_texts.lines().any(|line| line == "Appearance"));
        assert!(editor_texts.lines().any(|line| line == "System"));
        assert!(!editor_texts.contains("Profile & Settings"));
        assert!(!editor_texts.contains("Profile & Sync"));
    }

    #[test]
    fn pen_tab_hides_draw_and_hold_and_snap_card() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        assert!(app.session.prefs.draw_and_hold_enabled);
        assert_eq!(app.session.prefs.draw_and_hold_delay_ms, 350);
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Pen;

        let mut time_s = 1.0_f64;
        let tall_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 1300.0),
            )),
            ..Default::default()
        };
        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let shapes =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let texts = collect_text_shapes(&shapes);
        assert!(!texts.contains("Draw & Hold"));
        assert!(!texts.contains("Auto-snap shapes on hold"));
        assert!(texts.contains("Scribble to Erase"));
        assert!(texts.contains("Scribble over ink to erase"));
        assert!(!texts.contains("Snap & Alignment"));
        assert!(!texts.contains("Snap to Grid"));
        assert!(!texts.contains("Alignment Guides"));
    }

    #[test]
    fn appearance_toolbar_position_card_switches_edges_and_keeps_settings_open() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.pages_sidebar_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        assert_eq!(
            app.session.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Top
        );

        let mut time_s = 1.0_f64;
        let tall_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 1300.0),
            )),
            ..Default::default()
        };
        let click_tall =
            |ctx: &egui::Context, app: &mut PaperCraftApp, pos: egui::Pos2, time_s: &mut f64| {
                let mut down = tall_input();
                down.events.push(egui::Event::PointerMoved(pos));
                down.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, down, time_s);
                let mut up = tall_input();
                up.events.push(egui::Event::PointerMoved(pos));
                up.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                auto_contrast_ui_tests::run_editor_frame(ctx, app, up, time_s)
            };

        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let shapes =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let texts = collect_text_shapes(&shapes);
        assert!(texts.contains("Toolbar Position"));
        let toolbar_pos_center =
            find_text_center(&shapes, "Toolbar Position").expect("Toolbar Position heading");
        let app_scale_center = find_text_center(&shapes, "App Scale").expect("App Scale heading");
        assert!(
            toolbar_pos_center.y < app_scale_center.y,
            "Toolbar Position should render above App Scale ({toolbar_pos_center:?} vs {app_scale_center:?})"
        );
        for label in ["Top", "Bottom", "Left", "Right"] {
            assert!(
                find_text_center(&shapes, label).is_some(),
                "missing Toolbar Position segment {label:?} in Appearance tab"
            );
        }

        let left_btn = find_text_center(&shapes, "Left").expect("Left segment");
        let _ = click_tall(&ctx, &mut app, left_btn, &mut time_s);
        assert_eq!(
            app.session.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Left
        );
        assert!(app.view.inspector_open);
        assert!(!app.view.pages_sidebar_open);

        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let shapes_left =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let right_btn = find_text_center(&shapes_left, "Right").expect("Right segment");
        let _ = click_tall(&ctx, &mut app, right_btn, &mut time_s);
        assert_eq!(
            app.session.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Right
        );
        assert!(app.view.inspector_open);

        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let shapes_right =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);
        let bottom_btn = find_text_center(&shapes_right, "Bottom").expect("Bottom segment");
        let _ = click_tall(&ctx, &mut app, bottom_btn, &mut time_s);
        assert_eq!(
            app.session.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Bottom
        );
        assert!(app.view.inspector_open);
    }

    fn find_text_color(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Color32> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<Color32> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == needle => text
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|s| s.format.color)
                    .filter(|c| *c != Color32::PLACEHOLDER)
                    .or_else(|| {
                        text.override_text_color
                            .filter(|c| *c != Color32::PLACEHOLDER)
                    }),
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    fn sign_in_test_sync_account(app: &mut PaperCraftApp) {
        let acct = papercraft_sync::ActiveAccountSession {
            server_url: papercraft_sync_protocol::DEFAULT_SERVER_URL.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-inspector-sync".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex_sync".to_string(),
                display_name: "Alex Sync".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desk".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, empty_pull);
    }

    fn tall_appearance_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 1450.0),
            )),
            ..Default::default()
        }
    }

    fn click_tall_appearance(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        pos: egui::Pos2,
        time_s: &mut f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut down = tall_appearance_input();
        down.events.push(egui::Event::PointerMoved(pos));
        down.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, down, time_s);
        let mut up = tall_appearance_input();
        up.events.push(egui::Event::PointerMoved(pos));
        up.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        auto_contrast_ui_tests::run_editor_frame(ctx, app, up, time_s)
    }

    #[test]
    fn appearance_sync_switches_stay_off_and_disabled_without_sync_account() {
        assert_eq!(preference_sync_switch_state(false, false), (false, false));
        assert_eq!(preference_sync_switch_state(false, true), (false, false));
        assert_eq!(preference_sync_switch_state(true, false), (false, true));
        assert_eq!(preference_sync_switch_state(true, true), (true, true));

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        assert!(!preference_sync_controls_enabled(&app));
        assert!(!app.session.is_sync_theme_enabled());
        assert!(!app.session.is_sync_toolbar_position_enabled());
        assert!(!app.session.is_sync_ui_scale_enabled());

        let tokens = Tokens::for_theme(app.session.prefs.theme);
        let mut time_s = 1.0_f64;
        let _ = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            tall_appearance_input(),
            &mut time_s,
        );
        let shapes = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            tall_appearance_input(),
            &mut time_s,
        );

        let labels = [
            "Sync theme across devices",
            "Sync toolbar position across devices",
            "Sync app scale across devices",
        ];
        for label in labels {
            let color = find_text_color(&shapes, label).expect("sync switch label color");
            assert_eq!(
                color, tokens.text_muted,
                "{label} must render with disabled muted label color when no sync account is connected"
            );
            let rect = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, label)
                .expect("sync switch label rect");
            let _ = click_tall_appearance(&ctx, &mut app, rect.center(), &mut time_s);
            let switch_click = egui::pos2(1280.0 - 36.0, rect.center().y);
            let _ = click_tall_appearance(&ctx, &mut app, switch_click, &mut time_s);
        }

        assert!(!app.session.is_sync_theme_enabled());
        assert!(!app.session.is_sync_toolbar_position_enabled());
        assert!(!app.session.is_sync_ui_scale_enabled());

        // Even if persisted preference-sync flags were previously enabled, a signed-out session
        // keeps every switch visually OFF and non-interactive without mutating saved flags.
        app.session
            .set_preference_sync_options(Some(true), Some(true), Some(true));
        let shapes_persisted = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            tall_appearance_input(),
            &mut time_s,
        );
        for label in labels {
            let color = find_text_color(&shapes_persisted, label).expect("sync switch label color");
            assert_eq!(
                color, tokens.text_muted,
                "{label} must stay disabled when signed out even with persisted flags enabled"
            );
            let pos = find_text_center(&shapes_persisted, label).expect("sync switch label pos");
            let _ = click_tall_appearance(&ctx, &mut app, pos, &mut time_s);
        }
        assert!(app.session.is_sync_theme_enabled());
        assert!(app.session.is_sync_toolbar_position_enabled());
        assert!(app.session.is_sync_ui_scale_enabled());
    }

    fn assert_preference_sync_flags(app: &PaperCraftApp, theme: bool, toolbar: bool, scale: bool) {
        assert_eq!(
            (
                app.session.is_sync_theme_enabled(),
                app.session.is_sync_toolbar_position_enabled(),
                app.session.is_sync_ui_scale_enabled(),
            ),
            (theme, toolbar, scale)
        );
    }

    #[test]
    fn appearance_sync_switches_render_and_toggle_preference_sync_options() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        sign_in_test_sync_account(&mut app);
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        assert!(preference_sync_controls_enabled(&app));
        assert_preference_sync_flags(&app, false, false, false);

        let tokens = Tokens::for_theme(app.session.prefs.theme);
        let mut time_s = 1.0_f64;

        let _ = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            tall_appearance_input(),
            &mut time_s,
        );
        let shapes = auto_contrast_ui_tests::run_editor_frame(
            &ctx,
            &mut app,
            tall_appearance_input(),
            &mut time_s,
        );
        let theme_adapt_pos = find_text_center(&shapes, "Auto-adapt canvas colors to theme")
            .expect("Auto-adapt switch inside Appearance card");
        let theme_sync_pos = find_text_center(&shapes, "Sync theme across devices")
            .expect("Sync theme switch inside Appearance card");
        let toolbar_heading_pos =
            find_text_center(&shapes, "Toolbar Position").expect("Toolbar Position heading");
        let auto_hide_pos = find_text_center(&shapes, "Auto-hide toolbar")
            .expect("Auto-hide toolbar switch inside Toolbar Position card");
        let toolbar_sync_pos = find_text_center(&shapes, "Sync toolbar position across devices")
            .expect("Sync toolbar position switch inside Toolbar Position card");
        let scale_heading_pos = find_text_center(&shapes, "App Scale").expect("App Scale heading");
        let scale_sync_pos = find_text_center(&shapes, "Sync app scale across devices")
            .expect("Sync app scale switch inside App Scale card");

        assert_eq!(
            [
                find_text_color(&shapes, "Sync theme across devices"),
                find_text_color(&shapes, "Sync toolbar position across devices"),
                find_text_color(&shapes, "Sync app scale across devices"),
            ],
            [Some(tokens.text); 3]
        );
        assert!(
            theme_adapt_pos.y < theme_sync_pos.y
                && theme_sync_pos.y < toolbar_heading_pos.y
                && auto_hide_pos.y > toolbar_heading_pos.y
                && auto_hide_pos.y < toolbar_sync_pos.y
                && toolbar_sync_pos.y < scale_heading_pos.y
                && scale_sync_pos.y > scale_heading_pos.y,
            "Sync switches must sit last inside Appearance, Toolbar Position, and App Scale cards"
        );

        let shapes_theme_on = click_tall_appearance(&ctx, &mut app, theme_sync_pos, &mut time_s);
        assert_preference_sync_flags(&app, true, false, false);

        let toolbar_sync_pos2 =
            find_text_center(&shapes_theme_on, "Sync toolbar position across devices")
                .expect("Sync toolbar switch still visible");
        let shapes_both_on = click_tall_appearance(&ctx, &mut app, toolbar_sync_pos2, &mut time_s);
        assert_preference_sync_flags(&app, true, true, false);

        let scale_sync_pos2 = find_text_center(&shapes_both_on, "Sync app scale across devices")
            .expect("Sync app scale switch still visible");
        let shapes_all_on = click_tall_appearance(&ctx, &mut app, scale_sync_pos2, &mut time_s);
        assert_preference_sync_flags(&app, true, true, true);

        let theme_sync_pos2 = find_text_center(&shapes_all_on, "Sync theme across devices")
            .expect("Sync theme switch still visible");
        let shapes_theme_off = click_tall_appearance(&ctx, &mut app, theme_sync_pos2, &mut time_s);
        assert_preference_sync_flags(&app, false, true, true);

        let scale_sync_pos3 = find_text_center(&shapes_theme_off, "Sync app scale across devices")
            .expect("Sync app scale switch still visible");
        let _ = click_tall_appearance(&ctx, &mut app, scale_sync_pos3, &mut time_s);
        assert_preference_sync_flags(&app, false, true, false);
    }

    #[test]
    fn narrow_infinite_theme_panel_uses_tall_two_column_preview_grid() {
        let ctx = egui::Context::default();
        let hooks = crate::PlatformHooks {
            prefer_touch_layout: true,
            prefer_compact_phone_layout: true,
            smallest_screen_width_dp: Some(Box::new(|| 360)),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        app.session
            .execute("theme.set", &json!({ "infinite_enabled": true }))
            .unwrap();

        let mut time_s = 1.0_f64;
        let phone_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(360.0, 800.0),
            )),
            ..Default::default()
        };
        let _ =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, phone_input(), &mut time_s);
        let shapes_sidebar =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, phone_input(), &mut time_s);

        // Narrow phone Appearance tab shows enlarged preview directly plus Auto-adapt & Sync.
        let preview_tokens = Tokens::for_prefs(&app.session.prefs);
        let preview_r = auto_contrast_ui_tests::find_large_theme_preview_rect(
            &shapes_sidebar,
            preview_tokens.canvas_bg,
        )
        .expect("enlarged active theme preview on phone");
        let corner_btn_r =
            auto_contrast_ui_tests::find_corner_chevron_button_rect(&shapes_sidebar, preview_r)
                .expect("icon-only chevron button in phone active theme preview corner");
        assert!(
            auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_sidebar, "Change")
                .is_none()
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes_sidebar,
                "Auto-adapt canvas colors to theme"
            )
            .is_some(),
            "Auto-adapt switch should be directly visible below the compact Appearance card"
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes_sidebar,
                "Sync theme across devices"
            )
            .is_some(),
            "Sync theme switch should be directly visible below Auto-adapt"
        );

        // Opening the Themes modal at 360px shows two preset cards per row cleanly.
        let click_phone =
            |ctx: &egui::Context, app: &mut PaperCraftApp, pos: egui::Pos2, time_s: &mut f64| {
                let mut down = phone_input();
                down.events.push(egui::Event::PointerMoved(pos));
                down.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, down, time_s);
                let mut up = phone_input();
                up.events.push(egui::Event::PointerMoved(pos));
                up.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = auto_contrast_ui_tests::run_editor_frame(ctx, app, up, time_s);
                let mut shapes = Vec::new();
                for _ in 0..14 {
                    shapes =
                        auto_contrast_ui_tests::run_editor_frame(ctx, app, phone_input(), time_s);
                }
                shapes
            };
        let shapes_modal = click_phone(&ctx, &mut app, corner_btn_r.center(), &mut time_s);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::ThemePicker)
        );
        let light_r =
            auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_modal, "Light")
                .expect("Light card in Themes modal");
        let dark_r = auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_modal, "Dark")
            .expect("Dark card in Themes modal");
        let orange_r =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_modal, "Orange Dark")
                .expect("Orange Dark preset in Themes modal");
        assert!(
            (light_r.center().y - dark_r.center().y).abs() <= 2.0
                && light_r.right() < dark_r.left(),
            "Themes modal at 360px should render two cards per row ({light_r:?}, {dark_r:?})"
        );
        assert!(orange_r.top() > light_r.bottom());
        assert!(
            auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_modal, "New Theme")
                .is_some()
        );
        assert!(
            auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes_modal, "Done").is_some()
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_modal, "System Themes")
                .is_some()
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_modal, "My Presets").is_some()
        );
        assert!(
            light_r.left() >= 0.0 && dark_r.right() <= 360.0,
            "Theme cards at 360px must fit inside phone viewport bounds"
        );
        assert!(
            orange_r.left() >= 0.0 && orange_r.right() <= 360.0,
            "Starter preset cards at 360px must fit inside phone viewport bounds"
        );
        assert!(
            corner_btn_r.left() >= 0.0 && corner_btn_r.right() <= 360.0,
            "Appearance preview corner button must fit inside phone viewport bounds"
        );
    }

    #[test]
    fn infinite_color_picker_in_settings_sidebar_never_clips_left_edge() {
        let ctx = egui::Context::default();
        for (theme, hex) in [("Light", "#807822"), ("Dark", "#FFF257")] {
            let mut app = PaperCraftApp::default();
            app.view.screen = crate::AppScreen::Editor;
            app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
            app.view.inspector_open = true;
            app.view.settings_tab = SettingsTab::Appearance;
            let picked = Color::from_hex(hex).expect("valid swatch hex");
            app.session
                .execute(
                    "theme.set",
                    &json!({
                        "theme": theme,
                        "infinite_enabled": true,
                        "infinite_color": picked,
                        "infinite_tint_intensity": 100.0,
                    }),
                )
                .expect("apply infinite color");

            let mut time_s = 1.0_f64;
            let wide_input = || egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1440.0, 900.0),
                )),
                ..Default::default()
            };
            let mut shapes = Vec::new();
            for _ in 0..12 {
                shapes = auto_contrast_ui_tests::run_editor_frame(
                    &ctx,
                    &mut app,
                    wide_input(),
                    &mut time_s,
                );
            }

            let panel_left_min = 1440.0 - DEFAULT_INSPECTOR_WIDTH;
            let settings_r =
                auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes, "Settings")
                    .expect("Settings title");
            let subtitle_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes,
                "Stylus, appearance, and system.",
            )
            .expect("Settings subtitle");
            let preview_tokens = Tokens::for_prefs(&app.session.prefs);
            let preview_r = auto_contrast_ui_tests::find_large_theme_preview_rect(
                &shapes,
                preview_tokens.canvas_bg,
            )
            .expect("enlarged active theme preview");
            let corner_btn_r =
                auto_contrast_ui_tests::find_corner_chevron_button_rect(&shapes, preview_r)
                    .expect("icon-only chevron button on active theme preview card");
            let custom_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Custom Theme")
                    .expect("Active theme label on enlarged preview card");
            let auto_adapt_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes,
                "Auto-adapt canvas colors to theme",
            )
            .expect("Auto-adapt toggle");

            for (label, rect) in [
                ("Settings", settings_r),
                ("subtitle", subtitle_r),
                ("Custom Theme", custom_r),
                ("corner button", corner_btn_r),
                ("Auto-adapt", auto_adapt_r),
            ] {
                assert!(
                    rect.left() >= panel_left_min + 8.0 && rect.right() <= 1440.0 - 4.0,
                    "{theme} {hex}: {label} rect {rect:?} overflowed right panel bounds [{panel_left_min}..1440]"
                );
            }
            assert!(
                custom_r.right() < corner_btn_r.left(),
                "{theme} {hex}: theme label {custom_r:?} should sit to the left of corner button {corner_btn_r:?}"
            );
            assert!(
                (corner_btn_r.right() - preview_r.right()).abs() <= 1.5,
                "{theme} {hex}: corner button {corner_btn_r:?} should align flush with preview right edge {}",
                preview_r.right()
            );
        }
    }

    #[test]
    fn infinite_preset_cards_preview_each_presets_own_palette() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        app.session
            .execute("theme.set", &json!({ "infinite_enabled": true }))
            .unwrap();

        let mut time_s = 1.0_f64;
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        crate::theme_picker_modal::open(&mut app);
        let mut shapes = Vec::new();
        for _ in 0..16 {
            shapes = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, input(), &mut time_s);
        }

        fn has_preview_well(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32) -> bool {
            fn visit(shape: &egui::Shape, fill: egui::Color32) -> bool {
                match shape {
                    egui::Shape::Rect(r)
                        if r.fill == fill && (94.0..=98.0).contains(&r.rect.height()) =>
                    {
                        true
                    }
                    egui::Shape::Vec(items) => items.iter().any(|s| visit(s, fill)),
                    _ => false,
                }
            }
            shapes.iter().any(|cs| visit(&cs.shape, fill))
        }

        // Standard Light & Dark cards preview their own palette tokens.
        for (name, tokens) in [("Light", Tokens::light()), ("Dark", Tokens::dark())] {
            assert!(
                has_preview_well(&shapes, tokens.canvas_bg),
                "`{name}` card must preview its own canvas color {:?}",
                tokens.canvas_bg
            );
        }
        // Each starter card's mock studio is painted from that preset's own tokens.
        for name in ["Orange Dark", "Discord Dark", "Spotify Dark"] {
            let preset = papercraft_doc::starter_infinite_theme_presets()
                .into_iter()
                .find(|p| p.name == name)
                .unwrap();
            let tokens =
                Tokens::for_theme_with_infinite(preset.base_theme, preset.to_infinite_config());
            assert!(
                has_preview_well(&shapes, tokens.canvas_bg),
                "`{name}` card must preview its own canvas color {:?}",
                tokens.canvas_bg
            );
        }
    }

    #[test]
    fn auto_hide_toolbar_switch_renders_in_toolbar_position_card_and_toggles_pref() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        assert!(!app.session.prefs.toolbar_auto_hide);

        let ctx = egui::Context::default();
        let mut time_s = 1.0_f64;
        let run_frame = |ctx: &egui::Context,
                         app: &mut PaperCraftApp,
                         time_s: &mut f64,
                         events: Vec<egui::Event>| {
            auto_contrast_ui_tests::run_editor_frame(
                ctx,
                app,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 860.0),
                    )),
                    events,
                    ..Default::default()
                },
                time_s,
            )
        };

        let _ = run_frame(&ctx, &mut app, &mut time_s, Vec::new());
        let shapes = run_frame(&ctx, &mut app, &mut time_s, Vec::new());

        let pos_hdr = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Toolbar Position")
            .expect("Toolbar Position card header");
        let auto_hide_r =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Auto-hide toolbar")
                .expect("Auto-hide toolbar switch label");
        let scale_hdr = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "App Scale")
            .expect("App Scale card header");

        assert!(
            auto_hide_r.top() > pos_hdr.bottom() && auto_hide_r.bottom() < scale_hdr.top(),
            "Auto-hide toolbar switch must sit inside Toolbar Position card above App Scale (pos={pos_hdr:?}, switch={auto_hide_r:?}, scale={scale_hdr:?})"
        );

        let click_pos = auto_hide_r.center();
        let _ = run_frame(
            &ctx,
            &mut app,
            &mut time_s,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(app.session.prefs.toolbar_auto_hide);

        let shapes_on = run_frame(&ctx, &mut app, &mut time_s, Vec::new());
        let auto_hide_r_on =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes_on, "Auto-hide toolbar")
                .expect("Auto-hide toolbar switch label after auto-hide");
        let click_pos_on = auto_hide_r_on.center();
        let _ = run_frame(
            &ctx,
            &mut app,
            &mut time_s,
            vec![
                egui::Event::PointerMoved(click_pos_on),
                egui::Event::PointerButton {
                    pos: click_pos_on,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: click_pos_on,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(!app.session.prefs.toolbar_auto_hide);
    }

    #[test]
    fn account_storage_card_uses_single_button_and_quiet_text_actions() {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = TempDirGuard(std::env::temp_dir().join(format!(
            "papercraft_storage_card_ui_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        )));
        std::fs::create_dir_all(&dir.0).unwrap();

        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::<std::path::PathBuf>::new()));
        let opened_spy = std::rc::Rc::clone(&opened);
        let mut session = papercraft_engine::Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alice" }),
            )
            .unwrap();
        let hooks = crate::PlatformHooks {
            storage_folder_picker_supported: true,
            open_folder_in_file_manager: Some(Box::new(move |path: &std::path::Path| {
                opened_spy.borrow_mut().push(path.to_path_buf());
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.active_modal = None;
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::System;

        let ctx = egui::Context::default();
        let mut time_s = 1.0_f64;
        let run_frame = |ctx: &egui::Context,
                         app: &mut PaperCraftApp,
                         time_s: &mut f64,
                         events: Vec<egui::Event>| {
            *time_s += 0.1;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1440.0, 900.0),
                )),
                time: Some(*time_s),
                events,
                ..Default::default()
            };
            auto_contrast_ui_tests::run_editor_frame(ctx, app, raw, time_s)
        };

        let _ = run_frame(&ctx, &mut app, &mut time_s, Vec::new());
        let shapes = run_frame(&ctx, &mut app, &mut time_s, Vec::new());

        let change_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Change Folder…")
            .expect("Change Folder button label");
        let open_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Open folder")
            .expect("Open folder quiet text action");
        let reload_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Reload")
            .expect("Reload quiet text action");
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Restore default").is_none(),
            "Restore default must stay hidden on default storage location"
        );
        assert!(
            open_r.top() > change_r.bottom()
                && (open_r.center().y - reload_r.center().y).abs() < 4.0
                && open_r.right() < reload_r.left(),
            "expected Open folder · Reload on one quiet row below Change Folder (change={change_r:?}, open={open_r:?}, reload={reload_r:?})"
        );

        let mut strokes = Vec::new();
        fn collect_strokes(shape: &egui::Shape, out: &mut Vec<(Rect, Stroke)>) {
            match shape {
                egui::Shape::Rect(r)
                    if r.stroke.width > 0.0 && r.stroke.color != Color32::TRANSPARENT =>
                {
                    out.push((r.rect, r.stroke));
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        collect_strokes(s, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &shapes {
            collect_strokes(&cs.shape, &mut strokes);
        }
        for (name, r) in [("Open folder", open_r), ("Reload", reload_r)] {
            let tightly_boxed = strokes
                .iter()
                .any(|(sr, _)| sr.contains(r.center()) && sr.height() <= 38.0);
            assert!(
                !tightly_boxed,
                "expected {name} to render as a borderless text action at rest"
            );
        }

        let click_pos = open_r.center();
        let _ = run_frame(
            &ctx,
            &mut app,
            &mut time_s,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &ctx,
            &mut app,
            &mut time_s,
            vec![egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(opened.borrow().len(), 1);
    }
}

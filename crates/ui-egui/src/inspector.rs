//! Dedicated minimalist Settings drawer: Pen stylus shortcuts, studio appearance, and system info.

use egui::{
    Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2,
};
use papercraft_doc::{
    InfiniteThemePreset, MAX_INFINITE_THEME_PRESETS, PenPointerStyle, StylusButtonAction,
    StylusButtonConfig, ToolbarPosition, UiTheme, UserStudioConfig,
};
use serde_json::json;

use crate::icons::{
    Icon, SquareButtonSpec, SwitchLayout, SwitchOption, compact_icon_button, paint_icon,
    section_card_header, segmented_switch, sized_borderless_icon_button, toggle_switch_row,
};
use crate::theme::Tokens;
use crate::{PaperCraftApp, SettingsTab};

pub(crate) fn card_frame(t: &Tokens) -> crate::squircle::SquircleFrame {
    crate::squircle::SquircleFrame::new()
        .fill(t.field_bg)
        .corner_radius(12)
        .inner_margin(Margin::same(10))
        .stroke(Stroke::new(1.0, t.border))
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
    let border = crate::motion::lerp_color(t.border, t.accent, act_t);
    let stroke_w = crate::motion::lerp_f32(1.0, 1.5, act_t);
    let title_color = crate::motion::lerp_color(t.text, t.accent, act_t);
    let badge_label = if spec.active {
        spec.active_badge
    } else {
        spec.idle_badge
    };
    let badge_bg = crate::motion::lerp_color(t.field_bg, t.accent.gamma_multiply(0.16), act_t);
    let badge_border = crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.45), act_t);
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
                            egui::Label::new(RichText::new(badge_label).size(9.8).color(badge_fg))
                                .selectable(false),
                        );
                    });
            };
            if ui.available_width() >= 185.0 {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(spec.title)
                                .size(12.2)
                                .strong()
                                .color(title_color),
                        )
                        .selectable(false)
                        .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        draw_badge(ui);
                    });
                });
            } else {
                ui.add(
                    egui::Label::new(
                        RichText::new(spec.title)
                            .size(12.2)
                            .strong()
                            .color(title_color),
                    )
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
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(spec.current.description())
                        .size(11.0)
                        .color(t.text_muted),
                )
                .selectable(false)
                .wrap(),
            );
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
            "Control how finger and palm touches behave on the canvas while writing with a stylus.",
            t,
        );

        let mut stylus_only = app.session.prefs.stylus_only_drawing;
        let switch_resp = toggle_switch_row(
            ui,
            "settings_stylus_only_switch",
            "Draw with stylus only",
            "Ignore finger and resting palm touches when drawing, erasing, or placing shapes. Drag with one finger to pan the page and pinch with two fingers to zoom; mouse input still draws normally.",
            &mut stylus_only,
            t,
        );
        if switch_resp.changed() {
            let _ = app.session.execute(
                "stylus.setInputMode",
                &json!({ "stylus_only_drawing": stylus_only }),
            );
        }
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Finger and resting palm touches pan the canvas instead of leaving stray marks. Quick-tap the canvas with two fingers to undo or three fingers to redo. Stylus and mouse input continue drawing normally, and toolbar controls remain tappable by touch.",
                )
                .size(11.0)
                .color(t.text_muted),
            )
            .wrap(),
        );
    });
}

fn draw_scribble_to_erase_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::Eraser,
            "Scribble to Erase",
            "Erase existing strokes and shapes naturally without switching away from your pen.",
            t,
        );

        let mut scribble_erase = app.session.prefs.scribble_to_erase_enabled;
        let switch_resp = toggle_switch_row(
            ui,
            "settings_scribble_to_erase_switch",
            "Scribble over ink to erase",
            "Scribble quickly back and forth across written strokes or shape borders with a writing pen to erase them on lift.",
            &mut scribble_erase,
            t,
        );
        if switch_resp.changed() {
            let _ = app.session.execute(
                "pen.setScribbleToErase",
                &json!({ "enabled": scribble_erase }),
            );
        }
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Works with Fountain, Ballpoint, Brush, and Pencil pens; deliberate drawing stays ink and the Highlighter stays unaffected. Turn this off when sketching rapid shading directly over ink.",
                )
                .size(11.0)
                .color(t.text_muted),
            )
            .wrap(),
        );
    });
}

const POINTER_TILE_CORNER_RADIUS: u8 = 10;
const POINTER_TILE_BORDER_WIDTH: f32 = 1.0;
const POINTER_TILE_STROKE_PAD: i8 = 1;
const POINTER_SLIDER_TRACK_H: f32 = 6.0;
const POINTER_SLIDER_THUMB_R: f32 = 6.5;
const POINTER_SLIDER_THUMB_HOVER_R: f32 = 7.5;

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
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 22.0), sense);
    let track_rect = Rect::from_min_max(
        pos2(
            rect.left() + 5.0,
            rect.center().y - POINTER_SLIDER_TRACK_H * 0.5,
        ),
        pos2(
            rect.right() - 5.0,
            rect.center().y + POINTER_SLIDER_TRACK_H * 0.5,
        ),
    );
    let cap_pad = POINTER_SLIDER_TRACK_H * 0.5;
    let travel_min_x = track_rect.left() + cap_pad;
    let travel_max_x = (track_rect.right() - cap_pad).max(travel_min_x + 1.0);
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
    let anim_frac = ui
        .ctx()
        .animate_value_with_time(
            slider_id.with("frac"),
            display_frac,
            if is_dragging {
                0.0
            } else {
                crate::motion::MICRO_DURATION_S
            },
        )
        .clamp(0.0, 1.0);

    let thumb_cx = travel_min_x + anim_frac * travel_w;
    let thumb_center = pos2(thumb_cx, track_rect.center().y);
    if ui.is_rect_visible(track_rect) {
        let track_bg = if t.is_dark {
            t.panel_bg
        } else {
            t.slider_track_bg()
        };
        let fill_color = if interactive {
            crate::motion::lerp_color(t.accent, t.accent_hover, active_t)
        } else {
            t.text_muted.gamma_multiply(0.45)
        };
        let track_border = if interactive {
            crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.65), active_t)
        } else {
            t.border.gamma_multiply(0.7)
        };
        let p = ui.painter();
        let cr = CornerRadius::same(6);
        p.rect_filled(track_rect, cr, track_bg);
        let fill_right = (thumb_cx + cap_pad).clamp(
            (track_rect.left() + POINTER_SLIDER_TRACK_H).min(track_rect.right()),
            track_rect.right(),
        );
        p.rect_filled(
            Rect::from_min_max(track_rect.min, pos2(fill_right, track_rect.max.y)),
            cr,
            fill_color,
        );
        p.rect_stroke(
            track_rect,
            cr,
            Stroke::new(1.0, track_border),
            StrokeKind::Inside,
        );

        let thumb_r = crate::motion::lerp_f32(
            POINTER_SLIDER_THUMB_R,
            POINTER_SLIDER_THUMB_HOVER_R,
            active_t,
        );
        if active_t > 0.01 {
            p.circle_filled(
                thumb_center,
                thumb_r + 2.5 * active_t,
                t.accent.gamma_multiply(0.18 * active_t),
            );
        }
        p.circle(
            thumb_center,
            thumb_r,
            if interactive { t.field_bg } else { t.panel_bg },
            Stroke::new(2.0, fill_color),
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
    let border = crate::motion::lerp_color(t.border, t.accent, sel_t);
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
        .inner_margin(Margin::symmetric(7, 5))
        .stroke_pad(POINTER_TILE_STROKE_PAD)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let preview_w = ui.available_width().max(48.0);
            let (swatch_rect, _) =
                ui.allocate_exact_size(Vec2::new(preview_w, 28.0), Sense::hover());
            if ui.is_rect_visible(swatch_rect) && swatch_rect.is_positive() {
                let p = ui.painter();
                p.rect_filled(swatch_rect, CornerRadius::same(6), swatch_bg);
                let rule_color = t.border.gamma_multiply(0.42);
                for frac in [0.34_f32, 0.68] {
                    let y = swatch_rect.top() + swatch_rect.height() * frac;
                    p.hline(
                        (swatch_rect.left() + 6.0)..=(swatch_rect.right() - 6.0),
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
                crate::canvas::paint_pen_pointer_geometry(
                    p,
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
                    Stroke::new(1.0, t.border),
                    StrokeKind::Inside,
                );
            }
            ui.add_space(3.0);
            let label = RichText::new(style.label())
                .size(11.5)
                .strong()
                .color(label_color);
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
                        egui::Label::new(
                            RichText::new("Canvas Pointer")
                                .size(15.0)
                                .strong()
                                .color(t.text),
                        )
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
                    .size(11.0)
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
        let border = crate::motion::lerp_color(t.border, t.accent, sel_t);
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
                        .size(12.0)
                        .strong()
                        .color(title_color);
                    ui.add(egui::Label::new(title).selectable(false));
                    ui.add(
                        egui::Label::new(
                            RichText::new("Native cursor / system stylus hover")
                                .size(10.5)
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
                egui::Label::new(RichText::new("Pointer size").size(12.0).color(label_color))
                    .selectable(false),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                Frame::new()
                    .fill(t.panel_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::symmetric(6, 1))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{size_pct}%"))
                                    .size(10.8)
                                    .strong()
                                    .monospace()
                                    .color(label_color),
                            )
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
        ui.add(
            egui::Label::new(
                RichText::new("Visible on hover only; hidden during strokes.")
                    .size(10.5)
                    .color(t.text_muted),
            )
            .selectable(false)
            .truncate(),
        );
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
            "Connect a supported stylus or pen display to configure hardware button shortcuts.",
            t,
        );

        crate::squircle::SquircleFrame::new()
            .fill(t.panel_bg)
            .stroke(Stroke::new(1.0, t.border))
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
                            .size(11.5)
                            .strong()
                            .color(t.text_muted),
                    );
                });
            });

        ui.add_space(8.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Bring your stylus near the screen or connect a pen tablet to detect it automatically and customize Side Button 1, Side Button 2, and Eraser End shortcuts.",
                )
                .size(11.0)
                .color(t.text_muted),
            )
            .wrap(),
        );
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
            "Assign quick tool and edit actions to your connected stylus buttons.",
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
                                        .size(11.5)
                                        .strong()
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum PresetRowAction {
    None,
    Apply,
    Edit,
    Delete,
}

/// Miniature studio mockup drawn exclusively from a preset's own color tokens, so the
/// palette a preset applies to the shell is immediately visible in its card.
fn draw_preset_theme_preview(ui: &mut egui::Ui, preview: &Tokens, width: f32) {
    let height = 62.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) || !rect.is_positive() {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(7), preview.canvas_bg);

    // Top chrome strip: brand mark, active tab pill, and trailing window controls.
    let header_h = 18.0;
    let header = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + header_h));
    p.rect_filled(
        header,
        CornerRadius {
            nw: 7,
            ne: 7,
            sw: 0,
            se: 0,
        },
        preview.header_bg,
    );
    let brand = Rect::from_center_size(
        pos2(header.left() + 8.0, header.center().y),
        Vec2::splat(7.0),
    );
    p.rect_filled(brand, CornerRadius::same(2), preview.accent);
    let tab_w = (width * 0.40).clamp(24.0, 66.0);
    let tab = Rect::from_min_size(
        pos2(header.left() + 15.0, header.top() + 3.0),
        Vec2::new(tab_w, header_h - 4.0),
    );
    p.rect_filled(tab, CornerRadius::same(3), preview.toolbar_bg);
    for i in 0..3 {
        p.circle(
            pos2(header.right() - 7.0 - i as f32 * 6.0, header.center().y),
            1.4,
            preview.header_fg_muted,
            Stroke::NONE,
        );
    }

    // Left tool rail with the themed icon colors and primary button tint.
    let body_top = header.bottom();
    let side_w = (width * 0.24).clamp(26.0, 42.0);
    let side = Rect::from_min_max(
        pos2(rect.left(), body_top),
        pos2(rect.left() + side_w, rect.bottom()),
    );
    p.rect_filled(
        side,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 7,
            se: 0,
        },
        preview.panel_bg,
    );
    p.vline(
        side.right(),
        body_top..=rect.bottom(),
        Stroke::new(1.0, preview.border),
    );
    let tool_cy = body_top + (rect.bottom() - body_top) * 0.36;
    paint_icon(
        p,
        Rect::from_center_size(pos2(side.left() + side_w * 0.5, tool_cy), Vec2::splat(10.0)),
        Icon::FountainPen,
        preview.icon_fg,
    );
    paint_icon(
        p,
        Rect::from_center_size(
            pos2(side.left() + side_w * 0.5, tool_cy + 13.0),
            Vec2::splat(10.0),
        ),
        Icon::Palette,
        preview.icon_fg_muted,
    );
    let cta = Rect::from_min_size(
        pos2(side.left() + 4.0, rect.bottom() - 11.0),
        Vec2::new((side_w - 8.0).max(6.0), 7.0),
    );
    p.rect_filled(cta, CornerRadius::same(2), preview.primary_btn_bg);

    // Neutral inking page: documents and exports never follow the UI theme.
    let page = Rect::from_min_max(
        pos2(side.right() + 7.0, body_top + 5.0),
        pos2(rect.right() - 7.0, rect.bottom() - 5.0),
    );
    if page.width() > 18.0 && page.height() > 12.0 {
        p.rect_filled(page, CornerRadius::same(3), Color32::WHITE);
        p.rect_stroke(
            page,
            CornerRadius::same(3),
            Stroke::new(1.0, preview.border),
            StrokeKind::Inside,
        );
        let lx = page.left() + 6.0;
        let lw = (page.width() - 12.0).max(4.0);
        p.rect_filled(
            Rect::from_min_size(pos2(lx, page.top() + 5.0), Vec2::new(lw * 0.62, 2.5)),
            CornerRadius::same(1),
            preview.accent,
        );
        for (i, frac) in [0.9_f32, 0.75, 0.85].into_iter().enumerate() {
            p.rect_filled(
                Rect::from_min_size(
                    pos2(lx, page.top() + 12.0 + i as f32 * 5.5),
                    Vec2::new(lw * frac, 1.5),
                ),
                CornerRadius::same(1),
                preview.text_muted.gamma_multiply(0.55),
            );
        }
    }

    p.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0, preview.border),
        StrokeKind::Inside,
    );
}

fn draw_infinite_preset_card(
    ui: &mut egui::Ui,
    preset: &InfiniteThemePreset,
    active: bool,
    editable: bool,
    t: &Tokens,
) -> PresetRowAction {
    let mut action = PresetRowAction::None;
    let clean = preset.sanitized();
    let preview_tokens =
        Tokens::for_theme_with_infinite(clean.base_theme, clean.to_infinite_config());
    let card_id = ui.make_persistent_id(("infinite_preset_card", clean.id.as_str()));
    let sel_t = crate::motion::hover_factor(ui.ctx(), card_id.with("sel"), active);
    let fill = crate::motion::lerp_color(t.field_bg, t.accent_soft, sel_t);
    let border = crate::motion::lerp_color(t.border, t.accent, sel_t);
    let stroke_w = crate::motion::lerp_f32(1.0, 2.0, sel_t);

    let card = crate::squircle::SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(stroke_w, border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(7, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let click_min = ui.cursor().min;
            let width = ui.available_width().max(60.0);
            draw_preset_theme_preview(ui, &preview_tokens, width);
            ui.add_space(4.0);

            let buttons_w = if editable { 46.0 } else { 0.0 };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut title = RichText::new(&clean.name).size(11.5).color(if active {
                        t.accent
                    } else {
                        t.text
                    });
                    if active {
                        title = title.strong();
                    }
                    ui.add(egui::Label::new(title).truncate().selectable(false));
                    let meta = if editable {
                        format!(
                            "{} · {:.0}%",
                            clean.base_theme.label(),
                            clean.tint_intensity
                        )
                    } else {
                        "Built in".to_string()
                    };
                    ui.add(
                        egui::Label::new(RichText::new(meta).size(9.5).color(t.text_muted))
                            .truncate()
                            .selectable(false),
                    );
                });
                if editable {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let spec = SquareButtonSpec {
                            size: 20.0,
                            icon_dim: 11.0,
                            corner_radius: 5,
                        };
                        if sized_borderless_icon_button(ui, Icon::Trash, spec, false, true, t)
                            .on_hover_text("Delete this theme preset")
                            .clicked()
                        {
                            action = PresetRowAction::Delete;
                        }
                        if sized_borderless_icon_button(ui, Icon::Edit, spec, false, true, t)
                            .on_hover_text("Edit this theme preset")
                            .clicked()
                        {
                            action = PresetRowAction::Edit;
                        }
                    });
                }
            });
            // Exclude the trailing edit/delete buttons so they never also apply the preset.
            let click_right = (ui.cursor().max.x - buttons_w).max(click_min.x + 16.0);
            Rect::from_min_max(click_min, pos2(click_right, ui.cursor().max.y))
        });

    let tip = if editable {
        format!(
            "{} ({}, {}) — Click to apply · Right-click for options",
            clean.name,
            clean.base_theme.label(),
            clean.color.to_hex()
        )
    } else {
        format!(
            "{} ({}, {}) — Built-in fixed preset. Click to apply",
            clean.name,
            clean.base_theme.label(),
            clean.color.to_hex()
        )
    };
    let click_resp = ui
        .interact(
            card.inner,
            ui.make_persistent_id(("infinite_preset_card", &preset.id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    if click_resp.clicked() {
        action = PresetRowAction::Apply;
    }
    click_resp.context_menu(|ui| {
        if ui.button("Apply").clicked() {
            action = PresetRowAction::Apply;
            ui.close();
        }
        if editable {
            if ui.button("Edit preset").clicked() {
                action = PresetRowAction::Edit;
                ui.close();
            }
            if ui.button("Delete preset").clicked() {
                action = PresetRowAction::Delete;
                ui.close();
            }
        }
    });

    action
}

fn draw_appearance_controls(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    switch_id_salt: &str,
    t: &Tokens,
) {
    let current = app.session.prefs.theme;
    let infinite = app.session.prefs.infinite_theme.sanitized();
    let infinite_enabled = infinite.enabled;
    let starter_presets = papercraft_doc::starter_infinite_theme_presets();
    let user_presets = app.session.prefs.infinite_theme_presets.clone();

    let active_idx = if infinite_enabled {
        Some(2)
    } else {
        match current {
            UiTheme::Light => Some(0),
            UiTheme::Dark => Some(1),
        }
    };
    let options = [
        SwitchOption::new(
            Some(Icon::Sun),
            Some("Light"),
            "Bright paper-studio interface for well-lit workspaces",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Moon),
            Some("Dark"),
            "Low-glare dark interface tuned for long study sessions",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Palette),
            Some("Infinite"),
            "Switch between your custom studio theme presets",
            true,
        ),
    ];
    let (clicked, _) = segmented_switch(
        ui,
        switch_id_salt,
        &options,
        active_idx,
        SwitchLayout::EqualWidth,
        t,
    );
    match clicked {
        Some(idx @ (0 | 1)) => {
            let next_theme = if idx == 0 { "Light" } else { "Dark" };
            let _ = app.session.execute(
                "theme.set",
                &json!({ "theme": next_theme, "infinite_enabled": false }),
            );
        }
        Some(2) => {
            if !infinite_enabled
                && let Some(matched) = starter_presets.iter().chain(user_presets.iter()).find(|p| {
                    p.matches_active(
                        p.base_theme,
                        papercraft_doc::InfiniteThemeConfig {
                            enabled: true,
                            ..infinite
                        },
                    )
                })
            {
                let _ = app
                    .session
                    .execute("theme.applyInfinitePreset", &json!({ "id": matched.id }));
            } else if !infinite_enabled
                && !infinite.is_customized()
                && let Some(first) = starter_presets.first()
            {
                let _ = app
                    .session
                    .execute("theme.applyInfinitePreset", &json!({ "id": first.id }));
            } else {
                let _ = app
                    .session
                    .execute("theme.set", &json!({ "infinite_enabled": true }));
            }
        }
        _ => {}
    }

    ui.add_space(6.0);
    ui.add(
        egui::Label::new(
            RichText::new(
                "Switch between Light, Dark, or your Infinite theme presets. Document paper, ink, and exports stay unchanged.",
            )
            .size(11.0)
            .color(t.text_muted),
        )
        .wrap(),
    );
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

    if infinite_enabled {
        ui.add_space(8.0);
        let can_add_preset = user_presets.len() < MAX_INFINITE_THEME_PRESETS;
        let mut open_new_modal = false;
        let mut apply_preset_id: Option<String> = None;
        let mut edit_preset: Option<InfiniteThemePreset> = None;
        let mut delete_preset_id: Option<String> = None;

        crate::squircle::SquircleFrame::new()
            .fill(t.panel_bg)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(10, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Theme Presets")
                            .size(12.0)
                            .strong()
                            .color(t.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let add_tip = if can_add_preset {
                            "Create a new custom Infinite theme preset"
                        } else {
                            "Preset limit reached (32 max)"
                        };
                        let emphasize_add = app.view.infinite_presets_tab
                            == crate::InfinitePresetTab::Custom
                            && user_presets.is_empty();
                        if compact_icon_button(
                            ui,
                            Icon::Plus,
                            Some("New Preset"),
                            emphasize_add,
                            can_add_preset,
                            t,
                        )
                        .on_hover_text(add_tip)
                        .clicked()
                        {
                            open_new_modal = true;
                        }
                    });
                });

                ui.add_space(6.0);
                let active_tab_idx = match app.view.infinite_presets_tab {
                    crate::InfinitePresetTab::Starter => Some(0),
                    crate::InfinitePresetTab::Custom => Some(1),
                };
                let tab_options = [
                    SwitchOption::new(
                        None,
                        Some("System Themes"),
                        "Fixed built-in studio palettes you can apply anytime",
                        true,
                    ),
                    SwitchOption::new(
                        None,
                        Some("My Presets"),
                        "Your own custom theme presets to create, edit, and delete",
                        true,
                    ),
                ];
                let (clicked_tab, _) = segmented_switch(
                    ui,
                    format!("{switch_id_salt}_presets_tab"),
                    &tab_options,
                    active_tab_idx,
                    SwitchLayout::EqualWidth,
                    t,
                );
                match clicked_tab {
                    Some(0) => app.view.infinite_presets_tab = crate::InfinitePresetTab::Starter,
                    Some(1) => app.view.infinite_presets_tab = crate::InfinitePresetTab::Custom,
                    _ => {}
                }

                ui.add_space(6.0);
                let (visible_presets, editable_rows) = match app.view.infinite_presets_tab {
                    crate::InfinitePresetTab::Starter => (starter_presets.as_slice(), false),
                    crate::InfinitePresetTab::Custom => (user_presets.as_slice(), true),
                };
                if visible_presets.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "No custom presets yet. Click New Preset to pick your own UI color, icon color, button color, and canvas backdrop.",
                            )
                            .size(11.0)
                            .color(t.text_muted),
                        )
                        .wrap(),
                    );
                } else {
                    // Two preview cards per row make each palette easy to compare at a glance.
                    let mut render_grid = |ui: &mut egui::Ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        for pair in visible_presets.chunks(2) {
                            ui.columns(2, |columns| {
                                for (col, preset) in columns.iter_mut().zip(pair.iter()) {
                                    let is_active = preset.matches_active(current, infinite);
                                    match draw_infinite_preset_card(
                                        col,
                                        preset,
                                        is_active,
                                        editable_rows,
                                        t,
                                    ) {
                                        PresetRowAction::Apply => {
                                            apply_preset_id = Some(preset.id.clone());
                                        }
                                        PresetRowAction::Edit if editable_rows => {
                                            edit_preset = Some(preset.clone());
                                        }
                                        PresetRowAction::Delete if editable_rows => {
                                            delete_preset_id = Some(preset.id.clone());
                                        }
                                        _ => {}
                                    }
                                }
                            });
                        }
                    };
                    // Show three full rows (~6 palettes) at once instead of the old
                    // single-column list; the drawer scroll covers any remaining rows.
                    if visible_presets.len() > 4 {
                        egui::ScrollArea::vertical()
                            .id_salt("infinite_theme_presets_grid_scroll")
                            .max_height(330.0)
                            .show(ui, render_grid);
                    } else {
                        render_grid(ui);
                    }
                }

                ui.add_space(5.0);
                let foot_note = if app.view.infinite_presets_tab == crate::InfinitePresetTab::Starter {
                    "System themes are fixed · UI only · documents unchanged"
                } else {
                    "UI only · documents unchanged"
                };
                ui.label(
                    RichText::new(foot_note)
                        .size(10.5)
                        .color(t.text_muted),
                );
            });

        if open_new_modal {
            crate::infinite_preset_modal::open_new(app);
        } else if let Some(preset) = edit_preset {
            crate::infinite_preset_modal::open_edit(app, &preset);
        } else if let Some(del_id) = delete_preset_id {
            let _ = app
                .session
                .execute("theme.deleteInfinitePreset", &json!({ "id": del_id }));
        } else if let Some(apply_id) = apply_preset_id {
            let _ = app
                .session
                .execute("theme.applyInfinitePreset", &json!({ "id": apply_id }));
        }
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
    ui.add(
        egui::Label::new(
            RichText::new(
                "Shifts paper light/dark to match the theme and adjusts ink brightness along its original hue for high contrast without changing exports.",
            )
            .size(11.0)
            .color(t.text_muted),
        )
        .wrap(),
    );

    ui.add_space(10.0);
    let mut sync_theme = app.session.is_sync_theme_enabled();
    let sync_theme_resp = toggle_switch_row(
        ui,
        "settings_sync_theme_switch",
        "Sync theme across devices",
        "Share your Light/Dark mode, Infinite tint, and auto-adapt canvas colors across signed-in devices. Leave off to keep a different theme on this device.",
        &mut sync_theme,
        t,
    );
    if sync_theme_resp.changed() {
        let _ = app.session.execute(
            "sync.setPreferenceSync",
            &json!({ "sync_theme": sync_theme }),
        );
    }
    ui.add(
        egui::Label::new(
            RichText::new(
                "Shares Light/Dark, Infinite tint, and auto-adapt colors with other synced devices.",
            )
            .size(11.0)
            .color(t.text_muted),
        )
        .wrap(),
    );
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
            "Switch the studio workspace between Light, Dark, and custom-colored Infinite themes.",
            t,
        );
        draw_appearance_controls(app, ui, "inspector_theme_switch", t);
    });
}

fn draw_app_scale_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let current_scale = UserStudioConfig::sanitize_ui_scale(app.session.prefs.ui_scale);
    let current_pct = (current_scale * 100.0).round() as i32;
    let is_default = (current_scale - UserStudioConfig::DEFAULT_UI_SCALE).abs() <= 0.005;
    let mut next_scale: Option<f32> = None;

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::ZoomIn,
            "App Scale",
            "Resize interface panels, text, and controls. Also works anytime with Ctrl+Plus, Ctrl+Minus, and Ctrl+0.",
            t,
        );

        let draw_stepper_controls =
            |ui: &mut egui::Ui, next_scale: &mut Option<f32>| {
                let at_min = current_scale <= UserStudioConfig::MIN_UI_SCALE + 0.005;
                if compact_icon_button(ui, Icon::ZoomOut, None, false, !at_min, t)
                    .on_hover_text("Decrease app scale by 10% (Ctrl+Minus)")
                    .clicked()
                {
                    *next_scale = Some(((current_scale - 0.1) * 10.0).round() / 10.0);
                }

                crate::squircle::SquircleFrame::new()
                    .fill(if is_default {
                        t.toolbar_bg
                    } else {
                        t.accent_soft
                    })
                    .stroke(Stroke::new(
                        1.0,
                        if is_default { t.border } else { t.accent },
                    ))
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{current_pct}%"))
                                .size(12.0)
                                .strong()
                                .monospace()
                                .color(if is_default { t.text } else { t.accent }),
                        );
                    });

                let at_max = current_scale >= UserStudioConfig::MAX_UI_SCALE - 0.005;
                if compact_icon_button(ui, Icon::ZoomIn, None, false, !at_max, t)
                    .on_hover_text("Increase app scale by 10% (Ctrl+Plus)")
                    .clicked()
                {
                    *next_scale = Some(((current_scale + 0.1) * 10.0).round() / 10.0);
                }
            };

        if ui.available_width() >= 276.0 {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Current scale").size(12.0).color(t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if compact_icon_button(ui, Icon::Reset, Some("Reset"), false, !is_default, t)
                        .on_hover_text("Reset app scale to 100% (Ctrl+0)")
                        .clicked()
                    {
                        next_scale = Some(UserStudioConfig::DEFAULT_UI_SCALE);
                    }

                    let at_max = current_scale >= UserStudioConfig::MAX_UI_SCALE - 0.005;
                    if compact_icon_button(ui, Icon::ZoomIn, None, false, !at_max, t)
                        .on_hover_text("Increase app scale by 10% (Ctrl+Plus)")
                        .clicked()
                    {
                        next_scale = Some(((current_scale + 0.1) * 10.0).round() / 10.0);
                    }

                    crate::squircle::SquircleFrame::new()
                        .fill(if is_default {
                            t.toolbar_bg
                        } else {
                            t.accent_soft
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if is_default { t.border } else { t.accent },
                        ))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{current_pct}%"))
                                    .size(12.0)
                                    .strong()
                                    .monospace()
                                    .color(if is_default { t.text } else { t.accent }),
                            );
                        });

                    let at_min = current_scale <= UserStudioConfig::MIN_UI_SCALE + 0.005;
                    if compact_icon_button(ui, Icon::ZoomOut, None, false, !at_min, t)
                        .on_hover_text("Decrease app scale by 10% (Ctrl+Minus)")
                        .clicked()
                    {
                        next_scale = Some(((current_scale - 0.1) * 10.0).round() / 10.0);
                    }
                });
            });
        } else {
            ui.label(RichText::new("Current scale").size(12.0).color(t.text));
            ui.add_space(4.0);
            if ui.available_width() >= 192.0 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_stepper_controls(ui, &mut next_scale);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if compact_icon_button(
                            ui,
                            Icon::Reset,
                            Some("Reset"),
                            false,
                            !is_default,
                            t,
                        )
                        .on_hover_text("Reset app scale to 100% (Ctrl+0)")
                        .clicked()
                        {
                            next_scale = Some(UserStudioConfig::DEFAULT_UI_SCALE);
                        }
                    });
                });
            } else {
                crate::theme::studio_wrapped_row(ui, Vec2::new(6.0, 4.0), 28.0, |ui| {
                    draw_stepper_controls(ui, &mut next_scale);
                    if compact_icon_button(ui, Icon::Reset, Some("Reset"), false, !is_default, t)
                        .on_hover_text("Reset app scale to 100% (Ctrl+0)")
                        .clicked()
                    {
                        next_scale = Some(UserStudioConfig::DEFAULT_UI_SCALE);
                    }
                });
            }
        }

        ui.add_space(8.0);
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
            "Check for new official PaperCraft releases and install updates in place.",
            t,
        );

        let draw_accent_pill = |ui: &mut egui::Ui, text: &str| {
            crate::squircle::SquircleFrame::new()
                .fill(t.accent_soft)
                .stroke(Stroke::new(1.0, t.accent))
                .corner_radius(8)
                .inner_margin(Margin::symmetric(7, 3))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(text)
                            .size(10.5)
                            .strong()
                            .color(t.accent),
                    );
                });
        };
        let draw_version_badges = |ui: &mut egui::Ui| {
            crate::squircle::SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(8)
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(papercraft_doc::format_release_version(&current_ver))
                            .size(11.5)
                            .strong()
                            .monospace()
                            .color(t.text),
                    );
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
                ui.label(RichText::new("Installed version").size(12.0).color(t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_version_badges(ui);
                });
            });
        } else {
            ui.label(RichText::new("Installed version").size(12.0).color(t.text));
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
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Checks GitHub Releases quietly when PaperCraft starts. Turn off for completely offline use.",
                )
                .size(11.0)
                .color(t.text_muted),
            )
            .wrap(),
        );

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
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{} Also refreshed automatically whenever PaperCraft updates. Place the app in the permanent folder where you want to keep it.",
                    papercraft_updater::shortcut_architecture_hint()
                ))
                .size(11.0)
                .color(t.text_muted),
            )
            .wrap(),
        );
        if let Some((true, ref msg)) = app.view.desktop_shortcut_feedback {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(msg).size(11.0).color(t.danger_fg)).wrap());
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
        ui.add(egui::Label::new(RichText::new(status_line).size(11.5).color(status_color)).wrap());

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

fn draw_system_info_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    monospace: bool,
    tooltip: Option<&str>,
    t: &Tokens,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let max_label_w = (ui.available_width() - 56.0).clamp(28.0, 140.0);
        ui.scope(|ui| {
            ui.set_max_width(max_label_w);
            ui.add(
                egui::Label::new(RichText::new(label).size(11.5).color(t.text_muted)).truncate(),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut text = RichText::new(value).size(11.5).strong().color(t.text);
            if monospace {
                text = text.monospace();
            }
            let resp = ui.add(egui::Label::new(text).truncate());
            if let Some(tip) = tooltip {
                resp.on_hover_text(tip);
            }
        });
    });
}

fn system_platform_label() -> String {
    #[cfg(target_os = "android")]
    {
        "Android".to_string()
    }
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    {
        papercraft_updater::current_platform_label()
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
        if let Some(dir) = app.session.library_dir() {
            let full = dir.display().to_string();
            let short = dir
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map_or_else(|| full.clone(), ToString::to_string);
            (short, Some(full))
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
            "Installed build, runtime environment, and workspace storage details.",
            t,
        );

        crate::squircle::SquircleFrame::new()
            .fill(t.panel_bg)
            .corner_radius(10)
            .inner_margin(Margin::symmetric(10, 8))
            .stroke(Stroke::new(1.0, t.border))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 5.0;
                draw_system_info_row(
                    ui,
                    "Version",
                    &version,
                    true,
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
                    true,
                    Some(crate::display_version_tooltip()),
                    t,
                );
                draw_system_info_row(ui, "Platform", &platform, false, None, t);
                draw_system_info_row(ui, "Renderer", renderer, false, None, t);
                draw_system_info_row(
                    ui,
                    "Workspace",
                    &workspace,
                    false,
                    workspace_tip.as_deref(),
                    t,
                );
                draw_system_info_row(ui, "Notebooks", &notebooks, false, None, t);
                draw_system_info_row(ui, "Storage", &storage, true, storage_tip.as_deref(), t);
                if let Some(status) = app.web_storage_status.as_ref()
                    && let Some((usage_text, usage_tip)) = web_storage_usage_row(status)
                {
                    draw_system_info_row(
                        ui,
                        "Storage Used",
                        &usage_text,
                        true,
                        usage_tip.as_deref(),
                        t,
                    );
                }
            });
        if let Some(quota_note) = app
            .web_storage_status
            .as_ref()
            .and_then(web_storage_quota_explanation)
        {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(RichText::new(quota_note).size(10.5).color(t.text_muted)).wrap(),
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
                        .size(11.0)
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
                        .size(10.5)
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
            "Choose which screen edge holds the toolbar and open notebook tabs. Sidebars automatically open from the matching side.",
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
        let mut sync_toolbar = app.session.is_sync_toolbar_position_enabled();
        let sync_toolbar_resp = toggle_switch_row(
            ui,
            "settings_sync_toolbar_position_switch",
            "Sync toolbar position across devices",
            "Share your chosen toolbar edge (Top, Bottom, Left, Right) across signed-in devices. Leave off to keep a different layout on this device, such as Left on phones.",
            &mut sync_toolbar,
            t,
        );
        if sync_toolbar_resp.changed() {
            let _ = app.session.execute(
                "sync.setPreferenceSync",
                &json!({ "sync_toolbar_position": sync_toolbar }),
            );
        }
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Shares your docked toolbar edge with other synced devices.",
                )
                .size(11.0)
                .color(t.text_muted),
            )
            .wrap(),
        );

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
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Smoothly hides the editor toolbar while writing; hover with a mouse or stylus, or click its edge handle, to reveal it.",
                )
                .size(11.0)
                .color(t.text_muted),
            )
            .wrap(),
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

pub(crate) fn draw_system_tab_contents(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_system_info_card(app, ui, t);
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    {
        ui.add_space(8.0);
        draw_app_updates_card(app, ui, t);
    }
}

fn draw_settings_header(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let show_close = crate::safe_viewport_rect(app, ui.ctx()).width() < 540.0;
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        paint_icon(ui.painter(), ir, Icon::Settings, t.accent_icon_fg());
        ui.label(RichText::new("Settings").size(17.0).strong().color(t.text));
        if show_close {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if compact_icon_button(ui, Icon::Close, None, false, true, t)
                    .on_hover_text("Close Settings sidebar")
                    .clicked()
                {
                    app.view.inspector_open = false;
                }
            });
        }
    });
    ui.add(
        egui::Label::new(
            RichText::new("Hardware stylus shortcuts, studio appearance, and system info.")
                .size(11.5)
                .color(t.text_muted),
        )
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
                let shadow_alpha = ((if t.is_dark { 64.0 } else { 32.0 }) * reveal).round() as u8;
                if shadow_alpha > 0 {
                    let edge_shadow = match edge {
                        crate::icons::SidebarEdge::Right => Rect::from_min_max(
                            pos2((rect.right() - 6.0).max(rect.left()), rect.top()),
                            rect.max,
                        ),
                        crate::icons::SidebarEdge::Left => Rect::from_min_max(
                            rect.min,
                            pos2((rect.left() + 6.0).min(rect.right()), rect.bottom()),
                        ),
                    };
                    ui.painter().rect_filled(
                        edge_shadow,
                        0.0,
                        egui::Color32::from_black_alpha(shadow_alpha),
                    );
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
                "Orange Dark",
                "Asuka",
                "Discord Dark",
                "Spotify Dark",
                "Nord",
                "Dracula",
                "Solarized Light",
                "Notion Light",
                "Sakura Mist",
                "Peach Blush",
                "Honey Latte",
                "Sage Mint",
                "Dusty Aqua",
                "Periwinkle",
                "Lilac Cloud",
                "Dusty Mauve",
                "Vivid Crimson",
                "Coral Flame",
                "Tangerine Pop",
                "Emerald Fresh",
                "Electric Teal",
                "Cobalt Azure",
                "Vivid Violet",
                "Magenta Pop",
                "Twilight Indigo",
                "Synthwave",
                "Emerald Canopy",
                "Sunset Ember",
                "Berry Pop",
                "Lagoon Teal",
                "Espresso Gold",
                "Cyber Lime",
                "Rose Quartz Dark",
                "Mint Cloud Dark",
                "Lilac Haze Dark",
                "Neon Coral",
            ]
        );
        let orange_row_r = find_text_rect_in_shapes(shapes_inf, "Orange Dark")
            .expect("first curated starter preset Orange Dark");
        assert!(find_text_rect_in_shapes(shapes_inf, "Asuka").is_some());
        assert!(find_text_rect_in_shapes(shapes_inf, "Discord Dark").is_some());
        assert!(find_text_rect_in_shapes(shapes_inf, "Spotify Dark").is_some());

        // Scroll the fixed System Themes list down to reveal mid palettes and new colorful themes.
        let mut scroll_in = base_input();
        scroll_in
            .events
            .push(egui::Event::PointerMoved(orange_row_r.center()));
        scroll_in.events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -320.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run_editor_frame(ctx, app, scroll_in, time_s);
        let shapes_scrolled = run_editor_frame(ctx, app, base_input(), time_s);
        for lower in ["Dracula", "Solarized Light", "Notion Light"] {
            assert!(
                find_text_rect_in_shapes(&shapes_scrolled, lower).is_some(),
                "curated starter preset `{lower}` should be visible after scrolling"
            );
        }
        let scroll_anchor = orange_row_r.center();
        let mut shapes_bottom = shapes_scrolled.clone();
        for _ in 0..16 {
            if find_text_rect_in_shapes(&shapes_bottom, "Neon Coral").is_some() {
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
        for colorful in ["Lilac Haze Dark", "Neon Coral"] {
            assert!(
                find_text_rect_in_shapes(&shapes_bottom, colorful).is_some(),
                "colorful starter preset `{colorful}` should be visible after scrolling to bottom"
            );
        }
        // Scroll back to the top so subsequent assertions start from row 0.
        let mut shapes_after = shapes_bottom.clone();
        for _ in 0..18 {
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

    fn assert_infinite_sidebar_opens_preset_modal(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time_s: &mut f64,
    ) {
        let _ = run_editor_frame(ctx, app, base_input(), time_s);
        let shapes_off = run_editor_frame(ctx, app, base_input(), time_s);

        let light_switch_r = find_exact_text_rect_in_shapes(&shapes_off, "Light")
            .expect("3-way switch should render Light label");
        let dark_switch_r = find_exact_text_rect_in_shapes(&shapes_off, "Dark")
            .expect("3-way switch should render Dark label");
        let infinite_r = find_exact_text_rect_in_shapes(&shapes_off, "Infinite")
            .expect("3-way switch should render Infinite label");
        let auto_adapt_r =
            find_text_rect_in_shapes(&shapes_off, "Auto-adapt canvas colors to theme")
                .expect("Auto-adapt switch should render on Appearance tab");

        assert!(
            (light_switch_r.center().y - dark_switch_r.center().y).abs() <= 2.5
                && (dark_switch_r.center().y - infinite_r.center().y).abs() <= 2.5
                && light_switch_r.right() < dark_switch_r.left()
                && dark_switch_r.right() < infinite_r.left()
                && infinite_r.bottom() < auto_adapt_r.top()
        );
        assert!(find_text_rect_in_shapes(&shapes_off, "Theme Presets").is_none());

        // Select Infinite -> sidebar shows Starter Presets tab (fixed built-in presets) and My Presets tab + New Preset button.
        let shapes_inf = click_at(ctx, app, infinite_r.center(), time_s);
        assert!(app.session.prefs.infinite_theme.enabled);
        assert!(app.session.prefs.infinite_theme_presets.is_empty());
        assert_eq!(
            app.view.infinite_presets_tab,
            crate::InfinitePresetTab::Starter
        );
        assert!(find_text_rect_in_shapes(&shapes_inf, "Theme Presets").is_some());
        assert!(find_text_rect_in_shapes(&shapes_inf, "System Themes").is_some());
        assert!(find_text_rect_in_shapes(&shapes_inf, "Surface tint").is_none());
        let shapes_after = assert_curated_starter_list_renders(ctx, app, &shapes_inf, time_s);
        let my_presets_tab_r = find_text_rect_in_shapes(&shapes_after, "My Presets")
            .expect("My Presets switch tab inside Infinite sidebar");

        // Switching to My Presets starts empty with guidance, while Starter Presets remain read-only.
        let shapes_my_empty = click_at(ctx, app, my_presets_tab_r.center(), time_s);
        assert_eq!(
            app.view.infinite_presets_tab,
            crate::InfinitePresetTab::Custom
        );
        assert!(find_text_rect_in_shapes(&shapes_my_empty, "No custom presets yet").is_some());

        let new_preset_r = find_text_rect_in_shapes(&shapes_my_empty, "New Preset")
            .expect("New Preset button inside Infinite sidebar");

        // Clicking New Preset opens the centered InfinitePresetEditor modal with UI Color, direct Icon Color, and Auto-contrast.
        let shapes_modal = click_at(ctx, app, new_preset_r.center(), time_s);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::InfinitePresetEditor)
        );
        assert!(find_text_rect_in_shapes(&shapes_modal, "New Theme Preset").is_some());
        assert!(find_text_rect_in_shapes(&shapes_modal, "UI Color").is_some());
        assert!(find_text_rect_in_shapes(&shapes_modal, "Icon Color").is_some());
        assert!(find_text_rect_in_shapes(&shapes_modal, "Buttons").is_some());
        assert!(find_text_rect_in_shapes(&shapes_modal, "Canvas").is_some());
        assert!(find_text_rect_in_shapes(&shapes_modal, "Surface tint").is_none());
        assert!(find_text_rect_in_shapes(&shapes_modal, "Auto-contrast").is_some());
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

        let icon_tab_r = find_text_rect_in_shapes(&shapes_light_mode, "Icon Color")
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
        click_at(ctx, app, save_r.center(), time_s)
    }

    fn assert_saved_preset_preserves_ink(
        app: &PaperCraftApp,
        shapes_saved: &[egui::epaint::ClippedShape],
        forest_backdrop: egui::Color32,
        stroke_id: papercraft_doc::StrokeId,
        green: Color,
    ) {
        assert_eq!(app.view.active_modal, None);
        assert_eq!(
            app.view.infinite_presets_tab,
            crate::InfinitePresetTab::Custom
        );
        assert_eq!(app.session.prefs.infinite_theme_presets.len(), 1);
        let saved = app.session.prefs.infinite_theme_presets.last().unwrap();
        assert_eq!(saved.name, "Ocean Daylight");
        assert_eq!(saved.base_theme, UiTheme::Light);
        assert!(!saved.auto_contrast);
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
        assert!((app.session.prefs.infinite_theme.tint_intensity - 0.0).abs() < 1e-6);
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

        // Open New Preset modal, change live preview to Light + custom canvas backdrop, then click Cancel -> cleanly rolls back.
        let new_btn2 = find_text_rect_in_shapes(&shapes_switched, "New Preset").unwrap();
        let shapes_modal2 = click_at(ctx, app, new_btn2.center(), time_s);
        let modal_lights2 = find_all_text_rects_in_shapes(&shapes_modal2, "Light");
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

        let cancel_r = find_text_rect_in_shapes(&shapes_preview_canvas, "Cancel")
            .expect("Cancel button in modal footer");
        let shapes_canceled = click_at(ctx, app, cancel_r.center(), time_s);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.prefs.theme, UiTheme::Dark);
        assert_eq!(
            app.session
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#282A36".to_string())
        );
        assert_eq!(app.session.prefs.infinite_theme_presets.len(), 1);

        // Switch to My Presets and verify custom preset can be edited/deleted via row actions.
        let my_tab_r2 = find_text_rect_in_shapes(&shapes_canceled, "My Presets")
            .expect("My Presets tab button");
        let shapes_my_list = click_at(ctx, app, my_tab_r2.center(), time_s);
        assert!(find_text_rect_in_shapes(&shapes_my_list, "Ocean Daylight").is_some());

        // Auto-adapt and Sync theme toggles remain visible below.
        assert!(
            find_text_rect_in_shapes(&shapes_my_list, "Auto-adapt canvas colors to theme")
                .is_some()
        );
        assert!(find_text_rect_in_shapes(&shapes_my_list, "Sync theme across devices").is_some());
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
        assert!(app_texts.contains("Dark"));
        assert!(app_texts.contains("Infinite"));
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
        let reset_pos = find_text_center(&shapes, "Reset").expect("Reset button");

        for (pressed, t) in [(true, 0.35), (false, 0.39)] {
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
                            && bounds.height() <= 64.0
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
        let base_none_sub = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &baseline,
            "Native cursor / system stylus hover",
        )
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
                let none_sub = auto_contrast_ui_tests::find_text_rect_in_shapes(
                    shapes,
                    "Native cursor / system stylus hover",
                )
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

        // On Home, right drawer shows Profile & Settings (Profile, Sync, Appearance, System) without Pen.
        app.view.screen = crate::AppScreen::Home;
        app.view.account.profile_section = crate::account_modal::ProfileSection::Accounts;
        let _ = render_once(&ctx, &mut app, 0.02);
        let home_texts = render_once(&ctx, &mut app, 0.25);
        assert!(home_texts.contains("Profile & Settings"), "{home_texts}");
        assert!(home_texts.lines().any(|line| line == "Profile"));
        assert!(home_texts.lines().any(|line| line == "Sync"));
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

    #[test]
    fn appearance_sync_switches_render_and_toggle_preference_sync_options() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        assert!(!app.session.is_sync_theme_enabled());
        assert!(!app.session.is_sync_toolbar_position_enabled());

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
        let theme_sync_pos = find_text_center(&shapes, "Sync theme across devices")
            .expect("Sync theme switch inside Appearance card");
        let toolbar_heading_pos =
            find_text_center(&shapes, "Toolbar Position").expect("Toolbar Position heading");
        let toolbar_sync_pos = find_text_center(&shapes, "Sync toolbar position across devices")
            .expect("Sync toolbar position switch inside Toolbar Position card");
        let scale_heading_pos = find_text_center(&shapes, "App Scale").expect("App Scale heading");

        assert!(
            theme_sync_pos.y < toolbar_heading_pos.y,
            "Sync theme switch must sit inside Appearance card above Toolbar Position"
        );
        assert!(
            toolbar_sync_pos.y > toolbar_heading_pos.y && toolbar_sync_pos.y < scale_heading_pos.y,
            "Sync toolbar switch must sit inside Toolbar Position card above App Scale"
        );

        let shapes_theme_on = click_tall(&ctx, &mut app, theme_sync_pos, &mut time_s);
        assert!(app.session.is_sync_theme_enabled());
        assert!(!app.session.is_sync_toolbar_position_enabled());

        let toolbar_sync_pos2 =
            find_text_center(&shapes_theme_on, "Sync toolbar position across devices")
                .expect("Sync toolbar switch still visible");
        let shapes_both_on = click_tall(&ctx, &mut app, toolbar_sync_pos2, &mut time_s);
        assert!(app.session.is_sync_theme_enabled());
        assert!(app.session.is_sync_toolbar_position_enabled());

        let theme_sync_pos2 = find_text_center(&shapes_both_on, "Sync theme across devices")
            .expect("Sync theme switch still visible");
        let _ = click_tall(&ctx, &mut app, theme_sync_pos2, &mut time_s);
        assert!(!app.session.is_sync_theme_enabled());
        assert!(app.session.is_sync_toolbar_position_enabled());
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
        let shapes =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, phone_input(), &mut time_s);

        let presets_hdr_r =
            auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Theme Presets")
                .expect("Infinite Theme Presets header");
        let new_preset_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "New Preset")
            .expect("Infinite New Preset button");
        let hint_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes,
            "UI only · documents unchanged",
        )
        .expect("Infinite hint text");
        let first_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Orange Dark")
            .expect("first preset in the preview grid");
        let second_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Asuka")
            .expect("second preset in the preview grid");

        let panel_span = hint_r.bottom() - presets_hdr_r.top();
        assert!(
            (presets_hdr_r.center().y - new_preset_r.center().y).abs() <= 8.0,
            "Theme Presets header and New Preset button should align on the same row"
        );
        assert!(
            (330.0..=460.0).contains(&panel_span),
            "Infinite preset grid should be tall enough to show several palettes at 360px (span={panel_span:.1})"
        );
        assert!(
            (first_r.center().y - second_r.center().y).abs() <= 2.0
                && first_r.right() < second_r.left(),
            "presets should render as two cards per row ({first_r:?}, {second_r:?})"
        );

        // The auto-adapt and sync switches now sit just below the taller grid; the
        // drawer scrolls down so both stay reachable on a narrow phone viewport.
        let mut scroll_input = phone_input();
        scroll_input
            .events
            .push(egui::Event::PointerMoved(presets_hdr_r.center()));
        scroll_input.events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -520.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, scroll_input, &mut time_s);
        let scrolled =
            auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, phone_input(), &mut time_s);
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(
                &scrolled,
                "Auto-adapt canvas colors to theme"
            )
            .is_some(),
            "Auto-adapt switch must stay reachable by scrolling the settings drawer"
        );
        assert!(
            auto_contrast_ui_tests::find_text_rect_in_shapes(
                &scrolled,
                "Sync theme across devices"
            )
            .is_some(),
            "Sync theme switch must stay reachable by scrolling the settings drawer"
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
            let _ =
                auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, wide_input(), &mut time_s);
            let shapes =
                auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, wide_input(), &mut time_s);

            let panel_left_min = 1440.0 - DEFAULT_INSPECTOR_WIDTH;
            let settings_r =
                auto_contrast_ui_tests::find_exact_text_rect_in_shapes(&shapes, "Settings")
                    .expect("Settings title");
            let subtitle_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes,
                "Hardware stylus shortcuts, studio appearance, and system info.",
            )
            .expect("Settings subtitle");
            let presets_hdr_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Theme Presets")
                    .expect("Theme Presets header must not truncate to ellipsis");
            let new_preset_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "New Preset")
                    .expect("New Preset button must fit cleanly");
            let starter_tab_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "System Themes")
                    .expect("System Themes tab must fit cleanly");
            let my_tab_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "My Presets")
                .expect("My Presets tab must fit cleanly");
            let starter_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Orange Dark")
                    .expect("Starter preset Orange Dark");
            let hint_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes,
                "UI only · documents unchanged",
            )
            .expect("Infinite hint text");
            let auto_adapt_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes,
                "Auto-adapt canvas colors to theme",
            )
            .expect("Auto-adapt toggle");

            for (label, rect) in [
                ("Settings", settings_r),
                ("subtitle", subtitle_r),
                ("Theme Presets", presets_hdr_r),
                ("New Preset", new_preset_r),
                ("System Themes", starter_tab_r),
                ("My Presets", my_tab_r),
                ("Orange Dark", starter_r),
                ("Infinite hint", hint_r),
                ("Auto-adapt", auto_adapt_r),
            ] {
                assert!(
                    rect.left() >= panel_left_min + 8.0 && rect.right() <= 1440.0 - 4.0,
                    "{theme} {hex}: {label} rect {rect:?} overflowed right panel bounds [{panel_left_min}..1440]"
                );
            }
            assert!(
                presets_hdr_r.right() < new_preset_r.left(),
                "{theme} {hex}: Theme Presets label {presets_hdr_r:?} should sit to the left of New Preset button {new_preset_r:?}"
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
        let _ = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, input(), &mut time_s);
        let shapes = auto_contrast_ui_tests::run_editor_frame(&ctx, &mut app, input(), &mut time_s);

        fn has_preview_well(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32) -> bool {
            fn visit(shape: &egui::Shape, fill: egui::Color32) -> bool {
                match shape {
                    egui::Shape::Rect(r)
                        if r.fill == fill && (60.0..=64.0).contains(&r.rect.height()) =>
                    {
                        true
                    }
                    egui::Shape::Vec(items) => items.iter().any(|s| visit(s, fill)),
                    _ => false,
                }
            }
            shapes.iter().any(|cs| visit(&cs.shape, fill))
        }

        // Each card's mock studio is painted from that preset's own tokens, not from
        // the theme currently applied to the app.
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
}

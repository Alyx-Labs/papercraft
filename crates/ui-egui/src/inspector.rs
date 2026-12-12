//! Dedicated minimalist Settings drawer: Pen stylus shortcuts, studio appearance, and system info.

use egui::{
    CornerRadius, FontId, Frame, Margin, Mesh, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    Vec2, pos2,
};
use papercraft_color::Color;
use papercraft_doc::{
    InfiniteThemeConfig, MAX_INFINITE_PRESET_NAME_LEN, MAX_INFINITE_THEME_PRESETS, PenKind,
    PenSettings, StylusButtonAction, StylusButtonConfig, ToolbarPosition, UserStudioConfig,
};
use serde_json::json;

use crate::color_picker::{paint_hue_bar_picker, paint_sv_square_picker};
use crate::icons::{
    Icon, SquareButtonSpec, SwitchLayout, SwitchOption, compact_icon_button, icon_button,
    paint_icon, section_card_header, segmented_switch, sized_borderless_icon_button,
    toggle_switch_row,
};
use crate::theme::{Tokens, to_color32};
use crate::toolbar::swatch_hairline_divider;
use crate::{PaperCraftApp, SettingsTab};

pub(crate) fn card_frame(t: &Tokens) -> Frame {
    Frame::new()
        .fill(t.field_bg)
        .corner_radius(CornerRadius::same(8))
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
    let fill = if spec.active {
        t.accent_soft
    } else {
        t.panel_bg
    };
    let border = if spec.active { t.accent } else { t.border };
    let stroke_w = if spec.active { 1.5 } else { 1.0 };
    let title_color = if spec.active { t.accent } else { t.text };
    let badge_label = if spec.active {
        spec.active_badge
    } else {
        spec.idle_badge
    };
    let badge_bg = if spec.active {
        t.accent.gamma_multiply(0.16)
    } else {
        t.field_bg
    };
    let badge_border = if spec.active {
        t.accent.gamma_multiply(0.45)
    } else {
        t.border
    };
    let badge_fg = if spec.active { t.accent } else { t.text_muted };

    let mut chosen = None;
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(stroke_w, border))
        .corner_radius(CornerRadius::same(7))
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

        Frame::new()
            .fill(t.panel_bg)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(7))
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

        Frame::new()
            .fill(t.success_bg)
            .stroke(Stroke::new(1.0, t.success_border))
            .corner_radius(CornerRadius::same(7))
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

#[derive(Clone, Copy, Default)]
struct InfiniteSliderDragState {
    active: bool,
    needs_persist: bool,
}

#[derive(Clone, Copy)]
enum InfiniteSliderKind {
    TintIntensity {
        base_theme: papercraft_doc::UiTheme,
        target_color: Color,
    },
}

struct InfiniteSliderSpec<'a> {
    id_salt: &'a str,
    label: &'a str,
    min: f32,
    max: f32,
    default_value: f32,
    current: f32,
    unit_suffix: &'a str,
    baseline_mark: Option<f32>,
    tooltip_prefix: &'a str,
    kind: InfiniteSliderKind,
}

impl InfiniteSliderSpec<'_> {
    fn sample_color(&self, value: f32) -> egui::Color32 {
        let InfiniteSliderKind::TintIntensity {
            base_theme,
            target_color,
        } = self.kind;
        let frac = ((value - self.min) / (self.max - self.min).max(1.0)).clamp(0.0, 1.0);
        let neutral = match base_theme {
            papercraft_doc::UiTheme::Light => egui::Color32::from_rgb(0xE6, 0xE9, 0xEE),
            papercraft_doc::UiTheme::Dark => egui::Color32::from_rgb(0x26, 0x29, 0x2E),
        };
        crate::motion::lerp_color(neutral, to_color32(target_color), frac)
    }
}

const INFINITE_THEME_PRESETS: &[(&str, &str)] = &[
    ("Ocean Teal", "#245F7C"),
    ("Cobalt Blue", "#2563EB"),
    ("Indigo", "#6366F1"),
    ("Orchid Plum", "#9333EA"),
    ("Crimson Rose", "#E11D48"),
    ("Terracotta", "#D97706"),
    ("Emerald", "#059669"),
    ("Slate Graphite", "#475569"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum InfinitePickerMode {
    Closed,
    DirectColor,
    PresetEditor { editing_id: Option<String> },
}

#[derive(Clone, Debug)]
struct InfiniteColorDraftState {
    hsv: [f32; 3],
    hex_draft: String,
    name_draft: String,
    picker_mode: InfinitePickerMode,
    previous_custom_color: Option<Color>,
    focus_name_pending: bool,
    synced_rgb: [u8; 3],
    direct_drag_pending_persist: bool,
    icon_picker_open: bool,
    icon_hsv: [f32; 3],
    icon_hex_draft: String,
    icon_synced_rgb: [u8; 3],
    icon_drag_pending_persist: bool,
}

impl InfiniteColorDraftState {
    fn sync_theme_color(&mut self, c: Color) {
        let opaque = c.sanitized().with_alpha(1.0);
        let [r, g, b, _] = opaque.to_rgba8();
        self.hsv = opaque.to_hsv();
        self.hex_draft = opaque.to_hex();
        self.synced_rgb = [r, g, b];
    }

    fn sync_icon_color(&mut self, c: Color) {
        let opaque = c.sanitized().with_alpha(1.0);
        let [r, g, b, _] = opaque.to_rgba8();
        self.icon_hsv = opaque.to_hsv();
        self.icon_hex_draft = opaque.to_hex();
        self.icon_synced_rgb = [r, g, b];
    }
}

fn color_same_rgb(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 0.02 && (a.g - b.g).abs() < 0.02 && (a.b - b.b).abs() < 0.02
}

fn infinite_chip_button(
    ui: &mut egui::Ui,
    swatch: Option<Color>,
    label: &str,
    active: bool,
    monospace: bool,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let font = if monospace {
        FontId::monospace(11.0)
    } else {
        FontId::proportional(11.0)
    };
    let text_col = if active { t.accent } else { t.text_muted };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, text_col);
    let pad_x = 7.0;
    let swatch_w = if swatch.is_some() { 13.0 } else { 0.0 };
    let size = Vec2::new(
        (galley.size().x + pad_x * 2.0 + swatch_w).ceil().max(26.0),
        22.0,
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let base_fill = if active { t.accent_soft } else { t.toolbar_bg };
        let fill = crate::motion::lerp_color(base_fill, t.field_bg, hover_t * 0.65);
        let base_border = if active { t.accent } else { t.border };
        let border = crate::motion::lerp_color(base_border, t.accent, hover_t * 0.55);
        p.rect(
            rect,
            CornerRadius::same(5),
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let mut text_left = rect.left() + pad_x;
        if let Some(col) = swatch {
            let clean = col.sanitized().with_alpha(1.0);
            let dot = Rect::from_min_size(
                pos2(text_left, rect.center().y - 4.5),
                Vec2::splat(9.0),
            );
            p.rect_filled(dot, CornerRadius::same(2), to_color32(clean));
            p.rect_stroke(
                dot,
                CornerRadius::same(2),
                Stroke::new(0.8, t.border),
                StrokeKind::Inside,
            );
            text_left += swatch_w;
        }
        let draw_col = crate::motion::lerp_color(text_col, t.text, hover_t * 0.45);
        p.galley_with_override_text_color(
            pos2(text_left, rect.center().y - galley.size().y * 0.5),
            galley,
            draw_col,
        );
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn draw_sv_hue_hex_picker(
    ui: &mut egui::Ui,
    hex_input_id: egui::Id,
    hsv: &mut [f32; 3],
    hex_draft: &mut String,
    synced_rgb: &mut [u8; 3],
    t: &Tokens,
) -> (Option<Color>, bool) {
    let mut sv_hue_changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let sv_w = (ui.available_width() - 28.0).max(88.0);
        sv_hue_changed |= paint_sv_square_picker(ui, Vec2::new(sv_w, 74.0), hsv, t);
        sv_hue_changed |= paint_hue_bar_picker(ui, Vec2::new(16.0, 74.0), true, &mut hsv[0], t);
    });

    let mut picked_out = None;
    if sv_hue_changed {
        let picked = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0);
        let [r, g, b, _] = picked.to_rgba8();
        *hex_draft = picked.to_hex();
        *synced_rgb = [r, g, b];
        picked_out = Some(picked);
    }

    ui.add_space(6.0);
    let mut hex_changed = false;
    ui.horizontal(|ui| {
        ui.set_height(24.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        let swatch_now = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0);
        let (swatch_rect, _) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
        ui.painter()
            .rect_filled(swatch_rect, CornerRadius::same(5), to_color32(swatch_now));
        ui.painter().rect_stroke(
            swatch_rect,
            CornerRadius::same(5),
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );

        crate::theme::studio_row_label(
            ui,
            RichText::new("Hex").size(11.5).color(t.text_muted),
            24.0,
        );
        let hex_resp = ui.add_sized(
            [76.0, 24.0],
            egui::TextEdit::singleline(hex_draft)
                .id(hex_input_id)
                .desired_width(72.0)
                .char_limit(7)
                .font(egui::TextStyle::Monospace)
                .margin(Margin::symmetric(6, 2))
                .align(egui::Align2::LEFT_CENTER),
        );
        crate::record_text_edit_snapshot(ui.ctx(), &hex_resp, hex_draft, false, false);
        if hex_resp.changed()
            && let Some(parsed) = Color::from_hex(hex_draft.trim())
        {
            let opaque = parsed.with_alpha(1.0);
            let [r, g, b, _] = opaque.to_rgba8();
            *hsv = opaque.to_hsv();
            *synced_rgb = [r, g, b];
            picked_out = Some(opaque);
            hex_changed = true;
        }
        if hex_resp.lost_focus() {
            *hex_draft = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0).to_hex();
        }
    });

    (picked_out, hex_changed)
}

fn infinite_checkbox_row(
    ui: &mut egui::Ui,
    checked: bool,
    label: &str,
    subtitle: &str,
    t: &Tokens,
) -> egui::Response {
    let outer = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (box_rect, box_resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            box_resp.id.with("hov"),
            box_resp.hovered(),
        );
        if ui.is_rect_visible(box_rect) {
            let p = ui.painter();
            let fill = if checked {
                crate::motion::lerp_color(t.accent, t.accent_hover, hover_t)
            } else {
                crate::motion::lerp_color(t.field_bg, t.toolbar_bg, hover_t)
            };
            let border = if checked {
                t.accent
            } else {
                crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.75), hover_t)
            };
            p.rect(
                box_rect,
                CornerRadius::same(4),
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            if checked {
                let check_rect = Rect::from_center_size(box_rect.center(), Vec2::splat(11.5));
                paint_icon(p, check_rect, Icon::Check, t.on_accent);
            }
        }
        let lbl_resp = ui.add(
            egui::Label::new(RichText::new(label).size(11.8).color(t.text))
                .sense(Sense::click())
                .wrap(),
        );
        box_resp.union(lbl_resp)
    });
    let resp = outer
        .inner
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(subtitle);
    ui.add(egui::Label::new(RichText::new(subtitle).size(10.2).color(t.text_muted)).wrap());
    resp
}

fn infinite_preset_square_tile(
    ui: &mut egui::Ui,
    size: Vec2,
    c: Color,
    selected: bool,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered() && !selected);
    let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);
    let active_t = hover_t.max(select_t);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let clean = c.sanitized().with_alpha(1.0);
        let tile_rect = rect.shrink(2.0);
        p.rect_filled(tile_rect, CornerRadius::same(6), to_color32(clean));

        let rim = if t.is_dark {
            egui::Color32::from_white_alpha(44)
        } else {
            egui::Color32::from_black_alpha(32)
        };
        p.rect_stroke(
            tile_rect,
            CornerRadius::same(6),
            Stroke::new(1.0, rim),
            StrokeKind::Inside,
        );

        if active_t > 0.01 {
            let hover_c = if t.is_dark { t.text } else { t.text_muted };
            let outer_c =
                crate::motion::lerp_color(hover_c, t.accent, select_t).gamma_multiply(active_t);
            let outer_w = crate::motion::lerp_f32(1.3, 2.0, select_t);
            p.rect_stroke(
                rect.shrink(0.5),
                CornerRadius::same(7),
                Stroke::new(outer_w, outer_c),
                StrokeKind::Inside,
            );
        }

        if select_t > 0.05 {
            let lum = 0.2126 * clean.r + 0.7152 * clean.g + 0.0722 * clean.b;
            let dot_col = if lum > 0.52 {
                egui::Color32::from_rgba_unmultiplied(0x14, 0x19, 0x23, (220.0 * select_t) as u8)
            } else {
                egui::Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, (235.0 * select_t) as u8)
            };
            p.circle_filled(tile_rect.center(), 2.5, dot_col);
        }
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn add_infinite_preset_square_tile(
    ui: &mut egui::Ui,
    size: Vec2,
    enabled: bool,
    open: bool,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered() && enabled);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let tile_rect = rect.shrink(2.0);
        let fill = if open {
            t.accent_soft
        } else if enabled {
            crate::motion::lerp_color(t.toolbar_bg, t.field_bg, hover_t)
        } else {
            t.toolbar_bg.gamma_multiply(0.6)
        };
        let border_col = if open {
            t.accent
        } else if enabled {
            crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.75), hover_t)
        } else {
            t.border.gamma_multiply(0.5)
        };
        let icon_col = if open {
            t.accent
        } else if enabled {
            crate::motion::lerp_color(t.text_muted, t.text, hover_t)
        } else {
            t.text_muted.gamma_multiply(0.45)
        };
        p.rect(
            tile_rect,
            CornerRadius::same(6),
            fill,
            Stroke::new(if open { 1.5 } else { 1.0 }, border_col),
            StrokeKind::Inside,
        );
        let icon_rect = Rect::from_center_size(tile_rect.center(), Vec2::splat(13.0));
        paint_icon(p, icon_rect, Icon::Plus, icon_col);
    }

    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tooltip)
}

fn active_infinite_seed_color(
    theme: papercraft_doc::UiTheme,
    infinite: InfiniteThemeConfig,
) -> Color {
    let clean = infinite.sanitized();
    if let Some(c) = clean.custom_color {
        return c;
    }
    let base = Tokens::for_theme(theme);
    let base_c32 = if base.is_dark {
        base.accent
    } else {
        base.header_bg
    };
    let shifted = if clean.is_customized() {
        crate::theme::apply_hue_saturation(base_c32, clean.hue_degrees, clean.saturation_percent)
    } else {
        base_c32
    };
    let [r, g, b, _] = shifted.to_srgba_unmultiplied();
    Color::from_rgba8(r, g, b, 255)
}

fn update_infinite_slider_drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    drag_id: egui::Id,
    clean_cur: f32,
    spec: &InfiniteSliderSpec<'_>,
    travel_x: (f32, f32),
) -> Option<(f32, bool)> {
    let (travel_min_x, travel_w) = travel_x;
    let span = (spec.max - spec.min).max(1.0);
    let pos_to_val = |pos: Pos2| -> f32 {
        let frac = ((pos.x - travel_min_x) / travel_w).clamp(0.0, 1.0);
        (spec.min + frac * span).round().clamp(spec.min, spec.max)
    };
    let mut state = ui
        .ctx()
        .data(|d| d.get_temp::<InfiniteSliderDragState>(drag_id))
        .unwrap_or_default();
    let pointer_pos = resp
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.interact_pos()));
    let mut emission = None;

    if resp.dragged_by(egui::PointerButton::Primary) {
        state.active = true;
        if let Some(pos) = pointer_pos {
            let next = pos_to_val(pos);
            if (next - clean_cur).abs() >= 0.5 {
                state.needs_persist = true;
                emission = Some((next, false));
            }
        }
    } else if state.active {
        let final_val = pointer_pos.map(pos_to_val).unwrap_or(clean_cur);
        if state.needs_persist || (final_val - clean_cur).abs() >= 0.5 {
            emission = Some((final_val, true));
        }
        state = InfiniteSliderDragState::default();
    } else if resp.clicked_by(egui::PointerButton::Primary)
        && let Some(pos) = pointer_pos
    {
        let next = pos_to_val(pos);
        if (next - clean_cur).abs() >= 0.5 {
            emission = Some((next, true));
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, state));
    emission
}

fn paint_infinite_slider_readout(
    ctx: &egui::Context,
    id: egui::Id,
    thumb_center: Pos2,
    label: &str,
    t: &Tokens,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    let galley = painter.layout_no_wrap(label.to_string(), FontId::proportional(11.0), t.text);
    let pill_size = galley.size() + Vec2::new(12.0, 6.0);
    let screen = crate::context_safe_viewport(ctx).shrink(4.0);
    let left = (thumb_center.x - pill_size.x * 0.5).clamp(
        screen.left(),
        (screen.right() - pill_size.x).max(screen.left()),
    );
    let top = (thumb_center.y + 14.0).clamp(
        screen.top(),
        (screen.bottom() - pill_size.y).max(screen.top()),
    );
    let pill_rect = Rect::from_min_size(pos2(left, top), pill_size);
    painter.rect(
        pill_rect,
        CornerRadius::same(6),
        t.field_bg,
        Stroke::new(1.0, t.border),
        StrokeKind::Inside,
    );
    painter.galley(
        pos2(
            pill_rect.center().x - galley.size().x * 0.5,
            pill_rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        t.text,
    );
}

fn draw_infinite_slider(
    ui: &mut egui::Ui,
    spec: &InfiniteSliderSpec<'_>,
    t: &Tokens,
) -> Option<(f32, bool)> {
    const TRACK_H: f32 = 10.0;
    const THUMB_R: f32 = 7.0;
    const THUMB_HOVER_R: f32 = 8.0;
    const GRADIENT_STEPS: usize = 24;

    let span = (spec.max - spec.min).max(1.0);
    let clean_cur = if spec.current.is_finite() {
        spec.current.round().clamp(spec.min, spec.max)
    } else {
        spec.default_value
    };
    let is_default = (clean_cur - spec.default_value).abs() < 0.5;
    let value_text = format!("{clean_cur:.0}{}", spec.unit_suffix);

    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            Frame::new()
                .fill(if is_default {
                    t.toolbar_bg
                } else {
                    t.accent_soft
                })
                .stroke(Stroke::new(
                    1.0,
                    if is_default { t.border } else { t.accent },
                ))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(7, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(&value_text)
                            .size(11.0)
                            .strong()
                            .monospace()
                            .color(if is_default { t.text_muted } else { t.accent }),
                    );
                });
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(spec.label).size(12.0).color(t.text)).truncate(),
                );
            });
        });
    });

    let slider_w = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(slider_w, 24.0), Sense::click_and_drag());
    let track_rect = Rect::from_min_max(
        pos2(rect.left() + 4.0, rect.center().y - TRACK_H * 0.5),
        pos2(rect.right() - 4.0, rect.center().y + TRACK_H * 0.5),
    );
    let cap_pad = TRACK_H * 0.5;
    let travel_min_x = track_rect.left() + cap_pad;
    let travel_max_x = (track_rect.right() - cap_pad).max(travel_min_x + 1.0);
    let travel_w = (travel_max_x - travel_min_x).max(1.0);

    let drag_id = ui.make_persistent_id(spec.id_salt);
    let emission = update_infinite_slider_drag(
        ui,
        &resp,
        drag_id,
        clean_cur,
        spec,
        (travel_min_x, travel_w),
    );
    let display_val = emission.map_or(clean_cur, |(v, _)| v);
    let is_dragging = resp.dragged_by(egui::PointerButton::Primary);
    let target_frac = ((display_val - spec.min) / span).clamp(0.0, 1.0);
    let anim_frac = ui
        .ctx()
        .animate_value_with_time(
            drag_id.with("frac"),
            target_frac,
            if is_dragging {
                0.0
            } else {
                crate::motion::MICRO_DURATION_S
            },
        )
        .clamp(0.0, 1.0);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        drag_id.with("hov"),
        resp.hovered() && !is_dragging,
    );
    let drag_t = crate::motion::hover_factor(ui.ctx(), drag_id.with("act"), is_dragging);
    let active_t = hover_t.max(drag_t);

    let thumb_cx = travel_min_x + anim_frac * travel_w;
    let thumb_center = pos2(thumb_cx, track_rect.center().y);
    if ui.is_rect_visible(track_rect) {
        let p = ui.painter();
        let left_cap_col = spec.sample_color(spec.min);
        let right_cap_col = spec.sample_color(spec.max);
        p.circle_filled(
            pos2(travel_min_x, track_rect.center().y),
            cap_pad,
            left_cap_col,
        );
        p.circle_filled(
            pos2(travel_max_x, track_rect.center().y),
            cap_pad,
            right_cap_col,
        );

        let mut mesh = Mesh::default();
        for idx in 0..=GRADIENT_STEPS {
            let frac = idx as f32 / GRADIENT_STEPS as f32;
            let x = travel_min_x + frac * travel_w;
            let col = spec.sample_color(spec.min + frac * span);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(x, track_rect.top()),
                uv: egui::epaint::WHITE_UV,
                color: col,
            });
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(x, track_rect.bottom()),
                uv: egui::epaint::WHITE_UV,
                color: col,
            });
            if idx > 0 {
                let base = (idx as u32 - 1) * 2;
                mesh.add_triangle(base, base + 2, base + 3);
                mesh.add_triangle(base, base + 3, base + 1);
            }
        }
        p.add(egui::Shape::mesh(mesh));

        if let Some(mark_val) = spec.baseline_mark {
            let mark_frac = ((mark_val - spec.min) / span).clamp(0.0, 1.0);
            let mark_x = travel_min_x + mark_frac * travel_w;
            p.line_segment(
                [
                    pos2(mark_x, track_rect.top() + 1.5),
                    pos2(mark_x, track_rect.bottom() - 1.5),
                ],
                Stroke::new(1.5, t.field_bg.gamma_multiply(0.85)),
            );
        }

        let track_border =
            crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.7), active_t);
        p.rect_stroke(
            track_rect,
            CornerRadius::same(5),
            Stroke::new(1.0, track_border),
            StrokeKind::Inside,
        );

        let thumb_r = crate::motion::lerp_f32(THUMB_R, THUMB_HOVER_R, active_t);
        if active_t > 0.01 {
            p.circle_filled(
                thumb_center,
                thumb_r + 2.5 * active_t,
                t.accent.gamma_multiply(0.20 * active_t),
            );
        }
        let preview_col = spec.sample_color(display_val);
        p.circle(
            thumb_center,
            thumb_r,
            t.field_bg,
            Stroke::new(2.2, t.accent),
        );
        p.circle_filled(thumb_center, 3.0, preview_col);
    }

    let resp = resp.on_hover_cursor(if is_dragging {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    });
    let readout = format!("{display_val:.0}{}", spec.unit_suffix);
    if is_dragging {
        paint_infinite_slider_readout(ui.ctx(), drag_id.with("readout"), thumb_center, &readout, t);
    } else {
        resp.on_hover_text(format!(
            "{} ({readout}) — drag or click to adjust",
            spec.tooltip_prefix
        ));
    }
    emission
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
    let draft_id = ui.make_persistent_id("papercraft_infinite_color_draft");

    let active_idx = if infinite_enabled {
        Some(2)
    } else {
        match current {
            papercraft_doc::UiTheme::Light => Some(0),
            papercraft_doc::UiTheme::Dark => Some(1),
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
            "Personalize the studio chrome with custom color presets across Light or Dark surfaces",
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
            let prev_preview = ui
                .ctx()
                .data(|d| d.get_temp::<InfiniteColorDraftState>(draft_id))
                .filter(|d| matches!(d.picker_mode, InfinitePickerMode::PresetEditor { .. }))
                .map(|d| d.previous_custom_color);
            ui.ctx()
                .data_mut(|d| d.remove::<InfiniteColorDraftState>(draft_id));
            let mut payload = json!({ "theme": next_theme, "infinite_enabled": false });
            if let Some(prev) = prev_preview {
                match prev {
                    Some(c) => payload["infinite_color"] = json!(c),
                    None => payload["clear_infinite_color"] = json!(true),
                }
            }
            let _ = app.session.execute("theme.set", &payload);
        }
        Some(2) => {
            let _ = app
                .session
                .execute("theme.set", &json!({ "infinite_enabled": true }));
        }
        _ => {}
    }

    ui.add_space(6.0);
    ui.add(
        egui::Label::new(
            RichText::new(
                "Switch between Light, Dark, or Infinite custom color presets. Document paper, ink, and exports stay unchanged.",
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
            "Open the Infinite theme guide explaining how custom theme colors adapt your UI",
        )
        .clicked()
    {
        crate::modal::open(app, crate::modal::ActiveModal::InfiniteTheme);
    }

    if infinite_enabled {
        ui.add_space(8.0);
        let is_customized = infinite.is_customized();
        let active_seed = active_infinite_seed_color(current, infinite);
        let [sr, sg, sb, _] = active_seed.to_rgba8();
        let seed_rgb = [sr, sg, sb];
        let active_icon_seed = infinite.icon_color.unwrap_or_else(|| {
            Color::from_rgba8(
                t.header_fg.r(),
                t.header_fg.g(),
                t.header_fg.b(),
                255,
            )
        });
        let [ir, ig, ib, _] = active_icon_seed.to_rgba8();
        let icon_seed_rgb = [ir, ig, ib];

        let hex_input_id = ui.make_persistent_id("papercraft_infinite_color_hex_input");
        let name_input_id = ui.make_persistent_id("papercraft_infinite_preset_name_input");
        let icon_hex_input_id = ui.make_persistent_id("papercraft_infinite_icon_hex_input");

        let mut draft = ui
            .ctx()
            .data(|d| d.get_temp::<InfiniteColorDraftState>(draft_id))
            .unwrap_or_else(|| InfiniteColorDraftState {
                hsv: active_seed.to_hsv(),
                hex_draft: active_seed.to_hex(),
                name_draft: String::new(),
                picker_mode: InfinitePickerMode::Closed,
                previous_custom_color: infinite.custom_color,
                focus_name_pending: false,
                synced_rgb: seed_rgb,
                direct_drag_pending_persist: false,
                icon_picker_open: false,
                icon_hsv: active_icon_seed.to_hsv(),
                icon_hex_draft: active_icon_seed.to_hex(),
                icon_synced_rgb: icon_seed_rgb,
                icon_drag_pending_persist: false,
            });
        if draft.picker_mode == InfinitePickerMode::Closed && draft.synced_rgb != seed_rgb {
            draft.sync_theme_color(active_seed);
        }
        if !draft.icon_picker_open && draft.icon_synced_rgb != icon_seed_rgb {
            draft.sync_icon_color(active_icon_seed);
        }

        let user_presets = app.session.prefs.infinite_theme_presets.clone();
        let can_add_preset = user_presets.len() < MAX_INFINITE_THEME_PRESETS;
        let pointer_down = ui.input(|i| i.pointer.primary_down());

        let mut next_color: Option<(Color, bool)> = None;
        let mut next_tint: Option<(f32, bool)> = None;
        let mut next_icon_color: Option<(Option<Color>, bool)> = None;
        let mut next_auto_contrast: Option<bool> = None;
        let mut base_theme_change: Option<papercraft_doc::UiTheme> = None;
        let mut reset_requested = false;
        let mut save_preset_requested = false;
        let mut cancel_creator_requested = false;
        let mut delete_preset_id: Option<String> = None;

        Frame::new()
            .fill(t.panel_bg)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let preview_col = if draft.picker_mode != InfinitePickerMode::Closed {
                    Color::from_hsv(draft.hsv[0], draft.hsv[1], draft.hsv[2], 1.0)
                } else {
                    active_seed
                };

                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let direct_open = draft.picker_mode == InfinitePickerMode::DirectColor;
                        if infinite_chip_button(
                            ui,
                            Some(preview_col),
                            &preview_col.to_hex(),
                            is_customized || direct_open,
                            true,
                            "Click to pick any custom theme color directly",
                            t,
                        )
                        .clicked()
                        {
                            if direct_open {
                                if draft.direct_drag_pending_persist {
                                    let picked = Color::from_hsv(
                                        draft.hsv[0],
                                        draft.hsv[1],
                                        draft.hsv[2],
                                        1.0,
                                    );
                                    next_color = Some((picked, true));
                                    draft.direct_drag_pending_persist = false;
                                }
                                draft.picker_mode = InfinitePickerMode::Closed;
                            } else {
                                draft.picker_mode = InfinitePickerMode::DirectColor;
                                draft.previous_custom_color = infinite.custom_color;
                                draft.name_draft.clear();
                                draft.sync_theme_color(active_seed);
                            }
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Theme color").size(12.0).color(t.text),
                                )
                                .truncate(),
                            );
                        });
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Base mode").size(11.0).color(t.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let base_options = [
                            SwitchOption::new(
                                Some(Icon::Sun),
                                Some("Light"),
                                "Apply custom color tint atop Light surfaces",
                                true,
                            ),
                            SwitchOption::new(
                                Some(Icon::Moon),
                                Some("Dark"),
                                "Apply custom color tint atop Dark surfaces",
                                true,
                            ),
                        ];
                        let base_active = Some(match current {
                            papercraft_doc::UiTheme::Light => 0,
                            papercraft_doc::UiTheme::Dark => 1,
                        });
                        let (base_clicked, _) = segmented_switch(
                            ui,
                            format!("{switch_id_salt}_infinite_base"),
                            &base_options,
                            base_active,
                            SwitchLayout::Compact,
                            t,
                        );
                        match base_clicked {
                            Some(0) => base_theme_change = Some(papercraft_doc::UiTheme::Light),
                            Some(1) => base_theme_change = Some(papercraft_doc::UiTheme::Dark),
                            _ => {}
                        }
                    });
                });

                ui.add_space(6.0);
                let square_target = if ui.available_width() < 230.0 {
                    25.0
                } else {
                    23.0
                };
                let square_size = Vec2::splat(square_target);
                let picker_is_open = draft.picker_mode != InfinitePickerMode::Closed;

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 5.0);

                    for &(name, hex) in INFINITE_THEME_PRESETS {
                        let Some(swatch) = Color::from_hex(hex) else {
                            continue;
                        };
                        let selected = !picker_is_open
                            && infinite
                                .custom_color
                                .is_some_and(|c| color_same_rgb(c, swatch));
                        let tip = format!("{name} ({hex})");
                        if infinite_preset_square_tile(ui, square_size, swatch, selected, &tip, t)
                            .clicked()
                        {
                            draft.sync_theme_color(swatch);
                            draft.picker_mode = InfinitePickerMode::Closed;
                            draft.name_draft.clear();
                            draft.direct_drag_pending_persist = false;
                            next_color = Some((swatch, true));
                        }
                    }

                    if !user_presets.is_empty() {
                        swatch_hairline_divider(ui, Vec2::new(8.0, square_target), false, t);
                        for preset in &user_presets {
                            let selected = !picker_is_open
                                && infinite
                                    .custom_color
                                    .is_some_and(|c| color_same_rgb(c, preset.color));
                            let tip = format!(
                                "{} ({}) — Click to apply · Right-click to edit or delete",
                                preset.name,
                                preset.color.to_hex()
                            );
                            let tile_resp = infinite_preset_square_tile(
                                ui,
                                square_size,
                                preset.color,
                                selected,
                                &tip,
                                t,
                            );
                            if tile_resp.clicked() {
                                draft.sync_theme_color(preset.color);
                                draft.picker_mode = InfinitePickerMode::Closed;
                                draft.name_draft.clear();
                                draft.direct_drag_pending_persist = false;
                                next_color = Some((preset.color, true));
                            }
                            tile_resp.context_menu(|ui| {
                                if ui.button("Apply").clicked() {
                                    draft.sync_theme_color(preset.color);
                                    draft.picker_mode = InfinitePickerMode::Closed;
                                    draft.direct_drag_pending_persist = false;
                                    next_color = Some((preset.color, true));
                                    ui.close();
                                }
                                if ui.button("Edit preset").clicked() {
                                    draft.picker_mode = InfinitePickerMode::PresetEditor {
                                        editing_id: Some(preset.id.clone()),
                                    };
                                    draft.previous_custom_color = infinite.custom_color;
                                    draft.name_draft = preset.name.clone();
                                    draft.sync_theme_color(preset.color);
                                    draft.focus_name_pending = true;
                                    draft.direct_drag_pending_persist = false;
                                    next_color = Some((preset.color, false));
                                    ui.close();
                                }
                                if ui.button("Delete preset").clicked() {
                                    delete_preset_id = Some(preset.id.clone());
                                    if matches!(
                                        &draft.picker_mode,
                                        InfinitePickerMode::PresetEditor { editing_id: Some(id) }
                                            if id == &preset.id
                                    ) {
                                        draft.picker_mode = InfinitePickerMode::Closed;
                                    }
                                    ui.close();
                                }
                            });
                        }
                    }

                    let creating_new = matches!(
                        draft.picker_mode,
                        InfinitePickerMode::PresetEditor { editing_id: None }
                    );
                    let add_tip = if can_add_preset {
                        "Save a new color preset square"
                    } else {
                        "Preset limit reached (32 max)"
                    };
                    let add_resp = add_infinite_preset_square_tile(
                        ui,
                        square_size,
                        can_add_preset,
                        creating_new,
                        add_tip,
                        t,
                    );
                    if can_add_preset && add_resp.clicked() {
                        if creating_new {
                            cancel_creator_requested = true;
                        } else {
                            draft.picker_mode =
                                InfinitePickerMode::PresetEditor { editing_id: None };
                            draft.previous_custom_color = infinite.custom_color;
                            draft.name_draft.clear();
                            draft.sync_theme_color(active_seed);
                            draft.focus_name_pending = true;
                            draft.direct_drag_pending_persist = false;
                        }
                    }
                });

                if !picker_is_open
                    && let Some(active_preset) = user_presets.iter().find(|preset| {
                        infinite
                            .custom_color
                            .is_some_and(|c| color_same_rgb(c, preset.color))
                    })
                {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let (swatch_r, _) =
                            ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().rect_filled(
                            swatch_r,
                            CornerRadius::same(3),
                            to_color32(active_preset.color),
                        );
                        ui.painter().rect_stroke(
                            swatch_r,
                            CornerRadius::same(3),
                            Stroke::new(0.8, t.border),
                            StrokeKind::Inside,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let icon_spec = SquareButtonSpec {
                                size: 22.0,
                                icon_dim: 13.0,
                                corner_radius: 5,
                            };
                            if sized_borderless_icon_button(
                                ui,
                                Icon::Trash,
                                icon_spec,
                                false,
                                true,
                                t,
                            )
                            .on_hover_text("Delete this color preset")
                            .clicked()
                            {
                                delete_preset_id = Some(active_preset.id.clone());
                            }
                            if sized_borderless_icon_button(
                                ui,
                                Icon::Edit,
                                icon_spec,
                                false,
                                true,
                                t,
                            )
                            .on_hover_text("Rename or recolor this preset")
                            .clicked()
                            {
                                draft.picker_mode = InfinitePickerMode::PresetEditor {
                                    editing_id: Some(active_preset.id.clone()),
                                };
                                draft.previous_custom_color = infinite.custom_color;
                                draft.name_draft = active_preset.name.clone();
                                draft.sync_theme_color(active_preset.color);
                                draft.focus_name_pending = true;
                                draft.direct_drag_pending_persist = false;
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&active_preset.name)
                                            .size(11.2)
                                            .color(t.text_muted),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    });
                }

                match draft.picker_mode.clone() {
                    InfinitePickerMode::Closed => {}
                    InfinitePickerMode::DirectColor => {
                        ui.add_space(6.0);
                        Frame::new()
                            .fill(t.toolbar_bg)
                            .stroke(Stroke::new(1.0, t.accent.gamma_multiply(0.55)))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Custom color")
                                            .size(11.5)
                                            .strong()
                                            .color(t.text),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if compact_icon_button(
                                                ui,
                                                Icon::Check,
                                                Some("Done"),
                                                false,
                                                true,
                                                t,
                                            )
                                            .on_hover_text("Close custom color picker")
                                            .clicked()
                                            {
                                                if draft.direct_drag_pending_persist {
                                                    let picked = Color::from_hsv(
                                                        draft.hsv[0],
                                                        draft.hsv[1],
                                                        draft.hsv[2],
                                                        1.0,
                                                    );
                                                    next_color = Some((picked, true));
                                                    draft.direct_drag_pending_persist = false;
                                                }
                                                draft.picker_mode = InfinitePickerMode::Closed;
                                            }
                                            if can_add_preset
                                                && compact_icon_button(
                                                    ui,
                                                    Icon::Plus,
                                                    Some("Save preset"),
                                                    false,
                                                    true,
                                                    t,
                                                )
                                                .on_hover_text(
                                                    "Save this color as a reusable preset square",
                                                )
                                                .clicked()
                                            {
                                                if draft.direct_drag_pending_persist {
                                                    let picked = Color::from_hsv(
                                                        draft.hsv[0],
                                                        draft.hsv[1],
                                                        draft.hsv[2],
                                                        1.0,
                                                    );
                                                    next_color = Some((picked, true));
                                                    draft.previous_custom_color = Some(picked);
                                                    draft.direct_drag_pending_persist = false;
                                                } else {
                                                    draft.previous_custom_color =
                                                        infinite.custom_color;
                                                }
                                                draft.picker_mode =
                                                    InfinitePickerMode::PresetEditor {
                                                        editing_id: None,
                                                    };
                                                draft.name_draft.clear();
                                                draft.focus_name_pending = true;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(6.0);
                                let (picked, hex_edited) = draw_sv_hue_hex_picker(
                                    ui,
                                    hex_input_id,
                                    &mut draft.hsv,
                                    &mut draft.hex_draft,
                                    &mut draft.synced_rgb,
                                    t,
                                );
                                if let Some(col) = picked {
                                    let persist = hex_edited || !pointer_down;
                                    draft.direct_drag_pending_persist = !persist;
                                    next_color = Some((col, persist));
                                } else if draft.direct_drag_pending_persist && !pointer_down {
                                    let col = Color::from_hsv(
                                        draft.hsv[0],
                                        draft.hsv[1],
                                        draft.hsv[2],
                                        1.0,
                                    );
                                    draft.direct_drag_pending_persist = false;
                                    next_color = Some((col, true));
                                }
                            });
                    }
                    InfinitePickerMode::PresetEditor { editing_id } => {
                        ui.add_space(6.0);
                        Frame::new()
                            .fill(t.toolbar_bg)
                            .stroke(Stroke::new(1.0, t.accent.gamma_multiply(0.55)))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let creator_title = if editing_id.is_some() {
                                    "Edit color preset"
                                } else {
                                    "New color preset"
                                };
                                ui.label(
                                    RichText::new(creator_title)
                                        .size(11.5)
                                        .strong()
                                        .color(t.text),
                                );
                                ui.add_space(6.0);

                                ui.horizontal(|ui| {
                                    crate::theme::studio_row_label(
                                        ui,
                                        RichText::new("Name").size(11.5).color(t.text_muted),
                                        24.0,
                                    );
                                    let name_w = (ui.available_width() - 4.0).max(84.0);
                                    let name_resp = ui.add_sized(
                                        [name_w, 24.0],
                                        egui::TextEdit::singleline(&mut draft.name_draft)
                                            .id(name_input_id)
                                            .desired_width(name_w)
                                            .char_limit(MAX_INFINITE_PRESET_NAME_LEN)
                                            .hint_text("Preset name (optional)")
                                            .margin(Margin::symmetric(6, 3))
                                            .align(egui::Align2::LEFT_CENTER),
                                    );
                                    if draft.focus_name_pending {
                                        name_resp.request_focus();
                                        draft.focus_name_pending = false;
                                    }
                                    crate::record_text_edit_snapshot(
                                        ui.ctx(),
                                        &name_resp,
                                        &draft.name_draft,
                                        false,
                                        false,
                                    );
                                    if name_resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        save_preset_requested = true;
                                    }
                                });

                                ui.add_space(6.0);
                                let (picked, _) = draw_sv_hue_hex_picker(
                                    ui,
                                    hex_input_id,
                                    &mut draft.hsv,
                                    &mut draft.hex_draft,
                                    &mut draft.synced_rgb,
                                    t,
                                );
                                if let Some(col) = picked {
                                    next_color = Some((col, false));
                                }

                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if compact_icon_button(
                                                ui,
                                                Icon::Check,
                                                Some("Save"),
                                                true,
                                                true,
                                                t,
                                            )
                                            .on_hover_text("Save color preset square")
                                            .clicked()
                                            {
                                                save_preset_requested = true;
                                            }
                                            if compact_icon_button(
                                                ui,
                                                Icon::Close,
                                                Some("Cancel"),
                                                false,
                                                true,
                                                t,
                                            )
                                            .on_hover_text("Cancel without saving")
                                            .clicked()
                                            {
                                                cancel_creator_requested = true;
                                            }
                                        },
                                    );
                                });
                            });
                    }
                }

                ui.add_space(8.0);
                next_tint = draw_infinite_slider(
                    ui,
                    &InfiniteSliderSpec {
                        id_salt: "inspector_infinite_tint_slider",
                        label: "Surface tint",
                        min: InfiniteThemeConfig::MIN_TINT_INTENSITY,
                        max: InfiniteThemeConfig::MAX_TINT_INTENSITY,
                        default_value: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
                        current: infinite.tint_intensity,
                        unit_suffix: "%",
                        baseline_mark: None,
                        tooltip_prefix:
                            "Adjust how strongly studio chrome surfaces absorb your chosen color",
                        kind: InfiniteSliderKind::TintIntensity {
                            base_theme: current,
                            target_color: preview_col,
                        },
                    },
                    t,
                );

                ui.add_space(8.0);
                let icon_preview_col = if draft.icon_picker_open {
                    Color::from_hsv(draft.icon_hsv[0], draft.icon_hsv[1], draft.icon_hsv[2], 1.0)
                } else {
                    active_icon_seed
                };
                let white_icon = Color::WHITE;
                let dark_icon = Color::from_rgba8(0x1B, 0x20, 0x28, 255);
                let mut draw_icon_controls = |ui: &mut egui::Ui| {
                    let custom_active =
                        draft.icon_picker_open || infinite.icon_color.is_some();
                    let custom_label = if custom_active {
                        icon_preview_col.to_hex()
                    } else {
                        "Custom".to_string()
                    };
                    if infinite_chip_button(
                        ui,
                        Some(icon_preview_col),
                        &custom_label,
                        custom_active,
                        custom_active,
                        "Pick any manual color for UI icons",
                        t,
                    )
                    .clicked()
                    {
                        if draft.icon_picker_open {
                            if draft.icon_drag_pending_persist {
                                let picked = Color::from_hsv(
                                    draft.icon_hsv[0],
                                    draft.icon_hsv[1],
                                    draft.icon_hsv[2],
                                    1.0,
                                );
                                next_icon_color = Some((Some(picked), true));
                                draft.icon_drag_pending_persist = false;
                            }
                            draft.icon_picker_open = false;
                        } else {
                            draft.icon_picker_open = true;
                            draft.sync_icon_color(active_icon_seed);
                        }
                    }
                    let icon_sq = Vec2::splat(20.0);
                    let dark_sel = !draft.icon_picker_open
                        && infinite
                            .icon_color
                            .is_some_and(|c| color_same_rgb(c, dark_icon));
                    if infinite_preset_square_tile(
                        ui,
                        icon_sq,
                        dark_icon,
                        dark_sel,
                        "Dark icons (#1B2028)",
                        t,
                    )
                    .clicked()
                    {
                        draft.icon_picker_open = false;
                        draft.icon_drag_pending_persist = false;
                        draft.sync_icon_color(dark_icon);
                        next_icon_color = Some((Some(dark_icon), true));
                    }
                    let white_sel = !draft.icon_picker_open
                        && infinite
                            .icon_color
                            .is_some_and(|c| color_same_rgb(c, white_icon));
                    if infinite_preset_square_tile(
                        ui,
                        icon_sq,
                        white_icon,
                        white_sel,
                        "White icons (#FFFFFF)",
                        t,
                    )
                    .clicked()
                    {
                        draft.icon_picker_open = false;
                        draft.icon_drag_pending_persist = false;
                        draft.sync_icon_color(white_icon);
                        next_icon_color = Some((Some(white_icon), true));
                    }
                    if infinite_chip_button(
                        ui,
                        None,
                        "Auto",
                        infinite.icon_color.is_none() && !draft.icon_picker_open,
                        false,
                        "Use automatic icon color derived from the theme",
                        t,
                    )
                    .clicked()
                    {
                        draft.icon_picker_open = false;
                        draft.icon_drag_pending_persist = false;
                        next_icon_color = Some((None, true));
                    }
                };
                if ui.available_width() < 235.0 {
                    ui.label(RichText::new("Icon color").size(12.0).color(t.text));
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_icon_controls(ui);
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_icon_controls(ui);
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new("Icon color").size(12.0).color(t.text),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    });
                }

                if draft.icon_picker_open {
                    ui.add_space(6.0);
                    Frame::new()
                        .fill(t.toolbar_bg)
                        .stroke(Stroke::new(1.0, t.accent.gamma_multiply(0.55)))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Custom icon color")
                                        .size(11.5)
                                        .strong()
                                        .color(t.text),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if compact_icon_button(
                                            ui,
                                            Icon::Check,
                                            Some("Done"),
                                            false,
                                            true,
                                            t,
                                        )
                                        .on_hover_text("Close icon color picker")
                                        .clicked()
                                        {
                                            if draft.icon_drag_pending_persist {
                                                let picked = Color::from_hsv(
                                                    draft.icon_hsv[0],
                                                    draft.icon_hsv[1],
                                                    draft.icon_hsv[2],
                                                    1.0,
                                                );
                                                next_icon_color = Some((Some(picked), true));
                                                draft.icon_drag_pending_persist = false;
                                            }
                                            draft.icon_picker_open = false;
                                        }
                                    },
                                );
                            });
                            ui.add_space(6.0);
                            let (picked, hex_edited) = draw_sv_hue_hex_picker(
                                ui,
                                icon_hex_input_id,
                                &mut draft.icon_hsv,
                                &mut draft.icon_hex_draft,
                                &mut draft.icon_synced_rgb,
                                t,
                            );
                            if let Some(col) = picked {
                                let persist = hex_edited || !pointer_down;
                                draft.icon_drag_pending_persist = !persist;
                                next_icon_color = Some((Some(col), persist));
                            } else if draft.icon_drag_pending_persist && !pointer_down {
                                let col = Color::from_hsv(
                                    draft.icon_hsv[0],
                                    draft.icon_hsv[1],
                                    draft.icon_hsv[2],
                                    1.0,
                                );
                                draft.icon_drag_pending_persist = false;
                                next_icon_color = Some((Some(col), true));
                            }
                        });
                }

                ui.add_space(7.0);
                if infinite_checkbox_row(
                    ui,
                    infinite.auto_contrast,
                    "Auto-contrast",
                    "Automatically adjust icon, border, and accent contrast against the theme color.",
                    t,
                )
                .clicked()
                {
                    next_auto_contrast = Some(!infinite.auto_contrast);
                }

                ui.add_space(6.0);
                if ui.available_width() < 235.0 {
                    ui.add(
                        egui::Label::new(
                            RichText::new("UI only · documents unchanged")
                                .size(10.5)
                                .color(t.text_muted),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if compact_icon_button(
                                ui,
                                Icon::Reset,
                                Some("Reset"),
                                false,
                                is_customized,
                                t,
                            )
                            .on_hover_text("Restore the default Light or Dark studio appearance")
                            .clicked()
                            {
                                reset_requested = true;
                            }
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("UI only · documents unchanged")
                                .size(10.5)
                                .color(t.text_muted),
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
                            .on_hover_text("Restore the default Light or Dark studio appearance")
                            .clicked()
                            {
                                reset_requested = true;
                            }
                        });
                    });
                }
            });

        if reset_requested {
            ui.ctx()
                .data_mut(|d| d.remove::<InfiniteColorDraftState>(draft_id));
            let _ = app
                .session
                .execute("theme.set", &json!({ "reset_infinite": true }));
        } else if cancel_creator_requested {
            let prev = draft.previous_custom_color;
            draft.picker_mode = InfinitePickerMode::Closed;
            draft.name_draft.clear();
            draft.direct_drag_pending_persist = false;
            let payload = match prev {
                Some(c) => json!({ "infinite_color": c, "persist": false }),
                None => json!({ "clear_infinite_color": true, "persist": false }),
            };
            let _ = app.session.execute("theme.set", &payload);
            let restored = active_infinite_seed_color(
                app.session.prefs.theme,
                app.session.prefs.infinite_theme.sanitized(),
            );
            draft.sync_theme_color(restored);
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
        } else if save_preset_requested {
            let picked = Color::from_hsv(draft.hsv[0], draft.hsv[1], draft.hsv[2], 1.0)
                .sanitized()
                .with_alpha(1.0);
            let mut payload = serde_json::Map::new();
            if let InfinitePickerMode::PresetEditor {
                editing_id: Some(ref edit_id),
            } = draft.picker_mode
            {
                payload.insert("id".to_string(), json!(edit_id));
            }
            payload.insert("name".to_string(), json!(draft.name_draft.trim()));
            payload.insert("color".to_string(), json!(picked));
            payload.insert("apply".to_string(), json!(true));
            if app
                .session
                .execute(
                    "theme.saveInfinitePreset",
                    &serde_json::Value::Object(payload),
                )
                .is_ok()
            {
                draft.picker_mode = InfinitePickerMode::Closed;
                draft.name_draft.clear();
                draft.direct_drag_pending_persist = false;
                draft.sync_theme_color(picked);
            }
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
        } else {
            if let Some(del_id) = delete_preset_id {
                let _ = app
                    .session
                    .execute("theme.deleteInfinitePreset", &json!({ "id": del_id }));
            }
            if let Some(base_theme) = base_theme_change {
                let _ = app.session.execute(
                    "theme.set",
                    &json!({ "theme": base_theme, "infinite_enabled": true }),
                );
            }
            if let Some((color, persist)) = next_color {
                let _ = app.session.execute(
                    "theme.set",
                    &json!({ "infinite_color": color, "persist": persist }),
                );
            }
            if let Some((tint, persist)) = next_tint {
                let mut payload = json!({
                    "infinite_tint_intensity": tint,
                    "persist": persist,
                });
                if infinite.custom_color.is_none() && next_color.is_none() {
                    payload["infinite_color"] = json!(active_seed);
                }
                let _ = app.session.execute("theme.set", &payload);
            }
            if let Some((icon_col, persist)) = next_icon_color {
                let payload = match icon_col {
                    Some(c) => json!({ "infinite_icon_color": c, "persist": persist }),
                    None => json!({ "clear_infinite_icon_color": true, "persist": persist }),
                };
                let _ = app.session.execute("theme.set", &payload);
            }
            if let Some(auto_c) = next_auto_contrast {
                let _ = app.session.execute(
                    "theme.set",
                    &json!({ "infinite_auto_contrast": auto_c }),
                );
            }
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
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

                Frame::new()
                    .fill(if is_default {
                        t.toolbar_bg
                    } else {
                        t.accent_soft
                    })
                    .stroke(Stroke::new(
                        1.0,
                        if is_default { t.border } else { t.accent },
                    ))
                    .corner_radius(CornerRadius::same(6))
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

                    Frame::new()
                        .fill(if is_default {
                            t.toolbar_bg
                        } else {
                            t.accent_soft
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if is_default { t.border } else { t.accent },
                        ))
                        .corner_radius(CornerRadius::same(6))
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
            Frame::new()
                .fill(t.accent_soft)
                .stroke(Stroke::new(1.0, t.accent))
                .corner_radius(CornerRadius::same(6))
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
            Frame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(CornerRadius::same(6))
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
            if status.persisted == Some(true) {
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
            if status.persisted == Some(true) {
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

        Frame::new()
            .fill(t.panel_bg)
            .corner_radius(CornerRadius::same(7))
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

fn draw_settings_header(app: &mut PaperCraftApp, ui: &mut egui::Ui, kind: PenKind, t: &Tokens) {
    let header_w = ui.available_width();
    let show_close = crate::safe_viewport_rect(app, ui.ctx()).width() < 540.0;
    let reset_avail_w = header_w - if show_close { 34.0 } else { 0.0 };
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        paint_icon(ui.painter(), ir, Icon::Settings, t.accent);
        ui.label(RichText::new("Settings").size(17.0).strong().color(t.text));
        if show_close || app.view.settings_tab == SettingsTab::Pen {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if show_close
                    && compact_icon_button(ui, Icon::Close, None, false, true, t)
                        .on_hover_text("Close Settings sidebar")
                        .clicked()
                {
                    app.view.inspector_open = false;
                }
                if app.view.settings_tab == SettingsTab::Pen {
                    let reset_label = if reset_avail_w >= 210.0 {
                        Some("Reset Tool")
                    } else if reset_avail_w >= 165.0 {
                        Some("Reset")
                    } else {
                        None
                    };
                    if icon_button(ui, Icon::Reset, reset_label, false, true, t)
                        .on_hover_text(
                            "Restore factory default settings for the currently selected pen.",
                        )
                        .clicked()
                    {
                        let mut defaults = PenSettings::for_kind(kind);
                        if let Some(size) = UserStudioConfig::DEFAULT_PEN_SIZES.get(kind.index()) {
                            defaults.size = *size;
                        }
                        defaults.color = app.session.pen(kind).color;
                        let _ = app.session.execute(
                            "pen.setSettings",
                            &json!({ "kind": kind, "settings": defaults }),
                        );
                    }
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
            "Touch palm rejection, stylus shortcuts, snap to grid & alignment guides, and active pen reset",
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

    let frame = Frame::new()
        .fill(t.panel_bg)
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0, t.border));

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

    if open
        && app.view.active_modal.is_none()
        && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))
    {
        app.view.inspector_open = false;
    }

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
    let frame = Frame::new()
        .fill(t.panel_bg)
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0, t.border));
    egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .interactable(open)
        .fixed_pos(drawer_rect.min)
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(avail_rect);
            frame.show(ui, |ui| {
                let inner_w = (drawer_w - 24.0).max(1.0);
                let inner_h = (avail_rect.height() - 24.0).max(1.0);
                ui.set_min_size(Vec2::new(inner_w, inner_h));
                ui.set_max_size(Vec2::new(inner_w, inner_h));
                ui.multiply_opacity(content_opacity);
                show_contents(app, ui, &t);
            });
        });

    Some(drawer_rect.intersect(avail_rect))
}

pub(crate) fn show_contents(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    if app.view.screen == crate::AppScreen::Home {
        crate::profile_drawer::show_drawer_contents(app, ui, t);
        return;
    }

    let dt = ui.ctx().input(|i| i.stable_dt);
    let kind = app.session.active_pen_kind();
    draw_settings_header(app, ui, kind, t);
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

    egui::ScrollArea::vertical()
        .id_salt("papercraft_inspector_settings_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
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

        let mut time_s = 1.0_f64;
        let _ = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        let shapes_pen = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_pen, "Stylus detection").is_some());
        assert!(find_text_rect_in_shapes(&shapes_pen, "Input stabilization").is_none());

        let appearance_tab = find_text_rect_in_shapes(&shapes_pen, "Appearance")
            .expect("Appearance tab should be rendered in 3-way switch");
        let shapes_app = click_at(&ctx, &mut app, appearance_tab.center(), &mut time_s);
        assert_eq!(app.view.settings_tab, SettingsTab::Appearance);
        assert!(
            find_text_rect_in_shapes(&shapes_app, "Auto-adapt canvas colors to theme").is_some()
        );
        assert!(find_text_rect_in_shapes(&shapes_app, "App Updates").is_none());

        let system_tab = find_text_rect_in_shapes(&shapes_app, "System")
            .expect("System tab should be rendered in 3-way switch");
        let shapes_sys = click_at(&ctx, &mut app, system_tab.center(), &mut time_s);
        assert_eq!(app.view.settings_tab, SettingsTab::System);
        assert!(find_text_rect_in_shapes(&shapes_sys, "System Info").is_some());
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        assert!(find_text_rect_in_shapes(&shapes_sys, "App Updates").is_some());

        let pen_tab = find_text_rect_in_shapes(&shapes_sys, "Pen")
            .expect("Pen tab should be rendered in 3-way switch");
        let shapes_back = click_at(&ctx, &mut app, pen_tab.center(), &mut time_s);
        assert_eq!(app.view.settings_tab, SettingsTab::Pen);
        assert!(find_text_rect_in_shapes(&shapes_back, "Stylus detection").is_some());
    }

    fn find_infinite_slider_tracks(shapes: &[egui::epaint::ClippedShape]) -> Vec<Rect> {
        fn visit(shape: &Shape, out: &mut Vec<Rect>) {
            match shape {
                Shape::Mesh(mesh) if mesh.vertices.len() >= 20 => {
                    let rect = mesh.calc_bounds();
                    if (rect.height() - 10.0).abs() <= 1.5 && rect.width() >= 100.0 {
                        out.push(rect);
                    }
                }
                Shape::Vec(items) => {
                    for s in items {
                        visit(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            visit(&cs.shape, &mut out);
        }
        out.sort_by(|a, b| a.top().total_cmp(&b.top()));
        out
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
        out.sort_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())));
        out
    }

    fn find_preset_square_rects_in_band(
        shapes: &[egui::epaint::ClippedShape],
        min_y: f32,
        max_y: f32,
    ) -> Vec<(Rect, egui::Color32)> {
        fn visit(
            shape: &Shape,
            min_y: f32,
            max_y: f32,
            out: &mut Vec<(Rect, egui::Color32)>,
        ) {
            match shape {
                Shape::Rect(r)
                    if r.rect.top() >= min_y
                        && r.rect.bottom() <= max_y
                        && (r.rect.width() - r.rect.height()).abs() <= 0.5
                        && (17.0..=25.0).contains(&r.rect.width())
                        && r.fill != egui::Color32::TRANSPARENT =>
                {
                    out.push((r.rect, r.fill));
                }
                Shape::Vec(list) => {
                    for s in list {
                        visit(s, min_y, max_y, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            visit(&cs.shape, min_y, max_y, &mut out);
        }
        out
    }

    #[test]
    fn infinite_theme_switch_and_sliders_tint_light_and_dark_ui_without_altering_document_colors() {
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
        let _ = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        let shapes_off = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);

        let light_switch_r = find_text_rect_in_shapes(&shapes_off, "Light")
            .expect("3-way switch should render Light label");
        let dark_switch_r = find_text_rect_in_shapes(&shapes_off, "Dark")
            .expect("3-way switch should render Dark label");
        let infinite_r = find_text_rect_in_shapes(&shapes_off, "Infinite")
            .expect("3-way switch should render Infinite label");
        let auto_contrast_r =
            find_text_rect_in_shapes(&shapes_off, "Auto-adapt canvas colors to theme")
                .expect("Auto-adapt switch should render on Appearance tab");

        assert!(
            (light_switch_r.center().y - dark_switch_r.center().y).abs() <= 2.5
                && (dark_switch_r.center().y - infinite_r.center().y).abs() <= 2.5
                && light_switch_r.right() < dark_switch_r.left()
                && dark_switch_r.right() < infinite_r.left()
                && infinite_r.bottom() < auto_contrast_r.top(),
            "Light / Dark / Infinite must share a single 3-way switch above Auto-adapt"
        );
        assert!(find_text_rect_in_shapes(&shapes_off, "Theme color").is_none());
        assert!(find_text_rect_in_shapes(&shapes_off, "Surface tint").is_none());
        assert!(find_infinite_slider_tracks(&shapes_off).is_empty());

        // Select Infinite (3rd mode) -> Theme color square presets, +, and Surface tint appear above Auto-adapt.
        let shapes_on = click_at(&ctx, &mut app, infinite_r.center(), &mut time_s);
        assert!(app.session.prefs.infinite_theme.enabled);
        let color_r =
            find_text_rect_in_shapes(&shapes_on, "Theme color").expect("Theme color label visible");
        let tint_r = find_text_rect_in_shapes(&shapes_on, "Surface tint")
            .expect("Surface tint label visible");
        let auto_after_r =
            find_text_rect_in_shapes(&shapes_on, "Auto-adapt canvas colors to theme")
                .expect("Auto-adapt switch still visible");
        assert!(color_r.top() > infinite_r.bottom() && tint_r.bottom() < auto_after_r.top());

        let tracks = find_infinite_slider_tracks(&shapes_on);
        assert_eq!(tracks.len(), 1, "expected Surface tint slider track");
        let tint_track = tracks[0];

        // Pick an exact custom color via theme.set & verify Dark UI updates immediately.
        let rose = Color::from_hex("#E11D48").unwrap();
        app.session
            .execute("theme.set", &json!({ "infinite_color": rose }))
            .unwrap();
        let shapes_tinted = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_tinted, "#E11D48").is_some());

        // Adjust Surface tint to ~40% by clicking the Surface tint slider track.
        let tint_click = Pos2::new(
            tint_track.left() + tint_track.width() * 0.40,
            tint_track.center().y,
        );
        let shapes_tint_adj = click_at(&ctx, &mut app, tint_click, &mut time_s);
        assert!(app.session.prefs.infinite_theme.tint_intensity < 60.0);

        let dark_tokens = Tokens::for_prefs(&app.session.prefs);
        assert_ne!(dark_tokens.accent, Tokens::dark().accent);
        assert_eq!(
            ctx.style_of(egui::Theme::Dark)
                .visuals
                .selection
                .stroke
                .color,
            dark_tokens.accent
        );

        // Switch Base mode inside Infinite to Light -> Infinite custom color remains active and tints Light UI too.
        let light_rects = find_all_text_rects_in_shapes(&shapes_tint_adj, "Light");
        let base_light_btn = light_rects
            .last()
            .expect("Base mode Light button inside Infinite panel");
        let shapes_light = click_at(&ctx, &mut app, base_light_btn.center(), &mut time_s);
        assert_eq!(app.session.prefs.theme, UiTheme::Light);
        assert!(app.session.prefs.infinite_theme.enabled);
        let light_tokens = Tokens::for_prefs(&app.session.prefs);
        assert_ne!(light_tokens.header_bg, Tokens::light().header_bg);
        assert_ne!(light_tokens.accent, Tokens::light().accent);

        // Document stroke and paper remain 100% untouched by Infinite theme!
        let stroke_col = sample_opaque_stroke_color(&app, stroke_id);
        assert!(
            (stroke_col.r - green.r).abs() < 0.02
                && (stroke_col.g - green.g).abs() < 0.02
                && (stroke_col.b - green.b).abs() < 0.02,
            "document ink must stay canonical green with Infinite theme active, got {stroke_col:?}"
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

        // Click Reset -> restores default appearance (custom_color None, tint_intensity 100%).
        let reset_r = find_text_rect_in_shapes(&shapes_light, "Reset")
            .expect("Reset button inside Infinite panel");
        let shapes_reset = click_at(&ctx, &mut app, reset_r.center(), &mut time_s);
        assert!(app.session.prefs.infinite_theme.custom_color.is_none());
        assert!((app.session.prefs.infinite_theme.tint_intensity - 100.0).abs() < 0.5);
        assert_eq!(
            Tokens::for_prefs(&app.session.prefs).header_bg,
            Tokens::light().header_bg
        );

        // Click Dark on the top 3-way switch -> exits Infinite cleanly and hides panel.
        let top_dark_r =
            find_text_rect_in_shapes(&shapes_reset, "Dark").expect("top 3-way Dark segment");
        let shapes_closed = click_at(&ctx, &mut app, top_dark_r.center(), &mut time_s);
        assert_eq!(app.session.prefs.theme, UiTheme::Dark);
        assert!(!app.session.prefs.infinite_theme.enabled);
        assert!(find_text_rect_in_shapes(&shapes_closed, "Theme color").is_none());
        assert!(find_text_rect_in_shapes(&shapes_closed, "Surface tint").is_none());
    }

    #[test]
    fn infinite_theme_three_way_switch_and_plus_preset_creator_workflow() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;

        let mut time_s = 1.0_f64;
        let _ = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        let shapes_init = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);

        // Select Infinite in the 3-way switch.
        let infinite_r =
            find_text_rect_in_shapes(&shapes_init, "Infinite").expect("Infinite switch segment");
        let shapes_inf = click_at(&ctx, &mut app, infinite_r.center(), &mut time_s);
        assert!(app.session.prefs.infinite_theme.enabled);

        let color_hdr =
            find_text_rect_in_shapes(&shapes_inf, "Theme color").expect("Theme color header");
        let tint_hdr =
            find_text_rect_in_shapes(&shapes_inf, "Surface tint").expect("Surface tint label");
        let squares =
            find_preset_square_rects_in_band(&shapes_inf, color_hdr.bottom(), tint_hdr.top());
        assert_eq!(
            squares.len(),
            INFINITE_THEME_PRESETS.len() + 1,
            "expected built-in preset squares plus the + creator square"
        );
        let (plus_rect, _) = *squares.last().expect("+ square");

        // Click + -> opens Color Picker & Name input with Save and Cancel.
        let shapes_creator = click_at(&ctx, &mut app, plus_rect.center(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_creator, "New color preset").is_some());
        assert!(find_text_rect_in_shapes(&shapes_creator, "Name").is_some());
        assert!(find_text_rect_in_shapes(&shapes_creator, "Save").is_some());
        assert!(find_text_rect_in_shapes(&shapes_creator, "Cancel").is_some());

        // Type a preset name, adjust color in the picker / SV square, and click Save.
        let mut type_input = base_input();
        type_input
            .events
            .push(egui::Event::Text("Ocean Mint".to_string()));
        let _ = run_editor_frame(&ctx, &mut app, type_input, &mut time_s);
        let shapes_typed = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);

        let name_r = find_text_rect_in_shapes(&shapes_typed, "Name").expect("Name label");
        let hex_r = find_text_rect_in_shapes(&shapes_typed, "Hex").expect("Hex label");
        let sv_target = Pos2::new(name_r.right() + 70.0, (name_r.bottom() + hex_r.top()) * 0.5);
        let shapes_picked = click_at(&ctx, &mut app, sv_target, &mut time_s);

        // Saving creates a named square preset, applies it, and closes the creator.
        let save_r = find_text_rect_in_shapes(&shapes_picked, "Save").expect("Save button");
        let shapes_saved = click_at(&ctx, &mut app, save_r.center(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_saved, "New color preset").is_none());
        assert_eq!(app.session.prefs.infinite_theme_presets.len(), 1);
        let saved_preset = app.session.prefs.infinite_theme_presets[0].clone();
        assert_eq!(saved_preset.name, "Ocean Mint");
        assert_eq!(
            app.session.prefs.infinite_theme.custom_color,
            Some(saved_preset.color)
        );
        assert!(find_text_rect_in_shapes(&shapes_saved, "Ocean Mint").is_some());

        let new_color_hdr = find_text_rect_in_shapes(&shapes_saved, "Theme color").unwrap();
        let new_tint_hdr = find_text_rect_in_shapes(&shapes_saved, "Surface tint").unwrap();
        let squares_after = find_preset_square_rects_in_band(
            &shapes_saved,
            new_color_hdr.bottom(),
            new_tint_hdr.top(),
        );
        assert_eq!(
            squares_after.len(),
            INFINITE_THEME_PRESETS.len() + 2,
            "expected built-in squares + new user preset square + + square"
        );
        assert!(
            squares_after
                .iter()
                .any(|(_, fill)| *fill == to_color32(saved_preset.color)),
            "saved color square should render in the preset grid"
        );

        // Verify Auto-adapt and Sync theme switches remain visible and intact.
        assert!(
            find_text_rect_in_shapes(&shapes_saved, "Auto-adapt canvas colors to theme")
                .is_some()
        );
        assert!(find_text_rect_in_shapes(&shapes_saved, "Sync theme across devices").is_some());

        // Clicking + again and clicking Cancel leaves saved presets unchanged and restores color.
        let (plus_rect2, _) = *squares_after.last().unwrap();
        let shapes_reopen = click_at(&ctx, &mut app, plus_rect2.center(), &mut time_s);
        let cancel_r = find_text_rect_in_shapes(&shapes_reopen, "Cancel").expect("Cancel button");
        let shapes_canceled = click_at(&ctx, &mut app, cancel_r.center(), &mut time_s);
        assert_eq!(app.session.prefs.infinite_theme_presets.len(), 1);
        assert_eq!(
            app.session.prefs.infinite_theme.custom_color,
            Some(saved_preset.color)
        );
        assert!(find_text_rect_in_shapes(&shapes_canceled, "New color preset").is_none());
    }

    #[test]
    fn infinite_direct_hex_chip_picks_color_and_offers_optional_preset_save() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        app.session
            .execute(
                "theme.set",
                &json!({
                    "theme": "Light",
                    "infinite_enabled": true,
                    "infinite_color": "#2563EB",
                }),
            )
            .unwrap();

        let mut time_s = 1.0_f64;
        let _ = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);
        let shapes = run_editor_frame(&ctx, &mut app, base_input(), &mut time_s);

        let hex_chip_r =
            find_text_rect_in_shapes(&shapes, "#2563EB").expect("clickable Theme color #HEX chip");
        let shapes_direct = click_at(&ctx, &mut app, hex_chip_r.center(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_direct, "Custom color").is_some());
        assert!(find_text_rect_in_shapes(&shapes_direct, "Save preset").is_some());
        assert!(find_text_rect_in_shapes(&shapes_direct, "Done").is_some());

        // Clicking inside the direct SV square updates custom_color immediately without requiring a preset name.
        let custom_hdr = find_text_rect_in_shapes(&shapes_direct, "Custom color").unwrap();
        let hex_lbl = find_text_rect_in_shapes(&shapes_direct, "Hex").unwrap();
        let sv_pt = Pos2::new(custom_hdr.left() + 36.0, (custom_hdr.bottom() + hex_lbl.top()) * 0.5);
        let shapes_picked = click_at(&ctx, &mut app, sv_pt, &mut time_s);
        let picked_col = app
            .session
            .prefs
            .infinite_theme
            .custom_color
            .expect("direct picker should persist custom theme color");
        assert_ne!(picked_col, Color::from_hex("#2563EB").unwrap());

        // Optional Save preset promotes the active custom pick into PresetEditor while preserving color.
        let save_preset_r =
            find_text_rect_in_shapes(&shapes_picked, "Save preset").expect("Save preset action");
        let shapes_editor = click_at(&ctx, &mut app, save_preset_r.center(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_editor, "New color preset").is_some());

        let save_r = find_text_rect_in_shapes(&shapes_editor, "Save").expect("Save button");
        let shapes_saved = click_at(&ctx, &mut app, save_r.center(), &mut time_s);
        assert_eq!(app.session.prefs.infinite_theme_presets.len(), 1);
        assert!(find_text_rect_in_shapes(&shapes_saved, "New color preset").is_none());
    }

    #[test]
    fn infinite_icon_color_controls_and_auto_contrast_checkbox_work_together() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        app.session
            .execute(
                "theme.set",
                &json!({
                    "theme": "Dark",
                    "infinite_enabled": true,
                    "infinite_color": "#2563EB",
                    "infinite_tint_intensity": 100.0,
                }),
            )
            .unwrap();

        let tall_input = || RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1100.0))),
            ..Default::default()
        };
        let click_tall = |ctx: &egui::Context, app: &mut PaperCraftApp, pos: Pos2, time_s: &mut f64| {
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
        let shapes = run_editor_frame(&ctx, &mut app, tall_input(), &mut time_s);

        assert!(app.session.prefs.infinite_theme.auto_contrast);
        assert!(app.session.prefs.infinite_theme.icon_color.is_none());

        // Toggle Auto-contrast off via the checkbox row.
        let ac_r =
            find_text_rect_in_shapes(&shapes, "Auto-contrast").expect("Auto-contrast checkbox");
        let shapes_ac_off = click_tall(&ctx, &mut app, ac_r.center(), &mut time_s);
        assert!(!app.session.prefs.infinite_theme.auto_contrast);

        let tint_hdr = find_text_rect_in_shapes(&shapes_ac_off, "Surface tint").unwrap();
        let ac_r2 = find_text_rect_in_shapes(&shapes_ac_off, "Auto-contrast").unwrap();
        let icon_squares =
            find_preset_square_rects_in_band(&shapes_ac_off, tint_hdr.bottom(), ac_r2.top());
        assert_eq!(
            icon_squares.len(),
            2,
            "expected White and Dark icon quick squares"
        );

        // Open manual Icon color picker via Custom chip.
        let custom_r =
            find_text_rect_in_shapes(&shapes_ac_off, "Custom").expect("Custom icon color chip");
        let shapes_icon_picker = click_tall(&ctx, &mut app, custom_r.center(), &mut time_s);
        assert!(find_text_rect_in_shapes(&shapes_icon_picker, "Custom icon color").is_some());

        // Click White quick square (#FFFFFF) and confirm verbatim header/icon foregrounds apply.
        let white_rect = icon_squares
            .iter()
            .find(|(_, fill)| *fill == egui::Color32::WHITE)
            .map(|(r, _)| *r)
            .expect("White icon square");
        let shapes_white = click_tall(&ctx, &mut app, white_rect.center(), &mut time_s);
        assert_eq!(app.session.prefs.infinite_theme.icon_color, Some(Color::WHITE));
        let white_tokens = Tokens::for_prefs(&app.session.prefs);
        assert_eq!(white_tokens.header_fg, egui::Color32::WHITE);
        assert_eq!(white_tokens.icon_fg, egui::Color32::WHITE);

        // Click Auto to restore automatic icon color, then Reset to restore Auto-contrast ON too.
        let auto_r = find_text_rect_in_shapes(&shapes_white, "Auto").expect("Auto icon color chip");
        let shapes_auto_icon = click_tall(&ctx, &mut app, auto_r.center(), &mut time_s);
        assert!(app.session.prefs.infinite_theme.icon_color.is_none());

        let reset_r = find_text_rect_in_shapes(&shapes_auto_icon, "Reset").expect("Reset button");
        let _ = click_tall(&ctx, &mut app, reset_r.center(), &mut time_s);
        assert!(app.session.prefs.infinite_theme.auto_contrast);
        assert!(app.session.prefs.infinite_theme.icon_color.is_none());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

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
                    egui::vec2(1280.0, 800.0),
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
                    egui::vec2(1280.0, 800.0),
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
        assert!(find_text_center(&shapes, "Reset Tool").is_some());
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
        let reset_pos = find_text_center(&shapes_custom, "Reset").expect("Reset shortcuts button");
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
    fn narrow_infinite_theme_panel_stays_compact_vertically() {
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

        let hint_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes,
            "UI only · documents unchanged",
        )
        .expect("Infinite hint text");
        let reset_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Reset")
            .expect("Infinite Reset button");
        let auto_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
            &shapes,
            "Auto-adapt canvas colors to theme",
        )
        .expect("Auto-adapt switch");

        let gap_hint_to_reset = reset_r.top() - hint_r.bottom();
        let gap_reset_to_auto = auto_r.top() - reset_r.bottom();
        assert!(
            (0.0..=24.0).contains(&gap_hint_to_reset),
            "Reset button must sit directly below hint without stretching vertically (gap={gap_hint_to_reset:.1}, hint={hint_r:?}, reset={reset_r:?})"
        );
        assert!(
            (0.0..=40.0).contains(&gap_reset_to_auto),
            "Auto-adapt switch must sit closely below Reset button (gap={gap_reset_to_auto:.1}, reset={reset_r:?}, auto={auto_r:?})"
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
            let settings_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Settings")
                .expect("Settings title");
            let subtitle_r = auto_contrast_ui_tests::find_text_rect_in_shapes(
                &shapes,
                "Hardware stylus shortcuts, studio appearance, and system info.",
            )
            .expect("Settings subtitle");
            let theme_color_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Theme color")
                    .expect("Theme color label must not truncate to ellipsis");
            let hex_pill_r = auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, hex)
                .expect("Infinite hex readout pill");
            let icon_color_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Icon color")
                    .expect("Icon color label must fit cleanly");
            let custom_icon_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Custom")
                    .expect("Custom icon chip");
            let auto_contrast_r =
                auto_contrast_ui_tests::find_text_rect_in_shapes(&shapes, "Auto-contrast")
                    .expect("Auto-contrast checkbox");

            for (label, rect) in [
                ("Settings", settings_r),
                ("subtitle", subtitle_r),
                ("Theme color", theme_color_r),
                ("hex pill", hex_pill_r),
                ("Icon color", icon_color_r),
                ("Custom icon chip", custom_icon_r),
                ("Auto-contrast", auto_contrast_r),
            ] {
                assert!(
                    rect.left() >= panel_left_min + 8.0 && rect.right() <= 1440.0 - 4.0,
                    "{theme} {hex}: {label} rect {rect:?} overflowed right panel bounds [{panel_left_min}..1440]"
                );
            }
            assert!(
                theme_color_r.right() < hex_pill_r.left(),
                "{theme} {hex}: Theme color label {theme_color_r:?} should sit to the left of hex pill {hex_pill_r:?}"
            );
            assert!(
                icon_color_r.right() < custom_icon_r.left(),
                "{theme} {hex}: Icon color label {icon_color_r:?} should sit to the left of icon controls {custom_icon_r:?}"
            );
        }
    }
}

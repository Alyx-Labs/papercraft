//! Centered modal dialog for browsing studio themes, switching presets, and launching the
//! custom theme editor, plus shared studio preview artwork used by the Appearance settings card.

use egui::emath::GuiRounding as _;
use egui::{Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_doc::{
    InfiniteThemeConfig, InfiniteThemePreset, MAX_INFINITE_THEME_PRESETS, UiTheme,
};
use serde_json::json;

use crate::icons::{
    Icon, SquareButtonSpec, SwitchLayout, SwitchOption, paint_icon, paint_icon_with_active,
    segmented_switch, sized_borderless_icon_button,
};
use crate::modal::{ACTION_BUTTON_HEIGHT, primary_action_button};
use crate::theme::{Tokens, ui_button_font, ui_regular_font};
use crate::{InfinitePresetTab, PaperCraftApp};

const BUILTIN_LIGHT_ID: &str = "builtin_light";
const BUILTIN_DARK_ID: &str = "builtin_dark";

pub(crate) const ACTIVE_THEME_PREVIEW_HEIGHT: f32 = 116.0;
const MODAL_CARD_PREVIEW_HEIGHT_WIDE: f32 = 96.0;
const MODAL_CARD_PREVIEW_HEIGHT_COMPACT: f32 = 86.0;
const MODAL_GRID_MAX_HEIGHT: f32 = 412.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveThemeSummary {
    pub(crate) name: String,
    pub(crate) meta: String,
    pub(crate) is_infinite: bool,
    pub(crate) is_custom_preset: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemeCardKind {
    BuiltinLight,
    BuiltinDark,
    StarterPreset,
    CustomPreset,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemeCardAction {
    None,
    Apply,
    Edit,
    Delete,
}

/// Resolves the display title and plain-English subtitle for whichever theme is currently active.
pub(crate) fn active_theme_summary(
    theme: UiTheme,
    infinite: InfiniteThemeConfig,
    user_presets: &[InfiniteThemePreset],
) -> ActiveThemeSummary {
    let clean_inf = infinite.sanitized();
    if !clean_inf.enabled {
        let (name, meta) = match theme {
            UiTheme::Light => ("Light", "Built-in · Light studio"),
            UiTheme::Dark => ("Dark", "Built-in · Dark studio"),
        };
        return ActiveThemeSummary {
            name: name.to_string(),
            meta: meta.to_string(),
            is_infinite: false,
            is_custom_preset: false,
        };
    }

    if let Some(preset) = papercraft_doc::starter_infinite_theme_presets()
        .into_iter()
        .find(|p| p.matches_active(theme, clean_inf))
    {
        return ActiveThemeSummary {
            name: preset.name,
            meta: format!("Built-in · {} base", preset.base_theme.label()),
            is_infinite: true,
            is_custom_preset: false,
        };
    }

    if let Some(preset) = user_presets
        .iter()
        .find(|p| p.matches_active(theme, clean_inf))
    {
        let clean = preset.sanitized();
        return ActiveThemeSummary {
            name: clean.name,
            meta: format!("Custom · {} base", clean.base_theme.label()),
            is_infinite: true,
            is_custom_preset: true,
        };
    }

    ActiveThemeSummary {
        name: "Custom Theme".to_string(),
        meta: format!("Custom · {} base", theme.label()),
        is_infinite: true,
        is_custom_preset: false,
    }
}

/// Opens the Themes modal on the tab matching the currently active theme.
pub(crate) fn open(app: &mut PaperCraftApp) {
    let summary = active_theme_summary(
        app.session.prefs.theme,
        app.session.prefs.infinite_theme,
        &app.session.prefs.infinite_theme_presets,
    );
    app.view.infinite_presets_tab = if summary.is_custom_preset {
        InfinitePresetTab::Custom
    } else {
        InfinitePresetTab::Starter
    };
    crate::modal::open(app, crate::modal::ActiveModal::ThemePicker);
}

#[derive(Clone, Copy)]
struct PreviewMetrics {
    compact: bool,
    radius: u8,
    header_h: f32,
    toolbar_h: f32,
    side_w: f32,
    icon_d: f32,
    tab_font: f32,
}

impl PreviewMetrics {
    fn from_size(width: f32, height: f32) -> Self {
        let compact = width < 185.0 || height < 90.0;
        let spacious = height >= 108.0 && width >= 240.0;
        Self {
            compact,
            radius: if spacious { 10 } else { 8 },
            header_h: if spacious {
                25.0
            } else if compact {
                20.0
            } else {
                22.0
            },
            toolbar_h: if spacious {
                21.0
            } else if compact {
                17.0
            } else {
                19.0
            },
            side_w: if spacious {
                (width * 0.28).clamp(68.0, 102.0)
            } else if compact {
                (width * 0.28).clamp(36.0, 50.0)
            } else {
                (width * 0.29).clamp(48.0, 78.0)
            }
            .round_ui(),
            icon_d: if spacious {
                11.5
            } else if compact {
                9.5
            } else {
                10.5
            },
            tab_font: if spacious {
                10.5
            } else if compact {
                9.0
            } else {
                9.5
            },
        }
    }
}

/// Unified studio mockup drawn exclusively from `preview`'s own color tokens.
///
/// Used across the Appearance active-theme preview card, every preset card in the Themes modal,
/// and the live preview inside the custom theme editor modal.
pub(crate) fn draw_studio_theme_preview(
    ui: &mut egui::Ui,
    preview: &Tokens,
    width: f32,
    height: f32,
    tab_label: Option<&str>,
    active_badge: Option<&Tokens>,
) {
    let safe_w = if width.is_finite() {
        width.max(96.0)
    } else {
        180.0
    };
    let safe_h = if height.is_finite() {
        height.max(64.0)
    } else {
        MODAL_CARD_PREVIEW_HEIGHT_WIDE
    };
    let m = PreviewMetrics::from_size(safe_w, safe_h);

    let (rect, _) = ui.allocate_exact_size(Vec2::new(safe_w, safe_h), Sense::hover());
    if !ui.is_rect_visible(rect) || !rect.is_positive() {
        return;
    }

    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(m.radius), preview.canvas_bg);

    let header_rect = paint_preview_header(p, rect, preview, m, tab_label);
    let body_top = paint_preview_toolbar(p, rect, header_rect.bottom(), preview, m);
    let side = paint_preview_sidebar(p, rect, body_top, preview, m);
    paint_preview_page(p, rect, side.right(), body_top, preview, m);

    if let Some(shell_tokens) = active_badge {
        let badge_center = pos2(rect.right() - 12.0, rect.bottom() - 12.0).round_ui();
        p.circle_filled(badge_center, 9.0, shell_tokens.accent);
        p.circle_stroke(badge_center, 9.0, Stroke::new(1.5, shell_tokens.field_bg));
        paint_icon(
            p,
            Rect::from_center_size(badge_center, Vec2::splat(10.5)),
            Icon::Check,
            shell_tokens.on_accent,
        );
    }

    p.rect_stroke(
        rect,
        CornerRadius::same(m.radius),
        Stroke::new(1.0, preview.border),
        StrokeKind::Inside,
    );
}

fn paint_preview_header(
    p: &egui::Painter,
    rect: Rect,
    preview: &Tokens,
    m: PreviewMetrics,
    tab_label: Option<&str>,
) -> Rect {
    let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + m.header_h));
    p.rect_filled(
        header_rect,
        CornerRadius {
            nw: m.radius,
            ne: m.radius,
            sw: 0,
            se: 0,
        },
        preview.tab_strip_bg,
    );

    let icon_cy = header_rect.center().y.round_ui();
    let pad_l = if m.compact { 7.0 } else { 10.0 };
    let mut hx = header_rect.left() + pad_l;
    let nav_icons: &[Icon] = if rect.width() >= 158.0 {
        &[Icon::Home, Icon::Folder]
    } else {
        &[Icon::Home]
    };
    let step_x = m.icon_d + if m.compact { 4.5 } else { 5.5 };
    for &icon in nav_icons {
        let ir = Rect::from_center_size(
            pos2((hx + m.icon_d * 0.5).round_ui(), icon_cy),
            Vec2::splat(m.icon_d),
        );
        paint_icon(p, ir, icon, preview.tab_strip_fg);
        hx += step_x;
    }

    let right_gear_x = (header_rect.right() - pad_l - m.icon_d * 0.5).round_ui();
    let gear_rect = Rect::from_center_size(pos2(right_gear_x, icon_cy), Vec2::splat(m.icon_d));
    paint_icon(p, gear_rect, Icon::Settings, preview.tab_strip_fg);

    let label_text = tab_label.unwrap_or("Notebook");
    let tab_galley = p.layout_no_wrap(
        label_text.to_string(),
        ui_button_font(m.tab_font),
        preview.header_fg,
    );
    let tab_left = (hx + if m.compact { 3.0 } else { 5.0 }).round_ui();
    let max_tab_w = (gear_rect.left() - tab_left - 6.0).max(34.0);
    let tab_pad_x = if m.compact { 6.0 } else { 9.0 };
    let tab_w = (tab_galley.size().x + tab_pad_x * 2.0)
        .clamp(40.0_f32.min(max_tab_w), max_tab_w)
        .round_ui();
    let tab_top = (header_rect.top() + if m.compact { 2.5 } else { 3.0 }).round_ui();
    let tab_rect = Rect::from_min_max(
        pos2(tab_left, tab_top),
        pos2(tab_left + tab_w, header_rect.bottom()),
    );
    p.rect_filled(
        tab_rect,
        CornerRadius {
            nw: if m.compact { 4 } else { 6 },
            ne: if m.compact { 4 } else { 6 },
            sw: 0,
            se: 0,
        },
        preview.header_bg,
    );
    // Align the label horizontally to the active tab pill and optically on the midline so
    // it never rides high or tilts off the baseline relative to the tab icons.
    let clip = tab_rect.shrink2(Vec2::new(4.0, 0.0));
    let text_x = if tab_galley.size().x + 8.0 <= tab_rect.width() {
        (tab_rect.center().x - tab_galley.size().x * 0.5).round_ui()
    } else {
        (clip.left() + 2.0).round_ui()
    };
    let text_y = (tab_rect.center().y - tab_galley.size().y * 0.5 + 0.25).round_ui();
    p.with_clip_rect(clip)
        .galley(pos2(text_x, text_y), tab_galley, preview.header_fg);
    header_rect
}

fn paint_preview_toolbar(
    p: &egui::Painter,
    rect: Rect,
    top: f32,
    preview: &Tokens,
    m: PreviewMetrics,
) -> f32 {
    let toolbar_bar = Rect::from_min_max(
        pos2(rect.left(), top),
        pos2(rect.right(), top + m.toolbar_h),
    );
    p.rect_filled(toolbar_bar, CornerRadius::ZERO, preview.header_bg);

    let tool_cy = toolbar_bar.center().y.round_ui();
    let tool_d = if m.compact { 9.5 } else { 10.5 };
    let pill_w = if m.compact { 18.0 } else { 22.0 };
    let pill_h = if m.compact { 13.0 } else { 15.0 };
    let first_x = (toolbar_bar.left() + if m.compact { 15.0 } else { 20.0 }).round_ui();
    let active_pill = Rect::from_center_size(pos2(first_x, tool_cy), Vec2::new(pill_w, pill_h));
    p.rect_filled(active_pill, CornerRadius::same(4), preview.header_active_bg);
    paint_icon_with_active(
        p,
        Rect::from_center_size(active_pill.center(), Vec2::splat(tool_d)),
        Icon::FountainPen,
        preview.header_active_fg,
        true,
    );
    let tool_step = if m.compact { 16.0 } else { 20.0 };
    let mut last_tool_right = active_pill.right();
    for (idx, icon) in [Icon::Highlighter, Icon::Eraser].into_iter().enumerate() {
        let cx = (first_x + 2.0 + tool_step * (idx + 1) as f32).round_ui();
        let ir = Rect::from_center_size(pos2(cx, tool_cy), Vec2::splat(tool_d));
        paint_icon(p, ir, icon, preview.header_fg_muted);
        last_tool_right = ir.right();
    }

    let dot_r = if m.compact { 2.8 } else { 3.5 };
    let dot_step = if m.compact { 9.5 } else { 12.5 };
    let dot_colors = [
        Color32::from_rgb(0x1E, 0x29, 0x3B),
        preview.accent,
        Color32::from_rgb(0xDC, 0x26, 0x26),
    ];
    for (idx, col) in dot_colors.into_iter().enumerate() {
        let cx = (toolbar_bar.right() - if m.compact { 9.0 } else { 13.0 } - idx as f32 * dot_step)
            .round_ui();
        if cx - dot_r > last_tool_right + 8.0 {
            p.circle_filled(pos2(cx, tool_cy), dot_r, col);
            p.circle_stroke(
                pos2(cx, tool_cy),
                dot_r,
                Stroke::new(0.8, preview.header_border),
            );
        }
    }
    p.hline(
        toolbar_bar.x_range(),
        toolbar_bar.bottom(),
        Stroke::new(1.0, preview.header_border),
    );
    toolbar_bar.bottom()
}

fn paint_preview_sidebar(
    p: &egui::Painter,
    rect: Rect,
    body_top: f32,
    preview: &Tokens,
    m: PreviewMetrics,
) -> Rect {
    let side = Rect::from_min_max(
        pos2(rect.left(), body_top),
        pos2(rect.left() + m.side_w, rect.bottom()),
    );
    p.rect_filled(
        side,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: m.radius,
            se: 0,
        },
        preview.panel_bg,
    );
    p.vline(
        side.right(),
        body_top..=rect.bottom(),
        Stroke::new(1.0, preview.border),
    );

    let pad = if m.compact { 6.0 } else { 8.0 };
    let cta_h = if m.compact { 13.5 } else { 16.0 };
    let cta_bottom_pad = if m.compact { 5.5 } else { 7.0 };
    let cta = Rect::from_min_size(
        pos2(
            (side.left() + pad).round_ui(),
            (rect.bottom() - cta_bottom_pad - cta_h).round_ui(),
        ),
        Vec2::new((m.side_w - pad * 2.0).max(16.0).round_ui(), cta_h),
    );
    let thumb_top = (body_top + if m.compact { 6.0 } else { 7.5 }).round_ui();
    let thumb_h = (cta.top() - thumb_top - if m.compact { 5.0 } else { 6.5 }).max(14.0);
    let thumb_rect = Rect::from_min_size(
        pos2((side.left() + pad).round_ui(), thumb_top),
        Vec2::new((m.side_w - pad * 2.0).max(16.0).round_ui(), thumb_h),
    );
    p.rect_filled(
        thumb_rect,
        CornerRadius::same(if m.compact { 3 } else { 4 }),
        Color32::WHITE,
    );
    p.rect_stroke(
        thumb_rect,
        CornerRadius::same(if m.compact { 3 } else { 4 }),
        Stroke::new(1.1, preview.accent),
        StrokeKind::Inside,
    );
    let tlx = (thumb_rect.left() + 4.5).round_ui();
    let tlw = (thumb_rect.width() - 9.0).max(4.0);
    let line_gap = if thumb_h >= 26.0 { 5.5 } else { 4.5 };
    for (i, frac) in [0.68_f32, 0.88, 0.56].into_iter().enumerate() {
        let ly = (thumb_rect.top() + 5.5 + i as f32 * line_gap).round_ui();
        if ly + 2.0 <= thumb_rect.bottom() - 3.5 {
            p.rect_filled(
                Rect::from_min_size(pos2(tlx, ly), Vec2::new((tlw * frac).round_ui(), 1.5)),
                CornerRadius::same(1),
                Color32::from_rgb(0x94, 0xA3, 0xB8).gamma_multiply(0.55),
            );
        }
    }

    p.rect_filled(
        cta,
        CornerRadius::same(if m.compact { 3 } else { 4 }),
        preview.primary_btn_bg,
    );
    if cta.width() >= 48.0 {
        let font_sz = if m.compact { 8.5 } else { 9.5 };
        let new_g = p.layout_no_wrap(
            "New".to_string(),
            ui_button_font(font_sz),
            preview.primary_btn_fg,
        );
        let icon_d = 9.0;
        let gap = 3.0;
        let start_x = (cta.center().x - (icon_d + gap + new_g.size().x) * 0.5).round_ui();
        let cy = cta.center().y.round_ui();
        let plus_r = Rect::from_center_size(pos2(start_x + icon_d * 0.5, cy), Vec2::splat(icon_d));
        paint_icon(p, plus_r, Icon::Plus, preview.primary_btn_fg);
        let text_y = (cy - new_g.size().y * 0.5 + 0.25).round_ui();
        p.galley(
            pos2((plus_r.right() + gap).round_ui(), text_y),
            new_g,
            preview.primary_btn_fg,
        );
    } else {
        paint_icon(
            p,
            Rect::from_center_size(cta.center().round_ui(), Vec2::splat(9.0)),
            Icon::Plus,
            preview.primary_btn_fg,
        );
    }
    side
}

fn paint_preview_page(
    p: &egui::Painter,
    rect: Rect,
    side_right: f32,
    body_top: f32,
    preview: &Tokens,
    m: PreviewMetrics,
) {
    let pad_x = if m.compact { 7.0 } else { 11.0 };
    let pad_y = if m.compact { 6.0 } else { 8.5 };
    let page = Rect::from_min_max(
        pos2(
            (side_right + pad_x).round_ui(),
            (body_top + pad_y).round_ui(),
        ),
        pos2(
            (rect.right() - pad_x).round_ui(),
            (rect.bottom() - pad_y).round_ui(),
        ),
    );
    if page.width() <= 18.0 || page.height() <= 14.0 {
        return;
    }
    let page_r = CornerRadius::same(if m.compact { 3 } else { 5 });
    p.rect_filled(page, page_r, Color32::WHITE);
    p.rect_stroke(
        page,
        page_r,
        Stroke::new(1.0, Color32::from_rgb(0xDC, 0xE2, 0xEC)),
        StrokeKind::Inside,
    );
    let inner_pad = if m.compact { 6.0 } else { 9.0 };
    let lx = (page.left() + inner_pad).round_ui();
    let lw = (page.width() - inner_pad * 2.0).max(4.0);
    p.rect_filled(
        Rect::from_min_size(
            pos2(
                lx,
                (page.top() + if m.compact { 6.0 } else { 8.0 }).round_ui(),
            ),
            Vec2::new((lw * 0.58).round_ui(), if m.compact { 2.5 } else { 3.5 }),
        ),
        CornerRadius::same(1),
        preview.accent,
    );
    let caption_galley = (page.width() >= 112.0 && page.height() >= 44.0)
        .then(|| {
            p.layout_no_wrap(
                "Paper & ink unchanged".to_string(),
                ui_regular_font(9.0),
                Color32::from_rgb(0x64, 0x74, 0x8B),
            )
        })
        .filter(|g| g.size().x + inner_pad * 2.0 <= page.width());
    let caption_top = caption_galley
        .as_ref()
        .map(|g| (page.bottom() - g.size().y - 5.5).round_ui());
    let max_line_y = caption_top.map_or(page.bottom() - 4.0, |top| top - 4.0);
    let line_start_y = page.top() + if m.compact { 12.5 } else { 17.0 };
    let line_step = if m.compact { 5.5 } else { 7.0 };
    for (i, frac) in [0.92_f32, 0.76, 0.84].into_iter().enumerate() {
        let ly = (line_start_y + i as f32 * line_step).round_ui();
        if ly + 2.0 > max_line_y {
            break;
        }
        p.rect_filled(
            Rect::from_min_size(pos2(lx, ly), Vec2::new((lw * frac).round_ui(), 1.6)),
            CornerRadius::same(1),
            Color32::from_rgb(0x64, 0x74, 0x8B).gamma_multiply(0.45),
        );
    }
    if let (Some(caption_g), Some(top)) = (caption_galley, caption_top) {
        p.galley(
            pos2(lx, top),
            caption_g,
            Color32::from_rgb(0x64, 0x74, 0x8B),
        );
    }
}

struct ThemeCardSpec<'a> {
    id_key: &'a str,
    name: &'a str,
    meta: &'a str,
    tooltip: &'a str,
    preview_tokens: &'a Tokens,
    preview_h: f32,
    active: bool,
    kind: ThemeCardKind,
}

fn draw_theme_card(ui: &mut egui::Ui, spec: ThemeCardSpec<'_>, t: &Tokens) -> ThemeCardAction {
    let mut action = ThemeCardAction::None;
    let editable = spec.kind == ThemeCardKind::CustomPreset;
    let card_id = ui.make_persistent_id(("theme_picker_card", spec.id_key));
    let sel_t = crate::motion::hover_factor(ui.ctx(), card_id.with("sel"), spec.active);
    let fill = crate::motion::lerp_color(t.panel_bg, t.accent_soft, sel_t);
    let border = crate::motion::lerp_color(t.surface_rim(), t.accent, sel_t);
    let stroke_w = crate::motion::lerp_f32(1.0, 2.0, sel_t);

    let card = crate::squircle::SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(stroke_w, border))
        .stroke_pad(1)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(8, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let click_min = ui.cursor().min;
            let width = ui.available_width().max(60.0);
            draw_studio_theme_preview(
                ui,
                spec.preview_tokens,
                width,
                spec.preview_h,
                None,
                spec.active.then_some(t),
            );
            ui.add_space(5.0);

            let buttons_w = if editable { 46.0 } else { 0.0 };
            let row_w = ui.available_width().max(60.0);
            let text_w = (row_w - buttons_w - if editable { 4.0 } else { 0.0 }).max(32.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(text_w, 30.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_max_width(text_w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let title = RichText::new(spec.name).size(12.5).color(if spec.active {
                            t.accent
                        } else {
                            t.text
                        });
                        ui.add(egui::Label::new(title).truncate().selectable(false));
                        ui.add(
                            egui::Label::new(
                                RichText::new(spec.meta).size(10.5).color(t.text_muted),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    },
                );
                if editable {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_spec = SquareButtonSpec {
                            size: 20.0,
                            icon_dim: 11.0,
                            corner_radius: 5,
                        };
                        if sized_borderless_icon_button(ui, Icon::Trash, btn_spec, false, true, t)
                            .on_hover_text("Delete this custom theme")
                            .clicked()
                        {
                            action = ThemeCardAction::Delete;
                        }
                        if sized_borderless_icon_button(ui, Icon::Edit, btn_spec, false, true, t)
                            .on_hover_text("Edit this custom theme")
                            .clicked()
                        {
                            action = ThemeCardAction::Edit;
                        }
                    });
                }
            });
            let click_right = (ui.cursor().max.x - buttons_w).max(click_min.x + 16.0);
            Rect::from_min_max(click_min, pos2(click_right, ui.cursor().max.y))
        });

    let click_resp = ui
        .interact(
            card.inner,
            ui.make_persistent_id(("theme_picker_card_click", spec.id_key)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(spec.tooltip);
    if click_resp.clicked() {
        action = ThemeCardAction::Apply;
    }
    click_resp.context_menu(|ui| {
        if ui.button("Apply theme").clicked() {
            action = ThemeCardAction::Apply;
            ui.close();
        }
        if editable {
            if ui.button("Edit theme").clicked() {
                action = ThemeCardAction::Edit;
                ui.close();
            }
            if ui.button("Delete theme").clicked() {
                action = ThemeCardAction::Delete;
                ui.close();
            }
        }
    });

    action
}

enum PendingAction {
    None,
    ApplyStandard(UiTheme),
    ApplyPreset(String),
    EditPreset(InfiniteThemePreset),
    DeletePreset(String),
    OpenNewTheme,
}

pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let current = app.session.prefs.theme;
    let infinite = app.session.prefs.infinite_theme.sanitized();
    let starter_presets = papercraft_doc::starter_infinite_theme_presets();
    let user_presets = app.session.prefs.infinite_theme_presets.clone();
    let can_add = user_presets.len() < MAX_INFINITE_THEME_PRESETS;

    let active_tab_idx = match app.view.infinite_presets_tab {
        InfinitePresetTab::Starter => Some(0),
        InfinitePresetTab::Custom => Some(1),
    };
    let tab_options = [
        SwitchOption::new(
            Some(Icon::Sun),
            Some("System Themes"),
            "Light, Dark, and built-in studio color palettes",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Palette),
            Some("My Presets"),
            "Your custom themes to apply, edit, or delete",
            true,
        ),
    ];
    let (clicked_tab, _) = segmented_switch(
        ui,
        "theme_picker_modal_tabs",
        &tab_options,
        active_tab_idx,
        SwitchLayout::EqualWidth,
        t,
    );
    match clicked_tab {
        Some(0) => app.view.infinite_presets_tab = InfinitePresetTab::Starter,
        Some(1) => app.view.infinite_presets_tab = InfinitePresetTab::Custom,
        _ => {}
    }

    ui.add_space(10.0);

    let avail_w = ui.available_width().max(160.0);
    let cols = if avail_w >= 540.0 {
        3
    } else if avail_w >= 250.0 {
        2
    } else {
        1
    };
    let preview_h = if avail_w >= 460.0 {
        MODAL_CARD_PREVIEW_HEIGHT_WIDE
    } else {
        MODAL_CARD_PREVIEW_HEIGHT_COMPACT
    };
    let avail_h = ui.available_height();
    let grid_max_h = if avail_h.is_finite() {
        (avail_h - 4.0).clamp(100.0, MODAL_GRID_MAX_HEIGHT)
    } else {
        MODAL_GRID_MAX_HEIGHT
    };

    let mut pending = PendingAction::None;

    let scroll_id = ui.make_persistent_id("theme_picker_grid_scroll");
    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("theme_picker_grid_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .max_height(grid_max_h)
        .min_scrolled_height(grid_max_h.min(260.0));
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }

    let tab_key = app.view.infinite_presets_tab as u8;
    let tab_order = tab_key as isize;
    let scroll_out = area.show(ui, |ui| {
        ui.set_width(ui.available_width());
        crate::modal::apply_subflow_motion(
            app,
            ui,
            crate::modal::ActiveModal::ThemePicker,
            tab_key,
            tab_order,
            |_app, ui| match tab_key {
                0 => {
                    struct SystemEntry<'a> {
                        id_key: &'a str,
                        name: &'a str,
                        meta: &'static str,
                        tooltip: String,
                        tokens: Tokens,
                        active: bool,
                        kind: ThemeCardKind,
                        preset_id: Option<&'a str>,
                    }

                    let light_tokens = Tokens::light();
                    let dark_tokens = Tokens::dark();
                    let mut entries: Vec<SystemEntry<'_>> =
                        Vec::with_capacity(starter_presets.len() + 2);
                    entries.push(SystemEntry {
                        id_key: BUILTIN_LIGHT_ID,
                        name: "Light",
                        meta: "Built-in · Standard",
                        tooltip: "Light — Bright paper-studio interface. Click to apply"
                            .to_string(),
                        tokens: light_tokens,
                        active: !infinite.enabled && current == UiTheme::Light,
                        kind: ThemeCardKind::BuiltinLight,
                        preset_id: None,
                    });
                    entries.push(SystemEntry {
                        id_key: BUILTIN_DARK_ID,
                        name: "Dark",
                        meta: "Built-in · Standard",
                        tooltip: "Dark — Low-glare dark studio interface. Click to apply"
                            .to_string(),
                        tokens: dark_tokens,
                        active: !infinite.enabled && current == UiTheme::Dark,
                        kind: ThemeCardKind::BuiltinDark,
                        preset_id: None,
                    });
                    for preset in &starter_presets {
                        let clean = preset.sanitized();
                        let meta = match clean.base_theme {
                            UiTheme::Light => "Built-in · Light",
                            UiTheme::Dark => "Built-in · Dark",
                        };
                        let tooltip = format!(
                            "{} ({}, {}) — Built-in preset. Click to apply",
                            clean.name,
                            clean.base_theme.label(),
                            clean.color.to_hex()
                        );
                        entries.push(SystemEntry {
                            id_key: preset.id.as_str(),
                            name: preset.name.as_str(),
                            meta,
                            tooltip,
                            tokens: Tokens::for_theme_with_infinite(
                                clean.base_theme,
                                clean.to_infinite_config(),
                            ),
                            active: preset.matches_active(current, infinite),
                            kind: ThemeCardKind::StarterPreset,
                            preset_id: Some(preset.id.as_str()),
                        });
                    }

                    ui.spacing_mut().item_spacing.y = 8.0;
                    for row in entries.chunks(cols) {
                        ui.columns(cols, |columns| {
                            for (col, entry) in columns.iter_mut().zip(row.iter()) {
                                if draw_theme_card(
                                    col,
                                    ThemeCardSpec {
                                        id_key: entry.id_key,
                                        name: entry.name,
                                        meta: entry.meta,
                                        tooltip: &entry.tooltip,
                                        preview_tokens: &entry.tokens,
                                        preview_h,
                                        active: entry.active,
                                        kind: entry.kind,
                                    },
                                    t,
                                ) == ThemeCardAction::Apply
                                {
                                    pending = match entry.kind {
                                        ThemeCardKind::BuiltinLight => {
                                            PendingAction::ApplyStandard(UiTheme::Light)
                                        }
                                        ThemeCardKind::BuiltinDark => {
                                            PendingAction::ApplyStandard(UiTheme::Dark)
                                        }
                                        ThemeCardKind::StarterPreset
                                        | ThemeCardKind::CustomPreset => {
                                            if let Some(pid) = entry.preset_id {
                                                PendingAction::ApplyPreset(pid.to_string())
                                            } else {
                                                PendingAction::None
                                            }
                                        }
                                    };
                                }
                            }
                        });
                    }
                    ui.add_space(4.0);
                }
                _ => {
                    if user_presets.is_empty() {
                        let empty_h = grid_max_h.min(280.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), empty_h),
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                            |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    let (badge_rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                                    ui.painter().circle_filled(
                                        badge_rect.center(),
                                        20.0,
                                        t.accent_soft,
                                    );
                                    paint_icon(
                                        ui.painter(),
                                        Rect::from_center_size(
                                            badge_rect.center(),
                                            Vec2::splat(20.0),
                                        ),
                                        Icon::Palette,
                                        t.accent,
                                    );
                                    ui.label(
                                        RichText::new("No custom themes yet")
                                            .size(14.0)
                                            .color(t.text),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Create a theme with your own UI, toolbar, icon, button, and canvas colors.",
                                            )
                                            .size(12.0)
                                            .color(t.text_muted),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(6.0);
                                    if new_theme_pill_button(ui, "Create Custom Theme", true, can_add, t)
                                        .on_hover_text("Open the custom theme editor")
                                        .clicked()
                                    {
                                        pending = PendingAction::OpenNewTheme;
                                    }
                                });
                            },
                        );
                    } else {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        for row in user_presets.chunks(cols) {
                            ui.columns(cols, |columns| {
                                for (col, preset) in columns.iter_mut().zip(row.iter()) {
                                    let clean = preset.sanitized();
                                    let meta = format!(
                                        "{} · {:.0}%",
                                        clean.base_theme.label(),
                                        clean.tint_intensity
                                    );
                                    let tooltip = format!(
                                        "{} ({}, {}) — Click to apply · Right-click for options",
                                        clean.name,
                                        clean.base_theme.label(),
                                        clean.color.to_hex()
                                    );
                                    let tokens = Tokens::for_theme_with_infinite(
                                        clean.base_theme,
                                        clean.to_infinite_config(),
                                    );
                                    let active = preset.matches_active(current, infinite);
                                    match draw_theme_card(
                                        col,
                                        ThemeCardSpec {
                                            id_key: clean.id.as_str(),
                                            name: clean.name.as_str(),
                                            meta: &meta,
                                            tooltip: &tooltip,
                                            preview_tokens: &tokens,
                                            preview_h,
                                            active,
                                            kind: ThemeCardKind::CustomPreset,
                                        },
                                        t,
                                    ) {
                                        ThemeCardAction::Apply => {
                                            pending = PendingAction::ApplyPreset(preset.id.clone());
                                        }
                                        ThemeCardAction::Edit => {
                                            pending = PendingAction::EditPreset(preset.clone());
                                        }
                                        ThemeCardAction::Delete => {
                                            pending =
                                                PendingAction::DeletePreset(preset.id.clone());
                                        }
                                        ThemeCardAction::None => {}
                                    }
                                }
                            });
                        }
                        ui.add_space(4.0);
                    }
                }
            },
        );
    });

    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() + 9.0;
        let rail_top = scroll_out.inner_rect.top() + 2.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 12.0, rail_top),
            pos2(rail_right, rail_bottom),
        );
        let interactive = app.view.active_modal == Some(crate::modal::ActiveModal::ThemePicker)
            && !app.view.motion.screen.is_exiting();
        crate::scrollbar::attach_vertical_slim(
            ui,
            app,
            &scroll_out,
            rail_rect,
            1.5,
            interactive,
            t,
        );
    }

    match pending {
        PendingAction::ApplyStandard(theme) => {
            let next_theme = match theme {
                UiTheme::Light => "Light",
                UiTheme::Dark => "Dark",
            };
            let _ = app.session.execute(
                "theme.set",
                &json!({ "theme": next_theme, "infinite_enabled": false }),
            );
        }
        PendingAction::ApplyPreset(id) => {
            let _ = app
                .session
                .execute("theme.applyInfinitePreset", &json!({ "id": id }));
        }
        PendingAction::EditPreset(preset) => {
            crate::infinite_preset_modal::open_edit_from_picker(app, &preset);
        }
        PendingAction::DeletePreset(id) => {
            let _ = app
                .session
                .execute("theme.deleteInfinitePreset", &json!({ "id": id }));
        }
        PendingAction::OpenNewTheme => {
            crate::infinite_preset_modal::open_new_from_picker(app);
        }
        PendingAction::None => {}
    }

    false
}

pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut close = false;
    let can_add = app.session.prefs.infinite_theme_presets.len() < MAX_INFINITE_THEME_PRESETS;
    let add_tip = if can_add {
        "Create a new custom studio theme"
    } else {
        "Custom theme limit reached (32 max)"
    };
    let mut open_new = false;

    ui.horizontal(|ui| {
        if new_theme_pill_button(ui, "New Theme", false, can_add, t)
            .on_hover_text(add_tip)
            .clicked()
        {
            open_new = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, "Done", true, t).clicked() {
                close = true;
            }
        });
    });

    if open_new {
        crate::infinite_preset_modal::open_new_from_picker(app);
        return false;
    }
    close
}

fn new_theme_pill_button(
    ui: &mut egui::Ui,
    label: &str,
    primary: bool,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let font_id = ui_button_font(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, t.text);
    let icon_d = 14.0;
    let gap = 6.0;
    let pad_x = 14.0;
    let width = (pad_x * 2.0 + icon_d + gap + galley.size().x).ceil();
    let size = Vec2::new(width.max(96.0), ACTION_BUTTON_HEIGHT);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let hov_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), enabled && resp.hovered());
    let radius = CornerRadius::same((ACTION_BUTTON_HEIGHT * 0.5).round() as u8);
    let (bg, fg, border) = if !enabled {
        (
            t.secondary_btn_bg(),
            t.text_muted.gamma_multiply(0.55),
            t.hairline(),
        )
    } else if primary {
        (
            crate::motion::lerp_color(t.primary_btn_bg, t.primary_btn_hover, hov_t),
            t.primary_btn_fg,
            Color32::TRANSPARENT,
        )
    } else {
        (
            crate::motion::lerp_color(t.secondary_btn_bg(), t.secondary_btn_hover_bg(), hov_t),
            t.text,
            t.control_border(),
        )
    };
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, radius, bg);
        if border.a() > 0 {
            p.rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside);
        }
        let content_w = icon_d + gap + galley.size().x;
        let start_x = rect.center().x - content_w * 0.5;
        let icon_r = Rect::from_center_size(
            pos2(start_x + icon_d * 0.5, rect.center().y),
            Vec2::splat(icon_d),
        );
        paint_icon(p, icon_r, Icon::Plus, fg);
        p.galley(
            pos2(
                icon_r.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            ),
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use papercraft_color::Color;

    #[test]
    fn active_theme_summary_resolves_standard_starter_custom_and_adhoc() {
        let off = InfiniteThemeConfig::default();
        let light = active_theme_summary(UiTheme::Light, off, &[]);
        assert_eq!(light.name, "Light");
        assert!(!light.is_infinite);
        assert!(!light.is_custom_preset);

        let dark = active_theme_summary(UiTheme::Dark, off, &[]);
        assert_eq!(dark.name, "Dark");
        assert!(!dark.is_infinite);
        assert!(!dark.is_custom_preset);

        let starter = papercraft_doc::starter_infinite_theme_presets()
            .into_iter()
            .find(|p| p.name == "Dracula")
            .unwrap();
        let starter_sum =
            active_theme_summary(starter.base_theme, starter.to_infinite_config(), &[]);
        assert_eq!(starter_sum.name, "Dracula");
        assert!(starter_sum.is_infinite);
        assert!(!starter_sum.is_custom_preset);

        let custom = InfiniteThemePreset {
            id: "custom_ocean".to_string(),
            name: "Ocean Mist".to_string(),
            base_theme: UiTheme::Light,
            color: Color::from_rgba8(0x0E, 0xA5, 0xE9, 0xFF),
            ..InfiniteThemePreset::default()
        };
        let custom_sum = active_theme_summary(
            custom.base_theme,
            custom.to_infinite_config(),
            std::slice::from_ref(&custom),
        );
        assert_eq!(custom_sum.name, "Ocean Mist");
        assert!(custom_sum.is_infinite);
        assert!(custom_sum.is_custom_preset);

        let adhoc = InfiniteThemeConfig {
            enabled: true,
            custom_color: Some(Color::from_rgba8(0x11, 0x22, 0x33, 0xFF)),
            ..InfiniteThemeConfig::default()
        };
        let adhoc_sum = active_theme_summary(UiTheme::Dark, adhoc, &[custom]);
        assert_eq!(adhoc_sum.name, "Custom Theme");
        assert!(adhoc_sum.is_infinite);
        assert!(!adhoc_sum.is_custom_preset);
    }

    #[test]
    fn theme_picker_switches_between_starter_preset_and_standard_light_dark() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = crate::SettingsTab::Appearance;

        open(&mut app);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::ThemePicker)
        );
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 1.0_f64;

        let click_label =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, label: &str| {
                let find = |shapes: &[egui::epaint::ClippedShape]| -> Option<Rect> {
                    fn visit(s: &egui::Shape, label: &str, out: &mut Vec<Rect>) {
                        match s {
                            egui::Shape::Text(t) if t.galley.text() == label => {
                                out.push(t.galley.rect.translate(t.pos.to_vec2()));
                            }
                            egui::Shape::Vec(v) => {
                                for c in v {
                                    visit(c, label, out);
                                }
                            }
                            _ => {}
                        }
                    }
                    let mut out = Vec::new();
                    for cs in shapes {
                        visit(&cs.shape, label, &mut out);
                    }
                    out.into_iter().last()
                };
                let mut target = None;
                for _ in 0..8 {
                    *time += 0.05;
                    let out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                            time: Some(*time),
                            predicted_dt: 0.05,
                            ..Default::default()
                        },
                        |ui| app.show_ui(ui),
                    );
                    if target.is_none() {
                        target = find(&out.shapes);
                    }
                    out.drop_without_applying_deltas();
                }
                let rect = target.unwrap_or_else(|| panic!("missing label `{label}`"));
                for pressed in [true, false] {
                    *time += 0.05;
                    let out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                            time: Some(*time),
                            predicted_dt: 0.05,
                            events: vec![
                                egui::Event::PointerMoved(rect.center()),
                                egui::Event::PointerButton {
                                    pos: rect.center(),
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                            ..Default::default()
                        },
                        |ui| app.show_ui(ui),
                    );
                    out.drop_without_applying_deltas();
                }
            };

        click_label(&ctx, &mut app, &mut time, "Dark");
        assert_eq!(app.session.prefs.theme, UiTheme::Dark);
        assert!(!app.session.prefs.infinite_theme.enabled);

        click_label(&ctx, &mut app, &mut time, "Asuka");
        assert!(app.session.prefs.infinite_theme.enabled);
        assert_eq!(
            active_theme_summary(
                app.session.prefs.theme,
                app.session.prefs.infinite_theme,
                &app.session.prefs.infinite_theme_presets
            )
            .name,
            "Asuka"
        );

        click_label(&ctx, &mut app, &mut time, "Light");
        assert_eq!(app.session.prefs.theme, UiTheme::Light);
        assert!(!app.session.prefs.infinite_theme.enabled);

        click_label(&ctx, &mut app, &mut time, "Done");
        assert_eq!(app.view.active_modal, None);
    }

    #[test]
    fn large_studio_preview_keeps_ruled_lines_above_caption() {
        let ctx = egui::Context::default();
        let tokens = Tokens::light();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(400.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                draw_studio_theme_preview(
                    ui,
                    &tokens,
                    320.0,
                    ACTIVE_THEME_PREVIEW_HEIGHT,
                    Some("Notebook"),
                    None,
                );
            },
        );
        let mut caption_top = None;
        let mut ruled_lines = Vec::new();
        fn visit(s: &egui::Shape, caption_top: &mut Option<f32>, ruled_lines: &mut Vec<Rect>) {
            match s {
                egui::Shape::Text(t) if t.galley.text() == "Paper & ink unchanged" => {
                    *caption_top = Some(t.pos.y + t.galley.rect.top());
                }
                egui::Shape::Rect(r) if (1.4..=1.8).contains(&r.rect.height()) => {
                    ruled_lines.push(r.rect);
                }
                egui::Shape::Vec(v) => {
                    for c in v {
                        visit(c, caption_top, ruled_lines);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            visit(&cs.shape, &mut caption_top, &mut ruled_lines);
        }
        out.drop_without_applying_deltas();
        let cap_top = caption_top.expect("caption should render in large studio preview");
        // Filter ruled lines sitting horizontally inside the page area (right of the sidebar).
        let page_lines: Vec<Rect> = ruled_lines
            .into_iter()
            .filter(|r| r.left() > 100.0)
            .collect();
        assert!(!page_lines.is_empty(), "expected ruled lines inside page");
        for line in page_lines {
            assert!(
                line.bottom() + 3.0 <= cap_top,
                "ruled line {line:?} overlapped or crowded caption top {cap_top}"
            );
        }
    }
}

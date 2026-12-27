//! New Folder, Edit Folder, Folder Color, and Delete Folder dialogs for the Notebooks Library.
//!
//! All four use the shared centered modal architecture in [`crate::modal`]:
//! focused inputs, a live folder preview, and a preset + custom color/icon picker.

use egui::{CornerRadius, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_color::Color;
use papercraft_doc::FOLDER_COLOR_PRESETS;
use serde_json::json;

use crate::PaperCraftApp;
use crate::color_picker::{paint_hue_bar_picker, paint_sv_square_picker};
use crate::icons::{Icon, compact_icon_button, paint_icon};
use crate::library_folders::{
    LibraryScope, current_scope, display_folder_path, folder_leaf, folder_parent, folder_tree,
    folder_visual_colors, known_library_folders, move_notebook_to_folder, path_within, plural,
    remap_folder_view_state, set_scope, validate_folder_name, validate_folder_relocation,
};
use crate::modal::{
    self, ActiveModal, danger_action_button, primary_action_button, secondary_action_button,
};
use crate::theme::{Tokens, to_color32};

/// Active customization tab in the New Folder and Rename Folder dialogs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FolderCustomizeTab {
    #[default]
    Color,
    Icon,
}

/// Interactive draft state for picking a custom RGB folder color.
#[derive(Clone, Debug)]
pub struct FolderColorDraftState {
    pub custom_open: bool,
    /// `[hue (0..=1), saturation (0..=1), value (0..=1)]`.
    pub hsv: [f32; 3],
    pub hex_draft: String,
}

impl Default for FolderColorDraftState {
    fn default() -> Self {
        let initial = Color::from_hex("#2563EB").unwrap_or(Color::BLACK);
        Self {
            custom_open: false,
            hsv: initial.to_hsv(),
            hex_draft: initial.to_hex(),
        }
    }
}

impl FolderColorDraftState {
    /// Synchronizes draft state from `color`, opening custom controls when a non-preset color is set.
    pub fn sync_from_color(&mut self, color: Option<Color>) {
        match color {
            Some(c) => {
                self.set_color(c);
                self.custom_open = !is_preset_folder_color(c);
            }
            None => {
                let fallback = Color::from_hex("#2563EB").unwrap_or(Color::BLACK);
                self.set_color(fallback);
                self.custom_open = false;
            }
        }
    }

    pub fn set_color(&mut self, color: Color) {
        let opaque = color.sanitized().with_alpha(1.0);
        self.hsv = opaque.to_hsv();
        self.hex_draft = opaque.to_hex();
    }

    pub fn current_color(&self) -> Color {
        Color::from_hsv(self.hsv[0], self.hsv[1], self.hsv[2], 1.0)
    }
}

fn same_rgb(a: Color, b: Color) -> bool {
    a.to_rgba8()[..3] == b.to_rgba8()[..3]
}

fn is_preset_folder_color(color: Color) -> bool {
    FOLDER_COLOR_PRESETS
        .iter()
        .filter_map(|&(_, hex)| Color::from_hex(hex))
        .any(|preset| same_rgb(color, preset))
}

/// Opens the New Folder dialog inside `parent` (`""` = top level). When
/// `move_notebook` is set, that notebook moves into the folder once it exists.
pub(crate) fn open_new_folder(app: &mut PaperCraftApp, parent: &str, move_notebook: Option<usize>) {
    app.view.folder_dialog_target.clear();
    app.view.folder_dialog_name.clear();
    app.view.folder_dialog_parent = parent.to_string();
    app.view.folder_dialog_move_notebook = move_notebook;
    app.view.folder_dialog_focus_pending = true;
    app.view.folder_dialog_color = None;
    app.view.folder_dialog_icon = None;
    app.view.folder_dialog_customize_tab = FolderCustomizeTab::Color;
    app.view.folder_color_draft.sync_from_color(None);
    modal::open(app, ActiveModal::NewFolder);
}

/// Opens the Rename Folder dialog for `path`.
pub(crate) fn open_rename_folder(app: &mut PaperCraftApp, path: &str) {
    let existing_color = app.session.prefs.folder_color(path);
    let existing_icon = app.session.prefs.folder_icon(path).map(str::to_string);
    app.view.folder_dialog_target = path.to_string();
    app.view.folder_dialog_name = folder_leaf(path).to_string();
    app.view.folder_dialog_parent = folder_parent(path).to_string();
    app.view.folder_dialog_move_notebook = None;
    app.view.folder_dialog_focus_pending = true;
    app.view.folder_dialog_color = existing_color;
    app.view.folder_dialog_icon = existing_icon;
    app.view.folder_dialog_customize_tab = FolderCustomizeTab::Color;
    app.view.folder_color_draft.sync_from_color(existing_color);
    modal::open(app, ActiveModal::RenameFolder);
}

/// Opens the Rename Notebook dialog for notebook `idx`.
pub(crate) fn open_rename_notebook(app: &mut PaperCraftApp, idx: usize) {
    let Some(doc) = app.session.notebooks.get(idx) else {
        return;
    };
    app.view.rename_notebook_index = Some(idx);
    app.view.rename_notebook_draft = doc.title.clone();
    app.view.rename_notebook_focus_pending = true;
    modal::open(app, ActiveModal::RenameNotebook);
}

/// Opens the Folder Color dialog for `path`.
pub(crate) fn open_folder_color(app: &mut PaperCraftApp, path: &str) {
    let existing_color = app.session.prefs.folder_color(path);
    app.view.folder_dialog_target = path.to_string();
    app.view.folder_dialog_move_notebook = None;
    app.view.folder_dialog_focus_pending = false;
    app.view.folder_dialog_color = existing_color;
    app.view.folder_color_draft.sync_from_color(existing_color);
    modal::open(app, ActiveModal::FolderColor);
}

/// Opens the Folder Color dialog for `path` with the custom HSV/Hex picker expanded.
pub(crate) fn open_folder_color_custom(app: &mut PaperCraftApp, path: &str) {
    open_folder_color(app, path);
    if app.view.folder_dialog_color.is_none() {
        app.view.folder_dialog_color = Some(app.view.folder_color_draft.current_color());
    }
    app.view.folder_color_draft.custom_open = true;
}

/// Opens the Tag Color dialog for `tag`.
pub(crate) fn open_tag_color(app: &mut PaperCraftApp, tag: &str) {
    let clean = papercraft_doc::sanitize_notebook_tag(tag).unwrap_or_else(|| tag.to_string());
    let existing_color = app.session.prefs.tag_color(&clean);
    app.view.tag_dialog_target = clean;
    app.view.tag_dialog_color = existing_color;
    app.view.tag_color_draft.sync_from_color(existing_color);
    modal::open(app, ActiveModal::TagColor);
}

/// Opens the Tag Color dialog for `tag` with the custom HSV/Hex picker expanded.
pub(crate) fn open_tag_color_custom(app: &mut PaperCraftApp, tag: &str) {
    open_tag_color(app, tag);
    if app.view.tag_dialog_color.is_none() {
        app.view.tag_dialog_color = Some(app.view.tag_color_draft.current_color());
    }
    app.view.tag_color_draft.custom_open = true;
}

/// Opens the Delete Folder confirmation for `path`.
pub(crate) fn open_delete_folder(app: &mut PaperCraftApp, path: &str) {
    app.view.folder_dialog_target = path.to_string();
    app.view.folder_dialog_move_notebook = None;
    modal::open(app, ActiveModal::DeleteFolder);
}

fn section_title(ui: &mut egui::Ui, title: &str, subtitle: &str, t: &Tokens) {
    ui.label(RichText::new(title).size(13.0).strong().color(t.text));
    ui.add(egui::Label::new(RichText::new(subtitle).size(11.0).color(t.text_muted)).wrap());
    ui.add_space(4.0);
}

/// Name input that grabs keyboard focus when the dialog opens. Returns `true` on Enter.
fn draw_name_field(ui: &mut egui::Ui, name: &mut String, focus_pending: &mut bool) -> bool {
    let id = ui.make_persistent_id("papercraft_folder_dialog_name");
    let resp = ui.add_sized(
        [ui.available_width(), 32.0],
        egui::TextEdit::singleline(name)
            .id(id)
            .hint_text("Folder name...")
            .char_limit(crate::library_folders::MAX_FOLDER_NAME_CHARS)
            .margin(Margin::symmetric(8, 2))
            .align(egui::Align2::LEFT_CENTER),
    );
    if *focus_pending {
        resp.request_focus();
        *focus_pending = false;
    }
    crate::record_text_edit_snapshot(ui.ctx(), &resp, name, false, false);
    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn draw_folder_color_section(
    ui: &mut egui::Ui,
    selected: &mut Option<Color>,
    draft: &mut FolderColorDraftState,
    t: &Tokens,
) {
    draw_color_section(
        ui,
        "folder",
        "folder_color_studio_collapse",
        selected,
        draft,
        t,
    );
}

fn draw_centered_folder_preview(
    ui: &mut egui::Ui,
    color: Option<Color>,
    icon: Option<&str>,
    t: &Tokens,
) {
    let svg_h = if crate::context_safe_viewport(ui.ctx()).height() < 450.0 {
        92.0
    } else {
        124.0
    };
    let svg_w = svg_h * crate::icons::FOLDER_CARD_SVG_ASPECT;
    let (band_rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(svg_w), svg_h + 4.0),
        Sense::hover(),
    );
    if ui.is_rect_visible(band_rect) {
        let svg_rect = Rect::from_center_size(band_rect.center(), Vec2::new(svg_w, svg_h));
        crate::library_folders::paint_folder_card_artwork(ui, svg_rect, color, icon, 1.0, t);
    }
}

fn draw_customize_mode_switch(ui: &mut egui::Ui, tab: &mut FolderCustomizeTab, t: &Tokens) {
    let total_w = ui.available_width().clamp(140.0, 240.0);
    let track_h = 34.0_f32;
    ui.horizontal(|ui| {
        let side_pad = ((ui.available_width() - total_w) * 0.5).max(0.0);
        if side_pad > 0.0 {
            ui.add_space(side_pad);
        }
        egui::Frame::NONE
            .fill(t.panel_bg)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::same(3))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let inner_h = (track_h - 6.0).max(24.0);
                let seg_w = ((total_w - 9.0) * 0.5).max(60.0);
                ui.horizontal(|ui| {
                    for (candidate, icon, label) in [
                        (FolderCustomizeTab::Color, Icon::Palette, "Color"),
                        (FolderCustomizeTab::Icon, Icon::Preset, "Icon"),
                    ] {
                        let active = *tab == candidate;
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(seg_w, inner_h), Sense::click());
                        let hover_t = crate::motion::hover_factor(
                            ui.ctx(),
                            resp.id.with("hov"),
                            resp.hovered(),
                        );
                        let select_t =
                            crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), active);
                        if ui.is_rect_visible(rect) {
                            let p = ui.painter();
                            let rest_fill = crate::motion::lerp_color(
                                egui::Color32::TRANSPARENT,
                                t.border.gamma_multiply(0.35),
                                hover_t,
                            );
                            let fill =
                                crate::motion::lerp_color(rest_fill, t.accent_soft, select_t);
                            if fill.a() > 0 {
                                p.rect_filled(rect, CornerRadius::same(6), fill);
                            }
                            if select_t > 0.01 {
                                p.rect_stroke(
                                    rect,
                                    CornerRadius::same(6),
                                    Stroke::new(1.0, t.accent.gamma_multiply(select_t)),
                                    StrokeKind::Inside,
                                );
                            }
                            let text_fg = crate::motion::lerp_color(
                                crate::motion::lerp_color(t.text_muted, t.text, hover_t * 0.5),
                                t.accent,
                                select_t,
                            );
                            let icon_fg = crate::motion::lerp_color(
                                crate::motion::lerp_color(
                                    t.icon_fg_muted,
                                    t.icon_fg,
                                    hover_t * 0.5,
                                ),
                                t.accent_icon_fg(),
                                select_t,
                            );
                            let galley = p.layout_no_wrap(
                                label.to_string(),
                                egui::FontId::proportional(12.5),
                                text_fg,
                            );
                            let icon_sz = 14.0;
                            let gap = 6.0;
                            let content_w = icon_sz + gap + galley.size().x;
                            let start_x = rect.center().x - content_w * 0.5;
                            let icon_rect = Rect::from_center_size(
                                pos2(start_x + icon_sz * 0.5, rect.center().y),
                                Vec2::splat(icon_sz),
                            );
                            paint_icon(p, icon_rect, icon, icon_fg);
                            p.galley(
                                pos2(
                                    icon_rect.right() + gap,
                                    rect.center().y - galley.size().y * 0.5,
                                ),
                                galley,
                                text_fg,
                            );
                        }
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(match candidate {
                                FolderCustomizeTab::Color => "Choose a color for this folder",
                                FolderCustomizeTab::Icon => "Choose an icon for this folder",
                            })
                            .clicked()
                        {
                            *tab = candidate;
                        }
                    }
                });
            });
    });
}

fn draw_folder_icon_picker(ui: &mut egui::Ui, selected: &mut Option<String>, t: &Tokens) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        let tile_size = Vec2::splat(32.0);

        let (none_rect, none_resp) = ui.allocate_exact_size(tile_size, Sense::click());
        if ui.is_rect_visible(none_rect) {
            let p = ui.painter();
            let center = none_rect.center();
            let none_selected = selected.is_none();
            let hover_t = crate::motion::hover_factor(
                ui.ctx(),
                none_resp.id.with("hov"),
                none_resp.hovered() && !none_selected,
            );
            let select_t =
                crate::motion::hover_factor(ui.ctx(), none_resp.id.with("sel"), none_selected);
            let fill = if none_selected {
                t.accent_soft
            } else {
                crate::motion::lerp_color(t.panel_bg, t.border.gamma_multiply(0.45), hover_t)
            };
            let stroke_c = crate::motion::lerp_color(t.border, t.accent, select_t);
            let stroke_w = crate::motion::lerp_f32(1.0, 1.5, select_t);
            p.rect_filled(none_rect, CornerRadius::same(7), fill);
            p.rect_stroke(
                none_rect,
                CornerRadius::same(7),
                Stroke::new(stroke_w, stroke_c),
                StrokeKind::Inside,
            );
            p.circle_stroke(center, 7.5, Stroke::new(1.2, t.text_muted));
            let offset = Vec2::splat(5.0);
            p.line_segment(
                [center - offset, center + offset],
                Stroke::new(1.2, t.text_muted),
            );
        }
        if none_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("No icon — show only the folder color")
            .clicked()
        {
            *selected = None;
        }

        for &(label, token, _) in crate::library_folders::FOLDER_ICON_PRESETS {
            let active =
                crate::library_folders::folder_icon_value_matches(selected.as_deref(), token);
            let (rect, resp) = ui.allocate_exact_size(tile_size, Sense::click());
            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                let hover_t =
                    crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
                let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), active);
                let rest_fill =
                    crate::motion::lerp_color(t.panel_bg, t.border.gamma_multiply(0.45), hover_t);
                let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, select_t);
                let stroke = Stroke::new(
                    crate::motion::lerp_f32(1.0, 1.5, select_t),
                    crate::motion::lerp_color(t.border, t.accent, select_t),
                );
                p.rect_filled(rect, CornerRadius::same(7), fill);
                p.rect_stroke(rect, CornerRadius::same(7), stroke, StrokeKind::Inside);
                let fg = crate::motion::lerp_color(t.text, t.accent, select_t);
                crate::library_folders::paint_folder_icon(ui, rect.center(), 18.0, token, fg);
            }
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(label)
                .clicked()
            {
                *selected = Some(token.to_string());
            }
        }
    });
}

fn draw_folder_appearance_customizer(
    ui: &mut egui::Ui,
    tab: &mut FolderCustomizeTab,
    selected_color: &mut Option<Color>,
    draft: &mut FolderColorDraftState,
    selected_icon: &mut Option<String>,
    t: &Tokens,
) {
    draw_centered_folder_preview(ui, *selected_color, selected_icon.as_deref(), t);
    ui.add_space(10.0);
    draw_customize_mode_switch(ui, tab, t);
    ui.add_space(10.0);
    let body_opacity = crate::motion::step_reveal_key(
        ui.ctx(),
        ui.make_persistent_id("folder_customize_tab_fade"),
        *tab,
        crate::motion::MICRO_DURATION_S,
    );
    ui.scope(|ui| {
        ui.multiply_opacity(body_opacity);
        match *tab {
            FolderCustomizeTab::Color => {
                draw_color_controls_body(
                    ui,
                    "folder",
                    "folder_color_studio_collapse",
                    selected_color,
                    draft,
                    true,
                    t,
                );
            }
            FolderCustomizeTab::Icon => {
                draw_folder_icon_picker(ui, selected_icon, t);
            }
        }
    });
}

fn draw_color_section(
    ui: &mut egui::Ui,
    target_noun: &str,
    collapse_salt: &str,
    selected: &mut Option<Color>,
    draft: &mut FolderColorDraftState,
    t: &Tokens,
) {
    section_title(
        ui,
        "Color",
        "Pick a preset color or craft any custom shade.",
        t,
    );
    draw_color_controls_body(ui, target_noun, collapse_salt, selected, draft, false, t);
}

#[allow(clippy::too_many_arguments)]
fn draw_color_controls_body(
    ui: &mut egui::Ui,
    target_noun: &str,
    collapse_salt: &str,
    selected: &mut Option<Color>,
    draft: &mut FolderColorDraftState,
    centered: bool,
    t: &Tokens,
) {
    let is_custom = selected.is_some_and(|c| !is_preset_folder_color(c));
    let avail_w = ui.available_width();
    let dot_target = if avail_w < 420.0 { 28.0 } else { 24.0 };
    let dot_size = Vec2::splat(dot_target);
    let spacing_x = 5.0_f32;
    let divider_w = 8.0_f32;
    let dot_count = 2 + FOLDER_COLOR_PRESETS.len();
    let total_row_w = dot_count as f32 * dot_target + divider_w + dot_count as f32 * spacing_x;
    let side_pad = if centered && total_row_w <= avail_w {
        ((avail_w - total_row_w) * 0.5).max(0.0)
    } else {
        0.0
    };

    let mut draw_swatches = |ui: &mut egui::Ui| {
        let custom_preview = selected
            .filter(|c| !is_preset_folder_color(*c))
            .unwrap_or_else(|| draft.current_color());
        let custom_tip =
            "Custom color — Click to pick any color using HSV sliders or a #RRGGBB hex code";
        if crate::toolbar::wildcard_dot_sized(
            ui,
            dot_size,
            custom_preview,
            is_custom || draft.custom_open,
            custom_tip,
            t,
        )
        .clicked()
        {
            draft.custom_open = !draft.custom_open;
            if draft.custom_open && selected.is_none() {
                *selected = Some(draft.current_color());
            }
        }

        crate::toolbar::swatch_hairline_divider(ui, Vec2::new(divider_w, dot_target), false, t);

        let (def_rect, def_resp) = ui.allocate_exact_size(dot_size, Sense::click());
        if ui.is_rect_visible(def_rect) {
            let p = ui.painter();
            let center = def_rect.center();
            let scale = (dot_target / 20.0).clamp(1.0, 1.4);
            let def_selected = selected.is_none();
            let hover_t = crate::motion::hover_factor(
                ui.ctx(),
                def_resp.id.with("hov"),
                def_resp.hovered() && !def_selected,
            );
            let select_t =
                crate::motion::hover_factor(ui.ctx(), def_resp.id.with("sel"), def_selected);
            let dot_r = 6.5 * scale;
            let ring_r = crate::motion::lerp_f32(
                crate::motion::lerp_f32(dot_r, 7.9 * scale, hover_t),
                8.3 * scale,
                select_t,
            );
            let rest_c = crate::motion::lerp_color(t.border, t.text_muted, hover_t);
            let ring_c = crate::motion::lerp_color(rest_c, t.accent, select_t);
            let ring_w = crate::motion::lerp_f32(
                crate::motion::lerp_f32(0.9 * scale, 1.4 * scale, hover_t),
                1.8 * scale,
                select_t,
            );
            p.circle_filled(center, dot_r, t.panel_bg);
            p.circle_stroke(center, ring_r, Stroke::new(ring_w, ring_c));
            let offset = Vec2::splat(3.9 * scale);
            p.line_segment(
                [center - offset, center + offset],
                Stroke::new(1.1 * scale, t.text_muted),
            );
        }
        if def_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("Use the default theme {target_noun} color"))
            .clicked()
        {
            *selected = None;
            draft.custom_open = false;
        }

        for &(name, hex) in FOLDER_COLOR_PRESETS {
            let Some(swatch) = Color::from_hex(hex) else {
                continue;
            };
            let active = selected.is_some_and(|c| same_rgb(c, swatch));
            let tip = format!("{name} ({hex})");
            if crate::toolbar::color_dot_sized(ui, dot_size, swatch, active, &tip, t)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *selected = Some(swatch);
                draft.set_color(swatch);
                draft.custom_open = false;
            }
        }
    };

    if side_pad > 0.0 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side_pad);
            ui.spacing_mut().item_spacing.x = spacing_x;
            draw_swatches(ui);
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(spacing_x, 6.0);
            draw_swatches(ui);
        });
    }

    let custom_id = ui.make_persistent_id(collapse_salt);
    crate::motion::animated_collapse(ui, custom_id, draft.custom_open, 178.0, |ui| {
        ui.add_space(8.0);
        draw_inline_color_studio(ui, target_noun, selected, draft, t);
    });
}

fn draw_inline_color_studio(
    ui: &mut egui::Ui,
    target_noun: &str,
    selected: &mut Option<Color>,
    draft: &mut FolderColorDraftState,
    t: &Tokens,
) {
    egui::Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let sv_w = (ui.available_width() - 26.0).max(120.0);
                    let mut changed =
                        paint_sv_square_picker(ui, Vec2::new(sv_w, 72.0), &mut draft.hsv, t);
                    changed |=
                        paint_hue_bar_picker(ui, Vec2::new(16.0, 72.0), true, &mut draft.hsv[0], t);
                    if changed {
                        let c = draft.current_color();
                        draft.hex_draft = c.to_hex();
                        *selected = Some(c);
                    }
                });
                draw_color_hex_row(ui, target_noun, selected, draft, t);
            });
        });
}

fn draw_color_hex_row(
    ui: &mut egui::Ui,
    target_noun: &str,
    selected: &mut Option<Color>,
    draft: &mut FolderColorDraftState,
    t: &Tokens,
) {
    let current = draft.current_color();
    let [r, g, b, _] = current.to_rgba8();
    let draw_hex_field =
        |ui: &mut egui::Ui, draft: &mut FolderColorDraftState, selected: &mut Option<Color>| {
            let (swatch_rect, _) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::hover());
            ui.painter()
                .rect_filled(swatch_rect, 5.0, to_color32(current));
            ui.painter().rect_stroke(
                swatch_rect,
                5.0,
                Stroke::new(1.0, t.border),
                StrokeKind::Inside,
            );
            crate::theme::studio_row_label(
                ui,
                RichText::new("Hex").size(11.5).color(t.text_muted),
                28.0,
            );
            let hex_resp = ui.add_sized(
                [78.0, 26.0],
                egui::TextEdit::singleline(&mut draft.hex_draft)
                    .id(egui::Id::unique((
                        "papercraft_folder_color_hex",
                        target_noun,
                    )))
                    .desired_width(74.0)
                    .char_limit(7)
                    .font(egui::TextStyle::Monospace)
                    .margin(Margin::symmetric(6, 2))
                    .align(egui::Align2::LEFT_CENTER),
            );
            crate::record_text_edit_snapshot(ui.ctx(), &hex_resp, &draft.hex_draft, false, false);
            if hex_resp.changed()
                && let Some(parsed) = Color::from_hex(draft.hex_draft.trim())
            {
                let opaque = parsed.with_alpha(1.0);
                draft.hsv = opaque.to_hsv();
                *selected = Some(opaque);
            }
            if hex_resp.lost_focus() {
                draft.hex_draft = draft.current_color().to_hex();
            }
        };
    let draw_rgb_and_done = |ui: &mut egui::Ui, draft: &mut FolderColorDraftState| {
        crate::theme::studio_row_label(
            ui,
            RichText::new(format!("{r}, {g}, {b}"))
                .size(10.5)
                .monospace()
                .color(t.text_muted),
            28.0,
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if compact_icon_button(ui, Icon::Check, Some("Done"), false, true, t)
                .on_hover_text(format!(
                    "Collapse custom color controls while keeping this {target_noun} color"
                ))
                .clicked()
            {
                draft.custom_open = false;
            }
        });
    };

    if ui.available_width() < 310.0 {
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            draw_hex_field(ui, draft, selected);
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            draw_rgb_and_done(ui, draft);
        });
    } else {
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            draw_hex_field(ui, draft, selected);
            draw_rgb_and_done(ui, draft);
        });
    }
}

fn draw_validation(
    ui: &mut egui::Ui,
    name: &str,
    result: &Result<String, String>,
    verb: &str,
    t: &Tokens,
) {
    match result {
        Err(message) if !name.trim().is_empty() => {
            ui.label(RichText::new(message).size(11.0).color(t.danger_fg));
        }
        Ok(path) => {
            ui.label(
                RichText::new(format!("{verb}: Library / {}", display_folder_path(path)))
                    .size(11.0)
                    .color(t.text_muted),
            );
        }
        Err(_) => {
            ui.label(RichText::new(" ").size(11.0));
        }
    }
}

// ---------------------------------------------------------------------------
// New Folder
// ---------------------------------------------------------------------------

fn new_folder_cta_id() -> egui::Id {
    egui::Id::NULL.with("papercraft_new_folder_cta")
}

fn rename_folder_cta_id() -> egui::Id {
    egui::Id::NULL.with("papercraft_rename_folder_cta")
}

fn new_folder_validation(app: &PaperCraftApp) -> Result<String, String> {
    validate_folder_name(
        &app.view.folder_dialog_name,
        &app.view.folder_dialog_parent,
        &known_library_folders(app),
        None,
    )
}

/// Renders the New Folder dialog body. Returns `true` when the modal should close.
pub(crate) fn render_new_folder_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    app.install_rich_fonts_if_needed(ui.ctx());
    section_title(ui, "Name", "What should this folder be called?", t);
    let enter = draw_name_field(
        ui,
        &mut app.view.folder_dialog_name,
        &mut app.view.folder_dialog_focus_pending,
    );
    let result = new_folder_validation(app);
    draw_validation(
        ui,
        &app.view.folder_dialog_name,
        &result,
        "Will be created at",
        t,
    );

    ui.add_space(8.0);
    draw_folder_appearance_customizer(
        ui,
        &mut app.view.folder_dialog_customize_tab,
        &mut app.view.folder_dialog_color,
        &mut app.view.folder_color_draft,
        &mut app.view.folder_dialog_icon,
        t,
    );

    if let Some(title) = app
        .view
        .folder_dialog_move_notebook
        .and_then(|idx| app.session.notebooks.get(idx))
        .map(|doc| doc.title.clone())
    {
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!("\"{title}\" will be moved into the new folder."))
                .size(11.5)
                .color(t.accent),
        );
    }
    if enter {
        if result.is_ok() && submit_new_folder(app) {
            crate::motion::clear_reject_shake(ui.ctx(), new_folder_cta_id());
            return true;
        }
        crate::motion::trigger_reject_shake(ui.ctx(), new_folder_cta_id());
    }
    false
}

/// Renders the New Folder dialog footer. Returns `true` when the modal should close.
pub(crate) fn render_new_folder_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let valid = new_folder_validation(app).is_ok();
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::modal::primary_action_button_rejectable(
                ui,
                "Create Folder",
                valid,
                true,
                Some(new_folder_cta_id()),
                t,
            )
            .clicked()
            {
                if submit_new_folder(app) {
                    crate::motion::clear_reject_shake(ui.ctx(), new_folder_cta_id());
                    close = true;
                } else {
                    crate::motion::trigger_reject_shake(ui.ctx(), new_folder_cta_id());
                }
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                crate::motion::clear_reject_shake(ui.ctx(), new_folder_cta_id());
                close = true;
            }
        });
    });
    close
}

fn submit_new_folder(app: &mut PaperCraftApp) -> bool {
    let Ok(path) = new_folder_validation(app) else {
        return false;
    };
    let mut payload = json!({ "path": path });
    if let Some(color) = app.view.folder_dialog_color {
        payload["color"] = json!(color);
    }
    if let Some(icon) = app.view.folder_dialog_icon.as_deref() {
        payload["icon"] = json!(icon);
    }
    if app
        .session
        .execute("library.folder.create", &payload)
        .is_err()
    {
        return false;
    }
    if let Some(index) = app.view.folder_dialog_move_notebook.take() {
        let _ = move_notebook_to_folder(app, index, &path);
    }
    crate::navigation::navigate_library_scope(app, LibraryScope::Folder(path));
    app.view.folder_dialog_name.clear();
    app.view.folder_dialog_icon = None;
    true
}

// ---------------------------------------------------------------------------
// Rename Folder
// ---------------------------------------------------------------------------

fn rename_validation(app: &PaperCraftApp) -> Result<String, String> {
    validate_folder_relocation(
        &app.view.folder_dialog_target,
        &app.view.folder_dialog_name,
        &app.view.folder_dialog_parent,
        &known_library_folders(app),
    )
}

/// Renders the Edit Folder dialog body (matching New Folder's controls without location picking).
/// Returns `true` when the modal should close.
pub(crate) fn render_rename_folder_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    app.install_rich_fonts_if_needed(ui.ctx());
    let target = app.view.folder_dialog_target.clone();
    let summary = folder_tree(app)
        .into_iter()
        .find(|node| node.path.eq_ignore_ascii_case(&target))
        .map(|node| node.summary())
        .unwrap_or_default();

    section_title(
        ui,
        "Name",
        &format!("Currently \"{}\". {summary}", folder_leaf(&target)),
        t,
    );
    let enter = draw_name_field(
        ui,
        &mut app.view.folder_dialog_name,
        &mut app.view.folder_dialog_focus_pending,
    );
    let result = rename_validation(app);
    draw_validation(
        ui,
        &app.view.folder_dialog_name,
        &result,
        "Will be saved at",
        t,
    );

    ui.add_space(8.0);
    draw_folder_appearance_customizer(
        ui,
        &mut app.view.folder_dialog_customize_tab,
        &mut app.view.folder_dialog_color,
        &mut app.view.folder_color_draft,
        &mut app.view.folder_dialog_icon,
        t,
    );
    if enter {
        if result.is_ok() && submit_rename_folder(app) {
            crate::motion::clear_reject_shake(ui.ctx(), rename_folder_cta_id());
            return true;
        }
        crate::motion::trigger_reject_shake(ui.ctx(), rename_folder_cta_id());
    }
    false
}

/// Renders the Rename Folder dialog footer. Returns `true` when the modal should close.
pub(crate) fn render_rename_folder_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let valid = rename_validation(app).is_ok();
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::modal::primary_action_button_rejectable(
                ui,
                "Save",
                valid,
                true,
                Some(rename_folder_cta_id()),
                t,
            )
            .clicked()
            {
                if submit_rename_folder(app) {
                    crate::motion::clear_reject_shake(ui.ctx(), rename_folder_cta_id());
                    close = true;
                } else {
                    crate::motion::trigger_reject_shake(ui.ctx(), rename_folder_cta_id());
                }
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                crate::motion::clear_reject_shake(ui.ctx(), rename_folder_cta_id());
                close = true;
            }
        });
    });
    close
}

fn rename_notebook_cta_id() -> egui::Id {
    egui::Id::unique("papercraft_rename_notebook_cta")
}

fn submit_rename_notebook(app: &mut PaperCraftApp) -> bool {
    let Some(idx) = app.view.rename_notebook_index else {
        return false;
    };
    let trimmed = app.view.rename_notebook_draft.trim();
    if trimmed.is_empty()
        || idx >= app.session.notebooks.len()
        || app.session.is_notebook_read_only(idx)
    {
        return false;
    }
    let clean = trimmed.to_string();
    let renamed = app
        .session
        .execute("notebook.rename", &json!({ "index": idx, "title": clean }))
        .is_ok();
    if renamed && idx == app.session.active_notebook {
        app.view.notebook_title_draft = app.session.doc.title.clone();
        app.view.export_path_stem = crate::inspector::title_to_export_stem(&app.session.doc.title);
    }
    renamed
}

/// Renders the Rename Notebook dialog body. Returns `true` when Enter submitted.
pub(crate) fn render_rename_notebook_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let read_only = app
        .view
        .rename_notebook_index
        .is_some_and(|idx| app.session.is_notebook_read_only(idx));
    let current_title = app
        .view
        .rename_notebook_index
        .and_then(|idx| app.session.notebooks.get(idx))
        .map(|doc| doc.title.clone())
        .unwrap_or_default();
    section_title(
        ui,
        "Notebook title",
        &format!("Currently \"{current_title}\"."),
        t,
    );
    let id = ui.make_persistent_id("papercraft_rename_notebook_input");
    let resp = ui
        .add_enabled_ui(!read_only, |ui| {
            ui.add_sized(
                [ui.available_width(), 32.0],
                egui::TextEdit::singleline(&mut app.view.rename_notebook_draft)
                    .id(id)
                    .hint_text("Notebook title...")
                    .char_limit(80)
                    .margin(Margin::symmetric(8, 2))
                    .align(egui::Align2::LEFT_CENTER),
            )
        })
        .inner;
    if app.view.rename_notebook_focus_pending && !read_only {
        resp.request_focus();
        app.view.rename_notebook_focus_pending = false;
    }
    crate::record_text_edit_snapshot(
        ui.ctx(),
        &resp,
        &app.view.rename_notebook_draft,
        false,
        false,
    );
    let trimmed = app.view.rename_notebook_draft.trim();
    if read_only {
        ui.add_space(4.0);
        ui.label(
            RichText::new("This notebook is in Read-Only mode and cannot be renamed.")
                .size(11.5)
                .color(t.danger_fg),
        );
    } else if trimmed.is_empty() {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Enter a title for this notebook.")
                .size(11.5)
                .color(t.danger_fg),
        );
    }
    let enter = !read_only && resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if enter {
        if !trimmed.is_empty() && submit_rename_notebook(app) {
            crate::motion::clear_reject_shake(ui.ctx(), rename_notebook_cta_id());
            return true;
        }
        crate::motion::trigger_reject_shake(ui.ctx(), rename_notebook_cta_id());
    }
    false
}

/// Renders the Rename Notebook dialog footer. Returns `true` when the modal should close.
pub(crate) fn render_rename_notebook_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let valid = !app.view.rename_notebook_draft.trim().is_empty()
        && app.view.rename_notebook_index.is_some_and(|idx| {
            idx < app.session.notebooks.len() && !app.session.is_notebook_read_only(idx)
        });
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::modal::primary_action_button_rejectable(
                ui,
                "Rename",
                valid,
                true,
                Some(rename_notebook_cta_id()),
                t,
            )
            .clicked()
            {
                if submit_rename_notebook(app) {
                    crate::motion::clear_reject_shake(ui.ctx(), rename_notebook_cta_id());
                    close = true;
                } else {
                    crate::motion::trigger_reject_shake(ui.ctx(), rename_notebook_cta_id());
                }
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                crate::motion::clear_reject_shake(ui.ctx(), rename_notebook_cta_id());
                close = true;
            }
        });
    });
    close
}

fn submit_rename_folder(app: &mut PaperCraftApp) -> bool {
    let Ok(new_path) = rename_validation(app) else {
        return false;
    };
    let old_path = app.view.folder_dialog_target.clone();
    let desired_color = app.view.folder_dialog_color;
    let existing_color = app.session.prefs.folder_color(&old_path);
    let color_changed = desired_color != existing_color;
    let desired_icon = app.view.folder_dialog_icon.clone();
    let existing_icon = app.session.prefs.folder_icon(&old_path).map(str::to_string);
    let icon_changed = desired_icon != existing_icon;
    if new_path == old_path {
        let mut ok = true;
        if color_changed {
            ok &= apply_folder_color_command(app, &old_path, desired_color);
        }
        if icon_changed {
            ok &= apply_folder_icon_command(app, &old_path, desired_icon.as_deref());
        }
        return ok;
    }
    let mut payload = json!({ "old_path": old_path, "new_path": new_path });
    if color_changed {
        match desired_color {
            Some(c) => payload["color"] = json!(c),
            None => payload["clear_color"] = json!(true),
        }
    }
    if icon_changed {
        match desired_icon.as_deref() {
            Some(icon) => payload["icon"] = json!(icon),
            None => payload["clear_icon"] = json!(true),
        }
    }
    if app
        .session
        .execute("library.folder.rename", &payload)
        .is_err()
    {
        return false;
    }
    remap_folder_view_state(app, &old_path, &new_path);
    true
}

fn apply_folder_color_command(app: &mut PaperCraftApp, path: &str, color: Option<Color>) -> bool {
    let payload = match color {
        Some(c) => json!({ "path": path, "color": c }),
        None => json!({ "path": path, "clear": true }),
    };
    app.session
        .execute("library.folder.setColor", &payload)
        .is_ok()
}

fn apply_folder_icon_command(app: &mut PaperCraftApp, path: &str, icon: Option<&str>) -> bool {
    let payload = match icon {
        Some(sym) => json!({ "path": path, "icon": sym }),
        None => json!({ "path": path, "clear": true }),
    };
    app.session
        .execute("library.folder.setIcon", &payload)
        .is_ok()
}

fn apply_tag_color_command(app: &mut PaperCraftApp, tag: &str, color: Option<Color>) -> bool {
    let payload = match color {
        Some(c) => json!({ "tag": tag, "color": c }),
        None => json!({ "tag": tag, "clear": true }),
    };
    app.session
        .execute("library.tag.setColor", &payload)
        .is_ok()
}

fn draw_color_preview_card(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    color: Option<Color>,
    show_color_pill: bool,
    t: &Tokens,
) {
    let vis = folder_visual_colors(color, t);
    egui::Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (badge, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter()
                    .rect_filled(badge, CornerRadius::same(9), vis.soft_fill);
                paint_icon(ui.painter(), badge.shrink(9.0), icon, vis.icon);
                let middle_w =
                    (ui.available_width() - if show_color_pill { 84.0 } else { 0.0 }).max(48.0);
                ui.vertical(|ui| {
                    ui.set_width(middle_w);
                    ui.add(
                        egui::Label::new(RichText::new(title).size(14.0).strong().color(t.text))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(subtitle).size(11.0).color(t.text_muted))
                            .wrap(),
                    );
                });
                if show_color_pill {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = color.map_or_else(|| "Default".to_string(), Color::to_hex);
                        let pill_fg = if color.is_some() {
                            vis.selected_text
                        } else {
                            t.text_muted
                        };
                        let pill_fill = if color.is_some() {
                            vis.soft_fill
                        } else {
                            t.field_bg
                        };
                        egui::Frame::NONE
                            .fill(pill_fill)
                            .stroke(Stroke::new(1.0, t.border))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(label).size(11.5).color(pill_fg));
                            });
                    });
                }
            });
        });
}

fn draw_folder_preview_card(
    ui: &mut egui::Ui,
    path: &str,
    summary: &str,
    color: Option<Color>,
    icon: Option<&str>,
    show_color_pill: bool,
    t: &Tokens,
) {
    let vis = folder_visual_colors(color, t);
    let title = folder_leaf(path);
    let subtitle = format!("Library / {}  •  {summary}", display_folder_path(path));
    egui::Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (slot_rect, _) = ui.allocate_exact_size(Vec2::new(42.0, 36.0), Sense::hover());
                if ui.is_rect_visible(slot_rect) {
                    let svg_h = 34.0;
                    let svg_w = svg_h * crate::icons::FOLDER_CARD_SVG_ASPECT;
                    let svg_rect =
                        Rect::from_center_size(slot_rect.center(), Vec2::new(svg_w, svg_h));
                    crate::library_folders::paint_folder_card_artwork(
                        ui, svg_rect, color, icon, 1.0, t,
                    );
                }
                let middle_w =
                    (ui.available_width() - if show_color_pill { 84.0 } else { 0.0 }).max(48.0);
                ui.vertical(|ui| {
                    ui.set_width(middle_w);
                    ui.add(
                        egui::Label::new(RichText::new(title).size(14.0).strong().color(t.text))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(&subtitle).size(11.0).color(t.text_muted))
                            .wrap(),
                    );
                });
                if show_color_pill {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = color.map_or_else(|| "Default".to_string(), Color::to_hex);
                        let pill_fg = if color.is_some() {
                            vis.selected_text
                        } else {
                            t.text_muted
                        };
                        let pill_fill = if color.is_some() {
                            vis.soft_fill
                        } else {
                            t.field_bg
                        };
                        egui::Frame::NONE
                            .fill(pill_fill)
                            .stroke(Stroke::new(1.0, t.border))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(label).size(11.5).color(pill_fg));
                            });
                    });
                }
            });
        });
}

// ---------------------------------------------------------------------------
// Folder Color & Tag Color
// ---------------------------------------------------------------------------

/// Renders the Folder Color dialog body. Returns `true` when the modal should close.
pub(crate) fn render_folder_color_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let target = app.view.folder_dialog_target.clone();
    let Some(node) = folder_tree(app)
        .into_iter()
        .find(|node| node.path.eq_ignore_ascii_case(&target))
    else {
        ui.label(
            RichText::new("This folder no longer exists.")
                .size(12.0)
                .color(t.text_muted),
        );
        return false;
    };
    draw_folder_preview_card(
        ui,
        &node.path,
        &node.summary(),
        app.view.folder_dialog_color,
        node.icon.as_deref(),
        true,
        t,
    );
    ui.add_space(12.0);
    draw_folder_color_section(
        ui,
        &mut app.view.folder_dialog_color,
        &mut app.view.folder_color_draft,
        t,
    );
    false
}

fn render_color_footer(
    ui: &mut egui::Ui,
    enabled: bool,
    t: &Tokens,
    save: impl FnOnce() -> bool,
) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, "Save Color", enabled, t).clicked() && save() {
                close = true;
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                close = true;
            }
        });
    });
    close
}

fn folder_exists(app: &PaperCraftApp, path: &str) -> bool {
    !path.is_empty()
        && folder_tree(app)
            .into_iter()
            .any(|node| node.path.eq_ignore_ascii_case(path))
}

/// Renders the Folder Color dialog footer. Returns `true` when the modal should close.
pub(crate) fn render_folder_color_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let exists = folder_exists(app, &app.view.folder_dialog_target);
    render_color_footer(ui, exists, t, || submit_folder_color(app))
}

fn submit_folder_color(app: &mut PaperCraftApp) -> bool {
    let target = app.view.folder_dialog_target.clone();
    if !folder_exists(app, &target) {
        return false;
    }
    apply_folder_color_command(app, &target, app.view.folder_dialog_color)
}

/// Renders the Tag Color dialog body. Returns `true` when the modal should close.
pub(crate) fn render_tag_color_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let target = app.view.tag_dialog_target.clone();
    if target.is_empty() {
        ui.label(
            RichText::new("No tag selected.")
                .size(12.0)
                .color(t.text_muted),
        );
        return false;
    }
    let notebook_count = app
        .session
        .notebooks
        .iter()
        .filter(|doc| doc.tags.iter().any(|tag| tag.eq_ignore_ascii_case(&target)))
        .count();
    draw_color_preview_card(
        ui,
        Icon::Tag,
        &format!("#{target}"),
        &format!(
            "Tags  •  {}",
            plural(notebook_count, "notebook", "notebooks")
        ),
        app.view.tag_dialog_color,
        true,
        t,
    );
    ui.add_space(12.0);
    draw_color_section(
        ui,
        "tag",
        "tag_color_studio_collapse",
        &mut app.view.tag_dialog_color,
        &mut app.view.tag_color_draft,
        t,
    );
    false
}

/// Renders the Tag Color dialog footer. Returns `true` when the modal should close.
pub(crate) fn render_tag_color_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let exists = !app.view.tag_dialog_target.is_empty();
    render_color_footer(ui, exists, t, || submit_tag_color(app))
}

fn submit_tag_color(app: &mut PaperCraftApp) -> bool {
    let target = app.view.tag_dialog_target.clone();
    if target.is_empty() {
        return false;
    }
    apply_tag_color_command(app, &target, app.view.tag_dialog_color)
}

// ---------------------------------------------------------------------------
// Delete Folder
// ---------------------------------------------------------------------------

/// Renders the Delete Folder confirmation body.
pub(crate) fn render_delete_folder_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let target = app.view.folder_dialog_target.clone();
    let Some(node) = folder_tree(app)
        .into_iter()
        .find(|node| node.path.eq_ignore_ascii_case(&target))
    else {
        ui.label(
            RichText::new("This folder no longer exists.")
                .size(12.0)
                .color(t.text_muted),
        );
        return false;
    };
    let parent = folder_parent(&node.path);
    let destination = if parent.is_empty() {
        "Unfiled".to_string()
    } else {
        display_folder_path(parent)
    };

    draw_folder_preview_card(
        ui,
        &node.path,
        &node.summary(),
        node.color,
        node.icon.as_deref(),
        false,
        t,
    );
    ui.add_space(10.0);

    let notebooks_line = if node.total_notebooks == 0 {
        "There are no notebooks inside, so nothing else changes.".to_string()
    } else {
        format!(
            "{} inside (including subfolders) will move to \"{destination}\". No notebook is deleted.",
            plural(node.total_notebooks, "notebook", "notebooks")
        )
    };
    bullet(ui, Icon::Notebook, &notebooks_line, t);
    if node.subfolders > 0 {
        let nested = folder_tree(app)
            .iter()
            .filter(|other| {
                path_within(&other.path, &node.path) && !other.path.eq_ignore_ascii_case(&node.path)
            })
            .count();
        bullet(
            ui,
            Icon::Folder,
            &format!(
                "{} inside it will be removed as well.",
                plural(nested, "subfolder", "subfolders")
            ),
            t,
        );
    }
    false
}

fn bullet(ui: &mut egui::Ui, icon: Icon, text: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        paint_icon(ui.painter(), rect, icon, t.icon_fg_muted);
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(t.text)).wrap());
    });
}

/// Renders the Delete Folder confirmation footer.
pub(crate) fn render_delete_folder_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let exists = folder_exists(app, &app.view.folder_dialog_target);
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if danger_action_button(ui, "Delete Folder", exists, t).clicked()
                && submit_delete_folder(app)
            {
                close = true;
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                close = true;
            }
        });
    });
    close
}

fn submit_delete_folder(app: &mut PaperCraftApp) -> bool {
    let target = app.view.folder_dialog_target.clone();
    if !folder_exists(app, &target) {
        return false;
    }
    let parent = folder_parent(&target).to_string();
    if app
        .session
        .execute(
            "library.folder.delete",
            &json!({ "path": target, "move_notebooks_to": parent }),
        )
        .is_err()
    {
        return false;
    }
    if let LibraryScope::Folder(open) = current_scope(app)
        && path_within(&open, &target)
    {
        let next = if parent.is_empty() {
            LibraryScope::All
        } else {
            LibraryScope::Folder(parent.clone())
        };
        set_scope(app, next);
    }
    crate::navigation::prune_deleted_folder_from_history(app, &target, &parent);
    app.view
        .library_collapsed_folders
        .retain(|collapsed| !path_within(collapsed, &target));
    app.view.folder_dialog_target.clear();
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn new_folder_dialog_creates_nested_folder_moves_notebook_and_opens_it() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "School" }))
            .unwrap();
        open_new_folder(&mut app, "School", Some(0));
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));
        assert!(new_folder_validation(&app).is_err());

        app.view.folder_dialog_name = "school".to_string();
        app.view.folder_dialog_parent.clear();
        assert!(
            new_folder_validation(&app).is_err(),
            "duplicate at top level"
        );

        app.view.folder_dialog_parent = "School".to_string();
        app.view.folder_dialog_name = " Math ".to_string();
        assert!(submit_new_folder(&mut app));
        assert!(
            app.session
                .prefs
                .library_folders
                .contains(&"School/Math".to_string())
        );
        assert_eq!(app.session.notebooks[0].folder_path, "School/Math");
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School/Math".to_string())
        );
    }

    #[test]
    fn folder_name_text_edit_accepts_unicode_emoji_end_to_end() {
        let mut app = PaperCraftApp::default();
        open_new_folder(&mut app, "", None);
        let ctx = egui::Context::default();
        let sample = "Estudos 📚 Atenção 🩷";

        for events in [
            Vec::new(),
            vec![egui::Event::Text(sample.to_string())],
            Vec::new(),
        ] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420.0, 100.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.install_rich_fonts_if_needed(ui.ctx());
                    let _ = draw_name_field(
                        ui,
                        &mut app.view.folder_dialog_name,
                        &mut app.view.folder_dialog_focus_pending,
                    );
                },
            );
            out.drop_without_applying_deltas();
        }

        assert_eq!(app.view.folder_dialog_name, sample);
        assert_eq!(new_folder_validation(&app), Ok(sample.to_string()));
        assert!(submit_new_folder(&mut app));
        assert!(
            app.session
                .prefs
                .library_folders
                .contains(&sample.to_string())
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder(sample.to_string())
        );
    }

    #[test]
    fn rename_dialog_moves_folder_and_keeps_open_view_in_sync() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Calc", "folder_path": "School/Math" }),
            )
            .unwrap();
        set_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        open_rename_folder(&mut app, "School");
        assert_eq!(app.view.folder_dialog_name, "School");
        assert_eq!(app.view.folder_dialog_parent, "");

        // A folder can never move into its own subtree.
        app.view.folder_dialog_parent = "School/Math".to_string();
        assert!(rename_validation(&app).is_err());

        app.view.folder_dialog_parent.clear();
        app.view.folder_dialog_name = "College".to_string();
        assert!(submit_rename_folder(&mut app));
        assert_eq!(app.session.notebooks[1].folder_path, "College/Math");
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("College/Math".to_string())
        );
    }

    #[test]
    fn delete_dialog_moves_notebooks_to_parent_and_leaves_deleted_view() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Calc", "folder_path": "School/Math/Calc" }),
            )
            .unwrap();
        set_scope(
            &mut app,
            LibraryScope::Folder("School/Math/Calc".to_string()),
        );
        open_delete_folder(&mut app, "School/Math");
        assert_eq!(app.view.active_modal, Some(ActiveModal::DeleteFolder));
        assert!(submit_delete_folder(&mut app));
        assert_eq!(app.session.notebooks[1].folder_path, "School");
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School".to_string())
        );
        assert!(
            !app.session
                .prefs
                .library_folders
                .iter()
                .any(|f| f.starts_with("School/Math"))
        );
    }

    #[test]
    fn folder_dialogs_render_without_panicking() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Calc", "folder_path": "School/Math", "tags": ["exam"] }),
            )
            .unwrap();
        let t = Tokens::light();
        for open in [
            |app: &mut PaperCraftApp| open_new_folder(app, "School", None),
            |app: &mut PaperCraftApp| open_rename_folder(app, "School/Math"),
            |app: &mut PaperCraftApp| open_delete_folder(app, "School"),
            |app: &mut PaperCraftApp| {
                open_folder_color(app, "School/Math");
                app.view.folder_color_draft.custom_open = true;
            },
            |app: &mut PaperCraftApp| {
                open_tag_color(app, "exam");
                app.view.tag_color_draft.custom_open = true;
            },
        ] {
            open(&mut app);
            let ctx = egui::Context::default();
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
                    match app.view.active_modal {
                        Some(ActiveModal::NewFolder) => {
                            let _ = render_new_folder_body(&mut app, ui, &t);
                            let _ = render_new_folder_footer(&mut app, ui, &t);
                        }
                        Some(ActiveModal::RenameFolder) => {
                            let _ = render_rename_folder_body(&mut app, ui, &t);
                            let _ = render_rename_folder_footer(&mut app, ui, &t);
                        }
                        Some(ActiveModal::DeleteFolder) => {
                            let _ = render_delete_folder_body(&mut app, ui, &t);
                            let _ = render_delete_folder_footer(&mut app, ui, &t);
                        }
                        Some(ActiveModal::FolderColor) => {
                            let _ = render_folder_color_body(&mut app, ui, &t);
                            let _ = render_folder_color_footer(&mut app, ui, &t);
                        }
                        Some(ActiveModal::TagColor) => {
                            let _ = render_tag_color_body(&mut app, ui, &t);
                            let _ = render_tag_color_footer(&mut app, ui, &t);
                        }
                        _ => {}
                    }
                });
                out.drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn folder_color_workflows_persist_across_create_rename_and_color_dialog() {
        let mut app = PaperCraftApp::default();
        let teal = Color::from_hex("#0D9488").unwrap();
        let rose = Color::from_hex("#DB2777").unwrap();

        open_new_folder(&mut app, "", None);
        app.view.folder_dialog_name = "Biology".to_string();
        app.view.folder_dialog_color = Some(teal);
        assert!(submit_new_folder(&mut app));
        assert_eq!(app.session.prefs.folder_color("Biology"), Some(teal));

        // Rename dialog updates color even without changing name or parent.
        open_rename_folder(&mut app, "Biology");
        assert_eq!(app.view.folder_dialog_color, Some(teal));
        app.view.folder_dialog_color = Some(rose);
        assert!(submit_rename_folder(&mut app));
        assert_eq!(app.session.prefs.folder_color("Biology"), Some(rose));

        // Folder Color dialog sets and clears color cleanly.
        open_folder_color(&mut app, "Biology");
        assert_eq!(app.view.active_modal, Some(ActiveModal::FolderColor));
        assert_eq!(app.view.folder_dialog_color, Some(rose));
        app.view.folder_dialog_color = None;
        assert!(submit_folder_color(&mut app));
        assert_eq!(app.session.prefs.folder_color("Biology"), None);
    }

    #[test]
    fn tag_color_dialog_sets_updates_and_clears_color_cleanly() {
        let mut app = PaperCraftApp::default();
        let blue = Color::from_hex("#2563EB").unwrap();
        let amber = Color::from_hex("#D97706").unwrap();

        open_tag_color(&mut app, "#example");
        assert_eq!(app.view.active_modal, Some(ActiveModal::TagColor));
        assert_eq!(app.view.tag_dialog_target, "example");
        assert_eq!(app.view.tag_dialog_color, None);
        app.view.tag_dialog_color = Some(blue);
        assert!(submit_tag_color(&mut app));
        assert_eq!(app.session.prefs.tag_color("example"), Some(blue));

        open_tag_color(&mut app, "Example");
        assert_eq!(app.view.tag_dialog_color, Some(blue));
        app.view.tag_dialog_color = Some(amber);
        assert!(submit_tag_color(&mut app));
        assert_eq!(app.session.prefs.tag_color("EXAMPLE"), Some(amber));

        open_tag_color(&mut app, "example");
        app.view.tag_dialog_color = None;
        assert!(submit_tag_color(&mut app));
        assert_eq!(app.session.prefs.tag_color("example"), None);
    }

    #[test]
    fn duplicate_new_and_rename_folder_clicks_keep_modal_open_and_shake_cta() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        app.session
            .execute("library.folder.create", &json!({ "path": "Science" }))
            .unwrap();

        let ctx = egui::Context::default();
        let t = Tokens::light();

        let render_folder_modal = |ctx: &egui::Context,
                                   app: &mut PaperCraftApp,
                                   is_rename: bool,
                                   events: Vec<egui::Event>,
                                   time: f64| {
            let mut close = false;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(640.0, 760.0),
                )),
                time: Some(time),
                predicted_dt: 0.03,
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                egui::Window::new("folder_test").show(ui.ctx(), |ui| {
                    if is_rename {
                        close |= render_rename_folder_body(app, ui, &t);
                        close |= render_rename_folder_footer(app, ui, &t);
                    } else {
                        close |= render_new_folder_body(app, ui, &t);
                        close |= render_new_folder_footer(app, ui, &t);
                    }
                });
            });
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            (close, shapes)
        };

        fn collect_btn_center(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == needle => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| collect_btn_center(s, needle)),
                _ => None,
            }
        }
        let find_btn_center = |shapes: &[egui::epaint::ClippedShape], needle: &str| {
            shapes
                .iter()
                .find_map(|cs| collect_btn_center(&cs.shape, needle))
        };

        open_new_folder(&mut app, "", None);
        app.view.folder_dialog_name = "math".to_string();
        let mut shapes = Vec::new();
        for frame in 0..4 {
            shapes = render_folder_modal(
                &ctx,
                &mut app,
                false,
                Vec::new(),
                0.02 + f64::from(frame) * 0.01,
            )
            .1;
        }
        let create_pos = find_btn_center(&shapes, "Create Folder").expect("Create Folder CTA");
        let _ = render_folder_modal(
            &ctx,
            &mut app,
            false,
            vec![
                egui::Event::PointerMoved(create_pos),
                egui::Event::PointerButton {
                    pos: create_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.08,
        );
        let (closed, _) = render_folder_modal(
            &ctx,
            &mut app,
            false,
            vec![egui::Event::PointerButton {
                pos: create_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.11,
        );
        assert!(!closed);
        assert!(crate::motion::is_reject_shaking(&ctx, new_folder_cta_id()));

        open_rename_folder(&mut app, "Science");
        app.view.folder_dialog_name = "MATH".to_string();
        let mut shapes_r = Vec::new();
        for frame in 0..4 {
            shapes_r = render_folder_modal(
                &ctx,
                &mut app,
                true,
                Vec::new(),
                0.5 + f64::from(frame) * 0.01,
            )
            .1;
        }
        let save_pos = find_btn_center(&shapes_r, "Save").expect("Save CTA");
        let _ = render_folder_modal(
            &ctx,
            &mut app,
            true,
            vec![
                egui::Event::PointerMoved(save_pos),
                egui::Event::PointerButton {
                    pos: save_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.58,
        );
        let (closed_r, _) = render_folder_modal(
            &ctx,
            &mut app,
            true,
            vec![egui::Event::PointerButton {
                pos: save_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.61,
        );
        assert!(!closed_r);
        assert!(crate::motion::is_reject_shaking(
            &ctx,
            rename_folder_cta_id()
        ));
    }

    #[test]
    fn new_folder_modal_hides_location_tree_and_supports_color_icon_switch_with_live_preview() {
        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_texts(item, out);
                    }
                }
                _ => {}
            }
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        open_new_folder(&mut app, "Math", None);
        app.view.folder_dialog_name = "Algebra".to_string();

        let ctx = egui::Context::default();
        let t = Tokens::dark();
        let render =
            |ctx: &egui::Context, app: &mut PaperCraftApp, events: Vec<egui::Event>, time: f64| {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(640.0, 640.0),
                        )),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                        let _ = render_new_folder_body(app, ui, &t);
                    },
                );
                let mut texts = Vec::new();
                for clipped in &out.shapes {
                    collect_texts(&clipped.shape, &mut texts);
                }
                out.drop_without_applying_deltas();
                texts
            };

        let texts = render(&ctx, &mut app, Vec::new(), 0.02);
        assert!(
            !texts.iter().any(|(s, _)| s == "Location"),
            "New Folder modal must not render Location section: {texts:?}"
        );
        assert!(
            !texts.iter().any(|(s, _)| s == "Library (top level)"),
            "New Folder modal must not render folder tree: {texts:?}"
        );
        assert!(
            texts.iter().any(|(s, _)| s == "Color"),
            "New Folder modal must render Color switch option"
        );
        let icon_tab_pos = texts
            .iter()
            .find(|(s, _)| s == "Icon")
            .expect("New Folder modal must render Icon switch option")
            .1
            .center();

        // Click Icon switch tab.
        let _ = render(
            &ctx,
            &mut app,
            vec![
                egui::Event::PointerMoved(icon_tab_pos),
                egui::Event::PointerButton {
                    pos: icon_tab_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.06,
        );
        let _ = render(
            &ctx,
            &mut app,
            vec![egui::Event::PointerButton {
                pos: icon_tab_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.10,
        );
        assert_eq!(
            app.view.folder_dialog_customize_tab,
            FolderCustomizeTab::Icon
        );

        // The icon tab paints Lucide presets; verify a selected preset roundtrips
        // through the draft and into persisted preferences.
        app.view.folder_dialog_icon = Some("lucide:trophy".to_string());
        let _ = render(&ctx, &mut app, Vec::new(), 0.18);
        assert_eq!(
            app.view.folder_dialog_icon.as_deref(),
            Some("lucide:trophy")
        );

        let teal = Color::from_hex("#0D9488").unwrap();
        app.view.folder_dialog_color = Some(teal);
        assert!(submit_new_folder(&mut app));
        assert_eq!(app.session.prefs.folder_color("Math/Algebra"), Some(teal));
        assert_eq!(
            app.session.prefs.folder_icon("Math/Algebra"),
            Some("lucide:trophy")
        );
        assert_eq!(app.view.folder_dialog_icon, None);

        // RenameFolder preserves, updates, and clears folder icon presets.
        open_rename_folder(&mut app, "Math/Algebra");
        assert_eq!(
            app.view.folder_dialog_icon.as_deref(),
            Some("lucide:trophy")
        );
        app.view.folder_dialog_icon = Some("lucide:brain".to_string());
        assert!(submit_rename_folder(&mut app));
        assert_eq!(
            app.session.prefs.folder_icon("Math/Algebra"),
            Some("lucide:brain")
        );

        open_rename_folder(&mut app, "Math/Algebra");
        app.view.folder_dialog_name = "Linear".to_string();
        app.view.folder_dialog_icon = None;
        assert!(submit_rename_folder(&mut app));
        assert_eq!(app.session.prefs.folder_icon("Math/Algebra"), None);
        assert_eq!(app.session.prefs.folder_icon("Math/Linear"), None);
        assert_eq!(app.session.prefs.folder_color("Math/Linear"), Some(teal));
    }

    #[test]
    fn folder_color_swatch_row_is_horizontally_centered_under_mode_switch() {
        let mut selected = None;
        let mut draft = FolderColorDraftState::default();
        let t = Tokens::dark();
        let preset_colors: Vec<egui::Color32> = FOLDER_COLOR_PRESETS
            .iter()
            .filter_map(|&(_, hex)| Color::from_hex(hex).map(to_color32))
            .collect();
        let mut swatch_xs = Vec::new();
        let mut swatch_ys = Vec::new();

        let container = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(400.0, 200.0));
        let ctx = egui::Context::default();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(container),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                ui.set_width(container.width());
                draw_color_controls_body(
                    ui,
                    "folder",
                    "folder_color_studio_collapse_test",
                    &mut selected,
                    &mut draft,
                    true,
                    &t,
                );
            },
        );

        fn collect_swatches(
            shape: &egui::Shape,
            presets: &[egui::Color32],
            xs: &mut Vec<f32>,
            ys: &mut Vec<f32>,
        ) {
            match shape {
                egui::Shape::Mesh(mesh) => {
                    if let Some(hit) = mesh.vertices.iter().find(|v| presets.contains(&v.color)) {
                        let rgb = [hit.color.r(), hit.color.g(), hit.color.b()];
                        let bounds = mesh.calc_bounds();
                        if bounds.width() >= 10.0
                            && bounds.height() >= 10.0
                            && mesh
                                .vertices
                                .iter()
                                .filter(|v| v.color.a() > 0)
                                .all(|v| [v.color.r(), v.color.g(), v.color.b()] == rgb)
                        {
                            xs.push(bounds.center().x);
                            ys.push(bounds.center().y);
                        }
                    }
                }
                egui::Shape::Circle(c) if c.radius >= 5.0 && presets.contains(&c.fill) => {
                    xs.push(c.center.x);
                    ys.push(c.center.y);
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_swatches(item, presets, xs, ys);
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            collect_swatches(
                &clipped.shape,
                &preset_colors,
                &mut swatch_xs,
                &mut swatch_ys,
            );
        }
        out.drop_without_applying_deltas();

        assert!(
            swatch_xs.len() == preset_colors.len() || swatch_xs.len() == preset_colors.len() + 1,
            "unexpected swatch count: {} (presets={})",
            swatch_xs.len(),
            preset_colors.len()
        );
        let y0 = swatch_ys[0];
        assert!(
            swatch_ys.iter().all(|&y| (y - y0).abs() <= 0.5),
            "all color swatch dots should share the same vertical center: {swatch_ys:?}"
        );
        let dot_target = 28.0_f32;
        let first_x = swatch_xs.iter().copied().fold(f32::INFINITY, f32::min);
        let last_x = swatch_xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let row_left = if swatch_xs.len() == preset_colors.len() + 1 {
            // Includes the custom color wheel's inner preview dot at the far left.
            first_x - dot_target * 0.5
        } else {
            let spacing_x = 5.0_f32;
            let divider_w = 8.0_f32;
            let prefix_w = dot_target + spacing_x + divider_w + spacing_x + dot_target + spacing_x;
            first_x - dot_target * 0.5 - prefix_w
        };
        let row_right = last_x + dot_target * 0.5;
        let row_center = (row_left + row_right) * 0.5;
        assert!(
            (row_center - container.center().x).abs() <= 1.5,
            "color swatch row must be centered: row=[{row_left:.1}, {row_right:.1}] center={row_center:.1} expected={:.1}",
            container.center().x
        );
    }
}

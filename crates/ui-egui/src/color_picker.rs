//! Floating color picker, swatch editor, and palette manager popover for Ink and Highlighter colors.

use egui::epaint::{Vertex, WHITE_UV};
use egui::{
    Color32, CornerRadius, Margin, Mesh, Order, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
    pos2,
};
use papercraft_color::Color;
use papercraft_doc::{
    ColorPalettePreset, MAX_PALETTE_COLORS, MAX_PALETTE_NAME_LEN, MAX_PALETTE_PRESETS,
    PaletteTarget, PenKind,
};
use papercraft_engine::ToolKind;
use serde_json::json;

use crate::PaperCraftApp;
use crate::icons::{Icon, compact_icon_button, icon_button, icon_button_rejectable, paint_icon};
use crate::squircle::SquircleFrame;
use crate::theme::{Tokens, to_color32};

const POPOVER_WIDTH: f32 = 288.0;
const SV_BOX_HEIGHT_WILDCARD: f32 = 128.0;
const SV_BOX_HEIGHT_SWATCH: f32 = 124.0;
const SV_BOX_HEIGHT_EDITOR: f32 = 114.0;
const HUE_BAR_HEIGHT: f32 = 16.0;
pub(crate) const ALPHA_BAR_HEIGHT: f32 = 16.0;
pub(crate) const ALPHA_BAR_WIDTH: f32 = 232.0;

pub(crate) fn same_rgb(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 0.02 && (a.g - b.g).abs() < 0.02 && (a.b - b.b).abs() < 0.02
}

pub(crate) fn same_rgba(a: Color, b: Color) -> bool {
    same_rgb(a, b) && (a.a - b.a).abs() < 0.02
}

pub(crate) fn format_hex_draft(color: Color) -> String {
    let clean = color.sanitized();
    if clean.to_rgba8()[3] == 255 {
        clean.to_hex()
    } else {
        clean.to_hex_rgba()
    }
}

pub(crate) fn format_color_label(color: Color) -> String {
    let clean = color.sanitized();
    let [_, _, _, a] = clean.to_rgba8();
    if a == 255 {
        clean.to_hex()
    } else {
        let pct = (f32::from(a) / 255.0 * 100.0).round() as u8;
        format!("{} ({pct}%)", clean.to_hex())
    }
}

fn checkerboard_colors(t: &Tokens) -> (Color32, Color32) {
    if t.is_dark {
        (
            Color32::from_rgb(0x46, 0x4C, 0x5A),
            Color32::from_rgb(0x2D, 0x32, 0x3C),
        )
    } else {
        (
            Color32::from_rgb(0xFA, 0xFB, 0xFD),
            Color32::from_rgb(0xD4, 0xDA, 0xE3),
        )
    }
}

/// Paints a rounded checkerboard rectangle to make translucent and transparent colors readable.
pub(crate) fn paint_checkerboard_rect(p: &egui::Painter, rect: Rect, cell_size: f32, t: &Tokens) {
    if !rect.is_positive()
        || !rect.left().is_finite()
        || !rect.top().is_finite()
        || !rect.right().is_finite()
        || !rect.bottom().is_finite()
    {
        return;
    }
    let cell = if cell_size.is_finite() {
        cell_size.clamp(2.0, 24.0)
    } else {
        5.0
    };
    let (light_c, dark_c) = checkerboard_colors(t);
    p.rect_filled(rect, CornerRadius::same(4), light_c);
    let inner = rect.shrink(0.5);
    if !inner.is_positive() {
        return;
    }
    let cols = ((inner.width() / cell).ceil().max(1.0) as usize).min(128);
    let rows = ((inner.height() / cell).ceil().max(1.0) as usize).min(64);
    for r in 0..rows {
        let y0 = inner.top() + r as f32 * cell;
        let y1 = (y0 + cell).min(inner.bottom());
        if y1 <= y0 {
            break;
        }
        for c in 0..cols {
            if (r + c) % 2 == 0 {
                continue;
            }
            let x0 = inner.left() + c as f32 * cell;
            let x1 = (x0 + cell).min(inner.right());
            if x1 <= x0 {
                break;
            }
            p.rect_filled(
                Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)),
                CornerRadius::ZERO,
                dark_c,
            );
        }
    }
}

/// Paints a circular checkerboard background using two opposite quadrant wedges.
pub(crate) fn paint_checkerboard_circle(
    p: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    t: &Tokens,
) {
    if !center.x.is_finite() || !center.y.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let (light_c, dark_c) = checkerboard_colors(t);
    crate::toolbar::paint_aa_disc(p, center, radius, light_c);

    let mut mesh = Mesh::default();
    let center_idx = mesh.vertices.len() as u32;
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: dark_c,
    });
    const STEPS: usize = 16;
    for base_angle in [0.0_f32, std::f32::consts::PI] {
        let start_idx = mesh.vertices.len() as u32;
        for step in 0..=STEPS {
            let frac = step as f32 / STEPS as f32;
            let angle = base_angle + frac * std::f32::consts::FRAC_PI_2;
            mesh.vertices.push(Vertex {
                pos: center + Vec2::new(angle.cos(), angle.sin()) * radius,
                uv: WHITE_UV,
                color: dark_c,
            });
        }
        for step in 0..STEPS as u32 {
            mesh.add_triangle(center_idx, start_idx + step, start_idx + step + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

fn palette_target_str(target: PaletteTarget) -> &'static str {
    match target {
        PaletteTarget::Ink => "ink",
        PaletteTarget::Highlighter => "highlighter",
    }
}

/// Active screen displayed inside the floating color popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorPopoverMode {
    /// Pure color picker for the standalone wildcard color (never touches palettes).
    Wildcard,
    /// Pure color picker for the laser pointer beam color.
    LaserWildcard,
    /// Quick swatch editor opened by right-clicking a custom palette dot in the dock.
    EditSwatch {
        preset_id: String,
        slot_index: usize,
    },
    /// Palette switcher and manager opened from the dock's Palettes button.
    Palettes,
    /// Full custom palette editor (rename, add/remove/edit swatches, delete palette).
    PaletteEditor {
        preset_id: String,
        selected_slot: usize,
        confirm_delete: bool,
    },
}

/// Interactive state for the floating color picker & palette popover.
#[derive(Clone, Debug)]
pub struct ColorPickerState {
    pub open: bool,
    pub mode: ColorPopoverMode,
    pub target: PaletteTarget,
    /// `[hue (0..=1), saturation (0..=1), value (0..=1)]`.
    pub hsv: [f32; 3],
    /// Opacity alpha (`0.0..=1.0`).
    pub alpha: f32,
    pub hex_draft: String,
    pub anchor_rect: Rect,
    opened_this_frame: bool,
    pub preset_name_draft: String,
    request_focus_name_edit: bool,
    drag_history_recorded: bool,
    drag_needs_persist: bool,
}

impl Default for ColorPickerState {
    fn default() -> Self {
        let initial = Color::from_hex("#141923").unwrap_or(Color::BLACK);
        Self {
            open: false,
            mode: ColorPopoverMode::Wildcard,
            target: PaletteTarget::Ink,
            hsv: initial.to_hsv(),
            alpha: initial.a,
            hex_draft: format_hex_draft(initial),
            anchor_rect: Rect::NOTHING,
            opened_this_frame: false,
            preset_name_draft: String::new(),
            request_focus_name_edit: false,
            drag_history_recorded: false,
            drag_needs_persist: false,
        }
    }
}

impl ColorPickerState {
    /// Opens the pure standalone wildcard color picker anchored under `anchor_rect`.
    pub fn open_wildcard(&mut self, kind: PenKind, color: Color, anchor_rect: Rect) {
        self.target = PaletteTarget::for_pen(kind);
        self.mode = ColorPopoverMode::Wildcard;
        self.clear_name_draft();
        self.sync_from_color(color);
        self.anchor_rect = anchor_rect;
        self.open = true;
        self.opened_this_frame = true;
    }

    /// Opens the standalone laser pointer color picker anchored under `anchor_rect`.
    pub fn open_laser_wildcard(&mut self, color: Color, anchor_rect: Rect) {
        self.target = PaletteTarget::Ink;
        self.mode = ColorPopoverMode::LaserWildcard;
        self.clear_name_draft();
        self.sync_from_color(color.with_alpha(1.0));
        self.anchor_rect = anchor_rect;
        self.open = true;
        self.opened_this_frame = true;
    }

    /// Opens the quick swatch editor for `slot_index` in custom palette `preset_id`.
    pub fn open_edit_swatch(
        &mut self,
        target: PaletteTarget,
        preset_id: String,
        slot_index: usize,
        color: Color,
        anchor_rect: Rect,
    ) {
        self.target = target;
        self.mode = ColorPopoverMode::EditSwatch {
            preset_id,
            slot_index,
        };
        self.clear_name_draft();
        self.sync_from_color(color);
        self.anchor_rect = anchor_rect;
        self.open = true;
        self.opened_this_frame = true;
    }

    /// Opens the palette switcher/manager popover anchored under `anchor_rect`.
    pub fn open_palettes(&mut self, kind: PenKind, color: Color, anchor_rect: Rect) {
        self.target = PaletteTarget::for_pen(kind);
        self.mode = ColorPopoverMode::Palettes;
        self.clear_name_draft();
        self.sync_from_color(color);
        self.anchor_rect = anchor_rect;
        self.open = true;
        self.opened_this_frame = true;
    }

    #[must_use]
    pub fn is_wildcard_mode(&self) -> bool {
        self.open && matches!(self.mode, ColorPopoverMode::Wildcard)
    }

    #[must_use]
    pub fn is_laser_wildcard_mode(&self) -> bool {
        self.open && matches!(self.mode, ColorPopoverMode::LaserWildcard)
    }

    #[must_use]
    pub fn is_palette_mode(&self) -> bool {
        self.open
            && matches!(
                self.mode,
                ColorPopoverMode::Palettes | ColorPopoverMode::PaletteEditor { .. }
            )
    }

    pub fn close(&mut self) {
        self.open = false;
        self.opened_this_frame = false;
        self.clear_name_draft();
    }

    fn clear_name_draft(&mut self) {
        self.preset_name_draft.clear();
        self.request_focus_name_edit = false;
        self.drag_history_recorded = false;
        self.drag_needs_persist = false;
    }

    fn resolve_drag_step(&mut self, changed: bool, dragging: bool) -> (bool, bool, bool) {
        if changed {
            let record_history = !self.drag_history_recorded;
            if dragging {
                self.drag_history_recorded = true;
                self.drag_needs_persist = true;
                (record_history, false, false)
            } else {
                self.drag_history_recorded = false;
                self.drag_needs_persist = false;
                (record_history, true, false)
            }
        } else if !dragging && self.drag_needs_persist {
            self.drag_history_recorded = false;
            self.drag_needs_persist = false;
            (false, true, true)
        } else {
            if !dragging {
                self.drag_history_recorded = false;
            }
            (false, true, false)
        }
    }

    pub fn sync_from_color(&mut self, color: Color) {
        let clean = color.sanitized();
        self.hsv = clean.to_hsv();
        self.alpha = clean.a;
        self.hex_draft = format_hex_draft(clean);
    }

    pub fn current_color(&self) -> Color {
        Color::from_hsv(self.hsv[0], self.hsv[1], self.hsv[2], self.alpha)
    }
}

/// Renders the custom color picker popover when open.
pub fn show_popover(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_color_picker_popover");
    let mut open = app.view.color_picker.open;
    if open {
        let active_tool = app.session.active_tool;
        let stale = if app.view.color_picker.is_laser_wildcard_mode() {
            active_tool != ToolKind::LaserPointer
        } else {
            app.session.is_read_only()
                || (matches!(active_tool, ToolKind::Eraser | ToolKind::LaserPointer)
                    && !app.view.text_insert_mode
                    && !app.view.sticky_note_insert_mode
                    && !app.view.insert_space_mode
                    && app.view.selected_space_index.is_none()
                    && !app.view.shape_insert_mode
                    && !app.view.text_editing)
        };
        if stale {
            flush_pending_color_persist(app);
            app.view.color_picker.close();
            open = false;
        }
    }

    let just_opened = open && app.view.color_picker.opened_this_frame;
    if open {
        app.view.color_picker.opened_this_frame = false;
    }

    if open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if let ColorPopoverMode::PaletteEditor {
            confirm_delete: ref mut confirm,
            ..
        } = app.view.color_picker.mode
            && *confirm
        {
            *confirm = false;
        } else {
            flush_pending_color_persist(app);
            commit_palette_name_draft(app);
            app.view.color_picker.close();
            open = false;
        }
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible {
        return;
    }
    let t = Tokens::for_prefs(&app.session.prefs);
    let viewport = crate::safe_viewport_rect(app, &ctx);

    let est_height: f32 = match &app.view.color_picker.mode {
        ColorPopoverMode::Wildcard => 298.0,
        ColorPopoverMode::LaserWildcard => 272.0,
        ColorPopoverMode::EditSwatch { .. } => 343.0,
        ColorPopoverMode::Palettes => 380.0,
        ColorPopoverMode::PaletteEditor { .. } => 478.0,
    };
    let margin = 12_i8;
    let margin_f = f32::from(margin);
    let pop_w = POPOVER_WIDTH.min((viewport.width() - 16.0 - margin_f * 2.0).max(200.0));
    let total_w = pop_w + margin_f * 2.0;
    let max_inner_h = (viewport.height() - 24.0 - margin_f * 2.0).max(72.0);
    let clamped_est_h = est_height.min(max_inner_h + margin_f * 2.0);
    let anchor = app.view.color_picker.anchor_rect;
    let dock_rect = app.view.color_dock.last_rect;
    let from_color_dock = dock_rect.is_positive()
        && anchor != Rect::NOTHING
        && dock_rect.intersects(anchor.expand(4.0));
    let (desired_x, desired_y) = if anchor == Rect::NOTHING {
        (viewport.center().x - total_w * 0.5, viewport.top() + 52.0)
    } else if from_color_dock {
        let canvas_bounds = app
            .view
            .last_canvas_rect
            .filter(|r| r.is_positive())
            .unwrap_or(viewport);
        let left_candidate = dock_rect.left() - total_w - 10.0;
        let right_candidate = dock_rect.right() + 10.0;
        let prefer_right = dock_rect.center().x <= canvas_bounds.center().x;
        let x = if prefer_right {
            if right_candidate + total_w <= viewport.right() - 8.0 {
                right_candidate
            } else if left_candidate >= viewport.left() + 8.0 {
                left_candidate
            } else {
                viewport.center().x - total_w * 0.5
            }
        } else if left_candidate >= viewport.left() + 8.0 {
            left_candidate
        } else if right_candidate + total_w <= viewport.right() - 8.0 {
            right_candidate
        } else {
            viewport.center().x - total_w * 0.5
        };
        (x, anchor.center().y - clamped_est_h * 0.5)
    } else {
        (anchor.left(), anchor.bottom() + 6.0)
    };
    let clamped_x = desired_x.clamp(
        viewport.left() + 8.0,
        (viewport.right() - total_w - 8.0).max(viewport.left() + 8.0),
    );
    let clamped_y = desired_y.clamp(
        viewport.top() + 8.0,
        (viewport.bottom() - clamped_est_h - 16.0).max(viewport.top() + 8.0),
    );
    let settle_dir = if from_color_dock { 0.0 } else { 1.0 };
    let render_y = clamped_y + pop_frame.settle_offset_y(settle_dir);

    let mode_key: u8 = match &app.view.color_picker.mode {
        ColorPopoverMode::Wildcard => 0,
        ColorPopoverMode::LaserWildcard => 1,
        ColorPopoverMode::EditSwatch { .. } => 2,
        ColorPopoverMode::Palettes => 3,
        ColorPopoverMode::PaletteEditor { .. } => 4,
    };
    let mode_opacity = crate::motion::step_reveal_key(
        &ctx,
        area_id.with("mode_fade"),
        mode_key,
        crate::motion::MICRO_DURATION_S,
    );

    let shadow = t.popover_shadow();
    let frame = SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.surface_rim()))
        .corner_radius(16)
        .inner_margin(Margin::same(margin))
        .shadow(shadow);

    let area_resp = egui::Area::new(area_id)
        .order(Order::Foreground)
        .fixed_pos(pos2(clamped_x, render_y))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            frame.show(ui, |ui| {
                ui.set_width(pop_w);
                ui.multiply_opacity(mode_opacity);
                let body_scope_id = ui.make_persistent_id("papercraft_color_picker_body_scope");
                if viewport.height() < 460.0 || est_height > max_inner_h {
                    let cp_scroll_id = ui.make_persistent_id("papercraft_color_picker_scroll");
                    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), cp_scroll_id);
                    let mut area = egui::ScrollArea::vertical()
                        .id_salt("papercraft_color_picker_scroll")
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .max_height(max_inner_h)
                        .auto_shrink([false, true]);
                    if let Some(y) = pending_y {
                        area = area.vertical_scroll_offset(y).animated(false);
                    }
                    let scroll_out = area.show(ui, |ui| {
                        ui.scope_builder(egui::UiBuilder::new().scope_id(body_scope_id), |ui| {
                            render_popover_contents(app, ui, &t);
                        });
                    });
                    if scroll_out.inner_rect.width() >= 24.0 {
                        let rail_right = scroll_out.inner_rect.right() + 9.0;
                        let rail_top = scroll_out.inner_rect.top() + 2.0;
                        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
                        let rail_rect = egui::Rect::from_min_max(
                            pos2(rail_right - 12.0, rail_top),
                            pos2(rail_right, rail_bottom),
                        );
                        crate::scrollbar::attach_vertical_slim(
                            ui,
                            app,
                            &scroll_out,
                            rail_rect,
                            1.5,
                            pop_frame.interactive,
                            &t,
                        );
                    }
                } else {
                    ui.scope_builder(egui::UiBuilder::new().scope_id(body_scope_id), |ui| {
                        render_popover_contents(app, ui, &t);
                    });
                }
            });
        });

    let clicked_outside = pop_frame.interactive
        && !just_opened
        && ctx.input(|i| {
            i.pointer.primary_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !area_resp.response.rect.contains(p)
                        && !(dock_rect.is_positive() && dock_rect.contains(p))
                })
        });
    if clicked_outside {
        flush_pending_color_persist(app);
        commit_palette_name_draft(app);
        app.view.color_picker.close();
    }
}

fn render_popover_contents(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    match app.view.color_picker.mode.clone() {
        ColorPopoverMode::Wildcard => render_wildcard_mode(app, ui, t),
        ColorPopoverMode::LaserWildcard => render_laser_wildcard_mode(app, ui, t),
        ColorPopoverMode::EditSwatch {
            preset_id,
            slot_index,
        } => render_edit_swatch_mode(app, ui, preset_id, slot_index, t),
        ColorPopoverMode::Palettes => render_palettes_mode(app, ui, t),
        ColorPopoverMode::PaletteEditor {
            preset_id,
            selected_slot,
            confirm_delete,
        } => render_palette_editor_mode(app, ui, preset_id, selected_slot, confirm_delete, t),
    }
}

fn draw_popover_header(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    back_tooltip: Option<&str>,
    t: &Tokens,
) -> (bool, bool) {
    let mut back_clicked = false;
    let mut close_clicked = false;
    ui.horizontal(|ui| {
        if let Some(tip) = back_tooltip
            && compact_icon_button(ui, Icon::PrevPage, None, false, true, t)
                .on_hover_text(tip)
                .clicked()
        {
            back_clicked = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, Icon::Close, None, false, true, t)
                .on_hover_text("Close color picker (Esc)")
                .clicked()
            {
                close_clicked = true;
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(title).size(13.0).strong().color(t.text))
                        .truncate()
                        .selectable(false),
                );
            });
        });
    });
    ui.add(egui::Label::new(RichText::new(subtitle).size(10.5).color(t.text_muted)).wrap());
    (back_clicked, close_clicked)
}

fn render_wildcard_mode(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let target = app.view.color_picker.target;
    let (title, subtitle) = if crate::toolbar::is_page_space_color_context(app) {
        (
            "Space Background Color",
            "Custom background color for inserted writing space — independent of palettes.",
        )
    } else if crate::toolbar::is_sticky_note_color_context(app) {
        match app.view.sticky_note_color_target {
            crate::StickyNoteColorTarget::Note => (
                "Sticky Note Color",
                "Custom background color for sticky notes — independent of palettes.",
            ),
            crate::StickyNoteColorTarget::Text => (
                "Sticky Note Text Color",
                "Custom text color inside sticky notes — independent of palettes.",
            ),
        }
    } else if crate::toolbar::is_shape_color_context(app)
        && (!app.view.shape_insert_mode || target == PaletteTarget::Ink)
    {
        match app.view.shape_color_target {
            crate::ShapeColorTarget::Border => (
                "Shape Border Color",
                "Custom outline color for shapes — independent of palettes.",
            ),
            crate::ShapeColorTarget::Fill => (
                "Shape Fill Color",
                "Custom interior fill color for shapes — independent of palettes.",
            ),
        }
    } else {
        match target {
            PaletteTarget::Ink => (
                "Custom Color",
                "Standalone color for all pens — independent of palettes.",
            ),
            PaletteTarget::Highlighter => (
                "Highlighter Custom Color",
                "Standalone highlighter color — independent of palettes.",
            ),
        }
    };
    let (_, close_clicked) = draw_popover_header(ui, title, subtitle, None, t);
    if close_clicked {
        flush_pending_color_persist(app);
        app.view.color_picker.close();
        return;
    }
    ui.add_space(8.0);

    let (color_changed, dragging) =
        draw_picker_sliders(ui, &mut app.view.color_picker, SV_BOX_HEIGHT_WILDCARD, t);
    let (record_history, persist_now, flush_only) = app
        .view
        .color_picker
        .resolve_drag_step(color_changed, dragging);
    if color_changed || flush_only {
        let picked = app.view.color_picker.current_color();
        let _ = app.session.execute(
            "palette.setWildcard",
            &json!({
                "target": palette_target_str(target),
                "color": picked,
                "apply_to_pen": false,
                "persist": persist_now,
            }),
        );
        if color_changed {
            app.view.color_dock.selected_wildcard = Some(target);
            apply_color_to_target_with_history(app, picked, record_history);
        }
    }
}

fn render_laser_wildcard_mode(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let (_, close_clicked) = draw_popover_header(
        ui,
        "Laser Pointer Color",
        "Pick any custom shade for the laser pointer beam.",
        None,
        t,
    );
    if close_clicked {
        app.view.color_picker.close();
        return;
    }
    ui.add_space(8.0);

    app.view.color_picker.alpha = 1.0;
    let (mut color_changed, _) =
        draw_sv_square(ui, &mut app.view.color_picker, SV_BOX_HEIGHT_WILDCARD, t);
    ui.add_space(6.0);
    let (hue_changed, _) = draw_hue_bar(ui, &mut app.view.color_picker, t);
    color_changed |= hue_changed;
    ui.add_space(8.0);
    color_changed |= draw_preview_and_hex_row(ui, &mut app.view.color_picker, t);

    if color_changed {
        app.view.color_picker.alpha = 1.0;
        let picked = app.view.color_picker.current_color().with_alpha(1.0);
        app.view.laser_color = picked;
    }
}

fn render_edit_swatch_mode(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    preset_id: String,
    slot_index: usize,
    t: &Tokens,
) {
    let target = app.view.color_picker.target;
    let Some(preset) = app.session.prefs.palette_by_id(&preset_id).cloned() else {
        app.view.color_picker.close();
        return;
    };
    let swatches = preset.colors(target);
    if preset.built_in || slot_index >= swatches.len() {
        app.view.color_picker.close();
        return;
    }
    let palette_len = swatches.len();

    let title = format!("{} · Swatch #{}", preset.name, slot_index + 1);
    let (_, close_clicked) = draw_popover_header(
        ui,
        &title,
        "Adjust or remove this swatch in your custom palette.",
        None,
        t,
    );
    if close_clicked {
        flush_pending_color_persist(app);
        app.view.color_picker.close();
        return;
    }
    ui.add_space(8.0);

    let (color_changed, dragging) =
        draw_picker_sliders(ui, &mut app.view.color_picker, SV_BOX_HEIGHT_SWATCH, t);
    let (record_history, persist_now, flush_only) = app
        .view
        .color_picker
        .resolve_drag_step(color_changed, dragging);
    if color_changed || flush_only {
        let picked = app.view.color_picker.current_color();
        let _ = app.session.execute(
            "palette.setColor",
            &json!({
                "preset_id": preset_id,
                "target": palette_target_str(target),
                "index": slot_index,
                "color": picked,
                "apply_to_pen": false,
                "persist": persist_now,
            }),
        );
        if color_changed {
            apply_color_to_target_with_history(app, picked, record_history);
        }
    }

    ui.add_space(8.0);
    let can_remove = palette_len > 1;
    let mut remove_clicked = false;
    let mut edit_palette_clicked = false;
    ui.horizontal(|ui| {
        let remove_tip = if can_remove {
            "Remove this swatch from the palette"
        } else {
            "Keep at least one swatch in the palette"
        };
        if draw_danger_button(ui, Some(Icon::Trash), "Remove", false, can_remove, t)
            .on_hover_text(remove_tip)
            .clicked()
        {
            remove_clicked = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, Icon::Edit, Some("Edit Palette"), false, true, t)
                .on_hover_text("Open the full palette editor")
                .clicked()
            {
                edit_palette_clicked = true;
            }
        });
    });

    if remove_clicked
        && app
            .session
            .execute(
                "palette.removeColor",
                &json!({
                    "preset_id": preset_id,
                    "target": palette_target_str(target),
                    "index": slot_index,
                }),
            )
            .is_ok()
    {
        let remaining = app
            .session
            .prefs
            .palette_by_id(&preset_id)
            .map(|p| p.colors(target).to_vec())
            .unwrap_or_default();
        if remaining.is_empty() {
            app.view.color_picker.close();
        } else {
            let clamped = slot_index.min(remaining.len() - 1);
            let next_color = remaining[clamped];
            app.view.color_picker.mode = ColorPopoverMode::EditSwatch {
                preset_id,
                slot_index: clamped,
            };
            app.view.color_picker.sync_from_color(next_color);
            apply_color_to_target(app, next_color);
        }
    } else if edit_palette_clicked {
        app.view.color_picker.preset_name_draft = preset.name;
        app.view.color_picker.request_focus_name_edit = false;
        app.view.color_picker.mode = ColorPopoverMode::PaletteEditor {
            preset_id,
            selected_slot: slot_index,
            confirm_delete: false,
        };
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaletteRowAction {
    None,
    Select,
    Duplicate,
    Edit,
}

fn render_palettes_mode(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let target = app.view.color_picker.target;
    let (title, subtitle) = match target {
        PaletteTarget::Ink => (
            "Ink Palettes",
            "Switch active swatches or create your own palettes.",
        ),
        PaletteTarget::Highlighter => (
            "Highlighter Palettes",
            "Switch active swatches or create your own palettes.",
        ),
    };
    let (_, close_clicked) = draw_popover_header(ui, title, subtitle, None, t);
    if close_clicked {
        app.view.color_picker.close();
        return;
    }
    ui.add_space(8.0);

    let presets = app.session.prefs.palette_presets.clone();
    let active_id = app.session.prefs.active_palette_id.clone();
    let can_add_preset = presets.len() < MAX_PALETTE_PRESETS;
    let builtins: Vec<&ColorPalettePreset> = presets.iter().filter(|p| p.built_in).collect();
    let customs: Vec<&ColorPalettePreset> = presets.iter().filter(|p| !p.built_in).collect();

    let mut chosen_action: Option<(String, String, PaletteRowAction, egui::Id)> = None;

    ui.label(RichText::new("Built-in").size(11.5).color(t.text_muted));
    ui.add_space(4.0);
    for preset in builtins {
        let (act, act_id) = draw_palette_row(
            ui,
            preset,
            target,
            preset.id == active_id,
            can_add_preset,
            t,
        );
        if act != PaletteRowAction::None {
            chosen_action = Some((preset.id.clone(), preset.name.clone(), act, act_id));
        }
        ui.add_space(4.0);
    }

    ui.add_space(4.0);
    let custom_heading = if customs.is_empty() {
        "My Palettes".to_string()
    } else {
        format!("My Palettes ({})", customs.len())
    };
    ui.label(RichText::new(custom_heading).size(11.5).color(t.text_muted));
    ui.add_space(4.0);
    if customs.is_empty() {
        ui.label(
            RichText::new("No custom palettes yet.")
                .size(12.0)
                .color(t.text_muted),
        );
    } else {
        let pal_scroll_id = ui.make_persistent_id("color_picker_custom_palettes");
        let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), pal_scroll_id);
        let mut area = egui::ScrollArea::vertical()
            .id_salt("color_picker_custom_palettes")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(150.0);
        if let Some(y) = pending_y {
            area = area.vertical_scroll_offset(y).animated(false);
        }
        let scroll_out = area.show(ui, |ui| {
            let row_w = responsive_popover_width(ui);
            ui.set_width(row_w);
            for preset in customs {
                let (act, act_id) = draw_palette_row(
                    ui,
                    preset,
                    target,
                    preset.id == active_id,
                    can_add_preset,
                    t,
                );
                if act != PaletteRowAction::None {
                    chosen_action = Some((preset.id.clone(), preset.name.clone(), act, act_id));
                }
                ui.add_space(4.0);
            }
        });
        if scroll_out.inner_rect.width() >= 24.0 {
            let rail_right = scroll_out.inner_rect.right() + 6.0;
            let rail_top = scroll_out.inner_rect.top() + 2.0;
            let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
            let rail_rect = egui::Rect::from_min_max(
                pos2(rail_right - 12.0, rail_top),
                pos2(rail_right, rail_bottom),
            );
            crate::scrollbar::attach_vertical_simple(
                ui,
                &scroll_out,
                rail_rect,
                1.5,
                crate::scrollbar::ScrollBarVariant::Slim,
                t,
            );
        }
    }

    ui.add_space(8.0);
    let new_tip = if can_add_preset {
        "Create a new custom color palette"
    } else {
        "Maximum number of palettes reached"
    };
    let create_resp = icon_button_rejectable(
        ui,
        Icon::Plus,
        Some("New Palette"),
        false,
        can_add_preset,
        crate::icons::RejectClickOptions {
            allow_reject_click: true,
            explicit_id: None,
        },
        t,
    );
    let create_id = create_resp.id;
    let create_clicked = create_resp.on_hover_text(new_tip).clicked();

    if let Some((preset_id, preset_name, act, act_id)) = chosen_action {
        match act {
            PaletteRowAction::Select => {
                if app
                    .session
                    .execute("palette.selectPreset", &json!({ "id": preset_id }))
                    .is_ok()
                {
                    app.view.color_dock.selected_wildcard = None;
                    if let Some(&first) = app.session.prefs.palette(target).first() {
                        app.view.color_picker.sync_from_color(first);
                        apply_color_to_target(app, first);
                    }
                }
            }
            PaletteRowAction::Duplicate => {
                let dup_name = next_unique_palette_name(&presets, &format!("{preset_name} Copy"));
                if let Ok(res) = app.session.execute(
                    "palette.savePreset",
                    &json!({
                        "name": dup_name,
                        "copy_from_id": preset_id,
                        "select": true,
                    }),
                ) && let Some(new_id) = res["id"].as_str().map(str::to_string)
                {
                    crate::motion::clear_reject_shake(ui.ctx(), act_id);
                    let saved_name = app
                        .session
                        .prefs
                        .palette_by_id(&new_id)
                        .map_or(dup_name, |p| p.name.clone());
                    app.view.color_dock.selected_wildcard = None;
                    app.view.color_picker.preset_name_draft = saved_name;
                    app.view.color_picker.request_focus_name_edit = true;
                    app.view.color_picker.mode = ColorPopoverMode::PaletteEditor {
                        preset_id: new_id,
                        selected_slot: 0,
                        confirm_delete: false,
                    };
                    if let Some(&first) = app.session.prefs.palette(target).first() {
                        app.view.color_picker.sync_from_color(first);
                        apply_color_to_target(app, first);
                    }
                } else {
                    crate::motion::trigger_reject_shake(ui.ctx(), act_id);
                }
            }
            PaletteRowAction::Edit => {
                if app
                    .session
                    .execute("palette.selectPreset", &json!({ "id": preset_id }))
                    .is_ok()
                {
                    app.view.color_dock.selected_wildcard = None;
                    app.view.color_picker.preset_name_draft = preset_name;
                    app.view.color_picker.request_focus_name_edit = false;
                    app.view.color_picker.mode = ColorPopoverMode::PaletteEditor {
                        preset_id,
                        selected_slot: 0,
                        confirm_delete: false,
                    };
                    if let Some(&first) = app.session.prefs.palette(target).first() {
                        app.view.color_picker.sync_from_color(first);
                        apply_color_to_target(app, first);
                    }
                }
            }
            PaletteRowAction::None => {}
        }
    } else if create_clicked {
        if !can_add_preset {
            crate::motion::trigger_reject_shake(ui.ctx(), create_id);
        } else {
            let new_name = next_unique_palette_name(&presets, "My Palette");
            let seed_color = app.view.color_picker.current_color();
            let seed_field = match target {
                PaletteTarget::Ink => "ink_colors",
                PaletteTarget::Highlighter => "highlighter_colors",
            };
            if let Ok(res) = app.session.execute(
                "palette.savePreset",
                &json!({
                    "name": new_name,
                    "copy_from_active": false,
                    seed_field: [seed_color],
                    "select": true,
                }),
            ) && let Some(new_id) = res["id"].as_str().map(str::to_string)
            {
                crate::motion::clear_reject_shake(ui.ctx(), create_id);
                let saved_name = app
                    .session
                    .prefs
                    .palette_by_id(&new_id)
                    .map_or(new_name, |p| p.name.clone());
                app.view.color_dock.selected_wildcard = None;
                app.view.color_picker.preset_name_draft = saved_name;
                app.view.color_picker.request_focus_name_edit = true;
                app.view.color_picker.mode = ColorPopoverMode::PaletteEditor {
                    preset_id: new_id,
                    selected_slot: 0,
                    confirm_delete: false,
                };
                if let Some(&first) = app.session.prefs.palette(target).first() {
                    app.view.color_picker.sync_from_color(first);
                    apply_color_to_target(app, first);
                }
            } else {
                crate::motion::trigger_reject_shake(ui.ctx(), create_id);
            }
        }
    }
}

fn responsive_popover_width(ui: &egui::Ui) -> f32 {
    let w = ui.available_width();
    if w.is_finite() {
        w.clamp(160.0, POPOVER_WIDTH)
    } else {
        POPOVER_WIDTH
    }
}

fn draw_palette_row(
    ui: &mut egui::Ui,
    preset: &ColorPalettePreset,
    target: PaletteTarget,
    is_active: bool,
    can_duplicate: bool,
    t: &Tokens,
) -> (PaletteRowAction, egui::Id) {
    let row_w = responsive_popover_width(ui);
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, 34.0), Sense::hover());
    let action_rect = Rect::from_center_size(
        pos2(row_rect.right() - 17.0, row_rect.center().y),
        Vec2::splat(26.0),
    );
    let select_rect = Rect::from_min_max(
        row_rect.min,
        pos2(action_rect.left() - 4.0, row_rect.bottom()),
    );

    let sel_id = ui.make_persistent_id(("pal_row_sel", &preset.id));
    let act_id = ui.make_persistent_id(("pal_row_act", &preset.id));
    let sel_resp = ui.interact(select_rect, sel_id, Sense::click());
    let act_enabled = !preset.built_in || can_duplicate;
    let act_sense = if act_enabled || preset.built_in {
        Sense::click()
    } else {
        Sense::hover()
    };
    let act_resp = ui.interact(action_rect, act_id, act_sense);

    let colors = preset.colors(target);
    if ui.is_rect_visible(row_rect) {
        let hov_t = crate::motion::hover_factor(
            ui.ctx(),
            sel_id.with("hov"),
            sel_resp.hovered() && !is_active,
        );
        let sel_t = crate::motion::hover_factor(ui.ctx(), sel_id.with("sel"), is_active);
        let rest_fill = crate::motion::lerp_color(t.panel_bg, t.border.gamma_multiply(0.45), hov_t);
        let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, sel_t);
        let p = ui.painter();
        let rest_border = crate::motion::lerp_color(t.border, t.text_muted, hov_t * 0.5);
        let border = crate::motion::lerp_color(rest_border, t.accent, sel_t);
        crate::squircle::paint_squircle(
            p,
            row_rect,
            10.0,
            fill,
            Stroke::new(crate::motion::lerp_f32(1.0, 1.3, sel_t), border),
        );

        let text_left = if sel_t > 0.02 {
            let check_rect = Rect::from_center_size(
                pos2(select_rect.left() + 14.0, select_rect.center().y),
                Vec2::splat(13.0),
            );
            paint_icon(
                p,
                check_rect,
                Icon::Check,
                t.accent_icon_fg().gamma_multiply(sel_t),
            );
            crate::motion::lerp_f32(select_rect.left() + 10.0, select_rect.left() + 25.0, sel_t)
        } else {
            select_rect.left() + 10.0
        };

        let preview_count = colors.len().min(6);
        let dots_w = if preview_count > 0 {
            preview_count as f32 * 8.0 + 4.0
        } else {
            0.0
        };
        let max_text_w = (select_rect.right() - text_left - dots_w - 6.0).max(24.0);
        let text_color = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let mut job = egui::text::LayoutJob::single_section(
            preset.name.clone(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(11.8),
                color: text_color,
                ..Default::default()
            },
        );
        job.wrap.max_width = max_text_w;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = p.layout_job(job);
        p.galley(
            pos2(text_left, select_rect.center().y - galley.size().y * 0.5),
            galley,
            text_color,
        );

        let rim = if t.is_dark {
            Color32::from_white_alpha(44)
        } else {
            Color32::from_black_alpha(36)
        };
        let mut dot_x = select_rect.right() - 7.0;
        for &c in colors.iter().take(preview_count).rev() {
            let c_pos = pos2(dot_x, select_rect.center().y);
            let clean = c.sanitized();
            if clean.a < 0.99 {
                paint_checkerboard_circle(p, c_pos, 3.2, t);
            }
            crate::toolbar::paint_aa_disc(p, c_pos, 3.2, to_color32(clean));
            crate::toolbar::paint_aa_ring(p, c_pos, 3.2, 0.75, rim);
            dot_x -= 8.0;
        }

        let (shake_x, reject_t) =
            crate::motion::step_reject_shake(ui.ctx(), act_id).unwrap_or((0.0, 0.0));
        let paint_action_rect = action_rect.translate(egui::vec2(shake_x, 0.0));
        let act_hov = if act_enabled {
            crate::motion::hover_factor(ui.ctx(), act_id.with("hov"), act_resp.hovered())
        } else {
            0.0
        };
        let icon = if preset.built_in {
            Icon::Duplicate
        } else {
            Icon::Edit
        };
        let base_fill = if act_hov > 0.01 {
            t.border.gamma_multiply(0.45 * act_hov)
        } else {
            Color32::TRANSPARENT
        };
        let base_icon = if !act_enabled {
            t.icon_fg_muted.gamma_multiply(0.45)
        } else {
            crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, act_hov)
        };
        let (act_fill, act_border, icon_color) = crate::motion::lerp_reject_colors(
            base_fill,
            Color32::TRANSPARENT,
            base_icon,
            t,
            reject_t,
        );
        let stroke = if reject_t > 0.001 {
            Stroke::new(1.0, act_border)
        } else {
            Stroke::NONE
        };
        crate::squircle::paint_squircle(p, paint_action_rect, 7.0, act_fill, stroke);
        paint_icon(
            p,
            Rect::from_center_size(paint_action_rect.center(), Vec2::splat(14.0)),
            icon,
            icon_color,
        );
    }

    let sel_tip = format!(
        "{} ({} swatches) — Click to apply",
        preset.name,
        colors.len()
    );
    let act_tip = if preset.built_in {
        if can_duplicate {
            "Duplicate into a custom palette"
        } else {
            "Maximum number of palettes reached"
        }
    } else {
        "Edit swatches or rename palette"
    };
    let sel_clicked = sel_resp.on_hover_text(sel_tip).clicked();
    let act_clicked = act_resp.on_hover_text(act_tip).clicked();

    let action = if act_clicked {
        if !act_enabled {
            crate::motion::trigger_reject_shake(ui.ctx(), act_id);
            PaletteRowAction::None
        } else if preset.built_in {
            PaletteRowAction::Duplicate
        } else {
            PaletteRowAction::Edit
        }
    } else if sel_clicked {
        PaletteRowAction::Select
    } else {
        PaletteRowAction::None
    };
    (action, act_id)
}

fn render_palette_editor_mode(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    preset_id: String,
    selected_slot: usize,
    confirm_delete: bool,
    t: &Tokens,
) {
    let target = app.view.color_picker.target;
    let Some(preset) = app.session.prefs.palette_by_id(&preset_id).cloned() else {
        app.view.color_picker.mode = ColorPopoverMode::Palettes;
        return;
    };
    let swatches = preset.colors(target).to_vec();
    if preset.built_in || swatches.is_empty() {
        app.view.color_picker.mode = ColorPopoverMode::Palettes;
        return;
    }

    let mut active_slot = selected_slot.min(swatches.len() - 1);
    let mut next_confirm = confirm_delete;

    let subtitle = match target {
        PaletteTarget::Ink => "Editing ink swatches — changes save automatically.",
        PaletteTarget::Highlighter => "Editing highlighter swatches — changes save automatically.",
    };
    let (back_clicked, close_clicked) =
        draw_popover_header(ui, "Edit Palette", subtitle, Some("Back to palettes"), t);
    if back_clicked {
        flush_pending_color_persist(app);
        commit_palette_name_draft(app);
        app.view.color_picker.clear_name_draft();
        app.view.color_picker.mode = ColorPopoverMode::Palettes;
        return;
    }
    if close_clicked {
        flush_pending_color_persist(app);
        commit_palette_name_draft(app);
        app.view.color_picker.close();
        return;
    }
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        crate::theme::studio_row_label(
            ui,
            RichText::new("Name").size(11.5).color(t.text_muted),
            28.0,
        );
        let name_shake_id = ui.make_persistent_id(("palette_name_edit", &preset_id));
        let (shake_x, reject_t) =
            crate::motion::step_reject_shake(ui.ctx(), name_shake_id).unwrap_or((0.0, 0.0));
        let edit_w = (responsive_popover_width(ui) - 46.0).max(120.0);
        let (_, slot_rect) = ui.allocate_space(egui::vec2(edit_w, 28.0));
        let edit_rect = slot_rect.translate(egui::vec2(shake_x, 0.0));
        let edit_resp = ui.put(
            edit_rect,
            egui::TextEdit::singleline(&mut app.view.color_picker.preset_name_draft)
                .id(ui.make_persistent_id(("color_picker_preset_name", &preset_id)))
                .desired_width(edit_w)
                .char_limit(MAX_PALETTE_NAME_LEN)
                .margin(egui::Margin::symmetric(8, 2))
                .align(egui::Align2::LEFT_CENTER)
                .hint_text("Palette name..."),
        );
        if reject_t > 0.001 {
            ui.painter().rect_stroke(
                edit_resp.rect,
                CornerRadius::same(6),
                Stroke::new(1.3, t.danger_border.gamma_multiply(reject_t)),
                StrokeKind::Inside,
            );
        }
        if app.view.color_picker.request_focus_name_edit {
            edit_resp.request_focus();
            app.view.color_picker.request_focus_name_edit = false;
        }
        crate::record_text_edit_snapshot(
            ui.ctx(),
            &edit_resp,
            &app.view.color_picker.preset_name_draft,
            false,
            false,
        );
        if edit_resp.lost_focus() {
            if commit_palette_name_draft(app) {
                crate::motion::clear_reject_shake(ui.ctx(), name_shake_id);
            } else {
                crate::motion::trigger_reject_shake(ui.ctx(), name_shake_id);
            }
        }
    });

    ui.add_space(6.0);
    let swatches_label = match target {
        PaletteTarget::Ink => format!("Ink Swatches ({}/{MAX_PALETTE_COLORS})", swatches.len()),
        PaletteTarget::Highlighter => {
            format!(
                "Highlighter Swatches ({}/{MAX_PALETTE_COLORS})",
                swatches.len()
            )
        }
    };
    let can_remove = swatches.len() > 1;
    let mut remove_slot_clicked = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(swatches_label).size(11.0).color(t.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let tip = if can_remove {
                "Remove selected swatch"
            } else {
                "Keep at least one swatch"
            };
            if compact_icon_button(ui, Icon::Trash, None, false, can_remove, t)
                .on_hover_text(tip)
                .clicked()
            {
                remove_slot_clicked = true;
            }
        });
    });

    ui.add_space(4.0);
    let mut clicked_slot: Option<usize> = None;
    let mut add_slot_clicked = false;
    let mut add_slot_id: Option<egui::Id> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
        for (idx, &sw_color) in swatches.iter().enumerate() {
            let tip = format!(
                "Swatch #{} ({}) — Click to edit",
                idx + 1,
                format_color_label(sw_color)
            );
            if paint_editor_swatch(ui, sw_color, idx == active_slot, t)
                .on_hover_text(tip)
                .clicked()
            {
                clicked_slot = Some(idx);
            }
        }
        if swatches.len() < MAX_PALETTE_COLORS {
            let resp = paint_add_swatch_cell(ui, t);
            add_slot_id = Some(resp.id);
            if resp.on_hover_text("Add swatch").clicked() {
                add_slot_clicked = true;
            }
        }
    });

    if let Some(idx) = clicked_slot {
        active_slot = idx;
        next_confirm = false;
        let sw_color = swatches[idx];
        app.view.color_picker.sync_from_color(sw_color);
        apply_color_to_target(app, sw_color);
    } else if add_slot_clicked {
        next_confirm = false;
        let next_color =
            next_distinct_swatch_color(app.view.color_picker.current_color(), &swatches);
        let already_exists = swatches.iter().any(|&c| same_rgba(c, next_color));
        if !already_exists
            && app
                .session
                .execute(
                    "palette.setColor",
                    &json!({
                        "preset_id": preset_id,
                        "target": palette_target_str(target),
                        "color": next_color,
                        "apply_to_pen": false,
                    }),
                )
                .is_ok()
            && let Some(updated) = app.session.prefs.palette_by_id(&preset_id)
        {
            if let Some(id) = add_slot_id {
                crate::motion::clear_reject_shake(ui.ctx(), id);
            }
            let new_len = updated.colors(target).len();
            if new_len > 0 {
                active_slot = new_len - 1;
                let added_color = updated.colors(target)[active_slot];
                app.view.color_picker.sync_from_color(added_color);
                apply_color_to_target(app, added_color);
            }
        } else if let Some(id) = add_slot_id {
            crate::motion::trigger_reject_shake(ui.ctx(), id);
        }
    } else if remove_slot_clicked
        && can_remove
        && app
            .session
            .execute(
                "palette.removeColor",
                &json!({
                    "preset_id": preset_id,
                    "target": palette_target_str(target),
                    "index": active_slot,
                }),
            )
            .is_ok()
        && let Some(updated) = app.session.prefs.palette_by_id(&preset_id)
    {
        let remaining = updated.colors(target);
        if !remaining.is_empty() {
            active_slot = active_slot.min(remaining.len() - 1);
            let next_color = remaining[active_slot];
            app.view.color_picker.sync_from_color(next_color);
            apply_color_to_target(app, next_color);
        }
    }

    ui.add_space(6.0);
    let (color_changed, dragging) =
        draw_picker_sliders(ui, &mut app.view.color_picker, SV_BOX_HEIGHT_EDITOR, t);
    let (record_history, persist_now, flush_only) = app
        .view
        .color_picker
        .resolve_drag_step(color_changed, dragging);
    if color_changed || flush_only {
        if color_changed {
            next_confirm = false;
        }
        let picked = app.view.color_picker.current_color();
        let _ = app.session.execute(
            "palette.setColor",
            &json!({
                "preset_id": preset_id,
                "target": palette_target_str(target),
                "index": active_slot,
                "color": picked,
                "apply_to_pen": false,
                "persist": persist_now,
            }),
        );
        if color_changed {
            apply_color_to_target_with_history(app, picked, record_history);
        }
    }

    ui.add_space(8.0);
    let div_w = responsive_popover_width(ui);
    let (div_rect, _) = ui.allocate_exact_size(Vec2::new(div_w, 1.0), Sense::hover());
    if ui.is_rect_visible(div_rect) {
        ui.painter().line_segment(
            [
                pos2(div_rect.left(), div_rect.center().y),
                pos2(div_rect.right(), div_rect.center().y),
            ],
            Stroke::new(1.0, t.hairline()),
        );
    }
    ui.add_space(6.0);

    let mut deleted = false;
    let confirm_opacity = crate::motion::step_reveal_key(
        ui.ctx(),
        ui.make_persistent_id(("palette_delete_confirm_fade", preset_id.as_str())),
        next_confirm,
        crate::motion::MICRO_DURATION_S,
    );
    ui.horizontal(|ui| {
        ui.multiply_opacity(confirm_opacity);
        if !next_confirm {
            if draw_danger_button(ui, Some(Icon::Trash), "Delete Palette", false, true, t)
                .on_hover_text("Delete this custom palette")
                .clicked()
            {
                next_confirm = true;
            }
        } else {
            ui.label(
                RichText::new("Delete palette?")
                    .size(12.5)
                    .color(t.danger_fg),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, Some("Cancel"), false, true, t).clicked() {
                    next_confirm = false;
                }
                if draw_danger_button(ui, Some(Icon::Trash), "Confirm", true, true, t).clicked()
                    && app
                        .session
                        .execute("palette.deletePreset", &json!({ "id": preset_id }))
                        .is_ok()
                {
                    deleted = true;
                }
            });
        }
    });

    if deleted {
        app.view.color_dock.selected_wildcard = None;
        app.view.color_picker.clear_name_draft();
        app.view.color_picker.mode = ColorPopoverMode::Palettes;
        if let Some(&first) = app.session.prefs.palette(target).first() {
            app.view.color_picker.sync_from_color(first);
            apply_color_to_target(app, first);
        }
    } else {
        app.view.color_picker.mode = ColorPopoverMode::PaletteEditor {
            preset_id,
            selected_slot: active_slot,
            confirm_delete: next_confirm,
        };
    }
}

pub(crate) fn commit_palette_name_draft(app: &mut PaperCraftApp) -> bool {
    let ColorPopoverMode::PaletteEditor { ref preset_id, .. } = app.view.color_picker.mode else {
        return true;
    };
    let preset_id = preset_id.clone();
    let Some(existing) = app.session.prefs.palette_by_id(&preset_id).cloned() else {
        return true;
    };
    if existing.built_in {
        return true;
    }
    let trimmed = app.view.color_picker.preset_name_draft.trim().to_string();
    if trimmed.is_empty() || !trimmed.chars().any(|c| !c.is_control()) {
        app.view.color_picker.preset_name_draft = existing.name;
        return false;
    }
    if trimmed != existing.name {
        let ok = app
            .session
            .execute(
                "palette.savePreset",
                &json!({
                    "id": preset_id,
                    "name": trimmed,
                }),
            )
            .is_ok();
        if ok && let Some(updated) = app.session.prefs.palette_by_id(&preset_id) {
            app.view.color_picker.preset_name_draft = updated.name.clone();
        } else if !ok {
            app.view.color_picker.preset_name_draft = existing.name;
        }
        return ok;
    }
    true
}

fn next_distinct_swatch_color(current: Color, existing: &[Color]) -> Color {
    let clean = current.sanitized();
    if !existing.iter().any(|&c| same_rgba(c, clean)) {
        return clean;
    }
    let [base_h, base_s, base_v] = clean.to_hsv();
    let sv_passes = [
        (base_s.max(0.80), base_v.max(0.90)),
        (0.55, 0.78),
        (0.90, 0.62),
    ];
    let steps = papercraft_doc::MAX_PALETTE_COLORS * 2;
    for (s, v) in sv_passes {
        for step in 1..=steps {
            let h = (base_h + step as f32 * 0.618_034).rem_euclid(1.0);
            let candidate = Color::from_hsv(h, s, v, clean.a);
            if !existing.iter().any(|&c| same_rgba(c, candidate)) {
                return candidate;
            }
        }
    }
    clean
}

fn next_unique_palette_name(presets: &[ColorPalettePreset], base: &str) -> String {
    if !presets.iter().any(|p| p.name.eq_ignore_ascii_case(base)) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !presets
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

/// Paints an interactive saturation/value square for normalized `hsv` (`[0..=1; 3]`).
pub(crate) fn paint_sv_square_picker(
    ui: &mut egui::Ui,
    size: Vec2,
    hsv: &mut [f32; 3],
    t: &Tokens,
) -> bool {
    paint_sv_square_picker_with_drag(ui, size, hsv, t).0
}

fn paint_sv_square_picker_with_drag(
    ui: &mut egui::Ui,
    size: Vec2,
    hsv: &mut [f32; 3],
    t: &Tokens,
) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let hue = hsv[0].rem_euclid(1.0);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let steps = 16usize;
        let mut mesh = Mesh::default();
        for iy in 0..=steps {
            let fy = iy as f32 / steps as f32;
            let v = 1.0 - fy;
            for ix in 0..=steps {
                let fx = ix as f32 / steps as f32;
                let s = fx;
                let c = to_color32(Color::from_hsv(hue, s, v, 1.0));
                mesh.vertices.push(Vertex {
                    pos: pos2(
                        egui::lerp(rect.left()..=rect.right(), fx),
                        egui::lerp(rect.top()..=rect.bottom(), fy),
                    ),
                    uv: WHITE_UV,
                    color: c,
                });
            }
        }
        let stride = steps + 1;
        for iy in 0..steps {
            for ix in 0..steps {
                let a = (iy * stride + ix) as u32;
                let b = a + 1;
                let c = ((iy + 1) * stride + ix) as u32;
                let d = c + 1;
                mesh.add_triangle(a, b, d);
                mesh.add_triangle(a, d, c);
            }
        }
        p.add(egui::Shape::mesh(mesh));
        p.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, t.surface_rim()),
            StrokeKind::Inside,
        );

        let current = Color::from_hsv(hue, hsv[1], hsv[2], 1.0);
        let handle_pos = pos2(
            egui::lerp(rect.left()..=rect.right(), hsv[1].clamp(0.0, 1.0)),
            egui::lerp(rect.top()..=rect.bottom(), 1.0 - hsv[2].clamp(0.0, 1.0)),
        );
        let ring_color = if hsv[2] < 0.55 {
            Color32::WHITE
        } else {
            Color32::from_rgb(0x14, 0x19, 0x23)
        };
        crate::toolbar::paint_aa_disc(p, handle_pos, 5.5, to_color32(current));
        crate::toolbar::paint_aa_ring(p, handle_pos, 6.0, 1.8, ring_color);
    }

    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let next_s = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let next_v = (1.0 - (pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let changed = (next_s - hsv[1]).abs() > 1e-4 || (next_v - hsv[2]).abs() > 1e-4;
        hsv[1] = next_s;
        hsv[2] = next_v;
        return (changed || resp.clicked(), resp.dragged());
    }
    (false, resp.dragged())
}

/// Paints an interactive rainbow hue slider (`0.0..=1.0`), horizontal or vertical.
pub(crate) fn paint_hue_bar_picker(
    ui: &mut egui::Ui,
    size: Vec2,
    vertical: bool,
    hue_01: &mut f32,
    t: &Tokens,
) -> bool {
    paint_hue_bar_picker_with_drag(ui, size, vertical, hue_01, t).0
}

fn paint_hue_bar_picker_with_drag(
    ui: &mut egui::Ui,
    size: Vec2,
    vertical: bool,
    hue_01: &mut f32,
    t: &Tokens,
) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if ui.is_rect_visible(rect) {
        paint_hue_bar_visuals(ui.painter(), rect, vertical, *hue_01, t);
    }

    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let frac = if vertical {
            (pos.y - rect.top()) / rect.height().max(1.0)
        } else {
            (pos.x - rect.left()) / rect.width().max(1.0)
        };
        let next_h = frac.clamp(0.0, 1.0);
        let changed = (next_h - *hue_01).abs() > 1e-4;
        *hue_01 = next_h;
        return (changed || resp.clicked(), resp.dragged());
    }
    (false, resp.dragged())
}

fn paint_hue_bar_visuals(p: &egui::Painter, rect: Rect, vertical: bool, hue_01: f32, t: &Tokens) {
    let stops = [
        (0.0_f32, Color32::from_rgb(255, 0, 0)),
        (1.0 / 6.0, Color32::from_rgb(255, 255, 0)),
        (2.0 / 6.0, Color32::from_rgb(0, 255, 0)),
        (3.0 / 6.0, Color32::from_rgb(0, 255, 255)),
        (4.0 / 6.0, Color32::from_rgb(0, 0, 255)),
        (5.0 / 6.0, Color32::from_rgb(255, 0, 255)),
        (1.0, Color32::from_rgb(255, 0, 0)),
    ];
    let mut mesh = Mesh::default();
    for (idx, &(frac, col)) in stops.iter().enumerate() {
        let (p0, p1) = if vertical {
            let y = egui::lerp(rect.top()..=rect.bottom(), frac);
            (pos2(rect.left(), y), pos2(rect.right(), y))
        } else {
            let x = egui::lerp(rect.left()..=rect.right(), frac);
            (pos2(x, rect.top()), pos2(x, rect.bottom()))
        };
        mesh.vertices.push(Vertex {
            pos: p0,
            uv: WHITE_UV,
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: p1,
            uv: WHITE_UV,
            color: col,
        });
        if idx > 0 {
            let base = (idx as u32 - 1) * 2;
            mesh.add_triangle(base, base + 2, base + 3);
            mesh.add_triangle(base, base + 3, base + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, t.border),
        StrokeKind::Inside,
    );

    let clamped_h = hue_01.clamp(0.0, 1.0);
    let marker = if vertical {
        let hue_y = egui::lerp(rect.top()..=rect.bottom(), clamped_h);
        Rect::from_center_size(
            pos2(rect.center().x, hue_y),
            Vec2::new(rect.width() + 2.0, 6.0),
        )
    } else {
        let hue_x = egui::lerp(rect.left()..=rect.right(), clamped_h);
        Rect::from_center_size(
            pos2(hue_x, rect.center().y),
            Vec2::new(6.0, rect.height() + 2.0),
        )
    };
    p.rect_filled(marker, CornerRadius::same(2), Color32::WHITE);
    p.rect_stroke(
        marker,
        CornerRadius::same(2),
        Stroke::new(1.2, t.text),
        StrokeKind::Outside,
    );
}

fn draw_picker_sliders(
    ui: &mut egui::Ui,
    state: &mut ColorPickerState,
    sv_height: f32,
    t: &Tokens,
) -> (bool, bool) {
    let (sv_changed, sv_drag) = draw_sv_square(ui, state, sv_height, t);
    ui.add_space(6.0);
    let (hue_changed, hue_drag) = draw_hue_bar(ui, state, t);
    ui.add_space(6.0);
    let (alpha_changed, alpha_drag) = draw_alpha_row(ui, state, t);
    ui.add_space(8.0);
    let hex_changed = draw_preview_and_hex_row(ui, state, t);
    (
        sv_changed || hue_changed || alpha_changed || hex_changed,
        sv_drag || hue_drag || alpha_drag,
    )
}

fn draw_sv_square(
    ui: &mut egui::Ui,
    state: &mut ColorPickerState,
    height: f32,
    t: &Tokens,
) -> (bool, bool) {
    let w = responsive_popover_width(ui);
    let (changed, dragging) =
        paint_sv_square_picker_with_drag(ui, Vec2::new(w, height), &mut state.hsv, t);
    if changed {
        state.hex_draft = format_hex_draft(state.current_color());
    }
    (changed, dragging)
}

fn draw_hue_bar(ui: &mut egui::Ui, state: &mut ColorPickerState, t: &Tokens) -> (bool, bool) {
    let w = responsive_popover_width(ui);
    let (changed, dragging) = paint_hue_bar_picker_with_drag(
        ui,
        Vec2::new(w, HUE_BAR_HEIGHT),
        false,
        &mut state.hsv[0],
        t,
    );
    if changed {
        // Boost low saturation/brightness so picking a hue from Black or Grey gives a vivid color.
        let was_dark = state.hsv[2] < 0.35;
        if was_dark || state.hsv[1] < 0.35 {
            state.hsv[1] = state.hsv[1].max(0.88);
        }
        if state.hsv[2] < 0.45 {
            state.hsv[2] = 0.95;
        }
        state.hex_draft = format_hex_draft(state.current_color());
    }
    (changed, dragging)
}

fn draw_alpha_row(ui: &mut egui::Ui, state: &mut ColorPickerState, t: &Tokens) -> (bool, bool) {
    let mut changed = false;
    let mut dragging = false;
    let rgb = Color::from_hsv(state.hsv[0], state.hsv[1], state.hsv[2], 1.0);
    let [r, g, b, _] = rgb.to_rgba8();
    let row_w = responsive_popover_width(ui);
    let alpha_bar_w = if row_w >= POPOVER_WIDTH - 0.5 {
        ALPHA_BAR_WIDTH
    } else {
        (row_w - (POPOVER_WIDTH - ALPHA_BAR_WIDTH)).max(80.0)
    };

    ui.horizontal(|ui| {
        ui.set_width(row_w);
        ui.set_height(24.0);
        ui.spacing_mut().item_spacing.x = 8.0;

        let (alloc_rect, bar_resp) =
            ui.allocate_exact_size(Vec2::new(alpha_bar_w, 24.0), Sense::click_and_drag());
        let bar_rect = Rect::from_center_size(
            alloc_rect.center(),
            Vec2::new(alpha_bar_w, ALPHA_BAR_HEIGHT),
        );
        if ui.is_rect_visible(bar_rect) {
            let p = ui.painter();
            paint_checkerboard_rect(p, bar_rect, 5.0, t);

            let left_col = Color32::from_rgba_unmultiplied(r, g, b, 0);
            let right_col = Color32::from_rgba_unmultiplied(r, g, b, 255);
            let mut mesh = Mesh::default();
            mesh.vertices.push(Vertex {
                pos: bar_rect.left_top(),
                uv: WHITE_UV,
                color: left_col,
            });
            mesh.vertices.push(Vertex {
                pos: bar_rect.right_top(),
                uv: WHITE_UV,
                color: right_col,
            });
            mesh.vertices.push(Vertex {
                pos: bar_rect.right_bottom(),
                uv: WHITE_UV,
                color: right_col,
            });
            mesh.vertices.push(Vertex {
                pos: bar_rect.left_bottom(),
                uv: WHITE_UV,
                color: left_col,
            });
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            p.add(egui::Shape::mesh(mesh));
            p.rect_stroke(
                bar_rect,
                CornerRadius::same(4),
                Stroke::new(1.0, t.surface_rim()),
                StrokeKind::Inside,
            );

            let clamped_a = if state.alpha.is_finite() {
                state.alpha.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let ax = egui::lerp(bar_rect.left()..=bar_rect.right(), clamped_a);
            let marker = Rect::from_center_size(
                pos2(ax, bar_rect.center().y),
                Vec2::new(6.0, bar_rect.height() + 2.0),
            );
            p.rect_filled(marker, CornerRadius::same(2), Color32::WHITE);
            p.rect_stroke(
                marker,
                CornerRadius::same(2),
                Stroke::new(1.2, t.text),
                StrokeKind::Outside,
            );
        }

        if bar_resp.dragged() {
            dragging = true;
        }
        if (bar_resp.clicked() || bar_resp.dragged())
            && let Some(pos) = bar_resp.interact_pointer_pos()
        {
            let frac = ((pos.x - bar_rect.left()) / bar_rect.width().max(1.0)).clamp(0.0, 1.0);
            let quantized = ((frac * 100.0).round() / 100.0).clamp(0.0, 1.0);
            if (quantized - state.alpha).abs() > 1e-4 {
                state.alpha = quantized;
                state.hex_draft = format_hex_draft(state.current_color());
                changed = true;
            }
        }
        bar_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Opacity (0%–100%) — drag or click to adjust color transparency");

        let mut pct = if state.alpha.is_finite() {
            (state.alpha.clamp(0.0, 1.0) * 100.0).round()
        } else {
            100.0
        };
        let pct_resp = ui.add_sized(
            [48.0, 22.0],
            egui::DragValue::new(&mut pct)
                .range(0.0..=100.0)
                .fixed_decimals(0)
                .suffix("%")
                .speed(1.0),
        );
        if pct_resp.dragged() {
            dragging = true;
        }
        if pct_resp.changed() && pct.is_finite() {
            let next_alpha = (pct.clamp(0.0, 100.0) / 100.0).clamp(0.0, 1.0);
            if (next_alpha - state.alpha).abs() > 1e-4 {
                state.alpha = next_alpha;
                state.hex_draft = format_hex_draft(state.current_color());
                changed = true;
            }
        }
        pct_resp.on_hover_text(
            "Opacity percentage (0%–100%) — double-click to type or drag to adjust transparency",
        );
    });
    (changed, dragging)
}

fn draw_preview_and_hex_row(ui: &mut egui::Ui, state: &mut ColorPickerState, t: &Tokens) -> bool {
    let mut changed = false;
    let current = state.current_color();
    let [r, g, b, a] = current.to_rgba8();

    ui.horizontal(|ui| {
        ui.set_height(26.0);
        let (preview_rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 26.0), Sense::hover());
        paint_checkerboard_rect(ui.painter(), preview_rect, 5.0, t);
        ui.painter()
            .rect_filled(preview_rect, CornerRadius::same(5), to_color32(current));
        ui.painter().rect_stroke(
            preview_rect,
            CornerRadius::same(5),
            Stroke::new(1.0, t.surface_rim()),
            StrokeKind::Inside,
        );

        crate::theme::studio_row_label(
            ui,
            RichText::new("Hex").size(11.5).color(t.text_muted),
            26.0,
        );
        let hex_resp = ui.add_sized(
            [86.0, 26.0],
            egui::TextEdit::singleline(&mut state.hex_draft)
                .id(ui.make_persistent_id("color_picker_hex_input"))
                .desired_width(82.0)
                .char_limit(9)
                .font(egui::TextStyle::Monospace)
                .margin(egui::Margin::symmetric(6, 2))
                .align(egui::Align2::LEFT_CENTER),
        );
        crate::record_text_edit_snapshot(ui.ctx(), &hex_resp, &state.hex_draft, false, false);
        if hex_resp.changed()
            && let Some(parsed) = Color::from_hex(state.hex_draft.trim())
        {
            let clean = parsed.sanitized();
            state.hsv = clean.to_hsv();
            state.alpha = clean.a;
            changed = true;
        }
        if hex_resp.lost_focus() {
            if Color::from_hex(state.hex_draft.trim()).is_none() {
                crate::motion::trigger_reject_shake(ui.ctx(), hex_resp.id);
            }
            state.hex_draft = format_hex_draft(state.current_color());
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            crate::theme::studio_row_label(
                ui,
                RichText::new(format!("{r},{g},{b},{a}"))
                    .size(10.5)
                    .monospace()
                    .color(t.text_muted),
                26.0,
            );
        });
    });
    changed
}

fn paint_editor_swatch(
    ui: &mut egui::Ui,
    color: Color,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let center = rect.center();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let sel_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);
        let ring_t = sel_t.max(hov_t * 0.5);
        if ring_t > 0.01 {
            let ring_color =
                crate::motion::lerp_color(t.text_muted.gamma_multiply(0.5), t.accent, sel_t)
                    .gamma_multiply(ring_t);
            crate::toolbar::paint_aa_ring(
                p,
                center,
                crate::motion::lerp_f32(8.8, 9.5, sel_t),
                crate::motion::lerp_f32(1.2, 1.75, sel_t),
                ring_color,
            );
        }
        let clean = color.sanitized();
        if clean.a < 0.99 {
            paint_checkerboard_circle(p, center, 7.2, t);
        }
        crate::toolbar::paint_aa_disc(p, center, 7.2, to_color32(clean));
        let rim = if t.is_dark {
            Color32::from_white_alpha(48)
        } else {
            Color32::from_black_alpha(36)
        };
        crate::toolbar::paint_aa_ring(p, center, 7.2, 1.0, rim);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn paint_add_swatch_cell(ui: &mut egui::Ui, t: &Tokens) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (shake_x, reject_t) =
            crate::motion::step_reject_shake(ui.ctx(), resp.id).unwrap_or((0.0, 0.0));
        let center = rect.center() + Vec2::new(shake_x, 0.0);
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let base_fill = crate::motion::lerp_color(t.panel_bg, t.border.gamma_multiply(0.45), hov_t);
        let base_stroke = crate::motion::lerp_color(t.border, t.text_muted, hov_t);
        let base_icon = crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hov_t);
        let (fill, stroke_c, icon_c) =
            crate::motion::lerp_reject_colors(base_fill, base_stroke, base_icon, t, reject_t);
        crate::toolbar::paint_aa_disc(p, center, 8.5, fill);
        crate::toolbar::paint_aa_ring(p, center, 8.5, 1.05, stroke_c);
        paint_icon(
            p,
            Rect::from_center_size(center, Vec2::splat(11.0)),
            Icon::Plus,
            icon_c,
        );
    }
    resp
}

fn draw_danger_button(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    label: &str,
    filled: bool,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let fg = if !enabled {
        t.text_muted.gamma_multiply(0.55)
    } else {
        t.danger_fg
    };
    let galley = crate::theme::layout_button_label(ui.painter(), label, 12.5, fg);
    let icon_w = if icon.is_some() { 14.5 + 5.5 } else { 0.0 };
    let width = (12.0 + icon_w + galley.size().x + 12.0).max(30.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), sense);
    if ui.is_rect_visible(rect) {
        let hov_t = if enabled {
            crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered())
        } else {
            0.0
        };
        let press_t = if enabled {
            crate::motion::press_factor(
                ui.ctx(),
                resp.id.with("prs"),
                resp.is_pointer_button_down_on(),
            )
        } else {
            0.0
        };
        let mut fill = if !enabled {
            t.secondary_btn_disabled_bg()
        } else if filled {
            crate::motion::lerp_color(t.danger_bg, t.danger_border.gamma_multiply(0.45), hov_t)
        } else {
            crate::motion::lerp_color(t.secondary_btn_bg(), t.danger_bg, hov_t)
        };
        if press_t > 0.001 {
            fill =
                crate::motion::lerp_color(fill, t.danger_fg.gamma_multiply(0.18), press_t * 0.45);
        }
        let border = if !enabled {
            t.hairline()
        } else if filled || hov_t > 0.05 {
            t.danger_border
        } else {
            t.control_border()
        };
        let draw_rect = rect.shrink(0.45 * press_t);
        let elev_scale = if enabled {
            (1.0 - press_t * 0.85).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let p = ui.painter();
        crate::squircle::paint_squircle_surface(
            p,
            draw_rect,
            crate::squircle::SquircleSurface {
                fill,
                stroke: Stroke::new(1.0, border),
                corner_radius: 9,
                shadow: (elev_scale > 0.02).then(|| t.button_shadow(elev_scale)),
            },
        );
        let mut cursor_x = draw_rect.left() + 12.0;
        if let Some(ic) = icon {
            let ic_rect = Rect::from_center_size(
                pos2(cursor_x + 7.25, draw_rect.center().y),
                Vec2::splat(14.5),
            );
            paint_icon(p, ic_rect, ic, fg);
            cursor_x += 20.0;
        }
        p.galley_with_override_text_color(
            egui::emath::GuiRounding::round_ui(pos2(
                cursor_x,
                draw_rect.center().y - galley.size().y * 0.5,
            )),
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

fn flush_pending_color_persist(app: &mut PaperCraftApp) {
    if !app.view.color_picker.drag_needs_persist {
        return;
    }
    app.view.color_picker.drag_needs_persist = false;
    app.view.color_picker.drag_history_recorded = false;
    let target = app.view.color_picker.target;
    let picked = app.view.color_picker.current_color();
    match &app.view.color_picker.mode {
        ColorPopoverMode::Wildcard => {
            let _ = app.session.execute(
                "palette.setWildcard",
                &json!({
                    "target": palette_target_str(target),
                    "color": picked,
                    "apply_to_pen": false,
                    "persist": true,
                }),
            );
        }
        ColorPopoverMode::EditSwatch {
            preset_id,
            slot_index,
        } => {
            let _ = app.session.execute(
                "palette.setColor",
                &json!({
                    "preset_id": preset_id,
                    "target": palette_target_str(target),
                    "index": slot_index,
                    "color": picked,
                    "apply_to_pen": false,
                    "persist": true,
                }),
            );
        }
        ColorPopoverMode::PaletteEditor {
            preset_id,
            selected_slot,
            ..
        } => {
            let _ = app.session.execute(
                "palette.setColor",
                &json!({
                    "preset_id": preset_id,
                    "target": palette_target_str(target),
                    "index": selected_slot,
                    "color": picked,
                    "apply_to_pen": false,
                    "persist": true,
                }),
            );
        }
        ColorPopoverMode::LaserWildcard | ColorPopoverMode::Palettes => {}
    }
}

fn apply_color_to_target(app: &mut PaperCraftApp, color: Color) {
    apply_color_to_target_with_history(app, color, true);
}

fn apply_color_to_target_with_history(app: &mut PaperCraftApp, color: Color, record_history: bool) {
    if crate::toolbar::is_page_space_color_context(app) {
        crate::toolbar::apply_page_space_color_from_dock_with_history(app, color, record_history);
        return;
    }
    if crate::toolbar::is_sticky_note_color_context(app) {
        crate::toolbar::apply_sticky_note_color_from_dock_with_history(app, color, record_history);
        return;
    }
    if app.view.text_insert_mode || app.view.text_editing {
        crate::toolbar::apply_draft_text_color(app, color);
        return;
    }
    if crate::toolbar::is_shape_color_context(app) {
        if !app.view.shape_insert_mode || app.view.color_picker.target == PaletteTarget::Ink {
            crate::toolbar::apply_shape_color_from_dock_with_history(
                app,
                Some(color),
                record_history,
            );
        }
        return;
    }
    if app.session.active_tool == ToolKind::Select {
        if app.view.selected_objects.len() > 1 {
            let targets = crate::toolbar::selected_targets_json(&app.view.selected_objects);
            let _ = app.session.execute(
                "selection.update",
                &json!({ "targets": targets, "color": color, "record_history": record_history }),
            );
            return;
        }
        let Some(selected) = app.view.selected_object else {
            return;
        };
        let _ = match selected {
            crate::SelectedObject::Stroke(id) => app.session.execute(
                "stroke.update",
                &json!({ "id": id.0, "color": color, "record_history": record_history }),
            ),
            crate::SelectedObject::Shape(index) => app.session.execute(
                "shape.update",
                &json!({ "index": index, "color": color, "record_history": record_history }),
            ),
            crate::SelectedObject::Text(index) => app.session.execute(
                "text.update",
                &json!({ "index": index, "color": color, "record_history": record_history }),
            ),
            crate::SelectedObject::Image(index) => {
                if app
                    .session
                    .doc
                    .images
                    .get(index)
                    .is_some_and(|im| im.is_math())
                {
                    app.session.execute(
                        "math.update",
                        &json!({ "index": index, "color": color, "record_history": record_history }),
                    )
                } else {
                    Ok(serde_json::Value::Null)
                }
            }
        };
        return;
    }
    let ToolKind::Pen(active_kind) = app.session.active_tool else {
        return;
    };
    if PaletteTarget::for_pen(active_kind) != app.view.color_picker.target {
        return;
    }
    let _ = app.session.execute(
        "pen.setSettings",
        &json!({
            "kind": active_kind,
            "color": color,
        }),
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn color_picker_renders_popover_updates_palette_and_closes_on_escape() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        let created = app
            .session
            .execute(
                "palette.savePreset",
                &json!({
                    "name": "Editable Group",
                    "copy_from_active": true,
                    "select": true,
                }),
            )
            .unwrap();
        let preset_id = created["id"].as_str().unwrap().to_string();

        let custom = Color::from_hex("#3366CC").unwrap();
        let anchor = Rect::from_min_size(pos2(500.0, 12.0), Vec2::splat(24.0));
        app.view.color_picker.open_edit_swatch(
            PaletteTarget::Ink,
            preset_id.clone(),
            2,
            custom,
            anchor,
        );
        assert!(app.view.color_picker.open);
        assert_eq!(app.view.color_picker.hex_draft, "#3366CC");

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            show_popover(&mut app, ui);
        });
        assert!(!out.shapes.is_empty());
        out.drop_without_applying_deltas();

        // Update palette slot #2 via engine command just as EditSwatch mode does.
        let edited = Color::from_hex("#CC4422").unwrap();
        app.view.color_picker.sync_from_color(edited);
        app.session
            .execute(
                "palette.setColor",
                &json!({
                    "preset_id": preset_id,
                    "target": "ink",
                    "index": 2,
                    "color_hex": app.view.color_picker.current_color().to_hex(),
                    "apply_to_pen": true,
                }),
            )
            .unwrap();
        assert_eq!(app.session.prefs.ink_palette[2].to_hex(), "#CC4422");
        assert_eq!(app.session.active_pen().color.to_hex(), "#CC4422");

        // Pressing Escape dismisses the popover cleanly.
        let esc_raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 800.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let out = ctx.run_ui(esc_raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            show_popover(&mut app, ui);
        });
        out.drop_without_applying_deltas();
        assert!(!app.view.color_picker.open);
    }

    #[test]
    fn color_picker_renders_three_defaults_and_supports_create_rename_and_delete() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        let anchor = Rect::from_min_size(pos2(500.0, 12.0), Vec2::splat(24.0));
        let ink = app.session.active_pen().color;
        app.view
            .color_picker
            .open_palettes(PenKind::FountainPen, ink, anchor);

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let texts = collect_picker_texts(&shapes);
        for expected in [
            "Built-in",
            "My Palettes",
            "Classic",
            "Pastel",
            "Earth Tones",
            "New Palette",
        ] {
            assert!(
                texts.contains(expected),
                "expected {expected:?} in Palettes mode: {texts}"
            );
        }

        // Create a new custom preset and render switched state cleanly.
        let created = app
            .session
            .execute(
                "palette.savePreset",
                &json!({ "name": "Studio Neon", "seed_color_hex": "#FF3366", "select": true }),
            )
            .unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        assert_eq!(app.session.prefs.palette_presets.len(), 4);
        assert_eq!(app.session.prefs.ink_palette.len(), 1);

        let mut shapes2 = Vec::new();
        for _ in 0..2 {
            time += 0.05;
            shapes2 = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let texts2 = collect_picker_texts(&shapes2);
        assert!(texts2.contains("Studio Neon"), "got: {texts2}");

        // Edit (rename) custom preset and delete it cleanly while built-in 3 remain.
        app.session
            .execute(
                "palette.savePreset",
                &json!({ "id": id, "name": "Renamed Group" }),
            )
            .unwrap();
        assert_eq!(
            app.session.prefs.active_palette().unwrap().name,
            "Renamed Group"
        );
        app.session
            .execute("palette.deletePreset", &json!({ "id": id }))
            .unwrap();
        assert_eq!(app.session.prefs.palette_presets.len(), 3);
    }

    fn find_picker_text_center(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Pos2> {
        fn visit(shape: &egui::epaint::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.text().contains(needle) => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::epaint::Shape::Vec(children) => {
                    children.iter().find_map(|child| visit(child, needle))
                }
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    fn collect_picker_texts(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn visit(shape: &egui::epaint::Shape, out: &mut String) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    out.push_str(text.galley.text());
                    out.push('\n');
                }
                egui::epaint::Shape::Vec(children) => {
                    for child in children {
                        visit(child, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = String::new();
        for c in shapes {
            visit(&c.shape, &mut out);
        }
        out
    }

    #[test]
    fn preview_and_hex_row_aligns_label_hex_input_and_rgb() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut state = ColorPickerState {
            hsv: Color::from_hex("#2563EB")
                .unwrap_or(Color::BLACK)
                .with_alpha(1.0)
                .to_hsv(),
            hex_draft: "#2563EB".to_string(),
            ..Default::default()
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(400.0, 200.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            let _ = draw_preview_and_hex_row(ui, &mut state, &t);
        });
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();

        let ys: Vec<f32> = ["Hex", "#2563EB", "37,99,235"]
            .iter()
            .map(|needle| {
                find_picker_text_center(&shapes, needle)
                    .map(|p| p.y)
                    .unwrap_or_else(|| panic!("expected color picker row text {needle:?}"))
            })
            .collect();
        let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_y - min_y <= 1.5,
            "Hex label, hex input, and RGB readout should align vertically: {ys:?}"
        );
    }

    fn step_popover_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(time),
                predicted_dt: 0.04,
                events,
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                show_popover(app, ui);
            },
        );
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn click_popover_point(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        pos: egui::Pos2,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for pressed in [true, false] {
            *time += 0.04;
            shapes = step_popover_frame(
                ctx,
                app,
                *time,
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
        shapes
    }

    #[test]
    fn dragging_hue_bar_from_black_boosts_saturation_and_value_to_vivid() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let black = papercraft_color::INK_PALETTE[0].color;
        let mut state = ColorPickerState::default();
        state.sync_from_color(black);

        let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(400.0, 120.0));
        let mut hue_rect = Rect::NOTHING;
        let mut time = 0.0_f64;
        for _ in 0..3 {
            time += 0.05;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    egui::Area::new(ui.make_persistent_id("test_hue_area"))
                        .fade_in(false)
                        .fixed_pos(pos2(10.0, 10.0))
                        .show(ui.ctx(), |ui| {
                            let _ = draw_hue_bar(ui, &mut state, &t);
                            hue_rect = ui.min_rect();
                        });
                },
            );
            out.drop_without_applying_deltas();
        }

        // Click near cyan-green center of the hue bar.
        let click_pos = pos2(
            hue_rect.left() + hue_rect.width() * 0.55,
            hue_rect.center().y,
        );
        let mut changed = false;
        for pressed in [true, false] {
            time += 0.04;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    egui::Area::new(ui.make_persistent_id("test_hue_area"))
                        .fade_in(false)
                        .fixed_pos(pos2(10.0, 10.0))
                        .show(ui.ctx(), |ui| {
                            changed |= draw_hue_bar(ui, &mut state, &t).0;
                        });
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(changed);
        assert!(
            state.hsv[1] >= 0.80 && state.hsv[2] >= 0.90,
            "picking hue from Ink Black should yield vivid SV, got {:?}",
            state.hsv
        );
    }

    #[test]
    fn wildcard_picker_shows_only_color_picker_and_persists_without_mutating_presets() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        let original_classic = app.session.prefs.ink_palette.clone();
        let initial_hl_wildcard = app.session.prefs.wildcard_highlighter;

        let anchor = Rect::from_min_size(pos2(500.0, 12.0), Vec2::splat(24.0));
        let black = papercraft_color::INK_PALETTE[0].color;
        app.view
            .color_picker
            .open_wildcard(PenKind::FountainPen, black, anchor);

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let texts = collect_picker_texts(&shapes);
        assert!(texts.contains("Custom Color"));
        for forbidden in [
            "Built-in",
            "My Palettes",
            "Classic",
            "Pastel",
            "New Palette",
        ] {
            assert!(
                !texts.contains(forbidden),
                "wildcard mode must not render palette UI ({forbidden}): {texts}"
            );
        }

        let sv_rect = shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Mesh(m) => {
                    let mut r = Rect::NOTHING;
                    for v in &m.vertices {
                        r.extend_with(v.pos);
                    }
                    if r.height() >= 100.0 { Some(r) } else { None }
                }
                _ => None,
            })
            .next()
            .expect("SV square mesh in color picker");

        let vivid_pos = pos2(sv_rect.right() - 12.0, sv_rect.top() + 12.0);
        let _ = click_popover_point(&ctx, &mut app, &mut time, vivid_pos);

        let picked = app.session.active_pen().color;
        assert_ne!(picked, black);
        assert_eq!(app.session.prefs.ink_palette, original_classic);
        assert_eq!(app.session.prefs.wildcard_ink, picked);
        assert_eq!(app.session.prefs.wildcard_highlighter, initial_hl_wildcard);
    }

    #[test]
    fn clicking_preset_chip_selects_preset_and_applies_first_color() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        let anchor = Rect::from_min_size(pos2(500.0, 12.0), Vec2::splat(24.0));
        let black = papercraft_color::INK_PALETTE[0].color;
        app.view
            .color_picker
            .open_palettes(PenKind::FountainPen, black, anchor);

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let pastel_pos =
            find_picker_text_center(&shapes, "Pastel").expect("Pastel palette row in picker");
        let _ = click_popover_point(&ctx, &mut app, &mut time, pastel_pos);

        assert_eq!(
            app.session.prefs.active_palette_id,
            papercraft_doc::BUILTIN_PALETTE_PASTEL_ID
        );
        assert_eq!(
            app.session.active_pen().color,
            papercraft_color::PASTEL_INK_PALETTE[0].color
        );
    }

    #[test]
    fn palettes_new_button_enters_editor_adds_swatch_renames_and_deletes_with_confirmation() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        let anchor = Rect::from_min_size(pos2(500.0, 12.0), Vec2::splat(24.0));
        let ink = app.session.active_pen().color;
        app.view
            .color_picker
            .open_palettes(PenKind::FountainPen, ink, anchor);

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }

        let new_btn = find_picker_text_center(&shapes, "New Palette").expect("New Palette button");
        let _ = click_popover_point(&ctx, &mut app, &mut time, new_btn);
        assert!(matches!(
            app.view.color_picker.mode,
            ColorPopoverMode::PaletteEditor { .. }
        ));
        assert_eq!(app.session.prefs.palette_presets.len(), 4);
        let created_id = app.session.prefs.active_palette_id.clone();

        // Step frames so PaletteEditor renders cleanly.
        for _ in 0..3 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        assert!(collect_picker_texts(&shapes).contains("Ink Swatches (1/12)"));

        // Click the trailing '+' swatch cell to add a second swatch.
        fn find_circle_center_with_radius(
            shapes: &[egui::epaint::ClippedShape],
            target_r: f32,
        ) -> Option<egui::Pos2> {
            fn visit(shape: &egui::epaint::Shape, target_r: f32) -> Option<egui::Pos2> {
                match shape {
                    egui::epaint::Shape::Circle(c) if (c.radius - target_r).abs() < 0.05 => {
                        Some(c.center)
                    }
                    egui::epaint::Shape::Mesh(m)
                        if m.vertices.len() == 129 && m.indices.len() == 64 * 9 =>
                    {
                        let center = m.vertices[0].pos;
                        let r_mid = 0.5
                            * (m.vertices[1].pos.distance(center)
                                + m.vertices[2].pos.distance(center));
                        ((r_mid - target_r).abs() < 0.15).then_some(center)
                    }
                    egui::epaint::Shape::Vec(children) => {
                        children.iter().find_map(|child| visit(child, target_r))
                    }
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, target_r))
        }
        let add_cell_pos = find_circle_center_with_radius(&shapes, 8.5)
            .expect("Add swatch circle cell in PaletteEditor");
        let _ = click_popover_point(&ctx, &mut app, &mut time, add_cell_pos);
        for _ in 0..2 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        assert_eq!(app.session.prefs.ink_palette.len(), 2);
        assert!(collect_picker_texts(&shapes).contains("Ink Swatches (2/12)"));

        // Rename via draft + losing focus (commit_palette_name_draft).
        app.view.color_picker.preset_name_draft = "Chemistry".to_string();
        commit_palette_name_draft(&mut app);
        assert_eq!(
            app.session.prefs.palette_by_id(&created_id).unwrap().name,
            "Chemistry"
        );

        // Click Delete Palette -> enters confirmation; Escape cancels confirmation without closing.
        let del_btn =
            find_picker_text_center(&shapes, "Delete Palette").expect("Delete Palette button");
        let _ = click_popover_point(&ctx, &mut app, &mut time, del_btn);
        assert!(matches!(
            app.view.color_picker.mode,
            ColorPopoverMode::PaletteEditor {
                confirm_delete: true,
                ..
            }
        ));
        for _ in 0..2 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        assert!(collect_picker_texts(&shapes).contains("Delete palette?"));

        time += 0.04;
        let _ = step_popover_frame(
            &ctx,
            &mut app,
            time,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.view.color_picker.open);
        assert!(matches!(
            app.view.color_picker.mode,
            ColorPopoverMode::PaletteEditor {
                confirm_delete: false,
                ..
            }
        ));
        for _ in 0..2 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }

        // Click Delete Palette -> Confirm deletes custom palette and returns to Palettes mode.
        let del_btn =
            find_picker_text_center(&shapes, "Delete Palette").expect("Delete Palette button");
        let _ = click_popover_point(&ctx, &mut app, &mut time, del_btn);
        for _ in 0..2 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let confirm_btn = find_picker_text_center(&shapes, "Confirm").expect("Confirm button");
        let _ = click_popover_point(&ctx, &mut app, &mut time, confirm_btn);

        assert!(matches!(
            app.view.color_picker.mode,
            ColorPopoverMode::Palettes
        ));
        assert_eq!(app.session.prefs.palette_presets.len(), 3);
        assert!(app.session.prefs.palette_by_id(&created_id).is_none());
    }

    #[test]
    fn alpha_bar_and_hex8_preserve_opacity_in_wildcard_edit_swatch_and_palette_editor() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        let initial = Color::from_rgba8(0x28, 0x66, 0xE8, 255);
        let anchor = Rect::from_min_size(pos2(500.0, 12.0), Vec2::splat(24.0));
        app.view
            .color_picker
            .open_wildcard(PenKind::FountainPen, initial, anchor);

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }

        // Locate the alpha gradient bar mesh (horizontal 288px bar below hue bar, width 232px).
        let alpha_rect = shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Mesh(m) => {
                    let mut r = Rect::NOTHING;
                    for v in &m.vertices {
                        r.extend_with(v.pos);
                    }
                    if (r.width() - ALPHA_BAR_WIDTH).abs() < 2.0
                        && (r.height() - ALPHA_BAR_HEIGHT).abs() < 2.0
                    {
                        Some(r)
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .next()
            .expect("alpha gradient mesh in wildcard popover");

        // Click near 25% along the alpha bar.
        let click_alpha = pos2(
            alpha_rect.left() + alpha_rect.width() * 0.25,
            alpha_rect.center().y,
        );
        let _ = click_popover_point(&ctx, &mut app, &mut time, click_alpha);
        assert!(
            (app.view.color_picker.alpha - 0.25).abs() < 0.02,
            "expected alpha ~0.25, got {}",
            app.view.color_picker.alpha
        );
        assert!(
            (app.session.prefs.wildcard_ink.a - 0.25).abs() < 0.02
                && (app.session.active_pen().color.a - 0.25).abs() < 0.02
        );
        assert!(app.view.color_picker.hex_draft.ends_with("40"));

        // Verify EditSwatch and PaletteEditor preserve alpha when editing swatches.
        let created = app
            .session
            .execute(
                "palette.savePreset",
                &json!({ "name": "Alpha Edits", "seed_color_hex": "#2866E880", "select": true }),
            )
            .unwrap();
        let pid = created["id"].as_str().unwrap().to_string();
        assert_eq!(app.session.prefs.ink_palette[0].to_hex_rgba(), "#2866E880");

        app.view.color_picker.open_edit_swatch(
            PaletteTarget::Ink,
            pid.clone(),
            0,
            app.session.prefs.ink_palette[0],
            anchor,
        );
        assert!((app.view.color_picker.alpha - 128.0 / 255.0).abs() < 0.02);
        assert_eq!(app.view.color_picker.hex_draft, "#2866E880");

        for _ in 0..3 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let alpha_rect_sw = shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Mesh(m) => {
                    let mut r = Rect::NOTHING;
                    for v in &m.vertices {
                        r.extend_with(v.pos);
                    }
                    if (r.width() - ALPHA_BAR_WIDTH).abs() < 2.0
                        && (r.height() - ALPHA_BAR_HEIGHT).abs() < 2.0
                    {
                        Some(r)
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .next()
            .expect("alpha gradient mesh in EditSwatch popover");
        let click_half = pos2(
            alpha_rect_sw.left() + alpha_rect_sw.width() * 0.40,
            alpha_rect_sw.center().y,
        );
        let _ = click_popover_point(&ctx, &mut app, &mut time, click_half);
        assert!(
            (app.session.prefs.ink_palette[0].a - 0.40).abs() < 0.02,
            "EditSwatch should persist alpha to custom palette"
        );

        // Open PaletteEditor and ensure alpha row is rendered and functional too.
        app.view.color_picker.preset_name_draft = "Alpha Edits".to_string();
        app.view.color_picker.mode = ColorPopoverMode::PaletteEditor {
            preset_id: pid,
            selected_slot: 0,
            confirm_delete: false,
        };
        for _ in 0..3 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let editor_texts = collect_picker_texts(&shapes);
        assert!(
            editor_texts.contains("40\n%") || editor_texts.contains("40%"),
            "expected 40% DragValue in PaletteEditor: {editor_texts}"
        );
    }

    #[test]
    fn draw_alpha_row_accepts_percentage_drag_and_hex8_roundtrip() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut state = ColorPickerState::default();
        state.sync_from_color(Color::from_rgba8(0x25, 0x63, 0xEB, 255));
        assert_eq!(state.hex_draft, "#2563EB");

        state.hex_draft = "#2563EB80".to_string();
        let parsed = Color::from_hex(&state.hex_draft).unwrap();
        state.sync_from_color(parsed);
        assert_eq!(state.hex_draft, "#2563EB80");
        assert!((state.alpha - 128.0 / 255.0).abs() < 0.01);

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(400.0, 200.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            let _ = draw_alpha_row(ui, &mut state, &t);
            let _ = draw_preview_and_hex_row(ui, &mut state, &t);
        });
        let texts = collect_picker_texts(&out.shapes);
        out.drop_without_applying_deltas();
        assert!(
            texts.contains("50\n%") || texts.contains("50%"),
            "expected 50% DragValue in alpha row: {texts}"
        );
        assert!(
            texts.contains("37,99,235,128"),
            "expected RGBA readout: {texts}"
        );
    }

    #[test]
    fn palettes_limit_and_duplicate_rename_trigger_shake_feedback() {
        let mut app = PaperCraftApp::default();
        let presets_before = app.session.prefs.palette_presets.len();
        for idx in presets_before..MAX_PALETTE_PRESETS {
            app.session
                .execute(
                    "palette.savePreset",
                    &json!({ "name": format!("Custom {}", idx + 1), "seed_color_hex": "#2563EB" }),
                )
                .unwrap();
        }
        assert_eq!(app.session.prefs.palette_presets.len(), MAX_PALETTE_PRESETS);

        crate::open_notebook_in_editor(&mut app, 0);
        let anchor = Rect::from_min_size(pos2(500.0, 12.0), Vec2::splat(24.0));
        let ink = app.session.active_pen().color;
        app.view
            .color_picker
            .open_palettes(PenKind::FountainPen, ink, anchor);
        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.05;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let new_btn_0 =
            find_picker_text_center(&shapes, "New Palette").expect("New Palette button");
        let _ = click_popover_point(&ctx, &mut app, &mut time, new_btn_0);
        assert_eq!(app.session.prefs.palette_presets.len(), MAX_PALETTE_PRESETS);
        assert!(matches!(
            app.view.color_picker.mode,
            ColorPopoverMode::Palettes
        ));
        time += 0.03;
        let shapes_shake = step_popover_frame(&ctx, &mut app, time, Vec::new());
        let new_btn_shake =
            find_picker_text_center(&shapes_shake, "New Palette").expect("shaking New Palette");
        assert!(
            (new_btn_shake.x - new_btn_0.x).abs() > 0.25,
            "expected New Palette label to shake horizontally: before={} after={}",
            new_btn_0.x,
            new_btn_shake.x
        );
        for _ in 0..16 {
            time += 0.04;
            shapes = step_popover_frame(&ctx, &mut app, time, Vec::new());
        }
        let new_btn_settled =
            find_picker_text_center(&shapes, "New Palette").expect("settled New Palette");
        assert!((new_btn_settled.x - new_btn_0.x).abs() < 0.05);

        // Duplicate palette rename is rejected without losing the existing palette name.
        let edit_id = app.session.prefs.palette_presets.last().unwrap().id.clone();
        let orig_name = app
            .session
            .prefs
            .palette_presets
            .last()
            .unwrap()
            .name
            .clone();
        app.view.color_picker.mode = ColorPopoverMode::PaletteEditor {
            preset_id: edit_id.clone(),
            selected_slot: 0,
            confirm_delete: false,
        };
        app.view.color_picker.preset_name_draft = "Classic".to_string();
        assert!(!commit_palette_name_draft(&mut app));
        assert_eq!(app.view.color_picker.preset_name_draft, orig_name);
        assert_eq!(
            app.session.prefs.palette_by_id(&edit_id).unwrap().name,
            orig_name
        );
    }

    #[test]
    fn picker_recolors_selected_math_equation_and_ignores_raster_image() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        let initial = Color::from_rgba8(15, 23, 42, 255);
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"a^2 + b^2 = c^2",
                    "color": initial,
                    "display_mode": true,
                    "center_x": 300.0,
                    "center_y": 240.0,
                }),
            )
            .expect("insert math");

        let tiny_png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        app.session
            .execute(
                "image.insert",
                &json!({
                    "bytes": tiny_png.as_slice(),
                    "x": 100.0,
                    "y": 100.0,
                    "width": 60.0,
                    "height": 60.0,
                }),
            )
            .expect("insert raster png");

        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Select" }));
        app.view.selected_object = Some(crate::SelectedObject::Image(0));
        app.view.selected_objects = vec![crate::SelectedObject::Image(0)];

        let red = Color::from_rgba8(220, 38, 38, 255);
        apply_color_to_target_with_history(&mut app, red, true);
        let updated = &app.session.doc.images[0];
        assert_eq!(
            updated.math_equation().unwrap().color.to_rgba8(),
            red.to_rgba8()
        );
        let svg_text = std::str::from_utf8(&updated.svg_bytes).unwrap();
        assert!(svg_text.contains("rgb(220,38,38)"));

        let raster_before = app.session.doc.images[1].png_bytes.clone();
        app.view.selected_object = Some(crate::SelectedObject::Image(1));
        app.view.selected_objects = vec![crate::SelectedObject::Image(1)];
        apply_color_to_target_with_history(&mut app, Color::from_rgba8(37, 99, 235, 255), true);
        assert!(app.session.doc.images[1].math_equation().is_none());
        assert_eq!(app.session.doc.images[1].png_bytes, raster_before);
    }
}

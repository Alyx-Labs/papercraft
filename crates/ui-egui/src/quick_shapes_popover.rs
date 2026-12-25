//! Optional one-tap Quick Shapes popover for placing common geometric shapes straight onto the
//! active page center, immediately selected for moving, resizing, or restyling.

use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use papercraft_color::Color;
use papercraft_doc::{CanvasPageMode, GeometricShape, ShapeKind, ToolbarPosition};
use papercraft_geom::Point;
use serde_json::{Value, json};

use crate::PaperCraftApp;
use crate::icons::{Icon, paint_icon};
use crate::squircle::SquircleFrame;
use crate::theme::Tokens;
use crate::toolbar::{
    effective_shape_insert_border, effective_shape_insert_fill, popover_anchor_pos,
    pressed_outside_popover, show_popover_body,
};

const POPOVER_WIDTH: f32 = 304.0;
const GRID_COLUMNS: usize = 4;
const GRID_GAP: f32 = 6.0;
const TILE_HEIGHT: f32 = 62.0;
const TILE_PREVIEW_HEIGHT: f32 = 30.0;

/// Built-in geometric shape presets shown in the Quick Shapes popover grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum QuickShapePreset {
    Square,
    Rectangle,
    Circle,
    Ellipse,
    Triangle,
    RightTriangle,
    Diamond,
    Pentagon,
    Hexagon,
    Star,
    Line,
    Arrow,
}

impl QuickShapePreset {
    pub(crate) const ALL: &'static [Self] = &[
        Self::Square,
        Self::Rectangle,
        Self::Circle,
        Self::Ellipse,
        Self::Triangle,
        Self::RightTriangle,
        Self::Diamond,
        Self::Pentagon,
        Self::Hexagon,
        Self::Star,
        Self::Line,
        Self::Arrow,
    ];

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Square => "Square",
            Self::Rectangle => "Rectangle",
            Self::Circle => "Circle",
            Self::Ellipse => "Ellipse",
            Self::Triangle => "Triangle",
            Self::RightTriangle => "Right Tri",
            Self::Diamond => "Diamond",
            Self::Pentagon => "Pentagon",
            Self::Hexagon => "Hexagon",
            Self::Star => "Star",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
        }
    }

    #[must_use]
    pub(crate) const fn full_name(self) -> &'static str {
        match self {
            Self::Square => "Square",
            Self::Rectangle => "Rectangle",
            Self::Circle => "Circle",
            Self::Ellipse => "Ellipse",
            Self::Triangle => "Triangle",
            Self::RightTriangle => "Right Triangle",
            Self::Diamond => "Diamond",
            Self::Pentagon => "Pentagon",
            Self::Hexagon => "Hexagon",
            Self::Star => "Star",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
        }
    }

    #[must_use]
    const fn base_size(self) -> (f64, f64) {
        match self {
            Self::Square => (140.0, 140.0),
            Self::Rectangle => (180.0, 120.0),
            Self::Circle => (140.0, 140.0),
            Self::Ellipse => (180.0, 120.0),
            Self::Triangle => (156.0, 136.0),
            Self::RightTriangle => (150.0, 135.0),
            Self::Diamond => (140.0, 140.0),
            Self::Pentagon => (144.0, 144.0),
            Self::Hexagon => (148.0, 148.0),
            Self::Star => (150.0, 150.0),
            Self::Line => (180.0, 0.0),
            Self::Arrow => (180.0, 0.0),
        }
    }

    #[must_use]
    const fn shape_kind(self) -> ShapeKind {
        match self {
            Self::Square | Self::Rectangle => ShapeKind::Rectangle,
            Self::Circle | Self::Ellipse => ShapeKind::Ellipse,
            Self::Triangle => ShapeKind::Triangle,
            Self::RightTriangle | Self::Diamond | Self::Pentagon | Self::Hexagon | Self::Star => {
                ShapeKind::Polygon
            }
            Self::Line => ShapeKind::Line,
            Self::Arrow => ShapeKind::Arrow,
        }
    }

    fn polygon_points(self, left: f64, top: f64, right: f64, bottom: f64) -> Vec<Point> {
        let cx = (left + right) * 0.5;
        let cy = (top + bottom) * 0.5;
        let rx = (right - left) * 0.5;
        let ry = (bottom - top) * 0.5;
        match self {
            Self::RightTriangle => vec![
                Point::new(left, top),
                Point::new(left, bottom),
                Point::new(right, bottom),
            ],
            Self::Diamond => vec![
                Point::new(cx, top),
                Point::new(right, cy),
                Point::new(cx, bottom),
                Point::new(left, cy),
            ],
            Self::Pentagon => center_points_in_box(regular_polygon(cx, cy, rx, ry, 5), cx, cy),
            Self::Hexagon => center_points_in_box(regular_polygon(cx, cy, rx, ry, 6), cx, cy),
            Self::Star => center_points_in_box(
                (0..10)
                    .map(|i| {
                        let angle = -std::f64::consts::FRAC_PI_2
                            + std::f64::consts::TAU * (i as f64) / 10.0;
                        let scale = if i % 2 == 0 { 1.0 } else { 0.44 };
                        Point::new(cx + rx * scale * angle.cos(), cy + ry * scale * angle.sin())
                    })
                    .collect(),
                cx,
                cy,
            ),
            _ => Vec::new(),
        }
    }

    fn geometry_in_box(
        self,
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
        width: f32,
    ) -> GeometricShape {
        let kind = self.shape_kind();
        let (x1, y1, x2, y2) = match self {
            Self::Line | Self::Arrow => {
                let cy = (top + bottom) * 0.5;
                (left, cy, right, cy)
            }
            _ => (left, top, right, bottom),
        };
        let points = if kind == ShapeKind::Polygon {
            self.polygon_points(left, top, right, bottom)
        } else {
            Vec::new()
        };
        GeometricShape {
            kind,
            x1,
            y1,
            x2,
            y2,
            angle_degrees: 0.0,
            curve: 0.0,
            width,
            color: Color::BLACK,
            fill_color: None,
            line_style: papercraft_doc::ShapeLineStyle::Solid,
            points,
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }
        .sanitized()
    }
}

fn regular_polygon(cx: f64, cy: f64, rx: f64, ry: f64, sides: usize) -> Vec<Point> {
    if sides < 3 {
        return Vec::new();
    }
    (0..sides)
        .map(|i| {
            let angle =
                -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64) / (sides as f64);
            Point::new(cx + rx * angle.cos(), cy + ry * angle.sin())
        })
        .collect()
}

/// Shifts a polygon so its bounding-box center aligns with `(cx, cy)` without distorting angles
/// or edge proportions (for example, odd-sided regular polygons and 5-point stars).
fn center_points_in_box(mut points: Vec<Point>, cx: f64, cy: f64) -> Vec<Point> {
    let Some(first) = points.first().copied() else {
        return points;
    };
    let (mut min_x, mut max_x) = (first.x, first.x);
    let (mut min_y, mut max_y) = (first.y, first.y);
    for p in &points {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let dx = cx - (min_x + max_x) * 0.5;
    let dy = cy - (min_y + max_y) * 0.5;
    for p in &mut points {
        p.x += dx;
        p.y += dy;
    }
    points
}

fn clamp_box_to_page(
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    page_w: f64,
    page_h: f64,
) -> (f64, f64, f64, f64) {
    let min_x = if width <= page_w {
        left.clamp(0.0, page_w - width)
    } else {
        left
    };
    let min_y = if height <= page_h {
        top.clamp(0.0, page_h - height)
    } else {
        top
    };
    (min_x, min_y, min_x + width, min_y + height)
}

/// Builds engine `shape.insert` parameters for `preset` centered at `center` using the user's
/// current border/fill/line-style settings.
pub(crate) fn build_shape_insert_params(
    app: &PaperCraftApp,
    preset: QuickShapePreset,
    center: Point,
) -> Value {
    let (base_w, base_h) = preset.base_size();
    let page_w = f64::from(app.session.doc.width);
    let page_h = f64::from(app.session.doc.height);
    let raw_left = center.x - base_w * 0.5;
    let raw_top = center.y - base_h * 0.5;
    let (left, top, right, bottom) =
        if app.session.prefs.canvas_page_mode == CanvasPageMode::InfiniteFlow {
            clamp_box_to_page(raw_left, raw_top, base_w, base_h, page_w, page_h)
        } else {
            (raw_left, raw_top, raw_left + base_w, raw_top + base_h)
        };
    let preview = preset.geometry_in_box(left, top, right, bottom, app.session.active_pen().size);
    let border_color = effective_shape_insert_border(app).unwrap_or(Color::TRANSPARENT);
    let fill_color = effective_shape_insert_fill(app);
    let mut params = json!({
        "kind": preview.kind,
        "x1": preview.x1,
        "y1": preview.y1,
        "x2": preview.x2,
        "y2": preview.y2,
        "angle_degrees": 0.0,
        "curve": 0.0,
        "color": border_color,
        "line_style": app.view.shape_line_style,
    });
    if preview.kind == ShapeKind::Polygon {
        params["points"] = json!(preview.points);
        params["open"] = json!(false);
    }
    if let Some(fill) = fill_color {
        params["fill_color"] = json!(fill);
    }
    params
}

/// Inserts `preset` at the center of the active viewport, closes the popover, and selects the
/// newly created shape so it can be dragged or resized immediately.
pub(crate) fn insert_quick_shape(
    app: &mut PaperCraftApp,
    preset: QuickShapePreset,
) -> Option<usize> {
    if app.session.is_read_only() {
        return None;
    }
    let center = app.camera_center_page_point();
    let params = build_shape_insert_params(app, preset, center);
    let inserted = app.session.execute("shape.insert", &params).ok()?;
    let shape_index = inserted["shapeIndex"]
        .as_u64()
        .and_then(|idx| usize::try_from(idx).ok())
        .or_else(|| app.session.doc.shapes.len().checked_sub(1));
    crate::activate_select_tool(app);
    if let Some(index) = shape_index {
        crate::canvas::set_selection(app, vec![crate::SelectedObject::Shape(index)]);
    }
    app.view.quick_shapes_popover_open = false;
    shape_index
}

fn paint_shape_preview(
    painter: &egui::Painter,
    rect: Rect,
    preset: QuickShapePreset,
    stroke_color: Color32,
    fill_color: Color32,
) {
    let (base_w, base_h) = preset.base_size();
    let max_w = f64::from(rect.width().max(6.0));
    let max_h = f64::from(rect.height().max(6.0));
    let scale = if base_h > 0.0 {
        (max_w / base_w).min(max_h / base_h)
    } else {
        max_w / base_w
    };
    let draw_w = (base_w * scale) as f32;
    let draw_h = (base_h * scale) as f32;
    let c = rect.center();
    let preview_rect = Rect::from_center_size(c, Vec2::new(draw_w, draw_h.max(2.0)));
    let geo = preset.geometry_in_box(
        f64::from(preview_rect.left()),
        f64::from(preview_rect.top()),
        f64::from(preview_rect.right()),
        f64::from(preview_rect.bottom()),
        1.8,
    );
    let stroke = Stroke::new(1.5, stroke_color);
    for (points, closed) in geo.path_segments() {
        let pts: Vec<Pos2> = points
            .into_iter()
            .map(|p| egui::pos2(p.x as f32, p.y as f32))
            .collect();
        if pts.len() < 2 {
            continue;
        }
        if closed && !matches!(preset, QuickShapePreset::Star) && fill_color.a() > 0 {
            painter.add(egui::Shape::convex_polygon(
                pts.clone(),
                fill_color,
                Stroke::NONE,
            ));
        }
        if closed {
            painter.add(egui::Shape::closed_line(pts, stroke));
        } else {
            painter.add(egui::Shape::line(pts, stroke));
        }
    }
}

fn draw_shape_tile(ui: &mut egui::Ui, preset: QuickShapePreset, size: Vec2, t: &Tokens) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("quick_shape_tile", preset)),
        resp.hovered(),
    );
    let bg = crate::motion::lerp_color(t.field_bg, t.accent_soft, hover_t);
    let border = crate::motion::lerp_color(t.border.gamma_multiply(0.85), t.accent, hover_t);
    crate::squircle::paint_squircle(ui.painter(), rect, 10.0, bg, Stroke::new(1.0, border));

    let preview_rect = Rect::from_min_max(
        egui::pos2(rect.left() + 10.0, rect.top() + 8.0),
        egui::pos2(rect.right() - 10.0, rect.top() + 8.0 + TILE_PREVIEW_HEIGHT),
    );
    let stroke_col = crate::motion::lerp_color(t.text, t.accent, hover_t);
    let fill_col = t.accent.gamma_multiply(0.08 + 0.08 * hover_t);
    paint_shape_preview(ui.painter(), preview_rect, preset, stroke_col, fill_col);

    let label_col = crate::motion::lerp_color(t.text_muted, t.text, hover_t);
    let galley = ui.painter().layout_no_wrap(
        preset.label().to_string(),
        FontId::proportional(10.5),
        label_col,
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.bottom() - galley.size().y - 6.0,
        ),
        galley,
        label_col,
    );

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "Insert {} — place directly on the page, ready to move or resize",
            preset.full_name()
        ))
        .clicked()
}

fn draw_custom_shape_footer_button(ui: &mut egui::Ui, t: &Tokens) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id("quick_shapes_custom_draw_btn"),
        resp.hovered(),
    );
    if hover_t > 0.01 {
        crate::squircle::paint_squircle_filled(
            ui.painter(),
            rect,
            8.0,
            t.header_control_hover.gamma_multiply(hover_t),
        );
    }
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        Vec2::splat(16.0),
    );
    paint_icon(ui.painter(), icon_rect, Icon::ShapeTool, t.icon_fg);
    let galley = ui.painter().layout_no_wrap(
        "Draw custom size on canvas".to_string(),
        FontId::proportional(12.5),
        t.text,
    );
    ui.painter().galley(
        egui::pos2(
            icon_rect.right() + 9.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        t.text,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Switch to the Shapes tool to drag any size or angle on the page")
        .clicked()
}

/// Renders the Quick Shapes popover when toggled from the optional Quick Shapes toolbar button.
pub(crate) fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_quick_shapes_popover");
    let mut open = app.view.quick_shapes_popover_open;
    if app.session.is_read_only()
        || !app
            .session
            .prefs
            .is_toolbar_tool_visible(papercraft_doc::ToolbarTool::QuickShapes)
    {
        app.view.quick_shapes_popover_open = false;
        open = false;
    }
    if open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.view.quick_shapes_popover_open = false;
        open = false;
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible {
        return;
    }

    let t = Tokens::for_prefs(&app.session.prefs);
    let toolbar_pos = app.session.prefs.toolbar_position;
    let viewport = crate::safe_viewport_rect(app, &ctx);
    let pop_w = POPOVER_WIDTH.min((viewport.width() - 16.0).max(216.0));
    let h_id = ui.make_persistent_id("papercraft_quick_shapes_popover_h");
    let pop_h = ctx
        .data(|d| d.get_temp::<f32>(h_id))
        .filter(|h| h.is_finite() && *h > 60.0)
        .unwrap_or(286.0);
    let max_inner_h = (viewport.height() - 104.0).max(96.0);
    let needs_scroll = pop_h > max_inner_h + 64.0;
    let anchor = app.view.quick_shapes_popover_anchor;
    let pop_pos = popover_anchor_pos(
        viewport,
        anchor,
        Vec2::new(pop_w, pop_h.min(max_inner_h + 64.0)),
        toolbar_pos,
    );
    let settle_dir = match toolbar_pos {
        ToolbarPosition::Bottom => -1.0,
        _ => 1.0,
    };
    let render_pos = egui::pos2(pop_pos.x, pop_pos.y + pop_frame.settle_offset_y(settle_dir));

    let mut chosen_preset = None;
    let mut open_draw_tool = false;

    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(render_pos)
        .default_size(Vec2::new(pop_w, 286.0))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(16)
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(if t.is_dark { 110 } else { 32 }),
                })
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    let inner_w = (pop_w - 24.0).max(160.0);
                    ui.set_width(inner_w);
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        paint_icon(ui.painter(), ir, Icon::QuickShapes, t.accent_icon_fg());
                        ui.label(
                            egui::RichText::new("Quick Shapes")
                                .size(13.0)
                                .strong()
                                .color(t.text),
                        );
                    });
                    ui.label(
                        egui::RichText::new(
                            "Click a shape to place it at the center of your view.",
                        )
                        .size(11.0)
                        .color(t.text_muted),
                    );
                    ui.add_space(8.0);

                    let tile_w = ((inner_w - GRID_GAP * (GRID_COLUMNS.saturating_sub(1) as f32))
                        / (GRID_COLUMNS as f32))
                        .max(40.0);
                    show_popover_body(
                        ui,
                        "papercraft_quick_shapes_scroll",
                        max_inner_h,
                        needs_scroll,
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(GRID_GAP);
                            for row in QuickShapePreset::ALL.chunks(GRID_COLUMNS) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = GRID_GAP;
                                    for &preset in row {
                                        if draw_shape_tile(
                                            ui,
                                            preset,
                                            Vec2::new(tile_w, TILE_HEIGHT),
                                            &t,
                                        ) {
                                            chosen_preset = Some(preset);
                                        }
                                    }
                                });
                            }
                        },
                    );

                    let (sep_rect, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 10.0), Sense::hover());
                    ui.painter().hline(
                        sep_rect.x_range(),
                        sep_rect.center().y,
                        Stroke::new(1.0, t.border),
                    );
                    if draw_custom_shape_footer_button(ui, &t) {
                        open_draw_tool = true;
                    }
                });
        });

    let measured_h = area_resp.response.rect.height();
    if measured_h.is_finite() && measured_h > 60.0 && (measured_h - pop_h).abs() > 1.0 {
        ctx.data_mut(|d| d.insert_temp(h_id, measured_h));
        ctx.request_repaint();
    }

    if pop_frame.interactive {
        if let Some(preset) = chosen_preset {
            let _ = insert_quick_shape(app, preset);
        } else if open_draw_tool {
            app.view.quick_shapes_popover_open = false;
            crate::toolbar::activate_shape_draw_tool(app);
        } else if pressed_outside_popover(&ctx, area_resp.response.rect, anchor) {
            app.view.quick_shapes_popover_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> PaperCraftApp {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        let _ = app.session.execute(
            "theme.set",
            &json!({ "enabled_optional_toolbar_tools": ["QuickShapes"] }),
        );
        app
    }

    #[test]
    fn all_presets_insert_valid_shapes_and_undo_cleanly() {
        let mut app = test_app();
        app.view.last_canvas_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0)));
        app.view.zoom = 1.0;
        app.view.pan = [200.0, 100.0];
        let expected_center = app.camera_center_page_point();

        for (i, &preset) in QuickShapePreset::ALL.iter().enumerate() {
            app.view.quick_shapes_popover_open = true;
            let idx = insert_quick_shape(&mut app, preset).expect("shape inserted");
            assert_eq!(idx, i);
            assert!(!app.view.quick_shapes_popover_open);
            assert_eq!(app.session.doc.shapes.len(), i + 1);
            assert_eq!(app.session.active_tool, papercraft_engine::ToolKind::Select);
            assert_eq!(
                app.view.selected_object,
                Some(crate::SelectedObject::Shape(idx))
            );
            let shape = app.session.doc.shapes[idx].sanitized();
            let (cx, cy) = ((shape.x1 + shape.x2) * 0.5, (shape.y1 + shape.y2) * 0.5);
            assert!(
                (cx - expected_center.x).abs() < 1.0 && (cy - expected_center.y).abs() < 1.0,
                "{preset:?} should center near viewport center ({}, {}), got ({cx}, {cy})",
                expected_center.x,
                expected_center.y
            );
            let segments = shape.path_segments();
            assert!(
                !segments.is_empty(),
                "{preset:?} must produce path segments"
            );
            assert!(
                segments[0].0.len() >= 2,
                "{preset:?} must have >=2 vertices"
            );
        }

        // Undo removes the last inserted shape cleanly.
        let before = app.session.doc.shapes.len();
        app.session.execute("edit.undo", &json!({})).expect("undo");
        assert_eq!(app.session.doc.shapes.len(), before - 1);
    }

    #[test]
    fn popover_renders_in_light_and_dark_themes_and_closes_on_escape() {
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let mut app = test_app();
            app.session.prefs.theme = theme;
            app.view.quick_shapes_popover_open = true;
            app.view.quick_shapes_popover_anchor = Some(Rect::from_min_size(
                egui::pos2(500.0, 12.0),
                Vec2::splat(32.0),
            ));
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| show(&mut app, ui));
            assert!(!out.shapes.is_empty());
            out.drop_without_applying_deltas();

            let esc = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let out2 = ctx.run_ui(esc, |ui| show(&mut app, ui));
            out2.drop_without_applying_deltas();
            assert!(!app.view.quick_shapes_popover_open);
        }
    }

    #[test]
    fn popover_stays_closed_when_quick_shapes_tool_is_disabled() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.quick_shapes_popover_open = true;
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| show(&mut app, ui));
        out.drop_without_applying_deltas();
        assert!(!app.view.quick_shapes_popover_open);
    }
}

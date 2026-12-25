//! Lightweight Apple/iOS-style continuous-corner ("squircle") geometry and frames for `egui`.
//!
//! Standard circular corner radii introduce a G² curvature discontinuity where a straight edge
//! (κ = 0) abruptly meets a circular arc (κ = 1/r). This module replaces those corners with
//! Apple's continuous-corner profile (`CALayerCornerCurve.continuous`), starting curvature
//! smoothly at `1.528665 * r` from each vertex with κ = 0 at the straight-edge join.
//!
//! Performance design:
//! - Both detail tiers (`CORNER_LUT_HI` for radii > 4 px, `CORNER_LUT_LO` for radii <= 4 px)
//!   are evaluated strictly at compile time (`const fn`).
//! - Per-frame rendering performs zero trigonometry (`sin`/`cos`/`powf`), zero mutex/hash
//!   lookups, and emits a single convex `Shape::Path` (28–44 vertices — comparable to or lighter
//!   than `epaint`'s built-in rounded-rect tessellation).

use egui::{Color32, CornerRadius, Margin, Pos2, Rect, Shape, Stroke, pos2};

/// Normalized straight-edge tangent reach of Apple's iOS continuous corner curve.
const APPLE_CORNER_EXTENT: f32 = 1.528_664_8;

/// Threshold (in logical points) above which the higher-resolution corner LUT is selected.
const HI_DETAIL_RADIUS_THRESHOLD: f32 = 4.0;

/// Minimum squared distance between consecutive polygon points to avoid degenerate zero-length edges.
const DEDUP_EPS_SQ: f32 = 1e-6;

const fn cubic_bezier(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let mt = 1.0 - t;
    let a = mt * mt * mt;
    let b = 3.0 * mt * mt * t;
    let c = 3.0 * mt * t * t;
    let d = t * t * t;
    [
        a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
        a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
    ]
}

// Apple iOS continuous-corner 3-segment cubic Bézier decomposition (normalized to corner radius = 1).
const SEG_A_0: [f32; 2] = [APPLE_CORNER_EXTENT, 0.0];
const SEG_A_1: [f32; 2] = [1.088_493_2, 0.0];
const SEG_A_2: [f32; 2] = [0.868_406_9, 0.0];
const SEG_A_3: [f32; 2] = [0.631_494, 0.074_911_76];

const SEG_B_0: [f32; 2] = SEG_A_3;
const SEG_B_1: [f32; 2] = [0.372_823_92, 0.169_060_13];
const SEG_B_2: [f32; 2] = [0.169_060_13, 0.372_823_92];
const SEG_B_3: [f32; 2] = [0.074_911_76, 0.631_494];

const SEG_C_0: [f32; 2] = SEG_B_3;
const SEG_C_1: [f32; 2] = [0.0, 0.868_406_9];
const SEG_C_2: [f32; 2] = [0.0, 1.088_493_2];
const SEG_C_3: [f32; 2] = [0.0, APPLE_CORNER_EXTENT];

/// 11-point precomputed continuous corner LUT (44 vertices max) for floating bars, pills, and popovers.
const CORNER_LUT_HI: [[f32; 2]; 11] = [
    cubic_bezier(SEG_A_0, SEG_A_1, SEG_A_2, SEG_A_3, 0.00),
    cubic_bezier(SEG_A_0, SEG_A_1, SEG_A_2, SEG_A_3, 0.45),
    cubic_bezier(SEG_A_0, SEG_A_1, SEG_A_2, SEG_A_3, 0.78),
    cubic_bezier(SEG_A_0, SEG_A_1, SEG_A_2, SEG_A_3, 1.00),
    cubic_bezier(SEG_B_0, SEG_B_1, SEG_B_2, SEG_B_3, 0.25),
    cubic_bezier(SEG_B_0, SEG_B_1, SEG_B_2, SEG_B_3, 0.50),
    cubic_bezier(SEG_B_0, SEG_B_1, SEG_B_2, SEG_B_3, 0.75),
    cubic_bezier(SEG_B_0, SEG_B_1, SEG_B_2, SEG_B_3, 1.00),
    cubic_bezier(SEG_C_0, SEG_C_1, SEG_C_2, SEG_C_3, 0.22),
    cubic_bezier(SEG_C_0, SEG_C_1, SEG_C_2, SEG_C_3, 0.55),
    cubic_bezier(SEG_C_0, SEG_C_1, SEG_C_2, SEG_C_3, 1.00),
];

/// 7-point precomputed continuous corner LUT (28 vertices max) for compact inner tiles and slots.
const CORNER_LUT_LO: [[f32; 2]; 7] = [
    cubic_bezier(SEG_A_0, SEG_A_1, SEG_A_2, SEG_A_3, 0.00),
    cubic_bezier(SEG_A_0, SEG_A_1, SEG_A_2, SEG_A_3, 0.62),
    cubic_bezier(SEG_A_0, SEG_A_1, SEG_A_2, SEG_A_3, 1.00),
    cubic_bezier(SEG_B_0, SEG_B_1, SEG_B_2, SEG_B_3, 0.50),
    cubic_bezier(SEG_B_0, SEG_B_1, SEG_B_2, SEG_B_3, 1.00),
    cubic_bezier(SEG_C_0, SEG_C_1, SEG_C_2, SEG_C_3, 0.38),
    cubic_bezier(SEG_C_0, SEG_C_1, SEG_C_2, SEG_C_3, 1.00),
];

#[inline]
fn push_dedup(points: &mut Vec<Pos2>, pt: Pos2) {
    if let Some(prev) = points.last() {
        let dx = pt.x - prev.x;
        let dy = pt.y - prev.y;
        if dx * dx + dy * dy <= DEDUP_EPS_SQ {
            return;
        }
    }
    points.push(pt);
}

#[inline]
fn select_corner_lut(eff_r: f32) -> &'static [[f32; 2]] {
    if eff_r > HI_DETAIL_RADIUS_THRESHOLD {
        &CORNER_LUT_HI
    } else {
        &CORNER_LUT_LO
    }
}

/// Generates a strictly convex, clockwise-wound polygon approximating an Apple continuous-corner
/// rectangle for `rect` and nominal corner `radius`.
#[must_use]
fn squircle_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    if !rect.is_positive() || !rect.width().is_finite() || !rect.height().is_finite() {
        return Vec::new();
    }
    let clean_r = if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    };
    let max_uniform_r = (rect.width().min(rect.height()) * 0.5) / APPLE_CORNER_EXTENT;
    let eff_r = clean_r.min(max_uniform_r);
    if eff_r <= 0.25 {
        return vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
    }

    let lut = select_corner_lut(eff_r);

    let mut points = Vec::with_capacity(lut.len() * 4);
    let l = rect.left();
    let r = rect.right();
    let t = rect.top();
    let b = rect.bottom();

    // Top-right corner (top edge -> right edge, clockwise)
    for &[u, v] in lut {
        push_dedup(&mut points, pos2(r - u * eff_r, t + v * eff_r));
    }
    // Bottom-right corner (right edge -> bottom edge, clockwise)
    for &[u, v] in lut {
        push_dedup(&mut points, pos2(r - v * eff_r, b - u * eff_r));
    }
    // Bottom-left corner (bottom edge -> left edge, clockwise)
    for &[u, v] in lut {
        push_dedup(&mut points, pos2(l + u * eff_r, b - v * eff_r));
    }
    // Top-left corner (left edge -> top edge, clockwise)
    for &[u, v] in lut {
        push_dedup(&mut points, pos2(l + v * eff_r, t + u * eff_r));
    }

    if let (Some(&first), Some(&last)) = (points.first(), points.last()) {
        let dx = first.x - last.x;
        let dy = first.y - last.y;
        if dx * dx + dy * dy <= DEDUP_EPS_SQ {
            points.pop();
        }
    }
    points
}

#[inline]
fn has_visible_stroke(stroke: Stroke) -> bool {
    stroke.width.is_finite() && stroke.width > 0.0 && stroke.color != Color32::TRANSPARENT
}

/// Builds a single convex squircle [`Shape`] whose outer border stays strictly inside `rect`
/// (matching `StrokeKind::Inside` / `egui::Frame` bounds without double-painting translucent fills).
fn squircle_shape(rect: Rect, radius: f32, fill: Color32, stroke: Stroke) -> Shape {
    if !rect.is_positive() {
        return Shape::Noop;
    }
    let visible_stroke = has_visible_stroke(stroke);
    if fill == Color32::TRANSPARENT && !visible_stroke {
        return Shape::Noop;
    }

    let (geom_rect, geom_radius, applied_stroke) = if visible_stroke {
        let half = stroke.width * 0.5;
        let inset = rect.shrink(half);
        if !inset.is_positive() {
            (rect, radius, stroke)
        } else {
            (inset, (radius - half).max(0.0), stroke)
        }
    } else {
        (rect, radius, Stroke::NONE)
    };

    let points = squircle_points(geom_rect, geom_radius);
    if points.len() < 3 {
        return Shape::Noop;
    }
    Shape::convex_polygon(points, fill, applied_stroke)
}

/// Generates a strictly convex, clockwise-wound polygon approximating an Apple continuous-corner
/// rectangle with independent corner radii `[nw, ne, se, sw]`.
#[must_use]
fn squircle_points_per_corner(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    if !rect.is_positive() || !rect.width().is_finite() || !rect.height().is_finite() {
        return Vec::new();
    }
    let w = rect.width();
    let h = rect.height();
    let mut r = radii.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
    let mut scale = 1.0_f32;
    let edge_pairs = [
        (r[0] + r[1], w),
        (r[2] + r[3], w),
        (r[1] + r[2], h),
        (r[3] + r[0], h),
    ];
    for (sum, edge) in edge_pairs {
        let reach = sum * APPLE_CORNER_EXTENT;
        if reach > edge && reach > 0.0 {
            scale = scale.min(edge / reach);
        }
    }
    for rv in &mut r {
        *rv *= scale;
    }

    let [r_nw, r_ne, r_se, r_sw] = r;
    let mut points = Vec::with_capacity(CORNER_LUT_HI.len() * 4);
    let left = rect.left();
    let right = rect.right();
    let top = rect.top();
    let bottom = rect.bottom();

    // Top-right corner (top edge -> right edge, clockwise)
    if r_ne <= 0.25 {
        push_dedup(&mut points, pos2(right, top));
    } else {
        for &[u, v] in select_corner_lut(r_ne) {
            push_dedup(&mut points, pos2(right - u * r_ne, top + v * r_ne));
        }
    }
    // Bottom-right corner (right edge -> bottom edge, clockwise)
    if r_se <= 0.25 {
        push_dedup(&mut points, pos2(right, bottom));
    } else {
        for &[u, v] in select_corner_lut(r_se) {
            push_dedup(&mut points, pos2(right - v * r_se, bottom - u * r_se));
        }
    }
    // Bottom-left corner (bottom edge -> left edge, clockwise)
    if r_sw <= 0.25 {
        push_dedup(&mut points, pos2(left, bottom));
    } else {
        for &[u, v] in select_corner_lut(r_sw) {
            push_dedup(&mut points, pos2(left + u * r_sw, bottom - v * r_sw));
        }
    }
    // Top-left corner (left edge -> top edge, clockwise)
    if r_nw <= 0.25 {
        push_dedup(&mut points, pos2(left, top));
    } else {
        for &[u, v] in select_corner_lut(r_nw) {
            push_dedup(&mut points, pos2(left + v * r_nw, top + u * r_nw));
        }
    }

    if let (Some(&first), Some(&last)) = (points.first(), points.last()) {
        let dx = first.x - last.x;
        let dy = first.y - last.y;
        if dx * dx + dy * dy <= DEDUP_EPS_SQ {
            points.pop();
        }
    }
    points
}

/// Paints a filled continuous-corner squircle with no stroke.
pub(crate) fn paint_squircle_filled(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
) {
    let shape = squircle_shape(rect, radius, fill, Stroke::NONE);
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Paints a filled continuous-corner squircle with independent corner radii `[nw, ne, se, sw]`.
pub(crate) fn paint_squircle_corners_filled(
    painter: &egui::Painter,
    rect: Rect,
    radii: [f32; 4],
    fill: Color32,
) {
    paint_squircle_corners(painter, rect, radii, fill, Stroke::NONE);
}

/// Paints a filled and inside-stroked continuous-corner squircle with independent corner radii
/// `[nw, ne, se, sw]`.
pub(crate) fn paint_squircle_corners(
    painter: &egui::Painter,
    rect: Rect,
    radii: [f32; 4],
    fill: Color32,
    stroke: Stroke,
) {
    if !rect.is_positive() {
        return;
    }
    let visible_stroke = has_visible_stroke(stroke);
    if fill == Color32::TRANSPARENT && !visible_stroke {
        return;
    }
    let (geom_rect, geom_radii, applied_stroke) = if visible_stroke {
        let half = stroke.width * 0.5;
        let inset = rect.shrink(half);
        if !inset.is_positive() {
            (rect, radii, stroke)
        } else {
            (inset, radii.map(|r| (r - half).max(0.0)), stroke)
        }
    } else {
        (rect, radii, Stroke::NONE)
    };
    let points = squircle_points_per_corner(geom_rect, geom_radii);
    if points.len() >= 3 {
        painter.add(Shape::convex_polygon(points, fill, applied_stroke));
    }
}

/// Paints an inside-aligned continuous-corner squircle outline with no fill.
pub(crate) fn paint_squircle_stroke(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    stroke: Stroke,
) {
    let shape = squircle_shape(rect, radius, Color32::TRANSPARENT, stroke);
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Paints a filled and inside-stroked continuous-corner squircle in a single draw shape.
pub(crate) fn paint_squircle(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let shape = squircle_shape(rect, radius, fill, stroke);
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Visual parameters for a floating squircle surface with an optional soft drop shadow.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SquircleSurface {
    pub fill: Color32,
    pub stroke: Stroke,
    pub corner_radius: u8,
    pub shadow: Option<egui::Shadow>,
}

/// Builds the combined shadow + squircle background [`Shape`] for a floating chrome surface.
fn squircle_surface_shape(rect: Rect, surface: SquircleSurface) -> Shape {
    let main = squircle_shape(
        rect,
        f32::from(surface.corner_radius),
        surface.fill,
        surface.stroke,
    );
    if matches!(main, Shape::Noop) {
        return Shape::Noop;
    }
    if let Some(shadow) = surface.shadow
        && shadow.color != Color32::TRANSPARENT
    {
        let shadow_shape = shadow.as_shape(rect, CornerRadius::same(surface.corner_radius));
        return Shape::Vec(vec![Shape::Rect(shadow_shape), main]);
    }
    main
}

/// Paints a continuous-corner squircle surface with its drop shadow underneath.
pub(crate) fn paint_squircle_surface(
    painter: &egui::Painter,
    rect: Rect,
    surface: SquircleSurface,
) {
    let shape = squircle_surface_shape(rect, surface);
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Drop-in lightweight container matching `egui::Frame` layout margins while painting an Apple
/// continuous-corner squircle background and border behind its children.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SquircleFrame {
    fill: Color32,
    stroke: Stroke,
    corner_radius: u8,
    shadow: Option<egui::Shadow>,
    inner_margin: Margin,
    stroke_pad: Option<i8>,
}

impl SquircleFrame {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            fill: Color32::TRANSPARENT,
            stroke: Stroke::NONE,
            corner_radius: 0,
            shadow: None,
            inner_margin: Margin::ZERO,
            stroke_pad: None,
        }
    }

    #[must_use]
    pub(crate) const fn fill(mut self, fill: Color32) -> Self {
        self.fill = fill;
        self
    }

    #[must_use]
    pub(crate) const fn stroke(mut self, stroke: Stroke) -> Self {
        self.stroke = stroke;
        self
    }

    #[must_use]
    pub(crate) const fn corner_radius(mut self, corner_radius: u8) -> Self {
        self.corner_radius = corner_radius;
        self
    }

    #[must_use]
    pub(crate) const fn shadow(mut self, shadow: egui::Shadow) -> Self {
        self.shadow = Some(shadow);
        self
    }

    #[must_use]
    pub(crate) const fn inner_margin(mut self, inner_margin: Margin) -> Self {
        self.inner_margin = inner_margin;
        self
    }

    /// Fixes the layout margin reserved for the inside stroke so animated stroke widths
    /// never shift outer bounds or squeeze inner content.
    #[must_use]
    pub(crate) const fn stroke_pad(mut self, stroke_pad: i8) -> Self {
        self.stroke_pad = Some(if stroke_pad > 0 { stroke_pad } else { 0 });
        self
    }

    /// Shows `add_contents` inside a layout-identical transparent frame and replaces a reserved
    /// background slot with the continuous-corner squircle shape.
    pub(crate) fn show<R>(
        self,
        ui: &mut egui::Ui,
        add_contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        // Match `egui::Frame::total_margin()` which adds `stroke.width` around `inner_margin`
        // unless `stroke_pad` pins the layout reservation.
        let stroke_pad = match self.stroke_pad {
            Some(pad) => pad,
            None if has_visible_stroke(self.stroke) => {
                self.stroke.width.round().clamp(0.0, f32::from(i8::MAX)) as i8
            }
            None => 0,
        };
        let layout_margin = Margin {
            left: self.inner_margin.left.saturating_add(stroke_pad),
            right: self.inner_margin.right.saturating_add(stroke_pad),
            top: self.inner_margin.top.saturating_add(stroke_pad),
            bottom: self.inner_margin.bottom.saturating_add(stroke_pad),
        };

        let bg_idx = ui.painter().add(Shape::Noop);
        let resp = egui::Frame::NONE
            .inner_margin(layout_margin)
            .show(ui, add_contents);

        let bg_shape = squircle_surface_shape(
            resp.response.rect,
            SquircleSurface {
                fill: self.fill,
                stroke: self.stroke,
                corner_radius: self.corner_radius,
                shadow: self.shadow,
            },
        );
        ui.painter().set(bg_idx, bg_shape);
        resp
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use egui::Vec2;

    fn assert_strictly_convex_clockwise(points: &[Pos2], label: &str) {
        assert!(
            points.len() >= 16,
            "{label}: expected smooth polygon, got {} points",
            points.len()
        );
        let mut signed_area_2 = 0.0_f32;
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            let c = points[(i + 2) % points.len()];
            let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
            assert!(
                cross >= -1e-4,
                "{label}: non-convex turn ({cross}) at vertex {i} ({a:?} -> {b:?} -> {c:?})"
            );
            signed_area_2 += a.x * b.y - b.x * a.y;
        }
        assert!(
            signed_area_2 > 0.0,
            "{label}: expected clockwise screen-space winding (area2 > 0), got {signed_area_2}"
        );
    }

    #[test]
    fn apple_continuous_corner_lut_is_symmetric_and_g2_tangent_at_edges() {
        // Entry and exit touch straight edges cleanly at APPLE_CORNER_EXTENT.
        assert!((CORNER_LUT_HI[0][0] - APPLE_CORNER_EXTENT).abs() < 1e-5);
        assert!(CORNER_LUT_HI[0][1].abs() < 1e-6);
        assert!(CORNER_LUT_HI[10][0].abs() < 1e-6);
        assert!((CORNER_LUT_HI[10][1] - APPLE_CORNER_EXTENT).abs() < 1e-5);

        // Exact 45-degree diagonal symmetry across both LUT tiers.
        let mid_hi = CORNER_LUT_HI[5];
        assert!((mid_hi[0] - mid_hi[1]).abs() < 1e-5);
        assert!((mid_hi[0] - 0.2915).abs() < 0.002);

        let mid_lo = CORNER_LUT_LO[3];
        assert!((mid_lo[0] - mid_lo[1]).abs() < 1e-5);
    }

    #[test]
    fn squircle_points_stay_convex_clockwise_and_inside_bounds_across_aspect_ratios() {
        let cases = [
            ("floating_pill_200x50_r16", Vec2::new(200.0, 50.0), 16.0),
            ("help_pill_50x50_r16", Vec2::new(50.0, 50.0), 16.0),
            ("color_dock_50x280_r18", Vec2::new(50.0, 280.0), 18.0),
            ("context_tray_320x50_r16", Vec2::new(320.0, 50.0), 16.0),
            ("inner_button_34x34_r11", Vec2::new(34.0, 34.0), 11.0),
            ("size_tile_26x26_r8_5", Vec2::new(26.0, 26.0), 8.5),
            ("clamped_tiny_10x10_r16", Vec2::new(10.0, 10.0), 16.0),
        ];

        for (label, size, radius) in cases {
            let rect = Rect::from_min_size(pos2(24.0, 40.0), size);
            let pts = squircle_points(rect, radius);
            assert_strictly_convex_clockwise(&pts, label);
            for pt in &pts {
                assert!(
                    pt.x >= rect.left() - 1e-4
                        && pt.x <= rect.right() + 1e-4
                        && pt.y >= rect.top() - 1e-4
                        && pt.y <= rect.bottom() + 1e-4,
                    "{label}: vertex {pt:?} escaped rect {rect:?}"
                );
            }
        }
    }

    #[test]
    fn asymmetric_per_corner_squircle_keeps_flush_edge_square_and_stays_convex() {
        let rect = Rect::from_min_size(pos2(0.0, 4.0), Vec2::new(58.0, 36.0));
        for (label, radii) in [
            ("left_edge_pull_tab", [0.0, 12.0, 12.0, 0.0]),
            ("right_edge_pull_tab", [12.0, 0.0, 0.0, 12.0]),
        ] {
            let pts = squircle_points_per_corner(rect, radii);
            assert_strictly_convex_clockwise(&pts, label);
            for pt in &pts {
                assert!(
                    pt.x >= rect.left() - 1e-4
                        && pt.x <= rect.right() + 1e-4
                        && pt.y >= rect.top() - 1e-4
                        && pt.y <= rect.bottom() + 1e-4,
                    "{label}: vertex {pt:?} escaped rect {rect:?}"
                );
            }
        }
    }

    #[test]
    fn stroked_squircle_visual_bounds_match_target_rect_and_degenerate_rects_are_noop() {
        let rect = Rect::from_min_size(pos2(12.0, 18.0), Vec2::new(180.0, 52.0));
        let shape = squircle_shape(rect, 16.0, Color32::WHITE, Stroke::new(1.0, Color32::GRAY));
        assert!(
            matches!(shape, Shape::Path(_)),
            "expected Shape::Path for squircle, got {shape:?}"
        );
        if let Shape::Path(path) = shape {
            assert!(path.closed);
            let bounds = path.visual_bounding_rect();
            assert!((bounds.left() - rect.left()).abs() <= 0.15);
            assert!((bounds.right() - rect.right()).abs() <= 0.15);
            assert!((bounds.top() - rect.top()).abs() <= 0.15);
            assert!((bounds.bottom() - rect.bottom()).abs() <= 0.15);
        }

        assert!(matches!(
            squircle_shape(Rect::NOTHING, 16.0, Color32::WHITE, Stroke::NONE),
            Shape::Noop
        ));
    }

    #[test]
    fn squircle_frame_matches_egui_frame_outer_and_inner_geometry() {
        let ctx = egui::Context::default();
        let mut egui_outer = Rect::NOTHING;
        let mut egui_inner = Rect::NOTHING;
        let mut squircle_outer = Rect::NOTHING;
        let mut squircle_inner = Rect::NOTHING;

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let egui_resp = egui::Frame::new()
                    .fill(Color32::from_rgb(30, 34, 42))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(70, 76, 88)))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(9, 8))
                    .show(ui, |ui| {
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::new(96.0, 32.0), egui::Sense::hover());
                        r
                    });
                egui_outer = egui_resp.response.rect;
                egui_inner = egui_resp.inner;

                let sq_resp = SquircleFrame::new()
                    .fill(Color32::from_rgb(30, 34, 42))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(70, 76, 88)))
                    .corner_radius(16)
                    .inner_margin(Margin::symmetric(9, 8))
                    .show(ui, |ui| {
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::new(96.0, 32.0), egui::Sense::hover());
                        r
                    });
                squircle_outer = sq_resp.response.rect;
                squircle_inner = sq_resp.inner;
            });
        });

        assert!(
            (egui_outer.size() - squircle_outer.size()).length() <= 0.05,
            "SquircleFrame outer size {:?} must match egui::Frame {:?}",
            squircle_outer.size(),
            egui_outer.size()
        );
        assert!(
            (egui_inner.size() - squircle_inner.size()).length() <= 0.05,
            "SquircleFrame inner size {:?} must match egui::Frame {:?}",
            squircle_inner.size(),
            egui_inner.size()
        );
        let has_squircle_path = out.shapes.iter().any(|c| match &c.shape {
            Shape::Path(p) => p.closed && p.points.len() >= 36,
            Shape::Vec(items) => items
                .iter()
                .any(|s| matches!(s, Shape::Path(p) if p.closed && p.points.len() >= 36)),
            _ => false,
        });
        out.drop_without_applying_deltas();
        assert!(
            has_squircle_path,
            "expected closed squircle PathShape in paint output"
        );
    }

    #[test]
    fn fixed_stroke_pad_keeps_outer_and_inner_geometry_invariant_across_stroke_widths() {
        let ctx = egui::Context::default();
        let mut outer_rects = Vec::new();
        let mut inner_rects = Vec::new();

        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.horizontal(|ui| {
                for width in [1.0_f32, 1.5, 2.0] {
                    let resp = SquircleFrame::new()
                        .fill(Color32::from_rgb(30, 34, 42))
                        .stroke(Stroke::new(width, Color32::from_rgb(70, 140, 220)))
                        .corner_radius(12)
                        .inner_margin(Margin::same(7))
                        .stroke_pad(1)
                        .show(ui, |ui| {
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(80.0, 40.0), egui::Sense::hover());
                            r
                        });
                    outer_rects.push(resp.response.rect);
                    inner_rects.push(resp.inner);
                }
            });
        });
        out.drop_without_applying_deltas();

        for idx in 1..outer_rects.len() {
            assert!(
                (outer_rects[idx].size() - outer_rects[0].size()).length() <= 0.01,
                "outer size shifted at index {idx}: {:?} vs {:?}",
                outer_rects[idx].size(),
                outer_rects[0].size()
            );
            assert!(
                (inner_rects[idx].size() - inner_rects[0].size()).length() <= 0.01,
                "inner size shifted at index {idx}: {:?} vs {:?}",
                inner_rects[idx].size(),
                inner_rects[0].size()
            );
            assert!(
                (inner_rects[idx].top() - inner_rects[0].top()).abs() <= 0.01,
                "inner top shifted at index {idx}: {} vs {}",
                inner_rects[idx].top(),
                inner_rects[0].top()
            );
        }
    }
}

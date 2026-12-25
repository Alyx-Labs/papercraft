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

/// Subtle rounded corner radius (in logical points) shared by miniature page previews.
pub(crate) const PAGE_PREVIEW_CORNER_RADIUS: f32 = 4.0;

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

/// Generates a strictly convex, clockwise-wound polygon approximating a circular rounded
/// rectangle with independent corner radii `[nw, ne, se, sw]`.
#[must_use]
pub(crate) fn rounded_rect_points_per_corner(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    if !rect.is_positive() || !rect.width().is_finite() || !rect.height().is_finite() {
        return Vec::new();
    }
    let w = rect.width();
    let h = rect.height();
    let mut r = radii.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
    let mut scale = 1.0_f32;
    for (sum, edge) in [
        (r[0] + r[1], w),
        (r[2] + r[3], w),
        (r[1] + r[2], h),
        (r[3] + r[0], h),
    ] {
        if sum > edge && sum > 0.0 {
            scale = scale.min(edge / sum);
        }
    }
    for rv in &mut r {
        *rv *= scale;
    }

    let [r_nw, r_ne, r_se, r_sw] = r;
    let mut points = Vec::with_capacity(32);
    let left = rect.left();
    let right = rect.right();
    let top = rect.top();
    let bottom = rect.bottom();

    let push_arc = |pts: &mut Vec<Pos2>, center: Pos2, rad: f32, start_angle: f32| {
        if rad <= 0.25 {
            push_dedup(pts, center);
            return;
        }
        let segs = (rad * 1.5).ceil().clamp(4.0, 10.0) as usize;
        for step in 0..=segs {
            let t = step as f32 / segs as f32;
            let angle = start_angle + t * std::f32::consts::FRAC_PI_2;
            push_dedup(
                pts,
                pos2(center.x + rad * angle.cos(), center.y + rad * angle.sin()),
            );
        }
    };

    // Clockwise in screen space (+Y down): NE -> SE -> SW -> NW.
    push_arc(
        &mut points,
        pos2(right - r_ne, top + r_ne),
        r_ne,
        -std::f32::consts::FRAC_PI_2,
    );
    push_arc(&mut points, pos2(right - r_se, bottom - r_se), r_se, 0.0);
    push_arc(
        &mut points,
        pos2(left + r_sw, bottom - r_sw),
        r_sw,
        std::f32::consts::FRAC_PI_2,
    );
    push_arc(
        &mut points,
        pos2(left + r_nw, top + r_nw),
        r_nw,
        std::f32::consts::PI,
    );

    if let (Some(&first), Some(&last)) = (points.first(), points.last()) {
        let dx = first.x - last.x;
        let dy = first.y - last.y;
        if dx * dx + dy * dy <= DEDUP_EPS_SQ {
            points.pop();
        }
    }
    points
}

/// Paints a filled circular rounded rectangle with independent corner radii `[nw, ne, se, sw]`.
pub(crate) fn paint_rounded_rect_filled(
    painter: &egui::Painter,
    rect: Rect,
    radii: [f32; 4],
    fill: Color32,
) {
    if fill == Color32::TRANSPARENT || !rect.is_positive() {
        return;
    }
    let points = rounded_rect_points_per_corner(rect, radii);
    if points.len() >= 3 {
        painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
    }
}

/// Paints an inside-aligned circular rounded-rectangle border matching
/// [`rounded_rect_points_per_corner`].
pub(crate) fn paint_rounded_rect_border(
    painter: &egui::Painter,
    rect: Rect,
    radii: [f32; 4],
    stroke: Stroke,
) {
    if !has_visible_stroke(stroke) || !rect.is_positive() {
        return;
    }
    let half = stroke.width * 0.5;
    let inset = rect.shrink(half);
    let (geom_rect, geom_radii) = if inset.is_positive() {
        (inset, radii.map(|r| (r - half).max(0.0)))
    } else {
        (rect, radii)
    };
    let points = rounded_rect_points_per_corner(geom_rect, geom_radii);
    if points.len() >= 3 {
        painter.add(Shape::convex_polygon(points, Color32::TRANSPARENT, stroke));
    }
}

#[inline]
fn lerp_uv(a: Pos2, b: Pos2, t: f32) -> Pos2 {
    pos2(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

#[inline]
fn rect_uv_at(rect: Rect, uvs: [Pos2; 4], pt: Pos2) -> Pos2 {
    let w = rect.width().max(1e-5);
    let h = rect.height().max(1e-5);
    let tx = ((pt.x - rect.left()) / w).clamp(0.0, 1.0);
    let ty = ((pt.y - rect.top()) / h).clamp(0.0, 1.0);
    let top_uv = lerp_uv(uvs[0], uvs[1], tx);
    let bot_uv = lerp_uv(uvs[3], uvs[2], tx);
    lerp_uv(top_uv, bot_uv, ty)
}

#[inline]
fn normalized_outward_normal(a: Pos2, b: Pos2) -> egui::Vec2 {
    // In screen space (+Y down) for clockwise edge a -> b, outward normal is (dy, -dx).
    let d = b - a;
    let len = d.length();
    if len <= 1e-5 {
        egui::Vec2::ZERO
    } else {
        egui::vec2(d.y / len, -d.x / len)
    }
}

/// Paints a textured axis-aligned rectangle clipped to circular corner radii `[nw, ne, se, sw]`
/// with a premultiplied-alpha feather skirt so curved corners stay anti-aliased even without an
/// opaque border. Unrounded quads (`radii <= 0.25`) emit a plain 4-vertex quad with zero overhead.
pub(crate) fn paint_rounded_textured_quad(
    painter: &egui::Painter,
    rect: Rect,
    tex_id: egui::TextureId,
    uvs: [Pos2; 4],
    radii: [f32; 4],
) {
    if !rect.is_positive() || !rect.width().is_finite() || !rect.height().is_finite() {
        return;
    }
    if radii.iter().all(|&r| !r.is_finite() || r <= 0.25) {
        let corners = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
        let mut mesh = egui::Mesh::with_texture(tex_id);
        for (pos, uv) in corners.into_iter().zip(uvs) {
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv,
                color: Color32::WHITE,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        painter.with_clip_rect(rect).add(Shape::mesh(mesh));
        return;
    }

    let pts = rounded_rect_points_per_corner(rect, radii);
    let n = pts.len();
    if n < 3 {
        return;
    }

    let mut mesh = egui::Mesh::with_texture(tex_id);
    mesh.vertices.reserve(1 + n * 2);
    mesh.indices.reserve(n * 9);

    let center = rect.center();
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: rect_uv_at(rect, uvs, center),
        color: Color32::WHITE,
    });
    for &pt in &pts {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: pt,
            uv: rect_uv_at(rect, uvs, pt),
            color: Color32::WHITE,
        });
    }
    for i in 0..n {
        let a = 1 + i as u32;
        let b = 1 + ((i + 1) % n) as u32;
        mesh.indices.extend_from_slice(&[0, a, b]);
    }

    // Clamp flush sharp edges (e.g. slice seams with [0, 0] radii) so adjacent slices never gap.
    let top_flush = radii[0] <= 0.25 && radii[1] <= 0.25;
    let bottom_flush = radii[2] <= 0.25 && radii[3] <= 0.25;
    let left_flush = radii[0] <= 0.25 && radii[3] <= 0.25;
    let right_flush = radii[1] <= 0.25 && radii[2] <= 0.25;
    let feather = 0.5_f32;
    let outer_rect = Rect::from_min_max(
        pos2(
            rect.left() - if left_flush { 0.0 } else { feather },
            rect.top() - if top_flush { 0.0 } else { feather },
        ),
        pos2(
            rect.right() + if right_flush { 0.0 } else { feather },
            rect.bottom() + if bottom_flush { 0.0 } else { feather },
        ),
    );

    let outer_base = 1 + n as u32;
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let n_avg = normalized_outward_normal(prev, curr) + normalized_outward_normal(curr, next);
        let dir = if n_avg.length_sq() > 1e-6 {
            n_avg.normalized()
        } else {
            egui::Vec2::ZERO
        };
        let outer_pos = pos2(
            (curr.x + dir.x * feather).clamp(outer_rect.left(), outer_rect.right()),
            (curr.y + dir.y * feather).clamp(outer_rect.top(), outer_rect.bottom()),
        );
        mesh.vertices.push(egui::epaint::Vertex {
            pos: outer_pos,
            uv: rect_uv_at(rect, uvs, curr),
            color: Color32::TRANSPARENT,
        });
    }
    for i in 0..n {
        let next_i = (i + 1) % n;
        let i0 = 1 + i as u32;
        let i1 = 1 + next_i as u32;
        let o0 = outer_base + i as u32;
        let o1 = outer_base + next_i as u32;
        mesh.indices.extend_from_slice(&[i0, o0, o1, i0, o1, i1]);
    }

    painter
        .with_clip_rect(painter.clip_rect().intersect(outer_rect))
        .add(Shape::mesh(mesh));
}

/// Target rounded rectangle used by [`paint_clipped_textured_quad`].
pub(crate) struct RoundedClipRect {
    pub rect: Rect,
    pub radii: [f32; 4],
}

fn quad_enters_rounded_corners(clip: &RoundedClipRect, corners: [Pos2; 4]) -> bool {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for pt in corners {
        min_x = min_x.min(pt.x);
        min_y = min_y.min(pt.y);
        max_x = max_x.max(pt.x);
        max_y = max_y.max(pt.y);
    }
    let bbox = Rect::from_min_max(pos2(min_x, min_y), pos2(max_x, max_y));
    let [nw, ne, se, sw] = clip.radii;
    let r = clip.rect;
    let corner_boxes = [
        (nw, Rect::from_min_size(r.left_top(), egui::Vec2::splat(nw))),
        (
            ne,
            Rect::from_min_max(pos2(r.right() - ne, r.top()), pos2(r.right(), r.top() + ne)),
        ),
        (
            se,
            Rect::from_min_max(
                pos2(r.right() - se, r.bottom() - se),
                pos2(r.right(), r.bottom()),
            ),
        ),
        (
            sw,
            Rect::from_min_max(
                pos2(r.left(), r.bottom() - sw),
                pos2(r.left() + sw, r.bottom()),
            ),
        ),
    ];
    corner_boxes
        .into_iter()
        .any(|(rad, cbox)| rad > 0.25 && bbox.intersects(cbox))
}

fn clip_poly_half_plane(poly: &[(Pos2, Pos2)], edge_a: Pos2, edge_b: Pos2) -> Vec<(Pos2, Pos2)> {
    if poly.is_empty() {
        return Vec::new();
    }
    let ab = edge_b - edge_a;
    // Clockwise polygon in screen space (+Y down): interior side satisfies cross(ab, p - a) >= 0.
    let signed_dist = |p: Pos2| ab.x * (p.y - edge_a.y) - ab.y * (p.x - edge_a.x);
    let mut out = Vec::with_capacity(poly.len() + 1);
    let mut prev = poly[poly.len() - 1];
    let mut prev_d = signed_dist(prev.0);
    for &curr in poly {
        let curr_d = signed_dist(curr.0);
        let prev_in = prev_d >= -1e-4;
        let curr_in = curr_d >= -1e-4;
        if curr_in != prev_in {
            let denom = prev_d - curr_d;
            if denom.abs() > 1e-6 {
                let t = (prev_d / denom).clamp(0.0, 1.0);
                out.push((
                    pos2(
                        prev.0.x + (curr.0.x - prev.0.x) * t,
                        prev.0.y + (curr.0.y - prev.0.y) * t,
                    ),
                    lerp_uv(prev.1, curr.1, t),
                ));
            }
        }
        if curr_in {
            out.push(curr);
        }
        prev = curr;
        prev_d = curr_d;
    }
    out
}

/// Paints an arbitrarily oriented textured quad clipped cleanly to a circular rounded rectangle.
pub(crate) fn paint_clipped_textured_quad(
    painter: &egui::Painter,
    clip: &RoundedClipRect,
    tex_id: egui::TextureId,
    corners: [Pos2; 4],
) {
    if !clip.rect.is_positive() {
        return;
    }
    if clip.radii.iter().all(|&r| !r.is_finite() || r <= 0.25)
        || !quad_enters_rounded_corners(clip, corners)
    {
        crate::canvas::paint_textured_image_quad(
            &painter.with_clip_rect(clip.rect),
            tex_id,
            corners,
        );
        return;
    }
    let clip_poly = rounded_rect_points_per_corner(clip.rect, clip.radii);
    if clip_poly.len() < 3 {
        return;
    }
    let mut poly = vec![
        (corners[0], pos2(0.0, 0.0)),
        (corners[1], pos2(1.0, 0.0)),
        (corners[2], pos2(1.0, 1.0)),
        (corners[3], pos2(0.0, 1.0)),
    ];
    for i in 0..clip_poly.len() {
        let a = clip_poly[i];
        let b = clip_poly[(i + 1) % clip_poly.len()];
        poly = clip_poly_half_plane(&poly, a, b);
        if poly.len() < 3 {
            return;
        }
    }
    let mut mesh = egui::Mesh::with_texture(tex_id);
    mesh.vertices.reserve(poly.len());
    mesh.indices.reserve((poly.len() - 2) * 3);
    for (pos, uv) in poly {
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv,
            color: Color32::WHITE,
        });
    }
    for i in 1..(mesh.vertices.len() as u32 - 1) {
        mesh.indices.extend_from_slice(&[0, i, i + 1]);
    }
    painter
        .with_clip_rect(painter.clip_rect().intersect(clip.rect))
        .add(Shape::mesh(mesh));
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

    #[test]
    fn rounded_rect_points_per_corner_stays_convex_clockwise_and_bounded() {
        let rect = Rect::from_min_size(pos2(10.0, 12.0), Vec2::new(80.0, 108.0));
        for (label, radii) in [
            ("uniform_4", [4.0; 4]),
            ("top_slice", [4.0, 4.0, 0.0, 0.0]),
            ("bottom_slice", [0.0, 0.0, 4.0, 4.0]),
            ("right_cover", [0.0, 8.0, 8.0, 0.0]),
            ("oversized_clamped", [999.0, 999.0, 999.0, 999.0]),
        ] {
            let pts = rounded_rect_points_per_corner(rect, radii);
            assert!(pts.len() >= 4, "{label}: expected valid polygon");
            let mut area2 = 0.0_f32;
            for i in 0..pts.len() {
                let a = pts[i];
                let b = pts[(i + 1) % pts.len()];
                let c = pts[(i + 2) % pts.len()];
                let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
                assert!(
                    cross >= -1e-4,
                    "{label}: non-convex turn ({cross}) at vertex {i}"
                );
                area2 += a.x * b.y - b.x * a.y;
                assert!(
                    a.x >= rect.left() - 1e-4
                        && a.x <= rect.right() + 1e-4
                        && a.y >= rect.top() - 1e-4
                        && a.y <= rect.bottom() + 1e-4,
                    "{label}: vertex {a:?} escaped rect {rect:?}"
                );
            }
            assert!(area2 > 0.0, "{label}: expected clockwise winding");
        }
        assert!(rounded_rect_points_per_corner(Rect::NOTHING, [4.0; 4]).is_empty());
        assert!(
            rounded_rect_points_per_corner(
                Rect::from_min_size(pos2(f32::NAN, 0.0), Vec2::new(10.0, 10.0)),
                [4.0; 4]
            )
            .is_empty()
        );
    }

    #[test]
    fn rounded_textured_quad_clips_corners_and_preserves_unrounded_fast_path() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(20.0, 20.0), Vec2::new(80.0, 100.0));
        let uvs = [
            pos2(0.0, 0.0),
            pos2(1.0, 0.0),
            pos2(1.0, 1.0),
            pos2(0.0, 1.0),
        ];

        // Unrounded path emits the plain 4-vertex quad with zero feather overhead.
        let out_sharp = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_rounded_textured_quad(
                ui.painter(),
                rect,
                egui::TextureId::Managed(0),
                uvs,
                [0.0; 4],
            );
        });
        let sharp_mesh = out_sharp
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Mesh(m) => Some(m.clone()),
                _ => None,
            })
            .expect("sharp mesh");
        out_sharp.drop_without_applying_deltas();
        assert_eq!(sharp_mesh.vertices.len(), 4);
        assert_eq!(sharp_mesh.indices.len(), 6);

        // Rounded top slice keeps opaque interior clipped off top corners and bottom seam flush.
        let out_round = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_rounded_textured_quad(
                ui.painter(),
                rect,
                egui::TextureId::Managed(0),
                uvs,
                [3.5, 3.5, 0.0, 0.0],
            );
        });
        let round_mesh = out_round
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Mesh(m) => Some(m.clone()),
                _ => None,
            })
            .expect("rounded mesh");
        out_round.drop_without_applying_deltas();
        assert!(round_mesh.vertices.len() > 20);
        for v in &round_mesh.vertices {
            assert!(
                v.pos.y <= rect.bottom() + 1e-4,
                "flush bottom seam must not feather downward: {:?}",
                v.pos
            );
            if v.color == Color32::WHITE {
                let d_tl = (v.pos - rect.left_top()).length();
                assert!(
                    d_tl > 1.0,
                    "opaque vertex must not occupy clipped top-left corner: {:?}",
                    v.pos
                );
            }
        }
    }

    #[test]
    fn clipped_textured_quad_trims_overlapping_corners_inside_rounded_sheet() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(10.0, 10.0), Vec2::new(60.0, 80.0));
        let clip = RoundedClipRect {
            rect,
            radii: [6.0; 4],
        };
        let corners = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_clipped_textured_quad(ui.painter(), &clip, egui::TextureId::Managed(0), corners);
        });
        let mesh = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Mesh(m) => Some(m.clone()),
                _ => None,
            })
            .expect("clipped mesh");
        out.drop_without_applying_deltas();
        assert!(mesh.vertices.len() > 16);
        for v in &mesh.vertices {
            assert!((v.pos - rect.left_top()).length() > 2.0);
            assert!((v.pos - rect.right_top()).length() > 2.0);
            assert!((v.pos - rect.right_bottom()).length() > 2.0);
            assert!((v.pos - rect.left_bottom()).length() > 2.0);
            assert!(v.uv.x >= -1e-4 && v.uv.x <= 1.0 + 1e-4);
            assert!(v.uv.y >= -1e-4 && v.uv.y <= 1.0 + 1e-4);
        }
    }
}

//! Lightweight continuous-corner ("squircle") geometry and framed surfaces matching PaperCraft.

use egui::{Color32, CornerRadius, Margin, Pos2, Rect, Shape, Stroke, pos2};

/// Normalized straight-edge tangent reach of the continuous corner curve.
const APPLE_CORNER_EXTENT: f32 = 1.528_664_8;
const HI_DETAIL_RADIUS_THRESHOLD: f32 = 4.0;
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

#[inline]
fn has_visible_stroke(stroke: Stroke) -> bool {
    stroke.width.is_finite() && stroke.width > 0.0 && stroke.color != Color32::TRANSPARENT
}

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

    for &[u, v] in lut {
        push_dedup(&mut points, pos2(r - u * eff_r, t + v * eff_r));
    }
    for &[u, v] in lut {
        push_dedup(&mut points, pos2(r - v * eff_r, b - u * eff_r));
    }
    for &[u, v] in lut {
        push_dedup(&mut points, pos2(l + u * eff_r, b - v * eff_r));
    }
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

/// Visual styling for [`paint_squircle_surface`].
#[derive(Clone, Copy, Debug)]
pub struct SquircleSurface {
    pub fill: Color32,
    pub stroke: Stroke,
    pub corner_radius: u8,
    pub shadow: Option<egui::Shadow>,
}

/// Paints a filled continuous-corner squircle with no border.
pub fn paint_squircle_filled(painter: &egui::Painter, rect: Rect, radius: f32, fill: Color32) {
    let shape = squircle_shape(rect, radius, fill, Stroke::NONE);
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Paints an inside-aligned continuous-corner squircle stroke.
pub fn paint_squircle_stroke(painter: &egui::Painter, rect: Rect, radius: f32, stroke: Stroke) {
    let shape = squircle_shape(rect, radius, Color32::TRANSPARENT, stroke);
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Paints a continuous-corner squircle surface with optional ambient shadow, fill, and stroke.
pub fn paint_squircle_surface(painter: &egui::Painter, rect: Rect, surface: SquircleSurface) {
    if !rect.is_positive() {
        return;
    }
    if let Some(shadow) = surface.shadow
        && shadow.color.a() > 0
    {
        painter.add(Shape::Rect(
            shadow.as_shape(rect, CornerRadius::same(surface.corner_radius)),
        ));
    }
    let shape = squircle_shape(
        rect,
        f32::from(surface.corner_radius),
        surface.fill,
        surface.stroke,
    );
    if !matches!(shape, Shape::Noop) {
        painter.add(shape);
    }
}

/// Continuous-corner framed container mirroring PaperCraft's `SquircleFrame`.
#[derive(Clone, Copy, Debug)]
pub struct SquircleFrame {
    fill: Color32,
    stroke: Stroke,
    corner_radius: u8,
    inner_margin: Margin,
}

impl Default for SquircleFrame {
    fn default() -> Self {
        Self::new()
    }
}

impl SquircleFrame {
    pub const fn new() -> Self {
        Self {
            fill: Color32::TRANSPARENT,
            stroke: Stroke::NONE,
            corner_radius: 0,
            inner_margin: Margin::ZERO,
        }
    }

    pub const fn fill(mut self, fill: Color32) -> Self {
        self.fill = fill;
        self
    }

    pub const fn stroke(mut self, stroke: Stroke) -> Self {
        self.stroke = stroke;
        self
    }

    pub const fn corner_radius(mut self, radius: u8) -> Self {
        self.corner_radius = radius;
        self
    }

    pub const fn inner_margin(mut self, margin: Margin) -> Self {
        self.inner_margin = margin;
        self
    }

    pub fn show<R>(
        self,
        ui: &mut egui::Ui,
        add_contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        let bg_idx = ui.painter().add(Shape::Noop);
        let resp = egui::Frame::NONE
            .inner_margin(self.inner_margin)
            .show(ui, add_contents);
        let rect = resp.response.rect;
        if rect.is_positive() {
            let shape = squircle_shape(rect, f32::from(self.corner_radius), self.fill, self.stroke);
            if !matches!(shape, Shape::Noop) {
                ui.painter().set(bg_idx, shape);
            }
        }
        resp
    }
}
